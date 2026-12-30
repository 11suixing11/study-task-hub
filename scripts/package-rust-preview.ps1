#requires -Version 7.0
[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)][string]$BuildDirectory,
    [Parameter(Mandatory)][string]$AssetsDirectory,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [Parameter(Mandatory)][string]$Version
)

$ErrorActionPreference = 'Stop'
$folderName = "rust-preview-$Version"
$archiveName = "StudyTaskHub-Rust-$Version-preview-win64.zip"
if ($Version -cnotmatch '\A(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}\z' -or $archiveName.Length -gt 255) {
    throw '版本号必须为三段非负整数，例如 0.5.0，且文件名不能超过 255 个字符。'
}

function Get-SafeAttributes([string]$Path) {
    try { $attributes = [IO.File]::GetAttributes($Path) }
    catch [IO.FileNotFoundException], [IO.DirectoryNotFoundException] { return }
    if ($attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "拒绝符号链接或重解析点：$Path"
    }
    return $attributes
}

function Get-LocalDirectory([string]$Path, [switch]$AllowMissing) {
    if ([string]::IsNullOrWhiteSpace($Path) -or $Path -match '^[\\/]{2}|^[a-z]:(?![\\/])') {
        throw "请指定本机目录：$Path"
    }
    $full = [IO.Path]::GetFullPath($Path, $PWD.ProviderPath)
    $root = [IO.Path]::GetPathRoot($full)
    if ($IsWindows -and ($root -notmatch '^[a-z]:\\$' -or [IO.DriveInfo]::new($root).DriveType -eq 'Network')) {
        throw "拒绝网络或设备路径：$Path"
    }
    # 从根开始检查，避免先穿过上级目录中的链接。
    $parts = @()
    for ($dir = [IO.DirectoryInfo]::new($full); $null -ne $dir; $dir = $dir.Parent) {
        $parts = @($dir.FullName) + $parts
    }
    foreach ($part in $parts) {
        $attributes = Get-SafeAttributes $part
        if ($null -eq $attributes -and $AllowMissing) { break }
        if ($null -eq $attributes -or -not ($attributes -band [IO.FileAttributes]::Directory)) {
            throw "目录不存在或类型错误：$part"
        }
    }
    return $full
}

$build = Get-LocalDirectory $BuildDirectory
$assets = Get-LocalDirectory $AssetsDirectory
$output = Get-LocalDirectory $OutputDirectory -AllowMissing
$sources = [ordered]@{
    'StudyTaskHub-Rust.exe' = [IO.Path]::Combine($build, 'study-task-desktop.exe')
    'WebView2Loader.dll' = [IO.Path]::Combine($build, 'WebView2Loader.dll')
}
foreach ($name in '使用说明.txt', '演示模式.cmd', 'preview.png', 'empty.png', 'inbox.png') {
    $sources[$name] = [IO.Path]::Combine($assets, $name)
}
foreach ($path in $sources.Values) {
    $attributes = Get-SafeAttributes $path
    if ($null -eq $attributes -or ($attributes -band [IO.FileAttributes]::Directory)) {
        throw "缺少所需文件：$path"
    }
}
$folder = [IO.Path]::Combine($output, $folderName)
$archive = [IO.Path]::Combine($output, $archiveName)
foreach ($path in $folder, $archive) {
    if ($null -ne (Get-SafeAttributes $path)) { throw "目标已存在，拒绝覆盖：$path" }
}
if (-not $PSCmdlet.ShouldProcess("$folder 和 $archive", '组装并校验 Windows 预览包')) { return }

function Get-Sha256([IO.Stream]$Stream) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($sha.ComputeHash($Stream)).Replace('-', '').ToLowerInvariant() }
    finally { $sha.Dispose(); $Stream.Dispose() }
}

function Get-FileRecord([string]$Path) {
    $file = [IO.FileInfo]::new($Path)
    [ordered]@{ name = $file.Name; bytes = $file.Length; sha256 = Get-Sha256 ($file.OpenRead()) }
}

function Copy-ToStream([string]$Path, [IO.Stream]$Destination) {
    try {
        $source = [IO.File]::OpenRead($Path)
        try { $source.CopyTo($Destination) } finally { $source.Dispose() }
    } finally { $Destination.Dispose() }
}

$utf8 = [Text.UTF8Encoding]::new($false, $true)
$stage = [IO.Path]::Combine($output, ".preview-$([guid]::NewGuid())")
$payload = [IO.Path]::Combine($stage, $folderName)
$zipPath = [IO.Path]::Combine($stage, $archiveName)
$created = [Collections.Generic.List[string]]::new()
[void][IO.Directory]::CreateDirectory($payload)
try {
    $files = @(foreach ($name in $sources.Keys) {
        $path = [IO.Path]::Combine($payload, $name)
        $target = [IO.File]::Open($path, 'CreateNew')
        $created.Add($path)
        Copy-ToStream $sources[$name] $target
        Get-FileRecord $path
    })
    $sums = [IO.Path]::Combine($payload, 'SHA256SUMS.txt')
    $lines = foreach ($file in $files) { "$($file.sha256)  $($file.name)" }
    $stream = [IO.File]::Open($sums, 'CreateNew')
    $created.Add($sums)
    try {
        $bytes = $utf8.GetBytes(($lines -join "`n") + "`n")
        $stream.Write($bytes, 0, $bytes.Length)
    } finally { $stream.Dispose() }
    $files += Get-FileRecord $sums

    $zip = [IO.Compression.ZipFile]::Open($zipPath, 'Create', [Text.Encoding]::UTF8)
    $created.Add($zipPath)
    try {
        foreach ($file in $files) {
            $entry = $zip.CreateEntry($file.name, 'Optimal')
            $entry.LastWriteTime = [DateTimeOffset]::new(2000, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
            $entry.ExternalAttributes = 0
            Copy-ToStream ([IO.Path]::Combine($payload, $file.name)) ($entry.Open())
        }
    } finally { $zip.Dispose() }

    $zip = [IO.Compression.ZipFile]::OpenRead($zipPath)
    try {
        if ($zip.Entries.Count -ne $files.Count) { throw 'ZIP 条目数不符。' }
        for ($i = 0; $i -lt $files.Count; $i++) {
            $entry = $zip.Entries[$i]
            $file = $files[$i]
            if (-not $entry.FullName.Equals($file.name) -or $entry.Length -ne $file.bytes -or
                (Get-Sha256 ($entry.Open())) -cne $file.sha256) {
                throw "ZIP 条目名称、字节数或 SHA256 不符：$($file.name)"
            }
        }
    } finally { $zip.Dispose() }

    $result = [ordered]@{
        version = $Version
        directory = $folderName
        files = $files
        archive = Get-FileRecord $zipPath
    }
    # 两次移动都禁止覆盖。若 ZIP 名称被抢占，先把本次的目录移回暂存区。
    [IO.Directory]::Move($payload, $folder)
    try { [IO.File]::Move($zipPath, $archive) }
    catch { [IO.Directory]::Move($folder, $payload); throw }
} catch {
    foreach ($path in $created) { [IO.File]::Delete($path) }
    if ([IO.Directory]::Exists($payload)) { [IO.Directory]::Delete($payload) }
    throw
} finally { [IO.Directory]::Delete($stage) }

$result | ConvertTo-Json -Depth 4
