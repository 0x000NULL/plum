#!/bin/sh
# tools/sst.sh FILE [SHOW] [AE] [TX]: one SST file (ALL = every file), details of the first SHOW failures
cd "$(dirname "$0")/../plum-test"
export PLUM_TESTS_DIR=tools/tests PLUM_SST_SHOW=${2:-3} PLUM_SST_TX=$4
[ "$1" != ALL ] && export PLUM_SST_ONLY=$1
[ -n "$3" ] && export PLUM_SST_AE=$3
cargo test -q --release --test singlestep -- --nocapture 2>&1 | grep -v '^warning\|^ *|\|^ *-->\|^ *=\|^\.\.\.\|^$\|push16\|method in this'
