#!/usr/bin/env python3
"""Collect notices without exporting build-machine paths."""
import json, re, shutil, subprocess, tarfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
data=json.loads(subprocess.check_output(['cargo','metadata','--manifest-path',str(ROOT/'openjoincut/Cargo.toml'),'--locked','--format-version','1'],text=True))
out=ROOT/'release/licenses/rust';out.mkdir(parents=True,exist_ok=True);manifest=[]
for pkg in data['packages']:
    if not pkg.get('source'):continue
    source=Path(pkg['manifest_path']).parent
    dest=out/(pkg['name']+'-'+pkg['version']);dest.mkdir(exist_ok=True)
    files=[p for p in source.iterdir() if p.is_file() and re.search('license|copying|copyright|notice',p.name,re.I)]
    if pkg.get('license_file'):files.append(source/pkg['license_file'])
    for p in files:
        if p.is_file():shutil.copy2(p,dest/p.name)
    manifest.append({'name':pkg['name'],'version':pkg['version'],'license':pkg.get('license'),
        'repository':pkg.get('repository'),'license_files':sorted(p.name for p in dest.iterdir())})
(out/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
feather=ROOT/'release/licenses/feather-icons';feather.mkdir(exist_ok=True)
shutil.copy2(ROOT/'openjoincut/app/src/licenses/feather-icons.txt',feather/'LICENSE')
print(json.dumps({'rust_packages':len(manifest),'with_license_text':sum(bool(p['license_files']) for p in manifest)}))
source_manifest=ROOT/'release/dependency-sources/manifest.json'
if source_manifest.exists():
    native=json.loads(source_manifest.read_text())
    extras=ROOT/'release/licenses/embedded-native';extras.mkdir(exist_ok=True)
    (extras/'source-manifest.json').write_text(json.dumps(native,indent=2)+'\n')
    for item in native:
        if not item.get('resource') and item['component'] not in ('fast_float','vulkan-headers'):continue
        source=source_manifest.parent/item['file']
        folder=extras/(item['component']+'-'+item.get('resource',item['version']));folder.mkdir(exist_ok=True)
        with tarfile.open(source) as archive:
            for member in archive.getmembers():
                path=Path(member.name)
                if member.isfile() and len(path.parts)<=4 and re.search('license|copying|copyright|notice|authors',path.name,re.I):
                    (folder/'_'.join(path.parts[1:])).write_bytes(archive.extractfile(member).read())
