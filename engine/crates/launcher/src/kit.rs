//! `openbf-launcher --check-kit`: what this launcher finds around it, as
//! text, without opening a window. The kits' workflow runs it on each
//! assembled kit, so a kit is only published when its own launcher finds
//! the tools a player's setup will start; a player can run it to show what
//! their copy sees. False (exit status 1) when the setup could not run.

use crate::paths::{LauncherPaths, EXE_SUFFIX};
use crate::pipeline::{ffmpeg_encodes_vorbis, find_python};
use std::path::{Path, PathBuf};

/// Print what the setup would use, one line each, and whether it can run.
/// Call after [`LauncherPaths::use_shipped_tools`], as the launcher does.
pub fn check(paths: &LauncherPaths) -> bool {
    paths.release_quarantine();
    let mut ok = true;
    let mut needed = |label: &str, found: Result<String, String>| match found {
        Ok(text) => println!("{label}: {text}"),
        Err(why) => {
            ok = false;
            println!("{label}: MISSING ({why})");
        }
    };
    let shown = |p: &Path| p.display().to_string();

    println!("release folder: {}", shown(&paths.exe_dir));
    let version = paths
        .tools_dirs()
        .iter()
        .find_map(|d| std::fs::read_to_string(d.join("kit-version.txt")).ok());
    println!(
        "kit version: {}",
        version.as_deref().map_or("none (not a kit)", str::trim)
    );
    println!(
        "updates from: {}",
        crate::update::kit_info(paths).map_or("none".into(), |k| k.repo)
    );
    if paths.translocated {
        needed(
            "macOS",
            Err("runs this launcher from a locked, read-only copy: lift the quarantine".into()),
        );
    }
    needed(
        "bake",
        paths.bake_bin().as_deref().map(shown).ok_or_else(|| {
            format!("no bake{EXE_SUFFIX} in openbf_data/tools/ or beside the launcher")
        }),
    );
    needed(
        "base game",
        paths.base_game_bin().as_deref().map(shown).ok_or_else(|| {
            format!("no game{EXE_SUFFIX} in openbf_data/tools/ or beside the launcher")
        }),
    );
    needed(
        "ffmpeg",
        match on_path(&format!("ffmpeg{EXE_SUFFIX}")) {
            Some(ffmpeg) if ffmpeg_encodes_vorbis(&ffmpeg) => {
                Ok(format!("{} (libvorbis)", shown(&ffmpeg)))
            }
            Some(ffmpeg) => Err(format!("{} has no libvorbis encoder", shown(&ffmpeg))),
            None => Err("not on PATH".into()),
        },
    );
    needed(
        "python",
        find_python(&paths.tools_dirs())
            .map(|(bin, extra)| {
                format!("{} {}", shown(&bin), extra.join(" "))
                    .trim_end()
                    .to_owned()
            })
            .map_err(|e| e.to_string()),
    );
    let (bf1, bf2) = crate::steam::find_installs();
    for (title, found) in [("Battlefront II", bf2), ("Battlefront", bf1)] {
        println!(
            "{title} from Steam: {}",
            found.as_deref().map_or("not found".into(), shown)
        );
    }
    println!(
        "{}",
        if ok {
            "the setup can run"
        } else {
            "the setup cannot run"
        }
    );
    ok
}

/// The first `name` on `PATH`, as the setup's tools will start it.
fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}
