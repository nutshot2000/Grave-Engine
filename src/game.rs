//! Games made of levels: a small text file (`games/NAME.game`) says which
//! scenes to play in what order, and `Game` plays them. No code needed: what
//! happens inside a level is in its scene (rules.rs, trigger.rs).
//!
//! ```text
//! title = Cinder Keys
//! about = Three keys, one burning mine.
//! help = A/D move, Space jump
//! lives = 3                 # deaths allowed per level (0 = as many as you like)
//! tools = no                # yes: the player's drill, sprayer and other tools
//! level = scenes/a.txt | The first cave
//! level = scenes/b.txt
//! ```
//!
//! Play one with `grave-engine --play games/NAME.game`, `Play/NAME.cmd` or
//! the editor's 🎮 Game window (which also makes and edits these files).
//! The window itself is game_ui.rs; this part runs without one.

use crate::physics::Controls;
use crate::rules::Outcome;
use crate::sim::{Sim, Snapshot};
use crate::trigger::Action;
use crate::Materials;
use std::path::{Path, PathBuf};

/// Where games live, and where how far you got is kept.
pub const GAMES: &str = "games";
pub const PROGRESS: &str = "saves/games";
/// The dead lie still this long before the level counts as lost (frames).
const LAST_BREATH: u32 = 80;

#[derive(Clone, Debug, PartialEq)]
pub struct Level { pub scene: PathBuf, pub name: String }

/// A game file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameFile {
    pub title: String,
    pub about: String,
    pub help: String,
    pub lives: u32,
    pub tools: bool,
    pub levels: Vec<Level>,
}

/// A scene's file name as a title: `first-cave.txt` is "First cave".
pub fn nice_name(path: &Path) -> String {
    let s = path.file_stem().unwrap_or_default().to_string_lossy().replace(['-', '_'], " ");
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// A title as a file name: lowercase letters, numbers and dashes.
pub fn file_name(title: &str) -> String {
    let words: String = title.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
    words.split_whitespace().collect::<Vec<_>>().join("-")
}

impl GameFile {
    /// Read a game file. Mistakes come back with their line number.
    pub fn parse(text: &str) -> (GameFile, Vec<String>) {
        let mut g = GameFile::default();
        let mut problems = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') { continue; }
            let Some((key, value)) = line.split_once('=').map(|(k, v)| (k.trim().to_lowercase(), v.trim())) else {
                problems.push(format!("line {}: use `name = value`", n + 1));
                continue;
            };
            let simple = value.split(" #").next().unwrap_or("").trim();
            match key.as_str() {
                "title" => g.title = value.into(),
                "about" => g.about = value.into(),
                "help" => g.help = value.into(),
                "lives" => match simple.parse() {
                    Ok(v) => g.lives = v,
                    Err(_) => problems.push(format!("line {}: lives needs a whole number", n + 1)),
                },
                "tools" => g.tools = matches!(simple.to_lowercase().as_str(), "yes" | "on" | "true"),
                "level" => {
                    let (scene, name) = value.split_once('|').map_or((value, ""), |(s, n)| (s.trim(), n.trim()));
                    let scene = PathBuf::from(scene);
                    let name = if name.is_empty() { nice_name(&scene) } else { name.to_string() };
                    g.levels.push(Level { scene, name });
                }
                other => problems.push(format!("line {}: don't know `{other}` (title, about, help, lives, tools, level)", n + 1)),
            }
        }
        (g, problems)
    }

    pub fn to_text(&self) -> String {
        let one_line = |s: &str| s.replace(['\r', '\n'], " ");
        let mut s = String::from("# A Grave Engine game: which levels to play, in order (see src/game.rs).\n");
        s += &format!("title = {}\n", one_line(&self.title));
        if !self.about.is_empty() { s += &format!("about = {}\n", one_line(&self.about)); }
        if !self.help.is_empty() { s += &format!("help = {}\n", one_line(&self.help)); }
        s += &format!("lives = {}\ntools = {}\n", self.lives, if self.tools { "yes" } else { "no" });
        for l in &self.levels {
            s += &format!("level = {} | {}\n", l.scene.display().to_string().replace('\\', "/"), one_line(&l.name));
        }
        s
    }
}

/// What would stop someone playing this level, in plain words.
pub fn check_level(sim: &Sim) -> Vec<String> {
    let mut out = Vec::new();
    if sim.physics.player_count() == 0 && sim.follow.is_none() {
        out.push("There is no player: right-click the level and choose where they start.".into());
    }
    let actions = || sim.rules.actions().chain(sim.triggers.iter().flat_map(|t| &t.actions));
    if !actions().any(|a| matches!(a, Action::Finish)) {
        out.push("There is no way to win: add a way out, or a rule that finishes the level.".into());
    }
    // A count that a rule waits for but the level can never reach.
    for r in &sim.rules.rules {
        let crate::rules::When::Is(crate::rules::Test { what: crate::rules::What::Number(name), op: crate::rules::Op::AtLeast, n }) = &r.when else { continue };
        let Some(start) = sim.rules.count(name) else { continue };
        let repeats = sim.triggers.iter().any(|t| t.repeat && t.actions.iter().any(|a| matches!(a, Action::Add(k, _) if k == name)))
            || sim.rules.rules.iter().any(|r| (r.repeat || matches!(r.when, crate::rules::When::Every(_))) && r.actions.iter().any(|a| matches!(a, Action::Add(k, _) if k == name)))
            || actions().any(|a| matches!(a, Action::Set(k, _) if k == name) || (name == "score" && matches!(a, Action::Score(_))));
        let most: i64 = start + actions().map(|a| match a { Action::Add(k, v) if k == name && *v > 0 => *v, _ => 0 }).sum::<i64>();
        if !repeats && most < *n {
            out.push(format!("A rule waits for {n} {name}, but the level only has {most}."));
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Title,
    Playing,
    Paused,
    /// This level is won (there is a next one).
    Won,
    Lost(String),
    /// The last level is won.
    Finished,
}

/// A game being played.
pub struct Game {
    pub info: GameFile,
    pub mats: Materials,
    pub catalog: crate::supplies::Catalog,
    pub sim: Sim,
    pub screen: Screen,
    /// The level being played, and the furthest one reached.
    pub level: usize,
    pub reached: usize,
    /// What went wrong loading files (shown on screen).
    pub problems: Vec<String>,
    start: Option<Snapshot>,
    dying: u32,
    progress: Option<PathBuf>,
}

/// What the player asks for this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ask {
    pub controls: Controls,
    /// Using the tool, blowing out gas, and where they point.
    pub tool: bool,
    pub vent: bool,
    pub aim: (f32, f32),
}

impl Game {
    /// Open a game (or, for a scene file, a game of just that level).
    /// `progress`: the folder that remembers how far you got.
    pub fn open(file: &Path, mats: Materials, progress: Option<&Path>) -> Result<Game, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("can't read {}: {e}", file.display()))?;
        let (info, problems) = if file.extension().is_some_and(|e| e == "game") {
            GameFile::parse(&text)
        } else {
            let name = nice_name(file);
            (GameFile { title: name.clone(), levels: vec![Level { scene: file.into(), name }], ..Default::default() }, Vec::new())
        };
        if info.levels.is_empty() { return Err(format!("{} has no levels yet: add a line `level = scenes/NAME.txt`", file.display())); }
        let progress = progress.map(|d| d.join(format!("{}.txt", file.file_stem().unwrap_or_default().to_string_lossy())));
        let reached = progress.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| t.trim().strip_prefix("reached ")?.parse::<usize>().ok()).unwrap_or(0);
        let catalog = crate::supplies::Catalog::load(&mats);
        let mut g = Game { sim: Sim::empty(64, 36, &mats), reached: reached.min(info.levels.len() - 1), level: 0, screen: Screen::Title, start: None, dying: 0, progress, info, mats, catalog, problems };
        g.load(g.reached);
        Ok(g)
    }

    /// Put a level on screen, ready to start.
    fn load(&mut self, level: usize) {
        self.level = level.min(self.info.levels.len() - 1);
        let path = &self.info.levels[self.level].scene;
        self.problems.retain(|p| p.starts_with("line "));
        self.start = None;
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let (sim, problems) = crate::scene::load(&text, &self.mats, path.parent()).into_sim(&self.mats);
                self.sim = sim;
                self.problems.extend(problems);
                self.start = Some(self.sim.snapshot());
            }
            Err(e) => {
                self.sim = Sim::empty(64, 36, &self.mats);
                self.problems.push(format!("can't read {}: {e}", path.display()));
            }
        }
        self.dying = 0;
    }

    /// Start playing a level from its beginning.
    pub fn play(&mut self, level: usize) {
        if self.level != level || self.start.is_none() { self.load(level); }
        self.restart();
    }

    /// This level again, from its beginning.
    pub fn restart(&mut self) {
        if let Some(s) = &self.start {
            self.sim = Sim::restore(s, &self.mats);
            self.sim.zoom = s.zoom;
        }
        self.dying = 0;
        self.screen = Screen::Playing;
    }

    pub fn next_level(&mut self) {
        if self.level + 1 < self.info.levels.len() { self.play(self.level + 1); }
    }

    pub fn to_title(&mut self) {
        self.load(self.reached);
        self.screen = Screen::Title;
    }

    pub fn toggle_pause(&mut self) {
        self.screen = match self.screen {
            Screen::Playing => Screen::Paused,
            Screen::Paused => Screen::Playing,
            _ => return,
        };
    }

    pub fn lives_left(&self) -> Option<u32> {
        (self.info.lives > 0).then(|| self.info.lives.saturating_sub(self.sim.rules.deaths))
    }

    /// One 60th of a second of play.
    pub fn step(&mut self, ask: &Ask) {
        if self.screen != Screen::Playing { return; }
        let has_player = self.sim.physics.player_count() > 0;
        self.sim.physics.set_throttle(if has_player { 0.0 } else { ask.controls.walk });
        self.sim.physics.set_controls(ask.controls);
        if self.info.tools && has_player {
            if ask.tool && self.sim.physics.player_status().is_some_and(|p| !p.dead) {
                self.sim.use_player_tool(&self.mats, &self.catalog, ask.aim);
            }
            if ask.vent { self.sim.vent_gas(&self.mats, &self.catalog, ask.aim); }
            self.sim.aim_tool(ask.aim, true, ask.tool);
        }
        self.sim.step(&self.mats);
        self.sim.events.clear(); // (rules keep what matters)
        match self.sim.rules.result.clone() {
            Some(Outcome::Won) => self.won(),
            Some(Outcome::Lost(why)) => self.screen = Screen::Lost(why),
            None if self.lives_left() == Some(0) => {
                self.dying += 1;
                if self.dying >= LAST_BREATH { self.screen = Screen::Lost("Out of lives".into()); }
            }
            None => {}
        }
    }

    fn won(&mut self) {
        let last = self.level + 1 >= self.info.levels.len();
        self.screen = if last { Screen::Finished } else { Screen::Won };
        // Remember it; after the last level the next visit starts afresh, with
        // every level open to pick.
        let next = (self.level + 1).min(self.info.levels.len() - 1);
        if next > self.reached {
            self.reached = next;
            if let Some(p) = &self.progress {
                let _ = p.parent().map(std::fs::create_dir_all);
                if let Err(e) = std::fs::write(p, format!("reached {next}\n")) { self.problems.push(format!("couldn't remember how far you got: {e}")); }
            }
        }
    }
}
