# Sources

Plum is written from documentation, hardware descriptions and test data only. It never copies
emulator source, and it never uses a Sega BIOS or boot ROM: TMSS is not emulated as a boot ROM
(the register at $A14000 is accepted), and no frontend or test ever asks the player for a BIOS
file.

Most of the code is written by an AI coding agent. The lists below are the rules it worked
under: what it could open and what it could not. They cover what was read while the code was
written. What a model saw in training can't be checked the same way.

This file records every source Plum uses, every third-party crate and tool and its licence, and
every known exposure to emulator source.

## Off-limits

No source, no commit diffs, no issue threads that quote code, for:
- Genesis Plus GX, BlastEm, Exodus, Gens and Kega, PicoDrive, MAME's megadriv, ares, Mednafen,
  clownmdemu, or any other Genesis emulator;
- Musashi, FAME, Cyclone, Moira, or any other 68000 core (MAME's included);
- Nuked-OPN2, ymfm, or any other YM2612 emulator.

When a search result lands inside one of those repositories (a test ROM vendored there, say), the
file is not opened; the test ROM is fetched from its own repository instead.

## Allowed sources

| Source | Used for |
|---|---|
| Motorola *M68000 Programmer's Reference Manual* and *M68000 User's Manual* | the 68000 (M1): every instruction's operation and flags, the addressing modes and their legal combinations (PRM table 2-4), exception processing and the stack frames (group 0 and groups 1/2), the instruction timing tables (bus cycles per instruction and per effective address) |
| SingleStepTests/m68000 (MIT; pinned 64b2531, `scripts/sst-pin.txt`): the `v1/*.json.bin` test files, the README and `decode.py` (the file format) | the 68000's expected results, clock counts and bus transactions per instruction (M1). Generated data: per its README, recorded from MAME's microcoded 68000 core. Plum reads the test data only, never that core's code. Where the manuals are silent (the address-error frame's stacked PC and status word, the partial register and flag updates an address error leaves behind, the order of the bus cycles, DIVS/DIVU/CHK clock counts), Plum's behaviour was fitted to this data; each fitted rule is commented where it is implemented (`plum-core/src/cpu/m68k/exec.rs`, `mod.rs`) |
| SingleStepTests/z80 (MIT; pinned ebe1875, `scripts/z80-sst-pin.txt`) and zexdoc/zexall (Frank D. Cringle, GPL-2.0; agn453/ZEXALL at 8f71d41, SHA-256 pinned in `scripts/fetch-tests.*`) | the Z80's gate, as in Cherry. The zex programs are test data run by the harness, fetched, never committed or linked |
| Sega *Genesis Software Manual* and *Genesis Technical Overview* | the memory map, the ROM header (system name, titles, region field, backup RAM declaration, checksum), the I/O registers (version register, pad ports), the Z80 bus request and reset registers, TMSS (M0) |
| Charles MacDonald, *Sega Genesis VDP documentation* | the VDP (M0, M2): ports, the command latch and access codes, VRAM/CRAM/VSRAM, the registers, the status register; the name tables and cell format, scrolling (full/cell/line H-scroll, full/2-cell V-scroll), the window, the sprite table, link list, per-line limits and masking, priorities, shadow/highlight and its operator colours, interlace mode 2's 8x16 cells; DMA (68000 transfer, fill, copy; the per-line transfer rates); the H-interrupt counter; the HV counter's ranges and jumps; the Z80's memory map and bank register |
| Nemesis, *VDP FIFO Testing* ROM ("VDP Port Access Test ROM", 11-12-19; no licence stated), from its author's site (`nemesis.exodusemulator.com/MegaDrive/Tests/VDPFIFOTesting/`, SHA-256 pinned in `scripts/fetch-tests.*`), and his "VDP Internals" thread on SpritesMind (hardware findings: the 4-entry FIFO, the read buffer, the pending read, DMA fill ordering) | M7: the VDP's port behaviour. The ROM is test data: fetched, never committed. Its expected values are read from its own record tables (`plum-test/tests/vdp_fifo.rs`); where a test's intent was unclear, its code was disassembled with Plum's own disassembler (`cpu/m68k/disasm.rs`). The test ROM's source was never published and was not used |
| r57shell, *vdp_tests.bin* (FLEMTEAM 2013; no licence stated), from his site (`elektropage.ru/r57shell/vdp_tests.bin`, SHA-256 pinned in `scripts/fetch-tests.*`), and his SpritesMind thread t=1585 | M7: the frame width's latch point, register 0 bit 0. Screen-only test data: fetched, never committed |

## Third-party crates

| Crate | Licence | Where |
|---|---|---|
| serde, bincode | MIT / Apache-2.0 | plum-core (feature `savestate` only) |
| anyhow, clap, png, toml, xxhash-rust | MIT / Apache-2.0 (xxhash-rust: BSL-1.0) | plum-test, plum-frontend |
| zip (deflate via flate2 / zlib-rs) | MIT | plum-test (carts inside .zip) |
| sha1_smol | BSD-3-Clause | plum-test (dev: the test-ROM MANIFEST) |

## Tools

| Tool | Licence | Used for |
|---|---|---|
| vasm 2.0f (Volker Barthelmann, Frank Wille; m68k CPU module, Motorola syntax), the source release `vasm.tar.gz` SHA-256 pinned in `scripts/rom-toolchain-pin.txt`, built locally into `$PLUM_TESTS_DIR/vasm` | free for non-commercial use, redistribution unmodified ("vasm is copyright in 2002-2026 by Volker Barthelmann. This archive may be redistributed without modifications and used for non-commercial purposes.") | assembling Plum's own test ROMs (`tests/roms/`, MIT) only. Nothing of vasm is in the ROMs or in Plum; the built ROMs are committed in `tests/roms/bin` |
| Pillow (Python) | MIT-CMU | `scripts/make-hello-tiles.py` reads the branding sprite PNG |

## Plum's own data

- `tests/roms/hello`: the 8x8 glyphs are Fig's hello font (Fruit Basket, MIT, our own art); the
  plum is the branding sprite (`docs/branding`), both drawn at 2x.

- The 68000 (`plum-core/src/cpu/m68k/`): Motorola's *M68000 Programmer's Reference Manual* and
  *M68000 User's Manual*, fitted to SingleStepTests/m68000 (state, clocks, bus transactions).
- The OPN FM core (`plum-core/src/opn/`, M4, 381062c), written for Plum and copied by Durian:
  the YM2612 and YM2608 (OPNA) application manuals (the registers, the detune table, the LFO
  rates and AM/PM depths, the SSG-EG shapes, key scaling, the F-number formula); published die
  analyses of Yamaha's OPL/OPN family (log-sine and exponent tables, generated by
  `scripts/make-opn-tables.py` from their formulas; the envelope counter, its increment
  patterns and 10-bit attenuation; 14-bit operator output; modulation by the output shifted
  right once). No YM2612 emulator's source (Nuked-OPN2, ymfm, MAME's fm.cpp, Genesis Plus GX's
  ym2612.c and the rest were never opened).
- The YM2612 around it (`ym2612.rs`): the same manuals for the timers, 27h, the DAC; the
  Model 1 output's ladder effect from Plutiedev / SpritesMind hardware measurements.

## Copied from sibling fruits

| What | From | Notes |
|---|---|---|
| The workspace layout, the harness (`plum-test`'s library and CLI shape, input scripts, frame hash, PNG writer), `fetch-tests` / `build-test-roms` scripts, CI | Fig (0x000NULL/fig), Pear (0x000NULL/pear) | our own code, MIT |
| The Z80: `plum-core/src/cpu/z80/` (mod.rs, ops.rs, tests.rs) | Cherry, `cherry-core/src/cpu/z80/` at commit f0dc448 (0x000NULL/cherry; verified there: SST 1,604,000 cases, zexdoc and zexall), copied 2026-10-12 | kept as is (only the test file's comment paths changed). Cherry's sources for it: Zilog's *Z80 CPU User Manual* (UM0080), Sean Young's *The Undocumented Z80 Documented* v0.91, SingleStepTests/z80. Later fixes are copied from Cherry the same way |
| The Z80's harness: `plum-test/tests/z80_singlestep.rs`, `z80_zex.rs`, `plum-test/src/cpm.rs`; the z80/zex parts of `scripts/fetch-tests.*` | Cherry at f0dc448 (`cherry-test/tests/singlestep.rs`, `zex.rs`, `src/cpm.rs`, `scripts/fetch-tests.*`) | renamed to Plum's crates and env vars |

## Exposures

- 2026-10-12 (M7): a web search for Genesis VDP test ROMs returned summaries of BlastEm commit
  messages (retrodev.com) about the VDP FIFO test ROM's pass counts and a DMA start delay. No
  page was opened and no code was seen; later searches block those domains. Plum's DMA and FIFO
  timing is taken from the test ROM's expected values and the allowed write-ups, not from those
  messages.
