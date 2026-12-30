param(
    [string]$ReleaseDirectory,
    [string]$CompilerPath,
    [string]$WebViewBootstrapper,
    [string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
$taskRoot = Split-Path $PSScriptRoot -Parent
if (!$ReleaseDirectory) { $ReleaseDirectory = Join-Path $taskRoot 'artifacts/rust-0.8.0' }
if (!$CompilerPath) { $CompilerPath = Join-Path $taskRoot '.tools/packaging/inno-6.7.4/ISCC.exe' }
if (!$WebViewBootstrapper) { $WebViewBootstrapper = Join-Path $taskRoot '.tools/packaging/downloads/MicrosoftEdgeWebview2Setup.exe' }
$ReleaseDirectory = [IO.Path]::GetFullPath($ReleaseDirectory)
$taskManifestPath = Join-Path $ReleaseDirectory 'manifest.json'
$taskManifest = Get-Content -LiteralPath $taskManifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
$taskVersion = $taskManifest.version
if ($taskVersion -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid release version.' }
if (!$OutputDirectory) { $OutputDirectory = Join-Path $taskRoot ("artifacts/installers/rust-$taskVersion") }
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
$taskPayload = Join-Path $ReleaseDirectory 'windows-x64'
$taskBundle = $taskManifest.bundles.'windows-x64'
$taskRequiredNames = @(
    'StudyTaskHub-Rust.exe', 'study-task-migrate.exe', 'WebView2Loader.dll',
    '演示模式.cmd', 'README.md', 'MIGRATION.md', 'OFL.txt',
    'THIRD_PARTY_NOTICES.txt', 'SHA256SUMS.txt'
)
if ((Compare-Object $taskRequiredNames @($taskBundle.files.name))) { throw 'Unexpected Windows manifest entries.' }
$taskActualNames = @(Get-ChildItem -LiteralPath $taskPayload -Force | Select-Object -ExpandProperty Name)
if ((Compare-Object $taskRequiredNames $taskActualNames)) { throw 'Unexpected Windows payload files.' }
foreach ($taskRecord in $taskBundle.files) {
    $taskFile = Get-Item -LiteralPath (Join-Path $taskPayload $taskRecord.name)
    if ($taskFile.PSIsContainer -or ($taskFile.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Linked payload files are not supported.' }
    if ($taskFile.Length -ne $taskRecord.bytes -or (Get-FileHash -LiteralPath $taskFile.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -ne $taskRecord.sha256) {
        throw ('Release file verification failed: ' + $taskRecord.name)
    }
}
if (!(Test-Path -LiteralPath $CompilerPath -PathType Leaf)) { throw 'Inno Setup compiler is required; set -CompilerPath.' }
if (!(Test-Path -LiteralPath $WebViewBootstrapper -PathType Leaf)) { throw 'Microsoft WebView2 bootstrapper is required.' }
$taskSignature = Get-AuthenticodeSignature -LiteralPath $WebViewBootstrapper
if ($taskSignature.Status -ne 'Valid' -or $taskSignature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
    throw 'The WebView2 bootstrapper must have a valid Microsoft signature.'
}
$taskSetup = Join-Path $OutputDirectory ("StudyTaskHub-Rust-$taskVersion-windows-x64-setup.exe")
if (Test-Path -LiteralPath $taskSetup) { throw 'Installer output already exists; choose a fresh -OutputDirectory.' }
New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
$taskArguments = @(
    ('/DPayloadDirectory=' + $taskPayload),
    ('/DPackageVersion=' + $taskVersion),
    ('/DPackageOutput=' + $OutputDirectory),
    ('/DWebViewBootstrapper=' + [IO.Path]::GetFullPath($WebViewBootstrapper)),
    (Join-Path $taskRoot 'packaging/rust-windows/StudyTaskHub-Rust.iss')
)
& $CompilerPath @taskArguments *> (Join-Path $OutputDirectory 'installer-build.log')
if ($LASTEXITCODE -ne 0) {
    Get-Content -LiteralPath (Join-Path $OutputDirectory 'installer-build.log') -Tail 30
    throw 'Windows installer compilation failed.'
}
$taskCompilerBanner = (Select-String -LiteralPath (Join-Path $OutputDirectory 'installer-build.log') -Pattern '^Compiler engine version: ' | Select-Object -First 1).Line
$taskResult = [ordered]@{
    version = $taskVersion
    file = [IO.Path]::GetFileName($taskSetup)
    bytes = (Get-Item -LiteralPath $taskSetup).Length
    sha256 = (Get-FileHash -LiteralPath $taskSetup -Algorithm SHA256).Hash.ToLowerInvariant()
    payload_files = $taskRequiredNames.Count
    payload_manifest_sha256 = (Get-FileHash -LiteralPath $taskManifestPath -Algorithm SHA256).Hash.ToLowerInvariant()
    compiler_version = $taskCompilerBanner -replace '^Compiler engine version: ', ''
    compiler_sha256 = (Get-FileHash -LiteralPath $CompilerPath -Algorithm SHA256).Hash.ToLowerInvariant()
    webview_bootstrapper_sha256 = (Get-FileHash -LiteralPath $WebViewBootstrapper -Algorithm SHA256).Hash.ToLowerInvariant()
    verification = 'pending isolated install and startup acceptance'
}
$taskJson = $taskResult | ConvertTo-Json -Depth 4
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'installer-manifest.json'), $taskJson + "`n", [Text.UTF8Encoding]::new($false))
Write-Output $taskJson
