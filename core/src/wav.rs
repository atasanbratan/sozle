//! WAV files: the recordings sözle keeps (16 kHz mono, 16 bit) and the ones a user hands in.

use crate::RATE;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

/// Writes a recording while it is made, so a crash loses nothing.
pub struct Writer(File, u32);

fn header(bytes: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend(b"RIFF");
    h.extend((36 + bytes).to_le_bytes());
    h.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    h.extend(RATE.to_le_bytes());
    h.extend((RATE * 2).to_le_bytes());
    h.extend(b"\x02\0\x10\0data");
    h.extend(bytes.to_le_bytes());
    h
}

impl Writer {
    pub fn new(path: &Path) -> std::io::Result<Writer> {
        let mut f = crate::store::create_private(path)?;
        f.write_all(&header(0))?;
        Ok(Writer(f, 0))
    }

    pub fn push(&mut self, pcm: &[f32]) -> std::io::Result<()> {
        let b: Vec<u8> = pcm.iter().flat_map(|x| ((x * 32767.0) as i16).to_le_bytes()).collect();
        self.1 += b.len() as u32;
        self.0.write_all(&b)
    }

    pub fn finish(mut self) -> std::io::Result<()> {
        self.0.seek(SeekFrom::Start(0))?;
        self.0.write_all(&header(self.1))
    }
}

/// Any 16 bit or float WAV as 16 kHz mono.
pub fn read(path: &Path) -> Result<Vec<f32>, String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode(&b).ok_or_else(|| format!("{} is not a 16 bit or float WAV file", path.display()))
}

fn decode(b: &[u8]) -> Option<Vec<f32>> {
    let u16_at = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut format) = (12, None);
    loop {
        let (name, len) = (b.get(at..at + 4)?, u32_at(at + 4)? as usize);
        let body = at + 8;
        match name {
            b"fmt " => {
                // 0xFFFE: the real format stands at the start of the GUID
                let tag = if u16_at(body)? == 0xFFFE { u16_at(body + 24)? } else { u16_at(body)? };
                format = Some((tag, u16_at(body + 2)? as usize, u32_at(body + 4)?, u16_at(body + 14)?));
            }
            b"data" => {
                // a recording cut off by a crash still says 0 here
                let data = &b[body..if len == 0 { b.len() } else { body.saturating_add(len).min(b.len()) }];
                let (tag, channels, rate, bits) = format.filter(|f| f.1 > 0 && f.2 > 0)?;
                let x: Vec<f32> = match (tag, bits) {
                    (1, 16) => data.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0).collect(),
                    (3, 32) => data.chunks_exact(4).map(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]])).collect(),
                    _ => return None,
                };
                return Some(mono(&x, channels, rate));
            }
            _ => {}
        }
        at = body.checked_add(len)?.checked_add(len & 1)?;
    }
}

/// Interleaved audio at any rate as 16 kHz mono.
pub fn mono(x: &[f32], channels: usize, rate: u32) -> Vec<f32> {
    let m: Vec<f32> = x.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
    if rate == RATE { m } else { tinyasr::lid::resample(&m, rate, RATE) }
}

/// Live audio in pieces of any length to 16 kHz, the same as all of it at once.
pub struct Resampler {
    rate: u32,
    /// The input still needed, from sample `from` of `held` on not converted yet.
    held: Vec<f32>,
    from: usize,
}

impl Resampler {
    pub fn new(rate: u32) -> Resampler {
        Resampler { rate, held: Vec::new(), from: 0 }
    }

    /// `last`: nothing follows, so convert the rest too.
    pub fn push(&mut self, x: &[f32], last: bool) -> Vec<f32> {
        if self.rate == RATE {
            return x.to_vec();
        }
        self.held.extend(x);
        // pieces start where an input and an output sample fall together; the filter needs some sound on both sides
        let step = (self.rate / gcd(self.rate, RATE)) as usize;
        let around = (self.rate as usize / 100).next_multiple_of(step);
        let end = if last { self.held.len() } else { self.held.len().saturating_sub(around) / step * step };
        if end <= self.from {
            return Vec::new();
        }
        let out = |n: usize| (n as u64 * RATE as u64 / self.rate as u64) as usize;
        let all = tinyasr::lid::resample(&self.held, self.rate, RATE);
        let done = all[out(self.from)..if last { all.len() } else { out(end) }].to_vec();
        let keep = end.saturating_sub(around) / step * step;
        self.held.drain(..keep);
        self.from = end - keep;
        done
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_survives_a_crash() {
        let f = std::env::temp_dir().join(format!("sozle-{}.wav", std::process::id()));
        let pcm: Vec<f32> = (0..1600).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
        for crash in [true, false] {
            let mut w = Writer::new(&f).unwrap();
            w.push(&pcm[..1000]).unwrap();
            w.push(&pcm[1000..]).unwrap();
            if !crash {
                w.finish().unwrap();
            }
            let back = read(&f).unwrap();
            assert_eq!(back.len(), 1600);
            assert!(back.iter().zip(&pcm).all(|(a, b)| (a - b).abs() < 1e-3));
        }
        std::fs::write(&f, b"RIFF\0\0\0\0WAVEfmt \xff\xff\xff\xff").unwrap();
        assert!(read(&f).is_err());
        std::fs::remove_file(f).unwrap();
    }

    #[test]
    fn resampling_live_is_the_same() {
        for rate in [16000, 44100, 48000, 8000, 96000] {
            let x: Vec<f32> = (0..rate).map(|i| (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5).collect();
            let whole = mono(&x, 1, rate);
            let mut r = Resampler::new(rate);
            let mut live = Vec::new();
            for c in x.chunks(rate as usize / 37) {
                live.extend(r.push(c, false));
            }
            live.extend(r.push(&[], true));
            assert!(live.len().abs_diff(whole.len()) <= 1, "{rate}: {} {}", live.len(), whole.len());
            let worst = live.iter().zip(&whole).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 2e-3, "{rate}: {worst}");
        }
    }
}
