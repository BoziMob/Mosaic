use super::{Shell, Status, Transcript};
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
    input: Receiver<Vec<u8>>,
    state: &Mutex<Transcript>,
    cancelled: &AtomicBool,
    wake: &impl Fn(),
) -> Result<Option<ExitStatus>> {
    let (builder, command) = match shell {
        Shell::Host(root) => {
            let shell = env::var_os("SHELL").filter(|shell| !shell.is_empty());
            let mut command = Command::new(shell.as_deref().unwrap_or("/bin/sh".as_ref()));
            command.current_dir(root).arg("-i").env("TERM", "dumb");
            (None, command)
        }
        Shell::Builder(root, selection) => {
            let (builder, command) =
                mosaic_build::Backend::discover()?.terminal(&root, &selection, cancelled)?;
            (Some(builder), command)
        }
    };
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }

    let (mut child, mut terminal) = spawn(command).context("opening shell on a pseudo-terminal")?;
    state.lock().unwrap().status = Status::Running;
    wake();
    let result = communicate(&mut child, &mut terminal, input, state, cancelled, wake);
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
    input: Receiver<Vec<u8>>,
    state: &Mutex<Transcript>,
    cancelled: &AtomicBool,
    wake: &impl Fn(),
) -> io::Result<Option<ExitStatus>> {
    let mut output = [0; 8192];
    let mut pending = Vec::new();
    let mut written = 0;
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let exit = child.try_wait()?;
        // Read a bounded batch so a chatty program cannot starve input or cancellation.
        for _ in 0..8 {
            match terminal.read(&mut output) {
                Ok(0) => break,
                Ok(count) => state.lock().unwrap().append(&output[..count]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                // On Linux the master returns EIO once the slave has closed.
                Err(error) if error.raw_os_error() == Some(libc::EIO) => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
            wake();
        }
        if exit.is_some() {
            return Ok(exit);
        }

        if written == pending.len() {
            let Ok(bytes) = input.recv_timeout(POLL_INTERVAL) else {
                continue;
            };
            pending = bytes;
            written = 0;
        }
        match terminal.write(&pending[written..]) {
            Ok(count) => written += count,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL_INTERVAL),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

fn spawn(mut command: Command) -> io::Result<(Child, File)> {
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize {
        ws_row: 24,
        ws_col: 120,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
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
