use crate::{CancellationToken, process::Cancelled};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{Read, Seek, Write},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const POLL_INTERVAL: Duration = Duration::from_millis(25);
const MAX_STDERR_BYTES: usize = 64 * 1024;

pub(in crate::remote) fn run(
    command: &mut Command,
    input: Option<&[u8]>,
    timeout: Duration,
    stdout_limit: usize,
    cancel: &CancellationToken,
    operation: &str,
) -> Result<Vec<u8>> {
    if cancel.is_cancelled() {
        return Err(Cancelled.into());
    }
    let stdin = if let Some(bytes) = input {
        let mut file = tempfile::tempfile().context("opening process input")?;
        file.write_all(bytes)?;
        file.rewind()?;
        Stdio::from(file)
    } else {
        Stdio::null()
    };
    let mut child = command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .with_context(|| format!("starting {operation}"))?;
    let (stdout_tx, stdout_rx) = mpsc::channel();
    let (stderr_tx, stderr_rx) = mpsc::channel();
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    thread::spawn(move || {
        let _ = stdout_tx.send(read_bounded(stdout, stdout_limit));
    });
    thread::spawn(move || {
        let _ = stderr_tx.send(read_bounded(stderr, MAX_STDERR_BYTES));
    });
    let deadline = Instant::now() + timeout;
    let mut stdout = None;
    let mut stderr = None;
    let mut status = None;
    let result = (|| {
        loop {
            if cancel.is_cancelled() {
                return Err(Cancelled.into());
            }
            ensure!(Instant::now() < deadline, "{operation} timed out");
            if let Ok(result) = stdout_rx.try_recv() {
                stdout = Some(result.with_context(|| format!("reading {operation} output"))?);
            }
            if let Ok(result) = stderr_rx.try_recv() {
                stderr = Some(result.with_context(|| format!("reading {operation} errors"))?);
            }
            if status.is_none() {
                status = child.try_wait()?;
            }
            if let (Some(status), Some(stdout), Some(stderr)) = (&status, &stdout, &stderr) {
                if !status.success() {
                    let stderr = String::from_utf8_lossy(stderr);
                    bail!("{operation} exited with {status}: {}", stderr.trim());
                }
                return Ok(stdout.to_owned());
            }
            thread::sleep(POLL_INTERVAL);
        }
    })();
    if result.is_err() && (status.is_none() || stdout.is_none() || stderr.is_none()) {
        // Rsync starts SSH as a subprocess, which can keep the pipes open after rsync exits.
        let _ = Command::new("/bin/kill")
            .args(["-s", "KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn read_bounded(reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit,
        "process output exceeded {limit} bytes"
    );
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_output_and_terminates_blocked_processes() {
        let token = CancellationToken::default();
        let timeout = Duration::from_millis(200);
        for (script, message) in [("printf '12345'", "exceeded"), ("sleep 30", "timed out")] {
            let result = run(
                Command::new("/bin/sh").args(["-c", script]),
                None,
                timeout,
                4,
                &token,
                "test command",
            );
            assert!(format!("{:#}", result.unwrap_err()).contains(message));
        }
        token.cancel();
        assert!(
            run(
                &mut Command::new("/missing"),
                None,
                timeout,
                4,
                &token,
                "test command"
            )
            .unwrap_err()
            .is::<Cancelled>()
        );
    }
}
