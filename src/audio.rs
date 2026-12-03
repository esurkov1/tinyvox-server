//! Any audio or video file in memory -> mono 16 kHz f32, in-process (symphonia, pure Rust; no ffmpeg).

use std::f64::consts::PI;
use std::io::Cursor;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Any supported audio/video file -> mono 16 kHz f32 samples in [-1, 1]. Video files: the first audio track only.
/// The input is seekable, so MP4 with its index (`moov`) at the end works. Bad packets are skipped like players do.
pub fn decode(input: &[u8]) -> Result<Vec<f32>, String> {
    let mss = MediaSourceStream::new(Box::new(Cursor::new(input)), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&Hint::new(), mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| match e {
            Error::Unsupported(_) => "unsupported format: not a known audio or video file".to_string(),
            e => format!("could not read the file: {e}"),
        })?;
    let track = format.default_track(TrackType::Audio).ok_or("no audio track in the file")?;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("no audio track in the file")?;
    let id = track.id;

    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
    let mut decoder = codecs
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| format!("unsupported audio codec: {e}"))?;

    let mut out = Vec::new();
    let (mut resampler, mut frames, mut last_err) = (None, Vec::new(), None);
    // A broken container ends the stream; what was decoded so far still counts.
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != id {
            continue;
        }
        let buf = match decoder.decode(&packet) {
            Ok(b) => b,
            Err(Error::DecodeError(e)) => {
                last_err = Some(e);
                continue;
            }
            Err(e) => {
                last_err = last_err.or(Some("decoder failed"));
                eprintln!("tinyvox-server: audio decoder stopped: {e}");
                break;
            }
        };
        let ch = buf.spec().channels().count().max(1);
        buf.copy_to_vec_interleaved::<f32>(&mut frames);
        let mono: Vec<f32> = frames.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
        out.extend(resampler.get_or_insert_with(|| Resampler::new(buf.spec().rate())).process(&mono));
    }
    if out.is_empty() {
        return Err(match last_err {
            Some(e) => format!("could not decode the audio: {e}"),
            None => "file has no audio".to_string(),
        });
    }
    for s in &mut out {
        *s = s.clamp(-1.0, 1.0);
    }
    Ok(out)
}

/// Streaming windowed-sinc resampler to 16 kHz, low-passed so 44.1/48 kHz input does not alias. Polyphase: the
/// rates' ratio is exact (48 kHz -> 16 kHz: 1 phase, 44.1 kHz: 160), each phase's taps are computed once, and an output
/// sample is one dot product.
struct Resampler {
    up: usize,
    down: usize,
    taps: Vec<f32>, // `up` phases x TAPS
    at: usize,      // (next output) x down, in units of 1/up of an input sample, from buf[0]
    buf: Vec<f32>,  // input, after TAPS/2 - 1 samples of leading silence
}

const TAPS: usize = 32;

impl Resampler {
    fn new(rate: u32) -> Resampler {
        let (rate, to) = (rate as usize, tinyasr::SAMPLE_RATE as usize);
        let g = gcd(rate, to);
        let (up, down) = (to / g, rate / g);
        let cut = (0.95 * to as f64 / rate as f64).min(1.0);
        let half = (TAPS / 2) as f64;
        let mut taps = Vec::with_capacity(up * TAPS);
        for p in 0..up {
            let frac = p as f64 / up as f64;
            let w: Vec<f64> = (0..TAPS)
                .map(|k| {
                    let d = k as f64 - (half - 1.0) - frac;
                    let a = PI * d * cut;
                    let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                    sinc * (0.5 + 0.5 * (PI * d / half).cos())
                })
                .collect();
            let sum: f64 = w.iter().sum();
            taps.extend(w.iter().map(|x| (x / sum) as f32));
        }
        Resampler { up, down, taps, at: 0, buf: vec![0.0; TAPS / 2 - 1] }
    }

    fn process(&mut self, x: &[f32]) -> Vec<f32> {
        if self.up == self.down {
            return x.to_vec();
        }
        self.buf.extend_from_slice(x);
        let mut out = Vec::with_capacity(x.len() * self.up / self.down + 1);
        loop {
            let (c, p) = (self.at / self.up, self.at % self.up);
            if c + TAPS > self.buf.len() {
                break;
            }
            let w = &self.taps[p * TAPS..(p + 1) * TAPS];
            out.push(self.buf[c..c + TAPS].iter().zip(w).map(|(s, w)| s * w).sum());
            self.at += self.down;
        }
        let drop = self.at / self.up;
        self.buf.drain(..drop);
        self.at -= drop * self.up;
        out
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}
