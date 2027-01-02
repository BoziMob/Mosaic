use crate::Core;
use anyhow::Result;
use mosaic_build::CancellationToken;
use std::sync::mpsc;

pub struct ArtifactJob<T> {
    result: mpsc::Receiver<Result<T, String>>,
    cancel: CancellationToken,
}

impl<T> ArtifactJob<T> {
    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("The artifact worker stopped".into()))
            }
        }
    }
}

impl<T> Drop for ArtifactJob<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Core {
    pub(crate) fn artifact_job<T: Send + 'static>(
        &self,
        run: impl FnOnce(&CancellationToken) -> Result<T> + Send + 'static,
    ) -> Result<ArtifactJob<T>, String> {
        let (sender, result) = mpsc::channel();
        let cancel = CancellationToken::default();
        let worker_cancel = cancel.clone();
        let wake = self.wake.clone();
        self.tasks
            .run_workflow(
                move || run(&worker_cancel),
                move |result| {
                    let _ = sender.send(result.map_err(|error| format!("{error:#}")));
                    wake();
                },
            )
            .map_err(|error| format!("{error:#}"))?;
        Ok(ArtifactJob { result, cancel })
    }
}
