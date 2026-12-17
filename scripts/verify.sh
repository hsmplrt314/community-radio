#!/usr/bin/env bash
set -euo pipefail
source "$(dirname -- "$0")/common.sh"
need python3
[[ -d $tree/.git && ! -L $tree ]] || fail "Run bash scripts/prepare.sh first."
[[ $(git -C "$tree" rev-parse HEAD) == "$rev" ]] || fail "Unexpected cached revision. See docs/troubleshooting.md."
git -C "$tree" merge-base --is-ancestor "$base" "$rev"
changes=$(git -C "$tree" status --porcelain --untracked-files=normal -- . ':(exclude)bin/app/darkfi-app.apk')
[[ -z $changes ]] || fail "Cached checkout changed. Inspect $tree before building."
python3 - "$root" "$tree" "$base" "$rev" <<'PY'
from pathlib import Path
import subprocess as sp, sys
root, tree = map(Path, sys.argv[1:3])
base, rev = sys.argv[3:]
def git(*args):
    return sp.check_output(['git', *args], cwd=tree)
shared = ['bin/app/'+p for p in (
    'Cargo.toml Cargo.lock Makefile src/android/mod.rs src/app/mod.rs src/app/schema/mod.rs '
    'src/plugin/mod.rs src/sfx.rs src/text/mod.rs src/ui/text.rs').split()]
paths = git('diff','--no-renames','--name-only','-z',base,rev).decode().rstrip('\0').split('\0')
counts = dict(station=0, plugin=0)
for name in paths:
    if name in shared:
        continue
    if name.startswith('bin/community-radio/'):
        group, offset = 'station', 'bin/community-radio/'
    elif name.startswith('bin/app/'):
        group, offset = 'plugin', 'bin/app/'
    else:
        sys.exit('Unexpected integration path: '+name)
    local = root/group/name[len(offset):]
    original = tree/name
    if not local.is_file() or local.is_symlink() or not original.is_file() or local.read_bytes()!=original.read_bytes():
        sys.exit('Missing or changed distribution file: '+str(local))
    counts[group]+=1
patch=git('diff','--no-ext-diff','--no-textconv','--no-color','--full-index',
          '--src-prefix=a/','--dst-prefix=b/',base,rev,'--',*shared)
if patch.count(b'diff --git ')!=len(shared) or patch!=(root/'plugin/integration.diff').read_bytes():
    sys.exit('Shared integration diff differs. Check the pin and Git diff settings.')
print('Verified',counts['station'],'station files,',counts['plugin'],'plugin files and',len(shared),'shared files.')
PY
printf 'DarkFi %s\nCheckout: %s\n' "$rev" "$tree"
