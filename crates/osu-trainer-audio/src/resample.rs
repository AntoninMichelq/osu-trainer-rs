//! Changement de vitesse **avec** changement de pitch (comme NC/DT avec « Change pitch »).
//! On rééchantillonne le signal en gardant la même fréquence d'échantillonnage.

use rubato::{Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction};

use crate::{Audio, AudioError};

const CHUNK: usize = 4096;

fn err(e: impl std::fmt::Display) -> AudioError {
    AudioError::Resample(e.to_string())
}

/// Rééchantillonnage en flux, `CHUNK` frames à la fois.
pub(crate) struct PitchStream {
    rs: SincFixedIn<f32>,
    channels: usize,
    rate: f64,
    /// Entrée pas encore traitée (entrelacée).
    pending: Vec<f32>,
    in_frames: usize,
    out_frames: usize,
    planar_in: Vec<Vec<f32>>,
    planar_out: Vec<Vec<f32>>,
}

impl PitchStream {
    pub fn new(channels: usize, rate: f64) -> Result<Self, AudioError> {
        let params = SincInterpolationParameters {
            sinc_len: 256,
            f_cutoff: 0.95,
            // Avec une table aussi fine (256), l'interpolation linéaire suffit : son
            // erreur est inaudible et elle coûte deux fois moins de CPU que la cubique.
            interpolation: SincInterpolationType::Linear,
            oversampling_factor: 256,
            window: WindowFunction::BlackmanHarris2,
        };
        // Pas de délai à retirer : rubato sort déjà un signal calé (vérifié par les tests de timing).
        let rs = SincFixedIn::<f32>::new(1.0 / rate, 1.0, params, CHUNK, channels).map_err(err)?;
        Ok(Self {
            planar_in: rs.input_buffer_allocate(false),
            planar_out: rs.output_buffer_allocate(true),
            rs,
            channels,
            rate,
            pending: Vec::new(),
            in_frames: 0,
            out_frames: 0,
        })
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), AudioError> {
        self.pending.extend_from_slice(input);
        self.in_frames += input.len() / self.channels;
        let size = CHUNK * self.channels;
        let mut used = 0;
        while self.pending.len() - used >= size {
            deinterleave(&self.pending[used..used + size], &mut self.planar_in);
            let (_, n) = self.rs.process_into_buffer(&self.planar_in, &mut self.planar_out, None).map_err(err)?;
            self.emit(n, out);
            used += size;
        }
        self.pending.drain(..used);
        Ok(())
    }

    pub fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), AudioError> {
        let target = (self.in_frames as f64 / self.rate).round() as usize;
        // Remaining frames, then flush the filter until we have enough output.
        deinterleave(&self.pending, &mut self.planar_in);
        let (_, n) = self
            .rs
            .process_partial_into_buffer(Some(&self.planar_in), &mut self.planar_out, None)
            .map_err(err)?;
        self.emit(n, out);
        while self.out_frames < target {
            let (_, n) = self
                .rs
                .process_partial_into_buffer(None::<&[Vec<f32>]>, &mut self.planar_out, None)
                .map_err(err)?;
            if n == 0 {
                break;
            }
            self.emit(n, out);
        }
        // Coupe (ou complète) pour tomber pile sur la durée voulue.
        let start = out.len() as isize - (self.out_frames * self.channels) as isize;
        let end = start + (target * self.channels) as isize;
        out.resize(end.max(0) as usize, 0.0);
        Ok(())
    }

    fn emit(&mut self, frames: usize, out: &mut Vec<f32>) {
        out.reserve(frames * self.channels);
        for i in 0..frames {
            out.extend(self.planar_out.iter().map(|c| c[i]));
        }
        self.out_frames += frames;
    }
}

fn deinterleave(samples: &[f32], planar: &mut [Vec<f32>]) {
    let ch = planar.len();
    for (c, p) in planar.iter_mut().enumerate() {
        p.clear();
        p.extend(samples.iter().skip(c).step_by(ch));
    }
}

pub fn change_speed_with_pitch(audio: &Audio, rate: f64) -> Result<Audio, AudioError> {
    let mut stream = PitchStream::new(audio.channels, rate)?;
    let mut samples = Vec::with_capacity((audio.frames() as f64 / rate).round() as usize * audio.channels);
    for chunk in audio.samples.chunks(CHUNK * audio.channels) {
        stream.push(chunk, &mut samples)?;
    }
    stream.finish(&mut samples)?;
    Ok(Audio { sample_rate: audio.sample_rate, channels: audio.channels, samples })
}
