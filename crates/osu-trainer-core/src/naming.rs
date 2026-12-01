//! Noms de la difficulté, du fichier .osu et du fichier audio générés.

/// Formate un rate : `1.2` → `"1.2"`, `1.25` → `"1.25"`, `1.0` → `"1"`.
pub fn rate_label(rate: f64) -> String {
    crate::format::float((rate * 100.0).round() / 100.0)
}

/// Retire les caractères interdits dans un nom de fichier Windows.
pub fn sanitize_filename(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect::<String>()
        .trim_end_matches(['.', ' '])
        .to_string()
}

/// Nom du fichier audio généré, ex. `audio 1.2x.mp3` ou `audio 1.2x (pitch).mp3`.
pub fn audio_filename(original: &str, rate: f64, change_pitch: bool) -> String {
    let stem = std::path::Path::new(original)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "audio".into());
    let rate = crate::format::float((rate * 1000.0).round() / 1000.0);
    let pitch = if change_pitch { " (pitch)" } else { "" };
    sanitize_filename(&format!("{stem} {rate}x{pitch}.mp3"))
}

/// Nom de fichier standard d'osu! : `Artiste - Titre (Mappeur) [Difficulté].osu`.
pub fn osu_filename(artist: &str, title: &str, creator: &str, version: &str) -> String {
    sanitize_filename(&format!("{artist} - {title} ({creator}) [{version}].osu"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(rate_label(1.2), "1.2");
        assert_eq!(rate_label(1.333333), "1.33");
        assert_eq!(audio_filename("audio.ogg", 1.25, false), "audio 1.25x.mp3");
        assert_eq!(audio_filename("song.mp3", 0.8, true), "song 0.8x (pitch).mp3");
        assert_eq!(osu_filename("A", "B?", "C", "Hard 1.2x"), "A - B (C) [Hard 1.2x].osu");
    }
}
