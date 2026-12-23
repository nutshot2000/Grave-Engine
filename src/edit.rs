//! Editing: areas of scenery, flipping/turning/resizing, and undo history.
//!
//! Everything here works on a running `Sim`, so the editor (and later, AI
//! agents through the command channel) can change the world at any time.

use crate::material::{AIR, MatId, Materials, State};
use crate::physics::{BodyCell, BodySpec};
use crate::sim::{Sim, Snapshot};
use crate::template::Instance;
use crate::world::{OWNED, World};

/// A rectangle of cells, corners included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Region {
    /// From any two corners, clipped to the world.
    pub fn new(world: &World, ax: i32, ay: i32, bx: i32, by: i32) -> Self {
        let (w, h) = (world.w as i32 - 1, world.h as i32 - 1);
        Region {
            x0: ax.min(bx).clamp(0, w),
            y0: ay.min(by).clamp(0, h),
            x1: ax.max(bx).clamp(0, w),
            y1: ay.max(by).clamp(0, h),
        }
    }
    pub fn w(&self) -> usize {
        (self.x1 - self.x0 + 1) as usize
    }
    pub fn h(&self) -> usize {
        (self.y1 - self.y0 + 1) as usize
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
    pub fn moved(&self, dx: i32, dy: i32) -> Self {
        Region { x0: self.x0 + dx, y0: self.y0 + dy, x1: self.x1 + dx, y1: self.y1 + dy }
    }
}

/// A cut-out piece of the world (scenery, sand, water... not objects).
#[derive(Clone, Debug)]
pub struct Clip {
    pub w: usize,
    pub h: usize,
    pub cells: Vec<Option<BodyCell>>,
}

fn cell_at(world: &World, i: usize) -> BodyCell {
    BodyCell {
        mat: world.mat[i],
        temp: world.temp[i],
        burn: world.burn[i],
        life: world.life[i],
        flags: world.flags[i] & !OWNED,
        shade: world.shade[i],
        paint: world.paint[i],
    }
}

fn put(world: &mut World, i: usize, c: BodyCell) {
    world.wake_at(i);
    world.mat[i] = c.mat;
    world.temp[i] = c.temp;
    world.burn[i] = c.burn;
    world.life[i] = c.life;
    world.flags[i] = c.flags & !OWNED;
    world.shade[i] = c.shade;
    world.paint[i] = c.paint;
}

/// Copy everything that isn't air (or an object) inside a region.
pub fn copy_region(world: &World, r: Region) -> Clip {
    let (w, h) = (r.w(), r.h());
    let mut cells = vec![None; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = world.idx(r.x0 as usize + x, r.y0 as usize + y);
            if world.mat[i] != AIR && !world.is_owned(i) {
                cells[y * w + x] = Some(cell_at(world, i));
            }
        }
    }
    Clip { w, h, cells }
}

/// Cut a region out, leaving air (objects are left alone).
pub fn cut_region(world: &mut World, r: Region) -> Clip {
    let clip = copy_region(world, r);
    for y in r.y0..=r.y1 {
        for x in r.x0..=r.x1 {
            let i = world.idx(x as usize, y as usize);
            if !world.is_owned(i) && world.mat[i] != AIR {
                let t = world.temp[i];
                world.make_air(i);
                world.temp[i] = t;
            }
        }
    }
    clip
}

/// Paste a clip with its top-left corner at (x0, y0). Empty parts of the
/// clip don't overwrite anything; objects aren't painted over.
pub fn paste_clip(world: &mut World, clip: &Clip, x0: i32, y0: i32) {
    for y in 0..clip.h {
        for x in 0..clip.w {
            let Some(c) = clip.cells[y * clip.w + x] else { continue };
            let (wx, wy) = (x0 + x as i32, y0 + y as i32);
            if !world.in_bounds(wx, wy) {
                continue;
            }
            let i = world.idx(wx as usize, wy as usize);
            if !world.is_owned(i) {
                put(world, i, c);
            }
        }
    }
}

/// Turn every non-air cell in a region (or of an object) into another material.
pub fn recolor(cells: &mut [Option<BodyCell>], mats: &Materials, to: MatId) {
    let t = mats.get(to).temperature;
    for c in cells.iter_mut().flatten() {
        c.mat = to;
        c.temp = t;
        c.burn = 0;
        c.life = 0;
        c.flags = 0;
    }
}

/// Flip, turn and resize grids of cells (clips and objects alike).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transform {
    FlipH,
    FlipV,
    /// A quarter turn clockwise.
    Turn,
    /// Resize by this factor (nearest-cell, so pixel art stays crisp).
    Scale(f32),
}

pub fn transform_grid(w: usize, h: usize, cells: &[Option<BodyCell>], t: Transform) -> (usize, usize, Vec<Option<BodyCell>>) {
    match t {
        Transform::FlipH => {
            let mut out = vec![None; w * h];
            for y in 0..h {
                for x in 0..w {
                    out[y * w + (w - 1 - x)] = cells[y * w + x];
                }
            }
            (w, h, out)
        }
        Transform::FlipV => {
            let mut out = vec![None; w * h];
            for y in 0..h {
                for x in 0..w {
                    out[(h - 1 - y) * w + x] = cells[y * w + x];
                }
            }
            (w, h, out)
        }
        Transform::Turn => {
            // New grid is h wide and w tall.
            let mut out = vec![None; w * h];
            for y in 0..h {
                for x in 0..w {
                    out[x * h + (h - 1 - y)] = cells[y * w + x];
                }
            }
            (h, w, out)
        }
        Transform::Scale(f) => {
            let f = f.clamp(0.05, 20.0);
            let nw = ((w as f32 * f).round() as usize).clamp(1, 2048);
            let nh = ((h as f32 * f).round() as usize).clamp(1, 2048);
            let mut out = vec![None; nw * nh];
            for y in 0..nh {
                for x in 0..nw {
                    let sx = ((x as f32 + 0.5) * w as f32 / nw as f32) as usize;
                    let sy = ((y as f32 + 0.5) * h as f32 / nh as f32) as usize;
                    out[y * nw + x] = cells[sy.min(h - 1) * w + sx.min(w - 1)];
                }
            }
            (nw, nh, out)
        }
    }
}

impl Clip {
    pub fn transform(&mut self, t: Transform) {
        let (w, h, cells) = transform_grid(self.w, self.h, &self.cells, t);
        *self = Clip { w, h, cells };
    }
}

/// Apply a flip/turn/resize to an object, keeping its centre where it is.
pub fn transform_body(spec: &mut BodySpec, t: Transform) {
    let (w, h, cells) = transform_grid(spec.w, spec.h, &spec.cells, t);
    spec.w = w;
    spec.h = h;
    spec.cells = cells;
}

/// Flip, turn or resize an area of scenery in place (around its centre).
/// Returns the area the result now covers.
pub fn transform_region(world: &mut World, r: Region, t: Transform) -> Region {
    let mut clip = cut_region(world, r);
    clip.transform(t);
    let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
    let x0 = (cx - (clip.w as f32 - 1.0) / 2.0).round() as i32;
    let y0 = (cy - (clip.h as f32 - 1.0) / 2.0).round() as i32;
    paste_clip(world, &clip, x0, y0);
    Region::new(world, x0, y0, x0 + clip.w as i32 - 1, y0 + clip.h as i32 - 1)
}

/// What's in an area: (material name, cell count), most common first.
pub fn census(cells: impl Iterator<Item = MatId>, mats: &Materials) -> Vec<(String, usize)> {
    let mut count = vec![0usize; mats.list.len()];
    for m in cells {
        if (m as usize) < count.len() {
            count[m as usize] += 1;
        }
    }
    let mut out: Vec<(String, usize)> = count
        .iter()
        .enumerate()
        .filter(|(i, n)| **n > 0 && *i as MatId != AIR)
        .map(|(i, n)| (mats.list[i].name.clone(), *n))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

/// Is a cell something the Select tool should treat as scenery (not air or gas)?
pub fn is_stuff(world: &World, mats: &Materials, i: usize) -> bool {
    !world.is_owned(i) && mats.get(world.mat[i]).state != State::Gas
}

// ------------------------------------------------------------------ undo --

/// One cell's full state, for undo.
#[derive(Clone, Copy, PartialEq)]
struct CellState {
    mat: MatId,
    temp: f32,
    burn: u16,
    life: u16,
    flags: u8,
    shade: u8,
    paint: u32,
    tex: u16,
    coat: MatId,
    coat_until: u32,
    back: MatId,
    depth_air: bool,
}

fn state(w: &World, i: usize) -> CellState {
    CellState { mat: w.mat[i], temp: w.temp[i], burn: w.burn[i], life: w.life[i], flags: w.flags[i], shade: w.shade[i], paint: w.paint[i], tex: w.tex[i], coat: w.coat[i], coat_until: w.coat_until[i], back: w.back[i], depth_air: w.depth_air[i] }
}

/// `state`, as it is once objects are lifted out of the grid (they're kept
/// separately): their cells are air, the same as `Sim::snapshot` leaves them.
fn state_lifted(w: &World, i: usize) -> CellState {
    let s = state(w, i);
    if w.is_owned(i) { CellState { mat: AIR, paint: 0, coat: AIR, flags: 0, life: 0, burn: 0, ..s } } else { s }
}

fn restore_state(w: &mut World, i: usize, s: CellState) {
    w.mat[i] = s.mat;
    w.temp[i] = s.temp;
    w.burn[i] = s.burn;
    w.life[i] = s.life;
    w.flags[i] = s.flags;
    w.shade[i] = s.shade;
    w.paint[i] = s.paint;
    w.tex[i] = s.tex;
    w.coat[i] = s.coat;
    w.coat_until[i] = s.coat_until;
    w.back[i] = s.back;
    w.depth_air[i] = s.depth_air;
}

/// One undoable step: only the cells that changed, plus the objects before
/// and after (objects are small).
struct Step {
    label: String,
    /// (cell, before, after)
    cells: Vec<(u32, CellState, CellState)>,
    /// A different-sized world (loading a scene): keep the whole thing.
    whole: Option<(Snapshot, Snapshot)>,
    bodies_before: Vec<BodySpec>,
    bodies_after: Vec<BodySpec>,
    links_before: Vec<Option<Instance>>,
    links_after: Vec<Option<Instance>>,
    joints_before: Vec<crate::physics::JointSpec>,
    joints_after: Vec<crate::physics::JointSpec>,
    follow_before: Option<u64>,
    follow_after: Option<u64>,
    /// Lighting (lamps on objects numbered like joints).
    supplies_before: crate::supplies::Supplies,
    supplies_after: crate::supplies::Supplies,
    mining_before: crate::mining::Mining,
    mining_after: crate::mining::Mining,
    mission_before: Option<crate::mission::Mission>,
    mission_after: Option<crate::mission::Mission>,
    lighting_before: crate::light::Lighting,
    lighting_after: crate::light::Lighting,
    backdrop_before: crate::backdrop::Backdrop,
    backdrop_after: crate::backdrop::Backdrop,
    weather_before: crate::weather::Weather,
    weather_after: crate::weather::Weather,
}

/// Undo and redo for everything the editor does.
///
/// Call `touch` just before changing the world. Changes are gathered into one
/// step until you call `commit` (or nothing changes for a moment and you call
/// `commit_if_idle`), so a whole paint stroke undoes in one go.
#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    pending: Option<(Snapshot, String)>,
    last_touch: Option<std::time::Instant>,
}

/// Steps kept. Each step only stores what changed, so this is plenty.
const MAX_STEPS: usize = 2000;

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// About to change something: remember how things were (once per step).
    pub fn touch(&mut self, sim: &mut Sim, label: &str) {
        // Edited by hand: everything wakes up and gets looked at again.
        sim.world.wake_all();
        if self.pending.is_none() {
            self.pending = Some((sim.snapshot(), label.to_string()));
        }
        self.last_touch = Some(std::time::Instant::now());
    }

    /// Is a step being gathered?
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// Finish the current step if nothing has changed for `quiet` seconds.
    pub fn commit_if_idle(&mut self, sim: &mut Sim, quiet: f32) {
        if self.last_touch.is_some_and(|t| t.elapsed().as_secs_f32() >= quiet) {
            self.commit(sim);
        }
    }

    /// Finish the current step now.
    pub fn commit(&mut self, sim: &mut Sim) {
        let Some((before, label)) = self.pending.take() else { return };
        self.last_touch = None;
        let after = sim.snapshot();
        let step = if before.actors != after.actors
            || before.triggers != after.triggers
            || before.rules != after.rules
            || before.world.ambient != after.world.ambient
            || (before.world.w, before.world.h) != (after.world.w, after.world.h)
            || before.pumps != after.pumps
            || before.upright != after.upright
            || before.checkpoint != after.checkpoint
            || before.world.wind != after.world.wind
            || before.world.turbulence != after.world.turbulence
            || !before.layers.is_empty() || !after.layers.is_empty()
        {
            Step {
                label,
                cells: Vec::new(),
                whole: Some((before, after)),
                bodies_before: Vec::new(),
                bodies_after: Vec::new(),
                links_before: Vec::new(),
                links_after: Vec::new(),
                joints_before: Vec::new(),
                joints_after: Vec::new(),
                follow_before: None,
                follow_after: None,
                supplies_before: Default::default(), supplies_after: Default::default(),
                mining_before: Default::default(), mining_after: Default::default(),
                mission_before: None, mission_after: None,
                lighting_before: Default::default(),
                lighting_after: Default::default(),
                backdrop_before: Default::default(),
                backdrop_after: Default::default(),
                weather_before: Default::default(),
                weather_after: Default::default(),
            }
        } else {
            let mut cells = Vec::new();
            for i in 0..after.world.mat.len() {
                let (a, b) = (state(&before.world, i), state(&after.world, i));
                if a != b {
                    cells.push((i as u32, a, b));
                }
            }
            if cells.is_empty()
                && before.bodies.len() == after.bodies.len()
                && same_bodies(&before.bodies, &after.bodies)
                && before.instances == after.instances
                && before.joints == after.joints
                && before.follow == after.follow
                && before.supplies == after.supplies
                && before.mining == after.mining
                && before.mission == after.mission
                && before.lighting == after.lighting
                && before.backdrop == after.backdrop
                && before.weather == after.weather
            {
                return; // nothing actually changed
            }
            Step {
                label,
                cells,
                whole: None,
                bodies_before: before.bodies,
                bodies_after: after.bodies,
                links_before: before.instances,
                links_after: after.instances,
                joints_before: before.joints,
                joints_after: after.joints,
                follow_before: before.follow,
                follow_after: after.follow,
                supplies_before: before.supplies, supplies_after: after.supplies,
                mining_before: before.mining, mining_after: after.mining,
                mission_before: before.mission, mission_after: after.mission,
                lighting_before: before.lighting,
                lighting_after: after.lighting,
                backdrop_before: before.backdrop,
                backdrop_after: after.backdrop,
                weather_before: before.weather,
                weather_after: after.weather,
            }
        };
        self.undo.push(step);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.pending.is_some()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// What the next undo would undo.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }
    pub fn len(&self) -> usize {
        self.undo.len()
    }
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }

    /// Undo the last step. Returns its label.
    pub fn undo(&mut self, sim: &mut Sim, mats: &Materials) -> Option<String> {
        self.commit(sim);
        let step = self.undo.pop()?;
        apply(sim, mats, &step, false);
        let label = step.label.clone();
        self.redo.push(step);
        Some(label)
    }

    /// Redo the last undone step. Returns its label.
    pub fn redo(&mut self, sim: &mut Sim, mats: &Materials) -> Option<String> {
        self.commit(sim);
        let step = self.redo.pop()?;
        apply(sim, mats, &step, true);
        let label = step.label.clone();
        self.undo.push(step);
        Some(label)
    }
}

fn same_bodies(a: &[BodySpec], b: &[BodySpec]) -> bool {
    a.iter().zip(b).all(|(a, b)| {
        a.w == b.w
            && a.h == b.h
            && (a.x - b.x).abs() < 0.01
            && (a.y - b.y).abs() < 0.01
            && (a.angle - b.angle).abs() < 0.001
            && a.assembly == b.assembly
            && a.depth == b.depth
            && a.cells == b.cells
    })
}

/// Put the world into the before (or after) state of a step.
fn apply(sim: &mut Sim, mats: &Materials, step: &Step, forward: bool) {
    if let Some((before, after)) = &step.whole {
        *sim = Sim::restore(if forward { after } else { before }, mats);
        return;
    }
    let mut snap = sim.snapshot();
    for &(i, before, after) in &step.cells {
        restore_state(&mut snap.world, i as usize, if forward { after } else { before });
    }
    // Objects are restored as a whole set; the cells above never include them.
    for i in 0..snap.world.mat.len() {
        if snap.world.flags[i] & OWNED != 0 {
            snap.world.make_air(i);
        }
    }
    snap.bodies = if forward { step.bodies_after.clone() } else { step.bodies_before.clone() };
    snap.instances = if forward { step.links_after.clone() } else { step.links_before.clone() };
    snap.joints = if forward { step.joints_after.clone() } else { step.joints_before.clone() };
    snap.supplies = if forward {step.supplies_after.clone()}else{step.supplies_before.clone()};
    snap.mining = if forward {step.mining_after.clone()}else{step.mining_before.clone()};
    snap.mission = if forward {step.mission_after.clone()}else{step.mission_before.clone()};
    snap.follow = if forward { step.follow_after } else { step.follow_before };
    snap.lighting = if forward { step.lighting_after.clone() } else { step.lighting_before.clone() };
    snap.backdrop = if forward { step.backdrop_after.clone() } else { step.backdrop_before.clone() };
    snap.weather = if forward { step.weather_after.clone() } else { step.weather_before.clone() };
    for b in snap.bodies.iter_mut() {
        b.vx = 0.0;
        b.vy = 0.0;
        b.spin = 0.0;
    }
    *sim = Sim::restore(&snap, mats);
}

/// Paint an object's cells into the world as fixed scenery, exactly where
/// it's drawn (used to "freeze" an object in place).
pub fn freeze(world: &mut World, spec: &BodySpec) {
    let (c, s) = (spec.angle.cos(), spec.angle.sin());
    let (hw, hh) = (spec.w as f32 / 2.0, spec.h as f32 / 2.0);
    let r = (hw * hw + hh * hh).sqrt() + 1.0;
    for wy in (spec.y - r).floor() as i32..=(spec.y + r).ceil() as i32 {
        for wx in (spec.x - r).floor() as i32..=(spec.x + r).ceil() as i32 {
            if !world.in_bounds(wx, wy) {
                continue;
            }
            let (dx, dy) = (wx as f32 + 0.5 - spec.x, wy as f32 + 0.5 - spec.y);
            let (lx, ly) = (c * dx + s * dy + hw, -s * dx + c * dy + hh);
            if lx < 0.0 || ly < 0.0 || lx as usize >= spec.w || ly as usize >= spec.h {
                continue;
            }
            if let Some(cell) = spec.cells[ly as usize * spec.w + lx as usize] {
                let i = world.idx(wx as usize, wy as usize);
                if !world.is_owned(i) {
                    put(world, i, cell);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- rewind --

/// One recorded moment: the cells that changed since the moment before
/// (or every cell, for a keyframe), plus all the objects.
struct Moment {
    size: (usize, usize),
    triggers: Vec<crate::trigger::Trigger>,
    rules: crate::rules::Rules,
    checkpoint: Option<(f32, f32)>,
    lighting: crate::light::Lighting,
    weather: crate::weather::Weather,
    backdrop: crate::backdrop::Backdrop,
    pumps: Vec<crate::pump::Pump>,
    upright: Vec<(u64, crate::physics::Balance)>,
    wind: f32,
    turbulence: f32,
    supplies: crate::supplies::Supplies,
    mining: crate::mining::Mining,
    mission: Option<crate::mission::Mission>,
    ambient: f32,
    layers: Vec<Snapshot>,
    layer_names: Vec<String>,
    frame: u32,
    keyframe: Option<Vec<Block>>,
    cells: Vec<(u32, CellState)>,
    flying: Vec<crate::world::Flyer>,
    actors: Vec<crate::physics::ActorSpec>,
    bodies: Vec<BodySpec>,
    links: Vec<Option<Instance>>,
    joints: Vec<crate::physics::JointSpec>,
    follow: Option<u64>,
}

/// The cells of one 32x32 block (smaller at the world's far edges), row by
/// row. Full copies share the blocks that didn't change between them.
type Block = std::sync::Arc<[CellState]>;

/// Records what happens during Play so you can scrub back to any moment.
///
/// Every `every` frames a moment is stored. Normally only the cells that
/// changed are kept (only the world's awake blocks are looked at); every
/// `KEYFRAME_EVERY` moments the whole grid is kept, so scrubbing never has to
/// replay far. Blocks that stayed the same are shared between those. When it gets too big, the oldest
/// stretch is dropped.
pub struct Timeline {
    moments: Vec<Moment>,
    /// The grid as of the newest moment (what changes are compared against).
    last: Vec<CellState>,
    pub every: u32,
    counter: u32,
    bytes: usize,
    /// When the newest moment, and the newest whole copy, were taken
    /// (`World::change_mark`; 0 = look at everything).
    mark: u64,
    key_mark: u64,
}

const KEYFRAME_EVERY: usize = 40;
/// Rough memory limit for the recording.
const TIMELINE_BYTES: usize = 400 * 1024 * 1024;
/// Temperature changes smaller than this (°C) aren't worth recording.
const TEMP_STEP: f32 = 1.0;

impl Default for Timeline {
    fn default() -> Self {
        Timeline { moments: Vec::new(), last: Vec::new(), every: 6, counter: 0, bytes: 0, mark: 0, key_mark: 0 }
    }
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.moments.len()
    }

    pub fn is_empty(&self) -> bool {
        self.moments.is_empty()
    }

    /// The simulation frame number of a recorded moment.
    pub fn frame(&self, i: usize) -> Option<u32> {
        self.moments.get(i).map(|m| m.frame)
    }

    /// The newest moment's frame number.
    pub fn last_frame(&self) -> Option<u32> {
        self.moments.last().map(|m| m.frame)
    }

    pub fn clear(&mut self) {
        *self = Timeline { every: self.every, ..Timeline::default() };
    }

    /// Forget everything after moment `i` (you went back and carried on).
    pub fn truncate_after(&mut self, i: usize, sim: &mut Sim) {
        if i + 1 >= self.moments.len() {
            return;
        }
        for m in self.moments.split_off(i + 1) {
            self.forget(m);
        }
        (self.mark, self.key_mark) = (0, 0);
        // Rebuild `last` to match the moment we're continuing from.
        if let Some(cells) = self.cells_at(i) {
            self.last = cells;
        } else {
            self.last = (0..sim.world.mat.len()).map(|c| state_lifted(&sim.world, c)).collect();
        }
        self.counter = 0;
    }

    /// Record an inventory transaction even while the world clock is paused.
    pub fn record_now(&mut self, sim:&mut Sim) {self.counter=self.every;self.record(sim);}

    /// Call after every simulation step: stores a moment every `every` frames.
    pub fn record(&mut self, sim: &mut Sim) {
        self.record_at_interval(sim, self.every);
    }

    pub fn record_at_interval(&mut self, sim: &mut Sim, interval: u32) {
        let force = self.moments.is_empty();
        self.counter += 1;
        if !force && self.counter < interval {
            return;
        }
        self.counter = 0;
        let snap = sim.snapshot_without_cells();
        let w = &sim.world;
        let n = w.mat.len();
        let size = (w.w, w.h);
        let fresh = force || self.moments.last().is_some_and(|m| m.size != size) || self.last.len() != n;
        let mut cells = Vec::new();
        let mut keyframe = None;
        if fresh {
            self.last = (0..n).map(|i| state_lifted(w, i)).collect();
            keyframe = Some((0..w.blocks()).map(|b| cut_block(&self.last, w, b)).collect::<Vec<Block>>());
        } else {
            let before = self.moments.iter().rev().find_map(|m| m.keyframe.as_ref());
            if let Some(before) = before.filter(|_| self.moments.len().is_multiple_of(KEYFRAME_EVERY)) {
                // A whole copy, exact to the degree: fresh blocks where
                // anything may have changed since the last one, the rest shared.
                let mut blocks = before.clone();
                for b in w.blocks_changed_since(self.key_mark) {
                    let (x0, x1, y0, y1) = w.block_cells(b);
                    for y in y0..y1 {
                        for i in y * w.w + x0..y * w.w + x1 {
                            self.last[i] = state_lifted(w, i);
                        }
                    }
                    blocks[b] = cut_block(&self.last, w, b);
                }
                keyframe = Some(blocks);
            } else {
                for b in w.blocks_changed_since(self.mark) {
                    let (x0, x1, y0, y1) = w.block_cells(b);
                    for y in y0..y1 {
                        for i in y * w.w + x0..y * w.w + x1 {
                            let now = state_lifted(w, i);
                            let was = self.last[i];
                            let same = CellState { temp: was.temp, ..now } == was
                                && (now.temp - was.temp).abs() < TEMP_STEP;
                            if !same {
                                cells.push((i as u32, now));
                                self.last[i] = now;
                            }
                        }
                    }
                }
            }
        }
        self.mark = World::change_mark();
        if keyframe.is_some() {
            self.key_mark = self.mark;
        }
        let moment = Moment {
            size, keyframe, cells, frame: w.frame, ambient: w.ambient, wind: w.wind,
            turbulence: w.turbulence, flying: w.flying.clone(), triggers: snap.triggers, rules: snap.rules,
            checkpoint: snap.checkpoint, lighting: snap.lighting, weather: snap.weather,
            backdrop: snap.backdrop, pumps: snap.pumps, upright: snap.upright,
            supplies: snap.supplies, mining: snap.mining, mission: snap.mission,
            layers: snap.layers, layer_names: snap.layer_names, actors: snap.actors,
            bodies: snap.bodies, links: snap.instances, joints: snap.joints, follow: snap.follow,
        };
        self.bytes += moment_bytes(&moment) + own_blocks(&moment);
        self.moments.push(moment);
        self.trim_to_bytes(TIMELINE_BYTES);
    }
    /// Evict a moment at a time, promoting the next one to a keyframe. Releasing
    /// forty layered snapshots together used to cause visible periodic stalls.
    fn trim_to_bytes(&mut self,limit:usize) {
        while self.bytes>limit && self.moments.len()>2 {
            if self.moments[1].keyframe.is_none() {
                let changed = std::mem::take(&mut self.moments[1].cells);
                let Some(mut blocks) = self.moments[0].keyframe.clone() else { break };
                self.bytes -= changed.len() * CHANGED_CELL;
                let (w, _) = self.moments[1].size;
                for (c, s) in changed {
                    let (x, y) = (c as usize % w, c as usize / w);
                    let (b, at) = block_at(w, x, y);
                    if std::sync::Arc::get_mut(&mut blocks[b]).is_none() {
                        blocks[b] = blocks[b].iter().copied().collect();
                        self.bytes += std::mem::size_of_val(&*blocks[b]);
                    }
                    std::sync::Arc::get_mut(&mut blocks[b]).unwrap()[at] = s;
                }
                self.moments[1].keyframe = Some(blocks);
            }
            let old = self.moments.remove(0);
            self.forget(old);
        }
    }

    /// Drop a moment, and count the memory that really frees (blocks other
    /// moments still share stay).
    fn forget(&mut self, m: Moment) {
        self.bytes = self.bytes.saturating_sub(moment_bytes(&m) + own_blocks(&m));
    }

    /// The whole grid at moment `i`.
    fn cells_at(&self, i: usize) -> Option<Vec<CellState>> {
        let key = (0..=i).rev().find(|&k| self.moments[k].keyframe.is_some())?;
        let blocks = self.moments[key].keyframe.as_ref()?;
        let (w, h) = self.moments[key].size;
        let mut cells = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in (0..w).step_by(BLOCK) {
                let (b, at) = block_at(w, x, y);
                cells.extend_from_slice(&blocks[b][at..at + BLOCK.min(w - x)]);
            }
        }
        for m in &self.moments[key + 1..=i] {
            for &(c, s) in &m.cells {
                cells[c as usize] = s;
            }
        }
        Some(cells)
    }

    /// Put the simulation back to moment `i`.
    pub fn restore(&self, i: usize, sim: &mut Sim, mats: &Materials) -> bool {
        let Some(m) = self.moments.get(i) else { return false };
        if m.size != (sim.world.w, sim.world.h) { return false; }
        let Some(cells) = self.cells_at(i) else {
            return false;
        };
        let mut snap = sim.snapshot();
        if cells.len() != snap.world.mat.len() {
            return false;
        }
        for (c, s) in cells.into_iter().enumerate() {
            restore_state(&mut snap.world, c, s);
        }
        snap.world.frame = m.frame;
        snap.world.flying = m.flying.clone();
        snap.actors = m.actors.clone();
        snap.bodies = m.bodies.clone();
        snap.instances = m.links.clone();
        snap.joints = m.joints.clone();
        snap.follow = m.follow;
        snap.supplies = m.supplies.clone();
        snap.mining = m.mining.clone();
        snap.mission = m.mission.clone();
        snap.triggers = m.triggers.clone();
        snap.rules = m.rules.clone();
        snap.checkpoint = m.checkpoint;
        snap.lighting = m.lighting.clone();
        snap.weather = m.weather.clone();
        snap.backdrop = m.backdrop.clone();
        snap.pumps = m.pumps.clone();
        snap.upright = m.upright.clone();
        snap.world.wind = m.wind;
        snap.world.turbulence = m.turbulence;
        snap.world.ambient = m.ambient;
        snap.layers = m.layers.clone();
        snap.layer_names = m.layer_names.clone();
        *sim = Sim::restore(&snap, mats);
        true
    }
}

/// Block size, the same as the world's sleeping areas.
const BLOCK: usize = 32;
/// Bytes one changed cell takes.
const CHANGED_CELL: usize = std::mem::size_of::<(u32, CellState)>();

/// Which block cell (x, y) is in, and where in that block.
fn block_at(w: usize, x: usize, y: usize) -> (usize, usize) {
    let (bx, by) = (x / BLOCK, y / BLOCK);
    let across = BLOCK.min(w - bx * BLOCK);
    (by * w.div_ceil(BLOCK) + bx, (y % BLOCK) * across + x % BLOCK)
}

/// A copy of block `b` from a whole grid.
fn cut_block(cells: &[CellState], w: &World, b: usize) -> Block {
    let (x0, x1, y0, y1) = w.block_cells(b);
    let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0));
    for y in y0..y1 {
        out.extend_from_slice(&cells[y * w.w + x0..y * w.w + x1]);
    }
    out.into()
}

/// Bytes of whole-copy blocks only this moment has.
fn own_blocks(m: &Moment) -> usize {
    m.keyframe.iter().flatten().filter(|b| std::sync::Arc::strong_count(b) == 1).map(|b| std::mem::size_of_val(&**b)).sum()
}

fn moment_bytes(m: &Moment) -> usize {
    m.layers.iter().map(crate::layers::snapshot_bytes).sum::<usize>()
        + std::mem::size_of_val(m.triggers.as_slice())
        + m.triggers.iter().map(|t| std::mem::size_of_val(t.actions.as_slice())).sum::<usize>()
        + std::mem::size_of_val(m.lighting.lights.as_slice())
        + std::mem::size_of_val(m.backdrop.layers.as_slice())
        + std::mem::size_of_val(m.pumps.as_slice())
        + std::mem::size_of_val(m.upright.as_slice())
        + m.cells.len() * CHANGED_CELL
        + (m.supplies.stock.len()+m.supplies.gas.len())*48 + m.supplies.tools.len()*64 + m.supplies.stations.len()*80
        + m.actors.len() * (std::mem::size_of::<crate::physics::ActorSpec>()+128) + m.actors.iter().filter_map(|a|a.rope.as_ref()).map(|r|r.pins.len()*8).sum::<usize>()
        + m.mining.fractures.len() * 48
        + m.flying.len() * std::mem::size_of::<crate::world::Flyer>()
        + m.bodies.iter().map(|b| b.cells.len() * std::mem::size_of::<Option<BodyCell>>() + 64).sum::<usize>()
}

#[cfg(test)]
mod budget_tests {
    use super::*;
    #[test]
    fn rewind_restores_event_and_terrain_state_in_both_directions() {
        let mats = Materials::load_dir("materials");
        let (mut sim, issues) = crate::scene::load(
            "size 24 24\ntrigger 4 4 4 4 by player : checkpoint 4 4\n", &mats, None
        ).into_sim(&mats);
        assert!(issues.is_empty(), "{issues:?}");
        let oil = mats.id("oil").unwrap();
        let i = sim.world.idx(6, 7);
        let mut timeline = Timeline::new();
        assert!(!timeline.restore(0, &mut sim, &mats));
        timeline.record_now(&mut sim);
        sim.world.coat[i] = oil;
        sim.world.coat_until[i] = 500;
        sim.world.back[i] = mats.id("rock").unwrap();
        sim.world.tex[i] = 321;
        sim.world.depth_air[i] = true;
        sim.triggers[0].fired = true;
        sim.checkpoint = Some((4., 4.));
        timeline.record_now(&mut sim);
        assert!(timeline.restore(0, &mut sim, &mats));
        assert_eq!(sim.checkpoint, None);
        assert!(!sim.triggers[0].fired);
        assert_eq!(sim.world.coat[i], AIR);
        assert_eq!(sim.world.back[i], AIR);
        assert!(!sim.world.depth_air[i]);
        assert!(timeline.restore(1, &mut sim, &mats));
        assert_eq!(sim.checkpoint, Some((4., 4.)));
        assert!(sim.triggers[0].fired);
        assert_eq!(sim.world.coat[i], oil);
        assert_eq!(sim.world.coat_until[i], 500);
        assert_eq!(sim.world.back[i], mats.id("rock").unwrap());
        assert_eq!(sim.world.tex[i], 321);
        assert!(sim.world.depth_air[i]);
    }

    #[test]
    fn evicting_layered_history_preserves_each_retained_moment() {
        let mats=Materials::load_dir("materials");let mut sim=Sim::empty(24,16,&mats);sim.ensure_layer(1,"inside",&mats);
        let mut timeline=Timeline::new();timeline.every=1;
        for frame in 1..=12 {sim.world.frame=frame;sim.world.temp[3]=frame as f32*100.;sim.layers[0].world.temp[9]=frame as f32*90.;timeline.record(&mut sim);timeline.trim_to_bytes(1);}
        assert_eq!(timeline.len(),2);assert!(timeline.moments[0].keyframe.is_some());
        for (i,frame) in [(0,11),(1,12)] {assert!(timeline.restore(i,&mut sim,&mats));assert_eq!(sim.world.frame,frame);assert_eq!(sim.world.temp[3],frame as f32*100.);assert_eq!(sim.layers[0].world.temp[9],frame as f32*90.);}
    }

    /// Rewind only looks at awake blocks: every moment must still be the
    /// same as a full copy of the world taken at that time.
    #[test]
    fn every_moment_matches_a_full_copy_taken_then() {
        let mats = Materials::load_dir("materials");
        let mut calm = 0;
        for name in ["woodfire", "elemental-creatures", "millbrook-waterwheel", "cave-kit-trial"] {
            let text = std::fs::read_to_string(format!("scenes/{name}.txt")).unwrap();
            let (mut sim, _) = crate::scene::load(&text, &mats, Some(std::path::Path::new("scenes"))).into_sim(&mats);
            let mut timeline = Timeline::new();
            let mut copies = Vec::new();
            for f in 0..600 {
                if f == 300 {
                    let (x, y) = (sim.world.w as i32 / 2, sim.world.h as i32 / 2);
                    sim.world.heat_circle(x, y, 12, 900.0);
                }
                sim.step(&mats);
                let had = timeline.last_frame();
                timeline.record(&mut sim);
                if timeline.last_frame() != had {
                    let snap = sim.snapshot();
                    copies.push((0..snap.world.mat.len()).map(|i| state(&snap.world, i)).collect::<Vec<_>>());
                    calm += usize::from(sim.world.awake_fraction() < 0.9);
                }
            }
            // (Scenes with depth layers fill the memory limit: the oldest are gone.)
            assert_eq!(copies.len(), 100);
            copies.drain(..copies.len() - timeline.len());
            for (i, copy) in copies.iter().enumerate() {
                let got = timeline.cells_at(i).unwrap();
                for (c, (g, want)) in got.iter().zip(copy).enumerate() {
                    assert!(CellState { temp: want.temp, ..*g } == *want && (g.temp - want.temp).abs() < TEMP_STEP, "{name} moment {i} cell {c}: {} {} not {} {}", g.mat, g.temp, want.mat, want.temp);
                }
            }
            // The running memory count is right after dropping old moments too.
            let limit = timeline.bytes / 3;
            timeline.trim_to_bytes(limit);
            let left = timeline.len();
            for i in [0, left / 2, left - 1] {
                let want = &copies[copies.len() - left + i];
                assert!(timeline.cells_at(i).unwrap().iter().zip(want).all(|(g, w)| g.mat == w.mat && (g.temp - w.temp).abs() < TEMP_STEP));
            }
            let mut seen = std::collections::HashSet::new();
            let real: usize = timeline.moments.iter().map(|m| moment_bytes(m) + m.keyframe.iter().flatten().filter(|b| seen.insert(b.as_ptr())).map(|b| std::mem::size_of_val(&**b)).sum::<usize>()).sum();
            assert_eq!(timeline.bytes, real, "{name}: memory count");
        }
        assert!(calm > 50, "some of it was asleep ({calm})");
    }
}
