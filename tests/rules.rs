//! Rules (rules.rs): what makes a level a game.
use grave_engine::physics::Controls;
use grave_engine::rules::Outcome;
use grave_engine::trigger::Event;
use grave_engine::{Materials, Sim, scene};

const GROUND: &str = "size 300 120\nfill air\nrect stone 0 100 300 20\nplayer 30 100\n";

fn mats() -> Materials { Materials::load_dir("materials") }
fn load(more: &str, m: &Materials) -> Sim {
    let (sim, problems) = scene::load(&format!("{GROUND}{more}"), m, None).into_sim(m);
    assert!(problems.is_empty(), "{problems:?}");
    sim
}
fn walk(sim: &mut Sim, m: &Materials, dir: f32, frames: u32) {
    sim.physics.set_controls(Controls { walk: dir, ..Default::default() });
    for _ in 0..frames { sim.step(m); }
}

#[test]
fn collecting_everything_opens_the_door_and_leaving_wins() {
    let m = mats();
    let mut s = load("rect stone 120 60 6 40\ncount coins 0 of 2 show Coins\npickup coin 50 92 : add coins 1\npickup coin 80 92 : add coins 1\n\
        rule when coins >= 2 : fill air 120 60 6 40 ; message Open!\ntrigger 180 60 20 40 by player : finish\n", &m);
    walk(&mut s, &m, 1.0, 40);
    assert_eq!((s.rules.count("coins"), s.rules.pickups.len()), (Some(1), 1));
    assert_eq!(s.rules.result, None);
    walk(&mut s, &m, 1.0, 400);
    assert_eq!(s.rules.count("coins"), Some(2));
    assert!(s.events.contains(&Event::Message("Open!".into())));
    assert_eq!(s.rules.result, Some(Outcome::Won), "walked through the open door");
}

#[test]
fn a_locked_way_out_waits_for_the_key() {
    let m = mats();
    let mut s = load("count keys 0\npickup key 100 92 : add keys 1\ntrigger 50 60 14 40 by player if keys >= 1 : finish\n", &m);
    walk(&mut s, &m, 1.0, 130);
    assert_eq!((s.rules.result.clone(), s.rules.count("keys")), (None, Some(1)), "walked past the exit without it, then found it");
    walk(&mut s, &m, -1.0, 130);
    assert_eq!(s.rules.result, Some(Outcome::Won));
}

#[test]
fn time_runs_out_and_things_happen_again_and_again() {
    let m = mats();
    let mut s = load("count ticks 0\nrule every 0.5 : add ticks 1\nrule after 2 show Time left : lose Too slow\n", &m);
    walk(&mut s, &m, 0.0, 60);
    let left: Vec<_> = s.rules.countdowns().collect();
    assert!(left.len() == 1 && left[0].0 == "Time left" && (left[0].1 - 1.0).abs() < 0.05, "{left:?}");
    walk(&mut s, &m, 0.0, 200);
    assert_eq!(s.rules.result, Some(Outcome::Lost("Too slow".into())));
    assert_eq!(s.rules.count("ticks"), Some(4), "everything stops once it's over");
}

#[test]
fn rules_watch_the_real_world() {
    let m = mats();
    // Water poured in a tank, and a fire going out.
    let mut s = load("rect stone 100 80 3 20\nrect stone 130 80 3 20\nrect water 110 40 12 20\ncount full 0\nrule when amount water 103 80 27 20 >= 200 : add full 1\n", &m);
    walk(&mut s, &m, 0.0, 5);
    assert_eq!(s.rules.count("full"), Some(0));
    walk(&mut s, &m, 0.0, 240);
    assert_eq!(s.rules.count("full"), Some(1), "once, not again and again");
    let mut s = load("rect wood 150 96 6 4\nheat rect 150 96 6 4 900\nrule when burning 140 60 30 40 > 0 : message Fire!\n", &m);
    walk(&mut s, &m, 0.0, 60);
    assert!(s.events.contains(&Event::Message("Fire!".into())));
}

#[test]
fn enemies_arrive_and_beating_them_wins() {
    let m = mats();
    let mut s = load("rule after 0.5 : creature skitter 250 100 ; drop stone 200 20 6 6\nrule when enemies <= 0 repeat : add gone 1\ncount gone 0\nrule when gone >= 2 : finish\n", &m);
    walk(&mut s, &m, 0.0, 60);
    assert_eq!(s.physics.actor_status().iter().filter(|a| a.creature.is_some()).count(), 1);
    assert_eq!(s.physics.body_count(), 1);
    assert_eq!(s.rules.result, None);
    s.physics.edit_actor(1, |a| { a.health = 0.0; a.dead_for = 1; });
    walk(&mut s, &m, 0.0, 5);
    assert_eq!(s.rules.result, Some(Outcome::Won));
}

#[test]
fn health_moving_and_dying_at_a_checkpoint() {
    let m = mats();
    let mut s = load("rule after 0.2 : heal -30 ; move 200 92\ntrigger 190 60 30 40 by player : checkpoint 210 99\nrule after 1 : heal 10\nrule after 1.5 : heal -999\n", &m);
    walk(&mut s, &m, 0.0, 40);
    let p = s.physics.player_status().unwrap();
    assert!((p.x - 200.0).abs() < 2.0 && (p.health - 70.0).abs() < 3.0, "{} {}", p.x, p.health);
    walk(&mut s, &m, 0.0, 30);
    assert!((s.physics.player_status().unwrap().health - 80.0).abs() < 4.0);
    walk(&mut s, &m, 0.0, 200);
    let p = s.physics.player_status().unwrap();
    assert_eq!(s.rules.deaths, 1);
    assert!(!p.dead && (p.x - 210.0).abs() < 2.0 && p.y < 93.0, "came back standing at the checkpoint: {} {}", p.x, p.y);
}

#[test]
fn rules_survive_saving_rewinding_and_restoring() {
    let m = mats();
    let text = "goal Get out: fast\ncount keys 1 of 3 show Keys: found\ncount secret 7\nsign 40 60 Mind the gap\npickup gem 90 92 #ff00aa : add keys 1 ; heal 5\n\
        pickup coin 120.5 92 : score 10\nrule when keys >= 3 repeat : fill air 1 2 3 4 ; goal Run\nrule when amount water 0 0 9 9 < 5 : lose Dry\n\
        rule when burning 5 5 6 6 != 2 : drop wood 5 6 7 8 ; creature mite 20 100\nrule after 90 show Time left : lose\nrule every 2.5 : set secret 3 ; move 5 6\n\
        trigger 1 2 3 4 by player repeat if keys >= 3 : finish\n";
    let mut s = load(text, &m);
    let saved = scene::save(&s.snapshot(), &m);
    let (again, problems) = scene::load(&saved, &m, None).into_sim(&m);
    assert!(problems.is_empty(), "{problems:?}\n{saved}");
    assert_eq!(again.rules, s.rules);
    assert_eq!(again.triggers, s.triggers);
    assert_eq!(s.rules.goal, "Get out: fast");
    // Rewind puts a taken pickup back.
    let mut time = grave_engine::edit::Timeline::new();
    let mut s = load("count coins 0\npickup coin 50 92 : add coins 1\n", &m);
    time.record(&mut s);
    walk(&mut s, &m, 1.0, 60);
    assert_eq!(s.rules.count("coins"), Some(1));
    assert!(time.restore(0, &mut s, &m));
    assert_eq!((s.rules.count("coins"), s.rules.pickups.len()), (Some(0), 1));
}

#[test]
fn mistakes_are_explained() {
    let m = mats();
    for (line, needle) in [
        ("rule when coins >= 3 : finish", "nothing is called `coins`"),
        ("rule when enemies => 3 : finish", "compare with"),
        ("rule after soon : finish", "use `rule when"),
        ("rule after 3 :", "at least one action"),
        ("pickup banana 3 4 : finish", "coin|gem"),
        ("count health 3", "already counted"),
        ("rule after 3 : fill chese 1 2 3 4", "unknown material `chese`"),
        ("rule after 3 : creature dragon 1 2", "unknown creature `dragon`"),
        ("rule after 3 : add", "add NAME NUMBER"),
    ] {
        let (_, p) = scene::load(&format!("{GROUND}{line}\n"), &m, None).into_sim(&m);
        assert!(p.iter().any(|p| p.contains(needle)), "{line}: {p:?}");
    }
}
