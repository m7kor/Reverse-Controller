//! Windows registry state and reversible gamepad-navigation adjustments.
//! No registry writes occur merely by loading this module.

use super::*;

/// Disables Windows built-in XAML/UWP Gamepad-to-VirtualKey navigation
/// (`ControllerProcessor\ControllerToVKMapping`).
///
/// By default in Windows 10/11, the OS intercepts XInput gamepads inside the Start Menu,
/// Windows Settings, and UWP apps, which hides the mouse cursor and forces
/// directional arrow navigation with a thick white focus rectangle.
/// Setting `Enabled` = 0 ensures full mouse cursor control is always available everywhere.
/// The key that holds the gamepad-to-keyboard mapping setting.
const GAMEPAD_NAV_SUBKEY: &str =
    "SOFTWARE\\Microsoft\\Input\\Settings\\ControllerProcessor\\ControllerToVKMapping";
/// Where the app remembers the value it replaced, so it can be put back.
const GAMEPAD_NAV_BACKUP_KEY: &str = "Software\\ControllerCompanionRust";
const GAMEPAD_NAV_BACKUP_VALUE: &str = "GamepadNavigationPrevious";
static NAVIGATION_CHANGED_HERE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn navigation_changed_here() -> bool {
    NAVIGATION_CHANGED_HERE.load(std::sync::atomic::Ordering::SeqCst)
}

/// Open a key in the current user's registry for reading.
#[cfg(test)]
pub(super) fn reg_open_for_read(subkey: &str) -> Option<HKEY> {
    const KEY_READ: DWORD = 0x20019;
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let path = to_wide(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS
            || hkey.is_null()
        {
            return None;
        }
        Some(hkey)
    }
}

/// Missing registry data is different from inaccessible or malformed data.
/// Treating either error as "not present" would overwrite a user's setting.
pub(super) fn reg_open_for_read_checked(subkey: &str) -> Result<Option<HKEY>, String> {
    const KEY_READ: DWORD = 0x20019;
    let mut key: HKEY = std::ptr::null_mut();
    let path = to_wide(subkey);
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) };
    match status {
        ERROR_SUCCESS if !key.is_null() => Ok(Some(key)),
        2 | 3 => Ok(None), // ERROR_FILE_NOT_FOUND / ERROR_PATH_NOT_FOUND
        status => Err(format!(
            "could not open registry key {subkey}: Windows error {status}"
        )),
    }
}

/// Open (and create if needed) a key in the current user's registry for writing.
pub(super) fn reg_open_for_write(subkey: &str) -> Option<HKEY> {
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let path = to_wide(subkey);
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_WRITE,
            std::ptr::null_mut(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if status != ERROR_SUCCESS || hkey.is_null() {
            return None;
        }
        Some(hkey)
    }
}

/// Read a DWORD from the current user's registry, if it is there.
#[cfg(test)]
pub(super) fn reg_read_dword(subkey: &str, value: &str) -> Option<u32> {
    let hkey = reg_open_for_read(subkey)?;
    let name = to_wide(value);
    let mut kind: DWORD = 0;
    let mut size: DWORD = 4;
    let mut data: u32 = 0;
    unsafe {
        let status = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            &mut data as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(hkey);
        if status != ERROR_SUCCESS || kind != REG_DWORD {
            return None;
        }
    }
    Some(data)
}

pub(super) fn reg_read_dword_checked(subkey: &str, value: &str) -> Result<Option<u32>, String> {
    let Some(key) = reg_open_for_read_checked(subkey)? else {
        return Ok(None);
    };
    let mut kind = 0;
    let mut size = 4;
    let mut data = 0u32;
    let name = to_wide(value);
    let status = unsafe {
        let status = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            &mut data as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(key);
        status
    };
    match status {
        ERROR_SUCCESS if kind == REG_DWORD && size == 4 => Ok(Some(data)),
        2 => Ok(None),
        ERROR_SUCCESS => Err(format!(
            "registry value {subkey}\\{value} has an unexpected type"
        )),
        status => Err(format!(
            "could not read registry value {subkey}\\{value}: Windows error {status}"
        )),
    }
}

/// Write a DWORD to the current user's registry.
pub(super) fn reg_write_dword(subkey: &str, value: &str, data: u32) -> bool {
    let Some(hkey) = reg_open_for_write(subkey) else {
        return false;
    };
    let name = to_wide(value);
    unsafe {
        let written = RegSetValueExW(
            hkey,
            name.as_ptr(),
            0,
            REG_DWORD,
            &data as *const u32 as *const u8,
            4,
        );
        RegCloseKey(hkey);
        written == ERROR_SUCCESS
    }
}

/// Store a short string in the current user's registry.
pub(super) fn reg_write_string(subkey: &str, value: &str, text: &str) -> bool {
    let Some(hkey) = reg_open_for_write(subkey) else {
        return false;
    };
    let name = to_wide(value);
    // REG_SZ holds UTF-16 code units, NUL terminated.
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0);
    let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    unsafe {
        let written = RegSetValueExW(
            hkey,
            name.as_ptr(),
            0,
            REG_SZ,
            bytes.as_ptr(),
            bytes.len() as DWORD,
        );
        RegCloseKey(hkey);
        written == ERROR_SUCCESS
    }
}

/// Read a string from the current user's registry, if it is there.
#[cfg(test)]
pub(super) fn reg_read_string(subkey: &str, value: &str) -> Option<String> {
    let hkey = reg_open_for_read(subkey)?;
    let name = to_wide(value);
    let mut kind: DWORD = 0;
    let mut size: DWORD = 512;
    let mut buf = [0u8; 512];
    unsafe {
        let status = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            buf.as_mut_ptr(),
            &mut size,
        );
        RegCloseKey(hkey);
        if status != ERROR_SUCCESS || kind != REG_SZ {
            return None;
        }
    }
    // REG_SZ is UTF-16LE, NUL terminated.
    let mut units: Vec<u16> = Vec::with_capacity(size as usize / 2);
    let mut offset = 0usize;
    while offset + 1 < size as usize {
        units.push(u16::from_le_bytes([buf[offset], buf[offset + 1]]));
        offset += 2;
    }
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    units.truncate(end);
    Some(String::from_utf16_lossy(&units))
}

pub(super) fn reg_read_string_checked(subkey: &str, value: &str) -> Result<Option<String>, String> {
    let Some(key) = reg_open_for_read_checked(subkey)? else {
        return Ok(None);
    };
    let name = to_wide(value);
    let mut kind = 0;
    let mut size: DWORD = 512;
    let mut buf = [0u8; 512];
    let status = unsafe {
        let status = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            buf.as_mut_ptr(),
            &mut size,
        );
        RegCloseKey(key);
        status
    };
    match status {
        2 => Ok(None),
        ERROR_SUCCESS if kind == REG_SZ && size <= 512 && size.is_multiple_of(2) => {
            let mut words: Vec<u16> = buf[..size as usize]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            words.truncate(words.iter().position(|&c| c == 0).unwrap_or(words.len()));
            String::from_utf16(&words)
                .map(Some)
                .map_err(|error| format!("invalid registry text in {subkey}\\{value}: {error}"))
        }
        ERROR_SUCCESS => Err(format!(
            "registry value {subkey}\\{value} has an unexpected type"
        )),
        status => Err(format!(
            "could not read registry value {subkey}\\{value}: Windows error {status}"
        )),
    }
}

pub(super) fn reg_delete_value_checked(subkey: &str, value: &str) -> Result<(), String> {
    const KEY_SET_VALUE: DWORD = 0x0002;
    let mut key: HKEY = std::ptr::null_mut();
    let path = to_wide(subkey);
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_SET_VALUE, &mut key) };
    match status {
        2 | 3 => return Ok(()),
        ERROR_SUCCESS if !key.is_null() => {}
        other => {
            return Err(format!(
                "could not open registry key {subkey} for deletion: Windows error {other}"
            ))
        }
    }
    let name = to_wide(value);
    let status = unsafe {
        let status = RegDeleteValueW(key, name.as_ptr());
        RegCloseKey(key);
        status
    };
    match status {
        ERROR_SUCCESS | 2 => Ok(()),
        other => Err(format!(
            "could not delete registry value {subkey}\\{value}: Windows error {other}"
        )),
    }
}

/// Delete a value from the current user's registry.
#[cfg(test)]
pub(super) fn reg_delete_value(subkey: &str, value: &str) -> bool {
    let Some(hkey) = reg_open_for_write(subkey) else {
        return false;
    };
    let name = to_wide(value);
    unsafe {
        let deleted = RegDeleteValueW(hkey, name.as_ptr());
        RegCloseKey(hkey);
        deleted == ERROR_SUCCESS
    }
}

/// What the gamepad-navigation setting was before this app changed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NavBackup {
    /// The value was not there; restoring means removing it again.
    Absent,
    /// The value was there; restoring means writing it back.
    Value(u32),
}

pub(super) fn encode_nav_backup(backup: NavBackup) -> String {
    match backup {
        NavBackup::Absent => String::new(),
        NavBackup::Value(value) => value.to_string(),
    }
}

pub(super) fn decode_nav_backup(text: &str) -> Result<NavBackup, String> {
    if text.is_empty() {
        Ok(NavBackup::Absent)
    } else {
        text.parse::<u32>()
            .map(NavBackup::Value)
            .map_err(|_| "saved gamepad navigation setting is invalid; preserving it".to_string())
    }
}

/// Disable Windows built-in XAML/UWP Gamepad-to-VirtualKey navigation
/// (`ControllerProcessor\ControllerToVKMapping`).
///
/// By default in Windows 10/11, the OS intercepts XInput gamepads inside the
/// Start Menu, Windows Settings, and UWP apps, which hides the mouse cursor
/// and forces directional arrow navigation with a thick white focus
/// rectangle. Setting `Enabled` = 0 ensures full mouse cursor control is
/// always available everywhere.
///
/// Two things this deliberately does not do:
///
/// - It only writes the current user's key. The mapping is a per-user input
///   preference; writing it under HKLM would change it for every account on
///   the machine, including accounts that never run this app.
/// - It remembers the value it replaced and puts it back when the app stops
///   or is uninstalled. Leaving a system setting turned off forever is not
///   something the user can undo from the app.
pub fn disable_windows_gamepad_navigation() -> Result<(), String> {
    // Remember the value that was there before, but only once: a later run
    // must not overwrite the backup with the value this app set itself.
    if let Some(previous) =
        reg_read_string_checked(GAMEPAD_NAV_BACKUP_KEY, GAMEPAD_NAV_BACKUP_VALUE)?
    {
        decode_nav_backup(&previous)?;
    } else {
        let backup = match reg_read_dword_checked(GAMEPAD_NAV_SUBKEY, "Enabled")? {
            Some(value) => NavBackup::Value(value),
            None => NavBackup::Absent,
        };
        if !reg_write_string(
            GAMEPAD_NAV_BACKUP_KEY,
            GAMEPAD_NAV_BACKUP_VALUE,
            &encode_nav_backup(backup),
        ) {
            return Err(
                "could not save original gamepad navigation setting; leaving Windows unchanged"
                    .into(),
            );
        }
    }
    if !reg_write_dword(GAMEPAD_NAV_SUBKEY, "Enabled", 0) {
        return Err("could not disable Windows gamepad navigation".into());
    }
    NAVIGATION_CHANGED_HERE.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// Put the gamepad-navigation setting back the way it was found.
///
/// Safe to call when the setting was never changed: without a stored backup
/// there is nothing to restore.
pub fn restore_windows_gamepad_navigation_checked() -> Result<(), String> {
    let Some(previous) = reg_read_string_checked(GAMEPAD_NAV_BACKUP_KEY, GAMEPAD_NAV_BACKUP_VALUE)?
    else {
        return Ok(());
    };
    let restored = match decode_nav_backup(&previous)? {
        NavBackup::Absent => reg_delete_value_checked(GAMEPAD_NAV_SUBKEY, "Enabled"),
        NavBackup::Value(value) if reg_write_dword(GAMEPAD_NAV_SUBKEY, "Enabled", value) => Ok(()),
        NavBackup::Value(_) => Err("could not restore original gamepad navigation value".into()),
    };
    restored?; // Keep recovery data after a failed restore.
    reg_delete_value_checked(GAMEPAD_NAV_BACKUP_KEY, GAMEPAD_NAV_BACKUP_VALUE)?;
    NAVIGATION_CHANGED_HERE.store(false, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

pub fn restore_windows_gamepad_navigation() {
    if let Err(error) = restore_windows_gamepad_navigation_checked() {
        log_debug(&format!(
            "[gamepad-navigation] restoration deferred: {error}"
        ));
    }
}
