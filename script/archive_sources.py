#!/usr/bin/env python3
"""Build the portable corresponding-source archive from verified source inputs."""
import hashlib,json,shutil,subprocess,tarfile,tempfile
from pathlib import Path
from release_meta import check_sources
ROOT=Path(__file__).resolve().parents[1]
release=check_sources()
temporary=tempfile.TemporaryDirectory(prefix='.corresponding-sources-',dir=ROOT/'release')
stage=Path(temporary.name)
subprocess.run(['python3',str(ROOT/'script/export_public_source.py'),str(stage/'OpenJoinCut')],check=True)
shutil.copytree(ROOT/'release/rust-vendor',stage/'rust-vendor',dirs_exist_ok=True)
source=ROOT/'release/dependency-sources';manifest=json.loads((source/'manifest.json').read_text())
for item in manifest:
    p=source/item['file']
    if not item['sha256'] or hashlib.sha256(p.read_bytes()).hexdigest()!=item['sha256']:
        raise RuntimeError('Source checksum mismatch: '+item['file'])
    dest=stage/'native'/item['file'];dest.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(p,dest)
    recipe=source/item['component']/'homebrew-formula.rb'
    if recipe.exists():shutil.copy2(recipe,stage/'native'/item['component']/recipe.name)
shutil.copy2(source/'manifest.json',stage/'native/manifest.json')
(stage/'cargo-vendor-config.toml').write_text('[source.crates-io]\nreplace-with = "vendored-sources"\n[source.vendored-sources]\ndirectory = "../rust-vendor"\n')
(stage/'README.txt').write_text(f'''OpenJoinCut {release['version']} corresponding sources

OpenJoinCut/: application source and build scripts (MIT); combined binary distribution GPL-3.0-or-later.
native/: upstream archives, patches, source manifest/checksums and Homebrew build recipes.
rust-vendor/: exact Cargo.lock dependency sources and their upstream license notices.

For offline Rust resolution copy cargo-vendor-config.toml to OpenJoinCut/.cargo/config.toml
and run Cargo from OpenJoinCut/. Native builds require macOS SDK/build tools.
See OpenJoinCut/docs/BUILD.md. rebuild_compat_deps.sh accepts native/ as its first argument.
Use the included Homebrew recipes for other components. Header-only fast_float was
selected from the formula available at the libplacebo bottle build date, as recorded
in the source manifest. No Apple SDK or user media is included.
''')
def portable(info):
    info.uid=info.gid=0;info.uname=info.gname='';info.mtime=0;info.pax_headers={}
    return info
out=ROOT/f"release/OpenJoinCut-{release['version']}-corresponding-sources.tar.gz"
pending=ROOT/'release'/f".OpenJoinCut-{release['version']}-sources.pending.tar.gz"
with tarfile.open(pending,'w:gz',compresslevel=6) as archive:
    archive.add(stage,arcname='corresponding-sources',filter=portable)
pending.replace(out)
temporary.cleanup()
print(json.dumps({'source_archives':len(manifest),'bytes':out.stat().st_size}))
