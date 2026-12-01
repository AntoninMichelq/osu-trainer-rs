//! Suit les pointeurs d'osu! stable jusqu'à la map sélectionnée.
//!
//! Signatures et décalages repris de gosumemory (osu! stable 32 bits) :
//! - `Base`   = « F8 01 74 04 83 65 », beatmap courante = `[[Base - 0xC]]`
//! - `Status` = « 48 83 F8 04 73 1E », état du jeu = `[[Status - 0x4]]`
//! - dans l'objet beatmap : Artist +0x18, Title +0x24, AR +0x2C, CS +0x30,
//!   HP +0x34, OD +0x38, Dossier +0x78, Fichier .osu +0x90, Difficulté +0xAC,
//!   ID map +0xC8, ID set +0xCC

use std::path::{Path, PathBuf};

use crate::pattern::Pattern;
use crate::{ProcessMemory, ReadExt};

pub const BASE_SIGNATURE: &str = "F8 01 74 04 83 65";
pub const STATUS_SIGNATURE: &str = "48 83 F8 04 73 1E";

mod off {
    pub const BEATMAP_PTR: u32 = 0xC; // soustrait à Base
    pub const STATUS_PTR: u32 = 0x4; // soustrait à Status
    pub const ARTIST: u32 = 0x18;
    pub const TITLE: u32 = 0x24;
    pub const AR: u32 = 0x2C;
    pub const CS: u32 = 0x30;
    pub const HP: u32 = 0x34;
    pub const OD: u32 = 0x38;
    pub const FOLDER: u32 = 0x78;
    pub const OSU_FILE: u32 = 0x90;
    pub const VERSION: u32 = 0xAC;
    pub const MAP_ID: u32 = 0xC8;
    pub const SET_ID: u32 = 0xCC;
}

/// État du jeu (valeurs d'osu! stable).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameStatus {
    MainMenu,
    Editor,
    Playing,
    SongSelectEdit,
    SongSelect,
    Results,
    Multiplayer,
    Other(i32),
}

impl GameStatus {
    pub fn from_raw(v: i32) -> Self {
        match v {
            0 => Self::MainMenu,
            1 => Self::Editor,
            2 => Self::Playing,
            4 => Self::SongSelectEdit,
            5 => Self::SongSelect,
            7 => Self::Results,
            11 | 12 => Self::Multiplayer,
            v => Self::Other(v),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::MainMenu => "main menu".into(),
            Self::Editor => "editor".into(),
            Self::Playing => "playing".into(),
            Self::SongSelectEdit => "song select (edit)".into(),
            Self::SongSelect => "song select".into(),
            Self::Results => "results".into(),
            Self::Multiplayer => "multiplayer".into(),
            Self::Other(v) => format!("state {v}"),
        }
    }
}

/// La map sélectionnée dans osu!.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedMap {
    pub artist: String,
    pub title: String,
    pub version: String,
    /// Dossier de la map, relatif au dossier Songs.
    pub folder: String,
    /// Nom du fichier .osu.
    pub osu_file: String,
    pub map_id: i32,
    pub set_id: i32,
    pub ar: f32,
    pub cs: f32,
    pub hp: f32,
    pub od: f32,
}

impl SelectedMap {
    pub fn path_in(&self, songs_folder: &Path) -> PathBuf {
        songs_folder.join(&self.folder).join(&self.osu_file)
    }
}

/// Lecteur : trouve les signatures une fois, puis relit la map à la demande.
pub struct OsuReader<M: ProcessMemory> {
    mem: M,
    base: Option<u32>,
    status: Option<u32>,
}

impl<M: ProcessMemory> OsuReader<M> {
    pub fn new(mem: M) -> Self {
        Self { mem, base: None, status: None }
    }

    pub fn memory(&self) -> &M {
        &self.mem
    }

    /// Cherche les signatures (d'abord dans le code, puis partout).
    /// Renvoie `true` quand `Base` est trouvée. osu! doit avoir fini de démarrer.
    pub fn scan(&mut self) -> bool {
        let base = Pattern::parse(BASE_SIGNATURE).unwrap();
        let status = Pattern::parse(STATUS_SIGNATURE).unwrap();
        let mut regions = self.mem.regions();
        regions.sort_by_key(|r| !r.executable); // JIT code first
        // Read regions in 4 MB blocks with one reused buffer, instead of
        // allocating a buffer as big as each region (up to 64 MB).
        const BLOCK: usize = 4 << 20;
        let overlap = base.len().max(status.len()) - 1;
        let mut buf = vec![0u8; BLOCK + overlap];
        'regions: for r in regions {
            let mut offset = 0usize;
            while offset < r.size {
                if self.base.is_some() && self.status.is_some() {
                    break 'regions;
                }
                let len = (BLOCK + overlap).min(r.size - offset);
                let start = r.start + offset as u32;
                if self.mem.read(start, &mut buf[..len]) {
                    let hay = &buf[..len];
                    if self.base.is_none() {
                        self.base = base.find(hay).map(|i| start + i as u32);
                    }
                    if self.status.is_none() {
                        self.status = status.find(hay).map(|i| start + i as u32);
                    }
                }
                offset += BLOCK;
            }
        }
        self.base.is_some()
    }

    pub fn is_ready(&self) -> bool {
        self.base.is_some()
    }

    pub fn status(&self) -> Option<GameStatus> {
        let ptr = self.mem.read_u32(self.status?.checked_sub(off::STATUS_PTR)?)?;
        self.mem.read_i32(ptr).map(GameStatus::from_raw)
    }

    /// Lit la map sélectionnée. `None` si rien de cohérent (osu! en train de charger...).
    pub fn selected_map(&self) -> Option<SelectedMap> {
        let m = &self.mem;
        let holder = m.read_u32(self.base?.checked_sub(off::BEATMAP_PTR)?)?;
        let obj = m.read_u32(holder)?;
        if obj == 0 {
            return None;
        }
        let s = |o: u32| m.read_u32(obj + o).and_then(|p| m.read_dotnet_string(p));
        let f = |o: u32| m.read_f32(obj + o).filter(|v| (0.0..=11.0).contains(v));
        let map = SelectedMap {
            artist: s(off::ARTIST).unwrap_or_default(),
            title: s(off::TITLE).unwrap_or_default(),
            version: s(off::VERSION).unwrap_or_default(),
            folder: s(off::FOLDER)?,
            osu_file: s(off::OSU_FILE)?,
            map_id: m.read_i32(obj + off::MAP_ID).unwrap_or(0),
            set_id: m.read_i32(obj + off::SET_ID).unwrap_or(0),
            ar: f(off::AR)?,
            cs: f(off::CS)?,
            hp: f(off::HP)?,
            od: f(off::OD)?,
        };
        map.osu_file.to_lowercase().ends_with(".osu").then_some(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Region;

    /// Fausse mémoire : quelques zones posées à des adresses choisies.
    struct FakeMemory(Vec<(u32, Vec<u8>, bool)>);

    impl FakeMemory {
        fn put(&mut self, addr: u32, bytes: &[u8]) {
            for (start, data, _) in &mut self.0 {
                let s = *start as usize;
                let a = addr as usize;
                if a >= s && a + bytes.len() <= s + data.len() {
                    data[a - s..a - s + bytes.len()].copy_from_slice(bytes);
                    return;
                }
            }
            panic!("adresse {addr:#x} hors des zones");
        }
        fn put_u32(&mut self, addr: u32, v: u32) {
            self.put(addr, &v.to_le_bytes());
        }
        fn put_string(&mut self, addr: u32, s: &str) {
            let units: Vec<u16> = s.encode_utf16().collect();
            self.put_u32(addr, 0x0BAD_F00D); // pointeur de type .NET, ignoré
            self.put_u32(addr + 4, units.len() as u32);
            let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
            self.put(addr + 8, &bytes);
        }
    }

    impl ProcessMemory for FakeMemory {
        fn read(&self, addr: u32, buf: &mut [u8]) -> bool {
            for (start, data, _) in &self.0 {
                let (s, a) = (*start as usize, addr as usize);
                if a >= s && a + buf.len() <= s + data.len() {
                    buf.copy_from_slice(&data[a - s..a - s + buf.len()]);
                    return true;
                }
            }
            false
        }
        fn regions(&self) -> Vec<Region> {
            self.0.iter().map(|(s, d, x)| Region { start: *s, size: d.len(), executable: *x }).collect()
        }
    }

    /// Reproduit la disposition d'osu! : code JIT avec les signatures, puis le tas .NET.
    fn fake_osu() -> FakeMemory {
        const CODE: u32 = 0x1000_0000;
        const HEAP: u32 = 0x2000_0000;
        let mut m = FakeMemory(vec![(CODE, vec![0x90; 0x2000], true), (HEAP, vec![0; 0x4000], false)]);
        // Base à CODE+0x500 ; [Base-0xC] = adresse du « holder » ; [holder] = objet beatmap
        m.put(CODE + 0x500, &[0xF8, 0x01, 0x74, 0x04, 0x83, 0x65]);
        m.put_u32(CODE + 0x500 - 0xC, HEAP + 0x10);
        m.put_u32(HEAP + 0x10, HEAP + 0x100);
        // Status à CODE+0x900 ; [Status-4] = adresse de l'état ; état = 5 (sélection)
        m.put(CODE + 0x900, &[0x48, 0x83, 0xF8, 0x04, 0x73, 0x1E]);
        m.put_u32(CODE + 0x900 - 4, HEAP + 0x20);
        m.put_u32(HEAP + 0x20, 5);

        let obj = HEAP + 0x100;
        let strings = [
            (off::ARTIST, "Camellia", 0x1000),
            (off::TITLE, "Exit This Earth's Atomosphere", 0x1100),
            (off::VERSION, "Évolution", 0x1200),
            (off::FOLDER, "1234 Camellia - Exit This Earth's Atomosphere", 0x1300),
            (off::OSU_FILE, "Camellia - Exit (4nto) [Évolution].osu", 0x1400),
        ];
        for (o, text, at) in strings {
            m.put_u32(obj + o, HEAP + at);
            m.put_string(HEAP + at, text);
        }
        m.put_u32(obj + off::AR, 9.3f32.to_bits());
        m.put_u32(obj + off::CS, 4.0f32.to_bits());
        m.put_u32(obj + off::HP, 6.0f32.to_bits());
        m.put_u32(obj + off::OD, 8.5f32.to_bits());
        m.put_u32(obj + off::MAP_ID, 1_234_567);
        m.put_u32(obj + off::SET_ID, 1234);
        m
    }

    #[test]
    fn lit_la_map_selectionnee() {
        let mut r = OsuReader::new(fake_osu());
        assert!(r.selected_map().is_none(), "rien avant la recherche");
        assert!(r.scan());
        assert_eq!(r.status(), Some(GameStatus::SongSelect));
        let map = r.selected_map().unwrap();
        assert_eq!(map.artist, "Camellia");
        assert_eq!(map.version, "Évolution");
        assert_eq!(map.osu_file, "Camellia - Exit (4nto) [Évolution].osu");
        assert_eq!((map.ar, map.cs, map.hp, map.od), (9.3, 4.0, 6.0, 8.5));
        assert_eq!((map.map_id, map.set_id), (1_234_567, 1234));
        assert_eq!(
            map.path_in(Path::new("Songs")),
            Path::new("Songs").join("1234 Camellia - Exit This Earth's Atomosphere").join(map.osu_file.clone())
        );
    }

    #[test]
    fn ignore_les_donnees_incoherentes() {
        let mut m = fake_osu();
        m.put_u32(0x2000_0100 + off::AR, 250.0f32.to_bits()); // AR impossible
        let mut r = OsuReader::new(m);
        assert!(r.scan());
        assert!(r.selected_map().is_none());

        let mut m = fake_osu();
        m.put_u32(0x2000_0010, 0); // pas de map chargée
        let mut r = OsuReader::new(m);
        assert!(r.scan());
        assert!(r.selected_map().is_none());
    }

    #[test]
    fn sans_signature() {
        let mut r = OsuReader::new(FakeMemory(vec![(0x1000, vec![0; 256], true)]));
        assert!(!r.scan());
        assert!(r.status().is_none());
    }
}
