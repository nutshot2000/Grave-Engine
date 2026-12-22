//! Saving without losing anything: the old version of a file is copied to a
//! backup folder first, and the new one is written beside it and then swapped
//! in, so a crash or a full disk half way can't leave a broken level behind.

use std::path::{Path, PathBuf};

/// Where the editor keeps earlier versions of scenes (git-ignored).
pub const BACKUPS: &str = "saves/backups";
/// Earlier versions kept per file; the oldest go first.
pub const KEEP: usize = 30;

/// The folder holding one file's earlier versions. The whole path is in the
/// name, so two scenes called the same in different folders never mix.
fn folder(backups: &Path, file: &Path) -> PathBuf {
    let full = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let here = std::env::current_dir().unwrap_or_default();
    let shown = full.strip_prefix(&here).unwrap_or(&full);
    let name: String = shown.to_string_lossy().chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
    backups.join(name)
}

/// Earlier versions of `file`, newest first: (when, in seconds since 1970; where).
pub fn versions(backups: &Path, file: &Path) -> Vec<(u64, PathBuf)> {
    let mut list: Vec<(u64, u32, PathBuf)> = std::fs::read_dir(folder(backups, file))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let (at, n) = p.file_stem()?.to_str()?.split_once('-')?;
            Some((at.parse().ok()?, n.parse().ok()?, p))
        })
        .collect();
    list.sort_by(|a, b| b.cmp(a));
    list.into_iter().map(|(at, _, p)| (at, p)).collect()
}

/// Copy `file` as it is now into the backups (nothing to do if it doesn't
/// exist yet, or is the same as the newest one).
pub fn back_up(backups: &Path, file: &Path) -> std::io::Result<()> {
    let old = match std::fs::read(file) {
        Ok(old) => old,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let have = versions(backups, file);
    if have.first().is_some_and(|(_, p)| std::fs::read(p).is_ok_and(|b| b == old)) {
        return Ok(());
    }
    let dir = folder(backups, file);
    std::fs::create_dir_all(&dir)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // Always after the newest one, even for several saves within a second or
    // when the computer's clock was put back.
    let number = |p: &Path| p.file_stem()?.to_str()?.split_once('-')?.1.parse::<u32>().ok();
    let (at, n) = match have.first() {
        Some((at, p)) if *at >= now => (*at, number(p).unwrap_or(0) + 1),
        _ => (now, 0),
    };
    swap_in(&dir.join(format!("{at}-{n}.txt")), &old)?;
    for (_, p) in versions(backups, file).into_iter().skip(KEEP) {
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}

/// Write a file in one go: a new file beside it, then swapped into place.
fn swap_in(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".saving");
    let beside = file.with_file_name(name);
    let written = std::fs::File::create(&beside).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    let done = written.and_then(|_| std::fs::rename(&beside, file));
    if done.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// Save `text` to `file`, keeping what was there as an earlier version. If
/// the old version can't be backed up, nothing is written.
pub fn save(backups: &Path, file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    back_up(backups, file)?;
    swap_in(file, text.as_bytes())
}
