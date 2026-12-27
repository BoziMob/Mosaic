use crate::{TaskId, ValidationResult};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    runtime::Runtime,
    sync::{mpsc, watch},
};

pub(crate) const DRAIN_LIMIT: usize = 32;

pub(crate) enum Event {
    Progress(TaskId, String),
    Finished(TaskId, ValidationResult),
}

#[derive(Clone)]
struct Work {
    id: TaskId,
    path: PathBuf,
    selection: mosaic_project::Selection,
    allow_unrestored_layers: bool,
    cancelled: Arc<AtomicBool>,
}

/// A single dispatcher bounds filesystem work and keeps terminal events lossless.
pub(crate) struct Tasks {
    runtime: Option<Runtime>,
    requests: Option<watch::Sender<Option<Work>>>,
    events: mpsc::Receiver<Event>,
    cancellation: Option<Arc<AtomicBool>>,
}

impl Tasks {
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(1)
            .build()?;
        let (requests, mut incoming) = watch::channel::<Option<Work>>(None);
        let (outgoing, events) = mpsc::channel::<Event>(16);
        runtime.spawn(async move {
            while incoming.changed().await.is_ok() {
                let Some(work) = incoming.borrow_and_update().clone() else {
                    continue;
                };
                if work.cancelled.load(Ordering::Acquire) {
                    continue;
                }
                if outgoing
                    .send(Event::Progress(
                        work.id,
                        "Reading project configuration".into(),
                    ))
                    .await
                    .is_err()
                {
                    break;
                }
                wake();
                let path = work.path.clone();
                let selection = work.selection.clone();
                let cancelled = work.cancelled.clone();
                let allow_unrestored_layers = work.allow_unrestored_layers;
                let result = tokio::task::spawn_blocking(move || {
                    validate(&path, &selection, allow_unrestored_layers, &cancelled)
                })
                .await;
                let result = match result {
                    Ok(result) => result,
                    Err(error) => ValidationResult::Failed {
                        path: work.path,
                        error: format!("Validation worker failed: {error}"),
                    },
                };
                if outgoing
                    .send(Event::Finished(work.id, result))
                    .await
                    .is_err()
                {
                    break;
                }
                wake();
            }
        });
        Ok(Self {
            runtime: Some(runtime),
            requests: Some(requests),
            events,
            cancellation: None,
        })
    }

    pub(crate) fn validate(
        &mut self,
        id: TaskId,
        path: PathBuf,
        selection: mosaic_project::Selection,
        allow_unrestored_layers: bool,
    ) -> Result<(), String> {
        let Some(requests) = &self.requests else {
            return Err("Studio is shutting down".into());
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        requests.send_replace(Some(Work {
            id,
            path,
            selection,
            allow_unrestored_layers,
            cancelled: cancelled.clone(),
        }));
        self.cancellation = Some(cancelled);
        Ok(())
    }

    pub(crate) fn run_workflow<T: Send + 'static>(
        &self,
        operation: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        finished: impl FnOnce(anyhow::Result<T>) + Send + 'static,
    ) -> anyhow::Result<()> {
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Studio is shutting down"))?;
        let work = runtime.spawn_blocking(operation);
        runtime.spawn(async move {
            let result = match work.await {
                Ok(result) => result,
                Err(error) => Err(anyhow::anyhow!("Studio worker failed: {error}")),
            };
            finished(result);
        });
        Ok(())
    }

    pub(crate) fn cancel(&mut self) {
        if let Some(flag) = self.cancellation.take() {
            flag.store(true, Ordering::Release);
        }
    }

    pub(crate) fn next_event(&mut self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    pub(crate) fn shutdown(&mut self) {
        self.cancel();
        self.requests.take();
        if let Some(runtime) = self.runtime.take() {
            // Filesystem reads cannot be interrupted. Bound the wait on the UI thread.
            runtime.shutdown_timeout(Duration::from_millis(100));
        }
    }
}

impl Drop for Tasks {
    fn drop(&mut self) {
        self.cancel();
        self.requests.take();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

fn validate(
    path: &Path,
    selection: &mosaic_project::Selection,
    allow_unrestored_layers: bool,
    cancelled: &AtomicBool,
) -> ValidationResult {
    if cancelled.load(Ordering::Acquire) {
        return ValidationResult::Cancelled;
    }
    let result = if path
        .file_name()
        .is_some_and(|name| name == "mosaic-project.json")
    {
        let root = path.parent().unwrap_or_else(|| Path::new("."));
        let resolved = if allow_unrestored_layers {
            mosaic_project::open_for_edit(root, selection)
        } else {
            mosaic_project::open(root, selection)
        };
        resolved.map(|project| project.project.name)
    } else {
        Err(anyhow::anyhow!("Select a mosaic-project.json file"))
    };
    if cancelled.load(Ordering::Acquire) {
        return ValidationResult::Cancelled;
    }
    match result {
        Ok(name) => ValidationResult::Valid {
            path: path.to_owned(),
            name,
        },
        Err(error) => ValidationResult::from_error(path.to_owned(), error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_reports_bad_paths_and_cancellation() {
        let cancelled = AtomicBool::new(false);
        assert!(matches!(
            validate(
                Path::new("wrong.json"),
                &Default::default(),
                false,
                &cancelled
            ),
            ValidationResult::Failed { .. }
        ));
        assert!(matches!(
            validate(
                Path::new("missing/mosaic-project.json"),
                &Default::default(),
                false,
                &cancelled
            ),
            ValidationResult::Failed { .. }
        ));
        cancelled.store(true, Ordering::Release);
        assert_eq!(
            validate(
                Path::new("wrong.json"),
                &Default::default(),
                false,
                &cancelled
            ),
            ValidationResult::Cancelled
        );
    }
}
