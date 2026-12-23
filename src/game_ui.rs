//! What a player sees: characters, pickups, signs and the rules' numbers
//! (shared with the editor), and the window that plays a game file.

use crate::game::{Ask, Game, PROGRESS, Screen};
use crate::physics::Controls;
use crate::sim::Sim;
use crate::{Materials, input::Input};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use std::path::{Path, PathBuf};

const GOLD: Color32 = Color32::from_rgb(255, 214, 120);
const PALE: Color32 = Color32::from_rgb(226, 229, 235);
const KEYS: &str = include_str!("../assets/input/game.input");

/// Characters drawn as their (sharp, full resolution) animation frames.
#[derive(Default)]
pub struct Characters {
    textures: std::collections::HashMap<(PathBuf, String, usize), TextureHandle>,
}

impl Characters {
    /// `origin`: where the world's top left corner is on screen; `scale`:
    /// points per cell.
    pub fn draw(&mut self, ctx: &egui::Context, painter: &egui::Painter, sim: &Sim, mats: &Materials, origin: Pos2, scale: f32) {
        let body_h = crate::physics::actor_height();
        for a in sim.physics.actor_status() {
            if let Some(c)=&a.creature {
                if !a.dead {
                    let normal=a.surface.map_or((0.,-1.),|s|s.normal);let center=(a.x,a.y+(16.-a.body_height)*0.5);let gap=c.species.height*0.5+3.;
                    let at=origin+Vec2::new((center.0+normal.0*gap)*scale,(center.1+normal.1*gap)*scale);let width=(12.0*scale).max(35.0);
                    let (label,align)=if normal.1>0.5 {(at+Vec2::new(0.,7.),egui::Align2::CENTER_TOP)}else if normal.0.abs()>0.5 {(at+Vec2::new(normal.0*(width*0.5+5.),0.),if normal.0<0. {egui::Align2::RIGHT_CENTER}else{egui::Align2::LEFT_CENTER})}else{(at-Vec2::new(0.,7.),egui::Align2::CENTER_BOTTOM)};
                    let r=Rect::from_center_size(at,Vec2::new(width,4.0));painter.rect_filled(r,1.0,Color32::from_black_alpha(180));let mut fill=r;fill.set_width(width*(a.health/c.species.health).clamp(0.0,1.0));painter.rect_filled(fill,1.0,if c.mood==crate::creatures::Mood::Windup {Color32::from_rgb(255,95,60)}else{Color32::from_rgb(185,155,95)});
                    painter.text(label,align,format!("{} · {}",c.label(),c.mood.name()),egui::FontId::proportional(12.0),if c.mood==crate::creatures::Mood::Windup {Color32::LIGHT_RED}else{Color32::from_rgb(220,205,165)});
                }
                continue;
            }
            // Soaked (water, oil) or on fire: an icon over the head says so.
            if let Some(s) = a.soak
                && !a.dead
            {
                let head = origin + Vec2::new(a.x * scale, (a.y - body_h as f32 / 2.0 - 3.5) * scale);
                let r = (scale * 1.6).clamp(5.0, 11.0);
                if s.burning {
                    let f = (sim.world.frame / 3 % 2) as u8;
                    painter.circle_filled(head, r * 1.15, Color32::from_rgb(255, 120 + 60 * f, 20));
                    painter.text(head, egui::Align2::CENTER_CENTER, "🔥", egui::FontId::proportional(r * 1.6), Color32::from_rgb(255, 240, 200));
                } else {
                    let c = mats.get(s.liquid).color;
                    let alpha = (90.0 + 165.0 * s.amount) as u8;
                    // A drop: a circle with a point on top.
                    let col = Color32::from_rgba_unmultiplied(c[0].saturating_add(40), c[1].saturating_add(40), c[2].saturating_add(40), alpha);
                    painter.add(egui::Shape::convex_polygon(vec![head + Vec2::new(0.0, -r * 1.7), head + Vec2::new(r * 0.86, -r * 0.5), head + Vec2::new(-r * 0.86, -r * 0.5)], col, egui::Stroke::NONE));
                    painter.circle(head, r, col, egui::Stroke::new(1.0, Color32::from_white_alpha(alpha / 2)));
                }
            }
            let Some(look) = &a.look else { continue };
            let (frame, label, index) = look.sample(&a.anim, a.anim_time, a.blend.as_ref());
            let key = (look.dir.clone(), label.to_string(), index);
            let tex = self.textures.entry(key).or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied([frame.w, frame.h], &frame.rgba);
                ctx.load_texture(format!("{}/{}/{index}", look.name, a.anim), img, TextureOptions::LINEAR)
            });
            let base_cpp = look.cells_per_px(body_h);
            let cpp = base_cpp * frame.scale;
            let feet = a.y + body_h as f32 / 2.0 + a.visual_offset.1;
            let left = a.x + a.visual_offset.0 - frame.w as f32 * cpp / 2.0;
            let top = feet - look.feet * base_cpp;
            let r = Rect::from_min_size(
                origin + Vec2::new(left * scale, top * scale),
                Vec2::new(frame.w as f32 * cpp * scale, frame.h as f32 * cpp * scale),
            );
            let mirror = (a.facing < 0.0) == look.faces_right;
            let uv = if mirror {
                Rect::from_min_max(Pos2::new(1.0, 0.0), Pos2::new(0.0, 1.0))
            } else {
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
            };
            // Hurt: flash red.
            let tint = if a.hurt_by.is_some() && !a.dead && (sim.world.frame / 5).is_multiple_of(2) {
                Color32::from_rgb(255, 150, 150)
            } else if let Some(s) = a.soak {
                // Soaked: tinted towards the liquid and darker; on fire, flickering orange.
                if s.burning {
                    let f = (sim.world.frame / 3 % 2) as f32;
                    Color32::from_rgb(255, (170.0 + 40.0 * f) as u8, 110)
                } else {
                    let c = mats.get(s.liquid).color;
                    let k = 0.45 * s.amount;
                    let mix = |v: u8| ((255.0 * (1.0 - k) + v as f32 * k) * (1.0 - 0.2 * s.amount)) as u8;
                    Color32::from_rgb(mix(c[0]), mix(c[1]), mix(c[2]))
                }
            } else {
                Color32::WHITE
            };
            painter.image(tex.id(), r, uv, tint);
        }    }
}

/// Text with a dark edge, readable on anything.
fn words(p: &egui::Painter, at: Pos2, align: Align2, text: &str, size: f32, color: Color32) -> Rect {
    let dark = Color32::from_black_alpha((color.a() as f32 * 0.8) as u8);
    for d in [(-1.2, 0.0), (1.2, 0.0), (0.0, -1.2), (0.0, 1.4)] {
        p.text(at + Vec2::new(d.0, d.1), align, text, FontId::proportional(size), dark);
    }
    p.text(at, align, text, FontId::proportional(size), color)
}

/// Text on a soft dark plate, wrapped to `width`. Returns its box.
fn plate(p: &egui::Painter, top: Pos2, text: &str, size: f32, color: Color32, width: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), FontId::proportional(size), color, width);
    job.halign = egui::Align::Center;
    let g = p.layout_job(job);
    let r = Rect::from_center_size(top + Vec2::new(0.0, g.size().y / 2.0), g.size());
    p.rect_filled(r.expand2(Vec2::new(12.0, 6.0)), 6.0, Color32::from_black_alpha((color.a() as f32 * 0.6) as u8));
    p.galley(top, g, color);
    r
}

/// One pickup's picture, `size` points per dot, centred on `at`.
pub fn draw_icon(p: &egui::Painter, icon: crate::rules::Icon, color: [u8; 3], at: Pos2, dot: f32) {
    let light = |k: f32| Color32::from_rgb((color[0] as f32 * k).min(255.0) as u8, (color[1] as f32 * k).min(255.0) as u8, (color[2] as f32 * k).min(255.0) as u8);
    for (y, row) in icon.picture().iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            let col = match c {
                '#' => light(1.0),
                '+' => Color32::from_rgb(color[0] / 2 + 127, color[1] / 2 + 127, color[2] / 2 + 127),
                '-' => light(0.55),
                _ => continue,
            };
            let min = at + Vec2::new(x as f32 - 4.5, y as f32 - 4.5) * dot;
            p.rect_filled(Rect::from_min_size(min, Vec2::splat(dot + 0.3)), 0.0, col);
        }
    }
}

/// Pickups (bobbing, softly glowing) and signs in the world.
pub fn draw_things(p: &egui::Painter, sim: &Sim, origin: Pos2, scale: f32) {
    let at = |x: f32, y: f32| origin + Vec2::new(x, y) * scale;
    let seen = p.clip_rect().expand(12.0 * scale);
    for g in &sim.rules.signs {
        if seen.contains(at(g.x, g.y)) {
            words(p, at(g.x, g.y), Align2::CENTER_CENTER, &g.text, (scale * 3.2).clamp(10.0, 26.0), Color32::from_rgb(240, 232, 208));
        }
    }
    for i in &sim.rules.pickups {
        let bob = (sim.world.frame as f32 * 0.06 + i.x * 0.3).sin() * 0.8;
        let c = at(i.x, i.y + bob);
        if !seen.contains(c) { continue; }
        for (r, a) in [(9.0, 14), (6.5, 22)] {
            p.circle_filled(c, r * scale, Color32::from_rgba_unmultiplied(i.color[0], i.color[1], i.color[2], a));
        }
        draw_icon(p, i.icon, i.color, c, scale * 0.85);
    }
}

/// The goal, counts, countdowns and messages, over the view.
pub fn draw_rules(p: &egui::Painter, r: Rect, sim: &Sim) {
    let rules = &sim.rules;
    if !rules.goal.is_empty() && rules.result.is_none() {
        plate(p, r.center_top() + Vec2::new(0.0, 12.0), &rules.goal, 16.0, PALE, r.width() * 0.4);
    }
    let mut at = r.right_top() + Vec2::new(-16.0, 12.0);
    for (label, left) in rules.countdowns() {
        let hurry = left < 10.0 && (left * 4.0) as u32 % 2 == 0;
        let color = if hurry { Color32::from_rgb(255, 120, 90) } else { PALE };
        at.y = words(p, at, Align2::RIGHT_TOP, &format!("{label}  {}:{:02}", left.ceil() as u32 / 60, left.ceil() as u32 % 60), 22.0, color).bottom() + 2.0;
    }
    for c in &rules.counts {
        let Some(label) = &c.show else { continue };
        let (text, done) = match c.of { Some(of) => (format!("{label}  {} / {of}", c.value), c.value >= of), None => (format!("{label}  {}", c.value), false) };
        at.y = words(p, at, Align2::RIGHT_TOP, &text, 20.0, if done { GOLD } else { PALE }).bottom() + 2.0;
    }
    if let Some((text, left)) = &rules.message {
        let a = (*left as f32 / 30.0).min(1.0);
        plate(p, r.center_bottom() - Vec2::new(0.0, r.height() * 0.2), text, 19.0, GOLD.gamma_multiply(a), r.width() * 0.6);
    }
}

/// The window that plays a game.
pub struct Player {
    pub game: Game,
    input: Input,
    sound: crate::sound::play::Player,
    renderer: crate::render::Renderer,
    texture: Option<TextureHandle>,
    characters: Characters,
    camera: crate::camera::Camera,
    clock: f32,
    ask: Ask,
    pressed_tool: bool,
    /// For agents: a picture of the window after some frames, then close.
    pub shot: Option<Shot>,
}

/// Take a picture of the window (`--play GAME --shot FILE`): `level` 0 = the
/// title screen, `walk` is held meanwhile.
pub struct Shot { pub file: PathBuf, pub frames: u32, pub level: usize, pub walk: f32 }

impl Player {
    pub fn new(game: Game) -> Player {
        let input = Input::load_or("assets/input/game.input", KEYS).unwrap_or_else(|e| {
            eprintln!("{e}");
            Input::parse(KEYS).expect("the built-in keys")
        });
        Player::with(game, input, crate::sound::play::Player::new())
    }
    /// For tests: no controller, no sound.
    pub fn quiet(game: Game) -> Player {
        Player::with(game, Input::parse(KEYS).expect("the built-in keys"), crate::sound::play::Player::silent())
    }
    fn with(game: Game, input: Input, sound: crate::sound::play::Player) -> Player {
        Player { game, input, sound, renderer: Default::default(), texture: None, characters: Default::default(), camera: Default::default(), clock: 0.0, ask: Ask { aim: (1.0, 0.0), ..Default::default() }, pressed_tool: false, shot: None }
    }

    /// Jump the camera straight to the player (a new level, a restart).
    fn cut(&mut self) {
        self.camera = Default::default();
        self.clock = 0.0;
    }

    /// Advance the game by `dt` seconds of real time.
    fn play(&mut self, dt: f32) {
        let i = &self.input;
        let roped = self.game.sim.physics.player_status().is_some_and(|p| p.rope.is_some());
        self.ask.controls = Controls {
            walk: i.axis("walk"),
            jump: i.down("jump"),
            thrust: i.down("thrust"),
            drop: i.down("drop"),
            crouch: i.down("crouch"),
            roll: i.down("roll"),
        };
        self.pressed_tool |= i.pressed("tool");
        self.ask.vent = i.down("vent");
        if roped {
            self.game.sim.physics.hold_grapple(&self.game.sim.world, &self.game.mats, self.ask.aim, i.down("grapple"), i.pressed("grapple"));
            self.game.sim.physics.reel_rope(i.axis("reel"));
        }
        if self.game.info.tools && i.pressed("tool_next") { self.game.sim.supplies.cycle(&self.game.catalog); }
        self.clock = (self.clock + dt * self.game.sim.camera.time_scale()).min(4.0 / 60.0);
        while self.clock >= 1.0 / 60.0 {
            self.clock -= 1.0 / 60.0;
            self.ask.tool = self.input.down("tool") || std::mem::take(&mut self.pressed_tool);
            self.game.step(&self.ask);
        }
    }

    /// The world, drawn to fill `r`.
    fn draw_world(&mut self, ui: &egui::Ui, r: Rect, dt: f32) {
        let ctx = ui.ctx();
        let (w, h) = (self.game.sim.world.w as f32, self.game.sim.world.h as f32);
        let fit = (r.width() / w).min(r.height() / h).max(0.05);
        let player = self.game.sim.physics.player_status();
        let vehicle = self.game.sim.follow.and_then(|id| self.game.sim.physics.spec_of(&self.game.sim.world, id));
        // The scene's own zoom, or close enough to see the player well.
        let near = if self.game.sim.zoom > 0.0 { self.game.sim.zoom } else { (r.width() / fit / 240.0).max(1.0) };
        let (want, speed) = match (&vehicle, &player) {
            (Some(b), _) => ((b.x, b.y, near), (b.vx, b.vy)),
            (None, Some(p)) => ((p.x, p.y - 6.0, near), (0.0, 0.0)),
            (None, None) => ((w / 2.0, h / 2.0, 1.0), (0.0, 0.0)),
        };
        let v = self.camera.update(&self.game.sim, want, speed, dt);
        let scale = (fit * v.zoom).max(0.05);
        let half = (r.width() / scale / 2.0, r.height() / scale / 2.0);
        let inside = |c: f32, half: f32, size: f32| if half * 2.0 >= size { size / 2.0 } else { c.clamp(half, size - half) };
        let (cx, cy) = (inside(v.x, half.0, w), inside(v.y, half.1, h));
        let origin = r.center() - Vec2::new(cx + v.shake.0, cy + v.shake.1) * scale;
        let sim = &mut self.game.sim;
        sim.weather_view = Some((cx - half.0 - 25.0, cy - half.1, cx + half.0 + 25.0, cy + half.1));
        self.renderer.light(sim);
        self.renderer.set_camera(cx, cy);
        let win = crate::render::view_window(&sim.world, (cx, cy), (half.0 + v.shake.0.abs(), half.1 + v.shake.1.abs()), 4.0);
        let image = egui::ColorImage::from_rgba_unmultiplied([win.2, win.3], self.renderer.draw_window(&sim.world, &self.game.mats, Default::default(), win));
        match &mut self.texture {
            Some(t) if t.size() == [win.2, win.3] => t.set(image, TextureOptions::NEAREST),
            _ => self.texture = Some(ctx.load_texture("game", image, TextureOptions::NEAREST)),
        }
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, Color32::from_rgb(8, 8, 12));
        let shown = Rect::from_min_size(origin + Vec2::new(win.0 as f32, win.1 as f32) * scale, Vec2::new(win.2 as f32, win.3 as f32) * scale);
        p.image(self.texture.as_ref().unwrap().id(), shown, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        draw_things(&p, sim, origin, scale);
        self.characters.draw(ctx, &p, sim, &self.game.mats, origin, scale);

        // Where the player points: the right stick, or the mouse.
        let stick = (self.input.axis("aim_x"), self.input.axis("aim_y"));
        if let Some(a) = &player {
            let from = crate::tool_pose::shoulder(a);
            let mouse = ctx.input(|i| i.pointer.hover_pos()).map(|m| ((m.x - origin.x) / scale - from.0, (m.y - origin.y) / scale - from.1));
            let d = if stick.0.hypot(stick.1) > 0.2 { stick } else { mouse.unwrap_or(self.ask.aim) };
            let n = d.0.hypot(d.1);
            if n > 0.1 { self.ask.aim = (d.0 / n, d.1 / n); }
            if self.game.info.tools || a.rope.is_some() {
                crate::cave_ui::equipment(&p, &self.game.sim, &self.game.mats, &self.game.catalog, self.ask.aim, self.ask.tool, scale, |(x, y)| origin + Vec2::new(x, y) * scale);
            }
        }
        let quiet = if self.game.screen == Screen::Playing { self.game.sim.camera.time_scale() } else { 0.0 };
        self.sound.listen(&mut self.game.sim, &self.game.mats, (cx - half.0, cy - half.1, cx + half.0, cy + half.1), quiet);
    }

    /// Health, breath, lives and tool, top left.
    fn draw_status(&self, p: &egui::Painter, r: Rect) {
        let mut at = r.min + Vec2::new(16.0, 14.0);
        let mut bar = |frac: f32, color: Color32, label: &str| {
            let b = Rect::from_min_size(at, Vec2::new(180.0, 13.0));
            p.rect_filled(b, 4.0, Color32::from_black_alpha(170));
            let mut fill = b.shrink(2.0);
            fill.set_width(fill.width() * frac.clamp(0.0, 1.0));
            p.rect_filled(fill, 3.0, color);
            if !label.is_empty() { words(p, b.right_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, label, 13.0, PALE); }
            at.y += 18.0;
        };
        let Some(a) = self.game.sim.physics.player_status() else { return };
        let flash = a.hurt_by.is_some() && (self.game.sim.world.frame / 6).is_multiple_of(2);
        bar(a.health / 100.0, if flash { Color32::from_rgb(255, 230, 120) } else { Color32::from_rgb(220, 60, 60) }, a.hurt_by.unwrap_or(""));
        if a.breath < 10.0 { bar(a.breath / 10.0, Color32::from_rgb(90, 170, 255), "breath"); }
        if let Some((fuel, full)) = a.jet_fuel { bar(fuel / full, Color32::from_rgb(85, 200, 230), "jetpack"); }
        if a.soak.as_ref().is_some_and(|s| s.burning) { bar(1.0, Color32::from_rgb(255, 140, 30), "on fire! find water"); }
        if let Some(n) = self.game.lives_left() {
            for k in 0..n.min(12) { draw_icon(p, crate::rules::Icon::Heart, [240, 80, 95], at + Vec2::new(9.0 + k as f32 * 22.0, 10.0), 2.0); }
            at.y += 24.0;
        }
        if self.game.info.tools {
            let tool = self.game.catalog.tool(&self.game.sim.supplies.equipped).map_or("Drill", |t| t.title.as_str());
            words(p, at, Align2::LEFT_TOP, &format!("{tool}  (Q changes)"), 14.0, PALE);
        }
    }

    /// The title, pause, won and lost screens.
    fn menu(&mut self, ui: &mut egui::Ui, r: Rect) {
        let g = &self.game;
        if g.screen == Screen::Playing { return; }
        ui.painter_at(r).rect_filled(r, 0.0, Color32::from_black_alpha(if g.screen == Screen::Title { 150 } else { 170 }));
        let level = &g.info.levels[g.level].name;
        let (title, line) = match &g.screen {
            Screen::Title => (g.info.title.clone(), g.info.about.clone()),
            Screen::Paused => ("Paused".into(), level.clone()),
            Screen::Won => ("Level complete".into(), level.clone()),
            Screen::Lost(why) => ("Try again".into(), why.clone()),
            Screen::Finished => ("The end".into(), format!("You finished {}!", g.info.title)),
            Screen::Playing => return,
        };
        let enter = self.input.pressed("confirm");
        let restart = self.input.pressed("restart") && g.screen != Screen::Title;
        #[derive(Clone, Copy)]
        enum Do { Play(usize), Next, Resume, Title }
        let mut act = None;
        let area = Rect::from_center_size(r.center(), Vec2::new((r.width() * 0.8).min(760.0), r.height() * 0.8));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
            let text = |s: &str, size: f32, c: Color32| egui::RichText::new(s).size(size).color(c);
            ui.add_space(area.height() * 0.12);
            ui.label(text(&title, 52.0, GOLD).strong());
            ui.add_space(6.0);
            ui.label(text(&line, 20.0, PALE));
            ui.add_space(26.0);
            let mut button = |ui: &mut egui::Ui, label: &str, what: Do| {
                if ui.add(egui::Button::new(text(label, 20.0, Color32::WHITE)).fill(Color32::from_rgb(52, 62, 84)).min_size(Vec2::new(260.0, 42.0))).clicked() { act = Some(what); }
                ui.add_space(6.0);
            };
            match &g.screen {
                Screen::Title => {
                    let main = if g.reached > 0 { format!("Continue: {}", g.info.levels[g.reached].name) } else { "Play".to_string() };
                    button(ui, &main, Do::Play(g.reached));
                    if enter { act = Some(Do::Play(g.reached)); }
                    if g.reached > 0 {
                        ui.add_space(8.0);
                        ui.label(text("Levels", 15.0, PALE));
                        for n in 0..=g.reached {
                            if ui.button(text(&format!("{}  {}", n + 1, g.info.levels[n].name), 16.0, PALE)).clicked() { act = Some(Do::Play(n)); }
                        }
                    }
                }
                Screen::Paused => {
                    button(ui, "Resume", Do::Resume);
                    button(ui, "Restart level  (R)", Do::Play(g.level));
                    button(ui, "Title screen", Do::Title);
                    if enter { act = Some(Do::Resume); }
                }
                Screen::Won => {
                    button(ui, "Next level", Do::Next);
                    button(ui, "Play it again  (R)", Do::Play(g.level));
                    if enter { act = Some(Do::Next); }
                }
                Screen::Lost(_) => {
                    button(ui, "Restart level  (R)", Do::Play(g.level));
                    button(ui, "Title screen", Do::Title);
                    if enter { act = Some(Do::Play(g.level)); }
                }
                Screen::Finished => {
                    button(ui, "Title screen", Do::Title);
                    if enter { act = Some(Do::Title); }
                }
                Screen::Playing => {}
            }
            if matches!(g.screen, Screen::Title | Screen::Paused) {
                ui.add_space(18.0);
                let help = if g.info.help.is_empty() { "A / D  move      Space or W  jump      S  crouch, let go      Shift  roll\nEsc  pause      F11  full screen      or use a game controller" } else { &g.info.help };
                ui.label(text(help, 15.0, Color32::from_rgb(178, 188, 202)));
            }
            for p in g.problems.iter().take(6) { ui.label(text(p, 13.0, Color32::from_rgb(255, 140, 110))); }
        });
        if restart { act = Some(Do::Play(self.game.level)); }
        match act {
            Some(Do::Play(n)) => { self.game.play(n); self.cut(); }
            Some(Do::Next) => { self.game.next_level(); self.cut(); }
            Some(Do::Resume) => self.game.toggle_pause(),
            Some(Do::Title) => { self.game.to_title(); self.cut(); }
            None => {}
        }
    }

    /// One frame of the window.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.take_shot(&ctx) {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.draw_all(ui, 1.0 / 60.0));
            ctx.request_repaint();
            return;
        }
        self.input.update(&ctx);
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.1);
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
        }
        // Looking away pauses the game.
        if self.input.pressed("pause") || (self.game.screen == Screen::Playing && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false))))) {
            self.game.toggle_pause();
        }
        if self.game.screen == Screen::Playing { self.play(dt); }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.draw_all(ui, dt));
        ctx.request_repaint();
    }

    /// Run towards the picture asked for. True while that is going on.
    fn take_shot(&mut self, ctx: &egui::Context) -> bool {
        let Some(s) = &mut self.shot else { return false };
        if s.level > 0 && self.game.screen == Screen::Title { self.game.play(s.level - 1); }
        if s.frames > 0 {
            s.frames -= 1;
            self.ask.controls.walk = s.walk;
            self.game.step(&self.ask);
            if s.frames == 0 {
                let (file, ctx2) = (s.file.clone(), ctx.clone());
                ctx.request_screenshot(move |image| {
                    let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                    match crate::headless::write_png(&file, image.size[0], image.size[1], &rgba, 1) {
                        Ok(()) => println!("Picture: {}", file.display()),
                        Err(e) => eprintln!("{e}"),
                    }
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }
        true
    }

    fn draw_all(&mut self, ui: &mut egui::Ui, dt: f32) {
        let r = ui.max_rect();
        self.draw_world(ui, r, dt);
        if matches!(self.game.screen, Screen::Playing | Screen::Paused) {
            let p = ui.painter_at(r);
            draw_rules(&p, r, &self.game.sim);
            self.draw_status(&p, r);
        }
        self.menu(ui, r);
    }
}

impl eframe::App for Player {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
}

/// Open a window and play a game file (or one scene).
pub fn run(file: &Path, materials: &Path, shot: Option<Shot>) -> Result<(), String> {
    // Only real games remember how far you got (not a level being tried out).
    let real = file.parent().is_some_and(|d| d.ends_with(crate::game::GAMES));
    let game = Game::open(file, Materials::load_dir(materials), (real && shot.is_none()).then_some(Path::new(PROGRESS)))?;
    let title = game.info.title.clone();
    let viewport = egui::ViewportBuilder::default().with_title(&title).with_inner_size([1280.0, 760.0]).with_min_inner_size([640.0, 400.0]);
    eframe::run_native(&title, eframe::NativeOptions { viewport, ..Default::default() }, Box::new(|cc| {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let mut player = if shot.is_some() { Player::quiet(game) } else { Player::new(game) };
        player.shot = shot;
        Ok(Box::new(player))
    }))
    .map_err(|e| e.to_string())
}
