use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn malformed_rpc_request_returns_structured_error_without_server_access() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .args(["remote", "rpc"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"not JSON").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["type"], "error");
    assert!(
        response["message"]
            .as_str()
            .unwrap()
            .contains("invalid remote request")
    );
}

#[cfg(unix)]
#[test]
fn remote_check_rejects_mismatched_release_using_simulated_ssh() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let fixture = tempfile::tempdir().unwrap();
    let ssh = fixture.path().join("ssh");
    fs::write(
        &ssh,
        "#!/bin/sh\ncat >/dev/null\nprintf '{\"type\":\"ready\",\"release\":\"%s\"}' \"$MOCK_RELEASE\"\n",
    )
    .unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(fixture.path().to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let invoke = |release: &str| {
        Command::new(env!("CARGO_BIN_EXE_mosaic"))
            .args(["remote", "check", "simulated-builder"])
            .env("PATH", &path)
            .env("MOCK_RELEASE", release)
            .output()
            .unwrap()
    };
    let success = invoke(mosaic_project::RELEASE);
    assert!(success.status.success(), "{success:?}");
    let failure = invoke("0.0.0");
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("remote server runs Mosaic 0.0.0"));
}

#[test]
fn incompatible_rpc_does_not_access_server_state() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .args(["remote", "rpc"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(
        br#"{"release":"0.0.0","type":"status","job":{"project":"0123456789abcdef0123456789abcdef","job":"0123456789abcdef0123456789abcdef"},"cursor":0}"#
    ).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["type"], "error");
    assert!(
        response["message"]
            .as_str()
            .unwrap()
            .contains("remote server runs Mosaic")
    );
}
