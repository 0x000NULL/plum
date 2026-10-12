<#
.SYNOPSIS
  Fetch the public test data into tools/tests (gitignored). Same pins as scripts/fetch-tests.sh
  (which CI runs).

  - SingleStepTests/m68000 (MIT) at scripts/sst-pin.txt -> $PLUM_TESTS_DIR/m68000 (132 MB)

.PARAMETER TestsDir
  Defaults to $env:PLUM_TESTS_DIR, else <repo>/tools/tests.
#>
[CmdletBinding()]
param(
    [string]$TestsDir
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
if (-not $TestsDir) {
    $TestsDir = if ($env:PLUM_TESTS_DIR) { $env:PLUM_TESTS_DIR } else { Join-Path $root 'tools/tests' }
}
if (-not [System.IO.Path]::IsPathRooted($TestsDir)) { $TestsDir = Join-Path $root $TestsDir }
New-Item -ItemType Directory -Force $TestsDir | Out-Null
$TestsDir = (Resolve-Path $TestsDir).Path

$sst = (Get-Content (Join-Path $root 'scripts/sst-pin.txt') -TotalCount 1).Trim()
$sstDir = Join-Path $TestsDir 'm68000'
if (-not (Test-Path (Join-Path $sstDir '.git'))) {
    git init -q $sstDir
    git -C $sstDir remote add origin https://github.com/SingleStepTests/m68000.git
}
if ((git -C $sstDir rev-parse -q --verify HEAD 2>$null) -ne $sst) {
    git -C $sstDir fetch -q --depth 1 origin $sst
    git -C $sstDir checkout -q --detach FETCH_HEAD
    Write-Host "m68000 SST: $sst"
} else {
    Write-Host 'm68000 SST: cached'
}

Write-Host ""
Write-Host "done. set:  `$env:PLUM_TESTS_DIR = `"$TestsDir`""
