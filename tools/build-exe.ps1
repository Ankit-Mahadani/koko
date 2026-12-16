param(
    [string]$OutDir,
    [string]$OutPath
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    # Stop only processes running out of this repo's target directory so Cargo can overwrite binaries.
    $targetPrefix = Join-Path $repoRoot "target\"
    Get-Process koko, koko-app -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith($targetPrefix, [System.StringComparison]::OrdinalIgnoreCase) } |
        Stop-Process -Force

    cargo build --release --bin koko-app
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $appExe = Join-Path $repoRoot "target\release\koko-app.exe"
    & (Join-Path $PSScriptRoot "sign-exe.ps1") -ExePath $appExe
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    cargo build --release --bin koko --features embed-setup
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Remove-Item -Force -ErrorAction SilentlyContinue $appExe

    $releaseExe = Join-Path $repoRoot "target\release\koko.exe"
    & (Join-Path $PSScriptRoot "sign-exe.ps1") -ExePath $releaseExe
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $finalPath = $releaseExe
    if ($OutPath) {
        $destDir = Split-Path -Parent $OutPath
        if ($destDir) {
            New-Item -ItemType Directory -Force -Path $destDir | Out-Null
        }
        Copy-Item -Force $releaseExe $OutPath
        $finalPath = (Resolve-Path $OutPath).Path
    } elseif ($OutDir) {
        New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
        $destFile = Join-Path (Resolve-Path $OutDir).Path "koko.exe"
        Copy-Item -Force $releaseExe $destFile
        $finalPath = $destFile
    }

    $info = Get-Item $finalPath
    $hash = (Get-FileHash -Path $finalPath -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Output "Built EXE : $finalPath"
    Write-Output "Size      : $($info.Length) bytes"
    Write-Output "SHA-256   : $hash"
} finally {
    Pop-Location
}
