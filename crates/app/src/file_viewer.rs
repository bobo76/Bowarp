//! The file viewer panel: a file clicked in the explorer (or a path Ctrl+clicked in the
//! terminal), shown beside the terminal. Markdown, JSON, SVG and Gherkin have a rendered view
//! (the page, the JSON laid out and colored, the drawing, the scenarios) and a raw one; other
//! text files only the raw one, and images only the drawing. The raw view edits the file, and
//! Ctrl+S saves it. Each tab has its own viewer. The file is read, checked and written off the
//! UI thread, where a network or WSL file could freeze the window.

use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Editor, EditorState, InputEvent, Position};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::text::{MarkdownExtensions, TextView, TextViewState};
use gpui_kit::component::{ActiveTheme, IconName, Selectable, Sizable, WindowExt};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, DevicePixels, Div, Entity, EventEmitter,
    Focusable, Hsla, ImgResourceLoader, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ObjectFit, ParentElement, Render, RenderImage, Resource, SMOOTH_SVG_SCALE_FACTOR, SharedString,
    Size, Styled, StyledImage, Subscription, SvgRenderer, Task, WeakEntity, Window, div, img, px,
};
use image::{ImageError, ImageReader};
use notify::{Event, EventKind};
use workspace_model::display_path;
use workspace_model::file_tree::entry_name;
use workspace_model::file_view::{self, JsonError, ViewKind};
use workspace_model::gherkin;
use workspace_model::links;

use crate::folder_watcher::{FolderWatcher, WatchesFolders, same_path};
use crate::renames;

mod search;

use search::ViewerSearch;

/// Shown for an image (or an SVG drawing) that does not decode.
const UNREADABLE_IMAGE: &str = "The image could not be read.";

/// What the viewer tells the workspace.
pub enum ViewerEvent {
    /// A file is now shown.
    Opened,
    /// The panel was closed.
    Closed,
    /// A Markdown link to a folder was clicked: show it in the explorer.
    RevealFolder(PathBuf),
    /// The file was saved (Ctrl+S).
    Saved(PathBuf),
}

/// A place in a file to show: 1-based, as compilers print it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilePlace {
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Rendered,
    Raw,
}

/// The rendered view of the text, as it was when the view was last shown.
enum Rendered {
    Markdown(MarkdownPage),
    Json(Entity<EditorState>),
    InvalidJson(JsonError),
    /// An SVG drawn from the text at its own size, or `Err` when it does not parse.
    Svg(Result<Arc<RenderImage>, ()>),
    /// A feature file's page.
    Gherkin(GherkinPage),
    /// Why the feature file is shown as written (an unknown language, no Feature line).
    UnreadableGherkin(String),
}

/// A feature file's page: Markdown made from the file, its cards drawn as block surfaces.
struct GherkinPage {
    page: MarkdownPage,
    /// The spoken language's name, when not English.
    language: Option<SharedString>,
}

/// The Markdown page: its state (text, highlights). The page scrolls itself and lays out only
/// the blocks in view: a long file laid out whole made every frame of the window slow.
struct MarkdownPage {
    state: Entity<TextViewState>,
    /// Tells the search when the page's text changes.
    _changes: Subscription,
}

struct OpenFile {
    kind: ViewKind,
    mode: Mode,
    /// The text as last read or saved.
    saved: String,
    editor: Entity<EditorState>,
    rendered: Option<Rendered>,
    /// Edited since last read or saved.
    dirty: bool,
    _edits: Subscription,
}

enum Content {
    /// The file is being read for the first time.
    Loading,
    Open(OpenFile),
    /// A raster image, drawn from the file (GPUI caches it by path until the file changes).
    Image,
    /// Why the file is not shown.
    Unviewable(String),
}

pub struct FileViewer {
    path: Option<PathBuf>,
    content: Option<Content>,
    /// Without a platform watcher, the file is not reloaded.
    watcher: FolderWatcher,
    /// The read of the file shown running off the UI thread: replacing or dropping it cancels
    /// it.
    reading: Option<Task<()>>,
    /// The rendered view being made off the UI thread (pretty JSON, a drawn SVG, a feature
    /// page): replacing or dropping it cancels it, so a stale view never replaces a newer one.
    rendering: Option<Task<()>>,
    /// Where to put the cursor once the file being read is shown.
    place: FilePlace,
    /// The last save started. The next one waits for it, so two saves never write at once.
    saving: Option<Task<()>>,
    /// Where the file shown is, shared with its saves: one still running off the UI thread
    /// follows a rename and doesn't write a deleted file (`None`) back. The next file shown gets
    /// a new one.
    location: Arc<Mutex<Option<PathBuf>>>,
    /// The tab's folder, from which nested folders are watched ([`FolderWatcher::watch_only`]).
    watch_root: Option<PathBuf>,
    /// For shortening the folder to `~` in the header.
    home: Option<PathBuf>,
    /// Ctrl+F in the rendered Markdown view and the feature page.
    search: ViewerSearch,
}

/// What was read of the file to show.
enum FileRead {
    /// Whether the image may be shown, or why not.
    Image(Result<(), String>),
    /// The text, or why it is not shown.
    Text(Result<String, String>),
}

/// Whether a save may replace changes made to the file outside the viewer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DiskCheck {
    /// Don't write when the file changed on disk since it was read.
    KeepChanges,
    Overwrite,
}

/// The file and the text of one save.
struct Save {
    /// See [`FileViewer::location`].
    location: Arc<Mutex<Option<PathBuf>>>,
    text: String,
}

impl Save {
    /// Where the file is now; `None` once it is deleted.
    fn path(&self) -> Option<PathBuf> {
        self.location.lock().unwrap().clone()
    }
}

enum SaveOutcome {
    /// The file and the text it now holds.
    Written { path: PathBuf, text: String },
    /// Not written: the file changed on disk since it was read.
    ChangedOnDisk,
    /// Not written: the file was deleted from the explorer meanwhile.
    FileDeleted,
    /// Not written, and why.
    Failed(String),
}

impl EventEmitter<ViewerEvent> for FileViewer {}

impl WatchesFolders for FileViewer {
    const OWNER: &'static str = "file viewer";

    fn ignores(event: &Event) -> bool {
        matches!(event.kind, EventKind::Access(_))
    }

    /// Reload the file when it changed on disk.
    fn on_folder_changes(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_open = |open: &PathBuf| paths.iter().any(|path| same_path(path, open));
        if self.path.as_ref().is_some_and(is_open) {
            self.reload(window, cx);
        }
    }

    fn on_changes_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(window, cx);
    }
}

impl FileViewer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            path: None,
            content: None,
            watcher: FolderWatcher::new(window, cx),
            reading: None,
            rendering: None,
            place: FilePlace::default(),
            saving: None,
            location: Arc::default(),
            watch_root: None,
            home: std::env::home_dir(),
            search: ViewerSearch::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.path.is_some()
    }

    /// Show `path`, asking first when the file shown has unsaved edits.
    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_at(path, FilePlace::default(), window, cx);
    }

    /// Show `path` with the cursor at `place` (in the raw view, where lines show), asking
    /// first when another file shown has unsaved edits.
    pub fn open_at(
        &mut self,
        path: PathBuf,
        place: FilePlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.path.as_ref() == Some(&path) {
            self.go_to(place, window, cx);
            return;
        }
        self.discard_then(window, cx, move |viewer, window, cx| {
            viewer.load(path.clone(), place, window, cx);
        });
    }

    /// Put the cursor at `place`, scrolled into view, switching to the raw view; once the file
    /// is shown, when it is still being read.
    fn go_to(&mut self, place: FilePlace, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = place.line else {
            return;
        };
        if matches!(self.content, Some(Content::Loading)) {
            self.place = place;
            return;
        }
        self.set_mode(Mode::Raw, window, cx);
        let Some(file) = self.open_file() else {
            return;
        };
        let position = Position {
            line: line.saturating_sub(1),
            character: place.column.unwrap_or(1).saturating_sub(1),
        };
        file.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(position, window, cx);
        });
    }

    /// Close the panel, asking first when the file has unsaved edits.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.discard_then(window, cx, |viewer, window, cx| {
            viewer.clear(window, cx);
            cx.emit(ViewerEvent::Closed);
        });
    }

    /// Close the panel without asking: the file shown was deleted. Returns its path when unsaved
    /// edits went with it. No `Closed` event: the workspace, which calls this, decides where the
    /// keyboard goes. The viewer stays usable, as a question still open may go on with it.
    pub(crate) fn close_deleted(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let lost = self.path.clone().filter(|_| self.is_dirty());
        // A save that has not begun to write would bring the file back. It still ends, telling
        // whoever waits for it.
        *self.location.lock().unwrap() = None;
        self.clear(window, cx);
        lost
    }

    /// The file shown was renamed to `to`: show it there, unsaved edits included. A new
    /// extension may show it as another kind of file, but not while edits wait.
    pub(crate) fn follow_rename(
        &mut self,
        to: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = |path: &Path| {
            let name = entry_name(path);
            (
                file_view::view_kind(&name),
                file_view::editor_language(&name),
            )
        };
        let new_kind = self.path().is_some_and(|from| kind(from) != kind(&to));
        if new_kind && !self.is_dirty() {
            self.load(to, FilePlace::default(), window, cx);
            return;
        }
        self.forget_image(window, cx);
        *self.location.lock().unwrap() = Some(to.clone());
        self.watch(to.parent(), cx);
        self.path = Some(to);
        // A read under way was of the old path.
        self.reload(window, cx);
        cx.notify();
    }

    /// Watch the next file's folder as one in `root`.
    pub(crate) fn set_watch_root(&mut self, root: Option<PathBuf>) {
        self.watch_root = root;
    }

    /// Show no file.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_search(cx);
        self.forget_image(window, cx);
        self.path = None;
        self.content = None;
        self.reading = None;
        self.rendering = None;
        self.watch(None, cx);
        cx.notify();
    }

    /// A question about the file ended without going on. When the file was deleted while it was
    /// open, what had the keyboard before it is gone: the workspace places it.
    fn question_ended(&self, cx: &mut Context<Self>) {
        if !self.is_open() {
            cx.emit(ViewerEvent::Closed);
        }
    }

    /// The folders the viewer asked to watch last.
    #[cfg(test)]
    pub(crate) fn watched_for_test(&self) -> std::collections::HashSet<PathBuf> {
        self.watcher.wanted()
    }

    #[cfg(test)]
    pub(crate) fn mark_dirty_for_test(&mut self, dirty: bool) {
        if let Some(file) = self.open_file_mut() {
            file.dirty = dirty;
        }
    }

    #[cfg(test)]
    pub(crate) fn edit_for_test(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(file) = self.open_file_mut() {
            let editor = file.editor.clone();
            file.dirty = true;
            editor.update(cx, |editor, cx| {
                editor.set_value(text.to_owned(), window, cx)
            });
        }
    }

    #[cfg(test)]
    pub(crate) fn reload_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(window, cx);
    }

    /// The text in the editor; `None` while no text file is shown.
    #[cfg(test)]
    pub(crate) fn text_for_test(&self, cx: &App) -> Option<String> {
        let file = self.open_file()?;
        Some(file.editor.read(cx).value().to_string())
    }

    /// The rendered JSON view: the pretty text, or why it is not valid JSON; `None` when
    /// no JSON view is shown.
    #[cfg(test)]
    pub(crate) fn rendered_json_for_test(&self, cx: &App) -> Option<Result<String, String>> {
        match &self.open_file()?.rendered {
            Some(Rendered::Json(pretty)) => Some(Ok(pretty.read(cx).value().to_string())),
            Some(Rendered::InvalidJson(err)) => Some(Err(err.to_string())),
            _ => None,
        }
    }

    /// The feature page's text as shown, or the note above the raw editor; `None` when no
    /// feature view is shown.
    #[cfg(test)]
    pub(crate) fn rendered_gherkin_for_test(&self, cx: &App) -> Option<Result<String, String>> {
        match &self.open_file()?.rendered {
            Some(Rendered::Gherkin(page)) => {
                let text = page.page.state.read(cx).rendered_text();
                Some(Ok(text.as_str().to_owned()))
            }
            Some(Rendered::UnreadableGherkin(note)) => Some(Err(note.clone())),
            _ => None,
        }
    }

    /// Whether the feature page holds the keyboard focus.
    #[cfg(test)]
    pub(crate) fn gherkin_page_focused_for_test(&self, window: &Window, cx: &App) -> bool {
        let Some(Rendered::Gherkin(page)) = self.open_file().and_then(|f| f.rendered.as_ref())
        else {
            return false;
        };
        page.page.state.read(cx).focus_handle().is_focused(window)
    }

    /// Give the keyboard to the pretty JSON view or the feature page.
    #[cfg(test)]
    pub(crate) fn focus_rendered_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(file) = self.open_file() {
            focus_rendered(file.rendered.as_ref(), window, cx);
        }
    }

    /// Whether the raw editor holds the keyboard focus.
    #[cfg(test)]
    pub(crate) fn editor_focused_for_test(&self, window: &Window, cx: &App) -> bool {
        self.open_file()
            .is_some_and(|file| file.editor.read(cx).focus_handle(cx).is_focused(window))
    }

    /// Whether the pretty JSON view holds the keyboard focus.
    #[cfg(test)]
    pub(crate) fn pretty_json_focused_for_test(&self, window: &Window, cx: &App) -> bool {
        let Some(Rendered::Json(pretty)) = self.open_file().and_then(|f| f.rendered.as_ref())
        else {
            return false;
        };
        pretty.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Focus the raw editor, as a click into it does.
    #[cfg(test)]
    pub(crate) fn focus_editor_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(file) = self.open_file() {
            file.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn save_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(window, cx);
    }

    /// Whether the file shown has edits not saved.
    pub(crate) fn is_dirty(&self) -> bool {
        self.open_file().is_some_and(|file| file.dirty)
    }

    /// Run `then` now, or once the user has saved or dropped the unsaved edits (Save /
    /// Discard / Cancel; Enter saves).
    pub(crate) fn discard_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.discard_then_or(window, cx, then, |_| {});
    }

    /// [`Self::discard_then`], also telling the caller when the user cancels the question (or
    /// the save it asked for fails or is cancelled).
    pub(crate) fn discard_then_or(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        on_cancel: impl Fn(&mut App) + 'static,
    ) {
        if !self.is_dirty() {
            then(self, window, cx);
            return;
        }
        let name = self.file_name();
        let viewer = cx.entity().downgrade();
        let then: AfterUnsaved = Rc::new(then);
        let on_cancel: Rc<dyn Fn(&mut App)> = Rc::new(on_cancel);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let choice = UnsavedChoice {
                viewer: viewer.clone(),
                then: then.clone(),
                on_cancel: on_cancel.clone(),
            };
            let (on_enter, on_escape) = (choice.clone(), choice.clone());
            alert
                .title(format!("Save changes to \"{name}\"?"))
                .description("Your edits are lost if you don't save them.")
                // Enter saves, Esc cancels; the footer's buttons do the same, and Discard.
                .on_ok(move |_, window, cx| {
                    on_enter.save(window, cx);
                    true
                })
                .on_cancel(move |_, _, cx| {
                    on_escape.cancel(cx);
                    true
                })
                .footer(unsaved_footer(choice))
        });
    }

    /// Show `path` with the cursor at `place`. The panel opens empty and shows the file once
    /// it is read.
    fn load(
        &mut self,
        path: PathBuf,
        place: FilePlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hide_search(cx);
        self.forget_image(window, cx);
        self.content = Some(Content::Loading);
        self.rendering = None;
        self.place = place;
        self.watch(path.parent(), cx);
        self.location = Arc::new(Mutex::new(Some(path.clone())));
        self.path = Some(path);
        self.reload(window, cx);
        cx.emit(ViewerEvent::Opened);
        cx.notify();
    }

    fn open_text(
        &self,
        name: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> OpenFile {
        let kind = file_view::view_kind(name);
        let language = file_view::editor_language(name);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .default_value(text.clone())
        });
        let edits = cx.subscribe(&editor, |viewer, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event
                && let Some(file) = viewer.open_file_mut()
                && !file.dirty
            {
                file.dirty = true;
                cx.notify();
            }
        });
        let mode = if kind.has_rendered_view() {
            Mode::Rendered
        } else {
            Mode::Raw
        };
        OpenFile {
            kind,
            mode,
            saved: text,
            editor,
            rendered: None,
            dirty: false,
            _edits: edits,
        }
    }

    fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_file().is_none_or(|file| file.mode == mode) {
            return;
        }
        // The raw view has no search yet: the bar closes, its focus going to the editor.
        let search_focused = self.search_has_focus(window, cx);
        self.hide_search(cx);
        let Some(file) = self.open_file_mut() else {
            return;
        };
        file.mode = mode;
        if search_focused {
            file.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        }
        if mode == Mode::Rendered {
            // Show the edits made in the raw view.
            let text = file.editor.read(cx).value().to_string();
            self.start_render(text, window, cx);
        }
        cx.notify();
    }

    /// Save the edits, asking first when the file changed on disk since it was read (an agent
    /// may have written it while the edits waited).
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_then(window, cx, |_, _, _| {}, |_| {});
    }

    /// [`Self::save`], then `then` once the file is written; `on_fail` when it is not (the
    /// write failed, or the user kept the file changed on disk).
    pub(crate) fn save_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        on_fail: impl Fn(&mut App) + 'static,
    ) {
        self.start_save(
            DiskCheck::KeepChanges,
            Rc::new(then),
            Rc::new(on_fail),
            window,
            cx,
        );
    }

    /// Check and write the file off the UI thread, once a save still running has ended.
    fn start_save(
        &mut self,
        check: DiskCheck,
        then: AfterUnsaved,
        on_fail: Rc<dyn Fn(&mut App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(save) = self.save_request(cx) else {
            // Deferred: the caller may be updating what `on_fail` updates.
            cx.defer(move |cx| on_fail(cx));
            self.question_ended(cx);
            return;
        };
        let previous = self.saving.take();
        self.saving = Some(cx.spawn_in(window, async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            // Read now: the save waited for has just changed the text last saved.
            let saved = this.update(cx, |viewer, _| viewer.saved_text(&save));
            let Ok(Some(saved)) = saved else {
                let _ = cx.update(|_, cx| on_fail(cx));
                return;
            };
            let (save, outcome) = cx
                .background_spawn(async move {
                    let outcome = write_file(&save, &saved, check);
                    (save, outcome)
                })
                .await;
            let _ = this.update_in(cx, |viewer, window, cx| {
                viewer.finish_save(save, outcome, then, on_fail, window, cx);
            });
        }));
    }

    /// What a save writes now: the file shown and the editor's text.
    fn save_request(&self, cx: &App) -> Option<Save> {
        let text = self.open_file()?.editor.read(cx).value().to_string();
        Some(Save {
            location: self.location.clone(),
            text,
        })
    }

    /// Whether `save` is of the file shown.
    fn is_shown(&self, save: &Save) -> bool {
        Arc::ptr_eq(&self.location, &save.location)
    }

    /// The text of `save`'s file as last read or saved, while it is the file shown.
    fn saved_text(&self, save: &Save) -> Option<String> {
        let file = self.open_file()?;
        self.is_shown(save).then(|| file.saved.clone())
    }

    fn finish_save(
        &mut self,
        save: Save,
        outcome: SaveOutcome,
        then: AfterUnsaved,
        on_fail: Rc<dyn Fn(&mut App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.is_shown(&save);
        match outcome {
            SaveOutcome::Written { path, text } => {
                if shown && let Some(file) = self.open_file_mut() {
                    // Edits typed while the file was written are still unsaved.
                    file.dirty = file.editor.read(cx).value().as_str() != save.text;
                    file.saved = text;
                    self.refresh_edited_rendered(window, cx);
                    cx.notify();
                }
                cx.emit(ViewerEvent::Saved(path));
                then(self, window, cx);
            }
            SaveOutcome::ChangedOnDisk if shown => self.ask_overwrite(then, on_fail, window, cx),
            SaveOutcome::ChangedOnDisk | SaveOutcome::FileDeleted => on_fail(cx),
            SaveOutcome::Failed(reason) => {
                window
                    .push_notification(Notification::error(format!("Couldn't save: {reason}")), cx);
                on_fail(cx);
            }
        }
    }

    /// The file changed on disk since it was read: write over it only if the user says so.
    fn ask_overwrite(
        &mut self,
        then: AfterUnsaved,
        on_fail: Rc<dyn Fn(&mut App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.file_name();
        let viewer = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (viewer, then, on_fail) = (viewer.clone(), then.clone(), on_fail.clone());
            let (cancelled, asking) = (on_fail.clone(), viewer.clone());
            alert
                .title(format!("\"{name}\" changed on disk"))
                .description("Saving replaces the changes made outside the viewer.")
                .ok_text("Overwrite")
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let (then, on_fail) = (then.clone(), on_fail.clone());
                    let _ = viewer.update(cx, |viewer, cx| {
                        viewer.start_save(DiskCheck::Overwrite, then, on_fail, window, cx);
                    });
                    true
                })
                .on_cancel(move |_, _, cx| {
                    cancelled(cx);
                    let _ = asking.update(cx, |viewer, cx| viewer.question_ended(cx));
                    true
                })
        });
    }

    /// Watch the folder holding the file shown: a file's own watch would end when an editor
    /// replaces the file by renaming another over it.
    /// The watch is added off the UI thread (slow on a network or WSL path); one that failed
    /// is tried again at the next file opened.
    fn watch(&self, folder: Option<&Path>, cx: &App) {
        let folders = folder.map(Path::to_path_buf).into_iter().collect();
        self.watcher
            .watch_only(folders, self.watch_root.as_deref(), cx)
            .detach();
    }

    /// Read the file shown (again) off the UI thread, replacing (cancelling) a read still
    /// running.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let asked = path.clone();
            let read = cx.background_spawn(async move { read_file(&asked) }).await;
            let _ = this.update_in(cx, |viewer, window, cx| {
                viewer.show_read(&path, read, window, cx);
            });
        }));
    }

    /// Show what was read of `path`, if it is still the file shown.
    fn show_read(
        &mut self,
        path: &Path,
        read: FileRead,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.path.as_deref() != Some(path) {
            return;
        }
        match read {
            // Renamed to an image's name while edits waited: they stay until saved.
            FileRead::Image(_) if self.is_dirty() => return,
            FileRead::Image(checked) => {
                // Decoded again on the next paint: the file may have changed.
                self.forget_image(window, cx);
                self.content = Some(match checked {
                    Ok(()) => Content::Image,
                    Err(reason) => Content::Unviewable(reason),
                });
            }
            // Gone (perhaps for a moment, while being replaced): keep showing what was read.
            FileRead::Text(Err(_)) if self.open_file().is_some() => return,
            FileRead::Text(Err(reason)) => self.content = Some(Content::Unviewable(reason)),
            FileRead::Text(Ok(text)) => {
                if !self.show_text(path, text, window, cx) {
                    return;
                }
            }
        }
        let place = std::mem::take(&mut self.place);
        self.go_to(place, window, cx);
        cx.notify();
    }

    /// Show the text read: a file not shown yet (it may have become readable), or the file
    /// shown as it now is on disk, unless it has unsaved edits, which are kept. `false` when
    /// nothing changes.
    fn show_text(
        &mut self,
        path: &Path,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(file) = self.open_file_mut() else {
            let file = self.open_text(&entry_name(path), text.clone(), window, cx);
            let rendered = file.mode == Mode::Rendered;
            self.content = Some(Content::Open(file));
            if rendered {
                self.start_render(text, window, cx);
            }
            return true;
        };
        if file.dirty || file.saved == text {
            return false;
        }
        set_value_keeping_scroll(&file.editor, text.clone(), window, cx);
        file.saved = text.clone();
        if file.mode == Mode::Rendered {
            self.start_render(text, window, cx);
        }
        true
    }

    /// Make the rendered view of `text`, replacing (cancelling) one still being made. The
    /// Markdown page is shown at once: it parses itself off the UI thread. Pretty JSON, a drawn
    /// SVG and a feature page are made off the UI thread, where a large file would freeze the
    /// window; the view shown until then stays.
    fn start_render(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.open_file().map(|file| file.kind) else {
            return;
        };
        if kind == ViewKind::Markdown {
            self.rendering = None;
            self.show_rendered(Prepared::Markdown(text), window, cx);
            return;
        }
        let svg = cx.svg_renderer();
        self.rendering = Some(cx.spawn_in(window, async move |this, cx| {
            let prepared = cx
                .background_spawn(async move { prepare(kind, text, &svg) })
                .await;
            let _ = this.update_in(cx, |viewer, window, cx| {
                viewer.show_rendered(prepared, window, cx);
                cx.notify();
            });
        }));
    }

    /// Show the rendered view made of `prepared`. The raw editor holds the keyboard in the
    /// rendered view only while it shows invalid JSON or an unreadable feature file; the pretty
    /// view or the feature page that replaces it takes the keyboard over.
    fn show_rendered(&mut self, prepared: Prepared, window: &mut Window, cx: &mut Context<Self>) {
        let search_focused = self.search_has_focus(window, cx);
        let Some(file) = self.open_file_mut() else {
            return;
        };
        let previous = match file.rendered.take() {
            Some(Rendered::Svg(Ok(image))) => {
                cx.drop_image(image, Some(window));
                None
            }
            previous => previous,
        };
        let editor_focused = file.editor.read(cx).focus_handle(cx).is_focused(window);
        let page_focused = previous
            .as_ref()
            .is_some_and(|shown| rendered_focused(shown, window, cx));
        file.rendered = rendered_view(prepared, previous, window, cx);
        if file.mode != Mode::Rendered {
            return;
        }
        if editor_focused {
            focus_rendered(file.rendered.as_ref(), window, cx);
        } else if page_focused && shows_editor(file.rendered.as_ref()) {
            // The page that held the keyboard is gone: the source under the note takes it.
            file.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        }
        self.close_search_without_page(search_focused, window, cx);
    }

    /// Render the editor's text again if the rendered view shows the editor, as the invalid
    /// JSON and unreadable Gherkin views do: the text may have been fixed there. Other rendered
    /// views can't be edited, and switching to them from the raw view renders them again.
    fn refresh_edited_rendered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.open_file() else {
            return;
        };
        if file.mode != Mode::Rendered || !shows_editor(file.rendered.as_ref()) {
            return;
        }
        let text = file.editor.read(cx).value().to_string();
        self.start_render(text, window, cx);
    }

    /// Drop the decoded image of the file shown from GPUI's cache, so the memory goes and a
    /// changed file is decoded afresh.
    pub(crate) fn forget_image(&mut self, window: &mut Window, cx: &mut App) {
        match &mut self.content {
            Some(Content::Image) => {
                let Some(path) = &self.path else {
                    return;
                };
                let resource = image_resource(path);
                // The decoded image's textures, then the image.
                if let Some(Ok(image)) = window.get_asset::<ImgResourceLoader>(&resource, cx) {
                    cx.drop_image(image, Some(window));
                }
                cx.remove_asset::<ImgResourceLoader>(&resource);
            }
            Some(Content::Open(file)) => {
                if let Some(Rendered::Svg(Ok(image))) = &file.rendered {
                    cx.drop_image(image.clone(), Some(window));
                }
            }
            _ => {}
        }
    }

    /// The pixel size of the image shown, once decoded; `Some(Err)` when it does not decode.
    /// Asks for a redraw when the decoding ends.
    fn image_size(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Size<DevicePixels>, ()>> {
        match &self.content {
            Some(Content::Image) => {
                let resource = image_resource(self.path.as_ref()?);
                let decoded = window.use_asset::<ImgResourceLoader>(&resource, cx)?;
                Some(decoded.map(|image| image.size(0)).map_err(|_| ()))
            }
            Some(Content::Open(file)) if file.mode == Mode::Rendered => match &file.rendered {
                Some(Rendered::Svg(image)) => {
                    Some(image.as_ref().map(|image| image.size(0)).map_err(|_| ()))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Open a link clicked in the Markdown page: a file next to it in this viewer, a folder in
    /// the explorer, a web page with the system's handler.
    fn open_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.path.as_ref().and_then(|path| path.parent());
        match folder
            .and_then(|folder| links::local_link(url, folder, crate::terminal_links::this_host()))
        {
            Some(path) if path.is_file() => self.open(path, window, cx),
            Some(path) if path.is_dir() => cx.emit(ViewerEvent::RevealFolder(path)),
            // Nothing local goes to the system's handler: a device or a pipe is not opened.
            Some(path) => {
                let problem = if path.exists() {
                    "Can't open"
                } else {
                    "Can't find"
                };
                window.push_notification(
                    Notification::error(format!("{problem} {}", path.display())),
                    cx,
                );
            }
            None if url.starts_with('#') => {}
            None if links::opens_in_browser(url) => cx.open_url(url),
            // `smb:`, `ms-msdt:`, a network share: one click in an untrusted README must
            // not reach them.
            None => window.push_notification(
                Notification::error(format!("Can't open {}", url.trim())),
                cx,
            ),
        }
    }

    fn open_file(&self) -> Option<&OpenFile> {
        match &self.content {
            Some(Content::Open(file)) => Some(file),
            _ => None,
        }
    }

    fn open_file_mut(&mut self) -> Option<&mut OpenFile> {
        match &mut self.content {
            Some(Content::Open(file)) => Some(file),
            _ => None,
        }
    }

    /// The file shown, if any.
    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn file_name(&self) -> String {
        self.path.as_deref().map(entry_name).unwrap_or_default()
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = &keystroke.modifiers;
        let plain = !modifiers.shift && !modifiers.alt;
        let handled = match keystroke.key.as_str() {
            "s" if modifiers.secondary(cx) && plain => {
                self.save(window, cx);
                true
            }
            "f" if modifiers.secondary(cx) && plain => self.open_search(window, cx),
            "escape" if !modifiers.modified() => self.close_search(window, cx),
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }

    fn render_header(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pixel_size = match self.image_size(window, cx) {
            Some(Ok(size)) => Some(format!(
                "{} × {}",
                u32::from(size.width),
                u32::from(size.height)
            )),
            _ => None,
        };
        let muted = cx.theme().muted_foreground;
        let file = self.open_file();
        let dirty = file.is_some_and(|file| file.dirty);
        let toggle = file
            .filter(|file| file.kind.has_rendered_view())
            .map(|file| {
                ButtonGroup::new("viewer-mode")
                    .outline()
                    .xsmall()
                    .child(
                        Button::new("viewer-rendered")
                            .label("Rendered")
                            .selected(file.mode == Mode::Rendered),
                    )
                    .child(
                        Button::new("viewer-raw")
                            .label("Raw")
                            .selected(file.mode == Mode::Raw),
                    )
                    .on_click(cx.listener(|viewer, clicked: &Vec<usize>, window, cx| {
                        let mode = if clicked.contains(&0) {
                            Mode::Rendered
                        } else {
                            Mode::Raw
                        };
                        viewer.set_mode(mode, window, cx);
                    }))
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(crate::ui_dimensions::HEADER_HEIGHT))
            .pl_3()
            .pr_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_sm()
                    .child(if dirty {
                        format!("{} ●", self.file_name())
                    } else {
                        self.file_name()
                    }),
            )
            .children(
                pixel_size.map(|size| div().flex_none().text_xs().text_color(muted).child(size)),
            )
            .children(toggle)
            .child(
                Button::new("viewer-menu")
                    .icon(IconName::EllipsisVertical)
                    .ghost()
                    .xsmall()
                    .tooltip("File actions")
                    .dropdown_menu({
                        let viewer = cx.entity().downgrade();
                        move |menu, _, cx| viewer_menu(&viewer, menu, cx)
                    }),
            )
            .child(
                Button::new("close-viewer")
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .tooltip("Close file")
                    .on_click(cx.listener(|viewer, _, window, cx| viewer.close(window, cx))),
            )
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let file = match &self.content {
            None | Some(Content::Loading) => return div().into_any_element(),
            Some(Content::Image) => {
                let Some(path) = &self.path else {
                    return div().into_any_element();
                };
                return image_view(img(path.clone()), muted);
            }
            Some(Content::Unviewable(reason)) => {
                return div()
                    .p_4()
                    .text_sm()
                    .text_color(muted)
                    .child(format!("Can't show the file. {reason}"))
                    .into_any_element();
            }
            Some(Content::Open(file)) => file,
        };
        let raw_editor = || editable_code_editor(&file.editor).into_any_element();
        match (file.mode, &file.rendered) {
            (Mode::Raw, _) => raw_editor(),
            // Being made off the UI thread.
            (Mode::Rendered, None) => div().into_any_element(),
            (Mode::Rendered, Some(Rendered::Json(pretty))) => {
                readonly_code_editor(pretty).into_any_element()
            }
            (Mode::Rendered, Some(Rendered::InvalidJson(err))) => note_over(
                cx.theme().danger,
                format!("Not valid JSON. {err}"),
                raw_editor(),
            ),
            (Mode::Rendered, Some(Rendered::UnreadableGherkin(note))) => {
                note_over(muted, note.clone(), raw_editor())
            }
            (Mode::Rendered, Some(Rendered::Svg(Ok(image)))) => {
                image_view(img(image.clone()), muted)
            }
            (Mode::Rendered, Some(Rendered::Svg(Err(())))) => div()
                .p_4()
                .text_sm()
                .text_color(muted)
                .child(UNREADABLE_IMAGE)
                .into_any_element(),
            (Mode::Rendered, Some(Rendered::Markdown(page))) => {
                let view = TextView::new(&page.state);
                self.render_page(view, self.folder_caption(), cx)
            }
            (Mode::Rendered, Some(Rendered::Gherkin(page))) => {
                let view =
                    TextView::new(&page.page.state).markdown_extensions(gherkin_extensions());
                self.render_page(view, self.gherkin_caption(page), cx)
            }
        }
    }

    /// The shown file's folder, written short.
    fn folder_caption(&self) -> Option<String> {
        let folder = self.path.as_ref()?.parent()?;
        Some(display_path(folder, self.home.as_deref()))
    }

    /// The folder, then the spoken language when not English (`… · Gherkin · Français`).
    fn gherkin_caption(&self, page: &GherkinPage) -> Option<String> {
        let folder = self.folder_caption();
        let Some(language) = &page.language else {
            return folder;
        };
        let language = format!("Gherkin · {language}");
        Some(folder.map_or_else(
            || language.clone(),
            |folder| format!("{folder} · {language}"),
        ))
    }

    /// A rendered page (Markdown, Gherkin) under its caption line.
    fn render_page(
        &self,
        view: TextView,
        caption: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let viewer = cx.entity().downgrade();
        div()
            .id("viewer-markdown")
            .size_full()
            .flex()
            .flex_col()
            .pl_5()
            .pt_4()
            .children(
                caption.map(|caption| div().mb_3().text_xs().text_color(muted).child(caption)),
            )
            .child(div().flex_1().min_h_0().child(
                view.scrollable(true).selectable(true).on_link_click(
                    move |url, event, window, cx| {
                        on_link_click(&viewer, url, event, window, cx);
                    },
                ),
            ))
            .into_any_element()
    }
}

/// What runs once the unsaved edits are saved or dropped.
type AfterUnsaved = Rc<dyn Fn(&mut FileViewer, &mut Window, &mut Context<FileViewer>)>;

/// The answers to "Save changes?": what each of its buttons runs.
#[derive(Clone)]
struct UnsavedChoice {
    viewer: WeakEntity<FileViewer>,
    then: AfterUnsaved,
    on_cancel: Rc<dyn Fn(&mut App)>,
}

impl UnsavedChoice {
    /// Save, then go on; a failed or cancelled save cancels. Deferred: saving may ask its own
    /// question, and `then` may open a dialog, once the question has closed.
    fn save(&self, window: &mut Window, cx: &mut App) {
        let choice = self.clone();
        window.defer(cx, move |window, cx| {
            let (then, on_cancel) = (choice.then.clone(), choice.on_cancel.clone());
            let _ = choice.viewer.update(cx, |viewer, cx| {
                // Saved, or its file deleted, while the question was open.
                if !viewer.is_dirty() {
                    then(viewer, window, cx);
                    return;
                }
                viewer.save_then(
                    window,
                    cx,
                    move |viewer, window, cx| then(viewer, window, cx),
                    move |cx| on_cancel(cx),
                );
            });
        });
    }

    fn cancel(&self, cx: &mut App) {
        (self.on_cancel)(cx);
        let _ = (self.viewer).update(cx, |viewer, cx| viewer.question_ended(cx));
    }

    fn discard(&self, window: &mut Window, cx: &mut App) {
        let choice = self.clone();
        window.defer(cx, move |window, cx| {
            let then = choice.then.clone();
            let _ = choice
                .viewer
                .update(cx, |viewer, cx| then(viewer, window, cx));
        });
    }
}

/// Cancel, Discard and Save (the default), right-aligned like the alert's own buttons.
fn unsaved_footer(choice: UnsavedChoice) -> impl IntoElement {
    let (cancel, discard, save) = (choice.clone(), choice.clone(), choice);
    div()
        .flex()
        .justify_end()
        .gap_2()
        .child(
            Button::new("unsaved-cancel")
                .label("Cancel")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    cancel.cancel(cx);
                }),
        )
        .child(
            Button::new("unsaved-discard")
                .label("Discard")
                .danger()
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    discard.discard(window, cx);
                }),
        )
        .child(
            Button::new("unsaved-save")
                .label("Save")
                .primary()
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    save.save(window, cx);
                }),
        )
}

fn viewer_menu(
    viewer: &WeakEntity<FileViewer>,
    menu: PopupMenu,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(entity) = viewer.upgrade() else {
        return menu;
    };
    let file = entity.read(cx).open_file();
    let menu = menu.item(save_item(viewer, file.is_some_and(|file| file.dirty)));
    let Some(file) = file.filter(|file| file.kind.has_rendered_view()) else {
        return menu;
    };
    [("Rendered", Mode::Rendered), ("Raw", Mode::Raw)]
        .into_iter()
        .fold(menu.separator(), |menu, (label, mode)| {
            menu.item(mode_item(viewer, label, mode, file.mode))
        })
}

fn save_item(viewer: &WeakEntity<FileViewer>, dirty: bool) -> PopupMenuItem {
    let viewer = viewer.clone();
    PopupMenuItem::new("Save")
        .disabled(!dirty)
        .on_click(move |_, window, cx| {
            let _ = viewer.update(cx, |viewer, cx| viewer.save(window, cx));
        })
}

fn mode_item(
    viewer: &WeakEntity<FileViewer>,
    label: &'static str,
    mode: Mode,
    current: Mode,
) -> PopupMenuItem {
    let viewer = viewer.clone();
    PopupMenuItem::new(label)
        .checked(mode == current)
        .on_click(move |_, window, cx| {
            let _ = viewer.update(cx, |viewer, cx| viewer.set_mode(mode, window, cx));
        })
}

/// A link clicked in the Markdown page, with the left or middle button (as without a handler)
/// or the keyboard.
fn on_link_click(
    viewer: &WeakEntity<FileViewer>,
    url: &SharedString,
    event: &ClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    // As the default handler: a touch long-press is a secondary click.
    let opens = match event {
        ClickEvent::Mouse(click) => {
            matches!(click.up.button, MouseButton::Left | MouseButton::Middle)
        }
        ClickEvent::Keyboard(_) => true,
        ClickEvent::Touch(click) => !click.long_press,
    };
    if !opens {
        return;
    }
    let _ = viewer.update(cx, |viewer, cx| viewer.open_link(url, window, cx));
}

/// An image fit to the pane and centred, never drawn larger than its own size.
fn image_view(image: gpui_kit::Img, muted: gpui_kit::Hsla) -> AnyElement {
    div()
        .size_full()
        .p_4()
        .child(
            image
                .size_full()
                .object_fit(ObjectFit::ScaleDown)
                .with_fallback(move || {
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(UNREADABLE_IMAGE)
                        .into_any_element()
                }),
        )
        .into_any_element()
}

/// GPUI's cache key for an image file, as `img(path)` uses it.
fn image_resource(path: &Path) -> Resource {
    Resource::Path(Arc::from(path))
}

/// Whether the rendered view is the raw editor under a note (invalid JSON, an unreadable
/// feature file).
fn shows_editor(rendered: Option<&Rendered>) -> bool {
    matches!(
        rendered,
        Some(Rendered::InvalidJson(_) | Rendered::UnreadableGherkin(_))
    )
}

/// Whether the pretty JSON view or the feature page holds the keyboard.
fn rendered_focused(rendered: &Rendered, window: &Window, cx: &App) -> bool {
    match rendered {
        Rendered::Json(pretty) => pretty.read(cx).focus_handle(cx).is_focused(window),
        Rendered::Gherkin(page) => page.page.state.read(cx).focus_handle().is_focused(window),
        _ => false,
    }
}

/// Give the keyboard to the pretty JSON view or the feature page.
fn focus_rendered(rendered: Option<&Rendered>, window: &mut Window, cx: &mut App) {
    match rendered {
        Some(Rendered::Json(pretty)) => pretty.update(cx, |pretty, cx| pretty.focus(window, cx)),
        Some(Rendered::Gherkin(page)) => {
            let handle = page.page.state.read(cx).focus_handle().clone();
            window.focus(&handle, cx);
        }
        _ => {}
    }
}

/// `note` in `color` above `content`, which fills the rest (the raw editor).
fn note_over(color: Hsla, note: String, content: AnyElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div()
                .flex_none()
                .px_3()
                .py_2()
                .text_sm()
                .text_color(color)
                .child(note),
        )
        .child(div().flex_1().min_h_0().child(content))
        .into_any_element()
}

/// The feature page's Markdown settings: no raw HTML (the file's `<placeholders>` show as
/// written) and its cards. Rebuilt each frame: the same surfaces need no new parse.
fn gherkin_extensions() -> MarkdownExtensions {
    MarkdownExtensions::default()
        .raw_html(false)
        .block_surface(gherkin::SCENARIO_CARD, |_, cx| {
            // Lighter than the tags' inline code, which uses the accent color.
            gherkin_card(cx.theme().secondary.opacity(0.4), cx)
        })
        .block_surface(gherkin::BACKGROUND_CARD, |_, cx| {
            gherkin_card(cx.theme().info.opacity(0.12), cx)
        })
}

/// A card of the feature page (a Background, a Scenario), on `background`.
fn gherkin_card(background: Hsla, cx: &App) -> Div {
    div()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().border)
        .bg(background)
}

/// The editor for `state`, filling its space without a border of its own.
fn editable_code_editor(state: &Entity<EditorState>) -> Editor {
    Editor::new(state).bordered(false).readonly(false).h_full()
}

fn readonly_code_editor(state: &Entity<EditorState>) -> Editor {
    editable_code_editor(state).readonly(true)
}

/// Show `text` in `editor` where its view was: `set_value` scrolls back to the top. The
/// offset is applied after the next layout, clamped to the new text's length.
fn set_value_keeping_scroll(
    editor: &Entity<EditorState>,
    text: String,
    window: &mut Window,
    cx: &mut Context<FileViewer>,
) {
    editor.update(cx, |editor, cx| {
        let offset = editor.scroll_offset();
        editor.set_value(text, window, cx);
        editor.set_scroll_offset(offset, cx);
    });
}

/// The slow part of a rendered view, made off the UI thread.
enum Prepared {
    /// The Markdown page parses its text itself, off the UI thread.
    Markdown(String),
    /// The pretty-printed text, or why it is not valid JSON.
    Json(Result<String, JsonError>),
    /// An SVG drawn from the text at its own size, or `Err` when it does not parse.
    Svg(Result<Arc<RenderImage>, ()>),
    /// A feature file's page, or why it is shown as written.
    Gherkin(Result<gherkin::Page, gherkin::Unreadable>),
    /// No rendered view.
    None,
}

/// Prepare the rendered view of `text`, a file of `kind`: pretty-print JSON, draw an SVG,
/// read a feature file into its page.
fn prepare(kind: ViewKind, text: String, svg: &SvgRenderer) -> Prepared {
    match kind {
        ViewKind::Markdown => Prepared::Markdown(text),
        // GPUI draws SVGs at twice their size for smoothness (its `img` paints them so); this
        // draws one at its own size, the size the header shows.
        ViewKind::Svg => Prepared::Svg(
            svg.render_single_frame(text.as_bytes(), 1. / SMOOTH_SVG_SCALE_FACTOR)
                .map_err(|err| log::debug!("file viewer: SVG not drawn: {err}")),
        ),
        ViewKind::Json => Prepared::Json(file_view::pretty_json(&text)),
        ViewKind::Gherkin => Prepared::Gherkin(gherkin::page(&text)),
        ViewKind::Source | ViewKind::Image => Prepared::None,
    }
}

/// The rendered view made of `prepared`, reusing the page or the editor of `previous` (they
/// keep their scroll position).
fn rendered_view(
    prepared: Prepared,
    previous: Option<Rendered>,
    window: &mut Window,
    cx: &mut Context<FileViewer>,
) -> Option<Rendered> {
    match prepared {
        Prepared::Markdown(text) => {
            let previous = previous.and_then(|previous| match previous {
                Rendered::Markdown(page) => Some(page),
                _ => None,
            });
            Some(Rendered::Markdown(markdown_page(&text, previous, cx)))
        }
        Prepared::Gherkin(Ok(page)) => Some(Rendered::Gherkin(gherkin_page(page, previous, cx))),
        Prepared::Gherkin(Err(unreadable)) => {
            Some(Rendered::UnreadableGherkin(unreadable.to_string()))
        }
        Prepared::Json(Ok(pretty)) => Some(json_view(pretty, previous, window, cx)),
        Prepared::Json(Err(err)) => Some(Rendered::InvalidJson(err)),
        Prepared::Svg(image) => Some(Rendered::Svg(image)),
        Prepared::None => None,
    }
}

/// The feature page of `page`, reusing the one of `previous` (it keeps its scroll position).
fn gherkin_page(
    page: gherkin::Page,
    previous: Option<Rendered>,
    cx: &mut Context<FileViewer>,
) -> GherkinPage {
    let previous = previous.and_then(|previous| match previous {
        Rendered::Gherkin(shown) => Some(shown.page),
        _ => None,
    });
    GherkinPage {
        page: markdown_page(&page.markdown, previous, cx),
        language: page.language.map(SharedString::from),
    }
}

/// The page showing `text`: `previous` given the new text (it keeps its scroll position),
/// else a new one.
fn markdown_page(
    text: &str,
    previous: Option<MarkdownPage>,
    cx: &mut Context<FileViewer>,
) -> MarkdownPage {
    if let Some(page) = previous {
        page.state.update(cx, |state, cx| state.set_text(text, cx));
        return page;
    }
    let state = cx.new(|cx| TextViewState::markdown(text, cx));
    let changes = cx.observe(&state, |viewer, _, cx| viewer.on_page_changed(cx));
    MarkdownPage {
        state,
        _changes: changes,
    }
}

fn json_view(
    pretty: String,
    previous: Option<Rendered>,
    window: &mut Window,
    cx: &mut Context<FileViewer>,
) -> Rendered {
    if let Some(Rendered::Json(editor)) = previous {
        set_value_keeping_scroll(&editor, pretty, window, cx);
        return Rendered::Json(editor);
    }
    Rendered::Json(cx.new(|cx| {
        EditorState::new(window, cx)
            .language("json")
            .line_number(true)
            .default_value(pretty)
    }))
}

/// Whether an image file may be shown: it exists, is within its format's size limit, and is not
/// wider or taller than a GPU texture. Only the file's header is read. Whether it decodes is
/// known once it is drawn.
fn check_image(path: &Path) -> Result<(), String> {
    let (file, size) = open_regular_file(path)?;
    let mut header = Vec::with_capacity(file_view::IMAGE_HEADER_LEN);
    (&file)
        .take(file_view::IMAGE_HEADER_LEN as u64)
        .read_to_end(&mut header)
        .map_err(|err| err.to_string())?;
    file_view::check_image_size(size, &header).map_err(|reason| reason.to_string())?;
    // A header `image` can't read is left to GPUI, which shows its own error when drawing.
    let mut reader = BufReader::new(file);
    let Ok((width, height)) = reader
        .seek(SeekFrom::Start(0))
        .map(|_| {
            let mut image = ImageReader::new(reader);
            if let Ok(format) = image::ImageFormat::from_path(path) {
                image.set_format(format);
            }
            image
        })
        .and_then(ImageReader::with_guessed_format)
        .map_err(ImageError::IoError)
        .and_then(ImageReader::into_dimensions)
    else {
        return Ok(());
    };
    file_view::check_image_dimensions(width, height).map_err(|reason| reason.to_string())
}

/// What the viewer needs of the file at `path`, by its kind.
fn read_file(path: &Path) -> FileRead {
    if file_view::view_kind(&entry_name(path)) == ViewKind::Image {
        FileRead::Image(check_image(path))
    } else {
        FileRead::Text(read_text(path))
    }
}

/// Write the save's text to its file, unless `check` keeps changes made on disk since `saved`
/// was read. In place, not through a renamed temporary file: that would replace a symlink with
/// a file and drop the file's permissions and owner.
fn write_file(save: &Save, saved: &str, check: DiskCheck) -> SaveOutcome {
    let changed = |path: PathBuf| file_view::changed_on_disk(saved, fs::read(path));
    if check == DiskCheck::KeepChanges && save.path().is_some_and(changed) {
        return SaveOutcome::ChangedOnDisk;
    }
    let text = file_view::with_line_ends_of(&save.text, saved).into_owned();
    // The path is asked again after the read, which is slow on a network share.
    let outcome = renames::write_in_place(
        || save.path(),
        |path| match fs::write(&path, &text) {
            Ok(()) => SaveOutcome::Written { path, text },
            Err(err) => SaveOutcome::Failed(err.to_string()),
        },
    );
    outcome.unwrap_or(SaveOutcome::FileDeleted)
}

/// The file's text, or why it is not shown.
fn read_text(path: &Path) -> Result<String, String> {
    let (file, size) = open_regular_file(path)?;
    file_view::check_size(size).map_err(|reason| reason.to_string())?;
    // Read at most one byte past the limit: the file may have grown since.
    let mut bytes = Vec::new();
    file.take(file_view::MAX_VIEW_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| err.to_string())?;
    file_view::check_size(bytes.len() as u64).map_err(|reason| reason.to_string())?;
    file_view::decode_text(bytes).map_err(|reason| reason.to_string())
}

/// The file at `path` (following symlinks), opened, and its size; or why it is not read: a
/// FIFO would block the read forever and a device such as `/dev/zero` never ends; both
/// report size 0. Checked on the opened file, so a path swapped meanwhile is checked too; on
/// Unix it opens without waiting, which opening a FIFO would.
fn open_regular_file(path: &Path) -> Result<(File, u64), String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path).map_err(|err| err.to_string())?;
    let metadata = file.metadata().map_err(|err| err.to_string())?;
    if !metadata.is_file() {
        return Err("Only regular files can be shown.".to_owned());
    }
    Ok((file, metadata.len()))
}

impl Render for FileViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, border) = (theme.background, theme.border);
        div()
            .id("file-viewer")
            .debug_selector(|| "file-viewer".into())
            .flex()
            .flex_col()
            .size_full()
            .bg(background)
            .border_l_1()
            .border_color(border)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(self.render_header(window, cx))
            .children(self.render_search_bar(cx))
            .child(div().flex_1().min_h_0().child(self.render_body(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn devices_and_links_to_them_are_not_read() {
        let dir = std::env::temp_dir().join(format!("agentws-device-read-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let link = dir.join("notes.txt");
        std::os::unix::fs::symlink("/dev/zero", &link).unwrap();
        let image = dir.join("photo.png");
        std::os::unix::fs::symlink("/dev/zero", &image).unwrap();

        let refused = "Only regular files can be shown.".to_owned();
        assert_eq!(read_text(&link), Err(refused.clone()));
        assert_eq!(read_text(Path::new("/dev/zero")), Err(refused.clone()));
        assert_eq!(check_image(&image), Err(refused));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_image_reads_the_header_for_format_and_dimensions() {
        let dir = std::env::temp_dir().join(format!("agentws-check-image-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let photo = dir.join("photo.png");
        image::RgbaImage::new(64, 32).save(&photo).unwrap();
        assert_eq!(check_image(&photo), Ok(()));

        let panorama = dir.join("panorama.png");
        image::GrayImage::new(file_view::MAX_IMAGE_SIDE + 1, 1)
            .save(&panorama)
            .unwrap();
        assert_eq!(
            check_image(&panorama),
            Err(
                "The image is too large to show (16385 x 1 pixels, the limit is 16384 on each \
                 side)."
                    .to_owned()
            )
        );

        // Named as a PNG, but GIF bytes: the GIF limit applies.
        let gif = dir.join("animated.png");
        let mut bytes = b"GIF89a".to_vec();
        bytes.resize(file_view::MAX_VIEW_BYTES as usize + 1, 0);
        fs::write(&gif, bytes).unwrap();
        assert!(check_image(&gif).unwrap_err().contains("the limit is 2 MB"));

        // A header that can't be read is left to GPUI.
        let garbage = dir.join("garbage.png");
        fs::write(&garbage, b"not an image").unwrap();
        assert_eq!(check_image(&garbage), Ok(()));

        assert!(check_image(&dir.join("missing.png")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
