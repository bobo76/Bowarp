//! The app's identity, which GPUI needs to post system notifications. On Windows it also gives
//! the process an explicit AppUserModelID, which can part the window from a taskbar pin made
//! before: so it is taken only once system notifications are on, never for everyone.

use gpui_kit::{App, Global};

use crate::settings_file::{self, AppSettings};

/// Windows keeps the user's choices about the app's notifications under it: never change it.
const IDENTIFIER: &str = "Bowarp.AgentWorkspace";
const NAME: &str = "Agent Workspace";

/// Set once the identity is taken; it can't be given back while the app runs.
struct IdentityTaken;

impl Global for IdentityTaken {}

/// Take the identity now if system notifications are on (call it before the window opens), else
/// when they are turned on.
pub fn follow_settings(cx: &mut App) {
    take_if_needed(cx);
    cx.observe_global::<AppSettings>(take_if_needed).detach();
}

fn take_if_needed(cx: &mut App) {
    let needed = settings_file::notifications(cx).sends_merge_requests_to_system();
    if !needed || cx.has_global::<IdentityTaken>() {
        return;
    }
    cx.set_app_identity(IDENTIFIER, NAME);
    cx.set_global(IdentityTaken);
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use workspace_model::FeatureSwitch;

    use super::*;

    /// Set the (system notifications, Merge Requests page) switches.
    fn set_switches(cx: &mut TestAppContext, (system, page): (bool, bool)) {
        cx.update(|cx| {
            settings_file::update(cx, |settings| {
                settings.system_merge_request_notifications = FeatureSwitch::new(system);
                settings.merge_requests_page = FeatureSwitch::new(page);
            });
        });
        cx.run_until_parked();
    }

    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            settings_file::init_in_memory(cx);
        });
    }

    #[gpui::test]
    fn no_identity_until_the_switch_is_turned_on(cx: &mut TestAppContext) {
        init(cx);
        cx.update(follow_settings);
        assert_eq!(cx.app_identity(), None, "off by default");
        set_switches(cx, (true, false));
        assert_eq!(
            cx.app_identity(),
            None,
            "nothing notifies with the page off"
        );
        set_switches(cx, (true, true));
        let identity = Some((IDENTIFIER.into(), NAME.into()));
        assert_eq!(cx.app_identity(), identity);
        set_switches(cx, (false, true));
        assert_eq!(cx.app_identity(), identity, "kept for this run");
    }

    #[gpui::test]
    fn the_identity_is_taken_at_start_with_the_switch_on(cx: &mut TestAppContext) {
        init(cx);
        set_switches(cx, (true, true));
        assert_eq!(cx.app_identity(), None);
        cx.update(follow_settings);
        assert!(cx.app_identity().is_some());
    }
}
