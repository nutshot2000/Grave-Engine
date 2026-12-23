//! A whole running simulation: the cell grid plus the rigid objects in it.

use crate::material::Materials;
use crate::physics::{BodySpec, GROUND, JointSpec, Physics};
use crate::template::Instance;
use crate::world::World;
use std::collections::HashMap;

pub struct Sim {
    pub mission: Option<crate::mission::Mission>,
    pub mining: crate::mining::Mining,
    pub supplies: crate::supplies::Supplies,
    pub pumps: Vec<crate::pump::Pump>,
    pub world: World,
    /// Independent aligned depth planes, nearest first. Plane zero is this world.
    pub layers: Vec<Sim>,
    pub layer_names: Vec<String>,
    pub physics: Physics,
    /// Objects that are copies of a template, by object id.
    pub instances: HashMap<u64, Instance>,
    /// The object the camera follows, if any.
    pub follow: Option<u64>,
    /// The camera follows the fire instead (`follow fire` in a scene): it
    /// looks at `fire_at`, the middle of whatever is burning right now.
    pub follow_fire: bool,
    /// Where the fire is (cells), worked out every few frames while
    /// `follow_fire` is on; None when nothing burns.
    pub fire_at: Option<(f32, f32)>,
    /// How close the following camera is (times closer than showing the
    /// whole world). 0 = the editor decides.
    pub zoom: f32,
    /// Level triggers (see trigger.rs), what they did since the game last
    /// looked (`events`, drain them), and the last checkpoint reached.
    pub triggers: Vec<crate::trigger::Trigger>,
    /// Counts, pickups, timers, winning and losing (see rules.rs).
    pub rules: crate::rules::Rules,
    pub events: Vec<crate::trigger::Event>,
    pub checkpoint: Option<(f32, f32)>,
    /// Camera effects asked for by triggers or the game: slow motion, zoom,
    /// focus, shake (see camera.rs). Not saved: Reset and rewind clear them.
    pub camera: crate::camera::Effects,
    /// The scene's lighting: overall light, sun, lamps (see light.rs). Lamps
    /// `on` an object hold its id.
    pub lighting: crate::light::Lighting,
    /// Sky and scenery layers behind the world (see backdrop.rs).
    pub backdrop: crate::backdrop::Backdrop,
    /// Weather: snow, rain, hail, dust, fog, gusts, lightning (see weather.rs).
    pub weather: crate::weather::Weather,
    /// What the weather is doing right now (flash, bolt, strike timer).
    pub weather_run: crate::weather::WeatherRun,
    /// Where weather falls: the part of the world on screen (x0, y0, x1, y1),
    /// set each frame by the editor or game. None = around the followed
    /// object, or everywhere.
    pub weather_view: Option<(f32, f32, f32, f32)>,
    /// Where things were last frame (for triggers to see fast things cross them).
    seen: Seen,
}

#[derive(Default)]
struct Seen {
    bodies: HashMap<u64, (f32, f32)>,
    actors: Vec<(f32, f32)>,
}

/// A frozen copy of a simulation, for Reset, undo, rewind and saving.
#[derive(Clone)]
pub struct Snapshot {
    pub mission: Option<crate::mission::Mission>,
    pub mining: crate::mining::Mining,
    pub supplies: crate::supplies::Supplies,
    pub pumps: Vec<crate::pump::Pump>,
    pub world: World,
    pub layers: Vec<Snapshot>,
    pub layer_names: Vec<String>,
    pub bodies: Vec<BodySpec>,
    /// For each object in `bodies`: which template it's a copy of, if any.
    pub instances: Vec<Option<Instance>>,
    /// Joints, with `a` and `b` meaning "object number N+1 in `bodies`"
    /// (0 = the ground).
    pub joints: Vec<JointSpec>,
    /// The object the camera follows (number N+1 in `bodies`), and how close.
    pub follow: Option<u64>,
    /// The camera follows the fire (see `Sim::follow_fire`).
    pub follow_fire: bool,
    pub zoom: f32,
    /// Objects with a balance assist: (number N+1 in `bodies`, strength).
    pub upright: Vec<(u64, crate::physics::Balance)>,
    /// Triggers (`by` an object = number N+1) and the last checkpoint.
    pub triggers: Vec<crate::trigger::Trigger>,
    pub rules: crate::rules::Rules,
    pub checkpoint: Option<(f32, f32)>,
    /// Lighting (lamps `on` an object = its number N+1).
    pub lighting: crate::light::Lighting,
    pub backdrop: crate::backdrop::Backdrop,
    pub weather: crate::weather::Weather,
    /// Characters (the player).
    pub actors: Vec<crate::physics::ActorSpec>,
}

impl Snapshot {
    /// A snapshot of just a world, with no objects.
    pub fn of_world(world: World) -> Self {
        Snapshot { supplies: Default::default(), mining: Default::default(), mission: None, pumps: Vec::new(), world, layers: Vec::new(), layer_names: Vec::new(), bodies: Vec::new(), instances: Vec::new(), joints: Vec::new(), follow: None, follow_fire: false, zoom: 0.0, upright: Vec::new(), triggers: Vec::new(), rules: Default::default(), checkpoint: None, lighting: Default::default(), backdrop: Default::default(), weather: Default::default(), actors: Vec::new() }
    }
}

impl Sim {
    /// Build from a world (without objects) and a list of objects to add.
    pub fn new(world: World, bodies: Vec<BodySpec>, mats: &Materials) -> Self {
        let n = bodies.len();
        Sim::new_with(world, bodies, vec![None; n], mats)
    }

    /// Like `new`, with template links for the objects (same order).
    pub fn new_with(world: World, bodies: Vec<BodySpec>, instances: Vec<Option<Instance>>, mats: &Materials) -> Self {
        let mut sim = Sim { supplies: Default::default(), mining: Default::default(), mission: None, pumps: Vec::new(), physics: Physics::new(world.w, world.h), world, layers: Vec::new(), layer_names: Vec::new(), instances: HashMap::new(), follow: None, follow_fire: false, fire_at: None, zoom: 0.0, triggers: Vec::new(), rules: Default::default(), events: Vec::new(), checkpoint: None, camera: Default::default(), lighting: Default::default(), backdrop: Default::default(), weather: Default::default(), weather_run: Default::default(), weather_view: None, seen: Default::default() };
        for (b, inst) in bodies.into_iter().zip(instances.into_iter().chain(std::iter::repeat(None))) {
            if let (Some(id), Some(inst)) = (sim.physics.add(&mut sim.world, mats, b), inst) {
                sim.instances.insert(id, inst);
            }
        }
        sim
    }

    /// Add an aligned plane, inheriting fixed terrain but never front objects.
    pub fn ensure_layer(&mut self, index: usize, name: &str, mats: &Materials) -> &mut Sim {
        assert!((1..=3).contains(&index), "depth plane must be 1..=3");
        while self.layers.len() < index {
            let mut world=self.world.clone();
            for i in 0..world.mat.len() { if world.is_owned(i) {world.make_air(i);} }
            world.flying.clear(); world.blasts.clear();
            self.layers.push(Sim::new(world,Vec::new(),mats));
            self.layer_names.push(format!("interior_{}",self.layers.len()));
        }
        self.layer_names[index-1]=name.to_string();
        &mut self.layers[index-1]
    }
    fn prepare_layers(&mut self, mats: &Materials) {
        if !self.layers.is_empty() {
            if self.world.depth_air.iter().any(|v|!*v) {self.world.depth_air.fill(true);self.world.wake_all();}
            let feeding: Vec<Vec<bool>>=std::iter::once(&self.world).chain(self.layers.iter().map(|l|&l.world)).map(|w|w.mat.iter().map(|id|mats.get(*id).feeds_fire).collect()).collect();
            let total=self.layers.len();
            for (z,layer) in self.layers.iter_mut().enumerate() {
                for i in 0..layer.world.mat.len() {
                    let exposed=feeding[z].get(i).copied().unwrap_or(false) || if z+1==total {true} else {feeding[z+2].get(i).copied().unwrap_or(false)};
                    if layer.world.depth_air[i]!=exposed {layer.world.depth_air[i]=exposed;layer.world.wake_at(i);}
                }
            }
        }
        let mut previous=&mut self.world;
        for layer in &mut self.layers {
            crate::layers::exchange_heat(previous,&mut layer.world,mats);
            previous=&mut layer.world;
        }
        self.echo_blasts();
    }
    /// An explosion is a pressure wave: a blast in one depth plane also
    /// shoves (and cracks) the planes in front of and behind it, weaker the
    /// further away they are. Its fire reaches only the next plane. Without
    /// this a powder core could go off while the painted front stayed intact.
    fn echo_blasts(&mut self) {
        if self.layers.is_empty() {
            return;
        }
        let outgoing: Vec<Vec<crate::world::Blast>> = std::iter::once(&mut self.world)
            .chain(self.layers.iter_mut().map(|l| &mut l.world))
            .map(|w| std::mem::take(&mut w.blast_echo_out))
            .collect();
        if outgoing.iter().all(|b| b.is_empty()) {
            return;
        }
        let planes = std::iter::once(&mut self.world).chain(self.layers.iter_mut().map(|l| &mut l.world));
        for (z, w) in planes.enumerate() {
            for (from, blasts) in outgoing.iter().enumerate() {
                let d = z.abs_diff(from) as i32;
                if d == 0 {
                    continue;
                }
                for b in blasts {
                    w.blast_echo_in.push(crate::world::Blast {
                        power: b.power * 0.6f32.powi(d),
                        size: b.size * 0.85f32.powi(d),
                        fire: if d == 1 { b.fire } else { None },
                        ..*b
                    });
                }
            }
        }
    }
    fn step_layers(&mut self,mats:&Materials) {
        self.prepare_layers(mats);
        for layer in &mut self.layers {layer.step_depth(mats,true);}
    }
    /// Set the outdoor thermal baseline on every depth plane. A cold start
    /// equilibrates ordinary scene material but preserves fires, heaters,
    /// actors and materials with deliberately hot/cold initial temperatures.
    pub fn set_outside_temperature(&mut self, degrees: f32, mats: &Materials, cold_start: bool) -> Result<(),String> {
        if !degrees.is_finite() || !(-100.0..=100.0).contains(&degrees) {return Err("Outside temperature must be between -100 and 100 degrees C".into());}
        let previous=self.world.ambient;
        self.world.ambient=degrees;
        if cold_start {
            for i in 0..self.world.mat.len() {
                let m=mats.get(self.world.mat[i]);
                if m.stays_at.is_none() && (m.temperature-crate::world::ROOM_TEMP).abs()<0.01 && self.world.flags[i]&crate::world::BURNING==0 && (self.world.temp[i]-previous).abs()<100. {
                    self.world.temp[i]=degrees;
                }
            }
            for f in &mut self.world.flying {
                let m=mats.get(f.mat);
                if m.stays_at.is_none() && (m.temperature-crate::world::ROOM_TEMP).abs()<0.01 && f.flags&crate::world::BURNING==0 && (f.temp-previous).abs()<100. {f.temp=degrees;}
            }
        }
        self.world.wake_all();
        for layer in &mut self.layers {layer.set_outside_temperature(degrees,mats,cold_start)?;}
        Ok(())
    }
    /// Reconnect joints numbered by position (1 = first object, 0 = ground).
    pub fn add_joints(&mut self, joints: &[JointSpec], ids: &[Option<u64>], mats: &Materials) {
        let id_of = |n: u64| -> Option<u64> {
            if n == GROUND {
                return Some(GROUND);
            }
            ids.get(n as usize - 1).copied().flatten()
        };
        for j in joints {
            if let (Some(a), Some(b)) = (id_of(j.a), id_of(j.b)) {
                self.physics.add_joint(mats, JointSpec { a, b, ..j.clone() });
            }
        }
    }

    pub fn empty(w: usize, h: usize, mats: &Materials) -> Self {
        let mut world = World::new(w, h);
        world.fill(mats, crate::material::AIR);
        Sim::new(world, Vec::new(), mats)
    }

    /// Slide everything (dx, dy) cells, in place, keeping it all running:
    /// cells, objects, characters, joints to the ground, triggers, lamps,
    /// pumps, the checkpoint and camera focus. What slides off the edge is
    /// gone (endless.rs saves it first). Used by endless maps to scroll.
    pub fn shift(&mut self, dx: i32, dy: i32) {
        let (fx, fy) = (dx as f32, dy as f32);
        self.supplies.shift(dx,dy);
        self.mining.shift(dx,dy,self.world.w,self.world.h);
        self.world.shift(dx, dy);
        self.physics.shift(dx, dy);
        if let Some(m)=self.mission.as_mut(){m.home.0+=dx as f32;m.home.1+=dy as f32;}
        for t in self.triggers.iter_mut() {
            t.shift(dx, dy);
        }
        if let Some(c) = self.checkpoint.as_mut() {
            c.0 += fx;
            c.1 += fy;
        }
        for l in self.lighting.lights.iter_mut().filter(|l| l.on.is_none()) {
            l.x += fx;
            l.y += fy;
        }
        let move_box = |b: &mut (usize, usize, usize, usize)| {
            b.0 = (b.0 as i64 + dx as i64).max(0) as usize;
            b.1 = (b.1 as i64 + dy as i64).max(0) as usize;
        };
        for p in self.pumps.iter_mut() {
            move_box(&mut p.intake);
            move_box(&mut p.outlet);
        }
        if let Some(f) = self.camera.focus.as_mut()
            && let crate::camera::Focus::Point(x, y) = &mut f.value
        {
            *x += fx;
            *y += fy;
        }
        self.weather_view = self.weather_view.map(|(x0, y0, x1, y1)| (x0 + fx, y0 + fy, x1 + fx, y1 + fy));
        self.rules.shift(dx, dy);
        self.seen = Seen::default();
        for layer in self.layers.iter_mut() {
            layer.shift(dx, dy);
        }
    }

    /// One frame: cells first (heat, fire, flowing), then objects.
    pub fn step(&mut self, mats: &Materials) {
        if self.layers.is_empty() || !crate::layers::parallel_planes() {self.step_depth(mats,false);return;}
        // All cross-plane reads/writes finish before any independent plane runs.
        self.prepare_layers(mats);
        let mut layers=std::mem::take(&mut self.layers);
        std::thread::scope(|scope| {
            for layer in &mut layers {scope.spawn(move||layer.step_depth(mats,true));}
            self.step_depth(mats,true);
        });
        self.layers=layers;
    }
    fn step_depth(&mut self, mats: &Materials, inherited_air: bool) {
        if !inherited_air && self.layers.is_empty() {self.world.depth_air.fill(false);}
        {let _p=crate::profile::scope("sim.depth_planes"); self.step_layers(mats);}
        {let _p=crate::profile::scope("sim.cells"); self.world.step(mats);}
        // Sound: this frame's explosions (before other planes' echoes join in).
        for n in 0..self.world.blasts.len() {
            let b = self.world.blasts[n];
            let loud = (0.45 + b.size / 40.0 + (b.power / 20000.0).min(0.3)).min(1.0);
            self.world.sound(crate::sound::Sound { kind: crate::sound::Kind::Blast, x: b.x, y: b.y, mat: crate::material::AIR, other: crate::material::AIR, loud, size: b.size });
        }
        if inherited_air || !self.layers.is_empty() {
            // Depth planes: share this plane's blasts, feel the others' (see echo_blasts).
            self.world.blast_echo_out = self.world.blasts.clone();
            let echoes = std::mem::take(&mut self.world.blast_echo_in);
            for b in &echoes {
                let r = (b.size * 2.0) as i32 + 2;
                self.world.wake_box(b.x as i32 - r, b.y as i32 - r, b.x as i32 + r, b.y as i32 + r);
            }
            self.world.blasts.extend(echoes);
        }
        // Weather falls (and lightning strikes, adding blasts) before the
        // objects feel this frame's physics.
        if self.follow_fire && self.world.frame % 10 == 0 {
            self.fire_at = fire_centre(&self.world);
        }
        let follow = self.follow.and_then(|id| self.physics.centre(id));
        crate::weather::step(&mut self.world, mats, &mut self.weather, &mut self.weather_run, self.weather_view, follow, &mut self.camera);
        {let _p=crate::profile::scope("sim.creatures"); crate::creatures::think(&mut self.physics,&mut self.world,mats);}
        self.physics.update(&mut self.world, mats);
        crate::creatures::death_bursts(&mut self.physics,&mut self.world,mats);
        self.mining.prune(&self.world);
        self.sync_carried_samples();
        if let Some(m)=self.mission.as_mut(){if let Some(p)=self.physics.player_status(){m.update((p.x,p.y),!p.dead);}}
        for p in &mut self.pumps { p.step(&mut self.world,mats,&self.physics); }
        if !self.triggers.is_empty() {
            self.run_triggers(mats);
        }
        self.run_rules(mats);
        self.camera.step();
        self.lighting.step();
        self.backdrop.step();
        if !self.instances.is_empty() {
            // A damaged copy has gone its own way: it's no longer linked to
            // its template (editing the template mustn't heal it).
            for id in self.physics.damaged() {
                self.instances.remove(id);
            }
            // Copies that broke apart are just debris now.
            let alive: std::collections::HashSet<u64> = self.physics.ids().into_iter().collect();
            self.instances.retain(|id, _| alive.contains(id));
        }
        // The followed object is gone (broke apart, burned up): stop following.
        if let Some(id) = self.follow
            && self.physics.spec_of(&self.world, id).is_none() {
                self.follow = None;
            }
    }

    /// Material settings changed: objects get new shapes and weights, and
    /// the whole world wakes up so sleeping areas follow the new settings
    /// (a lower melting point, a solid made into powder...).
    pub fn materials_changed(&mut self, mats: &Materials) {
        for layer in &mut self.layers { layer.materials_changed(mats); }
        self.physics.materials_changed(mats);
        self.world.wake_all();
    }

    /// Where the lamps are right now (lamps on objects move with them).
    pub fn lamps(&self) -> Vec<crate::light::Placed> {
        let mut lamps = self.lighting.place(self.world.frame, |id| self.physics.pose_of(id));
        for (index,a) in self.physics.actor_status().into_iter().enumerate() {
            if a.headlamp > 0.0 && !a.dead {
                lamps.push(crate::light::Placed { shadows: true, x: a.x + a.facing * 4.0, y: a.y - 4.0, radius: a.headlamp, strength: 1.25, color: [215, 236, 247], cone: Some((self.physics.actor_animation_parameter(index,"aim_y").unwrap_or(0.).atan2(self.physics.actor_animation_parameter(index,"aim_x").unwrap_or(a.facing)), 0.9)) });
                lamps.push(crate::light::Placed { shadows: true, x: a.x, y: a.y - 3.0, radius: 46.0, strength: 0.68, color: [220, 230, 240], cone: None });
            }
        }
        if let Some(hit)=self.mining.impact.as_ref().filter(|h|self.world.frame.saturating_sub(h.frame)<7){lamps.push(crate::light::Placed{shadows:true,x:hit.x-hit.aim.0*2.,y:hit.y-hit.aim.1*2.,radius:24.,strength:0.6,color:[110,224,235],cone:None});}
        lamps
    }

    /// Excavate solid terrain with a tool; owned cells, liquids and material
    /// stronger than the tool remain. Returns actual removed cells by material
    /// so games can award mining samples without inventing resources.
    pub fn dig_circle(&mut self, mats: &Materials, x: f32, y: f32, radius: f32, toughness: f32) -> std::collections::BTreeMap<crate::material::MatId, usize> {
        let mut removed = std::collections::BTreeMap::new();
        let radius = radius.clamp(0.0, 12.0);
        for cy in (y - radius).floor().max(1.0) as usize..=((y + radius).ceil() as usize).min(self.world.h.saturating_sub(2)) {
            for cx in (x - radius).floor().max(1.0) as usize..=((x + radius).ceil() as usize).min(self.world.w.saturating_sub(2)) {
                if (cx as f32 - x).powi(2) + (cy as f32 - y).powi(2) > radius * radius { continue; }
                let i = self.world.idx(cx, cy);
                let id = self.world.mat[i];
                let m = mats.get(id);
                if self.world.is_owned(i) || !matches!(m.state, crate::material::State::Solid | crate::material::State::Powder) || m.toughness.is_some_and(|v| v > toughness) { continue; }
                *removed.entry(id).or_default() += 1;
                self.world.make_air(i);
            }
        }
        removed
    }

    /// Set off triggers that something has entered.
    fn run_triggers(&mut self, mats: &Materials) {
        use crate::trigger::By;
        let bodies: Vec<(u64, (f32, f32))> = self.physics.ids().into_iter().filter_map(|id| Some((id, self.physics.centre(id)?))).collect();
        let actors: Vec<(f32, f32)> = self.physics.actor_status().iter().filter(|a|a.creature.is_none()).map(|a| (a.x, a.y)).collect();
        // A trigger is set off by being inside it now, or by having crossed it
        // since last frame (a fast thing can leap right over a thin box).
        let seen = std::mem::take(&mut self.seen);
        for n in 0..self.triggers.len() {
            let t = &self.triggers[n];
            if t.fired && !t.repeat {
                continue;
            }
            use crate::camera::Focus;
            let body_in = |only: Option<u64>| {
                bodies
                    .iter()
                    .find(|(b, p)| only.is_none_or(|o| o == *b) && (t.contains(p.0, p.1) || seen.bodies.get(b).is_some_and(|&q| t.crossed(q, *p))))
                    .map(|(b, _)| Focus::Object(*b))
            };
            let actor_in = || actors.iter().enumerate().position(|(n, p)| t.contains(p.0, p.1) || seen.actors.get(n).is_some_and(|&q| t.crossed(q, *p))).map(Focus::Actor);
            // What set it off (for `focus it`).
            let who = match t.by {
                By::Object(id) => body_in(Some(id)),
                By::Player => actor_in(),
                By::Any => actor_in().or_else(|| body_in(None)),
            };
            let inside = who.is_some() && t.when.as_ref().is_none_or(|test| self.passes(test, mats));
            if inside && !t.occupied {
                let (actions, centre) = (t.actions.clone(), (t.x + t.w / 2.0, t.y + t.h / 2.0));
                self.act(mats, &actions, centre, who);
                self.triggers[n].fired = true;
            }
            self.triggers[n].occupied = inside;
        }
        self.seen = Seen { bodies: bodies.into_iter().collect(), actors };
    }

    /// Mark once-only triggers left of `x` as already done (coming back at
    /// a checkpoint further along: the fuses behind you stay lit... or not).
    pub fn skip_triggers_before(&mut self, x: f32) {
        for t in self.triggers.iter_mut() {
            if t.x + t.w <= x {
                t.fired = true;
            }
        }
    }

    pub fn snapshot(&mut self) -> Snapshot {
        let mut snap = self.snapshot_without_cells();
        snap.world = self.world.clone();
        for i in 0..snap.world.mat.len() {
            if snap.world.is_owned(i) {
                snap.world.make_air(i);
            }
        }
        snap
    }

    /// Everything but this plane's cells (`world` is left empty): rewind
    /// keeps those its own way, a few changed blocks at a time.
    pub(crate) fn snapshot_without_cells(&mut self) -> Snapshot {
        let bodies = self.physics.export(&mut self.world);
        let ids = self.physics.ids();
        let instances = ids.iter().map(|id| self.instances.get(id).cloned()).collect();
        let index = |id: u64| -> Option<u64> {
            if id == GROUND {
                return Some(GROUND);
            }
            ids.iter().position(|&i| i == id).map(|p| p as u64 + 1)
        };
        let joints = self
            .physics
            .joints()
            .into_iter()
            .filter_map(|mut j| {
                j.a = index(j.a)?;
                j.b = index(j.b)?;
                Some(j)
            })
            .collect();
        let follow = self.follow.and_then(index);
        let upright = self.physics.upright().into_iter().filter_map(|(id, s)| Some((index(id)?, s))).collect();
        let actors = self.physics.export_actors();
        let triggers = self
            .triggers
            .iter()
            .filter_map(|t| {
                let mut t = t.clone();
                if let crate::trigger::By::Object(id) = t.by {
                    t.by = crate::trigger::By::Object(index(id)?);
                }
                Some(t)
            })
            .collect();
        let mut lighting = self.lighting.clone();
        lighting.lights.retain_mut(|l| match l.on {
            Some(id) => index(id).map(|n| l.on = Some(n)).is_some(),
            None => true,
        });
        Snapshot { supplies: self.supplies.clone(), mining: self.mining.clone(), mission: self.mission.clone(), pumps: self.pumps.iter().filter_map(|p| { let mut p=p.clone(); p.drive=index(p.drive)?; Some(p) }).collect(), world: World::new(0, 0), layers: self.layers.iter_mut().map(|l| l.snapshot()).collect(), layer_names: self.layer_names.clone(), bodies, instances, joints, follow, follow_fire: self.follow_fire, zoom: self.zoom, upright, triggers, rules: self.rules.clone(), checkpoint: self.checkpoint, lighting, backdrop: self.backdrop.clone(), weather: self.weather.clone(), actors }
    }

    /// Put things back exactly as they were (objects aren't nudged out of
    /// the ground the way newly placed ones are).
    pub fn restore(snap: &Snapshot, mats: &Materials) -> Self {
        let mut world = snap.world.clone();
        world.wake_all(); // restored: look at everything again
        world.sounds.clear(); // (and nothing left to hear from before)
        let mut sim = Sim { supplies: snap.supplies.clone(), mining: snap.mining.clone(), mission: snap.mission.clone(), pumps: Vec::new(), physics: Physics::new(world.w, world.h), world, layers: Vec::new(), layer_names: Vec::new(), instances: HashMap::new(), follow: None, follow_fire: snap.follow_fire, fire_at: None, zoom: snap.zoom, triggers: Vec::new(), rules: snap.rules.clone(), events: Vec::new(), checkpoint: snap.checkpoint, camera: Default::default(), lighting: Default::default(), backdrop: snap.backdrop.clone(), weather: snap.weather.clone(), weather_run: Default::default(), weather_view: None, seen: Default::default() };
        sim.layers = snap.layers.iter().map(|s| Sim::restore(s,mats)).collect();
        sim.layer_names = snap.layer_names.clone();
        let links = snap.instances.iter().cloned().chain(std::iter::repeat(None));
        let mut new_ids = Vec::new();
        for (b, inst) in snap.bodies.iter().cloned().zip(links) {
            let id = sim.physics.add_exact(&mut sim.world, mats, b);
            if let (Some(id), Some(inst)) = (id, inst) {
                sim.instances.insert(id, inst);
            }
            new_ids.push(id);
        }
        sim.add_joints(&snap.joints, &new_ids, mats);
        sim.pumps=snap.pumps.iter().filter_map(|p| { let mut p=p.clone(); p.drive=new_ids.get(p.drive.checked_sub(1)? as usize).copied().flatten()?; Some(p) }).collect();
        for a in &snap.actors {
            sim.physics.add_actor(&mut sim.world, mats, a.clone());
        }
        sim.follow = snap.follow.filter(|&n| n > 0).and_then(|n| new_ids.get(n as usize - 1).copied().flatten());
        sim.lighting = snap.lighting.clone();
        sim.lighting.lights.retain_mut(|l| match l.on {
            Some(n) => match (n > 0).then(|| new_ids.get(n as usize - 1).copied().flatten()).flatten() {
                Some(id) => {
                    l.on = Some(id);
                    true
                }
                None => false,
            },
            None => true,
        });
        for t in &snap.triggers {
            let mut t = t.clone();
            if let crate::trigger::By::Object(n) = t.by {
                match (n > 0).then(|| new_ids.get(n as usize - 1).copied().flatten()).flatten() {
                    Some(id) => t.by = crate::trigger::By::Object(id),
                    None => continue,
                }
            }
            sim.triggers.push(t);
        }
        for &(n, bal) in &snap.upright {
            if let Some(id) = (n > 0).then(|| new_ids.get(n as usize - 1).copied().flatten()).flatten() {
                sim.physics.set_balance(id, bal);
            }
        }
        sim
    }
}

#[cfg(test)]
mod parallel_tests {
    use super::*;
    #[test]
    fn parallel_fire_planes_match_the_serial_simulation_exactly() {
        let mats=Materials::load_dir("materials");
        let text=std::fs::read_to_string("scenes/cinder-lane.txt").unwrap();
        let(mut serial,problems)=crate::scene::load(&text,&mats,Some(std::path::Path::new("scenes"))).into_sim(&mats);
        assert!(problems.is_empty());let mut parallel=Sim::restore(&serial.snapshot(),&mats);
        for frame in 0..240 {
            if frame<90&&frame%15==0 {serial.world.heat_circle(164,185,20,950.);parallel.world.heat_circle(164,185,20,950.);}
            serial.step_depth(&mats,false);parallel.step(&mats);
        }
        for z in 0..=serial.layers.len() {
            let(a,b)=(crate::assemblies::plane(&serial,z),crate::assemblies::plane(&parallel,z));
            assert_eq!(a.world.mat,b.world.mat,"plane {z}");assert_eq!(a.world.temp,b.world.temp);assert_eq!(a.world.flags,b.world.flags);assert_eq!(a.world.flying,b.world.flying);
            assert_eq!(a.physics.ids(),b.physics.ids());for id in a.physics.ids(){assert_eq!(a.physics.pose_of(id),b.physics.pose_of(id));}
        }
    }
}

/// The middle of everything burning in the world (cells), or None. Used by
/// the follow-the-fire camera: as one house burns out and the next catches,
/// the middle moves on with the fire.
pub fn fire_centre(world: &World) -> Option<(f32, f32)> {
    let (mut sx, mut sy, mut n) = (0.0f64, 0.0f64, 0u64);
    for i in 0..world.mat.len() {
        if world.is_burning(i) {
            sx += (i % world.w) as f64;
            sy += (i / world.w) as f64;
            n += 1;
        }
    }
    (n > 0).then(|| ((sx / n as f64) as f32, (sy / n as f64) as f32))
}
