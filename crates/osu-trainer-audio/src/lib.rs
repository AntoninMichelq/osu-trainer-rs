//! Audio d'osu-trainer : décodage (mp3/ogg/wav/flac), changement de vitesse avec ou
//! sans changement de pitch, puis export en mp3. Tout est en Rust (+ LAME compilé
//! et Signalsmith Stretch compilés dans l'exe), sans ffmpeg ni soundstretch.

mod decode;
mod encode;
mod resample;
mod stretch;

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use thiserror::Error;

use decode::AudioReader;
use encode::Mp3Writer;
use resample::PitchStream;
use stretch::TempoStream;

pub use decode::decode_file;
pub use encode::{encode_mp3, Mp3Quality};
pub use resample::change_speed_with_pitch;
pub use stretch::change_tempo_keep_pitch;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("unsupported audio format: {0}")]
    Unsupported(String),
    #[error("decoding error: {0}")]
    Decode(String),
    #[error("mp3 encoding error: {0}")]
    Encode(String),
    #[error("resampling error: {0}")]
    Resample(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}

/// Audio PCM en mémoire, échantillons `f32` entrelacés (1 ou 2 canaux).
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub sample_rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    pub fn duration_secs(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64
    }

    /// Change la vitesse : `rate` = 1.5 joue 1.5× plus vite (comme DT).
    pub fn change_speed(&self, rate: f64, change_pitch: bool) -> Result<Audio, AudioError> {
        if (rate - 1.0).abs() < 1e-9 {
            return Ok(self.clone());
        }
        if change_pitch {
            change_speed_with_pitch(self, rate)
        } else {
            Ok(change_tempo_keep_pitch(self, rate))
        }
    }
}

/// Options de conversion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConvertOptions {
    pub rate: f64,
    pub change_pitch: bool,
    pub quality: Mp3Quality,
}

/// Changement de vitesse en flux.
enum SpeedStream {
    Unchanged,
    Pitch(Box<PitchStream>),
    Tempo(Box<TempoStream>),
}

impl SpeedStream {
    fn new(sample_rate: u32, channels: usize, opts: &ConvertOptions) -> Result<Self, AudioError> {
        Ok(if (opts.rate - 1.0).abs() < 1e-9 {
            Self::Unchanged
        } else if opts.change_pitch {
            Self::Pitch(Box::new(PitchStream::new(channels, opts.rate)?))
        } else {
            Self::Tempo(Box::new(TempoStream::new(sample_rate, channels, opts.rate)))
        })
    }

    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), AudioError> {
        match self {
            Self::Unchanged => out.extend_from_slice(input),
            Self::Pitch(s) => s.push(input, out)?,
            Self::Tempo(s) => s.push(input, out),
        }
        Ok(())
    }

    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), AudioError> {
        match self {
            Self::Unchanged => {}
            Self::Pitch(s) => s.finish(out)?,
            Self::Tempo(s) => s.finish(out),
        }
        Ok(())
    }
}

/// Lit `input`, change sa vitesse et l'écrit en mp3 dans `output`.
///
/// Tout se fait en flux : la mémoire utilisée ne dépend pas de la durée de la chanson.
pub fn convert_file(input: &Path, output: &Path, opts: &ConvertOptions) -> Result<(), AudioError> {
    // Écrit dans un fichier temporaire puis renomme, pour ne jamais laisser un mp3 à moitié écrit.
    let tmp = output.with_extension("mp3.part");
    let res = convert_to(input, &tmp, opts).and_then(|()| Ok(std::fs::rename(&tmp, output)?));
    if res.is_err() {
        std::fs::remove_file(&tmp).ok();
    }
    res
}

fn convert_to(input: &Path, output: &Path, opts: &ConvertOptions) -> Result<(), AudioError> {
    let mut reader = AudioReader::open(input)?;
    let mut block = Vec::new();
    let mut more = reader.next_block(&mut block)?;
    // Connus seulement une fois le premier bloc décodé.
    let (sample_rate, channels) = reader.spec();
    let mut speed = SpeedStream::new(sample_rate, channels, opts)?;
    let file = BufWriter::with_capacity(1 << 16, File::create(output)?);
    let mut mp3 = Mp3Writer::new(file, sample_rate, channels, opts.quality)?;

    let mut out = Vec::new();
    while more {
        speed.push(&block, &mut out)?;
        mp3.write(&out)?;
        out.clear();
        more = reader.next_block(&mut block)?;
    }
    speed.finish(&mut out)?;
    mp3.write(&out)?;
    mp3.finish()?;
    Ok(())
}
