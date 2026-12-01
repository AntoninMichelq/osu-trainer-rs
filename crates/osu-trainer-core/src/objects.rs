//! Points de timing, objets et événements : lecture et mise à l'échelle du temps.

use crate::format;

// ---------------------------------------------------------------- timing points

#[derive(Debug, Clone, PartialEq)]
pub struct TimingPoint {
    pub time: f64,
    /// Durée d'un temps en ms (point « rouge »), ou `-100 / multiplicateur SV`
    /// pour un point hérité (« vert »).
    pub beat_length: f64,
    pub uninherited: bool,
}

impl TimingPoint {
    pub fn parse(line: &str) -> Option<Self> {
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        let time = f.first()?.parse().ok()?;
        let beat_length: f64 = f.get(1)?.parse().ok()?;
        // Le champ `uninherited` (7e) est absent dans les vieux formats : on se
        // base alors sur le signe de beatLength.
        let uninherited = match f.get(6) {
            Some(v) => *v != "0",
            None => beat_length > 0.0,
        };
        Some(Self { time, beat_length, uninherited })
    }

    pub fn bpm(&self) -> Option<f64> {
        (self.uninherited && self.beat_length > 0.0).then(|| 60_000.0 / self.beat_length)
    }
}

/// Divise les temps d'une ligne de `[TimingPoints]` par `rate`.
pub fn scale_timing_line(line: &str, rate: f64) -> String {
    let Some(tp) = TimingPoint::parse(line) else { return line.to_string() };
    let mut f: Vec<String> = line.split(',').map(str::to_string).collect();
    f[0] = format::time(tp.time / rate);
    if tp.uninherited {
        f[1] = format::float(tp.beat_length / rate);
    }
    f.join(",")
}

// ---------------------------------------------------------------- BPM

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BpmInfo {
    pub min: f64,
    pub max: f64,
    /// BPM qui dure le plus longtemps dans la map (celui affiché par osu!).
    pub main: f64,
}

impl BpmInfo {
    pub fn compute(points: &[TimingPoint], last_object_time: f64) -> Option<Self> {
        let red: Vec<&TimingPoint> = points.iter().filter(|p| p.bpm().is_some()).collect();
        if red.is_empty() {
            return None;
        }
        let mut durations: Vec<(f64, f64)> = Vec::new(); // (bpm, durée)
        for (i, p) in red.iter().enumerate() {
            let end = red.get(i + 1).map_or(last_object_time.max(p.time), |n| n.time);
            let bpm = p.bpm().unwrap();
            let d = (end - p.time).max(0.0);
            match durations.iter_mut().find(|(b, _)| (*b - bpm).abs() < 1e-3) {
                Some(entry) => entry.1 += d,
                None => durations.push((bpm, d)),
            }
        }
        let main = durations
            .iter()
            .fold((red[0].bpm().unwrap(), -1.0), |best, &(b, d)| if d > best.1 { (b, d) } else { best })
            .0;
        let min = durations.iter().map(|d| d.0).fold(f64::INFINITY, f64::min);
        let max = durations.iter().map(|d| d.0).fold(f64::NEG_INFINITY, f64::max);
        Some(Self { min, max, main })
    }
}

// ---------------------------------------------------------------- hit objects

const TYPE_CIRCLE: u32 = 1;
const TYPE_SLIDER: u32 = 2;
const TYPE_SPINNER: u32 = 8;
const TYPE_HOLD: u32 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitObjectKind {
    Circle,
    Slider,
    Spinner,
    Hold,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HitObject {
    pub time: f64,
    pub kind: HitObjectKind,
    /// Fin des spinners et des notes tenues (mania).
    pub end_time: Option<f64>,
}

impl HitObject {
    pub fn parse(line: &str) -> Option<Self> {
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        let time = f.get(2)?.parse().ok()?;
        let ty: u32 = f.get(3)?.parse().ok()?;
        let (kind, end_time) = if ty & TYPE_SPINNER != 0 {
            (HitObjectKind::Spinner, f.get(5).and_then(|v| v.parse().ok()))
        } else if ty & TYPE_HOLD != 0 {
            let end = f.get(5).and_then(|v| v.split(':').next()).and_then(|v| v.parse().ok());
            (HitObjectKind::Hold, end)
        } else if ty & TYPE_SLIDER != 0 {
            (HitObjectKind::Slider, None)
        } else if ty & TYPE_CIRCLE != 0 {
            (HitObjectKind::Circle, None)
        } else {
            return None;
        };
        Some(Self { time, kind, end_time })
    }
}

/// Divise les temps d'une ligne de `[HitObjects]` par `rate`.
/// La durée des sliders suit d'elle-même puisque les beatLength sont modifiés.
pub fn scale_hit_object_line(line: &str, rate: f64) -> String {
    let Some(obj) = HitObject::parse(line) else { return line.to_string() };
    let mut f: Vec<String> = line.split(',').map(str::to_string).collect();
    f[2] = format::time(obj.time / rate);
    if let Some(end) = obj.end_time {
        let new_end = format::time(end / rate);
        match obj.kind {
            HitObjectKind::Spinner => f[5] = new_end,
            HitObjectKind::Hold => {
                let rest = f[5].split_once(':').map(|(_, r)| r.to_string());
                f[5] = match rest {
                    Some(r) => format!("{new_end}:{r}"),
                    None => new_end,
                };
            }
            _ => {}
        }
    }
    f.join(",")
}

// ---------------------------------------------------------------- events / storyboard

/// Divise les temps d'une ligne de `[Events]` (pauses, vidéo, storyboard) par `rate`.
pub fn scale_event_line(line: &str, rate: f64) -> String {
    if !crate::beatmap::is_data_line(line) {
        return line.to_string();
    }
    let indent_len = line.len() - line.trim_start_matches([' ', '_']).len();
    let (indent, body) = line.split_at(indent_len);
    let mut f: Vec<String> = body.split(',').map(str::to_string).collect();
    let scale = |s: &mut String| {
        if let Ok(v) = s.trim().parse::<f64>() {
            *s = format::time(v / rate);
        }
    };

    if indent.is_empty() {
        match f[0].trim() {
            // Pause : 2,début,fin
            "2" | "Break" => {
                f.iter_mut().skip(1).take(2).for_each(scale);
            }
            // Vidéo : 1,décalage,"fichier" ; Sample : Sample,temps,calque,"fichier",volume
            "1" | "Video" | "Sample" | "5" => {
                if let Some(s) = f.get_mut(1) {
                    scale(s);
                }
            }
            // Animation : délai entre images (7e champ)
            "Animation" | "6" => {
                if let Some(s) = f.get_mut(7) {
                    if let Ok(v) = s.trim().parse::<f64>() {
                        *s = format::float(v / rate);
                    }
                }
            }
            _ => {}
        }
    } else {
        // Commande de storyboard : T,déclencheur,début,fin ; L,début,répétitions ;
        // sinon X,easing,début,fin,...
        match f[0].trim() {
            "L" => {
                if let Some(s) = f.get_mut(1) {
                    scale(s);
                }
            }
            "T" => {
                f.iter_mut().skip(2).take(2).for_each(scale);
            }
            _ => {
                f.iter_mut().skip(2).take(2).for_each(scale);
            }
        }
    }
    format!("{indent}{}", f.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_scaling() {
        assert_eq!(scale_timing_line("1000,500,4,2,1,60,1,0", 1.25), "800,400,4,2,1,60,1,0");
        assert_eq!(scale_timing_line("2000,-50,4,2,1,60,0,0", 2.0), "1000,-50,4,2,1,60,0,0");
    }

    #[test]
    fn hit_object_scaling() {
        assert_eq!(scale_hit_object_line("256,192,1500,1,0,0:0:0:0:", 1.5), "256,192,1000,1,0,0:0:0:0:");
        assert_eq!(scale_hit_object_line("256,192,1500,12,0,3000,0:0:0:0:", 1.5), "256,192,1000,12,0,2000,0:0:0:0:");
        assert_eq!(scale_hit_object_line("64,192,3000,128,0,4500:0:0:0:0:", 1.5), "64,192,2000,128,0,3000:0:0:0:0:");
        assert_eq!(
            scale_hit_object_line("100,100,3000,2,0,B|200:100,1,100,2|0,0:0|0:0,0:0:0:0:", 2.0),
            "100,100,1500,2,0,B|200:100,1,100,2|0,0:0|0:0,0:0:0:0:"
        );
    }

    #[test]
    fn event_scaling() {
        assert_eq!(scale_event_line("2,10000,20000", 2.0), "2,5000,10000");
        assert_eq!(scale_event_line("0,0,\"bg.jpg\",0,0", 2.0), "0,0,\"bg.jpg\",0,0");
        assert_eq!(scale_event_line("Video,-200,\"v.mp4\"", 2.0), "Video,-100,\"v.mp4\"");
        assert_eq!(scale_event_line(" F,0,1000,2000,0,1", 2.0), " F,0,500,1000,0,1");
        assert_eq!(scale_event_line("  M,0,1000,,320,240", 2.0), "  M,0,500,,320,240");
        assert_eq!(scale_event_line(" L,4000,3", 2.0), " L,2000,3");
        assert_eq!(scale_event_line("//Storyboard Layer 0 (Background)", 2.0), "//Storyboard Layer 0 (Background)");
    }

    #[test]
    fn bpm() {
        let pts = vec![
            TimingPoint { time: 0.0, beat_length: 500.0, uninherited: true },   // 120
            TimingPoint { time: 1000.0, beat_length: 300.0, uninherited: true }, // 200
            TimingPoint { time: 2000.0, beat_length: -50.0, uninherited: false },
        ];
        let info = BpmInfo::compute(&pts, 10_000.0).unwrap();
        assert!((info.main - 200.0).abs() < 1e-9);
        assert!((info.min - 120.0).abs() < 1e-9);
        assert!((info.max - 200.0).abs() < 1e-9);
    }
}
