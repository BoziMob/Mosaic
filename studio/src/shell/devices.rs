use super::{Studio, command_row};
use eframe::egui;
use std::sync::mpsc::{Receiver, TryRecvError};
use studio_core::{Availability, Command, Core, QemuState, discovery::DiscoveredDevice};

const DEFERRED_ACTIONS: [&str; 8] = [
    "Connect",
    "Deploy",
    "App / Service Control",
    "Live Logs",
    "Terminal",
    "Monitor",
    "Debug",
    "Flash Image",
];

#[derive(Default)]
enum Discovery {
    #[default]
    Idle,
    Scanning(Receiver<Result<Vec<DiscoveredDevice>, String>>),
    Complete(Result<Vec<DiscoveredDevice>, String>),
}

impl Discovery {
    fn ensure_started(&mut self, core: &Core) {
        if matches!(self, Self::Idle) && !core.state().shutting_down() {
            self.refresh(core);
        }
    }

    fn refresh(&mut self, core: &Core) {
        if !self.scanning() {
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
                    ui.label("Checking mounted filesystems…");
                });
            }
            Self::Complete(Ok(devices)) if devices.is_empty() => {
                ui.strong("No devices discovered");
                ui.label("Mount a Mosaic device’s root filesystem and refresh discovery.");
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
}

impl Devices {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn open(&mut self, core: &Core) {
        if !self.open {
            self.open = true;
            self.discovery.refresh(core);
        }
    }

    fn show_controls(
        &mut self,
        ui: &mut egui::Ui,
        core: &Core,
        launch: Availability,
    ) -> Option<Command> {
        self.discovery.ensure_started(core);
        self.discovery.poll();
        let mut chosen = None;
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

        ui.separator();
        let command = Command::LaunchQemu;
        if command_row(ui, command, launch, command.title(), |button| button).clicked() {
            chosen = Some(command);
        }
        match &core.state().qemu {
            QemuState::Idle => {
                if let Availability::Disabled(reason) = launch {
                    ui.weak(reason);
                }
            }
            QemuState::Starting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Starting QEMU…");
                });
            }
            QemuState::Running => {
                ui.label("QEMU is running in a separate window.");
            }
            QemuState::Failed(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        }

        ui.separator();
        ui.heading("Device Actions");
        ui.label("Remote device actions and flashing are unavailable in this release.");
        ui.horizontal_wrapped(|ui| {
            for label in DEFERRED_ACTIONS {
                ui.add_enabled(false, egui::Button::new(label));
            }
        });
        chosen
    }
}

impl Studio {
    pub(super) fn show_device_controls(&mut self, ui: &mut egui::Ui) -> Option<Command> {
        let launch = self.availability(Command::LaunchQemu);
        self.devices.show_controls(ui, &self.core, launch)
    }

    pub(super) fn show_devices(&mut self, ctx: &egui::Context) -> Option<Command> {
        if !self.devices.open {
            self.devices.discovery.poll();
            return None;
        }
        let mut close = false;
        let mut chosen = None;
        let modal = egui::Modal::new(egui::Id::new("devices")).show(ctx, |ui| {
            let size = ctx.content_rect().size() - egui::Vec2::splat(36.0);
            ui.set_width(size.x.clamp(200.0, 700.0));
            // The modal reuses its previous height. Let the scroll area grow when content changes.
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
    use super::super::tests::{finish_work, frame, test_studio, text_position};
    use super::*;
    use std::time::{Duration, Instant};
    use studio_core::Template;

    #[test]
    fn inline_controls_share_discovery_and_do_not_retry_completed_results() {
        let ctx = egui::Context::default();
        let (mut studio, _dir) = test_studio(&ctx);
        let (sender, receiver) = std::sync::mpsc::channel();
        studio.devices.discovery = Discovery::Scanning(receiver);
        sender.send(Err("Discovery unavailable".into())).unwrap();

        let output = frame(&ctx, vec![], |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert_eq!(studio.show_device_controls(ui), None);
            });
        });
        text_position(&output, "Discovery unavailable");
        studio.devices.discovery.ensure_started(&studio.core);
        assert!(matches!(
            studio.devices.discovery,
            Discovery::Complete(Err(_))
        ));

        studio.devices.open(&studio.core);
        assert!(studio.devices.discovery.scanning());
    }

    #[test]
    fn devices_shows_discovery_results_and_disables_remote_actions() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let (mut studio, _dir) = test_studio(&ctx);
        studio.devices = Devices {
            open: true,
            discovery: Discovery::Complete(Ok(Vec::new())),
        };
        frame(&ctx, vec![], |ctx| {
            studio.show_devices(ctx);
        });
        let output = frame(&ctx, vec![], |ctx| {
            assert_eq!(studio.show_devices(ctx), None);
        });
        text_position(&output, "No devices discovered");

        studio.devices.discovery = Discovery::Complete(Ok(vec![DiscoveredDevice {
            root: "/Volumes/mosaic-test-root".into(),
            version: Some("0.1.0".into()),
        }]));
        let output = frame(&ctx, vec![], |ctx| {
            assert_eq!(studio.show_devices(ctx), None);
        });
        text_position(&output, "/Volumes/mosaic-test-root");
        text_position(&output, "Mosaic OS version 0.1.0");
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        for label in DEFERRED_ACTIONS.into_iter().chain(["Launch QEMU"]) {
            let (_, node) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("Missing action {label}"));
            assert!(node.is_disabled(), "{label} should be disabled");
        }
    }

    #[test]
    fn devices_expands_for_a_launch_error_in_the_default_window() {
        let ctx = egui::Context::default();
        let (mut studio, dir) = test_studio(&ctx);
        studio.core.create_project(
            dir.path().join("Kitchen Display"),
            "Kitchen Display".into(),
            Template::Empty,
        );
        finish_work(&mut studio);
        studio.devices = Devices {
            open: true,
            discovery: Discovery::Complete(Ok(Vec::new())),
        };
        let modal_rect =
            || ctx.memory(|memory| memory.area_rect(egui::Id::new("devices")).unwrap());
        for _ in 0..2 {
            frame(&ctx, vec![], |ctx| {
                studio.show_devices(ctx);
            });
        }
        let initial_height = modal_rect().height();

        assert_eq!(
            studio.core.execute(Command::LaunchQemu),
            Some(studio_core::Effect::Devices)
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while studio.core.state().qemu == QemuState::Starting {
            studio.core.drain();
            assert!(Instant::now() < deadline, "QEMU worker timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        let QemuState::Failed(error) = &studio.core.state().qemu else {
            panic!("expected a missing-export error");
        };
        let error = error.clone();

        frame(&ctx, vec![], |ctx| {
            studio.show_devices(ctx);
        });
        let output = frame(&ctx, vec![], |ctx| {
            studio.show_devices(ctx);
        });
        let modal = modal_rect();
        assert!(modal.height() > initial_height);
        assert!(modal.width() > 650.0);
        assert!(modal.contains(text_position(&output, &error)));
        for label in DEFERRED_ACTIONS {
            assert!(modal.contains(text_position(&output, label)));
        }

        let compact = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(340.0, 360.0));
        for _ in 0..2 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(compact),
                    ..Default::default()
                },
                |ctx| {
                    studio.show_devices(ctx);
                },
            );
        }
        assert!(compact.contains_rect(modal_rect()));
    }
}
