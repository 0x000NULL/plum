# Contributing to Plum

Plum is a cycle-accurate Genesis / Mega Drive emulator in Rust, Fruit Basket No. 11. It's written
from scratch. The other fruits share its layout. Fig and Pear were the templates for the workspace,
the test harness and CI. The same goes for the docs, releases and the FFI. Cherry (Master System /
Game Gear) supplies the Z80. `docs/COMPAT.md` lists every test ROM and title with its result.
`docs/SOURCES.md` records the sources, crates, tools and exposures.

## Ground rules

- Plum is written from these sources only:
  - the Motorola 68000 manuals
  - Sega's Genesis manuals
  - Charles MacDonald's VDP document
  - Plutiedev / SpritesMind hardware write-ups
  - the YM2612 manual and published hardware research
  - the SN76489 datasheet
  - test-ROM sources
  - the 68000 SingleStepTests data
- These are off-limits. That means no source and no diffs:
  - Genesis Plus GX, BlastEm, Exodus, Gens/Kega, PicoDrive
  - MAME (megadriv and its 68000), ares, Mednafen, clownmdemu
  - Musashi/FAME/Cyclone/Moira or any other 68000 core
  - Nuked-OPN2, ymfm or any other YM2612 emulator

  I can't accept a contribution that's derived from one of them.
- There's no BIOS and there won't be one. TMSS's register is accepted, but it's never run as a
  boot ROM.
- Carts only: `.md`, `.gen` and `.smd`, also inside a `.zip`. Interleaved images are
  de-interleaved on load. `.bin` is not claimed (other fruits own it). The region comes from the header, with an
  override.
- Out of scope for v1.0: Sega CD, 32X, SVP, the Power Base Converter. The J-Cart, lock-on and Team
  Player / 4-Way Play come after v1.0.
- The CPUs are shared by copy. `plum-core/src/cpu/m68k/` is self-contained, because Durian
  copies it. It has no `crate::` uses, only the `Bus` trait. The Z80 is copied from Cherry's
  `cpu/z80` and recorded in `docs/SOURCES.md`. The YM2612's OPN FM core is its own self-contained
  module. It covers operators, envelopes with SSG-EG, LFO, detune and the 8 algorithms. It sits
  behind a small register-write/clock/output interface. The DAC, CSM/ch3 wiring, timers/busy and
  the Model 1 output stay outside it.
- No per-game hacks without a documented justification in `docs/COMPAT.md`.
- A milestone is done only when its gate passes headless through `cargo test`. Don't weaken, skip
  or special-case a test.
- Review a contact sheet of the PNGs before you pin a golden.
- Carts are never committed. `PLUM_TESTS_DIR` holds the test data (`scripts/fetch-tests.*`).
  `PLUM_ROMS` points at your own copies of the titles in `docs/COMPAT.md`. Their sha1s go in a
  `MANIFEST` beside them. Plum only reads them and never writes next to them. Tests that need them
  are skipped when the variable isn't set.
- Read `docs/branding/README.txt` before you touch any UI, README, icon, window title or about
  screen. In short:
  - Paper/Ink/Seed chrome
  - the 16x16 plum sprite at whole-number scales only (never smoothed)
  - the Archivo ExtraBold wordmark
  - Silkscreen at multiples of 8 px over a game
  - the mark only where no game is

  The names and marks are not MIT-licensed (see `NOTICE`).
- Mobile is the long-term target. iOS doesn't allow a JIT, so the interpreter is the engine there.
  Keep the 68000 decode table-driven (`decode.rs`, built at compile time). Keep the VDP and bus
  allocation-free. The speed gate on an Apple A18 Pro: 68000 + Z80 + VDP + YM2612 in 16.7 ms p99.
- Commits are signed. A change that causes a regression doesn't go in.

## Layout

```
plum-core/     no deps by default (feature `savestate`)
  cpu/m68k/    the 68000, self-contained: mod.rs (state, Bus trait, prefetch queue IR/IRC with pc =
               the next prefetch address, exceptions incl. the group 0 frame), decode.rs (the
               65536-entry Op table, const-built, illegal modes decoded), exec.rs (effective
               addresses, flags, every instruction's bus cycles in order), disasm.rs (Motorola
               syntax from the PRM's operand fields: `disasm_at`).
               The Bus counts its own clock: 4 per access plus waits, `idle(n)` for internal
               clocks. Address-error behaviour fitted to the SST data: `fault_adj` (the stacked PC
               relative to pc at the fault) is set per access path
  cart.rs      images (.md/.gen raw, .smd de-interleave by its $AA $BB header), the header ($100:
               titles, region old/new style, backup RAM "RA"), Region / Regions::preferred
  system.rs    System: the 68000's memory map (ROM, backup RAM and the $A130F1 mapper, Sega's
               bank mapper $A130F3-FF, the cart EEPROM, Z80 window, YM2612, PSG, I/O,
               BUSREQ/RESET, TMSS, VDP, RAM), the master clock (68000 = /7, Z80 = /15, 3420 per
               line, 262/313 lines), the 68000's open bus, the HV counter and its latch, pads
               (3- and 6-button, TH counter), the Z80's bus (bank register, its window)
  vdp.rs       the VDP: ports, command latch, the 4-entry write FIFO emptied in the access slots
               (`run(clock)`; 18/16 a line active, 205/167 blank; stale FIFO bits in CRAM/VSRAM
               reads), VRAM/CRAM/VSRAM, registers, status (FIFO, DMA busy, open-bus bits), DMA
               (bus, fill, copy) paced by the slots, H/V interrupts, per-scanline renderer
               (planes, window, sprites, priority, shadow/highlight, interlace mode 2; the
               frame's width latched on the line before line 0; register 0 bit 0 blanks)
  opn/         the OPN FM core, self-contained (Durian copies it): mod.rs (operators, envelopes
               with SSG-EG, LFO, detune, 8 algorithms), tables.rs (scripts/make-opn-tables.py)
  ym2612.rs    the YM2612 around it: register parts, timers A/B, status, ch3/CSM, the DAC, the
               Model 1 ladder
  psg.rs       the SN76489 (Sega's noise LFSR); eeprom.rs the 24Cxx I2C EEPROM (spec by serial)
  lib.rs       Genesis { cpu, z80, sys, frame }: new(cart, region), reset, run_frame (line by
               line), display_size/display_rgba, set_buttons, set_six_button, save_state/
               load_state (feature savestate; a load keeps ROM and backup RAM), sram/load_sram/
               take_sram_dirty, drain_audio (resampled, 44.1 kHz default; set_audio_rate)
plum-test/     lib: tests_dir, roms_dir, read_image (.md .gen .smd, .zip), load_cart, open(_in),
               run, frame_hash (xxh3 of w, h, RGBA), write_png, boot_line, InputScript (UP DOWN
               LEFT RIGHT B C A START Z Y X MODE; `pad = 2`; every/until), run_with_input(_from),
               own_roms, power_cycle (keeps backup RAM); bin plum-test (--boot --frames --png
               --input --shots --ram --expect --region --reboot-at --vdp --cpu --disasm ADDR:N
               --wav; exit 0 pass / 1 check failed / 2 error); tests: singlestep.rs (the 68000
               SST: state, clocks and bus transactions; PLUM_SST_FULL / _ONLY / _SHOW / _AE /
               _TX), z80_singlestep.rs, z80_zex.rs, own_roms.rs (MANIFEST current; hello's main
               loop; framed_roms_pass), golden.rs (tests/golden.toml), compat.rs
               (tests/compat.toml: sha1, vectors, frame length, reboot_at, shots;
               PLUM_COMPAT_ONLY / _RECORD), states.rs, vdp_fifo.rs (Nemesis' VDP FIFO Testing ROM
               from $PLUM_TESTS_DIR/md: its result records, a FAILING ratchet; PLUM_FIFO_SHOW /
               _LIST), r57_vdp.rs (r57shell's vdp_tests.bin: 7 pinned shots; PLUM_R57_RECORD)
plum-frontend/ bin `plum`: the windowed player (on basket-ui/basket-app/basket-build v0.6.0:
               library, pause panel, states, rewind, settings; the Controls pad drawing is
               assets/drawings/controller-controls.svg); --headless (--frames, --dump, --input,
               --region) and --bench N (--input, --region; the speed gate's line)
plum-ffi/      rlib for the iOS and Android apps: fb_plum_*, CORE-ABI v1.3 (docs/ffi-v1.3.md;
               the hello.md golden 01aa248b2266abdd in tests/abi.rs)
tests/roms/    Plum's own test ROMs (MIT, vasm): hello/ (hello.s, tiles.inc generated by
               scripts/make-hello-tiles.py); common/ (plum.inc: the shared frame, result block
               at $FF0000, CHECK/PRINT; font.inc from scripts/make-test-font.py); vdp_ports,
               vdp_dma, vdp_int, vdp_planes, vdp_sprites, vdp_shadow; built into bin/ with
               MANIFEST, both committed. New framed ROMs go in own_roms.rs's FRAMED list
tests/inputs/  input scripts for golden.toml / compat.toml
scripts/       fetch-tests.ps1 / .sh (SST pinned in sst-pin.txt; the community test ROMs from their
               authors' sites, SHA-256 pinned, into $PLUM_TESTS_DIR/md), build-test-roms.ps1 (vasm
               pinned in rom-toolchain-pin.txt, built into $PLUM_TESTS_DIR/vasm; patches the
               header checksum; writes MANIFEST), sst.sh (one SST file with details:
               `sh scripts/sst.sh ADD.w 3 [AE 0|1] [TX 1]`, `ALL` for every file),
               site-data.py (the site's nightly zip, NIGHTLY and compat.txt; STATUS and SERIAL
               per compat.toml title; `--self-test`), make-opn-tables.py, bench-m8.sh (the A18
               speed gate: each exit title to its compat checkpoint on its pinned hash, best of
               two, dist; bash 3.2-safe; `scripts/bench-m8.sh ROMS`)
.github/       ci.yml (tests on every push and pull request); release.yml (tests, then four
               player packages; a tag publishes, a manual run uploads artifacts only)
```

## Commands

```powershell
pwsh -File scripts/fetch-tests.ps1                   # SST, zex, community ROMs into tools/tests
pwsh -File scripts/build-test-roms.ps1               # after editing tests/roms (needs gcc + make)
$env:PLUM_TESTS_DIR = "$PWD\tools\tests"
cargo test --workspace
$env:PLUM_SST_FULL = "1"; cargo test --release -p plum-test --test singlestep -- --nocapture
cargo run --release -p plum-test -- <cart> --frames 60 --png out.png
cargo run --release -p plum-frontend -- --headless --frames 60 --dump out.png <cart>
bash scripts/bench-m8.sh "$PLUM_ROMS"                 # the speed gate (dist build)
```

On Linux and macOS, `sh scripts/fetch-tests.sh tools/tests` does what `fetch-tests.ps1` does.
`PLUM_TESTS_REQUIRED=1` turns the "PLUM_TESTS_DIR unset" skip into a failure (CI sets it). Linux
builds need the ALSA and udev headers (`libasound2-dev libudev-dev`).

## Shared docs

The fruit-basket repository's `docs/` cover re-pins, releases and launcher flags. Those are
ECOSYSTEM, LAUNCHER-CONTRACT, RELEASING and DEPS. CORE-ABI is defined in the fruit-basket-ios
repository's `docs/CORE-ABI.md`. Fig's v1.3 mapping is in the fig repository's `docs/ffi-v1.3.md`.

## CI

`.github/workflows/ci.yml` runs on GitHub-hosted runners on every push and pull request. It:

- fetches the test data (cached between runs)
- runs `cargo test --workspace` with `PLUM_TESTS_REQUIRED=1`
- builds plum-ffi for aarch64-apple-ios(-sim) and checks it for aarch64-linux-android

It does not build tests/roms. The ROMs are committed, and `own_roms_are_current` checks
bin/MANIFEST. `release.yml` runs the tests, then builds the four player packages. Only a `v*` tag
publishes a release.
