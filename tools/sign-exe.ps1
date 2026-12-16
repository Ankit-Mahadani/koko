param(
    [string]$ExePath,
    [string]$PfxPath,
    [string]$PfxPassword,
    [string]$Description = "Koko - Dynamic Island Pet",
    [string]$DescriptionUrl = "https://ankit-mahadani.github.io/koko/",
    [switch]$RequireTrusted
)

$ErrorActionPreference = "Stop"

function Find-SignTool {
    $cmd = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }

    $kitsRoot = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
    if (Test-Path $kitsRoot) {
        $found = Get-ChildItem -Path $kitsRoot -Filter signtool.exe -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    return $null
}

$targets = @()
if ($ExePath) {
    if (-not (Test-Path $ExePath)) {
        throw "Executable not found: $ExePath"
    }
    $targets += (Resolve-Path $ExePath).Path
} else {
    $root = Split-Path -Parent $PSScriptRoot
    foreach ($rel in @("target\release\koko.exe", "target\debug\koko.exe", "dist\koko.exe")) {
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

$tmpPfx = $null
$resolvedPfx = $null
$resolvedPass = $null
$cert = $null
$usedCaCert = $false

try {
    if ($PfxPath) {
        if (-not (Test-Path $PfxPath)) {
            throw "PFX file not found: $PfxPath"
        }
        $resolvedPfx = (Resolve-Path $PfxPath).Path
        $resolvedPass = $PfxPassword
        $usedCaCert = $true
    } elseif ($env:CODESIGN_PFX_BASE64 -and $env:CODESIGN_PFX_PASSWORD) {
        $pfxBytes = [Convert]::FromBase64String($env:CODESIGN_PFX_BASE64)
        $tmpPfx = Join-Path $env:TEMP ("koko_codesign_{0}.pfx" -f ([guid]::NewGuid().ToString("N")))
        [System.IO.File]::WriteAllBytes($tmpPfx, $pfxBytes)
        $resolvedPfx = $tmpPfx
        $resolvedPass = $env:CODESIGN_PFX_PASSWORD
        $usedCaCert = $true
    }

    $signTool = Find-SignTool

    if ($resolvedPfx) {
        $flags = [System.Security.Cryptography.X509Certificates.X509KeyStorageFlags]::Exportable
        $sec = if ($resolvedPass) { ConvertTo-SecureString $resolvedPass -AsPlainText -Force } else { $null }
        $cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($resolvedPfx, $sec, $flags)
    } else {
        # Prefer any valid CA-trusted code signing certificate in CurrentUser\My before falling back to self-signed.
        $allValid = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert -ErrorAction SilentlyContinue |
            Where-Object { $_.NotAfter -gt (Get-Date).AddDays(7) }
        $trustedCa = $allValid |
            Where-Object { $_.Issuer -ne $_.Subject } |
            Select-Object -First 1
        if ($trustedCa) {
            $cert = $trustedCa
            $usedCaCert = $true
        } else {
            $cert = $allValid |
                Where-Object { $_.Subject -eq "CN=Ankit Mahadani" } |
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
    }

    if ($RequireTrusted -and -not $usedCaCert) {
        throw "No trusted CA code-signing certificate configured (set CODESIGN_PFX_BASE64/CODESIGN_PFX_PASSWORD or install a CA cert)."
    }

    $tsaServers = @(
        "http://timestamp.digicert.com",
        "http://timestamp.sectigo.com",
        "http://timestamp.acs.microsoft.com"
    )

    foreach ($file in $targets) {
        $signedOk = $false

        if ($signTool -and $resolvedPfx) {
            foreach ($tsa in $tsaServers) {
                $args = @("sign", "/fd", "SHA256", "/f", $resolvedPfx)
                if ($resolvedPass) { $args += @("/p", $resolvedPass) }
                if ($Description) { $args += @("/d", $Description) }
                if ($DescriptionUrl) { $args += @("/du", $DescriptionUrl) }
                $args += @("/tr", $tsa, "/td", "SHA256", $file)
                & $signTool @args | Out-Null
                if ($LASTEXITCODE -eq 0) {
                    $signedOk = $true
                    break
                }
            }
        } elseif ($signTool -and $cert -and $usedCaCert) {
            foreach ($tsa in $tsaServers) {
                $args = @("sign", "/fd", "SHA256", "/sha1", $cert.Thumbprint)
                if ($Description) { $args += @("/d", $Description) }
                if ($DescriptionUrl) { $args += @("/du", $DescriptionUrl) }
                $args += @("/tr", $tsa, "/td", "SHA256", $file)
                & $signTool @args | Out-Null
                if ($LASTEXITCODE -eq 0) {
                    $signedOk = $true
                    break
                }
            }
        }

        if (-not $signedOk) {
            foreach ($tsa in ($tsaServers + @(""))) {
                $sigParams = @{
                    FilePath      = $file
                    Certificate   = $cert
                    HashAlgorithm = "SHA256"
                    IncludeChain  = "All"
                }
                if ($tsa) {
                    $sigParams.TimestampServer = $tsa
                }
                $res = Set-AuthenticodeSignature @sigParams -ErrorAction SilentlyContinue
                if ($res -and $res.SignerCertificate) {
                    $signedOk = $true
                    break
                }
            }
        }

        $verify = Get-AuthenticodeSignature -FilePath $file
        Write-Output "$file -> Subject: $($verify.SignerCertificate.Subject) | Issuer: $($verify.SignerCertificate.Issuer) | Hash: $($verify.SignerCertificate.Thumbprint) | Status: $($verify.Status)"

        if ($RequireTrusted -and $verify.Status -ne [System.Management.Automation.SignatureStatus]::Valid) {
            throw "Signature verification failed for $file with status $($verify.Status): $($verify.StatusMessage)"
        }
    }
} finally {
    if ($tmpPfx -and (Test-Path $tmpPfx)) {
        Remove-Item -Force -ErrorAction SilentlyContinue $tmpPfx
    }
}
