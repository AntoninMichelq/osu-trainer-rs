//! Fonts for non-Latin titles, loaded only when a map actually needs them.
//!
//! The Windows CJK fonts weigh 5 to 20 MB each, and most maps only show
//! romanised metadata, so loading them up front would waste a lot of RAM.
//! When one is needed it is memory-mapped: only the parts holding the glyphs we
//! draw are read, and Windows can share or drop those pages at any time.

use std::collections::HashSet;
use std::sync::Arc;

use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Script {
    /// Japanese kana and CJK ideographs.
    Cjk,
    Hangul,
}

impl Script {
    fn candidates(self) -> &'static [&'static str] {
        match self {
            Script::Cjk => &[
                r"C:\Windows\Fonts\YuGothM.ttc",
                r"C:\Windows\Fonts\msgothic.ttc",
                r"C:\Windows\Fonts\msyh.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            ],
            Script::Hangul => &[
                r"C:\Windows\Fonts\malgun.ttf",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            ],
        }
    }
}

/// Scripts used in `text` that the default egui fonts can't draw.
pub fn scripts_in(text: &str) -> HashSet<Script> {
    text.chars()
        .filter_map(|c| match c as u32 {
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => Some(Script::Hangul),
            0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF => Some(Script::Cjk),
            _ => None,
        })
        .collect()
}

/// Maps a font file for the rest of the program's life. egui borrows `'static`
/// data as is, whereas it makes a second copy of data it owns.
fn map_file(path: &str) -> Option<&'static [u8]> {
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: read-only mapping of an installed system font. Windows refuses to
    // truncate a mapped file, and nothing rewrites fonts in place elsewhere.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    Some(Box::leak(Box::new(map)))
}

#[derive(Default)]
pub struct LazyFonts {
    scripts: HashSet<Script>,
    /// Loaded font files, shared with egui.
    files: Vec<(&'static str, Arc<egui::FontData>)>,
}

impl LazyFonts {
    /// Makes sure `text` can be drawn, loading a system font the first time a script shows up.
    pub fn ensure(&mut self, ctx: &egui::Context, text: &str) {
        let mut changed = false;
        for script in scripts_in(text) {
            if !self.scripts.insert(script) {
                continue;
            }
            for path in script.candidates() {
                if self.files.iter().any(|(p, _)| p == path) {
                    break; // already loaded for another script
                }
                if let Some(bytes) = map_file(path) {
                    self.files.push((path, Arc::new(egui::FontData::from_static(bytes))));
                    changed = true;
                    break;
                }
            }
        }
        if changed {
            let mut fonts = egui::FontDefinitions::default();
            for (i, (_, data)) in self.files.iter().enumerate() {
                let name = format!("fallback{i}");
                fonts.font_data.insert(name.clone(), data.clone());
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    fonts.families.entry(family).or_default().push(name.clone());
                }
            }
            ctx.set_fonts(fonts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_scripts() {
        assert!(scripts_in("Happy! Lucky! Dochy! (TV Size)").is_empty());
        assert_eq!(scripts_in("ゴーストルール"), HashSet::from([Script::Cjk]));
        assert_eq!(scripts_in("東方"), HashSet::from([Script::Cjk]));
        assert_eq!(scripts_in("소녀시대 & テスト"), HashSet::from([Script::Cjk, Script::Hangul]));
        assert!(scripts_in("Évolution — naïve").is_empty());
    }
}
