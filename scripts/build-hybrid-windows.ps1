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

$start = @'
@echo off
setlocal DisableDelayedExpansion
if not exist "%~dp0Wakuwaku.exe" goto incomplete
if not exist "%~dp0ui\waku-resident.exe" goto incomplete
if not exist "%~dp0ui\waku-panel.exe" goto incomplete
start "" /D "%~dp0." "%~dp0Wakuwaku.exe" --hybrid
if errorlevel 1 exit /b 1
exit /b 0
:incomplete
echo Extract the entire Wakuwaku ZIP before starting the preview.
pause
exit /b 1
'@
# Keep the previous --hybrid entry point for existing shortcuts. The
# recovery launcher must work even when one of the UI helpers is missing.
$classic = @'
@echo off
setlocal DisableDelayedExpansion
start "" /D "%~dp0." "%~dp0Wakuwaku.exe" --classic
exit /b %errorlevel%
'@
$readme = @"
Wakuwaku v$version · Windows x64 混合界面预览

1. 把 ZIP 完整解压到一个可写的新文件夹，保留 ui 子目录。
2. 从系统托盘退出已运行的 Wakuwaku。双击 Wakuwaku.exe 启动混合模式。
3. 如需经典界面，退出后双击 Start-Classic.cmd，或运行 Wakuwaku.exe --classic。

单击胶囊展开会话，单击面板外收起。右键单击胶囊或点面板齿轮打开快速设置，
可选择底部任务栏、顶部灵动岛或底部灵动岛。点键盘图标后可用 Ctrl+, 和 Esc。
任务栏模式下，Win+T 定位应用，Win+B 定位托盘。用方向键移动，按 Esc 返回。

CPUI 负责常驻显示。GPUI 按需启动，跟随显示器所属的显卡。接电时动画上限
60 帧/秒，使用电池时 30 帧/秒。节电或电量危急时改用 CPUI 简洁模式。
检测不到屏幕所属显卡时优先选低功耗设备。驱动查询超时会保留可用界面。
简洁模式和无法完整显示的请求需要回原应用确认。

完整设置、桌宠独立显示、分离式布局、非底部任务栏及多屏同时显示任务栏
会在本次运行切换到原界面，需要 WebView2。退出后可再用 Wakuwaku.exe 启动。
混合预览默认将数据写入程序旁的 wakuwaku-data。请勿覆盖日常安装，保留整个
文件夹，不要单独启动 ui 子目录里的程序。

Wakuwaku v$version · Windows x64 hybrid preview

1. Extract the entire ZIP into a new writable folder. Keep the ui subfolder.
2. Quit any running Wakuwaku from the system tray. Double-click Wakuwaku.exe.
3. For the classic interface, quit and open Start-Classic.cmd or run Wakuwaku.exe --classic.
   Run as a normal user.

Click the capsule for sessions and click outside to close. Right-click the capsule
or click the gear for Quick settings. Choose a bottom taskbar or an island above or
below. Click the keyboard icon to use shortcuts such as Ctrl+, and Esc.
On the taskbar, Win+T focuses apps and Win+B focuses tray icons. Navigate with the
arrow keys and press Esc to return.

CPUI draws the resident UI. The GPUI panel opens on demand on the display adapter.
Animation is capped at 60 fps on AC and 30 fps on battery. Energy saver or critical
battery switches to the compact CPU view. If the display owner is unknown, the
app prefers a low-power adapter. A slow driver query leaves the current UI in place.
Review requests in their original app
when the view is compact or the full operation cannot be shown.

Full settings, a free-standing pet, split layout, non-bottom taskbars and taskbars
on multiple screens use the original WebView2 interface for that run. You can quit
and launch Wakuwaku.exe again. Keep this preview separate from your installation.
Data defaults to wakuwaku-data beside the executable. Keep the ui subfolder intact
and launch its programs only through Wakuwaku.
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
