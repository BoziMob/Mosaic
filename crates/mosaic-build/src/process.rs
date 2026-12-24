use crate::{BuildEvent, CancellationToken, config};
use anyhow::{Context, Result, ensure};
use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn drain(reader: impl Read, tx: mpsc::SyncSender<(String, bool)>, stderr: bool) {
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match reader.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&bytes)
                    .trim_end_matches(['\r', '\n'])
                    .to_owned();
                if tx.send((line, stderr)).is_err() {
                    break;
                }
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct ExportFailure;
impl std::fmt::Display for ExportFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("container failed to export artifacts")
    }
}
impl std::error::Error for ExportFailure {}

#[derive(Debug)]
pub(crate) struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("build cancelled")
    }
}
impl std::error::Error for Cancelled {}

pub(crate) fn stream(
    command: &mut Command,
    emit: &mut impl FnMut(BuildEvent),
    cancel: &CancellationToken,
    owned: Option<(&Path, &str)>,
) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(Cancelled.into());
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting Docker command")?;
    let stdout = child.stdout.take().context("missing stdout")?;
    let stderr = child.stderr.take().context("missing stderr")?;
    let (tx, rx) = mpsc::sync_channel(256);
    let tx2 = tx.clone();
    let out = thread::spawn(move || drain(stdout, tx, false));
    let err = thread::spawn(move || drain(stderr, tx2, true));
    let mut last_percent = None;
    let mut export_failed = false;
    let mut stopping: Option<Instant> = None;
    let mut stop_command = None;
    let mut killed = false;
    let mut pipes_closed = false;
    loop {
        if cancel.is_cancelled() && stopping.is_none() {
            stopping = Some(Instant::now());
            if let Some((docker, name)) = owned {
                stop_command = Command::new(docker)
                    .args(["stop", "--time", "10", name])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok();
            } else {
                let _ = child.kill();
            }
        }
        if !killed
            && stopping
                .is_some_and(|start| cancel.forced() || start.elapsed() >= Duration::from_secs(12))
        {
            let _ = child.kill();
            killed = true;
        }
        if pipes_closed {
            if child.try_wait()?.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok((line, stderr)) => {
                export_failed |= stderr && line.contains("MOSAIC_EXPORT_FAILED");
                if let Some(percent) = config::task_progress(&line)
                    && last_percent != Some(percent)
                {
                    last_percent = Some(percent);
                    emit(BuildEvent::Progress {
                        phase: "running tasks".into(),
                        percent: Some(percent),
                    });
                }
                emit(BuildEvent::Log { line, stderr });
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => pipes_closed = true,
        }
    }
    let _ = out.join();
    let _ = err.join();
    if let Some(mut stop) = stop_command
        && stop.try_wait()?.is_none()
    {
        let _ = stop.kill();
        let _ = stop.wait();
    }
    let status = child.wait()?;
    if stopping.is_some() || cancel.is_cancelled() {
        return Err(Cancelled.into());
    }
    if !status.success() && export_failed {
        return Err(ExportFailure.into());
    }
    ensure!(status.success(), "Docker command exited with {status}");
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn cancellation_stops_the_owned_container() {
        let temp = tempfile::tempdir().unwrap();
        let marker = temp.path().join("stopped");
        let docker = temp.path().join("docker");
        fs::write(
            &docker,
            format!("#!/bin/sh\nprintf '%s' \"$*\" > '{}'\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).unwrap();
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(format!(
            "echo ready; while [ ! -f '{}' ]; do sleep 0.05; done",
            marker.display()
        ));
        let cancel = CancellationToken::default();
        let result = stream(
            &mut command,
            &mut |event| {
                if matches!(event, BuildEvent::Log { .. }) {
                    cancel.cancel();
                }
            },
            &cancel,
            Some((&docker, "owned-job")),
        );
        assert!(result.unwrap_err().is::<Cancelled>());
        assert_eq!(
            fs::read_to_string(marker).unwrap(),
            "stop --time 10 owned-job"
        );
    }

    #[test]
    fn cancelled_command_never_starts() {
        let cancel = CancellationToken::default();
        cancel.force();
        let result = stream(
            &mut Command::new("/missing-command"),
            &mut |_| {},
            &cancel,
            None,
        );
        assert!(result.unwrap_err().is::<Cancelled>());
    }
}
