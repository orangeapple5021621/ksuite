#!/bin/sh
# release.sh PACKAGE...: builds programs to give away, into `target/ship/release`. They bring along what
# they need from the C library, and nothing in them tells the folders or the name of who built them.
# SOURCE is the folder of another project, TARGET another kind of Windows, CPU the oldest processor they run on.
root=$(cd "$(dirname "$0")" && pwd)
. "$root/tangerine/engine.sh"
win() { cygpath -w "$1"; }
source=${SOURCE:-$root}
cpu=${CPU:-x86-64-v3}
into="$root/target/ship${SOURCE:+-$(basename "$source")}${CPU:+-$CPU}"
flags="-Ctarget-feature=+crt-static"
[ -n "$TARGET" ] || flags="$flags -Ctarget-cpu=$cpu"
separator=$(printf '\037')
encoded=$(printf '%s' "$flags" | tr ' ' "$separator")
for pair in "$(win "$source")=k" "$(win "$HOME/.cargo")=c" "$(win "$HOME/.rustup")=r"; do
    encoded="$encoded${separator}--remap-path-prefix=$pair"
done
export CARGO_ENCODED_RUSTFLAGS="$encoded" CARGO_TARGET_DIR="$into"
packages=; for package in "$@"; do packages="$packages -p $package"; done
cd "$source"
nice -n 19 cargo build --release -j 6 ${TARGET:+--target $TARGET} $packages || exit 1
name=$(basename "$HOME")
for file in "$into"/${TARGET:+$TARGET/}release/*.exe "$into"/${TARGET:+$TARGET/}release/*.dll; do
    [ -f "$file" ] || continue
    if grep -qai "users.$name" "$file"; then echo "$file still names $name"; exit 1; fi
done
