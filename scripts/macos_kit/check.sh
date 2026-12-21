#!/bin/bash
# Check a macOS kit zip as a player gets it (the Kits workflow's macOS job
# runs this; it also runs by hand for a local check).
#
#   scripts/macos_kit/check.sh <OpenBF-macos-*.zip> <build id> [<scratch dir>]
#
# Unpacks the zip again into <scratch dir> (a new temporary folder when not
# given), so its symlinks and executable bits are what is checked, from
# another folder than the one it was made in. Fails when ffmpeg lacks the
# libvorbis encoder, Python does not run the setup's scripts, a binary is
# not Apple Silicon or links a library outside macOS, the game does not
# carry <build id>, the bundle's signature does not verify, or the kit's own
# launcher (`openbf-launcher --check-kit`) misses a tool or does not read
# where its updates come from (update-from.txt, when the kit has one).
set -euo pipefail

if [ $# -lt 2 ]; then
    sed -n '5p' "$0" >&2
    exit 2
fi
zip=$1 build_id=$2
scratch=${3:-$(mktemp -d)}
fail() {
    echo "::error::$1" >&2
    exit 1
}

rm -rf "$scratch/OpenBF"
mkdir -p "$scratch"
ditto -x -k "$zip" "$scratch"
kit="$scratch/OpenBF"
tools="$kit/openbf_data/tools"
launcher="$kit/OpenBF.app/Contents/MacOS/openbf-launcher"

encoders=$("$tools/ffmpeg" -hide_banner -encoders)
grep -q libvorbis <<<"$encoders" || fail "ffmpeg has no libvorbis encoder: the bake cannot write the game's sound"
"$tools/python/bin/python3" -I -c "import sys, argparse, struct, json, hashlib, re; assert sys.version_info >= (3, 10); print(sys.version)" ||
    fail "the kit's Python does not run the setup's scripts"

# Apple Silicon binaries that link nothing outside macOS itself.
for bin in "$launcher" "$tools/bake" "$tools/game" "$tools/ffmpeg"; do
    archs=$(lipo -archs "$bin") || fail "$bin is not a Mach-O binary"
    [[ " $archs " == *" arm64 "* ]] || fail "$bin is not an Apple Silicon binary ($archs)"
    foreign=$(otool -L "$bin" | tail -n +2 | grep -v -E '^[[:space:]]+(/usr/lib/|/System/Library/)' || true)
    [ -z "$foreign" ] || fail "$bin links a library a player's Mac does not have: $foreign"
done

# Peers must run the same build: the game carries this commit's id.
grep -a -q "$build_id" "$tools/game" || fail "the game does not carry build id $build_id"
[ "$(cat "$tools/kit-version.txt")" = "$build_id" ] || fail "kit-version.txt does not say $build_id"

codesign --verify --strict "$kit/OpenBF.app" || fail "OpenBF.app's signature does not verify"

# The kit's own launcher, from inside OpenBF.app, finds every tool the setup
# starts (exit status 1 when one is missing), and finds it in the kit. It
# runs from the scratch folder: from inside a checkout it would also take
# the checkout's engine/target binaries.
report=$(cd "$scratch" && "$launcher" --check-kit) || {
    echo "$report"
    fail "the kit's launcher does not find its tools"
}
echo "$report"
for tool in bake "base game" ffmpeg python; do
    grep -q "^$tool: .*/OpenBF/openbf_data/tools/" <<<"$report" ||
        fail "the kit's launcher takes its $tool from outside the kit"
done
if [ -f "$tools/update-from.txt" ]; then
    repo=$(cat "$tools/update-from.txt")
    grep -qxF "updates from: $repo" <<<"$report" ||
        fail "the kit's launcher does not take its updates from $repo"
fi
echo "kit ok: $zip"
