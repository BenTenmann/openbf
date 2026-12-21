//! Path discovery for both release folders and repository checkouts.
//!
//! In a release bundle, `openbf-launcher`, `openbf`, and `openbf_data/` live
//! side by side in the same folder. The macOS kit wraps the launcher in an
//! app bundle (`OpenBF.app/Contents/MacOS/openbf-launcher`) so it opens
//! without a Terminal window; the release folder is then the one holding
//! `OpenBF.app` ([`release_dir`]). In a development checkout
//! (`engine/target/{debug,release}/openbf-launcher`), the packed game lives in
//! `dist/openbf(.exe)` at the repository root and `openbf_data/` sits beside it.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The archive entry only a build with Battlefront I carries.
const BF1_MARKER: &str = "assets_baked/common_bf1/common.ron";

/// Readiness of the built game binary/archive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuiltStatus {
    pub ready: bool,
    pub has_bf1: bool,
    /// The built game was packed from another game binary than the one
    /// beside the launcher now: a newer release was unpacked over the old
    /// one, and the game must be built again to match it
    /// ([`LauncherPaths::record_built_from`]).
    pub stale: bool,
}

/// Executable filename suffix for the target OS.
pub const EXE_SUFFIX: &str = std::env::consts::EXE_SUFFIX;

/// Discovered layout around the running launcher binary.
#[derive(Clone, Debug)]
pub struct LauncherPaths {
    /// The release folder: the directory containing `openbf-launcher`, or
    /// the one holding its macOS app bundle ([`release_dir`]).
    pub exe_dir: PathBuf,
    /// macOS runs the launcher from a read-only copy of its app bundle (App
    /// Translocation: a downloaded app still under quarantine), where
    /// nothing of the release folder is beside it. The kit's README says how
    /// to lift the quarantine.
    pub translocated: bool,
    /// Repository checkout root (the folder holding `scripts/pack.py`), when
    /// the launcher runs from one.
    pub checkout_root: Option<PathBuf>,
    /// Target path of the playable game executable (`openbf(.exe)`).
    pub game_out: PathBuf,
    /// Portable data folder (`openbf_data/`) beside the game executable.
    pub data_dir: PathBuf,
    /// Path to `openbf_data/launcher.ron`.
    pub config_path: PathBuf,
    /// Path to `openbf_data/logs/`.
    pub logs_dir: PathBuf,
}

impl LauncherPaths {
    /// Discover paths from the current executable and working directory.
    pub fn discover() -> Self {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("openbf-launcher"));
        let cwd = std::env::current_dir().ok();
        Self::from_exe(&exe, cwd.as_deref())
    }

    /// Pure constructor for deterministic testing.
    pub fn from_exe(exe_path: &Path, cwd: Option<&Path>) -> Self {
        let exe_dir = release_dir(
            exe_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        );
        let translocated = exe_path
            .components()
            .any(|c| c.as_os_str() == "AppTranslocation");
        let checkout_root =
            find_checkout_root(&exe_dir).or_else(|| cwd.and_then(find_checkout_root));

        // A checkout build packs into the repository's `dist/`; a release
        // folder keeps `openbf` right beside the launcher.
        let openbf_name = format!("openbf{EXE_SUFFIX}");
        let game_out = match &checkout_root {
            Some(root) if in_cargo_target(&exe_dir) => root.join("dist").join(&openbf_name),
            _ => exe_dir.join(&openbf_name),
        };

        let data_dir = game_out
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(&exe_dir)
            .join("openbf_data");
        Self {
            config_path: data_dir.join("launcher.ron"),
            logs_dir: data_dir.join("logs"),
            data_dir,
            exe_dir,
            translocated,
            checkout_root,
            game_out,
        }
    }

    /// Locate the compiled `bake` executable (`openbf_data/tools/bake`,
    /// beside the launcher, or in a checkout's `engine/target/{release,debug}`).
    pub fn bake_bin(&self) -> Option<PathBuf> {
        let name = format!("bake{EXE_SUFFIX}");
        [
            self.data_dir.join("tools").join(&name),
            self.exe_dir.join(&name),
        ]
        .into_iter()
        .chain(self.checkout_targets(&name))
        .find(|p| p.is_file())
    }

    /// Locate the base game executable used by `--write-pack`: `game` in
    /// `openbf_data/tools/` (a kit's, so the folder shows the launcher
    /// alone) or beside the launcher, a release folder's existing
    /// `openbf`, or a checkout's `engine/target/{release,debug}/game`.
    pub fn base_game_bin(&self) -> Option<PathBuf> {
        let name = format!("game{EXE_SUFFIX}");
        let release_openbf = (!in_cargo_target(&self.exe_dir)).then(|| self.game_out.clone());
        [
            self.data_dir.join("tools").join(&name),
            self.exe_dir.join(&name),
        ]
        .into_iter()
        .chain(release_openbf)
        .chain(self.checkout_targets(&name))
        .find(|p| p.is_file())
    }

    /// `engine/target/release/<name>` then `engine/target/debug/<name>` in the checkout.
    fn checkout_targets(&self, name: &str) -> impl Iterator<Item = PathBuf> + '_ {
        let name = name.to_owned();
        self.checkout_root.iter().flat_map(move |root| {
            let target = root.join("engine").join("target");
            ["release", "debug"].map(|profile| target.join(profile).join(&name))
        })
    }

    /// True when the native setup tools (`bake` + base game binary) are present.
    pub fn can_build(&self) -> bool {
        self.bake_bin().is_some() && self.base_game_bin().is_some()
    }

    /// The folders that hold setup tools shipped with a release (ffmpeg,
    /// an embedded Python): `tools/` beside the launcher and
    /// `openbf_data/tools/`, those that exist.
    pub fn tools_dirs(&self) -> Vec<PathBuf> {
        [self.exe_dir.join("tools"), self.data_dir.join("tools")]
            .into_iter()
            .filter(|d| d.is_dir())
            .collect()
    }

    /// Put [`LauncherPaths::tools_dirs`] first on this process's `PATH`, so
    /// the setup and every tool it starts (the bake runs `ffmpeg` by name)
    /// find the shipped copies before, or without, installed ones. Call once
    /// at startup, before any thread.
    pub fn use_shipped_tools(&self) {
        let dirs = self.tools_dirs();
        if dirs.is_empty() {
            return;
        }
        let old = std::env::var_os("PATH").unwrap_or_default();
        let joined = std::env::join_paths(dirs.into_iter().chain(std::env::split_paths(&old)));
        if let Ok(path) = joined {
            std::env::set_var("PATH", path);
        }
    }

    /// Lift macOS's download quarantine from the shipped tools before the
    /// setup runs them. Unzipping a download marks every file in it, and
    /// macOS then stops each tool, and each of Python's libraries, with a
    /// "could not verify" dialog the first time it starts. The player has
    /// already chosen to open this release's launcher; its own tools need no
    /// second approval each. Only the `com.apple.quarantine` attribute is
    /// removed, and only from files inside [`LauncherPaths::tools_dirs`].
    /// Failures are ignored: the setup then reports the tool it could not
    /// start.
    pub fn release_quarantine(&self) {
        #[cfg(target_os = "macos")]
        for dir in self.tools_dirs() {
            let _ = std::process::Command::new("/usr/bin/xattr")
                .args(["-d", "-r", "com.apple.quarantine"])
                .arg(&dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }

    /// True when the game binary exists and carries baked assets (either
    /// appended to `openbf` or in `openbf.pak` beside it).
    pub fn is_game_ready(&self) -> bool {
        self.built_status().ready
    }

    /// Open the built game's archive ([`pak::find_archive`]: inside `openbf`,
    /// else `openbf.pak` beside it) and report whether it carries BF1.
    pub fn built_status(&self) -> BuiltStatus {
        if !self.game_out.is_file() {
            return BuiltStatus::default();
        }
        match pak::find_archive(&self.game_out) {
            Some(archive) => BuiltStatus {
                ready: true,
                has_bf1: archive.names().any(|n| n == BF1_MARKER),
                stale: self.built_from_changed(),
            },
            None => BuiltStatus::default(),
        }
    }

    /// `openbf_data/built_from`: the size and modified time of the game
    /// binary the built game was packed from.
    fn built_from_path(&self) -> PathBuf {
        self.data_dir.join("built_from")
    }

    /// Note that the built game was packed from `base` (nothing when `base`
    /// is the built game itself).
    pub fn record_built_from(&self, base: &Path) -> Result<()> {
        if base == self.game_out {
            return Ok(());
        }
        let stamp = file_stamp(base).with_context(|| format!("reading {}", base.display()))?;
        std::fs::write(self.built_from_path(), stamp)
            .with_context(|| format!("writing {}", self.built_from_path().display()))
    }

    /// `openbf_data/built_recipe`: what the built game's data was made from
    /// ([`crate::pipeline::recipe`]).
    fn built_recipe_path(&self) -> PathBuf {
        self.data_dir.join("built_recipe")
    }

    /// Note the recipe of the data the setup just built.
    pub fn record_built_recipe(&self, recipe: &str) -> Result<()> {
        std::fs::write(self.built_recipe_path(), recipe)
            .with_context(|| format!("writing {}", self.built_recipe_path().display()))
    }

    /// The recipe of the built game's data; `None` for a build from before
    /// the note.
    pub fn built_recipe(&self) -> Option<String> {
        std::fs::read_to_string(self.built_recipe_path()).ok()
    }

    /// Whether the game binary the built game was packed from has changed
    /// since; false when unknown (a build from before the note).
    fn built_from_changed(&self) -> bool {
        let Ok(recorded) = std::fs::read_to_string(self.built_from_path()) else {
            return false;
        };
        self.base_game_bin()
            .filter(|base| *base != self.game_out)
            .and_then(|base| file_stamp(&base))
            .is_some_and(|now| now != recorded.trim())
    }
}

/// A file's size and modified time (seconds), as one line.
fn file_stamp(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let secs = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!("{} {secs}", meta.len()))
}

/// The release folder for a launcher in `exe_dir`: `exe_dir` itself, or,
/// when it is a macOS app bundle's `<name>.app/Contents/MacOS`, the folder
/// holding the bundle.
fn release_dir(exe_dir: &Path) -> PathBuf {
    let bundle_parent = || {
        if exe_dir.file_name()? != "MacOS" {
            return None;
        }
        let contents = exe_dir.parent()?;
        let app = contents.parent()?;
        let is_app = contents.file_name()? == "Contents"
            && app
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        is_app.then(|| app.parent().unwrap_or(Path::new("")))
    };
    match bundle_parent() {
        Some(p) if p.as_os_str().is_empty() => PathBuf::from("."),
        Some(p) => p.to_path_buf(),
        None => exe_dir.to_path_buf(),
    }
}

fn in_cargo_target(dir: &Path) -> bool {
    dir.ancestors()
        .any(|a| a.file_name().is_some_and(|n| n == "target"))
}

fn find_checkout_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join("scripts").join("pack.py").is_file())
        .map(Path::to_path_buf)
}

/// Open a folder in the OS file manager, creating it first if needed.
pub fn open_folder(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).with_context(|| format!("creating {}", path.display()))?;
    #[cfg(target_os = "windows")]
    let opener = "explorer";
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let opener = "xdg-open";
    std::process::Command::new(opener)
        .arg(path)
        .spawn()
        .with_context(|| format!("opening {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("openbf_launcher_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("scripts").join("pack.py"), "# stub\n").unwrap();
        dir
    }

    #[test]
    fn release_layout_uses_sibling_openbf() {
        let dir = scratch("paths_rel");
        let exe = dir.join(format!("openbf-launcher{EXE_SUFFIX}"));
        let openbf = dir.join(format!("openbf{EXE_SUFFIX}"));
        std::fs::write(&openbf, b"stub").unwrap();

        let paths = LauncherPaths::from_exe(&exe, None);
        assert_eq!(paths.checkout_root.as_deref(), Some(dir.as_path()));
        assert_eq!(paths.game_out, openbf);
        assert_eq!(paths.base_game_bin().as_deref(), Some(openbf.as_path()));
        assert_eq!(paths.logs_dir, dir.join("openbf_data").join("logs"));
        assert!(!paths.is_game_ready());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cargo_target_layout_points_to_dist_openbf() {
        let dir = scratch("paths_dev");
        let exe = dir
            .join("engine")
            .join("target")
            .join("debug")
            .join(format!("openbf-launcher{EXE_SUFFIX}"));

        let paths = LauncherPaths::from_exe(&exe, Some(&dir));
        assert_eq!(paths.checkout_root.as_deref(), Some(dir.as_path()));
        assert_eq!(
            paths.game_out,
            dir.join("dist").join(format!("openbf{EXE_SUFFIX}"))
        );
        assert_eq!(paths.base_game_bin(), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn built_status_reads_the_archive_index() {
        let dir = scratch("built_status");
        let exe = dir.join(format!("openbf-launcher{EXE_SUFFIX}"));
        let paths = LauncherPaths::from_exe(&exe, None);
        let stub = dir.join("stub.exe");
        std::fs::write(&stub, b"not an archive").unwrap();
        std::fs::copy(&stub, &paths.game_out).unwrap();
        assert_eq!(paths.built_status(), BuiltStatus::default());

        let asset = dir.join("common.ron");
        std::fs::write(&asset, b"()").unwrap();
        for (name, has_bf1) in [
            ("assets_baked/common_bf2/common.ron", false),
            (BF1_MARKER, true),
        ] {
            pak::write_pack(&stub, &paths.game_out, &[(name.to_owned(), asset.clone())]).unwrap();
            assert_eq!(
                paths.built_status(),
                BuiltStatus {
                    ready: true,
                    has_bf1,
                    stale: false,
                }
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Windows kit's layout: the launcher alone at the top, the bake,
    /// the bare game and the setup's tools in `openbf_data/tools/`.
    #[test]
    fn the_kit_layout_finds_its_tools() {
        let dir = scratch("kit");
        let exe = dir.join(format!("openbf-launcher{EXE_SUFFIX}"));
        let paths = LauncherPaths::from_exe(&exe, None);
        let tools = dir.join("openbf_data").join("tools");
        std::fs::create_dir_all(tools.join("python")).unwrap();
        for name in ["bake", "game"] {
            std::fs::write(tools.join(format!("{name}{EXE_SUFFIX}")), b"stub").unwrap();
        }
        assert_eq!(paths.tools_dirs(), std::slice::from_ref(&tools));
        assert_eq!(
            paths.bake_bin(),
            Some(tools.join(format!("bake{EXE_SUFFIX}")))
        );
        assert_eq!(
            paths.base_game_bin(),
            Some(tools.join(format!("game{EXE_SUFFIX}")))
        );
        assert!(paths.can_build());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The macOS kit: the launcher inside `OpenBF.app`, and the release
    /// folder (the tools, the built game, `openbf_data/`) beside the bundle.
    #[test]
    fn the_mac_kit_looks_beside_its_app_bundle() {
        let dir = scratch("mac_kit");
        let exe = dir
            .join("OpenBF.app")
            .join("Contents")
            .join("MacOS")
            .join("openbf-launcher");
        let paths = LauncherPaths::from_exe(&exe, None);
        assert_eq!(paths.exe_dir, dir);
        assert_eq!(paths.game_out, dir.join(format!("openbf{EXE_SUFFIX}")));
        assert_eq!(paths.data_dir, dir.join("openbf_data"));
        assert!(!paths.translocated);
        let tools = dir.join("openbf_data").join("tools");
        std::fs::create_dir_all(tools.join("python").join("bin")).unwrap();
        for name in ["bake", "game"] {
            std::fs::write(tools.join(format!("{name}{EXE_SUFFIX}")), b"stub").unwrap();
        }
        assert_eq!(paths.tools_dirs(), std::slice::from_ref(&tools));
        assert!(paths.can_build());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only `<name>.app/Contents/MacOS` is a bundle; any other folder is the
    /// release folder itself.
    #[test]
    fn only_an_app_bundle_moves_the_release_folder() {
        for (exe_dir, release) in [
            ("/k/OpenBF.app/Contents/MacOS", "/k"),
            ("/k/Other.APP/Contents/MacOS", "/k"),
            ("OpenBF.app/Contents/MacOS", "."),
            ("/k/Contents/MacOS", "/k/Contents/MacOS"),
            ("/k/OpenBF.app/MacOS", "/k/OpenBF.app/MacOS"),
            ("/k/OpenBF", "/k/OpenBF"),
        ] {
            assert_eq!(
                release_dir(Path::new(exe_dir)),
                Path::new(release),
                "{exe_dir}"
            );
        }
    }

    /// A quarantined bundle that macOS opened from its read-only copy.
    #[test]
    fn a_translocated_bundle_is_noticed() {
        let exe = Path::new(
            "/private/var/folders/xy/T/AppTranslocation/0A1B-2C3D/d/OpenBF.app/Contents/MacOS/openbf-launcher",
        );
        assert!(LauncherPaths::from_exe(exe, None).translocated);
        let kit = Path::new("/Users/p/Documents/OpenBF/OpenBF.app/Contents/MacOS/openbf-launcher");
        assert!(!LauncherPaths::from_exe(kit, None).translocated);
    }

    /// A newer release unpacked over a built game: its game binary differs
    /// from the one the build was packed from, so the game is stale.
    #[test]
    fn a_new_game_binary_makes_the_built_game_stale() {
        let dir = scratch("stale");
        let exe = dir.join(format!("openbf-launcher{EXE_SUFFIX}"));
        let paths = LauncherPaths::from_exe(&exe, None);
        let base = dir.join(format!("game{EXE_SUFFIX}"));
        std::fs::write(&base, b"game v1").unwrap();
        let asset = dir.join("common.ron");
        std::fs::write(&asset, b"()").unwrap();
        pak::write_pack(&base, &paths.game_out, &[("a.ron".to_owned(), asset)]).unwrap();
        assert!(!paths.built_status().stale, "no note: unknown, not stale");
        std::fs::create_dir_all(&paths.data_dir).unwrap();
        paths.record_built_from(&base).unwrap();
        assert!(paths.built_status().ready && !paths.built_status().stale);
        std::fs::write(&base, b"game v2, a newer release").unwrap();
        assert!(paths.built_status().stale);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
