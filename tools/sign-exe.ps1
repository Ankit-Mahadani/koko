param(
    [string]$ExePath
)

$ErrorActionPreference = "Stop"

$targets = @()
if ($ExePath) {
    if (-not (Test-Path $ExePath)) {
        throw "Executable not found: $ExePath"
    }
    $targets += (Resolve-Path $ExePath).Path
} else {
    $root = Split-Path -Parent $PSScriptRoot
    foreach ($rel in @("target\release\koko.exe", "target\release\KokoSetup.exe", "target\debug\koko.exe", "target\debug\KokoSetup.exe", "dist\koko.exe", "dist\KokoSetup.exe")) {
        $cand = Join-Path $root $rel
        if (Test-Path $cand) {
            $targets += (Resolve-Path $cand).Path
        }
    }
    $localApp = Join-Path $env:LOCALAPPDATA "Koko"
    if (Test-Path $localApp) {
        Get-ChildItem -Path $localApp -Filter *.exe -ErrorAction SilentlyContinue | ForEach-Object {
            $targets += $_.FullName
        }
    }
}

$targets = $targets | Select-Object -Unique
if ($targets.Count -eq 0) {
    Write-Output "No target koko.exe binaries found to sign."
    exit 0
}

$cert = $null
if ($env:CODESIGN_PFX_BASE64 -and $env:CODESIGN_PFX_PASSWORD) {
    $pfxBytes = [Convert]::FromBase64String($env:CODESIGN_PFX_BASE64)
    $tmpPfx = Join-Path $env:TEMP "koko_codesign.pfx"
    [System.IO.File]::WriteAllBytes($tmpPfx, $pfxBytes)
    $sec = ConvertTo-SecureString $env:CODESIGN_PFX_PASSWORD -AsPlainText -Force
    $cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($tmpPfx, $sec)
    Remove-Item -Force -ErrorAction SilentlyContinue $tmpPfx
} else {
    $cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert -ErrorAction SilentlyContinue |
        Where-Object { $_.Subject -eq "CN=Ankit Mahadani" -and $_.NotAfter -gt (Get-Date).AddDays(7) } |
        Select-Object -First 1

    if (-not $cert) {
        $cert = New-SelfSignedCertificate `
            -Type CodeSigningCert `
            -Subject "CN=Ankit Mahadani" `
            -FriendlyName "Ankit Mahadani Code Signing" `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -NotAfter (Get-Date).AddYears(5)
    }
}

foreach ($file in $targets) {
    $signed = $null
    foreach ($tsa in @("http://timestamp.digicert.com", "")) {
        if ($tsa) {
            $signed = Set-AuthenticodeSignature -FilePath $file -Certificate $cert -HashAlgorithm SHA256 -TimestampServer $tsa -ErrorAction SilentlyContinue
        } else {
            $signed = Set-AuthenticodeSignature -FilePath $file -Certificate $cert -HashAlgorithm SHA256
        }
        if ($signed -and $signed.SignerCertificate) {
            break
        }
    }
    $verify = Get-AuthenticodeSignature -FilePath $file
    Write-Output "$file -> Subject: $($verify.SignerCertificate.Subject) | Hash: $($verify.SignerCertificate.Thumbprint) | Status: $($verify.Status)"
}
