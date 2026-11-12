#!/usr/bin/env python3
"""Shared release metadata and checks; no credentials or local paths in metadata."""
import argparse
import json
import plistlib
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def load():
    data = json.loads((ROOT / "release.json").read_text())
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", data["version"]):
        raise ValueError("Invalid release version")
    if not isinstance(data["build"], int) or data["build"] < 1:
        raise ValueError("Invalid bundle build number")
    if data["channel"] not in ("stable", "beta", "rc"):
        raise ValueError("Invalid release channel")
    return data


def archive_stem():
    d = load()
    return f'{d["product"]}-{d["version"]}-macos-{d["macos_arch"]}'


def check_sources():
    d = load()
    version = d["version"].split("-", 1)[0]
    for name in ("openjoincut/app/src-tauri/Cargo.toml", "openjoincut/engine-rs/Cargo.toml"):
        text = (ROOT / name).read_text()
        actual = re.search(r'^version\s*=\s*"([^"]+)"', text, re.M)[1]
        if actual != version:
            raise ValueError(f"Version mismatch in {name}: {actual} != {version}")
    actual = json.loads((ROOT / "openjoincut/app/src-tauri/tauri.conf.json").read_text())["version"]
    if actual != version:
        raise ValueError("Tauri version differs from release.json")
    return d


def write_info(app, minimum):
    d = check_sources()
    info = {
        "CFBundleName": d["product"], "CFBundleDisplayName": d["product"],
        "CFBundleExecutable": "openjoincut-app", "CFBundleIconFile": "OpenJoinCut.icns",
        "CFBundleIdentifier": d.get("identifier", "com.openjoincut.desktop"), "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": d["version"].split("-", 1)[0],
        "CFBundleVersion": str(d["build"]), "LSMinimumSystemVersion": minimum,
        "NSHighResolutionCapable": True, "NSPrincipalClass": "NSApplication",
    }
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--field")
    parser.add_argument("--stem", action="store_true")
    parser.add_argument("--write-info", type=Path)
    parser.add_argument("--minimum-macos")
    args = parser.parse_args()
    data = check_sources()
    if args.write_info:
        write_info(args.write_info, args.minimum_macos or data["minimum_macos"])
    elif args.stem:
        print(archive_stem())
    elif args.field:
        print(data[args.field])
    else:
        print(json.dumps(data))
