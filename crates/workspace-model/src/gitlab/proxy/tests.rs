use super::*;

const URL: &str = "https://gitlab.corp.example/group";

fn address(host: &str, port: Option<u16>) -> Option<ProxyAddress> {
    Some(ProxyAddress {
        host: host.to_owned(),
        port,
    })
}

#[test]
fn a_plain_server_is_host_and_port() {
    assert_eq!(
        parse_server("proxy.corp:8080"),
        address("proxy.corp", Some(8080))
    );
    assert_eq!(parse_server(" proxy.corp "), address("proxy.corp", None));
    assert_eq!(
        parse_server("http://proxy.corp:3128/"),
        address("proxy.corp", Some(3128))
    );
    assert_eq!(parse_server("[::1]:8080"), address("[::1]", Some(8080)));
    assert_eq!(parse_server(""), None);
}

#[test]
fn a_per_protocol_server_picks_https_then_http() {
    assert_eq!(
        parse_server("http=a:80;https=b:443;ftp=c:21"),
        address("b", Some(443))
    );
    assert_eq!(parse_server("ftp=c:21;HTTP=a:80"), address("a", Some(80)));
}

#[test]
fn a_per_protocol_server_without_http_names_no_proxy() {
    assert_eq!(parse_server("socks=s:1080;ftp=c:21"), None);
}

#[test]
fn local_bypasses_hosts_without_a_dot() {
    assert!(bypassed("<local>", "gitlab"));
    assert!(!bypassed("<local>", "gitlab.corp.example"));
}

#[test]
fn a_wildcard_matches_any_text_and_not_the_bare_domain() {
    assert!(bypassed("*.corp.example", "gitlab.corp.example"));
    assert!(bypassed("*.corp.example", "A.B.CORP.example"));
    assert!(!bypassed("*.corp.example", "corp.example"));
    assert!(bypassed("10.*", "10.1.2.3"));
    assert!(bypassed("git*.example.com", "gitlab.example.com"));
    assert!(!bypassed("git*.example.com", "svn.example.com"));
}

#[test]
fn an_exact_pattern_matches_only_that_host() {
    assert!(bypassed("gitlab.corp.example", "gitlab.corp.example"));
    assert!(!bypassed("gitlab.corp.example", "x.gitlab.corp.example"));
}

#[test]
fn a_scheme_and_port_in_a_pattern_are_ignored() {
    assert!(bypassed(
        "https://gitlab.corp.example:8443",
        "gitlab.corp.example"
    ));
}

#[test]
fn the_list_is_semicolon_separated_and_tolerates_blanks() {
    assert!(bypassed(
        " ; 192.168.*;*.corp.example;<local>;",
        "gitlab.corp.example"
    ));
    assert!(!bypassed("", "gitlab.corp.example"));
}

#[test]
fn the_host_of_a_url_has_no_scheme_user_port_or_path() {
    assert_eq!(
        host_of("https://gitlab.corp.example:8443/group"),
        "gitlab.corp.example"
    );
    assert_eq!(host_of("http://me@gitlab"), "gitlab");
    assert_eq!(host_of("https://[::1]:8443/x"), "[::1]");
    assert_eq!(host_of("gitlab.example.com/a"), "gitlab.example.com");
}

#[test]
fn a_disabled_setting_is_a_direct_connection() {
    assert_eq!(system_proxy_for(URL, false, "proxy:8080", ""), None);
}

#[test]
fn an_enabled_setting_gives_its_proxy() {
    assert_eq!(
        system_proxy_for(URL, true, "http=a:80;https=b:443", "*.other.example"),
        address("b", Some(443))
    );
}

#[test]
fn a_host_on_the_bypass_list_goes_direct() {
    assert_eq!(
        system_proxy_for(URL, true, "proxy:8080", "*.corp.example;<local>"),
        None
    );
}
