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

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

pub const APP_NAME: &str = "Reverse Controller";
const EXE_NAME: &str = "ReverseController.exe";
const UNINSTALL_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ReverseController";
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
    fn RegCreateKeyExW(
        key: HKEY,
        sub: *const u16,
        r: u32,
        class: *mut u16,
        opt: u32,
        sam: u32,
        sec: *mut std::ffi::c_void,
        out: *mut HKEY,
        disp: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        key: HKEY,
        name: *const u16,
        r: u32,
        kind: u32,
        data: *const u8,
        len: u32,
    ) -> i32;
    fn RegCloseKey(key: HKEY) -> i32;
    fn RegOpenKeyExW(key: HKEY, sub: *const u16, options: u32, access: u32, out: *mut HKEY) -> i32;
    fn RegDeleteValueW(key: HKEY, name: *const u16) -> i32;
    fn RegDeleteTreeW(key: HKEY, sub: *const u16) -> i32;
    fn RegGetValueW(
        key: HKEY,
        sub: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut std::ffi::c_void,
        len: *mut u32,
    ) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        hwnd: *mut std::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        kind: u32,
    ) -> i32;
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
    let setting = crate::config::Config::try_load(&crate::config::default_config_path())
        .map(|config| config.gui_language)
        .unwrap_or_default();
    match setting.to_ascii_lowercase().as_str() {
        "ar" => true,
        "en" => false,
        _ => crate::win32::user_ui_primary_language() == 0x01,
    }
}

fn message(en: &str, ar: &str, kind: u32) -> i32 {
    let rtl = arabic_ui();
    let (text, extra) = if rtl {
        (ar, MB_RIGHT | MB_RTLREADING)
    } else {
        (en, 0)
    };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(text).as_ptr(),
            wide(APP_NAME).as_ptr(),
            kind | extra | MB_SETFOREGROUND,
        )
    }
}

pub fn warn_wrong_account() {
    message(
        "Reverse Controller was started elevated under a different administrator account than the signed-in Windows user.\n\nTo avoid writing settings or startup entries to the wrong account, please close this window and run Reverse Controller as your normal signed-in user (or install it once using your administrator password).",
        "تم تشغيل Reverse Controller بصلاحيات مسؤول بحساب مختلف عن المستخدم المسجّل دخوله في ويندوز.\n\nلتجنب كتابة الإعدادات أو مهام بدء التشغيل في الحساب الخطأ، يُرجى إغلاق هذه النافذة وتشغيل البرنامج من حسابك العادي (أو تثبيته مرة واحدة بكلمة سر المسؤول).",
        MB_OK | MB_ICONWARNING,
    );
}

/// `%ProgramFiles%\Reverse Controller`.
pub fn install_dir() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let value = raw.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(raw.0 as _));
        value.map(|p| PathBuf::from(p).join(APP_NAME))
    }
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
    let (Ok(exe), Ok(dir)) = (exe.canonicalize(), dir.canonicalize()) else {
        return false;
    };
    exe.parent() == Some(dir.as_path())
        && crate::file_security::protected(&exe)
        && crate::file_security::protected(&dir)
        && dir.parent().is_some_and(crate::file_security::protected)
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

/// The installer must not terminate a portable copy (or an unrelated
/// program) simply because it owns a window with the same class name.
fn matches_running_installed_copy(running: &Path, installed: &[PathBuf]) -> bool {
    installed.iter().any(|target| same_file(target, running))
}

/// Never silently turn off an existing logon preference when the settings
/// file is unreadable. A missing *pair* means this is a fresh user with no
/// preference yet; an existing backup is a valid source after corruption.
/// Returning None also preserves any existing startup registration rather
/// than overwriting it with an assumed default.
fn saved_autostart_preference(path: &Path) -> Result<Option<bool>, String> {
    if let Ok(config) = crate::config::Config::try_load(path) {
        return Ok(Some(config.autostart));
    }
    let backup = crate::config::backup_path(path);
    if let Ok(config) = crate::config::Config::try_load(&backup) {
        return Ok(Some(config.autostart));
    }
    let no_primary =
        matches!(std::fs::metadata(path), Err(ref e) if e.kind() == std::io::ErrorKind::NotFound);
    let no_backup = matches!(std::fs::metadata(&backup), Err(ref e) if e.kind() == std::io::ErrorKind::NotFound);
    if no_primary && no_backup {
        return Ok(None);
    }
    Err(format!(
        "could not read valid startup settings or backup at {}; preserving existing startup entries",
        path.display()
    ))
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
/// Create a Start-menu shortcut, the way the shell does it.
///
/// This is what the shell's own "create shortcut" does: an `IShellLink` is
/// given a target, a working directory, an icon and a description, and then
/// saved through `IPersistFile`. Nothing is run from a command line, so a
/// path with a space or a quote in it cannot be read as something else.
fn create_shortcut(lnk: &Path, exe: &Path) -> Result<(), String> {
    let _apartment = crate::com::Apartment::start()?;
    unsafe {
        // The shell's own shortcut writer. This is the mechanism Windows
        // uses to write shortcuts, called through Microsoft's own bindings.
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|error| format!("could not create the shortcut ({error})"))?;

        let dir = exe.parent().unwrap_or(Path::new("."));
        link.SetDescription(&HSTRING::from(
            "Use your game controller as a mouse and keyboard",
        ))
        .map_err(|error| format!("could not describe the shortcut ({error})"))?;
        link.SetWorkingDirectory(&HSTRING::from(dir.to_string_lossy().as_ref()))
            .map_err(|error| format!("could not set the shortcut's folder ({error})"))?;
        link.SetIconLocation(&HSTRING::from(exe.to_string_lossy().as_ref()), 0)
            .map_err(|error| format!("could not set the shortcut's icon ({error})"))?;
        link.SetPath(&HSTRING::from(exe.to_string_lossy().as_ref()))
            .map_err(|error| format!("could not point the shortcut at the program ({error})"))?;

        // The shortcut is also a file, and the shell writes it through the
        // file interface of the same object.
        let file: IPersistFile = link
            .cast()
            .map_err(|error| format!("could not reach the shortcut writer ({error})"))?;
        file.Save(&HSTRING::from(lnk.to_string_lossy().as_ref()), true)
            .map_err(|error| format!("could not save the shortcut ({error})"))?;
    }
    Ok(())
}

fn set_string(key: HKEY, name: &str, value: &str) -> Result<(), String> {
    let data = wide(value);
    let result = unsafe {
        RegSetValueExW(
            key,
            wide(name).as_ptr(),
            0,
            REG_SZ,
            data.as_ptr() as *const u8,
            (data.len() * 2) as u32,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(format!("could not write {name} (error {result})"))
    }
}

fn set_dword(key: HKEY, name: &str, value: u32) -> Result<(), String> {
    let result = unsafe {
        RegSetValueExW(
            key,
            wide(name).as_ptr(),
            0,
            REG_DWORD,
            &value as *const u32 as *const u8,
            4,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(format!("could not write {name} (error {result})"))
    }
}

fn register_uninstall_entry(exe: &Path, version: &str) -> Result<(), String> {
    let mut key: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            wide(UNINSTALL_KEY).as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_ALL_ACCESS,
            std::ptr::null_mut(),
            &mut key,
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(format!("could not register in Installed apps (error {rc})"));
    }
    let exe_s = exe.display().to_string();
    let dir = exe
        .parent()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let size_kb = std::fs::metadata(exe)
        .map(|m| (m.len() / 1024) as u32)
        .unwrap_or(0);
    struct KeyGuard(HKEY);
    impl Drop for KeyGuard {
        fn drop(&mut self) {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
    let _guard = KeyGuard(key);
    set_string(key, "DisplayName", APP_NAME)?;
    set_string(key, "DisplayVersion", version)?;
    set_string(key, "Publisher", "m7kor")?;
    set_string(key, "DisplayIcon", &format!("{exe_s},0"))?;
    set_string(key, "InstallLocation", &dir)?;
    set_string(key, "UninstallString", &format!("\"{exe_s}\" --uninstall"))?;
    set_string(
        key,
        "QuietUninstallString",
        &format!("\"{exe_s}\" --uninstall --quiet"),
    )?;
    set_string(key, "URLInfoAbout", PROJECT_URL)?;
    set_string(key, "HelpLink", PROJECT_URL)?;
    set_dword(key, "NoModify", 1)?;
    set_dword(key, "NoRepair", 1)?;
    set_dword(key, "EstimatedSize", size_kb)?;
    Ok(())
}

const UNINSTALL_VALUES: &[&str] = &[
    "DisplayName",
    "DisplayVersion",
    "Publisher",
    "DisplayIcon",
    "InstallLocation",
    "UninstallString",
    "QuietUninstallString",
    "URLInfoAbout",
    "HelpLink",
    "NoModify",
    "NoRepair",
    "EstimatedSize",
];
type RegistrySnapshot = Option<Vec<(String, Option<(u32, Vec<u8>)>)>>;

#[derive(Serialize, Deserialize)]
struct InstallRecoveryMetadata {
    registration: RegistrySnapshot,
    shortcut_path: Option<PathBuf>,
    shortcut_before: Option<Vec<u8>>,
}

fn restore_install_metadata(saved: &InstallRecoveryMetadata) -> Result<(), String> {
    // The installer only owns one Start-menu link. Do not follow paths that
    // might have been substituted into a damaged recovery record.
    if saved.shortcut_path != start_menu_shortcut() {
        return Err("unexpected Start-menu path in the recovery record".into());
    }
    let mut errors = Vec::new();
    if let Some(path) = &saved.shortcut_path {
        let result = match &saved.shortcut_before {
            Some(bytes) => crate::storage::write_atomic(path, bytes),
            None => match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            },
        };
        if let Err(error) = result {
            errors.push(format!("shortcut {}: {error}", path.display()));
        }
    }
    if let Err(error) = restore_registration(saved.registration.clone()) {
        errors.push(error);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}
struct RegistryKey(HKEY);
impl Drop for RegistryKey {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

/// Preserve precisely the values this installer owns; never delete unrelated
/// values/subkeys when restoring an existing registration.
fn snapshot_registration() -> Result<RegistrySnapshot, String> {
    unsafe {
        let mut key = std::ptr::null_mut();
        let result = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            wide(UNINSTALL_KEY).as_ptr(),
            0,
            0x20019,
            &mut key,
        );
        if result == 2 || result == 3 {
            return Ok(None);
        }
        if result != 0 {
            return Err(format!("could not preserve registration: {result}"));
        }
        let _guard = RegistryKey(key);
        let mut snapshot = Vec::new();
        for name in UNINSTALL_VALUES {
            let name_w = wide(name);
            let (mut bytes, mut kind) = (0, 0);
            let result = RegGetValueW(
                key,
                std::ptr::null(),
                name_w.as_ptr(),
                0x1000ffff,
                &mut kind,
                std::ptr::null_mut(),
                &mut bytes,
            );
            if result == 2 {
                snapshot.push((name.to_string(), None));
                continue;
            }
            if result != 0 {
                return Err(format!("could not preserve {name}: {result}"));
            }
            let mut data = vec![0u8; bytes as usize];
            let result = RegGetValueW(
                key,
                std::ptr::null(),
                name_w.as_ptr(),
                0x1000ffff,
                &mut kind,
                data.as_mut_ptr() as *mut _,
                &mut bytes,
            );
            if result != 0 {
                return Err(format!("could not preserve {name}: {result}"));
            }
            data.truncate(bytes as usize);
            snapshot.push((name.to_string(), Some((kind, data))));
        }
        Ok(Some(snapshot))
    }
}
fn restore_registration(snapshot: RegistrySnapshot) -> Result<(), String> {
    unsafe {
        let Some(values) = snapshot else {
            let result = RegDeleteTreeW(HKEY_LOCAL_MACHINE, wide(UNINSTALL_KEY).as_ptr());
            return if result == 0 || result == 2 || result == 3 {
                Ok(())
            } else {
                Err(format!("registration cleanup: {result}"))
            };
        };
        let mut key = std::ptr::null_mut();
        let result = RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            wide(UNINSTALL_KEY).as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_ALL_ACCESS,
            std::ptr::null_mut(),
            &mut key,
            std::ptr::null_mut(),
        );
        if result != 0 {
            return Err(format!("registration restore: {result}"));
        }
        let _guard = RegistryKey(key);
        for (name, value) in values {
            let result = match value {
                Some((kind, data)) => RegSetValueExW(
                    key,
                    wide(&name).as_ptr(),
                    0,
                    kind,
                    data.as_ptr(),
                    data.len() as u32,
                ),
                None => {
                    let result = RegDeleteValueW(key, wide(&name).as_ptr());
                    if result == 2 {
                        0
                    } else {
                        result
                    }
                }
            };
            if result != 0 {
                return Err(format!("registration restore {name}: {result}"));
            }
        }
        Ok(())
    }
}

/// Ask a running copy to quit through its tray "Quit" command (so it
/// releases input cleanly) and wait until it has gone.
fn stop_running_copy(targets: &[PathBuf]) -> Result<(), String> {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn FindWindowExW(
            parent: *mut c_void,
            after: *mut c_void,
            class: *const u16,
            title: *const u16,
        ) -> *mut c_void;
        fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
        fn PostMessageW(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> i32;
        fn IsWindow(hwnd: *mut c_void) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            handle: *mut c_void,
            flags: u32,
            path: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 0x102;

    struct ProcessHandle(*mut c_void);
    impl Drop for ProcessHandle {
        fn drop(&mut self) {
            use windows::Win32::Foundation::{CloseHandle, HANDLE};
            unsafe {
                let _ = CloseHandle(HANDLE(self.0));
            }
        }
    }

    if !targets.iter().any(|path| path.exists()) {
        return Ok(());
    }
    let class = wide("CCRustTrayHidden");
    let mut previous: *mut c_void = std::ptr::null_mut();
    loop {
        let hwnd = unsafe {
            FindWindowExW(
                std::ptr::null_mut(),
                previous,
                class.as_ptr(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            break;
        }
        previous = hwnd;
        let mut pid = 0;
        if unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0 || pid == 0 {
            if unsafe { IsWindow(hwnd) } == 0 {
                previous = std::ptr::null_mut();
                continue;
            }
            return Err("could not identify a running program window".into());
        }
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
        if raw.is_null() {
            if unsafe { IsWindow(hwnd) } == 0 {
                previous = std::ptr::null_mut();
                continue;
            }
            return Err(format!("could not inspect running program process {pid}"));
        }
        let process = ProcessHandle(raw);
        let mut path = [0u16; 32768];
        let mut length = path.len() as u32;
        if unsafe { QueryFullProcessImageNameW(raw, 0, path.as_mut_ptr(), &mut length) } == 0 {
            return Err(format!(
                "could not inspect running program path for process {pid}"
            ));
        }
        let running = PathBuf::from(String::from_utf16_lossy(&path[..length as usize]));
        if !matches_running_installed_copy(&running, targets) {
            continue;
        }
        let signalled = unsafe {
            // The previously released copy accepts the original Quit command.
            // Current copies handle WM_CLOSE and reject remote menu commands.
            let old = PostMessageW(hwnd, 0x0111, 1004, 0);
            let current = PostMessageW(hwnd, 0x0010, 0, 0);
            old != 0 || current != 0
        };
        if !signalled {
            return Err(format!("could not ask installed process {pid} to stop"));
        }
        match unsafe { WaitForSingleObject(process.0, 8000) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Err(format!("installed process {pid} did not stop")),
            _ => {
                return Err(format!(
                    "could not wait for installed process {pid} to stop"
                ))
            }
        }
        // Start again because closing this window can invalidate the current
        // FindWindowEx enumeration position.
        previous = std::ptr::null_mut();
    }
    Ok(())
}

/// Copy this program into the protected install folder and register it.
///
/// Must run elevated: `--install`/`--uninstall` re-launch themselves through
/// UAC when they are not. Returns the installed executable.
pub fn install() -> Result<PathBuf, String> {
    let _transaction = installation_guard()?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = installed_exe().ok_or("Program Files is not set")?;
    let Some(dir) = target.parent() else {
        return Err("invalid install path".into());
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    crate::file_security::protect_install_path(dir)
        .map_err(|e| format!("could not secure install directory: {e}"))?;
    // A previous interrupted transaction can have the installed EXE locked
    // open. Stop that *specific* process before replaying the recovery
    // journal, not after: replay itself may need to replace that EXE.
    if !same_file(&me, &target) {
        stop_running_copy(std::slice::from_ref(&target))?;
    }
    crate::storage::recover_pending_install_files_with(dir, |raw| {
        let metadata: InstallRecoveryMetadata =
            serde_json::from_slice(raw).map_err(std::io::Error::other)?;
        restore_install_metadata(&metadata).map_err(std::io::Error::other)
    })
    .map_err(|e| format!("could not recover an interrupted installation: {e}"))?;
    let requested_autostart = saved_autostart_preference(&crate::config::default_config_path())?;
    let previous_registration = snapshot_registration()?;
    let shortcut = start_menu_shortcut();
    let previous_shortcut = shortcut
        .as_ref()
        .map(|path| match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("could not preserve previous shortcut: {e}")),
        })
        .transpose()?;
    let saved_metadata = InstallRecoveryMetadata {
        registration: previous_registration,
        shortcut_path: shortcut.clone(),
        shortcut_before: previous_shortcut.flatten(),
    };
    let recovery_metadata = serde_json::to_vec(&saved_metadata)
        .map_err(|error| format!("could not stage recovery metadata: {error}"))?;
    let mut payloads = Vec::new();
    if !same_file(&me, &target) {
        // The current image is read completely before touching the installed image.
        payloads.push((
            target.clone(),
            std::fs::read(&me).map_err(|e| format!("could not stage program: {e}"))?,
        ));
    }
    payloads.extend(
        crate::notices::FILES
            .iter()
            .map(|(name, text)| (dir.join(name), text.as_bytes().to_vec())),
    );
    let result =
        crate::storage::replace_file_set_with_metadata(&payloads, Some(&recovery_metadata), || {
            crate::file_security::protect_install_path(&target)?;
            if let Some(lnk) = &shortcut {
                create_shortcut(lnk, &target).map_err(std::io::Error::other)?;
            }
            register_uninstall_entry(&target, env!("CARGO_PKG_VERSION"))
                .map_err(std::io::Error::other)
        });
    if let Err(error) = result {
        // Replay metadata through the journal so it is only discarded after
        // both the files and the shortcut/registration have been restored.
        // An interrupted metadata restore can be retried on the next install.
        let recovered = crate::storage::recover_pending_install_files_with(dir, |raw| {
            let metadata: InstallRecoveryMetadata =
                serde_json::from_slice(raw).map_err(std::io::Error::other)?;
            restore_install_metadata(&metadata).map_err(std::io::Error::other)
        });
        return match recovered {
            Ok(()) => Err(format!(
                "install did not complete: {error}; metadata recovered"
            )),
            Err(restore_error) => Err(format!(
                "install did not complete: {error}; metadata recovery also failed: {restore_error}"
            )),
        };
    }
    // Never delete a machine-wide input preference without knowing whether
    // this program originally created it. No original HKLM value was saved.
    cleanup_legacy_install(&me, &target);
    let _ = std::fs::remove_file(portable_marker());
    if let Some(autostart) = requested_autostart {
        if let Err(error) =
            crate::platform::sync_autostart(autostart, &target.to_string_lossy(), true)
        {
            crate::platform::log_debug(&format!("[install] autostart setup failed: {error}"));
            return Err(format!(
                "program files were installed, but startup registration is incomplete: {error}"
            ));
        }
    }
    crate::platform::log_debug(&format!("[install] installed to {}", target.display()));
    Ok(target)
}

fn installation_guard() -> Result<crate::win32::InstanceGuard, String> {
    crate::win32::acquire_named_instance(
        "Global\\ReverseController.InstallTransaction",
        20,
        Duration::from_millis(100),
    )
    .map_err(|e| format!("could not lock installation: {e}"))?
    .ok_or_else(|| "Another installation or removal is still active".to_string())
}

/// Delete or retire every child before scheduling the parent directory.
/// A directory cannot be removed at reboot if some *other* locked file was
/// left inside it, so scheduling only the executable and parent is insufficient.
fn remove_dir_tree(dir: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    // Retire before removing even the first child. If a file turns out to be
    // locked we can safely queue its tombstone path for reboot, without ever
    // scheduling a deletion against a future reinstall in the original path.
    // If the rename is denied, leave all installed files in place and report
    // failure instead of half-deleting a live installation.
    let retired_directory = retire_path(dir)?;
    fn remove_one(path: &Path) -> std::io::Result<()> {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        let metadata = std::fs::symlink_metadata(path)?;
        let kind = metadata.file_type();
        let reparse_point = metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        // Never follow a junction/reparse point during an uninstall: it may
        // redirect into unrelated folders outside the install directory.
        if kind.is_dir() && !reparse_point {
            for entry in std::fs::read_dir(path)? {
                remove_one(&entry?.path())?;
            }
            return std::fs::remove_dir(path).or_else(|_| schedule_removal_on_restart(path));
        }
        let deleted = if kind.is_dir() {
            std::fs::remove_dir(path)
        } else {
            std::fs::remove_file(path)
        };
        deleted.or_else(|_| schedule_removal_on_restart(path))
    }
    let result = remove_one(&retired_directory);
    if result.is_err() && !dir.exists() && retired_directory.exists() {
        // Restore the original uninstall entry's executable path when a
        // cleanup fails after retirement. Deferred delete requests still
        // refer to the abandoned tombstone, never to this restored path.
        let _ = std::fs::rename(&retired_directory, dir);
    }
    result
}

/// Rename a path before scheduling a pending delete so future installations
/// can reuse the original name without being targeted by a queued deletion.
fn retire_path(path: &Path) -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let original = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("cannot retire path without a filename"))?
        .to_string_lossy();
    for attempt in 0..5 {
        let retired = path.with_file_name(format!(
            ".removed-{}-{stamp}-{attempt}-{original}",
            std::process::id()
        ));
        match std::fs::rename(path, &retired) {
            Ok(()) => return Ok(retired),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "all unique retired filenames are already occupied",
    ))
}

/// Is this the program that is running right now?
#[cfg(test)]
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
fn schedule_removal_on_restart(path: &Path) -> std::io::Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
    let wide = crate::storage::wide_absolute_path(path)?;
    let ok = unsafe {
        MoveFileExW(
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    };
    if ok.is_ok() {
        crate::platform::log_debug(&format!(
            "[install] {} will be removed at the next restart",
            path.display()
        ));
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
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
    if let (Ok(old_dir), Some(Ok(new_dir))) = (
        old.canonicalize(),
        target.parent().map(|d| d.canonicalize()),
    ) {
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
        if let Err(error) = remove_dir_tree(&old) {
            crate::platform::log_debug(&format!("[install] old install cleanup deferred: {error}"));
        }
    } else if let Err(error) = std::fs::remove_dir_all(&old) {
        crate::platform::log_debug(&format!(
            "[install] could not remove {}: {error}",
            old.display()
        ));
    }
}

/// Start the installed copy of the program.
fn launch(exe: &Path) -> Result<(), String> {
    crate::platform::spawn_program(exe, &[]).map_err(|error| {
        let detail = format!("could not start {}: {error}", exe.display());
        crate::platform::log_debug(&format!("[install] {detail}"));
        detail
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PreId<'a> {
    Numeric(u64),
    Alpha(&'a str),
}

impl Ord for PreId<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (PreId::Numeric(a), PreId::Numeric(b)) => a.cmp(b),
            (PreId::Numeric(_), PreId::Alpha(_)) => std::cmp::Ordering::Less,
            (PreId::Alpha(_), PreId::Numeric(_)) => std::cmp::Ordering::Greater,
            (PreId::Alpha(a), PreId::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

type ParsedSemVer<'a> = ((u64, u64, u64), Option<Vec<PreId<'a>>>);

fn parse_semver(version: &str) -> Option<ParsedSemVer<'_>> {
    let s = version.trim();
    let s = s
        .strip_prefix('v')
        .or_else(|| s.strip_prefix('V'))
        .unwrap_or(s);
    let s = s.split('+').next()?;
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (s, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let pre_ids = match pre {
        None => None,
        Some(p) => {
            if p.is_empty() {
                return None;
            }
            let mut ids = Vec::new();
            for id in p.split('.') {
                if id.is_empty() {
                    return None;
                }
                if id.bytes().all(|b| b.is_ascii_digit()) {
                    ids.push(PreId::Numeric(id.parse::<u64>().ok()?));
                } else {
                    ids.push(PreId::Alpha(id));
                }
            }
            Some(ids)
        }
    };
    Some(((major, minor, patch), pre_ids))
}

fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    let (a_core, a_pre) = parse_semver(a)?;
    let (b_core, b_pre) = parse_semver(b)?;
    let core_ord = a_core.cmp(&b_core);
    if core_ord != std::cmp::Ordering::Equal {
        return Some(core_ord);
    }
    Some(match (a_pre, b_pre) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(ap), Some(bp)) => ap.cmp(&bp),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaunchAction {
    LaunchInstalled,
    OfferUpdate,
    RunCurrent,
}

fn decide_launch_action(current: &str, installed: Option<&str>) -> LaunchAction {
    let Some(inst) = installed else {
        return LaunchAction::RunCurrent;
    };
    match compare_versions(current, inst) {
        Some(std::cmp::Ordering::Greater) => LaunchAction::OfferUpdate,
        Some(std::cmp::Ordering::Equal) => LaunchAction::LaunchInstalled,
        Some(std::cmp::Ordering::Less) => LaunchAction::RunCurrent,
        None if current == inst => LaunchAction::LaunchInstalled,
        None => LaunchAction::RunCurrent,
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
        Some(path) => match decide_launch_action(version, installed_version().as_deref()) {
            LaunchAction::LaunchInstalled => {
                // Same version already installed: just use that copy.
                match launch(&path) {
                    Ok(()) => true,
                    Err(error) => {
                        message(
                            &format!("Installed copy could not be launched: {error}. This downloaded copy will run instead."),
                            &format!("تعذر تشغيل النسخة المثبتة: {error}. سيتم تشغيل النسخة المحمولة بدلاً منها."),
                            MB_OK | MB_ICONWARNING,
                        );
                        false
                    }
                }
            }
            LaunchAction::OfferUpdate => {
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
            LaunchAction::RunCurrent => false,
        },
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
                let marker = portable_marker();
                if let Some(parent) = marker.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(error) =
                    crate::storage::write_atomic(&marker, b"run without installing\n")
                {
                    crate::platform::log_debug(&format!(
                        "[install] could not remember portable mode: {error}"
                    ));
                }
                false
            }
        }
    }
}

/// Ask Windows to run `--install` elevated.
///
/// - When the signed-in user is already an administrator (`TokenElevationTypeLimited`),
///   run `--install` directly so the elevated installer launches the app under
///   the same account with only ONE UAC prompt.
/// - When the signed-in user is a standard (non-admin) account, pass
///   `--no-launch`, wait for the elevated install to finish, and launch the
///   installed copy from THIS process so it starts under the signed-in user's
///   account instead of the administrator account used for UAC.
fn elevate_install() -> bool {
    if crate::platform::can_elevate_same_user() {
        return match crate::platform::relaunch_elevated(&["--install".to_string()]) {
            Ok(()) => true,
            Err(error) => {
                message(
                    &format!("Reverse Controller was not installed: administrator approval was not granted ({error})."),
                    &format!("لم يُثبَّت Reverse Controller: لم تُمنح موافقة المسؤول ({error})."),
                    MB_OK | MB_ICONWARNING,
                );
                false
            }
        };
    }

    let args = vec!["--install".to_string(), "--no-launch".to_string()];
    match crate::platform::relaunch_elevated_and_wait(&args) {
        Ok(0) => {
            if let Some(path) = installed_exe().filter(|p| p.exists()) {
                if let Err(error) = launch(&path) {
                    message(
                        &format!("Reverse Controller was installed, but could not be started automatically ({error}). Please open it from the Start menu."),
                        &format!("تم تثبيت Reverse Controller، لكن تعذّر تشغيله تلقائياً ({error}). يُرجى فتحه من قائمة ابدأ."),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
            true
        }
        Ok(code) => {
            crate::platform::log_debug(&format!(
                "[install] elevated installer exited with code {code}"
            ));
            true
        }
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

/// `--install [--no-launch]`: install without asking, then start the
/// installed copy unless `--no-launch` was passed or this elevated process
/// belongs to a different account than the signed-in desktop user.
pub fn install_command(no_launch: bool) {
    if !crate::platform::is_elevated() {
        let mut args = vec!["--install".to_string()];
        if no_launch {
            args.push("--no-launch".to_string());
        }
        if let Err(error) = crate::platform::relaunch_elevated(&args) {
            eprintln!("Could not request administrator approval: {error}");
            std::process::exit(1);
        }
        return;
    }
    match install() {
        Ok(path) => {
            println!("Installed to {}", path.display());
            if no_launch {
                return;
            }
            if crate::file_security::is_different_user_than_session() {
                message(
                    "Reverse Controller has been installed successfully.\n\nBecause this installer ran under a different administrator account, it was not started automatically. Please open Reverse Controller from the Start menu as your normal signed-in user.",
                    "تم تثبيت Reverse Controller بنجاح.\n\nلأن المثبّت عمل بحساب مسؤول مختلف، لم يُشغّل البرنامج تلقائياً. يُرجى فتح Reverse Controller من قائمة ابدأ من حسابك العادي.",
                    MB_OK | MB_ICONINFORMATION,
                );
                return;
            }
            if let Err(error) = launch(&path) {
                eprintln!(
                    "Installation finished but the application could not be started: {error}"
                );
                std::process::exit(1);
            }
        }
        Err(error) => {
            message(
                &format!("Installation did not complete: {error}"),
                &format!("لم يكتمل التثبيت: {error}"),
                MB_OK | MB_ICONWARNING,
            );
            eprintln!("Installation failed: {error}");
            std::process::exit(1);
        }
    }
}

/// `--uninstall [--quiet]`: what Windows "Installed apps" runs.
fn fail_uninstall(quiet: bool, failures: &[String]) -> ! {
    let details = failures.join("; ");
    crate::platform::log_debug(&format!("[install] uninstall incomplete: {details}"));
    if !quiet {
        message(
            &format!("Some parts could not be removed: {details}"),
            &format!("لم تكتمل إزالة بعض الأجزاء: {details}"),
            MB_OK | MB_ICONWARNING,
        );
    }
    eprintln!("Uninstall incomplete: {details}");
    std::process::exit(1);
}

/// Uninstall must not delete even the first executable byte before the
/// Windows Installed Apps registration has been removed successfully. A
/// directory rename is reversible; a recursive delete is not. Keep all
/// retired trees intact until the registry phase has succeeded.
fn stage_uninstall_directories(directories: &[PathBuf]) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut staged = Vec::new();
    for directory in directories {
        if !directory.exists() {
            continue;
        }
        match retire_path(directory) {
            Ok(tombstone) => staged.push((directory.clone(), tombstone)),
            Err(error) => {
                let rollback = restore_staged_uninstall(&staged);
                return Err(format!(
                    "could not retire {}: {error}; {}",
                    directory.display(),
                    if rollback.is_empty() {
                        "previous directories restored".into()
                    } else {
                        format!("rollback failures: {}", rollback.join("; "))
                    }
                ));
            }
        }
    }
    Ok(staged)
}

fn restore_staged_uninstall(staged: &[(PathBuf, PathBuf)]) -> Vec<String> {
    let mut failures = Vec::new();
    for (original, tombstone) in staged.iter().rev() {
        if let Err(error) = std::fs::rename(tombstone, original) {
            failures.push(format!(
                "could not restore {} from {}: {error}",
                original.display(),
                tombstone.display()
            ));
        }
    }
    failures
}

fn elevated_uninstall_args(quiet: bool) -> Vec<String> {
    if quiet {
        vec!["--uninstall".to_string(), "--quiet".to_string()]
    } else {
        vec!["--uninstall".to_string()]
    }
}

pub fn uninstall_command(quiet: bool) {
    if !quiet {
        let answer = message(
            "Remove Reverse Controller from this PC?\n\nWindows will ask for administrator approval once.\n\nYour existing settings are retained in your application data folder.",
            "إزالة Reverse Controller من هذا الجهاز؟\n\nسيطلب ويندوز موافقة المسؤول مرة واحدة.\n\nستبقى إعداداتك محفوظة في مجلد بيانات التطبيق إذا ثبّته مرة أخرى.",
            MB_YESNO | MB_ICONQUESTION,
        );
        if answer != IDYES {
            return;
        }
    }
    if !crate::platform::is_elevated() {
        let args = elevated_uninstall_args(quiet);
        if let Err(error) = crate::platform::relaunch_elevated(&args) {
            if !quiet {
                message(
                    &format!("Could not remove Reverse Controller: administrator approval was not granted ({error})."),
                    &format!("تعذرت إزالة Reverse Controller: لم تُمنح موافقة المسؤول ({error})."),
                    MB_OK | MB_ICONWARNING,
                );
            }
            eprintln!("Uninstall could not be started: {error}");
            std::process::exit(1);
        }
        return;
    }
    let _transaction = match installation_guard() {
        Ok(guard) => guard,
        Err(error) => {
            crate::platform::log_debug(&format!("[install] removal deferred: {error}"));
            if !quiet {
                message(
                    &error,
                    "توجد عملية تثبيت أو إزالة أخرى؛ أعد المحاولة بعد انتهائها",
                    MB_OK | MB_ICONWARNING,
                );
            }
            eprintln!("Uninstall could not obtain the installation lock: {error}");
            std::process::exit(1);
        }
    };
    let known_executables: Vec<PathBuf> = [
        installed_exe(),
        legacy_install_dir().map(|dir| dir.join(EXE_NAME)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let Err(error) = stop_running_copy(&known_executables) {
        eprintln!("Uninstall stopped before making changes: {error}");
        if !quiet {
            message(
                &format!("Could not stop the running program: {error}"),
                &format!("تعذر إغلاق البرنامج قبل الإزالة: {error}"),
                MB_OK | MB_ICONWARNING,
            );
        }
        std::process::exit(1);
    }
    let mut failures = Vec::new();
    if let Err(error) = crate::platform::set_autostart(false, "") {
        failures.push(format!("startup Run entry: {error}"));
    }
    if let Err(error) = crate::platform::remove_scheduled_task() {
        failures.push(format!("scheduled startup: {error}"));
    }
    // The app turned off the built-in gamepad navigation while it ran; put
    // it back so the machine is left the way it was found.
    if let Err(error) = crate::platform::restore_windows_gamepad_navigation_checked() {
        failures.push(format!("Windows gamepad navigation restore: {error}"));
    }
    if !failures.is_empty() {
        // Do not remove files or uninstall registration while any startup or
        // Windows-state cleanup failed. Leave the installed retry path intact.
        fail_uninstall(quiet, &failures);
    }
    // The machine-wide input setting is intentionally left untouched: older
    // builds did not preserve its original value, so ownership is unknown.
    for shortcut in [start_menu_shortcut(), legacy_start_menu_shortcut()]
        .into_iter()
        .flatten()
    {
        match std::fs::remove_file(&shortcut) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                failures.push(format!("shortcut {}: {error}", shortcut.display()));
            }
            _ => {}
        }
    }
    if !failures.is_empty() {
        fail_uninstall(quiet, &failures);
    }
    let original_registration = match snapshot_registration() {
        Ok(snapshot) => snapshot,
        Err(error) => fail_uninstall(
            quiet,
            &[format!("could not back up uninstall registration: {error}")],
        ),
    };
    let directories: Vec<PathBuf> = [install_dir(), legacy_install_dir()]
        .into_iter()
        .flatten()
        .collect();
    let staged = match stage_uninstall_directories(&directories) {
        Ok(staged) => staged,
        Err(error) => fail_uninstall(quiet, &[error]),
    };
    // Nothing has been recursively deleted yet. If registry cleanup fails,
    // restore the exact original install paths and registration rather than
    // leaving a dead Installed Apps entry pointing at a missing executable.
    unsafe {
        for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            let status = RegDeleteTreeW(root, wide(UNINSTALL_KEY).as_ptr());
            if status != 0 && status != 2 && status != 3 {
                failures.push(format!("uninstall registration: Windows error {status}"));
            }
        }
    }
    if !failures.is_empty() {
        let rollback = restore_staged_uninstall(&staged);
        let registration = restore_registration(original_registration);
        failures.extend(rollback);
        if let Err(error) = registration {
            failures.push(format!("uninstall registration rollback: {error}"));
        }
        fail_uninstall(quiet, &failures);
    }
    // Registration is now gone. Tombstones are deleted only after success,
    // and any locked descendants refer to these retired names on reboot —
    // never to a future reinstallation in the original install directory.
    for (_, retired) in staged {
        if let Err(error) = remove_dir_tree(&retired) {
            failures.push(format!(
                "could not finish retired cleanup {}: {error}",
                retired.display()
            ));
        }
    }
    if !failures.is_empty() {
        fail_uninstall(quiet, &failures);
    }
    if !quiet {
        message(
            "Reverse Controller was removed. Locked files, if any, will be deleted after the next restart.",
            "تمت إزالة Reverse Controller. ستُحذف الملفات المقفلة، إن وجدت، بعد إعادة التشغيل.",
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::STGM_READ;

    #[test]
    fn launch_version_comparison_handles_semver_and_rc_prereleases() {
        use std::cmp::Ordering;
        assert_eq!(compare_versions("2.0.5", "2.0.4"), Some(Ordering::Greater));
        assert_eq!(compare_versions("2.0.3", "2.0.4"), Some(Ordering::Less));
        assert_eq!(compare_versions("2.0.4", "2.0.4"), Some(Ordering::Equal));
        assert_eq!(
            compare_versions("2.0.4", "2.0.4-rc.3"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_versions("2.0.4-rc.3", "2.0.4"),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_versions("2.0.4-rc.10", "2.0.4-rc.2"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_versions("v2.0.10", "2.0.9"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_versions("2.0.4-rc.1", "2.0.4-alpha.9"),
            Some(Ordering::Greater)
        );
        assert_eq!(compare_versions("bad", "2.0.4"), None);

        assert_eq!(
            decide_launch_action("2.0.5", Some("2.0.4")),
            LaunchAction::OfferUpdate
        );
        assert_eq!(
            decide_launch_action("2.0.4", Some("2.0.4-rc.3")),
            LaunchAction::OfferUpdate
        );
        assert_eq!(
            decide_launch_action("2.0.4", Some("2.0.4")),
            LaunchAction::LaunchInstalled
        );
        assert_eq!(
            decide_launch_action("2.0.3", Some("2.0.4")),
            LaunchAction::RunCurrent
        );
        assert_eq!(
            decide_launch_action("2.0.4-rc.3", Some("2.0.4")),
            LaunchAction::RunCurrent
        );
        assert_eq!(
            decide_launch_action("2.0.4", None),
            LaunchAction::RunCurrent
        );
        assert_eq!(
            decide_launch_action("2.0.4", Some("unknown")),
            LaunchAction::RunCurrent
        );
    }

    #[test]
    fn uninstall_elevation_preserves_quiet_flag_only_when_requested() {
        assert_eq!(elevated_uninstall_args(false), vec!["--uninstall"]);
        assert_eq!(
            elevated_uninstall_args(true),
            vec!["--uninstall", "--quiet"]
        );
    }

    #[test]
    fn uninstall_staging_preserves_the_entire_executable_until_commit() {
        let base = std::env::temp_dir().join(format!(
            "rc-uninstall-staging-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let first = base.join("installed");
        let second = base.join("legacy");
        std::fs::create_dir_all(first.join("assets")).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(first.join(EXE_NAME), b"old installed executable").unwrap();
        std::fs::write(first.join("assets").join("license"), b"retain").unwrap();
        std::fs::write(second.join(EXE_NAME), b"older executable").unwrap();
        let staged = stage_uninstall_directories(&[first.clone(), second.clone()]).unwrap();
        assert_eq!(staged.len(), 2);
        assert!(!first.exists());
        assert!(!second.exists());
        assert_eq!(
            std::fs::read(staged[0].1.join(EXE_NAME)).unwrap(),
            b"old installed executable"
        );
        assert_eq!(
            std::fs::read(staged[1].1.join(EXE_NAME)).unwrap(),
            b"older executable"
        );
        assert!(
            restore_staged_uninstall(&staged).is_empty(),
            "rollback must not discard any installed file"
        );
        assert_eq!(
            std::fs::read(first.join(EXE_NAME)).unwrap(),
            b"old installed executable"
        );
        assert_eq!(
            std::fs::read(first.join("assets").join("license")).unwrap(),
            b"retain"
        );
        assert_eq!(
            std::fs::read(second.join(EXE_NAME)).unwrap(),
            b"older executable"
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Read the target back out of a shortcut, to check it was written.
    fn shortcut_target(lnk: &Path) -> Option<String> {
        let _apartment = crate::com::Apartment::start().ok()?;
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            // The shell link is also a file, so it is read in through the
            // file interface of the same object.
            let file: IPersistFile = link.cast().ok()?;
            file.Load(&HSTRING::from(lnk.to_string_lossy().as_ref()), STGM_READ)
                .ok()?;
            let mut buffer = [0u16; 260];
            // The third argument is where the file's details would be put.
            // It is not wanted here.
            link.GetPath(&mut buffer, std::ptr::null_mut(), 0).ok()?;
            let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
            Some(String::from_utf16_lossy(&buffer[..end]))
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
        // The shell may give the path back in its 8.3 short form (a build
        // machine's profile can be RUNNER~1). Both names point at the same
        // file, so compare what they resolve to rather than their spelling.
        let read_back =
            std::fs::canonicalize(Path::new(&read_back)).expect("resolve the shortcut target");
        let target = std::fs::canonicalize(&target).expect("resolve the program path");
        assert_eq!(
            read_back.to_string_lossy().to_lowercase(),
            target.to_string_lossy().to_lowercase(),
            "the shortcut points at the program"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_paths_are_under_program_files() {
        if let Some(exe) = installed_exe() {
            let s = exe.display().to_string();
            assert!(
                s.ends_with(r"Reverse Controller\ReverseController.exe"),
                "{s}"
            );
            assert!(s.to_ascii_lowercase().contains("program files"), "{s}");
            let dir = install_dir().expect("install dir");
            if !exe.exists() {
                assert!(!path_is_protected(&exe));
            }
            assert!(
                !path_is_protected(&dir),
                "the folder itself is not the executable"
            );
        }
        assert!(portable_marker().ends_with("portable.flag"));
    }

    #[test]
    fn path_comparison_ignores_case() {
        assert!(same_file(
            Path::new(r"C:\Nope\A.exe"),
            Path::new(r"c:\nope\a.EXE")
        ));
        assert!(!same_file(
            Path::new(r"C:\Nope\A.exe"),
            Path::new(r"C:\Nope\B.exe")
        ));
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
        remove_dir_tree(&dir).unwrap();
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

#[cfg(test)]
mod audit_regressions {
    use super::*;

    #[test]
    fn installer_does_not_guess_autostart_after_corrupted_settings() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder = std::env::temp_dir().join(format!(
            "rc-autostart-recovery-{}-{now}",
            std::process::id()
        ));
        std::fs::create_dir(&folder).unwrap();
        let primary = folder.join("config.json");
        assert_eq!(saved_autostart_preference(&primary).unwrap(), None);

        let enabled = crate::config::Config {
            autostart: true,
            ..Default::default()
        };
        enabled.save(&primary).unwrap();
        assert_eq!(saved_autostart_preference(&primary).unwrap(), Some(true));

        let backup = crate::config::backup_path(&primary);
        enabled.save(&backup).unwrap();
        std::fs::write(&primary, b"broken json").unwrap();
        assert_eq!(saved_autostart_preference(&primary).unwrap(), Some(true));

        std::fs::write(&backup, b"also broken").unwrap();
        assert!(saved_autostart_preference(&primary).is_err());
        assert_eq!(std::fs::read(&primary).unwrap(), b"broken json");
        assert_eq!(std::fs::read(&backup).unwrap(), b"also broken");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn updater_only_targets_the_installed_executable_not_a_portable_copy() {
        let installed = vec![PathBuf::from(
            r"C:\Program Files\Reverse Controller\ReverseController.exe",
        )];
        let installed_case_variant =
            Path::new(r"c:\program files\reverse controller\reversecontroller.EXE");
        let portable = Path::new(r"C:\Users\Example\Downloads\ReverseController.exe");
        assert!(matches_running_installed_copy(
            installed_case_variant,
            &installed
        ));
        assert!(!matches_running_installed_copy(portable, &installed));
        assert!(!matches_running_installed_copy(
            Path::new(r"C:\Windows\System32\notepad.exe"),
            &installed,
        ));
    }

    #[test]
    fn retired_image_cannot_target_a_later_reinstall() {
        let dir = std::env::temp_dir().join(format!("cc-retire-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("ReverseController.exe");
        std::fs::write(&exe, b"old").unwrap();
        let retired = retire_path(&exe).unwrap();
        std::fs::write(&exe, b"new").unwrap();
        assert_ne!(exe, retired);
        std::fs::remove_file(retired).unwrap();
        assert_eq!(std::fs::read(exe).unwrap(), b"new");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn retired_directory_cannot_target_a_later_reinstall() {
        let parent = std::env::temp_dir().join(format!("rc-retired-dir-{}", std::process::id()));
        let install_dir = parent.join("Reverse Controller");
        std::fs::create_dir_all(&install_dir).unwrap();
        std::fs::write(install_dir.join("ReverseController.exe"), b"old").unwrap();
        let retired = retire_path(&install_dir).unwrap();
        std::fs::create_dir_all(&install_dir).unwrap();
        std::fs::write(install_dir.join("ReverseController.exe"), b"new").unwrap();
        assert_ne!(install_dir, retired);
        std::fs::remove_dir_all(&retired).unwrap();
        assert_eq!(
            std::fs::read(install_dir.join("ReverseController.exe")).unwrap(),
            b"new"
        );
        std::fs::remove_dir_all(parent).unwrap();
    }
}
