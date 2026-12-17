#!/usr/bin/env bash
# 在 Linux 上交叉编译 AirPlay for Windows（x86_64-pc-windows-gnu）。
#
# 依赖：
#   rustup target add x86_64-pc-windows-gnu
#   llvm-mingw（提供 x86_64-w64-mingw32-gcc / -dlltool，自带 UCRT）
#   mingw-libs 目录（compiler-rt builtins 顶替 libgcc、libunwind 顶替 libgcc_eh）
#
# 可用环境变量覆盖默认位置：
#   MINGW=/path/to/llvm-mingw-...   MINGW_LIBS=/path/to/mingw-libs
#
# 用法：./build-windows.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MINGW="${MINGW:-$HOME/tools/llvm-mingw-20240619-ucrt-ubuntu-20.04-x86_64}"
MINGW_LIBS="${MINGW_LIBS:-$ROOT/tools/mingw-libs}"

export PATH="$HOME/.cargo/bin:$MINGW/bin:$PATH"

# 不依赖 .cargo/config.toml 里的个人绝对路径，改由环境变量注入
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$MINGW/bin/x86_64-w64-mingw32-gcc"
RUSTFLAGS="-Clink-arg=-Wl,--allow-multiple-definition"
if [ -d "$MINGW_LIBS" ]; then
  RUSTFLAGS="-Lnative=$MINGW_LIBS $RUSTFLAGS"
else
  echo "warn: 未找到 $MINGW_LIBS（compiler-rt builtins / libunwind 替身），链接可能因 libgcc 引用失败" >&2
fi
export RUSTFLAGS

cd "$ROOT"
cargo build --release --target x86_64-pc-windows-gnu

OUT="target/x86_64-pc-windows-gnu/release/AirPlay.exe"
ls -lh "$OUT"
