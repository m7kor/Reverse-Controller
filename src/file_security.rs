//! Conservative ACL checks for files allowed to start with elevated rights.
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path};

type Ptr = *mut c_void;
#[repr(C)]
struct AceHeader {
    kind: u8,
    flags: u8,
    size: u16,
}
#[repr(C)]
struct Acl {
    revision: u8,
    reserved: u8,
    size: u16,
    count: u16,
    reserved2: u16,
}
#[link(name = "advapi32")]
extern "system" {
    fn GetNamedSecurityInfoW(
        name: *const u16,
        kind: u32,
        info: u32,
        owner: *mut Ptr,
        group: *mut Ptr,
        dacl: *mut *mut Acl,
        sacl: Ptr,
        descriptor: *mut Ptr,
    ) -> u32;
    fn GetAce(acl: *const Acl, index: u32, ace: *mut Ptr) -> i32;
    fn ConvertSidToStringSidW(sid: Ptr, text: *mut *mut u16) -> i32;
    fn LookupAccountNameW(
        system: *const u16,
        name: *const u16,
        sid: Ptr,
        bytes: *mut u32,
        domain: *mut u16,
        chars: *mut u32,
        kind: *mut u32,
    ) -> i32;
    fn OpenProcessToken(process: Ptr, access: u32, token: *mut Ptr) -> i32;
    fn GetTokenInformation(token: Ptr, class: u32, info: Ptr, bytes: u32, needed: *mut u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(ptr: Ptr) -> Ptr;
    fn GetCurrentProcess() -> Ptr;
}

unsafe fn close_handle(handle: Ptr) {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    let _ = CloseHandle(HANDLE(handle));
}

unsafe fn sid_text(sid: Ptr) -> Option<String> {
    if sid.is_null() {
        return None;
    }
    let mut text = std::ptr::null_mut();
    if ConvertSidToStringSidW(sid, &mut text) == 0 {
        return None;
    }
    let mut len = 0;
    while *text.add(len) != 0 {
        len += 1;
    }
    let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
    LocalFree(text as Ptr);
    Some(result)
}

pub fn account_sid(name: &str) -> Option<String> {
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let (mut bytes, mut chars, mut kind) = (0, 0, 0);
        LookupAccountNameW(
            std::ptr::null(),
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut bytes,
            std::ptr::null_mut(),
            &mut chars,
            &mut kind,
        );
        if bytes == 0 {
            return None;
        }
        let mut sid = vec![0u64; (bytes as usize).div_ceil(8)];
        let mut domain = vec![0u16; chars as usize];
        if LookupAccountNameW(
            std::ptr::null(),
            name.as_ptr(),
            sid.as_mut_ptr() as Ptr,
            &mut bytes,
            domain.as_mut_ptr(),
            &mut chars,
            &mut kind,
        ) == 0
        {
            return None;
        }
        sid_text(sid.as_mut_ptr() as Ptr)
    }
}

pub fn current_user_sid() -> Option<String> {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 8, &mut token) == 0 {
            return None;
        }
        token_user_sid(token)
    }
}

unsafe fn token_user_sid(token: Ptr) -> Option<String> {
    struct Token(Ptr);
    impl Drop for Token {
        fn drop(&mut self) {
            unsafe {
                close_handle(self.0);
            }
        }
    }
    let _guard = Token(token);
    let mut needed = 0;
    GetTokenInformation(token, 1, std::ptr::null_mut(), 0, &mut needed);
    if needed == 0 {
        return None;
    }
    let mut data = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    if GetTokenInformation(token, 1, data.as_mut_ptr() as Ptr, needed, &mut needed) == 0 {
        return None;
    }
    sid_text(*(data.as_ptr() as *const Ptr))
}

/// SID of the interactive desktop session owner (from Explorer's shell window).
/// Returns `None` if no shell window is available.
pub fn session_user_sid() -> Option<String> {
    #[link(name = "user32")]
    extern "system" {
        fn GetShellWindow() -> Ptr;
        fn GetWindowThreadProcessId(hwnd: Ptr, pid: *mut u32) -> u32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Ptr;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const TOKEN_QUERY: u32 = 0x0008;
    unsafe {
        let shell = GetShellWindow();
        if shell.is_null() {
            return None;
        }
        let mut pid = 0u32;
        if GetWindowThreadProcessId(shell, &mut pid) == 0 || pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        struct Proc(Ptr);
        impl Drop for Proc {
            fn drop(&mut self) {
                unsafe {
                    close_handle(self.0);
                }
            }
        }
        let _proc = Proc(process);
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        token_user_sid(token)
    }
}

/// True only when both SIDs are known and belong to different accounts
/// (for example, a standard user elevated with another administrator's password).
pub fn sids_mismatch(current: Option<&str>, session: Option<&str>) -> bool {
    match (current, session) {
        (Some(c), Some(s)) => !c.eq_ignore_ascii_case(s),
        _ => false,
    }
}

/// True when this process runs under a different account than the signed-in
/// desktop session user.
pub fn is_different_user_than_session() -> bool {
    sids_mismatch(current_user_sid().as_deref(), session_user_sid().as_deref())
}

fn privileged(sid: &str, installer: Option<&str>) -> bool {
    sid == "S-1-5-18" || sid == "S-1-5-32-544" || installer == Some(sid)
}

/// Query what Windows actually granted; a build flag alone is not UIAccess.
#[cfg(feature = "gui")]
pub fn has_ui_access() -> bool {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 8, &mut token) == 0 {
            return false;
        }
        let mut value = 0u32;
        let mut needed = 0;
        let ok = GetTokenInformation(token, 26, &mut value as *mut u32 as Ptr, 4, &mut needed);
        close_handle(token);
        ok != 0 && value != 0
    }
}

pub fn protected(path: &Path) -> bool {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let installer = account_sid("NT SERVICE\\TrustedInstaller");
    unsafe {
        let mut descriptor = std::ptr::null_mut();
        let mut owner = std::ptr::null_mut();
        let mut dacl = std::ptr::null_mut();
        if GetNamedSecurityInfoW(
            name.as_ptr(),
            1,
            1 | 4,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        ) != 0
        {
            return false;
        }
        struct Descriptor(Ptr);
        impl Drop for Descriptor {
            fn drop(&mut self) {
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
        let _guard = Descriptor(descriptor);
        if dacl.is_null()
            || !sid_text(owner).is_some_and(|sid| privileged(&sid, installer.as_deref()))
        {
            return false;
        }
        const WRITE: u32 =
            0x1000_0000 | 0x4000_0000 | 0x0004_0000 | 0x0008_0000 | 0x0001_0000 | 2 | 4 | 0x40;
        for i in 0..(*dacl).count {
            let mut raw = std::ptr::null_mut();
            if GetAce(dacl, i as u32, &mut raw) == 0 || raw.is_null() {
                return false;
            }
            let header = &*(raw as *const AceHeader);
            if header.flags & 8 != 0 || header.kind == 1 {
                continue;
            } // inherit-only or DENY
            if header.size < 8 {
                return false;
            }
            let mask = *((raw as *const u8).add(4) as *const u32);
            if mask & WRITE == 0 {
                continue;
            }
            // Unknown/object/callback ACEs are not proof of safety.
            if header.kind != 0
                || !sid_text((raw as *mut u8).add(8) as Ptr)
                    .is_some_and(|sid| privileged(&sid, installer.as_deref()))
            {
                return false;
            }
        }
        true
    }
}

/// Establish an administrator-owned DACL instead of trusting a pre-existing folder.
/// Called only by the elevated installer for its known Program Files paths.
pub fn protect_install_path(path: &Path) -> std::io::Result<()> {
    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text: *const u16,
            revision: u32,
            descriptor: *mut Ptr,
            size: *mut u32,
        ) -> i32;
        fn GetSecurityDescriptorOwner(descriptor: Ptr, owner: *mut Ptr, defaulted: *mut i32)
            -> i32;
        fn GetSecurityDescriptorDacl(
            descriptor: Ptr,
            present: *mut i32,
            acl: *mut *mut Acl,
            defaulted: *mut i32,
        ) -> i32;
        fn SetNamedSecurityInfoW(
            name: *const u16,
            kind: u32,
            info: u32,
            owner: Ptr,
            group: Ptr,
            dacl: *const Acl,
            sacl: Ptr,
        ) -> u32;
    }
    let sddl: Vec<u16> = "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;GRGX;;;BU)"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut descriptor = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        struct Guard(Ptr);
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
        let _guard = Guard(descriptor);
        let mut owner = std::ptr::null_mut();
        let mut dacl = std::ptr::null_mut();
        let (mut present, mut defaulted) = (0, 0);
        if GetSecurityDescriptorOwner(descriptor, &mut owner, &mut defaulted) == 0
            || GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted) == 0
            || present == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let error = SetNamedSecurityInfoW(
            name.as_ptr(),
            1,
            1 | 4 | 0x8000_0000,
            owner,
            std::ptr::null_mut(),
            dacl,
            std::ptr::null_mut(),
        );
        if error != 0 {
            return Err(std::io::Error::from_raw_os_error(error as i32));
        }
    }
    if !protected(path) {
        return Err(std::io::Error::other(
            "could not verify protected installation permissions",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mismatched_process_and_session_sids_are_detected() {
        assert!(!sids_mismatch(
            Some("S-1-5-21-1-1001"),
            Some("S-1-5-21-1-1001")
        ));
        assert!(!sids_mismatch(
            Some("S-1-5-21-1-1001"),
            Some("s-1-5-21-1-1001")
        ));
        assert!(sids_mismatch(
            Some("S-1-5-21-1-500"),
            Some("S-1-5-21-1-1001")
        ));
        assert!(!sids_mismatch(Some("S-1-5-21-1-500"), None));
        assert!(!sids_mismatch(None, Some("S-1-5-21-1-1001")));
        assert!(!sids_mismatch(None, None));
    }

    #[test]
    fn ordinary_users_and_missing_paths_are_not_elevation_targets() {
        assert!(!privileged("S-1-5-21-1-2-3-1001", None));
        assert!(privileged("S-1-5-32-544", None));
        assert!(!protected(
            &std::env::temp_dir().join("missing-elevation-target.exe")
        ));
    }
}
