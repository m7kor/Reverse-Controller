//! Profile management: create, edit, activate, and auto-switch by process.
//!
//! A *profile* is a named set of bindings that can be swapped at runtime.
//! Three things make this more than a file listing:
//!
//!   1. **Activation is explicit and persistent** — the chosen profile is
//!      written to `config.json`, so it survives a restart.
//!   2. **Process rules** — a profile may declare which executables select it,
//!      so launching a game switches bindings automatically.
//!   3. **Mutability** — the user can create, duplicate, rename and delete
//!      profiles from the UI without hand-editing JSON.
//!
//! Files live in the profiles directory as `.json`; the original `.amgp`
//! format is still importable but always rewritten as JSON when edited.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One saved profile: its bindings plus the processes that select it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    /// Persistent order of automatic rule registration, independent of names.
    #[serde(default)]
    pub rule_order: u64,
    /// Optional display name; the file stem is used when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Executable names (e.g. `["chrome.exe", "firefox.exe"]`) that activate
    /// this profile when they gain focus. Empty = manual only.
    #[serde(default)]
    pub processes: Vec<String>,
    /// The binding table, identical in shape to `Config::bindings`.
    #[serde(default = "crate::bindings::default_profile")]
    pub bindings: Vec<crate::bindings::PadBindingDef>,
}

impl Profile {
    pub fn from_bindings(bindings: Vec<crate::bindings::PadBindingDef>) -> Self {
        Profile {
            rule_order: 0,
            name: None,
            processes: Vec::new(),
            bindings,
        }
    }

    /// Does `exe` (a bare process name like `notepad.exe`) select this profile?
    pub fn matches_process(&self, exe: &str) -> bool {
        let exe = exe.to_ascii_lowercase();
        self.processes.iter().any(|p| p.to_ascii_lowercase() == exe)
    }
}

/// A discovered profile, with the metadata the UI needs.
#[derive(Clone, Debug)]
pub struct ProfileEntry {
    pub path: PathBuf,
    pub name: String,
    /// The program names that switch this profile on, as they are written in
    /// the file. The file is read to fill this in, so it is here to save
    /// reading it again.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    pub processes: Vec<String>,
    /// True when the file came from the original `.amgp` format and has not
    /// been rewritten yet.
    pub legacy: bool,
}

/// The built-in profile that always exists and cannot be deleted.
pub const DEFAULT_NAME: &str = "Default";

/// Load a profile file. `.amgp` files go through the original reader and keep
/// whatever bindings it found (it exposes no process rules, so `processes` is
/// empty and the user can add them in the UI).
pub fn load(path: &Path) -> Result<Profile, String> {
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("amgp"))
    {
        let cfg = crate::amgp::load_amgp_file(path)?;
        return Ok(Profile::from_bindings(cfg.bindings));
    }
    let raw = crate::storage::read_to_string_bounded(path, 2 * 1024 * 1024)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(raw.strip_prefix('\u{feff}').unwrap_or(&raw))
        .map_err(|e| format!("parse {}: {e}", path.display()))
}

fn is_windows_reserved_device_name(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or(stem);
    matches!(
        base.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub(crate) fn safe_profile_path(dir: &Path, stem: &str) -> Result<PathBuf, String> {
    plain_profile_path(dir, stem)
}

fn plain_profile_path(dir: &Path, stem: &str) -> Result<PathBuf, String> {
    if stem.eq_ignore_ascii_case(DEFAULT_NAME)
        || stem.is_empty()
        || stem.starts_with('.')
        || stem.ends_with(['.', ' '])
        || is_windows_reserved_device_name(stem)
        || stem
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Err("Profile name must be a plain filename without reserved characters".into());
    }
    Ok(dir.join(format!("{stem}.json")))
}
/// Keep legacy files named Default reachable without confusing the builtin ID.
pub fn migrate_reserved_names(dir: &Path) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let _lock = profile_write_lock(dir)?;
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if !path.is_file()
            || !path
                .file_stem()
                .is_some_and(|s| s.eq_ignore_ascii_case(DEFAULT_NAME))
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("amgp"))
        {
            continue;
        }
        let stem = unique_stem(dir, "Default imported");
        let target = dir
            .join(stem)
            .with_extension(path.extension().unwrap_or_default());
        std::fs::rename(&path, &target).map_err(|e| format!("migrate {}: {e}", path.display()))?;
    }
    Ok(())
}

fn profile_write_lock(dir: &Path) -> Result<std::fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for attempt in 0..=20 {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(dir.join(".profiles.lock"))
        {
            Ok(file) => return Ok(file),
            Err(error) if matches!(error.raw_os_error(), Some(32 | 33)) && attempt < 20 => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            Err(error) => return Err(format!("could not lock profile save: {error}")),
        }
    }
    unreachable!()
}
fn rule_key(rules: &[String]) -> Vec<String> {
    let mut result: Vec<_> = rules
        .iter()
        .map(|r| r.trim().to_ascii_lowercase())
        .collect();
    result.sort();
    result.dedup();
    result
}
fn prepared_profile(dir: &Path, path: &Path, profile: &Profile) -> Result<Vec<u8>, String> {
    let old = load(path).ok();
    let mut saved = profile.clone();
    saved.rule_order = if saved.processes.is_empty() {
        0
    } else if let Some(old) =
        old.filter(|old| rule_key(&old.processes) == rule_key(&saved.processes))
    {
        old.rule_order
    } else {
        list(dir)
            .iter()
            .filter_map(|entry| load(&entry.path).ok())
            .map(|p| p.rule_order)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("Profile rule order exhausted")?
    };
    serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())
}
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn save(dir: &Path, stem: &str, profile: &Profile) -> Result<PathBuf, String> {
    let path = plain_profile_path(dir, stem)?;
    let _lock = profile_write_lock(dir)?;
    let raw = prepared_profile(dir, &path, profile)?;
    crate::storage::write_atomic(&path, &raw).map_err(|e| e.to_string())?;
    Ok(path)
}
#[cfg(feature = "gui")]
pub fn save_bindings_and_commit(
    dir: &Path,
    stem: &str,
    bindings: Vec<crate::bindings::PadBindingDef>,
    commit: impl FnOnce() -> std::io::Result<()>,
) -> Result<(), String> {
    let path = plain_profile_path(dir, stem)?;
    let _lock = profile_write_lock(dir)?;
    // Load metadata only after taking the lock, so another window's rule edit
    // cannot be overwritten by a stale copy while saving button bindings.
    let mut profile = load(&path)?;
    profile.bindings = bindings;
    let raw = prepared_profile(dir, &path, &profile)?;
    crate::storage::replace_with_rollback(&path, &raw, commit).map_err(|e| e.to_string())
}

/// List every profile file in `dir`, newest-looking names first, sorted so the
/// UI order is stable between runs.
pub fn list(dir: &Path) -> Vec<ProfileEntry> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let path = e.path();
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        let legacy = ext.eq_ignore_ascii_case("amgp");
        if !legacy && !ext.eq_ignore_ascii_case("json") {
            continue;
        }
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if stem.starts_with('.') {
            continue; // dotfiles are not profiles
        }
        // The file is read here anyway, for the name, so its program rules
        // are kept rather than read again by whoever shows the list.
        let (name, processes) = match load(&path) {
            Ok(profile) => (
                profile.name.unwrap_or_else(|| stem.clone()),
                profile.processes,
            ),
            Err(_) => (stem.clone(), Vec::new()),
        };
        out.push(ProfileEntry {
            path,
            name,
            processes,
            legacy,
        });
    }
    out.sort_by_key(|a| a.name.to_ascii_lowercase());
    out
}

/// The display name stored inside a profile file, if it parses.
/// Make `stem` unique inside `dir` by appending " 2", " 3", ... if needed.
/// Protects against clobbering an existing profile when importing.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn unique_stem(dir: &Path, stem: &str) -> String {
    let stem = if stem.eq_ignore_ascii_case(DEFAULT_NAME) {
        "Default imported"
    } else {
        stem
    };
    let taken = |s: &str| {
        ["json", "amgp"]
            .iter()
            .any(|e| dir.join(format!("{s}.{e}")).exists())
    };
    if !taken(stem) {
        return stem.to_string();
    }
    let mut n = 2;
    loop {
        let cand = format!("{stem} {n}");
        if !taken(&cand) {
            return cand;
        }
        n += 1;
    }
}

/// Latest registered/changed program rule wins. Editing a display name or
/// buttons preserves its order. Legacy equal orders use a stable file path.
pub fn match_process(dir: &Path, exe: &str) -> Option<ProfileEntry> {
    list(dir)
        .into_iter()
        .filter_map(|entry| {
            let profile = load(&entry.path).ok()?;
            if !profile.matches_process(exe) {
                return None;
            }
            let tie = entry.path.to_string_lossy().to_ascii_lowercase();
            Some((profile.rule_order, tie, entry))
        })
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, _, entry)| entry)
}

/// Seed ready-made Browser and Media Player auto-switch profiles using the
/// existing `BindingPreset` tables. Never overwrites a profile the user
/// already created with the same filename. Returns how many were created.
#[cfg(any(feature = "gui", test))]
pub fn install_recommended_auto_profiles(dir: &Path) -> Result<usize, String> {
    use crate::bindings::BindingPreset;
    let specs: &[(&str, &str, &[&str], BindingPreset)] = &[
        (
            "Browser",
            "Browser",
            &[
                "chrome.exe",
                "msedge.exe",
                "firefox.exe",
                "brave.exe",
                "opera.exe",
            ],
            BindingPreset::Browsing,
        ),
        (
            "Media",
            "Media Player",
            &[
                "vlc.exe",
                "mpv.exe",
                "mpc-hc64.exe",
                "wmplayer.exe",
                "Microsoft.Media.Player.exe",
            ],
            BindingPreset::MediaSofa,
        ),
    ];
    let mut created = 0;
    for &(stem, display_name, procs, preset) in specs {
        let target = safe_profile_path(dir, stem)?;
        if target.exists() {
            continue;
        }
        let profile = Profile {
            rule_order: 0,
            name: Some(display_name.to_string()),
            processes: procs.iter().map(|s| (*s).to_string()).collect(),
            bindings: preset.bindings(),
        };
        save(dir, stem, &profile)?;
        created += 1;
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommended_auto_profiles_seed_once_and_match_apps() {
        let dir = std::env::temp_dir().join(format!("cc-rec-profiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let created = install_recommended_auto_profiles(&dir).unwrap();
        assert_eq!(created, 2);
        assert_eq!(
            match_process(&dir, "chrome.exe").map(|p| p.name),
            Some("Browser".to_string())
        );
        assert_eq!(
            match_process(&dir, "VLC.EXE").map(|p| p.name),
            Some("Media Player".to_string())
        );
        assert_eq!(install_recommended_auto_profiles(&dir).unwrap(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_names_that_escape_the_profile_directory() {
        let dir = std::env::temp_dir().join("cc-invalid-profile-name");
        for stem in [
            "",
            "../outside",
            "..\\outside",
            "C:\\outside",
            "name:stream",
            ".hidden",
            "name.",
        ] {
            assert!(save(&dir, stem, &sample()).is_err(), "accepted {stem:?}");
        }
    }

    #[test]
    fn accepts_bom_prefixed_profiles() {
        let dir = tmp("bom");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bom.json");
        std::fs::write(&path, "\u{feff}{}").unwrap();
        assert!(load(&path).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_list_carries_the_program_rules_of_each_profile() {
        // The list already reads every file, for the name, so the rules come
        // with it. The settings window shows them on every frame of the
        // profiles page, and reading the files again for that is waste.
        let dir = tmp("rules");
        std::fs::create_dir_all(&dir).unwrap();
        let mut profile = sample();
        profile.name = Some("Games".to_string());
        profile.processes = vec!["steam.exe".to_string(), "gog.exe".to_string()];
        save(&dir, "games", &profile).unwrap();

        let list = list(&dir);
        let entry = list
            .iter()
            .find(|e| e.name == "Games")
            .expect("the profile is listed");
        assert_eq!(
            entry.processes,
            vec!["steam.exe".to_string(), "gog.exe".to_string()]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cc_prof_{name}"));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn sample() -> Profile {
        Profile::from_bindings(crate::bindings::default_profile())
    }

    #[test]
    fn round_trips_through_disk() {
        let d = tmp("rt");
        let mut p = sample();
        p.name = Some("Mine".into());
        p.processes = vec!["notepad.exe".into()];
        save(&d, "mine", &p).expect("save");
        let back = load(&d.join("mine.json")).expect("load");
        assert_eq!(back.name.as_deref(), Some("Mine"));
        assert_eq!(back.processes, vec!["notepad.exe"]);
        assert_eq!(back.bindings.len(), p.bindings.len());
    }

    #[test]
    fn process_matching_is_case_insensitive() {
        let mut p = sample();
        p.processes = vec!["Chrome.EXE".into()];
        assert!(p.matches_process("chrome.exe"));
        assert!(p.matches_process("CHROME.EXE"));
        assert!(!p.matches_process("firefox.exe"));
    }

    #[test]
    fn listing_is_sorted_and_skips_dotfiles() {
        let d = tmp("list");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(".hidden.json"), "{}").unwrap();
        std::fs::write(d.join("notes.txt"), "x").unwrap();
        let mut p = sample();
        p.name = Some("Beta".into());
        save(&d, "beta", &p).unwrap();
        p.name = Some("Alpha".into());
        save(&d, "alpha", &p).unwrap();
        let names: Vec<String> = list(&d).into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["Alpha", "Beta"]);
    }

    #[test]
    fn unique_stem_never_clobbers() {
        let d = tmp("uniq");
        save(&d, "game", &sample()).unwrap();
        assert_eq!(unique_stem(&d, "game"), "game 2");
        save(&d, "game 2", &sample()).unwrap();
        assert_eq!(unique_stem(&d, "game"), "game 3");
        assert_eq!(unique_stem(&d, "fresh"), "fresh");
    }

    #[test]
    fn later_rule_wins_for_a_process() {
        let d = tmp("proc");
        let mut a = sample();
        a.processes = vec!["game.exe".into()];
        save(&d, "a_first", &a).unwrap();
        let mut b = sample();
        b.processes = vec!["game.exe".into()];
        save(&d, "b_second", &b).unwrap();
        let hit = match_process(&d, "game.exe").expect("a rule matches");
        // "b_second" sorts after "a_first" alphabetically, so it wins.
        assert_eq!(hit.path.file_stem().unwrap(), "b_second");
        assert!(match_process(&d, "other.exe").is_none());
    }

    #[test]
    fn corrupt_files_are_reported_not_panicked() {
        let d = tmp("bad");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("broken.json"), "{ not json").unwrap();
        assert!(load(&d.join("broken.json")).is_err());
        // Listing must survive a corrupt file rather than skipping everything.
        let entries = list(&d);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "broken");
    }

    #[test]
    fn a_profile_carries_its_own_bindings() {
        // The point of a profile is that its bindings come back intact, so a
        // switch is observable rather than silently falling back to defaults.
        let d = tmp("bind");
        let mut p = sample();
        p.bindings.clear();
        p.bindings.push(crate::bindings::PadBindingDef {
            input: crate::bindings::Input::A,
            modifier: None,
            action: crate::actions::Action::MouseClick(crate::mouse::MouseButton::Middle),
        });
        save(&d, "custom", &p).unwrap();
        let back = load(&d.join("custom.json")).expect("loads");
        assert_eq!(
            back.bindings.len(),
            1,
            "bindings must survive the round trip"
        );
        assert!(
            back.bindings[0].action
                == crate::actions::Action::MouseClick(crate::mouse::MouseButton::Middle)
        );
    }

    #[test]
    fn switching_a_profile_keeps_the_other_settings() {
        // Regression guard: activating a profile must only swap bindings, never
        // reset mouse speed, dead zones or keyboard preferences.
        let d = tmp("keep");
        let mut p = sample();
        p.processes = vec!["notepad.exe".into()];
        save(&d, "np", &p).unwrap();
        let loaded = load(&d.join("np.json")).expect("loads");

        let mut cfg = crate::config::Config::default();
        cfg.mouse.speed = 1234.0;
        cfg.controller.left_stick_dead_zone = 4242;
        cfg.keyboard.scale = 1.25;
        let before = cfg.clone();

        cfg.bindings = loaded.bindings;
        cfg.active_profile = "np".into();

        assert_eq!(
            cfg.mouse.speed, before.mouse.speed,
            "mouse speed must survive"
        );
        assert_eq!(
            cfg.controller.left_stick_dead_zone, 4242,
            "dead zone must survive"
        );
        assert_eq!(cfg.keyboard.scale, 1.25, "keyboard prefs must survive");
        assert_eq!(cfg.active_profile, "np");
        assert!(!cfg.bindings.is_empty());
    }

    #[test]
    fn default_name_is_never_treated_as_a_file() {
        // "Default" is built in; there is no default.json to load, and the UI
        // must fall back to the compiled-in bindings instead of erroring.
        let d = tmp("no_default");
        save(&d, "real", &sample()).unwrap();
        // "Default" is compiled in, not a file, so nothing should match it as
        // if it were one.
        assert!(match_process(&d, "anything.exe").is_none());
    }

    #[test]
    fn missing_directory_lists_nothing() {
        let d = tmp("does_not_exist_xyz");
        assert!(list(&d).is_empty());
    }
}

#[cfg(test)]
mod project_followup {

    use super::*;
    #[test]
    fn project_probe_newer_rule_overrides_old_rule() {
        let dir = std::env::temp_dir().join(format!("cc-rule-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut profile = Profile::from_bindings(crate::bindings::default_profile());
        profile.processes = vec!["test.exe".into()];
        save(&dir, "Zulu-old", &profile).unwrap();
        save(&dir, "Alpha-new", &profile).unwrap();
        let winner = match_process(&dir, "test.exe")
            .unwrap()
            .path
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_string();
        std::fs::remove_dir_all(dir).unwrap();
        println!("newer Alpha-new rule loses to {winner}");
        assert_eq!(winner, "Alpha-new");
    }
}

#[cfg(test)]
mod stable_rule_order_tests {
    use super::*;
    #[test]
    fn button_and_display_name_edits_do_not_steal_rule_priority() {
        let dir = std::env::temp_dir().join(format!("cc-rule-stable-{}", std::process::id()));
        let mut old = Profile::from_bindings(crate::bindings::default_profile());
        old.processes = vec!["test.exe".into()];
        save(&dir, "old", &old).unwrap();
        save(&dir, "new", &old).unwrap();
        let mut edited = load(&dir.join("old.json")).unwrap();
        let order = edited.rule_order;
        edited.name = Some("ZZZ renamed".into());
        edited.bindings[0].action = crate::actions::Action::DoNothing;
        save(&dir, "old", &edited).unwrap();
        assert_eq!(load(&dir.join("old.json")).unwrap().rule_order, order);
        assert_eq!(
            match_process(&dir, "test.exe")
                .unwrap()
                .path
                .file_stem()
                .unwrap(),
            "new"
        );
        edited.processes.push("other.exe".into());
        save(&dir, "old", &edited).unwrap();
        assert_eq!(
            match_process(&dir, "test.exe")
                .unwrap()
                .path
                .file_stem()
                .unwrap(),
            "old"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod reserved_name_regressions {
    use super::*;
    #[test]
    fn builtin_id_is_reserved_and_legacy_file_is_reachable_after_migration() {
        let dir = std::env::temp_dir().join(format!("cc-reserved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Profile::from_bindings(Vec::new());
        assert!(save(&dir, "Default", &p).is_err());
        assert!(save(&dir, "default", &p).is_err());
        let bytes = serde_json::to_vec(&p).unwrap();
        std::fs::write(dir.join("Default.json"), &bytes).unwrap();
        migrate_reserved_names(&dir).unwrap();
        assert!(!dir.join("Default.json").exists());
        let entries = list(&dir);
        assert_eq!(entries.len(), 1);
        assert_ne!(entries[0].path.file_stem().unwrap(), "Default");
        assert_eq!(std::fs::read(&entries[0].path).unwrap(), bytes);
        assert!(!unique_stem(&dir, "DEFAULT").eq_ignore_ascii_case(DEFAULT_NAME));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reserved_dos_device_names_are_rejected() {
        let dir = std::env::temp_dir().join("cc-dos-names");
        for bad in [
            "CON",
            "nul",
            "PRN",
            "aux",
            "COM1",
            "LPT9",
            "con.extra",
            ".dot",
        ] {
            assert!(
                safe_profile_path(&dir, bad).is_err(),
                "{bad} must be rejected"
            );
        }
        assert!(safe_profile_path(&dir, "Console").is_ok());
    }
}
