#!/usr/bin/env bash
# Real game (reference emulator) vs this project, exact comparison. See docs/ACCURACY.md.
#
#   tools/ref/run.sh [compare.py options]            the ROM-execution machine (what ff6-host runs)
#   tools/ref/run.sh --legacy [compare.py options]   the earlier engine (ff6-host --legacy-engine)
set -uo pipefail
cd "$(dirname "$0")/../.."
legacy=0
if [ "${1:-}" = "--legacy" ]; then
    legacy=1
    shift
fi
python3 tools/ref/capture_ref.py | grep -v '^Map_' || exit 1
if [ "$legacy" = 1 ]; then
    cargo run --release -q -p ff6-host -- --legacy-engine --ref-script tools/ref/scenes.json --ref-out target/ref-ours || exit 1
else
    cargo build --release -q -p ff6-snes || exit 1
    python3 tools/ref/capture_ref.py --core target/release/libff6_snes.so --out target/ref-ours || exit 1
fi
python3 tools/ref/compare.py "$@"
