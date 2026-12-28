use eframe::egui;
use studio_core::device::{DeviceKind, DeviceRequest, LifecycleAction};

use super::{Devices, form_text_edit};

impl Devices {
    pub(super) fn management(&mut self, ui: &mut egui::Ui) {
        let connected = self.connection.connected();
        ui.separator();
        ui.heading("Resources");
        if let Some(metrics) = &self.connection.metrics {
            ui.label(format!("CPU {:.1}%", metrics.cpu_percent));
            ui.label(format!(
                "Memory {} / {} MiB available",
                metrics.memory_available_bytes / 1_048_576,
                metrics.memory_total_bytes / 1_048_576
            ));
            ui.label(format!(
                "Storage {} / {} MiB available",
                metrics.storage_available_bytes / 1_048_576,
                metrics.storage_total_bytes / 1_048_576
            ));
        } else {
            ui.weak(if connected {
                "Waiting for resource metrics"
            } else {
                "Connect to view resource metrics"
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.heading("Installed applications and services");
            if ui
                .add_enabled(connected, egui::Button::new("Refresh"))
                .clicked()
            {
                self.connection.refresh_inventory();
            }
        });
        let items = self
            .connection
            .inventory
            .as_ref()
            .map(|inventory| inventory.items.clone());
        if let Some(items) = items {
            if items.is_empty() {
                ui.weak("No installed applications or services reported");
            }
            for item in items {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.strong(format!("{} ({:?}, {})", item.id, item.kind, item.version));
                    ui.horizontal_wrapped(|ui| {
                        for action in [
                            LifecycleAction::Start,
                            LifecycleAction::Stop,
                            LifecycleAction::Restart,
                        ] {
                            let enabled = connected
                                && !self.connection.operation_running
                                && item.kind == DeviceKind::Service
                                && item.actions.contains(&action);
                            if ui
                                .add_enabled(enabled, egui::Button::new(format!("{action:?}")))
                                .clicked()
                            {
                                self.connection.operation(DeviceRequest::Lifecycle {
                                    id: item.id.clone(),
                                    action,
                                });
                            }
                        }
                        if ui
                            .add_enabled(connected, egui::Button::new("Logs"))
                            .clicked()
                        {
                            self.connection.logs(Some(item.id.clone()));
                        }
                        if ui
                            .add_enabled(
                                connected
                                    && !self.connection.operation_running
                                    && item.actions.contains(&LifecycleAction::Deploy),
                                egui::Button::new("Deploy"),
                            )
                            .clicked()
                        {
                            self.deploy_id = Some(item.id.clone());
                            self.artifact.clear();
                            self.deploy_version.clear();
                        }
                        if ui
                            .add_enabled(
                                connected
                                    && !self.connection.operation_running
                                    && item.actions.contains(&LifecycleAction::Rollback),
                                egui::Button::new("Rollback"),
                            )
                            .clicked()
                        {
                            self.connection.operation(DeviceRequest::Rollback {
                                id: item.id.clone(),
                            });
                        }
                    });
                    if item.kind == DeviceKind::Application {
                        ui.weak("Application lifecycle is controlled by the Mosaic shell");
                    }
                });
            }
        } else {
            ui.weak(if connected {
                "Waiting for installed items"
            } else {
                "Connect to view installed items"
            });
        }
        if let Some(id) = self.deploy_id.clone() {
            let deploy_supported = self.connection.inventory.as_ref().is_some_and(|inventory| {
                inventory
                    .items
                    .iter()
                    .any(|item| item.id == id && item.actions.contains(&LifecycleAction::Deploy))
            });
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong(format!("Deploy {id}"));
                if !deploy_supported {
                    ui.weak("This item no longer supports deployment");
                }
                ui.label("Artifact path");
                form_text_edit(
                    ui,
                    egui::TextEdit::singleline(&mut self.artifact).desired_width(f32::INFINITY),
                );
                ui.label("Version");
                form_text_edit(ui, egui::TextEdit::singleline(&mut self.deploy_version));
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            connected
                                && deploy_supported
                                && !self.connection.operation_running
                                && !self.artifact.trim().is_empty()
                                && !self.deploy_version.trim().is_empty(),
                            egui::Button::new("Validate and Deploy"),
                        )
                        .clicked()
                    {
                        self.connection.operation(DeviceRequest::Deploy {
                            id: id.clone(),
                            version: Some(self.deploy_version.trim().into()),
                            artifact: self.artifact.trim().into(),
                        });
                        self.deploy_id = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.deploy_id = None;
                    }
                });
            });
        }
        if self.connection.operation_running {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if self.connection.operation_cancelling {
                    "Cancelling device operation"
                } else {
                    "Device operation in progress"
                });
                if ui
                    .add_enabled(
                        !self.connection.operation_cancelling,
                        egui::Button::new("Cancel Operation"),
                    )
                    .clicked()
                {
                    self.connection.cancel_operation();
                }
            });
            if let Some((sent, total)) = self.connection.progress
                && total > 0
            {
                ui.label(if sent < total {
                    "Sending artifact"
                } else {
                    "Waiting for target validation and deployment"
                });
                ui.add(egui::ProgressBar::new(sent as f32 / total as f32).show_percentage());
            }
        }
        ui.separator();
        ui.heading("Live logs");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    connected && !self.connection.log_running,
                    egui::Button::new("Device Logs"),
                )
                .clicked()
            {
                self.connection.logs(None);
            }
            if ui
                .add_enabled(self.connection.log_running, egui::Button::new("Stop Logs"))
                .clicked()
            {
                self.connection.stop_logs();
            }
        });
        if !self.connection.logs.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("device-logs")
                .max_height(180.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(&self.connection.logs).monospace())
                            .selectable(true),
                    );
                });
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(connected, egui::Button::new("Remote Terminal"))
                .clicked()
            {
                self.open_terminal(ui.ctx());
            }
            ui.add_enabled(false, egui::Button::new("Debug"));
            ui.add_enabled(false, egui::Button::new("Flash Image"));
        });
        ui.weak(
            "Debugging is limited to terminal and logs. Image flashing is a separate workflow.",
        );
    }
}
