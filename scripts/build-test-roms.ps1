<#
.SYNOPSIS
  Build Plum's own test ROMs (tests/roms, MIT) into tests/roms/bin, and write its MANIFEST. Run
  it after any change under tests/roms and commit the result. scripts/build-test-roms.sh is the
  Linux twin, with the same pin (scripts/rom-toolchain-pin.txt).

  The assembler is vasm 2.0f (m68k, Motorola syntax), built from its source release and cached in
  $PLUM_TESTS_DIR/vasm. vasm's licence allows non-commercial use; it is used only to build the
  ROMs, which are Plum's own (docs/CLEAN-ROOM.md). Needs gcc and make (or mingw32-make) on PATH.
  The upstream tarball is not versioned: if its checksum changes, check the new release and
  update the pin.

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
    $TestsDir = if ($env:PLUM_TESTS_DIR) { $env:PLUM_TESTS_DIR } else { Join-Path $root 'tools\tests' }
}
if (-not [System.IO.Path]::IsPathRooted($TestsDir)) { $TestsDir = Join-Path $root $TestsDir }
New-Item -ItemType Directory -Force $TestsDir | Out-Null
$TestsDir = (Resolve-Path $TestsDir).Path

$name, $sha, $version, $url = (Get-Content (Join-Path $root 'scripts\rom-toolchain-pin.txt') -TotalCount 1) -split ' '
$cache = Join-Path $TestsDir 'vasm'
$vasm = Join-Path $cache 'vasm\vasmm68k_mot.exe'
$pinFile = Join-Path $cache '.plum-pin'
if ((Test-Path $vasm) -and (Test-Path $pinFile) -and ((Get-Content $pinFile -TotalCount 1).Trim() -eq $sha)) {
    Write-Host "vasm $version`: cached"
} else {
    $tgz = Join-Path ([System.IO.Path]::GetTempPath()) "plum-vasm-$PID.tar.gz"
    Invoke-WebRequest -Uri $url -OutFile $tgz -UseBasicParsing
    $got = (Get-FileHash $tgz -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($got -ne $sha) { Remove-Item $tgz; throw "vasm: checksum mismatch ($got): upstream released a new version; check it and update scripts/rom-toolchain-pin.txt" }
    if (Test-Path $cache) { Remove-Item -Recurse -Force $cache }
    New-Item -ItemType Directory -Force $cache | Out-Null
    # Windows' own bsdtar: Git's GNU tar reads C:\... as a remote host
    $tar = if ($IsWindows) { Join-Path $env:SystemRoot 'System32/tar.exe' } else { 'tar' }
    & $tar -xzf $tgz -C $cache
    if ($LASTEXITCODE) { throw 'vasm: could not unpack' }
    Remove-Item $tgz
    $make = if (Get-Command make -ErrorAction SilentlyContinue) { 'make' } else { 'mingw32-make' }
    Push-Location (Join-Path $cache 'vasm')
    try {
        & $make CPU=m68k SYNTAX=mot CC=gcc | Out-Null
        if ($LASTEXITCODE) { throw 'vasm: build failed' }
    } finally { Pop-Location }
    if (-not (Test-Path $vasm)) { $vasm = Join-Path $cache 'vasm\vasmm68k_mot' }
    Set-Content -Path $pinFile -Value $sha -NoNewline
    Write-Host "vasm $version`: built"
}
if (-not (Test-Path $vasm)) { $vasm = Join-Path $cache 'vasm\vasmm68k_mot' }

# Each tests/roms/<name>/<name>.s becomes tests/roms/bin/<name>.md, its header checksum filled in.
$roms = Join-Path $root 'tests\roms'
$bin = Join-Path $roms 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
foreach ($dir in Get-ChildItem $roms -Directory | Where-Object { $_.Name -ne 'bin' }) {
    $src = Join-Path $dir.FullName "$($dir.Name).s"
    if (-not (Test-Path $src)) { continue }
    $out = Join-Path $bin "$($dir.Name).md"
    Push-Location $dir.FullName
    try {
        & $vasm -quiet -Fbin -m68000 -no-opt -o $out "$($dir.Name).s"
        if ($LASTEXITCODE) { throw "$($dir.Name): vasm failed" }
    } finally { Pop-Location }
    $b = [System.IO.File]::ReadAllBytes($out)
    $sum = 0
    for ($i = 0x200; $i -lt $b.Length; $i += 2) {
        $lo = if ($i + 1 -lt $b.Length) { $b[$i + 1] } else { 0 }
        $sum = ($sum + ($b[$i] * 256 + $lo)) -band 0xFFFF
    }
    $b[0x18E] = [byte]($sum -shr 8)
    $b[0x18F] = [byte]($sum -band 0xFF)
    [System.IO.File]::WriteAllBytes($out, $b)
    Write-Host "$($dir.Name).md: $($b.Length) bytes, checksum $('{0:x4}' -f $sum)"
}

# The ROMs are committed in tests/roms/bin, with MANIFEST: the SHA-1 of every source that builds
# them, then of each ROM. own_roms_are_current (plum-test/tests/own_roms.rs) fails when a source
# changes without a rebuild.
function Rel($path) { [System.IO.Path]::GetRelativePath($roms, $path) -replace '\\', '/' }
function Line($rel) { "$((Get-FileHash (Join-Path $roms $rel) -Algorithm SHA1).Hash.ToLowerInvariant())  $rel" }
[string[]]$srcs = Get-ChildItem $roms -Recurse -File | ForEach-Object { Rel $_.FullName } |
    Where-Object { -not $_.StartsWith('bin/') }
[Array]::Sort($srcs, [StringComparer]::Ordinal)
[string[]]$mds = Get-ChildItem $bin -Filter *.md | ForEach-Object { Rel $_.FullName }
[Array]::Sort($mds, [StringComparer]::Ordinal)
$lines = @($srcs | ForEach-Object { Line $_ }) + @($mds | ForEach-Object { Line $_ })
[System.IO.File]::WriteAllText((Join-Path $bin 'MANIFEST'), ($lines -join "`n") + "`n")
Get-Content (Join-Path $bin 'MANIFEST')
