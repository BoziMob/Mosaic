use super::{Studio, editor::CloseTarget};
use eframe::egui::{self, ViewportCommand};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Quit {
    Idle,
    ConfirmFlash,
    StoppingFlash,
    ConfirmBuild,
    StoppingBuild,
    DetachingBuild,
    Saving,
    Failed,
    Closing,
}

impl Studio {
    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context, quit_from_menu: bool) {
        let requested = quit_from_menu || ctx.input(|input| input.viewport().close_requested());
        match self.quit {
            Quit::Idle if requested && self.devices.flash.flashing() => {
                self.quit = Quit::ConfirmFlash;
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            Quit::Idle if requested => {
                self.devices.flash.cancel();
                self.review_close(ctx);
            }
            Quit::StoppingFlash => {
                if requested {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                }
                if !self.devices.flash.flashing() {
                    self.quit = Quit::Idle;
                    self.review_close(ctx);
                }
            }
            Quit::StoppingBuild | Quit::DetachingBuild => {
                if requested {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                }
                if self.quit == Quit::StoppingBuild && self.remote_cancellation_unconfirmed() {
                    self.quit = Quit::ConfirmBuild;
                    return;
                }
                if !self.core.state().busy && !self.editor.writing() {
                    self.quit = Quit::Idle;
                    if self.forms.dirty_count() > 0 {
                        self.editor.request_close_dirty(CloseTarget::Window);
                    } else if self.editor.request_close(CloseTarget::Window) {
                        self.start_shutdown(ctx);
                    }
                }
            }
            Quit::Saving if !self.core.state().shutting_down() => {
                self.quit = Quit::Failed;
                if requested {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                }
            }
            Quit::Saving => {
                if self.core.request_shutdown() {
                    self.quit = Quit::Closing;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                } else if requested {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                }
            }
            Quit::ConfirmFlash | Quit::ConfirmBuild | Quit::Failed if requested => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            _ => {}
        }
    }

    fn review_close(&mut self, ctx: &egui::Context) {
        if self.core.build_close_confirmation() || self.build.locked() {
            self.quit = Quit::ConfirmBuild;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        } else if self.forms.dirty_count() > 0 {
            self.editor.request_close_dirty(CloseTarget::Window);
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        } else if self.editor.request_close(CloseTarget::Window) {
            self.start_shutdown(ctx);
        } else {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }

    pub(super) fn start_shutdown(&mut self, ctx: &egui::Context) {
        if self.core.request_shutdown() {
            self.close_viewport(ctx);
        } else {
            self.quit = Quit::Saving;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }

    pub(super) fn quit_recovery(&mut self, ctx: &egui::Context) {
        if self.quit == Quit::ConfirmFlash {
            if let Some(stop) =
                super::devices::flashing::stop_dialog(ctx, true, self.devices.flash.flashing())
            {
                self.quit = if stop {
                    self.devices.flash.cancel();
                    Quit::StoppingFlash
                } else {
                    Quit::Idle
                };
            }
            return;
        }
        if self.quit == Quit::ConfirmBuild {
            let remote = self.core.watching_remote_build();
            let (stop, detach, cancel, closed) = super::build::close_build_dialog(
                ctx,
                remote,
                self.core.state().build.remote_transferring,
                false,
            );
            if stop || detach {
                self.build.cancel_preparation();
                if detach {
                    self.core.detach_remote_build();
                } else if remote {
                    self.core.cancel_remote_build_and_detach();
                } else {
                    self.core.execute(studio_core::Command::CancelBuild);
                }
                self.quit = if detach {
                    Quit::DetachingBuild
                } else {
                    Quit::StoppingBuild
                };
            } else if cancel || closed {
                self.quit = Quit::Idle;
            }
            return;
        }
        if self.quit != Quit::Failed {
            return;
        }
        let response = egui::Modal::new(egui::Id::new("quit-save-failed")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.0).clamp(200.0, 440.0));
            ui.heading("Could Not Save Workspace");
            if let Some(error) = &self.core.state().error {
                ui.label(error);
            }
            ui.label("Quitting without saving discards changes to the workspace layout.");
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Return to Studio").clicked() {
                    self.quit = Quit::Idle;
                }
                if ui.button("Retry").clicked() {
                    if self.core.request_shutdown() {
                        self.close_viewport(ctx);
                    } else {
                        self.quit = Quit::Saving;
                    }
                }
                if ui.button("Quit Without Saving").clicked() {
                    self.close_viewport(ctx);
                }
            });
        });
        if response.should_close() {
            self.quit = Quit::Idle;
        }
    }

    fn close_viewport(&mut self, ctx: &egui::Context) {
        self.quit = Quit::Closing;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}
