#!/bin/bash
# Everything that has to be right before a change is kept. Runs by itself before each commit:
#   git config core.hooksPath .githooks      (once, in a fresh copy)
set -euo pipefail
cd "$(dirname "$0")/desktop"
step() { echo "— $1"; shift; "$@" || { echo "✗ Stopped. Fix the change, not the check."; exit 1; }; }
Q="--locked --profile quick"
step "Formatting" cargo fmt --check
step "PC app: lints" cargo clippy $Q -- -D warnings
step "PC app: tests" cargo test $Q -q
step "Big Picture: lints" cargo clippy $Q --features bigpicture -- -D warnings
step "Big Picture: tests" cargo test $Q -q --features bigpicture
step "Nothing lost" python3 tools/guard.py
echo "✓ All good, for both apps."
