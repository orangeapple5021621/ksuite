#!/bin/sh
# bundle.sh: builds everything and packs it into `dist/K Suite.exe`, the installer.
set -e
root=$(cd "$(dirname "$0")" && pwd)
blur="$root/kblur"
[ -d "$blur" ] || blur="$HOME/kblur"
files="$root/dist/files"
rm -rf "$files"
mkdir -p "$files"

sh "$root/release.sh" kshell ktask ksettings kapp kfiles kfont kget khelp knote kwrite kcam kcalc kclock kterm kmusic kpage kpaint kprint kread krec kremote ksend kview kplay kway ksnip ksound kwall kguard kscan kdesk kpick kmic kamsi
built="$root/target/ship/release"
for name in kshell ktask ksettings kcontrol kapp kfiles kfont kget khelp knote kwrite kstick kcam kcalc kclock kterm kmusic kpage kpaint kprint kread krec kremote ksend kview kplay kway ksnip ksound kwall kguard kscan; do cp "$built/$name.exe" "$files/"; done
for name in kdesk kpick kmic kpanel kamsi; do cp "$built/$name.dll" "$files/"; done
cp "$root/kway/kway.msc" "$files/"
# Windows 10 gets Kcord, and runs on processors that Windows 11 does not take. The installer has to start on
# any PC, if only to say that it needs a newer one.
CPU=x86-64 sh "$root/release.sh" ksetup kcord kcord-example kcord-template
any="$root/target/ship-x86-64/release"
cp "$any/ksetup.exe" "$any/kcord.exe" "$files/"
mkdir -p "$files/Kcord plugins"
for name in example template; do cp "$any/kcord_$name.dll" "$files/Kcord plugins/$name.dll"; done
# Programs with 32 bits need a library of their own kind.
TARGET=i686-pc-windows-msvc sh "$root/release.sh" kpick kway kamsi
for name in kpick kpanel kamsi; do cp "$root/target/ship/i686-pc-windows-msvc/release/$name.dll" "$files/${name}32.dll"; done
# What has not changed stays the same file. These stand in the place of files of Windows, and to virus scanners a file
# that nobody has seen before is suspicious in such a place.
same="$root/this pc/same"
if [ -d "$root/this pc" ]; then
    now=$(cd "$root" && { cat kway/Cargo.toml kway/build.rs kway/src/* icons/kway.res; grep -A1 '^name = "windows' Cargo.lock; rustc --version; } | sha256sum | cut -d' ' -f1)
    if [ "$(cat "$same/source.txt" 2>/dev/null)" = "$now" ]; then
        cp "$same"/*.exe "$same"/*.dll "$files/"
    else
        mkdir -p "$same"
        for name in kway.exe kpanel.dll kpanel32.dll; do cp "$files/$name" "$same/"; done
        echo "$now" > "$same/source.txt"
    fi
fi
SOURCE="$blur" sh "$root/release.sh" kblur
cp "$root/target/ship-kblur/release/kblur.exe" "$files/"

sh "$root/tangerine/pack.sh"
cp -r "$root/engine/Tangerine" "$files/"
cp -r "$root/engine/console" "$files/"
cp -r "$root/icons/pointers" "$files/Pointers"
python "$root/licences.py" "$(cygpath -w "$files/Licences.txt")"

CARGO_TARGET_DIR="$root/target/fast-pack" nice -n 19 cargo run -q --release -p ksetup --features pack --example pack -- \
    "$(cygpath -w "$any/ksetup.exe")" "$(cygpath -w "$files")" "$(cygpath -w "$root/dist/K Suite.exe")"

# Installed suites only take a new version that is signed with the key belonging to `ksetup/src/key.txt`.
key=${RELEASE_KEY:-$root/this pc/release key.txt}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
rm -f "$root/dist/update.txt"
if [ -f "$key" ]; then
    CARGO_TARGET_DIR="$root/target/fast-pack" nice -n 19 cargo run -q --release -p ksetup --features pack --example seal -- \
        "$(cygpath -w "$key")" "$(cygpath -w "$root/dist/K Suite.exe")" "$version" "$(cygpath -w "$root/dist/update.txt")"
fi
