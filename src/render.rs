//! Turns the world into pixels (RGBA, one pixel per cell). Runs on the CPU so
//! the same picture comes out in the window and in headless screenshots.

use crate::material::{Materials, State};
use crate::world::World;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct View {
    /// Show temperature instead of normal colours.
    pub heat: bool,
}

/// Reusable buffers for drawing.
#[derive(Default)]
pub struct Renderer {
    layer_worlds: Vec<World>,
    layer_lighting: Vec<Option<(crate::light::Lighting,Vec<crate::light::Placed>)>>,
    layer_renderers: Vec<Renderer>,
    /// Material textures, loaded the first time they're needed.
    textures: std::collections::HashMap<std::path::PathBuf, Option<crate::import::Picture>>,
    light: Vec<[f32; 3]>,
    tmp: Vec<[f32; 3]>,
    scratch: Vec<[f32; 3]>,
    pub rgba: Vec<u8>,
    /// The part of the world the last picture shows: (x, y, w, h) in cells.
    pub window: (usize, usize, usize, usize),
    /// The lighting to draw with (see light.rs; set it with `light`).
    lighting: crate::light::Lighting,
    lamps: Vec<crate::light::Placed>,
    mining: crate::mining::Mining,
    creatures:Vec<crate::physics::ActorStatus>,
    illum: Vec<[f32; 3]>,
    sun_scratch: Vec<[f32; 3]>,
    /// Weather being drawn: fog (0..1) and how dusty/tan it is, the lightning
    /// bolt's cells and how bright it still is.
    fog: f32,
    fog_tan: f32,
    bolt: Vec<(i32, i32)>,
    bolt_alpha: f32,
    bolt_main: usize,
    /// Cells that give off their own light (fire, lava, red-hot metal,
    /// burning embers): drawn at full brightness however dark it is.
    self_lit: Vec<bool>,
    /// See-through gases (smoke, steam, flames): how solid they look (0..1)
    /// and their own colour, so a backdrop shows through them.
    gas_alpha: Vec<f32>,
    gas_col: Vec<[f32; 3]>,
    /// Heat glow of hot things (embers, red-hot metal), added on top in the dark.
    hot: Vec<[f32; 3]>,
    /// Glow spread wide (fires light up a big area in the dark).
    wide: Vec<[f32; 3]>,
    lamp_only: Vec<[f32; 3]>,
    /// Sky and scenery layers behind the world, and where the camera is
    /// (their parallax depends on it).
    backdrop: crate::backdrop::Backdrop,
    camera: Option<(f32, f32)>,
    bg: Vec<[f32; 3]>,
    bg_glow: Vec<[f32; 3]>,
    pictures: std::collections::HashMap<std::path::PathBuf, Option<crate::import::Picture>>,
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn c3(c: [u8; 3]) -> [f32; 3] {
    [c[0] as f32, c[1] as f32, c[2] as f32]
}

// Smooth, rising patches instead of unrelated per-pixel flashes. World
// coordinates keep the pattern stable when the camera pans or crops the view.
fn flame_noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (sx, sy) = (fx * fx * (3. - 2. * fx), fy * fy * (3. - 2. * fy));
    let n = |x: i32, y: i32| hash((x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263)) as f32 / u32::MAX as f32;
    let a = n(ix, iy) * (1. - sx) + n(ix + 1, iy) * sx;
    let b = n(ix, iy + 1) * (1. - sx) + n(ix + 1, iy + 1) * sx;
    a * (1. - sy) + b * sy
}

/// The colour of something glowing hot (dull red -> orange -> yellow-white).
pub fn hot_color(t: f32) -> [f32; 3] {
    let stops: [(f32, [f32; 3]); 4] = [
        (450.0, [90.0, 8.0, 0.0]),
        (750.0, [230.0, 70.0, 10.0]),
        (1100.0, [255.0, 170.0, 50.0]),
        (1600.0, [255.0, 240.0, 200.0]),
    ];
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        if t <= w[1].0 {
            return lerp3(w[0].1, w[1].1, (t - w[0].0) / (w[1].0 - w[0].0));
        }
    }
    stops[3].1
}

/// Colour for the heat view.
pub fn heat_color(t: f32) -> [f32; 3] {
    if t < 15.0 {
        let k = ((15.0 - t) / 60.0).clamp(0.0, 1.0);
        return lerp3([20.0, 20.0, 30.0], [80.0, 170.0, 255.0], k);
    }
    let stops: [(f32, [f32; 3]); 6] = [
        (25.0, [20.0, 20.0, 30.0]),
        (100.0, [120.0, 20.0, 90.0]),
        (300.0, [220.0, 30.0, 30.0]),
        (600.0, [255.0, 140.0, 0.0]),
        (1000.0, [255.0, 240.0, 60.0]),
        (1600.0, [255.0, 255.0, 255.0]),
    ];
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        if t <= w[1].0 {
            return lerp3(w[0].1, w[1].1, (t - w[0].0) / (w[1].0 - w[0].0));
        }
    }
    stops[5].1
}

#[inline]
fn hash(a: u32) -> u32 {
    let mut x = a.wrapping_mul(0x9E37_79B1);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA77);
    x ^= x >> 13;
    x
}

impl Renderer {
    /// Forget loaded textures (material files changed).
    pub fn reload_textures(&mut self) {
        self.textures.clear();
    }

    /// Draw with a simulation's lighting (its sun, lamps and overall light)
    /// from now on.
    pub fn light(&mut self, sim: &crate::sim::Sim) {
        let _p=crate::profile::scope("render.capture");
        self.layer_worlds=sim.layers.iter().filter(|l|(l.world.w,l.world.h)==(sim.world.w,sim.world.h)).map(|l|l.world.clone()).collect();
        self.layer_lighting=sim.layers.iter().filter(|l|(l.world.w,l.world.h)==(sim.world.w,sim.world.h)).map(|l|if l.lighting.is_plain() {None} else {Some((l.lighting.clone(),l.lamps()))}).collect();
        self.layer_renderers.resize_with(self.layer_worlds.len(),Renderer::default);
        self.creatures=crate::creatures::draws(&sim.physics.actor_status());
        self.mining = sim.mining.clone();
        self.lighting = sim.lighting.clone();
        self.lamps = sim.lamps();
        self.backdrop = sim.backdrop.clone();
        // Weather: fog and dust haze, and lightning (the sky flash, the bolt).
        let w = &sim.weather;
        let run = &sim.weather_run;
        self.fog = if w.on { w.fog.max(w.dust * 0.5) } else { 0.0 };
        self.fog_tan = if w.on { w.dust.min(1.0) } else { 0.0 };
        self.bolt = if run.bolt_frames > 0 && w.on { run.bolt.clone() } else { Vec::new() };
        self.bolt_main = run.bolt_main;
        // Bright, a dip, a bright re-strike down the same path, then fading.
        self.bolt_alpha = match run.bolt_frames {
            0 => 0.0,
            13..=16 => 1.0,
            10..=12 => 0.35,
            7..=9 => 0.9,
            n => n as f32 / 8.0,
        };
        if run.flash > 0.0 && w.on {
            // The whole sky lights up for an instant.
            let f = run.flash;
            self.lighting.ambient = (self.lighting.ambient + 0.9 * f).min(1.6);
            for c in 0..3 {
                self.lighting.ambient_color[c] = (self.lighting.ambient_color[c] as f32 * (1.0 - f) + [225.0, 232.0, 255.0][c] * f) as u8;
            }
        }
    }

    /// Where the camera is centred (cells), for the backdrop's parallax.
    /// Not set = the middle of the world.
    pub fn set_camera(&mut self, x: f32, y: f32) {
        self.camera = Some((x, y));
    }

    /// Draw with this lighting from now on.
    pub fn set_lighting(&mut self, lighting: crate::light::Lighting, lamps: Vec<crate::light::Placed>) {
        self.lighting = lighting;
        self.lamps = lamps;
    }

    /// Draw the whole world: RGBA, one pixel per cell, `world.w` x `world.h`.
    pub fn draw(&mut self, world: &World, mats: &Materials, view: View) -> &[u8] {
        self.draw_window(world, mats, view, (0, 0, world.w, world.h))
    }

    /// Draw just part of the world, `(x, y, w, h)` in cells (what's on
    /// screen): RGBA, `w` x `h` (clipped to the world; see `window`). Much
    /// faster than drawing everything when the world is big. Glow and light
    /// from just outside it still spill in.
    pub fn draw_window(&mut self, world: &World, mats: &Materials, view: View, win: (usize, usize, usize, usize)) -> &[u8] {
        self.draw_planes(world,mats,view,win,crate::layers::parallel_planes())
    }
    fn draw_planes(&mut self,world:&World,mats:&Materials,view:View,win:(usize,usize,usize,usize),parallel:bool)->&[u8] {
        let _p=crate::profile::scope("render.frame");
        if self.layer_worlds.is_empty() {return self.draw_single_window(world,mats,view,win);}
        let win=clip(world,win);
        let worlds=std::mem::take(&mut self.layer_worlds);
        let mut renderers=std::mem::take(&mut self.layer_renderers);
        for (z,r) in renderers.iter_mut().enumerate() {
            let (lighting,lamps)=self.layer_lighting[z].as_ref().cloned().unwrap_or_else(||(self.lighting.clone(),self.lamps.clone()));
            r.lighting=lighting;r.lamps=lamps;r.backdrop=self.backdrop.clone();r.camera=self.camera;
        }
        if parallel {
            std::thread::scope(|scope| {
                for (layer,r) in worlds.iter().zip(&mut renderers) {scope.spawn(move||{r.draw_single_window(layer,mats,view,win);});}
                self.draw_single_window(world,mats,view,win);
            });
        }else {
            self.draw_single_window(world,mats,view,win);
            for (layer,r) in worlds.iter().zip(&mut renderers) {r.draw_single_window(layer,mats,view,win);}
        }
        let images:Vec<&[u8]>=renderers.iter().map(|r|r.rgba.as_slice()).collect();
        let grown=grow(world,win,40);
        let masks: Vec<_>=std::iter::once(world).chain(worlds.iter()).map(|w| {
            let mut mask=w.mat.clone();
            for f in &w.flying {if f.x>=0. && f.y>=0. && f.x<w.w as f32 && f.y<w.h as f32 {mask[w.idx(f.x as usize,f.y as usize)]=f.mat;}}
            mask
        }).collect();
        for y in 0..win.3 {for x in 0..win.2 {
            let wi=(win.1+y)*world.w+win.0+x;let o=(y*win.2+x)*4;
            let mut result=[images.last().unwrap()[o] as f32,images.last().unwrap()[o+1] as f32,images.last().unwrap()[o+2] as f32];
            for z in (0..images.len()).rev() {
                let (w,rgba)=if z==0 {(world,self.rgba.as_slice())} else {(&worlds[z-1],images[z-1])};
                let id=masks[z][wi];let m=mats.get(id);
                let alpha=if m.glow>0. && id!=crate::material::AIR {1.} else if id==crate::material::AIR || w.flags[wi]&crate::world::HIDDEN!=0 {0.} else if m.state==State::Gas {if m.glow>0. {0.85} else {0.45}} else if m.state==State::Liquid {0.85} else {1.-m.light_through()*0.65};
                let gi=(win.1+y-grown.1)*grown.2+win.0+x-grown.0;
                let (emission,haze)=if z==0 {(self.light.get(gi).copied().unwrap_or([0.;3]),self.lamp_only.get(gi).copied().unwrap_or([0.;3]))} else {(renderers[z-1].light.get(gi).copied().unwrap_or([0.;3]),renderers[z-1].lamp_only.get(gi).copied().unwrap_or([0.;3]))};
                for c in 0..3 {
                    let halo=if view.heat {0.} else {(emission[c]*0.8+(if m.state==State::Gas {haze[c]*14.} else {0.})).min(100.)};
                    result[c]=result[c]*(1.-alpha)+rgba[o+c] as f32*alpha+halo*(1.-alpha);
                }
            }
            for c in 0..3 {self.rgba[o+c]=result[c].clamp(0.,255.) as u8;}
        }}
        self.layer_worlds=worlds;self.layer_renderers=renderers;
        &self.rgba
    }
    fn draw_single_window(&mut self, world: &World, mats: &Materials, view: View, win: (usize,usize,usize,usize)) -> &[u8] {
        let phase=crate::profile::scope("render.pixels");
        let win = clip(world, win);
        self.window = win;
        // Work on the window plus a margin (glow spreads ~40 cells).
        let e = grow(world, win, 40);
        let (ex0, ey0, ew, eh) = e;
        let at = |j: usize| (ey0 + j / ew) * world.w + ex0 + j % ew;
        // Load any textures not seen yet.
        for path in mats.list.iter().filter_map(|m| m.texture.as_ref()) {
            if !self.textures.contains_key(path) {
                self.textures.insert(path.clone(), crate::import::Picture::open(path).ok());
            }
        }
        // All textures are loaded now; share their pixel buffers for this draw.
        let pics: Vec<_> = mats.list.iter().map(|m|
            m.texture.as_ref().and_then(|path| self.textures.get(path)).and_then(Option::as_ref)
        ).collect();
        let n = ew * eh;
        self.light.clear();
        self.light.resize(n, [0.0; 3]);
        self.self_lit.clear();
        self.self_lit.resize(n, false);
        self.gas_alpha.clear();
        self.gas_alpha.resize(n, 0.0);
        self.gas_col.resize(n, [0.0; 3]);
        self.hot.clear();
        self.hot.resize(n, [0.0; 3]);
        self.tmp.resize(n, [0.0; 3]);
        self.scratch.resize(n, [0.0; 3]);
        self.rgba.clear();
        self.rgba.resize(win.2 * win.3 * 4, 255);
        let air = c3(mats.get(0).color);
        let flicker_frame = world.frame / 3;

        // Every cell only looks at the world, so rows are shared between cores.
        let share = crate::workers::share(eh, 24) * ew;
        let jobs: Vec<_> = self.light.chunks_mut(share)
            .zip(self.self_lit.chunks_mut(share))
            .zip(self.gas_alpha.chunks_mut(share))
            .zip(self.gas_col.chunks_mut(share))
            .zip(self.hot.chunks_mut(share))
            .zip(self.tmp.chunks_mut(share))
            .enumerate()
            .map(|(band, (((((light, self_lit), gas_alpha), gas_col), hot), tmp))| {
                let (pics, at, start) = (&pics, &at, band * share);
                move || {
            for k in 0..tmp.len() {
            let i = at(start + k);
            if world.flags[i] & crate::world::HIDDEN != 0 {
                light[k] = [0.0; 3];
                self_lit[k] = false;
                tmp[k] = if view.heat { lerp3(air, heat_color(world.temp[i]), 0.8) } else { air };
                continue;
            }
            let m = mats.get(world.mat[i]);
            let t = world.temp[i];
            let shade = (world.shade[i] as f32 / 255.0) * 2.0 - 1.0;
            let mut col = match &pics[world.mat[i] as usize] {
                Some(p) => {
                    let t = world.tex[i];
                    let (x, y) = ((t & 0xff) as usize % p.w, (t >> 8) as usize % p.h);
                    let o = (y * p.w + x) * 4;
                    [p.rgba[o] as f32, p.rgba[o + 1] as f32, p.rgba[o + 2] as f32]
                }
                None => c3(m.color),
            };
            // Geological contacts feather their artwork across a few cells.
            // Both materials opt in; air, liquids, paint and owned objects
            // remain crisp. Sampling stops at air, never across a cave gap.
            if !view.heat && m.texture_blend > 0.0 && m.state == State::Solid && !world.is_owned(i) && world.paint[i] == 0 {
                let (x, y) = (i % world.w, i / world.w);
                let radius = m.texture_blend;
                let mut mixed = [0.0; 3];
                let mut weight = 0.0f32;
                let jitter = (hash((x as u32 / 2).wrapping_mul(7919) ^ (y as u32 / 2).wrapping_mul(31337)) as f32 / u32::MAX as f32 - 0.5) * 0.12;
                for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    for distance in 1..=radius.ceil() as usize {
                        let (nx, ny) = (x as isize + dx * distance as isize, y as isize + dy * distance as isize);
                        if nx < 0 || ny < 0 || nx >= world.w as isize || ny >= world.h as isize { break; }
                        let ni = ny as usize * world.w + nx as usize;
                        if world.mat[ni] == world.mat[i] { continue; }
                        let other = mats.get(world.mat[ni]);
                        if other.texture_blend > 0.0 && other.state == State::Solid && !world.is_owned(ni) && world.paint[ni] == 0 {
                            let w = (0.5 * (1.0 - distance as f32 / (radius.min(other.texture_blend) + 1.0)) + jitter).clamp(0.0, 0.48);
                            let rgb = match &pics[world.mat[ni] as usize] {
                                Some(p) => {
                                    let t = world.tex[i];
                                    let o = (((t >> 8) as usize % p.h) * p.w + (t & 0xff) as usize % p.w) * 4;
                                    [p.rgba[o] as f32, p.rgba[o + 1] as f32, p.rgba[o + 2] as f32]
                                }
                                None => c3(other.color),
                            };
                            for c in 0..3 { mixed[c] += rgb[c] * w; }
                            weight += w;
                        }
                        break;
                    }
                }
                if weight > 0.0 { col = lerp3(col, mixed.map(|v| v / weight), weight.min(0.48)); }
            }
            if let Some(rgb) = crate::asset::paint_rgb(world.paint[i]) {
                let grain = ((col[0] + col[1] + col[2]) / (m.color.iter().map(|v| *v as f32).sum::<f32>().max(1.))).clamp(0.65, 1.35);
                col = rgb.map(|v| v as f32 * grain);
            }
            // A film of liquid on the ground: darker, tinted by the liquid,
            // with a sheen along the top surface (world/coating.rs).
            if !view.heat && world.coat[i] != crate::material::AIR {
                let wet = world.wetness(mats, i);
                if wet > 0.0 && world.exposed(mats, i) {
                    let liquid = mats.get(world.coat[i]);
                    let film = c3(liquid.color);
                    col = lerp3(col, film, 0.45 * wet).map(|v| v * (1.0 - 0.25 * wet));
                    let above = i >= world.w && mats.get(world.mat[i - world.w]).state == State::Gas;
                    if above {
                        // Glints along the top, drifting slowly. Slick films
                        // (oil) shimmer in rainbow colours.
                        let x = (i % world.w) as f32;
                        let glint = (0.5 + 0.5 * (x * 0.37 + world.frame as f32 * 0.02).sin()).powi(3);
                        let slick = ((0.45 - liquid.coat_grip) / 0.35).clamp(0.0, 1.0);
                        let hue = x * 0.09 + world.frame as f32 * 0.01;
                        let rainbow = [0.0f32, 2.09, 4.19].map(|o| 160.0 + 70.0 * (hue + o).sin());
                        let shine = lerp3([235.0, 240.0, 255.0], rainbow, slick);
                        col = lerp3(col, shine, (0.15 + 0.55 * glint) * wet);
                    }
                }
            } else if !view.heat && i >= world.w && world.coat[i - world.w] != crate::material::AIR && m.state == State::Solid {
                // Just under a film: the ground looks soaked.
                col = col.map(|v| v * (1.0 - 0.18 * world.wetness(mats, i - world.w)));
            }
            let mut emit = [0.0f32; 3];

            if view.heat {
                let base = lerp3(col, [0.0; 3], 0.75);
                let h = heat_color(t);
                col = [base[0] + h[0], base[1] + h[1], base[2] + h[2]];
            } else {
                // Speckle; glowing things also flicker over time.
                let mut s = shade;
                if m.glow > 0.0 {
                    s = (hash(i as u32 ^ flicker_frame.wrapping_mul(7919)) as f32 / u32::MAX as f32) * 2.0 - 1.0;
                }
                let vary = 1.0 + m.color_variation * s;
                col = [col[0] * vary, col[1] * vary, col[2] * vary];

                // Smoke, steam and flames are see-through: remember how much.
                if m.state == State::Gas && world.mat[i] != crate::material::AIR {
                    let a = m.lifetime.map_or(1.0, |l| (world.life[i] as f32 / l as f32 * 1.6).clamp(0.0, 1.0));
                    if m.glow > 0.0 {
                        gas_alpha[k] = 0.95 * (a * 2.0).min(1.0);
                        gas_col[k] = lerp3([200.0, 30.0, 10.0], col, a);
                    } else {
                        gas_alpha[k] = 0.6 * a;
                        gas_col[k] = col;
                    }
                }
                // Things that only last a while fade out as they run out.
                if let Some(l) = m.lifetime {
                    let a = (world.life[i] as f32 / l as f32 * 1.6).clamp(0.0, 1.0);
                    if m.glow > 0.0 {
                        // Flames go from yellow to deep red as they die.
                        col = lerp3([200.0, 30.0, 10.0], col, a);
                        col = lerp3(air, col, (a * 2.0).min(1.0));
                    } else {
                        col = lerp3(air, col, a);
                    }
                }
                if m.glow > 0.0 {
                    emit = [col[0] * m.glow, col[1] * m.glow, col[2] * m.glow];
                }

                // Retain the old flame colour and flicker, with just a hint
                // of rising tonal detail mixed into combustion gases.
                if m.state == State::Gas && m.glow > 0. && m.feeds_fire {
                    let flow = flame_noise((i % world.w) as f32 / 3.5, (i / world.w) as f32 / 8. + world.frame as f32 * 0.075);
                    let detail = lerp3([m.color[0] as f32 * 0.55, m.color[1] as f32 * 0.12, m.color[2] as f32 * 0.1], c3(m.color), flow);
                    col = lerp3(col, detail, 0.15);
                    gas_col[k] = lerp3(gas_col[k], detail, 0.15);
                    emit = col.map(|v| v * m.glow);
                }
                // Keep the original fine, irregular flame flicker. Only a
                // little char and rising detail show through the original flame.
                if world.is_burning(i) {
                    let f = hash(i as u32 ^ flicker_frame.wrapping_mul(31337)) as f32 / u32::MAX as f32;
                    let remaining = (world.burn[i] as f32 / m.burns_for.max(1) as f32).clamp(0., 1.);
                    col = col.map(|v| v * (0.8 + remaining * 0.2));
                    let flame = [255.0, 90.0 + 120.0 * f, 20.0 + 30.0 * f];
                    let original = lerp3(col, flame, 0.50 + 0.35 * f);
                    let flow = flame_noise((i % world.w) as f32 / 3., (i / world.w) as f32 / 7. + world.frame as f32 * 0.06);
                    let tongue = ((flow - 0.46) * 2.6).clamp(0., 1.);
                    let detail = lerp3(col.map(|v| v * 0.4), lerp3([145., 24., 3.], [255., 175., 36.], tongue), 0.1 + tongue * 0.75);
                    col = lerp3(original, detail, 0.15);
                    emit = [emit[0] + flame[0] * 0.6, emit[1] + flame[1] * 0.6, emit[2] + flame[2] * 0.6];
                } else if t > 450.0 && m.state != State::Gas && m.glow == 0.0 {
                    // Anything hot enough glows (red hot iron, embers...).
                    let heat = ((t - 450.0) / 700.0).clamp(0.0, 1.0);
                    let hc = hot_color(t);
                    col = lerp3(col, hc, heat * 0.9);
                    emit = [emit[0] + hc[0] * heat * 0.5, emit[1] + hc[1] * heat * 0.5, emit[2] + hc[2] * heat * 0.5];
                    hot[k] = [hc[0] * heat * 0.8, hc[1] * heat * 0.8, hc[2] * heat * 0.8];
                }
            }
            // A wall behind (caves): empty cells show it, dimmed, and smoke
            // drifts over it instead of over the sky.
            if !view.heat && world.back[i] != crate::material::AIR && m.state == State::Gas {
                let bm = mats.get(world.back[i]);
                let (x, y) = (i % world.w, i / world.w);
                let base = match &pics[world.back[i] as usize] {
                    Some(p) => {
                        let o = ((y % p.h) * p.w + x % p.w) * 4;
                        [p.rgba[o] as f32, p.rgba[o + 1] as f32, p.rgba[o + 2] as f32]
                    }
                    None => c3(bm.color),
                };
                let wall = [base[0] * 0.5 + 6.0, base[1] * 0.5 + 7.0, base[2] * 0.55 + 10.0];
                if world.mat[i] == crate::material::AIR {
                    col = wall;
                } else {
                    col = lerp3(wall, gas_col[k], gas_alpha[k]);
                    gas_alpha[k] = 0.0;
                }
            }
            light[k] = emit;
            // Flames and glowing materials are light themselves; merely hot
            // things (ash, metal) stay dark and add their heat glow on top.
            self_lit[k] = m.glow > 0.0 || world.is_burning(i);
            tmp[k] = col;
        }
                }
            })
            .collect();
        crate::workers::run(jobs);

        // Hidden cells (under a character's pictures) take the look of
        // whatever is next to them in the row, so a swimmer sits in water,
        // not in a dark hole.
        for y in 0..eh {
            for x in 0..ew {
                let j = y * ew + x;
                if world.flags[at(j)] & crate::world::HIDDEN == 0 {
                    continue;
                }
                let shown = |k: usize| world.flags[at(k)] & crate::world::HIDDEN == 0;
                let left = (1..=24).take_while(|d| *d <= x).map(|d| j - d).find(|&k| shown(k));
                let right = (1..=24).take_while(|d| x + d < ew).map(|d| j + d).find(|&k| shown(k));
                let pick = match (left, right) {
                    (Some(l), Some(r)) => Some(if j - l <= r - j { l } else { r }),
                    (l, r) => l.or(r),
                };
                if let Some(k) = pick {
                    self.tmp[j] = self.tmp[k];
                    self.light[j] = self.light[k];
                }
            }
        }

        // Fracture veins darken progressively without changing the rock's material.
        if !view.heat {
            for (&i,f) in &self.mining.fractures {
                if i>=world.mat.len()||world.mat[i]!=f.material||world.is_owned(i) {continue;}
                let (x,y)=(i%world.w,i/world.w);
                if x<ex0||y<ey0||x>=ex0+ew||y>=ey0+eh {continue;}
                let j=(y-ey0)*ew+x-ex0;let k=(f.work/crate::mining::hardness(mats.get(f.material))).clamp(0.0,1.0);
                let vein=(x+y/3)%5==0||(x*2+y)%11==0;
                self.tmp[j]=lerp3(self.tmp[j],if vein {[12.0,12.0,15.0]}else{[175.0,165.0,145.0]},k*if vein {0.85}else{0.12});
            }
            // Cosmetic chips and dust: no extra mineable cells or sample rewards.
            if let Some(hit)=&self.mining.impact {
                let age=world.frame.saturating_sub(hit.frame);
                if age<20 {
                    let t=age as f32/60.0;let col=c3(mats.get(hit.material).color);
                    for n in 0..if hit.broken {15}else{6} {
                        let seed=hash(hit.frame.wrapping_add(n*7919));let side=(seed%101) as f32/50.0-1.0;
                        let speed=12.0+(seed%23) as f32;
                        let x=(hit.x-hit.aim.0*speed*t-hit.aim.1*side*22.0*t) as isize;
                        let y=(hit.y-hit.aim.1*speed*t+hit.aim.0*side*22.0*t+45.0*t*t) as isize;
                        if x<ex0 as isize||y<ey0 as isize||x>=(ex0+ew) as isize||y>=(ey0+eh) as isize {continue;}
                        let j=(y as usize-ey0)*ew+x as usize-ex0;
                        self.tmp[j]=lerp3(self.tmp[j],if hit.blocked {[255.0,185.0,95.0]}else{col},(1.0-age as f32/20.0)*0.9);
                    }
                }
            }
        }
        // Creature bodies use the same native art in editor, games and shots.
        if !view.heat {for a in &self.creatures {
            let c=a.creature.as_ref().unwrap();if a.dead_for>240 {continue;}
            let left=(a.x-crate::look::MASK_W as f32/2.0).round() as i32;let top=(a.y-8.0).round() as i32;
            for (x,y,rgb) in crate::creatures::pixels(c,world.frame,a.dead) {
                let col=if a.facing<0.0 {crate::look::MASK_W-1-x}else{x};
                let (x,y)=if let Some(surface)=a.surface {
                    let offset=(16.-a.body_height)*0.5;let p=crate::physics::surface_rotate(surface.normal,(col as f32+0.5-crate::look::MASK_W as f32/2.,y as f32+0.5-8.-offset));
                    ((a.x+p.0).floor() as i32,(a.y+offset+p.1).floor() as i32)
                }else{(left+col as i32,top+y as i32)};
                if x<ex0 as i32||y<ey0 as i32||x>=(ex0+ew) as i32||y>=(ey0+eh) as i32 {continue;}
                let i=world.idx(x as usize,y as usize);if !a.dead&&!world.is_owned(i){continue;}
                let j=(y as usize-ey0)*ew+x as usize-ex0;
                let affinity=c.element.as_deref().and_then(|name|mats.id(name)).map(|id|mats.get(id));
                let col=affinity.map_or(c3(rgb),|m|{let base=(c.species.color.iter().map(|v|*v as f32).sum::<f32>()/3.).max(1.);let grain=((rgb[0] as f32+rgb[1] as f32+rgb[2] as f32)/3./base).clamp(0.35,1.8);m.color.map(|v|v as f32*grain)});
                self.tmp[j]=col.map(|v|v*if a.dead {0.6}else{1.0});
                if !a.dead&&(rgb[0]>230||affinity.is_some_and(|m|m.glow>0.5)) {self.self_lit[j]=true;}
            }
        }}
        // Cells flying through the air, drawn on top.
        for f in &world.flying {
            if f.x < ex0 as f32 || f.y < ey0 as f32 || f.x >= (ex0 + ew) as f32 || f.y >= (ey0 + eh) as f32 {
                continue;
            }
            let i = (f.y as usize - ey0) * ew + f.x as usize - ex0;
            let m = mats.get(f.mat);
            let s = (f.shade as f32 / 255.0) * 2.0 - 1.0;
            let k = 1.0 + m.color_variation * s;
            let mut col = c3(crate::asset::paint_rgb(f.paint).unwrap_or(m.color));
            col = [col[0] * k, col[1] * k, col[2] * k];
            if view.heat {
                col = lerp3(col, heat_color(f.temp), 0.8);
            } else if f.flags & crate::world::BURNING != 0 || m.glow > 0.0 {
                let flame = [255.0, 150.0, 40.0];
                col = lerp3(col, flame, 0.7);
                self.light[i] = [flame[0] * 0.5, flame[1] * 0.5, flame[2] * 0.5];
                self.self_lit[i] = true;
                self.gas_alpha[i] = 0.0;
            } else if f.temp > 450.0 {
                let k = ((f.temp - 450.0) / 700.0).clamp(0.0, 1.0);
                col = lerp3(col, hot_color(f.temp), k * 0.9);
            } else if col[0] + col[1] + col[2] > 640.0 {
                // Pale specks (snowflakes, hail) catch the light even at night.
                self.light[i] = [col[0] * 0.3, col[1] * 0.3, col[2] * 0.3];
            }
            self.tmp[i] = col;
        }

        drop(phase);let phase=crate::profile::scope("render.glow");
        if !view.heat {
            blur(&mut self.light, &mut self.scratch, ew, eh, 5);
            blur(&mut self.light, &mut self.scratch, ew, eh, 5);
        }
        let mut lamps = self.lamps.clone();
        if !view.heat {for a in self.creatures.iter().filter(|a|!a.dead) {
            let Some(id)=a.creature.as_ref().and_then(|c|c.element.as_deref()).and_then(|name|mats.id(name)) else{continue;};let m=mats.get(id);if m.glow<=0.05 {continue;}
            let n=a.surface.map_or((0.,-1.),|s|s.normal);let r=a.body_height*0.5+1.;let center=(a.x,a.y+(16.-a.body_height)*0.5);
            lamps.push(crate::light::Placed{shadows:true,x:center.0+n.0*r,y:center.1+n.1*r,radius:18.+m.glow*28.,strength:m.glow*0.45,color:m.color,cone:None});
        }}

        if !view.heat { lamps.extend(crate::light::material_lamps(world, mats, e)); }
        let lit = !view.heat && !(self.lighting.is_plain() && lamps.is_empty());
        // In the dark, glow also reaches far: a wide, soft spread of it,
        // stronger the darker the scene.
        let dark = if lit { (1.0 - self.lighting.ambient).clamp(0.0, 1.0) } else { 0.0 };
        if dark > 0.05 {
            self.wide.clear();
            self.wide.extend_from_slice(&self.light);
            blur(&mut self.wide, &mut self.scratch, ew, eh, 16);
            blur(&mut self.wide, &mut self.scratch, ew, eh, 16);
        }
        drop(phase);let phase=crate::profile::scope("render.lamps");
        if lit {
            crate::light::illuminate(world, mats, &self.lighting, &lamps, e, &mut self.illum, &mut self.sun_scratch, &mut self.lamp_only);
        }
        let sun_full = self.lighting.sun.map_or([0.0; 3], |s| [s.color[0] as f32 / 255.0 * s.strength, s.color[1] as f32 / 255.0 * s.strength, s.color[2] as f32 / 255.0 * s.strength]);
        drop(phase);let phase=crate::profile::scope("render.backdrop");
        let backdrop = !view.heat && !self.backdrop.is_empty();
        if backdrop {
            let (cx, cy) = self.camera.unwrap_or((world.w as f32 / 2.0, world.h as f32 / 2.0));
            self.backdrop.draw(world.w, world.h, e, cx, cy, world.frame, &mut self.pictures, &mut self.bg, &mut self.bg_glow);
        }
        drop(phase);let _phase=crate::profile::scope("render.combine");
        let amb = {
            let (a, c) = (self.lighting.ambient.max(0.0), self.lighting.ambient_color);
            [a * c[0] as f32 / 255.0, a * c[1] as f32 / 255.0, a * c[2] as f32 / 255.0]
        };

        let (wx0, wy0, ww, wh) = win;
        // Fog hides the far backdrop almost completely and softens the world.
        let fog_k = self.fog.clamp(0.0, 1.0);
        let fog_col = {
            let bright = if lit { ((amb[0] + amb[1] + amb[2]) / 3.0 + (sun_full[0] + sun_full[1] + sun_full[2]) / 5.0 + 0.12).min(1.0) } else { 1.0 };
            let (grey, tan) = ([196.0f32, 203.0, 216.0], [196.0f32, 168.0, 120.0]);
            [0, 1, 2].map(|k| (grey[k] * (1.0 - self.fog_tan) + tan[k] * self.fog_tan) * bright)
        };
        let mut rgba = std::mem::take(&mut self.rgba);
        let share = crate::workers::share(wh, 24) * ww;
        let me = &*self;
        let jobs: Vec<_> = rgba.chunks_mut(share * 4).enumerate().map(|(band, part)| {
            let start = band * share;
            move || {
        for (k, pixel) in part.chunks_exact_mut(4).enumerate() {
            let o_idx = start + k;
            // This pixel of the window, its cell in the margin buffers (`i`)
            // and in the world (`wi`).
            let (ox, oy) = (o_idx % ww, o_idx / ww);
            let i = (wy0 + oy - ey0) * ew + (wx0 + ox - ex0);
            let wi = (wy0 + oy) * world.w + wx0 + ox;
            // Empty air shows the backdrop (not flying cells drawn there).
            let open = backdrop && world.mat[wi] == crate::material::AIR && me.tmp[i] == air;
            let veil = backdrop && !open && me.gas_alpha[i] > 0.0;
            let c = if open {
                me.bg[i]
            } else if veil {
                lerp3(me.bg[i], me.gas_col[i], me.gas_alpha[i])
            } else {
                me.tmp[i]
            };
            let l = me.light[i];
            let own = if open { me.bg_glow[i] } else { [0.0; 3] };
            let (r, g, b) = if view.heat {
                (c[0], c[1], c[2])
            } else if me.self_lit[i] {
                // Emissive pixels already contain their flame/glow colour.
                // Bloom lights their surroundings; adding it again here clips
                // broad fires to a featureless yellow/white rectangle.
                (c[0] + (l[0] * 0.18).min(24.), c[1] + (l[1] * 0.18).min(24.), c[2] + (l[2] * 0.18).min(24.))
            } else if lit {
                // Sky, sun and lamps light what they fall on; glow adds its
                // own light and halo; in the air, beams show as a soft haze.
                let e = me.illum[i];
                let gas = mats.get(world.mat[wi]).state == State::Gas;
                let haze = |k: usize| if gas { (e[k] - amb[k]).max(0.0) * 12.0 } else { 0.0 };
                // The far backdrop isn't shadowed by the world: it gets the
                // overall light and the sun; lamps only haze the air in front.
                let lamp = me.lamp_only[i];
                let haze = |k: usize| if open { lamp[k] * 30.0 } else { haze(k) };
                let e = if open { [(amb[0] + sun_full[0]).min(1.0), (amb[1] + sun_full[1]).min(1.0), (amb[2] + sun_full[2]).min(1.0)] } else { e };
                // Fire and glowing things shine at full strength in the dark,
                // and their glow lights up what's around them strongly.
                let e = if me.self_lit[i] { [e[0].max(1.0), e[1].max(1.0), e[2].max(1.0)] } else { e };
                let far = if dark > 0.05 { me.wide[i] } else { [0.0; 3] };
                // (Capped, so a big fire doesn't wash things out to white.)
                // Keeping its colour: pale things go orange, not white.
                let g = [(l[0] * 2.0 + far[0] * 8.0 * dark) / 255.0, (l[1] * 2.0 + far[1] * 8.0 * dark) / 255.0, (l[2] * 2.0 + far[2] * 8.0 * dark) / 255.0];
                let top = g[0].max(g[1]).max(g[2]);
                let squeeze = if top > 0.9 { 0.9 / top } else { 1.0 };
                let hot = me.hot[i];
                let px = |k: usize| c[k] * (e[k] + g[k] * squeeze) + (l[k] * 1.1 + far[k] * 2.5 * dark).min(120.0) + haze(k) + own[k] + hot[k] * dark;
                (px(0), px(1), px(2))
            } else {
                // Light brightens what it falls on, and adds a soft halo in the air.
                let lit = [
                    c[0] * (1.0 + l[0] / 255.0) + l[0] * 1.1 + own[0],
                    c[1] * (1.0 + l[1] / 255.0) + l[1] * 1.1 + own[1],
                    c[2] * (1.0 + l[2] / 255.0) + l[2] * 1.1 + own[2],
                ];
                (lit[0], lit[1], lit[2])
            };
            let (r, g, b) = if fog_k > 0.0 {
                let k = fog_k * if open { 0.88 } else { 0.3 };
                (r * (1.0 - k) + fog_col[0] * k, g * (1.0 - k) + fog_col[1] * k, b * (1.0 - k) + fog_col[2] * k)
            } else {
                (r, g, b)
            };
            pixel[0] = r.clamp(0.0, 255.0) as u8;
            pixel[1] = g.clamp(0.0, 255.0) as u8;
            pixel[2] = b.clamp(0.0, 255.0) as u8;
            pixel[3] = 255;
        }
            }
        }).collect();
        crate::workers::run(jobs);
        self.rgba = rgba;
        // The lightning bolt: a white-hot core with a blue glow either side.
        if !self.bolt.is_empty() {
            let a = self.bolt_alpha;
            for (n, &(bx, by)) in self.bolt.iter().enumerate() {
                let thin = n >= self.bolt_main;
                for dx in -2i32..=2 {
                    if thin && dx.abs() > 1 {
                        continue;
                    }
                    let (x, y) = (bx + dx, by);
                    if x < wx0 as i32 || y < wy0 as i32 || x >= (wx0 + ww) as i32 || y >= (wy0 + wh) as i32 {
                        continue;
                    }
                    let o = ((y as usize - wy0) * ww + x as usize - wx0) * 4;
                    let core = if dx == 0 { 1.0 } else if dx.abs() == 1 { 0.55 } else { 0.22 };
                    let k = (core * a * if thin { 0.7 } else { 1.0 }).min(1.0);
                    let tint = [235.0, 240.0, 255.0];
                    for c in 0..3 {
                        self.rgba[o + c] = (self.rgba[o + c] as f32 * (1.0 - k) + tint[c] * k) as u8;
                    }
                }
            }
        }
        &self.rgba
    }
}

/// A window clipped to the world (at least one cell).
pub fn clip(world: &World, (x, y, w, h): (usize, usize, usize, usize)) -> (usize, usize, usize, usize) {
    let x = x.min(world.w - 1);
    let y = y.min(world.h - 1);
    (x, y, w.clamp(1, world.w - x), h.clamp(1, world.h - y))
}

/// The part of the world to draw for a view centred at `(cx, cy)` showing
/// `half` cells either side, plus `margin`. Its size is rounded up to whole
/// 32-cell blocks and it's slid (not shrunk) to stay inside the world, so
/// it keeps the same size from frame to frame (no new picture buffers).
pub fn view_window(world: &World, (cx, cy): (f32, f32), (hw, hh): (f32, f32), margin: f32) -> (usize, usize, usize, usize) {
    let round = |v: f32, max: usize| (((v.max(1.0) / 32.0).ceil() as usize) * 32).min(max);
    let (w, h) = (round((hw + margin) * 2.0 + 1.0, world.w), round((hh + margin) * 2.0 + 1.0, world.h));
    let place = |c: f32, size: usize, max: usize| ((c - size as f32 / 2.0).max(0.0) as usize).min(max - size);
    (place(cx, w, world.w), place(cy, h, world.h), w, h)
}

/// A window grown by `m` cells on every side, clipped to the world.
pub fn grow(world: &World, (x, y, w, h): (usize, usize, usize, usize), m: usize) -> (usize, usize, usize, usize) {
    let (x0, y0) = (x.saturating_sub(m), y.saturating_sub(m));
    let (x1, y1) = ((x + w + m).min(world.w), (y + h + m).min(world.h));
    (x0, y0, x1 - x0, y1 - y0)
}

/// Box blur, horizontal then vertical, radius `r`.
pub(crate) fn blur(buf: &mut [[f32; 3]], tmp: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
    if w==0||h==0 {return;}
    let norm = 1.0 / (2 * r + 1) as f32;
    // Across: rows don't touch each other, so cores take some each.
    let share = crate::workers::share(h, 32) * w;
    crate::workers::run(tmp[..w * h].chunks_mut(share).zip(buf[..w * h].chunks(share)).map(|(out, rows)| {
        move || {
            for (out, row) in out.chunks_mut(w).zip(rows.chunks(w)) {
                let mut acc = [0.0f32; 3];
                for v in &row[..=r.min(w - 1)] {
                    for c in 0..3 {
                        acc[c] += v[c];
                    }
                }
                for x in 0..w {
                    for c in 0..3 {
                        out[x][c] = acc[c] * norm;
                    }
                    if x + r + 1 < w {
                        for c in 0..3 {
                            acc[c] += row[x + r + 1][c];
                        }
                    }
                    if x >= r {
                        for c in 0..3 {
                            acc[c] -= row[x - r][c];
                        }
                    }
                }
            }
        }
    }).collect());
    // Down: columns don't touch each other either, so each core sweeps a
    // strip of them, whole rows of the strip at a time (contiguous memory).
    // Every column adds and subtracts in the same order as one core would,
    // so the result is exactly the same.
    let tmp = &tmp[..w * h];
    let strip = crate::workers::share(w, 64);
    let mut strips: Vec<Vec<&mut [[f32; 3]]>> = (0..w.div_ceil(strip)).map(|_| Vec::with_capacity(h)).collect();
    for row in buf[..w * h].chunks_mut(w) {
        for (s, part) in strips.iter_mut().zip(row.chunks_mut(strip)) {
            s.push(part);
        }
    }
    crate::workers::run(strips.into_iter().enumerate().map(|(s, mut rows)| {
        move || {
            let x0 = s * strip;
            let wide = rows[0].len();
            let from = |y: usize| &tmp[y * w + x0..y * w + x0 + wide];
            let mut sums = vec![[0.0f32; 3]; wide];
            for y in 0..=r.min(h - 1) {
                for (s, v) in sums.iter_mut().zip(from(y)) {
                    for c in 0..3 {
                        s[c] += v[c];
                    }
                }
            }
            for y in 0..h {
                for (o, s) in rows[y].iter_mut().zip(&sums) {
                    for c in 0..3 {
                        o[c] = s[c] * norm;
                    }
                }
                if y + r + 1 < h {
                    for (s, v) in sums.iter_mut().zip(from(y + r + 1)) {
                        for c in 0..3 {
                            s[c] += v[c];
                        }
                    }
                }
                if y >= r {
                    for (s, v) in sums.iter_mut().zip(from(y - r)) {
                        for c in 0..3 {
                            s[c] -= v[c];
                        }
                    }
                }
            }
        }
    }).collect());
}

#[cfg(test)]
mod performance_tests {
    use super::*;
    #[test]
    fn parallel_depth_rendering_is_pixel_identical() {
        let mats=Materials::load_dir("materials");let text=std::fs::read_to_string("scenes/cinder-lane.txt").unwrap();
        let(mut sim,p)=crate::scene::load(&text,&mats,Some(std::path::Path::new("scenes"))).into_sim(&mats);assert!(p.is_empty());
        sim.world.heat_circle(164,185,20,950.);for _ in 0..15 {sim.step(&mats);}
        let(mut serial,mut parallel)=(Renderer::default(),Renderer::default());serial.light(&sim);parallel.light(&sim);
        for view in [View::default(),View{heat:true,..View::default()}] {let win=(75,40,330,175);assert_eq!(serial.draw_planes(&sim.world,&mats,view,win,false),parallel.draw_planes(&sim.world,&mats,view,win,true));}
    }
    #[test]
    fn row_sweep_blur_matches_the_strided_reference_exactly() {
        for (w,h,r) in [(1,1,16),(7,11,5),(83,29,16),(770,250,5)] {
            let original:Vec<[f32;3]>=(0..w*h).map(|i|[(i%193) as f32*0.7,(i%71) as f32*2.3,(i%313) as f32*0.3]).collect();
            let mut horizontal=vec![[0.;3];w*h];let norm=1./(2*r+1) as f32;
            for y in 0..h {let mut acc=[0.;3];for x in 0..=r.min(w-1){for c in 0..3{acc[c]+=original[y*w+x][c];}}for x in 0..w{for c in 0..3{horizontal[y*w+x][c]=acc[c]*norm;}if x+r+1<w{for c in 0..3{acc[c]+=original[y*w+x+r+1][c];}}if x>=r{for c in 0..3{acc[c]-=original[y*w+x-r][c];}}}}
            let mut expected=original.clone();for x in 0..w {let mut acc=[0.;3];for y in 0..=r.min(h-1){for c in 0..3{acc[c]+=horizontal[y*w+x][c];}}for y in 0..h{for c in 0..3{expected[y*w+x][c]=acc[c]*norm;}if y+r+1<h{for c in 0..3{acc[c]+=horizontal[(y+r+1)*w+x][c];}}if y>=r{for c in 0..3{acc[c]-=horizontal[(y-r)*w+x][c];}}}}
            let mut actual=original;blur(&mut actual,&mut horizontal,w,h,r);assert_eq!(actual,expected);
        }
    }
}
