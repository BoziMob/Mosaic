//! Project shell sessions with bounded input and output.

#[cfg(unix)]
mod pty;

use anyhow::{Result, bail};
use mosaic_project::Selection;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
};

const BUFFER_LIMIT: usize = 64 * 1024;

pub enum Shell {
    Host(PathBuf),
    Builder(PathBuf, Selection),
}

#[derive(Clone)]
pub enum Status {
    Starting,
    Running,
    Stopping,
    Stopped,
    Exited(String),
    Failed(String),
}

impl Status {
    pub fn active(&self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Stopping)
    }
}

pub enum Input {
    Line(String),
    Interrupt,
    EndOfInput,
}

struct Transcript {
    status: Status,
    output: VecDeque<u8>,
}

impl Transcript {
    #[cfg(unix)]
    fn append(&mut self, bytes: &[u8]) {
        let discard = (self.output.len() + bytes.len()).saturating_sub(BUFFER_LIMIT);
        self.output.drain(..discard);
        self.output.extend(bytes);
    }
}

pub struct Session {
    input: SyncSender<Vec<u8>>,
    transcript: Arc<Mutex<Transcript>>,
    cancelled: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

impl Session {
    pub fn start(shell: Shell, wake: impl Fn() + Send + 'static) -> Result<Self> {
        let (input, incoming) = mpsc::sync_channel(8);
        let transcript = Arc::new(Mutex::new(Transcript {
            status: Status::Starting,
            output: VecDeque::new(),
        }));
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_state = Arc::clone(&transcript);
        let worker_cancel = Arc::clone(&cancelled);
        let worker = thread::Builder::new()
            .name("studio-terminal".into())
            .spawn(move || {
                #[cfg(unix)]
                let result = pty::run(shell, incoming, &worker_state, &worker_cancel, &wake);
                #[cfg(not(unix))]
                let result = {
                    drop((shell, incoming));
                    Err::<Option<std::process::ExitStatus>, _>(anyhow::anyhow!(
                        "Studio terminals require macOS or Linux"
                    ))
                };
                worker_state.lock().unwrap().status = match result {
                    Err(_) if worker_cancel.load(Ordering::Acquire) => Status::Stopped,
                    Ok(Some(exit)) => Status::Exited(exit.to_string()),
                    Ok(None) => Status::Stopped,
                    Err(error) => Status::Failed(format!("{error:#}")),
                };
                wake();
            })?;
        Ok(Self {
            input,
            transcript,
            cancelled,
            worker,
        })
    }

    pub fn status(&self) -> Status {
        let status = self.transcript.lock().unwrap().status.clone();
        if self.cancelled.load(Ordering::Acquire) && status.active() {
            Status::Stopping
        } else {
            status
        }
    }

    pub fn output(&self) -> String {
        let mut transcript = self.transcript.lock().unwrap();
        String::from_utf8_lossy(transcript.output.make_contiguous())
            .replace("\r\n", "\n")
            .replace('\r', "\n")
    }

    pub fn send(&self, input: Input) -> Result<()> {
        if !matches!(self.status(), Status::Running) {
            bail!("The terminal is closed");
        }
        let bytes = match input {
            Input::Line(mut line) => {
                if line.len() >= BUFFER_LIMIT {
                    bail!("Terminal input exceeds 64 KiB");
                }
                line.push('\n');
                line.into_bytes()
            }
            Input::Interrupt => vec![3],
            Input::EndOfInput => vec![4],
        };
        self.input.try_send(bytes).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => anyhow::anyhow!("Terminal input is busy"),
            mpsc::TrySendError::Disconnected(_) => anyhow::anyhow!("The terminal is closed"),
        })
    }

    pub fn stop(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn finished(&self) -> bool {
        self.worker.is_finished()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn host_terminal_has_tty_project_directory_and_persistent_state() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let session = Session::start(Shell::Host(root.clone()), || {}).unwrap();
        wait_for(|| matches!(session.status(), Status::Running));
        session
            .send(Input::Line(
                "test -t 0 && export STUDIO_TERMINAL_TEST=expected".into(),
            ))
            .unwrap();
        session
            .send(Input::Line(
                "printf '\\n%s:%s\\n' \"$STUDIO_TERMINAL_TEST\" \"$PWD\"".into(),
            ))
            .unwrap();
        wait_for(|| {
            session
                .output()
                .contains(&format!("\nexpected:{}\n", root.display()))
        });
        session.send(Input::Line("exit".into())).unwrap();
        wait_for(|| matches!(session.status(), Status::Exited(_)));
    }

    #[test]
    fn closing_a_running_host_terminal_reaps_the_shell() {
        let project = tempfile::tempdir().unwrap();
        let session = Session::start(Shell::Host(project.path().to_owned()), || {}).unwrap();
        wait_for(|| matches!(session.status(), Status::Running));
        session.stop();
        wait_for(|| session.finished());
        assert!(matches!(session.status(), Status::Stopped));
    }

    fn wait_for(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "terminal event timed out");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
