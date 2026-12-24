//! Export mp3 avec LAME (compilé dans l'exe).

use std::io::{Cursor, Seek, SeekFrom, Write};

use mp3lame_encoder::{max_required_buffer_size, Bitrate, Builder, Encoder, FlushGap, InterleavedPcm, MonoPcm, Quality};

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

/// Encodeur mp3 en flux : l'mp3 est écrit au fur et à mesure dans `W`.
pub(crate) struct Mp3Writer<W> {
    enc: Encoder,
    writer: W,
    channels: usize,
    written: usize,
    clamped: Vec<f32>,
    mp3: Vec<u8>,
}

fn err(e: impl std::fmt::Display) -> AudioError {
    AudioError::Encode(e.to_string())
}

impl<W: Write + Seek> Mp3Writer<W> {
    pub fn new(writer: W, sample_rate: u32, channels: usize, quality: Mp3Quality) -> Result<Self, AudioError> {
        let (bitrate, algo) = match quality {
            Mp3Quality::Normal => (Bitrate::Kbps192, Quality::Good),
            Mp3Quality::High => (Bitrate::Kbps320, Quality::NearBest),
        };
        let mut b = Builder::new().ok_or_else(|| err("out of memory"))?;
        b.set_num_channels(channels as u8).map_err(err)?;
        b.set_sample_rate(sample_rate).map_err(err)?;
        b.set_brate(bitrate).map_err(err)?;
        b.set_quality(algo).map_err(err)?;
        b.set_to_write_vbr_tag(true).map_err(err)?;
        let enc = b.build().map_err(err)?;
        Ok(Self { enc, writer, channels, written: 0, clamped: Vec::new(), mp3: Vec::new() })
    }

    pub fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        // LAME expects samples between -1 and 1. Work in small reusable buffers
        // instead of copying the whole song.
        const CHUNK_FRAMES: usize = 1152 * 8;
        for chunk in samples.chunks(CHUNK_FRAMES * self.channels) {
            self.clamped.clear();
            self.clamped.extend(chunk.iter().map(|s| s.clamp(-1.0, 1.0)));
            self.mp3.reserve(max_required_buffer_size(self.clamped.len()));
            if self.channels == 1 {
                self.enc.encode_to_vec(MonoPcm(&self.clamped[..]), &mut self.mp3).map_err(err)?;
            } else {
                self.enc.encode_to_vec(InterleavedPcm(&self.clamped[..]), &mut self.mp3).map_err(err)?;
            }
            self.write_out()?;
        }
        Ok(())
    }

    /// Termine l'mp3. Un tag LAME est écrit en tête de fichier : il indique au
    /// lecteur le délai ajouté par l'encodeur, pour que le son reste calé sur la map.
    pub fn finish(mut self) -> Result<W, AudioError> {
        self.mp3.reserve(7200);
        self.enc.flush_to_vec::<FlushGap>(&mut self.mp3).map_err(err)?;
        self.write_out()?;

        // Remplace la trame vide réservée au début par le vrai tag LAME.
        let mut tag = Vec::with_capacity(self.enc.lame_tag_size());
        if self.enc.lame_tag_encode_to_vec(&mut tag).is_some() && tag.len() <= self.written {
            self.writer.seek(SeekFrom::Start(0))?;
            self.writer.write_all(&tag)?;
        }
        self.writer.flush()?;
        Ok(self.writer)
    }

    fn write_out(&mut self) -> Result<(), AudioError> {
        self.writer.write_all(&self.mp3)?;
        self.written += self.mp3.len();
        self.mp3.clear();
        Ok(())
    }
}

/// Encode en mp3 un audio déjà en mémoire.
pub fn encode_mp3(audio: &Audio, quality: Mp3Quality) -> Result<Vec<u8>, AudioError> {
    let mut w = Mp3Writer::new(Cursor::new(Vec::new()), audio.sample_rate, audio.channels, quality)?;
    w.write(&audio.samples)?;
    Ok(w.finish()?.into_inner())
}
