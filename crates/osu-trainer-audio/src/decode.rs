//! Décodage avec symphonia.

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::{Audio, AudioError};

/// Lecture d'un fichier audio bloc par bloc, sans jamais charger toute la chanson.
/// Les fichiers à plus de 2 canaux sont ramenés en stéréo.
pub(crate) struct AudioReader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    buf: Option<SampleBuffer<f32>>,
    /// Durée annoncée par le fichier, si connue.
    expected_frames: Option<u64>,
    /// Canaux en sortie (1 ou 2), fixés par le premier bloc.
    channels: usize,
    sample_rate: u32,
}

impl AudioReader {
    pub fn open(path: &Path) -> Result<Self, AudioError> {
        let file = File::open(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        // `enable_gapless` retire le délai d'encodeur des mp3 qui ont un tag LAME,
        // pour que le son reste calé sur les timings de la map.
        let fmt_opts = FormatOptions { enable_gapless: true, ..Default::default() };
        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &fmt_opts, &MetadataOptions::default())
            .map_err(|e| AudioError::Unsupported(format!("{}: {e}", path.display())))?;
        let format = probed.format;

        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| AudioError::Unsupported("no audio track".into()))?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| AudioError::Unsupported(e.to_string()))?;
        let (track_id, expected_frames) = (track.id, track.codec_params.n_frames);
        Ok(Self { format, decoder, track_id, buf: None, expected_frames, channels: 0, sample_rate: 0 })
    }

    /// Fréquence et nombre de canaux. Valables après le premier `next_block`.
    pub fn spec(&self) -> (u32, usize) {
        (self.sample_rate, self.channels)
    }

    /// Remplace `out` par le bloc suivant (échantillons entrelacés). `false` à la fin du fichier.
    pub fn next_block(&mut self, out: &mut Vec<f32>) -> Result<bool, AudioError> {
        out.clear();
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(SymError::ResetRequired) => break,
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(d) => d,
                // Une trame corrompue ne doit pas tout faire échouer.
                Err(SymError::DecodeError(_)) => continue,
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };
            let spec = *decoded.spec();
            let src_channels = spec.channels.count();
            if self.channels == 0 {
                self.channels = src_channels.min(2);
                self.sample_rate = spec.rate;
            }
            let needed = decoded.capacity();
            if self.buf.as_ref().is_none_or(|b| b.capacity() < needed * src_channels) {
                self.buf = Some(SampleBuffer::new(needed as u64, spec));
            }
            let b = self.buf.as_mut().unwrap();
            b.copy_interleaved_ref(decoded);
            append_remixed(out, b.samples(), src_channels, self.channels);
            return Ok(true);
        }
        if self.channels == 0 {
            return Err(AudioError::Decode("the file contains no audio".into()));
        }
        Ok(false)
    }
}

/// Décode un fichier audio entier.
pub fn decode_file(path: &Path) -> Result<Audio, AudioError> {
    let mut reader = AudioReader::open(path)?;
    let mut block = Vec::new();
    let mut samples = Vec::new();
    while reader.next_block(&mut block)? {
        if samples.is_empty() {
            // Reserve the whole song up front when the length is known, so the buffer
            // doesn't double (and briefly need 2x the memory) while growing.
            let expected = reader.expected_frames.unwrap_or(0) as usize * reader.channels;
            samples.reserve(expected.min(1 << 28));
        }
        samples.extend_from_slice(&block);
    }
    let (sample_rate, channels) = reader.spec();
    Ok(Audio { sample_rate, channels, samples })
}

/// Ajoute `samples` (`from` canaux) à `out` (`to` canaux, 1 ou 2).
fn append_remixed(out: &mut Vec<f32>, samples: &[f32], from: usize, to: usize) {
    if from == to {
        out.extend_from_slice(samples);
        return;
    }
    if to == 1 {
        out.extend(samples.chunks_exact(from).map(|f| f.iter().sum::<f32>() / from as f32));
        return;
    }
    if from == 1 {
        out.extend(samples.iter().flat_map(|s| [*s, *s]));
        return;
    }
    // Plus de 2 canaux : canaux pairs à gauche, impairs à droite.
    for frame in samples.chunks_exact(from) {
        let (mut l, mut r) = (0.0, 0.0);
        for (i, s) in frame.iter().enumerate() {
            if i % 2 == 0 { l += s } else { r += s }
        }
        let n = (from as f32 / 2.0).max(1.0);
        out.push(l / n);
        out.push(r / n);
    }
}
