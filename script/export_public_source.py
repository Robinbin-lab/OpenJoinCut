#!/usr/bin/env python3
"""Export only release source; never copy local Git history or user artifacts."""
import argparse, shutil, re, subprocess, tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
parser=argparse.ArgumentParser();parser.add_argument('destination',type=Path);args=parser.parse_args()
dest=args.destination.resolve()
if dest==ROOT or ROOT in dest.parents and dest.parts[len(ROOT.parts)] not in ('publish','release'):
    raise SystemExit('Use a separate publish or release staging directory')
dest.mkdir(parents=True,exist_ok=True)
destination = dest
if (destination/'.git').exists():
    status = subprocess.check_output(['git','-C',str(destination),'status','--porcelain'],text=True)
    if status.strip():raise SystemExit('Public checkout has uncommitted changes; preserve them before exporting')
stage = tempfile.TemporaryDirectory(prefix='.openjoincut-export-',dir=destination.parent)
dest = Path(stage.name)
def copy(relative, target=None):
    source=ROOT/relative;target=dest/(target or relative)
    target.parent.mkdir(parents=True,exist_ok=True)
    if source.is_dir():
        shutil.copytree(source,target,dirs_exist_ok=True,ignore=shutil.ignore_patterns('.DS_Store','__pycache__','*.pyc'))
    else:shutil.copy2(source,target)
for file in ['LICENSE','COPYING.GPL-3.0','THIRD_PARTY_NOTICES.md','release.json','openjoincut/Cargo.toml','openjoincut/Cargo.lock',
             'openjoincut/app/src','openjoincut/app/src-tauri/src','openjoincut/app/src-tauri/native',
             'openjoincut/app/src-tauri/icons','openjoincut/app/src-tauri/capabilities',
             'openjoincut/app/src-tauri/Cargo.toml','openjoincut/app/src-tauri/build.rs',
             'openjoincut/app/src-tauri/tauri.conf.json','openjoincut/app/src-tauri/tauri.windows.conf.json',
             'openjoincut/engine-rs/src','openjoincut/engine-rs/native','openjoincut/engine-rs/tests',
             'openjoincut/engine-rs/Cargo.toml','openjoincut/engine-rs/build.rs','openjoincut/tools/macos-smoke.js',
             'openjoincut/tools/task-presentation.test.mjs']:
    copy(file)
for file in ['env.sh','release_env.sh','build_and_run.sh','test_macos.sh','validate_macos.sh','verify_outputs.py',
             'bundle_macos.py','sign_macos.sh','package_macos.sh','collect_distribution_sources.py',
             'collect_rust_notices.py','rebuild_compat_deps.sh','export_public_source.py','archive_sources.py','prepare_icon.swift','create_demo_media.sh','demo_overlay.swift',
             'release_meta.py','verify_macos_release.py','release_macos.sh']:
    copy('script/'+file)
for name in ('main-window.jpg','merge-dialog.jpg','encoding-dialog.jpg','export-progress.jpg'):
    copy('docs/screenshots/'+name)
public_documents = ('README.md', 'README.en.md', 'INSTALL.md', 'BUILD.md', 'RELEASE_NOTES.md')
for file in (ROOT/'distribution'/name for name in public_documents):
    if not file.is_file():raise SystemExit('Missing public product document: '+file.name)
    copy('distribution/'+file.name)
    copy('distribution/'+file.name,file.name if file.name.startswith('README') else 'docs/'+file.name)
(dest/'.gitignore').write_text('.DS_Store\n/openjoincut/target/\n/openjoincut/app/src-tauri/gen/\n/.tools/\n/artifacts/\n/dist/\n/release/\n/publish/\n__pycache__/\n*.pyc\n')
private=[str(ROOT).encode(),str(Path.home()).encode(),Path.home().name.encode()]
if ROOT.parts[1:2]==('Volumes',):private.append(ROOT.parts[2].encode())
files=[p for p in dest.rglob('*') if p.is_file() and '.git' not in p.parts]
bad=[str(p.relative_to(dest)) for p in files if any(token in p.read_bytes() for token in private)]
if bad:raise SystemExit('Private information in exported files: '+', '.join(bad))
# Regenerate managed trees, including deletions; retain .git and unrelated files.
for p in dest.iterdir():
    target=destination/p.name
    if target.is_symlink() or target.is_file():target.unlink()
    elif target.exists():shutil.rmtree(target)
    shutil.move(str(p),str(target))
stage.cleanup()
print(f'Exported {len(files)} files; private-path checks passed.')
