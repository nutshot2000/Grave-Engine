//! Keelwatch: a pause-and-command ship duel in a simulated material cutaway.
#[path = "keelwatch/fight.rs"]
mod fight;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Stroke, Vec2};
use fight::{CHARGE, Fight, NAMES, ROOMS, SHIELD};
use grave_engine::{
    input::Input,
    render::{Renderer, View},
    sound::Player,
};
use std::time::Instant;
const KEYS: &str = include_str!("../../assets/input/keelwatch.input");
const ICE: Color32 = Color32::from_rgb(111, 228, 211);
const AMBER: Color32 = Color32::from_rgb(255, 188, 103);
const CREW: [Color32; 3] = [ICE, AMBER, Color32::from_rgb(192, 158, 255)];
struct Bridge {
    f: Fight,
    input: Input,
    renderer: Renderer,
    texture: Option<egui::TextureHandle>,
    sound: Player,
    crew: usize,
    room: usize,
    last: Instant,
    debt: f32,
}
impl Bridge {
    fn new() -> Self {
        let input = Input::load_or("assets/input/keelwatch.input", KEYS).unwrap_or_else(|e| {
            eprintln!("{e}");
            let mut i = Input::parse(KEYS).unwrap();
            i.connect_controllers();
            i
        });
        Self {
            f: Fight::new(),
            input,
            renderer: Renderer::default(),
            texture: None,
            sound: Player::new(),
            crew: 0,
            room: 0,
            last: Instant::now(),
            debt: 0.,
        }
    }
    fn restart(&mut self) {
        self.f = Fight::new();
        self.crew = 0;
        self.room = 0;
        self.debt = 0.;
    }
    fn controls(&mut self, ctx: &egui::Context) {
        self.input.update(ctx);
        if self.input.pressed("restart") && self.f.over() {
            self.restart();
        }
        if self.f.over() {
            return;
        }
        if self.input.pressed("pause") {
            self.f.paused = !self.f.paused;
        }
        if self.input.pressed("crew") {
            self.crew = (self.crew + 1) % 3;
        }
        if self.input.pressed("room") {
            self.room = (self.room + 1) % 4;
        }
        if self.input.pressed("previous") {
            self.room = (self.room + 3) % 4;
        }
        if self.input.pressed("order") {
            self.f.order(self.crew, self.room);
        }
        if self.input.pressed("power") {
            self.f.toggle(self.room);
        }
        if self.input.pressed("fire") {
            self.f.fire();
        }
    }
    fn chart(&mut self, ui: &mut egui::Ui) {
        let scale =
            (ui.available_width() / 248.).min((ui.ctx().content_rect().height() * 0.51) / 100.);
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(248. * scale, 100. * scale), egui::Sense::hover());
        let point = |x: f32, y: f32| rect.min + Vec2::new(x, y) * scale;
        let bounds = |x: f32, y: f32, w: f32, h: f32| {
            Rect::from_min_size(point(x, y), Vec2::new(w, h) * scale)
        };
        self.renderer.light(&self.f.sim);
        let rgba = self
            .renderer
            .draw(&self.f.sim.world, &self.f.mats, View::default());
        let img = egui::ColorImage::from_rgba_unmultiplied([248, 100], rgba);
        let tex = self.texture.get_or_insert_with(|| {
            ui.ctx()
                .load_texture("keelwatch", img.clone(), egui::TextureOptions::NEAREST)
        });
        tex.set(img, egui::TextureOptions::NEAREST);
        let p = ui.painter().clone();
        p.image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            Color32::WHITE,
        );
        let label = |x, y, t: &str, c| {
            p.text(
                point(x, y),
                Align2::LEFT_TOP,
                t,
                FontId::monospace((3. * scale).clamp(10., 16.)),
                c,
            );
        };
        label(7., 5., "KESTREL   /   SALVAGE TUG", ICE);
        label(174., 14., "RED KITE   /   RAIDER", AMBER);
        label(175., 76., &format!("HULL   {} / 8", self.f.enemy), AMBER);
        for x in [54., 59.] {
            p.line_segment([point(x, 51.), point(x, 79.)], Stroke::new(1., AMBER));
        }
        for y in (52..80).step_by(3) {
            p.line_segment(
                [point(54., y as f32), point(59., y as f32)],
                Stroke::new(1., AMBER),
            );
        }
        for (i, name) in ROOMS.iter().enumerate() {
            let x = if i % 2 == 0 { 25. } else { 80. };
            let y = if i < 2 { 29. } else { 56. };
            let area = bounds(x, y, 50., 24.);
            let resp = ui.interact(area, ui.scope_id().with(("room", i)), egui::Sense::click());
            if resp.clicked() {
                self.room = i;
                self.f.order(self.crew, i);
            }
            let color = if self.f.integrity[i] < 40 || self.f.hot[i] {
                AMBER
            } else {
                Color32::WHITE
            };
            if self.room == i || resp.hovered() {
                p.rect_stroke(area, 0., Stroke::new(1., ICE), egui::StrokeKind::Inside);
            }
            let title = format!(
                "{}  {}% {}",
                name.to_uppercase(),
                self.f.integrity[i],
                if self.f.hot[i] { "FIRE" } else { "" }
            );
            p.rect_filled(
                bounds(x + 1., y + 1., 47., 5.),
                0.,
                Color32::from_black_alpha(175),
            );
            label(x + 2., y + 1., &title, color);
        }
        for (i, c) in self.f.crew.iter().enumerate() {
            // Offset stacked crew so all three remain visible at the same console.
            let x = c.x + i as f32 * 2.;
            let y = c.y;
            p.rect_filled(bounds(x - 1.4, y - 5.5, 3., 3.3), 0., CREW[i]);
            p.rect_filled(
                bounds(x - 1., y - 8., 2.4, 2.5),
                0.,
                Color32::from_rgb(224, 212, 184),
            );
            p.rect_filled(
                bounds(x, y - 7.5, 1.7, 0.8),
                0.,
                Color32::from_rgb(34, 62, 76),
            );
            for dx in [-1.2, 0.6] {
                p.rect_filled(bounds(x + dx, y - 2.2, 1., 2.2), 0., CREW[i]);
            }
            if i == self.crew {
                p.circle_filled(point(x, y - 10.), scale * 0.65, CREW[i]);
            }
        }
        if self.f.beam > 0 {
            p.line_segment(
                [point(136., 20.), point(207., 48.)],
                Stroke::new(scale, ICE),
            );
        }
        if self.f.impact > 0 {
            let (x, y) = self.f.impact_at;
            p.line_segment([point(177., 48.), point(x, y)], Stroke::new(scale, AMBER));
        }
    }
    fn console(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(ICE, "CREW");
            for (i, name) in NAMES.iter().enumerate() {
                let c = &self.f.crew[i];
                if ui
                    .selectable_label(
                        self.crew == i,
                        RichText::new(format!(
                            "{}  {} {}",
                            name,
                            if c.arrived() { "·" } else { "→" },
                            ROOMS[c.dest]
                        ))
                        .color(CREW[i]),
                    )
                    .clicked()
                {
                    self.crew = i;
                }
            }
            ui.label("Select crew, then click their destination on the ship.");
        });
        ui.horizontal_wrapped(|ui| {
            let used = self.f.power.iter().filter(|p| **p).count();
            ui.colored_label(ICE, format!("POWER  {used}/{}", self.f.capacity()));
            for (i, name) in ROOMS[..3].iter().enumerate() {
                if ui
                    .selectable_label(
                        self.f.power[i],
                        format!("{}  {}", name, if self.f.power[i] { "ON" } else { "OFF" }),
                    )
                    .clicked()
                {
                    self.f.toggle(i);
                }
            }
            ui.label(format!(
                "Shield {}%   Evasion {}%",
                self.f.shield * 100 / SHIELD,
                self.f.evade / 3
            ));
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.f.queued {
                    "Cancel shot"
                } else {
                    "Queue shot  [F]"
                })
                .clicked()
            {
                self.f.fire();
            }
            ui.add(
                egui::ProgressBar::new(self.f.charge as f32 / CHARGE as f32)
                    .desired_width(135.)
                    .fill(ICE)
                    .text("Gun charge"),
            );
            ui.label("Crew the guns, power gunnery and queue each shot.");
        });
    }
}
impl eframe::App for Bridge {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ui.painter()
            .rect_filled(ui.max_rect(), 0., Color32::from_rgb(15, 24, 35));
        ui.style_mut().visuals = egui::Visuals::dark();
        self.controls(&ctx);
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.16);
        self.last = now;
        if self.f.paused || self.f.over() {
            self.debt = 0.;
        } else {
            self.debt += dt * 60.;
            while self.debt >= 1. {
                self.f.step();
                self.debt -= 1.;
            }
        }
        let speed = if self.f.paused || self.f.over() {
            0.
        } else {
            1.
        };
        self.sound
            .listen(&mut self.f.sim, &self.f.mats, (0., 0., 248., 100.), speed);
        egui::ScrollArea::vertical().show(ui,|ui|{
            ui.add_space(5.);
            ui.horizontal_wrapped(|ui|{
                ui.heading("KEELWATCH");ui.label("Kestrel intercept");ui.separator();
                ui.strong(format!("Hull  {} / 8",self.f.hull.max(0)));
                if self.f.over(){if ui.button("Fight again  [R]").clicked(){self.restart();}}
                else if ui.button(if self.f.paused{"Resume  [Space]"}else{"Pause  [Space]"}).clicked(){self.f.paused=!self.f.paused;}
            });
            let status=if self.f.enemy<=0{"VICTORY   /   The Red Kite has broken apart.".into()}
                else if self.f.hull<=0{"HULL LOST   /   Kestrel is adrift.".into()}
                else{format!("{}   /   {} → {} in {:.1}s",if self.f.paused{"TACTICAL PAUSE"}else{"LIVE"},if self.f.piercing(){"Piercing shot"}else{"Shieldable volley"},ROOMS[self.f.target()],self.f.clock as f32/60.)};
            ui.label(RichText::new(status).monospace().color(AMBER));
            self.chart(ui);
            ui.add_space(4.);
            ui.strong(&self.f.notice);
            if self.f.integrity[3]<40 {ui.colored_label(AMBER,"Reactor critical • Losing hull until a crew member repairs it to 40%. Restore shed power manually.");}
            ui.separator();ui.add_enabled_ui(!self.f.over(),|ui|self.console(ui));ui.separator();
            ui.small(if self.input.controller().is_some(){"Start pause · RB crew · D-pad room · A assign · X power · RT queue shot · Back retry"}else{"Space pause · Tab crew · A/D room · Enter assign · P power · F queue shot · R retry after battle"});
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
}
fn main() -> eframe::Result {
    eframe::run_native(
        "Keelwatch — Grave Engine",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1120., 690.])
                .with_min_inner_size([680., 480.]),
            ..Default::default()
        },
        Box::new(|cc| {
            cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
            Ok(Box::new(Bridge::new()))
        }),
    )
}
