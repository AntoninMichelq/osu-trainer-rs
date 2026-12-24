//! Signatures d'octets avec jokers (`??`).

use memchr::memmem::Finder;

#[derive(Debug, Clone)]
pub struct Pattern {
    bytes: Vec<Option<u8>>,
    /// Recherche accélérée (SIMD) de la plus longue suite d'octets sans joker...
    finder: Finder<'static>,
    /// ... et position de cette suite dans la signature.
    run_start: usize,
}

impl Pattern {
    /// `"F8 01 74 04 ?? 65"`
    pub fn parse(text: &str) -> Option<Self> {
        let bytes: Option<Vec<Option<u8>>> = text
            .split_whitespace()
            .map(|t| if t == "??" || t == "?" { Some(None) } else { u8::from_str_radix(t, 16).ok().map(Some) })
            .collect();
        let bytes = bytes.filter(|b| !b.is_empty() && b[0].is_some())?;
        let run = bytes.split(|b| b.is_none()).max_by_key(|r| r.len())?;
        let needle: Vec<u8> = run.iter().flatten().copied().collect();
        let run_start = bytes.windows(run.len()).position(|w| w == run)?;
        Some(Self { finder: Finder::new(&needle).into_owned(), run_start, bytes })
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Position de la première occurrence dans `haystack`.
    pub fn find(&self, haystack: &[u8]) -> Option<usize> {
        let n = self.bytes.len();
        let mut from = self.run_start;
        while let Some(found) = haystack.get(from..).and_then(|h| self.finder.find(h)) {
            let run_at = from + found;
            let start = run_at - self.run_start;
            let candidate = haystack.get(start..start + n)?;
            if self.bytes.iter().zip(candidate).all(|(p, b)| p.is_none_or(|p| p == *b)) {
                return Some(start);
            }
            from = run_at + 1;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find() {
        let p = Pattern::parse("F8 01 ?? 04").unwrap();
        assert_eq!(p.find(&[0, 0xF8, 0x01, 0x99, 0x04, 7]), Some(1));
        assert_eq!(p.find(&[0xF8, 0x01, 0x99, 0x05, 0xF8, 0x01, 0, 0x04]), Some(4));
        assert_eq!(p.find(&[0xF8, 0x01, 0x99]), None);
        // La plus longue suite sans joker n'est pas au début.
        let p = Pattern::parse("48 ?? 01 02 03 ?? 07").unwrap();
        assert_eq!(p.find(&[1, 2, 3, 0x48, 9, 1, 2, 3, 9, 7]), Some(3));
        assert_eq!(p.find(&[1, 2, 3, 0x48, 9, 1, 2, 3, 9]), None);
        assert!(Pattern::parse("?? 01").is_none());
        assert!(Pattern::parse("ZZ").is_none());
    }
}
