//! Changement de vitesse **avec** changement de pitch (comme NC/DT avec « Change pitch »).
//! On rééchantillonne le signal en gardant la même fréquence d'échantillonnage.

use rubato::{Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction};

use crate::{Audio, AudioError};

const CHUNK: usize = 4096;

pub fn change_speed_with_pitch(audio: &Audio, rate: f64) -> Result<Audio, AudioError> {
    let ch = audio.channels;
    let frames = audio.frames();
    let target_frames = (frames as f64 / rate).round() as usize;
    let err = |e: &dyn std::fmt::Display| AudioError::Resample(e.to_string());

    let params = SincInterpolationParameters {
        sinc_len: 256,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Cubic,
        oversampling_factor: 256,
        window: WindowFunction::BlackmanHarris2,
    };
    let mut rs = SincFixedIn::<f32>::new(1.0 / rate, 1.0, params, CHUNK, ch).map_err(|e| err(&e))?;
    // Pas de délai à retirer : rubato sort déjà un signal calé (vérifié par les tests de timing).

    // Work chunk by chunk: only CHUNK frames are deinterleaved at a time and the
    // output is interleaved straight into the final buffer (no full-size copies).
    let mut samples: Vec<f32> = Vec::with_capacity(target_frames * ch);
    let mut planar_in: Vec<Vec<f32>> = vec![Vec::with_capacity(CHUNK); ch];
    let push_out = |samples: &mut Vec<f32>, block: &[Vec<f32>]| {
        let n = block[0].len().min(target_frames.saturating_sub(samples.len() / ch));
        for i in 0..n {
            for c in block {
                samples.push(c[i]);
            }
        }
    };
    let deinterleave = |planar: &mut Vec<Vec<f32>>, from: usize, to: usize| {
        for (c, p) in planar.iter_mut().enumerate() {
            p.clear();
            p.extend(audio.samples[from * ch..to * ch].iter().skip(c).step_by(ch));
        }
    };

    let mut pos = 0;
    while pos + CHUNK <= frames {
        deinterleave(&mut planar_in, pos, pos + CHUNK);
        let res = rs.process(&planar_in, None).map_err(|e| err(&e))?;
        push_out(&mut samples, &res);
        pos += CHUNK;
    }
    // Remaining frames, then flush the filter until we have enough output.
    deinterleave(&mut planar_in, pos, frames);
    let res = rs.process_partial(Some(&planar_in), None).map_err(|e| err(&e))?;
    push_out(&mut samples, &res);
    while samples.len() / ch < target_frames {
        let res = rs.process_partial::<Vec<f32>>(None, None).map_err(|e| err(&e))?;
        if res[0].is_empty() {
            break;
        }
        push_out(&mut samples, &res);
    }
    samples.resize(target_frames * ch, 0.0);
    Ok(Audio { sample_rate: audio.sample_rate, channels: ch, samples })
}
