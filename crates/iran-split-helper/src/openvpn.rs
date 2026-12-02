//! Privileged supervision of an `OwnedSideTunnel` `OpenVPN` process.
//!
//! Invariants: `--route-noexec`, `--script-security 2` after `--config`,
//! helper-installed scoped routes only, reject `0.0.0.0/0`, Linux fwmark
//! policy table, Windows `interface-name` bind (no policy table).

use super::{redact, trusted_binary::trusted_openvpn, HelperServiceError, Supervisor};
use ipnet::IpNet;
use iran_split_clients::{load_openvpn_profile, openvpn_arguments, CheckedProfile};
use iran_split_ipc::SideTunnelStatus;
use std::{
    collections::{BTreeMap, HashMap},
    net::IpAddr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::process::{Child, Command};
use uuid::Uuid;

const DEVICE_POLL_INTERVAL: Duration = Duration::from_millis(250);
const OPENVPN_STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// First fwmark and routing table. Each running tunnel takes its own pair, so
/// a second tunnel cannot move the first one's marked traffic (ADR 0141).
const FIRST_MARK: u32 = 0x1780;
#[cfg(any(unix, test))]
const FIRST_TABLE: u32 = 178;
#[cfg(any(unix, test))]
const FIRST_RULE_PRIORITY: u32 = 17_800;
const MAX_SIDE_TUNNELS: u32 = 16;

/// Policy-routing identity of one side tunnel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RouteSlot(u32);

impl RouteSlot {
    const fn mark(self) -> u32 {
        FIRST_MARK + self.0
    }

    #[cfg(any(unix, test))]
    const fn table(self) -> u32 {
        FIRST_TABLE + self.0
    }

    #[cfg(any(unix, test))]
    const fn priority(self) -> u32 {
        FIRST_RULE_PRIORITY + self.0
    }
}

/// Lowest slot no other tunnel holds. A restarting client keeps its own.
fn claim_slot(slots: &mut HashMap<Uuid, u32>, client_id: Uuid) -> Option<RouteSlot> {
    if let Some(slot) = slots.get(&client_id) {
        return Some(RouteSlot(*slot));
    }
    let free = (0..MAX_SIDE_TUNNELS).find(|slot| !slots.values().any(|taken| taken == slot))?;
    slots.insert(client_id, free);
    Some(RouteSlot(free))
}

/// One `StartSideTunnel` request, grouped so the privileged entry point keeps
/// a single argument instead of a long positional list.
#[derive(Debug, Clone, Copy)]
pub struct SideTunnelRequest<'a> {
    pub driver: &'a str,
    pub client_id: Uuid,
    pub profile: &'a Path,
    pub executable: Option<&'a Path>,
    pub auth_file: Option<&'a Path>,
    pub timeout_seconds: u64,
    pub pinned_remote: Option<(IpAddr, u16)>,
    pub socks_proxy: Option<(&'a str, u16)>,
}

#[derive(Debug)]
pub(crate) struct RunningSideTunnel {
    child: Child,
    device: String,
    slot: RouteSlot,
    routes: Vec<IpNet>,
    policy_installed: bool,
    /// `OpenVPN` `route-gateway`. Required for a TAP adapter; an on-link
    /// `0.0.0.0/0` makes Windows ARP for every destination and blackholes it.
    gateway: Option<String>,
    /// Sanitized profile copy. Removed when this record is dropped, which is
    /// after `OpenVPN` has been stopped.
    sanitized_profile: PathBuf,
}

impl Drop for RunningSideTunnel {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.sanitized_profile);
    }
}

impl Supervisor {
    /// Starts a side tunnel. `OpenVPN` is the only v1 driver.
    ///
    /// # Errors
    ///
    /// Returns [`HelperServiceError::SideTunnel`] when the profile is unsafe,
    /// the binary cannot be spawned, or the tunnel does not come up.
    pub async fn start_side_tunnel(
        &self,
        request: SideTunnelRequest<'_>,
    ) -> Result<SideTunnelStatus, HelperServiceError> {
        let SideTunnelRequest {
            driver,
            client_id,
            profile,
            executable,
            auth_file,
            timeout_seconds,
            pinned_remote,
            socks_proxy,
        } = request;
        if driver != "openvpn" {
            return Err(HelperServiceError::SideTunnel(
                "unsupported side-tunnel driver".into(),
            ));
        }
        let (facts, checked) = load_openvpn_profile(profile)
            .map_err(|error| HelperServiceError::SideTunnel(error.to_string()))?;
        let binary = resolve_binary(executable)?;
        self.stop_side_tunnel(client_id).await?;
        let device = format!("tun-{}", &client_id.to_string()[..8]);
        // Never spawn with an address the engine could not vouch for: a
        // poisoned or fake-ip answer must not become a --remote.
        if let Some((address, _)) = pinned_remote {
            if !iran_split_clients::is_routable_public(address) {
                return Err(HelperServiceError::SideTunnel(
                    "the pinned remote address is not routable".into(),
                ));
            }
        }
        let auth = auth_file.map(PathBuf::from);
        let sanitized_profile =
            sanitized_profile_copy(&self.settings.runtime_dir, client_id, profile, &checked)?;
        let profile = sanitized_profile.as_path();
        let (mut child, opened) = self
            .launch_openvpn(OpenVpnLaunch {
                binary: &binary,
                profile,
                device: &device,
                auth: auth.as_ref(),
                pinned_remote,
                socks_proxy,
                timeout_seconds,
            })
            .await?;
        let device = opened.name;
        let gateway = opened.gateway;

        let mut routes = facts.server_networks;
        routes.retain(|network| network.prefix_len() > 0);
        if routes.iter().any(|network| network.prefix_len() == 0) {
            let _ = child.start_kill();
            return Err(HelperServiceError::SideTunnel(
                "default route is not allowed on a side tunnel".into(),
            ));
        }
        install_scoped_routes(&device, &routes).await?;
        let slot =
            claim_slot(&mut *self.side_tunnel_slots.lock().await, client_id).ok_or_else(|| {
                HelperServiceError::SideTunnel("too many side tunnels are running".into())
            })?;
        revert_policy_routing(slot).await;
        let policy_installed = match install_policy_routing(&device, slot, gateway.as_deref()).await
        {
            Ok(installed) => installed,
            Err(cause) => {
                revert_policy_routing(slot).await;
                self.side_tunnel_slots.lock().await.remove(&client_id);
                return Err(cause);
            }
        };
        self.side_tunnels.lock().await.insert(
            client_id,
            RunningSideTunnel {
                child,
                device: device.clone(),
                slot,
                routes,
                policy_installed,
                sanitized_profile,
                gateway: gateway.clone(),
            },
        );
        self.push_log(
            "info",
            "side_tunnel_started",
            BTreeMap::from([
                ("driver".into(), "openvpn".into()),
                ("device".into(), device.clone()),
            ]),
        )
        .await;
        Ok(SideTunnelStatus {
            client_id: Some(client_id),
            driver: "openvpn".into(),
            running: true,
            device: Some(device),
            routing_mark: Some(slot.mark()),
        })
    }

    /// Installs the adapter route Mihomo needs to send traffic out a side
    /// tunnel that is already up. On Windows this is the high-metric
    /// `0.0.0.0/0`. Repeating it is success when the route already exists.
    ///
    /// # Errors
    ///
    /// Returns [`HelperServiceError::SideTunnel`] when the route cannot be added.
    pub async fn ensure_interface_route(&self, device: &str) -> Result<(), HelperServiceError> {
        // Look the stored gateway up on every host. A `#[cfg(windows)]` body
        // left Linux Clippy with an unread field and an async fn that never
        // awaited. Linux already installed policy routing at start.
        let gateway = self
            .side_tunnels
            .lock()
            .await
            .values()
            .find(|tunnel| tunnel.device == device)
            .and_then(|tunnel| tunnel.gateway.clone());
        #[cfg(windows)]
        {
            install_policy_routing(device, RouteSlot(0), gateway.as_deref()).await?;
        }
        #[cfg(not(windows))]
        {
            let _ = gateway;
        }
        Ok(())
    }

    /// Stops one side tunnel and removes helper-owned routes.
    ///
    /// # Errors
    ///
    /// Returns [`HelperServiceError::SideTunnel`] when the process cannot be
    /// terminated.
    pub async fn stop_side_tunnel(
        &self,
        client_id: Uuid,
    ) -> Result<SideTunnelStatus, HelperServiceError> {
        let running = self.side_tunnels.lock().await.remove(&client_id);
        if let Some(mut running) = running {
            self.release_side_tunnel(client_id, &running).await;
            terminate(&mut running.child).await?;
            self.push_log(
                "info",
                "side_tunnel_stopped",
                BTreeMap::from([("driver".into(), "openvpn".into())]),
            )
            .await;
        }
        Ok(SideTunnelStatus {
            client_id: Some(client_id),
            driver: "openvpn".into(),
            running: false,
            device: None,
            routing_mark: None,
        })
    }

    async fn release_side_tunnel(&self, client_id: Uuid, running: &RunningSideTunnel) {
        revert_scoped_routes(&running.device, &running.routes).await;
        if running.policy_installed {
            revert_policy_routing(running.slot).await;
        }
        self.side_tunnel_slots.lock().await.remove(&client_id);
    }

    /// Reports every side tunnel this helper started. One whose `OpenVPN`
    /// process has exited is released here and reported as not running, so
    /// the desktop stops showing a dead tunnel as connected (ADR 0141).
    pub async fn side_tunnel_statuses(&self) -> Vec<SideTunnelStatus> {
        let mut exited = Vec::new();
        let mut statuses = Vec::new();
        {
            let mut tunnels = self.side_tunnels.lock().await;
            let mut dead = Vec::new();
            for (id, tunnel) in tunnels.iter_mut() {
                let running = matches!(tunnel.child.try_wait(), Ok(None));
                if !running {
                    dead.push(*id);
                }
                statuses.push(SideTunnelStatus {
                    client_id: Some(*id),
                    driver: "openvpn".into(),
                    running,
                    device: running.then(|| tunnel.device.clone()),
                    routing_mark: running.then(|| tunnel.slot.mark()),
                });
            }
            for id in dead {
                if let Some(tunnel) = tunnels.remove(&id) {
                    exited.push((id, tunnel));
                }
            }
        }
        for (id, tunnel) in exited {
            self.release_side_tunnel(id, &tunnel).await;
            tracing::warn!(
                event = "side_tunnel.process_exited",
                section = "side_tunnel",
                initiator = "helper_process",
                cause = "openvpn_process_exited",
                trace_route = "helper_command->side_tunnel_statuses->release",
                "a side tunnel stopped on its own; its routes were released"
            );
            self.push_log(
                "warn",
                "side_tunnel_exited",
                BTreeMap::from([("driver".into(), "openvpn".into())]),
            )
            .await;
        }
        statuses
    }

    pub async fn stop_all_side_tunnels(&self) {
        let ids: Vec<Uuid> = self.side_tunnels.lock().await.keys().copied().collect();
        for id in ids {
            if let Err(error) = self.stop_side_tunnel(id).await {
                self.push_log(
                    "warn",
                    "side_tunnel_stop_failed",
                    BTreeMap::from([("cause".into(), redact(&error.to_string()))]),
                )
                .await;
            }
        }
    }
}

/// Last meaningful stderr line of an exited `OpenVPN`, redacted and bounded.
async fn last_stderr_line(child: &mut Child) -> String {
    use tokio::io::AsyncReadExt;

    let Some(mut stderr) = child.stderr.take() else {
        return String::new();
    };
    let mut buffer = String::new();
    // The process has exited, so the pipe is closed and this returns at once.
    if stderr.read_to_string(&mut buffer).await.is_err() {
        return String::new();
    }
    let Some(line) = buffer
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
    else {
        return String::new();
    };
    let line = redact(line);
    let line: String = line.chars().take(200).collect();
    format!(": {line}")
}

struct OpenVpnLaunch<'a> {
    binary: &'a Path,
    profile: &'a Path,
    device: &'a str,
    auth: Option<&'a PathBuf>,
    pinned_remote: Option<(IpAddr, u16)>,
    socks_proxy: Option<(&'a str, u16)>,
    timeout_seconds: u64,
}

impl Supervisor {
    /// Tries a direct connection, then the ready client's SOCKS port.
    /// Both attempts share the caller's budget.
    async fn launch_openvpn(
        &self,
        launch: OpenVpnLaunch<'_>,
    ) -> Result<(Child, OpenedAdapter), HelperServiceError> {
        let OpenVpnLaunch {
            binary,
            profile,
            device,
            auth,
            pinned_remote,
            socks_proxy,
            timeout_seconds,
        } = launch;
        let attempt_seconds = if socks_proxy.is_some() {
            (timeout_seconds / 2).max(5)
        } else {
            timeout_seconds
        };
        let (mut child, mut log) = spawn_openvpn(
            binary,
            &openvpn_arguments(profile, device, auth, pinned_remote, None, cfg!(windows)),
        )?;
        let mut outcome = wait_for_device(&mut child, device, attempt_seconds, &log).await;
        if let (Err(_), Some(proxy)) = (&outcome, socks_proxy) {
            self.push_log(
                "info",
                "side_tunnel_retry_via_proxy",
                BTreeMap::from([("driver".into(), "openvpn".into())]),
            )
            .await;
            let _ = child.start_kill();
            (child, log) = spawn_openvpn(
                binary,
                &openvpn_arguments(
                    profile,
                    device,
                    auth,
                    pinned_remote,
                    Some(proxy),
                    cfg!(windows),
                ),
            )?;
            outcome = wait_for_device(&mut child, device, attempt_seconds, &log).await;
        }
        let opened = outcome?;
        Ok((child, opened))
    }
}

fn sanitized_profile_copy(
    runtime_dir: &Path,
    client_id: Uuid,
    profile: &Path,
    checked: &CheckedProfile,
) -> Result<PathBuf, HelperServiceError> {
    let base = profile.parent().unwrap_or_else(|| Path::new("/"));
    std::fs::create_dir_all(runtime_dir).map_err(|error| {
        HelperServiceError::SideTunnel(format!("could not stage a sanitized profile: {error}"))
    })?;
    let copy = runtime_dir.join(format!("openvpn-{client_id}.ovpn"));
    write_private(&copy, &checked.render(base, cfg!(windows))).map_err(|error| {
        HelperServiceError::SideTunnel(format!("could not write the sanitized profile: {error}"))
    })?;
    Ok(copy)
}

/// The copy can hold the profile's private key, so it is never created with
/// the process umask and never follows an existing link.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => {}
        Err(cause) => return Err(cause),
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

struct OpenedAdapter {
    name: String,
    gateway: Option<String>,
}

#[derive(Clone, Default)]
struct OpenVpnSessionLog {
    last_line: String,
    failure: Option<String>,
    device: Option<String>,
    gateway: Option<String>,
    ready: bool,
}

fn observe_openvpn_line(state: &mut OpenVpnSessionLog, line: &str) {
    if let Some(gateway) = openvpn_route_gateway(line) {
        state.gateway = Some(gateway);
    }
    let line: String = redact(line).chars().take(200).collect();
    if let Some(name) = openvpn_adapter_name(&line) {
        state.device = Some(name);
    }
    if line.contains("Initialization Sequence Completed") {
        state.ready = true;
    }
    if line.contains("ERROR:") || line.contains("Options error:") {
        state.failure = Some(line.clone());
    }
    state.last_line = line;
}

/// Adapter name from an `OpenVPN` "device … opened" line.
///
/// `OpenVPN` 2.7 opens an existing ovpn-dco adapter such as
/// `OpenVPN Connect DCO Adapter` instead of the `tun-<id>` name older
/// Wintun builds created.
fn openvpn_route_gateway(line: &str) -> Option<String> {
    let marker = "route-gateway ";
    let start = line.find(marker)? + marker.len();
    let token = line[start..].split([',', ' ', '\r', '\n']).next()?.trim();
    token
        .parse::<std::net::Ipv4Addr>()
        .ok()
        .map(|ip| ip.to_string())
}

fn openvpn_adapter_name(line: &str) -> Option<String> {
    let rest = line.split(" device ").nth(1)?.trim();
    let rest = rest.strip_suffix(" opened").unwrap_or(rest).trim();
    let name = rest
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(rest)
        .trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_owned())
    }
}

fn spawn_openvpn(
    binary: &Path,
    args: &[String],
) -> Result<(Child, Arc<tokio::sync::Mutex<OpenVpnSessionLog>>), HelperServiceError> {
    let mut command = Command::new(binary);
    command
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        // OpenVPN writes its session log to stdout. Keep the last line so a
        // timeout or early exit can say why the adapter never appeared.
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    apply_openvpn_spawn(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| HelperServiceError::SideTunnel(redact(&error.to_string())))?;
    let log = Arc::new(tokio::sync::Mutex::new(OpenVpnSessionLog::default()));
    if let Some(stdout) = child.stdout.take() {
        spawn_openvpn_log_reader(stdout, Arc::clone(&log));
    }
    // OpenVPN writes PUSH_REPLY, including `route-gateway`, to stderr.
    if let Some(stderr) = child.stderr.take() {
        spawn_openvpn_log_reader(stderr, Arc::clone(&log));
    }
    Ok((child, log))
}

fn spawn_openvpn_log_reader<R>(stream: R, slot: Arc<tokio::sync::Mutex<OpenVpnSessionLog>>)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            observe_openvpn_line(&mut *slot.lock().await, line);
        }
    });
}

/// Waits until `OpenVPN` finishes startup and returns the adapter it opened.
///
/// On Windows that name comes from the session log, because ovpn-dco picks an
/// existing adapter. On Linux the requested `tun-<id>` device is the adapter.
async fn wait_for_device(
    child: &mut Child,
    device: &str,
    timeout_seconds: u64,
    log: &Arc<tokio::sync::Mutex<OpenVpnSessionLog>>,
) -> Result<OpenedAdapter, HelperServiceError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_seconds.max(1));
    let mut ready_at: Option<tokio::time::Instant> = None;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            let state = log.lock().await.clone();
            let stdout = state.failure.unwrap_or(state.last_line);
            let detail = if stdout.is_empty() {
                last_stderr_line(child).await
            } else {
                format!(": {stdout}")
            };
            return Err(HelperServiceError::SideTunnel(format!(
                "openvpn exited early with status {status}{detail}"
            )));
        }
        let state = log.lock().await.clone();
        if state.ready {
            // `route-gateway` can land in the same burst as the ready line.
            let since = *ready_at.get_or_insert_with(tokio::time::Instant::now);
            if state.gateway.is_some()
                || !cfg!(windows)
                || since.elapsed() >= Duration::from_secs(1)
            {
                return Ok(OpenedAdapter {
                    name: state.device.clone().unwrap_or_else(|| device.to_owned()),
                    gateway: state.gateway,
                });
            }
        }
        if !cfg!(windows) && device_is_up(device).await {
            return Ok(OpenedAdapter {
                name: device.to_owned(),
                gateway: state.gateway,
            });
        }
        if tokio::time::Instant::now() >= deadline {
            let detail = state.failure.unwrap_or(state.last_line);
            let _ = child.start_kill();
            let suffix = if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            };
            return Err(HelperServiceError::SideTunnel(format!(
                "openvpn did not bring the tunnel up in time{suffix}"
            )));
        }
        tokio::time::sleep(DEVICE_POLL_INTERVAL).await;
    }
}

fn resolve_binary(configured: Option<&Path>) -> Result<PathBuf, HelperServiceError> {
    if let Some(path) = configured {
        return trusted_openvpn(path);
    }
    candidate_binaries()
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            HelperServiceError::SideTunnel(
                "the openvpn binary was not found; install OpenVPN or set its path".into(),
            )
        })
}

#[cfg(unix)]
fn candidate_binaries() -> Vec<PathBuf> {
    [
        "/usr/sbin/openvpn",
        "/usr/bin/openvpn",
        "/sbin/openvpn",
        "/bin/openvpn",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

#[cfg(windows)]
fn candidate_binaries() -> Vec<PathBuf> {
    [
        r"C:\Program Files\OpenVPN\bin\openvpn.exe",
        r"C:\Program Files (x86)\OpenVPN\bin\openvpn.exe",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

#[cfg(unix)]
#[allow(clippy::unused_async)] // Windows twin awaits netsh; keep one async call site.
async fn device_is_up(device: &str) -> bool {
    Path::new("/sys/class/net").join(device).exists()
}

#[cfg(windows)]
async fn device_is_up(device: &str) -> bool {
    run_capture(
        "netsh",
        &["interface", "show", "interface", &format!("name={device}")],
    )
    .await
    .is_some()
}

#[cfg(unix)]
async fn install_scoped_routes(device: &str, routes: &[IpNet]) -> Result<(), HelperServiceError> {
    for network in routes {
        let target = network.to_string();
        if ip_command(&["route", "replace", &target, "dev", device])
            .await
            .is_none()
        {
            return Err(HelperServiceError::SideTunnel(
                "scoped route could not be added".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(windows)]
async fn install_scoped_routes(device: &str, routes: &[IpNet]) -> Result<(), HelperServiceError> {
    for network in routes {
        let family = if network.addr().is_ipv4() {
            "ipv4"
        } else {
            "ipv6"
        };
        if run_capture(
            "netsh",
            &[
                "interface",
                family,
                "add",
                "route",
                &network.to_string(),
                &format!("interface={device}"),
                "store=active",
            ],
        )
        .await
        .is_none()
        {
            return Err(HelperServiceError::SideTunnel(
                "scoped route could not be added".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(unix)]
async fn install_policy_routing(
    device: &str,
    slot: RouteSlot,
    _gateway: Option<&str>,
) -> Result<bool, HelperServiceError> {
    let table = slot.table().to_string();
    let mark = format!("{:#x}", slot.mark());
    let priority = slot.priority().to_string();
    let installed = ip_command(&[
        "route", "replace", "default", "dev", device, "table", &table,
    ])
    .await
    .is_some()
        && ip_command(&[
            "rule", "add", "fwmark", &mark, "lookup", &table, "priority", &priority,
        ])
        .await
        .is_some();
    if !installed {
        return Err(HelperServiceError::SideTunnel(
            "the side-tunnel policy-routing table could not be installed".into(),
        ));
    }
    Ok(true)
}

#[cfg(windows)]
async fn install_policy_routing(
    device: &str,
    _slot: RouteSlot,
    gateway: Option<&str>,
) -> Result<bool, HelperServiceError> {
    // A high metric keeps this off the system default route. Sockets that
    // Mihomo binds to this adapter can still use it, which is the Windows
    // stand-in for the Linux fwmark table. A TAP adapter is layer 2: an
    // on-link default route makes Windows ARP for every destination and
    // every one of those lookups fails. Only the OpenVPN gateway works, and
    // an existing on-link route must be replaced rather than left in place.
    if tap_adapter(device) {
        return install_tap_gateway_route(device, gateway).await;
    }
    let interface = format!("interface={device}");
    let attempts = interface_route_nexthops(device, gateway)?;
    let mut last_detail = String::from("netsh add route failed");
    for nexthop in attempts {
        let mut args = vec![
            "interface",
            "ipv4",
            "add",
            "route",
            "prefix=0.0.0.0/0",
            interface.as_str(),
        ];
        let nexthop_arg = nexthop.map(|hop| format!("nexthop={hop}"));
        if let Some(arg) = nexthop_arg.as_deref() {
            args.push(arg);
        }
        args.extend_from_slice(&["metric=9000", "store=active"]);
        let output = run_command("netsh", &args).await;
        if interface_route_accepted(output.success, &output.stderr) {
            return Ok(true);
        }
        if let Some(detail) = output.stderr.lines().find(|line| !line.trim().is_empty()) {
            last_detail = detail.chars().take(180).collect();
        }
    }
    Err(HelperServiceError::SideTunnel(format!(
        "the side-tunnel interface route could not be installed: {last_detail}"
    )))
}

#[cfg(unix)]
async fn revert_scoped_routes(device: &str, routes: &[IpNet]) {
    for network in routes {
        drop(ip_command(&["route", "del", &network.to_string(), "dev", device]).await);
    }
    if Path::new("/sys/class/net").join(device).exists() {
        drop(ip_command(&["link", "delete", "dev", device]).await);
    }
}

#[cfg(windows)]
async fn revert_scoped_routes(device: &str, routes: &[IpNet]) {
    for network in routes {
        let family = if network.addr().is_ipv4() {
            "ipv4"
        } else {
            "ipv6"
        };
        drop(
            run_capture(
                "netsh",
                &[
                    "interface",
                    family,
                    "delete",
                    "route",
                    &network.to_string(),
                    &format!("interface={device}"),
                ],
            )
            .await,
        );
    }
}

#[cfg(unix)]
async fn revert_policy_routing(slot: RouteSlot) {
    let table = slot.table().to_string();
    let mark = format!("{:#x}", slot.mark());
    drop(ip_command(&["rule", "del", "fwmark", &mark, "lookup", &table]).await);
    drop(ip_command(&["route", "flush", "table", &table]).await);
}

#[cfg(windows)]
#[allow(clippy::unused_async)]
async fn revert_policy_routing(_slot: RouteSlot) {
    // The interface name is not available here. The route is active-only
    // (`store=active`) and disappears when the adapter closes.
}

#[cfg(unix)]
async fn ip_command(args: &[&str]) -> Option<String> {
    let binary = [Path::new("/usr/sbin/ip"), Path::new("/usr/bin/ip")]
        .into_iter()
        .find(|path| path.is_file())?;
    let output = Command::new(binary)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .await
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

// Windows `netsh` reports an existing route as a failed command. The Linux
// library build never calls this; `cfg(test)` keeps the matcher on every host.
#[cfg(any(windows, test))]
fn interface_route_accepted(success: bool, text: &str) -> bool {
    success || text.to_ascii_lowercase().contains("already exists")
}

#[cfg(any(windows, test))]
fn tap_adapter(device: &str) -> bool {
    device.to_ascii_lowercase().contains("tap")
}

#[cfg(windows)]
async fn install_tap_gateway_route(
    device: &str,
    gateway: Option<&str>,
) -> Result<bool, HelperServiceError> {
    let gateway = gateway.ok_or_else(|| {
        HelperServiceError::SideTunnel(
            "the TAP adapter has no OpenVPN gateway, so an on-link default route would blackhole traffic".into(),
        )
    })?;
    let interface = format!("interface={device}");
    let _ = run_command(
        "netsh",
        &[
            "interface",
            "ipv4",
            "delete",
            "route",
            "prefix=0.0.0.0/0",
            interface.as_str(),
        ],
    )
    .await;
    let _ = run_command(
        "netsh",
        &[
            "interface",
            "ipv4",
            "delete",
            "route",
            "prefix=0.0.0.0/0",
            interface.as_str(),
            "nexthop=0.0.0.0",
        ],
    )
    .await;
    if let Some(table) = run_capture("netsh", &["interface", "ipv4", "show", "interfaces"]).await {
        if let Some(index) = iran_split_ipc::egress::parse_interface_index(&table, device) {
            let index = index.to_string();
            let _ = run_command(
                "route",
                &[
                    "delete", "0.0.0.0", "mask", "0.0.0.0", "0.0.0.0", "if", &index,
                ],
            )
            .await;
            let _ = run_command(
                "route",
                &[
                    "add", "0.0.0.0", "mask", "0.0.0.0", gateway, "metric", "9000", "if", &index,
                ],
            )
            .await;
        }
    }
    let nexthop = format!("nexthop={gateway}");
    let added = run_command(
        "netsh",
        &[
            "interface",
            "ipv4",
            "add",
            "route",
            "prefix=0.0.0.0/0",
            interface.as_str(),
            nexthop.as_str(),
            "metric=9000",
            "store=active",
        ],
    )
    .await;
    let addresses = run_capture(
        "netsh",
        &[
            "interface",
            "ipv4",
            "show",
            "addresses",
            &format!("name={device}"),
        ],
    )
    .await
    .unwrap_or_default();
    if iran_split_ipc::egress::adapter_gateway_is_on_link(&addresses) {
        let detail = added
            .stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("the on-link route was not replaced");
        return Err(HelperServiceError::SideTunnel(format!(
            "the TAP adapter still has an on-link gateway, so traffic cannot leave: {detail}"
        )));
    }
    tracing::info!(
        event = "side_tunnel.interface_route",
        route_kind = "gateway",
        tap = true,
        "installed the TAP default route via the OpenVPN gateway"
    );
    Ok(true)
}

/// Nexthops to try for Mihomo's bound default route.
///
/// TAP must use the `OpenVPN` gateway. DCO and TUN can use an on-link route.
#[cfg(any(windows, test))]
fn interface_route_nexthops<'a>(
    device: &str,
    gateway: Option<&'a str>,
) -> Result<Vec<Option<&'a str>>, HelperServiceError> {
    if tap_adapter(device) {
        let gateway = gateway.ok_or_else(|| {
            HelperServiceError::SideTunnel(
                "the TAP adapter has no OpenVPN gateway, so traffic would be blackholed".into(),
            )
        })?;
        return Ok(vec![Some(gateway)]);
    }
    let mut attempts = Vec::new();
    if gateway.is_some() {
        attempts.push(gateway);
    }
    attempts.push(Some("0.0.0.0"));
    attempts.push(None);
    Ok(attempts)
}

#[cfg(windows)]
struct CommandText {
    success: bool,
    stderr: String,
}

#[cfg(windows)]
async fn run_command(binary: &str, args: &[&str]) -> CommandText {
    let output = match Command::new(binary)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .await
    {
        Ok(output) => output,
        Err(error) => {
            return CommandText {
                success: false,
                stderr: error.to_string(),
            };
        }
    };
    let mut text = String::from_utf8_lossy(&output.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !stdout.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&stdout);
    }
    CommandText {
        success: output.status.success(),
        stderr: text,
    }
}

#[cfg(windows)]
async fn run_capture(binary: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(binary)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .await
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(unix)]
fn apply_openvpn_spawn(command: &mut Command) {
    command.env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin");
}

#[cfg(windows)]
fn apply_openvpn_spawn(command: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system_root = std::env::var("SYSTEMROOT").unwrap_or_else(|_| r"C:\Windows".into());
    let system_drive = std::env::var("SYSTEMDRIVE").unwrap_or_else(|_| r"C:".into());
    let path = format!(r"{system_root}\System32;{system_root}");
    command
        .env("SYSTEMROOT", &system_root)
        .env("SystemRoot", &system_root)
        .env("WINDIR", &system_root)
        .env("SYSTEMDRIVE", system_drive)
        .env("PATHEXT", ".COM;.EXE;.BAT;.CMD")
        .env("PATH", path);
    // tokio's Command exposes creation_flags directly on Windows.
    command.creation_flags(CREATE_NO_WINDOW);
}

async fn terminate(child: &mut Child) -> Result<(), HelperServiceError> {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return Ok(());
    }
    child
        .start_kill()
        .map_err(|error| HelperServiceError::SideTunnel(error.to_string()))?;
    tokio::time::timeout(OPENVPN_STOP_TIMEOUT, child.wait())
        .await
        .map_err(|_| HelperServiceError::SideTunnel("openvpn did not stop in time".into()))?
        .map_err(|error| HelperServiceError::SideTunnel(error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    // Only the unix end-to-end test builds a Supervisor.
    #[cfg(unix)]
    use crate::HelperSettings;
    use std::fs;

    fn write_regular_file(directory: &Path, name: &str, contents: &str) -> PathBuf {
        let path = directory.join(name);
        fs::write(&path, contents).expect("fixture file");
        path
    }

    #[test]
    fn interface_route_treats_an_existing_object_as_success() {
        assert!(interface_route_accepted(true, ""));
        assert!(interface_route_accepted(
            false,
            "The object already exists."
        ));
        assert!(!interface_route_accepted(
            false,
            "The requested operation requires elevation."
        ));
        assert!(tap_adapter("OpenVPN TAP-Windows6"));
        assert!(!tap_adapter("OpenVPN Data Channel Offload"));
        assert_eq!(
            interface_route_nexthops("OpenVPN TAP-Windows6", Some("10.138.172.1"))
                .expect("tap gateway")
                .as_slice(),
            &[Some("10.138.172.1")]
        );
        assert!(interface_route_nexthops("OpenVPN TAP-Windows6", None).is_err());
        let dco = interface_route_nexthops("OpenVPN Data Channel Offload", None).expect("dco");
        assert_eq!(dco, vec![Some("0.0.0.0"), None]);
    }

    #[test]
    fn openvpn_log_keeps_the_dco_adapter_and_the_last_line() {
        let mut state = OpenVpnSessionLog::default();
        observe_openvpn_line(
            &mut state,
            "ovpn-dco device [OpenVPN Connect DCO Adapter] opened",
        );
        observe_openvpn_line(
            &mut state,
            "Options error: option 'tcp-nodelay' cannot be used",
        );
        assert_eq!(state.device.as_deref(), Some("OpenVPN Connect DCO Adapter"));
        assert_eq!(
            state.failure.as_deref(),
            Some("Options error: option 'tcp-nodelay' cannot be used")
        );
        observe_openvpn_line(&mut state, "Exiting due to fatal error");
        assert!(state
            .failure
            .as_deref()
            .unwrap_or("")
            .contains("tcp-nodelay"));
        assert!(!state.ready);
        observe_openvpn_line(
            &mut state,
            "PUSH_REPLY,redirect-gateway def1,route-gateway 10.146.28.1,ifconfig 10.146.28.212 255.255.252.0",
        );
        assert_eq!(state.gateway.as_deref(), Some("10.146.28.1"));
        assert_eq!(
            openvpn_route_gateway("route-gateway not-an-ip").as_deref(),
            None
        );
        observe_openvpn_line(&mut state, "Initialization Sequence Completed");
        assert!(state.ready);
        assert_eq!(
            openvpn_adapter_name("TUN/TAP device tun0 opened").as_deref(),
            Some("tun0")
        );
    }

    #[test]
    fn resolve_binary_refuses_a_file_its_owner_can_replace() {
        let directory = tempfile::tempdir().expect("tempdir");
        let name = if cfg!(windows) {
            "openvpn.exe"
        } else {
            "openvpn"
        };
        let binary = write_regular_file(directory.path(), name, "not really a binary");
        let error = resolve_binary(Some(&binary)).expect_err("user-writable file refused");
        assert!(error.to_string().contains("only an administrator"));
    }

    #[test]
    fn every_running_tunnel_has_its_own_mark_and_table() {
        let mut slots = HashMap::new();
        let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
        let one = claim_slot(&mut slots, first).expect("first");
        let two = claim_slot(&mut slots, second).expect("second");
        assert_ne!(one.mark(), two.mark());
        assert_ne!(one.table(), two.table());
        assert_ne!(one.priority(), two.priority());
        assert_eq!(claim_slot(&mut slots, first), Some(one));
        slots.remove(&first);
        assert_eq!(claim_slot(&mut slots, Uuid::new_v4()), Some(one));
        for _ in 0..MAX_SIDE_TUNNELS {
            claim_slot(&mut slots, Uuid::new_v4());
        }
        assert_eq!(claim_slot(&mut slots, Uuid::new_v4()), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_exited_openvpn_is_reported_as_stopped_once() {
        let directory = tempfile::tempdir().expect("tempdir");
        let supervisor = Supervisor::new(HelperSettings {
            authorized_uid: 1_000,
            authorized_gid: 1_000,
            socket_path: directory.path().join("helper.sock"),
            staging_dir: directory.path().join("staging"),
            runtime_dir: directory.path().join("runtime"),
            mihomo_binary: directory.path().join("mihomo"),
            mihomo_sha256: "0".repeat(64),
            tun_name: "biflow-tun".into(),
        });
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .expect("fixture process");
        child.wait().await.expect("fixture exit");
        let client_id = Uuid::new_v4();
        let slot =
            claim_slot(&mut *supervisor.side_tunnel_slots.lock().await, client_id).expect("slot");
        supervisor.side_tunnels.lock().await.insert(
            client_id,
            RunningSideTunnel {
                child,
                device: "biflow-absent".into(),
                slot,
                routes: Vec::new(),
                policy_installed: false,
                gateway: None,
                sanitized_profile: directory.path().join("copy.ovpn"),
            },
        );
        let statuses = supervisor.side_tunnel_statuses().await;
        assert_eq!(statuses.len(), 1);
        assert!(!statuses[0].running);
        assert_eq!(statuses[0].client_id, Some(client_id));
        assert!(supervisor.side_tunnel_statuses().await.is_empty());
        assert!(supervisor.side_tunnel_slots.lock().await.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_profile_copy_is_private_and_replaces_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().expect("tempdir");
        let victim = write_regular_file(directory.path(), "victim", "keep");
        let copy = directory.path().join("copy.ovpn");
        std::os::unix::fs::symlink(&victim, &copy).expect("symlink");
        write_private(&copy, "client\n").expect("write");
        assert_eq!(fs::read_to_string(&victim).expect("victim"), "keep");
        let mode = fs::metadata(&copy).expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn resolve_binary_rejects_missing_configured_executable() {
        let directory = tempfile::tempdir().expect("tempdir");
        let missing = directory.path().join("does-not-exist");
        let error = resolve_binary(Some(&missing)).expect_err("missing file rejected");
        assert!(matches!(error, HelperServiceError::SideTunnel(_)));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_binary_rejects_symlinked_executable() {
        let directory = tempfile::tempdir().expect("tempdir");
        let target = write_regular_file(directory.path(), "real-openvpn", "target");
        let link = directory.path().join("openvpn");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let error = resolve_binary(Some(&link)).expect_err("symlink rejected");
        assert!(matches!(error, HelperServiceError::SideTunnel(_)));
        assert!(error.to_string().contains("regular, non-symlink"));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_binary_rejects_directory_executable() {
        let directory = tempfile::tempdir().expect("tempdir");
        let error = resolve_binary(Some(directory.path())).expect_err("directory rejected");
        assert!(matches!(error, HelperServiceError::SideTunnel(_)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ensure_interface_route_is_a_linux_noop_without_a_tunnel() {
        let directory = tempfile::tempdir().expect("tempdir");
        let supervisor = Supervisor::new(HelperSettings {
            authorized_uid: 1_000,
            authorized_gid: 1_000,
            socket_path: directory.path().join("helper.sock"),
            staging_dir: directory.path().join("staging"),
            runtime_dir: directory.path().join("runtime"),
            mihomo_binary: directory.path().join("mihomo"),
            mihomo_sha256: "0".repeat(64),
            tun_name: "biflow-tun".into(),
        });
        supervisor
            .ensure_interface_route("tun-missing")
            .await
            .expect("linux no-op succeeds");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn start_side_tunnel_rejects_symlinked_executable_without_spawning() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().expect("tempdir");
        let profile = write_regular_file(
            directory.path(),
            "profile.ovpn",
            "client\nremote 192.0.2.10 1194\ndev tun\n",
        );
        // The symlink points at a script that records execution, so the test
        // proves the helper failed before spawning anything.
        let marker = directory.path().join("executed-marker");
        let script = write_regular_file(
            directory.path(),
            "fake-openvpn.sh",
            &format!("#!/bin/sh\ntouch {}\n", marker.display()),
        );
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
        let link = directory.path().join("openvpn");
        std::os::unix::fs::symlink(&script, &link).expect("symlink");

        let supervisor = Supervisor::new(HelperSettings {
            authorized_uid: 1_000,
            authorized_gid: 1_000,
            socket_path: directory.path().join("helper.sock"),
            staging_dir: directory.path().join("staging"),
            runtime_dir: directory.path().join("runtime"),
            mihomo_binary: directory.path().join("mihomo"),
            mihomo_sha256: "0".repeat(64),
            tun_name: "biflow-tun".into(),
        });
        let error = supervisor
            .start_side_tunnel(SideTunnelRequest {
                driver: "openvpn",
                client_id: Uuid::new_v4(),
                profile: &profile,
                executable: Some(&link),
                auth_file: None,
                timeout_seconds: 1,
                pinned_remote: None,
                socks_proxy: None,
            })
            .await
            .expect_err("symlinked executable rejected");
        assert!(matches!(error, HelperServiceError::SideTunnel(_)));
        assert!(error.to_string().contains("regular, non-symlink"));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!marker.exists(), "helper spawned the symlinked executable");
    }
}
