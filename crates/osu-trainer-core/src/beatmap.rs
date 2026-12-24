//! Modèle « sans perte » d'un fichier `.osu`.

use std::path::Path;
use std::sync::Arc;

use thiserror::Error;

use crate::objects::{BpmInfo, HitObject, TimingPoint};

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("invalid .osu file: {0}")]
    BadFormat(String),
    #[error("read error: {0}")]
    Io(#[from] std::io::Error),
}

/// Une section `[Nom]` et ses lignes brutes (sans la ligne d'en-tête).
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub name: String,
    pub lines: Lines,
}

/// Lignes d'une section, dans un seul bloc de texte (chaque ligne finit par `\n`).
///
/// Une map avec un gros storyboard a des centaines de milliers de lignes : une
/// `String` par ligne coûterait plus de deux fois la taille du fichier. Cloner ne
/// copie rien, le texte n'est dupliqué que quand on le modifie.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lines(Arc<String>);

impl Lines {
    pub fn iter(&self) -> impl Iterator<Item = &str> + Clone {
        self.0.split_terminator('\n')
    }

    fn push(&mut self, line: &str) {
        let text = Arc::make_mut(&mut self.0);
        text.push_str(line);
        text.push('\n');
    }

    /// Réécrit toutes les lignes : `f` ajoute la nouvelle version de la ligne au texte.
    pub(crate) fn rewrite(&mut self, mut f: impl FnMut(&str, &mut String)) {
        let mut text = String::with_capacity(self.0.len());
        for line in self.iter() {
            f(line, &mut text);
            text.push('\n');
        }
        self.0 = Arc::new(text);
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.0 = Arc::new(self.iter().filter(|l| keep(l)).flat_map(|l| [l, "\n"]).collect());
    }
}

/// Mode de jeu (`Mode:` dans `[General]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Osu,
    Taiko,
    Catch,
    Mania,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Beatmap {
    /// Le fichier commençait par un BOM UTF-8.
    bom: bool,
    /// `"\r\n"` ou `"\n"`, repris du fichier d'origine.
    line_ending: &'static str,
    /// Lignes avant la première section (dont `osu file format vXX`).
    pub header: Vec<String>,
    pub sections: Vec<Section>,
    /// Le fichier se terminait par un saut de ligne.
    trailing_newline: bool,
}

impl Beatmap {
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, ParseError> {
        let bytes = std::fs::read(path)?;
        Self::parse(&String::from_utf8_lossy(&bytes))
    }

    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let (bom, text) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let line_ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let trailing_newline = text.ends_with('\n');

        let mut header = Vec::new();
        let mut sections: Vec<Section> = Vec::new();
        // Sans le dernier saut de ligne, qui n'ouvre pas de nouvelle ligne.
        for raw in text.strip_suffix('\n').unwrap_or(text).split('\n') {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() > 2 {
                sections.push(Section {
                    name: trimmed[1..trimmed.len() - 1].to_string(),
                    lines: Lines::default(),
                });
            } else if let Some(section) = sections.last_mut() {
                section.lines.push(line);
            } else {
                header.push(line.to_string());
            }
        }

        if !header.iter().any(|l| l.trim().starts_with("osu file format")) {
            return Err(ParseError::BadFormat(
                "missing \"osu file format\" header".into(),
            ));
        }
        Ok(Self { bom, line_ending, header, sections, trailing_newline })
    }

    /// Réécrit le fichier. Sans modification, le texte est identique à l'original.
    pub fn to_osu_string(&self) -> String {
        self.to_text(|_, _| true)
    }

    /// Texte de la map sans le storyboard, pour le calcul des étoiles : dans
    /// `[Events]`, seules les pauses y comptent.
    pub(crate) fn to_text_without_storyboard(&self) -> String {
        self.to_text(|section, line| {
            section != "Events" || matches!(line.split(',').next(), Some("2" | "Break"))
        })
    }

    fn to_text(&self, keep: impl Fn(&str, &str) -> bool) -> String {
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        let mut first = true;
        let mut push = |parts: &[&str]| {
            if !std::mem::take(&mut first) {
                out.push_str(self.line_ending);
            }
            parts.iter().for_each(|p| out.push_str(p));
        };
        for l in &self.header {
            push(&[l]);
        }
        for s in &self.sections {
            push(&["[", &s.name, "]"]);
            for l in s.lines.iter().filter(|l| keep(&s.name, l)) {
                push(&[l]);
            }
        }
        if self.trailing_newline {
            out.push_str(self.line_ending);
        }
        out
    }

    pub fn write_to(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::write(path, self.to_osu_string())
    }

    // ---------- sections ----------

    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name == name)
    }

    pub fn section_mut(&mut self, name: &str) -> Option<&mut Section> {
        self.sections.iter_mut().find(|s| s.name == name)
    }

    /// Lignes « utiles » d'une section (ni vides ni commentaires `//`).
    pub fn data_lines(&self, name: &str) -> impl Iterator<Item = &str> {
        self.section(name)
            .into_iter()
            .flat_map(|s| s.lines.iter())
            .filter(|l| is_data_line(l))
    }

    // ---------- clé: valeur ----------

    /// Lit `Clé: valeur` (ou `Clé:valeur`) dans une section.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.section(section)?
            .lines
            .iter()
            .find_map(|l| split_key_value(l).filter(|(k, _)| *k == key).map(|(_, v)| v))
    }

    pub fn get_f64(&self, section: &str, key: &str) -> Option<f64> {
        self.get(section, key)?.trim().parse().ok()
    }

    /// Écrit `Clé: valeur` (ou `Clé:valeur` pour `[Metadata]` et `[Difficulty]`,
    /// comme osu!). Crée la section et/ou la clé si besoin, en gardant la
    /// position et le style de la ligne existante.
    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        if self.section(section).is_none() {
            let mut lines = Lines::default();
            lines.push("");
            self.sections.push(Section { name: section.to_string(), lines });
        }
        let s = self.section_mut(section).unwrap();
        let has_key = |l: &str| split_key_value(l).is_some_and(|(k, _)| k == key);
        let existing = s.lines.iter().position(has_key);
        // Sinon, insère après la dernière ligne non vide pour garder la ligne vide de fin.
        let insert_at = s.lines.iter().enumerate().filter(|(_, l)| !l.trim().is_empty()).last().map_or(0, |(i, _)| i + 1);
        let default_sep = if matches!(section, "Metadata" | "Difficulty") { ":" } else { ": " };

        let mut lines = Lines::default();
        for (i, line) in s.lines.iter().enumerate() {
            if existing == Some(i) {
                let sep = if line[key.len()..].starts_with(": ") { ": " } else { ":" };
                lines.push(&format!("{key}{sep}{value}"));
                continue;
            }
            if existing.is_none() && insert_at == i {
                lines.push(&format!("{key}{default_sep}{value}"));
            }
            lines.push(line);
        }
        if existing.is_none() && insert_at == s.lines.iter().count() {
            lines.push(&format!("{key}{default_sep}{value}"));
        }
        s.lines = lines;
    }

    // ---------- accès pratiques ----------

    pub fn mode(&self) -> GameMode {
        match self.get("General", "Mode").map(str::trim) {
            Some("1") => GameMode::Taiko,
            Some("2") => GameMode::Catch,
            Some("3") => GameMode::Mania,
            _ => GameMode::Osu,
        }
    }

    pub fn audio_filename(&self) -> Option<&str> {
        self.get("General", "AudioFilename").map(str::trim)
    }

    /// Background image file (from `[Events]`: `0,0,"bg.jpg",0,0`).
    pub fn background_filename(&self) -> Option<String> {
        self.data_lines("Events").find_map(|l| {
            let f: Vec<&str> = l.splitn(4, ',').collect();
            if f.len() >= 3 && f[0].trim() == "0" && f[1].trim() == "0" {
                let name = f[2].trim().trim_matches('"').to_string();
                (!name.is_empty()).then_some(name)
            } else {
                None
            }
        })
    }

    pub fn hp(&self) -> f64 {
        self.get_f64("Difficulty", "HPDrainRate").unwrap_or(5.0)
    }

    pub fn cs(&self) -> f64 {
        self.get_f64("Difficulty", "CircleSize").unwrap_or(5.0)
    }

    pub fn od(&self) -> f64 {
        self.get_f64("Difficulty", "OverallDifficulty").unwrap_or(5.0)
    }

    /// Les très vieilles maps n'ont pas d'`ApproachRate` : osu! utilise alors l'OD.
    pub fn ar(&self) -> f64 {
        self.get_f64("Difficulty", "ApproachRate").unwrap_or_else(|| self.od())
    }

    pub fn timing_points(&self) -> Vec<TimingPoint> {
        self.data_lines("TimingPoints").filter_map(TimingPoint::parse).collect()
    }

    pub fn hit_objects(&self) -> Vec<HitObject> {
        self.data_lines("HitObjects").filter_map(HitObject::parse).collect()
    }

    pub fn bpm_info(&self) -> Option<BpmInfo> {
        let last = self.data_lines("HitObjects").filter_map(HitObject::parse).map(|h| h.end_time.unwrap_or(h.time)).fold(0.0, f64::max);
        BpmInfo::compute(&self.timing_points(), last)
    }
}

pub(crate) fn is_data_line(l: &str) -> bool {
    let t = l.trim();
    !t.is_empty() && !t.starts_with("//")
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    if line.trim_start().starts_with("//") {
        return None;
    }
    let (k, v) = line.split_once(':')?;
    if k.is_empty() || k.contains(',') || k.starts_with(char::is_whitespace) {
        return None;
    }
    Some((k.trim_end(), v.strip_prefix(' ').unwrap_or(v)))
}
