use crate::profile_parse::CheckedProfile;
use ipnet::IpNet;
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OpenVpnProfileError {
    #[error("profile is unreadable")]
    Unreadable,
    #[error("profile must be a regular, non-symlink file")]
    NotRegularFile,
    #[error("profile uses '{0}', which BiFlow does not allow because OpenVPN runs as root")]
    ForbiddenDirective(String),
    #[error("profile has an unterminated inline block")]
    UnterminatedBlock,
    #[error("profile has a line longer than OpenVPN accepts")]
    LineTooLong,
    #[error("profile has quoting or an inline block that cannot be read safely")]
    Ambiguous,
    #[error("profile declares no remote server")]
    NoRemote,
}

/// Facts the helper needs after a profile has been proven safe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenVpnProfileFacts {
    pub remote_hosts: Vec<String>,
    /// Port of the first `remote` line, needed to pin a resolved address.
    pub remote_port: Option<u16>,
    pub server_networks: Vec<IpNet>,
}

/// Reads a `.ovpn` file and rejects anything outside the directive allowlist.
///
/// # Errors
///
/// Returns [`OpenVpnProfileError`] when the file is missing, not a regular
/// file, uses a directive a client profile does not need, or declares no
/// `remote`.
pub fn audit_openvpn_profile(path: &Path) -> Result<OpenVpnProfileFacts, OpenVpnProfileError> {
    load_openvpn_profile(path).map(|(facts, _)| facts)
}

/// Reads and checks a profile once, so the copy `OpenVPN` runs is rendered
/// from the same bytes that were checked.
///
/// # Errors
///
/// Same conditions as [`audit_openvpn_profile`].
pub fn load_openvpn_profile(
    path: &Path,
) -> Result<(OpenVpnProfileFacts, CheckedProfile), OpenVpnProfileError> {
    let metadata = std::fs::symlink_metadata(path).map_err(|_| OpenVpnProfileError::Unreadable)?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(OpenVpnProfileError::NotRegularFile);
    }
    let text = std::fs::read_to_string(path).map_err(|_| OpenVpnProfileError::Unreadable)?;
    let profile = CheckedProfile::parse(&text)?;
    let remotes = profile.remotes();
    let server_networks = remotes
        .iter()
        .filter_map(|(host, _)| host.parse::<IpAddr>().ok())
        .filter_map(|address| crate::public_host_exclude(address).ok())
        .collect();
    let facts = OpenVpnProfileFacts {
        remote_port: remotes.first().and_then(|(_, port)| *port),
        remote_hosts: remotes.into_iter().map(|(host, _)| host).collect(),
        server_networks,
    };
    Ok((facts, profile))
}

/// Helper-owned `OpenVPN` argv. Always includes `--route-noexec` and pins
/// `--script-security 2` after `--config`.
///
/// Level 2 is the minimum `OpenVPN` 2.7 accepts for its own `netsh` address
/// setup. Level 0 blocks that command and the tunnel exits. The checked profile
/// cannot name a script, so none is run.
///
/// `pinned_remote` goes **before** `--config` so it becomes the first entry in
/// `OpenVPN`'s connection list and wins over the profile's own `remote`. The
/// profile's `verify-x509-name` still authenticates the server by name, so
/// pinning an address never weakens TLS; it only removes the dependency on a
/// system resolver that a filtered network can poison.
#[must_use]
pub fn openvpn_arguments(
    profile: &Path,
    device: &str,
    auth_file: Option<&PathBuf>,
    pinned_remote: Option<(IpAddr, u16)>,
    socks_proxy: Option<(&str, u16)>,
    windows: bool,
) -> Vec<String> {
    let mut args = Vec::new();
    if let Some((host, port)) = socks_proxy {
        args.push("--socks-proxy".into());
        args.push(host.to_owned());
        args.push(port.to_string());
    }
    if let Some((address, port)) = pinned_remote {
        args.push("--remote".into());
        args.push(address.to_string());
        args.push(port.to_string());
    }
    args.extend([
        "--config".into(),
        profile.to_string_lossy().into_owned(),
        "--script-security".into(),
        "2".into(),
        "--route-noexec".into(),
        "--dev".into(),
        if windows { "tun".into() } else { device.into() },
        "--dev-type".into(),
        "tun".into(),
        "--route-nopull".into(),
        "--resolv-retry".into(),
        "2".into(),
        "--connect-retry-max".into(),
        "2".into(),
    ]);
    if windows {
        // OpenVPN 2.7 dropped Wintun. `AES-256-CBC` in a profile's
        // `ncp-ciphers` also disables ovpn-dco and falls back to a TAP
        // adapter that is often already taken. Keep only AEAD ciphers so
        // the default DCO driver can open.
        args.extend(["--data-ciphers".into(), "AES-256-GCM:AES-128-GCM".into()]);
    }
    for pushed in [
        "redirect-gateway",
        "redirect-private",
        "block-outside-dns",
        "block-ipv6",
        "dhcp-option",
        "register-dns",
        "route-ipv6",
        "route ",
        "tcp-nodelay",
    ] {
        args.extend(["--pull-filter".into(), "ignore".into(), pushed.into()]);
    }
    if let Some(auth) = auth_file {
        args.push("--auth-user-pass".into());
        args.push(auth.to_string_lossy().into_owned());
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn audit_refuses_script_directives() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("bad.ovpn");
        let mut file = std::fs::File::create(&path).expect("create");
        writeln!(file, "client").expect("write");
        writeln!(file, "remote 203.0.113.10 1194").expect("write");
        writeln!(file, "up /tmp/evil.sh").expect("write");
        let error = audit_openvpn_profile(&path).expect_err("script");
        assert!(matches!(error, OpenVpnProfileError::ForbiddenDirective(_)));
    }

    #[test]
    fn audit_accepts_a_plain_remote_and_emits_a_slash32() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ok.ovpn");
        std::fs::write(&path, "client\nremote 203.0.113.10 1194\n").expect("write");
        let facts = audit_openvpn_profile(&path).expect("audit");
        assert_eq!(facts.remote_hosts, ["203.0.113.10"]);
        assert_eq!(facts.server_networks.len(), 1);
        assert_eq!(facts.server_networks[0].to_string(), "203.0.113.10/32");
    }

    #[test]
    fn arguments_pin_script_security_after_config() {
        let args = openvpn_arguments(
            Path::new("/tmp/office.ovpn"),
            "tun-ovpn",
            None,
            None,
            None,
            false,
        );
        let config = args
            .iter()
            .position(|arg| arg == "--config")
            .expect("config");
        let script = args
            .iter()
            .position(|arg| arg == "--script-security")
            .expect("script");
        assert!(config < script);
        assert!(args
            .windows(2)
            .any(|window| window[0] == "--script-security" && window[1] == "2"));
        assert!(args.iter().any(|arg| arg == "--route-noexec"));
    }

    #[test]
    fn pinned_remote_and_proxy_come_before_config() {
        let args = openvpn_arguments(
            Path::new("/tmp/office.ovpn"),
            "tun-ovpn",
            None,
            Some(("152.233.20.207".parse().expect("ip"), 587)),
            Some(("127.0.0.1", 12_334)),
            false,
        );
        let config = args
            .iter()
            .position(|arg| arg == "--config")
            .expect("config");
        let remote = args
            .iter()
            .position(|arg| arg == "--remote")
            .expect("remote");
        let socks = args
            .iter()
            .position(|arg| arg == "--socks-proxy")
            .expect("socks");
        // OpenVPN takes the first entry of its connection list, so a pinned
        // address only wins when it precedes the profile.
        assert!(remote < config, "--remote must precede --config");
        assert!(socks < config);
        assert_eq!(args[remote + 1], "152.233.20.207");
        assert_eq!(args[remote + 2], "587");
        assert_eq!(args[socks + 1], "127.0.0.1");
        assert_eq!(args[socks + 2], "12334");
    }

    #[test]
    fn audit_reports_the_remote_port_for_pinning() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ok.ovpn");
        let mut file = std::fs::File::create(&path).expect("create");
        writeln!(file, "client").expect("write");
        writeln!(file, "remote vpn.example.com 587").expect("write");
        let facts = audit_openvpn_profile(&path).expect("audit");
        assert_eq!(facts.remote_hosts, ["vpn.example.com"]);
        assert_eq!(facts.remote_port, Some(587));
        // A hostname yields no scoped route; only literals do.
        assert!(facts.server_networks.is_empty());
    }

    #[test]
    fn windscribe_profile_drops_route_and_dns_takeover() {
        let source = "\
client
dev tun
remote vpn.example.com 443
auth-user-pass
ncp-ciphers AES-256-GCM:AES-256-CBC:AES-128-GCM
redirect-gateway def1
block-outside-dns
dhcp-option DNS 10.255.255.1
resolv-retry infinite
<ca>
not a real certificate
</ca>
";
        let sanitized = CheckedProfile::parse(source)
            .expect("profile")
            .render(Path::new("/profiles"), true);
        assert!(sanitized.contains("remote \"vpn.example.com\" \"443\""));
        assert!(sanitized.contains("auth-user-pass"));
        assert!(sanitized.contains("not a real certificate"));
        assert!(!sanitized.contains("ncp-ciphers"));
        assert!(!sanitized.contains("redirect-gateway"));
        assert!(!sanitized.contains("block-outside-dns"));
        assert!(!sanitized.contains("dhcp-option"));
        assert!(!sanitized.contains("resolv-retry infinite"));

        let args = openvpn_arguments(
            Path::new("windscribe.ovpn"),
            "tun-1234abcd",
            None,
            None,
            None,
            true,
        );
        assert!(args.windows(3).any(|window| {
            window[0] == "--pull-filter"
                && window[1] == "ignore"
                && window[2] == "block-outside-dns"
        }));
        assert!(args.windows(3).any(|window| {
            window[0] == "--pull-filter" && window[1] == "ignore" && window[2] == "redirect-gateway"
        }));
        assert!(args.iter().any(|arg| arg == "--route-nopull"));
        assert!(args.iter().any(|arg| arg == "--connect-retry-max"));
        assert!(args.windows(3).any(|window| {
            window[0] == "--pull-filter" && window[1] == "ignore" && window[2] == "tcp-nodelay"
        }));
        assert!(args.windows(2).any(|window| {
            window[0] == "--data-ciphers" && window[1] == "AES-256-GCM:AES-128-GCM"
        }));
        assert!(!args.iter().any(|arg| arg == "--windows-driver"));
        assert!(!args.iter().any(|arg| arg == "--dev-node"));
        let dev = args.iter().position(|arg| arg == "--dev").expect("dev");
        assert_eq!(args[dev + 1], "tun");
    }

    #[test]
    fn linux_profile_keeps_its_cipher_negotiation() {
        let source = "client\nremote vpn.example.com 443\nncp-ciphers AES-256-CBC\n";
        let sanitized = CheckedProfile::parse(source)
            .expect("profile")
            .render(Path::new("/profiles"), false);
        assert!(sanitized.contains("ncp-ciphers \"AES-256-CBC\""));
    }
}
