"""Generated layer replacement using isolated filesystem data"""

from pathlib import Path

import pytest

from tools.app_layer import replace_layer


@pytest.fixture
def files() -> list[tuple[Path, str]]:
    return [
        (Path("conf/layer.conf"), '# Generated layer\nBBPATH .= ":${LAYERDIR}"\n'),
        (Path("recipes-apps/example/example.bb"), 'SUMMARY = "Example æøå"\n'),
    ]


def test_replace_layer(tmp_path: Path, files: list[tuple[Path, str]]) -> None:
    output = tmp_path / "generated/meta-apps"
    replace_layer(output, files)
    stale = output / "recipes-apps/removed/removed.bb"
    stale.parent.mkdir()
    _ = stale.write_text("obsolete", encoding="utf-8")
    unrelated = output.parent / "keep.txt"
    _ = unrelated.write_text("keep", encoding="utf-8")

    for _ in range(2):
        replace_layer(output, files)
        assert {path.relative_to(output) for path in output.rglob("*") if path.is_file()} == {
            path for path, _ in files
        }
        for path, content in files:
            assert (output / path).read_bytes() == content.encode("utf-8")
        assert unrelated.read_text() == "keep"
        assert set(output.parent.iterdir()) == {output, unrelated}

    replace_layer(output, [])
    assert output.is_dir()
    assert list(output.iterdir()) == []


@pytest.mark.parametrize("failure", ["write", "install", "restore"])
def test_failure_preserves_previous_layer(
    tmp_path: Path, files: list[tuple[Path, str]],
    monkeypatch: pytest.MonkeyPatch, failure: str,
) -> None:
    output = tmp_path / "meta-apps"
    output.mkdir()
    _ = (output / "previous.bb").write_text("previous", encoding="utf-8")
    original_rename = Path.rename

    def fail_install(source: Path, target: Path) -> Path:
        if target == output and (source.name == "new" or failure == "restore"):
            raise OSError("rename failed")
        return original_rename(source, target)

    if failure == "write":
        files = files + [(Path("bad.txt"), "\ud800")]
        expected = UnicodeError
    else:
        monkeypatch.setattr(Path, "rename", fail_install)
        expected = OSError

    with pytest.raises(expected):
        replace_layer(output, files)

    if failure == "restore":
        backups = list(tmp_path.glob(".meta-apps-*/old/previous.bb"))
        assert len(backups) == 1
        assert backups[0].read_text() == "previous"
    else:
        assert (output / "previous.bb").read_text() == "previous"
        assert set(output.iterdir()) == {output / "previous.bb"}
        assert list(tmp_path.iterdir()) == [output]


@pytest.mark.parametrize("invalid", [Path("../escape"), Path("/escape")])
def test_rejects_paths_outside_layer(tmp_path: Path, invalid: Path) -> None:
    with pytest.raises(ValueError, match="layer-relative path"):
        replace_layer(tmp_path / "meta-apps", [(invalid, "bad")])
    assert list(tmp_path.iterdir()) == []


@pytest.mark.parametrize("kind", ["file", "symlink"])
def test_rejects_non_directory_output(tmp_path: Path, kind: str) -> None:
    output = tmp_path / "meta-apps"
    if kind == "file":
        _ = output.write_text("keep", encoding="utf-8")
    else:
        output.symlink_to(tmp_path, target_is_directory=True)
    with pytest.raises(ValueError, match="generated layer directory"):
        replace_layer(output, [])
    assert output.is_symlink() if kind == "symlink" else output.read_text() == "keep"
