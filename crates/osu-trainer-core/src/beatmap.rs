//! Modèle « sans perte » d'un fichier `.osu`.

use std::path::Path;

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
    pub lines: Vec<String>,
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
        let mut lines: Vec<&str> = text.split('\n').collect();
        if trailing_newline {
            lines.pop();
        }
        for raw in lines {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() > 2 {
                sections.push(Section {
                    name: trimmed[1..trimmed.len() - 1].to_string(),
                    lines: Vec::new(),
                });
            } else if let Some(section) = sections.last_mut() {
                section.lines.push(line.to_string());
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
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        let mut all: Vec<String> = self.header.clone();
        for s in &self.sections {
            all.push(format!("[{}]", s.name));
            all.extend(s.lines.iter().cloned());
        }
        out.push_str(&all.join(self.line_ending));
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
            .map(|l| l.as_str())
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
            self.sections.push(Section { name: section.to_string(), lines: vec![String::new()] });
        }
        let s = self.section_mut(section).unwrap();
        for line in s.lines.iter_mut() {
            if let Some((k, _)) = split_key_value(line) {
                if k == key {
                    let sep = if line[k.len()..].starts_with(": ") { ": " } else { ":" };
                    *line = format!("{key}{sep}{value}");
                    return;
                }
            }
        }
        let sep = if matches!(section, "Metadata" | "Difficulty") { ":" } else { ": " };
        // Insère après la dernière ligne non vide pour garder la ligne vide de fin.
        let pos = s.lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |p| p + 1);
        s.lines.insert(pos, format!("{key}{sep}{value}"));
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
        let last = self.hit_objects().iter().map(|h| h.end_time.unwrap_or(h.time)).fold(0.0, f64::max);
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
