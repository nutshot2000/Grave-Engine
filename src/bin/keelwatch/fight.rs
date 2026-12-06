//! One encounter, running on the same material simulation as the editor.
use grave_engine::{Materials, Sim, scene, world::BURNING};
use std::{fs, path::Path};

pub const ROOMS: [&str; 4] = ["Shields", "Gunnery", "Engines", "Reactor"];
pub const NAMES: [&str; 3] = ["Iona", "Pax", "Sol"];
const STATIONS: [(f32, f32); 4] = [(40., 54.), (108., 54.), (40., 80.), (108., 80.)];
const CABLES: [(i32, i32); 4] = [(31, 51), (121, 51), (32, 76), (120, 75)];
const TARGETS: [usize; 6] = [3, 1, 2, 0, 3, 1];
pub const SALVO: u32 = 480;
pub const CHARGE: u32 = 420;
pub const SHIELD: u32 = 360;

pub struct Crew {
    pub x: f32,
    pub y: f32,
    pub dest: usize,
}
impl Crew {
    fn new(room: usize) -> Self {
        let (x, y) = STATIONS[room];
        Self { x, y, dest: room }
    }
    pub fn arrived(&self) -> bool {
        (self.x, self.y) == STATIONS[self.dest]
    }
    fn step(&mut self) {
        let (x, y) = STATIONS[self.dest];
        // Both decks share one ladder. A new order can reverse a climb mid-rung.
        if self.y != y && self.x == 56. {
            self.y += (y - self.y).clamp(-0.23, 0.23);
        } else {
            let goal = if self.y == y { x } else { 56. };
            self.x += (goal - self.x).clamp(-0.38, 0.38);
        }
    }
}
pub struct Fight {
    pub sim: Sim,
    pub mats: Materials,
    pub crew: [Crew; 3],
    pub power: [bool; 3],
    pub integrity: [u32; 4],
    pub hot: [bool; 4],
    pub hull: i32,
    pub enemy: i32,
    pub charge: u32,
    pub shield: u32,
    pub evade: u32,
    pub clock: u32,
    pub salvo: usize,
    pub paused: bool,
    pub queued: bool,
    pub notice: String,
    pub beam: u8,
    pub impact: u8,
    pub impact_at: (f32, f32),
    ticks: u32,
}
impl Fight {
    pub fn new() -> Self {
        let mats = Materials::load_dir("materials");
        let source = fs::read_to_string("scenes/keelwatch.txt").expect("Keelwatch scene");
        let (sim, problems) =
            scene::load(&source, &mats, Some(Path::new("scenes"))).into_sim(&mats);
        assert!(problems.is_empty(), "{problems:?}");
        Self {
            sim,
            mats,
            crew: [Crew::new(0), Crew::new(1), Crew::new(2)],
            power: [true, true, false],
            integrity: [100; 4],
            hot: [false; 4],
            hull: 8,
            enemy: 8,
            charge: 0,
            shield: SHIELD,
            evade: 0,
            clock: 210,
            salvo: 0,
            paused: true,
            queued: false,
            notice: "Incoming piercing shot lined up on the reactor.".into(),
            beam: 0,
            impact: 0,
            impact_at: (120., 75.),
            ticks: 0,
        }
    }
    pub fn over(&self) -> bool {
        self.hull <= 0 || self.enemy <= 0
    }
    pub fn target(&self) -> usize {
        TARGETS[self.salvo % TARGETS.len()]
    }
    pub fn piercing(&self) -> bool {
        self.salvo % 3 != 1
    }
    pub fn capacity(&self) -> usize {
        if self.integrity[3] < 40 { 1 } else { 2 }
    }
    pub fn toggle(&mut self, r: usize) {
        if self.over() {
            return;
        }
        if r == 3 {
            self.notice = "The reactor supplies the other three rooms.".into();
            return;
        }
        if !self.power[r] && self.power.iter().filter(|p| **p).count() >= self.capacity() {
            self.notice = "Switch another system off to free a power cell.".into();
            return;
        }
        self.power[r] = !self.power[r];
        self.notice = format!(
            "{} power {}.",
            ROOMS[r],
            if self.power[r] { "online" } else { "offline" }
        );
    }
    pub fn order(&mut self, c: usize, r: usize) {
        if self.over() {
            return;
        }
        self.crew[c].dest = r;
        self.notice = format!("{} assigned to {}.", NAMES[c], ROOMS[r]);
    }
    pub fn fire(&mut self) {
        if self.over() {
            return;
        }
        self.queued = !self.queued;
        self.notice = if self.queued {
            "Battery will fire as soon as charged and crewed."
        } else {
            "Fire order cancelled."
        }
        .into();
    }
    fn mark_hit(&mut self, r: usize) {
        self.hull -= 1;
        self.integrity[r] = self.integrity[r].saturating_sub(65);
        if r == 3 && self.capacity() == 1 && self.power.iter().filter(|p| **p).count() > 1 {
            let shed = self.power.iter().rposition(|p| *p).unwrap();
            self.power[shed] = false;
        }
        let (x, y) = CABLES[r];
        let w = &mut self.sim.world;
        w.heat_circle(x, y, 5, 650.);
        let i = w.idx(x as usize, (y - 1) as usize);
        w.transform(&self.mats, i, self.mats.id("fire").unwrap());
        if r == 2 {
            for y in 64..69 {
                let i = w.idx(37, y);
                w.make_air(i);
            }
        }
        self.notice = format!("{} hit! Send crew to extinguish and repair.", ROOMS[r]);
    }
    fn service(&mut self, r: usize, staff: u32) {
        let (x, y) = CABLES[r];
        let w = &mut self.sim.world;
        let fire = self.mats.id("fire").unwrap();
        let mut hot = false;
        for row in (y - 11)..=(y + 2) {
            for col in (x - 6)..=(x + 6) {
                let i = w.idx(col as usize, row as usize);
                if w.is_burning(i) || w.mat[i] == fire || w.temp[i] > 300. {
                    hot = true;
                    if staff > 0 {
                        w.temp[i] = 20.;
                        if w.mat[i] == fire {
                            w.make_air(i);
                        }
                        w.flags[i] &= !BURNING;
                        w.burn[i] = 0;
                        w.wake_at(i);
                    }
                }
            }
        }
        self.hot[r] = hot;
        if !hot {
            self.integrity[r] = (self.integrity[r] + staff * 3).min(100);
        }
    }
    pub fn step(&mut self) {
        if self.paused || self.over() {
            return;
        }
        self.ticks += 1;
        self.beam = self.beam.saturating_sub(1);
        self.impact = self.impact.saturating_sub(1);
        self.sim.step(&self.mats);
        let mut staff = [0; 4];
        for c in &mut self.crew {
            c.step();
            if c.arrived() {
                staff[c.dest] += 1;
            }
        }
        if self.ticks % 12 == 0 {
            for (r, n) in staff.iter().enumerate() {
                self.service(r, *n);
            }
        }
        if self.ticks % 240 == 0 && self.integrity[3] < 40 {
            self.hull -= 1;
            if self.over() {
                return;
            }
        }
        let active = |r: usize| self.power[r] && self.integrity[r] >= 40 && !self.hot[r];
        let (s, g, e) = (active(0), active(1), active(2));
        if s {
            self.shield = (self.shield + 1 + staff[0]).min(SHIELD);
        }
        if e && staff[2] > 0 {
            self.evade = (self.evade + 1).min(300);
        } else {
            self.evade = 0;
        }
        if g && staff[1] > 0 {
            self.charge = (self.charge + staff[1]).min(CHARGE);
            if self.queued && self.charge == CHARGE {
                self.enemy -= 2;
                self.charge = 0;
                self.queued = false;
                self.beam = 20;
                let w = &mut self.sim.world;
                let x = 187 + (6 - self.enemy) as usize * 4;
                for y in 47..51 {
                    for col in x..x + 4 {
                        let i = w.idx(col, y);
                        w.make_air(i);
                    }
                }
                self.notice = "Direct hit on the Red Kite.".into();
                if self.over() {
                    return;
                }
            }
        }
        self.clock -= 1;
        if self.clock == 0 {
            let r = self.target();
            let (x, y) = CABLES[r];
            self.impact_at = (x as f32, y as f32);
            self.impact = 24;
            if self.evade == 300 {
                self.impact_at = (18., 18.);
                self.evade = 0;
                self.notice = "Kestrel evaded the volley.".into();
            } else if !self.piercing() && s && self.shield == SHIELD {
                self.impact_at = (153., 50.);
                self.shield = 0;
                self.notice = "Shields absorbed the volley.".into();
            } else {
                self.mark_hit(r);
            }
            self.salvo += 1;
            self.clock = SALVO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_orders_and_a_complete_rescue_and_win() {
        let mut f = Fight::new();
        f.order(2, 3);
        f.fire();
        for _ in 0..60 {
            f.step();
        }
        assert_eq!(f.clock, 210);
        assert_eq!(f.crew[2].x, 40.);
        f.paused = false;
        for _ in 0..210 {
            f.step();
        }
        assert!(f.integrity[3] < 40);
        assert_eq!(f.capacity(), 1);
        assert!(!f.power[1]);
        let mut repaired = false;
        for _ in 0..5400 {
            if f.capacity() == 2 && !f.power[1] {
                f.toggle(1);
                repaired = true;
            }
            if !f.queued {
                f.fire();
            }
            f.step();
            if f.over() {
                break;
            }
        }
        assert!(
            repaired,
            "hull {} integrity {:?} hot {:?} sol {} {} arrived {}",
            f.hull,
            f.integrity,
            f.hot,
            f.crew[2].x,
            f.crew[2].y,
            f.crew[2].arrived()
        );
        assert!(
            f.hull > 0 && f.enemy == 0,
            "hull {} enemy {} {:?}",
            f.hull,
            f.enemy,
            f.integrity
        );
    }

    #[test]
    fn neglected_reactor_loses_and_retry_starts_clean() {
        let mut f = Fight::new();
        f.paused = false;
        for _ in 0..4000 {
            f.step();
        }
        assert!(f.hull <= 0);
        let frame = f.clock;
        f.step();
        assert_eq!(frame, f.clock);
        let fresh = Fight::new();
        assert_eq!(fresh.hull, 8);
        assert!(fresh.paused);
    }

    #[test]
    fn reroute_mid_climb_and_breach_the_coolant_tank() {
        let mut f = Fight::new();
        f.order(0, 2);
        for _ in 0..75 {
            f.crew[0].step();
        }
        assert!(f.crew[0].y > 54. && f.crew[0].y < 80.);
        f.order(0, 1);
        for _ in 0..500 {
            f.crew[0].step();
        }
        assert!(f.crew[0].arrived());
        f.mark_hit(2);
        for _ in 0..100 {
            f.sim.step(&f.mats);
        }
        let w = &f.sim.world;
        let water = f.mats.id("water").unwrap();
        assert!((38..78).any(|x| (66..80).any(|y| w.mat[w.idx(x, y)] == water)));
    }
}
