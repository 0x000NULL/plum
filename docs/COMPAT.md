# Compatibility

Every test ROM and title checked, with its result. Each failure states its cause. Goldens live
in `tests/golden.toml` (test ROMs) and `tests/compat.toml` (titles, with xxh3 frame checkpoints);
a golden is pinned only after its PNG has been reviewed.

**Summary (2026-10-12, M2 in progress):** Cherry's Z80, copied (cf478f3), passes in Plum as in
Cherry: SingleStepTests/z80 1,604,000 cases and zexdoc/zexall. The VDP renders per scanline
(planes, window, sprites, priorities, shadow/highlight); hello.md draws its screen; Sonic 2,
Streets of Rage 2, Gunstar Heroes, Phantasy Star IV and Vectorman run their intros (not reviewed
yet).

**Summary (2026-10-12, M1):** the 68000 passes all 317,500 SingleStepTests cases (127 files x
2500), with no exclusions. CI runs 127,000 per push (the first 1000 of each file); the full
317,500 run (`PLUM_SST_FULL=1`) is made at each milestone. Checked: registers, SR, PC, the prefetch queue, memory and the clock count, and
the bus transactions in order (addresses, data, and the internal clocks between them).

**Summary (2026-10-12, M0):** cart loading (`.md`/`.gen` raw, `.smd` interleaved, either inside a
`.zip`), the header (titles, region field old and new style, backup RAM), the region the header
prefers (Americas, then Europe, then Japan) with an override. Plum's `hello.md` boots from its
reset vectors and reaches its main loop. The picture is the VDP backdrop only until M2.

## 68000 SingleStepTests (M1)

`plum-test/tests/singlestep.rs`; 1000 cases a file by default, `PLUM_SST_FULL=1` for all 2500.

| Set | Result | Notes |
|---|---|---|
| SingleStepTests/m68000 v1, all 127 files | 317,500 / 317,500 (full run, 2026-10-12, b83bf89); CI: 127,000 per push | the gate compares the bus transactions too. The data's README calls TAS and TRAPV unverified on hardware; Plum matches them anyway. TAS's write is dropped on the Genesis bus (`Bus::tas_writes`), which the tests (default bus) do not cover |

## Z80 (copied from Cherry)

| Set | Result | Notes |
|---|---|---|
| SingleStepTests/z80 v1, 1604 files | 1,604,000 / 1,604,000 | `plum-test/tests/z80_singlestep.rs`; as in Cherry, the per-T-state bus pins are not compared (the Z80 ticks whole bus cycles) |
| zexdoc, zexall | all groups OK | `plum-test/tests/z80_zex.rs` |

## Plum's own test ROMs

| ROM | Result | Notes |
|---|---|---|
| `hello.md` | M0: reaches its main loop | `plum-test/tests/own_roms.rs`: header, checksum, reset vectors, the 'PLUM' marker, the PC inside the main loop, the loop counting. Its screen golden comes with the VDP (M2) |

## Titles

Exit titles (in `PLUM_ROMS`): Sonic the Hedgehog 2, Streets of Rage 2, Gunstar Heroes, Phantasy
Star IV, Vectorman, NBA Jam Tournament Edition, Super Street Fighter II. Not checked until M2.

## Out of scope for v1.0

Sega CD, 32X, the SVP (Virtua Racing) and the Power Base Converter (SMS mode); the J-Cart, the
lock-on cart, the Team Player and EA 4-Way Play are post-v1.0. Each gets a post-v1.0 report in
PROGRESS.
