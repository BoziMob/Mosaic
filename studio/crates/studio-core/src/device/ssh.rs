//! OpenSSH subprocess transport. No shell interprets user-supplied arguments.
use super::DeviceConfig;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const RESPONSE_LIMIT: usize = 4 * 1024 * 1024;
const ERROR_LIMIT: usize = 64 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const DEPLOY_TIMEOUT: Duration = Duration::from_secs(180);

pub(super) fn validate_path(path: &Path, label: &str) -> Result<()> {
    ensure!(path.is_absolute(), "Select an absolute {label} file path");
    let text = path
        .to_str()
        .context("SSH file paths must be valid UTF-8")?;
    ensure!(
        !text
            .chars()
            .any(|c| c.is_control() || c == '"' || c == '\\' || c == '%'),
        "The {label} path contains unsupported characters"
    );
    ensure!(
        fs::metadata(path).is_ok_and(|m| m.is_file()),
        "The {label} file does not exist"
    );
    Ok(())
}

fn command(config: &DeviceConfig, tty: bool, remote: &str) -> Command {
    let mut cmd = Command::new("ssh");
    // Ignore user/system configuration, global trust stores, DNS and automatic key updates.
    cmd.args(["-F", "/dev/null", if tty { "-tt" } else { "-T" }]);
    for option in [
        "BatchMode=yes",
        "StrictHostKeyChecking=yes",
        "GlobalKnownHostsFile=/dev/null",
        "UpdateHostKeys=no",
        "VerifyHostKeyDNS=no",
        "CheckHostIP=no",
        "PreferredAuthentications=publickey",
        "PasswordAuthentication=no",
        "KbdInteractiveAuthentication=no",
        "ConnectTimeout=10",
        "ConnectionAttempts=1",
        "ServerAliveInterval=5",
        "ServerAliveCountMax=2",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "ForwardAgent=no",
        "ForwardX11=no",
    ] {
        cmd.arg("-o").arg(option);
    }
    cmd.arg("-o").arg(format!(
        "UserKnownHostsFile=\"{}\"",
        config.known_hosts_file.display()
    ));
    if let Some(key) = &config.identity_file {
        cmd.args(["-o", "IdentitiesOnly=yes", "-i"]).arg(key);
    } else {
        // Use the agent only. Do not silently try default private key files.
        cmd.args(["-o", "IdentityFile=none", "-o", "IdentitiesOnly=no"]);
    }
    cmd.arg("-p")
        .arg(config.port.to_string())
        .arg("-l")
        .arg(&config.user)
        .arg("--")
        .arg(&config.host)
        .arg(remote);
    cmd
}

pub(super) fn terminal_command(config: &DeviceConfig) -> Result<(Command, Vec<u8>)> {
    config.validate()?;
    let mut request = serde_json::to_vec(&config.request("terminal"))?;
    request.push(b'\n');
    Ok((command(config, true, "mosaic-device terminal"), request))
}

pub(super) fn exchange(
    config: &DeviceConfig,
    body: Value,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>> {
    let timeout = if body["command"] == "deploy" {
        DEPLOY_TIMEOUT
    } else {
        REQUEST_TIMEOUT
    };
    run(
        command(config, false, "mosaic-device"),
        body,
        cancelled,
        Some(timeout),
        None,
    )
}

pub(super) fn stream(
    config: &DeviceConfig,
    remote: &str,
    body: Value,
    cancelled: &AtomicBool,
    mut output: impl FnMut(Vec<u8>),
) -> Result<()> {
    run(
        command(config, false, remote),
        body,
        cancelled,
        None,
        Some(&mut output),
    )?;
    Ok(())
}

enum Pipe {
    Output(Vec<u8>),
    OutputEnd(std::io::Result<()>),
    Error(Vec<u8>),
    ErrorEnd,
    Written(std::io::Result<()>),
    Progress(usize, usize),
}

pub(super) fn exchange_progress(
    config: &DeviceConfig,
    body: Value,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<u8>> {
    run_progress(
        command(config, false, "mosaic-device"),
        body,
        cancelled,
        Some(DEPLOY_TIMEOUT),
        None,
        Some(&mut progress),
    )
}

fn run(
    cmd: Command,
    body: Value,
    cancelled: &AtomicBool,
    timeout: Option<Duration>,
    stream: Option<&mut dyn FnMut(Vec<u8>)>,
) -> Result<Vec<u8>> {
    run_progress(cmd, body, cancelled, timeout, stream, None)
}

fn run_progress(
    mut cmd: Command,
    body: Value,
    cancelled: &AtomicBool,
    timeout: Option<Duration>,
    mut stream: Option<&mut dyn FnMut(Vec<u8>)>,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<Vec<u8>> {
    let mut input = serde_json::to_vec(&body)?;
    input.push(b'\n');
    ensure!(
        !cancelled.load(Ordering::Acquire),
        "Device operation cancelled"
    );
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Start OpenSSH (install ssh on the host)")?;
    let mut stdin = child.stdin.take().context("Open SSH input")?;
    let stdout = child.stdout.take().context("Open SSH output")?;
    let stderr = child.stderr.take().context("Open SSH error output")?;
    // A bounded queue prevents an unresponsive consumer from exhausting memory.
    let (tx, rx) = mpsc::sync_channel(32);
    let writer = tx.clone();
    thread::spawn(move || {
        let result = (|| -> std::io::Result<()> {
            let total = input.len();
            let mut sent = 0;
            for chunk in input.chunks(64 * 1024) {
                stdin.write_all(chunk)?;
                sent += chunk.len();
                // Progress is optional and must never block the SSH writer.
                if sent == total || sent % (1024 * 1024) == 0 {
                    let _ = writer.try_send(Pipe::Progress(sent, total));
                }
            }
            Ok(())
        })();
        drop(stdin);
        let _ = writer.send(Pipe::Written(result));
    });
    let out = tx.clone();
    thread::spawn(move || read_pipe(stdout, out, false));
    thread::spawn(move || read_pipe(stderr, tx, true));
    let start = Instant::now();
    let mut result = Vec::new();
    let mut errors = Vec::new();
    let mut output_done = false;
    let mut error_done = false;
    let mut written = false;
    let mut status = None;
    let outcome = (|| -> Result<()> {
        loop {
            ensure!(
                !cancelled.load(Ordering::Acquire),
                "Device operation cancelled"
            );
            ensure!(
                timeout.is_none_or(|limit| start.elapsed() < limit),
                "SSH operation timed out"
            );
            if status.is_none() {
                status = child.try_wait().context("Check SSH process")?;
            }
            if status.is_some() && output_done && error_done && written {
                break;
            }
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(Pipe::Output(bytes)) => {
                    if let Some(callback) = &mut stream {
                        const TAIL: usize = 4096;
                        result.extend_from_slice(&bytes);
                        if result.len() > TAIL {
                            result.drain(..result.len() - TAIL);
                        }
                        callback(bytes);
                    } else {
                        ensure!(
                            result.len() + bytes.len() <= RESPONSE_LIMIT,
                            "Device response exceeds limit"
                        );
                        result.extend_from_slice(&bytes);
                    }
                }
                Ok(Pipe::OutputEnd(result)) => {
                    result?;
                    output_done = true;
                }
                Ok(Pipe::Error(bytes)) => {
                    let remaining = ERROR_LIMIT.saturating_sub(errors.len());
                    errors.extend_from_slice(&bytes[..bytes.len().min(remaining)]);
                }
                Ok(Pipe::ErrorEnd) => error_done = true,
                Ok(Pipe::Progress(sent, total)) => {
                    if let Some(callback) = &mut progress {
                        callback(sent, total);
                    }
                }
                Ok(Pipe::Written(result)) => {
                    // A rejected SSH connection may close stdin before the request is sent.
                    written = true;
                    if let Err(error) = result
                        && error.kind() != std::io::ErrorKind::BrokenPipe
                    {
                        return Err(error).context("Send device request");
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    // The pipes may close just before the child exits.
                    ensure!(
                        output_done && error_done && written,
                        "SSH output readers stopped"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
        Ok(())
    })();
    // Closing the receiver unblocks pipe readers if cancellation interrupted a full queue.
    drop(rx);
    if outcome.is_err() {
        terminate(&mut child);
    }
    outcome?;
    let status = status.context("SSH exited without a status")?;
    if !status.success()
        && stream.is_none()
        && serde_json::from_slice::<Value>(&result).is_ok_and(|reply| reply["ok"] == false)
    {
        return Ok(result);
    }
    ensure!(
        status.success(),
        "SSH device operation failed ({status}): {}{}",
        String::from_utf8_lossy(&errors).trim(),
        if stream.is_some() {
            format!("\n{}", String::from_utf8_lossy(&result).trim())
        } else {
            "".into()
        }
    );
    Ok(result)
}

fn read_pipe(mut pipe: impl Read, sender: mpsc::SyncSender<Pipe>, stderr: bool) {
    let mut bytes = [0_u8; 8192];
    loop {
        match pipe.read(&mut bytes) {
            Ok(0) => {
                let _ = sender.send(if stderr {
                    Pipe::ErrorEnd
                } else {
                    Pipe::OutputEnd(Ok(()))
                });
                return;
            }
            Ok(count) => {
                let data = bytes[..count].to_vec();
                let message = if stderr {
                    Pipe::Error(data)
                } else {
                    Pipe::Output(data)
                };
                if sender.send(message).is_err() {
                    return;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                let _ = sender.send(if stderr {
                    Pipe::ErrorEnd
                } else {
                    Pipe::OutputEnd(Err(error))
                });
                return;
            }
        }
    }
}

fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests;
