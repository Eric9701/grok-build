# Sync alibaba/open-code-review (ocr) release binaries into atlas-server releases/tools/ocr/{version}/.
#
# Usage (from services/atlas-server):
#   .\scripts\sync-ocr-binaries.ps1
#   .\scripts\sync-ocr-binaries.ps1 -Version v1.14.3
#   .\scripts\sync-ocr-binaries.ps1 -Version v1.14.3 -Mirror ghfast.top
#   .\scripts\sync-ocr-binaries.ps1 -Version v1.14.3 -SourceDir D:\offline\ocr-v1.14.3
#   .\scripts\sync-ocr-binaries.ps1 -Version v1.14.3 -Platforms windows-amd64,linux-amd64
#
# Restart is not required; atlas-server serves files from releases/tools/ immediately.

param(
    [string]$Version = 'v1.14.3',
    [string]$ReleasesDir = '',
    [string]$Mirror = '',
    [string]$SourceDir = '',
    [string[]]$Platforms = @('darwin-amd64', 'darwin-arm64', 'linux-amd64', 'linux-arm64', 'windows-amd64', 'windows-arm64'),
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

try {
    [Net.ServicePointManager]::SecurityProtocol = `
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
}

if ($Version -notmatch '^[A-Za-z0-9._-]+$') {
    throw "Invalid version: $Version"
}

if (-not $ReleasesDir) {
    $ReleasesDir = Join-Path $PSScriptRoot '..\releases'
}
$ReleasesDir = [System.IO.Path]::GetFullPath($ReleasesDir)
$TargetDir = Join-Path (Join-Path (Join-Path $ReleasesDir 'tools') 'ocr') $Version
New-Item -ItemType Directory -Path $TargetDir -Force | Out-Null

# Flatten comma-separated platform strings if passed as a single string
$NormalizedPlatforms = @()
foreach ($p in $Platforms) {
    foreach ($part in ($p -split ',')) {
        $trimmed = $part.Trim()
        if ($trimmed) { $NormalizedPlatforms += $trimmed }
    }
}

$Repo = 'alibaba/open-code-review'
if (-not $Mirror -and -not [string]::IsNullOrWhiteSpace($env:OCR_GITHUB_MIRROR)) {
    $Mirror = $env:OCR_GITHUB_MIRROR
}
$Mirror = ($Mirror.Trim() -replace '^https?://' -replace '/$')
if ($Mirror -and $Mirror -match '\s') {
    throw "Mirror contains spaces: '$Mirror'"
}

$BaseUrl = if ($Mirror) {
    "https://$Mirror/github.com/$Repo/releases/download/$Version"
} else {
    "https://github.com/$Repo/releases/download/$Version"
}

function Get-AssetName([string]$Platform) {
    if ($Platform -like 'windows-*') {
        return "opencodereview-$Platform.exe"
    }
    return "opencodereview-$Platform"
}

function Get-ChecksumMap([string]$SumFile) {
    $map = @{}
    foreach ($line in Get-Content -LiteralPath $SumFile) {
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        $parts = $line.Trim() -split '\s+', 2
        if ($parts.Count -eq 2) {
            $assetName = $parts[1].Trim().TrimStart('*')
            $map[$assetName] = $parts[0].ToLowerInvariant()
        }
    }
    return $map
}

function Get-FileSha256([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("atlas-ocr-sync-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $TmpSum = Join-Path $TmpDir 'sha256sum.txt'
    if ($SourceDir) {
        $LocalSum = Join-Path $SourceDir 'sha256sum.txt'
        if (-not (Test-Path -LiteralPath $LocalSum)) {
            throw "sha256sum.txt not found in SourceDir: $LocalSum"
        }
        Copy-Item -LiteralPath $LocalSum -Destination $TmpSum -Force
        Write-Host "Loaded sha256sum.txt from $LocalSum"
    } else {
        Write-Host "Downloading sha256sum.txt from $BaseUrl/sha256sum.txt ..."
        Invoke-WebRequest -Uri "$BaseUrl/sha256sum.txt" -OutFile $TmpSum -UseBasicParsing -TimeoutSec 30
    }

    $Checksums = Get-ChecksumMap $TmpSum
    if ($Checksums.Count -eq 0) {
        throw "sha256sum.txt is empty or invalid"
    }

    foreach ($plat in $NormalizedPlatforms) {
        $asset = Get-AssetName $plat
        if (-not $Checksums.ContainsKey($asset)) {
            throw "No checksum entry for $asset in sha256sum.txt"
        }
        $want = $Checksums[$asset]
        $dest = Join-Path $TargetDir $asset

        if ((-not $Force) -and (Test-Path -LiteralPath $dest)) {
            $existing = Get-FileSha256 $dest
            if ($existing -eq $want) {
                Write-Host "[skip] $asset already up to date (sha256 ok)"
                continue
            }
            Write-Host "[warn] $asset checksum mismatch on disk; re-syncing..."
        }

        $staging = Join-Path $TargetDir (".$asset.tmp-" + [guid]::NewGuid().ToString('N'))
        try {
            if ($SourceDir) {
                $localAsset = Join-Path $SourceDir $asset
                if (-not (Test-Path -LiteralPath $localAsset)) {
                    throw "Asset not found in SourceDir: $localAsset"
                }
                Write-Host "[copy] $asset ..."
                Copy-Item -LiteralPath $localAsset -Destination $staging -Force
            } else {
                Write-Host "[download] $BaseUrl/$asset ..."
                Invoke-WebRequest -Uri "$BaseUrl/$asset" -OutFile $staging -UseBasicParsing -TimeoutSec 1800
            }

            $got = Get-FileSha256 $staging
            if ($got -ne $want) {
                throw "SHA-256 mismatch for $asset (got=$got, want=$want)"
            }

            Move-Item -LiteralPath $staging -Destination $dest -Force
            $size = (Get-Item -LiteralPath $dest).Length
            Write-Host "[ok] $asset ($size bytes, sha256=$got)"
        } catch {
            Remove-Item -LiteralPath $staging -Force -ErrorAction SilentlyContinue
            throw
        }
    }

    # Write sha256sum.txt last so clients never observe a partial version directory.
    $destSum = Join-Path $TargetDir 'sha256sum.txt'
    $stagingSum = Join-Path $TargetDir (".sha256sum.txt.tmp-" + [guid]::NewGuid().ToString('N'))
    Copy-Item -LiteralPath $TmpSum -Destination $stagingSum -Force
    Move-Item -LiteralPath $stagingSum -Destination $destSum -Force

    Write-Host ""
    Write-Host "Published ocr $Version -> $TargetDir"
    Write-Host "Verify:"
    Write-Host "  Invoke-WebRequest -UseBasicParsing -Method Head http://10.218.220.237:22255/atlas/tools/ocr/$Version/sha256sum.txt"
    Write-Host "  Invoke-WebRequest -UseBasicParsing -Method Head http://10.218.220.237:22255/atlas/tools/ocr/$Version/opencodereview-windows-amd64.exe"
} finally {
    Remove-Item -LiteralPath $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
