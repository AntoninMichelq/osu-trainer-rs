//! Signatures d'octets avec jokers (`??`).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern(Vec<Option<u8>>);

impl Pattern {
    /// `"F8 01 74 04 ?? 65"`
    pub fn parse(text: &str) -> Option<Self> {
        let bytes: Option<Vec<Option<u8>>> = text
            .split_whitespace()
            .map(|t| if t == "??" || t == "?" { Some(None) } else { u8::from_str_radix(t, 16).ok().map(Some) })
            .collect();
        bytes.filter(|b| !b.is_empty() && b[0].is_some()).map(Self)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Position de la première occurrence dans `haystack`.
    pub fn find(&self, haystack: &[u8]) -> Option<usize> {
        let first = self.0[0].unwrap();
        let n = self.0.len();
        if haystack.len() < n {
            return None;
        }
        let mut i = 0;
        while i + n <= haystack.len() {
            // Saute directement au prochain octet qui correspond au premier.
            i += haystack[i..=haystack.len() - n].iter().position(|&b| b == first)?;
            if self.0.iter().zip(&haystack[i..i + n]).all(|(p, b)| p.is_none_or(|p| p == *b)) {
                return Some(i);
            }
            i += 1;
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
        assert!(Pattern::parse("?? 01").is_none());
        assert!(Pattern::parse("ZZ").is_none());
    }
}
