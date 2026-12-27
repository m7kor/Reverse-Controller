//! Reverse Controller — native Rust desktop control engine.
//!
//! Steam features are removed by request. See docs/PORT_NOTES.md for the full
//! feature inventory, what is implemented, and what is best-effort.

// The Win32 FFI layer deliberately mirrors the spelling of the Windows API
// (HWND, MSG, KEYBDINPUT, ...). Renaming them would make the bindings harder to
// match against Microsoft's documentation, so this lint is off crate-wide.
#![windows_subsystem = "windows"]
#![allow(clippy::upper_case_acronyms)]

// Console output is diagnostics only. std's print macros panic when stdout or
// stderr is a closed pipe (e.g. the terminal that started the app was closed),
// and release builds abort on panic, so every module uses these versions,
// which drop the text instead.
macro_rules! println {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}
macro_rules! eprintln {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($t)*);
    }};
}
macro_rules! print {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = write!(std::io::stdout(), $($t)*);
    }};
}

mod actions;
pub mod altsnap;
pub mod amgp;
#[cfg(feature = "gui")]
pub mod arabic;
mod bindings;
#[cfg(feature = "gui")]
mod calibration;
mod com;
mod config;
mod displayconfig;
mod doctor;
mod engine;
mod file_security;
mod gamepads;
#[cfg(feature = "gui")]
mod gui;
mod install;
mod keys;
mod mouse;
mod notices;
pub mod osd;
mod platform;
pub mod predict;
mod predict_vocab;
mod profiles;
mod runtime_status;
mod snap_overlay;
pub mod sound;
mod stick;
mod storage;
mod taskscheduler;
mod tray;
#[cfg(feature = "gui")]
mod vkeyboard;
mod vknav;
mod win32;
mod window_motion;

use config::{default_config_path, Config};
use engine::Engine;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn print_usage() {
    println!(
        "Reverse Controller\n\n\
         USAGE:\n  \
         ReverseController.exe [OPTIONS]\n\n\
         OPTIONS:\n  \
         --config <path>   Path to config.json (default: per-user application data directory)\n  \
         --write-default   Write the default config file (with default bindings) and exit\n  \
         --print-default   Print the default binding table as JSON and exit\n  \
         --status          Print XInput controller status and exit\n  \
         --validate-config Validate the selected config without starting input\n  \
         --doctor          Write a troubleshooting report (also saved next to config.json)\n  \
         --import-amgp <p> Merge buttons and stick settings from an .amgp file (creates a backup)\n  \
         --convert <in> [out] Convert an .amgp profile to a native JSON profile\n  \
         --settings        Open the standalone Settings window\n  \
         --page <name>     Open Settings on a specific page\n  \
         --no-elevate      Start without requesting administrator elevation\n  \
         --elevate         Request administrator elevation via UAC and relaunch\n  \
         --allow-risky-elevated-combos Allow shell shortcuts while elevated (ignores config.json)\n  \
         --autostart       Quiet startup mode used by Windows logon entries\n  \
         --install-task    Register or update the Windows logon task and exit\n  \
         --wait-instance   Wait longer for an existing instance to release its lock\n  \
         --trace-pad       Log periodic controller diagnostics\n  \
         --inject-pad <s>  Inject synthetic pad state (lx,ly,rx,ry[,buttons])\n  \
         --install         Install per-machine to Program Files (Start menu, Installed apps) and start\n  \
         --uninstall       Remove the installed copy (settings are kept); --quiet skips prompts\n  \
         --help            Show this help\n"
    );
}

/// Raise the Windows timer resolution while the engine needs 8 ms frames.
///
/// `std::thread::sleep` otherwise rounds up to the default ~15.6 ms tick,
/// turning the intended 125 Hz input loop into ~64 Hz and making pointer
/// movement visibly steppy. Windows 10 2004+ refcounts this per process.
fn set_timer_resolution(period: u32) {
    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(uPeriod: u32) -> u32;
        fn timeEndPeriod(uPeriod: u32) -> u32;
    }
    unsafe {
        if period == 0 {
            let _ = timeEndPeriod(1);
        } else {
            let _ = timeBeginPeriod(period);
        }
    }
}

fn should_auto_elevate(
    elevated: bool,
    no_elevate: bool,
    is_cli_helper: bool,
    from_autostart: bool,
    installed: bool,
    can_elevate_same_user: bool,
) -> bool {
    !elevated
        && !no_elevate
        && !is_cli_helper
        && !from_autostart
        && installed
        && can_elevate_same_user
}

struct CliOptions {
    config_path: std::path::PathBuf,
    write_default: bool,
    print_default: bool,
    status_only: bool,
    validate_config: bool,
    doctor: bool,
    stdin_exit: bool,
    #[cfg(feature = "gui")]
    demo_kb: bool,
    #[cfg(feature = "gui")]
    demo_kb_ar: bool,
    open_standalone_settings: bool,
    #[cfg(feature = "gui")]
    settings_page: Option<String>,
    trace_pad: bool,
    no_elevate: bool,
    from_autostart: bool,
    wait_for_instance: bool,
    install_now: bool,
    uninstall_now: bool,
    inject_pad: Option<(i16, i16, i16, i16, u16)>,
}

fn parse_cli_args(args: &[String], elevated_wrong_user: bool) -> Option<CliOptions> {
    let mut config_path = default_config_path();
    let mut write_default = false;
    let mut print_default = false;
    let mut status_only = false;
    let mut validate_config = false;
    let mut doctor = false;
    let mut stdin_exit = false;
    #[cfg(feature = "gui")]
    let mut demo_kb = false;
    #[cfg(feature = "gui")]
    let mut demo_kb_ar = false;
    let mut open_standalone_settings = false;
    // Only the settings window uses the page, and it is not built without
    // the interface.
    #[cfg(feature = "gui")]
    let mut settings_page: Option<String> = None;
    let mut trace_pad = false;
    let mut no_elevate = false;
    let mut from_autostart = false;
    let mut wait_for_instance = false;
    let mut install_now = false;
    let mut no_launch = false;
    let mut uninstall_now = false;
    let mut quiet = false;
    let mut inject_pad: Option<(i16, i16, i16, i16, u16)> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_usage();
                return None;
            }
            "--write-notices" => {
                let Some(directory) = args.get(i + 1) else {
                    eprintln!("--write-notices requires a directory");
                    std::process::exit(2);
                };
                if let Err(error) = notices::write_to(std::path::Path::new(directory)) {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
                return None;
            }
            "--write-default" => write_default = true,
            "--print-default" => print_default = true,
            "--status" => status_only = true,
            "--validate-config" => validate_config = true,
            "--doctor" => doctor = true,
            "--stdin-exit" => stdin_exit = true,
            "--caret-probe" => {
                // Diagnostics: sample the caret heuristic for a few seconds.
                for _ in 0..15 {
                    println!("caret_active = {}", platform::caret_active());
                    std::thread::sleep(Duration::from_millis(200));
                }
                return None;
            }
            #[cfg(feature = "gui")]
            "--demo-kb" => demo_kb = true,
            // Diagnostics: print the raw pad state once per second so it is
            // obvious whether input is lost at XInput, the dead zone, or the
            // fullscreen/disabled gate.
            "--trace-pad" => trace_pad = true,
            // `--inject-pad <lx,ly,rx,ry[,buttons]>` replaces the real gamepad
            // with a fixed state, so the whole input pipeline can be exercised
            // without a controller attached (and so a direction regression is a
            // test failure rather than something only the user can notice).
            "--inject-pad" => {
                i += 1;
                let spec = args.get(i).cloned().unwrap_or_default();
                match parse_inject_spec(&spec) {
                    Some((lx, ly, rx, ry, buttons)) => {
                        inject_pad = Some((lx, ly, rx, ry, buttons));
                    }
                    None => {
                        eprintln!(
                            "[inject-pad] bad spec {spec:?}; expected lx,ly,rx,ry[,buttons] in -32767..32767"
                        );
                        std::process::exit(2);
                    }
                }
            }
            #[cfg(feature = "gui")]
            "--trace-keys" => vkeyboard::set_trace(true),
            #[cfg(feature = "gui")]
            "--demo-kb-ar" => {
                demo_kb = true;
                demo_kb_ar = true;
            }
            "--import-amgp" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    let amgp_path = std::path::Path::new(p);
                    match amgp::load_amgp_file_with_report(amgp_path) {
                        Ok(report) => {
                            let existing = if config_path.exists() {
                                match Config::try_load(&config_path) {
                                    Ok(cfg) => cfg,
                                    Err(e) => {
                                        eprintln!(
                                            "[main] refusing to overwrite unreadable config {}: {e}",
                                            config_path.display()
                                        );
                                        std::process::exit(1);
                                    }
                                }
                            } else {
                                Config::default()
                            };
                            if config_path.exists() {
                                let backup = config::backup_path(&config_path);
                                match std::fs::read(&config_path)
                                    .and_then(|bytes| storage::write_atomic(&backup, &bytes))
                                {
                                    Ok(()) => println!(
                                        "[main] backed up existing config to {}",
                                        backup.display()
                                    ),
                                    Err(e) => {
                                        eprintln!(
                                            "[main] failed to back up {} to {}: {e}",
                                            config_path.display(),
                                            backup.display()
                                        );
                                        std::process::exit(1);
                                    }
                                }
                            }
                            let merged = amgp::merge_amgp_import(&existing, &report);
                            if let Err(e) = merged.save(&config_path) {
                                eprintln!(
                                    "[main] failed to save imported config to {}: {e}",
                                    config_path.display()
                                );
                                std::process::exit(1);
                            } else {
                                println!(
                                    "[main] merged {} binding(s) (stick settings updated: {}) from {} into {}",
                                    report.config.bindings.len(),
                                    report.sticks.any(),
                                    amgp_path.display(),
                                    config_path.display()
                                );
                                if !report.skipped.is_empty() {
                                    println!("[main] skipped items not imported:");
                                    for item in &report.skipped {
                                        println!("  - {item}");
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            eprintln!("[main] failed to parse {}: {e}", amgp_path.display());
                            std::process::exit(1);
                        }
                    }
                } else {
                    eprintln!("[main] Usage: ReverseController.exe --import-amgp <input.amgp>");
                    std::process::exit(2);
                }
                return None;
            }
            "--convert" | "--convert-amgp" => {
                i += 1;
                if let Some(input_str) = args.get(i) {
                    let in_path = std::path::Path::new(input_str);
                    let out_path =
                        if let Some(out_str) = args.get(i + 1).filter(|s| !s.starts_with("--")) {
                            std::path::PathBuf::from(out_str)
                        } else {
                            // Default output: same name with .json in profiles folder
                            let stem = in_path.file_stem().unwrap_or_default();
                            crate::config::profiles_dir()
                                .join(format!("{}.json", stem.to_string_lossy()))
                        };
                    match amgp::convert_amgp_file(in_path, &out_path) {
                        Ok(()) => println!(
                            "[converter] Successfully converted {} -> {}",
                            in_path.display(),
                            out_path.display()
                        ),
                        Err(e) => {
                            eprintln!("[converter] Conversion error: {e}");
                            std::process::exit(1);
                        }
                    }
                } else {
                    eprintln!("[converter] Usage: ReverseController.exe --convert <input.amgp> [output.json/ccp]");
                    std::process::exit(2);
                }
                return None;
            }
            "--config" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    config_path = std::path::PathBuf::from(p);
                } else {
                    eprintln!("--config requires a file path");
                    std::process::exit(2);
                }
            }
            "--settings" => open_standalone_settings = true,
            "--page" => {
                i += 1;
                #[cfg(feature = "gui")]
                {
                    settings_page = args.get(i).cloned();
                }
            }
            "--install" => install_now = true,
            "--no-launch" => no_launch = true,
            "--allow-risky-elevated-combos" => {
                platform::set_allow_risky_elevated_combos_cli(true);
            }
            "--uninstall" => uninstall_now = true,
            "--quiet" => quiet = true,
            "--no-elevate" => no_elevate = true,
            "--wait-instance" => wait_for_instance = true,
            // Set by the Windows startup entries, so a second copy started at
            // sign-in stays quiet instead of opening Settings.
            "--autostart" => from_autostart = true,
            "--elevate" => {
                if !platform::is_elevated() {
                    println!("[main] Requesting administrator elevation via UAC...");
                    let remaining: Vec<String> =
                        args.iter().filter(|a| *a != "--elevate").cloned().collect();
                    if let Err(e) = platform::relaunch_elevated(&remaining) {
                        eprintln!("[main] Elevation request failed: {e}");
                    }
                    return None;
                }
            }
            "--install-task" => {
                if elevated_wrong_user {
                    eprintln!("[main] refusing to update logon entries while elevated under a different account than the signed-in session user");
                    return None;
                }
                if let Ok(exe) = std::env::current_exe() {
                    match platform::sync_autostart(
                        true,
                        &exe.to_string_lossy(),
                        platform::is_elevated(),
                    ) {
                        Ok(()) => println!("[main] logon entries updated"),
                        Err(e) => eprintln!("[main] Failed to update logon entries: {e}"),
                    }
                }
                return None;
            }
            other => eprintln!("[main] ignoring unknown arg: {other}"),
        }
        i += 1;
    }

    if uninstall_now {
        install::uninstall_command(quiet);
        return None;
    }
    if install_now {
        install::install_command(no_launch);
        return None;
    }

    // Automatic Administrator elevation: if not elevated, relaunch elevated via UAC immediately!
    if validate_config {
        match Config::try_load(&config_path) {
            Ok(_) => println!("Configuration is valid: {}", config_path.display()),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2);
            }
        }
        return None;
    }
    if doctor {
        let report = doctor::run(&config_path);
        print!("{}", report.text);
        match doctor::save(&config_path, &report.text) {
            Ok(path) => println!("\nReport saved to {}", path.display()),
            Err(error) => eprintln!("\nCould not save the report: {error}"),
        }
        std::process::exit(if report.problems == 0 { 0 } else { 1 });
    }

    Some(CliOptions {
        config_path,
        write_default,
        print_default,
        status_only,
        validate_config,
        doctor,
        stdin_exit,
        #[cfg(feature = "gui")]
        demo_kb,
        #[cfg(feature = "gui")]
        demo_kb_ar,
        open_standalone_settings,
        #[cfg(feature = "gui")]
        settings_page,
        trace_pad,
        no_elevate,
        from_autostart,
        wait_for_instance,
        install_now,
        uninstall_now,
        inject_pad,
    })
}

fn main() {
    // Restrict dynamic DLL loading to System32 so a planted DLL next to a
    // portable executable (e.g. in Downloads) cannot be loaded as administrator.
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetDefaultDllDirectories(directory_flags: u32) -> i32;
        }
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    // Before anything can create a window: the window-management code needs
    // the cursor position and the window rectangles to be in the same units.
    platform::set_dpi_awareness();
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("[PANIC] {info}");
        platform::log_debug(&msg);
        eprintln!("{msg}");
        // Release builds abort right after this hook; let go of anything the
        // app was holding so no key or button stays stuck system-wide.
        platform::release_stuck_input();
        altsnap::restore_modified_windows();
        if platform::navigation_changed_here() {
            platform::restore_windows_gamepad_navigation();
        }
    }));
    platform::attach_to_interactive_desktop();
    set_timer_resolution(1);
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetConsoleWindow() -> *mut std::ffi::c_void;
            fn GetConsoleProcessList(process_list: *mut u32, count: u32) -> u32;
            fn SetErrorMode(uMode: u32) -> u32;
        }
        // SEM_FAILCRITICALERRORS (0x0001) | SEM_NOGPFAULTERRORBOX (0x0002) | SEM_NOOPENFILEERRORBOX (0x8000)
        SetErrorMode(0x0001 | 0x0002 | 0x8000);
        #[link(name = "user32")]
        extern "system" {
            fn ShowWindow(hwnd: *mut std::ffi::c_void, cmd: i32) -> i32;
        }
        let console = GetConsoleWindow();
        if !console.is_null() {
            // Hide a console created just for us, but never the terminal the
            // user launched us from: a shared console has other processes
            // attached (cmd, PowerShell, Windows Terminal).
            let mut pids = [0u32; 8];
            let attached = GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32);
            if attached == 1 {
                ShowWindow(console, 0); // SW_HIDE
            }
        }
    }
    let elevated = platform::is_elevated();
    let elevated_wrong_user = elevated && file_security::is_different_user_than_session();
    if elevated_wrong_user {
        let msg = "[main] WARNING: running elevated under a different account than the signed-in session user; skipping user-scoped config migration, saves, and autostart updates";
        platform::log_debug(msg);
        eprintln!("{msg}");
    }
    platform::log_debug(&format!(
        "[main] Starting Reverse Controller PID={} elevated={elevated}",
        std::process::id()
    ));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cli) = parse_cli_args(&args, elevated_wrong_user) else {
        return;
    };
    let CliOptions {
        mut config_path,
        write_default,
        print_default,
        status_only,
        validate_config,
        doctor,
        stdin_exit,
        #[cfg(feature = "gui")]
        demo_kb,
        #[cfg(feature = "gui")]
        demo_kb_ar,
        open_standalone_settings,
        #[cfg(feature = "gui")]
        settings_page,
        trace_pad,
        no_elevate,
        from_autostart,
        wait_for_instance,
        install_now,
        uninstall_now,
        inject_pad,
    } = cli;
    let is_cli_helper = status_only || print_default || write_default;
    // A downloaded copy started by hand offers to install itself (once; the
    // answer "no" is remembered). Asked before elevation, so the installed
    // copy belongs to the user, not to an administrator prompt.
    #[cfg(feature = "gui")]
    let demo_or_test = demo_kb || inject_pad.is_some();
    #[cfg(not(feature = "gui"))]
    let demo_or_test = inject_pad.is_some();
    if !is_cli_helper
        && !open_standalone_settings
        && !from_autostart
        && !demo_or_test
        && !elevated
        && install::offer_on_launch()
    {
        return;
    }
    if elevated_wrong_user
        && !install_now
        && !uninstall_now
        && !is_cli_helper
        && !validate_config
        && !doctor
    {
        platform::log_debug(
            "[main] refusing to run elevated under a different account than the signed-in session user",
        );
        eprintln!(
            "[main] refusing to run elevated under a different account than the signed-in session user"
        );
        install::warn_wrong_account();
        std::process::exit(1);
    }
    // Automatic Administrator elevation applies only to the protected
    // per-machine installed copy. Uninstalled portable copies run unelevated
    // unless the user explicitly passes `--elevate` or picks "Restart as
    // administrator" from the tray menu.
    if should_auto_elevate(
        elevated,
        no_elevate,
        is_cli_helper,
        from_autostart,
        install::running_installed(),
        platform::can_elevate_same_user(),
    ) {
        println!("[main] Elevating installed copy to run as Administrator...");
        if let Ok(()) = platform::relaunch_elevated(&args) {
            return;
        }
    } else if !elevated && !no_elevate && !is_cli_helper && !from_autostart {
        if install::running_installed() {
            platform::log_debug(
                "[main] skipping automatic elevation for standard (non-admin) user account",
            );
        } else {
            platform::log_debug(
                "[main] skipping automatic elevation for uninstalled portable copy",
            );
        }
    }

    // Ensure Windows built-in XAML/UWP gamepad navigation hijacking is disabled
    // so mouse control is always 100% active in Windows Settings, Start Menu, etc.

    if open_standalone_settings {
        #[cfg(feature = "gui")]
        {
            let cfg = Config::load(&config_path);
            let xinput = win32::XInputApi::load().unwrap_or_else(|e| {
                eprintln!("[main] XInput warning: {e}");
                std::process::exit(1);
            });
            let eng = Engine::new(xinput, cfg);
            let eng = Arc::new(Mutex::new(eng));
            gui::run_settings_standalone(eng, config_path, settings_page.as_deref());
            return;
        }
    }

    if print_default {
        let cfg = Config::default();
        match serde_json::to_string_pretty(&cfg) {
            Ok(text) => println!("{text}"),
            Err(error) => eprintln!("{error}"),
        }
        return;
    }

    if write_default {
        let cfg = Config::default();
        match cfg.save(&config_path) {
            Ok(_) => println!("[main] wrote default config to {}", config_path.display()),
            Err(e) => {
                eprintln!("[main] failed to write config: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if status_only {
        let config = Config::load(&config_path);
        let xinput = match win32::XInputApi::load() {
            Ok(api) => api,
            Err(error) => {
                eprintln!("[status] XInput unavailable: {error}");
                std::process::exit(1);
            }
        };
        println!(
            "configured controller slot: {}",
            config.controller.controller_index
        );
        let mut found = false;
        for idx in 0..4 {
            if xinput.get_state(idx).is_some() {
                found = true;
                println!("controller {idx}: CONNECTED");
                if let Some(battery) = xinput.battery(idx) {
                    println!(
                        "battery: type=0x{:02X} level=0x{:02X}",
                        battery.BatteryType, battery.BatteryLevel
                    );
                }
            }
        }
        if !found {
            println!("no XInput controller connected (slots 0-3)");
        }
        return;
    }

    // Probe handles are closed before retrying, and the actual owner is RAII.
    // When relaunched by "Restart as administrator", wait longer for the old
    // process to finish saving settings and releasing the lock.
    let lock_attempts = if wait_for_instance { 50 } else { 6 };
    let _instance_guard = match win32::acquire_named_instance(
        "Local\\ControllerCompanionRust_InstanceLock",
        lock_attempts,
        Duration::from_millis(100),
    ) {
        Ok(guard) => guard,
        Err(error) => {
            platform::log_debug(&format!(
                "[main] cannot establish single-instance protection: {error}"
            ));
            eprintln!("Could not check whether the application is already running: {error}");
            return;
        }
    };
    if _instance_guard.is_none() {
        eprintln!("[main] Another instance of Reverse Controller is already running. Exiting.");
        // Starting the app again by hand is a request to see it: open Settings
        // for the running copy rather than exiting silently.
        #[cfg(feature = "gui")]
        if !from_autostart {
            gui::open_settings_process(&config_path);
        }
        let _ = from_autostart;
        return;
    }
    // Keep the previous single-instance name for compatibility with older
    // releases until data migration has completed. Only the process that
    // actually owns that lock may snapshot legacy user data, so an older
    // instance cannot keep writing into the source while we migrate it.
    if !elevated_wrong_user {
        if let Err(error) = config::migrate_legacy_user_data() {
            platform::log_debug(&format!(
                "[main] user settings migration deferred; originals retained: {error}"
            ));
        }
    }
    if !args.iter().any(|arg| arg == "--config") {
        config_path = default_config_path();
    }
    // Ensure this process starts with no tracked held modifiers or mouse
    // buttons (only tracks keys/buttons owned by the current process).
    platform::release_stuck_input();

    // Never refuse to start over a damaged settings file: fall back to the
    // last good copy (or defaults) and tell the user once the OSD is up.
    let (mut config, load_outcome) = config::load_resilient(&config_path);
    let hotkey_migrated = config.migrate_legacy_hotkey();
    if hotkey_migrated {
        platform::log_debug("[main] migrated legacy Ctrl+K global hotkey to disabled (empty)");
        if !elevated_wrong_user
            && !matches!(load_outcome, config::LoadOutcome::RecoveryDeferred { .. })
        {
            let _ = config.save(&config_path);
        }
    }
    match &load_outcome {
        config::LoadOutcome::RestoredBackup { broken }
        | config::LoadOutcome::ResetToDefaults { broken } => {
            platform::log_debug(&format!(
                "[main] settings file was damaged; moved to {} ({:?})",
                broken.display(),
                load_outcome
            ));
        }
        config::LoadOutcome::RecoveryDeferred { original, error } => {
            platform::log_debug(&format!(
                "[main] settings recovery deferred; original {} preserved: {error}",
                original.display()
            ));
        }
        _ => {}
    }
    println!("[main] config: {}", config_path.display());
    println!(
        "[main] mouse speed={} accel={} wheel={} | deadzones L={} R={} | enabled={}",
        config.mouse.speed,
        config.mouse.acceleration,
        config.mouse.wheel_speed,
        config.controller.left_stick_dead_zone,
        config.controller.right_stick_dead_zone,
        config.enabled
    );

    if let Err(error) = profiles::migrate_reserved_names(&config::profiles_dir()) {
        platform::log_debug(&format!("[profiles] migration deferred: {error}"));
    }
    let xinput = match win32::XInputApi::load() {
        Ok(x) => {
            println!("[main] XInput loaded: {}", x.dll_name);
            x
        }
        Err(e) => {
            eprintln!("[main] FATAL: {e}");
            std::process::exit(1);
        }
    };
    // Initialize required libraries before changing a system preference:
    // otherwise a failed DLL load exits without running normal cleanup.
    // Visual demos and synthetic-pad checks are diagnostic runs, not
    // installation sessions. They must not change registry navigation,
    // startup tasks, or register our global AltSnap hook/hotkey.
    if !demo_or_test {
        if let Err(error) = platform::disable_windows_gamepad_navigation() {
            platform::log_debug(&format!(
                "[main] preserving Windows navigation setting: {error}"
            ));
        }
    }

    // Shared, reloadable running flag between the control thread and the engine.
    let running = Arc::new(AtomicBool::new(true));

    // Spawn minimalist native OSD / HUD overlay
    osd::spawn();
    osd::set_osd_enabled(config.osd_enabled);
    osd::set_language(&config.gui_language);
    snap_overlay::spawn();
    sound::set_sfx_enabled(config.keyboard.mechanical_sfx);
    if hotkey_migrated {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(900));
            osd::show_info(
                "⌨",
                &osd::tr("Ctrl+K shortcut cleared", "تم إيقاف اختصار Ctrl+K"),
                &osd::tr(
                    "Set a custom toggle hotkey in Advance settings",
                    "يمكنك تعيين اختصار جديد من الإعدادات المتقدمة",
                ),
            );
        });
    }
    if elevated {
        let risky = config::risky_elevated_combos(&config.bindings);
        if !risky.is_empty() {
            let summary = risky.join(", ");
            let (log_prefix, osd_en, osd_ar) = if platform::elevated_risky_combos_allowed() {
                (
                    "ALLOWED risky system shortcuts (admin policy/CLI)",
                    "Risky elevated shortcuts allowed",
                    "اختصارات النظام الحساسة مفعّلة",
                )
            } else {
                (
                    "BLOCKED risky system shortcuts",
                    "Risky elevated shortcuts blocked",
                    "تم حجب الاختصارات الحساسة",
                )
            };
            let msg = format!(
                "[main] WARNING: elevated process {log_prefix} from config.json: {summary}"
            );
            platform::log_debug(&msg);
            eprintln!("{msg}");
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1200));
                osd::show_info("🛡", &osd::tr(osd_en, osd_ar), &summary);
            });
        }
    }
    match &load_outcome {
        config::LoadOutcome::RestoredBackup { .. } => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(800));
                osd::show_info(
                    "🛟",
                    &osd::tr("Settings restored", "تمت استعادة الإعدادات"),
                    &osd::tr(
                        "The settings file was damaged; the last good copy is in use",
                        "كان ملف الإعدادات تالفاً؛ يجري استخدام آخر نسخة سليمة",
                    ),
                );
            });
        }
        config::LoadOutcome::ResetToDefaults { .. } => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(800));
                osd::show_info(
                    "🛟",
                    &osd::tr("Settings reset", "تمت إعادة تعيين الإعدادات"),
                    &osd::tr(
                        "The settings file was damaged; defaults are in use",
                        "كان ملف الإعدادات تالفاً؛ يجري استخدام الإعدادات الافتراضية",
                    ),
                );
            });
        }
        config::LoadOutcome::RecoveryDeferred { .. } => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(800));
                osd::show_info(
                    "🛟",
                    &osd::tr("Settings recovery deferred", "تعذّر استرداد الإعدادات"),
                    &osd::tr(
                        "Original file kept untouched; using settings in memory",
                        "احتُفظ بالملف الأصلي دون تغيير؛ الإعدادات الحالية في الذاكرة فقط",
                    ),
                );
            });
        }
        _ => {}
    }

    #[cfg(feature = "gui")]
    predict::init_learning(predict::memory_path_for(&config_path));
    let mut engine = Engine::new(xinput, config);
    engine.set_trace_pad(trace_pad);
    if let Some((lx, ly, rx, ry, buttons)) = inject_pad {
        engine.set_enabled(true);
        engine.set_injected_gamepad(Some(win32::XINPUT_GAMEPAD {
            wButtons: buttons,
            bLeftTrigger: 0,
            bRightTrigger: 0,
            sThumbLX: lx,
            sThumbLY: ly,
            sThumbRX: rx,
            sThumbRY: ry,
        }));
        eprintln!(
            "[inject-pad] L=({lx},{ly}) R=({rx},{ry}) buttons=0x{buttons:04X} — no controller needed"
        );
    }
    let engine = Arc::new(Mutex::new(engine));

    // --- On-screen virtual keyboard overlay (gui feature) ---
    #[cfg(feature = "gui")]
    let (vk_flag, vk_join): (Option<Arc<AtomicBool>>, Option<std::thread::JoinHandle<()>>) = {
        let vk_nav = Arc::new(Mutex::new(crate::vknav::VkNav::default()));
        if let Ok(mut e) = engine.lock() {
            e.set_vk_nav(vk_nav.clone());
        }
        // `--demo-kb` forces a deterministic English keyboard for screenshots.
        let mut prefs = engine
            .lock()
            .map(|e| e.config().keyboard.clone())
            .unwrap_or_default();
        if demo_kb {
            prefs.start_arabic = demo_kb_ar;
        }
        let (f, h) = vkeyboard::spawn(vk_nav, prefs, demo_kb, demo_kb, running.clone());
        (Some(f), Some(h))
    };
    #[cfg(not(feature = "gui"))]
    let (vk_flag, _vk_join): (Option<Arc<AtomicBool>>, Option<std::thread::JoinHandle<()>>) =
        (None, None);
    #[cfg(feature = "gui")]
    let mut text_watcher_join: Option<std::thread::JoinHandle<()>> = None;
    #[cfg(feature = "gui")]
    if let Some(f) = vk_flag.clone() {
        if let Ok(mut e) = engine.lock() {
            e.set_vk_handle(f.clone());
        }
        if !demo_kb {
            text_watcher_join = Some(spawn_text_click_watcher(
                f.clone(),
                running.clone(),
                engine.clone(),
            ));
        }
    }

    // Spawn native AltSnap mouse window manipulation hook
    if !demo_or_test {
        let as_running = running.clone();
        let cfg = {
            // A poisoned lock still holds the settings; recovering from it is
            // better than refusing to start.
            let e = engine.lock().unwrap_or_else(|e| e.into_inner());
            altsnap::set_desktop_active(e.is_enabled() && !e.fullscreen_paused());
            Arc::new(Mutex::new(e.config().clone()))
        };
        altsnap::start_mouse_hook(as_running, cfg);
    }

    // --- System-wide hotkey: toggle input remapping on/off ---
    // Re-registered by the config watcher whenever Settings changes it.
    if !demo_or_test {
        spawn_hotkey_listener(engine.clone(), running.clone());
    }

    let heartbeat = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let engine_thread = spawn_engine_loop(engine.clone(), running.clone(), heartbeat.clone());
    spawn_watchdog(running.clone(), heartbeat);

    // Publish the engine's real state for the separate settings process.
    let status_thread =
        spawn_status_publisher(engine.clone(), running.clone(), config_path.clone());

    // Auto-switch the active profile when a program listed in a profile's
    // process rules takes focus.
    spawn_auto_profile_switcher(engine.clone(), running.clone());

    // Auto-reload config whenever config.json is modified (e.g. by Settings UI or profile switcher)
    spawn_config_watcher(
        engine.clone(),
        config_path.clone(),
        running.clone(),
        elevated,
        demo_or_test,
        elevated_wrong_user,
    );

    // First run: open the tutorial so a new user learns the controller in a
    // minute instead of guessing.
    #[cfg(feature = "gui")]
    if load_outcome == config::LoadOutcome::Fresh && !demo_kb {
        gui::open_settings_on(&config_path, Some("tutorial"));
    }

    // Reclaim cold startup memory pages so background memory footprint drops immediately
    crate::platform::trim_working_set();

    println!("[main] engine running. Connect an Xbox controller (slots 0-3).");
    println!("[main] tray icon active; right-click for menu. Press Enter (or Quit) to exit.");

    // Optional: Enter or EOF on stdin quits when explicitly requested via --stdin-exit.
    if stdin_exit {
        let run_stdin = running.clone();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            run_stdin.store(false, Ordering::Relaxed);
        });
    }

    // Tray on its own thread with its own message loop.
    let tray_engine = engine.clone();
    let tray_running = running.clone();
    let tray_config_path = config_path.clone();
    let tray_vk = vk_flag.clone();
    let settings_path = config_path.clone();
    let open_engine = engine.clone();
    let open_settings = Box::new(move || {
        #[cfg(feature = "gui")]
        {
            gui::open_settings(open_engine.clone(), settings_path.clone());
        }
        #[cfg(not(feature = "gui"))]
        {
            let _ = &open_engine; // unused in headless mode
            platform::shell_open_file(&settings_path);
        }
    });
    let tray_thread = std::thread::spawn(move || {
        tray::run(
            tray_engine,
            tray_running,
            tray_config_path,
            open_settings,
            tray_vk,
        );
    });

    spawn_run_watch_safety_net(running.clone());

    // Wait for the running flag to drop (Quit via tray or Enter).
    while running.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    platform::log_debug("[main] running flag dropped, joining threads");
    #[cfg(feature = "gui")]
    vkeyboard::request_vkeyboard_shutdown();
    let hook_tid = altsnap::get_hook_thread_id();
    if hook_tid != 0 {
        unsafe {
            #[link(name = "user32")]
            extern "system" {
                fn PostThreadMessageW(idThread: u32, msg: u32, wParam: usize, lParam: isize)
                    -> i32;
            }
            PostThreadMessageW(hook_tid, 0x0012, 0, 0);
        }
    }
    predict::flush();
    let _ = tray_thread.join();
    let _ = engine_thread.join();
    let _ = status_thread.join();
    #[cfg(feature = "gui")]
    if let Some(th) = vk_join {
        let _ = th.join();
    }
    #[cfg(feature = "gui")]
    if let Some(th) = text_watcher_join {
        let _ = th.join();
    }

    // Write back only what changed at runtime (on/off, a profile chosen from
    // the controller, the keyboard position).
    if !elevated_wrong_user && !matches!(load_outcome, config::LoadOutcome::RecoveryDeferred { .. })
    {
        save_runtime_changes_on_exit(&engine, &config_path);
    }
    platform::log_debug("[main] bye");
    println!("[main] bye");
    platform::release_stuck_input();
    altsnap::restore_modified_windows();
    // Put the gamepad-navigation setting back: while the app is not running,
    // Windows should behave the way the user configured it.
    if platform::navigation_changed_here() {
        platform::restore_windows_gamepad_navigation();
    }
    set_timer_resolution(0);
    std::process::exit(0);
}

#[cfg(feature = "gui")]
fn spawn_text_click_watcher(
    f2: Arc<AtomicBool>,
    run2: Arc<AtomicBool>,
    eng2: Arc<Mutex<Engine>>,
) -> std::thread::JoinHandle<()> {
    // The overlay opens when the user clicks into a text box with the
    // controller only, and is dismissed when the user presses B or L3.
    std::thread::spawn(move || {
        // Text-box detection uses accessibility (COM) queries here,
        // away from the input thread.
        platform::com_init_thread();
        let mut opened_at: Option<Instant> = None;
        while run2.load(Ordering::Relaxed) {
            let (enabled, fullscreen_paused) = eng2
                .lock()
                .map(|e| {
                    (
                        e.config().vk_auto_show && e.config().enabled,
                        e.fullscreen_paused(),
                    )
                })
                .unwrap_or((false, false));
            if !enabled || fullscreen_paused {
                platform::discard_pending_text_click();
                opened_at = None;
                if fullscreen_paused && f2.load(Ordering::SeqCst) {
                    vkeyboard::hide_keyboard(&f2);
                }
            } else {
                // Read this first: the physical-button check below clears it
                // when a real mouse is down, and a controller click in the
                // same tick must not be lost because of it.
                let is_ctrl = platform::last_click_was_controller();
                let is_dragging = platform::is_controller_dragging();
                let lbutton_down = platform::is_controller_lbutton_down();

                let is_vis = f2.load(Ordering::SeqCst);
                if is_vis {
                    // Dismiss on physical outside click after 800ms immunity.
                    let immunity_passed = opened_at
                        .map(|t| t.elapsed() >= Duration::from_millis(800))
                        .unwrap_or(false);
                    let outside_overlay = !platform::cursor_is_inside_overlay();
                    if immunity_passed
                        && outside_overlay
                        && platform::is_physical_mouse_button_down()
                    {
                        vkeyboard::hide_keyboard(&f2);
                        opened_at = None;
                    }
                } else {
                    opened_at = None;
                }

                let immediate = platform::take_text_click();
                if should_auto_show_keyboard(
                    is_vis,
                    is_ctrl && immediate,
                    is_dragging,
                    lbutton_down,
                ) && eng2.lock().is_ok_and(|e| {
                    e.config().enabled && e.config().vk_auto_show && !e.fullscreen_paused()
                }) {
                    crate::platform::log_debug(
                        "[main] Text click detected -> surfacing virtual keyboard",
                    );
                    vkeyboard::show_keyboard(&f2);
                    opened_at = Some(Instant::now());
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        platform::com_uninit_thread();
    })
}

fn spawn_engine_loop(
    eng: Arc<Mutex<Engine>>,
    run: Arc<AtomicBool>,
    beat: Arc<std::sync::atomic::AtomicU64>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        platform::attach_thread_to_desktop();
        let target = Duration::from_micros(8_000); // 125 Hz
        let mut last = Instant::now();
        while run.load(Ordering::Relaxed) {
            beat.store((steady_seconds() * 1000.0) as u64, Ordering::Relaxed);
            let start = Instant::now();
            let elapsed = start.duration_since(last).as_secs_f64();
            last = start;
            let steady = steady_seconds();
            let is_connected = if let Ok(mut e) = eng.lock() {
                e.update(steady, elapsed.min(0.1));
                e.connected_cached()
            } else {
                false
            };
            let spent = start.elapsed();
            let sleep_target = if is_connected {
                target
            } else {
                Duration::from_millis(40)
            };
            if spent < sleep_target {
                std::thread::sleep(sleep_target - spent);
            }
        }
        if let Ok(mut e) = eng.lock() {
            e.shutdown();
        }
    })
}

fn spawn_watchdog(watch_running: Arc<AtomicBool>, heartbeat: Arc<std::sync::atomic::AtomicU64>) {
    std::thread::Builder::new()
        .name("cc-input-watchdog".into())
        .spawn(move || {
            let mut stalled = false;
            let mut last_emergency_release = Instant::now() - Duration::from_secs(10);
            while watch_running.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                keys::retry_pending_key_releases();
                mouse::retry_pending_button_releases();
                win32::retry_pending_tap_releases();
                let last = heartbeat.load(Ordering::Relaxed);
                let now = (steady_seconds() * 1000.0) as u64;
                let silent_ms = now.saturating_sub(last);
                if last != 0 && silent_ms > 2000 {
                    if !stalled {
                        stalled = true;
                        platform::log_debug(&format!(
                            "[watchdog] input loop silent for {silent_ms} ms; releasing held input"
                        ));
                    }
                    if last_emergency_release.elapsed() >= Duration::from_secs(2) {
                        platform::release_stuck_input();
                        last_emergency_release = Instant::now();
                    }
                } else if stalled {
                    stalled = false;
                    platform::log_debug("[watchdog] input loop recovered");
                }
            }
        })
        .ok();
}

fn spawn_run_watch_safety_net(run_watch: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        while run_watch.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
        platform::log_debug("[main] run_watch detected running=false, waiting for clean shutdown");
        std::thread::sleep(Duration::from_millis(3500));
        platform::log_debug("[main] run_watch safety net timeout expired, exiting");
        platform::release_stuck_input();
        altsnap::restore_modified_windows();
        if platform::navigation_changed_here() {
            platform::restore_windows_gamepad_navigation();
        }
        set_timer_resolution(0);
        std::process::exit(0);
    });
}

fn spawn_hotkey_listener(engine: Arc<Mutex<Engine>>, running: Arc<AtomicBool>) {
    let hotkey = engine
        .lock()
        .map(|e| e.config().toggle_hotkey.clone())
        .unwrap_or_default();
    platform::set_hotkey(crate::config::parse_hotkey(&hotkey));
    std::thread::spawn(move || {
        while running.load(Ordering::Relaxed) {
            if platform::take_hotkey() {
                let now = engine
                    .lock()
                    .map(|mut e| e.toggle_enabled())
                    .unwrap_or(false);
                println!("[main] hotkey -> input {}", if now { "ON" } else { "OFF" });
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    });
}

fn spawn_status_publisher(
    status_engine: Arc<Mutex<Engine>>,
    status_running: Arc<AtomicBool>,
    config_path: std::path::PathBuf,
) -> std::thread::JoinHandle<()> {
    let status_path = runtime_status::path_for_config(&config_path);
    std::thread::spawn(move || {
        let mut publish_failed = false;
        let mut last: Option<(runtime_status::RuntimeStatus, Instant)> = None;
        while status_running.load(Ordering::Relaxed) {
            let current = status_engine.lock().ok().map(|engine| {
                (
                    engine.runtime_status(),
                    engine.config().gui_language.clone(),
                )
            });
            if let Some((status, gui_language)) = current {
                if runtime_status::should_publish(last.as_ref(), &status) {
                    match runtime_status::publish(&status_path, &status) {
                        Ok(()) => publish_failed = false,
                        Err(error) if !publish_failed => {
                            eprintln!("[status] publish failed: {error}");
                            publish_failed = true;
                        }
                        Err(_) => {}
                    }
                    last = Some((status.clone(), Instant::now()));
                }
                tray::refresh_status(
                    &status,
                    crate::config::gui_language_is_arabic(&gui_language),
                );
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let _ = std::fs::remove_file(status_path);
    })
}

fn spawn_auto_profile_switcher(sw_engine: Arc<Mutex<Engine>>, sw_running: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let dir = crate::config::profiles_dir();
        let own_exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        let mut cached: Option<(String, Option<crate::profiles::ProfileEntry>, Instant)> = None;
        while sw_running.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(900));
            let enabled = sw_engine
                .lock()
                .map(|e| e.config().auto_profile_switch)
                .unwrap_or(false);
            if !enabled {
                if let Ok(mut e) = sw_engine.lock() {
                    e.clear_auto_profile();
                }
                continue;
            }
            let Some(exe) = crate::platform::foreground_process_name() else {
                continue;
            };
            if own_exe.as_deref() == Some(exe.as_str()) {
                continue;
            }
            let stale = cached
                .as_ref()
                .is_none_or(|(e, _, at)| *e != exe || at.elapsed() > Duration::from_secs(10));
            if stale {
                cached = Some((
                    exe.clone(),
                    crate::profiles::match_process(&dir, &exe),
                    Instant::now(),
                ));
            }
            let Some((_, hit, _)) = &cached else { continue };
            if let Some(h) = hit {
                let stem = h
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let already_active = sw_engine
                    .lock()
                    .map(|e| e.auto_profile() == Some(stem.as_str()))
                    .unwrap_or(false);
                if already_active && !stale {
                    continue;
                }
                match crate::profiles::load(&h.path) {
                    Ok(p) => {
                        if let Ok(mut e) = sw_engine.lock() {
                            if e.auto_profile() == Some(stem.as_str())
                                && e.config().bindings == p.bindings
                            {
                                continue;
                            }
                            println!("[main] auto-switch -> '{stem}' for {exe}");
                            e.set_auto_profile(&stem, p.bindings);
                            crate::osd::show_profile(&stem);
                        }
                    }
                    Err(err) => eprintln!("[main] auto-switch to '{stem}' failed: {err}"),
                }
            } else if let Ok(mut e) = sw_engine.lock() {
                if e.auto_profile().is_some() {
                    e.clear_auto_profile();
                    let name = if e.config().active_profile.is_empty() {
                        crate::profiles::DEFAULT_NAME.to_string()
                    } else {
                        e.config().active_profile.clone()
                    };
                    println!("[main] auto-switch back to '{name}'");
                    crate::osd::show_profile(&name);
                }
            }
        }
    });
}

fn spawn_config_watcher(
    watch_engine: Arc<Mutex<Engine>>,
    watch_path: std::path::PathBuf,
    watch_running: Arc<AtomicBool>,
    watch_elevated: bool,
    watch_is_diagnostic: bool,
    elevated_wrong_user: bool,
) {
    std::thread::spawn(move || {
        let mut last_mod = std::fs::metadata(&watch_path)
            .and_then(|m| m.modified())
            .ok();
        let mut last_autostart: Option<bool> = None;
        let mut attempted_autostart: Option<bool> = None;
        let mut next_autostart_retry = Instant::now();
        let mut previous_disk = Config::try_load_sanitized(&watch_path)
            .map(|(c, _)| c)
            .unwrap_or_default();
        while watch_running.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(400));
            if let Ok(m) = std::fs::metadata(&watch_path).and_then(|m| m.modified()) {
                if Some(m) != last_mod {
                    match Config::try_load_sanitized(&watch_path) {
                        Ok((fresh, notes)) => {
                            for note in &notes {
                                platform::log_debug(&format!("[main] {note}"));
                            }
                            if let Ok(mut e) = watch_engine.lock() {
                                e.apply_disk_config(fresh.clone(), &previous_disk);
                                previous_disk = fresh;
                                let hotkey = e.config().toggle_hotkey.clone();
                                let osd_on = e.config().osd_enabled;
                                let sfx = e.config().keyboard.mechanical_sfx;
                                drop(e);
                                if !watch_is_diagnostic {
                                    platform::set_hotkey(crate::config::parse_hotkey(&hotkey));
                                }
                                osd::set_osd_enabled(osd_on);
                                sound::set_sfx_enabled(sfx);
                            }
                            last_mod = Some(m);
                            println!(
                                "[main] reloaded updated config from {}",
                                watch_path.display()
                            );
                        }
                        Err(error) => eprintln!("[main] config reload deferred: {error}"),
                    }
                }
            }
            let desired = watch_engine.lock().ok().map(|e| e.config().autostart);
            if let Some(desired) = desired.filter(|_| !watch_is_diagnostic && !elevated_wrong_user)
            {
                if attempted_autostart != Some(desired) {
                    attempted_autostart = Some(desired);
                    next_autostart_retry = Instant::now();
                }
                if last_autostart != Some(desired) && Instant::now() >= next_autostart_retry {
                    let result = std::env::current_exe()
                        .map_err(|error| error.to_string())
                        .and_then(|exe| {
                            platform::sync_autostart(
                                desired,
                                &exe.to_string_lossy(),
                                watch_elevated,
                            )
                        });
                    match result {
                        Ok(()) => last_autostart = Some(desired),
                        Err(error) => {
                            platform::log_debug(&format!(
                                "[main] autostart update deferred: {error}"
                            ));
                            next_autostart_retry = Instant::now() + Duration::from_secs(10);
                        }
                    }
                }
            }
        }
    });
}

fn save_runtime_changes_on_exit(engine: &Arc<Mutex<Engine>>, config_path: &std::path::Path) {
    if let Ok(e) = engine.lock() {
        #[cfg(feature = "gui")]
        let keyboard_position = vkeyboard::last_position();
        #[cfg(not(feature = "gui"))]
        let keyboard_position = None;
        let changes = config::RuntimeChanges {
            enabled: e.is_enabled(),
            profile: e.changed_base_profile(),
            keyboard_position,
        };
        let saved = if config_path.exists() {
            Config::try_load_sanitized(config_path).map(|(disk, notes)| {
                for note in &notes {
                    platform::log_debug(&format!("[main] {note}"));
                }
                changes.apply_to(disk)
            })
        } else {
            Ok(changes.apply_to(e.config().clone()))
        };
        match saved {
            Ok(cfg) => {
                if let Err(error) = cfg.save(config_path) {
                    platform::log_debug(&format!("[main] saving settings on exit failed: {error}"));
                }
            }
            Err(error) => {
                platform::log_debug(&format!("[main] settings left untouched on exit: {error}"))
            }
        }
    }
}

/// A monotonically increasing seconds counter for repeater/mouse timing.
fn steady_seconds() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Parse `--inject-pad lx,ly,rx,ry[,buttons]` into a synthetic gamepad state.
///
/// Axes are XInput units (0..32767, centred), buttons a bitmask. This is what
/// makes the input pipeline verifiable without a controller: the unit tests use
/// the same shape, and the flag exposes it at runtime.
fn parse_inject_spec(spec: &str) -> Option<(i16, i16, i16, i16, u16)> {
    let parts: Vec<&str> = spec.split(',').map(|s| s.trim()).collect();
    if parts.len() < 4 {
        return None;
    }
    let axis =
        |s: &str| -> Option<i16> { s.parse::<i32>().ok().map(|v| v.clamp(-32767, 32767) as i16) };
    let lx = axis(parts[0])?;
    let ly = axis(parts[1])?;
    let rx = axis(parts[2])?;
    let ry = axis(parts[3])?;
    let buttons = parts
        .get(4)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0) as u16;
    Some((lx, ly, rx, ry, buttons))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_and_non_admin_copies_do_not_auto_elevate() {
        assert!(should_auto_elevate(false, false, false, false, true, true));
        assert!(!should_auto_elevate(
            false, false, false, false, true, false
        ));
        assert!(!should_auto_elevate(
            false, false, false, false, false, true
        ));
        assert!(!should_auto_elevate(true, false, false, false, true, true));
        assert!(!should_auto_elevate(false, true, false, false, true, true));
        assert!(!should_auto_elevate(false, false, true, false, true, true));
        assert!(!should_auto_elevate(false, false, false, true, true, true));
    }

    #[test]
    fn inject_spec_parses_four_axes() {
        assert_eq!(parse_inject_spec("30000,0,0,0"), Some((30000, 0, 0, 0, 0)));
    }

    #[test]
    fn inject_spec_accepts_optional_buttons() {
        assert_eq!(
            parse_inject_spec("0,-20000,0,0,16"),
            Some((0, -20000, 0, 0, 16))
        );
    }

    #[test]
    fn inject_spec_rejects_garbage() {
        assert_eq!(parse_inject_spec("1,2"), None);
        assert_eq!(parse_inject_spec("a,b,c,d"), None);
    }

    #[test]
    fn inject_spec_clamps_out_of_range_axes() {
        let (lx, _, _, _, _) = parse_inject_spec("999999,0,0,0").expect("parsed");
        assert_eq!(lx, 32767, "must clamp to the XInput rail");
    }
}

#[cfg(feature = "gui")]
fn should_auto_show_keyboard(
    visible: bool,
    controller_text_click: bool,
    dragging: bool,
    held: bool,
) -> bool {
    !visible && controller_text_click && !dragging && !held
}
#[cfg(all(test, feature = "gui"))]
mod keyboard_auto_show_tests {
    use super::*;
    #[test]
    fn physical_mouse_never_requests_keyboard() {
        assert!(!should_auto_show_keyboard(false, false, false, false));
        assert!(should_auto_show_keyboard(false, true, false, false));
        assert!(!should_auto_show_keyboard(true, true, false, false));
        assert!(!should_auto_show_keyboard(false, true, true, false));
        assert!(!should_auto_show_keyboard(false, true, false, true));
    }
}
