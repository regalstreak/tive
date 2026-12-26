//! Runs a model for speech on this computer, in a process of its own: it takes a
//! gigabyte of memory while it is there, and whatever goes wrong in it must not
//! end the bridge. It leaves when nobody has spoken for a while.

use std::io::{BufRead as _, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

/// What every model here is made for.
const RATE: u32 = 16_000;
const LEAVES_AFTER: Duration = Duration::from_secs(4 * 60);
const PATIENCE: Duration = Duration::from_secs(180);

struct Running {
    path: PathBuf,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    _child: Child,
}

#[derive(Clone, Default)]
pub struct Ears {
    running: Arc<Mutex<Option<Running>>>,
    /// Counts what was asked of it, to know whether it is still in use.
    used: Arc<AtomicU64>,
}

impl Ears {
    /// Loads a model, if it is not there yet.
    pub async fn warm(&self, path: &Path) -> Result<()> {
        let mut running = self.running.lock().await;
        self.start(&mut running, path).await?;
        self.leave_later();
        Ok(())
    }

    async fn start<'a>(&self, running: &'a mut Option<Running>, path: &Path) -> Result<&'a mut Running> {
        if running.as_ref().is_none_or(|running| running.path != path) {
            *running = None;
            let mut command = Command::new(std::env::current_exe()?);
            command.arg("hear").arg(path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            #[cfg(windows)]
            command.creation_flags(0x0800_0000);
            let mut child = command.kill_on_drop(true).spawn()?;
            let input = child.stdin.take().context("no way in")?;
            let mut output = BufReader::new(child.stdout.take().context("no way out")?).lines();
            let first = tokio::time::timeout(PATIENCE, output.next_line()).await??;
            let first: Value = first.and_then(|line| serde_json::from_str(&line).ok()).unwrap_or_default();
            if first["ready"] != true {
                bail!("The model cannot be used: {}", first["problem"].as_str().unwrap_or("it did not start"));
            }
            *running = Some(Running { path: path.to_owned(), input, output, _child: child });
        }
        running.as_mut().context("it did not start")
    }

    pub async fn hear(&self, path: &Path, samples: &[f32], words: &[String]) -> Result<String> {
        let mut running = self.running.lock().await;
        let ears = self.start(&mut running, path).await?;
        let exchange = async {
            let head = json!({"samples": samples.len(), "words": words}).to_string() + "\n";
            ears.input.write_all(head.as_bytes()).await?;
            let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
            ears.input.write_all(&bytes).await?;
            ears.input.flush().await?;
            let line = ears.output.next_line().await?.context("the model stopped")?;
            anyhow::Ok(serde_json::from_str::<Value>(&line)?)
        };
        let said = match tokio::time::timeout(PATIENCE, exchange).await {
            Ok(Ok(said)) => said,
            // Whatever state it is in, the next one starts afresh.
            Ok(Err(error)) => {
                *running = None;
                return Err(error);
            }
            Err(_) => {
                *running = None;
                bail!("The model took too long");
            }
        };
        self.leave_later();
        said["text"].as_str().map(str::to_owned).ok_or_else(|| {
            anyhow!("The model could not do it: {}", said["problem"].as_str().unwrap_or("nobody knows why"))
        })
    }

    fn leave_later(&self) {
        let round = self.used.fetch_add(1, Ordering::Relaxed) + 1;
        let ears = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(LEAVES_AFTER).await;
            if ears.used.load(Ordering::Relaxed) == round {
                *ears.running.lock().await = None;
            }
        });
    }

    /// For whoever only wanted it to have been there once.
    pub fn close_unless_used(&self) {
        if self.used.load(Ordering::Relaxed) == 1 {
            self.close();
        }
    }

    /// Lets go of the file.
    pub fn close(&self) {
        let ears = self.clone();
        tokio::spawn(async move { *ears.running.lock().await = None });
    }
}

/// The process itself: `tive-bridge hear <model>`. Asked in a line of JSON and the
/// samples it names, and answers in a line.
pub fn run(path: &Path) -> Result<()> {
    transcribe_cpp::disable_logging();
    let answer = |said: Value| -> Result<()> {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{said}")?;
        Ok(out.flush()?)
    };
    let session = transcribe_cpp::Model::load(path).and_then(|model| model.session());
    let mut session = match session {
        Ok(session) => session,
        Err(error) => return answer(json!({"problem": error.to_string()})),
    };
    answer(json!({"ready": true}))?;
    let mut input = std::io::stdin().lock();
    loop {
        let mut head = String::new();
        if input.read_line(&mut head)? == 0 {
            return Ok(());
        }
        let head: Value = serde_json::from_str(&head)?;
        let mut bytes = vec![0; head["samples"].as_u64().unwrap_or(0) as usize * 4];
        input.read_exact(&mut bytes)?;
        let samples: Vec<_> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let words = head["words"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned);
        let has_words = session.model().supports(transcribe_cpp::Feature::Vocabulary);
        let options = transcribe_cpp::RunOptions {
            vocabulary: if has_words { words.collect() } else { Vec::new() },
            ..Default::default()
        };
        answer(match session.run(&samples, &options) {
            Ok(said) => json!({"text": said.text}),
            Err(error) => json!({"problem": error.to_string()}),
        })?;
    }
}

/// A recording as a model wants it: one channel, 16,000 times a second. Computers
/// send WAV, and phones what they compress it to themselves.
pub fn samples(audio: &[u8], kind: &str) -> Result<Vec<f32>> {
    let (samples, rate) = if audio.starts_with(b"RIFF") { wav(audio)? } else { compressed(audio, kind)? };
    Ok(if rate == RATE { samples } else { resampled(&samples, rate) })
}

fn wav(audio: &[u8]) -> Result<(Vec<f32>, u32)> {
    let number = |at: usize| audio.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (mut at, mut form) = (12, None);
    while let Some(size) = number(at + 4) {
        let body = audio.get(at + 8..).unwrap_or_default();
        match &audio[at..at + 4] {
            b"fmt " => form = Some((body.get(..16).context("damaged")?, number(at + 12).context("damaged")?)),
            b"data" => {
                let (form, rate) = form.context("damaged")?;
                let channels = usize::from(form[2]).max(1);
                anyhow::ensure!(form[0] == 1 && form[14] == 16, "an unknown kind of WAV");
                let body = &body[..body.len().min(size as usize)];
                let all: Vec<_> =
                    body.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.).collect();
                let mixed = all.chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32);
                return Ok((mixed.collect(), rate));
            }
            _ => {}
        }
        at += 8 + size as usize + size as usize % 2;
    }
    bail!("no sound in it")
}

fn compressed(audio: &[u8], kind: &str) -> Result<(Vec<f32>, u32)> {
    use symphonia::core::audio::SampleBuffer;
    let source = std::io::Cursor::new(audio.to_vec());
    let stream = symphonia::core::io::MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = symphonia::core::probe::Hint::new();
    hint.mime_type(kind);
    let probed = symphonia::default::get_probe().format(&hint, stream, &Default::default(), &Default::default())?;
    let mut format = probed.format;
    let track = format.default_track().context("no sound in it")?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &Default::default())?;
    let (mut samples, mut rate) = (Vec::new(), RATE);
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != id {
            continue;
        }
        // One damaged packet is a click, and no reason to lose the rest.
        let Ok(decoded) = decoder.decode(&packet) else { continue };
        let spec = *decoded.spec();
        rate = spec.rate;
        let channels = spec.channels.count().max(1);
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        samples
            .extend(buffer.samples().chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32));
    }
    anyhow::ensure!(!samples.is_empty(), "no sound in it");
    Ok((samples, rate))
}

/// Without what is too high to be heard at the new rate, which would come back as
/// noise: a windowed sinc.
pub fn resampled(samples: &[f32], rate: u32) -> Vec<f32> {
    const REACH: f64 = 16.;
    let step = f64::from(rate) / f64::from(RATE);
    let cut = (1. / step).min(1.) * 0.94;
    let reach = REACH / cut;
    let count = (samples.len() as f64 / step) as usize;
    let at = |n: usize| {
        let center = n as f64 * step;
        let from = (center - reach).ceil().max(0.) as usize;
        let to = ((center + reach) as usize).min(samples.len().saturating_sub(1));
        let sum = (from..=to).map(|ix| {
            let away = ix as f64 - center;
            let x = std::f64::consts::PI * away * cut;
            let sinc = if x.abs() < 1e-9 { 1. } else { x.sin() / x };
            let window = 0.5 + 0.5 * (std::f64::consts::PI * away / reach).cos();
            f64::from(samples[ix]) * sinc * window * cut
        });
        sum.sum::<f64>() as f32
    };
    (0..count).map(at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32, rate: u32) -> Vec<f32> {
        (0..rate).map(|n| (n as f32 / rate as f32 * hertz * std::f32::consts::TAU).sin() * 0.5).collect()
    }

    fn loudness(samples: &[f32]) -> f32 {
        let middle = &samples[1000..samples.len() - 1000];
        (middle.iter().map(|sample| sample * sample).sum::<f32>() / middle.len() as f32).sqrt()
    }

    #[test]
    fn another_rate_keeps_the_voice_and_adds_no_noise() {
        for rate in [48_000, 44_100, 8_000] {
            let voice = resampled(&tone(440., rate), rate);
            assert!((voice.len() as i64 - 16_000).abs() < 3, "{}", voice.len());
            assert!((loudness(&voice) - 0.3535).abs() < 0.01, "{rate}: {}", loudness(&voice));
        }
        // Folded back, this would be heard at 4000.
        assert!(loudness(&resampled(&tone(12_000., 48_000), 48_000)) < 0.004);
    }

    #[test]
    fn two_channels_become_one() {
        let mut file =
            b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\x3e\0\0\0\xfa\0\0\x04\0\x10\0data\x08\0\0\0".to_vec();
        for sample in [16384_i16, 0, -16384, -16384] {
            file.extend(sample.to_le_bytes());
        }
        assert_eq!(samples(&file, "audio/wav").unwrap(), [0.25, -0.5]);
        assert!(samples(b"RIFF\0\0\0\0WAVE", "audio/wav").is_err());
        assert!(samples(b"nonsense", "audio/m4a").is_err());
    }
}
