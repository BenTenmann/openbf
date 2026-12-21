//! What a built game's data (`openbf.pak`) is made from, as a few lines of
//! text, and the quick update that rests on it.
//!
//! The data depends on three things: what the bake writes, which
//! `bake format-versions` states (a group's number rises with any change to
//! its output: crates/bake/src/versions.rs, checked when a change lands);
//! the setup's own code and the scripts and tables it carries (a hash of
//! them, so any edit at all counts as a change); and the sources the player
//! chose. The setup notes the recipe beside the data
//! ([`LauncherPaths::record_built_recipe`]). When a newer release is
//! unpacked over a built game and its recipe is the same, the data fits the
//! new game as it is: "Update game" then only puts the new game binary in
//! place, in seconds ([`quick_update`]), instead of building everything
//! again. Any doubt (no note, another recipe, an archive the new game
//! cannot read) means the full build.

use super::missions::{EMBEDDED_CORRECTIONS, EMBEDDED_PY};
use super::scan::BuildPlan;
use super::{announce_step, hide_console, replace_file, ProgressSink, STEP_COUNT};
use crate::config::LauncherConfig;
use crate::paths::{LauncherPaths, EXE_SUFFIX};
use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};

/// The setup's code that decides what goes into the data, as compiled into
/// this launcher.
const SETUP_SOURCES: &[(&str, &str)] = &[
    ("mod.rs", include_str!("mod.rs")),
    ("rebake.rs", include_str!("rebake.rs")),
    ("audio_restore.rs", include_str!("audio_restore.rs")),
    ("missions.rs", include_str!("missions.rs")),
    ("scan.rs", include_str!("scan.rs")),
];

/// The recipe for data built by `bake_bin` and this launcher from `plan`.
pub fn recipe(bake_bin: &Path, plan: &BuildPlan) -> Result<String> {
    let mut cmd = Command::new(bake_bin);
    cmd.arg("format-versions")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let out = hide_console(&mut cmd)
        .output()
        .with_context(|| format!("starting {} format-versions", bake_bin.display()))?;
    if !out.status.success() {
        bail!(
            "{} format-versions failed ({})",
            bake_bin.display(),
            out.status
        );
    }
    Ok(compose(String::from_utf8_lossy(&out.stdout).trim(), plan))
}

/// The recipe's text from the bake's versions and the sources.
fn compose(bake_versions: &str, plan: &BuildPlan) -> String {
    let mut setup = Fnv::default();
    for (name, text) in SETUP_SOURCES
        .iter()
        .chain(EMBEDDED_PY)
        .chain(EMBEDDED_CORRECTIONS)
    {
        setup.item(name);
        // A Windows checkout may hold the same files with CRLF endings.
        setup.item(&text.replace("\r\n", "\n"));
    }
    let mut sources = Fnv::default();
    sources.item(&format!("{plan:?}"));
    format!(
        "bake {bake_versions}\nsetup {:016x}\nsources {:016x}\n",
        setup.0, sources.0
    )
}

/// 64-bit FNV-1a over length-prefixed items (not for security: it only has
/// to notice a change).
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn item(&mut self, text: &str) {
        let len = (text.len() as u64).to_le_bytes();
        for b in len.iter().chain(text.as_bytes()) {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Whether "Update game" would be quick now: the built game is from an
/// older release and its data's recipe is the current one. For the setup
/// page's hint; [`quick_update`] decides again when it runs.
pub fn quick_update_ready(paths: &LauncherPaths, config: &LauncherConfig) -> bool {
    let built = paths.built_status();
    if !(built.ready && built.stale) {
        return false;
    }
    let (Some(bake), Ok(plan)) = (paths.bake_bin(), BuildPlan::from_config(config)) else {
        return false;
    };
    recipe(&bake, &plan).is_ok_and(|r| paths.built_recipe().as_deref() == Some(r.as_str()))
}

/// Put `base` (the new release's game binary) in place of the built game,
/// keeping its data, when the built game is from an older release and its
/// data was made by `recipe`. True when it did; false leaves everything as
/// it was, for the full build.
pub(super) fn quick_update(
    paths: &LauncherPaths,
    base: &Path,
    recipe: &str,
    sink: &dyn ProgressSink,
) -> Result<bool> {
    let built = paths.built_status();
    if !(built.ready && built.stale) || paths.built_recipe().as_deref() != Some(recipe) {
        return Ok(false);
    }
    // The split build's game binary is the base game's bytes, unchanged:
    // the data lives in openbf.pak beside it.
    let staged = paths
        .game_out
        .with_file_name(format!("openbf.new{EXE_SUFFIX}"));
    std::fs::copy(base, &staged)
        .with_context(|| format!("copying {} to {}", base.display(), staged.display()))?;
    // The new game reads its data with the same code as this launcher (one
    // release): an archive this launcher cannot read needs the full build.
    if pak::find_archive(&staged).is_none() {
        let _ = std::fs::remove_file(&staged);
        sink.on_line("The built game data does not open with this version: building it again.");
        return Ok(false);
    }
    announce_step(sink, STEP_COUNT, "updating the game");
    sink.on_line("This version plays with the game data you built: only the game itself changes.");
    if let Err(e) = replace_file(&staged, &paths.game_out) {
        let _ = std::fs::remove_file(&staged);
        return Err(e);
    }
    paths.record_built_from(base)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::scan::GameSource;
    use std::path::PathBuf;
    use std::sync::Mutex;

    fn plan(dir: &str) -> BuildPlan {
        BuildPlan {
            bf1: None,
            bf2: GameSource::PcLvlDir(PathBuf::from(dir)),
            bf1_donors: Vec::new(),
            bf2_donors: Vec::new(),
            dlc_dir: None,
        }
    }

    #[test]
    fn the_recipe_follows_the_bake_versions_and_the_sources() {
        let a = compose(r#"{"maps":4}"#, &plan("/games/bf2"));
        assert_eq!(a, compose(r#"{"maps":4}"#, &plan("/games/bf2")));
        assert_ne!(a, compose(r#"{"maps":5}"#, &plan("/games/bf2")));
        assert_ne!(a, compose(r#"{"maps":4}"#, &plan("/elsewhere/bf2")));
        assert!(a.starts_with("bake {\"maps\":4}\nsetup "));
    }

    #[derive(Default)]
    struct Lines(Mutex<Vec<String>>);
    impl ProgressSink for Lines {
        fn on_step(&self, _: u8, _: u8, label: &str) {
            self.0.lock().unwrap().push(format!("step {label}"));
        }
        fn on_line(&self, line: &str) {
            self.0.lock().unwrap().push(line.to_owned());
        }
    }

    /// A built split game (`openbf` + `openbf.pak`), then a newer release's
    /// game binary: the same recipe swaps only `openbf`, another recipe or
    /// no note leaves everything for the full build.
    #[test]
    fn a_new_release_with_the_same_recipe_only_swaps_the_game() {
        let dir = std::env::temp_dir().join(format!("openbf_quick_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paths =
            LauncherPaths::from_exe(&dir.join(format!("openbf-launcher{EXE_SUFFIX}")), None);
        std::fs::create_dir_all(&paths.data_dir).unwrap();
        let base = dir.join(format!("game{EXE_SUFFIX}"));
        std::fs::write(&base, b"game v1").unwrap();
        let asset = dir.join("common.ron");
        std::fs::write(&asset, b"()").unwrap();
        pak::write_pack_at(
            &base,
            &paths.game_out,
            &paths.game_out.with_file_name(pak::PAK_NAME),
            &[("assets_baked/common.ron".to_owned(), asset)],
            0,
        )
        .unwrap();
        paths.record_built_from(&base).unwrap();
        paths.record_built_recipe("recipe A").unwrap();
        let sink = Lines::default();

        // Not stale: nothing to do quickly.
        assert!(!quick_update(&paths, &base, "recipe A", &sink).unwrap());

        std::fs::write(&base, b"game v2, the newer release").unwrap();
        assert!(paths.built_status().stale);
        assert!(!quick_update(&paths, &base, "recipe B", &sink).unwrap());
        assert_eq!(std::fs::read(&paths.game_out).unwrap(), b"game v1");

        assert!(quick_update(&paths, &base, "recipe A", &sink).unwrap());
        assert_eq!(
            std::fs::read(&paths.game_out).unwrap(),
            b"game v2, the newer release"
        );
        let status = paths.built_status();
        assert!(status.ready && !status.stale);
        assert!(!paths
            .game_out
            .with_file_name(format!("openbf.new{EXE_SUFFIX}"))
            .exists());
        assert!(sink
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("only the game")));

        // A build from before the note: the full build.
        std::fs::write(&base, b"game v3").unwrap();
        std::fs::remove_file(paths.data_dir.join("built_recipe")).unwrap();
        assert!(!quick_update(&paths, &base, "recipe A", &sink).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
