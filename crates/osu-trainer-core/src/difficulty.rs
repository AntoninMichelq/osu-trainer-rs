//! Conversions AR/OD ↔ millisecondes, utilisées pour « Scale AR » et « Scale OD ».

/// Vitesse de DT / NC.
pub const DT_RATE: f64 = 1.5;

/// AR maximum atteignable (AR 10 en DT ≈ 11).
pub const MAX_AR: f64 = 11.0;
/// OD maximum atteignable (OD 10 en DT ≈ 11.11).
pub const MAX_OD: f64 = 11.11;

/// Temps d'apparition (preempt) d'un cercle en ms pour un AR donné.
pub fn ar_to_ms(ar: f64) -> f64 {
    if ar <= 5.0 {
        1800.0 - 120.0 * ar
    } else {
        1200.0 - 150.0 * (ar - 5.0)
    }
}

pub fn ms_to_ar(ms: f64) -> f64 {
    if ms >= 1200.0 {
        (1800.0 - ms) / 120.0
    } else {
        5.0 + (1200.0 - ms) / 150.0
    }
}

/// Fenêtre du 300 en ms (±) pour un OD donné.
pub fn od_to_ms(od: f64) -> f64 {
    80.0 - 6.0 * od
}

pub fn ms_to_od(ms: f64) -> f64 {
    (80.0 - ms) / 6.0
}

/// AR ressenti quand la map est jouée `rate` fois plus vite (comme DT/HT).
pub fn scaled_ar(ar: f64, rate: f64) -> f64 {
    ms_to_ar(ar_to_ms(ar) / rate).clamp(0.0, MAX_AR)
}

/// OD ressenti quand la map est jouée `rate` fois plus vite.
pub fn scaled_od(od: f64, rate: f64) -> f64 {
    ms_to_od(od_to_ms(od) / rate).clamp(0.0, MAX_OD)
}

/// CS avec Hard Rock (×1.3, plafonné à 10).
pub fn hard_rock_cs(cs: f64) -> f64 {
    (cs * 1.3).min(10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn dt_values() {
        // Valeurs connues : AR9 DT = 10.33, AR10 DT = 11, OD8 DT = 9.78
        assert!(close(scaled_ar(9.0, 1.5), 10.33));
        assert!(close(scaled_ar(10.0, 1.5), 11.0));
        assert!(close(scaled_od(8.0, 1.5), 9.78));
        // HT
        assert!(close(scaled_ar(9.0, 0.75), 7.67));
        assert!(close(scaled_ar(4.0, 1.0), 4.0));
        assert!(close(ms_to_ar(ar_to_ms(3.3)), 3.3));
    }

    #[test]
    fn hr() {
        assert!(close(hard_rock_cs(4.0), 5.2));
        assert!(close(hard_rock_cs(8.0), 10.0));
    }
}
