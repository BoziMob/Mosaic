use super::*;
use crate::device::{Identity, LifecycleAction, validate_id};
use serde_json::json;
use std::{path::PathBuf, sync::Arc};

fn config(root: &Path) -> DeviceConfig {
    let hosts = root.join("known hosts");
    fs::write(&hosts, "").unwrap();
    DeviceConfig {
        host: "127.0.0.1".into(),
        port: 2222,
        user: "developer".into(),
        identity_file: None,
        known_hosts_file: hosts,
        expected_id: "12345678901234567890123456789012".into(),
        expected_version: mosaic_project::RELEASE.into(),
    }
}

#[test]
fn ssh_uses_only_explicit_trust_and_public_key_authentication() {
    let temp = tempfile::tempdir().unwrap();
    let mut config = config(temp.path());
    config.validate().unwrap();
    let command = command(&config, false, "mosaic-device");
    let args: Vec<_> = command
        .get_args()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    for option in [
        "StrictHostKeyChecking=yes",
        "GlobalKnownHostsFile=/dev/null",
        "BatchMode=yes",
        "PreferredAuthentications=publickey",
        "IdentityFile=none",
        "UserKnownHostsFile=\"".trim_end_matches('"'),
    ] {
        assert!(args.iter().any(|arg| arg.contains(option)), "{option}");
    }
    assert!(args.windows(2).any(|pair| pair == ["-F", "/dev/null"]));
    assert_eq!(args.last().unwrap(), "mosaic-device");
    config.host = "-oProxyCommand=bad".into();
    assert!(config.validate().is_err());
    config.host = "localhost".into();
    config.expected_version = "wrong".into();
    assert!(config.validate().is_err());
    assert!(validate_id("../bad").is_err());
    assert!(validate_id("service_1").is_ok());
    assert_eq!(LifecycleAction::Restart.command(), "restart");
}

fn helper(root: &Path) -> Command {
    let helper = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../yocto/layers/meta-mosaic-product/recipes-support/mosaic-device/files/mosaic-device")
        .canonicalize().unwrap();
    let harness = root.join("harness.py");
    fs::write(&harness, r#"
import os, runpy, sys
from pathlib import Path
root = Path(sys.argv[1])
namespace = runpy.run_path(sys.argv[2])
main = namespace["main"]
g = main.__globals__
g["OS_RELEASE"] = root / "os-release"
g["MACHINE_ID"] = root / "machine-id"
g["REGISTRY"] = root / "registry"
g["APPLICATIONS"] = root / "applications"
g["STATE"] = root / "state"
g["trusted_path"] = lambda *args, **kwargs: None
sys.argv = ["mosaic-device"] + sys.argv[3:]
try:
    main()
except (ValueError, OSError, KeyError, TypeError, __import__("subprocess").SubprocessError) as error:
    print(__import__("json").dumps(dict(ok=False, error=str(error))), flush=True)
    sys.exit(1)
"#).unwrap();
    fs::write(
        root.join("os-release"),
        format!("ID=mosaic\nVERSION_ID={}\n", mosaic_project::RELEASE),
    )
    .unwrap();
    fs::write(
        root.join("machine-id"),
        "12345678901234567890123456789012\n",
    )
    .unwrap();
    let mut command = Command::new("python3");
    command.arg(harness).arg(root).arg(helper);
    command
}

#[test]
fn actual_helper_agrees_with_wire_types_and_rejects_changed_identity() {
    let temp = tempfile::tempdir().unwrap();
    let config = config(temp.path());
    let cancel = AtomicBool::new(false);
    let response = run(
        helper(temp.path()),
        config.request("identity"),
        &cancel,
        Some(REQUEST_TIMEOUT),
        None,
    )
    .unwrap();
    let value: Value = serde_json::from_slice(&response).unwrap();
    let identity: Identity = serde_json::from_value(value["result"].clone()).unwrap();
    assert_eq!(identity.device_id, config.expected_id);
    assert_eq!(identity.framework_version, config.expected_version);
    let response = run(
        helper(temp.path()),
        config.request("inventory"),
        &cancel,
        Some(REQUEST_TIMEOUT),
        None,
    )
    .unwrap();
    let value: Value = serde_json::from_slice(&response).unwrap();
    let inventory: crate::device::Inventory =
        serde_json::from_value(value["result"].clone()).unwrap();
    assert!(inventory.items.is_empty());
    let mut request = config.request("stop");
    request["expected_device_id"] = json!("wrong");
    request["id"] = json!("service");
    let response = run(
        helper(temp.path()),
        request,
        &cancel,
        Some(REQUEST_TIMEOUT),
        None,
    )
    .unwrap();
    let value: Value = serde_json::from_slice(&response).unwrap();
    assert_eq!(value["ok"], false);
    assert!(value["error"].as_str().unwrap().contains("identity"));
}

#[test]
fn reports_authentication_failure_disconnect_and_timeout() {
    let cancel = AtomicBool::new(false);
    for script in [
        "echo 'Permission denied (publickey)' >&2; exit 255",
        "echo 'Connection reset by peer' >&2; exit 255",
    ] {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        let error = run(cmd, json!({}), &cancel, Some(REQUEST_TIMEOUT), None).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(if script.contains("Permission") {
                    "Permission denied"
                } else {
                    "Connection reset"
                })
        );
    }
    let mut cmd = Command::new("/bin/sleep");
    cmd.arg("30");
    let error = run(
        cmd,
        json!({}),
        &cancel,
        Some(Duration::from_millis(100)),
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("timed out"));
}

#[test]
fn cancellation_reaps_a_running_process() {
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let worker = thread::spawn(move || {
        let mut cmd = Command::new("/bin/sleep");
        cmd.arg("30");
        run(cmd, json!({}), &flag, None, None)
    });
    thread::sleep(Duration::from_millis(100));
    cancelled.store(true, Ordering::Release);
    let error = worker.join().unwrap().unwrap_err();
    assert!(error.to_string().contains("cancelled"));
}

#[test]
fn streaming_failure_reports_helper_diagnostics() {
    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        r#"echo '{"ok":false,"error":"Device identity changed"}'; exit 1"#,
    ]);
    let cancel = AtomicBool::new(false);
    let mut output = Vec::new();
    let error = run(
        cmd,
        json!({}),
        &cancel,
        None,
        Some(&mut |bytes| output.extend(bytes)),
    )
    .unwrap_err();
    assert!(String::from_utf8_lossy(&output).contains("Device identity changed"));
    assert!(error.to_string().contains("Device identity changed"));
}
