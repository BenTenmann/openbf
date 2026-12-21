//! The Update button: a kit updates itself from its GitHub releases.
//!
//! A kit names the repository whose releases carry it
//! (`openbf_data/tools/update-from.txt`, written by the Kits workflow) and
//! the build it is (`kit-version.txt`). On opening, the launcher asks
//! GitHub for that repository's kit releases ([`check`]). When the newest
//! one with a zip for this OS is another build, the launcher offers it; the
//! Update button downloads the zip with the system's own `curl` (in Windows
//! 10 and 11 and in macOS), unpacks it (Windows' own `tar`, macOS's
//! `ditto`), and puts the new kit's files in place of the old ones
//! ([`install`]): the launcher, README-FIRST.txt and `openbf_data/tools/`.
//! Nothing else in the folder changes: the built game and its data, the
//! settings, profiles and saves stay. The old launcher then starts the new
//! one with [`UPDATED_FLAG`], which updates the game
//! ([`crate::pipeline::run_setup`]: in seconds when the game's data still
//! fits the new release, [`crate::pipeline::recipe`]).
//!
//! macOS marks what a browser downloads with a quarantine, which the kit's
//! README has the player lift once. A file `curl` downloads carries none,
//! so the new launcher opens without that step; the launcher lifts it from
//! the new bundle anyway, as it does from its tools
//! ([`LauncherPaths::release_quarantine`]).

use crate::paths::LauncherPaths;
use crate::pipeline::hide_console;
use anyhow::{bail, Context, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The launcher a finished update starts gets this argument: it then
/// updates the game ([`crate::ui::LauncherApp::continue_update`]).
pub const UPDATED_FLAG: &str = "--updated";

/// The scratch folder in `openbf_data/` for the download and its unpacked
/// files.
const WORK_DIR: &str = ".update_tmp";
/// Where the replaced files wait until the next start removes them.
const ASIDE_DIR: &str = ".update_old";

/// Where a kit's updates come from and which build it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitInfo {
    /// The GitHub repository whose releases carry the kits (`owner/name`).
    pub repo: String,
    /// The kit's build id.
    pub version: String,
}

/// This release folder's kit, read from its tools folder; `None` outside a
/// kit (a checkout, a release folder made by hand) and on an OS without
/// kits.
pub fn kit_info(paths: &LauncherPaths) -> Option<KitInfo> {
    platform()?;
    let read = |name: &str| {
        paths
            .tools_dirs()
            .iter()
            .find_map(|d| std::fs::read_to_string(d.join(name)).ok())
            .map(|s| s.trim_start_matches('\u{feff}').trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let repo = read("update-from.txt").filter(|r| valid_repo(r))?;
    let version = read("kit-version.txt").filter(|v| plain(v))?;
    Some(KitInfo { repo, version })
}

/// `owner/name` with GitHub's characters only.
fn valid_repo(repo: &str) -> bool {
    repo.split_once('/')
        .is_some_and(|(owner, name)| plain(owner) && plain(name))
}

/// Letters, digits and `-._+` only, not empty: safe in a URL and a file name.
fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '+'))
}

/// The OS name in a kit zip's name (`OpenBF-<os>-<build id>.zip`).
pub fn platform() -> Option<&'static str> {
    if cfg!(target_os = "windows") {
        Some("windows")
    } else if cfg!(target_os = "macos") {
        Some("macos")
    } else {
        None
    }
}

/// What the kit holds at its top as the launcher.
fn launcher_entry() -> &'static str {
    if cfg!(target_os = "macos") {
        "OpenBF.app"
    } else {
        "openbf-launcher.exe"
    }
}

/// A kit release offered as the update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// Its build id.
    pub version: String,
    /// When GitHub published it (ISO 8601).
    pub published: String,
    /// The zip for this OS.
    pub url: String,
    pub size: u64,
}

impl Release {
    /// The day it was published, as "21 Dec".
    pub fn day(&self) -> String {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let mut parts = self.published.get(..10).unwrap_or_default().split('-');
        let (_, month, day) = (parts.next(), parts.next(), parts.next());
        match (
            month.and_then(|m| m.parse::<usize>().ok()),
            day.and_then(|d| d.parse::<u32>().ok()),
        ) {
            (Some(m @ 1..=12), Some(d)) => format!("{d} {}", MONTHS[m - 1]),
            _ => self.tag.clone(),
        }
    }
}

/// The newest kit release with a zip for `os` in GitHub's release list
/// `json` (`GET /repos/{repo}/releases`), when it is another build than
/// `installed`. Drafts and releases not tagged `kit-*` are skipped.
pub fn newer_release(json: &str, os: &str, installed: &str) -> Result<Option<Release>> {
    let list: serde_json::Value =
        serde_json::from_str(json).context("reading GitHub's release list")?;
    let releases = list
        .as_array()
        .context("GitHub's answer is not a release list")?;
    let prefix = format!("OpenBF-{os}-");
    let newest = releases
        .iter()
        .filter(|r| r["draft"].as_bool() != Some(true))
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            if !tag.starts_with("kit-") {
                return None;
            }
            r["assets"].as_array()?.iter().find_map(|a| {
                let version = a["name"]
                    .as_str()?
                    .strip_prefix(&prefix)?
                    .strip_suffix(".zip")?;
                let url = a["browser_download_url"].as_str()?;
                (plain(version) && url.starts_with("https://github.com/")).then(|| Release {
                    tag: tag.to_owned(),
                    version: version.to_owned(),
                    published: r["published_at"].as_str().unwrap_or_default().to_owned(),
                    url: url.to_owned(),
                    size: a["size"].as_u64().unwrap_or(0),
                })
            })
        })
        .max_by(|a, b| a.published.cmp(&b.published));
    Ok(newest.filter(|r| r.version != installed))
}

/// Ask GitHub whether `kit` has a newer release.
pub fn check(kit: &KitInfo) -> Result<Option<Release>> {
    let os = platform().context("there are no kits for this OS")?;
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=30",
        kit.repo
    );
    let mut cmd = Command::new(system_tool("curl"));
    cmd.args([
        "-fsSL",
        "--max-time",
        "30",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        "X-GitHub-Api-Version: 2022-11-28",
    ])
    .arg(&url)
    .stdin(Stdio::null());
    let out = hide_console(&mut cmd)
        .output()
        .context("starting curl to ask GitHub for a new version")?;
    if !out.status.success() {
        bail!(
            "asking GitHub for a new version failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    newer_release(&String::from_utf8_lossy(&out.stdout), os, &kit.version)
}

/// The OS's own copy of `name` (Windows' `System32`, macOS's `/usr/bin`),
/// else whichever `PATH` finds. Windows' `tar` must be its own: it is the
/// one that reads zips.
fn system_tool(name: &str) -> PathBuf {
    let own = if cfg!(target_os = "windows") {
        std::env::var_os("SystemRoot").map(|root| {
            PathBuf::from(root)
                .join("System32")
                .join(format!("{name}.exe"))
        })
    } else {
        Some(Path::new("/usr/bin").join(name))
    };
    own.filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Where an update stands, as the launcher shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateState {
    /// Asking GitHub.
    Checking,
    /// Nothing to offer: this is the newest kit, or GitHub could not be
    /// asked (no network: nothing to show).
    UpToDate,
    /// A newer kit can be installed.
    Available(Release),
    /// `done` bytes of the zip are here.
    Downloading {
        release: Release,
        done: u64,
    },
    Installing(Release),
    /// The new kit is in place; start this launcher ([`start_new`]).
    Installed(PathBuf),
    Failed {
        release: Release,
        error: String,
    },
}

/// An update check, then an install, on a background thread.
pub struct Updater {
    paths: LauncherPaths,
    state: Arc<Mutex<UpdateState>>,
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Updater {
    /// Start asking GitHub whether `kit` has a newer release.
    pub fn check(paths: LauncherPaths, kit: KitInfo, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let state = Arc::new(Mutex::new(UpdateState::Checking));
        let (shared, woken) = (Arc::clone(&state), Arc::clone(&wake));
        std::thread::spawn(move || {
            let next = match check(&kit) {
                Ok(Some(release)) => UpdateState::Available(release),
                Ok(None) => UpdateState::UpToDate,
                Err(e) => {
                    eprintln!("update: {e:#}");
                    UpdateState::UpToDate
                }
            };
            *shared.lock().unwrap() = next;
            woken();
        });
        Self {
            paths,
            state,
            cancel: Arc::new(AtomicBool::new(false)),
            child: Arc::new(Mutex::new(None)),
            wake,
        }
    }

    pub fn state(&self) -> UpdateState {
        self.state.lock().unwrap().clone()
    }

    /// Downloading or installing: the setup must not run meanwhile.
    pub fn busy(&self) -> bool {
        matches!(
            self.state(),
            UpdateState::Downloading { .. }
                | UpdateState::Installing(_)
                | UpdateState::Installed(_)
        )
    }

    /// Download and install the offered release (or the one that failed).
    pub fn install(&self) {
        let release = match self.state() {
            UpdateState::Available(r) | UpdateState::Failed { release: r, .. } => r,
            _ => return,
        };
        self.cancel.store(false, Ordering::SeqCst);
        *self.state.lock().unwrap() = UpdateState::Downloading {
            release: release.clone(),
            done: 0,
        };
        let (paths, state, cancel, child, wake) = (
            self.paths.clone(),
            Arc::clone(&self.state),
            Arc::clone(&self.cancel),
            Arc::clone(&self.child),
            Arc::clone(&self.wake),
        );
        std::thread::spawn(move || {
            let set = |next: UpdateState| {
                *state.lock().unwrap() = next;
                wake();
            };
            let run = || -> Result<PathBuf> {
                let work = paths.data_dir.join(WORK_DIR);
                let _ = std::fs::remove_dir_all(&work);
                std::fs::create_dir_all(&work)
                    .with_context(|| format!("creating {}", work.display()))?;
                let zip = work.join("kit.zip");
                download(&release, &zip, &child, &cancel, |done| {
                    set(UpdateState::Downloading {
                        release: release.clone(),
                        done,
                    })
                })?;
                set(UpdateState::Installing(release.clone()));
                let running = std::env::current_exe().unwrap_or_default();
                install(&paths, &zip, &release.version, &running)
            };
            set(match run() {
                Ok(launcher) => UpdateState::Installed(launcher),
                Err(e) => {
                    let _ = std::fs::remove_dir_all(paths.data_dir.join(WORK_DIR));
                    UpdateState::Failed {
                        release: release.clone(),
                        error: format!("{e:#}"),
                    }
                }
            });
        });
    }

    /// Stop a download (the window is closing).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
}

/// Fetch `release`'s zip to `dest` with `curl`, reporting the bytes so far.
fn download(
    release: &Release,
    dest: &Path,
    slot: &Mutex<Option<Child>>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut cmd = Command::new(system_tool("curl"));
    cmd.args(["-fsSL", "--retry", "3", "--connect-timeout", "30", "-o"])
        .arg(dest)
        .arg(&release.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = hide_console(&mut cmd)
        .spawn()
        .context("starting curl to download the new version")?;
    let stderr = child.stderr.take().map(|mut err| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = err.read_to_string(&mut text);
            text
        })
    });
    *slot.lock().unwrap() = Some(child);
    let status = loop {
        {
            let mut guard = slot.lock().unwrap();
            let Some(c) = guard.as_mut() else {
                bail!("the download stopped");
            };
            if cancel.load(Ordering::SeqCst) {
                let _ = c.kill();
            }
            if let Some(status) = c.try_wait().context("waiting for curl")? {
                *guard = None;
                break status;
            }
        }
        progress(std::fs::metadata(dest).map_or(0, |m| m.len()));
        std::thread::sleep(Duration::from_millis(250));
    };
    let errors = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
    if cancel.load(Ordering::SeqCst) {
        bail!("the download was cancelled");
    }
    if !status.success() {
        bail!("the download failed: {}", errors.trim());
    }
    let got = std::fs::metadata(dest).map_or(0, |m| m.len());
    if release.size != 0 && got != release.size {
        bail!(
            "the download is {got} bytes, not the {} GitHub lists",
            release.size
        );
    }
    progress(got);
    Ok(())
}

/// Put the kit in `zip` (build `version`) in place of this release folder's
/// kit files, and return the new launcher to start. `running` is this
/// launcher's executable. A failure puts back what it had moved.
pub fn install(
    paths: &LauncherPaths,
    zip: &Path,
    version: &str,
    running: &Path,
) -> Result<PathBuf> {
    let work = zip.parent().unwrap_or(&paths.data_dir).join("unpacked");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).with_context(|| format!("creating {}", work.display()))?;
    unzip(zip, &work)?;
    let kit = find_kit(&work)?;
    let got =
        std::fs::read_to_string(kit.join("openbf_data/tools/kit-version.txt")).unwrap_or_default();
    let got = got.trim_start_matches('\u{feff}').trim();
    if got != version {
        bail!("the download is build {got}, not {version}");
    }
    if !kit.join(launcher_entry()).exists() {
        bail!("the download has no {}", launcher_entry());
    }

    // Everything at the kit's top but its openbf_data/, and everything in
    // its openbf_data/ (the tools).
    let mut moves = Vec::new();
    for entry in read_dir(&kit)? {
        let name = entry.file_name();
        if name == "openbf_data" {
            for inner in read_dir(&entry.path())? {
                moves.push((inner.path(), paths.data_dir.join(inner.file_name())));
            }
        } else {
            moves.push((entry.path(), paths.exe_dir.join(name)));
        }
    }

    let aside = paths.data_dir.join(ASIDE_DIR);
    let _ = std::fs::remove_dir_all(&aside);
    std::fs::create_dir_all(&aside).with_context(|| format!("creating {}", aside.display()))?;
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let swapped = moves.iter().enumerate().try_for_each(|(i, (new, dst))| {
        let old = if dst.symlink_metadata().is_ok() {
            let name = dst.file_name().unwrap_or_default().to_string_lossy();
            // Windows lets a running program be renamed, not moved away.
            let old = if cfg!(target_os = "windows") && running == dst {
                dst.with_file_name(format!("{name}.old"))
            } else {
                aside.join(format!("{i}-{name}"))
            };
            remove_any(&old);
            std::fs::rename(dst, &old)
                .with_context(|| format!("moving {} aside", dst.display()))?;
            Some(old)
        } else {
            None
        };
        done.push((dst.clone(), old));
        std::fs::rename(new, dst).with_context(|| format!("putting {} in place", dst.display()))
    });
    if let Err(e) = swapped {
        for (dst, old) in done.into_iter().rev() {
            remove_any(&dst);
            if let Some(old) = old {
                let _ = std::fs::rename(old, &dst);
            }
        }
        return Err(e);
    }

    let launcher = paths.exe_dir.join(launcher_entry());
    #[cfg(target_os = "macos")]
    let _ = Command::new("/usr/bin/xattr")
        .args(["-d", "-r", "com.apple.quarantine"])
        .arg(&launcher)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    paths.release_quarantine();
    let _ = std::fs::remove_dir_all(zip.parent().unwrap_or(&work));
    // The replaced files (this running launcher's among them) stay until
    // the next start ([`tidy`]).
    Ok(launcher)
}

fn read_dir(dir: &Path) -> Result<Vec<std::fs::DirEntry>> {
    std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .collect::<std::io::Result<_>>()
        .with_context(|| format!("reading {}", dir.display()))
}

fn remove_any(path: &Path) {
    if path.is_dir() && !path.is_symlink() {
        let _ = std::fs::remove_dir_all(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

/// Unpack `zip` into `into` with the OS's own tool.
fn unzip(zip: &Path, into: &Path) -> Result<()> {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new(system_tool("ditto"));
        c.args(["-x", "-k"]).arg(zip).arg(into);
        c
    } else {
        let mut c = Command::new(system_tool("tar"));
        c.arg("-xf").arg(zip).arg("-C").arg(into);
        c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null());
    let out = hide_console(&mut cmd)
        .output()
        .context("starting the unzip tool")?;
    if !out.status.success() {
        bail!(
            "unpacking the download failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// The unpacked kit's folder: `dir` or the one folder in it (`OpenBF/`)
/// that holds `openbf_data/tools/kit-version.txt`.
fn find_kit(dir: &Path) -> Result<PathBuf> {
    let is_kit = |d: &Path| d.join("openbf_data/tools/kit-version.txt").is_file();
    if is_kit(dir) {
        return Ok(dir.to_path_buf());
    }
    read_dir(dir)?
        .into_iter()
        .map(|e| e.path())
        .find(|p| is_kit(p))
        .context("the download is not an OpenBF kit")
}

/// Start `launcher` (an app bundle on macOS) with [`UPDATED_FLAG`].
pub fn start_new(launcher: &Path) -> Result<()> {
    let mut cmd = if cfg!(target_os = "macos") && launcher.extension().is_some_and(|e| e == "app") {
        let mut c = Command::new("/usr/bin/open");
        c.arg("-n").arg(launcher).args(["--args", UPDATED_FLAG]);
        c
    } else {
        let mut c = Command::new(launcher);
        c.arg(UPDATED_FLAG);
        c
    };
    if let Some(dir) = launcher.parent() {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("starting {}", launcher.display()))?;
    Ok(())
}

/// Remove what an earlier update left: its scratch folder, the replaced
/// files, and on Windows the old launcher renamed beside the new one.
pub fn tidy(paths: &LauncherPaths) {
    let _ = std::fs::remove_dir_all(paths.data_dir.join(WORK_DIR));
    let _ = std::fs::remove_dir_all(paths.data_dir.join(ASIDE_DIR));
    let old = paths.exe_dir.join(format!("{}.old", launcher_entry()));
    if old.is_file() {
        let _ = std::fs::remove_file(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[
      {"tag_name": "kit-20261228", "draft": true, "published_at": null,
       "assets": [{"name": "OpenBF-macos-ffffffffffff.zip", "size": 9,
                   "browser_download_url": "https://github.com/o/r/releases/download/kit-20261228/OpenBF-macos-ffffffffffff.zip"}]},
      {"tag_name": "kit-20261221", "draft": false, "prerelease": true, "published_at": "2026-12-21T10:00:00Z",
       "assets": [{"name": "OpenBF-macos-aaaaaaaaaaaa.zip", "size": 76771544,
                   "browser_download_url": "https://github.com/o/r/releases/download/kit-20261221/OpenBF-macos-aaaaaaaaaaaa.zip"},
                  {"name": "OpenBF-windows-aaaaaaaaaaaa.zip", "size": 78523137,
                   "browser_download_url": "https://github.com/o/r/releases/download/kit-20261221/OpenBF-windows-aaaaaaaaaaaa.zip"}]},
      {"tag_name": "v1.0", "draft": false, "published_at": "2026-12-25T10:00:00Z",
       "assets": [{"name": "OpenBF-macos-bbbbbbbbbbbb.zip", "size": 1,
                   "browser_download_url": "https://github.com/o/r/releases/download/v1.0/OpenBF-macos-bbbbbbbbbbbb.zip"}]},
      {"tag_name": "kit-20261220", "draft": false, "published_at": "2026-12-20T23:52:00Z",
       "assets": [{"name": "OpenBF-macos-3e55c369ecb5.zip", "size": 76771544,
                   "browser_download_url": "https://github.com/o/r/releases/download/kit-20261220/OpenBF-macos-3e55c369ecb5.zip"}]}
    ]"#;

    /// The newest published kit release with this OS's zip; drafts and
    /// other tags do not count.
    #[test]
    fn the_newest_kit_release_is_offered_when_it_is_another_build() {
        let r = newer_release(LIST, "macos", "3e55c369ecb5")
            .unwrap()
            .unwrap();
        assert_eq!(r.tag, "kit-20261221");
        assert_eq!(r.version, "aaaaaaaaaaaa");
        assert_eq!(r.size, 76_771_544);
        assert!(r.url.ends_with("/OpenBF-macos-aaaaaaaaaaaa.zip"));
        assert_eq!(r.day(), "21 Dec");
        assert_eq!(
            newer_release(LIST, "windows", "3e55c369ecb5")
                .unwrap()
                .unwrap()
                .version,
            "aaaaaaaaaaaa"
        );
        assert_eq!(newer_release(LIST, "macos", "aaaaaaaaaaaa").unwrap(), None);
        assert_eq!(newer_release("[]", "macos", "x").unwrap(), None);
        assert!(newer_release(r#"{"message": "rate limited"}"#, "macos", "x").is_err());
    }

    #[test]
    fn a_kit_names_its_repository_plainly() {
        assert!(valid_repo("BenTenmann/openbf"));
        assert!(!valid_repo("BenTenmann"));
        assert!(!valid_repo("a/b/c"));
        assert!(!valid_repo("a/b?x=1"));
        assert!(!valid_repo("/openbf"));
    }

    /// A Mac kit folder with a built game and a player's files, then a
    /// newer kit's zip: the launcher, README and tools are the new ones,
    /// everything else is as it was.
    #[cfg(target_os = "macos")]
    #[test]
    fn installing_a_kit_swaps_only_the_kits_own_files() {
        let root = std::env::temp_dir().join(format!("openbf_update_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |p: PathBuf, text: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let kit = |dir: &Path, version: &str| {
            write(
                dir.join("OpenBF.app/Contents/MacOS/openbf-launcher"),
                version,
            );
            write(dir.join("README-FIRST.txt"), version);
            write(dir.join("openbf_data/tools/game"), version);
            write(
                dir.join("openbf_data/tools/kit-version.txt"),
                &format!("{version}\n"),
            );
            write(dir.join("openbf_data/tools/update-from.txt"), "o/r\n");
        };
        let here = root.join("OpenBF");
        kit(&here, "old");
        write(here.join("openbf_data/tools/only-old"), "x");
        write(here.join("openbf"), "built game");
        write(here.join("openbf.pak"), "built data");
        write(here.join("openbf_data/profiles.ron"), "mine");
        write(here.join("openbf_data/gc_saves/a.ron"), "save");

        let new = root.join("new");
        kit(&new.join("OpenBF"), "new");
        let zip = here.join("openbf_data").join(WORK_DIR).join("kit.zip");
        std::fs::create_dir_all(zip.parent().unwrap()).unwrap();
        let ok = Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(new.join("OpenBF"))
            .arg(&zip)
            .status()
            .unwrap();
        assert!(ok.success());

        let paths = LauncherPaths::from_exe(
            &here.join("OpenBF.app/Contents/MacOS/openbf-launcher"),
            None,
        );
        assert_eq!(
            kit_info(&paths),
            Some(KitInfo {
                repo: "o/r".into(),
                version: "old".into()
            })
        );
        let running = here.join("OpenBF.app/Contents/MacOS/openbf-launcher");
        assert!(install(&paths, &zip, "wrong", &running).is_err());
        assert_eq!(kit_info(&paths).unwrap().version, "old", "nothing moved");

        let launcher = install(&paths, &zip, "new", &running).unwrap();
        assert_eq!(launcher, here.join("OpenBF.app"));
        let read = |p: &str| std::fs::read_to_string(here.join(p)).unwrap();
        assert_eq!(read("OpenBF.app/Contents/MacOS/openbf-launcher"), "new");
        assert_eq!(read("README-FIRST.txt"), "new");
        assert_eq!(read("openbf_data/tools/game"), "new");
        assert!(!here.join("openbf_data/tools/only-old").exists());
        assert_eq!(read("openbf"), "built game");
        assert_eq!(read("openbf.pak"), "built data");
        assert_eq!(read("openbf_data/profiles.ron"), "mine");
        assert_eq!(read("openbf_data/gc_saves/a.ron"), "save");
        assert_eq!(kit_info(&paths).unwrap().version, "new");
        assert!(!here.join("openbf_data").join(WORK_DIR).exists());
        assert!(here.join("openbf_data").join(ASIDE_DIR).exists());
        tidy(&paths);
        assert!(!here.join("openbf_data").join(ASIDE_DIR).exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
