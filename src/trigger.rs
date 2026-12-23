//! Triggers: boxes in a scene that do something when something enters them.
//! Level events without code: light a fuse as the bike gets close, mark a
//! checkpoint, award points, show a message.
//!
//! ```text
//! trigger X Y W H [by NAME|player|any] [repeat] [if TEST] : ACTION ; ACTION ...
//! trigger 1535 150 10 60 by frame : heat circle 1508 205 8 1200 ; message DEMOLITION CHARGE!
//! trigger 1340 100 10 120 by frame : checkpoint ; score 500 ; message THE BOG — cleared!
//! ```
//!
//! - `by NAME`: a named object (the default `any` is any object or
//!   character; `player` is characters only). It fires when the thing's
//!   centre enters the box.
//! - It fires once (`repeat`: every time something enters).
//! - Actions: `heat circle X Y R TEMP` / `heat rect X Y W H TEMP` (set the
//!   temperature: real fire and explosions follow from the material rules),
//!   `message TEXT`, `checkpoint [X Y]` (the place to come back to: X Y,
//!   or the middle of the box),
//!   `score N`.
//! - Camera actions (see camera.rs), each for S seconds (left out or 0 =
//!   until something changes it): `slowmo F [S]` (time at F: 0.3 = 30 %),
//!   `zoom Z [S]` (Z times closer), `focus [S]` (look at the box),
//!   `focus X Y [S]`, `focus it [S]` (look at whatever set it off),
//!   `shake N` (N cells), `camera reset` (back to normal).
//! - Lighting: `lighting L [S] [#tint]` fades the overall light to L (0 dark .. 1
//!   full) over S seconds, and its tint, if given (see light.rs).
//! - `sun ANGLE STRENGTH [#colour] [S]` moves the sun over S seconds (a sunset).
//! - `sky #top #bottom [S]` fades the sky's colours over S seconds (dusk to night).
//! - `weather snow|rain|hail|dust|fog|gusts V [S]` / `weather lightning PER_MINUTE [S]`
//!   change the weather over S seconds; `weather clear [S]` fades it all out (see weather.rs).
//! - `finish`: the level is won (games read `Event::Finish`); `lose [WHY]`: it's lost.
//! - `add NAME N` / `set NAME N` a count, `goal TEXT` (see rules.rs).
//! - `fill MATERIAL X Y W H` (`fill air ...` opens a door), `drop MATERIAL X Y W H`
//!   (a new loose object), `creature KIND X FEET`, `heal N` (minus hurts),
//!   `move X Y` (puts the player there).
//! - `if keys >= 3` before the colon: only while that's true (see rules.rs).
//!
//! Games read what happened from `Sim::events` (and `Sim::checkpoint`).


/// Who sets a trigger off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    /// Any object or character.
    Any,
    /// Characters only.
    Player,
    /// One object: its id (in a running sim) or its number N+1 (in a
    /// snapshot or scene, like joints).
    Object(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Set temperature in a circle (cx, cy, r) or rectangle (x, y, w, h).
    HeatCircle(i32, i32, i32, f32),
    HeatRect(i32, i32, i32, i32, f32),
    Message(String),
    /// Come back here (or at the trigger's centre).
    Checkpoint(Option<(f32, f32)>),
    Score(i64),
    /// Camera: time scale for seconds; zoom for seconds; look at something
    /// for seconds; shake; back to normal.
    SlowMo(f32, f32),
    Zoom(f32, f32),
    Focus(FocusAt, f32),
    Shake(f32),
    CameraReset,
    /// Fade the overall light to a level over seconds.
    Lighting(f32, f32, Option<[u8; 3]>),
    /// The end of the level (the game decides what that means).
    Finish,
    /// Move the sun (angle, strength, colour) over seconds.
    Sun(crate::light::Sun, f32),
    /// Change the sky's colours (top, bottom) over seconds.
    Sky([u8; 3], [u8; 3], f32),
    /// Change the weather: one kind to a value over seconds, or None = clear
    /// everything.
    Weather(Option<crate::weather::Kind>, f32, f32),
    /// The level is lost, and why.
    Lose(String),
    /// Add to a count, or set it (see rules.rs).
    Add(String, i64),
    Set(String, i64),
    /// A new goal to show.
    Goal(String),
    /// Fill a box with a material (`air` opens a door).
    Fill(String, crate::rules::Area),
    /// A new loose object made of one material.
    Drop(String, crate::rules::Area),
    /// A new creature: kind, x, feet.
    Creature(String, f32, f32),
    /// Give the player health (minus takes it).
    Heal(f32),
    /// Put the player somewhere else.
    Move(f32, f32),
}

impl Action {
    /// Move the places it names (endless maps scroll).
    pub(crate) fn shift(&mut self, dx: i32, dy: i32) {
        match self {
            Action::HeatCircle(x, y, ..) | Action::HeatRect(x, y, ..) | Action::Fill(_, (x, y, ..)) | Action::Drop(_, (x, y, ..)) => {
                *x = x.saturating_add(dx);
                *y = y.saturating_add(dy);
            }
            Action::Checkpoint(Some((x, y))) | Action::Focus(FocusAt::Point(x, y), _) | Action::Move(x, y) | Action::Creature(_, x, y) => {
                *x += dx as f32;
                *y += dy as f32;
            }
            _ => {}
        }
    }
}

/// What a `focus` action looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FocusAt {
    /// The middle of the trigger's box.
    Box,
    Point(f32, f32),
    /// Whatever set the trigger off.
    It,
}

/// Something a trigger did, for the game to show or count.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Message(String),
    /// A checkpoint at the trigger's centre (cells).
    Checkpoint(f32, f32),
    Score(i64),
    /// The level's finish line was reached.
    Finish,
    /// The level was lost, and why.
    Lose(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub by: By,
    pub repeat: bool,
    /// Only while this is true (`if keys >= 3`, see rules.rs).
    pub when: Option<crate::rules::Test>,
    pub actions: Vec<Action>,
    /// Has it gone off (once-only triggers then stay quiet).
    pub fired: bool,
    /// Something was inside last frame (so `repeat` fires on entering).
    pub occupied: bool,
}

impl Trigger {
    /// Translate both the event zone and any destinations authored in world coordinates.
    pub(crate) fn shift(&mut self, dx: i32, dy: i32) {
        self.x += dx as f32;
        self.y += dy as f32;
        for action in &mut self.actions {
            action.shift(dx, dy);
        }
        if let Some(t) = &mut self.when {
            t.shift(dx, dy);
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// Did something moving from `a` to `b` in one step pass through the box?
    /// (Not for jumps of more than 300 cells: that's a teleport or a reset.)
    pub fn crossed(&self, a: (f32, f32), b: (f32, f32)) -> bool {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if dx.abs() > 300.0 || dy.abs() > 300.0 || (dx == 0.0 && dy == 0.0) {
            return false;
        }
        // Clip the segment against the box (Liang-Barsky).
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        for (p, q) in [(-dx, a.0 - self.x), (dx, self.x + self.w - a.0), (-dy, a.1 - self.y), (dy, self.y + self.h - a.1)] {
            if p == 0.0 {
                if q < 0.0 {
                    return false;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
                if t0 > t1 {
                    return false;
                }
            }
        }
        true
    }

    /// The scene line for this trigger (`by` already turned into a name).
    pub fn to_line(&self, by: &str) -> String {
        let mut s = format!("trigger {} {} {} {}", self.x, self.y, self.w, self.h);
        if by != "any" {
            s += &format!(" by {by}");
        }
        if self.repeat {
            s += " repeat";
            if self.occupied { s += " occupied"; }
        }
        if self.fired && !self.repeat {
            s += " fired";
        }
        if let Some(t) = &self.when {
            s += &format!(" if {}", t.to_text());
        }
        s + " : " + &actions_text(&self.actions)
    }
}

/// Actions as they are written in a scene.
pub fn actions_text(actions: &[Action]) -> String {
    let list: Vec<String> = actions
            .iter()
            .map(|a| match a {
                Action::HeatCircle(x, y, r, t) => format!("heat circle {x} {y} {r} {t}"),
                Action::HeatRect(x, y, w, h, t) => format!("heat rect {x} {y} {w} {h} {t}"),
                Action::Message(m) => format!("message {m}"),
                Action::Checkpoint(None) => "checkpoint".into(),
                Action::Checkpoint(Some((x, y))) => format!("checkpoint {x} {y}"),
                Action::Score(n) => format!("score {n}"),
                Action::SlowMo(f, s) => format!("slowmo {f} {s}"),
                Action::Zoom(z, s) => format!("zoom {z} {s}"),
                Action::Focus(FocusAt::Box, s) => format!("focus {s}"),
                Action::Focus(FocusAt::Point(x, y), s) => format!("focus {x} {y} {s}"),
                Action::Focus(FocusAt::It, s) => format!("focus it {s}"),
                Action::Shake(n) => format!("shake {n}"),
                Action::CameraReset => "camera reset".into(),
                Action::Lighting(l, s, None) => format!("lighting {l} {s}"),
                Action::Lighting(l, s, Some(t)) => format!("lighting {l} {s} #{:02x}{:02x}{:02x}", t[0], t[1], t[2]),
                Action::Finish => "finish".into(),
                Action::Weather(Some(k), v, s) => format!("weather {} {v} {s}", k.name()),
                Action::Weather(None, _, s) => format!("weather clear {s}"),
                Action::Sky(t, b, s) => format!("sky #{:02x}{:02x}{:02x} #{:02x}{:02x}{:02x} {s}", t[0], t[1], t[2], b[0], b[1], b[2]),
                Action::Sun(to, s) => format!("sun {} {} #{:02x}{:02x}{:02x} {s}", to.angle, to.strength, to.color[0], to.color[1], to.color[2]),
                Action::Lose(why) => format!("lose {why}").trim_end().to_string(),
                Action::Add(name, n) => format!("add {name} {n}"),
                Action::Set(name, n) => format!("set {name} {n}"),
                Action::Goal(text) => format!("goal {text}"),
                Action::Fill(m, (x, y, w, h)) => format!("fill {m} {x} {y} {w} {h}"),
                Action::Drop(m, (x, y, w, h)) => format!("drop {m} {x} {y} {w} {h}"),
                Action::Creature(k, x, y) => format!("creature {k} {x} {y}"),
                Action::Heal(n) => format!("heal {n}"),
                Action::Move(x, y) => format!("move {x} {y}"),
            })
            .collect();
    list.join(" ; ")
}

/// Read a trigger line (without names resolved: `by` comes back as a word).
/// Returns the trigger (with `by` = Any for now) and the `by` word.
pub fn parse(words_before_colon: &[&str], actions: &str) -> Result<(Trigger, String), String> {
    let num = |i: usize| -> Result<f32, String> {
        words_before_colon.get(i).and_then(|w| w.parse::<f32>().ok()).filter(|n| n.is_finite()).ok_or("use `trigger X Y W H [by NAME] [repeat] : ACTIONS`".to_string())
    };
    let (x, y, w, h) = (num(1)?, num(2)?, num(3)?.max(1.0), num(4)?.max(1.0));
    let mut by = "any".to_string();
    let mut repeat = false;
    let mut occupied = false;
    let mut when = None;
    let mut fired = false;
    let mut i = 5;
    while i < words_before_colon.len() {
        match words_before_colon[i].to_lowercase().as_str() {
            "by" => {
                by = words_before_colon.get(i + 1).ok_or("`by` needs a name (or player / any)")?.to_lowercase();
                i += 1;
            }
            "repeat" => repeat = true,
            "once" => repeat = false,
            "fired" => fired = true,
            "occupied" => occupied = true,
            "if" => {
                let (test, used) = crate::rules::Test::parse(&words_before_colon[i + 1..]).map_err(|e| format!("trigger: {e}"))?;
                when = Some(test);
                i += used;
            }
            other => return Err(format!("trigger: don't know `{other}`")),
        }
        i += 1;
    }
    Ok((Trigger { x, y, w, h, by: By::Any, repeat, when, actions: parse_actions(actions)?, fired, occupied }, by))
}

/// Read a list of actions: `ACTION ; ACTION ...`.
pub fn parse_actions(actions: &str) -> Result<Vec<Action>, String> {
    let mut list = Vec::new();
    for part in actions.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let w: Vec<&str> = part.split_whitespace().collect();
        let n = |k: usize| -> Result<f32, String> { w.get(k).and_then(|v| v.parse::<f32>().ok()).filter(|n| n.is_finite()).ok_or(format!("trigger action `{part}`: missing a number")) };
        let rest = || part.split_once(char::is_whitespace).map(|p| p.1.trim().to_string()).unwrap_or_default();
        list.push(match w[0].to_lowercase().as_str() {
            "heat" => match w.get(1).map(|s| s.to_lowercase()).as_deref() {
                Some("circle") => Action::HeatCircle(n(2)? as i32, n(3)? as i32, (n(4)? as i32).clamp(0, 4096), n(5)?.clamp(-273.0, 5000.0)),
                Some("rect") => Action::HeatRect(n(2)? as i32, n(3)? as i32, (n(4)? as i32).clamp(0, 8192), (n(5)? as i32).clamp(0, 8192), n(6)?.clamp(-273.0, 5000.0)),
                _ => return Err("use `heat circle X Y R TEMP` or `heat rect X Y W H TEMP`".into()),
            },
            "message" | "say" => Action::Message(rest()),
            "checkpoint" => Action::Checkpoint(if w.len() >= 3 { Some((n(1)?, n(2)?)) } else { None }),
            "score" | "points" => Action::Score(n(1)? as i64),
            "slowmo" | "slow" => Action::SlowMo(n(1)?.clamp(0.05, 1.0), n(2).unwrap_or(0.0).max(0.0)),
            "zoom" => Action::Zoom(n(1)?.clamp(0.1, 20.0), n(2).unwrap_or(0.0).max(0.0)),
            "focus" | "look" => {
                if w.get(1).is_some_and(|v| v.eq_ignore_ascii_case("it")) {
                    Action::Focus(FocusAt::It, n(2).unwrap_or(0.0).max(0.0))
                } else if w.len() >= 3 {
                    Action::Focus(FocusAt::Point(n(1)?, n(2)?), n(3).unwrap_or(0.0).max(0.0))
                } else {
                    Action::Focus(FocusAt::Box, n(1).unwrap_or(0.0).max(0.0))
                }
            }
            "shake" => Action::Shake(n(1)?.clamp(0.0, 20.0)),
            "finish" | "win" => Action::Finish,
            "lose" => Action::Lose(rest()),
            "goal" => Action::Goal(rest()),
            "add" | "set" => {
                let name = w.get(1).ok_or(format!("trigger action `{part}`: use `{} NAME NUMBER`", w[0]))?.to_lowercase();
                let n = w.get(2).and_then(|v| v.parse::<i64>().ok()).ok_or(format!("trigger action `{part}`: needs a whole number"))?;
                if w[0].eq_ignore_ascii_case("add") { Action::Add(name, n) } else { Action::Set(name, n) }
            }
            "fill" | "drop" => {
                let m = w.get(1).ok_or(format!("trigger action `{part}`: use `{} MATERIAL X Y W H`", w[0]))?.to_lowercase();
                let most = if w[0].eq_ignore_ascii_case("fill") { 8192.0 } else { 64.0 };
                let area = (n(2)? as i32, n(3)? as i32, n(4)?.clamp(1.0, most) as i32, n(5)?.clamp(1.0, most) as i32);
                if w[0].eq_ignore_ascii_case("fill") { Action::Fill(m, area) } else { Action::Drop(m, area) }
            }
            "creature" => Action::Creature(w.get(1).ok_or(format!("trigger action `{part}`: use `creature KIND X FEET`"))?.to_lowercase(), n(2)?, n(3)?),
            "heal" => Action::Heal(n(1)?.clamp(-1000.0, 1000.0)),
            "move" => Action::Move(n(1)?, n(2)?),
            "weather" => {
                if w.get(1).is_some_and(|v| v.eq_ignore_ascii_case("clear") || v.eq_ignore_ascii_case("none")) {
                    Action::Weather(None, 0.0, n(2).unwrap_or(0.0).max(0.0))
                } else {
                    let kind = w.get(1).and_then(|k| crate::weather::Kind::parse(k)).ok_or(format!("trigger action `{part}`: use `weather snow|rain|hail|dust|fog|gusts|lightning VALUE [S]` or `weather clear [S]`"))?;
                    Action::Weather(Some(kind), n(2)?.clamp(0.0, kind.max()), n(3).unwrap_or(0.0).max(0.0))
                }
            }
            "sky" => {
                let colour = |k: usize| w.get(k).ok_or(format!("trigger action `{part}`: use `sky #top #bottom [S]`")).and_then(|c| crate::material::parse_color(c));
                Action::Sky(colour(1)?, colour(2)?, w.get(3).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0).max(0.0))
            }
            "sun" => {
                let color = w.get(3).filter(|c| c.starts_with('#')).map(|c| crate::material::parse_color(c)).transpose()?.unwrap_or([255, 240, 215]);
                let secs = w.get(if w.get(3).is_some_and(|c| c.starts_with('#')) { 4 } else { 3 }).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0).max(0.0);
                Action::Sun(crate::light::Sun { angle: n(1)?.clamp(-75.0, 75.0), strength: n(2)?.clamp(0.0, 5.0), color }, secs)
            }
            "lighting" | "lights" => {
                let tint = w.get(3).filter(|c| c.starts_with('#')).map(|c| crate::material::parse_color(c)).transpose()?;
                Action::Lighting(n(1)?.clamp(0.0, 1.5), n(2).unwrap_or(0.0).max(0.0), tint)
            }
            "camera" if w.get(1).is_some_and(|v| v.eq_ignore_ascii_case("reset")) => Action::CameraReset,
            other => return Err(format!("trigger: unknown action `{other}` (heat, message, checkpoint, score, slowmo, zoom, focus, shake, camera reset, lighting, sun, sky, weather, finish, lose, add, set, goal, fill, drop, creature, heal, move)")),
        });
    }
    if list.is_empty() {
        return Err("say what should happen: at least one action after `:`".into());
    }
    Ok(list)
}
