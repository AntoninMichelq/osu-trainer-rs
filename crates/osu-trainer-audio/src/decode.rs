//! Décodage avec symphonia.

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::{Audio, AudioError};

/// Décode un fichier audio entier. Les fichiers à plus de 2 canaux sont ramenés en stéréo.
pub fn decode_file(path: &Path) -> Result<Audio, AudioError> {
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
    let mut format = probed.format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| AudioError::Unsupported("no audio track".into()))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| AudioError::Unsupported(e.to_string()))?;

    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let mut src_channels = 0usize;
    // Reserve the whole song up front when the length is known, so the buffer
    // doesn't double (and briefly need 2x the memory) while growing.
    let expected = track.codec_params.n_frames.unwrap_or(0) as usize * track.codec_params.channels.map_or(2, |c| c.count().min(2));
    let mut out: Vec<f32> = Vec::with_capacity(expected.min(1 << 28));
    let mut buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(AudioError::Decode(e.to_string())),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // Une trame corrompue ne doit pas tout faire échouer.
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(AudioError::Decode(e.to_string())),
        };
        let spec = *decoded.spec();
        sample_rate = spec.rate;
        src_channels = spec.channels.count();
        let needed = decoded.capacity();
        if buf.as_ref().is_none_or(|b| b.capacity() < needed * src_channels) {
            buf = Some(SampleBuffer::new(needed as u64, spec));
        }
        let b = buf.as_mut().unwrap();
        b.copy_interleaved_ref(decoded);
        append_downmixed(&mut out, b.samples(), src_channels);
    }

    if src_channels == 0 {
        return Err(AudioError::Decode("the file contains no audio".into()));
    }
    Ok(Audio { sample_rate, channels: src_channels.min(2), samples: out })
}

fn append_downmixed(out: &mut Vec<f32>, samples: &[f32], channels: usize) {
    if channels <= 2 {
        out.extend_from_slice(samples);
        return;
    }
    // Plus de 2 canaux : canaux pairs à gauche, impairs à droite.
    for frame in samples.chunks_exact(channels) {
        let (mut l, mut r) = (0.0, 0.0);
        for (i, s) in frame.iter().enumerate() {
            if i % 2 == 0 { l += s } else { r += s }
        }
        let n = (channels as f32 / 2.0).max(1.0);
        out.push(l / n);
        out.push(r / n);
    }
}
