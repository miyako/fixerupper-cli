#!/usr/bin/env python3
"""Package and check one standalone release executable."""

import argparse
import io
import json
from pathlib import Path
import subprocess
import tarfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = ("linux-x64", "linux-arm64", "macos-universal", "windows-x64")
NOTICES = ("LICENSE", "THIRD_PARTY_LICENSE", "README.md")


def package(binary, target, output):
    executable = "fixerupper.exe" if target.startswith("windows-") else "fixerupper"
    output.mkdir(parents=True, exist_ok=True)
    archive = output / f"fixerupper-{target}.tar.xz"
    contents = [(binary, executable)] + [(ROOT / name, name) for name in NOTICES]
    metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1"], cwd=ROOT))
    lines = []
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if package["name"] == "fixerupper":
            continue
        lines.append(f'{package["name"]} {package["version"]}: {package.get("license") or "see license file"}')
        directory = Path(package["manifest_path"]).parent
        for license_file in sorted(directory.glob("LICENSE*")):
            if license_file.is_file():
                contents.append((license_file, f'licenses/{package["name"]}-{package["version"]}/{license_file.name}'))
        if package.get("license_file"):
            license_file = directory / package["license_file"]
            if license_file.is_file() and all(path != license_file for path, _ in contents):
                contents.append((license_file, f'licenses/{package["name"]}-{package["version"]}/{license_file.name}'))
    entries = {name for _, name in contents} | {"licenses/DEPENDENCIES.txt"}

    def add(packed, name, data, mode):
        info = tarfile.TarInfo(name)
        info.size = len(data)
        info.mtime = 0
        info.mode = mode
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        packed.addfile(info, io.BytesIO(data))

    with tarfile.open(archive, "x:xz") as packed:
        for path, name in contents:
            add(packed, name, path.read_bytes(), 0o755 if name == executable else 0o644)
        add(packed, "licenses/DEPENDENCIES.txt", ("\n".join(lines) + "\n").encode(), 0o644)

    with tarfile.open(archive, "r:xz") as packed:
        members = packed.getmembers()
        if {member.name for member in members} != entries or not all(member.isfile() for member in members):
            raise ValueError(f"invalid archive: {archive}")
        if packed.extractfile(executable).read() != binary.read_bytes():
            raise ValueError(f"executable mismatch: {archive}")
    print(archive)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if not args.binary.is_file() or args.binary.stat().st_size == 0:
        parser.error("binary must be a nonempty file")
    package(args.binary, args.target, args.output)


if __name__ == "__main__":
    main()
