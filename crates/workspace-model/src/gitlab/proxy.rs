//! The proxy Windows' Internet Settings name for a URL: its `ProxyServer` value (one address,
//! or one per protocol) and `ProxyOverride` bypass list, both read as plain strings by the app.
//! A PAC script (automatic configuration) is not part of this.

/// The address of an HTTP proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyAddress {
    pub host: String,
    /// `None`: the protocol's default port.
    pub port: Option<u16>,
}

const LOCAL: &str = "<local>";
const SCHEME_SEPARATOR: &str = "://";
/// Per-protocol entries of `ProxyServer`, best first: the app only makes https requests, but a
/// proxy named for http is a fair second.
const PROTOCOLS: [&str; 2] = ["https", "http"];

/// The proxy to send a request to `url` through, or `None` for a direct connection: the setting
/// is off, names no usable proxy, or the URL's host is on the bypass list.
pub fn system_proxy_for(
    url: &str,
    enabled: bool,
    server: &str,
    bypass_list: &str,
) -> Option<ProxyAddress> {
    if !enabled || bypassed(bypass_list, host_of(url)) {
        return None;
    }
    parse_server(server)
}

/// The proxy `ProxyServer` names: `host:port`, or `http=host:port;https=host:port;...`.
pub fn parse_server(server: &str) -> Option<ProxyAddress> {
    let server = server.trim();
    if !server.contains('=') {
        return parse_address(server);
    }
    PROTOCOLS.iter().find_map(|protocol| {
        server.split(';').find_map(|entry| {
            let (name, address) = entry.split_once('=')?;
            name.trim()
                .eq_ignore_ascii_case(protocol)
                .then(|| parse_address(address))?
        })
    })
}

fn parse_address(address: &str) -> Option<ProxyAddress> {
    let address = address.trim();
    let address = address
        .split_once(SCHEME_SEPARATOR)
        .map_or(address, |(_, rest)| rest)
        .trim_end_matches('/');
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() => match port.parse() {
            Ok(port) => (host, Some(port)),
            Err(_) => (address, None),
        },
        _ => (address, None),
    };
    (!host.is_empty()).then(|| ProxyAddress {
        host: host.to_owned(),
        port,
    })
}

/// Whether `host` is on `ProxyOverride`: `;`-separated patterns where `*` matches any text and
/// `<local>` is every host without a dot.
pub fn bypassed(bypass_list: &str, host: &str) -> bool {
    let host = host.to_lowercase();
    bypass_list
        .split(';')
        .map(|pattern| pattern.trim().to_lowercase())
        .filter(|pattern| !pattern.is_empty())
        .any(|pattern| {
            if pattern == LOCAL {
                return !host.contains('.');
            }
            let pattern = pattern
                .split_once(SCHEME_SEPARATOR)
                .map_or(pattern.as_str(), |(_, rest)| rest);
            glob_matches(pattern_host(pattern), &host)
        })
}

/// A pattern's host part: a `:port` is dropped (a bypass applies to the host, whatever port).
fn pattern_host(pattern: &str) -> &str {
    match pattern.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => pattern,
    }
}

/// Whether `text` matches `pattern`, in which `*` stands for any run of characters.
fn glob_matches(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

/// The host of a URL: no scheme, user, port or path.
pub fn host_of(url: &str) -> &str {
    let rest = url
        .split_once(SCHEME_SEPARATOR)
        .map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if authority.starts_with('[') {
        return authority
            .split_once(']')
            .map_or(authority, |(host, _)| &authority[..=host.len()]);
    }
    authority.split(':').next().unwrap_or(authority)
}

#[cfg(test)]
mod tests;
