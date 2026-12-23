//! Games made of levels (game.rs, game_ui.rs).
use eframe::egui::{Event, Key, Modifiers, Vec2};
use egui_kittest::Harness;
use grave_engine::game::{Ask, Game, GameFile, Screen, check_level, file_name};
use grave_engine::game_ui::Player;
use grave_engine::physics::Controls;
use grave_engine::{Materials, scene};
use std::path::{Path, PathBuf};

fn mats() -> Materials { Materials::load_dir("materials") }

/// A folder of its own with a two-level game in it.
fn small_game(name: &str, extra: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("grave-game-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let level = format!("size 200 100\nfill air\nrect stone 0 80 200 20\nplayer 20 80\ntrigger 60 40 20 40 by player : finish\n{extra}\n");
    std::fs::write(dir.join("one.txt"), &level).unwrap();
    std::fs::write(dir.join("two.txt"), &level).unwrap();
    let at = |f: &str| dir.join(f).display().to_string();
    std::fs::write(dir.join("small.game"), format!("title = Small\nlives = 2\nlevel = {} | First\nlevel = {}\n", at("one.txt"), at("two.txt"))).unwrap();
    dir
}
fn run(g: &mut Game, walk: f32, frames: u32) {
    for _ in 0..frames { g.step(&Ask { controls: Controls { walk, ..Default::default() }, ..Default::default() }); }
}

#[test]
fn levels_follow_each_other_and_progress_is_remembered() {
    let dir = small_game("order", "");
    let saves = dir.join("saves");
    let mut g = Game::open(&dir.join("small.game"), mats(), Some(&saves)).unwrap();
    assert!(g.problems.is_empty(), "{:?}", g.problems);
    assert_eq!((g.screen.clone(), g.info.levels[0].name.as_str(), g.info.levels[1].name.as_str()), (Screen::Title, "First", "Two"));
    let f = g.sim.world.frame;
    run(&mut g, 1.0, 60);
    assert_eq!(g.sim.world.frame, f, "nothing moves on the title screen");
    g.play(0);
    run(&mut g, 1.0, 120);
    assert_eq!((g.screen.clone(), g.level), (Screen::Won, 0));
    let again = Game::open(&dir.join("small.game"), mats(), Some(&saves)).unwrap();
    assert_eq!((again.reached, again.level), (1, 1), "carries on at level two");
    g.next_level();
    assert_eq!((g.screen.clone(), g.level), (Screen::Playing, 1));
    g.toggle_pause();
    let f = g.sim.world.frame;
    run(&mut g, 1.0, 30);
    assert_eq!((g.screen.clone(), g.sim.world.frame), (Screen::Paused, f));
    g.toggle_pause();
    run(&mut g, 1.0, 120);
    assert_eq!(g.screen, Screen::Finished);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn running_out_of_lives_loses_and_restart_starts_fresh() {
    let dir = small_game("lives", "count hits 0\nrule every 0.5 : add hits 1 ; heal -500");
    let mut g = Game::open(&dir.join("small.game"), mats(), None).unwrap();
    g.play(0);
    assert_eq!(g.lives_left(), Some(2));
    run(&mut g, 0.0, 60);
    assert_eq!((g.lives_left(), g.screen.clone()), (Some(1), Screen::Playing));
    run(&mut g, 0.0, 400);
    assert_eq!(g.screen, Screen::Lost("Out of lives".into()));
    g.restart();
    assert_eq!((g.lives_left(), g.sim.rules.count("hits"), g.screen.clone()), (Some(2), Some(0), Screen::Playing));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn game_files_read_write_and_explain_mistakes() {
    let text = "title = A = B\nabout = Two | words\nlives = 3 # three\ntools = yes\nlevel = scenes/first-cave.txt\nlevel = scenes/b.txt | Bee\n";
    let (g, p) = GameFile::parse(text);
    assert!(p.is_empty(), "{p:?}");
    assert_eq!((g.title.as_str(), g.lives, g.tools, g.levels[0].name.as_str(), g.levels[1].name.as_str()), ("A = B", 3, true, "First cave", "Bee"));
    assert_eq!(GameFile::parse(&g.to_text()), (g, vec![]));
    let (_, p) = GameFile::parse("titel = x\nlives = many\nhello\n");
    assert!(p.len() == 3 && p[0].starts_with("line 1") && p[1].starts_with("line 2") && p[2].starts_with("line 3"), "{p:?}");
    assert_eq!(file_name("  The Last: Ember!  "), "the-last-ember");
}

#[test]
fn a_level_that_cannot_be_won_says_so() {
    let m = mats();
    let check = |s: &str| check_level(&scene::load(&format!("size 100 60\nfill air\nrect stone 0 50 100 10\n{s}"), &m, None).into_sim(&m).0);
    assert_eq!(check("").len(), 2, "no player, no way to win");
    let p = check("player 20 50\ncount coins 0 of 3\npickup coin 40 40 : add coins 1\nrule when coins >= 3 : finish\n");
    assert!(p.len() == 1 && p[0].contains("only has 1"), "{p:?}");
    assert!(check("player 20 50\ncount coins 0\npickup coin 40 40 : add coins 1\nrule when coins >= 1 : finish\n").is_empty());
}

/// Every game in games/ loads cleanly, and each of its levels can be won as
/// far as anyone can tell without playing.
#[test]
fn the_shipped_games_are_whole() {
    let m = mats();
    let mut n = 0;
    for e in std::fs::read_dir("games").unwrap().flatten() {
        let (g, p) = GameFile::parse(&std::fs::read_to_string(e.path()).unwrap());
        assert!(p.is_empty(), "{:?}: {p:?}", e.path());
        for l in &g.levels {
            let (sim, p) = scene::load(&std::fs::read_to_string(&l.scene).unwrap(), &m, l.scene.parent()).into_sim(&m);
            assert!(p.is_empty(), "{:?}: {p:?}", l.scene);
            assert_eq!(check_level(&sim), Vec::<String>::new(), "{:?}", l.scene);
            n += 1;
        }
    }
    assert!(n >= 3);
}

/// Someone who walks right and jumps when stuck (turning back for what they
/// missed) finishes the example game.
#[test]
fn lamplighter_can_be_finished() {
    let mut g = Game::open(Path::new("games/lamplighter.game"), mats(), None).unwrap();
    for level in 0..3 {
        g.play(level);
        let (mut last, mut stuck, mut frame) = (0.0, 0, 0);
        while g.screen == Screen::Playing && frame < 60 * 60 {
            let p = g.sim.physics.player_status().unwrap();
            // The nearest thing to collect, or the way out on the right.
            let to = g.sim.rules.pickups.iter().filter(|p| p.icon != grave_engine::rules::Icon::Heart).map(|i| i.x).min_by(|a, b| (a - p.x).abs().total_cmp(&(b - p.x).abs())).unwrap_or(1000.0);
            let walk = ((to - p.x) / 4.0).clamp(-1.0, 1.0);
            stuck = if (p.x - last).abs() < 0.2 { stuck + 1 } else { 0 };
            last = p.x;
            let jump = (stuck > 5 && frame % 40 < 22) || p.swimming || (p.hanging && frame % 30 < 10);
            g.step(&Ask { controls: Controls { walk, jump, ..Default::default() }, ..Default::default() });
            frame += 1;
        }
        let p = g.sim.physics.player_status().unwrap();
        assert!(matches!(g.screen, Screen::Won | Screen::Finished), "level {} {:?} after {:.0} s at {:.0}, {:.0}, deaths {}, {:?}", level + 1, g.screen, frame as f32 / 60.0, p.x, p.y, g.sim.rules.deaths, g.sim.rules.counts);
        println!("level {}: {:.0} s, {} deaths, health {:.0}", level + 1, frame as f32 / 60.0, g.sim.rules.deaths, p.health);
    }
    assert_eq!(g.screen, Screen::Finished);
}

fn window(g: Game) -> Harness<'static, Player> {
    Harness::builder().with_size(Vec2::new(1280.0, 760.0)).allow_missing_glyphs().build_eframe(move |_| Player::quiet(g))
}
fn key(h: &mut Harness<Player>, key: Key, pressed: bool) {
    h.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(1);
}

#[test]
fn the_window_plays_with_the_keyboard() {
    let mut h = window(Game::open(Path::new("games/lamplighter.game"), mats(), None).unwrap());
    h.run_steps(3);
    assert_eq!(h.state().game.screen, Screen::Title);
    key(&mut h, Key::Enter, true);
    key(&mut h, Key::Enter, false);
    assert_eq!(h.state().game.screen, Screen::Playing);
    let x = h.state().game.sim.physics.player_status().unwrap().x;
    key(&mut h, Key::D, true);
    h.run_steps(60);
    key(&mut h, Key::D, false);
    assert!(h.state().game.sim.physics.player_status().unwrap().x > x + 10.0);
    key(&mut h, Key::Escape, true);
    key(&mut h, Key::Escape, false);
    assert_eq!(h.state().game.screen, Screen::Paused);
    key(&mut h, Key::R, true);
    assert_eq!(h.state().game.screen, Screen::Playing);
    assert!((h.state().game.sim.physics.player_status().unwrap().x - x).abs() < 2.0, "back at the start");
}
