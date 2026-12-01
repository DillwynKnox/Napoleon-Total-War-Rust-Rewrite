//! Shared test helpers (also included by `ntw_script`'s `campaign_ui.rs` and `real_install.rs`
//! through `#[path]`).

use std::path::PathBuf;

/// The vanilla saves (read-only evidence copies): `NTW_EVIDENCE_DIR`, else
/// `Documents/ntw-evidence/saves` in `%USERPROFILE%` (or `$HOME`). The folder may not exist; tests
/// skip then. With none of the three set there is no folder to name: a note is printed once and
/// the result is an empty path, which holds no saves.
pub fn evidence_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NTW_EVIDENCE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = ["USERPROFILE", "HOME"].iter().find_map(|v| std::env::var_os(v).filter(|v| !v.is_empty()));
    match home {
        Some(home) => PathBuf::from(home).join("Documents").join("ntw-evidence").join("saves"),
        None => {
            static NOTE: std::sync::Once = std::sync::Once::new();
            NOTE.call_once(|| eprintln!("no NTW_EVIDENCE_DIR, USERPROFILE or HOME: the evidence-save tests skip"));
            PathBuf::new()
        }
    }
}
