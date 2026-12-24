#!/bin/bash
# Puts the compilers for Windows x64 and ARM64 in ~/redownload/fernsay/toolchain. Safe to run again.
set -euo pipefail
T=$HOME/redownload/fernsay/toolchain; V=20261215; N=llvm-mingw-$V-ucrt-ubuntu-22.04-x86_64
SUM=7f4e94c4c3a22644d55d161c15c3c0cb4aae2373a83af87e460bb8c0af7058be
export RUSTUP_HOME=$T/rustup CARGO_HOME=$T/cargo
mkdir -p "$T"; cd "$T"
if [ ! -x "$T/llvm-mingw/bin/aarch64-w64-mingw32-clang" ]; then
  curl -sfL -o mingw.tar.xz "https://github.com/mstorsjo/llvm-mingw/releases/download/$V/$N.tar.xz"
  echo "$SUM  mingw.tar.xz" | sha256sum -c -
  tar -xJf mingw.tar.xz; mv "$N" llvm-mingw; rm mingw.tar.xz
fi
if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
  U=https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init
  curl -sfL -o rustup-init "$U"; echo "$(curl -sfL "$U.sha256" | cut -d' ' -f1)  rustup-init" | sha256sum -c -
  chmod +x rustup-init
  ./rustup-init -y -q --no-modify-path --profile minimal --default-toolchain 1.100.1 -t x86_64-pc-windows-gnullvm -t aarch64-pc-windows-gnullvm
  rm rustup-init
fi
"$CARGO_HOME/bin/rustc" --version
