//! Saving keeps earlier versions and never leaves half a file.
use grave_engine::safe_save::{KEEP, save, versions};

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("grave-save-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn each_save_keeps_the_version_before_it() {
    let d = temp("keeps");
    let (backups, file) = (d.join("b"), d.join("scenes/level.txt"));
    save(&backups, &file, "one").unwrap();
    assert!(versions(&backups, &file).is_empty(), "nothing was there before");
    save(&backups, &file, "two").unwrap();
    save(&backups, &file, "three").unwrap();
    let old: Vec<String> = versions(&backups, &file).iter().map(|(_, p)| std::fs::read_to_string(p).unwrap()).collect();
    assert_eq!(old, ["two", "one"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "three");
    // Saving the same thing again adds one version, not one per click.
    for _ in 0..4 { save(&backups, &file, "three").unwrap(); }
    assert_eq!(versions(&backups, &file).len(), 3);
    assert_eq!(std::fs::read_dir(d.join("scenes")).unwrap().count(), 1, "no leftovers");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn old_versions_are_limited_and_scenes_do_not_mix() {
    let d = temp("limit");
    let (backups, a, b) = (d.join("b"), d.join("x/level.txt"), d.join("y/level.txt"));
    for n in 0..KEEP + 8 { save(&backups, &a, &format!("a{n}")).unwrap(); }
    save(&backups, &b, "b0").unwrap();
    save(&backups, &b, "b1").unwrap();
    assert_eq!(versions(&backups, &a).len(), KEEP);
    assert_eq!(std::fs::read_to_string(&versions(&backups, &a)[0].1).unwrap(), format!("a{}", KEEP + 6), "the newest are kept");
    assert_eq!(versions(&backups, &b).len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn nothing_is_overwritten_when_the_backup_fails() {
    let d = temp("fails");
    let file = d.join("level.txt");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(&file, "precious").unwrap();
    std::fs::write(d.join("blocked"), "a file, not a folder").unwrap();
    assert!(save(&d.join("blocked"), &file, "new").is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "precious");
    let _ = std::fs::remove_dir_all(&d);
}
