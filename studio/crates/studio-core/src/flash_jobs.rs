//! Background tasks for selecting and flashing a local SD card image.

use crate::{
    Core,
    flash::{
        self, ConfirmedFlash, FlashCancellation, FlashFailure, FlashImage, FlashPlan,
        FlashProgress, RemovableMedia,
    },
};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

pub struct FlashOptions {
    pub images: Result<Vec<FlashImage>, String>,
    pub cards: Result<Vec<RemovableMedia>, String>,
}

/// A cancellable worker with coalesced progress and a single completion result.
pub struct FlashJob<T> {
    finished: mpsc::Receiver<Result<T, FlashFailure>>,
    cancel: FlashCancellation,
    progress: Arc<Mutex<Option<FlashProgress>>>,
    may_write: bool,
}

impl<T> FlashJob<T> {
    pub fn poll(&self) -> Option<Result<T, FlashFailure>> {
        match self.finished.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(FlashFailure {
                message: "The SD card worker stopped unexpectedly".into(),
                cancelled: false,
                media_may_be_modified: self.may_write,
            })),
        }
    }

    pub fn progress(&self) -> Option<FlashProgress> {
        self.progress.lock().unwrap().take()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn cancelling(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

impl<T> Drop for FlashJob<T> {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Core {
    pub fn scan_flash_options(&self, target: &str) -> Result<FlashJob<FlashOptions>, String> {
        let project = self.state.project.as_ref().ok_or("Open a Mosaic project")?;
        let variant = project.workspace.variant.clone();
        if target == "qemu"
            || !project
                .targets_for_variant(variant.as_deref())
                .iter()
                .any(|candidate| candidate == target)
        {
            return Err("Choose a hardware target for the active variant".into());
        }
        let root = project.root.clone();
        let profile = project.workspace.profile;
        let target = target.to_owned();
        self.flash_job(false, move |cancel, _| {
            if cancel.is_cancelled() {
                return Err(FlashFailure {
                    message: "The SD card scan was cancelled".into(),
                    cancelled: true,
                    media_may_be_modified: false,
                });
            }
            Ok(FlashOptions {
                images: flash::list_flash_images(&root, &target, profile, variant.as_deref())
                    .map_err(|error| format!("{error:#}")),
                cards: flash::list_removable_media(),
            })
        })
    }

    pub fn check_flash_selection(
        &self,
        image: FlashImage,
        card: RemovableMedia,
    ) -> Result<FlashJob<FlashPlan>, String> {
        self.flash_job(false, move |cancel, _| {
            flash::prepare_flash(image, card, cancel).map_err(|error| FlashFailure {
                message: format!("{error:#}"),
                cancelled: cancel.is_cancelled(),
                media_may_be_modified: false,
            })
        })
    }

    pub fn start_flashing(&self, confirmed: ConfirmedFlash) -> Result<FlashJob<()>, String> {
        self.flash_job(true, move |cancel, progress| {
            flash::flash(confirmed, cancel, progress)
        })
    }

    fn flash_job<T: Send + 'static>(
        &self,
        may_write: bool,
        run: impl FnOnce(&FlashCancellation, &mut dyn FnMut(FlashProgress)) -> Result<T, FlashFailure>
        + Send
        + 'static,
    ) -> Result<FlashJob<T>, String> {
        if self.state.shutting_down() {
            return Err("Studio is shutting down".into());
        }
        let (sender, finished) = mpsc::channel();
        let cancel = FlashCancellation::default();
        let worker_cancel = cancel.clone();
        let progress = Arc::new(Mutex::new(None));
        let latest = Arc::clone(&progress);
        let progress_wake = self.wake.clone();
        let done_wake = self.wake.clone();
        self.tasks
            .run_workflow(
                move || {
                    let mut last_repaint = None::<Instant>;
                    let mut last_phase = None;
                    let mut report = |progress: FlashProgress| {
                        let phase = progress.phase;
                        *latest.lock().unwrap() = Some(progress);
                        if last_phase != Some(phase)
                            || last_repaint
                                .is_none_or(|time| time.elapsed() >= Duration::from_millis(100))
                        {
                            last_phase = Some(phase);
                            last_repaint = Some(Instant::now());
                            progress_wake();
                        }
                    };
                    Ok(run(&worker_cancel, &mut report))
                },
                move |result| {
                    let completion = result.unwrap_or_else(|error| {
                        Err(FlashFailure {
                            message: format!("{error:#}"),
                            cancelled: false,
                            media_may_be_modified: may_write,
                        })
                    });
                    let _ = sender.send(completion);
                    done_wake();
                },
            )
            .map_err(|error| format!("{error:#}"))?;
        Ok(FlashJob {
            finished,
            cancel,
            progress,
            may_write,
        })
    }
}
