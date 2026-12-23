//! Rules: what makes a level a game, without code. Things to collect, numbers
//! that count, timers, winning and losing.
//!
//! ```text
//! goal Find the three keys, then leave by the gate     # shown while playing
//! count keys 0 of 3 show Keys                          # a number, and how to show it
//! pickup key 120 200 : add keys 1                      # X Y is its middle
//! pickup heart 300 90 #ff5060 : heal 40 ; message Better!
//! sign 60 180 Mind the lava                            # words in the world
//! rule when keys >= 3 : fill air 400 200 6 30 ; message The gate is open!
//! rule when enemies <= 0 : finish
//! rule when amount water 50 200 40 30 >= 600 : add tanks 1   # real water in a box
//! rule when burning 0 0 512 288 <= 0 : finish          # the fire is out
//! rule after 90 show Time left : lose The tide came in
//! rule every 20 : drop stone 200 10 8 8                # again and again
//! ```
//!
//! - `rule when A OP N`: when it becomes true, once (`repeat`: each time it
//!   becomes true again). OP is `>=`, `<=`, `>`, `<`, `=` or `!=`. A is one of
//!   the level's own counts, or: `enemies` (living creatures), `health`,
//!   `deaths`, `time` (seconds played), `mission` (1 once complete),
//!   `amount MATERIAL X Y W H` (cells of it in a box), `burning X Y W H`.
//! - Triggers can ask too: `trigger 400 200 20 30 by player if keys >= 3 : finish`.
//! - Pickups come in `coin gem heart key star` and are taken by the player (or
//!   the followed vehicle, if there is no player).
//! - Actions are the triggers' own (see trigger.rs).
//! - After `finish` or `lose` the rules stop; games read `Rules::result`.

use crate::sim::Sim;
use crate::trigger::{self, Action, Event};
use crate::{MatId, Materials, State, World};

/// Names a rule can ask about that aren't counts of the level's own.
pub const BUILT_IN: [&str; 5] = ["enemies", "health", "deaths", "time", "mission"];
/// Rules that count cells look this often (frames).
const LOOK_EVERY: u32 = 6;
/// Rules stop adding things to a level that already has this many.
const MAX_OBJECTS: usize = 600;
const MAX_ACTORS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op { AtLeast, AtMost, More, Less, Is, IsNot }
impl Op {
    pub const ALL: [(Op, &'static str); 6] = [(Op::AtLeast, ">="), (Op::AtMost, "<="), (Op::More, ">"), (Op::Less, "<"), (Op::Is, "="), (Op::IsNot, "!=")];
    fn parse(s: &str) -> Option<Op> {
        Op::ALL.iter().find(|o| o.1 == s).map(|o| o.0).or((s == "==").then_some(Op::Is))
    }
    pub fn name(self) -> &'static str {
        Op::ALL.iter().find(|o| o.0 == self).unwrap().1
    }
}

/// A box in cells: x, y, width, height.
pub type Area = (i32, i32, i32, i32);

/// What a rule looks at.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// A count, or one of `BUILT_IN`.
    Number(String),
    /// Cells of a material in a box.
    Amount(String, Area),
    /// Burning cells in a box.
    Burning(Area),
}

/// A question with a yes or no answer: `keys >= 3`.
#[derive(Clone, Debug, PartialEq)]
pub struct Test { pub what: What, pub op: Op, pub n: i64 }

impl Test {
    /// Read a test from the front of `words`; returns how many words it used.
    pub fn parse(words: &[&str]) -> Result<(Test, usize), String> {
        let area = |k: usize| -> Result<Area, String> {
            let v: Vec<i32> = words.get(k..k + 4).unwrap_or(&[]).iter().filter_map(|w| w.parse::<f32>().ok()).filter(|v| v.is_finite()).map(|v| v as i32).collect();
            match v[..] {
                [x, y, w, h] if w > 0 && h > 0 => Ok((x, y, w, h)),
                _ => Err("needs a box: X Y WIDTH HEIGHT".into()),
            }
        };
        let first = words.first().ok_or("what should it ask? (like `keys >= 3`)")?.to_lowercase();
        let (what, k) = match first.as_str() {
            "amount" => (What::Amount(words.get(1).ok_or("amount of what?")?.to_lowercase(), area(2)?), 6),
            "burning" => (What::Burning(area(1)?), 5),
            _ => (What::Number(first), 1),
        };
        let op = words.get(k).and_then(|w| Op::parse(w)).ok_or("compare with one of >= <= > < = != (spaces around it)")?;
        let n = words.get(k + 1).and_then(|w| w.parse::<i64>().ok()).ok_or("compare with a whole number")?;
        Ok((Test { what, op, n }, k + 2))
    }
    pub fn to_text(&self) -> String {
        let what = match &self.what {
            What::Number(n) => n.clone(),
            What::Amount(m, (x, y, w, h)) => format!("amount {m} {x} {y} {w} {h}"),
            What::Burning((x, y, w, h)) => format!("burning {x} {y} {w} {h}"),
        };
        format!("{what} {} {}", self.op.name(), self.n)
    }
    /// Needs a look at the cells themselves (not done every frame).
    fn looks_at_cells(&self) -> bool {
        !matches!(self.what, What::Number(_))
    }
    pub(crate) fn shift(&mut self, dx: i32, dy: i32) {
        if let What::Amount(_, a) | What::Burning(a) = &mut self.what {
            a.0 = a.0.saturating_add(dx);
            a.1 = a.1.saturating_add(dy);
        }
    }
}

/// A number the level keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Count {
    pub name: String,
    pub value: i64,
    /// Shown as "value / of".
    pub of: Option<i64>,
    /// Its label on screen (None: kept secret).
    pub show: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum When { Is(Test), After(f32), Every(f32) }

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub when: When,
    pub repeat: bool,
    /// `after` only: show the time left under this label.
    pub show: Option<String>,
    pub actions: Vec<Action>,
    pub fired: bool,
    /// Was true last time (so `repeat` waits until it turns true again).
    pub held: bool,
}

/// What a pickup looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon { Coin, Gem, Heart, Key, Star }
impl Icon {
    pub const ALL: [Icon; 5] = [Icon::Coin, Icon::Gem, Icon::Heart, Icon::Key, Icon::Star];
    pub fn name(self) -> &'static str {
        match self { Icon::Coin => "coin", Icon::Gem => "gem", Icon::Heart => "heart", Icon::Key => "key", Icon::Star => "star" }
    }
    pub fn color(self) -> [u8; 3] {
        match self { Icon::Coin => [255, 200, 70], Icon::Gem => [90, 220, 230], Icon::Heart => [240, 80, 95], Icon::Key => [240, 190, 90], Icon::Star => [255, 235, 130] }
    }
    /// Its picture, 9 x 9: `#` colour, `+` light, `-` shade, `.` nothing.
    pub fn picture(self) -> [&'static str; 9] {
        match self {
            Icon::Coin => [".........", "..#####..", ".#+++##-.", ".#+-###-.", ".#+-###-.", ".#+-###-.", ".####+#-.", "..#----..", "........."],
            Icon::Gem => [".........", "..#####..", ".#+++##-.", "#+++###--", ".#++##--.", "..#+#--..", "...##-...", "....-....", "........."],
            Icon::Heart => [".........", ".##...##.", "#++#.###-", "#++#####-", "#+######-", ".######-.", "..####-..", "...##-...", "....-...."],
            Icon::Key => [".........", ".####....", "##..##...", "#+..####+", "#+..#####", "##..##-#-", ".####.-.-", "..--.....", "........."],
            Icon::Star => ["....+....", "....#....", "...+#-...", "#++######", ".#+####-.", "..#+##-..", "..####-..", ".##-.-#-.", ".-.....-."],
        }
    }
}

/// Something to collect. `x`, `y` is its middle, in cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Pickup { pub icon: Icon, pub x: f32, pub y: f32, pub color: [u8; 3], pub actions: Vec<Action> }

#[derive(Clone, Debug, PartialEq)]
pub struct Sign { pub x: f32, pub y: f32, pub text: String }

/// How a level ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome { Won, Lost(String) }

/// A level's rules and how far along they are (saved, rewound and undone with
/// everything else).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub goal: String,
    pub counts: Vec<Count>,
    pub rules: Vec<Rule>,
    pub pickups: Vec<Pickup>,
    pub signs: Vec<Sign>,
    /// Frames played, and times the player died.
    pub frames: u32,
    pub deaths: u32,
    pub result: Option<Outcome>,
    /// The latest message, and how many frames it stays up.
    pub message: Option<(String, u32)>,
    was_dead: bool,
}

impl Rules {
    /// Nothing for a player to do here (no rules written).
    pub fn is_empty(&self) -> bool {
        self.goal.is_empty() && self.counts.is_empty() && self.rules.is_empty() && self.pickups.is_empty() && self.signs.is_empty()
    }
    pub fn count(&self, name: &str) -> Option<i64> {
        self.counts.iter().find(|c| c.name == name).map(|c| c.value)
    }
    /// Every list of actions in the rules.
    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        self.rules.iter().flat_map(|r| &r.actions).chain(self.pickups.iter().flat_map(|p| &p.actions))
    }
    /// Seconds left on each countdown that is shown.
    pub fn countdowns(&self) -> impl Iterator<Item = (&str, f32)> {
        self.rules.iter().filter(|r| !r.fired).filter_map(|r| match (&r.when, &r.show) {
            (When::After(s), Some(label)) => Some((label.as_str(), (s - self.frames as f32 / 60.0).max(0.0))),
            _ => None,
        })
    }
    pub(crate) fn say(&mut self, text: &str) {
        let frames = 200 + text.chars().count() as u32 * 4;
        self.message = Some((text.to_string(), frames));
    }

    /// Read one scene line that starts with `goal`, `count`, `pickup`, `sign`,
    /// `rule` or `progress`.
    pub fn read(&mut self, line: &str) -> Result<(), String> {
        let line = line.trim();
        let (command, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        let (head, actions) = rest.split_once(':').unwrap_or((rest, ""));
        let words: Vec<&str> = head.split_whitespace().collect();
        let xy = |k: usize| -> Option<(f32, f32)> {
            let n = |i: usize| words.get(i)?.parse::<f32>().ok().filter(|v: &f32| v.is_finite());
            Some((n(k)?, n(k + 1)?))
        };
        match command.to_lowercase().as_str() {
            "goal" => self.goal = rest.to_string(),
            "sign" => {
                let (x, y) = xy(0).ok_or("use `sign X Y WORDS`")?;
                let mut text = rest;
                for _ in 0..2 {
                    text = text.split_once(char::is_whitespace).map_or("", |p| p.1.trim_start());
                }
                self.signs.push(Sign { x, y, text: text.to_string() });
            }
            "count" => {
                // The label may hold anything, a colon too.
                let (front, show) = match rest.split_once(" show ") { Some((f, s)) => (f, Some(s.trim().to_string())), None => (rest, None) };
                let words: Vec<&str> = front.split_whitespace().collect();
                let usage = "use `count NAME START [of TOTAL] [show LABEL]`";
                let name = words.first().ok_or(usage)?.to_lowercase();
                if BUILT_IN.contains(&name.as_str()) || matches!(name.as_str(), "amount" | "burning") {
                    return Err(format!("`{name}` is already counted for you: pick another name"));
                }
                if self.count(&name).is_some() {
                    return Err(format!("there is already a count called `{name}`"));
                }
                let value = words.get(1).map_or(Ok(0), |v| v.parse().map_err(|_| usage))?;
                let of = match words.get(2..) {
                    None | Some([]) => None,
                    Some(["of", n]) => Some(n.parse().map_err(|_| usage)?),
                    _ => return Err(usage.into()),
                };
                self.counts.push(Count { name, value, of, show });
            }
            "pickup" => {
                let usage = "use `pickup coin|gem|heart|key|star X Y [#colour] : ACTIONS`";
                let icon = words.first().and_then(|w| Icon::ALL.into_iter().find(|i| i.name().eq_ignore_ascii_case(w))).ok_or(usage)?;
                let (x, y) = xy(1).ok_or(usage)?;
                let color = words.get(3).map(|c| crate::material::parse_color(c)).transpose()?.unwrap_or(icon.color());
                self.pickups.push(Pickup { icon, x, y, color, actions: trigger::parse_actions(actions)? });
            }
            "rule" => {
                let usage = "use `rule when A >= N : ACTIONS`, `rule after SECONDS : ...` or `rule every SECONDS : ...`";
                let seconds = || words.get(1).and_then(|w| w.parse::<f32>().ok()).filter(|s| s.is_finite() && (0.1..=100_000.0).contains(s)).ok_or(usage);
                let (when, mut k) = match words.first().map(|w| w.to_lowercase()).as_deref() {
                    Some("when") => { let (t, used) = Test::parse(&words[1..])?; (When::Is(t), used + 1) }
                    Some("after") => (When::After(seconds()?), 2),
                    Some("every") => (When::Every(seconds()?), 2),
                    _ => return Err(usage.into()),
                };
                let mut rule = Rule { when, repeat: false, show: None, actions: trigger::parse_actions(actions)?, fired: false, held: false };
                while let Some(w) = words.get(k) {
                    match w.to_lowercase().as_str() {
                        "repeat" => rule.repeat = true,
                        "fired" => rule.fired = true,
                        "held" => rule.held = true,
                        "show" if matches!(rule.when, When::After(_)) => { rule.show = Some(words[k + 1..].join(" ")); break; }
                        other => return Err(format!("rule: don't know `{other}`")),
                    }
                    k += 1;
                }
                self.rules.push(rule);
            }
            "progress" => {
                let n = |i: usize| words.get(i).and_then(|w| w.parse::<u32>().ok()).ok_or("use `progress FRAMES DEATHS`");
                (self.frames, self.deaths) = (n(0)?, n(1)?);
            }
            other => return Err(format!("unknown rule line `{other}`")),
        }
        Ok(())
    }

    /// The scene lines that say all this again.
    pub fn to_lines(&self) -> String {
        if self.is_empty() { return String::new(); }
        let mut s = String::from("\n# Rules (see src/rules.rs)\n");
        if !self.goal.is_empty() { s += &format!("goal {}\n", self.goal); }
        for c in &self.counts {
            s += &format!("count {} {}", c.name, c.value);
            if let Some(n) = c.of { s += &format!(" of {n}"); }
            if let Some(l) = &c.show { s += &format!(" show {l}"); }
            s.push('\n');
        }
        for g in &self.signs { s += &format!("sign {} {} {}\n", g.x, g.y, g.text); }
        for p in &self.pickups {
            s += &format!("pickup {} {} {}", p.icon.name(), p.x, p.y);
            if p.color != p.icon.color() { s += &format!(" #{:02x}{:02x}{:02x}", p.color[0], p.color[1], p.color[2]); }
            s += &format!(" : {}\n", trigger::actions_text(&p.actions));
        }
        for r in &self.rules { s += &r.to_line(); s.push('\n'); }
        if self.frames > 0 { s += &format!("progress {} {}\n", self.frames, self.deaths); }
        s
    }

    pub(crate) fn shift(&mut self, dx: i32, dy: i32) {
        let (fx, fy) = (dx as f32, dy as f32);
        for p in &mut self.pickups {
            (p.x, p.y) = (p.x + fx, p.y + fy);
            p.actions.iter_mut().for_each(|a| a.shift(dx, dy));
        }
        for g in &mut self.signs { (g.x, g.y) = (g.x + fx, g.y + fy); }
        for r in &mut self.rules {
            r.actions.iter_mut().for_each(|a| a.shift(dx, dy));
            if let When::Is(t) = &mut r.when { t.shift(dx, dy); }
        }
    }
}

impl Rule {
    pub fn to_line(&self) -> String {
        let mut s = String::from("rule ") + &match &self.when {
            When::Is(t) => format!("when {}", t.to_text()),
            When::After(n) => format!("after {n}"),
            When::Every(n) => format!("every {n}"),
        };
        if self.repeat { s += " repeat"; }
        if self.fired && !self.repeat && !matches!(self.when, When::Every(_)) { s += " fired"; }
        if self.held && self.repeat { s += " held"; }
        if let Some(l) = &self.show { s += &format!(" show {l}"); }
        s + " : " + &trigger::actions_text(&self.actions)
    }
}

/// Mistakes in a level's rules and triggers: counts that don't exist, unknown
/// materials and creatures.
pub fn mistakes(rules: &Rules, triggers: &[trigger::Trigger], mats: &Materials) -> Vec<String> {
    let mut out = Vec::new();
    let known = |n: &str| rules.count(n).is_some();
    let test = |t: &Test, out: &mut Vec<String>| match &t.what {
        What::Number(n) if !known(n) && !BUILT_IN.contains(&n.as_str()) => out.push(format!("rules: nothing is called `{n}` (add a line `count {n} 0`)")),
        What::Amount(m, _) if mats.id(m).is_none() => out.push(format!("rules: unknown material `{m}`")),
        _ => {}
    };
    for r in &rules.rules { if let When::Is(t) = &r.when { test(t, &mut out); } }
    for t in triggers { if let Some(t) = &t.when { test(t, &mut out); } }
    let mut kinds: Option<Vec<String>> = None;
    for a in rules.actions().chain(triggers.iter().flat_map(|t| &t.actions)) {
        match a {
            Action::Add(n, _) | Action::Set(n, _) if !known(n) => out.push(format!("rules: nothing is called `{n}` (add a line `count {n} 0`)")),
            Action::Fill(m, _) | Action::Drop(m, _) if mats.id(m).is_none() => out.push(format!("rules: unknown material `{m}`")),
            Action::Creature(k, ..) => {
                let kinds = kinds.get_or_insert_with(|| crate::creatures::species().unwrap_or_default().into_iter().map(|s| s.id).collect());
                if !kinds.contains(k) { out.push(format!("rules: unknown creature `{k}` ({})", kinds.join(", "))); }
            }
            _ => {}
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Solid or powder: something you can't stand inside.
fn blocks(world: &World, mats: &Materials, x: i32, y: i32) -> bool {
    !world.in_bounds(x, y) || matches!(mats.get(world.mat[world.idx(x as usize, y as usize)]).state, State::Solid | State::Powder)
}

/// Near (x, y), the closest place above with room for the player to stand.
fn standing_room(world: &World, mats: &Materials, x: f32, y: f32) -> (f32, f32) {
    let (w, h) = (crate::physics::actor_width() as i32, crate::physics::actor_height() as i32);
    for up in 0..60 {
        let (x0, y0) = (x.floor() as i32 - w / 2, y.floor() as i32 - up - h / 2);
        if (0..h).all(|dy| (0..w).all(|dx| !blocks(world, mats, x0 + dx, y0 + dy))) {
            return (x, y - up as f32);
        }
    }
    (x, y)
}

impl Sim {
    /// Which actor the player is, if there is one.
    pub fn player_index(&self) -> Option<usize> {
        self.physics.actor_status().iter().position(|a| a.creature.is_none())
    }

    /// The number behind a test right now.
    pub fn value_of(&self, what: &What, mats: &Materials) -> i64 {
        let cells = |(x, y, w, h): Area, is: &dyn Fn(usize) -> bool| -> i64 {
            let (x0, x1, y0, y1) = self.world.clip(x, x.saturating_add(w - 1), y, y.saturating_add(h - 1));
            let mut n = 0;
            for y in y0..=y1 {
                for x in x0..=x1 { n += is(self.world.idx(x as usize, y as usize)) as i64; }
            }
            n
        };
        match what {
            What::Amount(m, area) => mats.id(m).map_or(0, |id: MatId| cells(*area, &|i| self.world.mat[i] == id)),
            What::Burning(area) => cells(*area, &|i| self.world.is_burning(i)),
            What::Number(name) => match name.as_str() {
                "enemies" => self.physics.actor_status().iter().filter(|a| a.creature.is_some() && !a.dead).count() as i64,
                "health" => self.physics.player_status().map_or(0, |p| if p.dead { 0 } else { p.health.ceil() as i64 }),
                "deaths" => self.rules.deaths as i64,
                "time" => self.rules.frames as i64 / 60,
                "mission" => self.mission.as_ref().is_some_and(|m| m.complete) as i64,
                name => self.rules.count(name).unwrap_or(0),
            },
        }
    }

    pub fn passes(&self, t: &Test, mats: &Materials) -> bool {
        let v = self.value_of(&t.what, mats);
        match t.op {
            Op::AtLeast => v >= t.n,
            Op::AtMost => v <= t.n,
            Op::More => v > t.n,
            Op::Less => v < t.n,
            Op::Is => v == t.n,
            Op::IsNot => v != t.n,
        }
    }

    /// Do some actions now. `centre` is the middle of whatever caused them and
    /// `who` set it off (for `focus it`).
    pub fn act(&mut self, mats: &Materials, actions: &[Action], centre: (f32, f32), who: Option<crate::camera::Focus>) {
        use crate::camera::Focus;
        use crate::trigger::FocusAt;
        for a in actions {
            match a {
                Action::HeatCircle(cx, cy, r, t) => {
                    let (x0, x1, y0, y1) = self.world.clip(cx.saturating_sub(*r), cx.saturating_add(*r), cy.saturating_sub(*r), cy.saturating_add(*r));
                    for y in y0..=y1 {
                        for x in x0..=x1 {
                            if (x - cx).pow(2) + (y - cy).pow(2) <= r * r + r / 2 { self.set_heat(x, y, *t); }
                        }
                    }
                }
                Action::HeatRect(x, y, w, h, t) => {
                    let (x0, x1, y0, y1) = self.world.clip(*x, x.saturating_add(w - 1), *y, y.saturating_add(h - 1));
                    for y in y0..=y1 {
                        for x in x0..=x1 { self.set_heat(x, y, *t); }
                    }
                }
                Action::Message(m) => {
                    self.rules.say(m);
                    self.events.push(Event::Message(m.clone()));
                }
                Action::Checkpoint(at) => {
                    let (x, y) = at.unwrap_or(centre);
                    self.events.push(Event::Checkpoint(x, y));
                    self.checkpoint = Some((x, y));
                    // The player comes back here from now on.
                    let spot = standing_room(&self.world, mats, x, y);
                    if let Some(n) = self.player_index() { self.physics.edit_actor(n, |a| a.spawn = spot); }
                }
                Action::Score(n) => {
                    self.events.push(Event::Score(*n));
                    self.add_to("score", *n);
                }
                Action::SlowMo(f, s) => self.camera.slow_motion(*f, *s),
                Action::Zoom(z, s) => self.camera.zoom_in(*z, *s),
                Action::Focus(at, s) => {
                    let middle = Focus::Point(centre.0, centre.1);
                    let f = match at {
                        FocusAt::Box => middle,
                        FocusAt::Point(x, y) => Focus::Point(*x, *y),
                        FocusAt::It => who.unwrap_or(middle),
                    };
                    self.camera.look_at(f, *s);
                }
                Action::Shake(n) => self.camera.shake(*n),
                Action::CameraReset => self.camera.reset(),
                Action::Lighting(l, s, tint) => {
                    self.lighting.fade_to(*l, *s);
                    if let Some(t) = tint { self.lighting.tint_to(*t, *s); }
                }
                Action::Sun(to, s) => self.lighting.sun_to(*to, *s),
                Action::Sky(top, bottom, s) => self.backdrop.sky_to(*top, *bottom, *s),
                Action::Weather(Some(k), v, s) => self.weather.set(*k, *v, *s),
                Action::Weather(None, _, s) => self.weather.clear(*s),
                Action::Finish => {
                    self.events.push(Event::Finish);
                    self.rules.result.get_or_insert(Outcome::Won);
                }
                Action::Lose(why) => {
                    self.events.push(Event::Lose(why.clone()));
                    self.rules.result.get_or_insert(Outcome::Lost(why.clone()));
                }
                Action::Add(name, n) => self.add_to(name, *n),
                Action::Set(name, n) => {
                    if let Some(c) = self.rules.counts.iter_mut().find(|c| c.name == *name) { c.value = *n; }
                }
                Action::Goal(text) => self.rules.goal = text.clone(),
                Action::Fill(m, (x, y, w, h)) => {
                    let Some(id) = mats.id(m) else { continue };
                    let (x0, x1, y0, y1) = self.world.clip(*x, x.saturating_add(w - 1), *y, y.saturating_add(h - 1));
                    for y in y0..=y1 {
                        for x in x0..=x1 {
                            // Loose objects in the way stay whole.
                            if !self.world.is_owned(self.world.idx(x as usize, y as usize)) { self.world.set(mats, x as usize, y as usize, id); }
                        }
                    }
                }
                Action::Drop(m, (x, y, w, h)) => {
                    let Some(id) = mats.id(m) else { continue };
                    if self.physics.body_count() >= MAX_OBJECTS { continue; }
                    let (w, h) = (*w as usize, *h as usize);
                    let spec = crate::physics::BodySpec::from_mats(w, h, &vec![Some(id); w * h], mats, *x as f32 + w as f32 / 2.0, *y as f32 + h as f32 / 2.0);
                    self.physics.add(&mut self.world, mats, spec);
                }
                Action::Creature(kind, x, feet) => {
                    if self.physics.actor_status().len() >= MAX_ACTORS { continue; }
                    let Some(s) = crate::creatures::species().ok().and_then(|l| l.into_iter().find(|s| s.id == *kind)) else { continue };
                    let home = (*x, feet - s.height * 0.5);
                    let spec = crate::creatures::Creature::new(s, home).actor(mats, *x, *feet);
                    self.physics.add_actor(&mut self.world, mats, spec);
                }
                Action::Heal(n) => {
                    if let Some(i) = self.player_index() {
                        if *n >= 0.0 { self.physics.heal_actor(i, *n); } else { self.physics.damage_actor(i, -n, "hurt"); }
                    }
                }
                Action::Move(x, y) => {
                    let spot = standing_room(&self.world, mats, *x, *y);
                    if let Some(i) = self.player_index() { self.physics.move_actor(i, spot.0, spot.1); }
                }
            }
        }
    }

    fn set_heat(&mut self, x: i32, y: i32, t: f32) {
        let i = self.world.idx(x as usize, y as usize);
        self.world.temp[i] = t;
        self.world.wake_at(i);
    }

    fn add_to(&mut self, name: &str, n: i64) {
        if let Some(c) = self.rules.counts.iter_mut().find(|c| c.name == name) { c.value = c.value.saturating_add(n); }
    }

    /// One frame of the level's rules.
    pub(crate) fn run_rules(&mut self, mats: &Materials) {
        if let Some((_, left)) = self.rules.message.as_mut() {
            *left = left.saturating_sub(1);
            if *left == 0 { self.rules.message = None; }
        }
        if self.rules.is_empty() || self.rules.result.is_some() { return; }
        self.rules.frames = self.rules.frames.saturating_add(1);
        let player = self.physics.player_status();
        let dead = player.as_ref().is_some_and(|p| p.dead);
        if dead && !self.rules.was_dead { self.rules.deaths += 1; }
        self.rules.was_dead = dead;

        // Picked up by the player's body, or by the followed vehicle's middle.
        let taker = match &player {
            Some(p) if !p.dead => Some(((p.x, p.y + (crate::physics::actor_height() as f32 - p.body_height) / 2.0), 7.5, p.body_height / 2.0 + 4.0)),
            Some(_) => None,
            None => self.follow.and_then(|id| self.physics.centre(id)).map(|c| (c, 14.0, 14.0)),
        };
        if let Some((at, rx, ry)) = taker {
            let near = |p: &Pickup| (p.x - at.0).abs() < rx && (p.y - at.1).abs() < ry;
            let (taken, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.rules.pickups).into_iter().partition(near);
            self.rules.pickups = left;
            for p in taken {
                if let Some(glass) = mats.id("glass") {
                    self.world.sound(crate::sound::Sound { kind: crate::sound::Kind::Hit, x: p.x, y: p.y, mat: glass, other: glass, loud: 0.45, size: 3.0 });
                }
                self.act(mats, &p.actions, (p.x, p.y), None);
            }
        }

        let frames = self.rules.frames;
        let mut go = Vec::new();
        for n in 0..self.rules.rules.len() {
            let r = &self.rules.rules[n];
            let (now, once) = match &r.when {
                When::Is(t) => {
                    if (r.fired && !r.repeat) || (t.looks_at_cells() && frames % LOOK_EVERY != 0) { continue; }
                    (self.passes(t, mats), !r.repeat)
                }
                When::After(s) => (!r.fired && frames as f32 >= s * 60.0, true),
                When::Every(s) => (frames.is_multiple_of((s * 60.0).round().max(1.0) as u32), false),
            };
            let every = matches!(r.when, When::Every(_));
            if now && (once || every || !r.held) { go.push(n); }
            let r = &mut self.rules.rules[n];
            r.held = now && !every;
            r.fired |= now;
        }
        let centre = player.map_or((self.world.w as f32 / 2.0, self.world.h as f32 / 2.0), |p| (p.x, p.y));
        for n in go {
            let actions = self.rules.rules[n].actions.clone();
            self.act(mats, &actions, centre, None);
        }
    }
}
