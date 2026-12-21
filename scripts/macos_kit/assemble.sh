#!/bin/bash
# Lay out the macOS kit and zip it (the Kits workflow's macOS job runs this;
# it also runs by hand for a local check).
#
#   scripts/macos_kit/assemble.sh <bin dir> <ffmpeg.zip> <python.tar.gz> <build id> <out dir> [<owner/repo>]
#
# <bin dir> holds the built openbf-launcher, bake and game (engine/target/
# release); <ffmpeg.zip> is a static ffmpeg with libvorbis; <python.tar.gz>
# is python-build-standalone's install_only build (it unpacks to python/);
# <build id> is the commit's first 12 hex digits; <owner/repo> is the GitHub
# repository whose kit releases the launcher's Update button takes (none:
# no Update button). Writes <out dir>/OpenBF/ and
# <out dir>/OpenBF-macos-<build id>.zip, and prints the zip's path.
#
#   OpenBF/OpenBF.app/Contents/MacOS/openbf-launcher   the launcher, in a
#       bundle so it opens without a Terminal window; it treats the folder
#       holding the bundle as its release folder (launcher/src/paths.rs)
#   OpenBF/README-FIRST.txt
#   OpenBF/openbf_data/tools/{bake,game,ffmpeg}, python/bin/python3,
#       kit-version.txt, update-from.txt
set -euo pipefail

if [ $# -ne 5 ] && [ $# -ne 6 ]; then
    sed -n '5p' "$0" >&2
    exit 2
fi
bin=$1 ffmpeg_zip=$2 python_tgz=$3 build_id=$4 out=$5 repo=${6:-}
here=$(cd "$(dirname "$0")" && pwd)

kit="$out/OpenBF"
app="$kit/OpenBF.app"
tools="$kit/openbf_data/tools"
rm -rf "$kit"
mkdir -p "$app/Contents/MacOS" "$tools"

cp "$bin/openbf-launcher" "$app/Contents/MacOS/"
cp "$here/Info.plist" "$app/Contents/"
cp "$bin/bake" "$bin/game" "$tools/"
unzip -q "$ffmpeg_zip" ffmpeg -d "$tools"
printf '%s\n' "ffmpeg 9.1, the static Apple Silicon build from https://ffmpeg.martin-riedl.de" \
    "Licensed under the GNU GPL version 3: https://ffmpeg.org/legal.html" >"$tools/ffmpeg-LICENSE.txt"
tar -xzf "$python_tgz" -C "$tools"
cp "$here/README-FIRST.txt" "$kit/"
echo "$build_id" >"$tools/kit-version.txt"
if [ -n "$repo" ]; then
    echo "$repo" >"$tools/update-from.txt"
fi

# An ad-hoc signature over the bundle, so macOS reads its Info.plist as part
# of the app. It is not an Apple Developer ID: README-FIRST.txt says how a
# player lifts the download quarantine.
codesign --force --sign - "$app"

# ditto keeps Python's symlinks and the executable bits, and leaves this
# machine's extended attributes out of the zip.
zip="$out/OpenBF-macos-$build_id.zip"
rm -f "$zip"
ditto -c -k --norsrc --noextattr --noqtn --noacl --keepParent "$kit" "$zip"
echo "$zip"
