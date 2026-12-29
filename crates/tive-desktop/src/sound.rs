//! Short sounds that say how a chat stands. They are made here, so they are the
//! same on every system and need no files.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};

/// What can be chosen: how it is called, and how it is kept.
pub const ALL: [(&str, &str); 5] =
    [("None", ""), ("Chime", "chime"), ("Drop", "drop"), ("Knock", "knock"), ("Bell", "bell")];

/// When each note starts in seconds, how high it is, and how fast it fades.
fn notes(name: &str) -> &'static [(f32, f32, f32)] {
    match name {
        "chime" => &[(0., 659.3, 9.), (0.13, 987.8, 7.)],
        "drop" => &[(0., 880., 16.), (0.09, 587.3, 12.)],
        "knock" => &[(0., 196., 38.), (0.14, 196., 38.)],
        "bell" => &[(0., 1046.5, 4.5)],
        _ => &[],
    }
}

/// One channel of a sound, or nothing if there is none of that name.
fn wave(name: &str, rate: u32) -> Vec<f32> {
    let notes = notes(name);
    let Some(last) = notes.last() else { return Vec::new() };
    // Until the last note is a thousandth of what it was.
    let seconds = last.0 + 6.9 / last.2;
    let count = (seconds * rate as f32) as usize;
    let at = |ix: usize| {
        let now = ix as f32 / rate as f32;
        let each = notes.iter().filter(|(start, ..)| now >= *start).map(|(start, pitch, fades)| {
            let since = now - start;
            // It swells for a moment, as a sudden start clicks.
            let loud = (since / 0.004).min(1.) * (-since * fades).exp();
            loud * ((TAU * pitch * since).sin() + 0.25 * (TAU * pitch * 2. * since).sin())
        });
        each.sum::<f32>() * 0.16
    };
    (0..count).map(at).collect()
}

/// Plays it once. Several at the same moment are one, and no loudspeaker is no problem.
pub fn play(name: &str) {
    static PLAYS: AtomicBool = AtomicBool::new(false);
    if notes(name).is_empty() || PLAYS.swap(true, Ordering::SeqCst) {
        return;
    }
    let name = name.to_owned();
    std::thread::spawn(move || {
        if let Err(error) = sound(&name) {
            eprintln!("no sound: {error}");
        }
        PLAYS.store(false, Ordering::SeqCst);
    });
}

fn sound(name: &str) -> Result<(), String> {
    let device = cpal::default_host().default_output_device().ok_or("there is no loudspeaker")?;
    let config = device.default_output_config().map_err(|error| error.to_string())?;
    let (channels, rate, format) = (usize::from(config.channels()), config.sample_rate(), config.sample_format());
    let wave = wave(name, rate);
    let lasts = Duration::from_secs_f32(wave.len() as f32 / rate as f32 + 0.25);
    let mut left = wave.into_iter();
    macro_rules! stream {
        ($kind:ty) => {
            device.build_output_stream(
                config.into(),
                move |data: &mut [$kind], _: &_| {
                    for frame in data.chunks_mut(channels) {
                        frame.fill(cpal::Sample::from_sample(left.next().unwrap_or(0.)));
                    }
                },
                |_: cpal::Error| {},
                None,
            )
        };
    }
    let stream = match format {
        cpal::SampleFormat::F32 => stream!(f32),
        cpal::SampleFormat::I16 => stream!(i16),
        cpal::SampleFormat::I32 => stream!(i32),
        cpal::SampleFormat::U16 => stream!(u16),
        other => return Err(format!("the loudspeaker wants {other}")),
    };
    let stream = stream.map_err(|error| error.to_string())?;
    stream.play().map_err(|error| error.to_string())?;
    std::thread::sleep(lasts);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_short_and_never_too_loud() {
        for (_, name) in ALL {
            let wave = wave(name, 48_000);
            assert_eq!(wave.is_empty(), name.is_empty());
            assert!(wave.len() < 48_000 * 2, "{name}");
            assert!(wave.iter().all(|at| at.abs() < 0.5), "{name}");
            assert!(wave.last().is_none_or(|at| at.abs() < 0.01), "{name}");
        }
    }
}
