#!/usr/bin/env python3
"""Package and check one standalone release executable."""

import argparse
import json
from pathlib import Path
import subprocess
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
TARGETS = ("universal-apple-darwin", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu")
NOTICES = ("LICENSE", "THIRD_PARTY_LICENSE", "README.md")


def package(binary, target, output):
    executable = "fixerupper.exe" if "windows" in target else "fixerupper"
    output.mkdir(parents=True, exist_ok=True)
    archive = output / f"fixerupper-v{VERSION}-{target}.zip"
    contents = [(binary, f"bin/{executable}")] + [(ROOT / name, name) for name in NOTICES]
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
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as packed:
        for path, name in contents:
            info = zipfile.ZipInfo(name, (2020, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = (0o100755 if name.startswith("bin/") else 0o100644) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            packed.writestr(info, path.read_bytes())
        info = zipfile.ZipInfo("licenses/DEPENDENCIES.txt", (2020, 1, 1, 0, 0, 0))
        info.create_system = 3
        info.external_attr = 0o100644 << 16
        info.compress_type = zipfile.ZIP_DEFLATED
        packed.writestr(info, "\n".join(lines) + "\n")
    with zipfile.ZipFile(archive) as packed:
        if packed.testzip() is not None or set(packed.namelist()) != {name for _, name in contents} | {"licenses/DEPENDENCIES.txt"}:
            raise ValueError(f"invalid archive: {archive}")
        if packed.read(f"bin/{executable}") != binary.read_bytes():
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
