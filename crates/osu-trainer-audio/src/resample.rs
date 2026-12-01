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

    // Désentrelace
    let planar: Vec<Vec<f32>> =
        (0..ch).map(|c| audio.samples.iter().skip(c).step_by(ch).copied().collect()).collect();
    let mut out: Vec<Vec<f32>> = vec![Vec::with_capacity(target_frames + CHUNK); ch];

    let mut pos = 0;
    while pos + CHUNK <= frames {
        let block: Vec<&[f32]> = planar.iter().map(|p| &p[pos..pos + CHUNK]).collect();
        let res = rs.process(&block, None).map_err(|e| err(&e))?;
        out.iter_mut().zip(res).for_each(|(o, r)| o.extend(r));
        pos += CHUNK;
    }
    // Reste + vidage du filtre (on pousse des zéros jusqu'à avoir assez d'échantillons).
    let rest: Vec<&[f32]> = planar.iter().map(|p| &p[pos..]).collect();
    let res = rs.process_partial(Some(&rest), None).map_err(|e| err(&e))?;
    out.iter_mut().zip(res).for_each(|(o, r)| o.extend(r));
    while out[0].len() < target_frames {
        let res = rs.process_partial::<&[f32]>(None, None).map_err(|e| err(&e))?;
        if res[0].is_empty() {
            break;
        }
        out.iter_mut().zip(res).for_each(|(o, r)| o.extend(r));
    }

    // Réentrelace.
    let mut samples = Vec::with_capacity(target_frames * ch);
    for i in 0..target_frames {
        for o in &out {
            samples.push(o.get(i).copied().unwrap_or(0.0));
        }
    }
    Ok(Audio { sample_rate: audio.sample_rate, channels: ch, samples })
}
