//! Window actions (pin, roll up, opacity, maximize, minimize, close, restore).

use super::*;

/// Toggle WS_EX_TOPMOST (Pin window on top) with OSD alert.
pub fn toggle_topmost(root: HWND) -> bool {
    if !window_alive(root) {
        return false;
    }
    unsafe {
        let style = GetWindowLongPtrW(root, GWL_EXSTYLE);
        let is_topmost = (style as usize & WS_EX_TOPMOST) != 0;
        let new_pos = if is_topmost {
            HWND_NOTOPMOST as HWND
        } else {
            HWND_TOPMOST as HWND
        };
        let asynchronous = window_pos_async_flag(root) != 0;
        if SetWindowPos(
            root,
            new_pos,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | window_pos_async_flag(root),
        ) == 0
        {
            crate::platform::log_debug(&format!(
                "[altsnap] topmost change rejected by Win32: {}",
                GetLastError()
            ));
            return is_topmost;
        }
        // Win32 can report a successful request even if the actual topmost
        // status was not changed (notably for a hidden/inactive HWND). A
        // same-thread request is synchronous, so inspect the actual style
        // before announcing success. A foreign GUI thread must remain async:
        // its returned BOOL only acknowledges queuing, not completion.
        let record_pin = |pinned: bool| {
            let mut pins = PINNED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
            let set = pins.get_or_insert_with(std::collections::HashSet::new);
            set.retain(|id| crate::win32::is_window(*id as HWND));
            if pinned {
                set.insert(root as usize);
            } else {
                set.remove(&(root as usize));
            }
        };
        if !asynchronous {
            let observed = GetWindowLongPtrW(root, GWL_EXSTYLE) as usize & WS_EX_TOPMOST != 0;
            if observed == is_topmost {
                crate::platform::log_debug(
                    "[altsnap] topmost request acknowledged but not applied by Win32",
                );
                return is_topmost;
            }
        } else {
            record_pin(!is_topmost);
            crate::osd::show_info(
                "📌",
                &crate::osd::tr("Pin change requested", "طُلب تغيير تثبيت النافذة"),
                &crate::osd::tr(
                    "Waiting for the target window to apply the request",
                    "بانتظار تطبيق الطلب من النافذة المستهدفة",
                ),
            );
            return !is_topmost;
        }
        record_pin(!is_topmost);
        if is_topmost {
            crate::osd::show_info(
                "📌",
                &crate::osd::tr("Always on Top: OFF", "دائماً في المقدمة: متوقف"),
                &crate::osd::tr("Window is no longer pinned", "النافذة لم تبقَ مثبّتة"),
            );
            false
        } else {
            crate::osd::show_info(
                "📌",
                &crate::osd::tr("Always on Top: ON", "دائماً في المقدمة: مفعّل"),
                &crate::osd::tr(
                    "Window pinned on top of other windows",
                    "النافذة مثبّتة فوق النوافذ الأخرى",
                ),
            );
            true
        }
    }
}

/// Roll up / Shade window to only its titlebar height (~32px) and back.
pub fn toggle_roll_up(root: HWND) {
    if !window_alive(root) {
        return;
    }
    unsafe {
        let id = root as usize;
        // Never `unwrap()` a mutex here: this runs inside the low-level mouse
        // hook, and a panic in an `extern "system"` callback aborts the
        // process — which would leave the user without a mouse. A poisoned
        // lock still holds the data we need, so recover from it instead.
        let mut rolled_map = ROLLED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        let map = rolled_map.get_or_insert_with(HashMap::new);
        prune_dead_windows(map);

        let Some((left, top, right, bottom)) = crate::win32::get_window_rect(root) else {
            return;
        };
        let rect = RECT {
            left,
            top,
            right,
            bottom,
        };
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return;
        }
        let orig_h = map.get(&id).copied();
        let new_h = orig_h.unwrap_or(32);
        if SetWindowPos(
            root,
            std::ptr::null_mut(),
            rect.left,
            rect.top,
            rect.right - rect.left,
            new_h,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | window_pos_async_flag(root),
        ) == 0
        {
            // A failed native request is not a completed logical toggle.
            // Keep the remembered original size for a later retry.
            crate::platform::log_debug(&format!(
                "[altsnap] roll/unroll request rejected by Win32: {}",
                GetLastError()
            ));
            return;
        }
        if orig_h.is_some() {
            map.remove(&id);
            crate::osd::show_info(
                "🗔",
                &crate::osd::tr("Unrolled Window", "نافذة مفرودة"),
                &crate::osd::tr(
                    "Restored original window height",
                    "تمت استعادة ارتفاع النافذة الأصلي",
                ),
            );
        } else {
            map.insert(id, rect.bottom - rect.top);
            crate::osd::show_info(
                "🗔",
                &crate::osd::tr("Rolled Up Window", "نافذة مطويّة"),
                &crate::osd::tr("Shaded to title bar", "طُويت إلى شريط العنوان"),
            );
        }
    }
}

/// Drop the entries whose window has gone.
///
/// Windows reuses window handles, so a window that was closed leaves an
/// entry behind — and a later window that gets the same handle would
/// inherit it, coming up with the transparency or the rolled-up height of
/// a window that has nothing to do with it. The map would also grow for
/// as long as the app runs.
fn prune_dead_windows<T>(map: &mut HashMap<usize, T>) {
    map.retain(|id, _| crate::win32::is_window(*id as HWND));
}

/// Cycle or step window transparency (opacity between 30% and 100%).
pub fn cycle_transparency(root: HWND, step_percent: u8) {
    if root.is_null() {
        return;
    }
    let id = root as usize;
    // Never `unwrap()` a mutex here: this can run inside the low-level mouse
    // hook, and a panic in an `extern "system"` callback aborts the process.
    let mut op_map = WINDOW_OPACITY.lock().unwrap_or_else(|e| e.into_inner());
    let map = op_map.get_or_insert_with(HashMap::new);
    prune_dead_windows(map);
    let cur_alpha = if owns_layered_style(root) {
        *map.get(&id).unwrap_or(&255)
    } else {
        255
    };

    let step = ((step_percent as f32 / 100.0) * 255.0).round() as u8;
    let next_alpha = if cur_alpha <= 76 {
        255
    } else {
        cur_alpha.saturating_sub(step).max(76)
    };

    if !set_window_opacity(root, next_alpha) {
        notify_later(
            "👻",
            crate::osd::tr("Opacity unchanged", "لم تتغير الشفافية"),
            crate::osd::tr(
                "This window manages its own transparency or refused the change",
                "النافذة تدير شفافيتها بنفسها أو رفضت التغيير",
            ),
        );
        return; // Existing app-owned layered surfaces must remain untouched.
    }
    map.insert(id, next_alpha);
    let pct = ((next_alpha as f32 / 255.0) * 100.0).round() as u32;
    notify_later(
        "👻",
        crate::osd::tr(
            &format!("Transparency: {pct}%"),
            &format!("الشفافية: {pct}%"),
        ),
        crate::osd::tr("Window opacity adjusted", "تم تعديل شفافية النافذة"),
    );
}

/// Show a notification from a worker thread.
///
/// The low-level mouse hook runs on the system's input thread: building
/// strings and posting a message there delays every mouse event, and
/// Windows silently removes a hook that overruns its timeout. The HUD has
/// its own thread, so the message is handed over from a short-lived worker.
fn notify_later(icon: &'static str, title: String, subtitle: String) {
    std::thread::Builder::new()
        .name("cc-altsnap-notify".into())
        .spawn(move || crate::osd::show_info(icon, &title, &subtitle))
        .ok();
}

fn layered_owner_property() -> Vec<u16> {
    format!("ReverseController.LayeredOwner.{}", std::process::id())
        .encode_utf16()
        .chain(Some(0))
        .collect()
}
#[link(name = "user32")]
extern "system" {
    fn GetPropW(hwnd: HWND, name: *const u16) -> *mut c_void;
    fn SetPropW(hwnd: HWND, name: *const u16, value: *mut c_void) -> BOOL;
    fn RemovePropW(hwnd: HWND, name: *const u16) -> *mut c_void;
}
pub(super) fn owns_layered_style(root: HWND) -> bool {
    unsafe { GetPropW(root, layered_owner_property().as_ptr()) as usize == 1 }
}

/// Only modify layered rendering which this process added itself. Window
/// properties disappear on destruction, so a reused HWND cannot inherit ownership.
/// Preexisting layered surfaces (including UpdateLayeredWindow apps) are refused.
pub fn set_window_opacity(root: HWND, alpha: u8) -> bool {
    if root.is_null() {
        return false;
    }
    unsafe {
        let style = GetWindowLongPtrW(root, GWL_EXSTYLE);
        let owned = owns_layered_style(root);
        let layered = style & WS_EX_LAYERED as isize != 0;
        if layered && !owned {
            return false;
        }
        let property = layered_owner_property();
        if alpha == 255 {
            if owned {
                SetWindowLongPtrW(root, GWL_EXSTYLE, style & !(WS_EX_LAYERED as isize));
                if GetWindowLongPtrW(root, GWL_EXSTYLE) & WS_EX_LAYERED as isize != 0 {
                    return false;
                }
                RemovePropW(root, property.as_ptr());
            }
        } else {
            if !owned {
                if SetPropW(root, property.as_ptr(), std::ptr::dangling_mut::<c_void>()) == 0 {
                    return false;
                }
                SetWindowLongPtrW(root, GWL_EXSTYLE, style | WS_EX_LAYERED as isize);
            }
            if SetLayeredWindowAttributes(root, 0, alpha, LWA_ALPHA) == 0 {
                if !owned {
                    SetWindowLongPtrW(root, GWL_EXSTYLE, style);
                    RemovePropW(root, property.as_ptr());
                }
                return false;
            }
        }
        SetWindowPos(
            root,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE
                | SWP_NOSIZE
                | SWP_NOZORDER
                | SWP_NOACTIVATE
                | SWP_FRAMECHANGED
                | SWP_ASYNCWINDOWPOS,
        );
        true
    }
}

/// Restore rolled-up height, modified opacity, and topmost flags for windows
/// that this process changed. Windows that were already topmost externally are
/// never touched.
pub fn restore_modified_windows() {
    let rolled: Vec<(usize, i32)> = {
        let mut guard = ROLLED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .take()
            .map(|m| m.into_iter().collect())
            .unwrap_or_default()
    };
    for (id, orig_h) in rolled {
        let root = id as HWND;
        if !window_alive(root) {
            continue;
        }
        if let Some((left, top, right, bottom)) = crate::win32::get_window_rect(root) {
            let rect = RECT {
                left,
                top,
                right,
                bottom,
            };
            if rect.right > rect.left {
                let _ = unsafe {
                    SetWindowPos(
                        root,
                        std::ptr::null_mut(),
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        orig_h,
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | window_pos_async_flag(root),
                    )
                };
            }
        }
    }

    let opaque: Vec<usize> = {
        let mut guard = WINDOW_OPACITY.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .take()
            .map(|m| m.into_keys().collect())
            .unwrap_or_default()
    };
    for id in opaque {
        let root = id as HWND;
        if window_alive(root) {
            let _ = set_window_opacity(root, 255);
        }
    }

    let pinned: Vec<usize> = {
        let mut guard = PINNED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .take()
            .map(|s| s.into_iter().collect())
            .unwrap_or_default()
    };
    for id in pinned {
        let root = id as HWND;
        if !window_alive(root) {
            continue;
        }
        unsafe {
            let _ = SetWindowPos(
                root,
                HWND_NOTOPMOST as HWND,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | window_pos_async_flag(root),
            );
        }
    }
}

/// Lower window to the bottom of the z-order (Send to Back).
pub fn lower_window(root: HWND) {
    if root.is_null() {
        return;
    }
    unsafe {
        SetWindowPos(
            root,
            HWND_BOTTOM as HWND,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
        crate::osd::show_info(
            "⬇",
            &crate::osd::tr("Send to Back", "أُرسلت إلى الخلف"),
            &crate::osd::tr(
                "Window sent to bottom of desktop stack",
                "أُرسلت النافذة إلى أسفل النوافذ",
            ),
        );
    }
}

/// Toggle maximize/restore on window.
pub fn toggle_maximize(root: HWND) {
    if root.is_null() {
        return;
    }
    unsafe {
        if IsZoomed(root) != 0 {
            ShowWindowAsync(root, SW_RESTORE);
        } else {
            ShowWindowAsync(root, SW_MAXIMIZE);
        }
    }
}

/// Minimize window under cursor.
pub fn minimize_window(root: HWND) {
    if root.is_null() {
        return;
    }
    unsafe {
        ShowWindowAsync(root, SW_MINIMIZE);
    }
}

/// Close window gracefully under cursor via WM_CLOSE.
pub fn close_window(root: HWND) {
    if root.is_null() {
        return;
    }
    crate::win32::post_message(root, WM_CLOSE, 0, 0);
}
