//! Interactive project shell sessions with a bounded terminal screen and history.

mod emulator;
mod input;
#[cfg(unix)]
mod pty;

pub use emulator::{Cell, Color, Cursor, CursorShape, Row, Screen};
pub use input::{Input, Key, Modifiers};

use anyhow::{Result, bail};
use emulator::Emulator;
use mosaic_project::Selection;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
};

const BUFFER_LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Size {
    pub rows: u16,
    pub columns: u16,
}

impl Size {
    fn normalized(self) -> Self {
        Self {
            rows: self.rows.clamp(1, 500),
            columns: self.columns.clamp(2, 500),
        }
    }
}

pub enum Shell {
    Host(PathBuf),
    Builder(PathBuf, Selection),
    /// SSH shell with pinned host key and target identity verification.
    Remote(crate::device::DeviceConfig),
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

struct State {
    status: Status,
    requested_size: Size,
    emulator: Emulator,
}

pub struct Session {
    input: SyncSender<Input>,
    state: Arc<Mutex<State>>,
    cancelled: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

impl Session {
    pub fn start(shell: Shell, size: Size, wake: impl Fn() + Send + 'static) -> Result<Self> {
        let (input, incoming) = mpsc::sync_channel(32);
        let size = size.normalized();
        let state = Arc::new(Mutex::new(State {
            status: Status::Starting,
            requested_size: size,
            emulator: Emulator::new(size),
        }));
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_state = Arc::clone(&state);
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
            state,
            cancelled,
            worker,
        })
    }

    pub fn status(&self) -> Status {
        let status = self.state.lock().unwrap().status.clone();
        if self.cancelled.load(Ordering::Acquire) && status.active() {
            Status::Stopping
        } else {
            status
        }
    }

    pub fn screen(&self, scrollback_offset: usize) -> Screen {
        self.state
            .lock()
            .unwrap()
            .emulator
            .screen(scrollback_offset)
    }

    /// Request new character dimensions for the screen and the pseudo-terminal.
    pub fn resize(&self, size: Size) {
        self.state.lock().unwrap().requested_size = size.normalized();
    }

    pub fn send(&self, input: Input) -> Result<()> {
        if !matches!(self.status(), Status::Running) {
            bail!("The terminal is closed");
        }
        if input.len() > BUFFER_LIMIT {
            bail!("Terminal input exceeds 64 KiB");
        }
        self.input.try_send(input).map_err(|error| match error {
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

    const SIZE: Size = Size {
        rows: 24,
        columns: 120,
    };

    #[test]
    fn host_terminal_has_a_resizable_tty_project_directory_and_persistent_state() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let session = Session::start(Shell::Host(root.clone()), SIZE, || {}).unwrap();
        wait_for(|| matches!(session.status(), Status::Running));
        session
            .send(Input::Bytes(
                b"test -t 0 && export STUDIO_TERMINAL_TEST=expected\r".to_vec(),
            ))
            .unwrap();
        session.resize(Size {
            rows: 30,
            columns: 140,
        });
        wait_for(|| session.screen(0).rows.len() == 30);
        session
            .send(Input::Bytes(
                b"printf '\\n%s:%s\\n' \"$STUDIO_TERMINAL_TEST\" \"$PWD\"; stty size\r".to_vec(),
            ))
            .unwrap();
        let expected = format!("expected:{}", root.display());
        wait_for(|| has_line(&session, &expected) && has_line(&session, "30 140"));
        session.send(Input::Bytes(b"exit\r".to_vec())).unwrap();
        wait_for(|| matches!(session.status(), Status::Exited(_)));
    }

    #[test]
    fn closing_a_running_host_terminal_reaps_the_shell() {
        let project = tempfile::tempdir().unwrap();
        let session = Session::start(Shell::Host(project.path().to_owned()), SIZE, || {}).unwrap();
        wait_for(|| matches!(session.status(), Status::Running));
        session.stop();
        wait_for(|| session.finished());
        assert!(matches!(session.status(), Status::Stopped));
    }

    #[test]
    fn control_c_interrupts_the_foreground_process() {
        let project = tempfile::tempdir().unwrap();
        let session = Session::start(Shell::Host(project.path().to_owned()), SIZE, || {}).unwrap();
        wait_for(|| matches!(session.status(), Status::Running));
        session
            .send(Input::Bytes(
                b"sh -c 'printf \"waiting-%s\\n\" terminal; exec sleep 30'\r".to_vec(),
            ))
            .unwrap();
        wait_for(|| has_line(&session, "waiting-terminal"));
        session
            .send(Input::Key(
                Key::Character('c'),
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
            ))
            .unwrap();
        session
            .send(Input::Bytes(b"printf 'resumed-%s\\n' terminal\r".to_vec()))
            .unwrap();
        wait_for(|| has_line(&session, "resumed-terminal"));
    }

    fn has_line(session: &Session, expected: &str) -> bool {
        session.screen(0).rows.iter().any(|row| {
            let line: String = row
                .cells
                .iter()
                .map(|cell| {
                    if cell.text.is_empty() {
                        " "
                    } else {
                        &cell.text
                    }
                })
                .collect();
            line.trim_end() == expected
        })
    }

    fn wait_for(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "terminal event timed out");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
