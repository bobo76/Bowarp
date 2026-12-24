//! The user's settings (`workspace_model::SettingsFile`), read from `settings.json` in the
//! config folder at start and held as a global; a change re-reads the file and is saved at
//! once. A broken file is reported and left as it is until the first change moves it to
//! `settings.json.bak` (a layout change, `save_layout`, doesn't).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gpui_kit::component::{ActiveTheme, Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Global};
use workspace_model::{
    FeatureSwitch, FilePaneFeatures, HistoryFeatures, KeybindingOverlay, NotificationFeatures,
    Settings, SettingsFile, TabCardFields, UiTheme, WindowOpacity, WorkspaceFeatures,
};

use term_core::Palette;

use crate::light_theme;
use crate::window_bounds::config_file;

pub struct AppSettings(SettingsFile);

impl Global for AppSettings {}

pub fn init(cx: &mut App) {
    let file = match config_file("settings.json") {
        Some(path) => SettingsFile::load(path),
        None => SettingsFile::default(),
    };
    if let (Some(path), Some(error)) = (file.path(), file.load_error()) {
        eprintln!(
            "agent-workspace: ignoring broken settings file {} (using defaults): {error}",
            path.display()
        );
    }
    install(file, cx);
}

/// Holds `file` as the settings global and keeps the theme in step with it.
fn install(file: SettingsFile, cx: &mut App) {
    cx.set_global(AppSettings(file));
    apply_theme(cx);
    cx.observe_global::<AppSettings>(apply_theme).detach();
}

/// Switches to the chosen theme. Light and Sepia share gpui-kit's light mode, so choosing one
/// installs its palette as the light theme first.
fn apply_theme(cx: &mut App) {
    let palette = match settings(cx).ui_theme {
        UiTheme::Dark => None,
        UiTheme::Light => Some(&light_theme::SOFT_LIGHT),
        UiTheme::Sepia => Some(&light_theme::SEPIA),
    };
    let Some(palette) = palette else {
        if !cx.theme().is_dark() {
            Theme::change(ThemeMode::Dark, None, cx);
        }
        return;
    };
    if cx.theme().light_theme.name.as_ref() != palette.name {
        let config = light_theme::config(ThemeRegistry::global(cx).default_light_theme(), palette);
        Theme::global_mut(cx).light_theme = config.into();
    } else if !cx.theme().is_dark() {
        return;
    }
    Theme::change(ThemeMode::Light, None, cx);
}

pub fn settings(cx: &App) -> &Settings {
    cx.global::<AppSettings>().0.settings()
}

/// Whether activity indicators animate (the "Activity animations" switch). Animation code
/// asks this at draw time and starts no timer or animation while it is false.
pub fn activity_animations(cx: &App) -> bool {
    settings(cx).activity_animations.is_on()
}

/// Whether the title bar shows the performance readout (the "Performance readout" switch).
/// Off while settings aren't loaded (unit tests).
pub fn performance_readout(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_some_and(|settings| settings.0.settings().performance_readout.is_on())
}

/// Turns the performance readout on or off and saves it (the readout's action).
pub fn toggle_performance_readout(cx: &mut App) {
    update(cx, |settings| {
        let on = settings.performance_readout.is_on();
        settings.performance_readout = FeatureSwitch::new(!on);
    });
}

/// Default settings that touch no file, for tests that change switches with `preview`.
#[cfg(test)]
pub fn init_in_memory(cx: &mut App) {
    cx.set_global(AppSettings(SettingsFile::default()));
}

/// The settings held now, saved to `path` from now on, for tests of two app instances.
#[cfg(test)]
pub fn save_to_for_test(path: PathBuf, cx: &mut App) {
    let current = settings(cx).clone();
    let mut file = SettingsFile::load(path);
    file.update(|settings| *settings = current).unwrap();
    cx.set_global(AppSettings(file));
}

/// Which history features are active (the "Command history", "History popup" and "Inline
/// suggestions" switches). All on while settings aren't loaded (unit tests).
pub fn history_features(cx: &App) -> HistoryFeatures {
    cx.try_global::<AppSettings>()
        .map_or_else(HistoryFeatures::default, |settings| {
            HistoryFeatures::from_settings(settings.0.settings())
        })
}

/// What the "Restore previous tabs" and "Remember last shell command" switches allow, with the
/// history switches they need. All on while settings aren't loaded (unit tests).
pub fn workspace_features(cx: &App) -> WorkspaceFeatures {
    cx.try_global::<AppSettings>()
        .map_or_else(WorkspaceFeatures::default, |settings| {
            WorkspaceFeatures::from_settings(settings.0.settings())
        })
}

/// What the "File explorer and viewer" switch allows. On while settings aren't loaded (unit tests).
pub fn file_panes(cx: &App) -> FilePaneFeatures {
    cx.try_global::<AppSettings>()
        .map_or_else(FilePaneFeatures::default, |settings| {
            FilePaneFeatures::from_settings(settings.0.settings())
        })
}

/// Whether the "Git page" switch is on. On while settings aren't loaded (unit tests).
pub fn git_page(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_none_or(|settings| settings.0.settings().git_page.is_on())
}

/// Whether the "Merge Requests page" switch is on. On while settings aren't loaded (unit tests).
pub fn merge_requests_page(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_none_or(|settings| settings.0.settings().merge_requests_page.is_on())
}

/// Whether the "Git status in tabs and explorer" switch is on. On while settings aren't loaded
/// (unit tests).
pub fn git_status(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_none_or(|settings| settings.0.settings().git_status.is_on())
}

/// The hover card's fields as shown: no `+N` or changed files while git status is off.
pub fn tab_card_fields(cx: &App) -> TabCardFields {
    let settings = settings(cx);
    settings
        .tab_card
        .with_git_status(settings.git_status.is_on())
}

/// What the notification switches allow; their defaults while settings aren't loaded (unit tests).
pub fn notifications(cx: &App) -> NotificationFeatures {
    cx.try_global::<AppSettings>()
        .map_or_else(NotificationFeatures::default, |settings| {
            NotificationFeatures::from_settings(settings.0.settings())
        })
}

/// The terminal background's opacity; 100 % while settings aren't loaded (unit tests).
/// The terminal palette the "Terminal colors" setting picks for the current theme. Dark while
/// settings aren't loaded (unit tests).
pub fn terminal_palette(cx: &App) -> Palette {
    cx.try_global::<AppSettings>()
        .map_or_else(Palette::default, |settings| {
            let settings = settings.0.settings();
            Palette::for_theme(settings.terminal_colors.scheme(settings.ui_theme))
        })
}

pub fn window_opacity(cx: &App) -> WindowOpacity {
    cx.try_global::<AppSettings>()
        .map_or_else(WindowOpacity::default, |settings| {
            settings.0.settings().window_opacity
        })
}

/// The settings file's `"keybindings"` overlay (see `keymap`); `None` while settings aren't
/// loaded (unit tests).
pub fn keybindings(cx: &App) -> Option<&KeybindingOverlay> {
    cx.try_global::<AppSettings>()
        .map(|settings| &settings.0.settings().keybindings)
}

/// The settings file, for its `load_error` and `save_error` (shown on the settings page).
pub fn file(cx: &App) -> &SettingsFile {
    &cx.global::<AppSettings>().0
}

/// Re-read the file, change the settings and save them if that changed anything (see
/// `SettingsFile::update`; observers of `AppSettings` are notified either way, so changes
/// made on disk apply too). A failed save is reported and kept in `save_error`: the change
/// still applies for this run. Each change writes the file: for a dragged or stepped value,
/// call this once when the gesture ends, not on every move.
pub fn update(cx: &mut App, change: impl FnOnce(&mut Settings)) {
    let file = &mut cx.global_mut::<AppSettings>().0;
    let result = file.update(change);
    report_save_error(file, result);
}

/// `update` for a layout change (a pane resized), which the user makes without looking at the
/// settings: while the file is broken, the change applies for this run only and the file is
/// left as it is (see `SettingsFile::update_unless_broken`), instead of being moved to
/// `settings.json.bak` while the user may be fixing it in an editor.
pub fn save_layout(cx: &mut App, change: impl FnOnce(&mut Settings)) {
    let file = &mut cx.global_mut::<AppSettings>().0;
    let result = file.update_unless_broken(change);
    report_save_error(file, result);
}

fn report_save_error(file: &SettingsFile, result: io::Result<bool>) {
    if let Err(err) = result {
        let path = file.path().map(|path| path.display().to_string());
        eprintln!(
            "agent-workspace: failed to save settings to {}: {err}",
            path.unwrap_or_default()
        );
    }
}

/// Change the settings for this run without saving them (see `SettingsFile::set_unsaved`),
/// notifying observers so the change applies live: for each step of a gesture (a slider
/// moved). Call `update` with the final value when the gesture ends.
pub fn preview(cx: &mut App, change: impl FnOnce(&mut Settings)) {
    cx.global_mut::<AppSettings>().0.set_unsaved(change);
}

/// Read the file again (see `SettingsFile::reload`) and notify observers: it may have been
/// edited by hand (the settings page's load error goes once the file is fixed).
pub fn reload(cx: &mut App) {
    cx.global_mut::<AppSettings>().0.reload();
}

/// Whether `path` is the settings file (as opened from the settings page, or another
/// spelling of it).
pub fn is_file(cx: &App, path: &Path) -> bool {
    let Some(file) = file(cx).path() else {
        return false;
    };
    file == path
        || fs::canonicalize(file)
            .is_ok_and(|file| fs::canonicalize(path).is_ok_and(|path| path == file))
}

/// The settings file to open in the file viewer, first written with the current settings
/// when there is none yet. `None` without a config folder, or when that write failed (the
/// error is kept in `save_error`, shown on the settings page).
pub fn file_to_open(cx: &mut App) -> Option<PathBuf> {
    let file = &mut cx.global_mut::<AppSettings>().0;
    let path = file.path()?.to_path_buf();
    if let Err(err) = file.create_if_missing() {
        eprintln!(
            "agent-workspace: failed to create the settings file {}: {err}",
            path.display()
        );
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    #[gpui::test]
    fn theme_changes_apply_live_without_restarting(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            install(SettingsFile::default(), cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(cx.theme().mode, ThemeMode::Dark);
            update(cx, |settings| settings.ui_theme = UiTheme::Light);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(cx.theme().mode, ThemeMode::Light);
            assert_eq!(cx.theme().theme_name().as_ref(), "Agent Workspace Light");
            update(cx, |settings| settings.ui_theme = UiTheme::Sepia);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(cx.theme().mode, ThemeMode::Light);
            assert_eq!(cx.theme().theme_name().as_ref(), "Agent Workspace Sepia");
            preview(cx, |settings| settings.ui_theme = UiTheme::Dark);
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(cx.theme().mode, ThemeMode::Dark));
    }

    #[gpui::test]
    fn feature_switches_apply_live_and_come_back(cx: &mut TestAppContext) {
        use std::cell::Cell;
        use std::rc::Rc;

        use workspace_model::FeatureSwitch;

        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(AppSettings(SettingsFile::default()));
        });
        let notified = Rc::new(Cell::new(0));
        let count = notified.clone();
        cx.update(|cx| {
            assert!(activity_animations(cx));
            assert!(settings(cx).group_hover_cards.is_on());
            cx.observe_global::<AppSettings>(move |_| count.set(count.get() + 1))
                .detach();
            preview(cx, |settings| {
                settings.activity_animations = FeatureSwitch::new(false);
                settings.group_hover_cards = FeatureSwitch::new(false);
            });
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(!activity_animations(cx));
            assert!(!settings(cx).group_hover_cards.is_on());
            preview(cx, |settings| {
                settings.activity_animations = FeatureSwitch::new(true);
            });
        });
        cx.update(|cx| {
            assert!(activity_animations(cx));
            assert!(!settings(cx).group_hover_cards.is_on());
        });
        assert_eq!(notified.get(), 2);
    }

    #[gpui::test]
    fn the_readout_action_flips_the_saved_switch(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(AppSettings(SettingsFile::default()));
            assert!(!performance_readout(cx));
            toggle_performance_readout(cx);
            assert!(performance_readout(cx));
            toggle_performance_readout(cx);
            assert!(!performance_readout(cx));
        });
    }
}
