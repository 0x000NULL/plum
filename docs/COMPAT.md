# Compatibility

Every test ROM and title checked, with its result. Each failure states its cause. Goldens live
in `tests/golden.toml` (test ROMs) and `tests/compat.toml` (titles, with xxh3 frame checkpoints);
a golden is pinned only after its PNG has been reviewed.

**Summary (2026-10-12, M3 in progress):** save states (`Genesis::save_state`) replay frame for
frame (`plum-test/tests/states.rs`); cart backup RAM with the $A130F1 mapper register; the
YM2612's timers and status (its sound is M4). Phantasy Star IV saves to file 1, survives a power
cycle and Continues; Sonic 2 is played on the 3-button pad into Emerald Hill. Both checkpoints
await review. Speed (`plum --bench 1800`, `dist`, this workstation): Sonic 2 945 fps (15.8x,
p99 1.28 ms), Phantasy Star IV 1008 fps, Streets of Rage 2 1096 fps; no sound yet.

**Summary (2026-10-12, M2, accepted at 8d64c13):** Cherry's Z80, copied (cf478f3), passes in Plum as in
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

`tests/roms` (MIT, vasm), on the shared frame `common/plum.inc`. `own_roms.rs`
`framed_roms_pass` requires each self-checking ROM to reach DONE with its exact check count and
no failures; `golden.rs` pins each screen (reviewed 2026-10-12, M2).

| ROM | Result | Notes |
|---|---|---|
| `hello.md` | reaches its main loop; screen pinned | header, checksum, reset vectors, the 'PLUM' marker, the PC inside the main loop |
| `vdp_ports.md` | 14/14; screen pinned | VRAM/CRAM/VSRAM access, byte swap, auto-increment, the command latch, status, the HV counter |
| `vdp_dma.md` | 12/12; screen pinned | 68000 to VRAM/CRAM/VSRAM from ROM and RAM, fill, copy, DMA disabled |
| `vdp_int.md` | 11/11; screen pinned | the H-int counter (225 a frame at 0, reload rules), its line, masking, V-int on/off |
| `vdp_planes.md` | 2/2; screen pinned | line H-scroll, 2-cell V-scroll, the window (its glyph cells show plane B through, as on hardware) |
| `vdp_sprites.md` | 3/3; screen pinned | sizes (consecutive tiles down each column), flips, 20 a line in H40, x = 0 masking, priority, overflow and collision flags |
| `vdp_shadow.md` | screen pinned | shadow/highlight with the operators over low and high planes. A low-priority operator under a high-priority plane is left out (unsettled) |

## Titles

Exit titles (in `PLUM_ROMS`): Sonic the Hedgehog 2, Streets of Rage 2, Gunstar Heroes, Phantasy
Star IV, Vectorman, NBA Jam Tournament Edition, Super Street Fighter II. `compat.rs` checks each
cart's sha1 (MANIFEST), its reset vectors and its frame length before its shots.

| Title | Checkpoints | Notes |
|---|---|---|
| Sonic the Hedgehog 2 (World) (Rev B) | title @900 pinned (M2); `sonic2-play` (M3): title card, run, bridge, rings, awaiting review | the attract demo is two-player Emerald Hill in interlace mode 2 (448 lines), drawn as such |
| Streets of Rage 2 (USA) | title @1200 after START at 1000 pinned (M2) | |
| Gunstar Heroes (USA) | title @1400 after START at 1100 pinned (M2) | needed the YM2612 status to read 0 (not busy) rather than open bus |
| Phantasy Star IV (USA) | `ps4-save` (M3): saved to file 1, power cycle, Continue, awaiting review | 3 MB ROM with 8 KB odd-byte backup RAM behind $A130F1. The intro's starfield shows as a narrow 8-cell panel: the game copies exactly that 8x32-cell block into plane B (traced to its block copy at $41CBA), so it is taken as the game's comic-panel framing; to confirm at review |
| Vectorman (USA, Europe) | reaches its SEGA screen | not checked further until M5 |
| NBA Jam Tournament Edition (World) | not yet | its EEPROM is M5 |
| Super Street Fighter II (USA) | not yet | its mapper is M5 |

## Out of scope for v1.0

Sega CD, 32X, the SVP (Virtua Racing) and the Power Base Converter (SMS mode); the J-Cart, the
lock-on cart, the Team Player and EA 4-Way Play are post-v1.0. Each gets a post-v1.0 report in
PROGRESS.
