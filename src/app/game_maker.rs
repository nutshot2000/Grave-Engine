//! Turning levels into games: the Events tab's collecting, way out and rules,
//! and the 🎮 Game window that strings levels together (games/*.game).
use super::*;
use crate::studio::Placement;
use grave_engine::game::{self, GameFile, Level};
use grave_engine::rules::{BUILT_IN, Count, Icon, Op, Pickup, Rule, Rules, Sign, Test, What, When};
use grave_engine::trigger::{Action, By, Trigger};

const IFS: [&str; 5] = ["everything is collected", "every enemy is beaten", "time has passed", "again and again, every so often", "the player has died too often"];
const THENS: [&str; 7] = ["the level is won", "the level is lost", "show a message", "open a door (clear the box)", "a creature arrives", "a rock falls", "heal the player"];

pub struct GameMaker {
    pub open: bool,
    file: Option<PathBuf>,
    info: GameFile,
    new_title: String,
    icon: usize,
    counts_as: String,
    needs_all: bool,
    sign: String,
    when: usize,
    then: usize,
    seconds: f32,
    deaths: i64,
    creature: usize,
    text: String,
    /// The rules as text, while being edited by hand.
    script: Option<String>,
    script_problem: String,
}

impl Default for GameMaker {
    fn default() -> Self {
        GameMaker { open: false, file: None, info: GameFile::default(), new_title: String::new(), icon: 0, counts_as: "coins".into(), needs_all: true, sign: "This way".into(), when: 0, then: 0, seconds: 60.0, deaths: 3, creature: 0, text: "The way is open!".into(), script: None, script_problem: String::new() }
    }
}

#[cfg(test)]
impl GameMaker {
    pub fn rule_for_tests(&mut self, when: usize, then: usize) { (self.when, self.then) = (when, then); }
    pub fn write_for_tests(&mut self, text: &str) { self.script = Some(text.into()); }
}

#[test]
fn a_new_game_gets_the_same_kind_of_launcher_as_the_example() {
    let shipped = std::fs::read_to_string("Play/Lamplighter.cmd").unwrap().replace("\r\n", "\n");
    assert_eq!(launcher_text("lamplighter").replace("\r\n", "\n"), shipped);
}

/// A count's name from what someone typed: one lowercase word.
fn count_name(s: &str) -> String {
    let w = s.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("_").replace([':', ';', '#'], "");
    if w.is_empty() || BUILT_IN.contains(&w.as_str()) || w == "amount" || w == "burning" { "things".into() } else { w }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()).replace('_', " ")
}

/// Text that is safe inside an action (`;` would end it).
fn clean(s: &str) -> String {
    s.replace([';', '\n', '\r'], " ").trim().to_string()
}

/// One more (or fewer) of a count to find: its total, and everything that
/// waits for all of them, follow.
fn change_total(sim: &mut Sim, name: &str, by: i64) {
    let Some(c) = sim.rules.counts.iter_mut().find(|c| c.name == name) else { return };
    let Some(old) = c.of else { return };
    let new = (old + by).max(0);
    c.of = Some(new);
    let fix = |t: &mut Test| if t.what == What::Number(name.into()) && t.op == Op::AtLeast && t.n == old { t.n = new; };
    for r in &mut sim.rules.rules { if let When::Is(t) = &mut r.when { fix(t); } }
    for t in &mut sim.triggers { if let Some(t) = &mut t.when { fix(t); } }
}

impl Sandbox {
    pub(super) fn rules_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Game rules");
        let mut goal = self.sim.rules.goal.clone();
        ui.label("Goal (shown while playing)");
        if ui.add(egui::TextEdit::singleline(&mut goal).hint_text("Find every coin, then get out").desired_width(f32::INFINITY)).changed() {
            self.history.touch(&mut self.sim, "goal");
            self.sim.rules.goal = goal.replace(['\n', '\r'], " ");
        }
        if ui.button("🏃 Choose where the player starts").clicked() { self.begin_placing(Placement::Start); }
        ui.add_space(4.0);

        ui.label(RichText::new("THINGS TO COLLECT").small().strong().weak());
        ui.horizontal(|ui| {
            for (n, icon) in Icon::ALL.into_iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Pick {}", icon.name())));
                ui.painter().rect_filled(r, 5.0, if self.maker.icon == n { Color32::from_rgb(60, 82, 98) } else { Color32::from_rgb(34, 43, 55) });
                grave_engine::game_ui::draw_icon(ui.painter(), icon, icon.color(), r.center(), 2.8);
                if resp.on_hover_text(capital(icon.name())).clicked() {
                    self.maker.icon = n;
                    self.maker.counts_as = format!("{}s", icon.name());
                    self.begin_placing(Placement::Pickup);
                }
            }
        });
        if Icon::ALL[self.maker.icon] == Icon::Heart {
            ui.label(RichText::new("Hearts give back 40 health.").small().weak());
        } else {
            ui.horizontal(|ui| {
                ui.label("Counted as");
                ui.add(egui::TextEdit::singleline(&mut self.maker.counts_as).desired_width(110.0));
            });
        }
        if ui.button("Place in the level").on_hover_text("Click in the level, as many times as you like. Escape stops.").clicked() { self.begin_placing(Placement::Pickup); }
        let mut gone = None;
        if !self.sim.rules.pickups.is_empty() {
            egui::CollapsingHeader::new(format!("In this level: {}", self.sim.rules.pickups.len())).id_salt("pickups").show(ui, |ui| {
                for (n, p) in self.sim.rules.pickups.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("×").on_hover_text("Take it out").clicked() { gone = Some(n); }
                        ui.label(format!("{} at {:.0}, {:.0}", p.icon.name(), p.x, p.y));
                    });
                }
            });
        }
        if let Some(n) = gone {
            self.change("remove pickup", |app| {
                let p = app.sim.rules.pickups.remove(n);
                for a in &p.actions { if let Action::Add(name, k) = a { change_total(&mut app.sim, name, -k); } }
            });
        }
        ui.add_space(4.0);

        ui.label(RichText::new("THE WAY OUT").small().strong().weak());
        ui.checkbox(&mut self.maker.needs_all, "Only once everything is collected");
        if ui.button("🚪 Place the way out").on_hover_text("Reaching it wins the level").clicked() { self.begin_placing(Placement::WayOut); }
        ui.add_space(4.0);

        ui.label(RichText::new("SIGNS").small().strong().weak());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.maker.sign).desired_width(140.0));
            if ui.button("Place sign").clicked() { self.begin_placing(Placement::Sign); }
        });
        let mut gone = None;
        for (n, g) in self.sim.rules.signs.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("×").clicked() { gone = Some(n); }
                ui.label(&g.text);
            });
        }
        if let Some(n) = gone { self.change("remove sign", |app| { app.sim.rules.signs.remove(n); }); }
        ui.add_space(4.0);

        ui.label(RichText::new("RULES").small().strong().weak());
        egui::ComboBox::from_label("When").selected_text(IFS[self.maker.when]).width(190.0).show_ui(ui, |ui| {
            for (n, t) in IFS.iter().enumerate() { ui.selectable_value(&mut self.maker.when, n, *t); }
        });
        match self.maker.when {
            2 | 3 => { ui.add(egui::DragValue::new(&mut self.maker.seconds).range(1.0..=3600.0).suffix(" seconds")); }
            4 => { ui.add(egui::DragValue::new(&mut self.maker.deaths).range(1..=99).suffix(" times")); }
            _ => {}
        }
        egui::ComboBox::from_label("Then").selected_text(THENS[self.maker.then]).width(190.0).show_ui(ui, |ui| {
            for (n, t) in THENS.iter().enumerate() { ui.selectable_value(&mut self.maker.then, n, *t); }
        });
        if self.maker.then == 2 || self.maker.then == 1 { ui.text_edit_singleline(&mut self.maker.text); }
        if self.maker.then == 3 {
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.studio.event_size.0).range(2.0..=128.0).prefix("Width "));
                ui.add(egui::DragValue::new(&mut self.studio.event_size.1).range(2.0..=128.0).prefix("Height "));
            });
        }
        let kinds = grave_engine::creatures::species().unwrap_or_default();
        if self.maker.then == 4 && !kinds.is_empty() {
            self.maker.creature = self.maker.creature.min(kinds.len() - 1);
            egui::ComboBox::from_id_salt("rule_creature").selected_text(&kinds[self.maker.creature].name).show_ui(ui, |ui| {
                for (n, k) in kinds.iter().enumerate() { ui.selectable_value(&mut self.maker.creature, n, &k.name); }
            });
        }
        if matches!(self.maker.then, 3..=5) {
            if ui.button("Add rule: now click where").clicked() { self.begin_placing(Placement::RuleSpot); }
        } else if ui.button("Add rule").clicked() {
            self.add_rule((0.0, 0.0));
        }
        let mut gone = None;
        for (n, r) in self.sim.rules.rules.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("×").on_hover_text("Remove this rule").clicked() { gone = Some(n); }
                ui.add(egui::Label::new(RichText::new(in_words(r)).size(13.0)).wrap());
            });
        }
        if let Some(n) = gone { self.change("remove rule", |app| { app.sim.rules.rules.remove(n); }); }

        // The same rules as scene text, for everything the buttons don't cover.
        ui.collapsing("Write rules by hand", |ui| {
            let now = self.sim.rules.to_lines();
            let mut text = self.maker.script.clone().unwrap_or_else(|| now.trim().to_string());
            if ui.add(egui::TextEdit::multiline(&mut text).code_editor().desired_rows(6).desired_width(f32::INFINITY)).changed() { self.maker.script = Some(text.clone()); }
            if self.maker.script.is_some() {
                ui.horizontal(|ui| {
                    if ui.button("Use these").clicked() {
                        match read_rules(&text) {
                            Ok(rules) => {
                                let wrong = grave_engine::rules::mistakes(&rules, &self.sim.triggers, &self.mats);
                                self.maker.script_problem = wrong.join("\n");
                                if wrong.is_empty() {
                                    self.change("rules", |app| app.sim.rules = rules);
                                    self.maker.script = None;
                                }
                            }
                            Err(e) => self.maker.script_problem = e,
                        }
                    }
                    if ui.button("Cancel").clicked() { self.maker.script = None; self.maker.script_problem.clear(); }
                });
                ui.colored_label(Color32::from_rgb(255, 140, 110), &self.maker.script_problem);
            }
        });
        ui.separator();
    }

    fn begin_placing(&mut self, what: Placement) {
        self.studio.placement = Some(what);
        self.tool = Tool::Select;
        self.playing = false;
        self.show_triggers = true;
    }

    /// A click in the level while placing one of our things. Returns whether
    /// to keep placing.
    pub(super) fn place_game_thing(&mut self, what: &Placement, at: (f32, f32)) -> bool {
        match what {
            Placement::Pickup => { self.place_pickup(at); true }
            Placement::WayOut => { self.place_way_out(at); false }
            Placement::Start => { self.place_start(at); false }
            Placement::RuleSpot => { self.add_rule(at); false }
            Placement::Sign => {
                let text = clean(&self.maker.sign);
                if !text.is_empty() { self.change("place sign", |app| app.sim.rules.signs.push(Sign { x: at.0, y: at.1, text })); }
                false
            }
            _ => false,
        }
    }

    pub(super) fn place_pickup(&mut self, at: (f32, f32)) {
        let icon = Icon::ALL[self.maker.icon];
        let name = count_name(&self.maker.counts_as);
        self.change("place pickup", |app| {
            let actions = if icon == Icon::Heart { vec![Action::Heal(40.0)] } else {
                if app.sim.rules.count(&name).is_none() {
                    app.sim.rules.counts.push(Count { name: name.clone(), value: 0, of: Some(0), show: Some(capital(&name)) });
                }
                change_total(&mut app.sim, &name, 1);
                vec![Action::Add(name.clone(), 1)]
            };
            app.sim.rules.pickups.push(Pickup { icon, x: at.0, y: at.1, color: icon.color(), actions });
        });
    }

    /// Tests that are true once everything shown with a total is collected.
    fn all_collected(&self) -> Option<Test> {
        self.sim.rules.counts.iter().find_map(|c| Some(Test { what: What::Number(c.name.clone()), op: Op::AtLeast, n: c.of? }))
    }

    fn place_way_out(&mut self, at: (f32, f32)) {
        let when = if self.maker.needs_all { self.all_collected() } else { None };
        let feet = self.floor_below(at);
        self.change("place the way out", |app| {
            app.sim.triggers.push(Trigger { x: at.0 - 8.0, y: feet - 26.0, w: 16.0, h: 26.0, by: By::Player, repeat: false, when, actions: vec![Action::Finish], fired: false, occupied: false });
            app.sim.rules.signs.push(Sign { x: at.0, y: feet - 31.0, text: "EXIT".into() });
        });
        self.say("Way out placed: reaching it wins the level");
    }

    /// The top of the first solid ground at or below a point.
    fn floor_below(&self, at: (f32, f32)) -> f32 {
        let w = &self.sim.world;
        let x = (at.0.max(0.0) as usize).min(w.w - 1);
        let solid = |y: usize| matches!(self.mats.get(w.mat[w.idx(x, y)]).state, State::Solid | State::Powder);
        (at.1.max(0.0) as usize..w.h).find(|&y| solid(y)).unwrap_or(at.1.max(0.0) as usize) as f32
    }

    pub(super) fn place_start(&mut self, at: (f32, f32)) {
        let feet = self.floor_below(at);
        self.change("player start", |app| {
            let mut snap = app.sim.snapshot();
            if let Some(p) = snap.actors.iter_mut().find(|a| a.creature.is_none()) {
                p.x = at.0;
                p.y = feet - grave_engine::physics::actor_height() as f32 / 2.0;
                p.spawn = (p.x, p.y);
                (p.vx, p.vy, p.ledge) = (0.0, 0.0, None);
            } else {
                let mut p = grave_engine::physics::ActorSpec::standing_at(app.mats.id("flesh").unwrap_or(1), at.0, feet);
                p.look = grave_engine::look::find("explorer", None, grave_engine::physics::actor_height()).ok();
                p.climb = Some(Default::default());
                // The player goes before any creatures.
                snap.actors.insert(0, p);
                if snap.zoom <= 0.0 { snap.zoom = (snap.world.w as f32 / 240.0).max(1.0); }
            }
            app.sim = Sim::restore(&snap, &app.mats);
        });
        self.say("The player starts here");
    }

    fn add_rule(&mut self, at: (f32, f32)) {
        let when = match self.maker.when {
            0 => match self.all_collected() {
                Some(t) => When::Is(t),
                None => { self.say("Place something to collect first"); return; }
            },
            1 => When::Is(Test { what: What::Number("enemies".into()), op: Op::AtMost, n: 0 }),
            2 => When::After(self.maker.seconds),
            3 => When::Every(self.maker.seconds),
            _ => When::Is(Test { what: What::Number("deaths".into()), op: Op::AtLeast, n: self.maker.deaths }),
        };
        let text = clean(&self.maker.text);
        let (w, h) = self.studio.event_size;
        let (x, y) = (at.0 as i32, at.1 as i32);
        let action = match self.maker.then {
            0 => Action::Finish,
            1 => Action::Lose(if self.maker.when == 2 && text == "The way is open!" { "Out of time".into() } else { text }),
            2 => Action::Message(text),
            3 => Action::Fill("air".into(), (x, y, w as i32, h as i32)),
            4 => {
                let kinds = grave_engine::creatures::species().unwrap_or_default();
                let Some(k) = kinds.get(self.maker.creature) else { return };
                Action::Creature(k.id.clone(), at.0, self.floor_below(at))
            }
            5 => Action::Drop("stone".into(), (x - 5, y - 5, 10, 10)),
            _ => Action::Heal(40.0),
        };
        // A countdown to losing is worth seeing.
        let show = (matches!(when, When::After(_)) && matches!(action, Action::Lose(_))).then(|| "Time left".to_string());
        self.change("add rule", |app| app.sim.rules.rules.push(Rule { when, repeat: false, show, actions: vec![action], fired: false, held: false }));
        self.say("Rule added");
    }

    /// The 🎮 Game window.
    pub(super) fn game_window(&mut self, ctx: &egui::Context) {
        if !self.maker.open { return; }
        let mut open = true;
        let mut act: Option<Box<dyn FnOnce(&mut Self)>> = None;
        egui::Window::new("🎮 Game").open(&mut open).default_width(380.0).default_pos(Pos2::new(640.0, 180.0)).show(ctx, |ui| {
            ui.label(RichText::new("THIS LEVEL").small().strong().weak());
            let wrong = game::check_level(&self.sim);
            for w in &wrong { ui.colored_label(Color32::from_rgb(255, 190, 110), format!("⚠ {w}")); }
            if wrong.is_empty() { ui.colored_label(Color32::from_rgb(140, 230, 140), "✔ Ready to play"); }
            ui.horizontal(|ui| {
                if ui.button("▶ Try this level").on_hover_text("Play it in its own window, just as a player would see it (no need to save first)").clicked() { act = Some(Box::new(|app| app.try_level())); }
                if ui.button("Goals and rules…").on_hover_text("Things to collect, the way out, timers, winning and losing").clicked() { self.studio.tab = Tab::Events; }
            });
            ui.separator();

            ui.label(RichText::new("YOUR GAMES").small().strong().weak());
            let mut files: Vec<PathBuf> = std::fs::read_dir(game::GAMES).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "game")).collect();
            files.sort();
            ui.horizontal_wrapped(|ui| {
                for f in files {
                    if ui.selectable_label(self.maker.file.as_ref() == Some(&f), game::nice_name(&f)).clicked() { act = Some(Box::new(move |app| app.open_game(&f))); }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.maker.new_title).hint_text("Name of a new game").desired_width(180.0));
                if ui.add_enabled(!game::file_name(&self.maker.new_title).is_empty(), egui::Button::new("+ Make it")).clicked() { act = Some(Box::new(|app| app.new_game())); }
            });
            if self.maker.file.is_none() { return; }
            ui.separator();
            let before = self.maker.info.clone();
            let g = &mut self.maker.info;
            egui::Grid::new("game_details").num_columns(2).show(ui, |ui| {
                ui.label("Title");
                ui.add(egui::TextEdit::singleline(&mut g.title).desired_width(270.0));
                ui.end_row();
                ui.label("About");
                ui.add(egui::TextEdit::singleline(&mut g.about).hint_text("One line for the title screen").desired_width(270.0));
                ui.end_row();
                ui.label("Lives");
                ui.add(egui::DragValue::new(&mut g.lives).range(0..=99)).on_hover_text("Deaths allowed in each level. 0 = as many as you like");
                ui.end_row();
                ui.label("Tools");
                ui.checkbox(&mut g.tools, "The player can drill and use tools");
                ui.end_row();
            });
            ui.label("Levels, in order");
            let last = g.levels.len();
            let mut edit = None;
            for (n, l) in g.levels.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{}", n + 1));
                    ui.add(egui::TextEdit::singleline(&mut l.name).desired_width(170.0)).on_hover_text(l.scene.display().to_string());
                    if ui.add_enabled(n > 0, egui::Button::new("⏶").small()).on_hover_text("Earlier").clicked() { edit = Some((n, n - 1)); }
                    if ui.add_enabled(n + 1 < last, egui::Button::new("⏷").small()).on_hover_text("Later").clicked() { edit = Some((n, n + 1)); }
                    if ui.small_button("Edit").on_hover_text("Open this level in the editor").clicked() {
                        let p = l.scene.display().to_string();
                        act = Some(Box::new(move |app| { app.scene_path = p; app.load_scene(); }));
                    }
                    if ui.small_button("×").on_hover_text("Take it out of the game (the level itself stays)").clicked() { edit = Some((n, usize::MAX)); }
                });
            }
            match edit {
                Some((n, usize::MAX)) => { g.levels.remove(n); }
                Some((a, b)) => g.levels.swap(a, b),
                None => {}
            }
            if ui.button("+ Add the open level").clicked() { act = Some(Box::new(|app| app.add_open_level())); }
            ui.add_space(6.0);
            if ui.add_enabled(!g.levels.is_empty(), egui::Button::new(RichText::new("▶ Play the game").strong()).fill(Color32::from_rgb(35, 105, 94)).min_size(Vec2::new(150.0, 30.0))).on_hover_text("Plays the saved levels").clicked() {
                act = Some(Box::new(|app| if let Some(f) = app.maker.file.clone() { app.play_file(&f); }));
            }
            if *g != before { self.write_game(); }
        });
        if let Some(act) = act { act(self); }
        self.maker.open &= open;
    }

    fn open_game(&mut self, file: &Path) {
        match std::fs::read_to_string(file) {
            Ok(t) => {
                let (info, problems) = GameFile::parse(&t);
                for p in problems { self.say(format!("{}: {p}", file.display())); }
                self.maker.info = info;
                self.maker.file = Some(file.to_path_buf());
            }
            Err(e) => self.say(format!("Couldn't open {}: {e}", file.display())),
        }
    }

    fn write_game(&mut self) {
        let Some(file) = &self.maker.file else { return };
        // (Every keystroke saves, so no earlier versions of these.)
        let done = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(file, self.maker.info.to_text()));
        if let Err(e) = done { self.say(format!("Couldn't save the game: {e}")); }
    }

    fn new_game(&mut self) {
        let title = clean(&self.maker.new_title);
        let name = game::file_name(&title);
        let file = Path::new(game::GAMES).join(format!("{name}.game"));
        if file.exists() {
            self.say("There is already a game with that name: here it is");
            self.open_game(&file);
            return;
        }
        self.maker.info = GameFile { title, ..Default::default() };
        self.maker.file = Some(file);
        self.maker.new_title.clear();
        self.write_game();
        // Something to double-click, next to the other games.
        let launcher = Path::new("Play").join(format!("{}.cmd", name.split('-').map(capital).collect::<Vec<_>>().join("-")));
        if !launcher.exists() {
            let _ = std::fs::write(&launcher, launcher_text(&name));
        }
        self.say(format!("Game made. Start it any time with {}", launcher.display()));
    }

    fn add_open_level(&mut self) {
        let scene = PathBuf::from(&self.scene_path);
        if !scene.is_file() { self.say("Save this level first (Ctrl+S), then add it"); return; }
        if self.maker.info.levels.iter().any(|l| l.scene == scene) { self.say("That level is already in the game"); return; }
        self.maker.info.levels.push(Level { name: game::nice_name(&scene), scene });
        self.write_game();
    }

    /// Play the level on screen in the game window, saved or not.
    fn try_level(&mut self) {
        match self.write_try("live") {
            Ok(file) => self.play_file(&file),
            Err(e) => self.say(format!("Couldn't get the level ready: {e}")),
        }
    }

    /// Write the level on screen as a game of its own in `dir` (next to
    /// scenes/, so its assets are found the same way).
    pub(super) fn write_try(&mut self, dir: &str) -> std::io::Result<PathBuf> {
        let snap = if self.played { self.built_level().clone() } else { self.sim.snapshot() };
        let name = game::nice_name(Path::new(&self.scene_path));
        let info = GameFile { title: name.clone(), tools: self.player_tools && !self.sim.supplies.stations.is_empty(), levels: vec![Level { scene: Path::new(dir).join("try-level.txt"), name }], ..Default::default() };
        let file = Path::new(dir).join("try-level.game");
        std::fs::create_dir_all(dir)?;
        std::fs::write(&info.levels[0].scene, scene::save(&snap, &self.mats))?;
        std::fs::write(&file, info.to_text())?;
        Ok(file)
    }

    fn play_file(&mut self, file: &Path) {
        self.playing = false;
        let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--play").arg(file).spawn());
        match started {
            Ok(_) => self.say("Opening the game in its own window"),
            Err(e) => self.say(format!("Couldn't start it: {e}")),
        }
    }
}

/// A double-click launcher: build (quick when nothing changed), then play.
fn launcher_text(name: &str) -> String {
    format!("@echo off\r\ncd /d \"%~dp0..\"\r\ncargo build --release --bin grave-engine\r\nif errorlevel 1 (\r\n  echo Could not build the engine. See the message above.\r\n  pause\r\n  exit /b 1\r\n)\r\nstart \"\" \"target\\release\\grave-engine.exe\" --play \"games\\{name}.game\"\r\n")
}

fn read_rules(text: &str) -> Result<Rules, String> {
    let mut rules = Rules::default();
    for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && !l.trim().starts_with('#')) {
        rules.read(line).map_err(|e| format!("Line {}: {e}", n + 1))?;
    }
    Ok(rules)
}

/// A rule the way you'd say it.
fn in_words(r: &Rule) -> String {
    let when = match &r.when {
        When::After(s) => format!("After {s} seconds"),
        When::Every(s) => format!("Every {s} seconds"),
        When::Is(Test { what: What::Number(n), op: Op::AtMost, n: 0 }) if n == "enemies" => "When every enemy is beaten".into(),
        When::Is(Test { what: What::Number(n), op: Op::AtLeast, n: k }) if n == "deaths" => format!("When the player has died {k} times"),
        When::Is(Test { what: What::Number(n), op: Op::AtLeast, n: k }) => format!("At {k} {}", n.replace('_', " ")),
        When::Is(t) => format!("When {}", t.to_text()),
    };
    let then: Vec<String> = r.actions.iter().map(|a| match a {
        Action::Finish => "the level is won".into(),
        Action::Lose(why) => format!("the level is lost ({why})"),
        Action::Message(m) => format!("say \"{m}\""),
        Action::Fill(m, (x, y, ..)) if m == "air" => format!("open the box at {x}, {y}"),
        Action::Creature(k, x, _) => format!("a {k} arrives at {x:.0}"),
        Action::Heal(n) => format!("heal {n}"),
        a => grave_engine::trigger::actions_text(std::slice::from_ref(a)),
    }).collect();
    format!("{when}: {}", then.join(", "))
}
