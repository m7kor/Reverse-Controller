//! Changing which screens are on, through the interface Windows documents.
//!
//! Windows has four display layouts, and it can be asked for any of them by
//! name:
//!
//! - the computer's own screen on its own,
//! - the other screens on their own,
//! - both, side by side,
//! - both, showing the same thing.
//!
//! This asks for a layout by naming the screens that should be on and where
//! they should sit, and lets Windows work out the modes. The rule about
//! which screen is "the computer's own" is Windows' own: it says so in the
//! output technology of the screen, and the same thing `displayswitch.exe`
//! relies on.
//!
//! Four things happen. The screens that could be on are read first. Windows
//! is then asked whether the change is possible, and it is only made if it
//! says yes. Then the change is made. Then the screens are read back to
//! confirm the change took effect. A layout Windows refuses is never applied.

use crate::actions::DisplayMode;
use windows::Win32::Devices::Display::{
    GetDisplayConfigBufferSizes, QueryDisplayConfig, SetDisplayConfig, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY, QDC_ALL_PATHS, SDC_APPLY,
    SDC_VALIDATE,
};
use windows::Win32::Foundation::WIN32_ERROR;

/// The path is switched on.
const PATH_ACTIVE: u32 = 0x0000_0001;

/// One screen, and the path that turns it on.
#[derive(Clone)]
struct Path {
    /// The path, as Windows describes it.
    info: DISPLAYCONFIG_PATH_INFO,
    /// The mode of the screen, if Windows gave one.
    /// The mode the screen is driven at, if Windows gave one.
    /// Is the screen plugged in?
    available: bool,
    /// Is this the computer's own built-in screen?
    internal: bool,
}

impl Path {
    /// Is this screen switched on right now?
    fn is_on(&self) -> bool {
        self.info.flags & PATH_ACTIVE != 0 && self.available
    }

    /// What is known about this screen.
    fn info(&self) -> ScreenInfo {
        ScreenInfo {
            available: self.available,
            on: self.is_on(),
            internal: self.internal,
        }
    }
}

/// What is known about a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScreenInfo {
    /// Is the screen plugged in?
    available: bool,
    /// Is it switched on right now?
    on: bool,
    /// Is it the computer's own screen?
    internal: bool,
}

/// Everything the computer knows about its screens.
struct Setup {
    /// Every path, whether the screen is on or off.
    paths: Vec<Path>,
}

/// Is this output the computer's own screen?
///
/// Windows says so in the output technology of the target: the built-in
/// screen is reported as `INTERNAL`, or as one of the embedded ones
/// (`LVDS`, embedded DisplayPort, embedded UDI) on machines that drive the
/// panel that way. Every other value is a screen that is plugged in.
fn is_internal(technology: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> bool {
    matches!(
        technology.0,
        x if x == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL.0
            || x == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS.0
            || x == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED.0
            || x == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED.0
    )
}

/// Read everything the computer knows about its screens.
fn read_setup() -> Result<Setup, String> {
    unsafe {
        let mut path_count: u32 = 0;
        let mut mode_count: u32 = 0;
        let sized = GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut path_count, &mut mode_count);
        if sized != WIN32_ERROR(0) {
            return Err(format!("the display setup could not be read ({sized:?})"));
        }
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![std::mem::zeroed(); path_count as usize];
        let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![std::mem::zeroed(); mode_count as usize];
        let asked = QueryDisplayConfig(
            QDC_ALL_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        );
        if asked != WIN32_ERROR(0) {
            return Err(format!("the display setup could not be read ({asked:?})"));
        }

        let mut list = Vec::new();
        for info in paths.iter().take(path_count as usize) {
            let available = info.targetInfo.targetAvailable.as_bool();
            list.push(Path {
                info: *info,
                available,
                internal: is_internal(info.targetInfo.outputTechnology),
            });
        }
        Ok(Setup { paths: list })
    }
}

/// The screens that should be on for the given layout.
///
/// For a layout that shows every screen, every plugged-in screen is used,
/// whether it is on at the moment or not — that is how a screen that was
/// switched off is brought back. For a layout that shows one kind of screen,
/// every plugged-in screen of that kind is used, for the same reason.
///
/// This is the part that can be tested without a second screen, so it is
/// kept apart from the calls into Windows.
fn wanted_screens(mode: DisplayMode, screens: &[ScreenInfo]) -> Vec<usize> {
    match mode {
        DisplayMode::Internal => screens
            .iter()
            .enumerate()
            .filter(|(_, screen)| screen.available && screen.internal)
            .map(|(index, _)| index)
            .collect(),
        DisplayMode::External => screens
            .iter()
            .enumerate()
            .filter(|(_, screen)| screen.available && !screen.internal)
            .map(|(index, _)| index)
            .collect(),
        DisplayMode::Extend | DisplayMode::Clone => screens
            .iter()
            .enumerate()
            .filter(|(_, screen)| screen.available)
            .map(|(index, _)| index)
            .collect(),
    }
}

/// The screens that should be on, worked out from the setup.
fn wanted_paths(setup: &Setup, mode: DisplayMode) -> Vec<usize> {
    let mut seen = std::collections::HashSet::new();
    let indices: Vec<usize> = setup
        .paths
        .iter()
        .enumerate()
        .filter(|(_, p)| p.available)
        .filter(|(_, p)| {
            seen.insert((
                p.info.targetInfo.adapterId.HighPart,
                p.info.targetInfo.adapterId.LowPart,
                p.info.targetInfo.id,
            ))
        })
        .map(|(i, _)| i)
        .collect();
    let screens: Vec<ScreenInfo> = indices.iter().map(|i| setup.paths[*i].info()).collect();
    wanted_screens(mode, &screens)
        .into_iter()
        .map(|i| indices[i])
        .collect()
}

/// Check that the screens are the ones that were asked for.
fn verify(
    mode: DisplayMode,
    wanted: &[usize],
    before: &Setup,
    after: &Setup,
) -> Result<(), String> {
    if after.paths.iter().filter(|path| path.is_on()).count() == 0 {
        return Err("the screens were all turned off afterwards".to_string());
    }
    let wanted_internal = wanted
        .iter()
        .filter(|index| before.paths[**index].internal)
        .count();
    let wanted_external = wanted.len() - wanted_internal;
    let internal = after
        .paths
        .iter()
        .filter(|path| path.is_on() && path.internal)
        .count();
    let external = after
        .paths
        .iter()
        .filter(|path| path.is_on() && !path.internal)
        .count();
    match mode {
        DisplayMode::Internal => {
            if external != 0 {
                return Err("another screen was left on".to_string());
            }
            if internal != wanted_internal {
                return Err("the built-in screen did not come on".to_string());
            }
        }
        DisplayMode::External => {
            if internal != 0 {
                return Err("the built-in screen was left on".to_string());
            }
            if external != wanted_external {
                return Err("the external screen did not come on".to_string());
            }
        }
        DisplayMode::Extend | DisplayMode::Clone => {
            if internal + external != wanted.len() {
                return Err("a different number of screens came on".to_string());
            }
        }
    }
    Ok(())
}

/// Change which screens are on.
///
/// The change is checked with Windows first, so a change that is not
/// possible is refused with a message rather than attempted. The screens
/// are read back afterwards to confirm the change happened.
pub fn apply(mode: DisplayMode) -> Result<(), String> {
    let before = read_setup()?;
    let wanted = wanted_paths(&before, mode);
    if wanted.is_empty() {
        // There is nothing to switch to. A computer with no built-in screen
        // asked for the built-in screen on its own is left as it is, which
        // is what Windows' own tool does with the same request.
        return Ok(());
    }
    use windows::Win32::Devices::Display::{
        SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL, SDC_TOPOLOGY_INTERNAL,
    };
    let topology = match mode {
        DisplayMode::Internal => SDC_TOPOLOGY_INTERNAL,
        DisplayMode::External => SDC_TOPOLOGY_EXTERNAL,
        DisplayMode::Extend => SDC_TOPOLOGY_EXTEND,
        DisplayMode::Clone => SDC_TOPOLOGY_CLONE,
    };
    unsafe {
        let checked = SetDisplayConfig(None, None, SDC_VALIDATE | topology);
        if checked != 0 {
            return Err(format!(
                "display layout validation failed (error {checked})"
            ));
        }
        let applied = SetDisplayConfig(None, None, SDC_APPLY | topology);
        if applied != 0 {
            return Err(format!("display layout change failed (error {applied})"));
        }
    }
    let after = read_setup()?;
    verify(mode, &wanted, &before, &after)
}

/// The screens that are switched on, for showing to the user.
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_OTHER,
    };

    fn screen(available: bool, on: bool, internal: bool) -> ScreenInfo {
        ScreenInfo {
            available,
            on,
            internal,
        }
    }

    #[test]
    fn the_built_in_screen_is_the_one_windows_calls_internal() {
        // The value is the one the SDK gives.
        assert_eq!(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL.0, -2147483648i32);
        assert!(is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL));
        assert!(is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS));
        assert!(is_internal(
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
        ));
        assert!(is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED));
    }

    #[test]
    fn a_screen_that_is_plugged_in_is_not_the_built_in_one() {
        assert!(!is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI));
        assert!(!is_internal(
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL
        ));
        assert!(!is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_OTHER));
    }

    #[test]
    fn pc_screen_only_keeps_the_built_in_screen() {
        let screens = vec![screen(true, true, true), screen(true, true, false)];
        assert_eq!(wanted_screens(DisplayMode::Internal, &screens), vec![0]);
    }

    #[test]
    fn pc_screen_only_brings_the_built_in_screen_back_on() {
        // The built-in screen is off at the moment, and asking for it alone
        // has to turn it back on.
        let screens = vec![screen(true, false, true), screen(true, true, false)];
        assert_eq!(wanted_screens(DisplayMode::Internal, &screens), vec![0]);
    }

    #[test]
    fn external_only_keeps_the_plugged_in_screens() {
        let screens = vec![screen(true, true, true), screen(true, true, false)];
        assert_eq!(wanted_screens(DisplayMode::External, &screens), vec![1]);
    }

    #[test]
    fn external_only_brings_a_plugged_in_screen_back_on() {
        // The built-in screen is on and the external one is plugged in but
        // off, which is the projector case: asking for the external screen
        // alone has to turn it on.
        let screens = vec![screen(true, true, true), screen(true, false, false)];
        assert_eq!(wanted_screens(DisplayMode::External, &screens), vec![1]);
    }

    #[test]
    fn extend_and_duplicate_keep_every_screen_that_is_on() {
        let screens = vec![screen(true, true, true), screen(true, true, false)];
        assert_eq!(wanted_screens(DisplayMode::Extend, &screens), vec![0, 1]);
        assert_eq!(wanted_screens(DisplayMode::Clone, &screens), vec![0, 1]);
    }

    #[test]
    fn extending_turns_on_a_screen_that_is_plugged_in_but_off() {
        // Plugging in a monitor and asking for Extend has to bring it on,
        // the same way Windows' own display switch does.
        let screens = vec![screen(true, true, true), screen(true, false, false)];
        assert_eq!(wanted_screens(DisplayMode::Extend, &screens), vec![0, 1]);
        assert_eq!(wanted_screens(DisplayMode::Clone, &screens), vec![0, 1]);
    }

    #[test]
    fn a_screen_that_is_not_plugged_in_is_left_out() {
        let screens = vec![screen(true, true, true), screen(false, false, false)];
        assert_eq!(wanted_screens(DisplayMode::Extend, &screens), vec![0]);
        assert_eq!(
            wanted_screens(DisplayMode::External, &screens),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn a_desktop_has_no_built_in_screen_to_switch_to() {
        let screens = vec![screen(true, true, false)];
        assert!(wanted_screens(DisplayMode::Internal, &screens).is_empty());
        assert_eq!(wanted_screens(DisplayMode::External, &screens), vec![0]);
    }

    #[test]
    fn a_machine_with_no_screens_at_all_is_handled() {
        assert!(wanted_screens(DisplayMode::Internal, &[]).is_empty());
        assert!(wanted_screens(DisplayMode::Extend, &[]).is_empty());
    }

    #[test]
    #[ignore = "changes the display setup, so it is run by hand"]
    fn the_four_layouts_can_be_asked_for() {
        // The same four requests that the program makes when the user
        // presses the buttons. Each one has to succeed and leave the
        // screens working.
        for mode in [
            DisplayMode::Internal,
            DisplayMode::External,
            DisplayMode::Extend,
            DisplayMode::Clone,
        ] {
            let result = apply(mode);
            println!("{mode:?} -> {result:?}");
            assert!(result.is_ok(), "the {mode:?} layout should work");
            let setup = read_setup().expect("the screens can be read back");
            let on = setup.paths.iter().filter(|path| path.is_on()).count();
            println!("   {on} screen(s) on afterwards");
            assert!(on > 0, "at least one screen has to stay on");
        }
    }

    #[test]
    fn activity_belongs_to_the_path_not_its_source() {
        let mut info: DISPLAYCONFIG_PATH_INFO = unsafe { std::mem::zeroed() };
        info.sourceInfo.statusFlags = 1;
        let mut path = Path {
            info,
            available: true,
            internal: false,
        };
        assert!(!path.is_on());
        path.info.flags = PATH_ACTIVE;
        path.info.sourceInfo.statusFlags = 0;
        assert!(path.is_on());
    }

    #[test]
    fn a_target_is_requested_once_even_with_several_possible_sources() {
        let mut info: DISPLAYCONFIG_PATH_INFO = unsafe { std::mem::zeroed() };
        info.targetInfo.id = 7;
        let path = Path {
            info,
            available: true,
            internal: false,
        };
        let setup = Setup {
            paths: vec![path.clone(), path],
        };
        assert_eq!(wanted_paths(&setup, DisplayMode::Extend).len(), 1);
    }
}
