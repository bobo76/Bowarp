//! What the merge request alerts of one check say, in the app's toasts and in the system's
//! notifications alike: one notice per merge request, or a single summary.

use super::review_state::Key;
use super::seen::{Alert, MAX_TOASTS, summary_text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertNotice {
    /// The merge request it is about; the summary has none.
    pub key: Option<Key>,
    /// The merge request's title; the summary has none.
    pub title: Option<String>,
    pub text: String,
}

/// One notice per alert, or the summary alone for more than [`MAX_TOASTS`].
pub fn notices(alerts: &[Alert]) -> Vec<AlertNotice> {
    if alerts.len() > MAX_TOASTS {
        return vec![AlertNotice {
            key: None,
            title: None,
            text: summary_text(alerts),
        }];
    }
    alerts.iter().map(AlertNotice::of_alert).collect()
}

impl AlertNotice {
    fn of_alert(alert: &Alert) -> Self {
        Self {
            key: Some(alert.key),
            title: Some(alert.title.clone()),
            text: alert.text(),
        }
    }

    /// The text for a notification body read as markup (Linux desktops): it holds names from
    /// GitLab, which must show as they are.
    pub fn markup_text(&self) -> String {
        // The ampersand first: the other two bring their own.
        self.text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gitlab::seen::AlertKind;

    fn alert(iid: u64) -> Alert {
        Alert {
            key: (3, iid),
            title: format!("Fix <b> & {iid}"),
            project_path: "group/app".to_owned(),
            news: vec![AlertKind::Commented {
                name: "R&D <bot>".to_owned(),
            }],
        }
    }

    #[test]
    fn up_to_three_alerts_give_a_notice_each() {
        let notices = notices(&[alert(1), alert(2), alert(3)]);
        assert_eq!(notices.len(), 3);
        assert_eq!(
            notices[1],
            AlertNotice {
                key: Some((3, 2)),
                title: Some("Fix <b> & 2".to_owned()),
                text: "group/app !2 · R&D <bot> commented".to_owned(),
            }
        );
    }

    #[test]
    fn more_give_the_summary_alone() {
        let alerts: Vec<Alert> = (1..=4).map(alert).collect();
        assert_eq!(
            notices(&alerts),
            [AlertNotice {
                key: None,
                title: None,
                text: "4 merge requests have news".to_owned(),
            }]
        );
        assert!(notices(&[]).is_empty());
    }

    #[test]
    fn markup_text_escapes_what_a_body_would_read_as_markup() {
        let notice = AlertNotice::of_alert(&alert(1));
        assert_eq!(
            notice.markup_text(),
            "group/app !1 · R&amp;D &lt;bot&gt; commented"
        );
    }
}
