//! Cœur d'osu-trainer en Rust : lecture, modification et écriture des fichiers `.osu`.
//!
//! Le fichier est gardé ligne par ligne : seules les valeurs modifiées sont
//! réécrites, tout le reste (couleurs, storyboard inconnu, commentaires...) est
//! recopié tel quel.

pub mod beatmap;
pub mod difficulty;
pub mod format;
pub mod naming;
pub mod objects;
pub mod stars;
pub mod transform;

pub use beatmap::{Beatmap, ParseError};
pub use objects::{BpmInfo, HitObjectKind, TimingPoint};
pub use stars::StarRating;
pub use transform::{DifficultyValues, EditSettings, EditedBeatmap};
