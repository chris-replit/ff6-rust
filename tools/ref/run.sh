#!/usr/bin/env bash
# Real game vs this engine, exact comparison. See docs/ACCURACY.md.
set -uo pipefail
cd "$(dirname "$0")/../.."
python3 tools/ref/capture_ref.py | grep -v '^Map_' || exit 1
cargo run --release -q -p ff6-host -- --ref-script tools/ref/scenes.json --ref-out target/ref-ours || exit 1
python3 tools/ref/compare.py "$@"
