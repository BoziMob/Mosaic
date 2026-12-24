use super::{Studio, editor::CloseTarget};
use eframe::egui::{self, ViewportCommand};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Quit {
    Idle,
    Saving,
    Failed,
    Closing,
}

impl Studio {
    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context) {
        let requested = ctx.input(|input| input.viewport().close_requested());
        match self.quit {
            Quit::Idle if requested => {
                if self.forms.dirty_count() > 0 {
                    self.editor.request_close_dirty(CloseTarget::Window);
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                } else if self.editor.request_close(CloseTarget::Window) {
                    self.start_shutdown(ctx);
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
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
            Quit::Failed if requested => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            _ => {}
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
