$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = '/tmp/study-target-本lane' }

# rust.ps1 enters rust/, keeps the locked dependency resolution, and preserves
# the lane's compiler setup for Windows GNU builds.
& (Join-Path $PSScriptRoot 'rust.ps1') test -j1 --locked -p study-task-migration-cli --test cli -- --nocapture
if ($LASTEXITCODE) { exit $LASTEXITCODE }
