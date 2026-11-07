#!/usr/bin/env bash
# Produce a checked, ad-hoc signed Mac release. Does not publish or use Apple credentials.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/script/release_env.sh"
export PYTHONPYCACHEPREFIX="$ROOT/artifacts/python-cache"
python3 "$ROOT/script/release_meta.py"
python3 -m py_compile "$ROOT"/script/*.py
bash "$ROOT/script/test_macos.sh"
export OPENJOINCUT_QA_DIR="${OPENJOINCUT_QA_DIR:-$ROOT/artifacts/release-qa}"
OB_QA=1 OJC_DISTRIBUTION_QA=1 bash "$ROOT/script/validate_macos.sh"
# Explicitly leave the QA build behind. The packager also rejects QA RPCs.
unset OB_QA OPENJOINCUT_QA_DIR OPENJOINCUT_MPV_DEBUG OPENJOINCUT_MPV_LOG
bash "$ROOT/script/build_and_run.sh" --build-only
python3 "$ROOT/script/bundle_macos.py" "$ROOT/dist/OpenJoinCut.app" --overrides "$ROOT/release/overrides"
bash "$ROOT/script/sign_macos.sh" "$ROOT/dist/OpenJoinCut.app"
bash "$ROOT/script/package_macos.sh"
python3 "$ROOT/script/archive_sources.py"
python3 - "$ROOT" <<'PY'
import hashlib,sys
from pathlib import Path
sys.path.insert(0,str(Path(sys.argv[1])/'script'))
from release_meta import load,archive_stem
root=Path(sys.argv[1]);d=load();folder=root/'release'
names=[archive_stem()+'.dmg',archive_stem()+'.zip',f"OpenJoinCut-{d['version']}-corresponding-sources.tar.gz"]
lines=[hashlib.sha256((folder/n).read_bytes()).hexdigest()+'  '+n for n in names]
checksums=folder/f"OpenJoinCut-{d['version']}-SHA256SUMS.txt"
checksums.write_text('\n'.join(lines)+'\n')
print('Release artifacts and checksums ready:',checksums.name)
PY
