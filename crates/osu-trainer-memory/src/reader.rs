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
use crate::{ProcessMemory, ReadExt, Region, RegionKind};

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
    /// Taille lue en une fois : couvre tous les champs ci-dessus.
    pub const OBJECT_SIZE: usize = 0xD0;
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

/// Taille des blocs lus pendant la recherche de signatures.
const BLOCK: usize = 256 << 10;

/// Dernière map lue, avec de quoi savoir à peu de frais si elle est toujours la bonne.
struct CachedMap {
    /// Contenu brut de l'objet beatmap (pointeurs des textes, difficulté, ID).
    object: [u8; off::OBJECT_SIZE],
    map: SelectedMap,
}

/// Lecteur : trouve les signatures une fois, puis relit la map à la demande.
pub struct OsuReader<M: ProcessMemory> {
    mem: M,
    base: Option<u32>,
    status: Option<u32>,
    /// Recherches de `Base` déjà faites sans succès.
    failed_scans: u32,
    /// Appels à `status()` alors que `Status` n'est pas encore trouvée.
    status_misses: u32,
    cached: Option<CachedMap>,
}

impl<M: ProcessMemory> OsuReader<M> {
    pub fn new(mem: M) -> Self {
        Self { mem, base: None, status: None, failed_scans: 0, status_misses: 0, cached: None }
    }

    pub fn memory(&self) -> &M {
        &self.mem
    }

    /// Cherche les signatures. Renvoie `true` quand `Base` est trouvée.
    ///
    /// Tant qu'osu! démarre, la recherche échoue et doit être relancée : elle se
    /// limite donc au code .NET, et ne parcourt toute la mémoire (des centaines de
    /// Mo) qu'aux essais 4, 8, 16, 32...
    pub fn scan(&mut self) -> bool {
        let attempt = self.failed_scans + 1;
        let everywhere = attempt >= 4 && attempt.is_power_of_two();
        self.search(if everywhere { RegionKind::Data } else { RegionKind::Jit });
        if self.base.is_none() {
            self.failed_scans = attempt;
        }
        self.base.is_some()
    }

    /// Cherche les signatures manquantes dans les zones jusqu'à `last_kind` inclus.
    fn search(&mut self, last_kind: RegionKind) {
        let base = Pattern::parse(BASE_SIGNATURE).unwrap();
        let status = Pattern::parse(STATUS_SIGNATURE).unwrap();
        let mut regions: Vec<Region> = self.mem.regions();
        regions.retain(|r| r.kind <= last_kind);
        regions.sort_by_key(|r| r.kind);
        let overlap = base.len().max(status.len()) - 1;
        let mut buf = vec![0u8; BLOCK + overlap];
        for r in regions {
            // `Base` suffit pour lire la map : on ne fouille pas les données juste pour `Status`.
            if self.base.is_some() && (self.status.is_some() || r.kind > RegionKind::Jit) {
                return;
            }
            for offset in (0..r.size).step_by(BLOCK) {
                let hay = &mut buf[..(BLOCK + overlap).min(r.size - offset)];
                let start = r.start + offset as u32;
                if !self.mem.read(start, hay) {
                    continue;
                }
                if self.base.is_none() {
                    self.base = base.find(hay).map(|i| start + i as u32);
                }
                if self.status.is_none() {
                    self.status = status.find(hay).map(|i| start + i as u32);
                }
                if self.base.is_some() && self.status.is_some() {
                    return;
                }
            }
        }
    }

    pub fn is_ready(&self) -> bool {
        self.base.is_some()
    }

    pub fn status(&mut self) -> Option<GameStatus> {
        if self.status.is_none() && self.base.is_some() {
            // .NET compile les méthodes au premier appel : `Status` peut apparaître
            // après `Base`. On la recherche de moins en moins souvent.
            self.status_misses = self.status_misses.saturating_add(1);
            if self.status_misses >= 8 && self.status_misses.is_power_of_two() {
                self.search(RegionKind::Jit);
            }
        }
        let ptr = self.mem.read_u32(self.status?.checked_sub(off::STATUS_PTR)?)?;
        self.mem.read_i32(ptr).map(GameStatus::from_raw)
    }

    /// Lit la map sélectionnée. `None` si rien de cohérent (osu! en train de charger...).
    ///
    /// Si la map n'a pas changé depuis le dernier appel, seules quatre petites
    /// lectures sont faites.
    pub fn selected_map(&mut self) -> Option<SelectedMap> {
        let m = &self.mem;
        let holder = m.read_u32(self.base?.checked_sub(off::BEATMAP_PTR)?)?;
        let obj = m.read_u32(holder)?;
        if obj == 0 {
            return None;
        }
        let mut object = [0u8; off::OBJECT_SIZE];
        if !m.read(obj, &mut object) {
            return None;
        }
        let u = |o: u32| u32::from_le_bytes(std::array::from_fn(|i| object[o as usize + i]));
        if let Some(c) = self.cached.as_ref().filter(|c| c.object == object) {
            // Le ramasse-miettes de .NET peut réutiliser les mêmes adresses pour une
            // autre map : le nom du fichier confirme que c'est bien la même.
            if m.dotnet_string_is(u(off::OSU_FILE), &c.map.osu_file) {
                return Some(c.map.clone());
            }
        }
        let s = |o: u32| m.read_dotnet_string(u(o));
        let f = |o: u32| Some(f32::from_bits(u(o))).filter(|v| (0.0..=11.0).contains(v));
        let map = SelectedMap {
            artist: s(off::ARTIST).unwrap_or_default(),
            title: s(off::TITLE).unwrap_or_default(),
            version: s(off::VERSION).unwrap_or_default(),
            folder: s(off::FOLDER)?,
            osu_file: s(off::OSU_FILE)?,
            map_id: u(off::MAP_ID) as i32,
            set_id: u(off::SET_ID) as i32,
            ar: f(off::AR)?,
            cs: f(off::CS)?,
            hp: f(off::HP)?,
            od: f(off::OD)?,
        };
        if !map.osu_file.to_lowercase().ends_with(".osu") {
            return None;
        }
        self.cached = Some(CachedMap { object, map: map.clone() });
        Some(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Fausse mémoire : quelques zones posées à des adresses choisies.
    /// Compte les lectures et les octets lus.
    struct FakeMemory {
        zones: Vec<(u32, Vec<u8>, RegionKind)>,
        reads: Cell<usize>,
        bytes: Cell<usize>,
    }

    impl FakeMemory {
        fn new(zones: Vec<(u32, Vec<u8>, RegionKind)>) -> Self {
            Self { zones, reads: Cell::new(0), bytes: Cell::new(0) }
        }
        /// (lectures, octets) depuis le dernier appel.
        fn take_counts(&self) -> (usize, usize) {
            (self.reads.take(), self.bytes.take())
        }
        fn put(&mut self, addr: u32, bytes: &[u8]) {
            for (start, data, _) in &mut self.zones {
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
            self.reads.set(self.reads.get() + 1);
            self.bytes.set(self.bytes.get() + buf.len());
            for (start, data, _) in &self.zones {
                let (s, a) = (*start as usize, addr as usize);
                if a >= s && a + buf.len() <= s + data.len() {
                    buf.copy_from_slice(&data[a - s..a - s + buf.len()]);
                    return true;
                }
            }
            false
        }
        fn regions(&self) -> Vec<Region> {
            self.zones.iter().map(|(s, d, kind)| Region { start: *s, size: d.len(), kind: *kind }).collect()
        }
    }

    /// Reproduit la disposition d'osu! : code JIT avec les signatures, puis le tas .NET.
    fn fake_osu() -> FakeMemory {
        const CODE: u32 = 0x1000_0000;
        const HEAP: u32 = 0x2000_0000;
        let mut m = FakeMemory::new(vec![(CODE, vec![0x90; 0x2000], RegionKind::Jit), (HEAP, vec![0; 0x4000], RegionKind::Data)]);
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
        let mut r = OsuReader::new(FakeMemory::new(vec![(0x1000, vec![0; 256], RegionKind::Jit)]));
        assert!(!r.scan());
        assert!(r.status().is_none());
    }

    #[test]
    fn map_inchangee_peu_de_lectures() {
        let mut r = OsuReader::new(fake_osu());
        assert!(r.scan());
        let first = r.selected_map().unwrap();
        r.mem.take_counts();
        assert_eq!(r.selected_map().unwrap(), first);
        assert_eq!(r.mem.take_counts().0, 4);

        // Autre map à la même adresse, avec les mêmes pointeurs.
        r.mem.put_string(0x2000_1400, "Camellia - Exit (4nto) [Autre__tr].osu");
        assert_eq!(r.selected_map().unwrap().osu_file, "Camellia - Exit (4nto) [Autre__tr].osu");
        // Un champ de l'objet change.
        r.mem.put_u32(0x2000_0100 + off::CS, 5.0f32.to_bits());
        assert_eq!(r.selected_map().unwrap().cs, 5.0);
        // Plus de map chargée.
        r.mem.put_u32(0x2000_0010, 0);
        assert!(r.selected_map().is_none());
    }

    #[test]
    fn recherche_limitee_au_code_puis_partout() {
        let zones = vec![(0x1000_0000, vec![0; 0x1000], RegionKind::Jit), (0x2000_0000, vec![0; 0x10_0000], RegionKind::Data)];
        let mut r = OsuReader::new(FakeMemory::new(zones));
        let full: Vec<bool> = (0..8)
            .map(|_| {
                assert!(!r.scan());
                r.mem.take_counts().1 > 0x10_0000
            })
            .collect();
        assert_eq!(full, [false, false, false, true, false, false, false, true]);
        // Signature hors du code .NET : trouvée au prochain essai complet (le 16e).
        r.mem.put(0x2008_0000, &[0xF8, 0x01, 0x74, 0x04, 0x83, 0x65]);
        assert_eq!((9..=16).find(|_| r.scan()), Some(16));
    }

    #[test]
    fn signature_a_cheval_sur_deux_blocs() {
        for shift in 0..8 {
            let mut m = FakeMemory::new(vec![(0x1000_0000, vec![0; BLOCK * 2], RegionKind::Jit)]);
            let at = 0x1000_0000 + BLOCK as u32 - shift;
            m.put(at, &[0xF8, 0x01, 0x74, 0x04, 0x83, 0x65]);
            let mut r = OsuReader::new(m);
            assert!(r.scan());
            assert_eq!(r.base, Some(at));
        }
    }

    #[test]
    fn status_compile_apres_base() {
        let mut m = fake_osu();
        m.put(0x1000_0900, &[0x90; 6]);
        let mut r = OsuReader::new(m);
        assert!(r.scan());
        assert!(r.status().is_none());
        r.mem.put(0x1000_0900, &[0x48, 0x83, 0xF8, 0x04, 0x73, 0x1E]);
        assert_eq!((2..=8).find(|_| r.status().is_some()), Some(8));
        assert_eq!(r.status(), Some(GameStatus::SongSelect));
    }
}
