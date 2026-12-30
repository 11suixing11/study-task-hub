#!/bin/sh
# Some SQLite integration tests create a relative fixture in the process cwd.
# Keep it off source mounts that change inode numbers during a write.
set -eu
cd "$(dirname "$0")/../../rust"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/study-target-android}"
work="$(mktemp -d /tmp/study-android-tests.XXXXXXXX)"
cat > "$work/runner" <<'RUNNER'
#!/bin/sh
set -eu
cd "$(dirname "$0")"
exec "$@"
RUNNER
chmod +x "$work/runner"
host="$(rustc -vV | awk '/^host:/{print $2}' | tr 'a-z-' 'A-Z_')"
env "CARGO_TARGET_${host}_RUNNER=$work/runner" cargo test -j1 --locked --no-fail-fast \
    -p study-task-android-bridge -p study-task-domain -p study-task-app -p study-task-store
unlink "$work/runner"
rmdir "$work"
