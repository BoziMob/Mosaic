import os
from pathlib import Path
import shutil
import subprocess

import pytest


ROOT = Path(__file__).resolve().parents[2]
CONFIGS = ROOT / "yocto/layers/meta-mosaic-product/conf/multiconfig"


def test_rpi_profiles_cover_bsp():
    machines = ROOT / "yocto/sources/meta-raspberrypi/conf/machine"
    if not machines.is_dir():
        pytest.skip("Raspberry Pi submodule is not initialized")

    expected = set()
    for machine in machines.glob("raspberrypi*.conf"):
        for profile in ("dev", "prod"):
            config = CONFIGS / f"{machine.stem}-{profile}.conf"
            expected.add(config)
            content = config.read_text()
            assert f'MACHINE = "{machine.stem}"' in content
            assert f'MOSAIC_BUILD_PROFILE = "{profile}"' in content
            assert "require conf/multiconfig/rpi.inc" in content
    assert expected == set(CONFIGS.glob("raspberrypi*.conf"))


def test_build_selects_only_requested_pi_profiles(tmp_path):
    shutil.copy2(ROOT / "mosaic-build", tmp_path)
    tools = tmp_path / "tools"
    tools.mkdir()
    (tools / "generate_app_layer.py").touch()
    bitbake = tmp_path / "bitbake"
    bitbake.write_text(
        '#!/bin/sh\necho "$MOSAIC_RPI_CONFIGS"\necho "$BB_ENV_PASSTHROUGH_ADDITIONS"\necho "$@"\n'
    )
    bitbake.chmod(0o755)
    args = [
        "mc:raspberrypi4-64-dev:mosaic-image",
        "mc:qemu-prod:mosaic-image",
        "mc:raspberrypi4-64-dev:shell",
        "mc:raspberrypi-cm5-io-board-prod:mosaic-image",
    ]
    env = dict(os.environ, PATH=f"{tmp_path}:{os.environ['PATH']}", BB_ENV_PASSTHROUGH_ADDITIONS="EXISTING")
    output = subprocess.check_output([tmp_path / "mosaic-build", *args], env=env, text=True)
    profiles, passthrough, forwarded = output.splitlines()
    assert profiles.split() == ["raspberrypi4-64-dev", "raspberrypi-cm5-io-board-prod"]
    assert passthrough.split() == ["EXISTING", "MOSAIC_RPI_CONFIGS"]
    assert forwarded.split() == args
