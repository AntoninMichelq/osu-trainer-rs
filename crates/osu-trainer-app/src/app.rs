//! La fenêtre (egui).

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, Color32, RichText, Ui};
use osu_trainer_core::{Beatmap, EditSettings, StarRating};

use crate::fonts::LazyFonts;
use crate::settings_file;
use crate::state::{LoadedMap, Settings, Stat, TrainerState, MAX_RATE, MIN_RATE};
use crate::workers::{spawn_generate, spawn_osu_watcher, GenerateResult, MapLoader, OsuEvent, StarWorker};

const ACCENT: Color32 = Color32::from_rgb(222, 108, 56); // rouille, comme l'icône
const LOCKED: Color32 = Color32::from_rgb(255, 196, 92);
const WARN: Color32 = Color32::from_rgb(255, 160, 80);
const OK: Color32 = Color32::from_rgb(120, 220, 140);
const ERR: Color32 = Color32::from_rgb(255, 110, 110);
const MUTED: Color32 = Color32::from_rgb(150, 150, 160);

pub struct TrainerApp {
    state: TrainerState,
    saved: Settings,
    osu_rx: Receiver<OsuEvent>,
    osu_status: String,
    songs_override: Arc<Mutex<Option<PathBuf>>>,
    detected_songs: Option<PathBuf>,
    stars: StarWorker,
    loader: MapLoader,
    /// Map et réglages pour lesquels `stars` et `can_generate` sont à jour.
    computed_for: Option<(Arc<Beatmap>, EditSettings)>,
    can_generate: bool,
    generating: Option<Receiver<GenerateResult>>,
    message: Option<(String, Color32)>,
    show_high_ar_popup: bool,
    bpm_edit: Option<f64>,
    /// Thumbnail texture of the current map, and the map it belongs to.
    thumbnail: Option<(PathBuf, egui::TextureHandle)>,
    fonts: LazyFonts,
    ctx: egui::Context,
}

impl TrainerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_style(&cc.egui_ctx);
        let settings = settings_file::load();
        let songs_override = Arc::new(Mutex::new(settings.songs_folder.clone()));
        let ctx = cc.egui_ctx.clone();
        let osu_rx = spawn_osu_watcher(songs_override.clone(), move || ctx.request_repaint());
        let mut app = Self {
            saved: settings.clone(),
            state: TrainerState::new(settings),
            osu_rx,
            osu_status: "Looking for osu!...".into(),
            songs_override,
            detected_songs: None,
            stars: StarWorker::new(),
            loader: MapLoader::new(),
            computed_for: None,
            can_generate: false,
            generating: None,
            message: None,
            show_high_ar_popup: false,
            bpm_edit: None,
            thumbnail: None,
            fonts: LazyFonts::default(),
            ctx: cc.egui_ctx.clone(),
        };
        // Un .osu passé en argument (ou glissé sur l'exe) est ouvert directement.
        if let Some(p) = std::env::args_os().nth(1).map(PathBuf::from) {
            app.loader.request(p);
        }
        app
    }

    fn show_map(&mut self, path: PathBuf, loaded: anyhow::Result<LoadedMap>) {
        match loaded {
            Ok(m) => {
                let meta: String = ["Artist", "Title", "Version", "Creator"]
                    .iter()
                    .filter_map(|k| m.beatmap.get("Metadata", k))
                    .collect();
                self.fonts.ensure(&self.ctx, &meta);
                self.state.set_map(m);
                if self.generating.is_none() {
                    self.message = None;
                }
            }
            Err(e) => self.message = Some((format!("Cannot read {}: {e}", path.display()), ERR)),
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        // Fichier .osu glissé dans la fenêtre.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if let Some(p) = dropped.into_iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("osu"))) {
            self.loader.request(p);
        }
        while let Ok(ev) = self.osu_rx.try_recv() {
            match ev {
                OsuEvent::Status(s) => self.osu_status = s,
                OsuEvent::SongsFolder(p) => self.detected_songs = Some(p),
                OsuEvent::MapSelected(p) => {
                    // Pas de changement de map pendant une génération.
                    let shown = self.loader.target().or(self.state.map.as_ref().map(|m| &m.path));
                    if self.generating.is_none() && shown != Some(&p) {
                        if p.exists() {
                            self.loader.request(p);
                        } else {
                            self.message = Some((
                                format!("Beatmap not found: {}. Check your Songs folder.", p.display()),
                                ERR,
                            ));
                        }
                    }
                }
            }
        }

        let c = ctx.clone();
        if let Some((path, loaded)) = self.loader.poll(move || c.request_repaint()) {
            self.show_map(path, loaded);
        }

        if let Some(rx) = &self.generating {
            if let Ok(res) = rx.try_recv() {
                self.generating = None;
                self.message = Some(match res {
                    GenerateResult::Done { osu_file, requires_dt } => {
                        let name = osu_file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let dt = if requires_dt { " Play it with DT!" } else { "" };
                        (format!("Map created: {name}.{dt} Press F5 in osu! if it doesn't show up."), OK)
                    }
                    GenerateResult::Failed(e) => (format!("The map couldn't be created: {e}"), ERR),
                });
            }
        }
    }

    /// À appeler après le dessin : répercute ce que l'utilisateur vient de changer.
    fn apply_changes(&mut self, ctx: &egui::Context) {
        // Étoiles : relance le calcul quand la map ou les réglages changent.
        if let Some(map) = &self.state.map {
            // Le pitch ne change pas les étoiles.
            let settings = EditSettings { change_pitch: false, ..self.state.edit_settings() };
            let same = self.computed_for.as_ref().is_some_and(|(m, s)| Arc::ptr_eq(m, &map.beatmap) && *s == settings);
            if !same {
                self.can_generate = self.state.can_generate();
                if self.can_generate {
                    self.stars.request(&map.beatmap, &settings);
                } else {
                    self.stars.set_known(map.original_stars);
                }
                self.computed_for = Some((map.beatmap.clone(), settings));
                // Le haut de la fenêtre a été dessiné avec les anciennes valeurs.
                ctx.request_repaint();
            }
        }
        let c = ctx.clone();
        self.stars.poll(move || c.request_repaint());

        // Pas d'écriture sur le disque à chaque image pendant qu'on glisse un curseur.
        if !ctx.input(|i| i.pointer.any_down()) {
            self.save_settings();
        }
    }

    fn save_settings(&mut self) {
        if self.state.settings != self.saved {
            self.saved = self.state.settings.clone();
            if let Err(e) = settings_file::save(&self.saved) {
                self.message = Some((format!("Settings not saved: {e}"), ERR));
                self.ctx.request_repaint();
            }
        }
    }

    fn generate(&mut self, ctx: &egui::Context) {
        let Some(map) = &self.state.map else { return };
        let settings = self.state.edit_settings();
        let needs_dt = self.state.values().is_some_and(|v| v.ar > 10.0 || v.od > 10.0);
        if needs_dt && !self.state.settings.high_ar_od_message_shown {
            self.state.settings.high_ar_od_message_shown = true;
            self.show_high_ar_popup = true;
        }
        let c = ctx.clone();
        self.generating = Some(spawn_generate(
            map.path.clone(),
            map.beatmap.clone(),
            settings,
            self.state.settings.high_quality_mp3,
            move || c.request_repaint(),
        ));
        self.message = Some(("Creating map...".into(), MUTED));
    }

    // ------------------------------------------------------------ dessin

    fn header(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        if self.state.map.is_none() {
            ui.label(RichText::new("No beatmap").size(20.0).strong());
            ui.label(RichText::new("Select a map in osu!, or drop a .osu file here.").color(MUTED));
        } else {
            ui.horizontal(|ui| {
                self.thumbnail_widget(ui);
                ui.vertical(|ui| self.map_info(ui));
            });
        }
        ui.add_space(6.0);
    }

    fn thumbnail_widget(&mut self, ui: &mut Ui) {
        let Some(map) = &mut self.state.map else { return };
        if self.thumbnail.as_ref().map(|(p, _)| p) != Some(&map.path) {
            // The pixels now live on the GPU: drop our copy.
            self.thumbnail = map.background.take().map(|(w, h, px)| {
                let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &px);
                (map.path.clone(), ui.ctx().load_texture("thumbnail", img, egui::TextureOptions::LINEAR))
            });
        }
        let Some(map) = &self.state.map else { return };
        let size = egui::vec2(160.0, 90.0);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter();
        match self.thumbnail.as_ref().filter(|(p, _)| p == &map.path) {
            Some((_, tex)) => {
                // Crop to 16:9 like osu! does.
                let [w, h] = tex.size().map(|v| v as f32);
                let target = size.x / size.y;
                let uv = if w / h > target {
                    let cut = (1.0 - target * h / w) / 2.0;
                    egui::Rect::from_min_max(egui::pos2(cut, 0.0), egui::pos2(1.0 - cut, 1.0))
                } else {
                    let cut = (1.0 - w / (target * h)) / 2.0;
                    egui::Rect::from_min_max(egui::pos2(0.0, cut), egui::pos2(1.0, 1.0 - cut))
                };
                egui::Image::new((tex.id(), size))
                    .uv(uv)
                    .corner_radius(8.0)
                    .paint_at(ui, rect);
            }
            None => {
                painter.rect_filled(rect, 8.0, Color32::from_rgb(48, 44, 54));
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, "no background", egui::FontId::proportional(12.0), MUTED);
            }
        }
    }

    fn map_info(&self, ui: &mut Ui) {
        if let Some(map) = &self.state.map {
            {
                let m = |k| map.beatmap.get("Metadata", k).unwrap_or("").trim().to_string();
                ui.label(RichText::new(format!("{} - {}", m("Artist"), m("Title"))).size(18.0).strong());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("[{}]", m("Version"))).size(15.0).color(ACCENT));
                    ui.label(RichText::new(format!("mapped by {}", m("Creator"))).color(MUTED));
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    star_badge(ui, map.original_stars.as_ref(), false);
                    ui.label(RichText::new("»").size(18.0).color(MUTED));
                    star_badge(ui, self.stars.result.as_ref(), self.stars.calculating);
                    if let Some(sr) = &self.stars.result {
                        if sr.aim > 0.0 {
                            ui.label(RichText::new(format!("aim {:.2} · speed {:.2} · {:.0}pp", sr.aim, sr.speed, sr.max_pp)).color(MUTED));
                        }
                    }
                });
            }
        }
        ui.add_space(6.0);
    }

    fn difficulty_section(&mut self, ui: &mut Ui) {
        section_title(ui, "Difficulty");
        egui::Grid::new("stats").num_columns(4).spacing([10.0, 10.0]).show(ui, |ui| {
            for stat in Stat::ALL {
                let control = *self.state.settings.stat(stat);
                let value = self.state.stat_value(stat);
                let mut v = value.unwrap_or(5.0);
                ui.label(RichText::new(stat.label()).strong().size(15.0));
                let enabled = value.is_some();
                let resp = ui.add_enabled(
                    enabled,
                    egui::Slider::new(&mut v, 0.0..=stat.max()).step_by(0.1).show_value(false).trailing_fill(true),
                );
                // Le curseur arrondit au dixième : on ignore cet arrondi, seul un vrai
                // mouvement de l'utilisateur compte.
                if resp.changed() && value.is_some_and(|old| (v - old).abs() > 0.05) {
                    self.state.set_stat(stat, v);
                }
                let text = value.map_or("-".into(), |v| format!("{v:.1}"));
                let color = match (stat, value) {
                    (Stat::Ar | Stat::Od, Some(v)) if v > 10.0 => WARN,
                    _ if control.value.is_some() => ACCENT,
                    _ => ui.visuals().text_color(),
                };
                ui.label(RichText::new(text).size(15.0).color(color).monospace());
                let lock_btn =
                    lock_button(ui, control.locked).on_hover_text("Lock: keep this value when switching maps");
                if lock_btn.clicked() {
                    self.state.toggle_lock(stat);
                }
                ui.end_row();
            }
        });
        if self.state.values().is_some_and(|v| v.ar > 10.0 || v.od > 10.0) {
            ui.label(RichText::new("AR/OD above 10: the map will have to be played with DT.").color(WARN).small());
        }
        ui.horizontal(|ui| {
            let s = &mut self.state.settings;
            ui.checkbox(&mut s.scale_ar, "Scale AR").on_hover_text("Scale AR with speed, like DT/HT");
            ui.checkbox(&mut s.scale_od, "Scale OD").on_hover_text("Scale OD with speed, like DT/HT");
            ui.checkbox(&mut s.hr_cs, "HR circle size").on_hover_text("CS × 1.3, like HR");
        });
    }

    fn speed_section(&mut self, ui: &mut Ui) {
        section_title(ui, "Speed");
        let bpm = self.state.map.as_ref().and_then(|m| m.bpm);
        ui.horizontal(|ui| {
            ui.label("BPM");
            match bpm {
                Some(b) if (b.max - b.min).abs() > 0.5 => {
                    ui.label(RichText::new(format!("{:.0} ({:.0}-{:.0})", b.main, b.min, b.max)).monospace());
                }
                Some(b) => {
                    ui.label(RichText::new(format!("{:.0}", b.main)).monospace());
                }
                None => {
                    ui.label("-");
                }
            }
            ui.label(RichText::new("»").color(MUTED));
            let mut new_bpm = self.bpm_edit.or(self.state.new_bpm()).unwrap_or(0.0);
            let resp = ui.add_enabled(
                bpm.is_some(),
                egui::DragValue::new(&mut new_bpm).range(30.0..=1000.0).speed(1.0).max_decimals(0),
            );
            if resp.changed() {
                self.bpm_edit = Some(new_bpm);
            }
            if resp.lost_focus() || resp.drag_stopped() || (resp.changed() && !resp.has_focus()) {
                if let Some(b) = self.bpm_edit.take() {
                    self.state.set_bpm(b);
                }
            }
            if let Some(b) = bpm {
                if (b.max - b.min).abs() > 0.5 {
                    let r = self.state.rate();
                    ui.label(RichText::new(format!("({:.0}-{:.0})", b.min * r, b.max * r)).color(MUTED));
                }
            }
            if lock_button(ui, self.state.settings.bpm_locked)
                .on_hover_text("Lock BPM: every map will be sped up or slowed down to reach it")
                .clicked()
            {
                self.state.toggle_bpm_lock();
            }
        });
        ui.horizontal(|ui| {
            let mut rate = self.state.rate();
            let slider = egui::Slider::new(&mut rate, MIN_RATE..=MAX_RATE)
                .step_by(0.01)
                .suffix("x")
                .fixed_decimals(2)
                .trailing_fill(true);
            let before = self.state.rate();
            if ui.add(slider).changed() && (rate - before).abs() > 0.005 {
                self.state.set_rate(rate);
            }
            for preset in [0.75, 1.0, 1.25, 1.5] {
                if ui.small_button(format!("{preset}x")).clicked() {
                    self.state.set_rate(preset);
                }
            }
        });
        ui.checkbox(&mut self.state.settings.change_pitch, "Change pitch (like NC)");
    }

    fn options_section(&mut self, ui: &mut Ui) {
        section_title(ui, "Options");
        ui.horizontal(|ui| {
            let s = &mut self.state.settings;
            ui.checkbox(&mut s.no_spinners, "No spinners");
            ui.checkbox(&mut s.high_quality_mp3, "High quality mp3");
        });
    }

    fn actions(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let busy = self.generating.is_some();
            let can = self.can_generate && !busy;
            let label = if busy { "Working..." } else { "Create map" };
            let btn = egui::Button::new(RichText::new(label).size(17.0).strong().color(Color32::WHITE))
                .fill(if can { ACCENT } else { Color32::from_gray(70) })
                .min_size(egui::vec2(200.0, 40.0));
            if ui.add_enabled(can, btn).clicked() {
                self.generate(ctx);
            }
            if busy {
                slow_spinner(ui);
            }
            if ui.add_sized([110.0, 40.0], egui::Button::new("Reset")).clicked() {
                self.state.reset();
                self.bpm_edit = None;
            }
        });
        if let Some((msg, color)) = &self.message {
            ui.add_space(4.0);
            ui.label(RichText::new(msg).color(*color));
        }
    }

    fn footer(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let connected = self.osu_status.starts_with("osu! :");
            ui.label(RichText::new("•").size(20.0).color(if connected { OK } else { MUTED }));
            ui.label(RichText::new(&self.osu_status).color(MUTED));
        });
        ui.horizontal(|ui| {
            if ui.button("Open .osu...").clicked() {
                let mut dialog = rfd::FileDialog::new().add_filter("Beatmap osu!", &["osu"]);
                if let Some(dir) = self.songs_folder() {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(p) = dialog.pick_file() {
                    self.loader.request(p);
                    self.ctx.request_repaint();
                }
            }
            if ui.button("Songs folder...").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    self.state.settings.songs_folder = Some(p.clone());
                    *self.songs_override.lock().unwrap() = Some(p);
                }
            }
            let songs = self.songs_folder().map(|p| p.display().to_string()).unwrap_or_else(|| "auto".into());
            ui.label(RichText::new(songs).small().color(MUTED)).on_hover_text("Songs folder in use");
        });
        ui.add_space(4.0);
    }

    fn songs_folder(&self) -> Option<PathBuf> {
        self.state.settings.songs_folder.clone().or_else(|| self.detected_songs.clone())
    }
}

impl eframe::App for TrainerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background(ctx);

        egui::TopBottomPanel::top("header").show(ctx, |ui| self.header(ui));
        egui::TopBottomPanel::bottom("footer").show(ctx, |ui| self.footer(ui));
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                self.difficulty_section(ui);
                ui.add_space(10.0);
                self.speed_section(ui);
                ui.add_space(10.0);
                self.options_section(ui);
                self.actions(ui, ctx);
            });
        });

        if self.show_high_ar_popup {
            egui::Window::new("AR/OD above 10")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("You chose an AR or OD above 10.");
                    ui.label("osu! doesn't allow that in a .osu file, so the map is created slower");
                    ui.label("and you need to play it with DoubleTime to get these values.");
                    if ui.button("Got it").clicked() {
                        self.show_high_ar_popup = false;
                    }
                });
        }
        // Pas de redessin périodique : egui redessine quand l'utilisateur agit, et
        // les tâches de fond réveillent la fenêtre quand elles ont du nouveau.
        self.apply_changes(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_settings();
    }
}

// ------------------------------------------------------------ petits éléments

fn section_title(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(13.0).strong().color(ACCENT));
    ui.separator();
}

/// Couleur des étoiles, proche du dégradé d'osu!.
pub fn star_color(stars: f64) -> Color32 {
    let stops: [(f64, [u8; 3]); 8] = [
        (0.0, [79, 192, 255]),
        (2.0, [79, 255, 213]),
        (2.7, [124, 255, 79]),
        (3.3, [246, 240, 92]),
        (4.2, [255, 128, 104]),
        (5.0, [255, 78, 111]),
        (6.0, [198, 69, 184]),
        (7.0, [101, 99, 222]),
    ];
    if stars >= 7.5 {
        return Color32::from_rgb(40, 40, 60);
    }
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if stars <= b {
            let t = ((stars - a) / (b - a)).clamp(0.0, 1.0);
            let mix = |i: usize| (ca[i] as f64 + (cb[i] as f64 - ca[i] as f64) * t) as u8;
            return Color32::from_rgb(mix(0), mix(1), mix(2));
        }
    }
    let c = stops[7].1;
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Indicateur d'attente à 8 images par seconde. Celui d'egui redessine toute la
/// fenêtre à la fréquence de l'écran, pendant que la conversion a besoin du CPU.
fn slow_spinner(ui: &mut Ui) {
    const DOTS: usize = 8;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
    let step = (ui.input(|i| i.time) * DOTS as f64) as usize % DOTS;
    for i in 0..DOTS {
        let age = (step + DOTS - i) % DOTS;
        let dir = egui::Vec2::angled(std::f32::consts::TAU * i as f32 / DOTS as f32);
        ui.painter().circle_filled(rect.center() + dir * 7.5, 1.8, ACCENT.gamma_multiply(1.0 - age as f32 * 0.11));
    }
    ui.ctx().request_repaint_after(Duration::from_millis(1000 / DOTS as u64));
}

/// Petit cadenas dessiné à la main (ouvert ou fermé), cliquable.
fn lock_button(ui: &mut Ui, locked: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
    let p = ui.painter();
    let hovered = resp.hovered();
    let color = if locked { LOCKED } else if hovered { Color32::from_gray(200) } else { MUTED };
    if locked || hovered {
        p.rect_filled(rect, 5.0, Color32::from_white_alpha(if locked { 18 } else { 10 }));
    }
    let c = rect.center();
    // Corps du cadenas
    let body = egui::Rect::from_center_size(c + egui::vec2(0.0, 3.0), egui::vec2(12.0, 9.0));
    p.rect_filled(body, 2.0, color);
    // Anse : demi-cercle, décalée vers le haut quand le cadenas est ouvert
    let lift = if locked { 0.0 } else { 3.5 };
    let center = egui::pos2(c.x, body.top() - 2.0 - lift);
    let r = 4.0;
    let mut pts: Vec<egui::Pos2> = vec![egui::pos2(center.x - r, body.top())];
    for i in 0..=12 {
        let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
        pts.push(egui::pos2(center.x + r * a.cos(), center.y + r * a.sin()));
    }
    if locked {
        pts.push(egui::pos2(center.x + r, body.top()));
    }
    p.add(egui::Shape::line(pts, egui::Stroke::new(2.0_f32, color)));
    resp
}

fn star_badge(ui: &mut Ui, sr: Option<&StarRating>, calculating: bool) {
    let (text, fill) = match sr {
        Some(sr) => (format!("★ {:.2}", sr.stars), star_color(sr.stars)),
        None if calculating => ("★ ...".into(), Color32::from_gray(80)),
        None => ("★ ?".into(), Color32::from_gray(80)),
    };
    let text_color = if sr.is_some_and(|s| s.stars < 6.5) { Color32::from_gray(20) } else { Color32::WHITE };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).strong().size(15.0).color(text_color));
        });
}

fn setup_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.selection.bg_fill = ACCENT;
    visuals.slider_trailing_fill = true;
    visuals.hyperlink_color = ACCENT;
    visuals.widgets.hovered.bg_stroke.color = ACCENT;
    visuals.panel_fill = Color32::from_rgb(30, 28, 34);
    visuals.window_fill = Color32::from_rgb(36, 34, 40);
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.slider_width = 260.0;
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
    });

}
