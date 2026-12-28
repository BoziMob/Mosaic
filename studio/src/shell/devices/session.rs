use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};

use studio_core::{
    Core,
    device::{
        DeviceClient, DeviceConfig, DeviceEvent, DeviceRequest, DeviceTask, Identity, Inventory,
        Metrics,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Connect,
    Inventory,
    Metrics,
    Operation,
    Logs,
}

struct Running {
    kind: Job,
    task: DeviceTask,
}

#[derive(Default)]
pub(super) struct Connection {
    pub config: Option<DeviceConfig>,
    pub identity: Option<Identity>,
    pub inventory: Option<Inventory>,
    pub metrics: Option<Metrics>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub logs: String,
    pub log_running: bool,
    pub operation_running: bool,
    pub operation_cancelling: bool,
    pub progress: Option<(usize, usize)>,
    jobs: Vec<Running>,
    next_metrics: Option<Instant>,
    settings: Option<Receiver<Result<Option<DeviceConfig>, String>>>,
    saving: Option<Receiver<Result<(), String>>>,
    initialized: bool,
}

impl Connection {
    pub fn initialize(&mut self, core: &Core) {
        if !self.initialized {
            self.initialized = true;
            self.settings = Some(core.load_device_config());
        }
    }

    pub fn save(&mut self, config: DeviceConfig, core: &Core) {
        if self.saving.is_some() {
            return;
        }
        if let Err(error) = DeviceClient::new(config.clone()) {
            self.error = Some(error.to_string());
            return;
        }
        let receiver = core.save_device_config(config.clone());
        self.config = Some(config.clone());
        self.saving = Some(receiver);
    }

    pub fn connecting(&self) -> bool {
        self.running(Job::Connect)
    }

    pub fn loading_settings(&self) -> bool {
        self.settings.is_some()
    }

    pub fn connected(&self) -> bool {
        self.identity.is_some()
    }

    fn running(&self, kind: Job) -> bool {
        self.jobs.iter().any(|job| job.kind == kind)
    }

    pub fn connect(&mut self, config: DeviceConfig) {
        self.disconnect();
        self.config = Some(config);
        self.start(Job::Connect, DeviceRequest::Connect);
    }

    pub fn disconnect(&mut self) {
        let interrupted = self.operation_running;
        for job in self.jobs.drain(..) {
            job.task.cancel();
        }
        self.identity = None;
        self.inventory = None;
        self.metrics = None;
        self.next_metrics = None;
        self.log_running = false;
        self.operation_running = false;
        self.operation_cancelling = false;
        self.progress = None;
        self.error = None;
        self.notice = None;
        self.logs.clear();
        if interrupted {
            self.notice = Some(
                "The target may have completed the interrupted operation. Reconnect to check its state."
                    .into(),
            );
        }
    }

    fn start(&mut self, kind: Job, request: DeviceRequest) {
        if self.running(kind) {
            return;
        }
        let result = self
            .config
            .clone()
            .ok_or_else(|| "Configure a device connection first".to_string())
            .and_then(|config| DeviceClient::new(config).map_err(|error| error.to_string()))
            .and_then(|client| {
                client
                    .start(request, || {})
                    .map_err(|error| error.to_string())
            });
        match result {
            Ok(task) => self.jobs.push(Running { kind, task }),
            Err(error) => self.error = Some(error),
        }
    }

    pub fn operation(&mut self, request: DeviceRequest) {
        if self.connected() && !self.running(Job::Operation) {
            self.error = None;
            self.notice = None;
            self.progress = None;
            self.start(Job::Operation, request);
            self.operation_running = self.running(Job::Operation);
        }
    }

    pub fn cancel_operation(&mut self) {
        if let Some(job) = self.jobs.iter().find(|job| job.kind == Job::Operation) {
            job.task.cancel();
            self.operation_cancelling = true;
        }
    }

    pub fn refresh_inventory(&mut self) {
        if self.connected() {
            self.start(Job::Inventory, DeviceRequest::Inventory);
        }
    }

    pub fn logs(&mut self, id: Option<String>) {
        self.stop_logs();
        self.logs.clear();
        if self.connected() {
            self.start(Job::Logs, DeviceRequest::Logs { id });
            self.log_running = self.running(Job::Logs);
        }
    }

    pub fn stop_logs(&mut self) {
        self.jobs.retain(|job| {
            if job.kind == Job::Logs {
                job.task.cancel();
                false
            } else {
                true
            }
        });
        self.log_running = false;
    }

    pub fn poll(&mut self) {
        if let Some(receiver) = &self.settings {
            match receiver.try_recv() {
                Ok(Ok(config)) => {
                    if self.config.is_none() {
                        self.config = config;
                    }
                    self.settings = None;
                }
                Ok(Err(error)) => {
                    self.error = Some(format!("Loading device settings: {error}"));
                    self.settings = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.settings = None,
            }
        }
        if let Some(receiver) = &self.saving {
            match receiver.try_recv() {
                Ok(Ok(())) => {
                    self.notice = Some("Connection settings saved".into());
                    self.saving = None;
                }
                Ok(Err(error)) => {
                    self.error = Some(format!("Saving device settings: {error}"));
                    self.saving = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.error = Some("Device settings worker stopped".into());
                    self.saving = None;
                }
            }
        }
        let mut events = Vec::new();
        let mut index = 0;
        while index < self.jobs.len() {
            let job = &self.jobs[index];
            let mut done = false;
            // Bound work per frame even if the journal is producing data continuously.
            for _ in 0..128 {
                let event = match job.task.try_recv() {
                    Some(event) => event,
                    None if job.task.finished() => job.task.try_recv().unwrap_or_else(|| {
                        DeviceEvent::Failed("The device worker stopped unexpectedly".into())
                    }),
                    None => break,
                };
                done |= matches!(event, DeviceEvent::Finished | DeviceEvent::Failed(_));
                events.push((job.kind, event));
                if done {
                    break;
                }
            }
            if done {
                self.jobs.swap_remove(index);
            } else {
                index += 1;
            }
        }
        let mut refresh = false;
        let mut connection_error = None;
        for (kind, event) in events {
            match event {
                DeviceEvent::Connected(identity) if kind == Job::Connect => {
                    self.identity = Some(identity);
                    self.error = None;
                    self.notice = Some("Device connected".into());
                    refresh = true;
                    self.next_metrics = Some(Instant::now());
                }
                DeviceEvent::Inventory(inventory) => self.inventory = Some(inventory),
                DeviceEvent::Metrics(metrics) => self.metrics = Some(metrics),
                DeviceEvent::Output(bytes) if kind == Job::Logs => {
                    self.logs.push_str(&String::from_utf8_lossy(&bytes));
                    trim_log(&mut self.logs);
                }
                DeviceEvent::Progress { sent, total } if kind == Job::Operation => {
                    self.progress = Some((sent, total));
                }
                DeviceEvent::Lifecycle(result) => {
                    self.notice = Some(format!("{}: {}", result.id, result.state));
                    refresh = true;
                }
                DeviceEvent::Deployed(result) => {
                    self.notice = Some(format!("Deployed {} ({})", result.id, result.version));
                    refresh = true;
                }
                DeviceEvent::RolledBack(result) => {
                    self.notice = Some(format!("Rolled back {} ({})", result.id, result.version));
                    refresh = true;
                }
                DeviceEvent::Failed(error) => {
                    if kind == Job::Connect || kind == Job::Metrics {
                        connection_error = Some(error);
                    } else {
                        self.error = Some(error);
                    }
                    if kind == Job::Logs {
                        self.log_running = false;
                    }
                    if kind == Job::Operation {
                        self.operation_running = false;
                        self.operation_cancelling = false;
                    }
                }
                DeviceEvent::Finished => {
                    if kind == Job::Logs {
                        self.log_running = false;
                    }
                    if kind == Job::Operation {
                        self.operation_running = false;
                        if self.operation_cancelling {
                            self.notice = Some(
                                "Cancellation requested. The target may have completed the operation. Refreshing device state."
                                    .into(),
                            );
                            refresh = true;
                        }
                        self.operation_cancelling = false;
                    }
                }
                _ => {}
            }
        }
        if let Some(error) = connection_error {
            self.disconnect();
            self.error = Some(error);
        }
        if refresh {
            self.refresh_inventory();
        }
        if self.connected() && self.next_metrics.is_some_and(|time| Instant::now() >= time) {
            self.start(Job::Metrics, DeviceRequest::Metrics);
            self.next_metrics = Some(Instant::now() + Duration::from_secs(3));
        }
    }

    pub fn needs_poll(&self) -> bool {
        self.connected()
            || !self.jobs.is_empty()
            || self.settings.is_some()
            || self.saving.is_some()
    }
}

fn trim_log(log: &mut String) {
    const LIMIT: usize = 128 * 1024;
    if log.len() > LIMIT {
        let mut end = log.len() - LIMIT;
        while !log.is_char_boundary(end) {
            end += 1;
        }
        log.drain(..end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_retention_preserves_utf8_and_bounds_memory() {
        let mut log = "æ".repeat(100_000);
        trim_log(&mut log);
        assert!(log.len() <= 128 * 1024);
        assert!(log.chars().all(|character| character == 'æ'));
    }

    #[test]
    fn disconnect_clears_live_state_and_keeps_configuration() {
        let mut connection = Connection {
            logs: "previous logs".into(),
            error: Some("failure".into()),
            ..Default::default()
        };
        connection.disconnect();
        assert!(!connection.connected());
        assert!(!connection.needs_poll());
        assert!(connection.error.is_none());
    }
}
