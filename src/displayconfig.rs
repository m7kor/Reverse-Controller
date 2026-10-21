//! Choosing which displays are on the desktop, and how they are arranged.
//!
//! This is what the `displayswitch` command-line tool does, reached
//! through the display configuration API instead: the active paths are
//! asked for, the ones that should stay are worked out, and the result is
//! handed back. Nothing is run from a command line, and nothing is written
//! to the registry.


/// A locally unique identifier.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Luid {
    low_part: u32,
    high_part: i32,
}

/// A fraction.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rational {
    numerator: u32,
    denominator: u32,
}

/// A size in pixels.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Region2D {
    cx: u32,
    cy: u32,
}

/// A point in pixels.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct PointL {
    x: i32,
    y: i32,
}

/// The timing of a video signal.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VideoSignalInfo {
    pixel_rate: u64,
    h_sync_freq: Rational,
    v_sync_freq: Rational,
    active_size: Region2D,
    total_size: Region2D,
    additional_signal_info: u32,
    scan_line_ordering: u32,
}

/// The mode a target runs at.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TargetMode {
    video_signal_info: VideoSignalInfo,
}

/// The mode a source runs at, and where it sits.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SourceMode {
    width: u32,
    height: u32,
    pixel_format: u32,
    position: PointL,
}

/// One mode of a display.
///
/// The mode itself is a target mode or a source mode, depending on
/// `info_type`. It is kept as bytes because the two have different shapes
/// and Rust cannot derive the traits a union would need.
#[repr(C)]
#[derive(Clone, Copy)]
struct ModeInfo {
    info_type: u32,
    id: u32,
    adapter_id: Luid,
    mode: [u8; 48],
}

impl ModeInfo {
    fn target(id: u32, adapter_id: Luid, mode: TargetMode) -> ModeInfo {
        let mut info = ModeInfo {
            info_type: MODE_INFO_TYPE_TARGET,
            id,
            adapter_id,
            mode: [0; 48],
        };
        unsafe {
            std::ptr::write_unaligned(info.mode.as_mut_ptr() as *mut TargetMode, mode);
        }
        info
    }

    fn source(id: u32, adapter_id: Luid, mode: SourceMode) -> ModeInfo {
        let mut info = ModeInfo {
            info_type: MODE_INFO_TYPE_SOURCE,
            id,
            adapter_id,
            mode: [0; 48],
        };
        unsafe {
            std::ptr::write_unaligned(info.mode.as_mut_ptr() as *mut SourceMode, mode);
        }
        info
    }

    fn as_target(&self) -> TargetMode {
        unsafe { std::ptr::read_unaligned(self.mode.as_ptr() as *const TargetMode) }
    }

    fn as_source(&self) -> SourceMode {
        unsafe { std::ptr::read_unaligned(self.mode.as_ptr() as *const SourceMode) }
    }
}

/// The source end of a display path.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PathSourceInfo {
    adapter_id: Luid,
    id: u32,
    mode_info_idx: u32,
    status_flags: u32,
}

/// The target end of a display path.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PathTargetInfo {
    adapter_id: Luid,
    id: u32,
    mode_info_idx: u32,
    output_technology: u32,
    rotation: u32,
    scaling: u32,
    refresh_rate: Rational,
    scan_line_ordering: u32,
    target_available: i32,
    status_flags: u32,
}

/// One display path: a source on an adapter, and the target it drives.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PathInfo {
    source_info: PathSourceInfo,
    target_info: PathTargetInfo,
    flags: u32,
}

// The layouts below are what Windows itself uses; a mistake here would
// hand the system a structure of the wrong size, so they are checked when
// the program is built.
const _: () = assert!(std::mem::size_of::<Luid>() == 8);
const _: () = assert!(std::mem::size_of::<SourceMode>() == 20);
const _: () = assert!(std::mem::size_of::<TargetMode>() == 48);
const _: () = assert!(std::mem::size_of::<ModeInfo>() == 64);
const _: () = assert!(std::mem::size_of::<PathSourceInfo>() == 20);
const _: () = assert!(std::mem::size_of::<PathTargetInfo>() == 48);
const _: () = assert!(std::mem::size_of::<PathInfo>() == 72);

/// `QDC_ONLY_ACTIVE_PATHS`
const QDC_ONLY_ACTIVE_PATHS: u32 = 0x0000_0002;
/// `DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE`
const MODE_INFO_TYPE_SOURCE: u32 = 1;
/// `DISPLAYCONFIG_MODE_INFO_TYPE_TARGET`
const MODE_INFO_TYPE_TARGET: u32 = 2;
/// `DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL` — the panel built into the
/// machine, as opposed to one that is plugged in.
const OUTPUT_TECHNOLOGY_INTERNAL: u32 = 0x8000_0000;

/// How the displays should be arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Only the display built into the machine.
    InternalOnly,
    /// Every display except the one built into the machine.
    ExternalOnly,
    /// Every display, side by side.
    Extend,
    /// Every display, showing the same picture.
    Duplicate,
}

/// One display, as the configuration API describes it.
#[derive(Clone, Copy)]
struct Display {
    path: PathInfo,
    source: SourceMode,
    target: TargetMode,
    internal: bool,
}

fn query() -> Result<Vec<Display>, String> {
    #[link(name = "user32")]
    extern "system" {
        fn GetDisplayConfigBufferSizes(
            flags: u32,
            num_path_array_elements: *mut u32,
            num_mode_info_array_elements: *mut u32,
        ) -> i32;
        fn QueryDisplayConfig(
            flags: u32,
            num_path_array_elements: *mut u32,
            path_array: *mut PathInfo,
            num_mode_info_array_elements: *mut u32,
            mode_info_array: *mut ModeInfo,
            current_topology_id: *mut u32,
        ) -> i32;
    }
    // The sizes are asked for first: the mode list covers every mode the
    // adapters offer, which is far longer than the handful of paths that are
    // in use.
    let mut path_count: u32 = 0;
    let mut mode_count: u32 = 0;
    let hr = unsafe {
        GetDisplayConfigBufferSizes(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            &mut mode_count,
        )
    };
    if hr != 0 {
        return Err(format!("could not ask for the display setup (error {hr})"));
    }
    if path_count == 0 || mode_count == 0 {
        return Err("no display setup to work with".to_string());
    }
    let mut paths = vec![PathInfo::default(); path_count as usize];
    let mut modes = vec![
        ModeInfo {
            info_type: 0,
            id: 0,
            adapter_id: Luid::default(),
            mode: [0; 48],
        };
        mode_count as usize
    ];
    let hr = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            std::ptr::null_mut(),
        )
    };
    if hr != 0 {
        return Err(format!("could not read the display setup (error {hr})"));
    }
    paths.truncate(path_count as usize);
    modes.truncate(mode_count as usize);
    Ok(displays_from(&paths, &modes))
}

/// Turn the raw paths and modes into the displays they describe.
fn displays_from(paths: &[PathInfo], modes: &[ModeInfo]) -> Vec<Display> {
    let mut displays = Vec::new();
    for path in paths {
        let source_index = path.source_info.mode_info_idx as usize;
        let target_index = path.target_info.mode_info_idx as usize;
        let (source, target) = match (modes.get(source_index), modes.get(target_index)) {
            (Some(s), Some(t)) => (s, t),
            _ => continue,
        };
        let (source, target) = match (source.info_type, target.info_type) {
            (MODE_INFO_TYPE_SOURCE, MODE_INFO_TYPE_TARGET) => (source.as_source(), target.as_target()),
            _ => continue,
        };
        let internal = path.target_info.output_technology == OUTPUT_TECHNOLOGY_INTERNAL;
        displays.push(Display { path: *path, source, target, internal });
    }
    displays
}

/// Where each source sits when the displays are laid out side by side.
///
/// The first display starts at the left of the desktop and each one after
/// it starts where the one before ends.
fn tiled_positions(displays: &[&Display]) -> Vec<PointL> {
    let mut positions = Vec::with_capacity(displays.len());
    let mut x = 0i32;
    for display in displays {
        positions.push(PointL { x, y: 0 });
        x += display.source.width as i32;
    }
    positions
}

/// Apply a display layout.
pub fn apply(layout: Layout) -> Result<(), String> {
    let displays = query()?;
    let mut kept: Vec<&Display> = Vec::new();
    for display in &displays {
        let wanted = match layout {
            Layout::InternalOnly => display.internal,
            Layout::ExternalOnly => !display.internal,
            Layout::Extend | Layout::Duplicate => true,
        };
        if wanted {
            kept.push(display);
        }
    }
    if kept.is_empty() {
        return Err(match layout {
            Layout::InternalOnly => "this machine has no display built into it".to_string(),
            Layout::ExternalOnly => "no display is plugged in".to_string(),
            _ => "no display to arrange".to_string(),
        });
    }
    if kept.len() == displays.len() && matches!(layout, Layout::InternalOnly | Layout::ExternalOnly) {
        return Err("there is only one display".to_string());
    }

    // Lay the sources out.
    let positions = match layout {
        Layout::Duplicate => vec![PointL { x: 0, y: 0 }; kept.len()],
        Layout::Extend => tiled_positions(&kept),
        _ => kept.iter().map(|d| d.source.position).collect(),
    };
    // When everything shows the same picture, they all run at the size of
    // the first one.
    let shared_size = match layout {
        Layout::Duplicate => Some((kept[0].source.width, kept[0].source.height, kept[0].source.pixel_format)),
        _ => None,
    };

    // Build the paths and the modes they refer to.
    let mut paths: Vec<PathInfo> = Vec::with_capacity(kept.len());
    let mut modes: Vec<ModeInfo> = Vec::with_capacity(kept.len() * 2);
    for (index, display) in kept.iter().enumerate() {
        let mut path = display.path;
        let mut source = display.source;
        source.position = positions[index];
        if let Some((width, height, pixel_format)) = shared_size {
            source.width = width;
            source.height = height;
            source.pixel_format = pixel_format;
        }
        let target_index = modes.len() as u32;
        modes.push(ModeInfo::target(
            display.path.target_info.id,
            display.path.target_info.adapter_id,
            display.target,
        ));
        let source_index = modes.len() as u32;
        modes.push(ModeInfo::source(
            display.path.source_info.id,
            display.path.source_info.adapter_id,
            source,
        ));
        path.target_info.mode_info_idx = target_index;
        path.source_info.mode_info_idx = source_index;
        paths.push(path);
    }

    set(&paths, &modes)
}

fn set(paths: &[PathInfo], modes: &[ModeInfo]) -> Result<(), String> {
    #[link(name = "user32")]
    extern "system" {
        fn SetDisplayConfig(
            num_path_array_elements: u32,
            path_array: *const PathInfo,
            num_mode_info_array_elements: u32,
            mode_info_array: *const ModeInfo,
            flags: u32,
        ) -> i32;
    }
    let hr = unsafe {
        SetDisplayConfig(
            paths.len() as u32,
            paths.as_ptr(),
            modes.len() as u32,
            modes.as_ptr(),
            0,
        )
    };
    if hr != 0 {
        return Err(format!("the display setup was refused (error {hr})"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(internal: bool, width: u32) -> Display {
        Display {
            path: PathInfo::default(),
            source: SourceMode {
                width,
                height: 1080,
                pixel_format: 4,
                position: PointL { x: 0, y: 0 },
            },
            target: TargetMode::default(),
            internal,
        }
    }

    #[test]
    fn the_structures_have_the_sizes_windows_expects() {
        // If these ever change, the calls would read the wrong memory.
        assert_eq!(std::mem::size_of::<PathInfo>(), 72);
        assert_eq!(std::mem::size_of::<ModeInfo>(), 64);
        assert_eq!(std::mem::size_of::<SourceMode>(), 20);
    }

    #[test]
    fn the_displays_are_laid_out_side_by_side() {
        let displays = [
            display(false, 1920),
            display(false, 2560),
            display(false, 1280),
        ];
        let borrowed: Vec<&Display> = displays.iter().collect();
        let positions = tiled_positions(&borrowed);
        assert_eq!(positions[0], PointL { x: 0, y: 0 });
        assert_eq!(positions[1], PointL { x: 1920, y: 0 });
        assert_eq!(positions[2], PointL { x: 4480, y: 0 });
    }

    #[test]
    fn the_current_display_setup_can_be_read() {
        // Reading is safe and tells us the structures are the right shape.
        let displays = query().expect("the display setup");
        assert!(!displays.is_empty());
        for display in &displays {
            assert!(display.source.width > 0, "a display has a width");
        }
    }
}
