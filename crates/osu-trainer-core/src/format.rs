//! Formatage des nombres comme osu! les attend.

/// Écrit un nombre décimal sans zéros inutiles et sans notation scientifique.
/// `9.0` → `"9"`, `8.5` → `"8.5"`, `333.3333333333` → `"333.3333333333"`.
pub fn float(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    // `Display` de Rust donne la représentation la plus courte et n'utilise
    // jamais d'exposant.
    format!("{v}")
}

/// Écrit une valeur de difficulté (HP/CS/AR/OD) arrondie au centième.
pub fn difficulty(v: f64) -> String {
    float((v * 100.0).round() / 100.0)
}

/// Arrondit un temps en millisecondes à l'entier le plus proche.
pub fn time(ms: f64) -> String {
    format!("{}", ms.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats() {
        assert_eq!(float(9.0), "9");
        assert_eq!(float(8.5), "8.5");
        assert_eq!(float(-100.0), "-100");
        assert_eq!(float(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(difficulty(9.333333), "9.33");
        assert_eq!(difficulty(10.0), "10");
        assert_eq!(time(1234.5), "1235");
        assert_eq!(time(-0.4), "0");
    }
}
