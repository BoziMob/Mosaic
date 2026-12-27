use std::path::PathBuf;

use eframe::egui;
use studio_core::{Core, device::DeviceConfig};

use super::{Devices, form_text_edit};

pub(super) struct Draft {
    host: String,
    pub(super) port: String,
    user: String,
    identity: String,
    known_hosts: String,
    expected_id: String,
    expected_version: String,
}

impl Default for Draft {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        Self {
            host: String::new(),
            port: "22".into(),
            user: String::new(),
            identity: String::new(),
            known_hosts: home.join(".ssh/known_hosts").display().to_string(),
            expected_id: String::new(),
            expected_version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}

impl Draft {
    pub(super) fn from_config(config: &DeviceConfig) -> Self {
        Self {
            host: config.host.clone(),
            port: config.port.to_string(),
            user: config.user.clone(),
            identity: config
                .identity_file
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            known_hosts: config.known_hosts_file.display().to_string(),
            expected_id: config.expected_id.clone(),
            expected_version: config.expected_version.clone(),
        }
    }

    pub(super) fn config(&self) -> Result<DeviceConfig, String> {
        let port = self
            .port
            .parse::<u16>()
            .map_err(|_| "Enter a valid SSH port".to_string())?;
        if port == 0 {
            return Err("Enter an SSH port between 1 and 65535".into());
        }
        Ok(DeviceConfig {
            host: self.host.trim().into(),
            port,
            user: self.user.trim().into(),
            identity_file: (!self.identity.trim().is_empty()).then(|| self.identity.trim().into()),
            known_hosts_file: self.known_hosts.trim().into(),
            expected_id: self.expected_id.trim().into(),
            expected_version: self.expected_version.trim().into(),
        })
    }
}

impl Devices {
    pub(super) fn connection_fields(&mut self, ui: &mut egui::Ui, core: &Core) {
        ui.heading("Connection");
        if self.connection.loading_settings() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading connection settings");
            });
        }
        let editable = !self.connection.connected()
            && !self.connection.connecting()
            && !self.connection.loading_settings();
        ui.add_enabled_ui(editable, |ui| {
            for (label, value, hint) in [
                ("SSH host", &mut self.draft.host, "Host or address"),
                ("SSH port", &mut self.draft.port, "22"),
                ("SSH user", &mut self.draft.user, "User name"),
                ("Identity file", &mut self.draft.identity, "Optional private key path"),
                ("Known hosts file", &mut self.draft.known_hosts, "Path to known_hosts"),
                ("Expected device ID", &mut self.draft.expected_id, "Device identity"),
                ("Framework version", &mut self.draft.expected_version, "Exact Mosaic version"),
            ] {
                ui.label(label);
                form_text_edit(ui, egui::TextEdit::singleline(value).hint_text(hint).desired_width(f32::INFINITY));
            }
            ui.weak("The host must already be trusted in the known hosts file. SSH handles authentication.");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Connect").clicked() {
                    match self.draft.config() {
                        Ok(config) => {
                            self.draft_loaded = true;
                            self.connection.connect(config);
                        }
                        Err(error) => self.connection.error = Some(error),
                    }
                }
                if ui.button("Save Connection").clicked() {
                    match self.draft.config() {
                        Ok(config) => {
                            self.draft_loaded = true;
                            self.connection.save(config, core);
                        }
                        Err(error) => self.connection.error = Some(error),
                    }
                }
            });
        });
        if self.connection.connecting() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Verifying device identity and compatibility");
            });
            if ui.button("Cancel Connection").clicked() {
                self.disconnect();
            }
        }
        if let Some(identity) = &self.connection.identity {
            ui.strong("Connected");
            ui.label(format!("{} ({})", identity.hostname, identity.device_id));
            ui.label(format!(
                "Mosaic {} ({})",
                identity.framework_version, identity.profile
            ));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Disconnect").clicked() {
                    self.disconnect();
                }
                if ui.button("Reconnect").clicked() {
                    let config = self.connection.config.clone();
                    self.disconnect();
                    if let Some(config) = config {
                        self.connection.connect(config);
                    }
                }
            });
        } else if !self.connection.connecting() {
            ui.weak("Disconnected");
        }
        if let Some(error) = &self.connection.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if let Some(notice) = &self.connection.notice {
            ui.label(notice);
        }
    }
}
