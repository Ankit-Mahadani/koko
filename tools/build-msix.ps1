param(
    [string]$OutPath,
    [string]$AppExePath,
    [string]$PackageName,
    [string]$Publisher,
    [string]$PublisherDisplayName,
    [string]$Version,
    [switch]$SkipSign
)

$ErrorActionPreference = "Stop"

function Find-MakeAppx {
    $cmd = Get-Command makeappx.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }

    $kitsRoot = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
    if (Test-Path $kitsRoot) {
        $found = Get-ChildItem -Path $kitsRoot -Filter makeappx.exe -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\makeappx\.exe$' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    throw "makeappx.exe not found in PATH or Windows 10/11 SDK."
}

function Resize-SquarePng {
    param(
        [System.Drawing.Image]$Source,
        [string]$DestPath,
        [int]$Width,
        [int]$Height
    )
    $bmp = New-Object System.Drawing.Bitmap($Width, $Height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $g.Clear([System.Drawing.Color]::FromArgb(255, 12, 14, 21))
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $side = [int]([Math]::Min($Width, $Height) * 0.82)
        $x = [int](($Width - $side) / 2)
        $y = [int](($Height - $side) / 2)
        $g.DrawImage($Source, $x, $y, $side, $side)
        $bmp.Save($DestPath, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $g.Dispose()
        $bmp.Dispose()
    }
}

function Escape-XmlAttr {
    param([string]$Value)
    if ($null -eq $Value) { return "" }
    return [System.Security.SecurityElement]::Escape($Value)
}

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    if (-not $PackageName) {
        $PackageName = if ($env:MSIX_PACKAGE_NAME) { $env:MSIX_PACKAGE_NAME } else { "AnkitMahadani.KokoDynamicIsland" }
    }
    if (-not $Publisher) {
        $Publisher = if ($env:MSIX_PUBLISHER) { $env:MSIX_PUBLISHER } else { "CN=Ankit Mahadani" }
    }
    if (-not $PublisherDisplayName) {
        $PublisherDisplayName = if ($env:MSIX_PUBLISHER_DISPLAY) { $env:MSIX_PUBLISHER_DISPLAY } else { "Ankit Mahadani" }
    }

    if (-not $Version) {
        $cargoToml = Get-Content -Raw (Join-Path $repoRoot "Cargo.toml")
        if ($cargoToml -match '(?m)^version\s*=\s*"(\d+)\.(\d+)\.\d+"') {
            $major = $matches[1]
            $minor = $matches[2]
        } else {
            $major = "0"
            $minor = "1"
        }
        $rev = (git rev-list --count HEAD 2>$null)
        if (-not $rev) { $rev = "1" } else { $rev = $rev.Trim() }
        # Microsoft Store MSIX requires Major.Minor.Build.0
        $Version = "$major.$minor.$rev.0"
    }

    if (-not $AppExePath) {
        $AppExePath = Join-Path $repoRoot "target\release\koko-app.exe"
    }
    if (-not (Test-Path $AppExePath)) {
        cargo build --release --bin koko-app
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
    $resolvedAppExe = (Resolve-Path $AppExePath).Path

    if (-not $OutPath) {
        $OutPath = Join-Path $repoRoot "target\release\koko.msix"
    }
    $outDir = Split-Path -Parent $OutPath
    if ($outDir) {
        New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    }

    $logoSrc = Join-Path $repoRoot "docs\assets\koko-logo.png"
    if (-not (Test-Path $logoSrc)) {
        throw "Logo PNG not found: $logoSrc"
    }

    $staging = Join-Path ([System.IO.Path]::GetTempPath()) ("koko_msix_" + [guid]::NewGuid().ToString("N"))
    $assetsDir = Join-Path $staging "Assets"
    New-Item -ItemType Directory -Force -Path $assetsDir | Out-Null

    try {
        Copy-Item -Force $resolvedAppExe (Join-Path $staging "koko-app.exe")

        Add-Type -AssemblyName System.Drawing
        $srcImg = [System.Drawing.Image]::FromFile($logoSrc)
        try {
            Resize-SquarePng -Source $srcImg -DestPath (Join-Path $assetsDir "StoreLogo.png") -Width 50 -Height 50
            Resize-SquarePng -Source $srcImg -DestPath (Join-Path $assetsDir "Square44x44Logo.png") -Width 44 -Height 44
            Resize-SquarePng -Source $srcImg -DestPath (Join-Path $assetsDir "Square150x150Logo.png") -Width 150 -Height 150
            Resize-SquarePng -Source $srcImg -DestPath (Join-Path $assetsDir "Wide310x150Logo.png") -Width 310 -Height 150
        } finally {
            $srcImg.Dispose()
        }

        $xmlPkgName = Escape-XmlAttr $PackageName
        $xmlPublisher = Escape-XmlAttr $Publisher
        $xmlPubDisplay = Escape-XmlAttr $PublisherDisplayName
        $xmlVersion = Escape-XmlAttr $Version

        $manifest = @"
<?xml version="1.0" encoding="utf-8"?>
<Package
  xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:uap5="http://schemas.microsoft.com/appx/manifest/uap/windows10/5"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="uap uap5 rescap">

  <Identity
    Name="$xmlPkgName"
    Publisher="$xmlPublisher"
    Version="$xmlVersion"
    ProcessorArchitecture="x64" />

  <Properties>
    <DisplayName>Koko - Dynamic Island Pet</DisplayName>
    <PublisherDisplayName>$xmlPubDisplay</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
    <Description>Lightweight Windows 11 Dynamic Island with reactive pet animations, live system telemetry, synced lyrics, AI pace tracking, mini-games, and dev companion.</Description>
  </Properties>

  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.26100.0" />
  </Dependencies>

  <Resources>
    <Resource Language="en-us" />
  </Resources>

  <Applications>
    <Application
      Id="Koko"
      Executable="koko-app.exe"
      EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements
        DisplayName="Koko"
        Description="Windows 11 Dynamic Island with reactive pet, music &amp; lyrics, telemetry, AI usage, mini-games, and dev radar."
        BackgroundColor="#0C0E15"
        Square150x150Logo="Assets\Square150x150Logo.png"
        Square44x44Logo="Assets\Square44x44Logo.png">
        <uap:DefaultTile Wide310x150Logo="Assets\Wide310x150Logo.png" />
      </uap:VisualElements>
      <Extensions>
        <uap5:Extension
          Category="windows.startupTask"
          Executable="koko-app.exe"
          EntryPoint="Windows.FullTrustApplication">
          <uap5:StartupTask
            TaskId="KokoStartupTask"
            Enabled="true"
            DisplayName="Koko" />
        </uap5:Extension>
      </Extensions>
    </Application>
  </Applications>

  <Capabilities>
    <Capability Name="internetClient" />
    <rescap:Capability Name="runFullTrust" />
  </Capabilities>
</Package>
"@
        [System.IO.File]::WriteAllText((Join-Path $staging "AppxManifest.xml"), $manifest, [System.Text.UTF8Encoding]::new($false))

        $makeAppx = Find-MakeAppx
        $makeAppxOut = & $makeAppx pack /o /d $staging /p $OutPath 2>&1
        if ($LASTEXITCODE -ne 0) {
            $makeAppxOut | ForEach-Object { Write-Output $_ }
            throw "makeappx.exe failed with exit code $LASTEXITCODE"
        }

        if (-not $SkipSign -and $Publisher -eq "CN=Ankit Mahadani") {
            & (Join-Path $PSScriptRoot "sign-exe.ps1") -ExePath $OutPath | Out-Null
        }

        $finalMsix = (Resolve-Path $OutPath).Path
        $info = Get-Item $finalMsix
        $hash = (Get-FileHash -Path $finalMsix -Algorithm SHA256).Hash.ToLowerInvariant()
        Write-Output "Built MSIX: $finalMsix"
        Write-Output "Version   : $Version"
        Write-Output "Size      : $($info.Length) bytes"
        Write-Output "SHA-256   : $hash"
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $staging
    }
} finally {
    Pop-Location
}
