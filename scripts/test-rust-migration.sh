#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
: "${CARGO_TARGET_DIR:=/tmp/study-target-本lane}"
export CARGO_TARGET_DIR

if ! command -v cargo >/dev/null 2>&1; then
    for candidate in /opt/rustup/toolchains/*/bin/cargo "$HOME"/.cargo/bin/cargo; do
        if [ -x "$candidate" ]; then
            export PATH="$(dirname "$candidate"):$PATH"
            break
        fi
    done
fi
command -v cargo >/dev/null 2>&1 || { echo 'cargo is required' >&2; exit 127; }

cd "$root/rust"
# Keep the CLI checks as real child processes. Cargo's single-job mode avoids
# racing the temporary SQLite fixtures and follows the migration lane contract.
cargo test -j1 --locked -p study-task-migration-cli --test cli -- --nocapture
