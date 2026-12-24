use super::*;
use crate::Platform;
use crate::git::tests::TempDir;
use crate::window_state::temp_path;

fn with_extra(key: &str, value: Value) -> Settings {
    let mut settings = Settings::default();
    settings.extra.insert(key.into(), value);
    settings
}

#[test]
fn empty_object_gives_the_defaults() {
    assert_eq!(Settings::from_json("{}").unwrap(), Settings::default());
}

#[test]
fn tab_card_defaults_each_missing_or_wrong_typed_field_independently() {
    assert_eq!(
        Settings::from_json(r#"{"tab_card":{"changes":false}}"#)
            .unwrap()
            .tab_card,
        TabCardFields {
            changes: false,
            ..TabCardFields::default()
        },
    );
    for value in ["null", "false", "[]", "42", r#""off""#] {
        let settings = Settings::from_json(&format!(r#"{{"tab_card": {value}}}"#)).unwrap();
        assert_eq!(settings.tab_card, TabCardFields::default());
    }
    let settings = Settings::from_json(
        r#"{"tab_card":{"enabled":false,"status":"false","location":false,
        "changes":null,"changed_files":"true","program_title":42,"session_kind":[]},
        "claude_args":"--model 'opus'","copilot_args":false}"#,
    )
    .unwrap();
    assert_eq!(
        settings.tab_card,
        TabCardFields {
            enabled: false,
            location: false,
            ..TabCardFields::default()
        }
    );
    assert_eq!(settings.claude_args, "--model 'opus'");
    assert_eq!(settings.copilot_args, "");
    assert_eq!(
        Settings::from_json(&settings.to_json().unwrap()).unwrap(),
        settings
    );
}

#[test]
fn tab_card_set_keeps_only_checked_pieces_without_computing_the_rest() {
    let fields = [
        TabCardField::Status,
        TabCardField::Location,
        TabCardField::Changes,
        TabCardField::ProgramTitle,
        TabCardField::SessionKind,
    ];
    // ChangedFiles is a sub-piece of Changes, tested in
    // `changed_files_needs_changes_and_does_not_show_the_card_alone`.
    let none = TabCardFields {
        status: false,
        location: false,
        changes: false,
        program_title: false,
        session_kind: false,
        ..TabCardFields::default()
    };
    assert!(!none.active());
    for (index, selected) in fields.iter().enumerate() {
        let mut one = none;
        match selected {
            TabCardField::Status => one.status = true,
            TabCardField::Location => one.location = true,
            TabCardField::Changes => one.changes = true,
            TabCardField::ProgramTitle => one.program_title = true,
            TabCardField::SessionKind => one.session_kind = true,
            TabCardField::ChangedFiles => unreachable!("not in `fields`"),
        }
        assert!(one.active());
        for (other, field) in fields.iter().enumerate() {
            assert_eq!(one.keep(*field, || 7), (index == other).then_some(7));
        }
        one.enabled = false;
        assert!(!one.active());
        assert_eq!(
            one.keep(*selected, || panic!("disabled piece was computed")),
            None::<()>
        );
    }
}

#[test]
fn changed_files_is_off_when_missing_or_not_a_boolean() {
    assert!(!TabCardFields::default().changed_files);
    for value in ["null", "\"true\"", "1", "[]", "{}"] {
        let text = format!(r#"{{"tab_card":{{"changed_files":{value}}}}}"#);
        let settings = Settings::from_json(&text).unwrap();
        assert_eq!(settings.tab_card, TabCardFields::default(), "{value}");
    }
    let text = r#"{"tab_card":{"changed_files":true}}"#;
    assert!(Settings::from_json(text).unwrap().tab_card.changed_files);
}

#[test]
fn changed_files_needs_changes_and_does_not_show_the_card_alone() {
    let on = TabCardFields {
        changed_files: true,
        ..TabCardFields::default()
    };
    assert!(on.keeps(TabCardField::ChangedFiles));
    assert!(!TabCardFields::default().keeps(TabCardField::ChangedFiles));
    let without_changes = TabCardFields {
        changes: false,
        ..on
    };
    assert!(without_changes.keeps(TabCardField::Status));
    assert_eq!(
        without_changes.keep(TabCardField::ChangedFiles, || panic!("computed")),
        None::<()>
    );
    let only_files = TabCardFields {
        status: false,
        location: false,
        changes: false,
        program_title: false,
        session_kind: false,
        ..on
    };
    assert!(!only_files.active());
    let disabled = TabCardFields {
        enabled: false,
        ..on
    };
    assert!(!disabled.keeps(TabCardField::ChangedFiles));
}

#[test]
fn unknown_fields_survive_a_round_trip() {
    let text = r#"{"future": {"nested": [1, 2]}, "fontSize": 14}"#;
    let settings = Settings::from_json(text).unwrap();
    assert_eq!(settings.extra.len(), 2);
    let again = Settings::from_json(&settings.to_json().unwrap()).unwrap();
    assert_eq!(again, settings);
    assert_eq!(again.extra["fontSize"], Value::from(14));
}

#[test]
fn not_an_object_is_broken() {
    for text in ["", "{", "[]", "3", "null", "{\"a\": }"] {
        assert!(Settings::from_json(text).is_err(), "{text:?}");
    }
}

#[test]
fn read_tells_missing_loaded_and_broken_apart() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    assert_eq!(SettingsLoad::read(&path), SettingsLoad::Missing);
    fs::write(&path, r#"{"a": true}"#).unwrap();
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::new(with_extra("a", Value::Bool(true))))
    );
    fs::write(&path, "{").unwrap();
    assert!(matches!(SettingsLoad::read(&path), SettingsLoad::Broken(_)));
    // A folder in the file's place can't be read.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(matches!(SettingsLoad::read(&path), SettingsLoad::Broken(_)));
}

#[test]
fn backup_path_appends_bak() {
    assert_eq!(
        settings_backup_path(Path::new("/c/settings.json")),
        Path::new("/c/settings.json.bak")
    );
}

#[test]
fn missing_file_loads_defaults_and_save_creates_it() {
    let root = TempDir::new();
    let path = root.0.join("nested").join("settings.json");
    let mut file = SettingsFile::load(path.clone());
    assert_eq!(file.load_error(), None);
    assert_eq!(file.settings(), &Settings::default());
    assert!(!path.exists());
    file.save().unwrap();
    assert!(!temp_path(&path).exists());
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::default())
    );
}

#[test]
fn create_if_missing_writes_only_a_missing_file() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    let mut file = SettingsFile::load(path.clone());
    assert!(file.create_if_missing().unwrap());
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::default())
    );
    // An existing file keeps its text, broken or not.
    fs::write(&path, r#"{"a": 1}"#).unwrap();
    assert!(!file.create_if_missing().unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"a": 1}"#);
    fs::write(&path, "{ broken").unwrap();
    assert!(!file.create_if_missing().unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
    assert!(!settings_backup_path(&path).exists());
    assert!(!SettingsFile::default().create_if_missing().unwrap());
}

#[test]
fn update_saves_only_a_change() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    let mut file = SettingsFile::load(path.clone());
    assert!(!file.update(|_| {}).unwrap());
    assert!(!path.exists());
    let changed = file
        .update(|settings| {
            settings.extra.insert("a".into(), Value::from(1));
        })
        .unwrap();
    assert!(changed);
    let reloaded = SettingsFile::load(path);
    assert_eq!(reloaded.load_error(), None);
    assert_eq!(reloaded.settings(), &with_extra("a", Value::from(1)));
}

#[test]
fn broken_file_is_kept_until_the_first_save_moves_it_aside() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    let backup = settings_backup_path(&path);
    fs::write(&backup, "older backup").unwrap();
    fs::write(&path, "{ broken").unwrap();
    let mut file = SettingsFile::load(path.clone());
    assert!(file.load_error().is_some());
    assert_eq!(file.settings(), &Settings::default());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
    // An update that changes nothing doesn't touch the file either.
    assert!(!file.update(|_| {}).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");

    file.save().unwrap();
    assert_eq!(file.load_error(), None);
    assert_eq!(fs::read_to_string(&backup).unwrap(), "{ broken");
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::default())
    );
    // Later saves keep the backup.
    file.update(|settings| {
        settings.extra.insert("a".into(), Value::from(1));
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&backup).unwrap(), "{ broken");
}

#[test]
fn agent_arguments_persist_without_losing_other_on_disk_changes() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    let mut file = SettingsFile::load(path.clone());
    file.update(|settings| settings.claude_args = "--model 'opus'".into())
        .unwrap();
    let mut external = SettingsFile::load(path.clone());
    external
        .update(|settings| settings.font_family = "External Font".into())
        .unwrap();
    file.update(|settings| settings.copilot_args = "--model example --yolo".into())
        .unwrap();
    let reloaded = SettingsFile::load(path);
    assert_eq!(reloaded.settings().claude_args, "--model 'opus'");
    assert_eq!(reloaded.settings().copilot_args, "--model example --yolo");
    assert_eq!(reloaded.settings().font_family, "External Font");
}

#[test]
fn update_unless_broken_leaves_a_broken_file_alone() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, "{ broken").unwrap();
    let mut file = SettingsFile::load(path.clone());
    let narrow = ViewerFraction::new(0.3);
    let changed = file
        .update_unless_broken(|settings| settings.file_viewer_fraction = narrow)
        .unwrap();
    assert!(!changed);
    assert_eq!(file.settings().file_viewer_fraction, narrow);
    assert!(file.load_error().is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
    assert!(!settings_backup_path(&path).exists());

    // Not an unsaved preview: an update that changes nothing still leaves the file alone.
    assert!(!file.update(|_| {}).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
    assert!(!settings_backup_path(&path).exists());

    // Once the file is fixed, it saves like `update`.
    fs::write(&path, "{}").unwrap();
    assert!(
        file.update_unless_broken(|settings| settings.file_viewer_fraction = narrow)
            .unwrap()
    );
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::new(file.settings().clone()))
    );
    assert_eq!(file.settings().file_viewer_fraction, narrow);
}

#[test]
fn broken_file_removed_meanwhile_still_saves() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, "[]").unwrap();
    let mut file = SettingsFile::load(path.clone());
    assert!(file.load_error().is_some());
    fs::remove_file(&path).unwrap();
    file.save().unwrap();
    assert!(!settings_backup_path(&path).exists());
    assert!(path.exists());
}

#[test]
fn without_a_path_saving_does_nothing() {
    let mut file = SettingsFile::default();
    assert_eq!(file.path(), None);
    assert!(
        file.update(|settings| {
            settings.extra.insert("a".into(), Value::from(1));
        })
        .unwrap()
    );
    assert_eq!(file.settings(), &with_extra("a", Value::from(1)));
}

#[test]
fn set_unsaved_changes_memory_only_until_the_update_saves() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, r#"{"a": 1}"#).unwrap();
    let mut file = SettingsFile::load(path.clone());
    file.set_unsaved(|settings| {
        settings.extra.insert("a".into(), Value::from(2));
    });
    file.set_unsaved(|settings| {
        settings.extra.insert("a".into(), Value::from(3));
    });
    assert_eq!(file.settings(), &with_extra("a", Value::from(3)));
    assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"a": 1}"#);
    // Edited on disk meanwhile: the save at the end of the gesture keeps that edit.
    fs::write(&path, r#"{"a": 1, "b": 2}"#).unwrap();
    assert!(
        file.update(|settings| {
            settings.extra.insert("a".into(), Value::from(3));
        })
        .unwrap()
    );
    let mut expected = with_extra("a", Value::from(3));
    expected.extra.insert("b".into(), Value::from(2));
    assert_eq!(file.settings(), &expected);
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::new(expected))
    );
}

#[test]
fn previewed_value_is_saved_when_there_is_no_file_yet() {
    // A slider previews each step, then saves the final value it already shows.
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    let mut file = SettingsFile::load(path.clone());
    file.set_unsaved(|settings| settings.font_size = FontSize::new(20.));
    assert!(
        file.update(|settings| settings.font_size = FontSize::new(20.))
            .unwrap()
    );
    let saved = SettingsLoad::read(&path);
    let SettingsLoad::Loaded(settings) = saved else {
        panic!("not saved: {saved:?}");
    };
    assert_eq!(settings.font_size, FontSize::new(20.));
    // Saved: a later update that changes nothing writes nothing.
    fs::remove_file(&path).unwrap();
    assert!(!file.update(|_| {}).unwrap());
    assert!(!path.exists());
}

#[test]
fn reload_drops_unsaved_changes_and_clears_a_fixed_load_error() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, "{ broken").unwrap();
    let mut file = SettingsFile::load(path.clone());
    assert!(file.load_error().is_some());
    file.set_unsaved(|settings| {
        settings.extra.insert("a".into(), Value::from(2));
    });
    // Fixed by hand (in the file viewer).
    fs::write(&path, r#"{"b": 1}"#).unwrap();
    file.reload();
    assert_eq!(file.load_error(), None);
    assert_eq!(file.settings(), &with_extra("b", Value::from(1)));
}

#[test]
fn update_keeps_changes_made_on_disk_since_the_load() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, r#"{"a": 1}"#).unwrap();
    let mut file = SettingsFile::load(path.clone());
    // By hand, or by another instance.
    fs::write(&path, r#"{"a": 1, "b": 2}"#).unwrap();
    file.update(|settings| {
        settings.extra.insert("c".into(), Value::from(3));
    })
    .unwrap();
    let mut expected = with_extra("a", Value::from(1));
    expected.extra.insert("b".into(), Value::from(2));
    expected.extra.insert("c".into(), Value::from(3));
    assert_eq!(file.settings(), &expected);
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::new(expected))
    );
}

#[test]
fn file_fixed_by_hand_before_the_update_is_not_moved_aside() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, "{ broken").unwrap();
    let mut file = SettingsFile::load(path.clone());
    assert!(file.load_error().is_some());
    fs::write(&path, r#"{"a": 1}"#).unwrap();
    file.update(|settings| {
        settings.extra.insert("b".into(), Value::from(2));
    })
    .unwrap();
    assert_eq!(file.load_error(), None);
    assert!(!settings_backup_path(&path).exists());
    let mut expected = with_extra("a", Value::from(1));
    expected.extra.insert("b".into(), Value::from(2));
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::new(expected))
    );
}

#[test]
fn broken_file_saved_by_another_instance_keeps_its_backup() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    let backup = settings_backup_path(&path);
    fs::write(&path, "{ broken").unwrap();
    let mut first = SettingsFile::load(path.clone());
    let mut second = SettingsFile::load(path.clone());
    first
        .update(|settings| {
            settings.extra.insert("a".into(), Value::from(1));
        })
        .unwrap();
    assert_eq!(fs::read_to_string(&backup).unwrap(), "{ broken");
    second
        .update(|settings| {
            settings.extra.insert("b".into(), Value::from(2));
        })
        .unwrap();
    assert_eq!(fs::read_to_string(&backup).unwrap(), "{ broken");
    let mut expected = with_extra("a", Value::from(1));
    expected.extra.insert("b".into(), Value::from(2));
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::new(expected))
    );
}

#[test]
fn file_broken_after_the_load_is_moved_aside_at_the_next_change() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, r#"{"a": 1}"#).unwrap();
    let mut file = SettingsFile::load(path.clone());
    fs::write(&path, "{ oops").unwrap();
    // A change that does nothing reports the broken file but leaves it.
    assert!(!file.update(|_| {}).unwrap());
    assert!(file.load_error().is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ oops");
    file.update(|settings| {
        settings.extra.insert("b".into(), Value::from(2));
    })
    .unwrap();
    assert_eq!(file.load_error(), None);
    assert_eq!(
        fs::read_to_string(settings_backup_path(&path)).unwrap(),
        "{ oops"
    );
    // The last good settings plus the change.
    let mut expected = with_extra("a", Value::from(1));
    expected.extra.insert("b".into(), Value::from(2));
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::new(expected))
    );
}

#[test]
fn failed_save_is_kept_until_one_succeeds() {
    let root = TempDir::new();
    // A file where the config folder should be: saving fails. Reading it is broken on Unix
    // (not a directory) but missing on Windows (path not found), so not asserted.
    let folder = root.0.join("config");
    fs::write(&folder, "").unwrap();
    let path = folder.join("settings.json");
    let mut file = SettingsFile::load(path);
    assert!(
        file.update(|settings| {
            settings.extra.insert("a".into(), Value::from(1));
        })
        .is_err()
    );
    assert!(file.save_error().is_some());
    assert_eq!(file.settings(), &with_extra("a", Value::from(1)));
    fs::remove_file(&folder).unwrap();
    file.save().unwrap();
    assert_eq!(file.save_error(), None);
    assert_eq!(file.load_error(), None);
}

#[test]
fn change_whose_save_failed_survives_a_reload_of_the_readable_file() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, "{}").unwrap();
    let mut file = SettingsFile::load(path.clone());
    let set_read_only = |read_only: bool| {
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(read_only);
        fs::set_permissions(&path, permissions).unwrap();
        // Unix renames over a read-only file: deny writing to its folder instead.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if read_only { 0o555 } else { 0o755 };
            fs::set_permissions(&root.0, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set_read_only(true);
    let saved = file.update(|settings| {
        settings.extra.insert("a".into(), Value::from(1));
    });
    if saved.is_ok() {
        // Running as root (or a file system without permissions): the save can't fail.
        set_read_only(false);
        return;
    }

    file.reload();
    let unchanged = file.update(|_| {});

    assert_eq!(file.settings(), &with_extra("a", Value::from(1)));
    assert!(unchanged.is_err());
    set_read_only(false);
    assert!(file.update(|_| {}).unwrap());
    assert_eq!(file.save_error(), None);
    assert_eq!(
        SettingsLoad::read(&path),
        SettingsLoad::Loaded(Box::new(with_extra("a", Value::from(1))))
    );
}

#[test]
fn font_settings_default_to_the_built_in_font() {
    let settings = Settings::default();
    assert_eq!(settings.font_family(), None);
    assert_eq!(settings.font_size.points(), FontSize::DEFAULT);
}

#[test]
fn ui_theme_defaults_to_dark_and_reads_known_choices_only() {
    for text in [
        "{}",
        r#"{"ui_theme": null}"#,
        r#"{"ui_theme": 1}"#,
        r#"{"ui_theme": "system"}"#,
    ] {
        assert_eq!(Settings::from_json(text).unwrap().ui_theme, UiTheme::Dark);
    }
    for theme in [UiTheme::Light, UiTheme::Dark] {
        let settings = Settings {
            ui_theme: theme,
            ..Settings::default()
        };
        assert_eq!(
            Settings::from_json(&settings.to_json().unwrap()).unwrap(),
            settings
        );
    }
}

#[test]
fn ui_theme_is_saved_and_reloaded_without_losing_other_fields() {
    let root = TempDir::new();
    let path = root.0.join("settings.json");
    fs::write(&path, r#"{"font_size": 18, "future": true}"#).unwrap();
    let mut file = SettingsFile::load(path.clone());
    file.update(|settings| settings.ui_theme = UiTheme::Light)
        .unwrap();
    let saved = SettingsFile::load(path.clone());
    assert_eq!(saved.settings().ui_theme, UiTheme::Light);
    assert_eq!(saved.settings().font_size.points(), 18.);
    assert_eq!(saved.settings().extra["future"], true);
    fs::write(&path, r#"{"ui_theme": "dark"}"#).unwrap();
    file.reload();
    assert_eq!(file.settings().ui_theme, UiTheme::Dark);
}

#[test]
fn font_settings_read_good_values() {
    let settings =
        Settings::from_json(r#"{"font_family": " Fira Code ", "font_size": 20.5}"#).unwrap();
    assert_eq!(settings.font_family(), Some("Fira Code"));
    assert_eq!(settings.font_size.points(), 20.5);
    assert!(settings.extra.is_empty());
    let again = Settings::from_json(&settings.to_json().unwrap()).unwrap();
    assert_eq!(again, settings);
}

#[test]
fn blank_font_family_is_the_built_in_one() {
    for text in [r#"{"font_family": ""}"#, r#"{"font_family": "  "}"#] {
        assert_eq!(
            Settings::from_json(text).unwrap().font_family(),
            None,
            "{text}"
        );
    }
}

#[test]
fn font_settings_with_wrong_types_get_their_defaults() {
    let settings = Settings::from_json(r#"{"font_family": 3, "font_size": "big"}"#).unwrap();
    assert_eq!(settings, Settings::default());
    let settings = Settings::from_json(r#"{"font_size": null}"#).unwrap();
    assert_eq!(settings.font_size, FontSize::default());
}

#[test]
fn default_shell_reads_a_name_and_blank_is_automatic() {
    let settings = Settings::from_json(r#"{"default_shell": " Zsh "}"#).unwrap();
    assert_eq!(settings.default_shell(), Some("Zsh"));
    let again = Settings::from_json(&settings.to_json().unwrap()).unwrap();
    assert_eq!(again, settings);
    for text in [
        r#"{}"#,
        r#"{"default_shell": ""}"#,
        r#"{"default_shell": " "}"#,
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert_eq!(settings.default_shell(), None, "{text}");
    }
    let settings = Settings::from_json(r#"{"default_shell": ["zsh"]}"#).unwrap();
    assert_eq!(settings, Settings::default());
}

#[test]
fn font_size_is_clamped() {
    for (text, points) in [
        (r#"{"font_size": 2}"#, FontSize::MIN),
        (r#"{"font_size": -14}"#, FontSize::MIN),
        (r#"{"font_size": 500}"#, FontSize::MAX),
        (r#"{"font_size": 1e40}"#, FontSize::MAX),
        (r#"{"font_size": 6}"#, 6.0),
        (r#"{"font_size": 72}"#, 72.0),
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert_eq!(settings.font_size.points(), points, "{text}");
    }
    assert_eq!(FontSize::new(f32::NAN), FontSize::default());
    assert_eq!(FontSize::new(f32::INFINITY).points(), FontSize::MAX);
    // Written back clamped.
    let settings = Settings::from_json(r#"{"font_size": 100}"#).unwrap();
    assert!(settings.to_json().unwrap().contains(r#""font_size": 72.0"#));
}

#[test]
fn file_viewer_fraction_is_read_clamped_and_defaults() {
    let settings = Settings::default();
    assert_eq!(settings.file_viewer_fraction, ViewerFraction::default());
    for (text, fraction) in [
        (r#"{"file_viewer_fraction": 0.3}"#, 0.3),
        (r#"{"file_viewer_fraction": -1}"#, ViewerFraction::MIN),
        (r#"{"file_viewer_fraction": 7}"#, ViewerFraction::MAX),
        (
            r#"{"file_viewer_fraction": "wide"}"#,
            ViewerFraction::default().get(),
        ),
        (
            r#"{"file_viewer_fraction": null}"#,
            ViewerFraction::default().get(),
        ),
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert_eq!(settings.file_viewer_fraction.get(), fraction, "{text}");
    }
    let settings = Settings::from_json(r#"{"file_viewer_fraction": 2}"#).unwrap();
    assert!(
        settings
            .to_json()
            .unwrap()
            .contains(r#""file_viewer_fraction": 1.0"#)
    );
    assert!(
        Settings::default()
            .to_json()
            .unwrap()
            .contains(r#""file_viewer_fraction": 0.45"#)
    );
}

#[test]
fn file_explorer_width_is_read_clamped_and_defaults() {
    assert_eq!(
        Settings::default().file_explorer_width,
        ExplorerWidth::default()
    );
    for (text, width) in [
        (r#"{"file_explorer_width": 420}"#, 420.),
        (r#"{"file_explorer_width": 20}"#, ExplorerWidth::MIN),
        (r#"{"file_explorer_width": 5000}"#, ExplorerWidth::MAX),
        (r#"{"file_explorer_width": "wide"}"#, 300.),
        (r#"{"file_explorer_width": null}"#, 300.),
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert_eq!(settings.file_explorer_width.get(), width, "{text}");
    }
    let settings = Settings::from_json(r#"{"file_explorer_width": 5000}"#).unwrap();
    assert!(
        settings
            .to_json()
            .unwrap()
            .contains(r#""file_explorer_width": 600.0"#)
    );
    assert!(
        Settings::default()
            .to_json()
            .unwrap()
            .contains(r#""file_explorer_width": 300.0"#)
    );
}

#[test]
fn git_diff_highlight_is_read_leniently_and_defaults_to_words() {
    assert_eq!(Settings::default().git_diff_highlight, DiffHighlight::Words);
    for (text, highlight) in [
        (
            r#"{"git_diff_highlight": "characters"}"#,
            DiffHighlight::Characters,
        ),
        (r#"{"git_diff_highlight": "words"}"#, DiffHighlight::Words),
        (r#"{"git_diff_highlight": "lines"}"#, DiffHighlight::Words),
        (r#"{"git_diff_highlight": 3}"#, DiffHighlight::Words),
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert_eq!(settings.git_diff_highlight, highlight, "{text}");
    }
    let settings = Settings {
        git_diff_highlight: DiffHighlight::Characters,
        ..Settings::default()
    };
    let json = settings.to_json().unwrap();
    assert!(
        json.contains(r#""git_diff_highlight": "characters""#),
        "{json}"
    );
}

#[test]
fn git_list_width_is_read_clamped_and_defaults() {
    assert_eq!(Settings::default().git_list_width, GitListWidth::default());
    for (text, width) in [
        (r#"{"git_list_width": 420}"#, 420.),
        (r#"{"git_list_width": 20}"#, GitListWidth::MIN),
        (r#"{"git_list_width": 5000}"#, GitListWidth::MAX),
        (r#"{"git_list_width": "wide"}"#, 340.),
        (r#"{"git_list_width": null}"#, 340.),
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert_eq!(settings.git_list_width.get(), width, "{text}");
    }
    let settings = Settings::from_json(r#"{"git_list_width": 5000}"#).unwrap();
    let json = settings.to_json().unwrap();
    assert!(json.contains(r#""git_list_width": 680.0"#), "{json}");
}

#[derive(Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Sample {
    #[serde(deserialize_with = "lenient")]
    size: u16,
    #[serde(deserialize_with = "lenient")]
    name: String,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

fn sample(text: &str) -> serde_json::Result<Sample> {
    serde_json::from_str(text)
}

#[test]
fn lenient_field_reads_a_good_value() {
    let parsed = sample(r#"{"size": 14, "name": "Mono", "other": true}"#).unwrap();
    assert_eq!(parsed.size, 14);
    assert_eq!(parsed.name, "Mono");
    assert_eq!(parsed.extra.len(), 1);
    assert_eq!(sample("{}").unwrap(), Sample::default());
}

#[test]
fn lenient_field_with_a_wrong_value_gets_its_default() {
    for text in [
        r#"{"size": "14", "name": "Mono"}"#,
        r#"{"size": null, "name": "Mono"}"#,
        r#"{"size": 70000, "name": "Mono"}"#,
        r#"{"size": -1, "name": "Mono"}"#,
        r#"{"size": {"a": [1]}, "name": "Mono"}"#,
    ] {
        let parsed = sample(text).unwrap();
        assert_eq!(parsed.size, 0, "{text}");
        assert_eq!(parsed.name, "Mono", "{text}");
        // Dropped, not kept with the unknown fields.
        assert!(parsed.extra.is_empty(), "{text}");
    }
}

#[test]
fn lenient_fields_still_need_a_json_object() {
    for text in ["", "[]", "3", "null", r#"{"size": }"#, r#"{"size": 1"#] {
        assert!(sample(text).is_err(), "{text:?}");
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn installed_font_family_matches_exactly_when_case_counts() {
    let installed = names(&["DejaVu Sans Mono", "Liberation Mono"]);
    let found = installed_font_family(&installed, "Liberation Mono", Platform::Linux);
    assert_eq!(found, Some("Liberation Mono"));
    assert_eq!(
        installed_font_family(&installed, "liberation mono", Platform::Linux),
        None
    );
    assert_eq!(
        installed_font_family(&installed, "Liberation", Platform::Linux),
        None
    );
    assert_eq!(
        installed_font_family(&installed, "No Such Font", Platform::Linux),
        None
    );
}

#[test]
fn installed_font_family_ignores_case_like_windows() {
    let installed = names(&["Cascadia Mono", "Consolas", "Écrin Mono"]);
    let found = installed_font_family(&installed, "cascadia MONO", Platform::Windows);
    assert_eq!(found, Some("Cascadia Mono"));
    assert_eq!(
        installed_font_family(&installed, "écrin mono", Platform::Windows),
        Some("Écrin Mono")
    );
    assert_eq!(
        installed_font_family(&installed, "Cascadia", Platform::Windows),
        None
    );
}

#[test]
fn installed_font_family_refuses_aliases_and_empty_names() {
    let installed = names(&[".SystemUIFont", ".ZedMono", ""]);
    for platform in [Platform::Linux, Platform::Windows, Platform::MacOs] {
        for requested in [".SystemUIFont", ".ZedMono", ".zedmono", ""] {
            let found = installed_font_family(&installed, requested, platform);
            assert_eq!(found, None, "{requested:?}");
        }
    }
    assert_eq!(
        installed_font_family(&[], "Liberation Mono", Platform::Linux),
        None
    );
}

#[test]
fn feature_switches_default_on_and_round_trip() {
    let settings = Settings::default();
    assert!(settings.group_hover_cards.is_on());
    assert!(settings.activity_animations.is_on());
    assert!(settings.typed_agent_status.is_on());

    let off = Settings {
        group_hover_cards: FeatureSwitch::new(false),
        activity_animations: FeatureSwitch::new(false),
        typed_agent_status: FeatureSwitch::new(false),
        ..Settings::default()
    };
    let json = off.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["group_hover_cards"], Value::Bool(false));
    assert_eq!(value["activity_animations"], Value::Bool(false));
    assert_eq!(value["typed_agent_status"], Value::Bool(false));
    assert_eq!(Settings::from_json(&json).unwrap(), off);
}

#[test]
fn feature_switches_with_a_wrong_type_use_their_default() {
    for wrong in ["\"false\"", "0", "null", "[]", "{}"] {
        let settings = Settings::from_json(&format!(
            r#"{{"group_hover_cards": {wrong}, "activity_animations": {wrong},
                "typed_agent_status": {wrong}, "font_size": 20}}"#
        ))
        .unwrap();
        assert!(settings.group_hover_cards.is_on(), "{wrong}");
        assert!(settings.activity_animations.is_on(), "{wrong}");
        assert!(settings.typed_agent_status.is_on(), "{wrong}");
        assert_eq!(settings.font_size.points(), 20.);
    }
    let one_off = Settings::from_json(r#"{"group_hover_cards": false}"#).unwrap();
    assert!(!one_off.group_hover_cards.is_on());
    assert!(one_off.activity_animations.is_on());
}

#[test]
fn performance_readout_defaults_off_and_round_trips() {
    assert!(!Settings::default().performance_readout.is_on());
    assert!(
        !Settings::from_json(r#"{"performance_readout": "yes"}"#)
            .unwrap()
            .performance_readout
            .is_on()
    );
    let on = Settings {
        performance_readout: FeatureSwitch::new(true),
        ..Settings::default()
    };
    let json = on.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["performance_readout"], Value::Bool(true));
    assert_eq!(Settings::from_json(&json).unwrap(), on);
}

#[test]
fn a_switch_defaulting_off_reads_missing_or_wrong_typed_as_off() {
    #[derive(Debug, Default, PartialEq, Deserialize)]
    #[serde(default)]
    struct Probe {
        #[serde(deserialize_with = "lenient")]
        sounds: FeatureSwitch<false>,
    }
    assert!(!Probe::default().sounds.is_on());
    assert!(!serde_json::from_str::<Probe>("{}").unwrap().sounds.is_on());
    assert!(
        !serde_json::from_str::<Probe>(r#"{"sounds":"on"}"#)
            .unwrap()
            .sounds
            .is_on()
    );
    assert!(
        serde_json::from_str::<Probe>(r#"{"sounds":true}"#)
            .unwrap()
            .sounds
            .is_on()
    );
}

#[test]
fn dependent_switch_is_disabled_with_a_caption_naming_the_parent() {
    let on = DependentState::new(true, "Command history");
    assert!(on.enabled);
    assert_eq!(on.caption, None);

    let off = DependentState::new(false, "Command history");
    assert!(!off.enabled);
    assert!(off.caption.unwrap().contains("\"Command history\""));
}

#[test]
fn a_dependent_value_is_kept_while_its_parent_is_off() {
    let mut settings =
        Settings::from_json(r#"{"tab_card": {"enabled": false, "status": false}}"#).unwrap();
    let state = DependentState::new(settings.tab_card.enabled, "Tab hover card");
    assert!(!state.enabled);
    assert!(!settings.tab_card.status);
    settings.tab_card.enabled = true;
    assert!(DependentState::new(settings.tab_card.enabled, "Tab hover card").enabled);
    assert!(!settings.tab_card.status);
}

#[test]
fn history_switches_default_on_round_trip_and_fall_back_when_mistyped() {
    let defaults = Settings::default();
    assert!(defaults.command_history.is_on());
    assert!(defaults.history_popup.is_on());
    assert!(defaults.inline_suggestions.is_on());

    let off = Settings {
        command_history: FeatureSwitch::new(false),
        history_popup: FeatureSwitch::new(false),
        inline_suggestions: FeatureSwitch::new(false),
        ..Settings::default()
    };
    let json = off.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    for key in ["command_history", "history_popup", "inline_suggestions"] {
        assert_eq!(value[key], Value::Bool(false), "{key}");
    }
    assert_eq!(Settings::from_json(&json).unwrap(), off);

    let mistyped = Settings::from_json(
        r#"{"command_history": "no", "history_popup": 0, "inline_suggestions": null}"#,
    )
    .unwrap();
    assert_eq!(mistyped, Settings::default());
    // A retained child stays off while the master is on again.
    let child =
        Settings::from_json(r#"{"command_history": true, "history_popup": false}"#).unwrap();
    assert!(child.command_history.is_on() && !child.history_popup.is_on());
    assert!(child.inline_suggestions.is_on());
}

#[test]
fn a_switch_with_two_parents_names_the_first_one_that_is_off() {
    let ok =
        DependentState::requiring(&[("Command history", true), ("Restore previous tabs", true)]);
    assert!(ok.enabled && ok.caption.is_none());
    let second =
        DependentState::requiring(&[("Command history", true), ("Restore previous tabs", false)]);
    assert!(!second.enabled);
    assert!(
        second
            .caption
            .unwrap()
            .contains("\"Restore previous tabs\"")
    );
    let both =
        DependentState::requiring(&[("Command history", false), ("Restore previous tabs", false)]);
    assert!(both.caption.unwrap().contains("\"Command history\""));
    assert_eq!(
        DependentState::new(false, "A"),
        DependentState::requiring(&[("A", false)])
    );
}

#[test]
fn workspace_switches_default_on_round_trip_and_fall_back_when_mistyped() {
    let defaults = Settings::default();
    assert!(defaults.restore_tabs.is_on() && defaults.remember_last_command.is_on());

    let off = Settings {
        restore_tabs: FeatureSwitch::new(false),
        remember_last_command: FeatureSwitch::new(false),
        ..Settings::default()
    };
    let json = off.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    for key in ["restore_tabs", "remember_last_command"] {
        assert_eq!(value[key], Value::Bool(false), "{key}");
    }
    assert_eq!(Settings::from_json(&json).unwrap(), off);

    let mistyped =
        Settings::from_json(r#"{"restore_tabs": "no", "remember_last_command": 0}"#).unwrap();
    assert_eq!(mistyped, Settings::default());
    let child = Settings::from_json(r#"{"restore_tabs": false}"#).unwrap();
    assert!(!child.restore_tabs.is_on() && child.remember_last_command.is_on());
}

#[test]
fn restart_running_commands_defaults_off_and_round_trips() {
    assert!(!Settings::default().restart_running_commands.is_on());
    assert_eq!(
        Settings::from_json(r#"{"restart_running_commands": "yes"}"#).unwrap(),
        Settings::default()
    );
    let on = Settings {
        restart_running_commands: FeatureSwitch::new(true),
        ..Settings::default()
    };
    let json = on.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["restart_running_commands"], Value::Bool(true));
    assert_eq!(Settings::from_json(&json).unwrap(), on);
}

#[test]
fn file_panes_switch_defaults_on_round_trips_and_falls_back_when_mistyped() {
    assert!(Settings::default().file_panes.is_on());
    let off = Settings {
        file_panes: FeatureSwitch::new(false),
        file_viewer_fraction: ViewerFraction::new(0.4),
        file_explorer_width: ExplorerWidth::new(321.),
        ..Settings::default()
    };
    let json = off.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["file_panes"], Value::Bool(false));
    // The widths are written back untouched while the panes are off.
    let back = Settings::from_json(&json).unwrap();
    assert_eq!(back, off);
    assert_eq!(back.file_viewer_fraction, off.file_viewer_fraction);
    assert_eq!(back.file_explorer_width, off.file_explorer_width);
    for wrong in ["\"no\"", "0", "null", "[]"] {
        let settings = Settings::from_json(&format!(r#"{{"file_panes": {wrong}}}"#)).unwrap();
        assert!(settings.file_panes.is_on(), "{wrong}");
    }
    assert!(Settings::from_json("{}").unwrap().file_panes.is_on());
}

#[test]
fn merge_requests_page_switch_defaults_on_round_trips_and_falls_back_when_mistyped() {
    assert!(Settings::default().merge_requests_page.is_on());
    let off = Settings {
        merge_requests_page: FeatureSwitch::new(false),
        ..Settings::default()
    };
    let json = off.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["merge_requests_page"], Value::Bool(false));
    assert_eq!(Settings::from_json(&json).unwrap(), off);
    for wrong in ["\"no\"", "0", "null", "[]"] {
        let json = format!(r#"{{"merge_requests_page": {wrong}}}"#);
        assert!(
            Settings::from_json(&json)
                .unwrap()
                .merge_requests_page
                .is_on(),
            "{wrong}"
        );
    }
}

#[test]
fn reminders_default_on_after_a_day_with_no_settings_file() {
    for settings in [Settings::default(), Settings::from_json("{}").unwrap()] {
        assert!(settings.gitlab_reminders.is_on());
        let delays = settings.reminder_delays().unwrap();
        assert_eq!((delays.after.hours(), delays.again.hours()), (24, 24));
    }
}

#[test]
fn reminder_settings_round_trip_and_fall_back_when_mistyped() {
    let set = Settings {
        gitlab_reminders: FeatureSwitch::new(false),
        gitlab_remind_after_hours: ReminderHours::new(3.0),
        gitlab_remind_again_hours: ReminderHours::new(168.0),
        ..Settings::default()
    };
    let json = set.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["gitlab_reminders"], Value::Bool(false));
    assert_eq!(value["gitlab_remind_after_hours"], Value::from(3));
    assert_eq!(value["gitlab_remind_again_hours"], Value::from(168));
    assert_eq!(Settings::from_json(&json).unwrap(), set);
    let wrong = r#"{"gitlab_reminders": "no", "gitlab_remind_after_hours": "x",
        "gitlab_remind_again_hours": 1000}"#;
    let read = Settings::from_json(wrong).unwrap();
    assert!(read.gitlab_reminders.is_on());
    assert_eq!(read.gitlab_remind_after_hours.hours(), 24);
    assert_eq!(read.gitlab_remind_again_hours.hours(), 168, "clamped");
}

#[test]
fn showing_reviewers_defaults_off_round_trips_and_falls_back_when_mistyped() {
    for settings in [Settings::default(), Settings::from_json("{}").unwrap()] {
        assert!(!settings.gitlab_show_reviewers);
    }
    let on = Settings {
        gitlab_show_reviewers: true,
        ..Settings::default()
    };
    let json = on.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["gitlab_show_reviewers"], Value::Bool(true));
    assert_eq!(Settings::from_json(&json).unwrap(), on);
    let wrong = r#"{"gitlab_show_reviewers": "yes"}"#;
    assert!(!Settings::from_json(wrong).unwrap().gitlab_show_reviewers);
}

#[test]
fn my_reviews_first_defaults_off_round_trips_and_gives_the_review_order() {
    let wrong = r#"{"gitlab_my_reviews_first": "yes"}"#;
    for json in ["{}", wrong] {
        let settings = Settings::from_json(json).unwrap();
        assert_eq!(settings.review_order(), ReviewOrder::ByState, "{json}");
    }
    let on = Settings {
        gitlab_my_reviews_first: true,
        ..Settings::default()
    };
    let json = on.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["gitlab_my_reviews_first"], Value::Bool(true));
    let read = Settings::from_json(&json).unwrap();
    assert_eq!(read, on);
    assert_eq!(read.review_order(), ReviewOrder::MyReviewsFirst);
    assert!(!read.gitlab_show_reviewers, "independent of Show reviewers");
}

#[test]
fn notifying_my_reviews_only_defaults_off_round_trips_and_gives_the_scope() {
    let wrong = r#"{"gitlab_notify_my_reviews_only": "yes"}"#;
    for json in ["{}", wrong] {
        let settings = Settings::from_json(json).unwrap();
        assert_eq!(settings.notify_scope(), NotifyScope::Subscribed, "{json}");
    }
    let on = Settings {
        gitlab_notify_my_reviews_only: true,
        ..Settings::default()
    };
    let json = on.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["gitlab_notify_my_reviews_only"], Value::Bool(true));
    let read = Settings::from_json(&json).unwrap();
    assert_eq!(read, on);
    assert_eq!(read.notify_scope(), NotifyScope::MyReviews);
    assert!(!read.gitlab_show_reviewers && !read.gitlab_my_reviews_first);
}

#[test]
fn ignored_users_default_to_none_round_trip_as_typed_and_fall_back_when_mistyped() {
    for json in ["{}", r#"{"gitlab_ignore_comments_from": ["sonarqube"]}"#] {
        let settings = Settings::from_json(json).unwrap();
        assert_eq!(settings.gitlab_ignore_comments_from, "", "{json}");
        assert_eq!(settings.ignored_users(), IgnoredUsers::default());
    }
    let set = Settings {
        gitlab_ignore_comments_from: "@SonarQube , ci-bot".to_owned(),
        ..Settings::default()
    };
    let read = Settings::from_json(&set.to_json().unwrap()).unwrap();
    assert_eq!(read, set);
    let expected = IgnoredUsers::parse("sonarqube,ci-bot");
    assert_eq!(read.ignored_users(), expected);
}

#[test]
fn checking_out_the_branch_defaults_off_round_trips_and_falls_back_when_mistyped() {
    for settings in [Settings::default(), Settings::from_json("{}").unwrap()] {
        assert!(!settings.gitlab_checkout_branch);
    }
    let on = Settings {
        gitlab_checkout_branch: true,
        ..Settings::default()
    };
    let json = on.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["gitlab_checkout_branch"], Value::Bool(true));
    assert_eq!(Settings::from_json(&json).unwrap(), on);
    let wrong = r#"{"gitlab_checkout_branch": "yes"}"#;
    assert!(!Settings::from_json(wrong).unwrap().gitlab_checkout_branch);
}

#[test]
fn running_in_a_worktree_defaults_off_round_trips_and_falls_back_when_mistyped() {
    for settings in [Settings::default(), Settings::from_json("{}").unwrap()] {
        assert!(!settings.gitlab_run_in_worktree);
    }
    let on = Settings {
        gitlab_run_in_worktree: true,
        ..Settings::default()
    };
    let json = on.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["gitlab_run_in_worktree"], Value::Bool(true));
    assert_eq!(Settings::from_json(&json).unwrap(), on);
    let wrong = r#"{"gitlab_run_in_worktree": "yes"}"#;
    assert!(!Settings::from_json(wrong).unwrap().gitlab_run_in_worktree);
}

#[test]
fn agent_prompts_are_empty_and_run_with_claude_with_no_settings_file() {
    for settings in [Settings::default(), Settings::from_json("{}").unwrap()] {
        assert_eq!(settings.prompt_agent(), CLAUDE);
        for slot in PromptSlot::ALL {
            assert_eq!(settings.agent_prompt(slot), None);
        }
    }
}

#[test]
fn agent_prompts_round_trip_per_slot_and_fall_back_when_mistyped() {
    let mut set = Settings {
        gitlab_prompt_agent: "copilot".to_owned(),
        ..Settings::default()
    };
    for (index, slot) in PromptSlot::ALL.into_iter().enumerate() {
        set.set_agent_prompt(slot, format!(" /run {index} "));
    }
    let json = set.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["gitlab_prompt_agent"], "copilot");
    let keys = [
        "mine_threads",
        "mine_conflicts",
        "mine_pipeline",
        "mine_ready",
        "review_waiting",
        "review_recheck",
        "review_others",
    ];
    for (index, key) in keys.into_iter().enumerate() {
        let written = &value[format!("gitlab_prompt_{key}")];
        assert_eq!(*written, format!(" /run {index} "), "{key}");
    }
    let read = Settings::from_json(&json).unwrap();
    assert_eq!(read, set);
    assert_eq!(read.prompt_agent(), crate::agents::COPILOT);
    for (index, slot) in PromptSlot::ALL.into_iter().enumerate() {
        assert_eq!(read.agent_prompt(slot), Some(&*format!("/run {index}")));
    }
    for (key, slot) in keys.into_iter().zip(PromptSlot::ALL) {
        let wrong = format!(r#"{{"gitlab_prompt_agent": "vim", "gitlab_prompt_{key}": 3}}"#);
        let read = Settings::from_json(&wrong).unwrap();
        assert_eq!(read.prompt_agent(), CLAUDE);
        assert_eq!(read.agent_prompt(slot), None, "{key}");
    }
}

#[test]
fn reminder_delays_are_off_with_reminders_or_the_page_off() {
    let off = |reminders: bool, page: bool| Settings {
        gitlab_reminders: FeatureSwitch::new(reminders),
        merge_requests_page: FeatureSwitch::new(page),
        ..Settings::default()
    };
    assert!(off(false, true).reminder_delays().is_none());
    assert!(off(true, false).reminder_delays().is_none());
    assert!(off(true, true).reminder_delays().is_some());
}

#[test]
fn git_page_switch_defaults_on_round_trips_and_falls_back_when_mistyped() {
    assert!(Settings::default().git_page.is_on());
    let off = Settings {
        git_page: FeatureSwitch::new(false),
        ..Settings::default()
    };
    let json = off.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["git_page"], Value::Bool(false));
    assert_eq!(Settings::from_json(&json).unwrap(), off);
    for wrong in ["\"no\"", "0", "null", "[]"] {
        let settings = Settings::from_json(&format!(r#"{{"git_page": {wrong}}}"#)).unwrap();
        assert!(settings.git_page.is_on(), "{wrong}");
    }
}

#[test]
fn git_status_switch_defaults_on_round_trips_and_falls_back_when_mistyped() {
    assert!(Settings::default().git_status.is_on());
    assert!(Settings::from_json("{}").unwrap().git_status.is_on());
    let off = Settings {
        git_status: FeatureSwitch::new(false),
        ..Settings::default()
    };
    let json = off.to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["git_status"], Value::Bool(false));
    assert_eq!(Settings::from_json(&json).unwrap(), off);
    for wrong in ["\"no\"", "0", "null", "[]"] {
        let settings = Settings::from_json(&format!(r#"{{"git_status": {wrong}}}"#)).unwrap();
        assert!(settings.git_status.is_on(), "{wrong}");
    }
}

#[test]
fn card_changes_hide_without_git_status_and_keep_their_values() {
    let fields = TabCardFields {
        changed_files: true,
        ..TabCardFields::default()
    };
    let shown = fields.with_git_status(false);
    assert!(!shown.keeps(TabCardField::Changes));
    assert!(!shown.keeps(TabCardField::ChangedFiles));
    assert!(shown.keeps(TabCardField::Location));
    assert!(shown.active());
    assert_eq!(fields.with_git_status(true), fields);
    let only_changes = TabCardFields {
        status: false,
        location: false,
        program_title: false,
        session_kind: false,
        ..TabCardFields::default()
    };
    assert!(
        !only_changes.with_git_status(false).active(),
        "nothing left to show"
    );
}

#[test]
fn keybindings_are_kept_as_written_and_mistyped_gives_none() {
    let text = r#"{"keybindings": {"ctrl-v": null, "ctrl-shift-v": "Paste", "x": 3}}"#;
    let settings = Settings::from_json(text).unwrap();
    assert_eq!(settings.keybindings.entries().len(), 3);
    let again = Settings::from_json(&settings.to_json().unwrap()).unwrap();
    assert_eq!(again.keybindings, settings.keybindings);
    assert_eq!(again.keybindings.entries()["ctrl-v"], Value::Null);
    for text in [
        r#"{"keybindings": 1}"#,
        r#"{"keybindings": ["ctrl-v"]}"#,
        "{}",
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert!(settings.keybindings.entries().is_empty(), "{text}");
    }
}

#[test]
fn ui_theme_names_round_trip_and_match_the_file() {
    for theme in [UiTheme::Light, UiTheme::Dark, UiTheme::Sepia] {
        assert_eq!(UiTheme::from_name(theme.as_str()), Some(theme));
        let json = serde_json::to_string(&theme).unwrap();
        assert_eq!(json, format!("\"{}\"", theme.as_str()));
    }
    assert_eq!(UiTheme::from_name("system"), None);
}

#[test]
fn wsl_start_folder_defaults_to_home_unless_in_distro() {
    for text in [
        "{}",
        r#"{"wsl_start_folder": "linux"}"#,
        r#"{"wsl_start_folder": 1}"#,
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert_eq!(settings.wsl_start_folder, WslStart::HomeUnlessInDistro);
    }
    let settings = Settings::from_json(r#"{"wsl_start_folder": "current_folder"}"#).unwrap();
    assert_eq!(settings.wsl_start_folder, WslStart::CurrentFolder);
}

#[test]
fn terminal_colors_default_to_the_ui_theme_and_round_trip() {
    for text in [
        "{}",
        r#"{"terminal_colors": "neon"}"#,
        r#"{"terminal_colors": 3}"#,
    ] {
        let settings = Settings::from_json(text).unwrap();
        assert_eq!(settings.terminal_colors, TerminalColors::MatchTheme);
    }
    for theme in [UiTheme::Dark, UiTheme::Light, UiTheme::Sepia] {
        assert_eq!(TerminalColors::MatchTheme.scheme(theme), theme);
        assert_eq!(TerminalColors::Dark.scheme(theme), UiTheme::Dark);
        assert_eq!(TerminalColors::Light.scheme(theme), UiTheme::Light);
        assert_eq!(TerminalColors::Sepia.scheme(theme), UiTheme::Sepia);
    }
    for colors in [
        TerminalColors::MatchTheme,
        TerminalColors::Dark,
        TerminalColors::Light,
        TerminalColors::Sepia,
    ] {
        assert_eq!(TerminalColors::from_name(colors.as_str()), Some(colors));
        let json = serde_json::to_string(&colors).unwrap();
        assert_eq!(json, format!("\"{}\"", colors.as_str()));
    }
}

#[test]
fn a_file_with_a_byte_order_mark_loads() {
    let settings = Settings {
        font_size: FontSize::new(17.),
        ..Settings::default()
    };
    let text = format!("\u{feff}{}", settings.to_json().unwrap());
    assert_eq!(Settings::from_json(&text).unwrap(), settings);
}
