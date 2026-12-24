//! Lecture de la mémoire d'osu! stable (processus 32 bits) pour savoir quelle map
//! est sélectionnée, comme le faisait OsuMemoryDataProvider dans l'original.
//!
//! On cherche des suites d'octets connues (« signatures », les mêmes que
//! gosumemory) dans le code d'osu!, puis on suit des pointeurs jusqu'à l'objet
//! beatmap courant. Rien n'est jamais écrit dans osu! : lecture seule.

mod config;
mod pattern;
mod reader;
#[cfg(windows)]
mod windows;

pub use config::{find_songs_folder, songs_folder_from_cfg};
pub use pattern::Pattern;
pub use reader::{GameStatus, OsuReader, SelectedMap};
#[cfg(windows)]
pub use windows::{find_osu_process, WindowsProcess};

/// Nature d'une zone, de la plus à la moins susceptible de contenir les signatures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RegionKind {
    /// Code compilé à la volée par .NET : c'est là que sont les méthodes d'osu!.
    Jit,
    /// Code des .exe et .dll chargés.
    Image,
    /// Le reste (tas, textures, sons...), de loin le plus gros.
    Data,
}

/// Une zone de mémoire lisible du processus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub start: u32,
    pub size: usize,
    pub kind: RegionKind,
}

/// Accès en lecture à la mémoire d'un processus. Implémenté pour Windows, et par
/// une fausse mémoire dans les tests.
pub trait ProcessMemory {
    /// Remplit `buf` depuis l'adresse `addr`. Renvoie `false` si c'est illisible.
    fn read(&self, addr: u32, buf: &mut [u8]) -> bool;
    /// Zones lisibles, pour la recherche de signatures.
    fn regions(&self) -> Vec<Region>;
    /// Le processus tourne-t-il encore ?
    fn is_alive(&self) -> bool {
        true
    }
}

/// Fonctions de lecture typées.
pub trait ReadExt: ProcessMemory {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        let mut b = [0u8; 4];
        self.read(addr, &mut b).then(|| u32::from_le_bytes(b))
    }
    fn read_i32(&self, addr: u32) -> Option<i32> {
        self.read_u32(addr).map(|v| v as i32)
    }
    fn read_f32(&self, addr: u32) -> Option<f32> {
        self.read_u32(addr).map(f32::from_bits)
    }
    /// Lit une `System.String` .NET (32 bits) à partir d'un pointeur vers l'objet :
    /// longueur (i32) à +4, caractères UTF-16 à +8.
    fn read_dotnet_string(&self, string_ptr: u32) -> Option<String> {
        if string_ptr == 0 {
            return None;
        }
        let len = self.read_i32(string_ptr.checked_add(4)?)?;
        if !(0..=4096).contains(&len) {
            return None;
        }
        let mut bytes = vec![0u8; len as usize * 2];
        if !self.read(string_ptr.checked_add(8)?, &mut bytes) {
            return None;
        }
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16(&units).ok()
    }
    /// La chaîne .NET à cette adresse est-elle `expected` ? Une seule lecture.
    fn dotnet_string_is(&self, string_ptr: u32, expected: &str) -> bool {
        let units = expected.encode_utf16().count() as u32;
        let want: Vec<u8> =
            units.to_le_bytes().into_iter().chain(expected.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let mut got = vec![0u8; want.len()];
        string_ptr.checked_add(4).is_some_and(|addr| self.read(addr, &mut got)) && got == want
    }
}

impl<T: ProcessMemory + ?Sized> ReadExt for T {}
