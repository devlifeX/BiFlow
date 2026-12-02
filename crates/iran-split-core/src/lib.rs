use async_trait::async_trait;
use iran_split_config::{ClientId, PresetId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    sync::Arc,
    time::Duration,
};
use thiserror::Error;
use tokio::sync::{mpsc, watch, Mutex};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};
use uuid::Uuid;

mod proxy_match;
pub use proxy_match::{proxy_endpoint_matches, proxy_server_matches};
mod proxy_restore;
pub use proxy_restore::{
    proxy_endpoint_ready, proxy_host_is_loopback, proxy_restore_decision, retire_proxy_snapshot,
    ProxyRestoreDecision,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StackPhase {
    #[default]
    Uninitialized,
    Stopped,
    StartingClient,
    PreparingRuntime,
    ValidatingConfig,
    StartingCore,
    CheckingReadiness,
    Running,
    Paused,
    Degraded,
    Stopping,
    Recovering,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ComponentPhase {
    #[default]
    Unknown,
    Checking,
    Stopped,
    Starting,
    Running,
    Degraded,
    Unavailable,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentStatus {
    pub phase: ComponentPhase,
    pub message: Option<String>,
    pub since: Timestamp,
}

impl ComponentStatus {
    #[must_use]
    pub fn new(phase: ComponentPhase, message: Option<String>) -> Self {
        Self {
            phase,
            message,
            since: Timestamp::now(),
        }
    }
}

impl Default for ComponentStatus {
    fn default() -> Self {
        Self::new(
            ComponentPhase::Checking,
            Some("Inspecting current status".into()),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProviderSummary {
    pub ready: u32,
    pub total: u32,
    pub rules_loaded: u64,
    pub last_refresh: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    #[default]
    ExternalHiddify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    HiddifyNotFound,
    HiddifyPortBusy,
    HiddifyEgressUnavailable,
    ConfigInvalid,
    HelperUnavailable,
    HelperUnauthorized,
    MihomoNotFound,
    MihomoStartFailed,
    ControllerTimeout,
    ControllerUnauthorized,
    ProviderNotReady,
    TunCleanupFailed,
    RouteTestFailed,
    UpdateSignatureInvalid,
    OperationInProgress,
    OperationTimeout,
    OperationCancelled,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "value", rename_all = "snake_case")]
pub enum Remediation {
    Retry,
    OpenSettings,
    InstallHelper,
    ChooseHiddifyExecutable,
    InstallDependency,
    RunDiagnostics,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppError {
    pub code: ErrorCode,
    pub message_key: String,
    pub retryable: bool,
    pub remediation: Option<Remediation>,
    pub technical_details: Option<String>,
    pub correlation_id: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleBusy {
    Connecting,
    Disconnecting,
    Pausing,
    Resuming,
    Reconciling,
    ApplyingRules,
}

impl LifecycleBusy {
    const fn as_kind(self) -> OperationKind {
        match self {
            Self::Reconciling => OperationKind::Reconcile,
            Self::Connecting => OperationKind::Start,
            Self::Disconnecting => OperationKind::Stop,
            Self::Pausing => OperationKind::Pause,
            Self::Resuming => OperationKind::Resume,
            Self::ApplyingRules => OperationKind::ApplyRules,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationStage {
    Preparing,
    StartingClient,
    PreparingRuntime,
    ValidatingConfig,
    StartingCore,
    CheckingReadiness,
    StoppingCore,
    StoppingProxy,
    CleaningUp,
    Recovering,
}

impl OperationStage {
    const fn from_phase(phase: StackPhase) -> Option<Self> {
        match phase {
            StackPhase::StartingClient => Some(Self::StartingClient),
            StackPhase::PreparingRuntime => Some(Self::PreparingRuntime),
            StackPhase::ValidatingConfig => Some(Self::ValidatingConfig),
            StackPhase::StartingCore => Some(Self::StartingCore),
            StackPhase::CheckingReadiness => Some(Self::CheckingReadiness),
            StackPhase::Recovering => Some(Self::Recovering),
            StackPhase::Uninitialized
            | StackPhase::Stopped
            | StackPhase::Running
            | StackPhase::Paused
            | StackPhase::Degraded
            | StackPhase::Stopping
            | StackPhase::Error => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationClient {
    pub preset: PresetId,
    pub client_id: ClientId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientComponentStatus {
    pub id: ClientId,
    pub preset: PresetId,
    pub enabled: bool,
    pub status: ComponentStatus,
    /// Public exit IP measured by the egress probe, when known.
    #[serde(default)]
    pub exit_ip: Option<String>,
}

/// What Mihomo's live `MATCH` rule is doing, compared with the saved default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRoute {
    /// Proxy name from `GET /rules`, when the controller answered.
    pub match_proxy: Option<String>,
    /// Set when `match_proxy` is `client-<uuid>`.
    #[serde(default)]
    pub match_client_id: Option<ClientId>,
    /// False only when a live proxy was read and it is not the saved default.
    pub matches_saved_default: bool,
}

impl LiveRoute {
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            match_proxy: None,
            match_client_id: None,
            matches_saved_default: true,
        }
    }

    #[must_use]
    pub fn observe(expected: &str, observed: Option<String>) -> Self {
        let Some(proxy) = observed else {
            return Self::unknown();
        };
        let match_client_id = proxy
            .strip_prefix("client-")
            .and_then(|raw| ClientId::parse(raw).ok());
        Self {
            matches_saved_default: proxy == expected,
            match_proxy: Some(proxy),
            match_client_id,
        }
    }
}

impl Default for LiveRoute {
    fn default() -> Self {
        Self::unknown()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackSnapshot {
    pub revision: u64,
    pub phase: StackPhase,
    #[serde(default)]
    pub busy: Option<LifecycleBusy>,
    #[serde(default)]
    pub operation_stage: Option<OperationStage>,
    #[serde(default)]
    pub operation_client: Option<OperationClient>,
    pub operation_id: Option<Uuid>,
    pub helper: ComponentStatus,
    #[serde(default)]
    pub helper_version: Option<String>,
    #[serde(default)]
    pub clients: Vec<ClientComponentStatus>,
    pub mihomo: ComponentStatus,
    pub tun: ComponentStatus,
    pub dns: ComponentStatus,
    pub providers: ProviderSummary,
    pub exit_ip: Option<String>,
    #[serde(default)]
    pub live_route: LiveRoute,
    pub backend: BackendKind,
    pub last_error: Option<AppError>,
    pub updated_at: Timestamp,
}

impl Default for StackSnapshot {
    fn default() -> Self {
        Self {
            revision: 0,
            phase: StackPhase::Uninitialized,
            busy: None,
            operation_stage: None,
            operation_client: None,
            operation_id: None,
            helper: ComponentStatus::default(),
            helper_version: None,
            clients: Vec::new(),
            mihomo: ComponentStatus::default(),
            tun: ComponentStatus::default(),
            dns: ComponentStatus::default(),
            providers: ProviderSummary::default(),
            exit_ip: None,
            live_route: LiveRoute::unknown(),
            backend: BackendKind::default(),
            last_error: None,
            updated_at: Timestamp::now(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationAccepted {
    pub operation_id: Uuid,
    pub already_complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeGeneration {
    pub generation_id: Uuid,
    pub config_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HelperStatus {
    pub available: bool,
    pub authorized: bool,
    pub version: Option<String>,
    /// TUN name the helper was installed with, when it reports one.
    pub tun_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessStatus {
    pub running: bool,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TunStatus {
    pub active: bool,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CleanupReport {
    pub process_stopped: bool,
    pub tun_removed: bool,
    pub dns_restored: bool,
    pub routes_removed: u32,
    pub warnings: Vec<String>,
}

impl CleanupReport {
    #[must_use]
    pub fn clean(&self) -> bool {
        self.process_stopped && self.tun_removed && self.dns_restored && self.warnings.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReadinessReport {
    pub controller_ready: bool,
    pub egress_ready: bool,
    pub providers: ProviderSummary,
    pub exit_ip: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuntimeHealth {
    pub helper: ComponentStatus,
    pub helper_version: Option<String>,
    pub clients: Vec<ClientComponentStatus>,
    pub mihomo: ComponentStatus,
    pub tun: ComponentStatus,
    pub dns: ComponentStatus,
    pub providers: ProviderSummary,
    pub live_route: LiveRoute,
}

impl ReadinessReport {
    #[must_use]
    pub fn ready(&self) -> bool {
        self.controller_ready
            && self.egress_ready
            && self.providers.total > 0
            && self.providers.ready == self.providers.total
    }
}

#[derive(Debug, Error, Clone)]
pub enum CoreError {
    #[error("helper is unavailable")]
    HelperUnavailable,
    #[error("helper rejected the current user")]
    HelperUnauthorized,
    #[error("Hiddify executable was not found")]
    HiddifyNotFound,
    #[error("Hiddify egress did not become ready")]
    HiddifyEgressUnavailable,
    #[error("runtime configuration is invalid: {0}")]
    ConfigInvalid(String),
    #[error("Mihomo executable was not found")]
    MihomoNotFound,
    #[error("Mihomo failed to start: {0}")]
    MihomoStartFailed(String),
    #[error("Mihomo controller readiness timed out")]
    ControllerTimeout,
    #[error("Mihomo controller rejected the secret")]
    ControllerUnauthorized,
    #[error("rule providers are not ready")]
    ProviderNotReady,
    #[error("owned TUN or route state could not be cleaned: {0}")]
    TunCleanupFailed(String),
    #[error("operation was cancelled")]
    Cancelled,
    #[error("another connection operation is already in progress")]
    OperationInProgress,
    #[error("operation timed out")]
    OperationTimeout,
    #[error("operation queue is unavailable")]
    QueueUnavailable,
    #[error("platform operation failed: {0}")]
    Platform(String),
}

impl CoreError {
    #[must_use]
    pub fn to_app_error(&self, correlation_id: Uuid) -> AppError {
        let (code, key, retryable, remediation) = match self {
            Self::HelperUnavailable => (
                ErrorCode::HelperUnavailable,
                "errors.helperUnavailable",
                true,
                Some(Remediation::InstallHelper),
            ),
            Self::HelperUnauthorized => (
                ErrorCode::HelperUnauthorized,
                "errors.helperUnauthorized",
                false,
                Some(Remediation::InstallHelper),
            ),
            Self::HiddifyNotFound => (
                ErrorCode::HiddifyNotFound,
                "errors.hiddifyNotFound",
                false,
                Some(Remediation::InstallDependency),
            ),
            Self::HiddifyEgressUnavailable => (
                ErrorCode::HiddifyEgressUnavailable,
                "errors.hiddifyEgressUnavailable",
                true,
                Some(Remediation::RunDiagnostics),
            ),
            Self::ConfigInvalid(_) => (
                ErrorCode::ConfigInvalid,
                "errors.configInvalid",
                false,
                Some(Remediation::OpenSettings),
            ),
            Self::MihomoNotFound => (
                ErrorCode::MihomoNotFound,
                "errors.mihomoNotFound",
                false,
                Some(Remediation::InstallDependency),
            ),
            Self::MihomoStartFailed(_) => (
                ErrorCode::MihomoStartFailed,
                "errors.mihomoStartFailed",
                true,
                Some(Remediation::RunDiagnostics),
            ),
            Self::ControllerTimeout => (
                ErrorCode::ControllerTimeout,
                "errors.controllerTimeout",
                true,
                Some(Remediation::Retry),
            ),
            Self::ControllerUnauthorized => (
                ErrorCode::ControllerUnauthorized,
                "errors.controllerUnauthorized",
                true,
                Some(Remediation::Retry),
            ),
            Self::ProviderNotReady => (
                ErrorCode::ProviderNotReady,
                "errors.providerNotReady",
                true,
                Some(Remediation::Retry),
            ),
            Self::TunCleanupFailed(_) => (
                ErrorCode::TunCleanupFailed,
                "errors.tunCleanupFailed",
                true,
                Some(Remediation::RunDiagnostics),
            ),
            Self::Cancelled => (
                ErrorCode::OperationCancelled,
                "errors.operationCancelled",
                true,
                Some(Remediation::Retry),
            ),
            Self::OperationInProgress => (
                ErrorCode::OperationInProgress,
                "errors.operationInProgress",
                true,
                Some(Remediation::Retry),
            ),
            Self::OperationTimeout => (
                ErrorCode::OperationTimeout,
                "errors.operationTimeout",
                true,
                Some(Remediation::Retry),
            ),
            Self::QueueUnavailable => diagnostic_parts("errors.internal"),
            Self::Platform(_) => diagnostic_parts("errors.platform"),
        };
        AppError {
            code,
            message_key: key.into(),
            retryable,
            remediation,
            technical_details: Some(self.to_string()),
            correlation_id,
        }
    }
}

fn diagnostic_parts(key: &'static str) -> (ErrorCode, &'static str, bool, Option<Remediation>) {
    (
        ErrorCode::Internal,
        key,
        true,
        Some(Remediation::RunDiagnostics),
    )
}

#[async_trait]
pub trait PlatformBackend: Send + Sync + 'static {
    async fn runtime_health(&self) -> RuntimeHealth;
    /// Lightweight status for the connect/resume progress poll.
    ///
    /// The full health check talks to the helper and the Mihomo controller.
    /// Doing that every few hundred milliseconds queues behind `StartMihomo`
    /// and steals the controller while rule providers are still loading.
    async fn connect_progress_health(&self) -> RuntimeHealth {
        self.runtime_health().await
    }
    /// Drops cached egress probes so the next Connect verifies them again.
    ///
    /// Pause keeps the cache: Resume should not repeat a probe that already
    /// succeeded while the client port is still open.
    async fn forget_client_egress(&self) {}
    async fn helper_status(&self) -> Result<HelperStatus, CoreError>;
    async fn ensure_hiddify(&self, cancel: CancellationToken) -> Result<(), CoreError>;
    async fn ensure_clients(&self, cancel: CancellationToken) -> Result<(), CoreError> {
        self.ensure_hiddify(cancel).await
    }
    /// Re-attaches optional egress clients that came alive after the stack
    /// started (e.g. the operator connected Happ minutes after Connect failed
    /// its one-shot probe). Returns `true` when at least one egress was
    /// verified and its handle added, so the engine can regenerate the live
    /// Mihomo config so recovered clients replace the stub group.
    async fn recover_clients(&self) -> Result<bool, CoreError> {
        Ok(false)
    }
    /// Overrides `StartSideTunnel` timeout for the next connect or retry attempt.
    async fn set_side_tunnel_connect_timeout(&self, _seconds: Option<u64>) {}
    /// Starts enabled side tunnels that failed during connect, using the
    /// override from [`Self::set_side_tunnel_connect_timeout`].
    async fn retry_failed_side_tunnels(
        &self,
        _cancel: CancellationToken,
    ) -> Result<bool, CoreError> {
        Ok(false)
    }
    /// Starts one enabled side-tunnel client while the stack is already up.
    async fn connect_side_tunnel(
        &self,
        _client_id: ClientId,
        _cancel: CancellationToken,
    ) -> Result<(), CoreError> {
        Err(CoreError::Platform(
            "this platform cannot start a side tunnel on its own".into(),
        ))
    }
    /// Stops one side-tunnel process without tearing down Mihomo.
    async fn disconnect_side_tunnel(&self, _client_id: ClientId) -> Result<(), CoreError> {
        Err(CoreError::Platform(
            "this platform cannot stop a side tunnel on its own".into(),
        ))
    }
    /// One end-to-end egress probe of the default-route local proxy.
    ///
    /// `None` when the default route is DIRECT, a side tunnel, or has no
    /// local endpoint. The engine turns a persistent `Err` into a visible
    /// Degraded phase so "everything green but nothing works" gets a
    /// user-facing explanation (ADR 0078).
    async fn probe_primary_egress(&self) -> Option<Result<(), String>> {
        None
    }
    async fn prepare_runtime(&self) -> Result<RuntimeGeneration, CoreError>;
    async fn validate_runtime(&self, generation: &RuntimeGeneration) -> Result<(), CoreError>;
    async fn start_core(&self, generation: &RuntimeGeneration) -> Result<(), CoreError>;
    /// Publishes a new generation into the running Mihomo workdir and reloads
    /// it without killing the process. `rebind_host` is a pin that should
    /// reconnect immediately; it must not be logged.
    async fn reload_core(
        &self,
        generation: &RuntimeGeneration,
        rebind_host: Option<String>,
    ) -> Result<(), CoreError>;
    /// The config file the running Mihomo process loaded, with its secret removed.
    async fn running_config_text(&self) -> Result<String, CoreError> {
        Err(CoreError::Platform(
            "the running Mihomo config is not available".into(),
        ))
    }
    async fn stop_core(&self) -> Result<(), CoreError>;
    async fn stop_user_proxy(&self) -> Result<(), CoreError> {
        Ok(())
    }
    /// Captures the user's proxy before any client is launched or reconfigured.
    async fn capture_system_proxy(&self) -> Result<(), CoreError> {
        Ok(())
    }
    /// Clears the desktop system proxy when it points at Hiddify.
    ///
    /// Returns `true` when a Hiddify proxy was found and cleared. A system
    /// proxy at Hiddify sends browser traffic straight into the tunnel over
    /// loopback, bypassing the TUN split routing, so DIRECT domains break.
    async fn clear_hiddify_system_proxy(&self) -> Result<bool, CoreError>;
    async fn restore_hiddify_system_proxy(&self) -> Result<(), CoreError>;
    async fn core_process(&self) -> Result<ProcessStatus, CoreError>;
    async fn tun_status(&self) -> Result<TunStatus, CoreError>;
    async fn check_readiness(
        &self,
        cancel: CancellationToken,
    ) -> Result<ReadinessReport, CoreError>;
    async fn cleanup_owned_state(&self) -> Result<CleanupReport, CoreError>;
    async fn verify_not_intercepting(&self) -> Result<(), CoreError> {
        let (process, tun) = tokio::try_join!(self.core_process(), self.tun_status())?;
        if process.running || tun.active {
            warn!(
                event = "network.cleanup_verification_failed",
                section = "engine",
                initiator = "cleanup_verification",
                cause = "owned_capture_remaining",
                trace_route = "engine->platform_backend->verify_not_intercepting",
                process_running = process.running,
                tun_active = tun.active,
                "owned process or tunnel remains after cleanup"
            );
            return Err(CoreError::TunCleanupFailed(
                "owned process or TUN is still active after cleanup".into(),
            ));
        }
        info!(
            event = "network.cleanup_verified",
            section = "engine",
            initiator = "cleanup_verification",
            cause = "owned_capture_absent",
            trace_route = "engine->platform_backend->verify_not_intercepting",
            "verified the owned core and tunnel are stopped before proxy handoff"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum OperationKind {
    Reconcile,
    Start,
    Stop,
    Pause,
    Resume,
    ApplyRules,
}

impl OperationKind {
    const fn busy(self) -> LifecycleBusy {
        match self {
            Self::Reconcile => LifecycleBusy::Reconciling,
            Self::Start => LifecycleBusy::Connecting,
            Self::Stop => LifecycleBusy::Disconnecting,
            Self::Pause => LifecycleBusy::Pausing,
            Self::Resume => LifecycleBusy::Resuming,
            Self::ApplyRules => LifecycleBusy::ApplyingRules,
        }
    }

    const fn initial_stage(self) -> OperationStage {
        match self {
            Self::Reconcile => OperationStage::Recovering,
            Self::Start | Self::Resume | Self::ApplyRules => OperationStage::Preparing,
            Self::Stop | Self::Pause => OperationStage::StoppingCore,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct OperationTimeouts {
    start: Duration,
    stop: Duration,
}

impl Default for OperationTimeouts {
    fn default() -> Self {
        Self {
            start: Duration::from_secs(120),
            stop: Duration::from_secs(45),
        }
    }
}

#[derive(Debug, Clone)]
struct OperationRecord {
    cancel: CancellationToken,
}

#[derive(Debug)]
struct WorkItem {
    id: Uuid,
    kind: OperationKind,
    cancel: CancellationToken,
}

pub struct Engine<B: PlatformBackend> {
    backend: Arc<B>,
    snapshots: watch::Sender<StackSnapshot>,
    queue: mpsc::Sender<WorkItem>,
    operations: Mutex<HashMap<Uuid, OperationRecord>>,
    pending: Mutex<HashMap<OperationKind, Uuid>>,
    timeouts: OperationTimeouts,
    /// A client recovered but the live routing refresh has not landed yet;
    /// the next health tick retries `apply_user_rules` until it succeeds.
    route_refresh_pending: AtomicBool,
    /// How many times this process has re-applied routing because live `MATCH`
    /// disagreed with the saved default. Stops after three attempts.
    match_reconcile_attempts: AtomicUsize,
    /// Consecutive failed end-to-end probes of the default-route egress.
    primary_egress_failures: AtomicUsize,
    /// The Degraded phase was set by the egress watchdog (not an operation),
    /// so a later successful probe may restore Running.
    probe_degraded: AtomicBool,
    /// Connect-time override for side-tunnel start (progressive 15/30/60s UX).
    side_tunnel_connect_timeout: Mutex<Option<u64>>,
    shutting_down: AtomicBool,
    maintenance: Mutex<()>,
    /// One live apply at a time. Two at once overwrite each other's prepared
    /// generation, and the loser reverts the user's change.
    live_apply: Mutex<()>,
}

/// Health ticks run every ~10s; three consecutive egress failures (~30s)
/// separate a real outage from one slow probe before the UI goes Degraded.
const PRIMARY_EGRESS_FAILURE_THRESHOLD: usize = 3;

impl<B: PlatformBackend> std::fmt::Debug for Engine<B> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Engine")
            .field("snapshot", &*self.snapshots.borrow())
            .finish_non_exhaustive()
    }
}

impl<B: PlatformBackend> Engine<B> {
    /// Creates an engine and schedules its worker on `runtime`.
    ///
    /// Passing the runtime explicitly allows GUI setup code to construct the
    /// engine outside an entered Tokio context without panicking.
    #[must_use]
    pub fn new(backend: Arc<B>, runtime: &tokio::runtime::Handle) -> Arc<Self> {
        Self::construct(backend, runtime, OperationTimeouts::default())
    }

    fn construct(
        backend: Arc<B>,
        runtime: &tokio::runtime::Handle,
        timeouts: OperationTimeouts,
    ) -> Arc<Self> {
        let (queue, receiver) = mpsc::channel(16);
        let (snapshots, _) = watch::channel(StackSnapshot::default());
        let engine = Arc::new(Self {
            backend,
            snapshots,
            queue,
            operations: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            timeouts,
            route_refresh_pending: AtomicBool::new(false),
            match_reconcile_attempts: AtomicUsize::new(0),
            primary_egress_failures: AtomicUsize::new(0),
            probe_degraded: AtomicBool::new(false),
            side_tunnel_connect_timeout: Mutex::new(None),
            shutting_down: AtomicBool::new(false),
            maintenance: Mutex::new(()),
            live_apply: Mutex::new(()),
        });
        runtime.spawn(Self::worker(Arc::clone(&engine), receiver));
        engine
    }

    #[cfg(test)]
    #[must_use]
    pub fn new_with_timeouts(
        backend: Arc<B>,
        runtime: &tokio::runtime::Handle,
        start: Duration,
        stop: Duration,
    ) -> Arc<Self> {
        Self::construct(backend, runtime, OperationTimeouts { start, stop })
    }

    #[must_use]
    pub fn snapshot(&self) -> StackSnapshot {
        self.snapshots.borrow().clone()
    }

    /// The config the running Mihomo process loaded, with the controller secret removed.
    ///
    /// # Errors
    ///
    /// Returns an error when no generation is running or the file cannot be read.
    pub async fn running_config_text(&self) -> Result<String, CoreError> {
        self.backend.running_config_text().await
    }

    pub fn subscribe(&self) -> watch::Receiver<StackSnapshot> {
        self.snapshots.subscribe()
    }

    pub async fn refresh_health(&self) {
        debug!(
            event = "health.refresh_started",
            section = "runtime_health",
            initiator = "engine",
            cause = "scheduled_or_requested",
            trace_route = "engine->platform_backend->runtime_health",
            "runtime health refresh started"
        );
        let health = self.backend.runtime_health().await;
        self.update(|snapshot| apply_health(snapshot, health));
        // Hiddify re-asserts the desktop system proxy whenever it reconnects.
        // While the stack is up that proxy bypasses the TUN split routing and
        // silently breaks DIRECT domains, so keep enforcing its removal and
        // leave an evidence trail when it happens.
        if matches!(
            self.snapshot().phase,
            StackPhase::Running | StackPhase::Degraded
        ) {
            match self.backend.clear_hiddify_system_proxy().await {
                Ok(true) => warn!(
                    event = "system_proxy.hijack_cleared",
                    section = "system_proxy",
                    initiator = "engine",
                    cause = "hiddify_reasserted_system_proxy",
                    trace_route = "engine->platform_backend->clear_hiddify_system_proxy",
                    "system proxy pointed at Hiddify while running; cleared it so DIRECT domains keep working"
                ),
                Ok(false) => {}
                Err(cause) => info!(
                    event = "system_proxy.enforce_failed",
                    section = "system_proxy",
                    initiator = "engine",
                    cause = %cause,
                    trace_route = "engine->platform_backend->clear_hiddify_system_proxy",
                    "could not verify the desktop system proxy during health refresh"
                ),
            }
        }
        debug!(
            event = "health.refresh_completed",
            section = "runtime_health",
            initiator = "engine",
            cause = "none",
            trace_route = "engine->platform_backend->runtime_health",
            "runtime health refresh completed"
        );
    }

    /// Re-checks optional egress clients while the stack is live and
    /// hot-applies routing when one of them recovered (ADR 0076).
    ///
    /// Connect probes a local proxy such as Happ exactly once; when the
    /// operator connects that client minutes later its pinned domains keep
    /// the client group (ADR 0082) but still need a live SOCKS bind. This runs on
    /// the periodic health tick, so a recovered client rejoins routing without
    /// restarting the stack. A failed apply is retried on the next tick.
    pub async fn recover_clients(&self) {
        let _maintenance = self.maintenance.lock().await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let snapshot = self.snapshot();
        if !matches!(snapshot.phase, StackPhase::Running | StackPhase::Degraded) {
            // Stop/start rebuilds every handle, so a leftover pending refresh
            // or watchdog streak from a previous run must not fire after the
            // next connect.
            self.route_refresh_pending.store(false, Ordering::SeqCst);
            self.primary_egress_failures.store(0, Ordering::SeqCst);
            self.probe_degraded.store(false, Ordering::SeqCst);
            return;
        }
        if snapshot.busy.is_some() {
            return;
        }
        self.watch_primary_egress().await;
        match self.backend.recover_clients().await {
            Ok(true) => {
                info!(
                    event = "client.recovered",
                    section = "clients",
                    initiator = "engine",
                    cause = "client_egress_changed",
                    trace_route = "engine->platform_backend->recover_clients",
                    "the live client egresses changed; refreshing live routing"
                );
                self.route_refresh_pending.store(true, Ordering::SeqCst);
            }
            Ok(false) => {}
            Err(cause) => info!(
                event = "client.recover_failed",
                section = "clients",
                initiator = "engine",
                cause = %cause,
                trace_route = "engine->platform_backend->recover_clients",
                "optional client recovery check failed; retrying on the next health tick"
            ),
        }
        let live = self.snapshot().live_route;
        let mismatched = live.match_proxy.is_some() && !live.matches_saved_default;
        if mismatched && self.snapshot().busy.is_none() {
            let attempt = self.match_reconcile_attempts.fetch_add(1, Ordering::SeqCst);
            if attempt < 3 {
                info!(
                    event = "mihomo.match_reconcile",
                    section = "rules",
                    initiator = "engine",
                    cause = "live_match_disagrees",
                    trace_route = "engine->apply_user_rules",
                    match_proxy = live.match_proxy.as_deref().unwrap_or("missing"),
                    "saved default and the live MATCH rule disagree; reloading Mihomo"
                );
                self.route_refresh_pending.store(true, Ordering::SeqCst);
            }
        } else if !mismatched {
            self.match_reconcile_attempts.store(0, Ordering::SeqCst);
        }
        if !self.route_refresh_pending.load(Ordering::SeqCst) {
            return;
        }
        match self.apply_user_rules().await {
            Ok(()) => {
                self.route_refresh_pending.store(false, Ordering::SeqCst);
                info!(
                    event = "client.recovery_applied",
                    section = "clients",
                    initiator = "engine",
                    cause = "apply_rules_succeeded",
                    trace_route = "engine->apply_user_rules->recover_clients",
                    "live routing now includes the recovered client"
                );
            }
            Err(cause) => warn!(
                event = "client.recovery_apply_failed",
                section = "clients",
                initiator = "engine",
                cause = %cause,
                trace_route = "engine->apply_user_rules->recover_clients",
                "could not refresh live routing after client recovery; retrying on the next health tick"
            ),
        }
    }

    /// End-to-end watchdog for the default-route egress (ADR 0078).
    ///
    /// Component checks are TCP-listening only, so a proxy whose upstream
    /// died still shows green while every MATCH connection blackholes. Three
    /// consecutive failed egress probes flip the stack to Degraded with a
    /// retryable error the UI can explain; one successful probe restores
    /// Running. Routing is never changed here — a false Degraded must not be
    /// able to cut a working connection.
    async fn watch_primary_egress(&self) {
        match self.backend.probe_primary_egress().await {
            Some(Err(cause)) => {
                let failures = self.primary_egress_failures.fetch_add(1, Ordering::SeqCst) + 1;
                warn!(
                    event = "primary_egress.probe_failed",
                    section = "runtime_health",
                    initiator = "engine",
                    cause = cause.as_str(),
                    consecutive_failures = failures,
                    trace_route = "engine->platform_backend->probe_primary_egress",
                    "the default-route egress did not answer"
                );
                if failures >= PRIMARY_EGRESS_FAILURE_THRESHOLD
                    && self.snapshot().phase == StackPhase::Running
                {
                    self.probe_degraded.store(true, Ordering::SeqCst);
                    let error = CoreError::HiddifyEgressUnavailable.to_app_error(Uuid::new_v4());
                    self.update(move |snapshot| {
                        snapshot.phase = StackPhase::Degraded;
                        snapshot.last_error = Some(error);
                    });
                    warn!(
                        event = "stack.degraded_by_watchdog",
                        section = "runtime_health",
                        initiator = "engine",
                        cause = "primary_egress_unreachable",
                        trace_route = "engine->watch_primary_egress->degraded",
                        "stack marked Degraded: the primary client is open but its egress is dead"
                    );
                }
            }
            Some(Ok(())) => {
                self.primary_egress_failures.store(0, Ordering::SeqCst);
                if self.probe_degraded.swap(false, Ordering::SeqCst)
                    && self.snapshot().phase == StackPhase::Degraded
                {
                    self.update(|snapshot| {
                        snapshot.phase = StackPhase::Running;
                        snapshot.last_error = None;
                    });
                    info!(
                        event = "stack.recovered_by_watchdog",
                        section = "runtime_health",
                        initiator = "engine",
                        cause = "primary_egress_reachable",
                        trace_route = "engine->watch_primary_egress->recovered",
                        "primary egress answers again; stack restored to Running"
                    );
                }
            }
            None => {
                self.primary_egress_failures.store(0, Ordering::SeqCst);
                self.probe_degraded.store(false, Ordering::SeqCst);
            }
        }
    }

    /// Queues startup reconciliation of helper and network state.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::QueueUnavailable`] when the operation worker is no
    /// longer available.
    pub async fn reconcile_startup(&self) -> Result<OperationAccepted, CoreError> {
        self.accept(OperationKind::Reconcile).await
    }

    /// Queues a stack start, or reports success when already running.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::QueueUnavailable`] when the operation worker is no
    /// longer available.
    pub async fn start_stack(
        &self,
        side_tunnel_timeout_seconds: Option<u64>,
    ) -> Result<OperationAccepted, CoreError> {
        *self.side_tunnel_connect_timeout.lock().await = side_tunnel_timeout_seconds;
        if self.snapshot().busy.is_some() && self.snapshot().busy != Some(LifecycleBusy::Connecting)
        {
            return Err(CoreError::OperationInProgress);
        }
        if self.snapshot().phase == StackPhase::Running {
            self.release_if_idle(OperationKind::Start).await;
            return Ok(OperationAccepted {
                operation_id: Uuid::new_v4(),
                already_complete: true,
            });
        }
        self.accept(OperationKind::Start).await
    }

    /// Retries enabled side tunnels that failed during connect while the stack
    /// stays up. Uses `timeout_seconds` for the helper `StartSideTunnel` budget.
    ///
    /// # Errors
    ///
    /// Returns an error when the stack is not live, another operation is
    /// reserved, or the platform retry fails.
    pub async fn retry_side_tunnels(&self, timeout_seconds: u64) -> Result<bool, CoreError> {
        let _maintenance = self.maintenance.lock().await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(CoreError::OperationInProgress);
        }
        if !matches!(
            self.snapshot().phase,
            StackPhase::Running | StackPhase::Degraded
        ) {
            return Err(CoreError::Platform(
                "side tunnel retry requires an active stack".into(),
            ));
        }
        if self.snapshot().busy.is_some() {
            return Err(CoreError::OperationInProgress);
        }
        self.backend
            .set_side_tunnel_connect_timeout(Some(timeout_seconds))
            .await;
        // Install the OpenVPN process bypass before the helper spawns it.
        // Otherwise the new process is captured by the live TUN and never
        // reaches the server whose DNS name was filtered.
        if let Err(cause) = self.apply_user_rules().await {
            warn!(
                event = "side_tunnel.pre_bypass_failed",
                section = "clients",
                initiator = "retry_side_tunnels",
                cause = %cause,
                trace_route = "engine->retry_side_tunnels->apply_user_rules",
                "side tunnel retry continued without refreshing the process bypass"
            );
        }
        let cancel = CancellationToken::new();
        let recovered = self.backend.retry_failed_side_tunnels(cancel).await;
        self.backend.set_side_tunnel_connect_timeout(None).await;
        let recovered = recovered?;
        if recovered {
            self.apply_user_rules().await?;
        }
        let health = self.backend.runtime_health().await;
        self.update(|snapshot| {
            snapshot.clients = health.clients;
        });
        Ok(recovered)
    }

    /// Starts one client while the stack is already running.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] when the stack is stopped, and
    /// [`CoreError::OperationInProgress`] when another lifecycle action holds
    /// the lock. A side-tunnel start failure is returned as-is.
    pub async fn connect_client(
        &self,
        client_id: ClientId,
        timeout_seconds: u64,
    ) -> Result<(), CoreError> {
        let _maintenance = self.maintenance.lock().await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(CoreError::OperationInProgress);
        }
        if !matches!(
            self.snapshot().phase,
            StackPhase::Running | StackPhase::Degraded
        ) {
            return Err(CoreError::Platform(
                "connect the stack before starting a client".into(),
            ));
        }
        if self.snapshot().busy.is_some() {
            return Err(CoreError::OperationInProgress);
        }
        self.backend
            .set_side_tunnel_connect_timeout(Some(timeout_seconds))
            .await;
        if let Err(cause) = self.apply_user_rules().await {
            warn!(
                event = "side_tunnel.pre_bypass_failed",
                section = "clients",
                initiator = "connect_client",
                cause = %cause,
                trace_route = "engine->connect_client->apply_user_rules",
                "client connect continued without refreshing the process bypass"
            );
        }
        let cancel = CancellationToken::new();
        let result = self.backend.connect_side_tunnel(client_id, cancel).await;
        self.backend.set_side_tunnel_connect_timeout(None).await;
        result?;
        self.apply_user_rules().await?;
        let health = self.backend.runtime_health().await;
        self.update(|snapshot| {
            snapshot.clients = health.clients;
        });
        Ok(())
    }

    /// Stops one side tunnel without stopping Mihomo.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::OperationInProgress`] when another lifecycle action
    /// holds the lock, and [`CoreError::Platform`] when the client is a local
    /// proxy that stops only with the stack.
    pub async fn disconnect_client(&self, client_id: ClientId) -> Result<(), CoreError> {
        let _maintenance = self.maintenance.lock().await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(CoreError::OperationInProgress);
        }
        if self.snapshot().busy.is_some() {
            return Err(CoreError::OperationInProgress);
        }
        self.backend.disconnect_side_tunnel(client_id).await?;
        if matches!(
            self.snapshot().phase,
            StackPhase::Running | StackPhase::Degraded
        ) {
            if let Err(cause) = self.apply_user_rules().await {
                warn!(
                    event = "side_tunnel.post_disconnect_reload_failed",
                    section = "clients",
                    initiator = "disconnect_client",
                    cause = %cause,
                    trace_route = "engine->disconnect_client->apply_user_rules",
                    "side tunnel stopped but the live rules were not reloaded"
                );
            }
        }
        let health = self.backend.runtime_health().await;
        self.update(|snapshot| {
            snapshot.clients = health.clients;
        });
        Ok(())
    }

    /// Cancels an in-progress start and queues a stack stop.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::QueueUnavailable`] when the operation worker is no
    /// longer available.
    pub async fn stop_stack(&self) -> Result<OperationAccepted, CoreError> {
        if self.snapshot().busy.is_some()
            && self.snapshot().busy != Some(LifecycleBusy::Disconnecting)
        {
            return Err(CoreError::OperationInProgress);
        }
        if self.snapshot().phase == StackPhase::Stopped && self.operations.lock().await.is_empty() {
            return Ok(OperationAccepted {
                operation_id: Uuid::new_v4(),
                already_complete: true,
            });
        }
        self.accept(OperationKind::Stop).await
    }

    /// Detaches owned TUN, routes, and DNS while leaving Hiddify running.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::QueueUnavailable`] when the operation worker is no
    /// longer available.
    pub async fn pause_stack(&self) -> Result<OperationAccepted, CoreError> {
        if self.snapshot().busy.is_some() && self.snapshot().busy != Some(LifecycleBusy::Pausing) {
            return Err(CoreError::OperationInProgress);
        }
        if matches!(
            self.snapshot().phase,
            StackPhase::Paused | StackPhase::Stopped | StackPhase::Uninitialized
        ) && self.operations.lock().await.is_empty()
        {
            return Ok(OperationAccepted {
                operation_id: Uuid::new_v4(),
                already_complete: true,
            });
        }
        self.accept(OperationKind::Pause).await
    }

    /// Rebuilds owned routing from the paused state.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::QueueUnavailable`] when the operation worker is no
    /// longer available.
    pub async fn resume_stack(&self) -> Result<OperationAccepted, CoreError> {
        if self.snapshot().busy.is_some() && self.snapshot().busy != Some(LifecycleBusy::Resuming) {
            return Err(CoreError::OperationInProgress);
        }
        if self.snapshot().phase == StackPhase::Running {
            return Ok(OperationAccepted {
                operation_id: Uuid::new_v4(),
                already_complete: true,
            });
        }
        if self.snapshot().phase != StackPhase::Paused {
            return Ok(OperationAccepted {
                operation_id: Uuid::new_v4(),
                already_complete: true,
            });
        }
        self.accept(OperationKind::Resume).await
    }

    /// Regenerates and reloads Mihomo rule providers while the stack is live.
    ///
    /// Stopped or paused stacks only need the persisted document; the next
    /// start consumes that revision. A conflicting lifecycle lock is retryable.
    /// The running Mihomo process stays up; only the moved pin is rebound.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::OperationInProgress`] when Connect/Disconnect/Pause
    /// is reserved, or a platform/readiness error when the live reload fails.
    pub async fn apply_user_rules(&self) -> Result<(), CoreError> {
        self.apply_user_rules_with_rebind(None).await
    }

    /// Same as [`Self::apply_user_rules`], then closes live connections for
    /// `rebind_host` so that name reconnects on the new outbound.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::OperationInProgress`] when Connect/Disconnect/Pause
    /// is reserved, or a platform/readiness error when the live reload fails.
    pub async fn apply_user_rules_with_rebind(
        &self,
        rebind_host: Option<String>,
    ) -> Result<(), CoreError> {
        let _live_apply = self.live_apply.lock().await;
        // Checked after the wait: the stack can stop meanwhile, and a reload
        // of a stopped stack would start it again.
        if !matches!(
            self.snapshot().phase,
            StackPhase::Running | StackPhase::Degraded
        ) {
            return Ok(());
        }
        self.reserve_lifecycle(LifecycleBusy::ApplyingRules).await?;
        let cancel = CancellationToken::new();
        // The live apply re-stages the generation and re-validates with the
        // Mihomo binary (itself up to 10s); a shorter budget made every pin
        // move time out and silently revert the document.
        let result = tokio::time::timeout(
            Duration::from_secs(30),
            self.run_apply_rules(&cancel, rebind_host),
        )
        .await
        .unwrap_or(Err(CoreError::OperationTimeout));
        self.release_lifecycle(LifecycleBusy::ApplyingRules).await;
        result
    }

    async fn run_apply_rules(
        &self,
        cancel: &CancellationToken,
        rebind_host: Option<String>,
    ) -> Result<(), CoreError> {
        // A local proxy may have been optional when the stack started with a
        // DIRECT default. If the user now selects that client as the default,
        // recover it before generating Mihomo config so the new MATCH route
        // uses a live handle instead of a stale fail-closed stub.
        if self.backend.recover_clients().await? {
            info!(
                event = "client.apply_recovery_succeeded",
                section = "clients",
                initiator = "engine",
                cause = "default_route_apply",
                trace_route = "engine->apply_user_rules->recover_clients",
                "recovered a local-proxy egress before applying live routing"
            );
        }
        info!(
            event = "rules.apply_started",
            section = "rules",
            initiator = "engine",
            cause = "user_pin",
            trace_route = "tauri_command->engine->apply_user_rules",
            "applying persisted pins to the live runtime generation"
        );
        let generation = self.backend.prepare_runtime().await?;
        check_cancelled(cancel)?;
        self.backend.validate_runtime(&generation).await?;
        check_cancelled(cancel)?;
        self.backend.reload_core(&generation, rebind_host).await?;
        check_cancelled(cancel)?;
        let readiness = self.backend.check_readiness(cancel.clone()).await?;
        if !readiness.controller_ready {
            return Err(CoreError::ControllerTimeout);
        }
        if readiness.providers.total == 0 || readiness.providers.ready != readiness.providers.total
        {
            return Err(CoreError::ProviderNotReady);
        }
        self.update(|snapshot| {
            snapshot.providers = readiness.providers;
        });
        info!(
            event = "rules.apply_succeeded",
            section = "rules",
            initiator = "engine",
            cause = "providers_ready",
            trace_route = "engine->apply_user_rules->readiness",
            "live rule providers are ready"
        );
        Ok(())
    }

    /// Reserves the shared lifecycle lock before a long prepare step.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::OperationInProgress`] when another connection
    /// operation is already reserved or queued.
    pub async fn reserve_lifecycle(&self, busy: LifecycleBusy) -> Result<(), CoreError> {
        self.reserve(busy.as_kind()).await
    }

    /// Clears a reservation that never reached the worker queue.
    pub async fn release_lifecycle(&self, busy: LifecycleBusy) {
        self.release_if_idle(busy.as_kind()).await;
    }

    /// Queues a stop followed by a start.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::QueueUnavailable`] when either operation cannot be
    /// queued.
    pub async fn restart_stack(&self) -> Result<(OperationAccepted, OperationAccepted), CoreError> {
        let stop = self.stop_stack().await?;
        let start = self.accept(OperationKind::Start).await?;
        Ok((stop, start))
    }

    pub async fn cancel_operation(&self, operation_id: Uuid) -> bool {
        let operations = self.operations.lock().await;
        if let Some(operation) = operations.get(&operation_id) {
            operation.cancel.cancel();
            true
        } else {
            false
        }
    }

    /// Cancels pending work and restores owned networking before process exit.
    ///
    /// # Errors
    /// Returns the cleanup error, or a timeout if another action cannot drain.
    pub async fn shutdown(&self) -> Result<(), CoreError> {
        self.shutting_down.store(true, Ordering::SeqCst);
        let result = tokio::time::timeout(self.timeouts.start + self.timeouts.stop, async {
            // A reservation that passed the shutdown check must publish busy
            // before we decide the worker has drained.
            drop(self.pending.lock().await);
            let _maintenance = self.maintenance.lock().await;
            loop {
                for operation in self.operations.lock().await.values() {
                    operation.cancel.cancel();
                }
                if self.snapshot().busy.is_none() && self.operations.lock().await.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            // An unused install without a helper does not own the user's proxy.
            let snapshot = self.snapshot();
            if matches!(
                snapshot.phase,
                StackPhase::Stopped | StackPhase::Uninitialized
            ) && snapshot.mihomo.phase != ComponentPhase::Running
                && snapshot.tun.phase != ComponentPhase::Running
            {
                info!(
                    event = "network.released_client_preserved",
                    section = "lifecycle",
                    initiator = "shutdown",
                    cause = "stack_already_detached",
                    trace_route = "shutdown->preserve_completed_handoff",
                    "leaving a previously returned proxy client alone during Quit"
                );
                return self.backend.restore_hiddify_system_proxy().await;
            }
            self.run_stop(Uuid::new_v4()).await
        })
        .await
        .unwrap_or(Err(CoreError::OperationTimeout));
        if let Err(ref cause) = result {
            self.update(|snapshot| {
                snapshot.phase = StackPhase::Error;
                snapshot.last_error = Some(cause.to_app_error(Uuid::new_v4()));
                snapshot.operation_id = None;
            });
            self.shutting_down.store(false, Ordering::SeqCst);
        }
        result
    }

    /// Rebuilds owned routing after sleep or persistent local runtime failure.
    /// Keeps the user's paused/stopped intent and uses the lifecycle lock.
    ///
    /// # Errors
    /// Returns a lifecycle conflict, readiness failure, or cleanup error.
    pub async fn recover_network(&self) -> Result<(), CoreError> {
        let _maintenance = self.maintenance.lock().await;
        if !matches!(
            self.snapshot().phase,
            StackPhase::Running | StackPhase::Degraded
        ) {
            return Ok(());
        }
        self.reserve_lifecycle(LifecycleBusy::Resuming).await?;
        let trace_id = Uuid::new_v4();
        info!(event = "network.recovery_started", section = "lifecycle", initiator = "health_loop",
            cause = "resume_or_runtime_failure", trace_route = "health_loop->engine->pause->resume",
            %trace_id, "rebuilding owned networking");
        let work = async {
            self.run_pause(trace_id).await?;
            self.backend.forget_client_egress().await;
            self.run_resume(trace_id, &CancellationToken::new()).await
        };
        let result = tokio::time::timeout(self.timeouts.start + self.timeouts.stop, work)
            .await
            .unwrap_or(Err(CoreError::OperationTimeout));
        if let Err(ref cause) = result {
            warn!(event = "network.recovery_failed", section = "lifecycle", initiator = "health_loop",
                %cause, trace_route = "health_loop->engine->cleanup", %trace_id,
                "network recovery failed; restoring ordinary networking");
            let cleanup = tokio::time::timeout(self.timeouts.stop, self.run_pause(trace_id)).await;
            if !matches!(cleanup, Ok(Ok(()))) {
                self.update(|snapshot| snapshot.phase = StackPhase::Error);
                error!(event = "network.recovery_cleanup_failed", section = "lifecycle",
                    initiator = "health_loop", cause = "cleanup_failed_or_timed_out",
                    trace_route = "health_loop->engine->cleanup", %trace_id,
                    "network cleanup needs operator attention");
            }
            self.update(|snapshot| snapshot.last_error = Some(cause.to_app_error(trace_id)));
        } else {
            info!(event = "network.recovery_completed", section = "lifecycle", initiator = "health_loop",
                cause = "ready", trace_route = "health_loop->engine->readiness", %trace_id,
                "owned networking recovered");
        }
        self.update(|snapshot| snapshot.operation_id = None);
        self.release_lifecycle(LifecycleBusy::Resuming).await;
        result
    }

    async fn reserve(&self, kind: OperationKind) -> Result<(), CoreError> {
        let pending = self.pending.lock().await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(CoreError::OperationInProgress);
        }
        if let Some(operation_id) = pending.get(&kind) {
            info!(
                event = "operation.deduplicated",
                section = "engine",
                initiator = "operation_queue",
                cause = "matching_operation_pending",
                trace_route = "caller->engine->reserve",
                operation_id = %operation_id,
                kind = ?kind,
                "existing operation reservation reused"
            );
            return Ok(());
        }
        if !pending.is_empty() {
            return Err(CoreError::OperationInProgress);
        }
        let current = self.snapshot().busy;
        if let Some(busy) = current {
            if busy != kind.busy() {
                return Err(CoreError::OperationInProgress);
            }
            return Ok(());
        }
        self.update(|snapshot| {
            snapshot.busy = Some(kind.busy());
            snapshot.operation_stage = Some(kind.initial_stage());
        });
        drop(pending);
        info!(
            event = "operation.reserved",
            section = "engine",
            initiator = "operation_queue",
            cause = "accepted",
            trace_route = "caller->engine->reserve",
            kind = ?kind,
            busy = ?kind.busy(),
            "lifecycle lock reserved"
        );
        Ok(())
    }

    async fn release_if_idle(&self, kind: OperationKind) {
        if !self.pending.lock().await.is_empty() {
            return;
        }
        self.update(|snapshot| {
            if snapshot.busy == Some(kind.busy()) && snapshot.operation_id.is_none() {
                snapshot.busy = None;
                snapshot.operation_stage = None;
            }
        });
    }

    fn timeout_for(&self, kind: OperationKind) -> Duration {
        match kind {
            OperationKind::Stop | OperationKind::Pause => self.timeouts.stop,
            OperationKind::Reconcile | OperationKind::Start | OperationKind::Resume => {
                self.timeouts.start
            }
            OperationKind::ApplyRules => Duration::from_secs(5),
        }
    }

    async fn execute_item(&self, item: &WorkItem) -> Result<(), CoreError> {
        let work = async {
            match item.kind {
                OperationKind::Reconcile => self.run_reconcile(item.id, &item.cancel).await,
                OperationKind::Start => self.run_start(item.id, &item.cancel).await,
                OperationKind::Stop => self.run_stop(item.id).await,
                OperationKind::Pause => self.run_pause(item.id).await,
                OperationKind::Resume => self.run_resume(item.id, &item.cancel).await,
                OperationKind::ApplyRules => self.run_apply_rules(&item.cancel, None).await,
            }
        };
        if let Ok(result) = tokio::time::timeout(self.timeout_for(item.kind), work).await {
            result
        } else {
            item.cancel.cancel();
            warn!(
                event = "operation.timed_out",
                section = "engine",
                initiator = "operation_worker",
                cause = "timeout",
                trace_id = %item.id,
                trace_route = "operation_queue->worker->timeout",
                operation_id = %item.id,
                kind = ?item.kind,
                "operation exceeded its time budget"
            );
            self.clean_up_after_timeout(item).await
        }
    }

    /// The timed-out work was dropped wherever it happened to be, so nothing
    /// rolled it back. A half-started tunnel left behind captures all traffic
    /// with no working way out (ADR 0141).
    async fn clean_up_after_timeout(&self, item: &WorkItem) -> Result<(), CoreError> {
        let rollback = async {
            match item.kind {
                OperationKind::Start => self.rollback(item.id).await,
                OperationKind::Resume => {
                    self.rollback_pause(item.id).await?;
                    self.set_paused(self.backend.runtime_health().await);
                    Ok(())
                }
                OperationKind::Reconcile
                | OperationKind::Stop
                | OperationKind::Pause
                | OperationKind::ApplyRules => Ok(()),
            }
        };
        let cleaned = tokio::time::timeout(self.timeouts.stop, rollback)
            .await
            .unwrap_or(Err(CoreError::OperationTimeout));
        match cleaned {
            Ok(()) => {
                info!(
                    event = "operation.timeout_cleaned",
                    section = "engine",
                    initiator = "operation_worker",
                    cause = "timeout",
                    trace_id = %item.id,
                    trace_route = "operation_queue->worker->timeout->rollback",
                    kind = ?item.kind,
                    "released owned networking after the timeout"
                );
                Err(CoreError::OperationTimeout)
            }
            Err(cause) => {
                error!(
                    event = "operation.timeout_cleanup_failed",
                    section = "engine",
                    initiator = "operation_worker",
                    cause = %cause,
                    trace_id = %item.id,
                    trace_route = "operation_queue->worker->timeout->rollback",
                    kind = ?item.kind,
                    "owned networking could not be released after the timeout"
                );
                Err(CoreError::TunCleanupFailed(format!(
                    "operation timed out; rollback failed ({cause})"
                )))
            }
        }
    }

    async fn accept(&self, kind: OperationKind) -> Result<OperationAccepted, CoreError> {
        self.reserve(kind).await?;
        let mut pending = self.pending.lock().await;
        if let Some(operation_id) = pending.get(&kind) {
            info!(
                event = "operation.deduplicated",
                section = "engine",
                initiator = "operation_queue",
                cause = "matching_operation_pending",
                trace_route = "caller->engine->operation_queue",
                operation_id = %operation_id,
                kind = ?kind,
                "existing operation returned"
            );
            return Ok(OperationAccepted {
                operation_id: *operation_id,
                already_complete: false,
            });
        }
        let operation_id = Uuid::new_v4();
        let cancel = CancellationToken::new();
        self.operations.lock().await.insert(
            operation_id,
            OperationRecord {
                cancel: cancel.clone(),
            },
        );
        pending.insert(kind, operation_id);
        if self
            .queue
            .send(WorkItem {
                id: operation_id,
                kind,
                cancel,
            })
            .await
            .is_err()
        {
            pending.remove(&kind);
            self.operations.lock().await.remove(&operation_id);
            error!(
                event = "operation.queue_failed",
                section = "engine",
                initiator = "operation_queue",
                cause = "worker_channel_closed",
                trace_route = "caller->engine->operation_queue",
                operation_id = %operation_id,
                kind = ?kind,
                "operation could not be queued"
            );
            return Err(CoreError::QueueUnavailable);
        }
        info!(
            event = "operation.queued",
            section = "engine",
            initiator = "operation_queue",
            cause = "accepted",
            trace_route = "caller->engine->operation_queue->worker",
            operation_id = %operation_id,
            kind = ?kind,
            "operation queued"
        );
        Ok(OperationAccepted {
            operation_id,
            already_complete: false,
        })
    }

    async fn worker(engine: Arc<Self>, mut receiver: mpsc::Receiver<WorkItem>) {
        while let Some(item) = receiver.recv().await {
            info!(
                event = "operation.started",
                section = "engine",
                initiator = "operation_worker",
                cause = "dequeued",
                trace_id = %item.id,
                trace_route = "operation_queue->worker->platform_backend",
                operation_id = %item.id,
                kind = ?item.kind,
                "operation started"
            );
            let result = engine.execute_item(&item).await;
            if let Err(error) = result {
                if !matches!(error, CoreError::Cancelled) {
                    error!(
                        event = "operation.failed",
                        section = "engine",
                        initiator = "operation_worker",
                        cause = %error,
                        trace_id = %item.id,
                        trace_route = "operation_queue->worker->platform_backend",
                        operation_id = %item.id,
                        kind = ?item.kind,
                        "operation failed"
                    );
                    let keep_paused = item.kind == OperationKind::Resume
                        && engine.snapshot().phase == StackPhase::Paused;
                    let health = engine.backend.runtime_health().await;
                    let detail = error.to_string();
                    engine.update(|snapshot| {
                        apply_health(snapshot, health);
                        if keep_paused {
                            snapshot.phase = StackPhase::Paused;
                        } else {
                            snapshot.phase = StackPhase::Error;
                        }
                        snapshot.last_error = Some(error.to_app_error(item.id));
                        explain_failed_component(&mut snapshot.mihomo, &detail);
                        explain_failed_component(&mut snapshot.tun, &detail);
                    });
                }
            }
            engine.update(|snapshot| {
                snapshot.operation_id = None;
                snapshot.busy = None;
                snapshot.operation_stage = None;
            });
            engine.operations.lock().await.remove(&item.id);
            engine.pending.lock().await.remove(&item.kind);
            info!(
                event = "operation.finished",
                section = "engine",
                initiator = "operation_worker",
                cause = "worker_complete",
                trace_id = %item.id,
                trace_route = "operation_queue->worker->snapshot",
                operation_id = %item.id,
                kind = ?item.kind,
                "operation finished"
            );
        }
    }

    async fn run_reconcile(
        &self,
        operation_id: Uuid,
        cancel: &CancellationToken,
    ) -> Result<(), CoreError> {
        self.transition(StackPhase::Recovering, operation_id);
        check_cancelled(cancel)?;
        let health = self.backend.runtime_health().await;
        let helper_ready = health.helper.phase == ComponentPhase::Running;
        self.update(|snapshot| apply_health(snapshot, health));
        if helper_ready {
            let process = self.backend.core_process().await?;
            let tun = self.backend.tun_status().await?;
            if process.running || tun.active {
                warn!(
                    event = "startup.owned_state_found",
                    section = "startup_reconciliation",
                    initiator = "engine",
                    cause = "previous_session_state_remains",
                    trace_id = %operation_id,
                    trace_route = "startup->engine->platform_backend->cleanup",
                    "found owned runtime state during startup reconciliation"
                );
            }
            // DNS recovery can remain after the process and TUN are gone
            // (including a helper restart). Cleanup is idempotent and must not
            // depend on a live controller to discover this persisted state.
            let report = self.backend.cleanup_owned_state().await?;
            if !report.clean() {
                return Err(CoreError::TunCleanupFailed(report.warnings.join("; ")));
            }
            self.backend.verify_not_intercepting().await?;
            self.backend.restore_hiddify_system_proxy().await?;
        }
        let health = self.backend.runtime_health().await;
        self.set_stopped(health);
        Ok(())
    }

    async fn run_start(
        &self,
        operation_id: Uuid,
        cancel: &CancellationToken,
    ) -> Result<(), CoreError> {
        if self.snapshot().phase == StackPhase::Running {
            return Ok(());
        }
        let mut core_started = false;
        let result = self
            .start_steps(operation_id, cancel, &mut core_started)
            .await;
        if let Err(error) = result {
            if core_started || matches!(error, CoreError::Cancelled) {
                if let Err(rollback_error) = self.rollback(operation_id).await {
                    return Err(CoreError::TunCleanupFailed(format!(
                        "start failed ({error}); rollback failed ({rollback_error})"
                    )));
                }
            }
            if matches!(error, CoreError::Cancelled) {
                let health = self.backend.runtime_health().await;
                self.set_stopped(health);
            }
            return Err(error);
        }
        Ok(())
    }

    async fn start_enabled_clients(
        &self,
        operation_id: Uuid,
        cancel: &CancellationToken,
    ) -> Result<(), CoreError> {
        self.announce(StackPhase::StartingClient, operation_id)
            .await;
        self.update(|snapshot| {
            snapshot.operation_client =
                snapshot
                    .clients
                    .iter()
                    .find(|client| client.enabled)
                    .map(|client| OperationClient {
                        preset: client.preset,
                        client_id: client.id,
                    });
            for client in &mut snapshot.clients {
                if client.enabled {
                    client.status = ComponentStatus::new(ComponentPhase::Starting, None);
                }
            }
        });
        let connect_timeout = self.side_tunnel_connect_timeout.lock().await.take();
        self.backend
            .set_side_tunnel_connect_timeout(connect_timeout)
            .await;
        let mut ensure = Box::pin(self.backend.ensure_clients(cancel.clone()));
        let mut poll = tokio::time::interval(Duration::from_millis(1000));
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                result = ensure.as_mut() => {
                    self.backend.set_side_tunnel_connect_timeout(None).await;
                    result?;
                    break;
                }
                () = cancel.cancelled() => {
                    self.backend.set_side_tunnel_connect_timeout(None).await;
                    return Err(CoreError::Cancelled);
                }
                _ = poll.tick() => {
                    self.publish_connect_client_health().await;
                }
            }
        }
        check_cancelled(cancel)?;
        self.publish_connect_client_health().await;
        Ok(())
    }

    async fn start_steps(
        &self,
        operation_id: Uuid,
        cancel: &CancellationToken,
        core_started: &mut bool,
    ) -> Result<(), CoreError> {
        self.update(|snapshot| {
            snapshot.helper = ComponentStatus::new(
                ComponentPhase::Checking,
                Some("Checking helper service".into()),
            );
        });
        let helper = self.backend.helper_status().await?;
        if !helper.available {
            return Err(CoreError::HelperUnavailable);
        }
        if !helper.authorized {
            return Err(CoreError::HelperUnauthorized);
        }
        self.update(|snapshot| {
            snapshot.helper = ComponentStatus::new(
                ComponentPhase::Running,
                helper.version.map(|version| format!("Helper {version}")),
            );
        });

        self.backend.capture_system_proxy().await?;
        self.start_enabled_clients(operation_id, cancel).await?;

        self.announce(StackPhase::PreparingRuntime, operation_id)
            .await;
        // The heavy stages must react to Cancel immediately, not only at the
        // next between-step checkpoint: validation alone can hold the token
        // hostage for up to 10 seconds.
        let generation = tokio::select! {
            () = cancel.cancelled() => return Err(CoreError::Cancelled),
            generation = self.backend.prepare_runtime() => generation?,
        };
        check_cancelled(cancel)?;

        self.announce(StackPhase::ValidatingConfig, operation_id)
            .await;
        tokio::select! {
            () = cancel.cancelled() => return Err(CoreError::Cancelled),
            validated = self.backend.validate_runtime(&generation) => validated?,
        }
        check_cancelled(cancel)?;

        self.announce(StackPhase::StartingCore, operation_id).await;
        self.update(|snapshot| {
            snapshot.mihomo = ComponentStatus::new(ComponentPhase::Starting, None);
            snapshot.tun = ComponentStatus::new(ComponentPhase::Starting, None);
            snapshot.dns = ComponentStatus::new(ComponentPhase::Starting, None);
        });
        // A failed or timed-out reply does not prove the helper did nothing,
        // so a start attempt is rolled back like a started core.
        *core_started = true;
        self.backend.start_core(&generation).await?;
        self.publish_connect_core_health().await;
        check_cancelled(cancel)?;

        self.announce(StackPhase::CheckingReadiness, operation_id)
            .await;
        let readiness = self.wait_for_readiness_with_health(cancel.clone()).await?;
        if !readiness.controller_ready {
            return Err(CoreError::ControllerTimeout);
        }
        if !readiness.egress_ready {
            return Err(CoreError::HiddifyEgressUnavailable);
        }
        if readiness.providers.total == 0 || readiness.providers.ready != readiness.providers.total
        {
            return Err(CoreError::ProviderNotReady);
        }
        let tun = self.confirm_core_and_tun(cancel).await?;
        // Hiddify sets the desktop system proxy to itself when it starts.
        // While the stack runs, that proxy short-circuits browsers straight
        // into the tunnel over loopback (TUN never sees the traffic), so
        // DIRECT domains break. Clear it once the stack is up; the health
        // refresh keeps enforcing it afterwards.
        match self.backend.clear_hiddify_system_proxy().await {
            Ok(true) => info!(
                event = "system_proxy.cleared_on_start",
                section = "system_proxy",
                initiator = "start_steps",
                cause = "hiddify_endpoint",
                trace_id = %operation_id,
                trace_route = "engine_operation->platform_backend->clear_hiddify_system_proxy",
                "cleared a Hiddify system proxy so browsers use the TUN split routing"
            ),
            Ok(false) => {}
            Err(cause) => warn!(
                event = "operation.start_clear_proxy_failed",
                section = "engine",
                initiator = "start_steps",
                cause = %cause,
                trace_id = %operation_id,
                trace_route = "engine_operation->platform_backend->clear_hiddify_system_proxy",
                "start continued after system proxy clear failure"
            ),
        }
        self.update(|snapshot| {
            snapshot.phase = StackPhase::Running;
            snapshot.operation_id = Some(operation_id);
            snapshot.mihomo = ComponentStatus::new(ComponentPhase::Running, None);
            snapshot.tun = ComponentStatus::new(ComponentPhase::Running, tun.name);
            snapshot.dns = ComponentStatus::new(ComponentPhase::Running, None);
            snapshot.providers = readiness.providers;
            snapshot.exit_ip = readiness.exit_ip;
            snapshot.last_error = None;
        });
        Ok(())
    }

    async fn wait_for_readiness_with_health(
        &self,
        cancel: CancellationToken,
    ) -> Result<ReadinessReport, CoreError> {
        let mut check = Box::pin(self.backend.check_readiness(cancel.clone()));
        let mut poll = tokio::time::interval(Duration::from_millis(1000));
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                result = check.as_mut() => return result,
                () = cancel.cancelled() => return Err(CoreError::Cancelled),
                _ = poll.tick() => {
                    self.publish_connect_core_health().await;
                }
            }
        }
    }

    async fn publish_connect_client_health(&self) {
        let health = self.backend.connect_progress_health().await;
        self.update(|snapshot| {
            snapshot.helper = health.helper;
            snapshot.helper_version = health.helper_version;
            snapshot.clients = merge_clients_during_connect(&snapshot.clients, &health.clients);
        });
        tokio::task::yield_now().await;
    }

    async fn publish_connect_core_health(&self) {
        let health = self.backend.connect_progress_health().await;
        self.update(|snapshot| {
            apply_core_health_during_connect(snapshot, health);
        });
        tokio::task::yield_now().await;
    }

    async fn confirm_core_and_tun(
        &self,
        cancel: &CancellationToken,
    ) -> Result<TunStatus, CoreError> {
        const BUDGET: Duration = Duration::from_secs(5);
        const INTERVAL: Duration = Duration::from_millis(200);
        let deadline = tokio::time::Instant::now() + BUDGET;
        loop {
            check_cancelled(cancel)?;
            self.publish_connect_core_health().await;
            let process = self.backend.core_process().await?;
            let tun = self.backend.tun_status().await?;
            if process.running && tun.active {
                return Ok(tun);
            }
            if tokio::time::Instant::now() >= deadline {
                error!(
                    event = "mihomo.tun_or_process_missing",
                    section = "engine",
                    initiator = "operation_worker",
                    cause = "readiness_postcondition",
                    process_running = process.running,
                    tun_active = tun.active,
                    trace_route = "operation_queue->worker->platform_backend",
                    "Mihomo process or TUN was not active after readiness"
                );
                return Err(CoreError::MihomoStartFailed(core_tun_missing_message(
                    &process, &tun,
                )));
            }
            tokio::select! {
                () = cancel.cancelled() => return Err(CoreError::Cancelled),
                () = tokio::time::sleep(INTERVAL) => {}
            }
        }
    }

    async fn rollback(&self, operation_id: Uuid) -> Result<(), CoreError> {
        self.transition(StackPhase::Recovering, operation_id);
        if let Err(cause) = self.backend.stop_core().await {
            warn!(
                event = "operation.rollback_stop_failed",
                section = "engine",
                initiator = "rollback",
                cause = %cause,
                trace_id = %operation_id,
                trace_route = "engine_operation->rollback->platform_backend",
                "rollback continued after the core stop step failed"
            );
        }
        let report = self.backend.cleanup_owned_state().await?;
        let tun = self.backend.tun_status().await?;
        if tun.active || !report.clean() {
            return Err(CoreError::TunCleanupFailed(format!(
                "cleanup warnings: {}",
                report.warnings.join("; ")
            )));
        }
        self.backend.verify_not_intercepting().await?;
        self.backend.restore_hiddify_system_proxy().await?;
        Ok(())
    }

    async fn run_stop(&self, operation_id: Uuid) -> Result<(), CoreError> {
        if self.snapshot().phase == StackPhase::Stopped {
            self.backend.verify_not_intercepting().await?;
            self.backend.restore_hiddify_system_proxy().await?;
            info!(event = "network.released_client_preserved", section = "lifecycle",
                initiator = "run_stop", cause = "stack_already_detached", trace_id = %operation_id,
                trace_route = "stop->verify_detached->preserve_completed_handoff",
                "repeated Stop preserved the completed user proxy handoff");
            self.set_stopped(self.backend.runtime_health().await);
            return Ok(());
        }
        self.announce(StackPhase::Stopping, operation_id).await;
        self.announce_stage(OperationStage::StoppingCore).await;
        if let Err(cause) = self.backend.stop_core().await {
            warn!(
                event = "operation.stop_core_failed",
                section = "engine",
                initiator = "run_stop",
                cause = %cause,
                trace_id = %operation_id,
                trace_route = "engine_operation->platform_backend->stop_core",
                "stop continued after core stop failure"
            );
        }
        self.announce_stage(OperationStage::StoppingProxy).await;
        // A proxy-tool failure must not skip TUN and DNS cleanup. Leaving the
        // capture in place is what makes the network unusable until the next
        // Connect (ADR 0120).
        let proxy_stop = self.backend.stop_user_proxy().await;
        if let Err(ref cause) = proxy_stop {
            warn!(
                event = "operation.stop_proxy_failed",
                section = "engine",
                initiator = "run_stop",
                cause = %cause,
                trace_id = %operation_id,
                trace_route = "engine_operation->platform_backend->stop_user_proxy",
                "stop continued after the local proxy client could not be stopped"
            );
        }
        let proxy_clear = self.backend.clear_hiddify_system_proxy().await;
        if let Err(ref cause) = proxy_clear {
            warn!(
                event = "operation.stop_clear_proxy_failed",
                section = "engine",
                initiator = "run_stop",
                cause = %cause,
                trace_id = %operation_id,
                trace_route = "engine_operation->platform_backend->clear_hiddify_system_proxy",
                "stop continued after the system proxy could not be cleared"
            );
        }
        self.announce_stage(OperationStage::CleaningUp).await;
        let report = self.backend.cleanup_owned_state().await?;
        let tun = self.backend.tun_status().await?;
        if tun.active || !report.clean() {
            return Err(CoreError::TunCleanupFailed(format!(
                "TUN active: {}; warnings: {}",
                tun.active,
                report.warnings.join("; ")
            )));
        }
        self.backend.forget_client_egress().await;
        self.backend.verify_not_intercepting().await?;
        self.backend.restore_hiddify_system_proxy().await?;
        proxy_stop?;
        proxy_clear?;
        let health = self.backend.runtime_health().await;
        self.set_stopped(health);
        Ok(())
    }

    async fn run_pause(&self, operation_id: Uuid) -> Result<(), CoreError> {
        self.announce(StackPhase::Stopping, operation_id).await;
        self.announce_stage(OperationStage::StoppingCore).await;
        if let Err(cause) = self.backend.stop_core().await {
            warn!(
                event = "operation.pause_stop_core_failed",
                section = "engine",
                initiator = "run_pause",
                cause = %cause,
                trace_id = %operation_id,
                trace_route = "engine_operation->platform_backend->stop_core",
                "pause continued after core stop failure"
            );
        }
        let proxy_clear = self.backend.clear_hiddify_system_proxy().await;
        if let Err(ref cause) = proxy_clear {
            warn!(
                event = "operation.pause_clear_proxy_failed",
                section = "engine",
                initiator = "run_pause",
                cause = %cause,
                trace_id = %operation_id,
                trace_route = "engine_operation->platform_backend->clear_hiddify_system_proxy",
                "pause continued after system proxy clear failure"
            );
        }
        self.announce_stage(OperationStage::CleaningUp).await;
        let report = self.backend.cleanup_owned_state().await?;
        let tun = self.backend.tun_status().await?;
        if tun.active || !report.clean() {
            return Err(CoreError::TunCleanupFailed(format!(
                "TUN active: {}; warnings: {}",
                tun.active,
                report.warnings.join("; ")
            )));
        }
        self.backend.verify_not_intercepting().await?;
        self.backend.restore_hiddify_system_proxy().await?;
        proxy_clear?;
        let health = self.backend.runtime_health().await;
        self.set_paused(health);
        Ok(())
    }

    async fn run_resume(
        &self,
        operation_id: Uuid,
        cancel: &CancellationToken,
    ) -> Result<(), CoreError> {
        if self.snapshot().phase == StackPhase::Running {
            return Ok(());
        }
        let mut core_started = false;
        let result = self
            .start_steps(operation_id, cancel, &mut core_started)
            .await;
        if let Err(error) = result {
            if core_started || matches!(error, CoreError::Cancelled) {
                if let Err(rollback_error) = self.rollback_pause(operation_id).await {
                    return Err(CoreError::TunCleanupFailed(format!(
                        "resume failed ({error}); rollback failed ({rollback_error})"
                    )));
                }
            }
            let health = self.backend.runtime_health().await;
            self.set_paused(health);
            return Err(error);
        }
        // Deliberately no restore_hiddify_system_proxy here: the snapshot is
        // only ever a Hiddify endpoint, and re-pointing the system proxy at
        // Hiddify while the TUN runs bypasses the split routing (the bug that
        // broke DIRECT domains after every Pause -> Resume).
        Ok(())
    }

    async fn rollback_pause(&self, operation_id: Uuid) -> Result<(), CoreError> {
        self.transition(StackPhase::Recovering, operation_id);
        if let Err(cause) = self.backend.stop_core().await {
            warn!(
                event = "operation.rollback_stop_failed",
                section = "engine",
                initiator = "rollback_pause",
                cause = %cause,
                trace_id = %operation_id,
                trace_route = "engine_operation->rollback_pause->platform_backend",
                "pause rollback continued after core stop failure"
            );
        }
        let report = self.backend.cleanup_owned_state().await?;
        let tun = self.backend.tun_status().await?;
        if tun.active || !report.clean() {
            return Err(CoreError::TunCleanupFailed(format!(
                "cleanup warnings: {}",
                report.warnings.join("; ")
            )));
        }
        self.backend.verify_not_intercepting().await?;
        self.backend.restore_hiddify_system_proxy().await?;
        Ok(())
    }

    fn transition(&self, phase: StackPhase, operation_id: Uuid) {
        self.update(|snapshot| {
            snapshot.phase = phase;
            snapshot.operation_id = Some(operation_id);
            if let Some(stage) = OperationStage::from_phase(phase) {
                snapshot.operation_stage = Some(stage);
            }
        });
    }

    fn set_operation_stage(&self, stage: OperationStage) {
        self.update(|snapshot| snapshot.operation_stage = Some(stage));
    }

    async fn announce(&self, phase: StackPhase, operation_id: Uuid) {
        self.transition(phase, operation_id);
        tokio::task::yield_now().await;
    }

    async fn announce_stage(&self, stage: OperationStage) {
        self.set_operation_stage(stage);
        tokio::task::yield_now().await;
    }

    fn set_paused(&self, health: RuntimeHealth) {
        self.update(|snapshot| {
            apply_health(snapshot, health);
            snapshot.phase = StackPhase::Paused;
            snapshot.operation_id = None;
            snapshot.operation_stage = None;
            snapshot.exit_ip = None;
            snapshot.mihomo = ComponentStatus::new(ComponentPhase::Stopped, None);
            snapshot.tun = ComponentStatus::new(ComponentPhase::Stopped, None);
            snapshot.dns = ComponentStatus::new(ComponentPhase::Stopped, None);
            snapshot.providers = ProviderSummary::default();
            snapshot.last_error = None;
        });
    }

    fn set_stopped(&self, health: RuntimeHealth) {
        self.update(|snapshot| {
            apply_health(snapshot, health);
            snapshot.phase = StackPhase::Stopped;
            snapshot.operation_id = None;
            snapshot.operation_stage = None;
            snapshot.exit_ip = None;
            snapshot.last_error = None;
        });
    }

    fn update(&self, update: impl FnOnce(&mut StackSnapshot)) {
        let mut snapshot = self.snapshots.borrow().clone();
        update(&mut snapshot);
        snapshot.revision = snapshot.revision.saturating_add(1);
        snapshot.updated_at = Timestamp::now();
        self.snapshots.send_replace(snapshot);
    }

    /// Waits for an idle `desired` phase, a completed error, or a timeout.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the stack enters its error phase,
    /// [`CoreError::QueueUnavailable`] if snapshot delivery closes, or
    /// [`CoreError::ControllerTimeout`] when `timeout` elapses.
    pub async fn wait_for_phase(
        &self,
        desired: StackPhase,
        timeout: Duration,
    ) -> Result<StackSnapshot, CoreError> {
        let mut receiver = self.subscribe();
        tokio::time::timeout(timeout, async {
            loop {
                let snapshot = receiver.borrow().clone();
                if snapshot.phase == desired && snapshot.busy.is_none() {
                    return Ok(snapshot);
                }
                // An accepted retry can still display the preceding Error
                // until its queued worker starts. Wait for that retry to finish.
                if snapshot.phase == StackPhase::Error && snapshot.busy.is_none() {
                    return Err(CoreError::Platform(snapshot.last_error.map_or_else(
                        || "unknown error".into(),
                        |error| error.technical_details.unwrap_or(error.message_key),
                    )));
                }
                receiver
                    .changed()
                    .await
                    .map_err(|_| CoreError::QueueUnavailable)?;
            }
        })
        .await
        .map_err(|_| CoreError::ControllerTimeout)?
    }
}

fn explain_failed_component(status: &mut ComponentStatus, detail: &str) {
    if status
        .message
        .as_deref()
        .is_some_and(|message| !message.is_empty())
    {
        return;
    }
    status.phase = ComponentPhase::Error;
    status.message = Some(detail.to_owned());
}

fn apply_health(snapshot: &mut StackSnapshot, health: RuntimeHealth) {
    snapshot.helper = health.helper;
    snapshot.helper_version = health.helper_version;
    snapshot.clients = health.clients;
    snapshot.mihomo = health.mihomo;
    snapshot.tun = health.tun;
    snapshot.dns = health.dns;
    snapshot.providers = health.providers;
    snapshot.live_route = health.live_route;
}

fn merge_clients_during_connect(
    current: &[ClientComponentStatus],
    fresh: &[ClientComponentStatus],
) -> Vec<ClientComponentStatus> {
    fresh
        .iter()
        .map(|fresh_client| {
            let Some(current_client) = current.iter().find(|client| client.id == fresh_client.id)
            else {
                return fresh_client.clone();
            };
            if fresh_client.status.phase == ComponentPhase::Running
                || matches!(
                    fresh_client.status.phase,
                    ComponentPhase::Error | ComponentPhase::Degraded | ComponentPhase::Unavailable
                )
                || (fresh_client.enabled
                    && fresh_client.status.phase == ComponentPhase::Stopped
                    && fresh_client.status.message.is_some())
            {
                return fresh_client.clone();
            }
            if current_client.status.phase == ComponentPhase::Starting
                && fresh_client.status.phase != ComponentPhase::Running
            {
                return current_client.clone();
            }
            fresh_client.clone()
        })
        .collect()
}

fn apply_core_health_during_connect(snapshot: &mut StackSnapshot, health: RuntimeHealth) {
    let mihomo = preserve_starting_component(&snapshot.mihomo, health.mihomo);
    if mihomo.phase == ComponentPhase::Running {
        snapshot.providers = health.providers;
    }
    snapshot.mihomo = mihomo;
    snapshot.tun = preserve_starting_component(&snapshot.tun, health.tun);
    snapshot.dns = preserve_starting_component(&snapshot.dns, health.dns);
}

fn preserve_starting_component(
    current: &ComponentStatus,
    health: ComponentStatus,
) -> ComponentStatus {
    if health.phase == ComponentPhase::Running {
        health
    } else if current.phase == ComponentPhase::Running || current.phase == ComponentPhase::Starting
    {
        current.clone()
    } else {
        health
    }
}

#[must_use]
fn core_tun_missing_message(process: &ProcessStatus, tun: &TunStatus) -> String {
    if process.running {
        format!(
            "TUN {} was not active after the controller was ready",
            tun.name.as_deref().unwrap_or("unknown")
        )
    } else {
        "Mihomo process disappeared during readiness checks".into()
    }
}

fn check_cancelled(cancel: &CancellationToken) -> Result<(), CoreError> {
    if cancel.is_cancelled() {
        Err(CoreError::Cancelled)
    } else {
        Ok(())
    }
}

/// Staged generations the desktop keeps: the newest few cover a reload that
/// reads the just-registered config and a rollback.
pub const STAGED_GENERATIONS_KEPT: usize = 4;

/// Deletes all but the `keep` most recently modified staged generation
/// directories under `root`. Only UUID-named directories are touched, so a
/// misconfigured root never loses unrelated files. The helper copies a
/// generation on register, so a staged copy is never the running one.
///
/// Every failed Live apply staged a new generation, and nothing removed
/// them: a retry loop grew the directory by ~1 MB every 10 seconds.
///
/// # Errors
///
/// Returns the I/O error when `root` cannot be listed. A directory that
/// cannot be removed is skipped and not counted.
pub fn prune_staged_generations(root: &std::path::Path, keep: usize) -> std::io::Result<usize> {
    let mut staged: Vec<(std::time::SystemTime, std::path::PathBuf)> = std::fs::read_dir(root)?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| Uuid::parse_str(name).is_ok())
        })
        .map(|entry| {
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            (modified, entry.path())
        })
        .collect();
    staged.sort_by(|left, right| right.0.cmp(&left.0));
    let mut removed = 0;
    for (_, path) in staged.into_iter().skip(keep) {
        if std::fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod prune_tests {
    use super::prune_staged_generations;

    #[test]
    fn prune_keeps_the_newest_uuid_directories_and_ignores_other_entries() {
        let root = tempfile::tempdir().expect("tempdir");
        let mut ids = Vec::new();
        for _ in 0..6 {
            let id = uuid::Uuid::new_v4().to_string();
            let path = root.path().join(&id);
            std::fs::create_dir(&path).expect("dir");
            std::fs::write(path.join("config.yaml"), b"x").expect("file");
            // Creation order is the mtime order; a short pause keeps it
            // strict on every filesystem (a directory cannot be opened for
            // `set_modified` on Windows).
            std::thread::sleep(std::time::Duration::from_millis(20));
            ids.push(id);
        }
        std::fs::create_dir(root.path().join("not-a-generation")).expect("other");
        std::fs::write(root.path().join("notes.txt"), b"keep").expect("file");
        assert_eq!(prune_staged_generations(root.path(), 4).expect("prune"), 2);
        for (index, id) in ids.iter().enumerate() {
            assert_eq!(root.path().join(id).exists(), index >= 2, "{id}");
        }
        assert!(root.path().join("not-a-generation").exists());
        assert!(root.path().join("notes.txt").exists());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[derive(Debug, Default)]
    struct FakeBackend {
        process: AtomicBool,
        tun: AtomicBool,
        fail_readiness: AtomicBool,
        slow_hiddify: AtomicBool,
        hiddify_missing: AtomicBool,
        helper_missing: AtomicBool,
        recover_ready: AtomicBool,
        apply_requires_recovery: AtomicBool,
        client_egress_ready: AtomicBool,
        /// 0 = no primary to probe, 1 = egress OK, 2 = egress dead.
        primary_probe: AtomicUsize,
        starts: AtomicUsize,
        reloads: AtomicUsize,
        recover_calls: AtomicUsize,
        cleanups: AtomicUsize,
        proxy_stops: AtomicUsize,
        proxy_clears: AtomicUsize,
        proxy_restores: AtomicUsize,
        proxy_captures: AtomicUsize,
        proxy_active: AtomicBool,
        proxy_baseline: AtomicBool,
        proxy_lease: AtomicBool,
        auto_client_sets_proxy: AtomicBool,
        fail_proxy_clear: AtomicBool,
        fail_proxy_stop: AtomicBool,
        fail_proxy_restore: AtomicBool,
        process_survives_cleanup: AtomicBool,
        dns_restore_fails: AtomicBool,
        kill_proxy_after_handoff: AtomicBool,
        proxy_client_alive: AtomicBool,
        hang_readiness: AtomicBool,
        fail_start_reply: AtomicBool,
        slow_reload: AtomicBool,
        reloading: AtomicUsize,
        overlapping_reloads: AtomicUsize,
    }

    #[async_trait]
    impl PlatformBackend for FakeBackend {
        async fn runtime_health(&self) -> RuntimeHealth {
            let helper = if self.helper_missing.load(Ordering::SeqCst) {
                ComponentStatus::new(ComponentPhase::Unavailable, Some("Helper missing".into()))
            } else {
                ComponentStatus::new(ComponentPhase::Running, Some("Helper test".into()))
            };
            let hiddify = if self.hiddify_missing.load(Ordering::SeqCst) {
                ComponentStatus::new(ComponentPhase::Unavailable, Some("Hiddify missing".into()))
            } else if self.slow_hiddify.load(Ordering::SeqCst)
                && !self.client_egress_ready.load(Ordering::SeqCst)
            {
                ComponentStatus::new(ComponentPhase::Stopped, Some("Hiddify starting".into()))
            } else {
                ComponentStatus::new(ComponentPhase::Running, Some("Hiddify ready".into()))
            };
            let running = self.process.load(Ordering::SeqCst);
            let tun = self.tun.load(Ordering::SeqCst);
            RuntimeHealth {
                helper,
                helper_version: None,
                clients: vec![ClientComponentStatus {
                    exit_ip: None,
                    id: ClientId::parse("11111111-1111-1111-1111-111111111111").expect("uuid"),
                    preset: PresetId::Hiddify,
                    enabled: true,
                    status: hiddify,
                }],
                mihomo: ComponentStatus::new(
                    if running {
                        ComponentPhase::Running
                    } else {
                        ComponentPhase::Stopped
                    },
                    None,
                ),
                tun: ComponentStatus::new(
                    if tun {
                        ComponentPhase::Running
                    } else {
                        ComponentPhase::Stopped
                    },
                    Some("test-tun".into()),
                ),
                dns: ComponentStatus::new(
                    if running {
                        ComponentPhase::Running
                    } else {
                        ComponentPhase::Stopped
                    },
                    None,
                ),
                providers: if running {
                    ProviderSummary {
                        ready: 1,
                        total: 1,
                        rules_loaded: 100,
                        last_refresh: Some(Timestamp::now()),
                    }
                } else {
                    ProviderSummary::default()
                },
                live_route: LiveRoute::unknown(),
            }
        }

        async fn helper_status(&self) -> Result<HelperStatus, CoreError> {
            if self.helper_missing.load(Ordering::SeqCst) {
                return Ok(HelperStatus::default());
            }
            Ok(HelperStatus {
                available: true,
                authorized: true,
                version: Some("test".into()),
                tun_name: None,
            })
        }

        async fn ensure_hiddify(&self, cancel: CancellationToken) -> Result<(), CoreError> {
            if self.auto_client_sets_proxy.load(Ordering::SeqCst) {
                self.proxy_active.store(true, Ordering::SeqCst);
            }
            if self.hiddify_missing.load(Ordering::SeqCst) {
                return Err(CoreError::HiddifyNotFound);
            }
            if self.slow_hiddify.load(Ordering::SeqCst) {
                tokio::select! {
                    () = cancel.cancelled() => return Err(CoreError::Cancelled),
                    () = tokio::time::sleep(Duration::from_millis(150)) => {
                        self.client_egress_ready.store(true, Ordering::SeqCst);
                    }
                }
                tokio::select! {
                    () = cancel.cancelled() => return Err(CoreError::Cancelled),
                    () = tokio::time::sleep(Duration::from_millis(350)) => {}
                }
            } else {
                self.client_egress_ready.store(true, Ordering::SeqCst);
            }
            Ok(())
        }

        async fn ensure_clients(&self, cancel: CancellationToken) -> Result<(), CoreError> {
            self.ensure_hiddify(cancel).await
        }

        async fn recover_clients(&self) -> Result<bool, CoreError> {
            self.recover_calls.fetch_add(1, Ordering::SeqCst);
            let recovered = self.recover_ready.swap(false, Ordering::SeqCst);
            if recovered {
                self.apply_requires_recovery.store(false, Ordering::SeqCst);
            }
            Ok(recovered)
        }

        async fn probe_primary_egress(&self) -> Option<Result<(), String>> {
            match self.primary_probe.load(Ordering::SeqCst) {
                1 => Some(Ok(())),
                2 => Some(Err("egress dead".into())),
                _ => None,
            }
        }

        async fn prepare_runtime(&self) -> Result<RuntimeGeneration, CoreError> {
            Ok(RuntimeGeneration {
                generation_id: Uuid::new_v4(),
                config_sha256: "a".repeat(64),
            })
        }

        async fn validate_runtime(&self, _generation: &RuntimeGeneration) -> Result<(), CoreError> {
            Ok(())
        }

        async fn start_core(&self, _generation: &RuntimeGeneration) -> Result<(), CoreError> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            self.process.store(true, Ordering::SeqCst);
            if self.fail_start_reply.load(Ordering::SeqCst) {
                return Err(CoreError::Platform("helper request timed out".into()));
            }
            Ok(())
        }

        async fn reload_core(
            &self,
            _generation: &RuntimeGeneration,
            _rebind_host: Option<String>,
        ) -> Result<(), CoreError> {
            self.reloads.fetch_add(1, Ordering::SeqCst);
            if self.reloading.fetch_add(1, Ordering::SeqCst) > 0 {
                self.overlapping_reloads.fetch_add(1, Ordering::SeqCst);
            }
            if self.slow_reload.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
            self.reloading.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        }

        async fn stop_core(&self) -> Result<(), CoreError> {
            self.process.store(false, Ordering::SeqCst);
            Ok(())
        }

        async fn stop_user_proxy(&self) -> Result<(), CoreError> {
            self.proxy_stops.fetch_add(1, Ordering::SeqCst);
            if self.fail_proxy_stop.load(Ordering::SeqCst) {
                return Err(CoreError::Platform("proxy stop failed".into()));
            }
            // A native Child handle can outlive the retired proxy baseline.
            // A second stop must not reclaim the client after handoff.
            if self.kill_proxy_after_handoff.load(Ordering::SeqCst)
                && !self.proxy_lease.load(Ordering::SeqCst)
            {
                self.proxy_client_alive.store(false, Ordering::SeqCst);
            }
            Ok(())
        }

        async fn capture_system_proxy(&self) -> Result<(), CoreError> {
            self.proxy_captures.fetch_add(1, Ordering::SeqCst);
            if !self.proxy_lease.swap(true, Ordering::SeqCst) {
                self.proxy_baseline
                    .store(self.proxy_active.load(Ordering::SeqCst), Ordering::SeqCst);
            }
            Ok(())
        }

        async fn clear_hiddify_system_proxy(&self) -> Result<bool, CoreError> {
            self.proxy_clears.fetch_add(1, Ordering::SeqCst);
            self.proxy_active.store(false, Ordering::SeqCst);
            if self.fail_proxy_clear.load(Ordering::SeqCst) {
                return Err(CoreError::Platform("system proxy clear failed".into()));
            }
            Ok(false)
        }

        async fn restore_hiddify_system_proxy(&self) -> Result<(), CoreError> {
            assert!(
                !self.tun.load(Ordering::SeqCst),
                "proxy must never bypass an active TUN"
            );
            assert!(
                !self.process.load(Ordering::SeqCst),
                "core must stop before proxy handoff"
            );
            self.proxy_restores.fetch_add(1, Ordering::SeqCst);
            if self.fail_proxy_restore.load(Ordering::SeqCst) {
                return Err(CoreError::Platform(
                    "original proxy client unavailable".into(),
                ));
            }
            if self.proxy_lease.load(Ordering::SeqCst) {
                self.proxy_active
                    .store(self.proxy_baseline.load(Ordering::SeqCst), Ordering::SeqCst);
            }
            self.proxy_lease.store(false, Ordering::SeqCst);
            Ok(())
        }

        async fn core_process(&self) -> Result<ProcessStatus, CoreError> {
            Ok(ProcessStatus {
                running: self.process.load(Ordering::SeqCst),
                pid: Some(42),
            })
        }

        async fn tun_status(&self) -> Result<TunStatus, CoreError> {
            Ok(TunStatus {
                active: self.tun.load(Ordering::SeqCst),
                name: Some("test-tun".into()),
            })
        }

        async fn check_readiness(
            &self,
            cancel: CancellationToken,
        ) -> Result<ReadinessReport, CoreError> {
            if self.hang_readiness.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            tokio::select! {
                () = cancel.cancelled() => return Err(CoreError::Cancelled),
                () = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
            self.tun.store(true, Ordering::SeqCst);
            let fail = self.fail_readiness.load(Ordering::SeqCst);
            let egress_missing = self.apply_requires_recovery.load(Ordering::SeqCst);
            Ok(ReadinessReport {
                controller_ready: !fail,
                egress_ready: !fail && !egress_missing,
                providers: ProviderSummary {
                    ready: u32::from(!fail),
                    total: 1,
                    rules_loaded: 100,
                    last_refresh: Some(Timestamp::now()),
                },
                exit_ip: (!egress_missing).then(|| "203.0.113.10".into()),
            })
        }

        async fn cleanup_owned_state(&self) -> Result<CleanupReport, CoreError> {
            self.cleanups.fetch_add(1, Ordering::SeqCst);
            self.process.store(
                self.process_survives_cleanup.load(Ordering::SeqCst),
                Ordering::SeqCst,
            );
            self.tun.store(false, Ordering::SeqCst);
            Ok(CleanupReport {
                process_stopped: true,
                tun_removed: true,
                dns_restored: !self.dns_restore_fails.load(Ordering::SeqCst),
                routes_removed: 2,
                warnings: vec![],
            })
        }
    }

    #[tokio::test]
    async fn stop_and_quit_retain_proxy_ownership_until_dns_cleanup_succeeds() {
        for quit in [false, true] {
            let backend = Arc::new(FakeBackend::default());
            backend.proxy_active.store(true, Ordering::SeqCst);
            let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
            engine.start_stack(None).await.unwrap();
            engine
                .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
                .await
                .unwrap();
            backend.dns_restore_fails.store(true, Ordering::SeqCst);
            if quit {
                assert!(engine.shutdown().await.is_err());
            } else {
                engine.stop_stack().await.unwrap();
                engine
                    .wait_for_phase(StackPhase::Error, Duration::from_secs(2))
                    .await
                    .unwrap();
            }
            assert_eq!(engine.snapshot().phase, StackPhase::Error);
            assert_eq!(backend.proxy_restores.load(Ordering::SeqCst), 0);
            assert!(backend.proxy_lease.load(Ordering::SeqCst));
            backend.dns_restore_fails.store(false, Ordering::SeqCst);
            engine.shutdown().await.unwrap();
            assert!(backend.proxy_active.load(Ordering::SeqCst));
            assert!(!backend.proxy_lease.load(Ordering::SeqCst));
        }
    }

    #[tokio::test]
    async fn reconcile_cleans_persisted_dns_without_a_live_process_or_tun() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.reconcile_startup().await.unwrap();
        engine
            .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
            .await
            .unwrap();
        assert!(backend.cleanups.load(Ordering::SeqCst) > 0);
        assert_eq!(backend.starts.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn disconnect_and_quit_retry_an_incomplete_proxy_restore() {
        for quit in [false, true] {
            let backend = Arc::new(FakeBackend::default());
            backend.proxy_active.store(true, Ordering::SeqCst);
            let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
            engine.start_stack(None).await.unwrap();
            engine
                .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
                .await
                .unwrap();
            backend.fail_proxy_restore.store(true, Ordering::SeqCst);
            if quit {
                assert!(engine.shutdown().await.is_err());
            } else {
                engine.stop_stack().await.unwrap();
                engine
                    .wait_for_phase(StackPhase::Error, Duration::from_secs(2))
                    .await
                    .unwrap();
            }
            assert_eq!(engine.snapshot().phase, StackPhase::Error);
            assert!(!backend.process.load(Ordering::SeqCst));
            assert!(!backend.tun.load(Ordering::SeqCst));
            assert!(!backend.proxy_active.load(Ordering::SeqCst));
            assert!(backend.proxy_lease.load(Ordering::SeqCst));
            backend.fail_proxy_restore.store(false, Ordering::SeqCst);
            if quit {
                engine.shutdown().await.unwrap();
            } else {
                engine.stop_stack().await.unwrap();
                engine
                    .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
                    .await
                    .unwrap();
            }
            assert!(backend.proxy_active.load(Ordering::SeqCst));
            assert!(!backend.proxy_lease.load(Ordering::SeqCst));
        }
    }

    #[tokio::test]
    async fn disconnect_and_quit_reject_a_clean_report_when_the_core_survives() {
        for quit in [false, true] {
            let backend = Arc::new(FakeBackend::default());
            backend.proxy_active.store(true, Ordering::SeqCst);
            let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
            engine.start_stack(None).await.unwrap();
            engine
                .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
                .await
                .unwrap();
            backend
                .process_survives_cleanup
                .store(true, Ordering::SeqCst);
            if quit {
                assert!(engine.shutdown().await.is_err());
            } else {
                engine.stop_stack().await.unwrap();
                engine
                    .wait_for_phase(StackPhase::Error, Duration::from_secs(2))
                    .await
                    .unwrap();
            }
            assert_eq!(engine.snapshot().phase, StackPhase::Error);
            assert_eq!(backend.proxy_restores.load(Ordering::SeqCst), 0);
            assert!(backend.proxy_lease.load(Ordering::SeqCst));
            backend
                .process_survives_cleanup
                .store(false, Ordering::SeqCst);
            engine.shutdown().await.unwrap();
            assert!(backend.proxy_active.load(Ordering::SeqCst));
        }
    }

    #[tokio::test]
    async fn stop_then_quit_or_repeated_stop_keeps_the_returned_client_alive() {
        for quit in [false, true] {
            let backend = Arc::new(FakeBackend::default());
            backend.proxy_active.store(true, Ordering::SeqCst);
            backend.proxy_client_alive.store(true, Ordering::SeqCst);
            backend
                .kill_proxy_after_handoff
                .store(true, Ordering::SeqCst);
            let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
            engine.start_stack(None).await.unwrap();
            engine
                .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
                .await
                .unwrap();
            engine.stop_stack().await.unwrap();
            engine
                .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
                .await
                .unwrap();
            assert!(backend.proxy_client_alive.load(Ordering::SeqCst));
            assert!(backend.proxy_active.load(Ordering::SeqCst));
            assert!(!backend.proxy_lease.load(Ordering::SeqCst));
            if quit {
                engine.shutdown().await.unwrap();
            } else {
                engine.stop_stack().await.unwrap();
                engine
                    .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
                    .await
                    .unwrap();
            }
            assert!(
                backend.proxy_client_alive.load(Ordering::SeqCst),
                "returned client was stopped after its proxy baseline was retired"
            );
            assert!(backend.proxy_active.load(Ordering::SeqCst));
            assert!(!backend.process.load(Ordering::SeqCst));
            assert!(!backend.tun.load(Ordering::SeqCst));
        }
    }

    #[tokio::test]
    async fn disconnect_returns_the_original_proxy_after_detaching_capture() {
        let backend = Arc::new(FakeBackend::default());
        backend.proxy_active.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.unwrap();
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(backend.proxy_captures.load(Ordering::SeqCst), 1);
        assert!(!backend.proxy_active.load(Ordering::SeqCst));
        engine.stop_stack().await.unwrap();
        engine
            .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
            .await
            .unwrap();
        assert!(!backend.tun.load(Ordering::SeqCst));
        assert!(backend.proxy_active.load(Ordering::SeqCst));
        assert!(!backend.proxy_lease.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_client_started_by_connect_does_not_replace_an_originally_disabled_proxy() {
        let backend = Arc::new(FakeBackend::default());
        backend.auto_client_sets_proxy.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.unwrap();
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .unwrap();
        engine.stop_stack().await.unwrap();
        engine
            .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
            .await
            .unwrap();
        assert!(!backend.proxy_active.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn unused_application_quit_does_not_clear_the_users_proxy() {
        let backend = Arc::new(FakeBackend::default());
        backend.proxy_active.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.refresh_health().await;
        engine.shutdown().await.unwrap();
        assert_eq!(backend.proxy_clears.load(Ordering::SeqCst), 0);
        assert!(backend.proxy_active.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn shutdown_cancels_connect_and_detaches_before_returning() {
        let backend = Arc::new(FakeBackend::default());
        backend.slow_hiddify.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("connect");
        engine.shutdown().await.expect("shutdown");
        assert!(!backend.process.load(Ordering::SeqCst));
        assert!(!backend.tun.load(Ordering::SeqCst));
        assert!(backend.cleanups.load(Ordering::SeqCst) > 0);
        assert!(!backend.proxy_active.load(Ordering::SeqCst));
        assert!(
            engine.start_stack(None).await.is_err(),
            "exit must reject a new Connect"
        );
    }

    #[tokio::test]
    async fn shutdown_cleans_error_state_even_when_optional_proxy_stop_fails() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        backend.process.store(true, Ordering::SeqCst);
        backend.tun.store(true, Ordering::SeqCst);
        backend.fail_proxy_stop.store(true, Ordering::SeqCst);
        engine.update(|snapshot| snapshot.phase = StackPhase::Error);
        assert!(engine.shutdown().await.is_err());
        assert!(!backend.process.load(Ordering::SeqCst));
        assert!(!backend.tun.load(Ordering::SeqCst));
        assert!(backend.proxy_clears.load(Ordering::SeqCst) > 0);
        backend.fail_proxy_stop.store(false, Ordering::SeqCst);
        engine.shutdown().await.expect("retry cleanup");
    }

    #[tokio::test]
    async fn shutdown_drains_maintenance_and_prevents_client_relaunch() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.update(|snapshot| snapshot.phase = StackPhase::Running);
        let maintenance = engine.maintenance.lock().await;
        let exiting = Arc::clone(&engine);
        let shutdown = tokio::spawn(async move { exiting.shutdown().await });
        tokio::task::yield_now().await;
        assert!(
            !shutdown.is_finished(),
            "must drain in-flight client maintenance"
        );
        drop(maintenance);
        shutdown.await.expect("join").expect("cleanup");
        engine.recover_clients().await;
        assert_eq!(backend.recover_calls.load(Ordering::SeqCst), 0);
        let client_id = ClientId::parse("11111111-1111-1111-1111-111111111111").expect("client id");
        assert!(matches!(
            engine.connect_client(client_id, 15).await,
            Err(CoreError::OperationInProgress)
        ));
        assert!(matches!(
            engine.retry_side_tunnels(15).await,
            Err(CoreError::OperationInProgress)
        ));
        assert!(matches!(
            engine.disconnect_client(client_id).await,
            Err(CoreError::OperationInProgress)
        ));
    }

    #[tokio::test]
    async fn network_recovery_rebuilds_tun_and_preserves_paused_intent() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");
        backend.tun.store(false, Ordering::SeqCst);
        engine.recover_network().await.expect("recover");
        assert_eq!(engine.snapshot().phase, StackPhase::Running);
        assert!(backend.tun.load(Ordering::SeqCst));
        assert_eq!(backend.starts.load(Ordering::SeqCst), 2);
        engine.pause_stack().await.expect("pause");
        engine
            .wait_for_phase(StackPhase::Paused, Duration::from_secs(2))
            .await
            .expect("paused");
        engine.recover_network().await.expect("idle recovery");
        assert_eq!(engine.snapshot().phase, StackPhase::Paused);
        assert_eq!(backend.starts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn failed_network_recovery_leaves_normal_networking_detached() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");
        backend.fail_readiness.store(true, Ordering::SeqCst);
        assert!(engine.recover_network().await.is_err());
        assert_eq!(engine.snapshot().phase, StackPhase::Paused);
        assert!(!backend.process.load(Ordering::SeqCst));
        assert!(!backend.tun.load(Ordering::SeqCst));
        assert!(engine.snapshot().busy.is_none());
    }

    #[tokio::test]
    async fn egress_watchdog_degrades_after_a_streak_and_recovers() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");

        // Two failures are treated as a possible transient: still Running.
        backend.primary_probe.store(2, Ordering::SeqCst);
        engine.recover_clients().await;
        engine.recover_clients().await;
        assert_eq!(engine.snapshot().phase, StackPhase::Running);
        assert!(engine.snapshot().last_error.is_none());

        // The third consecutive failure flips to Degraded with an error the
        // UI can explain ("open but not connected"), without touching routing.
        engine.recover_clients().await;
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.phase, StackPhase::Degraded);
        let error = snapshot.last_error.expect("watchdog error");
        assert!(error.retryable);
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1, "no reroute");

        // One good probe restores Running and clears the error.
        backend.primary_probe.store(1, Ordering::SeqCst);
        engine.recover_clients().await;
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.phase, StackPhase::Running);
        assert!(snapshot.last_error.is_none());
    }

    #[tokio::test]
    async fn recovered_client_triggers_a_live_routing_refresh() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());

        // Nothing happens while the stack is down.
        backend.recover_ready.store(true, Ordering::SeqCst);
        engine.recover_clients().await;
        assert_eq!(backend.starts.load(Ordering::SeqCst), 0);
        assert!(backend.recover_ready.load(Ordering::SeqCst));

        engine.start_stack(None).await.expect("start accepted");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1);

        // A quiet tick applies nothing.
        backend.recover_ready.store(false, Ordering::SeqCst);
        engine.recover_clients().await;
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1);

        // A recovered client re-stages and hot-applies the runtime config.
        backend.recover_ready.store(true, Ordering::SeqCst);
        engine.recover_clients().await;
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1);
        assert_eq!(backend.reloads.load(Ordering::SeqCst), 1);

        // The pending flag is consumed: the next tick stays quiet.
        engine.recover_clients().await;
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1);
        assert_eq!(backend.reloads.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn pause_keeps_hiddify_and_removes_owned_state() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");

        engine.pause_stack().await.expect("pause accepted");
        engine
            .wait_for_phase(StackPhase::Paused, Duration::from_secs(2))
            .await
            .expect("paused");

        assert!(!backend.tun.load(Ordering::SeqCst));
        assert_eq!(
            engine.snapshot().clients[0].status.phase,
            ComponentPhase::Running
        );
        assert_eq!(backend.cleanups.load(Ordering::SeqCst), 1);
        assert_eq!(backend.proxy_stops.load(Ordering::SeqCst), 0);
        // one clear when start completed, one during pause
        assert_eq!(backend.proxy_clears.load(Ordering::SeqCst), 2);
        assert!(
            engine
                .pause_stack()
                .await
                .expect("idempotent")
                .already_complete
        );
    }

    #[tokio::test]
    async fn stop_reports_proxy_failure_after_removing_the_tunnel() {
        let backend = Arc::new(FakeBackend::default());
        backend.fail_proxy_clear.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");

        engine.stop_stack().await.expect("stop accepted");
        engine
            .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
            .await
            .expect_err("proxy cleanup failure must remain visible after TUN cleanup");
        assert_eq!(engine.snapshot().phase, StackPhase::Error);
        assert!(!backend.tun.load(Ordering::SeqCst));
        assert!(backend.cleanups.load(Ordering::SeqCst) >= 1);
    }

    #[tokio::test]
    async fn resume_from_paused_restores_running() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");
        engine.pause_stack().await.expect("pause accepted");
        engine
            .wait_for_phase(StackPhase::Paused, Duration::from_secs(2))
            .await
            .expect("paused");

        engine.resume_stack().await.expect("resume accepted");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running again");
        assert!(backend.tun.load(Ordering::SeqCst));
        // Pause restores ordinary access, then Resume clears it for split routing.
        assert_eq!(backend.proxy_restores.load(Ordering::SeqCst), 1);
        assert!(!backend.proxy_active.load(Ordering::SeqCst));
        // start, pause, and the resume's start steps each clear once
        assert_eq!(backend.proxy_clears.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn failed_resume_rolls_back_to_paused() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");
        engine.pause_stack().await.expect("pause accepted");
        engine
            .wait_for_phase(StackPhase::Paused, Duration::from_secs(2))
            .await
            .expect("paused");

        backend.fail_readiness.store(true, Ordering::SeqCst);
        engine.resume_stack().await.expect("resume accepted");
        let mut receiver = engine.subscribe();
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let snapshot = receiver.borrow().clone();
                if snapshot.phase == StackPhase::Paused && snapshot.last_error.is_some() {
                    return;
                }
                receiver.changed().await.expect("snapshot update");
            }
        })
        .await
        .expect("paused with error");
        assert_eq!(engine.snapshot().phase, StackPhase::Paused);
        assert_eq!(
            engine.snapshot().clients[0].status.phase,
            ComponentPhase::Running
        );
        assert!(!backend.tun.load(Ordering::SeqCst));
        assert_eq!(backend.proxy_stops.load(Ordering::SeqCst), 0);
        assert_eq!(backend.proxy_restores.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn start_and_stop_are_idempotent() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        let first = engine.start_stack(None).await.expect("start accepted");
        let duplicate = engine.start_stack(None).await.expect("duplicate accepted");
        assert_eq!(first.operation_id, duplicate.operation_id);
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1);
        // a completed start clears any Hiddify system proxy exactly once
        assert_eq!(backend.proxy_clears.load(Ordering::SeqCst), 1);
        assert_eq!(backend.proxy_restores.load(Ordering::SeqCst), 0);
        assert!(
            engine
                .start_stack(None)
                .await
                .expect("idempotent")
                .already_complete
        );

        engine.stop_stack().await.expect("stop accepted");
        engine
            .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
            .await
            .expect("stopped");
        assert!(!backend.tun.load(Ordering::SeqCst));
        // one clear when start completed, one during stop
        assert_eq!(backend.proxy_clears.load(Ordering::SeqCst), 2);
        assert_eq!(backend.proxy_stops.load(Ordering::SeqCst), 1);
        assert!(
            engine
                .stop_stack()
                .await
                .expect("idempotent")
                .already_complete
        );
    }

    #[tokio::test]
    async fn failed_readiness_rolls_back_owned_state() {
        let backend = Arc::new(FakeBackend::default());
        backend.fail_readiness.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        let mut receiver = engine.subscribe();
        tokio::time::timeout(Duration::from_secs(2), async {
            while receiver.borrow().phase != StackPhase::Error {
                receiver.changed().await.expect("snapshot update");
            }
        })
        .await
        .expect("error phase");
        assert!(!backend.tun.load(Ordering::SeqCst));
        assert_eq!(backend.cleanups.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn conflicting_operations_are_rejected_while_start_is_busy() {
        let backend = Arc::new(FakeBackend::default());
        backend.slow_hiddify.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        let first = engine.start_stack(None).await.expect("start accepted");
        let duplicate = engine.start_stack(None).await.expect("duplicate start");
        assert_eq!(first.operation_id, duplicate.operation_id);
        assert_eq!(engine.snapshot().busy, Some(LifecycleBusy::Connecting));
        assert!(matches!(
            engine.stop_stack().await,
            Err(CoreError::OperationInProgress)
        ));
        assert!(matches!(
            engine.pause_stack().await,
            Err(CoreError::OperationInProgress)
        ));
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(3))
            .await
            .expect("running");
        assert_eq!(engine.snapshot().busy, None);
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1);
    }

    async fn wait_until_idle_error(engine: &Engine<FakeBackend>) -> AppError {
        let mut receiver = engine.subscribe();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let snapshot = receiver.borrow().clone();
                if snapshot.busy.is_none() {
                    if let Some(error) = snapshot.last_error {
                        return error;
                    }
                }
                receiver.changed().await.expect("snapshot update");
            }
        })
        .await
        .expect("operation finished with an error")
    }

    #[tokio::test]
    async fn a_connect_that_times_out_does_not_leave_the_tunnel_up() {
        let backend = Arc::new(FakeBackend::default());
        backend.hang_readiness.store(true, Ordering::SeqCst);
        let engine = Engine::new_with_timeouts(
            Arc::clone(&backend),
            &tokio::runtime::Handle::current(),
            Duration::from_millis(150),
            Duration::from_secs(1),
        );
        engine.start_stack(None).await.expect("start accepted");
        let error = wait_until_idle_error(&engine).await;
        assert_eq!(error.code, ErrorCode::OperationTimeout);
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1);
        assert!(!backend.process.load(Ordering::SeqCst));
        assert!(!backend.tun.load(Ordering::SeqCst));
        assert!(backend.cleanups.load(Ordering::SeqCst) > 0);
    }

    #[tokio::test]
    async fn a_lost_start_reply_is_rolled_back() {
        let backend = Arc::new(FakeBackend::default());
        backend.fail_start_reply.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        wait_until_idle_error(&engine).await;
        assert!(!backend.process.load(Ordering::SeqCst));
        assert!(backend.cleanups.load(Ordering::SeqCst) > 0);
    }

    #[tokio::test]
    async fn live_rule_changes_are_applied_one_at_a_time() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(3))
            .await
            .expect("running");
        backend.slow_reload.store(true, Ordering::SeqCst);
        let (first, second, third) = tokio::join!(
            engine.apply_user_rules(),
            engine.apply_user_rules(),
            engine.apply_user_rules()
        );
        first.expect("first apply");
        second.expect("second apply");
        third.expect("third apply");
        assert_eq!(backend.reloads.load(Ordering::SeqCst), 3);
        assert_eq!(backend.overlapping_reloads.load(Ordering::SeqCst), 0);
        assert_eq!(engine.snapshot().busy, None);
    }

    #[tokio::test]
    async fn operation_timeout_clears_the_lifecycle_lock() {
        let backend = Arc::new(FakeBackend::default());
        backend.slow_hiddify.store(true, Ordering::SeqCst);
        let engine = Engine::new_with_timeouts(
            Arc::clone(&backend),
            &tokio::runtime::Handle::current(),
            Duration::from_millis(40),
            Duration::from_secs(1),
        );
        engine.start_stack(None).await.expect("start accepted");
        let mut receiver = engine.subscribe();
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let snapshot = receiver.borrow().clone();
                if snapshot.phase == StackPhase::Error && snapshot.busy.is_none() {
                    return;
                }
                receiver.changed().await.expect("snapshot update");
            }
        })
        .await
        .expect("timeout recovered");
        let error = engine.snapshot().last_error.expect("timeout error");
        assert_eq!(error.code, ErrorCode::OperationTimeout);
        engine
            .stop_stack()
            .await
            .expect("controls recover after timeout");
    }

    #[tokio::test]
    async fn reserve_blocks_tray_like_conflicting_entry_points() {
        let backend = Arc::new(FakeBackend::default());
        backend.slow_hiddify.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine
            .reserve_lifecycle(LifecycleBusy::Connecting)
            .await
            .expect("reserved");
        assert!(matches!(
            engine.reserve_lifecycle(LifecycleBusy::Disconnecting).await,
            Err(CoreError::OperationInProgress)
        ));
        assert!(matches!(
            engine.pause_stack().await,
            Err(CoreError::OperationInProgress)
        ));
        engine.release_lifecycle(LifecycleBusy::Connecting).await;
        assert_eq!(engine.snapshot().busy, None);
    }

    #[tokio::test]
    async fn startup_reconciliation_removes_orphans() {
        let backend = Arc::new(FakeBackend::default());
        backend.process.store(true, Ordering::SeqCst);
        backend.tun.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine
            .reconcile_startup()
            .await
            .expect("reconcile accepted");
        engine
            .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
            .await
            .expect("stopped");
        assert_eq!(backend.cleanups.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn startup_without_helper_reports_exact_component_states() {
        let backend = Arc::new(FakeBackend::default());
        backend.helper_missing.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());

        engine
            .reconcile_startup()
            .await
            .expect("reconcile accepted");
        let snapshot = engine
            .wait_for_phase(StackPhase::Stopped, Duration::from_secs(2))
            .await
            .expect("stopped");

        assert_eq!(snapshot.helper.phase, ComponentPhase::Unavailable);
        assert_eq!(snapshot.clients[0].status.phase, ComponentPhase::Running);
        assert_eq!(snapshot.mihomo.phase, ComponentPhase::Stopped);
        assert_eq!(snapshot.tun.phase, ComponentPhase::Stopped);
        assert_eq!(snapshot.dns.phase, ComponentPhase::Stopped);
        assert!(snapshot.last_error.is_none());
    }

    #[test]
    fn snapshot_contract_serializes_in_snake_case() {
        let snapshot = StackSnapshot {
            phase: StackPhase::CheckingReadiness,
            updated_at: "2026-01-02T03:04:05.123456Z".parse().unwrap(),
            ..StackSnapshot::default()
        };
        let value = serde_json::to_value(snapshot).expect("serialize");
        assert_eq!(value["phase"], "checking_readiness");
        assert_eq!(value["busy"], serde_json::Value::Null);
        assert_eq!(value["operation_stage"], serde_json::Value::Null);
        assert_eq!(value["updated_at"], "2026-01-02T03:04:05.123456Z");
    }

    async fn collect_stages_until(
        receiver: &mut watch::Receiver<StackSnapshot>,
        desired: StackPhase,
    ) -> Vec<OperationStage> {
        let mut stages = Vec::new();
        loop {
            receiver.changed().await.expect("snapshot update");
            let snapshot = receiver.borrow().clone();
            if let Some(stage) = snapshot.operation_stage {
                if stages.last() != Some(&stage) {
                    stages.push(stage);
                }
            }
            if snapshot.phase == desired && snapshot.busy.is_none() {
                return stages;
            }
        }
    }

    #[tokio::test]
    async fn connect_publishes_component_status_before_stack_running() {
        let backend = Arc::new(FakeBackend {
            slow_hiddify: AtomicBool::new(true),
            ..FakeBackend::default()
        });
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        let mut receiver = engine.subscribe();

        let progress = async {
            let mut saw_helper_running = false;
            let mut saw_client_running = false;
            let mut saw_mihomo_running = false;
            let mut saw_tun_running = false;
            loop {
                receiver.changed().await.expect("snapshot update");
                let snapshot = receiver.borrow().clone();
                if snapshot.phase == StackPhase::Running && snapshot.busy.is_none() {
                    break;
                }
                if snapshot.helper.phase == ComponentPhase::Running {
                    saw_helper_running = true;
                }
                if snapshot
                    .clients
                    .iter()
                    .any(|client| client.status.phase == ComponentPhase::Running)
                {
                    saw_client_running = true;
                }
                if snapshot.mihomo.phase == ComponentPhase::Running {
                    saw_mihomo_running = true;
                }
                if snapshot.tun.phase == ComponentPhase::Running {
                    saw_tun_running = true;
                }
            }
            (
                saw_helper_running,
                saw_client_running,
                saw_mihomo_running,
                saw_tun_running,
            )
        };

        let (progress, accepted) = tokio::join!(progress, engine.start_stack(None));
        accepted.expect("start accepted");
        let (helper, client, mihomo, tun) = progress;
        assert!(
            helper,
            "helper should reach running before the stack finishes"
        );
        assert!(
            client,
            "client should reach running before the stack finishes"
        );
        assert!(
            mihomo,
            "mihomo should reach running before the stack finishes"
        );
        assert!(tun, "tun should reach running before the stack finishes");
    }

    #[tokio::test]
    async fn start_and_stop_publish_real_operation_stages() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        let mut receiver = engine.subscribe();
        let collect = collect_stages_until(&mut receiver, StackPhase::Running);
        let start = engine.start_stack(None);
        let (stages, accepted) = tokio::join!(collect, start);
        accepted.expect("start accepted");
        assert!(stages.contains(&OperationStage::StartingClient));
        assert!(stages.contains(&OperationStage::StartingCore));
        assert!(stages.contains(&OperationStage::CheckingReadiness));

        let collect = collect_stages_until(&mut receiver, StackPhase::Stopped);
        let stop = engine.stop_stack();
        let (stages, accepted) = tokio::join!(collect, stop);
        accepted.expect("stop accepted");
        assert!(stages.contains(&OperationStage::StoppingCore));
        assert!(stages.contains(&OperationStage::StoppingProxy));
        assert!(stages.contains(&OperationStage::CleaningUp));
        assert_eq!(engine.snapshot().operation_stage, None);
    }

    #[test]
    fn engine_can_be_constructed_outside_an_entered_runtime() {
        let runtime = tokio::runtime::Runtime::new().expect("test runtime");
        let engine = Engine::new(Arc::new(FakeBackend::default()), runtime.handle());

        assert_eq!(engine.snapshot().phase, StackPhase::Uninitialized);
    }

    #[tokio::test]
    async fn apply_user_rules_is_a_no_op_until_the_stack_is_live() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.apply_user_rules().await.expect("stopped");
        assert_eq!(backend.starts.load(Ordering::SeqCst), 0);
        engine.start_stack(None).await.expect("start");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");
        let starts = backend.starts.load(Ordering::SeqCst);
        engine.apply_user_rules().await.expect("live apply");
        assert_eq!(backend.starts.load(Ordering::SeqCst), starts);
        assert_eq!(backend.reloads.load(Ordering::SeqCst), 1);
        engine
            .apply_user_rules_with_rebind(Some("google.com".into()))
            .await
            .expect("rebind apply");
        assert_eq!(backend.starts.load(Ordering::SeqCst), starts);
        assert_eq!(backend.reloads.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn live_settings_apply_recovers_default_proxy_before_readiness() {
        let backend = Arc::new(FakeBackend::default());
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start");
        engine
            .wait_for_phase(StackPhase::Running, Duration::from_secs(2))
            .await
            .expect("running");

        // DIRECT can start while a local proxy is still unavailable. Selecting
        // that proxy as the default must recover it before the live reload
        // checks primary-egress readiness.
        backend
            .apply_requires_recovery
            .store(true, Ordering::SeqCst);
        backend.recover_ready.store(true, Ordering::SeqCst);
        engine
            .apply_user_rules()
            .await
            .expect("recovered proxy should apply");

        assert_eq!(backend.recover_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.reloads.load(Ordering::SeqCst), 1);
        assert!(!backend.apply_requires_recovery.load(Ordering::SeqCst));
    }

    #[test]
    fn missing_hiddify_and_mihomo_ask_the_ui_to_install() {
        let hiddify = CoreError::HiddifyNotFound.to_app_error(Uuid::nil());
        assert_eq!(hiddify.code, ErrorCode::HiddifyNotFound);
        assert_eq!(hiddify.remediation, Some(Remediation::InstallDependency));
        let mihomo = CoreError::MihomoNotFound.to_app_error(Uuid::nil());
        assert_eq!(mihomo.code, ErrorCode::MihomoNotFound);
        assert_eq!(mihomo.remediation, Some(Remediation::InstallDependency));
    }

    #[test]
    fn readiness_postcondition_names_process_versus_tun() {
        assert_eq!(
            core_tun_missing_message(
                &ProcessStatus {
                    running: false,
                    pid: None
                },
                &TunStatus {
                    active: false,
                    name: Some("clash-iran".into())
                }
            ),
            "Mihomo process disappeared during readiness checks"
        );
        assert_eq!(
            core_tun_missing_message(
                &ProcessStatus {
                    running: true,
                    pid: Some(7)
                },
                &TunStatus {
                    active: false,
                    name: Some("clash-iran".into())
                }
            ),
            "TUN clash-iran was not active after the controller was ready"
        );
    }

    #[test]
    fn controller_timeout_is_not_an_internal_error() {
        let timeout = CoreError::ControllerTimeout.to_app_error(Uuid::nil());
        assert_eq!(timeout.code, ErrorCode::ControllerTimeout);
        assert_eq!(timeout.message_key, "errors.controllerTimeout");
        let unauthorized = CoreError::ControllerUnauthorized.to_app_error(Uuid::nil());
        assert_eq!(unauthorized.code, ErrorCode::ControllerUnauthorized);
        assert_eq!(unauthorized.message_key, "errors.controllerUnauthorized");
        let wrapped =
            CoreError::Platform("Mihomo readiness check timed out: controller unavailable".into())
                .to_app_error(Uuid::nil());
        assert_eq!(wrapped.message_key, "errors.platform");
        assert_eq!(
            wrapped.technical_details.as_deref(),
            Some(
                "platform operation failed: Mihomo readiness check timed out: controller unavailable"
            )
        );
    }

    #[tokio::test]
    async fn missing_hiddify_marks_the_stack_error() {
        let backend = Arc::new(FakeBackend::default());
        backend.hiddify_missing.store(true, Ordering::SeqCst);
        let engine = Engine::new(Arc::clone(&backend), &tokio::runtime::Handle::current());
        engine.start_stack(None).await.expect("start accepted");
        let mut receiver = engine.subscribe();
        tokio::time::timeout(Duration::from_secs(2), async {
            while receiver.borrow().phase != StackPhase::Error {
                receiver.changed().await.expect("snapshot update");
            }
        })
        .await
        .expect("error phase");
        let error = engine.snapshot().last_error.expect("last error");
        assert_eq!(error.code, ErrorCode::HiddifyNotFound);
        assert_eq!(error.remediation, Some(Remediation::InstallDependency));
    }
}
