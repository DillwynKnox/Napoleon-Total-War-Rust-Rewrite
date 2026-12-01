//! Where the original game is installed, and where it keeps its user files, on each platform.
//!
//! One place for these lookups: the game, the examples and the install tests all call it, so a
//! platform or Steam-library rule is written once.
//!
//! * **Windows:** the Steam folders `C:\Program Files (x86)\Steam` and `C:\Program Files\Steam`,
//!   plus every library listed in their `steamapps\libraryfolders.vdf`. The original's user folder
//!   is `%APPDATA%\The Creative Assembly\Napoleon`.
//! * **Linux:** the game is the Windows build run through Proton. The Steam roots searched are
//!   `$XDG_DATA_HOME/Steam` (`~/.local/share/Steam`), `~/.steam/steam`, `~/.steam/root`, the
//!   Flatpak and Snap Steam folders, plus every library their `libraryfolders.vdf` lists. The
//!   original's user folder is inside the game's Proton prefix
//!   (`<library>/steamapps/compatdata/<app id>/pfx/drive_c/users/steamuser/AppData/Roaming`),
//!   unless `APPDATA` is set (running under plain Wine).
//! * **macOS:** `~/Library/Application Support/Steam` and the libraries it lists, searched like
//!   the Linux roots.
//!
//! The environment overrides, each lookup preferring its own variable:
//!
//! | Lookup | 1st | 2nd | 3rd |
//! |---|---|---|---|
//! | [`data_dir`] | `$NTW_DATA_DIR` | `$NAPOLEON_INSTALL_DIR/data` | the Steam search's `data` |
//! | [`install_dir`] | `$NAPOLEON_INSTALL_DIR` | the parent of `$NTW_DATA_DIR` | the Steam search |
//! | [`original_user_dir`] | `$NAPOLEON_ORIGINAL_USER_DIR` | `%APPDATA%\...` | the Proton prefix |
//!
//! When the search finds nothing, the platform's default Steam location is used (which may not
//! exist; readers report the missing files) and a warning says so once.
//!
//! Everything here only reads.

use std::path::{Path, PathBuf};

/// The environment variable naming the original's `data` folder (used by the tests and examples).
pub const DATA_DIR_ENV: &str = "NTW_DATA_DIR";
/// The environment variable naming the original's install folder (the one holding `data`).
pub const INSTALL_DIR_ENV: &str = "NAPOLEON_INSTALL_DIR";
/// The environment variable naming the original's user folder (`...\The Creative Assembly\Napoleon`).
pub const ORIGINAL_USER_DIR_ENV: &str = "NAPOLEON_ORIGINAL_USER_DIR";

/// The install's folder name under `steamapps/common`.
pub const STEAM_FOLDER: &str = "Napoleon Total War";
/// Napoleon: Total War's Steam app id (the Proton prefix is `steamapps/compatdata/<id>`).
pub const STEAM_APP_ID: u32 = 34030;
/// The default Windows install, used when no Steam library holds the game.
pub const WINDOWS_DEFAULT_INSTALL_DIR: &str = r"C:\Program Files (x86)\Steam\steamapps\common\Napoleon Total War";

/// The environment overrides, read on each call (cheap); only the Steam search is cached.
struct Overrides {
    install: Option<PathBuf>,
    data: Option<PathBuf>,
}

impl Overrides {
    fn from_env() -> Self {
        Self { install: env_path(INSTALL_DIR_ENV), data: env_path(DATA_DIR_ENV) }
    }

    /// `$NAPOLEON_INSTALL_DIR`, else the parent of `$NTW_DATA_DIR`, else the Steam search.
    fn install_dir(&self, found: impl FnOnce() -> PathBuf) -> PathBuf {
        if let Some(dir) = &self.install {
            return dir.clone();
        }
        match self.data.as_deref().and_then(Path::parent) {
            Some(parent) => parent.to_path_buf(),
            None => found(),
        }
    }

    /// `$NTW_DATA_DIR` (the more specific variable wins), else `$NAPOLEON_INSTALL_DIR/data`, else
    /// `data` in the Steam search's install.
    fn data_dir(&self, found: impl FnOnce() -> PathBuf) -> PathBuf {
        match (&self.data, &self.install) {
            (Some(data), _) => data.clone(),
            (None, Some(install)) => install.join("data"),
            (None, None) => found().join("data"),
        }
    }
}

/// The original's install folder: `$NAPOLEON_INSTALL_DIR` if set, else the parent of
/// `$NTW_DATA_DIR` if set, else the first Steam library holding the game, else the platform's
/// default Steam location (which may not exist; readers report the missing files).
pub fn install_dir() -> PathBuf {
    Overrides::from_env().install_dir(found_install_dir)
}

/// The original's `data` folder: `$NTW_DATA_DIR` if set, else `$NAPOLEON_INSTALL_DIR/data` if
/// set, else `data` in the Steam search's install. Each lookup prefers its own variable, so with
/// both set this need not be `install_dir()/data`.
pub fn data_dir() -> PathBuf {
    Overrides::from_env().data_dir(found_install_dir)
}

/// The original's user folder (saves, `scripts/preferences.script.txt`, `user.script.txt`):
/// `$NAPOLEON_ORIGINAL_USER_DIR` if set, else `%APPDATA%\The Creative Assembly\Napoleon`, else
/// (Linux) the same folder inside the game's Proton prefix. `None` when none can be named.
pub fn original_user_dir() -> Option<PathBuf> {
    user_dir_from(env_path(ORIGINAL_USER_DIR_ENV), env_path("APPDATA"), proton_prefix)
}

/// [`original_user_dir`] from its inputs: the override, `%APPDATA%`, and the Proton prefix (asked
/// only when neither is set).
fn user_dir_from(over: Option<PathBuf>, appdata: Option<PathBuf>, prefix: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    if over.is_some() {
        return over;
    }
    let roaming = appdata.or_else(|| prefix().map(|p| p.join("drive_c/users/steamuser/AppData/Roaming")))?;
    Some(roaming.join("The Creative Assembly").join("Napoleon"))
}

/// The game's Proton (Wine) prefix, `<library>/steamapps/compatdata/<app id>/pfx`, in the library
/// that holds the install (or any library if the install is elsewhere). `None` when there is none
/// (always on Windows).
pub fn proton_prefix() -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    prefix_in(&install_dir(), &steam_search().libraries)
}

/// The first existing Proton prefix: in the library holding `install`
/// (`<library>/steamapps/common/<folder>`), else in each of `libraries` in order.
fn prefix_in(install: &Path, libraries: &[PathBuf]) -> Option<PathBuf> {
    let compat = |lib: &Path| lib.join("steamapps/compatdata").join(STEAM_APP_ID.to_string()).join("pfx");
    let own_library = install.ancestors().nth(3).map(compat);
    own_library.into_iter().chain(libraries.iter().map(|l| compat(l))).find(|p| p.is_dir())
}

/// The Steam search's result, taken once per process (the Steam libraries do not move while the
/// game runs): every library, and the install found in one of them.
struct SteamSearch {
    libraries: Vec<PathBuf>,
    install: Option<PathBuf>,
}

fn steam_search() -> &'static SteamSearch {
    static SEARCH: std::sync::OnceLock<SteamSearch> = std::sync::OnceLock::new();
    SEARCH.get_or_init(|| {
        let libraries = steam_libraries(&steam_roots());
        let install = libraries
            .iter()
            .map(|lib| lib.join("steamapps").join("common").join(STEAM_FOLDER))
            .find(|dir| dir.join("data").is_dir());
        SteamSearch { libraries, install }
    })
}

/// The search's install, else the platform's default location, with a warning (once) naming
/// what was searched and the override to set.
fn found_install_dir() -> PathBuf {
    let search = steam_search();
    if let Some(dir) = &search.install {
        return dir.clone();
    }
    let dir = default_install_dir();
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        let searched = if search.libraries.is_empty() {
            if !cfg!(windows) && env_path("HOME").is_none() {
                "no Steam folder ($HOME is not set)".to_owned()
            } else {
                "no Steam folder found".to_owned()
            }
        } else {
            search.libraries.iter().map(|l| l.display().to_string()).collect::<Vec<_>>().join(", ")
        };
        log::warn!(
            "No Steam library holds {STEAM_FOLDER} (searched: {searched}); trying {}. Set {INSTALL_DIR_ENV} \
             to the install folder (or {DATA_DIR_ENV} to its data folder).",
            dir.display()
        );
    });
    dir
}

fn default_install_dir() -> PathBuf {
    if cfg!(windows) {
        return PathBuf::from(WINDOWS_DEFAULT_INSTALL_DIR);
    }
    steam_roots()
        .into_iter()
        .next()
        .map(|root| root.join("steamapps").join("common").join(STEAM_FOLDER))
        .unwrap_or_else(|| PathBuf::from(WINDOWS_DEFAULT_INSTALL_DIR))
}

/// The Steam client folders to look in, most likely first.
fn steam_roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        return vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"C:\Program Files\Steam")];
    }
    let Some(home) = env_path("HOME") else { return Vec::new() };
    let data_home = env_path("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    vec![
        data_home.join("Steam"),
        home.join(".steam/steam"),
        home.join(".steam/root"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        home.join("snap/steam/common/.local/share/Steam"),
        home.join("Library/Application Support/Steam"),
    ]
}

/// Every Steam library: each existing root and the libraries its `libraryfolders.vdf` lists,
/// without duplicates (the `~/.steam` links usually point at the same folder). Off Windows the
/// links are resolved to compare them; on Windows the paths stay as written (`canonicalize`
/// would turn them into `\\?\` verbatim paths). Runs once per process (in [`steam_search`]), so
/// its warnings are logged once.
fn steam_libraries(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut libs: Vec<PathBuf> = Vec::new();
    for root in roots.iter().filter(|r| r.is_dir()) {
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        let listed = match std::fs::read_to_string(&vdf) {
            Ok(text) => library_paths(&text),
            // A Steam folder without the list (an old or never-used client) has no extra libraries.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                log::debug!("{}: not there; no extra Steam libraries listed", vdf.display());
                Vec::new()
            }
            Err(e) => {
                log::warn!("{}: {e}; the Steam libraries it lists are not searched", vdf.display());
                Vec::new()
            }
        };
        for lib in std::iter::once(root.clone()).chain(listed) {
            let lib = if cfg!(windows) { lib } else { lib.canonicalize().unwrap_or(lib) };
            if !libs.contains(&lib) {
                libs.push(lib);
            }
        }
    }
    libs
}

/// `rel` (a relative path written with `\` or `/`, as in the original's scripts) under `base`,
/// matched the way Windows does: separators either way, letter case ignored. The exact path is
/// tried first; off Windows each component that misses is looked up in its folder's listing
/// without case. `None` if nothing matches.
pub fn find_case_insensitive(base: &Path, rel: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = rel.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").collect();
    let exact = parts.iter().fold(base.to_path_buf(), |p, c| p.join(c));
    if exact.exists() {
        return Some(exact);
    }
    if cfg!(windows) {
        return None;
    }
    let mut path = base.to_path_buf();
    for part in parts {
        let direct = path.join(part);
        path = if direct.exists() {
            direct
        } else {
            std::fs::read_dir(&path)
                .ok()?
                .filter_map(Result::ok)
                .find(|e| e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(part)))?
                .path()
        };
    }
    Some(path)
}

/// The `"path"` values of a Steam `libraryfolders.vdf` (KeyValues text; backslashes escaped).
fn library_paths(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split('"').skip(1).step_by(2);
            (parts.next()? == "path").then(|| parts.next()).flatten()
        })
        .map(|p| PathBuf::from(p.replace(r"\\", r"\")))
        .collect()
}

/// A DWORD value from a Wine registry file (`user.reg`), e.g. key
/// `Software\The Creative Assembly\Napoleon`, value `nap_unlock`. `None` if absent.
pub fn wine_reg_dword(reg_text: &str, key: &str, value: &str) -> Option<u32> {
    let escaped_key = key.replace('\\', r"\\");
    let mut in_key = false;
    for line in reg_text.lines().map(str::trim_start) {
        if let Some(section) = line.strip_prefix('[') {
            // Section lines are `[Key\\Path] <timestamp>`; Wine writes names case-preserved but
            // the registry compares key and value names without case.
            in_key = section.split(']').next().is_some_and(|k| k.eq_ignore_ascii_case(&escaped_key));
        } else if in_key {
            // Value lines are `"name"=dword:0000000a`.
            let Some((name, data)) = line.strip_prefix('"').and_then(|l| l.split_once("\"=")) else { continue };
            if name.eq_ignore_ascii_case(value) {
                return data.strip_prefix("dword:").and_then(|hex| u32::from_str_radix(hex.trim(), 16).ok());
            }
        }
    }
    None
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_library_paths() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"/home/u/.local/share/Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}\n";
        assert_eq!(library_paths(vdf), vec![PathBuf::from("/home/u/.local/share/Steam"), PathBuf::from(r"D:\SteamLibrary")]);
    }

    #[test]
    fn reads_wine_dword() {
        let reg = "WINE REGISTRY Version 2\n\n[Software\\\\Other] 1\n\"nap_unlock\"=dword:00000002\n\n[Software\\\\The Creative Assembly\\\\Napoleon] 1700000000\n#time=1\n\"nap_unlock\"=dword:00000004\n";
        assert_eq!(wine_reg_dword(reg, r"Software\The Creative Assembly\Napoleon", "nap_unlock"), Some(4));
        assert_eq!(wine_reg_dword(reg, r"Software\The Creative Assembly\Napoleon", "missing"), None);
        assert_eq!(wine_reg_dword(reg, r"Software\Nothing", "nap_unlock"), None);
        assert_eq!(wine_reg_dword(reg, r"software\the creative assembly\napoleon", "NAP_UNLOCK"), Some(4), "names without case");
    }

    /// Each lookup prefers its own variable: `NTW_DATA_DIR` for the data folder,
    /// `NAPOLEON_INSTALL_DIR` for the install; the other one is the fallback, then the search.
    #[test]
    fn install_and_data_folders_prefer_their_own_variable() {
        let found = || PathBuf::from("/steam/common/ntw");
        let p = |s: &str| Some(PathBuf::from(s));
        let both = Overrides { install: p("/a"), data: p("/b/data") };
        assert_eq!(both.install_dir(found), PathBuf::from("/a"));
        assert_eq!(both.data_dir(found), PathBuf::from("/b/data"), "NTW_DATA_DIR wins for data");
        let data_only = Overrides { install: None, data: p("/b/data") };
        assert_eq!(data_only.install_dir(found), PathBuf::from("/b"));
        assert_eq!(data_only.data_dir(found), PathBuf::from("/b/data"));
        let install_only = Overrides { install: p("/a"), data: None };
        assert_eq!(install_only.install_dir(found), PathBuf::from("/a"));
        assert_eq!(install_only.data_dir(found), PathBuf::from("/a/data"));
        let none = Overrides { install: None, data: None };
        assert_eq!(none.install_dir(found), found());
        assert_eq!(none.data_dir(found), found().join("data"));
    }

    /// A fresh, empty folder for one test.
    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ntw_install_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The path as `steam_libraries` compares it (links resolved off Windows).
    fn as_compared(p: &Path) -> PathBuf {
        if cfg!(windows) { p.to_path_buf() } else { p.canonicalize().unwrap() }
    }

    /// The roots and the libraries their `libraryfolders.vdf` lists merge in order, each library
    /// once (a root listing itself, a library listed twice or by two roots); a root that is not
    /// there adds nothing.
    #[test]
    fn steam_libraries_merge_roots_and_lists_without_duplicates() {
        let base = temp_dir("libraries");
        let (root_a, root_b, lib_c) = (base.join("a"), base.join("b"), base.join("c"));
        for dir in [&root_a, &root_b, &lib_c] {
            std::fs::create_dir_all(dir.join("steamapps")).unwrap();
        }
        let vdf = |libs: &[&Path]| {
            let mut text = String::from("\"libraryfolders\"\n{\n");
            for (i, lib) in libs.iter().enumerate() {
                let escaped = lib.display().to_string().replace('\\', r"\\");
                text += &format!("\t\"{i}\"\n\t{{\n\t\t\"path\"\t\t\"{escaped}\"\n\t}}\n");
            }
            text + "}\n"
        };
        std::fs::write(root_a.join("steamapps/libraryfolders.vdf"), vdf(&[&root_a, &lib_c, &lib_c])).unwrap();
        std::fs::write(root_b.join("steamapps/libraryfolders.vdf"), vdf(&[&lib_c, &root_a])).unwrap();
        let roots = [root_a.clone(), base.join("missing"), root_b.clone()];
        let want: Vec<PathBuf> = [&root_a, &lib_c, &root_b].iter().map(|p| as_compared(p)).collect();
        assert_eq!(steam_libraries(&roots), want);
        // `~/.steam/steam` is usually a link to the root it names: the same library.
        #[cfg(unix)]
        {
            let link = base.join("link");
            std::os::unix::fs::symlink(&root_a, &link).unwrap();
            assert_eq!(steam_libraries(&[root_a.clone(), link]), vec![as_compared(&root_a), as_compared(&lib_c)]);
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// The Proton prefix in the install's own library comes first; an install outside every
    /// library takes the first library that has one; none without a prefix.
    #[test]
    fn proton_prefix_prefers_the_install_library() {
        let base = temp_dir("prefix");
        let pfx = |lib: &Path| lib.join("steamapps/compatdata/34030/pfx");
        let (own, other, empty) = (base.join("own"), base.join("other"), base.join("empty"));
        let install = own.join("steamapps/common").join(STEAM_FOLDER);
        for dir in [pfx(&own), pfx(&other), install.clone(), empty.clone()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        assert_eq!(prefix_in(&install, &[empty.clone(), other.clone(), own.clone()]), Some(pfx(&own)));
        let elsewhere = base.join("elsewhere").join(STEAM_FOLDER);
        assert_eq!(prefix_in(&elsewhere, &[empty.clone(), other.clone(), own.clone()]), Some(pfx(&other)));
        assert_eq!(prefix_in(&elsewhere, std::slice::from_ref(&empty)), None);
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// `NAPOLEON_ORIGINAL_USER_DIR` as it is, else `The Creative Assembly/Napoleon` under
    /// `%APPDATA%`, else under the Proton prefix's Roaming folder (asked only then), else none.
    #[test]
    fn original_user_dir_precedence() {
        let p = |s: &str| Some(PathBuf::from(s));
        let no_prefix = || -> Option<PathBuf> { panic!("the prefix is not asked when an earlier source is set") };
        let napoleon = |roaming: &str| Path::new(roaming).join("The Creative Assembly").join("Napoleon");
        assert_eq!(user_dir_from(p("/own"), p("/appdata"), no_prefix), p("/own"));
        assert_eq!(user_dir_from(None, p("/appdata"), no_prefix), Some(napoleon("/appdata")));
        assert_eq!(
            user_dir_from(None, None, || p("/pfx")),
            Some(napoleon("/pfx/drive_c/users/steamuser/AppData/Roaming"))
        );
        assert_eq!(user_dir_from(None, None, || None), None);
    }

    #[test]
    fn finds_paths_with_either_separator_and_any_case() {
        let base = std::env::temp_dir().join(format!("ntw_install_case_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Sub")).unwrap();
        std::fs::write(base.join("Sub").join("MyMod.pack"), b"").unwrap();
        assert_eq!(find_case_insensitive(&base, "Sub/MyMod.pack"), Some(base.join("Sub").join("MyMod.pack")));
        assert!(find_case_insensitive(&base, r"Sub\MyMod.pack").is_some(), "backslash separators");
        if !cfg!(windows) {
            assert_eq!(find_case_insensitive(&base, r"sub\mymod.PACK"), Some(base.join("Sub").join("MyMod.pack")));
        }
        assert_eq!(find_case_insensitive(&base, "sub/other.pack"), None);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
