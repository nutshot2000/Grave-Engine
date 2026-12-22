//! How fast is the engine? Simulating, recording for rewind, and drawing one
//! screen, for a few scenes of different sizes (well under a minute):
//! `cargo run --release --example speed [SCENE...]`. At 60 frames a second
//! there are 16.7 ms for everything. Close other programs first.
use grave_engine::{Materials, edit::Timeline, profile, render::{Renderer, View, view_window}, scene};
use std::time::Instant;

/// The middle and nearly-worst (95%) of some timings, in ms.
fn typical(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    (v[v.len() / 2], v[v.len() * 95 / 100])
}

fn ms(f: impl FnOnce()) -> f64 {
    let t = Instant::now();
    f();
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let mats = Materials::load_dir("materials");
    let mut names: Vec<String> = std::env::args().skip(1).collect();
    let detail = names.iter().any(|n| n == "--detail");
    names.retain(|n| n != "--detail");
    if names.is_empty() {
        names = ["mountain-run", "cave-expedition", "endless-caves", "cinder-lane", "house-night", "player"].map(String::from).to_vec();
    }
    println!("{:18}{:>12}{:>16}{:>18}{:>16}", "scene (ms)", "size", "step mid/worst", "rewind mid/worst", "draw mid/worst");
    for name in names {
        let text = std::fs::read_to_string(format!("scenes/{name}.txt")).expect("no such scene");
        let (mut sim, _) = scene::load(&text, &mats, Some(std::path::Path::new("scenes"))).into_sim(&mats);
        for _ in 0..180 {
            sim.step(&mats);
        }
        profile::reset();
        profile::enable(detail);
        let step = typical((0..120).map(|_| ms(|| sim.step(&mats))).collect());
        // As in the editor: a moment every 6 frames, from one full copy on.
        let mut timeline = Timeline::new();
        timeline.record_now(&mut sim);
        let rewind = typical((0..90).map(|_| {
            for _ in 0..6 {
                sim.step(&mats);
            }
            ms(|| timeline.record_now(&mut sim))
        }).collect());
        let mut r = Renderer::default();
        let (w, h) = (sim.world.w, sim.world.h);
        let win = view_window(&sim.world, (w as f32 / 2.0, h as f32 / 2.0), (320.0, 180.0), 4.0);
        r.draw_window(&sim.world, &mats, View::default(), win); // (loads the textures)
        let draw = typical((0..60).map(|_| ms(|| {
            r.light(&sim);
            r.draw_window(&sim.world, &mats, View::default(), win);
        })).collect());
        println!("{name:18}{:>12}{:>9.2} /{:>6.2}{:>10.2} /{:>6.2}{:>8.2} /{:>6.2}", format!("{w}x{h}"), step.0, step.1, rewind.0, rewind.1, draw.0, draw.1);
        if detail {
            print!("{}", profile::report());
            profile::enable(false);
        }
    }
}
