use crate::{BuildEvent, config};
use anyhow::{Context, Result, ensure};
use std::{
    io::{BufRead, BufReader, Read},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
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

pub(crate) fn stream(command: &mut Command, emit: &mut impl FnMut(BuildEvent)) -> Result<()> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting Docker command")?;
    let stdout = child.stdout.take().context("missing stdout")?;
    let stderr = child.stderr.take().context("missing stderr")?;
    let (tx, rx) = mpsc::sync_channel(256);
    let tx2 = tx.clone();
    let out = thread::spawn(move || {
        drain(stdout, tx, false);
    });
    let err = thread::spawn(move || {
        drain(stderr, tx2, true);
    });
    let mut last_percent = None;
    let mut export_failed = false;
    for (line, stderr) in rx {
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
    let _ = out.join();
    let _ = err.join();
    let status = child.wait()?;
    if !status.success() && export_failed {
        return Err(ExportFailure.into());
    }
    ensure!(status.success(), "Docker command exited with {status}");
    Ok(())
}
