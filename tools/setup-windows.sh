#!/bin/sh
# Gets what Linux needs to make Windows games. Run it once. It needs no admin password.
set -e
version=20261202
to="${XDG_DATA_HOME:-$HOME/.local/share}/forge3d/llvm-mingw"
rustup target add x86_64-pc-windows-gnullvm
if [ -x "$to/bin/x86_64-w64-mingw32-clang" ]; then echo "llvm-mingw is already in $to"; exit 0; fi
mkdir -p "$to"
echo "Downloading llvm-mingw to $to"
curl -fL "https://github.com/mstorsjo/llvm-mingw/releases/download/$version/llvm-mingw-$version-ucrt-ubuntu-22.04-x86_64.tar.xz" | tar xJ --strip-components=1 -C "$to"
echo "Done. Windows games can now be built."
