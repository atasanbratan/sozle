//! Microphone in, and the short sounds out.

use crate::os::{self, Focus};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use sozle_core::tr::{fill, t};
use sozle_core::wav::{Resampler, Writer};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// A forgotten recording ends here, and is written.
const LONGEST: Duration = Duration::from_secs(600);
const TICK: Duration = Duration::from_millis(40);

pub enum End {
    Finish,
    Cancel,
}

fn devices() -> Vec<(String, cpal::Device)> {
    let all = cpal::default_host().input_devices().into_iter().flatten();
    all.filter_map(|d| Some((d.description().ok()?.name().to_string(), d))).collect()
}

pub fn names() -> Vec<String> {
    let mut n: Vec<String> = devices().into_iter().map(|(n, _)| n).collect();
    n.dedup();
    n
}

fn open(name: &str, heard: Sender<Result<Vec<f32>, String>>) -> Result<(Option<cpal::Stream>, u32), String> {
    // tests speak a file, as fast as a person would
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os("SOZLE_TEST_MIC") {
        let pcm = sozle_core::wav::read(file.as_ref())?;
        std::thread::spawn(move || {
            for x in pcm.chunks(480).chain(std::iter::repeat(&[0.0; 480][..])) {
                if heard.send(Ok(x.to_vec())).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        });
        return Ok((None, 16000));
    }
    let device = if name.is_empty() {
        cpal::default_host().default_input_device().ok_or(t("No microphone found"))?
    } else {
        devices().into_iter().find(|(n, _)| n == name).ok_or_else(|| fill(t("Microphone not connected: {}"), &[&name]))?.1
    };
    let bad = |e: cpal::Error| fill(t("Microphone: {}"), &[&e]);
    let supported = device.default_input_config().map_err(bad)?;
    let config = supported.config();
    fn build<T: SizedSample>(device: &cpal::Device, config: cpal::StreamConfig, heard: Sender<Result<Vec<f32>, String>>) -> Result<cpal::Stream, cpal::Error>
    where
        f32: FromSample<T>,
    {
        let (channels, failed) = (config.channels as usize, heard.clone());
        device.build_input_stream(
            config,
            move |x: &[T], _: &_| {
                let mono = x.chunks_exact(channels).map(|f| f.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / channels as f32);
                let _ = heard.send(Ok(mono.collect()));
            },
            move |e: cpal::Error| {
                // the others (a dropped buffer, a rerouted device) do not end the stream
                if matches!(e.kind(), cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated | cpal::ErrorKind::PermissionDenied) {
                    let _ = failed.send(Err(fill(t("Microphone: {}"), &[&e])));
                }
            },
            None,
        )
    }
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, heard),
        SampleFormat::I16 => build::<i16>(&device, config, heard),
        SampleFormat::I32 => build::<i32>(&device, config, heard),
        SampleFormat::U8 => build::<u8>(&device, config, heard),
        other => return Err(fill(t("The microphone uses an unknown format ({})"), &[&other])),
    }
    .map_err(bad)?;
    stream.play().map_err(bad)?;
    Ok((Some(stream), supported.sample_rate()))
}

/// Records until told to end, and returns what had the focus then; None: cancelled. Sends 16 kHz mono to `out` and its loudness (0 to 1) to `level`, for the
/// first time when the microphone really gives sound, and keeps a copy in `file`. If the microphone goes away, what was said so far counts.
pub fn record(name: &str, end: &Receiver<End>, out: &Sender<Vec<f32>>, file: Option<&Path>, mut level: impl FnMut(f32)) -> Result<Option<Focus>, String> {
    let (send, heard) = channel();
    let (stream, rate) = open(name, send)?;
    let mut resampler = Resampler::new(rate);
    let mut wav = file.and_then(|f| Writer::new(f).ok()); // no copy is no reason not to dictate
    let (start, mut samples, mut done, mut focus) = (Instant::now(), 0, None, None);
    while done.is_none() {
        done = match end.recv_timeout(TICK) {
            Ok(End::Cancel) => Some(false),
            Ok(End::Finish) | Err(RecvTimeoutError::Disconnected) => {
                focus = Some(os::focus());
                std::thread::sleep(Duration::from_millis(150)); // the key often goes up during the last syllable
                Some(true)
            }
            Err(RecvTimeoutError::Timeout) => (start.elapsed() > LONGEST).then_some(true),
        };
        let mut raw = Vec::new();
        for x in heard.try_iter() {
            match x {
                Ok(x) => raw.extend(x),
                Err(e) if samples == 0 => return Err(e),
                Err(_) => done = done.or(Some(true)),
            }
        }
        samples += raw.len();
        if samples > 0 && done.is_none() {
            level(loudness(&raw));
        }
        let pcm = resampler.push(&raw, done.is_some());
        if let Some(w) = &mut wav
            && w.push(&pcm).is_err()
        {
            wav = None;
        }
        let _ = out.send(pcm); // nobody listens any more: the recording is still kept
    }
    drop(stream);
    if let Some(w) = wav {
        let _ = w.finish();
    }
    if samples == 0 && start.elapsed() > Duration::from_secs(1) {
        return Err(t("The microphone gives no sound. Is the app allowed to use it?").into());
    }
    Ok((done == Some(true)).then(|| focus.unwrap_or_else(os::focus)))
}

/// -55 dB .. -15 dB as 0 .. 1.
fn loudness(x: &[f32]) -> f32 {
    let rms = (x.iter().map(|x| x * x).sum::<f32>() / x.len().max(1) as f32).sqrt();
    ((20.0 * (rms + 1e-6).log10() + 55.0) / 40.0).clamp(0.0, 1.0)
}

/// Two soft notes: going up when listening starts, down when it ends. Without a loudspeaker, silence.
pub fn chime(up: bool) {
    std::thread::spawn(move || {
        let device = cpal::default_host().default_output_device()?;
        let supported = device.default_output_config().ok()?;
        fn play<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: cpal::StreamConfig, up: bool) -> Option<cpal::Stream> {
            let (rate, channels, mut n) = (config.sample_rate as f32, config.channels as usize, 0f32);
            let notes = if up { [554.37, 739.99] } else { [739.99, 554.37] };
            let sound = move |out: &mut [T], _: &_| {
                for frame in out.chunks_exact_mut(channels) {
                    let (t, mut x) = (n / rate, 0.0);
                    for (i, hz) in notes.iter().enumerate() {
                        let t = t - i as f32 * 0.054;
                        if t > 0.0 {
                            x += (t * hz * std::f32::consts::TAU).sin() * (-t * 39.0).exp() * (t * 200.0).min(1.0) * 0.065;
                        }
                    }
                    frame.fill(T::from_sample(x));
                    n += 1.0;
                }
            };
            device.build_output_stream(config, sound, |_| {}, None).ok()
        }
        let config = supported.config();
        let stream = match supported.sample_format() {
            SampleFormat::F32 => play::<f32>(&device, config, up),
            SampleFormat::I16 => play::<i16>(&device, config, up),
            SampleFormat::I32 => play::<i32>(&device, config, up),
            _ => None,
        }?;
        stream.play().ok()?;
        std::thread::sleep(Duration::from_millis(350));
        Some(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With real hardware: MIC is the name of a microphone, OUT the file to write.
    #[test]
    #[ignore]
    fn records() {
        let (end, recv) = channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(6));
            let _ = end.send(End::Finish);
        });
        let (out, audio) = channel();
        let mut loudest = 0f32;
        let file = std::env::var("OUT").unwrap();
        assert!(record(&std::env::var("MIC").unwrap(), &recv, &out, Some(file.as_ref()), |l| loudest = loudest.max(l)).unwrap().is_some());
        drop(out);
        let pcm: Vec<f32> = audio.iter().flatten().collect();
        println!("{} s, loudest {loudest}, names {:?}", pcm.len() as f32 / 16000.0, names());
        assert_eq!(pcm.len(), sozle_core::wav::read(file.as_ref()).unwrap().len());
        assert!((5.0..7.0).contains(&(pcm.len() as f32 / 16000.0)));
    }
}
