//! Steam installs of the classic games, found without asking, so a player
//! with them on Steam only presses Build: every library Steam lists in
//! `steamapps/libraryfolders.vdf` under its install folder (the registry's
//! `SteamPath` on Windows, the usual places elsewhere), each searched for a
//! `steamapps/common` folder named for Battlefront that holds the game's
//! PC data ([`resolve_pc_lvl_dir`]: the setup checks it again before a
//! build, and refuses a release it cannot use).

use crate::pipeline::scan::{resolve_pc_lvl_dir, GameId};
use std::path::{Path, PathBuf};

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

/// The classic games' Steam installs on this machine: (Battlefront I,
/// Battlefront II).
pub fn find_installs() -> (Option<PathBuf>, Option<PathBuf>) {
    let libs = libraries(&steam_roots());
    (find_game(&libs, GameId::Bf1), find_game(&libs, GameId::Bf2))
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
}
