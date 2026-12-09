#!/usr/bin/env bash
# 在 Linux 上交叉编译 AirPlay for Windows（x86_64-pc-windows-gnu，静态 CRT）。
#
# 依赖：
#   rustup target add x86_64-pc-windows-gnu
#   llvm-mingw 的 x86_64-w64-mingw32-clang / -dlltool（自带 UCRT 与 mingw 运行库）
#   libgcc/libgcc_eh 的替身（compiler-rt builtins / libunwind），见 tools/mingw-libs
#
# 用法：./build-windows.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MINGW="${MINGW:-$HOME/tools/llvm-mingw-20240619-ucrt-ubuntu-20.04-x86_64}"
export PATH="$HOME/.cargo/bin:$MINGW/bin:$PATH"

cd "$ROOT"
cargo build --release --target x86_64-pc-windows-gnu

OUT="target/x86_64-pc-windows-gnu/release/AirPlay.exe"
ls -lh "$OUT"