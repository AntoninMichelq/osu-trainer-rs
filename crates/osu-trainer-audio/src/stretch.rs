//! Changement de vitesse **sans** changer le pitch (comme DT).
//!
//! On utilise Signalsmith Stretch (vocodeur de phase). Comparé au WSOLA de
//! SoundTouch qu'utilisait l'osu-trainer d'origine, le son est plus propre et
//! surtout le timing reste régulier : les attaques des notes arrivent toutes avec
//! le même petit décalage (quelques ms), au lieu de bouger de ±20 ms d'une note
//! à l'autre.

use crate::Audio;

/// Renvoie un audio `tempo` fois plus rapide (durée ÷ tempo), au même pitch.
pub fn change_tempo_keep_pitch(audio: &Audio, tempo: f64) -> Audio {
    let ch = audio.channels;
    let target_frames = (audio.frames() as f64 / tempo).round() as usize;
    let mut stretch = signalsmith_stretch::Stretch::preset_default(ch as u32, audio.sample_rate);
    let mut out = vec![0.0f32; target_frames * ch];
    stretch.exact(&audio.samples, &mut out);
    Audio { sample_rate: audio.sample_rate, channels: ch, samples: out }
}
