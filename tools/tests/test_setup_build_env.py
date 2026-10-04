"""Check setup and environment reuse without downloads or a Yocto build"""

import os
import shutil
import subprocess
import sys
from pathlib import Path
from textwrap import dedent

import pytest


pytestmark = pytest.mark.parametrize("shell", ["bash", "zsh"])


@pytest.fixture
def checkout(tmp_path: Path) -> Path:
    root = tmp_path.resolve() / "mosaic checkout"
    root.mkdir()
    source = Path(__file__).resolve().parents[2] / "setup-build-env"
    _ = shutil.copyfile(source, root / "setup-build-env")
    _ = shutil.copy2(source.parent / "mosaic-build", root / "mosaic-build")
    (root / "tools").mkdir()
    _ = (root / "tools/requirements.txt").write_text("example==1\n")
    templates = root / "yocto/layers/meta-mosaic-product/conf/templates/mosaic"
    templates.mkdir(parents=True)
    for name in ("local.conf.sample", "bblayers.conf.sample"):
        (templates / name).touch()
    oe = root / "yocto/sources/openembedded-core"
    oe.mkdir(parents=True)
    _ = (oe / "oe-init-build-env").write_text('mkdir -p "$1"\ncd "$1" || return 1\n')

    # Use real virtual environments, replacing only pip's network operation
    (root / "stubs").mkdir()
    _ = (root / "stubs/pip.py").write_text(dedent('''
        import os
        import sys
        from pathlib import Path

        root = Path(os.environ["TEST_ROOT"])
        with (root / "installs").open("a") as calls:
            calls.write("install\\n")
        sys.exit(int((root / "fail-install").exists()))
    '''))
    return root


def run_setup(
    root: Path, shell: str, *, repeat: bool = False, prebuilt: Path | None = None,
) -> subprocess.CompletedProcess[str]:
    shell_path = shutil.which(shell)
    if shell_path is None:
        pytest.skip(f"{shell} is not installed")
    env = {
        **os.environ,
        "PATH": f"{Path(sys.executable).parent}:{os.environ['PATH']}",
        "PYTHONPATH": str(root / "stubs"),
        "TEST_ROOT": str(root),
        "MOSAIC_PREBUILT_TOOLS": str(prebuilt) if prebuilt else "",
    }
    command = 'git() { :; }\nsource "$TEST_ROOT/setup-build-env" || exit $?\n'
    if repeat:
        command += 'source "$TEST_ROOT/setup-build-env" || exit $?\n'
    command += 'printf "%s\\n" "$VIRTUAL_ENV" "$PWD" "$(command -v python3)" "$(command -v mosaic-build)" "$PATH"\n'
    return subprocess.run([shell_path, "-c", command], cwd=root.parent, env=env, text=True, capture_output=True)


def test_first_setup_and_reentry(checkout: Path, shell: str) -> None:
    result = run_setup(checkout, shell, repeat=True)
    assert result.returncode == 0, result.stderr
    lines = result.stdout.splitlines()
    assert lines[:4] == [
        str(checkout / ".venv-tools"), str(checkout / "build"), str(checkout / ".venv-tools/bin/python3"),
        str(checkout / "mosaic-build"),
    ]
    assert lines[4].split(os.pathsep).count(str(checkout)) == 1
    assert (checkout / "installs").read_text() == "install\n"
    assert (checkout / ".venv-tools/.mosaic-requirements.txt").read_text() == "example==1\n"


def test_failed_install_can_retry(checkout: Path, shell: str) -> None:
    failure = checkout / "fail-install"
    failure.touch()
    result = run_setup(checkout, shell)
    assert result.returncode != 0
    assert "Could not install" in result.stderr
    assert not (checkout / "build").exists()
    assert not (checkout / ".venv-tools/.mosaic-requirements.txt").exists()

    failure.unlink()
    result = run_setup(checkout, shell)
    assert result.returncode == 0, result.stderr
    assert (checkout / "installs").read_text() == "install\ninstall\n"


def test_prebuilt_environment(checkout: Path, shell: str) -> None:
    prebuilt = checkout.parent / "prebuilt tools"
    _ = subprocess.run([sys.executable, "-m", "venv", "--without-pip", str(prebuilt)], check=True)
    requirements = checkout / "tools/requirements.txt"
    _ = shutil.copyfile(requirements, prebuilt / ".mosaic-requirements.txt")
    result = run_setup(checkout, shell, prebuilt=prebuilt)
    assert result.returncode == 0, result.stderr
    assert result.stdout.splitlines()[0] == str(prebuilt)
    assert result.stdout.splitlines()[3] == str(checkout / "mosaic-build")
    assert not (checkout / ".venv-tools").exists()
    assert not (checkout / "installs").exists()

    _ = requirements.write_text("example==2\n")
    result = run_setup(checkout, shell, prebuilt=prebuilt)
    assert result.returncode != 0
    assert "docker compose build" in result.stderr
    assert not (checkout / "installs").exists()
