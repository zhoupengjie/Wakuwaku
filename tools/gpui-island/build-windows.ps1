#!/usr/bin/env pwsh
# Build only her standalone island. A clean desktop may lack VCRUNTIME140.
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$rustHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $HOME '.rustup' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
$target = [IO.Path]::GetFullPath($target, $PWD.Path)
$flags = @(
    "--remap-path-prefix=$([IO.Path]::GetFullPath($cargoHome, $PWD.Path))=cargo"
    "--remap-path-prefix=$([IO.Path]::GetFullPath($rustHome, $PWD.Path))=rust"
    "--remap-path-prefix=$target=target"
    "--remap-path-prefix=$repo=wakuwaku"
    '-Ctarget-feature=+crt-static'
)
$saved = @{
    CARGO_ENCODED_RUSTFLAGS = $env:CARGO_ENCODED_RUSTFLAGS
    CARGO_PROFILE_RELEASE_PANIC = $env:CARGO_PROFILE_RELEASE_PANIC
    RUSTFLAGS = $env:RUSTFLAGS
}
Push-Location -LiteralPath $PSScriptRoot
try {
    $env:RUSTFLAGS = $null
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    $env:CARGO_PROFILE_RELEASE_PANIC = 'abort'
    cargo build --locked --release --target x86_64-pc-windows-msvc --target-dir $target
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
    $exe = Join-Path $target 'x86_64-pc-windows-msvc/release/waku-gpui-island.exe'
    Get-FileHash -LiteralPath $exe -Algorithm SHA256 | Format-List Hash, Path
} finally {
    Pop-Location
    foreach ($key in $saved.Keys) {
        [Environment]::SetEnvironmentVariable($key, $saved[$key])
    }
}
