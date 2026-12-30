# Run Cargo with this checkout's optional portable C compiler for bundled SQLite.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $HOME '.cargo/bin'
$oldPath = $env:Path
$oldCc = $env:CC_x86_64_pc_windows_gnu
$oldAr = $env:AR_x86_64_pc_windows_gnu
Push-Location (Join-Path $root 'rust')
try {
    if (!(Get-Command cargo -ErrorAction SilentlyContinue)) { $env:Path = "$bin;$env:Path" }
    $tools = Join-Path (rustc --print sysroot) "lib/rustlib/x86_64-pc-windows-gnu/bin/self-contained"
    if (Test-Path "$tools/dlltool.exe") { $env:Path = "$root/.tools/binutils;$env:Path;$tools" }
    if ((Test-Path "$root/.tools/zig/ziglang/zig.exe") -and !$oldCc -and !$env:CC) {
        $env:CC_x86_64_pc_windows_gnu = Join-Path $PSScriptRoot 'rust-zig-cc.cmd'
        $env:AR_x86_64_pc_windows_gnu = Join-Path $PSScriptRoot 'rust-zig-ar.cmd'
    }
    # webview2-com uses a dynamic Microsoft loader on the Windows GNU target.
    if ($args[0] -in @('build','test','run','clippy','check') -and (rustc -vV | Select-String 'host: x86_64-pc-windows-gnu')) {
        $metadata = cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-gnu | ConvertFrom-Json
        if ($LASTEXITCODE -ne 0) { throw 'Could not resolve locked dependencies' }
        $manifest = ($metadata.packages | Where-Object name -eq 'webview2-com-sys').manifest_path
        $loader = Join-Path (Split-Path $manifest) 'x64/WebView2Loader.dll'
        $env:Path = "$(Split-Path $loader);$env:Path"
    }
    cargo @args
    $code = $LASTEXITCODE
    if (!$code -and $loader -and $args[0] -eq 'build') {
        $profile = if ($args -contains '--release') { 'release' } else { 'debug' }
        Copy-Item -LiteralPath $loader -Destination (Join-Path $metadata.target_directory "$profile/WebView2Loader.dll") -Force
    }
} finally {
    Pop-Location
    $env:Path = $oldPath
    $env:CC_x86_64_pc_windows_gnu = $oldCc
    $env:AR_x86_64_pc_windows_gnu = $oldAr
}
exit $code
