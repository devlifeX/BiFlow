//! Parses an imported `.ovpn` the way `OpenVPN` does, against an allowlist.
//!
//! The helper runs `OpenVPN` as root, so a profile must not be able to say
//! anything `BiFlow` did not expect. A denylist over the raw text cannot
//! promise that: `OpenVPN` accepts quoted directive names, `config` includes,
//! `setenv opt`, loadable providers, and closes an inline block on a looser
//! match than a line comparison. Everything here is therefore parsed once,
//! checked against a list of directives a client profile needs, and written
//! out again in a canonical form. The bytes `OpenVPN` reads are the ones that
//! were checked (ADR 0141).

use crate::OpenVpnProfileError;
use std::path::Path;

/// `OpenVPN` refuses a line of 256 bytes and splits inline data at that size.
/// Staying below it keeps both parsers looking at the same lines.
const MAX_LINE_BYTES: usize = 250;

/// Directives a client profile may use. Anything else is refused by name.
const ALLOWED_DIRECTIVES: &[&str] = &[
    "allow-compression",
    "allow-recursive-routing",
    "auth",
    "auth-nocache",
    "auth-retry",
    "auth-user-pass",
    "bind",
    "ca",
    "cert",
    "cipher",
    "client",
    "comp-lzo",
    "comp-noadapt",
    "compress",
    "connect-retry",
    "connect-retry-max",
    "connect-timeout",
    "crl-verify",
    "data-ciphers",
    "data-ciphers-fallback",
    "dev",
    "dev-type",
    "disable-dco",
    "disable-occ",
    "ecdh-curve",
    "explicit-exit-notify",
    "extra-certs",
    "fast-io",
    "float",
    "fragment",
    "hand-window",
    "http-proxy",
    "http-proxy-option",
    "http-proxy-retry",
    "http-proxy-timeout",
    "ifconfig",
    "ifconfig-ipv6",
    "ifconfig-nowarn",
    "inactive",
    "keepalive",
    "key",
    "key-direction",
    "key-method",
    "keysize",
    "link-mtu",
    "local",
    "lport",
    "max-packet-size",
    "mlock",
    "mssfix",
    "mtu-disc",
    "mtu-test",
    "multihome",
    "mute",
    "mute-replay-warnings",
    "ncp-ciphers",
    "ncp-disable",
    "nice",
    "nobind",
    "ns-cert-type",
    "passtos",
    "peer-fingerprint",
    "persist-key",
    "persist-local-ip",
    "persist-remote-ip",
    "persist-tun",
    "ping",
    "ping-exit",
    "ping-restart",
    "ping-timer-rem",
    "pkcs12",
    "port",
    "proto",
    "proto-force",
    "pull",
    "rcvbuf",
    "remap-usr1",
    "remote",
    "remote-cert-eku",
    "remote-cert-ku",
    "remote-cert-tls",
    "remote-random",
    "remote-random-hostname",
    "reneg-bytes",
    "reneg-pkts",
    "reneg-sec",
    "replay-window",
    "route-delay",
    "route-nopull",
    "rport",
    "secret",
    "server-poll-timeout",
    "session-timeout",
    "single-session",
    "sndbuf",
    "socket-flags",
    "socks-proxy",
    "socks-proxy-retry",
    "static-challenge",
    "tcp-nodelay",
    "tls-auth",
    "tls-cert-profile",
    "tls-cipher",
    "tls-ciphersuites",
    "tls-client",
    "tls-crypt",
    "tls-crypt-v2",
    "tls-exit",
    "tls-groups",
    "tls-timeout",
    "tls-version-max",
    "tls-version-min",
    "topology",
    "tran-window",
    "tun-ipv6",
    "tun-mtu",
    "tun-mtu-extra",
    "txqueuelen",
    "verb",
    "verify-client-cert",
    "verify-hash",
    "verify-x509-name",
    "x509-username-field",
];

/// Accepted in an import and left out of the copy `OpenVPN` runs: they would
/// take over routes or DNS, pick an existing adapter, set script variables,
/// write files as root, or drop to another account.
const DROPPED_DIRECTIVES: &[&str] = &[
    "block-ipv6",
    "block-outside-dns",
    "dev-node",
    "dhcp-option",
    "dhcp-release",
    "dhcp-renew",
    "group",
    "ifconfig-noexec",
    "ignore-unknown-option",
    "ip-win32",
    "machine-readable-output",
    "max-routes",
    "pull-filter",
    "push-peer-info",
    "redirect-gateway",
    "redirect-private",
    "register-dns",
    "resolv-retry",
    "route",
    "route-gateway",
    "route-ipv6",
    "route-method",
    "route-metric",
    "route-noexec",
    "setenv",
    "setenv-safe",
    "show-net-up",
    "status",
    "status-version",
    "suppress-timestamps",
    "syslog",
    "tap-sleep",
    "user",
    "win-sys",
    "windows-driver",
    "writepid",
];

/// Directives that may carry a path the profile author wrote relative to the
/// profile's own directory.
const FILE_DIRECTIVES: &[&str] = &[
    "auth-user-pass",
    "ca",
    "cert",
    "crl-verify",
    "extra-certs",
    "key",
    "pkcs12",
    "secret",
    "tls-auth",
    "tls-crypt",
    "tls-crypt-v2",
];

const INLINE_BLOCKS: &[&str] = &[
    "auth-user-pass",
    "ca",
    "cert",
    "crl-verify",
    "extra-certs",
    "http-proxy-user-pass",
    "key",
    "peer-fingerprint",
    "pkcs12",
    "secret",
    "tls-auth",
    "tls-crypt",
    "tls-crypt-v2",
    "verify-hash",
];

/// The only directives `OpenVPN` documents inside `<connection>`.
const CONNECTION_DIRECTIVES: &[&str] = &[
    "bind",
    "connect-retry",
    "connect-retry-max",
    "connect-timeout",
    "explicit-exit-notify",
    "float",
    "fragment",
    "http-proxy",
    "http-proxy-option",
    "link-mtu",
    "local",
    "lport",
    "mssfix",
    "mtu-disc",
    "nobind",
    "port",
    "proto",
    "remote",
    "rport",
    "socks-proxy",
    "tun-mtu",
    "tun-mtu-extra",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Directive(Vec<String>),
    Inline { tag: String, lines: Vec<String> },
    Connection(Vec<Vec<String>>),
}

/// A profile whose every directive is on the allowlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedProfile {
    entries: Vec<Entry>,
}

impl CheckedProfile {
    /// Parses and checks profile text.
    ///
    /// # Errors
    ///
    /// Returns [`OpenVpnProfileError`] for a directive or inline block outside
    /// the allowlist, an ambiguous or oversized line, or a missing remote.
    pub fn parse(text: &str) -> Result<Self, OpenVpnProfileError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut entries = Vec::new();
        let mut lines = text.lines();
        while let Some(raw) = lines.next() {
            let line = checked_line(raw)?;
            if let Some(tag) = open_tag(line) {
                entries.push(parse_block(tag, &mut lines)?);
                continue;
            }
            if let Some(entry) = parse_directive(line, ALLOWED_DIRECTIVES)? {
                entries.push(Entry::Directive(entry));
            }
        }
        let profile = Self { entries };
        if profile.remotes().is_empty() {
            return Err(OpenVpnProfileError::NoRemote);
        }
        Ok(profile)
    }

    /// Every `remote` as host and optional port, in file order.
    pub(crate) fn remotes(&self) -> Vec<(String, Option<u16>)> {
        let mut found = Vec::new();
        let mut collect = |tokens: &[String]| {
            if tokens.first().is_some_and(|name| name == "remote") {
                if let Some(host) = tokens.get(1) {
                    let port = tokens.get(2).and_then(|port| port.parse().ok());
                    found.push((host.clone(), port));
                }
            }
        };
        for entry in &self.entries {
            match entry {
                Entry::Directive(tokens) => collect(tokens),
                Entry::Connection(directives) => {
                    directives.iter().for_each(|tokens| collect(tokens));
                }
                Entry::Inline { .. } => {}
            }
        }
        found
    }

    /// The text `OpenVPN` runs. `base` is the imported profile's directory, so
    /// relative key files keep resolving from the copy's new location.
    #[must_use]
    pub fn render(&self, base: &Path, windows: bool) -> String {
        let mut text = String::new();
        for entry in &self.entries {
            match entry {
                Entry::Directive(tokens) => {
                    // A legacy Windows `ncp-ciphers` list can include CBC even
                    // when the helper sets AEAD-only `data-ciphers`. `OpenVPN`
                    // 2.7 then disables DCO (ADR 0106).
                    if windows && tokens[0] == "ncp-ciphers" {
                        continue;
                    }
                    push_directive(&mut text, tokens, base);
                }
                Entry::Inline { tag, lines } => {
                    text.push_str(&["<", tag, ">\n"].concat());
                    for line in lines {
                        text.push_str(line);
                        text.push('\n');
                    }
                    text.push_str(&["</", tag, ">\n"].concat());
                }
                Entry::Connection(directives) => {
                    text.push_str("<connection>\n");
                    for tokens in directives {
                        push_directive(&mut text, tokens, base);
                    }
                    text.push_str("</connection>\n");
                }
            }
        }
        text
    }
}

fn push_directive(text: &mut String, tokens: &[String], base: &Path) {
    text.push_str(&tokens[0]);
    for (index, token) in tokens.iter().enumerate().skip(1) {
        text.push_str(" \"");
        let resolved = if index == 1 && FILE_DIRECTIVES.contains(&tokens[0].as_str()) {
            resolve_file(token, base)
        } else {
            token.clone()
        };
        for character in resolved.chars() {
            if matches!(character, '"' | '\\') {
                text.push('\\');
            }
            text.push(character);
        }
        text.push('"');
    }
    text.push('\n');
}

fn resolve_file(token: &str, base: &Path) -> String {
    if token == "[inline]" || Path::new(token).is_absolute() {
        return token.to_owned();
    }
    base.join(token).to_string_lossy().into_owned()
}

fn checked_line(raw: &str) -> Result<&str, OpenVpnProfileError> {
    if raw.len() > MAX_LINE_BYTES {
        return Err(OpenVpnProfileError::LineTooLong);
    }
    if raw
        .chars()
        .any(|character| character.is_control() && character != '\t' && character != '\r')
    {
        return Err(OpenVpnProfileError::Ambiguous);
    }
    Ok(raw.trim())
}

/// `<tag>` on a line of its own. `OpenVPN` compares tags case-sensitively.
fn open_tag(line: &str) -> Option<&str> {
    line.strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .filter(|tag| !tag.is_empty())
}

fn parse_block<'text>(
    tag: &str,
    lines: &mut impl Iterator<Item = &'text str>,
) -> Result<Entry, OpenVpnProfileError> {
    let connection = tag == "connection";
    if !connection && !INLINE_BLOCKS.contains(&tag) {
        return Err(OpenVpnProfileError::ForbiddenDirective(tag.to_owned()));
    }
    let close = format!("</{tag}>");
    let mut directives = Vec::new();
    let mut content = Vec::new();
    for raw in lines {
        let line = checked_line(raw)?;
        if line == close {
            return Ok(if connection {
                Entry::Connection(directives)
            } else {
                Entry::Inline {
                    tag: tag.to_owned(),
                    lines: content,
                }
            });
        }
        // `OpenVPN` ends a block on a prefix match. Key material never starts
        // with `<`, so any such line is an attempt to disagree about the end.
        if line.starts_with('<') {
            return Err(OpenVpnProfileError::Ambiguous);
        }
        if connection {
            if let Some(tokens) = parse_directive(line, CONNECTION_DIRECTIVES)? {
                directives.push(tokens);
            }
        } else {
            content.push(line.to_owned());
        }
    }
    Err(OpenVpnProfileError::UnterminatedBlock)
}

/// `None` for a blank line, a comment, or a directive the copy leaves out.
fn parse_directive(
    line: &str,
    allowed: &[&str],
) -> Result<Option<Vec<String>>, OpenVpnProfileError> {
    let mut tokens = tokenize(line)?;
    let Some(first) = tokens.first_mut() else {
        return Ok(None);
    };
    if let Some(stripped) = first.strip_prefix("--") {
        *first = stripped.to_owned();
    }
    if DROPPED_DIRECTIVES.contains(&first.as_str()) {
        return Ok(None);
    }
    if !allowed.contains(&first.as_str()) {
        let name: String = first
            .chars()
            .filter(char::is_ascii_graphic)
            .take(40)
            .collect();
        return Err(OpenVpnProfileError::ForbiddenDirective(name));
    }
    Ok(Some(tokens))
}

/// Splits a line with `OpenVPN`'s rules: whitespace separates, `"` and `'`
/// quote, a backslash escapes outside single quotes, and `#` or `;` starts a
/// comment only at the beginning of a token.
fn tokenize(line: &str) -> Result<Vec<String>, OpenVpnProfileError> {
    let mut tokens = Vec::new();
    let mut characters = line.chars().peekable();
    loop {
        while characters.next_if(|next| next.is_whitespace()).is_some() {}
        match characters.peek() {
            None | Some('#' | ';') => return Ok(tokens),
            Some(_) => {}
        }
        let mut token = String::new();
        if let Some(quote) = characters.next_if(|next| matches!(next, '"' | '\'')) {
            loop {
                match characters.next() {
                    None => return Err(OpenVpnProfileError::Ambiguous),
                    Some(next) if next == quote => break,
                    Some('\\') if quote == '"' => {
                        token.push(characters.next().ok_or(OpenVpnProfileError::Ambiguous)?);
                    }
                    Some(next) => token.push(next),
                }
            }
            if characters.peek().is_some_and(|next| !next.is_whitespace()) {
                return Err(OpenVpnProfileError::Ambiguous);
            }
        } else {
            while let Some(next) = characters.next_if(|next| !next.is_whitespace()) {
                match next {
                    '\\' => token.push(characters.next().ok_or(OpenVpnProfileError::Ambiguous)?),
                    '"' | '\'' => return Err(OpenVpnProfileError::Ambiguous),
                    _ => token.push(next),
                }
            }
        }
        tokens.push(token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REMOTE: &str = "client\nremote vpn.example.com 443\n";

    fn refused(extra: &str) -> OpenVpnProfileError {
        CheckedProfile::parse(&format!("{REMOTE}{extra}")).expect_err(extra)
    }

    #[test]
    fn every_way_to_reach_a_script_or_library_is_refused() {
        for extra in [
            "up /tmp/evil.sh\n",
            "\"up\" /tmp/evil.sh\n",
            "'up' /tmp/evil.sh\n",
            "u\\p /tmp/evil.sh\n",
            "--up /tmp/evil.sh\n",
            "  up /tmp/evil.sh\n",
            "config /tmp/inner.ovpn\n",
            "iproute /tmp/evil.sh\n",
            "plugin /tmp/evil.so\n",
            "engine /tmp/evil.so\n",
            "providers /tmp/evil.so\n",
            "pkcs11-providers /tmp/evil.so\n",
            "tls-verify /tmp/evil.sh\n",
            "tls-crypt-v2-verify /tmp/evil.sh\n",
            "client-crresponse /tmp/evil.sh\n",
            "management 127.0.0.1 7505\n",
            "replay-persist /etc/passwd\n",
            "tls-export-cert /etc\n",
            "askpass /etc/shadow\n",
            "cd /tmp\n",
            "chroot /tmp\n",
            "log /etc/passwd\n",
            "script-security 3\n",
            "<up>\n/tmp/evil.sh\n</up>\n",
        ] {
            assert!(
                matches!(refused(extra), OpenVpnProfileError::ForbiddenDirective(_)),
                "{extra}"
            );
        }
    }

    #[test]
    fn inline_blocks_cannot_hide_directives_from_the_check() {
        // `OpenVPN` closes on a prefix match, so it would leave the block here.
        for extra in [
            "<ca>\nAAAA\n</ca> junk\nup /tmp/evil.sh\n</ca>\n",
            "<ca>\nAAAA\n</CA>\n<cert>\n</ca>\nup /tmp/evil.sh\n</cert>\n",
            "<ca>\nAAAA\n  </ca>x\nup /tmp/evil.sh\n</ca>\n",
        ] {
            assert!(
                matches!(refused(extra), OpenVpnProfileError::Ambiguous),
                "{extra}"
            );
        }
        let long = format!("<ca>\n{}</ca>\nup /tmp/evil.sh\n</ca>\n", "A".repeat(256));
        assert!(matches!(refused(&long), OpenVpnProfileError::LineTooLong));
        assert!(matches!(
            refused("<ca>\nAAAA\n"),
            OpenVpnProfileError::UnterminatedBlock
        ));
        assert!(matches!(
            refused("<connection>\nremote vpn.example.com 443\nup /tmp/evil.sh\n</connection>\n"),
            OpenVpnProfileError::ForbiddenDirective(_)
        ));
    }

    #[test]
    fn setenv_opt_cannot_smuggle_a_directive() {
        let profile =
            CheckedProfile::parse(&format!("{REMOTE}setenv opt up /tmp/evil.sh\n")).expect("parse");
        assert!(!profile.render(Path::new("/p"), false).contains("evil"));
    }

    #[test]
    fn quotes_and_control_characters_never_reach_openvpn_unescaped() {
        let profile =
            CheckedProfile::parse("remote \"a b\\\"c\" 443\nverb 3 # note\n").expect("parse");
        let text = profile.render(Path::new("/p"), false);
        assert!(text.contains("remote \"a b\\\"c\" \"443\""));
        assert!(text.contains("verb \"3\"\n"));
        assert!(matches!(
            refused("auth \"SHA512\n"),
            OpenVpnProfileError::Ambiguous
        ));
        assert!(matches!(
            refused("auth SHA\u{0}512\n"),
            OpenVpnProfileError::Ambiguous
        ));
    }

    #[test]
    fn rendered_profile_is_stable_when_checked_again() {
        let source = "\u{feff}client\r\ndev tun\r\nremote vpn.example.com 443\r\n\
            ; comment\r\nca keys/ca.crt\r\nauth-user-pass\r\n\
            <connection>\r\nremote 203.0.113.9 1194 udp\r\n</connection>\r\n\
            <cert>\r\n-----BEGIN CERTIFICATE-----\r\nAAAA\r\n-----END CERTIFICATE-----\r\n</cert>\r\n";
        let profile = CheckedProfile::parse(source).expect("parse");
        assert_eq!(
            profile.remotes(),
            [
                ("vpn.example.com".to_owned(), Some(443)),
                ("203.0.113.9".to_owned(), Some(1194)),
            ]
        );
        let base = Path::new(if cfg!(windows) { r"C:\vpn" } else { "/vpn" });
        let rendered = profile.render(base, false);
        assert!(rendered.contains("-----BEGIN CERTIFICATE-----\nAAAA\n"));
        let again = CheckedProfile::parse(&rendered).expect("rendered profile");
        assert_eq!(again.render(base, false), rendered);
        assert!(rendered.contains("ca.crt"));
        assert!(!rendered.contains("ca \"keys/ca.crt\""), "{rendered}");
    }
}
