#Requires -Version 5.1
# Build her optional Windows preview in the current Rust/MSVC environment.
#   pwsh scripts/build-hybrid-windows.ps1 [-TargetRoot <cache>] [-Out <folder>] [-Offline]
# She keeps the two workspaces' own release profiles and separate build caches.
param(
    [string]$TargetRoot,
    [string]$Out,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Build the Windows preview on Windows.' }

$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$tauri = Join-Path $root 'src-tauri'
$ui = Join-Path $root 'tools\native-ui'
$renderer = Join-Path $ui 'vendor\gpui_renderer_d3d11'
$triple = 'x86_64-pc-windows-msvc'
$version = (Select-String -LiteralPath (Join-Path $tauri 'Cargo.toml') -Pattern '^version = "([0-9a-zA-Z.+-]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

if (-not $TargetRoot) { $TargetRoot = Join-Path $tauri 'target\hybrid' }
if (-not $Out) { $Out = $TargetRoot }
$TargetRoot = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($TargetRoot)
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
$hostTarget = Join-Path $TargetRoot 'host'
$uiTarget = Join-Path $TargetRoot 'ui'
$asset = Join-Path $Out "Wakuwaku-v$version-windows-x64-hybrid-preview.zip"
if (Test-Path -LiteralPath $asset) { throw "Already exists. Choose another -Out folder for $asset" }

$cargoHome = if ($env:CARGO_HOME) { $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_HOME) } else { Join-Path $env:USERPROFILE '.cargo' }
$sysroot = & rustc --print sysroot
if ($LASTEXITCODE -ne 0 -or -not $sysroot) { throw 'Cannot find the active Rust toolchain.' }
$sysroot = $sysroot.Trim()

# Last matching prefix wins. Cargo separates flags with US, leaving spaces intact.
$maps = @(
    @($root, 'wakuwaku'),
    @($cargoHome, 'cargo'),
    @((Join-Path $cargoHome 'registry\src'), 'crates'),
    @((Join-Path $cargoHome 'git\checkouts'), 'git'),
    @($sysroot, 'rust'),
    @($TargetRoot, 'target')
)
$flags = @($maps | ForEach-Object { "--remap-path-prefix=$($_[0])=$($_[1])" })
$flags += '-Ctarget-feature=+crt-static'
$build = @('build', '--target', $triple, '--release', '--locked')
if ($Offline) { $build += '--offline' }

# Package only binaries reported by this build, even with an old cache.
# CPUI's manifest identifies the precise license and notice she ships with.
$built = @{}
function Invoke-HybridBuild([string]$Workspace, [string]$Target, [string[]]$Options) {
    $env:CARGO_TARGET_DIR = $Target
    Push-Location -LiteralPath $Workspace
    try {
        & cargo @build @Options --message-format=json-render-diagnostics | ForEach-Object {
            if ($_ -match '"executable"\s*:\s*"|"name"\s*:\s*"cpui"') {
                $artifact = $_ | ConvertFrom-Json
                if ($artifact.reason -eq 'compiler-artifact') {
                    if ($artifact.target.name -eq 'cpui') {
                        $built['cpui'] = Split-Path -Parent $artifact.manifest_path
                    } elseif ($artifact.executable -and $artifact.target.kind -contains 'bin') {
                        $name = [IO.Path]::GetFileNameWithoutExtension($artifact.executable)
                        $built[$name] = $artifact.executable
                    }
                }
            }
        }
        if ($LASTEXITCODE -ne 0) { throw "Build failed in $Workspace ($LASTEXITCODE)" }
    } finally {
        Pop-Location
    }
}

$saved = @{}
foreach ($key in 'RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','CARGO_TARGET_DIR','WAKUWAKU_ASSET','WAKUWAKU_SOURCE_TREE') {
    $saved[$key] = [Environment]::GetEnvironmentVariable($key)
}
$encoding = [Console]::OutputEncoding
try {
    # Cargo emits UTF-8 JSON even in a legacy Windows PowerShell console.
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $env:RUSTFLAGS = $null
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1F
    $env:WAKUWAKU_ASSET = '1'
    $env:WAKUWAKU_SOURCE_TREE = $null
    Invoke-HybridBuild $tauri $hostTarget @('-p', 'wakuwaku', '--features', 'hybrid')
    Invoke-HybridBuild $ui $uiTarget @('--workspace')
    foreach ($name in 'wakuwaku', 'waku-resident', 'waku-panel', 'cpui') {
        if (-not $built[$name]) { throw "Cargo reported no build artifact for $name." }
    }
} finally {
    foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key, $saved[$key]) }
    [Console]::OutputEncoding = $encoding
}

# Look for local paths in Rust strings and wide Windows strings at either alignment.
# Match slash variants and escaped backslashes without printing the private text.
$paths = @($root, $TargetRoot, $cargoHome, $sysroot, $env:USERPROFILE) | Where-Object { $_ }
$prefixes = $paths | ForEach-Object { [regex]::Escape($_.Replace('\', '/')).Replace('/', '[\\/]+') }
$private = [regex]::new("(?i)($($prefixes -join '|')|[a-z]:[\\/]+users[\\/]+)")
function Assert-HybridPrivacy([string]$Name, [byte[]]$Bytes) {
    if ($private.IsMatch([Text.Encoding]::UTF8.GetString($Bytes)) -or
        $private.IsMatch([Text.Encoding]::Unicode.GetString($Bytes)) -or
        $private.IsMatch([Text.Encoding]::Unicode.GetString($Bytes, 1, $Bytes.Length - 1))) {
        throw "A path from this machine remains in $Name. No preview was written."
    }
}

# Earlier bundles exposed both shortcuts. Keep them usable even when
# someone moved the optional workers out of the way.
$start = @'
@echo off
setlocal DisableDelayedExpansion
start "" /D "%~dp0." "%~dp0Wakuwaku.exe"
exit /b %errorlevel%
'@
$classic = @'
@echo off
setlocal DisableDelayedExpansion
start "" /D "%~dp0." "%~dp0Wakuwaku.exe" --classic
exit /b %errorlevel%
'@
$readme = @"
Wakuwaku v$version · Windows x64

1. 将整个 ZIP 解压到可写的文件夹，保留现有的 wakuwaku-data。
2. 从托盘退出正在运行的 Wakuwaku，再双击 Wakuwaku.exe。
3. 任务栏、灵动岛和 Dock 都使用原来的经典界面。重启不会因为布局改变而换界面。
   原有的 Start-Hybrid.cmd 和 Start-Classic.cmd 快捷方式仍可用。

经典界面需要 WebView2。程序默认使用旁边的 wakuwaku-data 保存数据。
ui 子目录仅供开发测试。请勿单独启动其中的程序。

Wakuwaku v$version · Windows x64

1. Extract the ZIP into a writable folder. Keep your existing wakuwaku-data.
2. Quit any running Wakuwaku from the system tray and open Wakuwaku.exe.
3. The taskbar, island and dock all use the same classic interface across restarts.
   Both earlier shortcuts, Start-Hybrid.cmd and Start-Classic.cmd, still work.

The classic interface uses WebView2. Data lives in wakuwaku-data beside the app
by default. The ui subfolder is for development. Do not run its helpers directly.
"@

# Package only the files named here. No staging directory or copies of her user data.
$files = [ordered]@{
    'Wakuwaku.exe' = $built['wakuwaku']
    'ui/waku-resident.exe' = $built['waku-resident']
    'ui/waku-panel.exe' = $built['waku-panel']
    'LICENSE' = Join-Path $root 'LICENSE'
    'licenses/gpui_renderer_d3d11/LICENSE-APACHE' = Join-Path $renderer 'LICENSE-APACHE'
    'licenses/gpui_renderer_d3d11/README.md' = Join-Path $renderer 'README.md'
    'licenses/cpui/LICENSE' = Join-Path $built['cpui'] 'LICENSE'
    'licenses/cpui/NOTICE' = Join-Path $built['cpui'] 'NOTICE'
}
Add-Type -AssemblyName System.IO.Compression
function Add-HybridEntry($Archive, [string]$Name, [byte[]]$Bytes) {
    $entry = $Archive.CreateEntry($Name, [IO.Compression.CompressionLevel]::Optimal)
    # Fixed timestamps keep reruns with identical inputs comparable.
    $entry.LastWriteTime = [DateTimeOffset]::new(1980, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
    $stream = $entry.Open()
    try { $stream.Write($Bytes, 0, $Bytes.Length) } finally { $stream.Dispose() }
}

$buffer = [IO.MemoryStream]::new()
try {
    $zip = [IO.Compression.ZipArchive]::new($buffer, [IO.Compression.ZipArchiveMode]::Create, $true)
    try {
        foreach ($name in $files.Keys) {
            $bytes = [IO.File]::ReadAllBytes($files[$name])
            if ($name.EndsWith('.exe')) { Assert-HybridPrivacy $name $bytes }
            Add-HybridEntry $zip $name $bytes
        }
        $start = ($start -replace '\r?\n', "`r`n") + "`r`n"
        $readme = ($readme -replace '\r?\n', "`r`n") + "`r`n"
        Add-HybridEntry $zip 'Start-Hybrid.cmd' ([Text.Encoding]::ASCII.GetBytes($start))
        $classic = ($classic -replace '\r?\n', "`r`n") + "`r`n"
        Add-HybridEntry $zip 'Start-Classic.cmd' ([Text.Encoding]::ASCII.GetBytes($classic))
        Add-HybridEntry $zip 'README.txt' ([Text.Encoding]::UTF8.GetPreamble() + [Text.Encoding]::UTF8.GetBytes($readme))
    } finally {
        $zip.Dispose()
    }
    [IO.Directory]::CreateDirectory($Out) | Out-Null
    $file = [IO.File]::Open($asset, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
    try { $buffer.WriteTo($file) } finally { $file.Dispose() }
} finally {
    $buffer.Dispose()
}
$size = (Get-Item -LiteralPath $asset).Length
$sha = (Get-FileHash -Algorithm SHA256 -LiteralPath $asset).Hash.ToLowerInvariant()
"$asset"
"$size bytes, SHA-256 $sha"
