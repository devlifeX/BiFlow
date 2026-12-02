//! Client drivers: one trait, two egress kinds, a shipped catalog of presets.
//!
//! Products are catalog rows. They are never new [`iran_split_config::DefaultRoute`]
//! or outbound variants.

mod local_proxy;
mod openvpn;
mod profile_audit;
mod profile_parse;
mod remote_pin;
mod remote_resolver;

use async_trait::async_trait;
use ipnet::IpNet;
use iran_split_config::{ClientConfig, ClientId, ClientInstance, EgressKind, PresetId, PresetSpec};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

pub use local_proxy::LocalProxyDriver;
pub use openvpn::OpenVpnDriver;
pub use profile_audit::{
    audit_openvpn_profile, load_openvpn_profile, openvpn_arguments, OpenVpnProfileError,
    OpenVpnProfileFacts,
};
pub use profile_parse::CheckedProfile;
pub use remote_pin::{
    pin_profile_remote, recall_remote_pin, remember_remote_pin, select_remote_pin, PinnedRemote,
};
pub use remote_resolver::{is_routable_public, resolve_through_proxy, RemoteResolveError};

/// A single-host DIRECT exclude for a side-tunnel server resolved through Hiddify.
///
/// # Errors
///
/// Returns a prefix-length error when `address` cannot form a host route.
pub fn public_host_exclude(address: std::net::IpAddr) -> Result<IpNet, ipnet::PrefixLenError> {
    IpNet::new(address, if address.is_ipv4() { 32 } else { 128 })
}

/// Process-name DIRECT rule so TUN cannot recurse into a local proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessBypass {
    pub name: String,
    pub wildcard: bool,
}

/// What Mihomo should emit for one ready instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MihomoOutbound {
    pub name: String,
    pub group_name: String,
    pub kind: String,
    pub server: Option<String>,
    pub port: Option<u16>,
    pub udp: bool,
    pub interface_name: Option<String>,
    pub routing_mark: Option<u32>,
}

/// Runtime facts returned by [`ClientDriver::ensure`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressHandle {
    pub client_id: ClientId,
    pub preset: PresetId,
    pub kind: EgressKind,
    pub ready: bool,
    pub degraded: bool,
    pub outbound: Option<MihomoOutbound>,
    pub transport_excludes: Vec<IpNet>,
}

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("client driver is not available for this preset")]
    DriverUnavailable,
    #[error("client configuration is invalid: {0}")]
    InvalidConfig(String),
    #[error("local proxy is not reachable")]
    ProxyUnavailable,
    #[error("side tunnel failed: {0}")]
    SideTunnel(String),
    #[error("operation was cancelled")]
    Cancelled,
}

/// Platform the driver uses for process-name rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverPlatform {
    Linux,
    Windows,
    Macos,
}

/// Starts, stops, and describes one catalog preset.
#[async_trait]
pub trait ClientDriver: Send + Sync {
    fn preset_id(&self) -> PresetId;
    fn kind(&self) -> EgressKind;
    fn process_bypass(&self, platform: DriverPlatform) -> Vec<ProcessBypass>;
    fn transport_excludes(&self) -> Vec<IpNet>;
    async fn ensure(
        &self,
        instance: &ClientInstance,
        cancel: CancellationToken,
    ) -> Result<EgressHandle, ClientError>;
    async fn stop(&self, handle: &EgressHandle) -> Result<(), ClientError>;
    fn mihomo_outbound(
        &self,
        instance: &ClientInstance,
        handle: &EgressHandle,
    ) -> Option<MihomoOutbound>;
}

/// Catalog row plus the driver that can run it, if this version ships one.
#[must_use]
pub fn catalog() -> Vec<PresetSpec> {
    PresetId::all().iter().map(|preset| preset.spec()).collect()
}

/// Driver for a working preset. Catalog-only and unsupported presets return `None`.
#[must_use]
pub fn driver_for(preset: PresetId) -> Option<Box<dyn ClientDriver>> {
    match preset {
        PresetId::Hiddify
        | PresetId::Happ
        | PresetId::V2rayn
        | PresetId::Nekoray
        | PresetId::Shadowsocks => Some(Box::new(LocalProxyDriver::new(preset))),
        // Windscribe rides the OpenVPN driver: the user generates a standard
        // .ovpn profile with service credentials at build.windscribe.com.
        PresetId::Openvpn | PresetId::Windscribe => Some(Box::new(OpenVpnDriver)),
        PresetId::Wireguard => None,
    }
}

/// Process-bypass union for every enabled `LocalProxy` instance.
#[must_use]
pub fn process_bypass_union(
    clients: &[ClientInstance],
    platform: DriverPlatform,
) -> Vec<ProcessBypass> {
    let mut rules = Vec::new();
    for client in clients.iter().filter(|client| client.enabled) {
        if !matches!(
            client.spec().kind,
            EgressKind::LocalProxy | EgressKind::OwnedSideTunnel
        ) {
            continue;
        }
        if let Some(driver) = driver_for(client.preset) {
            rules.extend(driver.process_bypass(platform));
        }
    }
    rules
}

/// Drops local-proxy handles whose client was removed, disabled, or moved to
/// another endpoint, and returns their ids. A handle keeps the endpoint it was
/// verified with, so without this a live apply keeps routing to the old port.
pub fn drop_outdated_handles(
    clients: &[ClientInstance],
    handles: &mut Vec<EgressHandle>,
) -> Vec<ClientId> {
    let mut dropped = Vec::new();
    handles.retain(|handle| {
        if handle.kind != EgressKind::LocalProxy {
            return true;
        }
        let current = clients
            .iter()
            .find(|client| client.id == handle.client_id && client.enabled)
            .and_then(local_proxy_endpoint);
        let verified = handle
            .outbound
            .as_ref()
            .and_then(|outbound| Some((outbound.server.clone()?, outbound.port?)));
        let keep = current.is_some() && current == verified;
        if !keep {
            dropped.push(handle.client_id);
        }
        keep
    });
    dropped
}

/// Drops side-tunnel handles whose process the helper no longer runs, and
/// returns their ids.
pub fn drop_exited_tunnels(
    running: &[uuid::Uuid],
    handles: &mut Vec<EgressHandle>,
) -> Vec<ClientId> {
    let mut dropped = Vec::new();
    handles.retain(|handle| {
        let keep = handle.kind != EgressKind::OwnedSideTunnel
            || running.contains(&handle.client_id.into());
        if !keep {
            dropped.push(handle.client_id);
        }
        keep
    });
    dropped
}

/// Shown on a client card after its tunnel process ended on its own.
pub const SIDE_TUNNEL_EXITED: &str = "the tunnel stopped on its own; connect this client again";

/// Removes credential files left by a run that did not exit cleanly.
///
/// `OpenVPN` re-reads the file on a soft restart, so a run keeps it until the
/// tunnel stops. After a crash nothing owns it any more, and startup recovery
/// has already ended the tunnel it belonged to.
///
/// # Errors
///
/// Returns the I/O error that kept the directory or a file from being cleared.
pub fn clear_stale_auth_files(directory: &std::path::Path) -> std::io::Result<usize> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(cause) => return Err(cause),
    };
    let mut removed = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let owned = name
            .to_str()
            .is_some_and(|name| name.starts_with(".tmp") || name.starts_with(AUTH_FILE_PREFIX));
        if owned && entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Name prefix of a side-tunnel credential file.
pub const AUTH_FILE_PREFIX: &str = "auth-";

/// Local-proxy endpoint from an instance, when the config is that kind.
#[must_use]
pub fn local_proxy_endpoint(instance: &ClientInstance) -> Option<(String, u16)> {
    match &instance.config {
        ClientConfig::LocalProxy { host, port, .. } => Some((host.clone(), *port)),
        ClientConfig::OwnedSideTunnel { .. } | ClientConfig::Unsupported => None,
    }
}

/// Why a side tunnel is not running, in the operator's words.
///
/// A stopped side tunnel used to report no detail at all, so a client that
/// failed at connect looked identical to one that was never started. Connect
/// only warns for optional clients, so the card was the operator's only
/// chance to learn the cause.
#[must_use]
pub fn side_tunnel_stopped_reason(instance: &ClientInstance) -> Option<String> {
    let ClientConfig::OwnedSideTunnel { profile_path, .. } = &instance.config else {
        return None;
    };
    let Some(path) = profile_path else {
        return Some("choose a .ovpn profile on this card".into());
    };
    if path
        .parent()
        .is_none_or(|parent| parent.as_os_str().is_empty())
    {
        // A stored bare file name cannot be opened. Older builds truncated the
        // path when other fields were saved; re-picking the file repairs it.
        return Some(format!(
            "the saved profile path is incomplete ({}); choose the file again",
            path.display()
        ));
    }
    if !path.is_file() {
        return Some(format!(
            "profile file not found: {}; choose the file again",
            path.display()
        ));
    }
    Some("the tunnel is not running; press Connect".into())
}

/// Synthesize a ready local-proxy handle from config (used when generate
/// runs without a live ensure, e.g. unit tests).
#[must_use]
pub fn synthesized_local_handle(instance: &ClientInstance) -> Option<EgressHandle> {
    let (host, port) = local_proxy_endpoint(instance)?;
    Some(EgressHandle {
        client_id: instance.id,
        preset: instance.preset,
        kind: EgressKind::LocalProxy,
        ready: true,
        degraded: false,
        outbound: Some(MihomoOutbound {
            name: instance.proxy_name(),
            group_name: instance.group_name(),
            kind: "socks5".into(),
            server: Some(host),
            port: Some(port),
            udp: true,
            interface_name: None,
            routing_mark: None,
        }),
        transport_excludes: Vec::new(),
    })
}

/// Placeholder group so enabled side-tunnel pins keep their client target
/// when `OpenVPN` is not up yet. The `socks5` port is closed on purpose:
/// connection-level fail-closed, no WAN leak (ADR 0082).
#[must_use]
pub fn synthesized_side_tunnel_handle(instance: &ClientInstance) -> Option<EgressHandle> {
    if instance.spec().kind != EgressKind::OwnedSideTunnel {
        return None;
    }
    Some(EgressHandle {
        client_id: instance.id,
        preset: instance.preset,
        kind: EgressKind::OwnedSideTunnel,
        ready: true,
        degraded: false,
        outbound: Some(MihomoOutbound {
            name: instance.proxy_name(),
            group_name: instance.group_name(),
            kind: "socks5".into(),
            server: Some("127.0.0.1".into()),
            port: Some(1),
            udp: true,
            interface_name: None,
            routing_mark: None,
        }),
        transport_excludes: Vec::new(),
    })
}

/// Local-proxy or side-tunnel placeholder used by Mihomo generation.
#[must_use]
pub fn synthesized_egress_handle(instance: &ClientInstance) -> Option<EgressHandle> {
    match instance.spec().kind {
        EgressKind::LocalProxy => synthesized_local_handle(instance),
        EgressKind::OwnedSideTunnel => synthesized_side_tunnel_handle(instance),
        EgressKind::Unsupported => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client_for(preset: PresetId) -> ClientInstance {
        ClientInstance {
            preset,
            config: ClientConfig::from_preset(preset),
            ..ClientInstance::hiddify_default(ClientId::new())
        }
    }

    #[test]
    fn a_moved_or_disabled_proxy_loses_its_verified_handle() {
        let mut moved = client_for(PresetId::Hiddify);
        let kept = client_for(PresetId::Happ);
        let mut disabled = client_for(PresetId::Happ);
        let mut handles: Vec<_> = [&moved, &kept, &disabled]
            .into_iter()
            .filter_map(synthesized_local_handle)
            .collect();
        assert_eq!(handles.len(), 3);
        let ClientConfig::LocalProxy { port, .. } = &mut moved.config else {
            panic!("local proxy fixture");
        };
        *port += 1;
        disabled.enabled = false;
        let (moved_id, kept_id, disabled_id) = (moved.id, kept.id, disabled.id);
        let dropped = drop_outdated_handles(&[moved, kept, disabled], &mut handles);
        assert_eq!(dropped, [moved_id, disabled_id]);
        assert_eq!(handles.len(), 1);
        assert_eq!(handles[0].client_id, kept_id);
    }

    #[test]
    fn only_a_tunnel_the_helper_still_runs_keeps_its_handle() {
        let proxy = synthesized_local_handle(&client_for(PresetId::Hiddify)).expect("proxy handle");
        let tunnel = |id| EgressHandle {
            client_id: id,
            kind: EgressKind::OwnedSideTunnel,
            ..proxy.clone()
        };
        let (alive, dead) = (ClientId::new(), ClientId::new());
        let mut handles = vec![proxy.clone(), tunnel(alive), tunnel(dead)];
        assert_eq!(drop_exited_tunnels(&[alive.into()], &mut handles), [dead]);
        assert_eq!(handles.len(), 2);
    }

    #[test]
    fn leftover_credential_files_are_removed_and_nothing_else() {
        let directory = tempfile::tempdir().expect("tempdir");
        for name in [".tmpAb12", "auth-Cd34", "office.ovpn"] {
            std::fs::write(directory.path().join(name), b"x").expect("fixture");
        }
        assert_eq!(clear_stale_auth_files(directory.path()).expect("clear"), 2);
        assert!(directory.path().join("office.ovpn").is_file());
        assert_eq!(
            clear_stale_auth_files(&directory.path().join("missing")).expect("missing"),
            0
        );
    }

    #[test]
    fn catalog_lists_every_planned_preset() {
        let rows = catalog();
        assert_eq!(rows.len(), 8);
        assert!(driver_for(PresetId::Hiddify).is_some());
        assert!(driver_for(PresetId::Openvpn).is_some());
        assert!(driver_for(PresetId::Happ).is_some());
        assert!(driver_for(PresetId::Wireguard).is_none());
        assert!(driver_for(PresetId::Windscribe).is_some());
    }

    #[test]
    fn stopped_side_tunnel_explains_itself() {
        let mut client = ClientInstance::from_preset(PresetId::Windscribe);
        assert!(side_tunnel_stopped_reason(&client)
            .expect("no profile")
            .contains("choose a .ovpn profile"));

        let set_profile = |client: &mut ClientInstance, value: &str| {
            if let ClientConfig::OwnedSideTunnel { profile_path, .. } = &mut client.config {
                *profile_path = Some(std::path::PathBuf::from(value));
            }
        };

        // A bare file name is what older builds stored after a settings save.
        set_profile(&mut client, "Windscribe-Berlin.ovpn");
        assert!(side_tunnel_stopped_reason(&client)
            .expect("bare name")
            .contains("incomplete"));

        set_profile(&mut client, "/nonexistent/office.ovpn");
        assert!(side_tunnel_stopped_reason(&client)
            .expect("missing file")
            .contains("not found"));

        let file = tempfile::NamedTempFile::new().expect("temp profile");
        set_profile(&mut client, &file.path().to_string_lossy());
        assert!(side_tunnel_stopped_reason(&client)
            .expect("ready")
            .contains("press Connect"));

        // Local proxies keep their own detail text.
        let hiddify = ClientInstance::from_preset(PresetId::Hiddify);
        assert!(side_tunnel_stopped_reason(&hiddify).is_none());
    }

    #[test]
    fn synthesized_side_tunnel_handle_keeps_the_client_group() {
        let client = ClientInstance::from_preset(PresetId::Windscribe);
        let handle = synthesized_side_tunnel_handle(&client).expect("stub");
        let outbound = handle.outbound.expect("outbound");
        assert_eq!(outbound.group_name, client.group_name());
        assert_eq!(outbound.kind, "socks5");
        assert_eq!(outbound.server.as_deref(), Some("127.0.0.1"));
        assert_eq!(outbound.port, Some(1));
        assert!(synthesized_egress_handle(&client).is_some());
        assert!(
            synthesized_side_tunnel_handle(&ClientInstance::from_preset(PresetId::Hiddify))
                .is_none()
        );
    }

    #[test]
    fn windscribe_process_leaves_the_tun_directly() {
        let mut client = ClientInstance::from_preset(PresetId::Windscribe);
        client.enabled = true;
        let names: Vec<_> = process_bypass_union(&[client], DriverPlatform::Windows)
            .into_iter()
            .map(|rule| rule.name)
            .collect();
        assert!(names.iter().any(|name| name == "openvpn.exe"));
    }
}
