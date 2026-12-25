#!/bin/sh
# Builds with the Rust toolchain kept inside this folder (.toolchain).
cd "$(dirname "$0")" || exit 1
export RUSTUP_HOME="$PWD/.toolchain/rustup" CARGO_HOME="$PWD/.toolchain/cargo"
export PATH="$PWD/.toolchain/cargo/bin:$PATH"
# Keeps the folder and the user's name out of the exe. This variable, unlike RUSTFLAGS, allows spaces in the path.
here=$(cygpath -w "$PWD")
export CARGO_ENCODED_RUSTFLAGS="$(printf -- '--remap-path-prefix=%s=.' "$here")"
exec cargo "${@:-build}"
