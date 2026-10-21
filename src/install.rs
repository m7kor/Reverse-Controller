//! Per-machine installation, built into the program itself.
//!
//! Running the downloaded `.exe` offers to install it: after one administrator
//! prompt the app is copied to `%ProgramFiles%\Reverse Controller`, gets a
//! Start-menu shortcut and an entry in Windows "Installed apps". Running from
//! a protected folder is what makes the elevated logon task safe: a standard
//! user cannot replace the binary that starts with highest rights.
//! `--uninstall` (what that entry runs) removes it again; settings in
//! `%APPDATA%\ControllerCompanionRust` are kept. Choosing not to install is
//! remembered, so a portable copy is never nagged.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const APP_NAME: &str = "Reverse Controller";
const EXE_NAME: &str = "ReverseController.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ReverseController";
pub const PROJECT_URL: &str = "https://github.com/m7kor/Reverse-Controller";
type HKEY = *mut std::ffi::c_void;
const HKEY_CURRENT_USER: HKEY = 0x8000_0001u32 as usize as HKEY;
const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002u32 as usize as HKEY;
const KEY_ALL_ACCESS: u32 = 0xF003F;
const REG_SZ: u32 = 1;
const REG_DWORD: u32 = 4;
const RRF_RT_REG_SZ: u32 = 0x2;

#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(key: HKEY, sub: *const u16, r: u32, class: *mut u16, opt: u32, sam: u32, sec: *mut std::ffi::c_void, out: *mut HKEY, disp: *mut u32) -> i32;
    fn RegSetValueExW(key: HKEY, name: *const u16, r: u32, kind: u32, data: *const u8, len: u32) -> i32;
    fn RegCloseKey(key: HKEY) -> i32;
    fn RegDeleteTreeW(key: HKEY, sub: *const u16) -> i32;
    fn RegGetValueW(key: HKEY, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut std::ffi::c_void, len: *mut u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut std::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

const MB_YESNO: u32 = 0x4;
const MB_OK: u32 = 0x0;
const MB_ICONQUESTION: u32 = 0x20;
const MB_ICONINFORMATION: u32 = 0x40;
const MB_ICONWARNING: u32 = 0x30;
const MB_SETFOREGROUND: u32 = 0x1_0000;
const MB_RIGHT: u32 = 0x8_0000;
const MB_RTLREADING: u32 = 0x10_0000;
const IDYES: i32 = 6;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Show the user's language: the settings choice, else the Windows UI language.
fn arabic_ui() -> bool {
    let setting = crate::config::Config::load(&crate::config::default_config_path()).gui_language;
    match setting.to_ascii_lowercase().as_str() {
        "ar" => true,
        "en" => false,
        _ => crate::win32::user_ui_primary_language() == 0x01,
    }
}

fn message(en: &str, ar: &str, kind: u32) -> i32 {
    let rtl = arabic_ui();
    let (text, extra) = if rtl { (ar, MB_RIGHT | MB_RTLREADING) } else { (en, 0) };
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide(APP_NAME).as_ptr(), kind | extra | MB_SETFOREGROUND) }
}

/// `%ProgramFiles%\Reverse Controller`.
pub fn install_dir() -> Option<PathBuf> {
    std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(|d| PathBuf::from(d).join(APP_NAME))
}

/// Where the old per-user installer put the app (`%LOCALAPPDATA%\Programs`).
fn legacy_install_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs").join(APP_NAME))
}

pub fn installed_exe() -> Option<PathBuf> {
    install_dir().map(|d| d.join(EXE_NAME))
}

/// Is this executable inside the protected per-machine install folder?
///
/// The elevated logon task must never point at a user-writable location: a
/// standard user could replace that binary and inherit the task's rights.
pub fn path_is_protected(exe: &Path) -> bool {
    let Some(dir) = install_dir() else {
        return false;
    };
    if let (Ok(exe), Ok(dir)) = (exe.canonicalize(), dir.canonicalize()) {
        return exe.parent() == Some(dir.as_path());
    }
    // Paths that do not exist yet (unit tests, first install): compare them
    // as written, ignoring case like Windows does.
    let Some(parent) = exe.parent() else {
        return false;
    };
    parent.as_os_str().to_string_lossy().eq_ignore_ascii_case(&dir.as_os_str().to_string_lossy())
}

fn start_menu_shortcut() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|d| {
        PathBuf::from(d)
            .join(r"Microsoft\Windows\Start Menu\Programs")
            .join(format!("{APP_NAME}.lnk"))
    })
}

fn legacy_start_menu_shortcut() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| {
        PathBuf::from(d)
            .join(r"Microsoft\Windows\Start Menu\Programs")
            .join(format!("{APP_NAME}.lnk"))
    })
}

/// Marker meaning "the user chose to run without installing".
fn portable_marker() -> PathBuf {
    crate::config::default_config_path().with_file_name("portable.flag")
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
    }
}

/// Is this process the installed copy?
pub fn running_installed() -> bool {
    match (std::env::current_exe(), installed_exe()) {
        (Ok(me), Some(installed)) => same_file(&me, &installed),
        _ => false,
    }
}

fn installed_version() -> Option<String> {
    let mut buf = [0u16; 64];
    let mut len = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(UNINSTALL_KEY).as_ptr(),
            wide("DisplayVersion").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut len,
        )
    };
    if rc != 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// The GUIDs the shell-link interfaces are addressed by.
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

/// `CLSID_ShellLink`
const CLSID_SHELL_LINK: Guid = Guid {
    data1: 0x0002_1401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
/// `IID_IShellLinkW`
const IID_SHELL_LINK_W: Guid = Guid {
    data1: 0x0002_14F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
/// `IID_IPersistFile`
const IID_PERSIST_FILE: Guid = Guid {
    data1: 0x0000_010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

/// A BSTR that frees itself.
struct Bstr(*mut u16);

impl Bstr {
    fn new(text: &str) -> Bstr {
        // The string functions live in oleaut32, not ole32.
        #[link(name = "oleaut32")]
        extern "system" {
            fn SysAllocString(s: *const u16) -> *mut u16;
        }
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        Bstr(unsafe { SysAllocString(wide.as_ptr()) })
    }
}

impl Drop for Bstr {
    fn drop(&mut self) {
        #[link(name = "oleaut32")]
        extern "system" {
            fn SysFreeString(s: *mut u16);
        }
        unsafe { SysFreeString(self.0) }
    }
}

/// Create a Start-menu shortcut, the way the shell does it.
///
/// This is what the shell's own "create shortcut" does: an `IShellLink` is
/// given a target, a working directory, an icon and a description, and then
/// saved through `IPersistFile`. Nothing is run from a command line, so a
/// path with a space or a quote in it cannot be read as something else.
fn create_shortcut(lnk: &Path, exe: &Path) -> Result<(), String> {
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pvReserved: *mut std::ffi::c_void, dwCoInit: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            pUnkOuter: *mut std::ffi::c_void,
            dwClsContext: u32,
            riid: *const Guid,
            ppv: *mut *mut std::ffi::c_void,
        ) -> i32;
    }
    /// CLSCTX_INPROC_SERVER
    const CLSCTX_INPROC_SERVER: u32 = 1;
    /// COINIT_APARTMENTTHREADED
    const COINIT_APARTMENTTHREADED: u32 = 0x2;

    unsafe {
        // The apartment is opened for the life of this call and closed again
        // on the way out, however it turns out.
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let com = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
        if com < 0 {
            return Err(format!("could not open a COM apartment (error {com})"));
        }
        let _com = ComGuard(true);

        let mut link: *mut std::ffi::c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_SHELL_LINK_W,
            &mut link,
        );
        if hr < 0 || link.is_null() {
            return Err(format!("could not create the shortcut (error {hr})"));
        }

        let vtable = *(link as *mut *mut usize);
        // IShellLinkW: SetDescription 7, SetWorkingDirectory 9,
        // SetIconLocation 17, SetPath 20.
        type SetString = unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> i32;
        let set_description: SetString = std::mem::transmute(*vtable.add(7));
        let set_working_dir: SetString = std::mem::transmute(*vtable.add(9));
        let set_icon: SetString = std::mem::transmute(*vtable.add(17));
        let set_path: SetString = std::mem::transmute(*vtable.add(20));

        let dir = exe.parent().unwrap_or(Path::new("."));
        let description = Bstr::new("Use your game controller as a mouse and keyboard");
        let working = Bstr::new(&dir.to_string_lossy());
        let icon = Bstr::new(&format!("{},0", exe.display()));
        let target = Bstr::new(&exe.to_string_lossy());
        set_description(link, description.0);
        set_working_dir(link, working.0);
        set_icon(link, icon.0);
        set_path(link, target.0);

        // QueryInterface for IPersistFile: the vtable of the shell link does
        // not carry it.
        let mut persist: *mut std::ffi::c_void = std::ptr::null_mut();
        let hr = {
            type QueryInterface =
                unsafe extern "system" fn(*mut std::ffi::c_void, *const Guid, *mut *mut std::ffi::c_void) -> i32;
            let query: QueryInterface = std::mem::transmute(*vtable.add(0));
            query(link, &IID_PERSIST_FILE, &mut persist)
        };
        if hr < 0 || persist.is_null() {
            return Err(format!("could not reach the shortcut writer (error {hr})"));
        }
        let ptable = *(persist as *mut *mut usize);
        // IPersistFile::Save is the seventh method of the vtable. It takes
        // the file name and whether the shell should remember the change.
        type Save = unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, i32) -> i32;
        let save: Save = std::mem::transmute(*ptable.add(6));
        let path = Bstr::new(&lnk.to_string_lossy());
        let hr = save(persist, path.0, 1);
        if hr < 0 {
            return Err(format!("could not save the shortcut (error {hr})"));
        }
        Ok(())
    }
}

fn set_string(key: HKEY, name: &str, value: &str) {
    let data = wide(value);
    unsafe {
        RegSetValueExW(key, wide(name).as_ptr(), 0, REG_SZ, data.as_ptr() as *const u8, (data.len() * 2) as u32);
    }
}

fn set_dword(key: HKEY, name: &str, value: u32) {
    unsafe {
        RegSetValueExW(key, wide(name).as_ptr(), 0, REG_DWORD, &value as *const u32 as *const u8, 4);
    }
}

fn register_uninstall_entry(exe: &Path) -> Result<(), String> {
    let mut key: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(HKEY_LOCAL_MACHINE, wide(UNINSTALL_KEY).as_ptr(), 0, std::ptr::null_mut(), 0, KEY_ALL_ACCESS, std::ptr::null_mut(), &mut key, std::ptr::null_mut())
    };
    if rc != 0 {
        return Err(format!("could not register in Installed apps (error {rc})"));
    }
    let exe_s = exe.display().to_string();
    let dir = exe.parent().map(|d| d.display().to_string()).unwrap_or_default();
    let size_kb = std::fs::metadata(exe).map(|m| (m.len() / 1024) as u32).unwrap_or(0);
    set_string(key, "DisplayName", APP_NAME);
    set_string(key, "DisplayVersion", env!("CARGO_PKG_VERSION"));
    set_string(key, "Publisher", "m7kor");
    set_string(key, "DisplayIcon", &format!("{exe_s},0"));
    set_string(key, "InstallLocation", &dir);
    set_string(key, "UninstallString", &format!("\"{exe_s}\" --uninstall"));
    set_string(key, "QuietUninstallString", &format!("\"{exe_s}\" --uninstall --quiet"));
    set_string(key, "URLInfoAbout", PROJECT_URL);
    set_string(key, "HelpLink", PROJECT_URL);
    set_dword(key, "NoModify", 1);
    set_dword(key, "NoRepair", 1);
    set_dword(key, "EstimatedSize", size_kb);
    unsafe {
        RegCloseKey(key);
    }
    Ok(())
}

/// Ask a running copy to quit through its tray "Quit" command (so it
/// releases input cleanly) and wait until it has gone.
fn stop_running_copy() {
    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> *mut std::ffi::c_void;
        fn PostMessageW(hwnd: *mut std::ffi::c_void, msg: u32, w: usize, l: isize) -> i32;
    }
    let class = wide("CCRustTrayHidden");
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if hwnd.is_null() {
        return;
    }
    unsafe {
        PostMessageW(hwnd, 0x0111, 1004, 0); // WM_COMMAND, tray Quit
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && !unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }.is_null() {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(1500)); // the process exits shortly after its window
}

/// Copy this program into the protected install folder and register it.
///
/// Must run elevated: `--install`/`--uninstall` re-launch themselves through
/// UAC when they are not. Returns the installed executable.
pub fn install() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = installed_exe().ok_or("Program Files is not set")?;
    let Some(dir) = target.parent() else {
        return Err("invalid install path".into());
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    if !same_file(&me, &target) {
        stop_running_copy();
        let mut last = String::new();
        let copied = (0..20).any(|_| match std::fs::copy(&me, &target) {
            Ok(_) => true,
            Err(e) => {
                last = e.to_string();
                std::thread::sleep(Duration::from_millis(250));
                false
            }
        });
        if !copied {
            return Err(format!("could not copy the program: {last}"));
        }
    }
    if let Some(lnk) = start_menu_shortcut() {
        if let Err(error) = create_shortcut(&lnk, &target) {
            crate::platform::log_debug(&format!("[install] could not create the shortcut: {error}"));
        }
    }
    if let Err(error) = register_uninstall_entry(&target) {
        crate::platform::log_debug(&format!("[install] could not register in Installed apps: {error}"));
    }
    // Older versions turned the built-in gamepad navigation off under HKLM and
    // never put it back. The installer already runs elevated, so it can
    // clear that leftover instead of leaving it on the machine forever.
    crate::platform::remove_machine_wide_gamepad_navigation();
    cleanup_legacy_install(&me, &target);
    let _ = std::fs::remove_file(portable_marker());
    let autostart = crate::config::Config::try_load(&crate::config::default_config_path())
        .map(|config| config.autostart)
        .unwrap_or(false);
    if let Err(error) = crate::platform::sync_autostart(autostart, &target.to_string_lossy(), true) {
        crate::platform::log_debug(&format!("[install] autostart setup failed: {error}"));
    }
    crate::platform::log_debug(&format!("[install] installed to {}", target.display()));
    Ok(target)
}

/// Remove a directory tree, working around the program that runs out of it.
///
/// A running executable cannot be deleted, and the folder it lives in
/// cannot be removed either. Everything else is removed now, and what
/// Windows still holds is scheduled for the next restart — which is how
/// Windows itself deals with a file that is in use.
fn remove_dir_tree(dir: &Path) {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => return,
        Err(error) => {
            crate::platform::log_debug(&format!(
                "[install] could not remove {} right away: {error}",
                dir.display()
            ));
        }
    }
    // Remove everything in the folder that is not the program itself.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_running_program(&path) {
                continue;
            }
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    schedule_removal_on_restart(dir);
}

/// Is this the program that is running right now?
fn is_running_program(path: &Path) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    // Both sides are resolved: Windows reports the running path one way and
    // `canonicalize` another, and they are not the same string.
    match (exe.canonicalize(), path.canonicalize()) {
        (Ok(exe), Ok(path)) => exe == path,
        _ => false,
    }
}

/// Ask Windows to delete a path at the next restart.
///
/// This is the system's own way of removing something that is in use: the
/// request is recorded and carried out before the user logs on.
fn schedule_removal_on_restart(path: &Path) {
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    const MOVEFILE_DELAY_UNTIL_REBOOT: u32 = 0x0000_0004;
    let wide = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<u16>>();
    let ok = unsafe { MoveFileExW(wide.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
    if ok != 0 {
        crate::platform::log_debug(&format!(
            "[install] {} will be removed at the next restart",
            path.display()
        ));
    } else {
        crate::platform::log_debug(&format!(
            "[install] could not schedule the removal of {}",
            path.display()
        ));
    }
}

/// Remove the previous per-user install (settings are kept).
fn cleanup_legacy_install(me: &Path, target: &Path) {
    if let Some(lnk) = legacy_start_menu_shortcut() {
        let _ = std::fs::remove_file(lnk);
    }
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, wide(UNINSTALL_KEY).as_ptr());
    }
    let Some(old) = legacy_install_dir() else {
        return;
    };
    if let (Ok(old_dir), Some(Ok(new_dir))) = (old.canonicalize(), target.parent().map(|d| d.canonicalize())) {
        if old_dir == new_dir {
            return;
        }
    }
    if !old.exists() {
        return;
    }
    if me.starts_with(&old) {
        // The program is running out of that folder, so it cannot be
        // deleted until the next restart.
        remove_dir_tree(&old);
    } else if let Err(error) = std::fs::remove_dir_all(&old) {
        crate::platform::log_debug(&format!("[install] could not remove {}: {error}", old.display()));
    }
}

/// Start the installed copy of the program.
fn launch(exe: &Path) {
    if let Err(error) = crate::platform::spawn_program(exe, &[]) {
        crate::platform::log_debug(&format!("[install] could not start {}: {error}", exe.display()));
    }
}

/// At start-up: offer to install (or update) when running a downloaded copy.
/// Returns true when this process should exit because the installed copy
/// takes over.
pub fn offer_on_launch() -> bool {
    if running_installed() || portable_marker().exists() {
        return false;
    }
    let installed = installed_exe().filter(|p| p.exists());
    let version = env!("CARGO_PKG_VERSION");
    match installed {
        Some(path) if installed_version().as_deref() == Some(version) => {
            // Same version already installed: just use that copy.
            launch(&path);
            true
        }
        Some(_) => {
            let answer = message(
                &format!("Update the installed Reverse Controller to version {version}?\n\nWindows will ask for administrator approval once.\n\nYes: update and start it.\nNo: run this copy without installing."),
                &format!("تحديث Reverse Controller المثبّت إلى الإصدار {version}؟\n\nسيطلب ويندوز موافقة المسؤول مرة واحدة.\n\nنعم: تحديث وتشغيل.\nلا: تشغيل هذه النسخة بدون تثبيت."),
                MB_YESNO | MB_ICONQUESTION,
            );
            if answer == IDYES {
                elevate_install();
                true
            } else {
                false
            }
        }
        None => {
            let answer = message(
                "Install Reverse Controller for everyone on this PC?\n\nIt is copied to Program Files, added to the Start menu and to Windows Installed apps. Windows will ask for administrator approval once; after that it starts with Windows without a prompt.\n\nNo: run this copy without installing (you won't be asked again).",
                "تثبيت Reverse Controller لكل مستخدمي هذا الجهاز؟\n\nسيُنسخ إلى Program Files ويُضاف إلى قائمة ابدأ وإلى التطبيقات المثبتة. سيطلب ويندوز موافقة المسؤول مرة واحدة، ثم يعمل مع بدء تشغيل ويندوز دون طلب.\n\nلا: تشغيل هذه النسخة بدون تثبيت (ولن نسألك مرة أخرى).",
                MB_YESNO | MB_ICONQUESTION,
            );
            if answer == IDYES {
                // If approval is refused, stop here instead of asking for
                // elevation a second time on the normal start path.
                elevate_install();
                true
            } else {
                let _ = std::fs::write(portable_marker(), b"run without installing\n");
                false
            }
        }
    }
}

/// Ask Windows to run `--install` elevated; the elevated copy installs and
/// starts the installed program. Returns true when this process should exit.
fn elevate_install() -> bool {
    match crate::platform::relaunch_elevated(&["--install".to_string()]) {
        Ok(()) => true,
        Err(error) => {
            message(
                &format!("Reverse Controller was not installed: administrator approval was not granted ({error})."),
                &format!("لم يُثبَّت Reverse Controller: لم تُمنح موافقة المسؤول ({error})."),
                MB_OK | MB_ICONWARNING,
            );
            false
        }
    }
}

/// `--install`: install without asking, then start the installed copy.
pub fn install_command() {
    if !crate::platform::is_elevated() {
        if let Err(error) = crate::platform::relaunch_elevated(&["--install".to_string()]) {
            eprintln!("Could not request administrator approval: {error}");
            std::process::exit(1);
        }
        return;
    }
    match install() {
        Ok(path) => {
            println!("Installed to {}", path.display());
            launch(&path);
        }
        Err(error) => {
            eprintln!("Installation failed: {error}");
            std::process::exit(1);
        }
    }
}

/// `--uninstall [--quiet]`: what Windows "Installed apps" runs.
pub fn uninstall_command(quiet: bool) {
    if !quiet {
        let answer = message(
            "Remove Reverse Controller from this PC?\n\nWindows will ask for administrator approval once.\n\nYour settings stay in %APPDATA%\\ControllerCompanionRust in case you install it again.",
            "إزالة Reverse Controller من هذا الجهاز؟\n\nسيطلب ويندوز موافقة المسؤول مرة واحدة.\n\nستبقى إعداداتك في %APPDATA%\\ControllerCompanionRust إذا ثبّته مرة أخرى.",
            MB_YESNO | MB_ICONQUESTION,
        );
        if answer != IDYES {
            return;
        }
    }
    if !crate::platform::is_elevated() {
        let args = vec!["--uninstall".to_string(), "--quiet".to_string()];
        if let Err(error) = crate::platform::relaunch_elevated(&args) {
            if !quiet {
                message(
                    &format!("Could not remove Reverse Controller: administrator approval was not granted ({error})."),
                    &format!("تعذرت إزالة Reverse Controller: لم تُمنح موافقة المسؤول ({error})."),
                    MB_OK | MB_ICONWARNING,
                );
            }
        }
        return;
    }
    stop_running_copy();
    let _ = crate::platform::set_autostart(false, "");
    let _ = crate::platform::remove_scheduled_task();
    // The app turned off the built-in gamepad navigation while it ran; put
    // it back so the machine is left the way it was found.
    crate::platform::restore_windows_gamepad_navigation();
    // Older versions also wrote the override under HKLM and never removed
    // it; clean that leftover up as well.
    crate::platform::remove_machine_wide_gamepad_navigation();
    for shortcut in [start_menu_shortcut(), legacy_start_menu_shortcut()].into_iter().flatten() {
        let _ = std::fs::remove_file(shortcut);
    }
    unsafe {
        RegDeleteTreeW(HKEY_LOCAL_MACHINE, wide(UNINSTALL_KEY).as_ptr());
        RegDeleteTreeW(HKEY_CURRENT_USER, wide(UNINSTALL_KEY).as_ptr());
    }
    // The running program cannot delete itself: remove the folders a moment
    // after this process has exited.
    for dir in [install_dir(), legacy_install_dir()].into_iter().flatten() {
        if !dir.exists() {
            continue;
        }
        remove_dir_tree(&dir);
    }
    if !quiet {
        message("Reverse Controller was removed.", "تمت إزالة Reverse Controller.", MB_OK | MB_ICONINFORMATION);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read the target back out of a shortcut, to check it was written.
    fn shortcut_target(lnk: &Path) -> Option<String> {
        #[link(name = "ole32")]
        extern "system" {
            fn CoInitializeEx(pvReserved: *mut std::ffi::c_void, dwCoInit: u32) -> i32;
            fn CoUninitialize();
            fn CoCreateInstance(
                rclsid: *const Guid,
                pUnkOuter: *mut std::ffi::c_void,
                dwClsContext: u32,
                riid: *const Guid,
                ppv: *mut *mut std::ffi::c_void,
            ) -> i32;
        }
        const CLSCTX_INPROC_SERVER: u32 = 1;
        const COINIT_APARTMENTTHREADED: u32 = 0x2;
        unsafe {
            let com = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
            if com < 0 {
                return None;
            }
            let mut link: *mut std::ffi::c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_SHELL_LINK,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_SHELL_LINK_W,
                &mut link,
            );
            if hr < 0 || link.is_null() {
                CoUninitialize();
                return None;
            }
            // The shell link is also a file: ask for the file interface and
            // read the shortcut in.
            let mut persist: *mut std::ffi::c_void = std::ptr::null_mut();
            {
                type QueryInterface = unsafe extern "system" fn(
                    *mut std::ffi::c_void,
                    *const Guid,
                    *mut *mut std::ffi::c_void,
                ) -> i32;
                let vtable = *(link as *mut *mut usize);
                let query: QueryInterface = std::mem::transmute(*vtable.add(0));
                let hr = query(link, &IID_PERSIST_FILE, &mut persist);
                if hr < 0 || persist.is_null() {
                    CoUninitialize();
                    return None;
                }
            }
            {
                // IPersistFile::Load is the sixth method of the vtable. It
                // takes the file name and how to open it.
                type Load =
                    unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, u32) -> i32;
                let vtable = *(persist as *mut *mut usize);
                let load: Load = std::mem::transmute(*vtable.add(5));
                let path = Bstr::new(&lnk.to_string_lossy());
                let hr = load(persist, path.0, 0);
                if hr < 0 {
                    CoUninitialize();
                    return None;
                }
            }
            let vtable = *(link as *mut *mut usize);
            // IShellLinkW::GetPath is the fourth method of the vtable. The
            // third argument is where it would put the file's details; it is
            // optional, and passing a short buffer for it would be a
            // mistake.
            type GetPath = unsafe extern "system" fn(
                *mut std::ffi::c_void,
                *mut u16,
                i32,
                *mut std::ffi::c_void,
                u32,
            ) -> i32;
            let get_path: GetPath = std::mem::transmute(*vtable.add(3));
            let mut buffer = vec![0u16; 260];
            let hr = get_path(link, buffer.as_mut_ptr(), 260, std::ptr::null_mut(), 0);
            CoUninitialize();
            if hr < 0 {
                return None;
            }
            let text = String::from_utf16_lossy(&buffer);
            let end = text.find('\0').unwrap_or(text.len());
            Some(text[..end].to_string())
        }
    }

    #[test]
    fn a_shortcut_is_created_without_a_command_line() {
        // The shortcut is written through the shell's own interface, so this
        // exercises the whole thing: the link is created, given its target,
        // and saved as a file — and the target is read back out again.
        let dir = std::env::temp_dir().join(format!("cc-shortcut-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the test folder");
        let lnk = dir.join("Test.lnk");
        let target = dir.join("target.exe");
        std::fs::write(&target, b"x").expect("write the target");
        create_shortcut(&lnk, &target).expect("the shortcut is created");
        let written = std::fs::metadata(&lnk).expect("the shortcut file exists");
        assert!(written.len() > 0, "the shortcut is not empty");
        let read_back = shortcut_target(&lnk).expect("the shortcut can be read back");
        assert_eq!(
            read_back.to_lowercase(),
            target.to_string_lossy().to_lowercase(),
            "the shortcut points at the program"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_paths_are_under_program_files() {
        if let Some(exe) = installed_exe() {
            let s = exe.display().to_string();
            assert!(s.ends_with(r"Reverse Controller\ReverseController.exe"), "{s}");
            assert!(s.to_ascii_lowercase().contains("program files"), "{s}");
            let dir = install_dir().expect("install dir");
            assert!(path_is_protected(&exe));
            assert!(!path_is_protected(&dir), "the folder itself is not the executable");
        }
        assert!(portable_marker().ends_with("portable.flag"));
    }

    #[test]
    fn path_comparison_ignores_case() {
        assert!(same_file(Path::new(r"C:\Nope\A.exe"), Path::new(r"c:\nope\a.EXE")));
        assert!(!same_file(Path::new(r"C:\Nope\A.exe"), Path::new(r"C:\Nope\B.exe")));
    }

    #[test]
    fn a_folder_that_is_not_being_run_from_is_removed_at_once() {
        // The uninstaller runs out of the install folder, so that one has to
        // wait for the next restart. Anything else goes straight away.
        let dir = std::env::temp_dir().join(format!("cc-remove-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the test folder");
        std::fs::write(dir.join("file.txt"), b"x").expect("write a test file");
        std::fs::create_dir_all(dir.join("nested")).expect("create a nested folder");
        std::fs::write(dir.join("nested").join("more.txt"), b"y").expect("write a nested file");
        assert!(dir.exists());
        remove_dir_tree(&dir);
        assert!(!dir.exists(), "the folder should be gone straight away");
    }

    #[test]
    fn the_running_program_is_never_deleted_by_the_removal() {
        // The program cannot delete itself, so it has to be left for the
        // next restart instead of being taken out from under itself.
        let exe = std::env::current_exe().expect("the running program");
        assert!(is_running_program(&exe));
        assert!(!is_running_program(Path::new(r"C:\nowhere\at-all")));
    }
}
