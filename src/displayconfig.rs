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
    DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_MODE,
    DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY, QDC_ALL_PATHS, SDC_ALLOW_CHANGES, SDC_APPLY,
    SDC_SAVE_TO_DATABASE, SDC_USE_SUPPLIED_DISPLAY_CONFIG, SDC_VALIDATE,
};
use windows::Win32::Foundation::{LUID, POINTL, WIN32_ERROR};

/// The path is switched on.
const PATH_ACTIVE: u32 = 0x0000_0001;

/// The mode index that means "there is no mode here".
const MODE_IDX_INVALID: u32 = u32::MAX;

/// One screen, and the path that turns it on.
#[derive(Clone)]
struct Path {
    /// The path, as Windows describes it.
    info: DISPLAYCONFIG_PATH_INFO,
    /// The mode of the screen, if Windows gave one.
    source_mode: Option<DISPLAYCONFIG_SOURCE_MODE>,
    /// The mode the screen is driven at, if Windows gave one.
    target_mode: Option<DISPLAYCONFIG_TARGET_MODE>,
    /// Is the screen plugged in?
    available: bool,
    /// Is this the computer's own built-in screen?
    internal: bool,
}

impl Path {
    /// Is this screen switched on right now?
    fn is_on(&self) -> bool {
        self.info.sourceInfo.statusFlags & PATH_ACTIVE != 0 && self.available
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
        let sized =
            GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut path_count, &mut mode_count);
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
            let source_mode = source_mode(info, &modes);
            let target_mode = target_mode(info, &modes);
            list.push(Path {
                info: *info,
                source_mode,
                target_mode,
                available,
                internal: is_internal(info.targetInfo.outputTechnology),
            });
        }
        Ok(Setup { paths: list })
    }
}

/// The mode of the screen, if Windows gave one.
unsafe fn source_mode(
    info: &DISPLAYCONFIG_PATH_INFO,
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> Option<DISPLAYCONFIG_SOURCE_MODE> {
    let index = info.sourceInfo.Anonymous.modeInfoIdx as usize;
    let mode = modes.get(index)?;
    if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
        return None;
    }
    Some(mode.Anonymous.sourceMode)
}

/// The mode the screen is driven at, if Windows gave one.
unsafe fn target_mode(
    info: &DISPLAYCONFIG_PATH_INFO,
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> Option<DISPLAYCONFIG_TARGET_MODE> {
    let index = info.targetInfo.Anonymous.modeInfoIdx as usize;
    let mode = modes.get(index)?;
    if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_TARGET {
        return None;
    }
    Some(mode.Anonymous.targetMode)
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
    let screens: Vec<ScreenInfo> = setup.paths.iter().map(|path| path.info()).collect();
    wanted_screens(mode, &screens)
}

/// Where each screen should sit on the desktop.
///
/// The screens sit side by side for a layout that extends the desktop, and
/// all in the same place for a layout that duplicates it.
fn wanted_positions(mode: DisplayMode, widths: &[u32]) -> Vec<POINTL> {
    let mut positions = Vec::with_capacity(widths.len());
    let mut x: i32 = 0;
    for width in widths {
        let position = match mode {
            DisplayMode::Extend => POINTL { x, y: 0 },
            _ => POINTL { x: 0, y: 0 },
        };
        positions.push(position);
        x += *width as i32;
    }
    positions
}

/// Build the paths and modes that describe the layout that was asked for.
fn build(setup: &Setup, mode: DisplayMode, wanted: &[usize]) -> (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>) {
    let widths: Vec<u32> = wanted
        .iter()
        .map(|index| {
            setup.paths[*index]
                .source_mode
                .as_ref()
                .map(|source| source.width)
                .unwrap_or(0)
        })
        .collect();
    let positions = wanted_positions(mode, &widths);

    let mut paths = Vec::with_capacity(wanted.len());
    let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = Vec::new();
    // Where each source or target mode was put, so that a mode shared by
    // two paths is only listed once.
    let mut placed: Vec<(LUID, u32, i32)> = Vec::new();

    for (slot, index) in wanted.iter().enumerate() {
        let path = &setup.paths[*index];
        let mut info = path.info;

        // The source mode, with the screen put where it should be.
        info.sourceInfo.Anonymous.modeInfoIdx = match path.source_mode {
            Some(mut source) => {
                source.position = positions[slot];
                let entry = DISPLAYCONFIG_MODE_INFO {
                    infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
                    id: path.info.sourceInfo.id,
                    adapterId: path.info.sourceInfo.adapterId,
                    Anonymous: windows::Win32::Devices::Display::DISPLAYCONFIG_MODE_INFO_0 {
                        sourceMode: source,
                    },
                };
                place_mode(
                    &mut modes,
                    &mut placed,
                    entry,
                    path.info.sourceInfo.adapterId,
                    path.info.sourceInfo.id,
                    DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE.0,
                )
            }
            None => MODE_IDX_INVALID,
        };

        // The mode the screen is driven at.
        info.targetInfo.Anonymous.modeInfoIdx = match path.target_mode {
            Some(target) => {
                let entry = DISPLAYCONFIG_MODE_INFO {
                    infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
                    id: path.info.targetInfo.id,
                    adapterId: path.info.targetInfo.adapterId,
                    Anonymous: windows::Win32::Devices::Display::DISPLAYCONFIG_MODE_INFO_0 {
                        targetMode: target,
                    },
                };
                place_mode(
                    &mut modes,
                    &mut placed,
                    entry,
                    path.info.targetInfo.adapterId,
                    path.info.targetInfo.id,
                    DISPLAYCONFIG_MODE_INFO_TYPE_TARGET.0,
                )
            }
            None => MODE_IDX_INVALID,
        };

        info.sourceInfo.statusFlags |= PATH_ACTIVE;
        paths.push(info);
    }
    (paths, modes)
}

/// Put a mode in the list, or say where the one already there is.
fn place_mode(
    modes: &mut Vec<DISPLAYCONFIG_MODE_INFO>,
    placed: &mut Vec<(LUID, u32, i32)>,
    entry: DISPLAYCONFIG_MODE_INFO,
    adapter: LUID,
    id: u32,
    kind: i32,
) -> u32 {
    let key = (adapter, id, kind);
    if let Some(index) = placed.iter().position(|other| *other == key) {
        return index as u32;
    }
    modes.push(entry);
    placed.push(key);
    (modes.len() - 1) as u32
}

/// Check that the screens are the ones that were asked for.
fn verify(mode: DisplayMode, wanted: &[usize], before: &Setup, after: &Setup) -> Result<(), String> {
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
    let (paths, modes) = build(&before, mode, &wanted);

    unsafe {
        // Ask whether the change is possible before asking for it. This is
        // what keeps a change that cannot be made from leaving the screens
        // in a half-changed state.
        //
        // The virtual mode flag is not set: it says the caller knows about
        // virtual modes, and Windows expects the paths to say so too, which
        // the ones it hands out do not.
        let checked = SetDisplayConfig(
            Some(&paths),
            Some(&modes),
            SDC_VALIDATE | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
        );
        if checked != 0 {
            return Err(match checked {
                87 => "this computer cannot use that display layout".to_string(),
                120 => "that display layout is not available right now".to_string(),
                other => format!("that display layout could not be used (error {other})"),
            });
        }
        let applied = SetDisplayConfig(
            Some(&paths),
            Some(&modes),
            SDC_APPLY
                | SDC_USE_SUPPLIED_DISPLAY_CONFIG
                | SDC_ALLOW_CHANGES
                | SDC_SAVE_TO_DATABASE,
        );
        if applied != 0 {
            return Err(format!("the display layout could not be changed (error {applied})"));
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
        assert!(is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED));
        assert!(is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED));
    }

    #[test]
    fn a_screen_that_is_plugged_in_is_not_the_built_in_one() {
        assert!(!is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI));
        assert!(!is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL));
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
        assert_eq!(wanted_screens(DisplayMode::External, &screens), Vec::<usize>::new());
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
    fn extended_screens_sit_side_by_side_and_duplicates_share_a_place() {
        let widths = vec![1920, 2560];
        let extended = wanted_positions(DisplayMode::Extend, &widths);
        assert_eq!((extended[0].x, extended[0].y), (0, 0));
        assert_eq!((extended[1].x, extended[1].y), (1920, 0));

        let duplicated = wanted_positions(DisplayMode::Clone, &widths);
        assert_eq!((duplicated[0].x, duplicated[0].y), (0, 0));
        assert_eq!((duplicated[1].x, duplicated[1].y), (0, 0));
    }
}
