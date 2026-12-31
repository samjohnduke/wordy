#!/bin/bash
# Builds the desktop exporter for the browser, into src/exporter/ (not committed).
set -euo pipefail

cd "$(dirname "$0")/../.."
toolchain="${WORDY_RUST:-1.98.0}"
if [ "$(uname -sm)" = "Darwin arm64" ]; then toolchain="${WORDY_RUST:-1.98.0-aarch64-apple-darwin}"; fi
bindgen=$(sed -n '/^name = "wasm-bindgen"$/{n;s/version = "\(.*\)"/\1/p;}' Cargo.lock)
target="${CARGO_TARGET_DIR:-target}"
out=web/src/exporter

rustup toolchain install "$toolchain" --profile minimal --target wasm32-unknown-unknown --no-self-update
cargo=(rustup run "$toolchain" cargo)

export PATH="$target/tools/bin:$PATH"
if [ "$(wasm-bindgen --version 2>/dev/null)" != "wasm-bindgen $bindgen" ]; then
  "${cargo[@]}" install wasm-bindgen-cli --version "$bindgen" --locked --root "$target/tools"
fi

rm -rf "$out"
mkdir -p "$out"
export RUSTFLAGS='--cfg getrandom_backend="wasm_js"'
build() {
  local name=$1
  shift
  "${cargo[@]}" build --locked -p wordy-web --target wasm32-unknown-unknown --profile web "$@"
  wasm-bindgen --target web --remove-name-section --remove-producers-section \
    --out-dir "$out" --out-name "$name" "$target/wasm32-unknown-unknown/web/wordy_web.wasm"
  # Compressed by hand: with the PDF engine it is over Cloudflare's 25 MiB limit for one file.
  # Not named `.gz`, because some servers then have the browser unpack it too.
  gzip -9 -n -c "$out/${name}_bg.wasm" > "$out/${name}_bg.wasm.bin"
  rm "$out/${name}_bg.wasm"
}
build book --no-default-features
build book_pdf
ls -l "$out"
