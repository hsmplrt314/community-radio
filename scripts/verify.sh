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
import hashlib
import os
import stat
import subprocess
import sys

root, tree = map(Path, sys.argv[1:3])
base, rev = sys.argv[3:]

def git(*args):
    return subprocess.check_output(["git", *args], cwd=tree)

def require(condition, message):
    if not condition:
        sys.exit("Radio: " + message)

def regular(path, executable):
    mode = path.lstat().st_mode
    require(stat.S_ISREG(mode), f"Expected regular file: {path}")
    require(bool(mode & stat.S_IXUSR) == executable, f"Executable bit differs: {path}")

def inventory(directory):
    require(stat.S_ISDIR(directory.lstat().st_mode), f"Expected directory: {directory}")
    for path in directory.iterdir():
        mode = path.lstat().st_mode
        if stat.S_ISDIR(mode):
            yield from inventory(path)
        else:
            require(stat.S_ISREG(mode), f"Unexpected link or special file: {path}")
            yield path.relative_to(root).as_posix()

shared = {"bin/app/" + name for name in (
    "Cargo.toml Cargo.lock Makefile src/android/mod.rs src/app/mod.rs src/app/schema/mod.rs "
    "src/plugin/mod.rs src/sfx.rs src/text/mod.rs src/ui/edit/tests.rs src/ui/text.rs"
).split()}
owned = {"bin/app/" + name for name in (
    "radio-android.toml src/text/radio.rs src/app/schema/radio.rs "
    "src/app/schema/radio/stations.rs src/plugin/radio.rs src/plugin/radio/metadata.rs "
    "src/plugin/radio/stations.rs src/plugin/radio/visualizer.rs src/plugin/radio/android.rs "
    "src/plugin/radio/MainActivity.inc src/plugin/radio/build-android.sh "
    "src/plugin/radio/RadioService.java src/plugin/radio/font/BarlowCondensed_400Regular.ttf "
    "src/plugin/radio/font/OFL.txt"
).split()}
prefix = "bin/community-radio/"
entries = {}
for record in git("ls-tree", "-rz", rev, "--", prefix, "bin/app").split(b"\0"):
    if record:
        meta, name = record.split(b"\t", 1)
        entries[os.fsdecode(name)] = meta.decode().split()

station = {name for name in entries if name.startswith(prefix)}
require(station and owned <= entries.keys(), "Incomplete pinned source tree")
changed = {os.fsdecode(p) for p in git(
    "diff", "--no-ext-diff", "--no-renames", "--name-only", "-z", base, rev
).split(b"\0") if p}
scope = station | owned | shared
require(changed == scope, f"Unexpected contribution scope: {sorted(changed ^ scope)}")

mapping = {"station/" + p[len(prefix):]: p for p in station}
mapping.update({"plugin/" + p[len("bin/app/"):]: p for p in owned})
patch_name = "plugin/integration.diff"
expected = set(mapping) | {patch_name}
actual = set(inventory(root / "station")) | set(inventory(root / "plugin"))
require(actual == expected, f"Missing or extra distribution files: {sorted(actual ^ expected)}")

algorithm = git("rev-parse", "--show-object-format").decode().strip()
for dest, source in sorted(mapping.items()):
    mode, kind, oid = entries[source]
    require(kind == "blob" and mode in ("100644", "100755"), f"Unsupported entry: {source}")
    regular(root / dest, mode == "100755")
    regular(tree / source, mode == "100755")
    data = (root / dest).read_bytes()
    digest = hashlib.new(algorithm, b"blob %d\0" % len(data) + data).hexdigest()
    require(digest == oid, f"Distribution content differs: {dest}")
    require((tree / source).read_bytes() == data, f"Cached source differs: {source}")

regular(root / patch_name, False)
patch = git("-c", "diff.context=3", "-c", "diff.algorithm=myers", "diff",
            "--no-ext-diff", "--no-textconv", "--no-color", "--full-index",
            "--src-prefix=a/", "--dst-prefix=b/", base, rev, "--", *sorted(shared))
require(patch.count(b"diff --git ") == len(shared) and
        patch == (root / patch_name).read_bytes(), "Shared integration diff differs")
print(f"Verified {len(station)} station files, {len(owned)} plugin files and {len(shared)} shared paths.")
print("Source inventory, content, executable bits and integration diff passed.")
PY
printf 'DarkFi %s\nCheckout: %s\n' "$rev" "$tree"
