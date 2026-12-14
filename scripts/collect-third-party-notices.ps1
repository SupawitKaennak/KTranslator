[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputDirectory)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$destination = [System.IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Path $destination -Force | Out-Null

Push-Location $repoRoot
try {
    $raw = cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Cannot collect dependency metadata offline; fetch dependencies before packaging.' }
    $metadata = ($raw | Out-String | ConvertFrom-Json)
} finally { Pop-Location }

$workspaceIds = @($metadata.workspace_members)
$packages = @($metadata.packages | Where-Object { $_.id -notin $workspaceIds } | Sort-Object name, version, id)
$overrides = Get-Content -LiteralPath (Join-Path $repoRoot 'licenses/crate-overrides.json') -Raw | ConvertFrom-Json -AsHashtable
$index = [System.Collections.Generic.List[string]]::new()
$index.Add('# Third-party Rust dependency inventory')
$index.Add('')
$index.Add('Generated from Cargo metadata for the Windows target. License expressions are upstream declarations, not a completed legal review.')
$index.Add('The inventory may include build or test dependencies. Missing license files and separately distributed native binaries require review.')
$index.Add('')
$counter = 0
$missingFiles = 0
foreach ($package in $packages) {
    $counter++
    $safeName = ('{0:D4}-{1}-{2}' -f $counter, $package.name, $package.version) -replace '[^A-Za-z0-9._+-]', '_'
    $root = [System.IO.Path]::GetFullPath((Split-Path -Parent $package.manifest_path))
    $files = [System.Collections.Generic.List[System.IO.FileInfo]]::new()
    $seen = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($file in @(Get-ChildItem -LiteralPath $root -File | Where-Object { $_.Name -match '(?i)^(license|licence|copying|notice|copyright)([._-]|$)' })) {
        if (-not $file.LinkType -and $seen.Add($file.FullName)) { $files.Add($file) }
    }
    if ($package.license_file) {
        $candidate = [System.IO.Path]::GetFullPath((Join-Path $root $package.license_file))
        if ($candidate.StartsWith($root.TrimEnd('\') + '\', [System.StringComparison]::OrdinalIgnoreCase) -and (Test-Path -LiteralPath $candidate -PathType Leaf)) {
            $file = Get-Item -LiteralPath $candidate
            if (-not $file.LinkType -and $seen.Add($file.FullName)) { $files.Add($file) }
        }
    }
    # Some bundled font notices live below a fonts/ directory.
    $fontDir = Join-Path $root 'fonts'
    if (Test-Path -LiteralPath $fontDir -PathType Container) {
        foreach ($file in @(Get-ChildItem -LiteralPath $fontDir -File | Where-Object { $_.Name -match '(?i)license|licence|^ofl' })) {
            if (-not $file.LinkType -and $seen.Add($file.FullName)) { $files.Add($file) }
        }
    }
    $declared = if ($package.license) { $package.license } elseif ($package.license_file) { 'See declared license file' } else { 'Not declared' }
    $override = $null
    $key = '{0}@{1}' -f $package.name, $package.version
    if (-not $files.Count -and $overrides.ContainsKey($key)) {
        $entry = $overrides[$key]
        $vcsPath = Join-Path $root '.cargo_vcs_info.json'
        $noticePath = [System.IO.Path]::GetFullPath((Join-Path $repoRoot $entry.file))
        $allowedRoot = [System.IO.Path]::GetFullPath((Join-Path $repoRoot 'licenses/crates')).TrimEnd('\') + '\'
        if (-not $noticePath.StartsWith($allowedRoot, [System.StringComparison]::OrdinalIgnoreCase)) { throw "Invalid license override path for $key" }
        if (-not (Test-Path -LiteralPath $noticePath -PathType Leaf)) { throw "Missing license override for $key" }
        if ((Get-FileHash -LiteralPath $noticePath -Algorithm SHA256).Hash -ne $entry.sha256) { throw "License override checksum mismatch for $key" }
        if (Test-Path -LiteralPath $vcsPath -PathType Leaf) {
            $vcs = Get-Content -LiteralPath $vcsPath -Raw | ConvertFrom-Json
            if ($vcs.git.sha1 -eq $entry.vcs) { $override = $entry }
        }
        if (-not $override) { Write-Warning "Upstream revision does not match license override for $key; review required." }
    }
    $licenseInfo = if ($files.Count) { "files: licenses/$safeName/" } elseif ($override) { "verified upstream file: licenses/$safeName/" } else { 'license file not present in downloaded crate; review upstream' }
    if (-not $files.Count -and -not $override) { $missingFiles++ }
    $index.Add(('- {0} {1}: {2}; {3}' -f $package.name, $package.version, $declared, $licenseInfo))
    if ($package.repository) { $index.Add(('  Source: {0}' -f $package.repository)) }
    if ($override) {
        $index.Add(('  License source: {0}; revision: {1}; SHA-256: {2}' -f $override.source, $override.vcs, $override.sha256))
        $packageDir = Join-Path $destination "licenses/$safeName"
        New-Item -ItemType Directory -Path $packageDir -Force | Out-Null
        Copy-Item -LiteralPath $noticePath -Destination (Join-Path $packageDir (Split-Path -Leaf $noticePath))
    }
    if ($files.Count) {
        $packageDir = Join-Path $destination "licenses/$safeName"
        New-Item -ItemType Directory -Path $packageDir -Force | Out-Null
        foreach ($file in $files) {
            $relative = [System.IO.Path]::GetRelativePath($root, $file.FullName)
            $target = Join-Path $packageDir $relative
            New-Item -ItemType Directory -Path (Split-Path -Parent $target) -Force | Out-Null
            Copy-Item -LiteralPath $file.FullName -Destination $target
            if ((Get-Item -LiteralPath $target).LastWriteTime.Year -lt 1980) {
                (Get-Item -LiteralPath $target).LastWriteTime = [DateTime]::new(1980, 1, 1)
            }
        }
    }
}
[System.IO.File]::WriteAllLines((Join-Path $destination 'INDEX.md'), [string[]]$index, [System.Text.UTF8Encoding]::new($false))
Write-Output "Collected metadata for $($packages.Count) third-party dependencies; $missingFiles need upstream license-file review."
