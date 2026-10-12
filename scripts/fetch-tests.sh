#!/bin/sh
# Fetch the public test data into a tests directory (CI; scripts/fetch-tests.ps1 is the Windows
# twin, with the same pins). Needs git.
#   sh scripts/fetch-tests.sh <tests dir>
#
# - SingleStepTests/m68000 (MIT) at scripts/sst-pin.txt into <tests dir>/m68000 (132 MB).
set -eu
DIR="$1"
mkdir -p "$DIR"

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
