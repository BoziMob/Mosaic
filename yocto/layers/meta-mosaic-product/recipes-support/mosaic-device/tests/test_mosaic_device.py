"""Host simulations for the development target endpoint."""

import binascii
import hashlib
from importlib.machinery import SourceFileLoader
from importlib.util import module_from_spec, spec_from_loader
import json
import os
from pathlib import Path
import stat
import tempfile
import unittest
from unittest.mock import patch

LOADER = SourceFileLoader(
    "mosaic_device", str(Path(__file__).resolve().parents[1] / "files/mosaic-device")
)
DEVICE = module_from_spec(spec_from_loader(LOADER.name, LOADER))
LOADER.exec_module(DEVICE)


def executable(machine=183, payload=b"original"):
    header = bytearray(120)
    header[:7] = b"\x7fELF\x02\x01\x01"
    header[16:18] = (2).to_bytes(2, "little")
    header[18:20] = machine.to_bytes(2, "little")
    header[20:24] = (1).to_bytes(4, "little")
    header[32:40] = (64).to_bytes(8, "little")
    header[54:56] = (56).to_bytes(2, "little")
    header[56:58] = (1).to_bytes(2, "little")
    header[64:68] = (1).to_bytes(4, "little")
    return bytes(header) + payload


class DeviceTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.bin = self.root / "usr/bin"
        self.bin.mkdir(parents=True)
        self.registry = self.root / "etc/mosaic/device.d"
        self.registry.mkdir(parents=True)
        self.apps = self.root / "usr/share/mosaic/apps"
        self.apps.mkdir(parents=True)
        self.state = self.root / "state"
        self.release = self.root / "os-release"
        self.release.write_text('ID=mosaic\nVERSION_ID="0.6.0"\n')
        self.machine = self.root / "machine-id"
        self.machine.write_text("1" * 32)
        self.target = self.bin / "worker"
        self.original = executable()
        self.target.write_bytes(self.original)
        self.target.chmod(0o755)
        self.registration = self.registry / "worker.json"
        self.registration.write_text(json.dumps({
            "id": "worker", "kind": "service", "version": "1.0",
            "path": str(self.target), "unit": "example-application-telemetry.service"
        }))
        self.settings = patch.multiple(
            DEVICE, TRUST_ROOT=self.root, TRUST_UID=os.getuid(),
            EXECUTABLE_DIRS=(self.bin,), REGISTRY=self.registry,
            APPLICATIONS=self.apps, STATE=self.state,
            OS_RELEASE=self.release, MACHINE_ID=self.machine,
        )
        self.settings.start()
        self.addCleanup(self.settings.stop)

    def deploy(self, data, **changes):
        request = dict(version="2.0", framework_version="0.6.0",
                       sha256=hashlib.sha256(data).hexdigest(),
                       content_base64=binascii.b2a_base64(data, newline=False).decode())
        request.update(changes)
        return DEVICE.replace_artifact("deploy", "worker", request)

    def test_identity_and_binding(self):
        identity = DEVICE.identity()
        self.assertEqual(identity["device_id"], "1" * 32)
        self.assertEqual(identity["framework_version"], "0.6.0")
        with self.assertRaisesRegex(ValueError, "identity"):
            DEVICE.verify({"expected_device_id": "2" * 32})
        with self.assertRaisesRegex(ValueError, "version"):
            DEVICE.verify({"expected_device_id": "1" * 32})
        DEVICE.verify({"expected_device_id": "1" * 32, "expected_framework_version": "0.6.0"})
        self.release.write_text("ID=mosaic\nVERSION_ID=development\n")
        with self.assertRaisesRegex(ValueError, "versioned"):
            DEVICE.identity()

    def test_inventory_and_service_lifecycle(self):
        item = DEVICE.inventory()["items"][0]
        self.assertEqual(item["actions"], ["deploy", "start", "stop", "restart"])
        with patch.object(DEVICE, "systemctl", side_effect=["", "active"]) as control:
            self.assertEqual(DEVICE.lifecycle("start", "worker"), {"id": "worker", "state": "active"})
            self.assertEqual(control.call_args_list[0].args, ("start", "example-application-telemetry.service"))
        with self.assertRaises(ValueError):
            DEVICE.lifecycle("start", "missing")
        folder = self.apps / "example"
        folder.mkdir()
        (folder / "info.json").write_text(json.dumps({
            "id": "example", "name": {"en": "Example"}, "version": "1",
            "applications": [{"id": "example", "runtime": "native",
                              "code": "/usr/bin/example"}],
        }))
        app = DEVICE.inventory()["items"][0]
        self.assertEqual(app["actions"], [])
        with self.assertRaisesRegex(ValueError, "Only registered services"):
            DEVICE.lifecycle("start", "example")

    def test_deploy_and_rollback(self):
        update = executable(payload=b"update")
        self.assertEqual(self.deploy(update), {"id": "worker", "version": "2.0"})
        self.assertEqual(self.target.read_bytes(), update)
        self.assertEqual(self.target.stat().st_mode & 0o777, 0o755)
        self.assertIn("rollback", DEVICE.inventory()["items"][0]["actions"])
        self.assertEqual(DEVICE.replace_artifact("rollback", "worker", {})["version"], "1.0")
        self.assertEqual(self.target.read_bytes(), self.original)
        self.assertEqual(DEVICE.replace_artifact("rollback", "worker", {})["version"], "2.0")
        self.assertEqual(self.target.read_bytes(), update)

    def test_validation_preserves_installed_file(self):
        for data, changes in [
            (executable(), {"sha256": "bad"}),
            (executable(), {"framework_version": "0.5.0"}),
            (executable(machine=40), {}),
            (b"not an ELF", {}),
            (executable()[:70], {}),
            (executable(), {"content_base64": "%%%"}),
            (executable(), {"version": ""}),
        ]:
            with self.subTest(changes=changes, size=len(data)):
                with self.assertRaises((ValueError, binascii.Error)):
                    self.deploy(data, **changes)
                self.assertEqual(self.target.read_bytes(), self.original)

    def test_reject_untrusted_paths_units_and_permissions(self):
        self.target.chmod(0o777)
        with self.assertRaisesRegex(ValueError, "permissions"):
            DEVICE.inventory()
        self.target.chmod(0o755)
        self.target.unlink()
        other = self.bin / "other"
        other.write_bytes(self.original)
        other.chmod(0o755)
        self.target.symlink_to(other)
        original_lstat = Path.lstat

        def linux_lstat(path):
            info = original_lstat(path)
            if path == self.target:
                fields = list(info)
                fields[0] = stat.S_IFLNK | 0o777
                return os.stat_result(fields)
            return info

        with patch.object(Path, "lstat", linux_lstat):
            with self.assertRaisesRegex(ValueError, "regular file"):
                DEVICE.inventory()
        self.target.unlink()
        self.target.write_bytes(self.original)
        self.target.chmod(0o755)
        item = json.loads(self.registration.read_text())
        item["unit"] = "mosaic-shell.service"
        self.registration.write_text(json.dumps(item))
        with self.assertRaisesRegex(ValueError, "session units"):
            DEVICE.inventory()

    def test_rollback_detects_corrupt_backup(self):
        self.deploy(executable(payload=b"update"))
        backup = next(self.state.glob("*.backup"))
        backup.write_bytes(b"corrupt")
        with self.assertRaisesRegex(ValueError, "checksum"):
            DEVICE.replace_artifact("rollback", "worker", {})

    def test_stream_requires_matching_identity_and_unit(self):
        request = dict(command="logs", id="worker", expected_device_id="1" * 32,
                       expected_framework_version="0.6.0")
        with patch.object(DEVICE.os, "execvp") as execute:
            DEVICE.stream_command("logs", request)
            self.assertEqual(execute.call_args.args[1][-2:], ["-u", "example-application-telemetry.service"])
        request["expected_device_id"] = "2" * 32
        with patch.object(DEVICE.os, "execvp") as execute:
            with self.assertRaises(ValueError):
                DEVICE.stream_command("logs", request)
            execute.assert_not_called()

    def test_metrics_from_linux_counters(self):
        proc = self.root / "proc"
        proc.mkdir()
        (proc / "meminfo").write_text("MemTotal: 1024 kB\nMemAvailable: 512 kB\n")
        with patch.object(DEVICE, "PROC", proc), \
             patch.object(DEVICE, "cpu_sample", side_effect=[(100, 50), (200, 125)]), \
             patch.object(DEVICE.time, "sleep"):
            metrics = DEVICE.metrics()
        self.assertEqual(metrics["cpu_percent"], 25)
        self.assertEqual(metrics["memory_available_bytes"], 512 * 1024)
        self.assertGreater(metrics["storage_total_bytes"], 0)


if __name__ == "__main__":
    unittest.main()
