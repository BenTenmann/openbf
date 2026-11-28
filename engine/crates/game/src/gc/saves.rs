//! Persistent save/load for Galactic Conquest campaigns under
//! `openbf_data/gc_saves/`.

use super::GcState;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Summary entry shown in the Galactic Conquest Load menu.
#[derive(Clone, Debug)]
pub struct GcSaveSummary {
    pub slot: String,
    pub path: PathBuf,
    pub title: String,
    pub turn: u32,
    pub era_label: String,
    pub mode_label: String,
}

pub fn saves_dir() -> PathBuf {
    crate::profile::data_dir().join("gc_saves")
}

/// Sanitize a save slot name to safe filename characters.
pub fn sanitize_slot(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if cleaned.is_empty() {
        "autosave".to_owned()
    } else {
        cleaned
    }
}

pub fn save_to_dir(dir: &Path, slot: &str, state: &GcState) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let slot = sanitize_slot(slot);
    let path = dir.join(format!("{slot}.json"));
    let tmp = dir.join(format!("{slot}.json.tmp"));
    let bytes = serde_json::to_vec_pretty(state).context("serialize Galactic Conquest state")?;
    std::fs::write(&tmp, &bytes).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, &path)
        .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))?;
    Ok(path)
}

pub fn load_from_path(path: &Path) -> Result<GcState> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let mut state: GcState =
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
    state.seat_legacy();
    Ok(state)
}

pub fn list_saves_in(dir: &Path) -> Vec<GcSaveSummary> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Some(slot) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Ok(state) = load_from_path(&path) {
            out.push(GcSaveSummary {
                slot: slot.to_owned(),
                path,
                title: state.scenario().title.to_owned(),
                turn: state.turn,
                era_label: state.era.label().to_owned(),
                mode_label: state.play_mode().label().to_owned(),
            });
        }
    }
    out.sort_by(|a, b| a.slot.cmp(&b.slot));
    out
}

pub fn delete_save(path: &Path) -> Result<()> {
    if path.exists() {
        std::fs::remove_file(path).with_context(|| format!("remove {}", path.display()))?;
    }
    Ok(())
}
