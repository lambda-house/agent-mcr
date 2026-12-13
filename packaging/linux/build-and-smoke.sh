#!/usr/bin/env bash
# Builds the Linux package of Agent MCR, names it, writes SHA256SUMS and
# smoke-tests that very file.
#
# The one place the Linux package is built and checked: the release
# workflow (.github/workflows/release.yml, job build-linux) runs it on the
# tag, and .github/workflows/linux-packages.yml runs it on pull requests, so
# a release runs exactly what a pull request tested.
#
#   build-and-smoke.sh [--version <version>] [--out <folder>] [--no-install]
#
#   1. Builds with `tauri build --bundles deb` for x86_64.
#   2. Copies it to <out>/Agent-MCR_<version>_amd64.deb and writes
#      <out>/SHA256SUMS: its one line, in sha256sum's format.
#   3. Checks the .deb's control fields (package agent-mcr, the version,
#      amd64) and that it holds usr/bin/agent-mcr; then, unless --no-install,
#      installs it with apt in a fresh Ubuntu 22.04 container (pinned by
#      digest), where apt must resolve its Depends and no build dependency
#      is there to hide a missing one, checks /usr/bin/agent-mcr and that
#      every library it links is found, and removes it. The app is never
#      started.
#
# Only a .deb, no AppImage: the runner and the harness service know the app
# by its program path (peer.rs), and an AppImage runs from a new mount path
# at each start; Tauri's AppImage bundling also downloads and runs
# linuxdeploy from unpinned "continuous" builds (review of PR #121).
#
# The install step needs Docker. Run it from anywhere after `npm ci` in the
# repository; <out> is relative to the repository root.
#
# --version is the version the build must carry: the release passes the
# tag's. Without it, the public version in VERSION.
set -euo pipefail

# ubuntu:22.04, the image index (every architecture), 13 Dec 2026
image=ubuntu@sha256:b000e69a50ff940390233025e7a337fb8469b509e2334fa4d018ac30f3e18cdb

version='' out=out install=true
while [ $# -gt 0 ]; do
  case $1 in
    --version) version=$2; shift 2 ;;
    --out) out=$2; shift 2 ;;
    --no-install) install=false; shift ;;
    *) echo "usage: $0 [--version <version>] [--out <folder>] [--no-install]" >&2; exit 2 ;;
  esac
done

fail() {
  echo "::error::$1"
  exit 1
}

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

public=$(tr -d '[:space:]' < VERSION)
[ -n "$version" ] || version=$public
[ "$version" = "$public" ] || fail "VERSION says '$public', expected '$version'"
[[ $public =~ ^[0-9]{4}(0[1-9]|1[0-2])\.(0[1-9]|[12][0-9]|3[01])\.[1-9][0-9]?$ ]] ||
  fail "VERSION must be YYYYMM.DD.N with a release sequence from 1 through 99"
# The canonical SemVer tauri.conf.json carries: the day without its leading zero
canonical=$(sed -E 's/^([0-9]{6})\.0?([0-9]+)\.([0-9]+)$/\1.\2.\3/' <<<"$public")
configured=$(node -p 'require("./src-tauri/tauri.conf.json").version')
[ "$configured" = "$canonical" ] || fail "tauri.conf.json says '$configured', expected '$canonical' for $public"

# 1. Build. A package left by an earlier build must not be the one picked.
bundle=src-tauri/target/release/bundle
rm -rf "$bundle/deb"
node_modules/.bin/tauri build --bundles deb

# 2. Name it, write SHA256SUMS.
mapfile -t found < <(find "$bundle/deb" -maxdepth 1 -type f -name '*.deb')
[ "${#found[@]}" = 1 ] || fail "Expected one .deb in $bundle/deb, found ${#found[@]}"
deb_name="Agent-MCR_${version}_amd64.deb"
mkdir -p "$out"
cp "${found[0]}" "$out/$deb_name"
(cd "$out" && sha256sum -- "$deb_name" > SHA256SUMS && cat SHA256SUMS)

# 3. Check the package.
dir=$(cd "$out" && pwd)
deb=$dir/$deb_name
field() { dpkg-deb -f "$deb" "$1"; }
[ "$(field Package)" = agent-mcr ] || fail "$deb_name is the package '$(field Package)', not agent-mcr"
[ "$(field Version)" = "$canonical" ] || fail "$deb_name says version '$(field Version)', expected $canonical"
[ "$(field Architecture)" = amd64 ] || fail "$deb_name is for '$(field Architecture)', not amd64"
# The whole listing first: a grep that stops at its match would end
# dpkg-deb with SIGPIPE, and pipefail would fail the step (review 17714 P3-1).
# Tauri's .deb names its paths without the leading ./ dpkg-deb usually shows
listing=$(dpkg-deb -c "$deb" | awk '{print $6}')
grep -qE '^(\./)?usr/bin/agent-mcr$' <<<"$listing" || fail "$deb_name holds no /usr/bin/agent-mcr"
echo "Checked $deb_name, version $public ($canonical)"

$install || exit 0

# Install, check, remove, in a fresh container: only what the package's
# Depends bring is there. The folder is mounted read-only.
# shellcheck disable=SC2016 # the script is expanded inside the container
docker run --rm --platform linux/amd64 -e DEB="/pkg/$deb_name" -e WANT="$canonical" \
  -v "$dir:/pkg:ro" "$image" bash -euo pipefail -c '
    fail() { echo "::error::$1"; exit 1; }
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends "$DEB" > /tmp/install.log 2>&1 ||
      { cat /tmp/install.log; fail "apt could not install $DEB"; }
    [ "$(dpkg-query -W -f "\${Version}" agent-mcr)" = "$WANT" ] || fail "The installed agent-mcr is not version $WANT"
    [ -x /usr/bin/agent-mcr ] || fail "The install left no /usr/bin/agent-mcr"
    links=$(ldd /usr/bin/agent-mcr)
    missing=$(grep "not found" <<<"$links" || true)
    [ -z "$missing" ] || fail "/usr/bin/agent-mcr links libraries the Depends do not bring: $missing"
    echo "Installed /usr/bin/agent-mcr, version $WANT, every library found"
    apt-get remove -y -qq agent-mcr > /dev/null
    [ ! -e /usr/bin/agent-mcr ] || fail "Removing agent-mcr left /usr/bin/agent-mcr"
    echo "Removed"
  ' || fail "The install check of $deb_name failed"
