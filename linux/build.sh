#!/bin/sh
# build.sh: builds the programs for Linux and packs them into `dist/linux`, for Debian and Mint, for Arch, and for
# everything else. It runs on Linux and in Git Bash on Windows, and needs Rust with the target `x86_64-unknown-linux-musl`
# and Python. CPU is the oldest kind of processor that the programs run on.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
packages="kfiles knote kwrite kread kview kpaint ksnip kplay krec kcam kpage kget ksend kfont kprint kcalc kclock kterm ktask ksettings kshell"
kind=x86_64-unknown-linux-musl
own() { if command -v cygpath > /dev/null; then cygpath -w "$1"; else printf '%s' "$1"; fi; }
separator=$(printf '\037')
# Nothing in the programs tells the folders or the name of who built them.
flags="-Ctarget-cpu=${CPU:-x86-64-v2}"
for pair in "$(own "$root")=k" "$(own "${CARGO_HOME:-$HOME/.cargo}")=c" "$(own "${RUSTUP_HOME:-$HOME/.rustup}")=r"; do
    flags="$flags${separator}--remap-path-prefix=$pair"
done
into=${CARGO_TARGET_DIR:-$(own "$root/target/ship-linux")}
chosen=; for package in $packages; do chosen="$chosen -p $package"; done
cd "$root"
CARGO_TARGET_DIR="$into" CARGO_ENCODED_RUSTFLAGS="$flags" CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
    nice -n 19 cargo build --release --target $kind -j "${JOBS:-6}" $chosen
built="$into/$kind/release"
mkdir -p "$root/dist/linux"
name=$(basename "$HOME")
for package in $packages kstick; do
    if grep -qaiE "(users|home).$name" "$built/$package"; then echo "$package still names $name"; exit 1; fi
done
python=$(command -v python3 || command -v python)
"$python" licences.py "$(own "$root/dist/linux/licences.txt")" $kind $packages
CARGO_TARGET_DIR="$into" nice -n 19 cargo run -q --release -p ksuite-pack -- "$built" "$(own "$root/dist/linux")" "$(own "$root/dist/linux/licences.txt")"
rm "$root/dist/linux/licences.txt"
