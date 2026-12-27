use super::{Input, Shell, Size, State, Status};
use anyhow::{Context, Result};
use std::{
    env,
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, ExitStatus, Stdio},
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    thread,
    time::{Duration, Instant},
};

const POLL_INTERVAL: Duration = Duration::from_millis(20);

pub(super) fn run(
    shell: Shell,
    input: Receiver<Input>,
    state: &Mutex<State>,
    cancelled: &AtomicBool,
    wake: &impl Fn(),
) -> Result<Option<ExitStatus>> {
    let (builder, command, initial) = match shell {
        Shell::Host(root) => {
            let shell = env::var_os("SHELL").filter(|shell| !shell.is_empty());
            let mut command = Command::new(shell.as_deref().unwrap_or("/bin/sh".as_ref()));
            command
                .current_dir(root)
                .arg("-i")
                .env("TERM", "xterm-256color")
                .env("COLORTERM", "truecolor");
            (None, command, Vec::new())
        }
        Shell::Remote(config) => {
            let (command, initial) = crate::device::terminal_command(&config, cancelled)?;
            (None, command, initial)
        }
        Shell::Builder(root, selection) => {
            let (builder, command) =
                mosaic_build::Backend::discover()?.terminal(&root, &selection, cancelled)?;
            (Some(builder), command, Vec::new())
        }
    };
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }

    let size = state.lock().unwrap().requested_size;
    let (mut child, mut terminal) =
        spawn(command, size).context("opening shell on a pseudo-terminal")?;
    {
        let mut state = state.lock().unwrap();
        state.emulator.resize(size);
        state.status = Status::Running;
    }
    wake();
    let result = communicate(
        &mut child,
        &mut terminal,
        input,
        state,
        cancelled,
        wake,
        (size, initial),
    );
    drop(terminal);
    if !matches!(&result, Ok(Some(exit)) if exit.success()) {
        let _ = child.kill();
        let _ = child.wait();
        if let Some(builder) = builder {
            clean_container(builder.cleanup_command());
        }
    }
    result.context("running shell")
}

fn communicate(
    child: &mut Child,
    terminal: &mut File,
    input: Receiver<Input>,
    state: &Mutex<State>,
    cancelled: &AtomicBool,
    wake: &impl Fn(),
    setup: (Size, Vec<u8>),
) -> io::Result<Option<ExitStatus>> {
    let (mut size, initial) = setup;
    let mut output = [0; 8192];
    let mut pending = initial;
    let mut written = 0;
    let mut responses = Vec::new();
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let exit = child.try_wait()?;
        let requested = state.lock().unwrap().requested_size;
        let mut changed = false;
        let mut drained = false;
        if requested != size && exit.is_none() {
            resize(terminal, requested)?;
            size = requested;
            state.lock().unwrap().emulator.resize(size);
            changed = true;
        }
        // Read a bounded batch so a chatty program cannot starve input or cancellation.
        for _ in 0..8 {
            match terminal.read(&mut output) {
                Ok(0) => {
                    drained = true;
                    break;
                }
                Ok(count) => {
                    let mut state = state.lock().unwrap();
                    state.emulator.advance(&output[..count]);
                    state.emulator.append_responses(size, &mut responses);
                    changed = true;
                }
                Err(error) if drained_output(&error) => {
                    drained = true;
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        {
            let mut state = state.lock().unwrap();
            if state.emulator.flush_sync(drained && exit.is_some()) {
                state.emulator.append_responses(size, &mut responses);
                changed = true;
            }
        }
        if changed {
            wake();
        }
        if exit.is_some() {
            if drained {
                return Ok(exit);
            }
            continue;
        }

        if written == pending.len() {
            let event = input.try_recv().ok();
            pending = if let Some(event) = event {
                event.encode(state.lock().unwrap().emulator.mode())
            } else if !responses.is_empty() {
                std::mem::take(&mut responses)
            } else if drained {
                let Ok(event) = input.recv_timeout(POLL_INTERVAL) else {
                    continue;
                };
                event.encode(state.lock().unwrap().emulator.mode())
            } else {
                continue;
            };
            written = 0;
        }
        match terminal.write(&pending[written..]) {
            Ok(count) => written += count,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL_INTERVAL),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) if error.raw_os_error() == Some(libc::EIO) => {
                // The slave can close between checking child status and writing.
                written = pending.len();
                thread::sleep(POLL_INTERVAL);
            }
            Err(error) => return Err(error),
        }
    }
}

fn drained_output(error: &io::Error) -> bool {
    // On Linux the master returns EIO once the slave has closed.
    error.kind() == io::ErrorKind::WouldBlock || error.raw_os_error() == Some(libc::EIO)
}

fn window_size(size: Size) -> libc::winsize {
    libc::winsize {
        ws_row: size.rows,
        ws_col: size.columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

fn resize(terminal: &File, size: Size) -> io::Result<()> {
    let size = window_size(size);
    // TIOCSWINSZ also notifies the slave's foreground process group with SIGWINCH.
    if unsafe { libc::ioctl(terminal.as_raw_fd(), libc::TIOCSWINSZ as _, &size) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn spawn(mut command: Command, size: Size) -> io::Result<(Child, File)> {
    let (mut master, mut slave) = (-1, -1);
    let mut size = window_size(size);
    // openpty assigns two owned descriptors, which are immediately handed to File.
    unsafe {
        if libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut size,
        ) == -1
        {
            return Err(io::Error::last_os_error());
        }
    }
    let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    for file in [&master, &slave] {
        // Close both original descriptors on exec. Command duplicates the slave onto stdio.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    if unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    command
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    // Command runs this in the child after wiring stdio. Only async-signal-safe
    // operations are used before exec to make stdin the controlling terminal.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok((command.spawn()?, master))
}

fn clean_container(mut command: Command) {
    let Ok(mut cleanup) = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    while matches!(cleanup.try_wait(), Ok(None)) && Instant::now() < deadline {
        thread::sleep(POLL_INTERVAL);
    }
    let _ = cleanup.kill();
    let _ = cleanup.wait();
}
