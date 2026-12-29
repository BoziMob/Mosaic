use eframe::egui;
use studio_core::{
    Core, Profile,
    flash::{FlashFailure, FlashPhase, FlashPlan, FlashProgress, RemovableMedia},
    flash_jobs::{FlashJob, FlashOptions},
};

mod dialogs;
#[cfg(test)]
mod tests;

use dialogs::review_dialog;
pub(in crate::shell) use dialogs::stop_dialog;

const INTERRUPTED_MEDIA: &str =
    "The card may be partially written and unbootable. Flash it again before use.";

#[derive(PartialEq, Eq)]
struct Scope {
    session: u64,
    target: String,
    profile: Profile,
    variant: Option<String>,
}

#[derive(Default)]
enum Inventory {
    #[default]
    Idle,
    Scanning(FlashJob<FlashOptions>),
    Ready(FlashOptions),
    Failed(String),
}

#[derive(Default)]
enum Stage {
    #[default]
    Selecting,
    Checking(FlashJob<FlashPlan>),
    Review(Box<FlashPlan>),
    Writing(FlashJob<()>),
}

impl Stage {
    fn selecting(&self) -> bool {
        matches!(self, Self::Selecting)
    }
}

#[derive(Default)]
pub(in crate::shell) struct FlashUi {
    scope: Option<Scope>,
    inventory: Inventory,
    image: Option<usize>,
    card: Option<usize>,
    stage: Stage,
    progress: Option<FlashProgress>,
    outcome: Option<Result<(), FlashFailure>>,
    ask_cancel: bool,
}

impl FlashUi {
    pub(in crate::shell) fn flashing(&self) -> bool {
        matches!(self.stage, Stage::Writing(_))
    }

    pub(in crate::shell) fn modal_open(&self) -> bool {
        matches!(self.stage, Stage::Review(_)) || self.ask_cancel
    }

    pub(in crate::shell) fn status(&self) -> Option<&'static str> {
        match &self.stage {
            Stage::Writing(job) if job.cancelling() => Some("Stopping SD card flash"),
            Stage::Writing(_) => Some("SD card flash in progress"),
            Stage::Checking(_) => Some("Checking SD card image"),
            _ => match &self.outcome {
                Some(Ok(())) => Some("SD card flash complete"),
                Some(Err(error)) if error.media_may_be_modified => Some("Check the SD card"),
                Some(Err(error)) if error.cancelled => Some("SD card flash cancelled"),
                Some(Err(_)) => Some("SD card flash failed"),
                None => None,
            },
        }
    }

    pub(in crate::shell) fn cancel(&mut self) {
        self.ask_cancel = false;
        match &self.stage {
            Stage::Writing(job) => job.cancel(),
            Stage::Checking(_) => {
                self.stage = Stage::Selecting;
                self.outcome = Some(Err(FlashFailure {
                    message: "The image and card check was cancelled".into(),
                    cancelled: true,
                    media_may_be_modified: false,
                }));
            }
            _ => self.stage = Stage::Selecting,
        }
    }

    fn set_target(&mut self, core: &Core, target: Option<String>) {
        let state = core.state();
        let scope = target
            .zip(state.project.as_ref())
            .map(|(target, project)| Scope {
                session: state.session,
                target,
                variant: project.workspace.variant.clone(),
                profile: project.workspace.profile,
            });
        if self.scope != scope {
            self.scope = scope;
            self.inventory = Inventory::Idle;
            self.image = None;
            self.card = None;
            if !self.flashing() {
                self.cancel();
            }
        }
    }

    fn sync_scope(&mut self, core: &Core) {
        let targets = hardware_targets(core);
        let target = self
            .scope
            .as_ref()
            .filter(|scope| scope.session == core.state().session)
            .map(|scope| &scope.target)
            .filter(|target| targets.contains(target))
            .or_else(|| (targets.len() == 1).then(|| targets[0]));
        self.set_target(core, target.cloned());
    }

    pub(in crate::shell) fn poll(&mut self, core: &Core) {
        self.sync_scope(core);
        if let Inventory::Scanning(job) = &self.inventory
            && let Some(result) = job.poll()
        {
            self.inventory = match result {
                Ok(options) => Inventory::Ready(options),
                Err(error) => Inventory::Failed(error.message),
            };
        }

        match &self.stage {
            Stage::Checking(job) => {
                if let Some(result) = job.poll() {
                    self.stage = match result {
                        Ok(plan) => Stage::Review(Box::new(plan)),
                        Err(error) => {
                            self.outcome = Some(Err(error));
                            Stage::Selecting
                        }
                    };
                }
            }
            Stage::Writing(job) => {
                let result = job.poll();
                if let Some(progress) = job.progress() {
                    self.progress = Some(progress);
                }
                if let Some(result) = result {
                    self.stage = Stage::Selecting;
                    self.outcome = Some(result);
                    self.ask_cancel = false;
                    // Both completed and interrupted operations can change mount state.
                    self.inventory = Inventory::Idle;
                    self.image = None;
                    self.card = None;
                }
            }
            _ => {}
        }
    }

    fn scan(&mut self, core: &Core) {
        let Some(scope) = &self.scope else { return };
        self.image = None;
        self.card = None;
        self.inventory = match core.scan_flash_options(&scope.target) {
            Ok(job) => Inventory::Scanning(job),
            Err(error) => Inventory::Failed(error),
        };
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, core: &Core, enabled: bool) {
        ui.push_id("flash-sd-card", |ui| {
            ui.heading("Flash SD Card");
            self.sync_scope(core);
            if let Some(result) = &self.outcome {
                let image_verified = self
                    .progress
                    .as_ref()
                    .is_some_and(|progress| progress.phase == FlashPhase::Ejecting);
                show_result(ui, result, image_verified);
                if ui.button("Dismiss Flash Result").clicked() {
                    self.outcome = None;
                }
            }
            if let Stage::Writing(job) = &self.stage {
                show_progress(ui, self.progress.as_ref(), job.cancelling());
                if ui
                    .add_enabled(
                        enabled && !job.cancelling(),
                        egui::Button::new("Cancel Flash"),
                    )
                    .clicked()
                {
                    self.ask_cancel = true;
                }
                return;
            }
            if matches!(self.stage, Stage::Checking(_)) {
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.label("Checking the image and card capacity");
                    if ui.button("Cancel Check").clicked() {
                        self.cancel();
                    }
                });
            }
            ui.add_enabled_ui(enabled && self.stage.selecting(), |ui| {
                self.show_selection(ui, core, enabled);
            });
        });
    }

    fn show_selection(&mut self, ui: &mut egui::Ui, core: &Core, enabled: bool) {
        let targets = hardware_targets(core);
        if targets.is_empty() {
            ui.weak(if core.state().project.is_some() {
                "The active variant has no hardware target. Choose a variant with an SD card image."
            } else {
                "Open a Mosaic project to select a hardware image."
            });
            return;
        }

        let mut target = self.scope.as_ref().map(|scope| scope.target.clone());
        ui.label("Hardware target");
        egui::ComboBox::from_id_salt("hardware-target")
            .selected_text(target.as_deref().unwrap_or("Select a hardware target"))
            .show_ui(ui, |ui| {
                for candidate in targets {
                    ui.selectable_value(&mut target, Some(candidate.clone()), candidate);
                }
            });
        self.set_target(core, target);
        let Some(scope) = &self.scope else { return };
        let profile = super::super::workspace::profile_name(scope.profile);
        let variant = scope.variant.as_deref().map_or_else(
            || "base project".to_owned(),
            |name| format!("{name} variant"),
        );
        ui.weak(format!("{profile} profile, {variant}"));
        ui.weak("Use a WIC image and an SD card with 512-byte logical sectors.");

        let can_scan = enabled && self.stage.selecting();
        if (can_scan && matches!(self.inventory, Inventory::Idle))
            || ui
                .add_enabled(
                    can_scan && !matches!(self.inventory, Inventory::Scanning(_)),
                    egui::Button::new("Refresh Images and Cards"),
                )
                .clicked()
        {
            self.scan(core);
        }
        let options = match &self.inventory {
            Inventory::Idle => return,
            Inventory::Scanning(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Finding local images and removable cards");
                });
                return;
            }
            Inventory::Failed(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
            Inventory::Ready(options) => options,
        };

        self.image = selection(
            ui,
            "Disk image",
            "Select an image",
            &options.images,
            self.image,
            "No flashable image is available for this selection",
            |image| {
                image
                    .path()
                    .file_name()
                    .unwrap_or(image.path().as_os_str())
                    .to_string_lossy()
                    .into_owned()
            },
        );
        self.card = selection(
            ui,
            "Removable drive",
            "Select the SD card",
            &options.cards,
            self.card,
            "Insert the card and choose Refresh Images and Cards.",
            card_name,
        );
        let image = options
            .images
            .as_ref()
            .ok()
            .and_then(|images| images.get(self.image?));
        let card = options
            .cards
            .as_ref()
            .ok()
            .and_then(|cards| cards.get(self.card?));
        if ui
            .add_enabled(
                image.is_some() && card.is_some(),
                egui::Button::new("Review Flash"),
            )
            .clicked()
            && let (Some(image), Some(card)) = (image, card)
        {
            self.outcome = None;
            match core.check_flash_selection(image.clone(), card.clone()) {
                Ok(job) => self.stage = Stage::Checking(job),
                Err(message) => self.start_failed(message),
            }
        }
    }

    pub(in crate::shell) fn show_dialogs(&mut self, ctx: &egui::Context, core: &Core) {
        if let Stage::Review(plan) = &self.stage {
            let answer = review_dialog(
                ctx,
                plan.image().path(),
                plan.image_size(),
                &card_name(plan.media()),
            );
            if let Some(erase) = answer
                && let Stage::Review(plan) = std::mem::take(&mut self.stage)
                && erase
            {
                self.progress = None;
                match core.start_flashing(plan.confirm()) {
                    Ok(job) => self.stage = Stage::Writing(job),
                    Err(message) => self.start_failed(message),
                }
            }
        }
        if self.ask_cancel
            && let Some(stop) = stop_dialog(ctx, false, self.flashing())
        {
            self.ask_cancel = false;
            if stop {
                self.cancel();
            }
        }
    }

    fn start_failed(&mut self, message: String) {
        self.outcome = Some(Err(FlashFailure {
            message,
            cancelled: false,
            media_may_be_modified: false,
        }));
    }
}

fn hardware_targets(core: &Core) -> Vec<&String> {
    let Some(project) = &core.state().project else {
        return Vec::new();
    };
    project
        .targets_for_variant(project.workspace.variant.as_deref())
        .iter()
        .filter(|target| target.as_str() != "qemu")
        .collect()
}

fn card_name(card: &RemovableMedia) -> String {
    format!(
        "{} ({}, {:.2} GiB)",
        card.model,
        card.identifier,
        card.capacity as f64 / 1_073_741_824.0,
    )
}

fn selection<T>(
    ui: &mut egui::Ui,
    label: &str,
    placeholder: &str,
    choices: &Result<Vec<T>, String>,
    mut selected: Option<usize>,
    empty: &str,
    name: impl Fn(&T) -> String,
) -> Option<usize> {
    ui.label(label);
    match choices {
        Ok(values) if !values.is_empty() => {
            let text = selected.and_then(|index| values.get(index)).map(&name);
            egui::ComboBox::from_id_salt(label)
                .selected_text(text.as_deref().unwrap_or(placeholder))
                .show_ui(ui, |ui| {
                    for (index, item) in values.iter().enumerate() {
                        ui.selectable_value(&mut selected, Some(index), name(item));
                    }
                });
        }
        Ok(_) => {
            ui.weak(empty);
        }
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
    selected
}

fn show_progress(ui: &mut egui::Ui, progress: Option<&FlashProgress>, cancelling: bool) {
    let phase = progress.map_or("Preparing the SD card", |progress| match progress.phase {
        FlashPhase::Preparing => "Preparing the SD card",
        FlashPhase::Writing => "Writing the SD card",
        FlashPhase::Flushing => "Flushing the SD card",
        FlashPhase::Verifying => "Verifying the SD card",
        FlashPhase::Ejecting => "Preparing the SD card for removal",
    });
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(if cancelling {
            "Stopping the flash"
        } else {
            phase
        });
    });
    if let Some(progress) = progress
        && progress.total > 0
        && matches!(progress.phase, FlashPhase::Writing | FlashPhase::Verifying)
    {
        ui.add(
            egui::ProgressBar::new(progress.processed as f32 / progress.total as f32)
                .show_percentage(),
        );
    }
    ui.weak("Keep the card connected until Studio finishes.");
}

fn show_result(ui: &mut egui::Ui, result: &Result<(), FlashFailure>, image_verified: bool) {
    match result {
        Ok(()) => {
            if cfg!(target_os = "macos") {
                ui.strong("Image verified and card ejected");
                ui.label("You can remove the SD card.");
            } else {
                ui.strong("Image verified");
                ui.label(
                    "If the desktop remounted the card, use Safe Removal before unplugging it.",
                );
            }
        }
        Err(error) => {
            let heading = if error.cancelled {
                "Flash cancelled"
            } else {
                "Flash failed"
            };
            ui.colored_label(ui.visuals().error_fg_color, heading);
            ui.label(&error.message);
            if error.media_may_be_modified && !image_verified {
                ui.colored_label(ui.visuals().error_fg_color, INTERRUPTED_MEDIA);
            }
        }
    }
}
