#!/usr/bin/env bash
# WASM build: web/pkg/ mein .wasm + .js + .d.ts banta hai.
set -euo pipefail
wasm-pack build --release --target web --out-dir web/pkg
echo "Done. Ab chalao: cd web && python3 -m http.server 8000"
