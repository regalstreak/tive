//! What the microphone hears, for as long as somebody holds on to it.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};

/// How often the loudness is noted, for the wave.
pub const BEAT: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Heard {
    rate: u32,
    samples: Vec<f32>,
    /// From 0 to 1, one for each beat.
    levels: Vec<f32>,
    /// Of the beat that is going on.
    loudest: f32,
    since: usize,
    problem: Option<String>,
}

impl Heard {
    fn hear(&mut self, samples: impl Iterator<Item = f32>) {
        let beat = (self.rate as usize * BEAT.as_millis() as usize / 1000).max(1);
        for sample in samples {
            self.samples.push(sample);
            self.loudest = self.loudest.max(sample.abs());
            self.since += 1;
            if self.since == beat {
                self.levels.push(shown(self.loudest));
                (self.loudest, self.since) = (0., 0);
            }
        }
    }
}

/// Loudness as the ear takes it: a whisper can still be seen.
fn shown(loudest: f32) -> f32 {
    let decibels = 20. * loudest.max(1e-5).log10();
    ((decibels + 48.) / 42.).clamp(0., 1.)
}

pub struct Mic {
    heard: Arc<Mutex<Heard>>,
    since: Instant,
    /// The microphone is off once this is gone.
    _on: Sender<()>,
}

impl Mic {
    pub fn listen() -> Self {
        let heard = Arc::new(Mutex::new(Heard { rate: 16_000, ..Heard::default() }));
        let (on, off) = channel::<()>();
        let ours = heard.clone();
        // Some systems want a stream to stay on the thread that made it.
        std::thread::spawn(move || {
            let lock = || ours.lock().unwrap_or_else(PoisonError::into_inner);
            // For tests, which must not ask for the microphone of whoever is there.
            if let Some(path) = std::env::var_os("TIVE_MIC") {
                let file = std::fs::read(path).unwrap_or_default();
                let samples = file.get(44..).unwrap_or_default().chunks_exact(2);
                let samples: Vec<_> = samples.map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.).collect();
                for piece in samples.chunks(800).chain(std::iter::repeat(&[0.; 800][..])) {
                    lock().hear(piece.iter().copied());
                    if off.recv_timeout(BEAT) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            }
            match open(&ours) {
                Ok(_stream) => drop(off.recv()),
                Err(why) => lock().problem = Some(why),
            }
        });
        Self { heard, since: Instant::now(), _on: on }
    }

    fn lock(&self) -> MutexGuard<'_, Heard> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn problem(&self) -> Option<String> {
        self.lock().problem.clone()
    }

    pub fn lasts(&self) -> Duration {
        self.since.elapsed()
    }

    /// The last levels, latest first, and how far the next one has come.
    pub fn levels(&self, most: usize) -> (Vec<f32>, f32) {
        let heard = self.lock();
        let beat = heard.rate as f32 * BEAT.as_secs_f32();
        (heard.levels.iter().rev().take(most).copied().collect(), heard.since as f32 / beat.max(1.))
    }

    /// All of it as a WAV file, small enough to be sent anywhere.
    pub fn finish(self) -> Vec<u8> {
        let mut heard = self.lock();
        let (rate, samples) = (heard.rate, std::mem::take(&mut heard.samples));
        wav(&halved(samples, rate))
    }
}

fn open(heard: &Arc<Mutex<Heard>>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_input_device().ok_or("There is no microphone")?;
    let config = device.default_input_config().map_err(|error| format!("The microphone cannot be used: {error}"))?;
    let channels = usize::from(config.channels()).max(1);
    heard.lock().unwrap_or_else(PoisonError::into_inner).rate = config.sample_rate();
    let (hears, fails) = (heard.clone(), heard.clone());
    let failed = move |error: cpal::Error| {
        // The stream goes on after these.
        if !matches!(
            error.kind(),
            cpal::ErrorKind::Xrun | cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied
        ) {
            fails.lock().unwrap_or_else(PoisonError::into_inner).problem =
                Some(format!("The microphone stopped: {error}"));
        }
    };
    let format = config.sample_format();
    macro_rules! stream {
        ($kind:ty) => {
            device.build_input_stream(
                config.into(),
                move |data: &[$kind], _: &_| {
                    let frames = data.chunks_exact(channels);
                    let mixed = frames.map(|frame| {
                        frame.iter().map(|s| cpal::Sample::to_sample::<f32>(*s)).sum::<f32>() / channels as f32
                    });
                    hears.lock().unwrap_or_else(PoisonError::into_inner).hear(mixed);
                },
                failed,
                None,
            )
        };
    }
    let stream = match format {
        cpal::SampleFormat::F32 => stream!(f32),
        cpal::SampleFormat::I16 => stream!(i16),
        cpal::SampleFormat::I32 => stream!(i32),
        cpal::SampleFormat::U16 => stream!(u16),
        other => return Err(format!("The microphone speaks {other}, which Tive does not know")),
    };
    let stream = stream.map_err(|error| format!("The microphone cannot be used: {error}"))?;
    stream.play().map_err(|error| format!("The microphone cannot be used: {error}"))?;
    Ok(stream)
}

/// Half as many samples while there are more than speech needs. The bridge does the rest.
fn halved(mut samples: Vec<f32>, mut rate: u32) -> (Vec<f32>, u32) {
    // Lets through what is below half of the new rate, and next to nothing above.
    const HALF: [f32; 6] = [0.5, 0.3155, 0., -0.0893, 0., 0.0301];
    while rate >= 32_000 {
        let at = |ix: isize| samples.get(ix.max(0) as usize).copied().unwrap_or(0.);
        let next = (0..samples.len() / 2).map(|n| {
            let middle = n as isize * 2;
            let sides = (1..HALF.len()).map(|by| HALF[by] * (at(middle - by as isize) + at(middle + by as isize)));
            HALF[0] * at(middle) + sides.sum::<f32>()
        });
        samples = next.collect();
        rate /= 2;
    }
    (samples, rate)
}

fn wav((samples, rate): &(Vec<f32>, u32)) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + size as usize);
    file.extend(b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(rate.to_le_bytes());
    file.extend((rate * 2).to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| ((sample.clamp(-1., 1.) * 32767.) as i16).to_le_bytes()));
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whisper_shows_and_silence_does_not() {
        assert_eq!(shown(0.), 0.);
        assert!(shown(0.002) < 0.01 && shown(0.02) > 0.2 && shown(0.3) > 0.85);
    }

    #[test]
    fn every_beat_has_a_level() {
        let mut heard = Heard { rate: 48_000, ..Heard::default() };
        heard.hear((0..48_000).map(|n| if n < 24_000 { 0. } else { 0.5 }));
        assert_eq!(heard.levels.len(), 20);
        assert!(
            heard.levels[..10].iter().all(|level| *level == 0.) && heard.levels[10..].iter().all(|level| *level > 0.9)
        );
    }

    #[test]
    fn a_recording_is_made_smaller_without_noise() {
        let tone =
            |hertz: f32| (0..48_000).map(|n| (n as f32 / 48_000. * hertz * std::f32::consts::TAU).sin()).collect();
        let loudness = |samples: &[f32]| (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
        let (voice, rate) = halved(tone(500.), 48_000);
        assert_eq!((voice.len(), rate), (24_000, 24_000));
        assert!((loudness(&voice) - 0.707).abs() < 0.02, "{}", loudness(&voice));
        assert!(loudness(&halved(tone(20_000.), 48_000).0) < 0.03);
        let file = wav(&(vec![0.5; 10], 16_000));
        assert_eq!((file.len(), &file[..4], &file[36..40]), (64, &b"RIFF"[..], &b"data"[..]));
    }
}
