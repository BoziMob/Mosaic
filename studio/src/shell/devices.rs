mod config;
pub(super) mod flashing;
mod management;
mod session;

use super::{Studio, command_row, forms::form_text_edit};
use eframe::egui;
use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};
use studio_core::{
    Availability, Command, Core, QemuState,
    discovery::DiscoveredDevice,
    terminal::{Session, Shell, Size, Status},
};

use config::Draft;
use session::Connection;

#[derive(Default)]
enum Discovery {
    #[default]
    Idle,
    Scanning(Receiver<Result<Vec<DiscoveredDevice>, String>>),
    Complete(Result<Vec<DiscoveredDevice>, String>),
}

impl Discovery {
    fn refresh(&mut self, core: &Core) {
        if !self.scanning() && !core.state().shutting_down() {
            *self = Self::Scanning(core.discover_devices());
        }
    }

    fn scanning(&self) -> bool {
        matches!(self, Self::Scanning(_))
    }

    fn poll(&mut self) {
        if let Self::Scanning(receiver) = self {
            *self = Self::Complete(match receiver.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("The discovery worker stopped".into()),
            });
        }
    }

    fn show(&self, ui: &mut egui::Ui) {
        match self {
            Self::Idle => {}
            Self::Scanning(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Checking mounted filesystems");
                });
            }
            Self::Complete(Ok(devices)) if devices.is_empty() => {
                ui.strong("No mounted devices discovered");
                ui.label("Mount a Mosaic root filesystem and refresh discovery.");
            }
            Self::Complete(Ok(devices)) => {
                for device in devices {
                    ui.label(device.root.display().to_string());
                    if let Some(version) = &device.version {
                        ui.weak(format!("Mosaic OS version {version}"));
                    }
                }
            }
            Self::Complete(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, "Discovery failed");
                ui.label(error);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Devices {
    open: bool,
    discovery: Discovery,
    pub(super) flash: flashing::FlashUi,
    connection: Connection,
    draft: Draft,
    draft_loaded: bool,
    deploy_id: Option<String>,
    artifact: String,
    deploy_version: String,
    terminal_open: bool,
    terminal: Option<Session>,
    terminal_view: super::terminal::view::View,
    terminal_error: Option<String>,
    qemu_ssh: bool,
    qemu_port: String,
}

impl Devices {
    pub(super) fn is_open(&self) -> bool {
        self.open || self.terminal_open || self.flash.modal_open()
    }

    pub(super) fn open(&mut self, core: &Core) {
        if !self.open {
            self.open = true;
            self.discovery.refresh(core);
        }
    }

    fn poll(&mut self, ctx: &egui::Context, core: &Core) {
        self.discovery.poll();
        self.connection.initialize(core);
        let was_connected = self.connection.connected();
        self.connection.poll();
        if was_connected && !self.connection.connected() {
            if let Some(session) = self.terminal.take() {
                session.stop();
            }
            self.terminal_open = false;
            self.terminal_error = None;
            self.deploy_id = None;
        }
        if !self.draft_loaded
            && let Some(config) = &self.connection.config
        {
            self.draft = Draft::from_config(config);
            self.draft_loaded = true;
        }
        if self.connection.needs_poll() || self.discovery.scanning() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }

    fn disconnect(&mut self) {
        if let Some(session) = self.terminal.take() {
            session.stop();
        }
        self.terminal_open = false;
        self.terminal_error = None;
        self.connection.disconnect();
        self.deploy_id = None;
    }

    pub(super) fn shutdown(&mut self) {
        self.flash.cancel();
        if let Some(session) = &self.terminal {
            session.stop();
        }
        self.connection.disconnect();
    }

    pub(super) fn launch_qemu(&mut self, core: &mut Core) {
        if self.qemu_ssh {
            if let Ok(port) = self.qemu_port.parse::<u16>()
                && port != 0
            {
                core.launch_qemu_with_ssh(Some(port));
            } else {
                self.connection.error = Some("Enter a port between 1 and 65535".into());
            }
        } else {
            core.execute(Command::LaunchQemu);
        }
    }

    fn open_terminal(&mut self, ctx: &egui::Context) {
        self.open = false;
        self.terminal_open = true;
        self.terminal_error = None;
        if self
            .terminal
            .as_ref()
            .is_some_and(|session| session.status().active())
        {
            return;
        }
        let Some(config) = self.connection.config.clone() else {
            return;
        };
        let ctx = ctx.clone();
        match Session::start(
            Shell::Remote(config),
            Size {
                rows: 24,
                columns: 100,
            },
            move || ctx.request_repaint(),
        ) {
            Ok(session) => {
                self.terminal = Some(session);
                self.terminal_view = Default::default();
                self.terminal_view.focus_on_start();
            }
            Err(error) => self.terminal_error = Some(error.to_string()),
        }
    }

    fn show_controls(
        &mut self,
        ui: &mut egui::Ui,
        core: &Core,
        launch: Availability,
        flash_enabled: bool,
    ) -> Option<Command> {
        self.flash.show(ui, core, flash_enabled);
        ui.separator();
        if matches!(self.discovery, Discovery::Idle) {
            self.discovery.refresh(core);
        }
        self.discovery.poll();
        ui.heading("Discovery");
        ui.label("Discovery checks mounted Mosaic root filesystems.");
        egui::Frame::group(ui.style()).show(ui, |ui| self.discovery.show(ui));
        if ui
            .add_enabled(
                !self.discovery.scanning() && !core.state().shutting_down(),
                egui::Button::new("Refresh Discovery"),
            )
            .clicked()
        {
            self.discovery.refresh(core);
        }
        ui.checkbox(&mut self.qemu_ssh, "Forward QEMU SSH to localhost");
        if self.qemu_ssh {
            if self.qemu_port.is_empty() {
                self.qemu_port = "2222".into();
            }
            ui.horizontal(|ui| {
                ui.label("Host port");
                form_text_edit(ui, egui::TextEdit::singleline(&mut self.qemu_port));
            });
        }
        let valid_port =
            !self.qemu_ssh || self.qemu_port.parse::<u16>().is_ok_and(|port| port != 0);
        if !valid_port {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Enter a port between 1 and 65535",
            );
        }
        let command = Command::LaunchQemu;
        let launch = if valid_port {
            launch
        } else {
            Availability::Disabled("Enter a valid SSH port")
        };
        let chosen = command_row(ui, command, launch, command.title(), |button| button)
            .clicked()
            .then_some(command);
        match &core.state().qemu {
            QemuState::Idle => {
                if let Availability::Disabled(reason) = launch {
                    ui.weak(reason);
                }
            }
            QemuState::Starting => {
                ui.spinner();
                ui.label("Starting QEMU");
            }
            QemuState::Running => {
                ui.label("QEMU is running in a separate window.");
            }
            QemuState::Failed(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        }
        ui.separator();
        self.connection_fields(ui, core);
        self.management(ui);
        chosen
    }
}

impl Studio {
    pub(super) fn show_device_controls(&mut self, ui: &mut egui::Ui) -> Option<Command> {
        self.devices.poll(ui.ctx(), &self.core);
        let launch = self.availability(Command::LaunchQemu);
        let flash_enabled = self.quit == super::shutdown::Quit::Idle
            && !self.editor.close_pending()
            && !self.core.state().shutting_down();
        self.devices
            .show_controls(ui, &self.core, launch, flash_enabled)
    }

    pub(super) fn show_devices(&mut self, ctx: &egui::Context) -> Option<Command> {
        if self.devices.open || self.devices.connection.needs_poll() {
            self.devices.poll(ctx, &self.core);
        }
        if self.devices.terminal_open {
            let mut close = false;
            egui::Modal::new(egui::Id::new("device-terminal")).show(ctx, |ui| {
                let size = ctx.content_rect().size() - egui::Vec2::splat(36.0);
                ui.set_width(size.x.clamp(200.0, 850.0));
                ui.set_height(size.y.clamp(140.0, 500.0));
                ui.horizontal(|ui| {
                    ui.heading("Remote Terminal");
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                    if ui.button("Stop").clicked()
                        && let Some(session) = &self.devices.terminal
                    {
                        session.stop();
                    }
                });
                if let Some(error) = &self.devices.terminal_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if let Some(session) = &self.devices.terminal {
                    match session.status() {
                        Status::Failed(error) => {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        Status::Starting => {
                            ui.label("Connecting");
                        }
                        Status::Stopped => {
                            ui.label("Terminal stopped");
                        }
                        Status::Exited(exit) => {
                            ui.label(format!("Terminal exited ({exit})"));
                        }
                        _ => {}
                    }
                    if let Some(result) =
                        self.devices
                            .terminal_view
                            .show(ui, "remote-device", session)
                    {
                        self.devices.terminal_error = result.err();
                    }
                }
            });
            if close {
                if let Some(session) = self.devices.terminal.take() {
                    session.stop();
                }
                self.devices.terminal_open = false;
            }
        }
        if !self.devices.open {
            return None;
        }
        let mut close = false;
        let mut chosen = None;
        let modal = egui::Modal::new(egui::Id::new("devices")).show(ctx, |ui| {
            let size = ctx.content_rect().size() - egui::Vec2::splat(36.0);
            ui.set_width(size.x.clamp(200.0, 700.0));
            ui.set_max_height(size.y.clamp(140.0, 560.0));
            ui.horizontal(|ui| {
                ui.heading("Devices");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("Close").clicked();
                });
            });
            egui::ScrollArea::vertical().show(ui, |ui| {
                chosen = self.show_device_controls(ui);
            });
        });
        if close || modal.should_close() {
            self.devices.open = false;
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{frame, test_studio, text_position};
    use studio_core::device::{DeviceKind, Identity, InstalledItem, Inventory, LifecycleAction};

    #[test]
    fn connection_draft_requires_a_valid_port() {
        let mut draft = Draft::default();
        draft.port = "0".into();
        assert!(draft.config().is_err());
        draft.port = "65536".into();
        assert!(draft.config().is_err());
        draft.port = "2222".into();
        assert_eq!(draft.config().unwrap().port, 2222);
    }

    #[test]
    fn management_uses_only_advertised_actions() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let (mut studio, _dir) = test_studio(&ctx);
        studio.devices.connection.identity = Some(Identity {
            device_id: "test".into(),
            hostname: "device".into(),
            framework_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: 1,
            profile: "dev".into(),
        });
        studio.devices.connection.inventory = Some(Inventory {
            items: vec![InstalledItem {
                id: "sensor".into(),
                kind: DeviceKind::Service,
                version: "1".into(),
                unit: Some("sensor.service".into()),
                actions: vec![LifecycleAction::Restart],
            }],
        });
        let output = frame(&ctx, vec![], |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| studio.devices.management(ui));
        });
        text_position(&output, "Installed applications and services");
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        for (label, disabled) in [
            ("Start", true),
            ("Stop", true),
            ("Restart", false),
            ("Deploy", true),
            ("Rollback", true),
        ] {
            let (_, node) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("Missing action {label}"));
            assert_eq!(node.is_disabled(), disabled, "{label}");
        }
    }
}
