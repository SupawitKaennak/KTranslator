Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$script = Join-Path (Split-Path -Parent $PSScriptRoot) 'scripts/next-beta-version.ps1'

function Expect-Version([string[]]$Tags, [string]$Expected) {
    $actual = & $script -Tags $Tags
    if ($actual -ne $Expected) { throw "Expected $Expected but got $actual" }
}

Expect-Version @() '0.1.0-beta'
Expect-Version @('v0.0.9-beta') '0.1.0-beta'
Expect-Version @('v0.1.0-beta') '0.1.1-beta'
Expect-Version @('v0.2.9-beta') '0.2.10-beta'
Expect-Version @('v0.2.9-beta', 'v0.2.10-beta', 'v0.1.99-beta') '0.2.11-beta'
Expect-Version @('v0.1.0', 'v1.0.0-rc', 'v0.1.999-beta.1', 'release-v9.0.0-beta') '0.1.0-beta'
Expect-Version @('v0.2.9-beta', 'v1.0.0-beta') '1.0.1-beta'

$rejected = $false
try { & $script -Tags @('v0.1.65535-beta') } catch { $rejected = $true }
if (-not $rejected) { throw 'Version overflow was not rejected' }
Write-Output 'Beta version checks passed.'
