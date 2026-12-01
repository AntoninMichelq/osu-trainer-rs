//! Étoiles et pp avec `rosu-pp` (remplace oppai.exe de l'original).
//!
//! On calcule directement sur le texte du .osu généré : les temps sont déjà
//! accélérés, donc pas besoin de simuler un mod de vitesse, sauf DT quand la map
//! doit être jouée en DT (AR/OD > 10).

use rosu_pp::any::DifficultyAttributes;

use crate::transform::EditedBeatmap;
use crate::Beatmap;

/// Bit du mod DoubleTime.
const MOD_DT: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StarRating {
    pub stars: f64,
    /// Composantes osu!standard (0 dans les autres modes).
    pub aim: f64,
    pub speed: f64,
    /// pp pour un SS (score osu! stable).
    pub max_pp: f64,
    pub max_combo: u32,
}

impl StarRating {
    /// Calcule les étoiles d'une map, éventuellement jouée en DT.
    /// `None` si la map est illisible ou jugée suspecte (maps « troll » énormes).
    pub fn of(map: &Beatmap, with_dt: bool) -> Option<Self> {
        let bytes = map.to_osu_string().into_bytes();
        let rmap = rosu_pp::Beatmap::from_bytes(&bytes).ok()?;
        let mods = if with_dt { MOD_DT } else { 0 };
        let diff = rosu_pp::Difficulty::new().mods(mods).lazer(false).checked_calculate(&rmap).ok()?;
        let (aim, speed) = match &diff {
            DifficultyAttributes::Osu(a) => (a.aim, a.speed),
            _ => (0.0, 0.0),
        };
        let stars = diff.stars();
        let max_combo = diff.max_combo();
        let max_pp = rosu_pp::Performance::new(diff).mods(mods).lazer(false).calculate().pp();
        Some(Self { stars, aim, speed, max_pp, max_combo })
    }
}

impl EditedBeatmap {
    /// Étoiles de la nouvelle difficulté telle qu'elle sera jouée.
    pub fn star_rating(&self) -> Option<StarRating> {
        StarRating::of(&self.beatmap, self.requires_dt)
    }
}
