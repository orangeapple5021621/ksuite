#!/bin/sh
# pack.sh: builds Tangerine and puts everything it needs into `engine/Tangerine`, ready to be copied.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
. "$root/tangerine/engine.sh"
CPU=x86-64 sh "$root/release.sh" tangerine brand
built="$root/target/ship-x86-64/release"
folder="$root/engine/Tangerine"
rm -rf "$folder"
"$built/brand.exe" "$CEF_PATH" "$folder"
cp "$built/tangerine.dll" "$folder/Tangerine.dll"
cp "$root/tangerine/shield/scripts.txt" "$folder/scripts.txt"
mkdir "$folder/Licences"
cp "$CEF_PATH/LICENSE.txt" "$folder/Licences/Chromium Embedded Framework.txt"
cp "$CEF_PATH/CREDITS.html" "$folder/Licences/Chromium.html"
cp "$root/tangerine/shield/LICENCE.txt" "$folder/Licences/uBlock Origin scripts.txt"
du -sh "$folder"
