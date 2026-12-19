//! What the Merge Requests page shows while it has no merge request to list: one centered
//! message, read only from what this run already knows (the URL, the token's state and the
//! subscriptions).

use super::TokenState;

/// The page's centered message and the button it offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageState {
    /// No URL, no token stored, or the credential store can't be used: "Open GitLab settings".
    NotConnected(NotConnected),
    /// The token is being read, the first time the page shows in a run: no button.
    ReadingToken,
    /// Connected, but no project is subscribed: "Subscribe to projects".
    NothingSubscribed,
    /// Connected, with this many projects subscribed: the header's "Projects" button.
    Subscribed(usize),
}

/// Why the page is not connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotConnected {
    NoUrl,
    NoToken,
    /// The credential store's error.
    StoreUnavailable(String),
}

/// What the page shows for `url` (normalized, empty when not set) with its token in `token`
/// and `subscribed` projects subscribed on it.
pub fn page_state(url: &str, token: &TokenState, subscribed: usize) -> PageState {
    if url.is_empty() {
        return PageState::NotConnected(NotConnected::NoUrl);
    }
    match token {
        TokenState::Unread | TokenState::Reading => PageState::ReadingToken,
        TokenState::Missing => PageState::NotConnected(NotConnected::NoToken),
        TokenState::Unavailable(error) => {
            PageState::NotConnected(NotConnected::StoreUnavailable(error.clone()))
        }
        TokenState::Stored if subscribed == 0 => PageState::NothingSubscribed,
        TokenState::Stored => PageState::Subscribed(subscribed),
    }
}

impl PageState {
    /// The message's heading.
    pub fn title(&self) -> &'static str {
        match self {
            Self::NotConnected(_) => "Not connected to GitLab",
            Self::ReadingToken => "Reading the stored token…",
            Self::NothingSubscribed => "No project subscribed",
            Self::Subscribed(_) => "Merge requests aren't listed yet",
        }
    }

    /// Whether the page is connected: the project picker can open (P).
    pub fn connected(&self) -> bool {
        matches!(self, Self::NothingSubscribed | Self::Subscribed(_))
    }

    /// The muted line under the heading, if any; `url` as in [`page_state`].
    pub fn detail(&self, url: &str) -> Option<String> {
        let detail = match self {
            Self::NotConnected(NotConnected::NoUrl) => {
                "Set the GitLab server's address and your personal access token to list merge \
                 requests."
                    .to_owned()
            }
            Self::NotConnected(NotConnected::NoToken) => {
                format!("No personal access token is stored for {url}.")
            }
            Self::NotConnected(NotConnected::StoreUnavailable(error)) => {
                format!("The token for {url} can't be read: {error}")
            }
            Self::ReadingToken => return None,
            Self::NothingSubscribed => {
                "Subscribe to GitLab projects to list their open merge requests.".to_owned()
            }
            Self::Subscribed(1) => "1 project subscribed on this server.".to_owned(),
            Self::Subscribed(count) => format!("{count} projects subscribed on this server."),
        };
        Some(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://gitlab.example.com";

    #[test]
    fn no_url_is_not_connected_whatever_the_token() {
        for token in [TokenState::Unread, TokenState::Stored] {
            assert_eq!(
                page_state("", &token, 0),
                PageState::NotConnected(NotConnected::NoUrl)
            );
        }
    }

    #[test]
    fn the_token_state_decides_once_a_url_is_set() {
        assert_eq!(
            page_state(URL, &TokenState::Unread, 0),
            PageState::ReadingToken
        );
        assert_eq!(
            page_state(URL, &TokenState::Reading, 0),
            PageState::ReadingToken
        );
        assert_eq!(
            page_state(URL, &TokenState::Missing, 0),
            PageState::NotConnected(NotConnected::NoToken)
        );
        assert_eq!(
            page_state(URL, &TokenState::Unavailable("locked".into()), 0),
            PageState::NotConnected(NotConnected::StoreUnavailable("locked".into()))
        );
        assert_eq!(
            page_state(URL, &TokenState::Stored, 0),
            PageState::NothingSubscribed
        );
    }

    #[test]
    fn subscriptions_show_once_connected() {
        assert_eq!(
            page_state(URL, &TokenState::Stored, 2),
            PageState::Subscribed(2)
        );
        assert_eq!(
            page_state(URL, &TokenState::Missing, 2),
            PageState::NotConnected(NotConnected::NoToken)
        );
        assert_eq!(
            PageState::Subscribed(1).detail(URL).unwrap(),
            "1 project subscribed on this server."
        );
        assert!(PageState::Subscribed(2).connected());
        assert!(!PageState::ReadingToken.connected());
    }

    #[test]
    fn messages_name_the_url_and_the_store_error() {
        let no_token = PageState::NotConnected(NotConnected::NoToken);
        assert_eq!(
            no_token.detail(URL).unwrap(),
            "No personal access token is stored for https://gitlab.example.com."
        );
        let locked = PageState::NotConnected(NotConnected::StoreUnavailable("locked".into()));
        assert!(locked.detail(URL).unwrap().ends_with(": locked"));
        assert_eq!(locked.title(), "Not connected to GitLab");
        assert_eq!(PageState::ReadingToken.detail(URL), None);
    }
}
