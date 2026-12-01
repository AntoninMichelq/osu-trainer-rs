//! Audio d'osu-trainer : décodage (mp3/ogg/wav/flac), changement de vitesse avec ou
//! sans changement de pitch, puis export en mp3. Tout est en Rust (+ LAME compilé
//! et Signalsmith Stretch compilés dans l'exe), sans ffmpeg ni soundstretch.

mod decode;
mod encode;
mod resample;
mod stretch;

use std::path::Path;

use thiserror::Error;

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

/// Lit `input`, change sa vitesse et l'écrit en mp3 dans `output`.
pub fn convert_file(input: &Path, output: &Path, opts: &ConvertOptions) -> Result<(), AudioError> {
    let audio = decode_file(input)?;
    let changed = audio.change_speed(opts.rate, opts.change_pitch)?;
    drop(audio); // free the original samples before encoding
    let mp3 = encode_mp3(&changed, opts.quality)?;
    drop(changed);
    // Écrit dans un fichier temporaire puis renomme, pour ne jamais laisser un mp3 à moitié écrit.
    let tmp = output.with_extension("mp3.part");
    std::fs::write(&tmp, mp3)?;
    std::fs::rename(&tmp, output)?;
    Ok(())
}
