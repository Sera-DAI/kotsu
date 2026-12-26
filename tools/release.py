"""Builds the files of a Kotsu release into `dist/`. It publishes nothing.

Needs `cargo-zigbuild`: it builds the Windows program from Linux and makes the Linux one run
on older systems than this one. Usage: python tools/release.py
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUST = ROOT / "rust"
WINDOW = RUST / "window"
DIST = ROOT / "dist"
# glibc 2.28: Debian 10, Ubuntu 20.04 and anything newer.
LINUX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-gnu"
TARGETS = {
    LINUX: (f"{LINUX}.2.28", "kotsu", "kotsu-linux-x64"),
    WINDOWS: (WINDOWS, "kotsu.exe", "kotsu-windows-x64.exe"),
}


def cargo(*args: str) -> str:
    command = ["cargo", *args, "--locked", "--manifest-path", str(RUST / "Cargo.toml")]
    # The compiler writes the path of every source file inside the program.
    flags = f"--remap-path-prefix={ROOT}=kotsu --remap-path-prefix={Path.home()}=home"
    env = {**os.environ, "RUSTFLAGS": flags}
    done = subprocess.run(command, check=True, text=True, stdout=subprocess.PIPE, env=env)
    return done.stdout


def licenses() -> str:
    """The notices of everything that goes inside the programs."""
    packages: dict[str, dict] = {}
    for target in TARGETS:
        data = json.loads(cargo("metadata", "--format-version=1", f"--filter-platform={target}"))
        known = {p["id"]: p for p in data["packages"]}
        nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
        todo = [p["id"] for p in data["packages"] if p["name"] == "kotsu-window"]
        while todo:
            id_ = todo.pop()
            if id_ in packages:
                continue
            packages[id_] = known[id_]
            for dep in nodes[id_]["deps"]:
                # Build and test tools do not go inside the program.
                if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                    todo.append(dep["pkg"])
    font = (WINDOW / "assets" / "OFL.txt").read_text(encoding="utf-8")
    parts = [f"Chakra Petch (font)\n\n{font.strip()}"]
    apache, without_text = "", []
    for package in sorted(packages.values(), key=lambda p: (p["name"], p["version"])):
        if package["source"] is None:
            continue  # Kotsu itself
        folder = Path(package["manifest_path"]).parent
        names = ("licen", "copying", "notice", "unlicense")
        files = [f for f in folder.iterdir() if f.is_file() and f.name.lower().startswith(names)]
        # egui keeps the notices of its fonts next to them.
        fonts = list(folder.glob("fonts/*.txt"))
        texts = [
            f.read_text(encoding="utf-8", errors="replace").strip()
            for f in sorted(files) + sorted(fonts)
        ]
        title = f"{package['name']} {package['version']} ({package['license']})"
        if not files:
            if "Apache-2.0" not in package["license"]:
                raise SystemExit(f"{title}: no license text, look for it by hand")
            without_text.append(title)
        if fonts or files:
            parts.append("\n\n".join([title, *texts]))
        for file, text in zip(sorted(files), texts, strict=False):
            if "apache" in file.name.lower() and "END OF TERMS AND CONDITIONS" in text:
                apache = apache or text
    if not apache:
        raise SystemExit("no copy of the Apache License 2.0 found")
    # These packages come without the text; all of them can be used under Apache 2.0.
    parts.append("\n".join(["Used under the Apache License 2.0:", *without_text, "", apache]))
    return ("\n\n" + "=" * 80 + "\n\n").join(parts) + "\n"


def main() -> None:
    shutil.rmtree(DIST, ignore_errors=True)
    DIST.mkdir()
    for target, (wanted, built, name) in TARGETS.items():
        cargo("zigbuild", "--quiet", "--release", "--package=kotsu-window", f"--target={wanted}")
        shutil.copy(RUST / "target" / target / "release" / built, DIST / name)
    shutil.copy(WINDOW / "assets" / "kotsu.svg", DIST)
    shutil.copy(WINDOW / "assets" / "kotsu.ico", DIST)
    (DIST / "LICENSES.txt").write_text(licenses(), encoding="utf-8", newline="\n")
    for file in DIST.iterdir():
        if str(Path.home()).encode() in file.read_bytes():
            raise SystemExit(f"{file.name} shows the personal folder of who built it")
    sums = [f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}" for f in DIST.iterdir()]
    text = "\n".join(sorted(sums, key=lambda line: line[66:])) + "\n"
    (DIST / "SHA256SUMS").write_text(text, encoding="utf-8", newline="\n")
    print(text, end="")


if __name__ == "__main__":
    main()
