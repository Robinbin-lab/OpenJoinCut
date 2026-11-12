#!/usr/bin/env python3
"""Bundle a built .app and its Mach-O dependency closure. Never modifies Homebrew."""
import argparse, hashlib, json, os, plistlib, re, shutil, subprocess
from pathlib import Path
from release_meta import load as release_metadata

ROOT = Path(__file__).resolve().parents[1]
SYSTEM = ("/System/Library/", "/usr/lib/")

def run(*args):
    return subprocess.check_output([str(a) for a in args], text=True, stderr=subprocess.STDOUT)

def dependencies(path):
    identity = run("otool", "-D", path).splitlines()[1:]
    return [line.strip().split(" (")[0] for line in run("otool", "-L", path).splitlines()[1:]
            if line.strip().split(" (")[0] not in identity]

def rpaths(path):
    return re.findall(r"cmd LC_RPATH\s+cmdsize \d+\s+path (.*?) \(offset", run("otool", "-l", path))

def resolve(dep, owner):
    if dep.startswith(SYSTEM): return None
    if dep == "@rpath/" + owner.name: return owner.resolve()
    candidates = [dep.replace("@loader_path", str(owner.parent))]
    if dep.startswith("@rpath/"):
        candidates = [str(Path(p.replace("@loader_path", str(owner.parent))) / dep[7:]) for p in rpaths(owner)]
    for candidate in candidates:
        if Path(candidate).is_file(): return Path(candidate).resolve()
    raise RuntimeError(f"Unresolved dependency {dep} in {owner.name}")

def closure(seeds):
    graph = {}; queue = list(seeds)
    while queue:
        owner = queue.pop().resolve()
        if owner in graph: continue
        refs = {}
        for dep in dependencies(owner):
            target = resolve(dep, owner)
            if target and target != owner: refs[dep] = target; queue.append(target)
        graph[owner] = refs
    return graph

def bundle(app, prefix, overrides=None):
    app = app.resolve(); contents = app / "Contents"
    executable = contents / "MacOS/openjoincut-app"
    if not executable.is_file(): raise RuntimeError("Build the app first")
    helpers = [p.resolve() for p in (contents / "MacOS").iterdir() if p.is_file() and p != executable]
    seeds = [executable, *helpers, prefix / "bin/ffmpeg", prefix / "bin/ffprobe", prefix / "lib/libmpv.dylib"]
    graph = closure(seeds); frameworks = contents / "Frameworks"; binaries = contents / "Resources/bin"
    frameworks.mkdir(parents=True, exist_ok=True); binaries.mkdir(parents=True, exist_ok=True)
    dest = {}; names = {}; versions = []; formulas = {}
    for source in graph:
        name = source.name
        if name in names and names[name] != source: raise RuntimeError(f"Library filename collision: {name}")
        names[name] = source
        is_app_binary = source == executable or source in helpers
        target = source if is_app_binary else (binaries if name in ("ffmpeg", "ffprobe") else frameworks) / name
        actual = (overrides / name) if overrides and (overrides / name).is_file() else source
        if not is_app_binary: shutil.copy2(actual, target); target.chmod(0o755)
        dest[source] = target
        architecture = run("lipo", "-archs", target).strip()
        if "arm64" not in architecture.split(): raise RuntimeError(f"Missing arm64: {name}")
        minimum = re.search(r"minos\s+([\d.]+)", run("vtool", "-show-build", target))
        if minimum: versions.append(minimum[1])
        parts = source.parts
        if "Cellar" in parts:
            i = parts.index("Cellar"); cellar = Path(*parts[:i+3]); formulas[parts[i+1]] = cellar
    # All non-system loads are relative to the loader, including helper executables.
    for source, target in dest.items():
        actual = (overrides / source.name) if overrides and (overrides / source.name).is_file() else source
        for dep in dependencies(actual):
            if dep.startswith(SYSTEM): continue
            resolved = resolve(dep, actual)
            if resolved == actual.resolve(): continue
            replacement = dest.get(resolved)
            if replacement is None:
                replacement = next((p for p in dest.values() if p.name == resolved.name), None)
            if replacement is None: raise RuntimeError(f"Override adds an unbundled library: {dep}")
            relative = os.path.relpath(replacement, target.parent)
            run("install_name_tool", "-change", dep, "@loader_path/" + relative, target)
        if target.suffix == ".dylib": run("install_name_tool", "-id", "@rpath/" + target.name, target)
        for p in rpaths(target):
            if p.startswith("/") and not p.startswith(SYSTEM): run("install_name_tool", "-delete_rpath", p, target)
    link = frameworks / "libmpv.dylib"
    if not link.exists(): link.symlink_to((prefix / "lib/libmpv.dylib").resolve().name)
    release = release_metadata()
    versions.append(release["minimum_macos"])
    minimum = max(versions, key=lambda v: tuple(map(int, v.split('.'))))
    if minimum != release["minimum_macos"]:
        raise RuntimeError(f"Dependency requires macOS {minimum}; release declares {release['minimum_macos']}")
    info = contents / "Info.plist"
    data = plistlib.loads(info.read_bytes()); data["LSMinimumSystemVersion"] = minimum
    data["CFBundleVersion"] = str(release["build"]); data["CFBundleName"] = data["CFBundleDisplayName"] = release["product"]
    info.write_bytes(plistlib.dumps(data))
    manifest = {"product":release["product"], "release":release["version"], "architecture":release["macos_arch"], "minimum_macos":minimum,
                "libraries":sorted(p.name for p in frameworks.iterdir()), "components":[]}
    license_root = contents / "Resources/Licenses"; license_root.mkdir(parents=True, exist_ok=True)
    for name, cellar in sorted(formulas.items()):
        folder = license_root / name; folder.mkdir(exist_ok=True)
        sbom = json.loads((cellar / "sbom.spdx.json").read_text())
        source = [p for p in sbom["packages"] if p["SPDXID"].startswith(("SPDXRef-Archive-", "SPDXRef-Patch-"))]
        manifest["components"].append({"name":name, "version":cellar.name, "sources":source,
                                       "rebuilt":bool(overrides and any((overrides/p.name).is_file() for p in graph if cellar in p.parents))})
        for p in cellar.iterdir():
            if p.is_file() and re.search(r"license|copying|copyright|notice|authors", p.name, re.I): shutil.copy2(p, folder / p.name)
        recipe = cellar / ".brew" / (name + ".rb")
        if recipe.exists(): shutil.copy2(recipe, folder / "homebrew-formula.rb")
    for name in ["LICENSE", "COPYING.GPL-3.0", "THIRD_PARTY_NOTICES.md"]:
        if (ROOT / name).exists(): shutil.copy2(ROOT / name, license_root / name)
    for p in (ROOT / "release/licenses").glob("*"):
        if p.is_dir(): shutil.copytree(p, license_root / p.name, dirs_exist_ok=True)
    (contents / "Resources/dependencies.json").write_text(json.dumps(manifest, indent=2) + "\n")
    return manifest

def verify(app):
    contents=app.resolve()/"Contents"; binaries=[]; failures=[]
    for folder in [contents/"MacOS", contents/"Frameworks", contents/"Resources/bin"]:
        for p in folder.glob("*"):
            if p.is_symlink() or not p.is_file(): continue
            binaries.append(p)
            for dep in dependencies(p):
                if dep.startswith(SYSTEM): continue
                if dep.startswith("@rpath/") and dep[7:]==p.name: continue
                if not dep.startswith("@loader_path/") or not (p.parent/dep[len("@loader_path/"):]).is_file(): failures.append((p.name,dep))
            for private in [str(ROOT).encode(), str(Path.home()).encode()]:
                if private in p.read_bytes(): failures.append((p.name,"private build path"))
    if failures: raise RuntimeError(json.dumps(failures))
    return {"binaries":len(binaries),"external_non_system_loads":0,"private_build_paths":0}

if __name__ == "__main__":
    parser=argparse.ArgumentParser();parser.add_argument("app",type=Path)
    parser.add_argument("--prefix",type=Path,default=Path("/opt/homebrew"));parser.add_argument("--overrides",type=Path)
    parser.add_argument("--verify-only",action="store_true");args=parser.parse_args()
    if not args.verify_only:
        manifest=bundle(args.app,args.prefix,args.overrides)
        print(json.dumps({"components":len(manifest["components"]),"minimum_macos":manifest["minimum_macos"]}))
    print(json.dumps(verify(args.app)))
