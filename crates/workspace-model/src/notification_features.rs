//! What the notification switches allow. "In-app notifications" on, every toast shows. Off, the
//! toasts about agents (Needs attention, Ready for review, clean exit) are not created; status
//! dots, attention badges and the sidebar status are separate and stay. Feedback for what the
//! user just did, an agent that exited with a failure and warnings that must not be missed
//! are safeguards, not notifications, and show either way. "Merge request notifications" sends
//! merge request alerts to the system too, independently of the first. Sound is a separate switch
//! and not decided here.

use crate::Settings;

/// Why a toast is raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// A background tab's agent needs attention, finished or exited cleanly.
    AgentStatus,
    /// A merge request opened, left Draft or got a comment (`gitlab::seen`).
    MergeRequestAlert,
    /// A background tab's agent exited with a nonzero or unknown exit code. Not hidden by the
    /// switch: it is the only way to tell a crash from a clean exit without opening the tab.
    AgentFailure,
    /// The result of an action the user just took (an error saving a file, history cleared).
    UserFeedback,
    /// A warning that stays until dismissed (the fallback-shell warning at startup).
    PersistentWarning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationFeatures {
    in_app: bool,
    /// Never on with the Merge Requests page off, like its other settings.
    system_merge_requests: bool,
}

impl Default for NotificationFeatures {
    fn default() -> Self {
        Self::from_settings(&Settings::default())
    }
}

impl NotificationFeatures {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            in_app: settings.in_app_notifications.is_on(),
            system_merge_requests: settings.system_merge_request_notifications.is_on()
                && settings.merge_requests_page.is_on(),
        }
    }

    /// Whether merge request alerts and reminders also go to the system's notifications (while
    /// the window is inactive).
    pub fn sends_merge_requests_to_system(self) -> bool {
        self.system_merge_requests
    }

    /// Whether a toast of this kind may be created now.
    pub fn shows(self, kind: ToastKind) -> bool {
        match kind {
            ToastKind::AgentStatus | ToastKind::MergeRequestAlert => self.in_app,
            ToastKind::AgentFailure | ToastKind::UserFeedback | ToastKind::PersistentWarning => {
                true
            }
        }
    }
}

/// The kind of toast for an agent that exited with `code` (`None`: no exit code known).
pub fn exit_toast_kind(code: Option<i32>) -> ToastKind {
    match code {
        Some(0) => ToastKind::AgentStatus,
        Some(_) | None => ToastKind::AgentFailure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FeatureSwitch;

    fn features(on: bool) -> NotificationFeatures {
        NotificationFeatures::from_settings(&Settings {
            in_app_notifications: FeatureSwitch::new(on),
            ..Settings::default()
        })
    }

    #[test]
    fn on_by_default_shows_every_kind() {
        let all = NotificationFeatures::default();
        for kind in [
            ToastKind::AgentStatus,
            ToastKind::MergeRequestAlert,
            ToastKind::AgentFailure,
            ToastKind::UserFeedback,
            ToastKind::PersistentWarning,
        ] {
            assert!(all.shows(kind), "{kind:?}");
        }
    }

    #[test]
    fn off_drops_only_agent_status_and_merge_request_toasts() {
        let off = features(false);
        assert!(!off.shows(ToastKind::AgentStatus));
        assert!(!off.shows(ToastKind::MergeRequestAlert));
        assert!(off.shows(ToastKind::AgentFailure));
        assert!(off.shows(ToastKind::UserFeedback));
        assert!(off.shows(ToastKind::PersistentWarning));
        assert!(features(true).shows(ToastKind::AgentStatus));
    }

    #[test]
    fn system_merge_requests_need_their_switch_and_the_page_but_not_in_app_toasts() {
        let sends = |system, page, in_app| {
            NotificationFeatures::from_settings(&Settings {
                system_merge_request_notifications: FeatureSwitch::new(system),
                merge_requests_page: FeatureSwitch::new(page),
                in_app_notifications: FeatureSwitch::new(in_app),
                ..Settings::default()
            })
            .sends_merge_requests_to_system()
        };
        assert!(!NotificationFeatures::default().sends_merge_requests_to_system());
        assert!(sends(true, true, true));
        assert!(sends(true, true, false));
        assert!(!sends(true, false, true));
        assert!(!sends(false, true, true));
    }

    #[test]
    fn the_system_switch_persists_as_a_plain_bool_and_defaults_off() {
        let read = |text| serde_json::from_str::<Settings>(text).unwrap();
        for text in [r#"{}"#, r#"{"system_merge_request_notifications": "yes"}"#] {
            let settings = read(text);
            assert!(
                !settings.system_merge_request_notifications.is_on(),
                "{text}"
            );
        }
        let on = read(r#"{"system_merge_request_notifications": true}"#);
        let value = serde_json::to_value(&on).unwrap();
        assert_eq!(
            value["system_merge_request_notifications"],
            serde_json::Value::Bool(true)
        );
    }

    #[test]
    fn nonzero_or_unknown_exit_toast_shown_when_off() {
        let off = features(false);
        for code in [Some(1), Some(-1), Some(137), None] {
            assert!(off.shows(exit_toast_kind(code)), "{code:?}");
        }
    }

    #[test]
    fn clean_exit_toast_suppressed_when_off_and_shown_when_on() {
        assert!(!features(false).shows(exit_toast_kind(Some(0))));
        assert!(features(true).shows(exit_toast_kind(Some(0))));
    }

    #[test]
    fn switch_persists_as_a_plain_bool_and_defaults_on() {
        let off: Settings = serde_json::from_str(r#"{"in_app_notifications": false}"#).unwrap();
        assert!(!off.in_app_notifications.is_on());
        for text in [
            r#"{}"#,
            r#"{"in_app_notifications": "no"}"#,
            r#"{"in_app_notifications": 0}"#,
        ] {
            let settings: Settings = serde_json::from_str(text).unwrap();
            assert!(settings.in_app_notifications.is_on(), "{text}");
        }
        let value = serde_json::to_value(&off).unwrap();
        assert_eq!(
            value["in_app_notifications"],
            serde_json::Value::Bool(false)
        );
        let back: Settings = serde_json::from_value(value).unwrap();
        assert!(!back.in_app_notifications.is_on());
    }
}
