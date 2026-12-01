//! Export mp3 avec LAME (compilé dans l'exe).

use mp3lame_encoder::{max_required_buffer_size, Bitrate, Builder, FlushGap, InterleavedPcm, MonoPcm, Quality};

use crate::{Audio, AudioError};

/// Qualité de l'mp3 généré (option « High quality mp3 » de l'original).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mp3Quality {
    /// 192 kbps, encodage rapide.
    #[default]
    Normal,
    /// 320 kbps, encodage plus soigné (plus lent).
    High,
}

/// Encode en mp3. Un tag LAME est écrit en tête de fichier : il indique au
/// lecteur le délai ajouté par l'encodeur, pour que le son reste calé sur la map.
pub fn encode_mp3(audio: &Audio, quality: Mp3Quality) -> Result<Vec<u8>, AudioError> {
    let err = |e: &dyn std::fmt::Display| AudioError::Encode(e.to_string());
    let (bitrate, algo) = match quality {
        Mp3Quality::Normal => (Bitrate::Kbps192, Quality::Good),
        Mp3Quality::High => (Bitrate::Kbps320, Quality::NearBest),
    };
    let mut b = Builder::new().ok_or_else(|| AudioError::Encode("out of memory".into()))?;
    b.set_num_channels(audio.channels as u8).map_err(|e| err(&e))?;
    b.set_sample_rate(audio.sample_rate).map_err(|e| err(&e))?;
    b.set_brate(bitrate).map_err(|e| err(&e))?;
    b.set_quality(algo).map_err(|e| err(&e))?;
    b.set_to_write_vbr_tag(true).map_err(|e| err(&e))?;
    let mut enc = b.build().map_err(|e| err(&e))?;

    // LAME attend des échantillons entre -1 et 1.
    let samples: Vec<f32> = audio.samples.iter().map(|s| s.clamp(-1.0, 1.0)).collect();
    let mut out = Vec::new();
    const CHUNK_FRAMES: usize = 1152 * 64;
    for chunk in samples.chunks(CHUNK_FRAMES * audio.channels) {
        out.reserve(max_required_buffer_size(chunk.len()));
        if audio.channels == 1 {
            enc.encode_to_vec(MonoPcm(chunk), &mut out).map_err(|e| err(&e))?;
        } else {
            enc.encode_to_vec(InterleavedPcm(chunk), &mut out).map_err(|e| err(&e))?;
        }
    }
    out.reserve(7200);
    enc.flush_to_vec::<FlushGap>(&mut out).map_err(|e| err(&e))?;

    // Remplace la trame vide réservée au début par le vrai tag LAME.
    let mut tag = Vec::with_capacity(enc.lame_tag_size());
    if enc.lame_tag_encode_to_vec(&mut tag).is_some() && tag.len() <= out.len() {
        out[..tag.len()].copy_from_slice(&tag);
    }
    Ok(out)
}
