//! Explicit, host-key-pinned SSH access to Mosaic devices.
mod ssh;

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

/// Non-secret connection settings. Keys remain in the user's files or SSH agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity_file: Option<PathBuf>,
    pub known_hosts_file: PathBuf,
    pub expected_id: String,
    pub expected_version: String,
}

impl DeviceConfig {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.host.is_empty()
                && !self.host.starts_with('-')
                && self
                    .host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".:-_".contains(&c)),
            "Enter a valid SSH hostname or IP address"
        );
        ensure!(self.port != 0, "Enter a valid SSH port");
        ensure!(
            !self.user.is_empty()
                && !self.user.starts_with('-')
                && self
                    .user
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
            "Enter a valid SSH user"
        );
        ensure!(
            !self.expected_id.is_empty()
                && self.expected_id.len() <= 128
                && self
                    .expected_id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c)),
            "Enter the device ID obtained through a trusted channel"
        );
        ensure!(
            self.expected_version == mosaic_project::RELEASE,
            "Device framework version must match Studio version {}",
            mosaic_project::RELEASE
        );
        ssh::validate_path(&self.known_hosts_file, "known hosts")?;
        if let Some(path) = &self.identity_file {
            ssh::validate_path(path, "SSH identity")?;
        }
        Ok(())
    }

    fn request(&self, command: &str) -> Value {
        json!({
            "command": command,
            "expected_device_id": self.expected_id,
            "expected_framework_version": self.expected_version,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub device_id: String,
    pub hostname: String,
    pub framework_version: String,
    pub protocol_version: u32,
    pub profile: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Application,
    Service,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LifecycleAction {
    Start,
    Stop,
    Restart,
    Deploy,
    Rollback,
}

impl LifecycleAction {
    fn command(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Deploy | Self::Rollback => unreachable!("use the dedicated request"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledItem {
    pub id: String,
    pub kind: DeviceKind,
    pub version: String,
    pub unit: Option<String>,
    pub actions: Vec<LifecycleAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub items: Vec<InstalledItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    pub cpu_percent: f64,
    pub memory_total_bytes: u64,
    pub memory_available_bytes: u64,
    pub storage_total_bytes: u64,
    pub storage_available_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LifecycleResult {
    pub id: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentResult {
    pub id: String,
    pub version: String,
}

#[derive(Debug, Clone)]
pub enum DeviceRequest {
    Connect,
    Inventory,
    Metrics,
    Lifecycle {
        id: String,
        action: LifecycleAction,
    },
    Deploy {
        id: String,
        version: Option<String>,
        artifact: PathBuf,
    },
    Rollback {
        id: String,
    },
    Logs {
        id: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub enum DeviceEvent {
    Connected(Identity),
    Inventory(Inventory),
    Metrics(Metrics),
    Lifecycle(LifecycleResult),
    Deployed(DeploymentResult),
    RolledBack(DeploymentResult),
    Output(Vec<u8>),
    Progress { sent: usize, total: usize },
    Finished,
    Failed(String),
}

/// Starts cancellable operations on worker threads. Each command carries the
/// expected identity and version for validation by the target helper.
#[derive(Clone)]
pub struct DeviceClient {
    config: DeviceConfig,
}

impl DeviceClient {
    pub fn new(config: DeviceConfig) -> Result<Self> {
        config.validate()?;
        Ok(Self { config })
    }

    pub fn start(
        &self,
        request: DeviceRequest,
        wake: impl Fn() + Send + 'static,
    ) -> Result<DeviceTask> {
        let (sender, events) = mpsc::sync_channel(64);
        let (done_sender, done) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let config = self.config.clone();
        let worker = thread::Builder::new()
            .name("studio-device".into())
            .spawn(move || {
                let send = |mut event| {
                    loop {
                        if cancel.load(Ordering::Acquire) {
                            return;
                        }
                        match sender.try_send(event) {
                            Ok(()) => {
                                wake();
                                return;
                            }
                            Err(mpsc::TrySendError::Full(next)) => {
                                event = next;
                                thread::sleep(std::time::Duration::from_millis(10));
                            }
                            Err(mpsc::TrySendError::Disconnected(_)) => return,
                        }
                    }
                };
                let result = execute(&config, request, &cancel, &send);
                let completion = if cancel.load(Ordering::Acquire) {
                    DeviceEvent::Finished
                } else {
                    match result {
                        Ok(()) => DeviceEvent::Finished,
                        Err(error) => DeviceEvent::Failed(format!("{error:#}")),
                    }
                };
                let _ = done_sender.send(completion);
                wake();
            })?;
        Ok(DeviceTask {
            events,
            done,
            completion: std::sync::Mutex::new(None),
            cancelled,
            worker,
        })
    }
}

/// Dropping a task requests cancellation. Workers reap their SSH processes.
pub struct DeviceTask {
    events: mpsc::Receiver<DeviceEvent>,
    done: mpsc::Receiver<DeviceEvent>,
    completion: std::sync::Mutex<Option<DeviceEvent>>,
    cancelled: Arc<AtomicBool>,
    worker: thread::JoinHandle<()>,
}

impl DeviceTask {
    pub fn try_recv(&self) -> Option<DeviceEvent> {
        let mut completion = self.completion.lock().unwrap();
        if completion.is_none() {
            *completion = self.done.try_recv().ok();
        }
        if !self.cancelled.load(Ordering::Acquire)
            && let Ok(event) = self.events.try_recv()
        {
            return Some(event);
        }
        completion.take()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn finished(&self) -> bool {
        self.worker.is_finished()
    }
}

impl Drop for DeviceTask {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Deserialize)]
struct Reply {
    ok: bool,
    result: Option<Value>,
    error: Option<String>,
}

fn execute(
    config: &DeviceConfig,
    request: DeviceRequest,
    cancelled: &AtomicBool,
    send: &impl Fn(DeviceEvent),
) -> Result<()> {
    // Verify the protocol before every operation. The helper independently
    // rechecks identity and version for the subsequent command.
    if !matches!(request, DeviceRequest::Connect) {
        verify_identity(config, cancelled)?;
    }
    let (body, event) = match request {
        DeviceRequest::Connect => {
            let identity = verify_identity(config, cancelled)?;
            send(DeviceEvent::Connected(identity));
            return Ok(());
        }
        DeviceRequest::Inventory => (config.request("inventory"), 0),
        DeviceRequest::Metrics => (config.request("metrics"), 1),
        DeviceRequest::Lifecycle { id, action } => {
            validate_id(&id)?;
            ensure!(
                !matches!(action, LifecycleAction::Deploy | LifecycleAction::Rollback),
                "Use the dedicated deployment or rollback request"
            );
            let mut body = config.request(action.command());
            body["id"] = id.into();
            (body, 2)
        }
        DeviceRequest::Deploy {
            id,
            version,
            artifact,
        } => {
            validate_id(&id)?;
            // Bound memory and SSH input. The helper validates the installed destination.
            const MAX_ARTIFACT: u64 = 64 * 1024 * 1024;
            let meta = fs::metadata(&artifact).context("Inspect deployment artifact")?;
            ensure!(
                meta.is_file() && meta.len() <= MAX_ARTIFACT,
                "Artifact must be a regular file up to 64 MiB"
            );
            let content = fs::read(&artifact).context("Read deployment artifact")?;
            ensure!(
                content.len() as u64 <= MAX_ARTIFACT,
                "Artifact exceeds 32 MiB"
            );
            let mut body = config.request("deploy");
            body["id"] = id.into();
            body["framework_version"] = config.expected_version.clone().into();
            body["sha256"] = format!("{:x}", Sha256::digest(&content)).into();
            body["content_base64"] = STANDARD.encode(content).into();
            let version = version
                .filter(|v| !v.trim().is_empty())
                .context("Enter a deployment version")?;
            body["version"] = version.into();
            (body, 3)
        }
        DeviceRequest::Rollback { id } => {
            validate_id(&id)?;
            let mut body = config.request("rollback");
            body["id"] = id.into();
            (body, 4)
        }
        DeviceRequest::Logs { id } => {
            let mut body = config.request("logs");
            if let Some(id) = id {
                validate_id(&id)?;
                body["id"] = id.into();
            }
            return ssh::stream(config, "mosaic-device logs", body, cancelled, |bytes| {
                send(DeviceEvent::Output(bytes));
            });
        }
    };
    let reply = if event == 3 {
        let bytes = ssh::exchange_progress(config, body, cancelled, |sent, total| {
            send(DeviceEvent::Progress { sent, total });
        })?;
        parse_reply(&bytes)?
    } else {
        exchange(config, body, cancelled)?
    };
    send(match event {
        0 => DeviceEvent::Inventory(
            serde_json::from_value(reply).context("Invalid device inventory")?,
        ),
        1 => DeviceEvent::Metrics(serde_json::from_value(reply).context("Invalid device metrics")?),
        2 => DeviceEvent::Lifecycle(
            serde_json::from_value(reply).context("Invalid lifecycle response")?,
        ),
        3 => DeviceEvent::Deployed(
            serde_json::from_value(reply).context("Invalid deployment response")?,
        ),
        4 => DeviceEvent::RolledBack(
            serde_json::from_value(reply).context("Invalid rollback response")?,
        ),
        _ => unreachable!(),
    });
    Ok(())
}

fn validate_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            && id.as_bytes()[0].is_ascii_alphanumeric(),
        "Invalid installed item ID"
    );
    Ok(())
}

fn exchange(config: &DeviceConfig, body: Value, cancelled: &AtomicBool) -> Result<Value> {
    let bytes = ssh::exchange(config, body, cancelled)?;
    parse_reply(&bytes)
}

fn parse_reply(bytes: &[u8]) -> Result<Value> {
    let reply: Reply = serde_json::from_slice(bytes).context("Invalid device response")?;
    ensure!(
        reply.ok,
        "Device rejected request: {}",
        reply.error.unwrap_or_else(|| "unknown error".into())
    );
    reply.result.context("Device response has no result")
}

fn verify_identity(config: &DeviceConfig, cancelled: &AtomicBool) -> Result<Identity> {
    let reply = exchange(config, config.request("identity"), cancelled)?;
    let identity: Identity = serde_json::from_value(reply).context("Invalid device identity")?;
    ensure!(
        identity.device_id == config.expected_id,
        "Device identity does not match the configured ID"
    );
    ensure!(
        identity.framework_version == config.expected_version,
        "Device framework version does not match Studio"
    );
    ensure!(
        identity.protocol_version == 1,
        "Unsupported device management protocol"
    );
    Ok(identity)
}

/// Establish the verified remote shell used by the terminal session.
pub(crate) fn terminal_command(
    config: &DeviceConfig,
    cancelled: &AtomicBool,
) -> Result<(std::process::Command, Vec<u8>)> {
    config.validate()?;
    verify_identity(config, cancelled)?;
    ssh::terminal_command(config)
}

impl crate::Core {
    /// Load device settings using the current Studio database on the worker.
    pub fn load_device_config(&self) -> mpsc::Receiver<Result<Option<DeviceConfig>, String>> {
        self.device_settings_task(|store| store.device_config())
    }

    /// Validate and save connection metadata on the worker.
    pub fn save_device_config(&self, config: DeviceConfig) -> mpsc::Receiver<Result<(), String>> {
        self.device_settings_task(move |store| {
            config.validate()?;
            store.save_device_config(&config)
        })
    }

    fn device_settings_task<T: Send + 'static>(
        &self,
        operation: impl FnOnce(crate::storage::UserStore) -> Result<T> + Send + 'static,
    ) -> mpsc::Receiver<Result<T, String>> {
        let (sender, receiver) = mpsc::channel();
        let fallback = sender.clone();
        let path = self.store.clone();
        let wake = self.wake.clone();
        if let Err(error) = self.tasks.run_workflow(
            move || operation(path.open()?),
            move |result| {
                let _ = sender.send(result.map_err(|error| format!("{error:#}")));
                wake();
            },
        ) {
            let _ = fallback.send(Err(format!("{error:#}")));
        }
        receiver
    }
}
