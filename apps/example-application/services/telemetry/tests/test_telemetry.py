#!/usr/bin/env python3
"""Black-box checks for the standalone telemetry service."""

import json
import pathlib
import signal
import subprocess
import sys
import tempfile
import time


def read_snapshot(path):
    raw = path.read_bytes()
    snapshot = json.loads(raw)
    assert set(snapshot) == {"schema_version", "sequence", "temperature_c", "timestamp_ms"}
    assert snapshot["schema_version"] == 1
    assert isinstance(snapshot["sequence"], int) and snapshot["sequence"] >= 0
    assert isinstance(snapshot["temperature_c"], (int, float))
    assert 20 <= snapshot["temperature_c"] <= 40
    assert snapshot["temperature_c"] == 20 + snapshot["sequence"] % 21
    assert isinstance(snapshot["timestamp_ms"], int) and snapshot["timestamp_ms"] > 0
    return snapshot


def wait_for_sequence(path, minimum, timeout=5):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if path.exists():
            snapshot = read_snapshot(path)
            if snapshot["sequence"] >= minimum:
                return snapshot
        time.sleep(0.01)
    raise AssertionError(f"snapshot did not reach sequence {minimum}")


def main():
    executable = pathlib.Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="telemetry-test-") as directory:
        output = pathlib.Path(directory) / "telemetry.json"
        process = subprocess.Popen(
            [str(executable), "--output", str(output)],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            first = wait_for_sequence(output, 0)
            assert first["sequence"] == 0
            assert first["temperature_c"] == 20
            assert output.stat().st_mode & 0o777 == 0o644

            second = wait_for_sequence(output, 1)
            assert second["sequence"] >= 1

            # Repeated concurrent reads must always see a complete JSON snapshot.
            last_sequence = second["sequence"]
            for _ in range(100):
                current = read_snapshot(output)
                assert current["sequence"] >= last_sequence
                last_sequence = current["sequence"]
                time.sleep(0.01)
            wait_for_sequence(output, 2)
        finally:
            process.send_signal(signal.SIGTERM)
            process.wait(timeout=3)

        assert process.returncode in (0, -signal.SIGTERM)

        missing_parent = pathlib.Path(directory) / "missing" / "telemetry.json"
        failed = subprocess.run(
            [str(executable), "--output", str(missing_parent)],
            capture_output=True,
            text=True,
            timeout=3,
            check=False,
        )
        assert failed.returncode != 0
        assert "cannot open" in failed.stderr


if __name__ == "__main__":
    main()
