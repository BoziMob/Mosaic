#!/usr/bin/env python3
"""Check extracted release onboarding without launching Studio or a builder."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: smoke-package.py <extracted-package-directory-or-app>")
    package = Path(sys.argv[1]).resolve(strict=True)
    mac = package.suffix == ".app"
    framework = package / "Contents/Resources" if mac else package
    binary = package / ("Contents/MacOS/mosaic" if mac else "bin/mosaic")
    studio = binary.with_name("mosaic-studio")
    for path in (binary, studio, framework / "LICENSE", framework / "MOSAIC_RELEASE",
                 framework / "setup-build-env", framework / "compose.project.yml",
                 framework / "docs/mosaic-logo.jpg"):
        if not path.is_file():
            sys.exit(f"missing packaged file: {path}")
    release = (framework / "MOSAIC_RELEASE").read_text().strip()
    env = dict(os.environ)
    env.pop("MOSAIC_ROOT", None)

    def run(*args, cwd, success=True):
        result = subprocess.run(args, cwd=cwd, env=env, text=True, capture_output=True)
        if (result.returncode == 0) != success:
            raise RuntimeError(f"unexpected exit {result.returncode}: {args}\n{result.stdout}{result.stderr}")
        return result.stdout

    with tempfile.TemporaryDirectory(prefix="mosaic-onboarding-") as directory:
        root = Path(directory)
        version = run(str(binary), "--version", cwd=root).strip()
        if version != "mosaic-cli " + release:
            raise RuntimeError(f"CLI version disagrees with packaged release: {version}")
        studio_version = run(str(studio), "--version", cwd=root).strip()
        if studio_version != "mosaic-studio " + release:
            raise RuntimeError(f"Studio version disagrees with packaged release: {studio_version}")
        print(version)
        # A broken checkout in cwd must not override the installed framework.
        checkout = root / "checkout"
        checkout.mkdir()
        (checkout / "setup-build-env").touch()
        (checkout / "Cargo.toml").touch()
        decoy = checkout / "apps/broken"
        decoy.mkdir(parents=True)
        (decoy / "mosaic-app.json").write_text("invalid JSON")
        run(str(binary), "validate", cwd=checkout)
        for schema in ("project", "variant", "manifest", "manifest-v2"):
            bundled = json.loads((framework / "schemas" / f"{schema}.schema.json").read_text())
            actual = json.loads(run(str(binary), "schema", schema, cwd=root))
            if actual != bundled:
                raise RuntimeError(f"packaged schema differs from CLI: {schema}")
        for name in ("empty", "hello"):
            args = [str(binary), "project", "new", name]
            if name == "hello":
                args.append("--hello-world")
            run(*args, cwd=root)
            pin = json.loads((root / name / "mosaic-project.json").read_text())["mosaic_version"]
            if pin != release:
                raise RuntimeError(f"new project has incorrect release pin: {pin}")
            for profile in ("dev", "prod"):
                json.loads(run(str(binary), "project", "validate", name,
                               "--profile", profile, "--target", "qemu", cwd=root))
        project = root / "hello"
        run("git", "init", "-q", cwd=project)
        run("git", "add", ".", cwd=project)
        run("git", "-c", "user.name=Package smoke", "-c", "user.email=smoke@example.invalid",
            "-c", "commit.gpgsign=false", "commit", "-qm", "Initial project", cwd=project)
        run("git", "clone", "-q", str(project), "clone", cwd=root)
        clone = root / "clone"
        if (clone / ".mosaic").exists():
            raise RuntimeError("fresh clone unexpectedly contains local workspace data")
        run(str(binary), "project", "validate", str(clone), cwd=root)
        config = clone / "mosaic-project.json"
        data = json.loads(config.read_text())
        data["mosaic_version"] = "9999.0.0"
        config.write_text(json.dumps(data))
        before = config.read_bytes()
        run(str(binary), "project", "validate", str(clone), cwd=root, success=False)
        if config.read_bytes() != before:
            raise RuntimeError("version rejection changed project configuration")
    print("PASS: schemas, empty and Hello World projects, profiles, fresh clone and version rejection")
    print("GUI, Docker, image boot, SDK execution and clean-host installation remain manual checks")


if __name__ == "__main__":
    main()
