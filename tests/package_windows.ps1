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
    $licenseSources = Get-Content -LiteralPath (Join-Path $repoRoot 'licenses/sources.json') -Raw | ConvertFrom-Json
    foreach ($entry in $licenseSources) {
        $notice = Join-Path $repoRoot $entry.file
        if ((Get-FileHash -LiteralPath $notice -Algorithm SHA256).Hash -ne $entry.sha256) { throw "License source checksum mismatch: $($entry.file)" }
    }
    # Reproduce a Windows checkout, including Git's clean and checkout filters.
    # Hashing only the original worktree misses files normalized during git add.
    $gitSource = Join-Path $testRoot 'license-git-source'
    $gitCheckout = Join-Path $testRoot 'license-git-checkout'
    New-Item -ItemType Directory -Path $gitSource | Out-Null
    Copy-Item -LiteralPath (Join-Path $repoRoot '.gitattributes') -Destination $gitSource
    foreach ($entry in $licenseSources) {
        $destination = Join-Path $gitSource $entry.file
        New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force | Out-Null
        Copy-Item -LiteralPath (Join-Path $repoRoot $entry.file) -Destination $destination
    }
    & git init -q $gitSource
    if ($LASTEXITCODE -ne 0) { throw 'Could not initialize license checkout test repository' }
    & git -C $gitSource -c core.autocrlf=true add --all
    if ($LASTEXITCODE -ne 0) { throw 'Could not add license checkout test files' }
    & git -C $gitSource -c user.name=LicenseTest -c user.email=license-test@invalid -c commit.gpgsign=false commit -q -m 'License checkout test'
    if ($LASTEXITCODE -ne 0) { throw 'Could not commit license checkout test files' }
    New-Item -ItemType Directory -Path $gitCheckout | Out-Null
    & git -C $gitSource -c core.autocrlf=true --work-tree=$gitCheckout checkout -f HEAD -- .
    if ($LASTEXITCODE -ne 0) { throw 'Could not create license test checkout' }
    foreach ($entry in $licenseSources) {
        $notice = Join-Path $gitCheckout $entry.file
        if ((Get-FileHash -LiteralPath $notice -Algorithm SHA256).Hash -ne $entry.sha256) { throw "License checksum changed after Git checkout: $($entry.file)" }
    }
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
        foreach ($name in @('ktranslator.exe', 'DirectML.dll', 'onnxruntime_providers_shared.dll', 'README.md', 'LICENSE', 'SHA256SUMS.txt', 'docs/release-readiness.md', 'docs/third-party-licenses.md', 'third-party/INDEX.md', 'third-party/NATIVE-BINARIES.md', 'licenses/sources.json', 'licenses/crate-overrides.json', 'licenses/native/directml-1.15.4-LICENSE.txt', 'licenses/native/directml-1.15.4-LICENSE-CODE.txt', 'licenses/native/directml-1.15.4-ThirdPartyNotices.txt', 'licenses/native/onnxruntime-1.31.0-LICENSE.txt', 'licenses/native/onnxruntime-1.31.0-ThirdPartyNotices.txt', 'licenses/data/CC-BY-3.0.txt', 'licenses/data/symspell-repository-MIT.txt', 'assets/fonts/NotoSansJP-Regular.otf', 'assets/fonts/NotoSansThai.ttf', 'assets/fonts/OFL.txt', 'assets/fonts/NOTICE.txt')) {
            if ("KTranslator/$name" -notin $names) { throw "Missing archive entry: $name" }
        }
        foreach ($entry in $names) {
            if ($entry -match '(?i)^KTranslator/(settings\.json|translation-history\.jsonl|debug\.log|unrelated\.dll|models/)') { throw "Unexpected archive entry: $entry" }
        }
        if ('KTranslator/licenses/data/wordninja-original-MIT.txt' -notin $names) { throw 'Original Word Ninja notice missing' }
        $reader = [System.IO.StreamReader]::new($zip.GetEntry('KTranslator/SHA256SUMS.txt').Open())
        try { $hashManifest = $reader.ReadToEnd() } finally { $reader.Dispose() }
        if ($hashManifest -notmatch 'assets/fonts/NotoSansJP-Regular\.otf') { throw 'Font is missing from checksum manifest' }
        $reader = [System.IO.StreamReader]::new($zip.GetEntry('KTranslator/third-party/INDEX.md').Open())
        try { $index = $reader.ReadToEnd() } finally { $reader.Dispose() }
        if ($index -notmatch 'egui 0\.31\.1:.*verified upstream file') { throw 'Verified egui license override missing' }
        if ($index -notmatch 'fxhash 0\.2\.1:.*review upstream') { throw 'Unresolved crate must remain flagged for review' }
        $reader = [System.IO.StreamReader]::new($zip.GetEntry('KTranslator/third-party/NATIVE-BINARIES.md').Open())
        try { $nativeInfo = $reader.ReadToEnd() } finally { $reader.Dispose() }
        if ($nativeInfo -notmatch 'DirectML\.dll.*SHA-256' -or $nativeInfo -notmatch 'does not match the audited') { throw 'Unexpected native binary must be identified for review' }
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
