# Shared by the Community Radio build commands.
set -euo pipefail
export LC_ALL=C
fail() { printf 'Radio: %s\n' "$*" >&2; exit 1; }
need() { for tool in "$@"; do command -v "$tool" >/dev/null || fail "Missing tool: $tool"; done; }
need git awk
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
base=$(awk '$1=="base"{print $2}' "$root/REVISIONS.txt")
rev=$(awk '$1=="radio"{print $2}' "$root/REVISIONS.txt")
[[ $base =~ ^[a-f0-9]{40}$ && $rev =~ ^[a-f0-9]{40}$ ]] || fail "Invalid REVISIONS.txt"
cache=${XDG_CACHE_HOME:-"$HOME/.cache"}/darkfi-community-radio
[[ $cache == /* ]] || fail "Use an absolute cache path."
tree="$cache/$rev"
upstream=https://git.dark.fi/darkrenaissance/darkfi
url=https://codeberg.org/shayan13g/darkfi.git
release_ref="refs/tags/community-radio-$rev"
