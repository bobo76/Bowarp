use super::*;

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn windowed(bounds: Rect) -> WindowState {
    WindowState {
        bounds,
        mode: WindowMode::Windowed,
        terminal: None,
    }
}

fn grid(columns: u16, lines: u16) -> GridSize {
    GridSize {
        columns,
        lines,
        cell_width: 9,
        cell_height: 18,
    }
}

#[test]
fn json_round_trip() {
    let state = WindowState {
        bounds: rect(-1200., 40.5, 1000., 650.),
        mode: WindowMode::Maximized,
        terminal: Some(grid(120, 35)),
    };
    assert_eq!(WindowState::from_json(&state.to_json()), Some(state));
    assert!(state.to_json().contains("\"maximized\""));
}

#[test]
fn missing_mode_is_windowed() {
    let text = r#"{"bounds":{"x":10,"y":20,"width":800,"height":600}}"#;
    let state = WindowState::from_json(text).unwrap();
    assert_eq!(state, windowed(rect(10., 20., 800., 600.)));
}

#[test]
fn missing_or_out_of_range_terminal_size_keeps_the_window_bounds() {
    let bounds = r#""bounds":{"x":10,"y":20,"width":800,"height":600}"#;
    let with_terminal = |columns: u16, lines: u16| {
        let terminal =
            format!(r#"{{"columns":{columns},"lines":{lines},"cell_width":9,"cell_height":18}}"#);
        WindowState::from_json(&format!(r#"{{{bounds},"terminal":{terminal}}}"#)).unwrap()
    };
    let without = WindowState::from_json(&format!("{{{bounds}}}")).unwrap();
    assert_eq!(without.terminal, None);
    assert!(!without.to_json().contains("terminal"));
    for (columns, lines) in [(0, 30), (100, 0), (4097, 30), (100, 4097)] {
        assert_eq!(with_terminal(columns, lines), without, "{columns}x{lines}");
    }
    assert_eq!(with_terminal(4096, 1).terminal, Some(grid(4096, 1)));
}

#[test]
fn rejects_damaged_or_unusable_files() {
    assert_eq!(WindowState::from_json(""), None);
    assert_eq!(WindowState::from_json("{\"bounds\":"), None);
    assert_eq!(WindowState::from_json("[1, 2]"), None);
    let tiny = r#"{"bounds":{"x":0,"y":0,"width":20,"height":600}}"#;
    assert_eq!(WindowState::from_json(tiny), None);
    let huge = r#"{"bounds":{"x":0,"y":0,"width":1e9,"height":600}}"#;
    assert_eq!(WindowState::from_json(huge), None);
    let tallest = r#"{"bounds":{"x":0,"y":0,"width":800,"height":16384}}"#;
    assert!(WindowState::from_json(tallest).is_some());
    let too_tall = r#"{"bounds":{"x":0,"y":0,"width":800,"height":16385}}"#;
    assert_eq!(WindowState::from_json(too_tall), None);
    let unknown_mode = r#"{"bounds":{"x":0,"y":0,"width":800,"height":600},"mode":"tiled"}"#;
    assert_eq!(WindowState::from_json(unknown_mode), None);
}

#[test]
fn on_display_needs_a_grabbable_overlap() {
    let displays = [rect(0., 0., 1920., 1080.), rect(1920., 0., 1280., 1024.)];
    assert!(windowed(rect(100., 100., 1000., 650.)).is_on_any_display(&displays));
    // On the second display only.
    assert!(windowed(rect(2000., 300., 800., 600.)).is_on_any_display(&displays));
    // Mostly off the right edge of the second display, but a corner still shows.
    assert!(windowed(rect(3100., 900., 800., 600.)).is_on_any_display(&displays));
    // Only a 20 px sliver on screen.
    assert!(!windowed(rect(3180., 100., 800., 600.)).is_on_any_display(&displays));
    // Where an unplugged display on the left used to be.
    assert!(!windowed(rect(-1500., 100., 1000., 650.)).is_on_any_display(&displays));
    // Below every display.
    assert!(!windowed(rect(100., 1100., 1000., 650.)).is_on_any_display(&displays));
    assert!(!windowed(rect(100., 100., 1000., 650.)).is_on_any_display(&[]));
}

#[test]
fn on_display_limit_is_exactly_min_visible() {
    let display = [rect(0., 0., 1920., 1080.)];
    // 48 px of the window's width on screen counts, 47.9 px does not.
    assert!(windowed(rect(1872., 100., 800., 600.)).is_on_any_display(&display));
    assert!(!windowed(rect(1872.1, 100., 800., 600.)).is_on_any_display(&display));
    // Same for the height, off the bottom edge.
    assert!(windowed(rect(100., 1032., 800., 600.)).is_on_any_display(&display));
    assert!(!windowed(rect(100., 1032.1, 800., 600.)).is_on_any_display(&display));
}

#[test]
fn maximized_and_full_screen_keep_the_saved_bounds_and_save_as_maximized() {
    let saved = windowed(rect(30., 40., 900., 700.));
    let screen = rect(0., 0., 1920., 1080.);
    for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
        let closing = WindowState {
            bounds: screen,
            mode,
            terminal: Some(grid(200, 55)),
        };
        // The terminal size is the closing window's: the next start is maximized too.
        let expected = WindowState {
            bounds: saved.bounds,
            mode: WindowMode::Maximized,
            terminal: closing.terminal,
        };
        assert_eq!(
            closing.keeping_saved_bounds(Some(saved), Platform::Linux),
            expected
        );
        // Nothing saved yet: what the platform reports is all there is.
        let reported = WindowState {
            bounds: screen,
            mode: WindowMode::Maximized,
            terminal: closing.terminal,
        };
        assert_eq!(
            closing.keeping_saved_bounds(None, Platform::Linux),
            reported
        );
    }
}

#[test]
fn maximized_on_windows_takes_the_reported_restore_bounds() {
    let saved = windowed(rect(30., 40., 900., 700.));
    // Moved to the monitor on the right, then maximized there.
    let restore = rect(1950., 40., 900., 700.);
    for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
        let closing = WindowState {
            bounds: restore,
            mode,
            terminal: None,
        };
        let kept = closing.keeping_saved_bounds(Some(saved), Platform::Windows);
        assert_eq!(kept.bounds, restore);
        assert_eq!(kept.mode, WindowMode::Maximized);
    }
}

#[test]
fn windowed_replaces_the_saved_bounds() {
    let saved = WindowState {
        bounds: rect(30., 40., 900., 700.),
        mode: WindowMode::Maximized,
        terminal: Some(grid(200, 55)),
    };
    let closing = windowed(rect(200., 100., 1200., 800.));
    assert_eq!(
        closing.keeping_saved_bounds(Some(saved), Platform::Linux),
        closing
    );
    assert_eq!(closing.keeping_saved_bounds(None, Platform::Linux), closing);
}

#[test]
fn save_then_load() {
    let dir = std::env::temp_dir().join(format!("agentws-window-{}", std::process::id()));
    let path = dir.join("nested").join("window.json");
    let state = windowed(rect(30., 40., 900., 700.));
    state.save(&path).unwrap();
    assert_eq!(WindowState::load(&path), Some(state));
    assert!(!temp_path(&path).exists());
    fs::write(&path, "not json").unwrap();
    assert_eq!(WindowState::load(&path), None);
    assert_eq!(WindowState::load(&dir.join("missing.json")), None);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failed_atomic_write_leaves_no_temporary_file() {
    let dir = crate::git::tests::TempDir::new();
    // The target is a folder: the rename fails after the temporary file was written.
    let path = dir.0.join("window.json");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("inside"), "").unwrap();
    assert!(write_atomic(&path, "{}").is_err());
    assert!(write_private_atomic(&path, "{}").is_err());
    assert!(!temp_path(&path).exists());
}

/// A symlink at `link` to `target`; false where the system doesn't let the test make one.
fn symlink(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    made.is_ok()
}

#[test]
fn an_atomic_write_goes_through_a_symlink() {
    let dir = crate::git::tests::TempDir::new();
    let target = dir.0.join("dotfiles.json");
    let link = dir.0.join("settings.json");
    fs::write(&target, "old").unwrap();
    if !symlink(&target, &link) {
        return;
    }
    for (write, text) in [
        (write_atomic as fn(&Path, &str) -> io::Result<()>, "new"),
        (write_private_atomic, "newer"),
    ] {
        write(&link, text).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), text);
    }
}
