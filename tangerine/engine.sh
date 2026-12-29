#!/bin/sh
# Fetches the engine Tangerine is built on, and what it takes to link to it, into `engine`.
# `. tangerine/engine.sh` also tells cargo where both are.
root=$(cd "$(dirname "${BASH_SOURCE:-$0}")/.." && pwd)
version=158.0.7+g8900448+chromium-158.0.8127.108
place="$root/engine/cef/$version/cef_windows_x86_64"
if [ ! -f "$place/archive.json" ]; then (
    set -e
    name=cef_binary_${version}_windows64_minimal
    url=https://cef-builds.spotifycdn.com/$(echo "$name" | sed 's/+/%2B/g').tar.bz2
    mkdir -p "$root/engine/cef" && cd "$root/engine/cef"
    [ -f "$name.tar.bz2" ] || curl -fL "$url" -o "$name.tar.bz2"
    sum=$(curl -sfL "$url.sha1")
    echo "$sum  $name.tar.bz2" | sha1sum -c -
    [ -d "$name" ] || tar xjf "$name.tar.bz2"
    mkdir -p "$place"
    mv "$name"/Release/* "$name"/Resources/* "$name"/CMakeLists.txt "$name"/cmake "$name"/include "$name"/libcef_dll "$name"/CREDITS.html "$name"/LICENSE.txt "$place"
    rm -r "$name"
    printf '{"type":"minimal","name":"%s.tar.bz2","sha1":"%s"}' "$name" "$sum" > "$place/archive.json"
); fi
[ -d "$root/engine/tools/ninja" ] || python -m pip install --quiet --target "$root/engine/tools" cmake ninja
# The programs in `bin` only work together with Python; these are the real ones.
tools() { dirname "$(find "$root/engine/tools/$1" "$root/engine/tools/bin" -name "$1.exe" -size +200k | head -1)"; }
export CEF_PATH="$(cygpath -m "$place")" CMAKE="$(cygpath -m "$(tools cmake)/cmake.exe")" PATH="$(tools ninja):$PATH"
