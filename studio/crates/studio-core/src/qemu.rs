use crate::{Profile, ProjectSession, build};
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    os::unix::fs::PermissionsExt,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

const PROGRAM: &str = "qemu-system-aarch64";
const KERNEL: &str = "Image";
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Lifecycle of the host QEMU process for the current project.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum QemuState {
    #[default]
    Idle,
    Starting,
    Running,
    Failed(String),
}

impl QemuState {
    pub(crate) fn is_active(&self) -> bool {
        matches!(self, Self::Starting | Self::Running)
    }
}

pub(crate) struct QemuJob {
    stop: Option<mpsc::Sender<()>>,
    events: mpsc::Receiver<QemuState>,
    worker: thread::JoinHandle<()>,
}

impl QemuJob {
    pub(crate) fn start(
        project: &ProjectSession,
        ssh_port: Option<u16>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        let root = project.root.clone();
        let profile = project.workspace.profile;
        let artifacts = build::artifact_directory(
            &root,
            project.workspace.variant.as_deref(),
            "qemu",
            build::profile_name(profile),
        );
        let (stop, stopping) = mpsc::channel();
        let (publish, events) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("studio-qemu".into())
            .spawn(move || {
                let send = |event| {
                    let _ = publish.send(event);
                    wake();
                };
                let launched = (|| {
                    let disk = check_export(&root, &artifacts, profile)?;
                    let program = find_program()?;
                    let command =
                        command_for(&program, &artifacts, &disk, profile, display(), ssh_port);
                    run(command, stopping, || send(QemuState::Running))
                })();
                send(match launched {
                    Ok(()) => QemuState::Idle,
                    Err(error) => QemuState::Failed(format!("{error:#}")),
                });
            })
            .context("Starting the QEMU worker")?;
        Ok(Self {
            stop: Some(stop),
            events,
            worker,
        })
    }

    pub(crate) fn stop(&mut self) {
        self.stop.take();
    }

    pub(crate) fn next_event(&self) -> Option<QemuState> {
        loop {
            return match self.events.try_recv() {
                Ok(QemuState::Running) if self.stop.is_none() => continue,
                Ok(QemuState::Failed(_)) if self.stop.is_none() => Some(QemuState::Idle),
                Ok(event) => Some(event),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(QemuState::Failed(
                    "The QEMU worker stopped unexpectedly".into(),
                )),
            };
        }
    }

    /// Used on final application teardown, outside rendering.
    pub(crate) fn shutdown(mut self) {
        self.stop();
        let _ = self.worker.join();
    }
}

fn check_export(root: &Path, artifacts: &Path, profile: Profile) -> Result<String> {
    let hint = |path: &Path| {
        format!(
            "Build a QEMU image for the current variant and profile. Missing export {}",
            path.display()
        )
    };
    let mut directory = root.to_owned();
    for component in artifacts.strip_prefix(root)?.components() {
        let Component::Normal(name) = component else {
            anyhow::bail!("Invalid QEMU export path");
        };
        directory.push(name);
        let metadata = fs::symlink_metadata(&directory).with_context(|| hint(&directory))?;
        ensure!(
            metadata.is_dir(),
            "Expected a regular QEMU export directory at {}",
            directory.display()
        );
    }
    let disk = format!(
        "mosaic-image-{}-qemuarm64.rootfs.ext4",
        build::profile_name(profile)
    );
    for name in [KERNEL, &disk] {
        let path = artifacts.join(name);
        let metadata = fs::symlink_metadata(&path).with_context(|| hint(&path))?;
        ensure!(
            metadata.is_file() && metadata.len() > 0,
            "Expected a nonempty regular QEMU export file at {}",
            path.display()
        );
    }
    Ok(disk)
}

fn display() -> &'static str {
    if cfg!(target_os = "macos") {
        "cocoa"
    } else {
        "gtk"
    }
}

fn find_program() -> Result<PathBuf> {
    // The child runs inside the export directory. Search only absolute host paths.
    let path = env::var_os("PATH").unwrap_or_default();
    let host_paths = env::split_paths(&path).filter(|directory| directory.is_absolute());
    let homebrew = ["/opt/homebrew/bin", "/usr/local/bin"]
        .into_iter()
        .filter(|_| cfg!(target_os = "macos"))
        .map(PathBuf::from);
    host_paths
        .chain(homebrew)
        .map(|directory| directory.join(PROGRAM))
        .find(|candidate| {
            candidate.metadata().is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        })
        .ok_or_else(|| anyhow!("Install {PROGRAM} with the {} display backend and make it available on Studio's PATH", display()))
}

fn command_for(
    program: &Path,
    artifacts: &Path,
    disk: &str,
    profile: Profile,
    display: &str,
    ssh_port: Option<u16>,
) -> Command {
    let append = match profile {
        Profile::Dev => "root=/dev/vda rw rootwait console=tty0",
        Profile::Prod => "root=/dev/vda ro rootwait console=tty0",
    };
    // Keep Yocto's qemuarm64 machine, block device, graphics and USB input.
    // The export directory stays outside QEMU's comma-delimited drive argument.
    let mut command = Command::new(program);
    command.current_dir(artifacts).args([
        "-no-user-config",
        "-name",
        "Mosaic",
        "-machine",
        "virt",
        "-cpu",
        "cortex-a57",
        "-smp",
        "4",
        "-m",
        "512",
        "-display",
        display,
        "-device",
        "virtio-gpu-pci",
        "-device",
        "qemu-xhci",
        "-device",
        "usb-tablet",
        "-device",
        "usb-kbd",
        "-device",
        "virtio-rng-pci",
        "-monitor",
        "none",
        "-serial",
        "null",
    ]);
    command.arg("-nic").arg(match ssh_port {
        Some(port) => format!("user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:{port}-:22"),
        None => "none".into(),
    });
    command.args([
        "-kernel",
        KERNEL,
        "-append",
        append,
        "-drive",
        &format!("id=disk0,file=./{disk},if=none,format=raw"),
        "-device",
        "virtio-blk-pci,drive=disk0",
        "-snapshot",
    ]);
    command
}

fn run(mut command: Command, stop: mpsc::Receiver<()>, running: impl FnOnce()) -> Result<()> {
    if matches!(stop.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
        return Ok(());
    }
    let mut stderr = tempfile::tempfile().context("Opening temporary QEMU diagnostics")?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr.try_clone()?)
        .spawn()
        .with_context(|| {
            format!(
                "Starting {} with the {} display backend",
                command.get_program().to_string_lossy(),
                display()
            )
        })?;
    let mut running = Some(running);
    loop {
        if stop.recv_timeout(POLL_INTERVAL) != Err(mpsc::RecvTimeoutError::Timeout) {
            let _ = child.kill();
            child.wait().context("Waiting for QEMU to stop")?;
            return Ok(());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let detail = diagnostic_tail(&mut stderr);
                anyhow::bail!("QEMU stopped ({status}){detail}");
            }
            Ok(None) => {
                if let Some(publish) = running.take() {
                    publish();
                }
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).context("Checking the QEMU process");
            }
        }
    }
}

fn diagnostic_tail(stderr: &mut File) -> String {
    const LIMIT: u64 = 4096;
    let mut buffer = Vec::new();
    if let Ok(metadata) = stderr.metadata()
        && stderr
            .seek(SeekFrom::Start(metadata.len().saturating_sub(LIMIT)))
            .is_ok()
    {
        let _ = stderr.take(LIMIT).read_to_end(&mut buffer);
    }
    let detail = String::from_utf8_lossy(&buffer);
    let detail = detail.trim();
    if detail.is_empty() {
        String::new()
    } else {
        format!("\n{detail}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn checks_the_selected_export_and_rejects_links() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let export = root.join("build/artifacts/variants/small/qemu/prod");
        fs::create_dir_all(&export).unwrap();
        assert!(
            check_export(root, &export, Profile::Prod)
                .unwrap_err()
                .to_string()
                .contains("Build a QEMU image")
        );
        fs::write(export.join(KERNEL), b"kernel").unwrap();
        let disk = "mosaic-image-prod-qemuarm64.rootfs.ext4";
        let outside = tempfile::NamedTempFile::new().unwrap();
        fs::write(outside.path(), b"root filesystem").unwrap();
        symlink(outside.path(), export.join(disk)).unwrap();
        assert!(check_export(root, &export, Profile::Prod).is_err());
        fs::remove_file(export.join(disk)).unwrap();
        fs::write(export.join(disk), b"root filesystem").unwrap();
        assert_eq!(check_export(root, &export, Profile::Prod).unwrap(), disk);
        assert!(check_export(root, &export, Profile::Dev).is_err());

        let alias = root.join("build/artifacts/base");
        symlink(root.join("build/artifacts/variants/small"), &alias).unwrap();
        assert!(check_export(root, &alias.join("qemu/prod"), Profile::Prod).is_err());
    }

    #[test]
    fn launch_arguments_keep_the_export_path_outside_qemu_option_values() {
        let export = Path::new("/project , with spaces/build/artifacts/base/qemu/prod");
        let disk = "mosaic-image-prod-qemuarm64.rootfs.ext4";
        let command = command_for(Path::new(PROGRAM), export, disk, Profile::Prod, "gtk", None);
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert_eq!(command.get_current_dir(), Some(export));
        assert!(args.windows(2).any(|pair| pair == ["-display", "gtk"]));
        assert!(args.windows(2).any(|pair| pair == ["-kernel", "Image"]));
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-append", "root=/dev/vda ro rootwait console=tty0"])
        );
        assert!(args.contains(
            &"id=disk0,file=./mosaic-image-prod-qemuarm64.rootfs.ext4,if=none,format=raw"
        ));
        assert!(args.contains(&"-snapshot"));
        assert!(args.windows(2).any(|pair| pair == ["-nic", "none"]));
    }

    #[test]
    fn ssh_forwarding_is_opt_in_and_bound_to_loopback() {
        let command = command_for(
            Path::new(PROGRAM),
            Path::new("/tmp"),
            "disk",
            Profile::Dev,
            "gtk",
            Some(2222),
        );
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert!(args.windows(2).any(|pair| pair
            == [
                "-nic",
                "user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:2222-:22"
            ]));
        assert!(!args.contains(&"none") || args.windows(2).all(|pair| pair != ["-nic", "none"]));
    }

    #[test]
    fn reports_process_errors_and_stops_a_running_child() {
        let (_keep_running, stop) = mpsc::channel();
        let mut failing = Command::new("/bin/sh");
        failing.args(["-c", "echo 'Display backend failed' >&2; exit 1"]);
        let error = run(failing, stop, || {}).unwrap_err();
        assert!(error.to_string().contains("Display backend failed"));

        let (cancel, stop) = mpsc::channel();
        let (started, wait_started) = mpsc::channel();
        let (finished, wait_finished) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut command = Command::new("/bin/sleep");
            command.arg("30");
            let result = run(command, stop, || started.send(()).unwrap());
            finished.send(result).unwrap();
        });
        wait_started.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(cancel);
        wait_finished
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        worker.join().unwrap();
    }
}
