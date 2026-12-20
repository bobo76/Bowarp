//! A subscription row's folder (docs/ux-decisions.md "Merge Requests page", the project folder
//! entries): the path field (saved on Enter or leaving it), Use for a folder suggested from the
//! open tabs, Browse… (the system folder dialog), the ×, then what the folder holds as
//! `project_folders` last found it, never refusing a save.

use std::fmt::Display;
use std::path::PathBuf;
use std::rc::Rc;

use futures::channel::oneshot::Canceled;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    SharedString, Styled, Window, div,
};
use workspace_model::gitlab::connection::{ResultLine, Tone};

use super::super::{Binding, SetValue, text_field};
use super::{result_text, subscriptions_editable, unsubscribe_button};
use crate::project_folders::{self, FolderState};
use crate::settings_file;

const PLACEHOLDER: &str = "the selected tab's folder";
const NO_DIALOG: &str = "The folder dialog isn't available here: type the folder's path.";

/// The row's controls, then its folder's line when there is one.
pub(super) fn folder_control(url: &str, id: u64, window: &mut Window, cx: &mut App) -> AnyElement {
    let settings = settings_file::settings(cx);
    let folder = settings
        .gitlab_subscriptions
        .folder(url, id)
        .map(str::to_owned);
    let enabled = subscriptions_editable(cx);
    let state = project_folders::state(id, folder.as_deref(), cx);
    let value = folder.clone().unwrap_or_default();
    let field = text_field(value, &binding(url, id), PLACEHOLDER.into(), window, cx);
    let suggested = match &state {
        Some(FolderState::Suggested(suggestion)) => Some(suggestion.folder.clone()),
        _ => None,
    };
    let controls = controls(url, id, field.disabled(!enabled), suggested, enabled, cx);
    let line = folder_line(folder.is_some(), state, cx);
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(controls)
        .when_some(line, |column, line| {
            column.child(result_text(format!("gitlab-folder-{id}").into(), line, cx))
        })
        .into_any_element()
}

/// The row's controls: the field, Use when a folder is `suggested`, Browse… and the ×.
fn controls(
    url: &str,
    id: u64,
    field: impl IntoElement,
    suggested: Option<PathBuf>,
    enabled: bool,
    cx: &mut App,
) -> Div {
    let field = div()
        .debug_selector(move || format!("gitlab-folder-field-{id}"))
        .child(field);
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(field)
        .when_some(suggested, |row, folder| {
            let button = use_button(url, id, folder, enabled);
            row.child(
                div()
                    .debug_selector(move || format!("gitlab-folder-use-{id}"))
                    .child(button),
            )
        })
        .child(browse_button(url, id, enabled))
        .child(unsubscribe_button(url.to_owned(), id, cx))
}

/// The line under the controls: the check, "Checking…" while one runs for a folder not
/// checked yet, the suggestion; none for an empty folder without one.
fn folder_line(set: bool, state: Option<FolderState>, cx: &App) -> Option<ResultLine> {
    match state {
        Some(FolderState::Checked(check)) => Some(check.line()),
        Some(FolderState::Suggested(suggestion)) => Some(suggestion.line()),
        None if set && project_folders::checking(cx) => Some(ResultLine {
            tone: Tone::Busy,
            text: "Checking the folder…".to_owned(),
            details: None,
        }),
        None => None,
    }
}

/// The field's binding: the folder of project `id` on `url`, saved as typed (trimmed).
fn binding(url: &str, id: u64) -> Binding<String> {
    let save: SetValue<String> = Rc::new({
        let url = url.to_owned();
        move |folder, cx| save_folder(&url, id, &folder, cx)
    });
    Binding {
        key: format!("settings-row-gitlab-folder-{url}-{id}").into(),
        apply: save.clone(),
        save,
    }
}

fn save_folder(url: &str, id: u64, folder: &str, cx: &mut App) {
    settings_file::update(cx, |settings| {
        settings.gitlab_subscriptions.set_folder(url, id, folder)
    });
}

/// Use: set the suggested folder.
fn use_button(url: &str, id: u64, folder: PathBuf, enabled: bool) -> Button {
    let url = url.to_owned();
    Button::new(SharedString::from(format!("gitlab-folder-use-{id}")))
        .label("Use")
        .outline()
        .xsmall()
        .tooltip("Set the folder suggested below")
        .disabled(!enabled)
        .on_click(move |_, _, cx| {
            save_folder(&url, id, &folder.to_string_lossy(), cx);
        })
}

fn browse_button(url: &str, id: u64, enabled: bool) -> Button {
    let url = url.to_owned();
    Button::new(SharedString::from(format!("gitlab-folder-browse-{id}")))
        .icon(IconName::FolderOpen)
        .label("Browse…")
        .ghost()
        .xsmall()
        .disabled(!enabled)
        .on_click(move |_, window, cx| browse(url.clone(), id, window, cx))
}

/// Ask the system folder dialog for the folder; where there is none (Linux without a desktop
/// portal), a warning says to type it.
fn browse(url: String, id: u64, window: &mut Window, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Use this folder".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let answer = picked.await;
            let _ = cx.update(|window, cx| take_pick(answer, &url, id, window, cx));
        })
        .detach();
}

/// What the dialog answered: a folder, nothing (cancelled), or that it failed.
type Pick<E> = Result<Result<Option<Vec<PathBuf>>, E>, Canceled>;

fn take_pick<E: Display>(answer: Pick<E>, url: &str, id: u64, window: &mut Window, cx: &mut App) {
    match answer {
        Ok(Ok(Some(paths))) => {
            if let Some(path) = paths.first() {
                save_folder(url, id, &path.to_string_lossy(), cx);
            }
        }
        Ok(Ok(None)) => {}
        Ok(Err(error)) => {
            log::warn!("folder dialog failed: {error}");
            window.push_notification(Notification::warning(NO_DIALOG), cx);
        }
        Err(Canceled) => window.push_notification(Notification::warning(NO_DIALOG), cx),
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, Context, Render, TestAppContext, VisualTestContext};
    use workspace_model::FeatureSwitch;
    use workspace_model::gitlab::projects::Project;

    use super::*;

    const URL: &str = "https://gitlab.example.com";

    struct FolderPage;

    impl Render for FolderPage {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().w_full().child(folder_control(URL, 1, window, cx))
        }
    }

    /// Project 1 subscribed with no folder, the page's switch `on`, open tabs in `tabs`.
    fn folder_page(cx: &mut TestAppContext, on: bool, tabs: Vec<PathBuf>) -> VisualTestContext {
        cx.update(|cx| {
            gpui_kit::init(cx);
            settings_file::init_in_memory(cx);
            settings_file::update(cx, |settings| {
                settings.gitlab_url = URL.to_owned();
                settings.merge_requests_page = FeatureSwitch::new(on);
                let project = Project::new(1, "group/app");
                settings.gitlab_subscriptions.subscribe(URL, project);
            });
            cx.observe_global::<project_folders::ProjectFolders>(|cx| cx.refresh_windows())
                .detach();
            project_folders::refresh(|_| tabs, cx);
        });
        let window = cx.add_window(|window, cx| Root::new(cx.new(|_| FolderPage), window, cx));
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx
    }

    fn folder(cx: &mut VisualTestContext) -> Option<String> {
        cx.update(|_, cx| {
            let settings = settings_file::settings(cx);
            settings
                .gitlab_subscriptions
                .folder(URL, 1)
                .map(str::to_owned)
        })
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let bounds = cx.debug_bounds(selector).unwrap();
        cx.simulate_click(bounds.center(), Default::default());
        cx.run_until_parked();
    }

    /// A git repository whose origin is `group/app` on `URL`; `None` without git.
    fn repo(name: &str) -> Option<PathBuf> {
        let dir = std::env::temp_dir().join(format!("agentws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .is_ok_and(|output| output.status.success())
        };
        let origin = "git@gitlab.example.com:group/app.git";
        (git(&["init", "-q"]) && git(&["remote", "add", "origin", origin])).then_some(dir)
    }

    #[gpui::test]
    #[cfg_attr(not(debug_assertions), ignore = "checks drawn elements (debug_bounds)")]
    fn use_sets_the_suggested_folder_and_its_check_replaces_the_suggestion(
        cx: &mut TestAppContext,
    ) {
        let Some(dir) = repo("folder-use") else {
            return;
        };
        let mut cx = folder_page(cx, true, vec![dir.clone()]);
        assert!(
            cx.debug_bounds("gitlab-folder-1").is_some(),
            "the suggestion line"
        );
        click(&mut cx, "gitlab-folder-use-1");
        let top = workspace_model::git::locate(&dir).unwrap().root;
        assert_eq!(folder(&mut cx), Some(top.to_string_lossy().into_owned()));
        cx.update(|_, cx| project_folders::refresh_if_changed(|_| vec![dir.clone()], cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("gitlab-folder-use-1").is_none(),
            "set: no suggestion"
        );
        let state = cx.update(|_, cx| {
            let folder = top.to_string_lossy();
            project_folders::state(1, Some(&folder), cx)
        });
        assert_eq!(
            state,
            Some(FolderState::Checked(
                workspace_model::gitlab::project_folder::FolderCheck::Repository(top)
            ))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    #[cfg_attr(not(debug_assertions), ignore = "checks drawn elements (debug_bounds)")]
    fn a_typed_folder_is_saved_trimmed_on_enter_and_never_refused(cx: &mut TestAppContext) {
        let mut cx = folder_page(cx, true, Vec::new());
        assert!(
            cx.debug_bounds("gitlab-folder-use-1").is_none(),
            "nothing to suggest"
        );
        click(&mut cx, "gitlab-folder-field-1");
        cx.simulate_input(" /no/such/folder ");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(folder(&mut cx).as_deref(), Some("/no/such/folder"));
    }

    #[gpui::test]
    #[cfg_attr(not(debug_assertions), ignore = "checks drawn elements (debug_bounds)")]
    fn with_the_switch_off_the_folder_cannot_change(cx: &mut TestAppContext) {
        let Some(dir) = repo("folder-off") else {
            return;
        };
        let mut cx = folder_page(cx, false, vec![dir.clone()]);
        click(&mut cx, "gitlab-folder-use-1");
        assert_eq!(folder(&mut cx), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
