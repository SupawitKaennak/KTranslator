[CmdletBinding()]
param(
    [string]$SourceDirectory = 'target/release',
    [string]$OutputDirectory = 'dist',
    [string]$Version,
    [switch]$SkipBuild
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path

function Resolve-RepoPath([string]$Path) {
    if ([System.IO.Path]::IsPathRooted($Path)) { return [System.IO.Path]::GetFullPath($Path) }
    return [System.IO.Path]::GetFullPath((Join-Path $repoRoot $Path))
}

function Copy-VerifiedFile([string]$Source, [string]$Destination, [switch]$WindowsBinary) {
    # Opening the source follows a symbolic link; the destination is always a
    # normal file, so the package never points to a developer's build cache.
    $inputStream = [System.IO.File]::OpenRead($Source)
    try {
        if ($inputStream.Length -eq 0) { throw "File is empty: $Source" }
        if ($WindowsBinary -and ($inputStream.Length -lt 64 -or $inputStream.ReadByte() -ne 0x4d -or $inputStream.ReadByte() -ne 0x5a)) {
            throw "Invalid or truncated Windows executable: $Source"
        }
        $inputStream.Position = 0
        $outputStream = [System.IO.File]::Open($Destination, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write)
        try { $inputStream.CopyTo($outputStream); $outputStream.Flush() } finally { $outputStream.Dispose() }
    } finally { $inputStream.Dispose() }
    if ((Get-FileHash -LiteralPath $Source -Algorithm SHA256).Hash -ne (Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash) {
        throw "Copied binary does not match its source: $Source"
    }
}

if (-not $SkipBuild) {
    Push-Location $repoRoot
    try {
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
    } finally { Pop-Location }
}

if (-not $Version) {
    $manifest = Get-Content -LiteralPath (Join-Path $repoRoot 'Cargo.toml') -Raw
    if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'Cannot determine package version from Cargo.toml' }
    $Version = $Matches[1]
}
if ($Version -notmatch '^[A-Za-z0-9][A-Za-z0-9._+-]*$') { throw 'Invalid package version' }

$sourceRoot = (Resolve-Path -LiteralPath (Resolve-RepoPath $SourceDirectory)).Path
$outputRoot = Resolve-RepoPath $OutputDirectory
New-Item -ItemType Directory -Path $outputRoot -Force | Out-Null
$outputRoot = (Resolve-Path -LiteralPath $outputRoot).Path
$archivePath = Join-Path $outputRoot "KTranslator-$Version-win-x64.zip"
if (Test-Path -LiteralPath $archivePath) { throw "Output already exists: $archivePath" }

$stagingRoot = Join-Path $outputRoot ('.ktran-stage-' + [guid]::NewGuid().ToString('N'))
$stagingApp = Join-Path $stagingRoot 'KTranslator'
$tempArchive = Join-Path $outputRoot ('.ktran-package-' + [guid]::NewGuid().ToString('N') + '.zip')
New-Item -ItemType Directory -Path $stagingApp | Out-Null
$resolvedStage = (Resolve-Path -LiteralPath $stagingRoot).Path
if (-not $resolvedStage.StartsWith($outputRoot.TrimEnd('\') + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
    throw 'Staging directory is outside the intended output directory'
}

try {
    $exe = Join-Path $sourceRoot 'ktranslator.exe'
    $directMl = Join-Path $sourceRoot 'DirectML.dll'
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing release executable: $exe" }
    if (-not (Test-Path -LiteralPath $directMl -PathType Leaf)) { throw "Missing DirectML runtime: $directMl" }
    Copy-VerifiedFile $exe (Join-Path $stagingApp 'ktranslator.exe') -WindowsBinary
    Copy-VerifiedFile $directMl (Join-Path $stagingApp 'DirectML.dll') -WindowsBinary

    Get-ChildItem -LiteralPath $sourceRoot -File -Filter 'onnxruntime*.dll' | ForEach-Object {
        Copy-VerifiedFile $_.FullName (Join-Path $stagingApp $_.Name) -WindowsBinary
    }
    Copy-Item -LiteralPath (Join-Path $repoRoot 'README.md') -Destination $stagingApp
    Copy-Item -LiteralPath (Join-Path $repoRoot 'LICENSE') -Destination $stagingApp
    $docsDestination = Join-Path $stagingApp 'docs'
    New-Item -ItemType Directory -Path $docsDestination | Out-Null
    Copy-Item -LiteralPath (Join-Path $repoRoot 'docs/release-readiness.md') -Destination $docsDestination
    Copy-Item -LiteralPath (Join-Path $repoRoot 'docs/third-party-licenses.md') -Destination $docsDestination

    $fontSource = Join-Path $repoRoot 'assets/fonts'
    $fontDestination = Join-Path $stagingApp 'assets/fonts'
    New-Item -ItemType Directory -Path $fontDestination | Out-Null
    foreach ($name in @('NotoSans-Regular.ttf', 'NotoSansArabic-Regular.ttf', 'NotoSansDevanagari-Regular.ttf',
            'NotoSansJP-Regular.otf', 'NotoSansKR-Regular.otf', 'NotoSansSC-Regular.otf',
            'NotoSansTC-Regular.otf', 'NotoSansThai.ttf', 'OFL.txt', 'NOTICE.txt')) {
        Copy-VerifiedFile (Join-Path $fontSource $name) (Join-Path $fontDestination $name)
    }

    & (Join-Path $repoRoot 'scripts/collect-third-party-notices.ps1') -OutputDirectory (Join-Path $stagingApp 'third-party')
    $thirdParty = Join-Path $stagingApp 'third-party'
    Copy-Item -LiteralPath (Join-Path $repoRoot 'licenses') -Destination $stagingApp -Recurse
    $nativeInfo = [System.Collections.Generic.List[string]]::new()
    $nativeInfo.Add('# Packaged native binaries')
    $nativeInfo.Add('Check these exact files against the component notices and the distributor bundle before release.')
    foreach ($binary in @(Get-ChildItem -LiteralPath $stagingApp -File | Where-Object { $_.Name -eq 'DirectML.dll' -or $_.Name -like 'onnxruntime*.dll' } | Sort-Object Name)) {
        $hash = (Get-FileHash -LiteralPath $binary.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $version = $binary.VersionInfo.FileVersion
        if (-not $version) { $version = 'not available' }
        $nativeInfo.Add(('- {0}: file version {1}; SHA-256 {2}' -f $binary.Name, $version, $hash))
        if ($binary.Name -eq 'DirectML.dll' -and $hash -ne '9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1') {
            $nativeInfo.Add('  This file does not match the audited DirectML 1.15.4 x64 DLL; obtain its exact terms.')
            Write-Warning 'DirectML.dll differs from the audited 1.15.4 DLL; review its exact redistribution terms.'
        }
    }
    [System.IO.File]::WriteAllLines((Join-Path $thirdParty 'NATIVE-BINARIES.md'), [string[]]$nativeInfo, [System.Text.UTF8Encoding]::new($false))

    $manifest = Get-ChildItem -LiteralPath $stagingApp -File -Recurse | Sort-Object FullName | ForEach-Object {
        $relative = [System.IO.Path]::GetRelativePath($stagingApp, $_.FullName).Replace('\', '/')
        '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $relative
    }
    [System.IO.File]::WriteAllLines((Join-Path $stagingApp 'SHA256SUMS.txt'), [string[]]$manifest, [System.Text.UTF8Encoding]::new($false))
    Compress-Archive -LiteralPath $stagingApp -DestinationPath $tempArchive -CompressionLevel Optimal
    Move-Item -LiteralPath $tempArchive -Destination $archivePath
    Write-Output "Portable package created: $archivePath"
    Write-Output 'Models, settings, history, logs, and API keys are not included.'
} finally {
    if (Test-Path -LiteralPath $tempArchive) { Remove-Item -LiteralPath $tempArchive -Force }
    if (Test-Path -LiteralPath $resolvedStage) { Remove-Item -LiteralPath $resolvedStage -Recurse -Force }
}
