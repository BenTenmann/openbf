//! Steam installs of the classic games, found without asking, so a player
//! with them on Steam only presses Build: every library Steam lists in
//! `steamapps/libraryfolders.vdf` under its install folder (the registry's
//! `SteamPath` on Windows, the usual places elsewhere), each searched for a
//! `steamapps/common` folder named for Battlefront that holds the game's
//! PC data ([`resolve_pc_lvl_dir`]: the setup checks it again before a
//! build, and refuses a release it cannot use).
//!
//! Steam for Mac will not install these Windows-only games. Its console's
//! `download_depot <app> <depot>` fetches their files all the same, into
//! `steamapps/content/app_<app>/depot_<depot>` beside the Steam binary
//! (inside `Steam.AppBundle` on a Mac); those downloads are found too
//! ([`find_depot`]). The macOS kit's README walks a player through it.

use crate::pipeline::scan::{resolve_pc_lvl_dir, GameId};
use std::path::{Path, PathBuf};

/// The classic games' Steam app ids: Battlefront II (Classic, 2005) and
/// Battlefront (Classic, 2004). A console download lands in
/// `steamapps/content/app_<id>`.
fn steam_app_id(game: GameId) -> u32 {
    match game {
        GameId::Bf1 => 1_058_020,
        GameId::Bf2 => 6060,
    }
}

/// Steam's install folders on this machine, those that exist.
pub fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(p) = registry_steam_path() {
            roots.push(p);
        }
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(dir) = std::env::var_os(var) {
                roots.push(PathBuf::from(dir).join("Steam"));
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        #[cfg(target_os = "macos")]
        roots.push(home.join("Library/Application Support/Steam"));
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            roots.push(home.join(".steam/steam"));
            roots.push(home.join(".local/share/Steam"));
            roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        }
        #[cfg(target_os = "windows")]
        let _ = home;
    }
    roots.retain(|r| r.is_dir());
    roots.dedup();
    roots
}

/// `HKCU\Software\Valve\Steam`'s `SteamPath`, read with `reg query` (no
/// registry crate).
#[cfg(target_os = "windows")]
fn registry_steam_path() -> Option<PathBuf> {
    let mut cmd = std::process::Command::new("reg");
    cmd.args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"]);
    crate::pipeline::hide_console(&mut cmd);
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().find_map(|line| {
        let (_, value) = line.split_once("REG_SZ")?;
        let value = value.trim();
        (!value.is_empty()).then(|| PathBuf::from(value.replace('/', "\\")))
    })
}

/// The library folders a `libraryfolders.vdf` lists (its `"path"` values).
pub fn library_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("\"path\"")?;
            let value = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
            Some(PathBuf::from(value.replace("\\\\", "\\")))
        })
        .collect()
}

/// Every Steam library under `roots`: each root and the libraries its
/// `steamapps/libraryfolders.vdf` lists, those that exist, once each.
pub fn libraries(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for root in roots {
        let listed = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf"))
            .map(|v| library_paths(&v))
            .unwrap_or_default();
        for lib in std::iter::once(root.clone()).chain(listed) {
            if lib.is_dir() && !out.contains(&lib) {
                out.push(lib);
            }
        }
    }
    out
}

/// The first install of `game` in `libraries`: a `steamapps/common` folder
/// whose name has "battlefront" in it and holds that game's PC data.
pub fn find_game(libraries: &[PathBuf], game: GameId) -> Option<PathBuf> {
    libraries.iter().find_map(|lib| {
        let common = lib.join("steamapps").join("common");
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&common)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && named_battlefront(p))
            .collect();
        dirs.sort();
        dirs.into_iter()
            .find(|d| resolve_pc_lvl_dir(d, game).is_ok())
    })
}

fn named_battlefront(dir: &Path) -> bool {
    dir.file_name().is_some_and(|n| {
        n.to_string_lossy()
            .to_ascii_lowercase()
            .contains("battlefront")
    })
}

/// Every folder Steam's console may download depots into, those that
/// exist: `steamapps/content` in each library, and in the Steam binary's
/// own folder inside each root's `Steam.AppBundle` (a Mac's).
pub fn content_dirs(roots: &[PathBuf], libraries: &[PathBuf]) -> Vec<PathBuf> {
    let bundled = roots.iter().map(|r| {
        r.join("Steam.AppBundle")
            .join("Steam")
            .join("Contents")
            .join("MacOS")
    });
    let mut out: Vec<PathBuf> = Vec::new();
    for base in libraries.iter().cloned().chain(bundled) {
        let dir = base.join("steamapps").join("content");
        if dir.is_dir() && !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

/// The first console download of `game` in `content_dirs`: a
/// `app_<id>/depot_<n>` folder that holds that game's PC data (a language
/// depot alone does not).
pub fn find_depot(content_dirs: &[PathBuf], game: GameId) -> Option<PathBuf> {
    let app = format!("app_{}", steam_app_id(game));
    content_dirs.iter().find_map(|content| {
        let mut depots: Vec<PathBuf> = std::fs::read_dir(content.join(&app))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("depot_"))
            })
            .collect();
        depots.sort();
        depots
            .into_iter()
            .find(|d| resolve_pc_lvl_dir(d, game).is_ok())
    })
}

/// The classic games on this machine from Steam, installed or downloaded
/// through its console: (Battlefront I, Battlefront II).
pub fn find_installs() -> (Option<PathBuf>, Option<PathBuf>) {
    let roots = steam_roots();
    let libs = libraries(&roots);
    let content = content_dirs(&roots, &libs);
    let find = |game: GameId| find_game(&libs, game).or_else(|| find_depot(&content, game));
    (find(GameId::Bf1), find(GameId::Bf2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("openbf_steam_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A UCFB-headed file, as the PC data's checks want.
    fn lvl(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"ucfb\0\0\0\0").unwrap();
    }

    #[test]
    fn the_library_list_gives_every_path_unescaped() {
        let vdf = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"apps"
		{
			"6060"		"9283481"
		}
	}
}"#;
        assert_eq!(
            library_paths(vdf),
            [
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary")
            ]
        );
    }

    /// Battlefront II in a second library the main one lists; a folder
    /// named for Battlefront without the game's data is passed over.
    #[test]
    fn the_classic_game_is_found_in_any_library() {
        let root = scratch("root");
        let other = scratch("other");
        std::fs::create_dir_all(root.join("steamapps/common/Star Wars Battlefront Tools")).unwrap();
        let vdf = format!(
            "\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
            other.display().to_string().replace('\\', "\\\\")
        );
        std::fs::write(root.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
        let game = other.join("steamapps/common/Star Wars Battlefront II");
        let data = game.join("GameData/Data/_LVL_PC");
        for f in ["CORE.LVL", "MISSION.LVL", "INGAME.LVL"] {
            lvl(&data.join(f));
        }
        let libs = libraries(std::slice::from_ref(&root));
        assert_eq!(libs, [root.clone(), other.clone()]);
        assert_eq!(find_game(&libs, GameId::Bf2), Some(game));
        assert_eq!(find_game(&libs, GameId::Bf1), None, "no Battlefront I data");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other);
    }

    /// A Mac's console download (`download_depot 6060 6061`) inside Steam's
    /// app bundle; a depot of the same app without the game's data (the
    /// DirectX redistributable's), listed first, is passed over.
    #[test]
    fn a_console_download_is_found_in_the_steam_bundle() {
        let root = scratch("depot");
        let content = root.join("Steam.AppBundle/Steam/Contents/MacOS/steamapps/content");
        std::fs::create_dir_all(content.join("app_6060/depot_228990/Redist")).unwrap();
        let depot = content.join("app_6060/depot_6061");
        for f in ["CORE.LVL", "MISSION.LVL", "INGAME.LVL"] {
            lvl(&depot.join("GameData/Data/_LVL_PC").join(f));
        }
        let roots = std::slice::from_ref(&root);
        let dirs = content_dirs(roots, &libraries(roots));
        assert_eq!(dirs, std::slice::from_ref(&content));
        assert_eq!(find_depot(&dirs, GameId::Bf2), Some(depot));
        assert_eq!(
            find_depot(&dirs, GameId::Bf1),
            None,
            "no Battlefront I download"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
