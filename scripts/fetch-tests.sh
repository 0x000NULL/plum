#!/bin/sh
# Fetch the public test data into a tests directory (CI; scripts/fetch-tests.ps1 is the Windows
# twin, with the same pins). Needs git.
#   sh scripts/fetch-tests.sh <tests dir>
#
# - SingleStepTests/m68000 (MIT) at scripts/sst-pin.txt into <tests dir>/m68000 (132 MB).
# - SingleStepTests/z80 (MIT) at scripts/z80-sst-pin.txt into <tests dir>/z80 (1.3 GB unpacked;
#   CI keeps the tests dir in the runner's tool cache, outside the workspace checkout cleans).
# - zexdoc.com and zexall.com (Frank D. Cringle, GPL-2.0) from agn453/ZEXALL at a pinned commit,
#   SHA-256 checked, into <tests dir>/zex.
# - Nemesis' VDP FIFO Testing ROM ("VDP Port Access Test ROM", 11-12-19; no licence stated),
#   from its author's site, SHA-256 checked, into <tests dir>/md/VDPFIFOTesting.zip (M7). Plain
#   http: the site's certificate has expired; the pin is the check.
# - r57shell's vdp_tests.bin (FLEMTEAM 2013; no licence stated), from his site, SHA-256 checked,
#   into <tests dir>/md/vdp_tests.bin (M7).
# The Z80 sets come with the Z80 copied from Cherry (docs/CLEAN-ROOM.md).
set -eu
DIR="$1"
mkdir -p "$DIR"
HERE="$(dirname "$0")"

SST="$(head -n1 "$(dirname "$0")/sst-pin.txt")"
if [ "$(git -C "$DIR/m68000" rev-parse -q --verify HEAD 2>/dev/null)" != "$SST" ]; then
    rm -rf "$DIR/m68000"
    git init -q "$DIR/m68000"
    git -C "$DIR/m68000" remote add origin https://github.com/SingleStepTests/m68000.git
    git -C "$DIR/m68000" fetch -q --depth 1 origin "$SST"
    git -C "$DIR/m68000" checkout -q --detach FETCH_HEAD
    echo "m68000 SST: $SST"
else
    echo "m68000 SST: cached"
fi

Z80_SST="$(head -n1 "$HERE/z80-sst-pin.txt")"
if [ "$(git -C "$DIR/z80" rev-parse -q --verify HEAD 2>/dev/null)" != "$Z80_SST" ]; then
    rm -rf "$DIR/z80"
    git init -q "$DIR/z80"
    git -C "$DIR/z80" remote add origin https://github.com/SingleStepTests/z80.git
    git -C "$DIR/z80" fetch -q --depth 1 origin "$Z80_SST"
    git -C "$DIR/z80" checkout -q --detach FETCH_HEAD
    echo "z80 SST: $Z80_SST"
else
    echo "z80 SST: cached"
fi

ZEX_COMMIT=8f71d418bae69a476a5a0e5c6e122c8801b8d9f4
mkdir -p "$DIR/zex"
for pair in "zexdoc.com 34923a7ed82285d3038b2d54bd64899e12173eebb61f9d07b4fc72e78af2ae8f" \
            "zexall.com 6e2da55147a04f28d303d5da6a1e6b771557ac244653590a0f24a2d39c8537e8"; do
    set -- $pair
    if [ -f "$DIR/zex/$1" ] && echo "$2  $DIR/zex/$1" | sha256sum -c --quiet - 2>/dev/null; then
        echo "$1: cached"
    else
        curl -fsSL --retry 3 -o "$DIR/zex/$1" "https://raw.githubusercontent.com/agn453/ZEXALL/$ZEX_COMMIT/$1"
        echo "$2  $DIR/zex/$1" | sha256sum -c --quiet - || { echo "$1: checksum mismatch" >&2; rm -f "$DIR/zex/$1"; exit 1; }
        echo "$1: $ZEX_COMMIT"
    fi
done

mkdir -p "$DIR/md"
FIFO_SHA=ed07cebe7681e5c09703a017eb8cd4be2dd9cf124766e7ccd1e9f439596e5c58
if [ -f "$DIR/md/VDPFIFOTesting.zip" ] && echo "$FIFO_SHA  $DIR/md/VDPFIFOTesting.zip" | sha256sum -c --quiet - 2>/dev/null; then
    echo "VDPFIFOTesting.zip: cached"
else
    curl -fsSL --retry 3 -o "$DIR/md/VDPFIFOTesting.zip" "http://nemesis.exodusemulator.com/MegaDrive/Tests/VDPFIFOTesting/VDPFIFOTesting.zip"
    echo "$FIFO_SHA  $DIR/md/VDPFIFOTesting.zip" | sha256sum -c --quiet - || { echo "VDPFIFOTesting.zip: checksum mismatch" >&2; rm -f "$DIR/md/VDPFIFOTesting.zip"; exit 1; }
    echo "VDPFIFOTesting.zip: fetched"
fi

R57_SHA=207cd17db44a2142d97797d4c3f60bcf71a61994cbb8e46ded29b776f7a63f19
if [ -f "$DIR/md/vdp_tests.bin" ] && echo "$R57_SHA  $DIR/md/vdp_tests.bin" | sha256sum -c --quiet - 2>/dev/null; then
    echo "vdp_tests.bin: cached"
else
    curl -fsSL --retry 3 -o "$DIR/md/vdp_tests.bin" "https://elektropage.ru/r57shell/vdp_tests.bin"
    echo "$R57_SHA  $DIR/md/vdp_tests.bin" | sha256sum -c --quiet - || { echo "vdp_tests.bin: checksum mismatch" >&2; rm -f "$DIR/md/vdp_tests.bin"; exit 1; }
    echo "vdp_tests.bin: fetched"
fi
