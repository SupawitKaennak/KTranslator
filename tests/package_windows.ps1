Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$targetRoot = (Resolve-Path -LiteralPath (Join-Path $repoRoot 'target')).Path
$testRoot = Join-Path $targetRoot ('.package-test-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testRoot | Out-Null
$testRoot = (Resolve-Path -LiteralPath $testRoot).Path
if (-not $testRoot.StartsWith($targetRoot.TrimEnd('\') + '\', [System.StringComparison]::OrdinalIgnoreCase)) {
    throw 'Test directory is outside target'
}

try {
    $source = Join-Path $testRoot 'source'
    $output = Join-Path $testRoot 'output'
    New-Item -ItemType Directory -Path $source | Out-Null
    $binary = [byte[]]::new(128)
    $binary[0] = 0x4d; $binary[1] = 0x5a
    foreach ($name in @('ktranslator.exe', 'DirectML.dll', 'onnxruntime_providers_shared.dll', 'unrelated.dll')) {
        [System.IO.File]::WriteAllBytes((Join-Path $source $name), $binary)
    }
    [System.IO.File]::WriteAllText((Join-Path $source 'settings.json'), 'private configuration')
    [System.IO.File]::WriteAllText((Join-Path $source 'translation-history.jsonl'), 'private history')
    [System.IO.File]::WriteAllText((Join-Path $source 'debug.log'), 'private log')
    New-Item -ItemType Directory -Path (Join-Path $source 'models') | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $source 'models/private.onnx'), 'private model')

    $script = Join-Path $repoRoot 'scripts/package-windows.ps1'
    & $script -SkipBuild -SourceDirectory $source -OutputDirectory $output -Version 'test'
    $archive = Join-Path $output 'KTranslator-test-win-x64.zip'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $names = @($zip.Entries | ForEach-Object FullName)
        foreach ($name in @('ktranslator.exe', 'DirectML.dll', 'onnxruntime_providers_shared.dll', 'README.md', 'LICENSE', 'SHA256SUMS.txt', 'docs/release-readiness.md', 'third-party/INDEX.md', 'assets/fonts/NotoSansJP-Regular.otf', 'assets/fonts/NotoSansThai.ttf', 'assets/fonts/OFL.txt', 'assets/fonts/NOTICE.txt')) {
            if ("KTranslator/$name" -notin $names) { throw "Missing archive entry: $name" }
        }
        foreach ($entry in $names) {
            if ($entry -match '(?i)^KTranslator/(settings\.json|translation-history\.jsonl|debug\.log|unrelated\.dll|models/)') { throw "Unexpected archive entry: $entry" }
        }
        $reader = [System.IO.StreamReader]::new($zip.GetEntry('KTranslator/SHA256SUMS.txt').Open())
        try { $hashManifest = $reader.ReadToEnd() } finally { $reader.Dispose() }
        if ($hashManifest -notmatch 'assets/fonts/NotoSansJP-Regular\.otf') { throw 'Font is missing from checksum manifest' }
    } finally { $zip.Dispose() }

    $before = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    $rejected = $false
    try { & $script -SkipBuild -SourceDirectory $source -OutputDirectory $output -Version 'test' } catch { $rejected = $true }
    if (-not $rejected -or (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $before) {
        throw 'Existing archive was not preserved'
    }

    [System.IO.File]::WriteAllText((Join-Path $source 'DirectML.dll'), 'not a valid DLL')
    $rejected = $false
    try { & $script -SkipBuild -SourceDirectory $source -OutputDirectory $output -Version 'invalid' } catch { $rejected = $true }
    if (-not $rejected -or (Test-Path -LiteralPath (Join-Path $output 'KTranslator-invalid-win-x64.zip'))) {
        throw 'Invalid runtime was not rejected'
    }
    if (@(Get-ChildItem -LiteralPath $output -Force | Where-Object Name -Like '.ktran-*').Count -ne 0) {
        throw 'Temporary package files were not removed'
    }
    Write-Output 'Packaging checks passed.'
} finally {
    if (Test-Path -LiteralPath $testRoot) { Remove-Item -LiteralPath $testRoot -Recurse -Force }
}
