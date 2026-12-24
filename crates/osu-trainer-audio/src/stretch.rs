//! Changement de vitesse **sans** changer le pitch (comme DT).
//!
//! On utilise Signalsmith Stretch (vocodeur de phase). Comparé au WSOLA de
//! SoundTouch qu'utilisait l'osu-trainer d'origine, le son est plus propre et
//! surtout le timing reste régulier : les attaques des notes arrivent toutes avec
//! le même petit décalage (quelques ms), au lieu de bouger de ±20 ms d'une note
//! à l'autre.

use signalsmith_stretch::Stretch;

use crate::Audio;

/// Étirement en flux : seules quelques centaines de ms de son sont en mémoire.
///
/// Reprend `Stretch::exact`, qui veut toute la chanson d'un coup, un bloc de
/// sortie à la fois. Chaque appel à `process` produit exactement un intervalle,
/// donc les spectres sont pris aux mêmes endroits que sur la chanson entière.
pub(crate) struct TempoStream {
    stretch: Stretch,
    channels: usize,
    tempo: f64,
    interval: usize,
    in_latency: usize,
    out_latency: usize,
    /// Entrée pas encore traitée (entrelacée).
    pending: Vec<f32>,
    in_frames: usize,
    /// L'amorce (`in_latency` premières frames) a été donnée au vocodeur.
    started: bool,
    /// Position en entrée (après l'amorce) et en sortie de `process`, en frames.
    in_pos: usize,
    out_pos: usize,
    /// Début de la sortie, gardé jusqu'au repli de la latence.
    head: Vec<f32>,
    head_done: bool,
    block: Vec<f32>,
}

impl TempoStream {
    pub fn new(sample_rate: u32, channels: usize, tempo: f64) -> Self {
        // Mêmes tailles que `preset_default`, mais on a besoin de connaître l'intervalle.
        let sr = sample_rate as f64;
        let interval = (sr * 0.03) as usize;
        let stretch = Stretch::new(channels as u32, (sr * 0.12) as usize, interval);
        let (in_latency, out_latency) = (stretch.input_latency(), stretch.output_latency());
        Self {
            stretch,
            channels,
            tempo,
            interval,
            in_latency,
            out_latency,
            pending: Vec::new(),
            in_frames: 0,
            started: false,
            in_pos: 0,
            out_pos: 0,
            head: Vec::new(),
            head_done: false,
            block: Vec::new(),
        }
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.pending.extend_from_slice(input);
        self.in_frames += input.len() / self.channels;
        self.run(usize::MAX, out);
    }

    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let ch = self.channels;
        let target = (self.in_frames as f64 / self.tempo).round() as usize;
        if target < self.out_latency * 2 {
            // Trop court pour le vocodeur.
            out.resize(out.len() + target * ch, 0.0);
            return;
        }
        // Du silence après la fin, pour pousser les dernières frames.
        let needed = self.in_latency + (target as f64 * self.tempo).ceil() as usize + 1;
        self.pending.resize(self.pending.len() + needed.saturating_sub(self.in_frames) * ch, 0.0);
        self.run(target, out);

        let mut tail = vec![0.0; self.out_latency * ch];
        self.stretch.flush(&mut tail);
        out.append(&mut tail);
    }

    /// Traite tous les intervalles dont l'entrée est disponible, sans dépasser `target` frames.
    fn run(&mut self, target: usize, out: &mut Vec<f32>) {
        let ch = self.channels;
        let mut used = 0; // échantillons de `pending` consommés
        if !self.started {
            if self.pending.len() < self.in_latency * ch {
                return;
            }
            used = self.in_latency * ch;
            self.stretch.seek(&self.pending[..used], self.tempo);
            self.started = true;
        }
        while self.out_pos < target {
            let n_out = self.interval.min(target - self.out_pos);
            let in_end = ((self.out_pos + n_out) as f64 * self.tempo).round() as usize;
            let n_in = (in_end - self.in_pos) * ch;
            if self.pending.len() - used < n_in {
                break;
            }
            let input = &mut self.pending[used..used + n_in];
            // Le vocodeur saute son traitement après un long silence, avant que
            // sa sortie soit vidée. Un échantillon inaudible (-140 dB) l'évite.
            if input.iter().all(|s| s.abs() < 1e-7) {
                if let Some(s) = input.first_mut() {
                    *s = 1e-7;
                }
            }
            self.block.clear();
            self.block.resize(n_out * ch, 0.0);
            self.stretch.process(&*input, &mut self.block);
            used += n_in;
            self.in_pos = in_end;
            self.out_pos += n_out;
            self.emit(out);
        }
        self.pending.drain(..used);
    }

    /// Envoie `block` en sortie. Les `out_latency` premières frames ne sont que le
    /// retard du vocodeur : elles sont repliées sur les suivantes, puis retirées.
    fn emit(&mut self, out: &mut Vec<f32>) {
        if self.head_done {
            out.extend_from_slice(&self.block);
            return;
        }
        self.head.extend_from_slice(&self.block);
        let (ch, lat) = (self.channels, self.out_latency);
        if self.head.len() >= 2 * lat * ch {
            let (late, kept) = self.head.split_at_mut(lat * ch);
            for (k, l) in kept.chunks_exact_mut(ch).zip(late.chunks_exact(ch).rev()) {
                k.iter_mut().zip(l).for_each(|(k, l)| *k -= l);
            }
            out.extend_from_slice(kept);
            self.head = Vec::new();
            self.head_done = true;
        }
    }
}

/// Renvoie un audio `tempo` fois plus rapide (durée ÷ tempo), au même pitch.
pub fn change_tempo_keep_pitch(audio: &Audio, tempo: f64) -> Audio {
    let mut stream = TempoStream::new(audio.sample_rate, audio.channels, tempo);
    let mut samples = Vec::with_capacity((audio.frames() as f64 / tempo).round() as usize * audio.channels);
    for chunk in audio.samples.chunks(4096 * audio.channels) {
        stream.push(chunk, &mut samples);
    }
    stream.finish(&mut samples);
    Audio { sample_rate: audio.sample_rate, channels: audio.channels, samples }
}
