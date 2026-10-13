#!/usr/bin/env bash
# The M8 speed gate (Coconut's, with Cherry's per-row rate): `plum --bench` on each exit title,
# best of two runs. Each row runs from power-on to its compat checkpoint (tests/compat.toml)
# with that checkpoint's input script and must end on its pinned frame hash (the core is
# deterministic, so the hash is the same on every machine). Gate, per row, on the better of its
# two runs: p99 <= 16.7 ms (the 99th percentile frame time over frames 61..N) and fps >= the
# row's own frame rate (NTSC 59.92, PAL 49.70). worst and worst60 are reported, not gated.
#
#   scripts/bench-m8.sh ROMS      # ROMS: the folder holding the exit carts (PLUM_ROMS)
#
# It builds the shipped profile first (`--profile dist`: fat LTO, one codegen unit, as
# release.yml does). Never judge speed under `--release`. It reads the carts and writes nothing
# beside them. bash 3.2-safe (macOS's /bin/bash).
set -euo pipefail
roms="${1:?usage: scripts/bench-m8.sh ROMS}"
cd "$(dirname "$0")/.."
cargo build --profile dist -p plum-frontend
plum=target/dist/plum
[ -x "$plum" ] || plum=target/dist/plum.exe

s2="Sonic The Hedgehog 2 (World) (Rev B).md"
# frames | input script ("-" for none) | region ("-" for the header's) | rate | cartridge |
# expected hash | what is on screen at the end (the compat checkpoint)
rows=(
  "900|-|-|59.92|$s2|16dc869245245a6e|Sonic 2: the title (sonic2 title)"
  "2000|tests/inputs/sonic2-play.toml|-|59.92|$s2|672c7ccac28750a8|Sonic 2: Emerald Hill played, rings after a hit (sonic2-play rings-again)"
  "1000|-|europe|49.70|$s2|dc3d9097fabfc934|Sonic 2 as a PAL console: the title (sonic2-pal title)"
  "1200|tests/inputs/sor2-skip-intro.toml|-|59.92|Streets of Rage 2 (USA).md|4453a3d5441f5209|Streets of Rage 2: the title (sor2 title)"
  "1400|tests/inputs/gunstar-skip-intro.toml|-|59.92|Gunstar Heroes (USA).md|57e482e17efabddd|Gunstar Heroes: the title (gunstar title)"
  "7580|tests/inputs/ps4-save.toml|-|59.92|Phantasy Star IV (USA).md|f2a2af0ae9c4673b|Phantasy Star IV: a new game saved in Piata (ps4-save file-saved)"
  "3912|tests/inputs/ssf2-six.toml|-|59.92|Super Street Fighter II (USA).md|cd4a273cc74cac41|Super Street Fighter II: a fight, Z's heavy punch (ssf2 z-punch)"
  "3000|-|-|59.92|NBA Jam - Tournament Edition (World).md|48fff4fb13f3e664|NBA Jam TE: the attract game (nba-jam-te attract)"
  "1499|-|-|59.92|Vectorman (USA, Europe).md|67b5d27ba350b797|Vectorman: the title (vectorman title)"
)

fail=0
for row in "${rows[@]}"; do
  IFS='|' read -r frames input region rate cart want what <<<"$row"
  args=(--bench "$frames")
  [ "$input" = "-" ] || args+=(--input "$input")
  [ "$region" = "-" ] || args+=(--region "$region")
  best_p99=""
  best_fps=""
  for run in 1 2; do
    line=$("$plum" "${args[@]}" "$roms/$cart")
    echo "run $run: $line"
    got=${line##*hash=}
    if [ "$got" != "$want" ]; then
      echo "  HASH MISMATCH ($what): got $got, want $want"
      fail=1
    fi
    p99=$(sed -n 's/.* p99=\([0-9.]*\)ms.*/\1/p' <<<"$line")
    fps=$(sed -n 's/.* fps=\([0-9.]*\) .*/\1/p' <<<"$line")
    if [ -z "$best_p99" ] || awk -v a="$p99" -v b="$best_p99" 'BEGIN { exit !(a < b) }'; then
      best_p99=$p99
      best_fps=$fps
    fi
  done
  if awk -v p="$best_p99" -v f="$best_fps" -v r="$rate" 'BEGIN { exit !(p <= 16.7 && f >= r) }'; then
    echo "  PASS  $what: p99 ${best_p99}ms, ${best_fps} fps"
  else
    echo "  FAIL  $what: p99 ${best_p99}ms, ${best_fps} fps (gate: p99 <= 16.7ms, fps >= $rate)"
    fail=1
  fi
done
exit $fail
