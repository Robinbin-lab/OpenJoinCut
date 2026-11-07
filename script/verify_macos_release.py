#!/usr/bin/env python3
"""Validate the production app and exact contents of its distributable archives."""
import argparse
import hashlib
import json
import plistlib
import re
import subprocess
import tempfile
from pathlib import Path

from bundle_macos import verify as verify_dependencies
from release_meta import check_sources


def files(app):
    result = {}
    for p in app.rglob("*"):
        if p.is_symlink():
            result[str(p.relative_to(app))] = "symlink:" + str(p.readlink())
        elif p.is_file():
            result[str(p.relative_to(app))] = hashlib.sha256(p.read_bytes()).hexdigest()
    return result


def verify_app(app):
    d = check_sources()
    contents = app / "Contents"
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    if (info.get("CFBundleShortVersionString"), info.get("CFBundleVersion"), info.get("LSMinimumSystemVersion")) != (
        d["version"].split("-", 1)[0], str(d["build"]), d["minimum_macos"]
    ):
        raise RuntimeError("Bundle version/build/minimum macOS differs from release.json")
    binary = contents / "MacOS/openjoincut-app"
    payload = binary.read_bytes()
    for token in (b"qa_save_report", b"qa_native_snapshot"):
        if token in payload:
            raise RuntimeError("Refusing to distribute QA build: " + token.decode())
    manifest = json.loads((contents / "Resources/dependencies.json").read_text())
    if manifest["release"] != d["version"] or manifest["minimum_macos"] != d["minimum_macos"]:
        raise RuntimeError("Dependency manifest is from another release")
    for name in ("LICENSE", "COPYING.GPL-3.0", "THIRD_PARTY_NOTICES.md"):
        if not (contents / "Resources/Licenses" / name).is_file():
            raise RuntimeError("Missing license notice: " + name)
    def version_tuple(value):
        return tuple((list(map(int, value.split("."))) + [0, 0, 0])[:3])
    expected_minimum = version_tuple(d["minimum_macos"])
    for folder in (contents / "MacOS", contents / "Frameworks", contents / "Resources/bin"):
        for p in folder.iterdir():
            if p.is_symlink() or not p.is_file():
                continue
            architecture = subprocess.check_output(["lipo", "-archs", str(p)], text=True).split()
            if d["macos_arch"] not in architecture:
                raise RuntimeError("Wrong architecture: " + p.name)
            build = subprocess.check_output(["vtool", "-show-build", str(p)], text=True)
            minimum = re.search(r"minos\s+([\d.]+)", build)
            if minimum and version_tuple(minimum[1]) > expected_minimum:
                raise RuntimeError("Incompatible deployment target: " + p.name)
    dependencies = verify_dependencies(app)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", str(app)], check=True)
    return {"status": "PASS", "version": d["version"], "build": d["build"], **dependencies}


def verify_archives(app, zip_path=None, dmg_path=None):
    expected = files(app)
    verified = []
    if zip_path:
        with tempfile.TemporaryDirectory(prefix="openjoincut-zip-") as folder:
            subprocess.run(["ditto", "-x", "-k", str(zip_path), folder], check=True)
            extracted = Path(folder) / app.name
            if files(extracted) != expected:
                raise RuntimeError("ZIP app differs from validated production bundle")
            verify_app(extracted)
            verified.append("zip")
    if dmg_path:
        subprocess.run(["hdiutil", "verify", str(dmg_path)], check=True, stdout=subprocess.DEVNULL)
        mount = plistlib.loads(subprocess.check_output(["hdiutil", "attach", "-readonly", "-nobrowse", "-plist", str(dmg_path)]))
        point = next(Path(e["mount-point"]) for e in mount["system-entities"] if "mount-point" in e)
        try:
            extracted = point / app.name
            if files(extracted) != expected:
                raise RuntimeError("DMG app differs from validated production bundle")
            verify_app(extracted)
            verified.append("dmg")
        finally:
            subprocess.run(["hdiutil", "detach", str(point)], check=True, stdout=subprocess.DEVNULL)
    return {"identical_bundle_files": len(expected), "verified_archives": verified}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("app", type=Path)
    parser.add_argument("--zip", type=Path)
    parser.add_argument("--dmg", type=Path)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    report = verify_app(args.app)
    if args.zip or args.dmg:
        report.update(verify_archives(args.app, args.zip, args.dmg))
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))
