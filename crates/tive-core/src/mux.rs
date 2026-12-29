//! Many streams over one pair of pipes, as those of an `ssh`. Either side can open
//! one, and a slow one does not hold up the others.

use std::collections::VecDeque;
use std::future::poll_fn;
use std::io::{Error, Result};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio_util::compat::{FuturesAsyncReadCompatExt as _, TokioAsyncReadCompatExt as _};

pub type Reading = Box<dyn AsyncRead + Send + Sync + Unpin>;
/// Has to be shut down when all is written, or the other side does not get the end of it.
pub type Writing = Box<dyn AsyncWrite + Send + Sync + Unpin>;
pub type Pair = (Reading, Writing);

/// Of all streams together, so that one that nobody reads does not fill the memory.
const MOST_HELD: usize = 256 << 20;
const MOST_STREAMS: usize = 512;

/// Who opens the connection counts its streams with odd numbers.
pub use yamux::Mode as Side;

/// Opens streams, as long as the pipes hold. Cheap to clone; ends when all are dropped.
#[derive(Clone)]
pub struct Mux {
    opens: mpsc::UnboundedSender<oneshot::Sender<Pair>>,
    over: watch::Receiver<bool>,
    end: Arc<Notify>,
}

/// The same, without being a reason for it to go on.
#[derive(Clone)]
pub struct WeakMux {
    opens: mpsc::WeakUnboundedSender<oneshot::Sender<Pair>>,
    over: watch::Receiver<bool>,
    end: Arc<Notify>,
}

impl WeakMux {
    /// None if it is over, or nobody uses it any more.
    pub fn get(&self) -> Option<Mux> {
        let opens = self.opens.upgrade()?;
        Some(Mux { opens, over: self.over.clone(), end: self.end.clone() }).filter(|mux| !mux.is_over())
    }
}

fn pair(stream: yamux::Stream) -> Pair {
    let (reading, writing) = tokio::io::split(stream.compat());
    (Box::new(reading), Box::new(writing))
}

impl Mux {
    /// Returns the streams that the other side opens, too.
    pub fn start<S>(pipes: S, side: Side) -> (Self, mpsc::UnboundedReceiver<Pair>)
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let mut config = yamux::Config::default();
        config.set_max_connection_receive_window(Some(MOST_HELD));
        config.set_max_num_streams(MOST_STREAMS);
        let mut connection = yamux::Connection::new(pipes.compat(), config, side);
        let (opens, mut asked) = mpsc::unbounded_channel::<oneshot::Sender<Pair>>();
        let (theirs, streams) = mpsc::unbounded_channel();
        let (ended, over) = watch::channel(false);
        let end = Arc::new(Notify::new());
        let told = end.clone();
        tokio::spawn(async move {
            let mut waiting: VecDeque<oneshot::Sender<Pair>> = VecDeque::new();
            let mut is_wanted = true;
            let step = |cx: &mut Context<'_>| {
                loop {
                    while is_wanted {
                        match asked.poll_recv(cx) {
                            Poll::Ready(Some(who)) => waiting.push_back(who),
                            Poll::Ready(None) => is_wanted = false,
                            Poll::Pending => break,
                        }
                    }
                    if !waiting.is_empty() {
                        match connection.poll_new_outbound(cx) {
                            Poll::Ready(Ok(stream)) => {
                                let who = waiting.pop_front().expect("someone waits");
                                who.send(pair(stream)).ok();
                                continue;
                            }
                            Poll::Ready(Err(_)) => return Poll::Ready(()),
                            Poll::Pending => {}
                        }
                    }
                    match connection.poll_next_inbound(cx) {
                        Poll::Ready(Some(Ok(stream))) => drop(theirs.send(pair(stream))),
                        Poll::Ready(_) => return Poll::Ready(()),
                        // Nobody opens any more, on this side or on the other.
                        Poll::Pending if !is_wanted && theirs.is_closed() => return Poll::Ready(()),
                        Poll::Pending => return Poll::Pending,
                    }
                }
            };
            tokio::select! {
                () = poll_fn(step) => {}
                () = told.notified() => {}
            }
            ended.send_replace(true);
            // Says goodbye if that is possible at once.
            let _ = connection.poll_close(&mut Context::from_waker(Waker::noop()));
        });
        (Self { opens, over, end }, streams)
    }

    pub async fn open(&self) -> Result<Pair> {
        let gone = || Error::other("the connection is gone");
        let (who, opened) = oneshot::channel();
        self.opens.send(who).map_err(|_| gone())?;
        opened.await.map_err(|_| gone())
    }

    /// For all who use it, as when it does not answer any more.
    pub fn end(&self) {
        self.end.notify_one();
    }

    pub fn weak(&self) -> WeakMux {
        WeakMux { opens: self.opens.downgrade(), over: self.over.clone(), end: self.end.clone() }
    }

    pub fn is_over(&self) -> bool {
        *self.over.borrow()
    }

    /// Returns once the pipes are gone.
    pub async fn over(&self) {
        self.over.clone().wait_for(|over| *over).await.ok();
    }
}

/// Joins two of them until both ways are through.
pub async fn join(here: Pair, there: impl AsyncRead + AsyncWrite + Unpin) -> Result<()> {
    let (mut reading, mut writing) = here;
    let (mut from, mut to) = tokio::io::split(there);
    let out = async {
        tokio::io::copy(&mut from, &mut writing).await?;
        writing.shutdown().await
    };
    let back = async {
        tokio::io::copy(&mut reading, &mut to).await?;
        to.shutdown().await
    };
    tokio::try_join!(out, back).map(drop)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::AsyncReadExt as _;

    use super::*;

    #[tokio::test]
    async fn both_sides_open_streams_and_a_full_one_holds_up_no_other() {
        let (one, other) = tokio::io::duplex(4096);
        let (here, mut from_there) = Mux::start(one, Side::Client);
        let (there, mut from_here) = Mux::start(other, Side::Server);
        tokio::spawn(async move {
            let mut kept = Vec::new();
            while let Some((mut reading, mut writing)) = from_here.recv().await {
                let mut first = [0];
                reading.read_exact(&mut first).await.unwrap();
                if first == *b"s" {
                    // Never read.
                    kept.push((reading, writing));
                    continue;
                }
                tokio::spawn(async move {
                    let mut all = Vec::new();
                    reading.read_to_end(&mut all).await.unwrap();
                    writing.write_all(&all).await.unwrap();
                    writing.shutdown().await.unwrap();
                });
            }
        });
        let (_stuck, mut full) = here.open().await.unwrap();
        full.write_all(b"s").await.unwrap();
        let filling = tokio::spawn(async move { full.write_all(&vec![0; 40 << 20]).await });
        let large: Vec<u8> = (0..2_000_000_u32).map(|n| (n % 251) as u8).collect();
        let echo = async {
            let (mut reading, mut writing) = here.open().await.unwrap();
            let sent = async {
                writing.write_all(b"e").await.unwrap();
                writing.write_all(&large).await.unwrap();
                writing.shutdown().await.unwrap();
            };
            let mut back = Vec::new();
            let (_, got) = tokio::join!(sent, reading.read_to_end(&mut back));
            got.unwrap();
            back
        };
        let back = tokio::time::timeout(Duration::from_secs(20), echo).await.expect("it is not held up");
        assert!(back == large && !filling.is_finished());

        let (_reading, mut writing) = there.open().await.unwrap();
        writing.write_all(b"x").await.unwrap();
        let (mut reading, _) = from_there.recv().await.unwrap();
        assert_eq!(reading.read_u8().await.unwrap(), b'x');
    }

    #[tokio::test]
    async fn it_says_when_the_pipes_are_gone() {
        let (one, other) = tokio::io::duplex(4096);
        let (here, _streams) = Mux::start(one, Side::Client);
        assert!(!here.is_over());
        drop(other);
        tokio::time::timeout(Duration::from_secs(5), here.over()).await.unwrap();
        assert!(here.is_over() && here.open().await.is_err());
    }
}
