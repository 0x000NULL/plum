<#
.SYNOPSIS
  Fetch the public test data into tools/tests (gitignored). Same pins as scripts/fetch-tests.sh
  (which CI runs).

  - SingleStepTests/m68000 (MIT) at scripts/sst-pin.txt -> $PLUM_TESTS_DIR/m68000 (132 MB)
  - SingleStepTests/z80 (MIT) at scripts/z80-sst-pin.txt -> $PLUM_TESTS_DIR/z80 (1.3 GB unpacked)
  - zexdoc.com / zexall.com (Frank D. Cringle, GPL-2.0) from agn453/ZEXALL at a pinned commit,
    SHA-256 checked -> $PLUM_TESTS_DIR/zex
  - Nemesis' VDP FIFO Testing ROM (no licence stated) from its author's site over plain http
    (the certificate has expired), SHA-256 checked -> $PLUM_TESTS_DIR/md/VDPFIFOTesting.zip
  - r57shell's vdp_tests.bin (no licence stated) from his site, SHA-256 checked
    -> $PLUM_TESTS_DIR/md/vdp_tests.bin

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

$z80sst = (Get-Content (Join-Path $root 'scripts/z80-sst-pin.txt') -TotalCount 1).Trim()
$z80Dir = Join-Path $TestsDir 'z80'
if (-not (Test-Path (Join-Path $z80Dir '.git'))) {
    git init -q $z80Dir
    git -C $z80Dir remote add origin https://github.com/SingleStepTests/z80.git
}
if ((git -C $z80Dir rev-parse -q --verify HEAD 2>$null) -ne $z80sst) {
    git -C $z80Dir fetch -q --depth 1 origin $z80sst
    git -C $z80Dir checkout -q --detach FETCH_HEAD
    Write-Host "z80 SST: $z80sst"
} else {
    Write-Host 'z80 SST: cached'
}

$zexCommit = '8f71d418bae69a476a5a0e5c6e122c8801b8d9f4'
$zexDir = Join-Path $TestsDir 'zex'
New-Item -ItemType Directory -Force $zexDir | Out-Null
$zex = @{
    'zexdoc.com' = '34923a7ed82285d3038b2d54bd64899e12173eebb61f9d07b4fc72e78af2ae8f'
    'zexall.com' = '6e2da55147a04f28d303d5da6a1e6b771557ac244653590a0f24a2d39c8537e8'
}
foreach ($name in $zex.Keys) {
    $p = Join-Path $zexDir $name
    if ((Test-Path $p) -and ((Get-FileHash $p -Algorithm SHA256).Hash.ToLowerInvariant() -eq $zex[$name])) {
        Write-Host "${name}: cached"
        continue
    }
    Invoke-WebRequest -Uri "https://raw.githubusercontent.com/agn453/ZEXALL/$zexCommit/$name" -OutFile $p -UseBasicParsing
    $got = (Get-FileHash $p -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($got -ne $zex[$name]) { Remove-Item $p; throw "${name}: checksum mismatch ($got)" }
    Write-Host "${name}: $zexCommit"
}

$mdDir = Join-Path $TestsDir 'md'
New-Item -ItemType Directory -Force $mdDir | Out-Null
$fifo = Join-Path $mdDir 'VDPFIFOTesting.zip'
$fifoSha = 'ed07cebe7681e5c09703a017eb8cd4be2dd9cf124766e7ccd1e9f439596e5c58'
if ((Test-Path $fifo) -and ((Get-FileHash $fifo -Algorithm SHA256).Hash.ToLowerInvariant() -eq $fifoSha)) {
    Write-Host 'VDPFIFOTesting.zip: cached'
} else {
    Invoke-WebRequest -Uri 'http://nemesis.exodusemulator.com/MegaDrive/Tests/VDPFIFOTesting/VDPFIFOTesting.zip' -OutFile $fifo -UseBasicParsing
    $got = (Get-FileHash $fifo -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($got -ne $fifoSha) { Remove-Item $fifo; throw "VDPFIFOTesting.zip: checksum mismatch ($got)" }
    Write-Host 'VDPFIFOTesting.zip: fetched'
}

$r57 = Join-Path $mdDir 'vdp_tests.bin'
$r57Sha = '207cd17db44a2142d97797d4c3f60bcf71a61994cbb8e46ded29b776f7a63f19'
if ((Test-Path $r57) -and ((Get-FileHash $r57 -Algorithm SHA256).Hash.ToLowerInvariant() -eq $r57Sha)) {
    Write-Host 'vdp_tests.bin: cached'
} else {
    Invoke-WebRequest -Uri 'https://elektropage.ru/r57shell/vdp_tests.bin' -OutFile $r57 -UseBasicParsing
    $got = (Get-FileHash $r57 -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($got -ne $r57Sha) { Remove-Item $r57; throw "vdp_tests.bin: checksum mismatch ($got)" }
    Write-Host 'vdp_tests.bin: fetched'
}

Write-Host ""
Write-Host "done. set:  `$env:PLUM_TESTS_DIR = `"$TestsDir`""
