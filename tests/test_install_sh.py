"""The Linux installer, with a temporary home and files from disk: no network."""

from __future__ import annotations

import hashlib
import os
import subprocess
import sys
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parent.parent / "install.sh"
pytestmark = pytest.mark.skipif(sys.platform != "linux", reason="Linux installer")


@pytest.fixture
def release(tmp_path: Path) -> Path:
    folder = tmp_path / "release"
    folder.mkdir()
    (folder / "kotsu-linux-x64").write_text("#!/bin/sh\necho kotsu 9.9.9\n")
    (folder / "kotsu.svg").write_text("<svg/>")
    sums = [
        f"{hashlib.sha256((folder / name).read_bytes()).hexdigest()}  {name}\n"
        for name in ("kotsu-linux-x64", "kotsu.svg")
    ]
    (folder / "SHA256SUMS").write_text("".join(sums))
    return folder


def install(tmp_path: Path, release: Path, *args: str) -> subprocess.CompletedProcess[str]:
    home = tmp_path / "my home"
    home.mkdir(exist_ok=True)
    env = {"HOME": str(home), "PATH": os.environ["PATH"], "KOTSU_FROM": release.as_uri()}
    return subprocess.run(["sh", str(SCRIPT), *args], env=env, text=True, capture_output=True)


def files(tmp_path: Path) -> set[str]:
    home = tmp_path / "my home"
    return {str(f.relative_to(home)) for f in home.rglob("*") if not f.is_dir()}


INSTALLED = {
    ".local/bin/kotsu",
    ".local/share/applications/kotsu.desktop",
    ".local/share/icons/hicolor/scalable/apps/kotsu.svg",
}


def test_installs_updates_and_removes_keeping_the_data(tmp_path: Path, release: Path) -> None:
    for _ in range(2):
        done = install(tmp_path, release)
        assert done.returncode == 0, done.stderr
        assert "Installed: kotsu 9.9.9" in done.stdout
        assert files(tmp_path) == INSTALLED
    home = tmp_path / "my home"
    assert os.access(home / ".local/bin/kotsu", os.X_OK)
    menu = (home / ".local/share/applications/kotsu.desktop").read_text()
    assert f'Exec="{home}/.local/bin/kotsu"' in menu
    data = home / ".local/share/kotsu/kotsu.sqlite"
    data.parent.mkdir()
    data.write_text("data")
    assert install(tmp_path, release, "--remove").returncode == 0
    assert files(tmp_path) == {".local/share/kotsu/kotsu.sqlite"}


@pytest.mark.parametrize("name", ["kotsu-linux-x64", "kotsu.svg"])
def test_a_damaged_download_installs_nothing(tmp_path: Path, release: Path, name: str) -> None:
    with (release / name).open("a") as file:
        file.write("damaged")
    done = install(tmp_path, release)
    assert done.returncode == 1 and "damaged" in done.stderr
    assert files(tmp_path) == set()


@pytest.mark.parametrize("args", [(), ("--remove",)])
def test_the_old_version_is_never_touched(
    tmp_path: Path, release: Path, args: tuple[str, ...]
) -> None:
    program = tmp_path / "my home/.local/bin/kotsu"
    program.parent.mkdir(parents=True)
    program.symlink_to("/old/pipx/kotsu")
    done = install(tmp_path, release, *args)
    assert done.returncode == 1 and "pipx uninstall kotsu-cli" in done.stderr
    assert program.is_symlink() and files(tmp_path) == {".local/bin/kotsu"}
