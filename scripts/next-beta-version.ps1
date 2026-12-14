[CmdletBinding()]
param(
    [AllowEmptyCollection()][string[]]$Tags,
    [string]$InitialVersion = '0.1.0-beta'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not $PSBoundParameters.ContainsKey('Tags')) {
    $Tags = @(& git tag --list 'v*-beta')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot list existing Git tags' }
}
if ($InitialVersion -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-beta$') {
    throw 'Initial version must have the form 0.1.0-beta'
}
$initialParts = @([uint16]$Matches[1], [uint16]$Matches[2], [uint16]$Matches[3])
$initial = [version]::new($initialParts[0], $initialParts[1], $initialParts[2])
$latest = $null
foreach ($tag in $Tags) {
    if ($tag -notmatch '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-beta$') { continue }
    try {
        $candidate = [version]::new([uint16]$Matches[1], [uint16]$Matches[2], [uint16]$Matches[3])
    } catch { throw "Beta tag has a version component outside the Windows version range: $tag" }
    if ($null -eq $latest -or $candidate.CompareTo($latest) -gt 0) { $latest = $candidate }
}
if ($null -eq $latest -or $latest.CompareTo($initial) -lt 0) {
    Write-Output ('{0}.{1}.{2}-beta' -f $initialParts[0], $initialParts[1], $initialParts[2])
} else {
    if ($latest.Build -eq 65535) { throw 'Patch version reached 65535; update the versioning policy before releasing.' }
    Write-Output ('{0}.{1}.{2}-beta' -f $latest.Major, $latest.Minor, ($latest.Build + 1))
}
