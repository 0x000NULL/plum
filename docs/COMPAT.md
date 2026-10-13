# Compatibility

Every test ROM and title checked, with its result. Each failure states its cause. Goldens live
in `tests/golden.toml` (test ROMs) and `tests/compat.toml` (titles, with xxh3 frame checkpoints);
a golden is pinned only after its PNG has been reviewed.

**Shipped (2026-10-13): v1.0.0**, tag on 8731c2e (release run 38336843042): desktop v1.0.0 (Windows, Linux, macOS x64/arm64) on the Fruit Basket site feed and in launcher
v1.4.0; in the apps, Android v0.6.0 and TestFlight 0.8.0 (build 20261013.0351).

**Summary (2026-10-12, M8):** the speed gate, `scripts/bench-m8.sh` (dist profile, best of two,
each exit title from power-on to its compat checkpoint on its pinned hash): every row passes on
the development PC; the slowest, NBA Jam TE's attract, 746 fps, p99 2.09 ms (gate 16.7 ms).
Per-game status below ("Per game at v1.0").

**Speed: the A18 Pro gate PASSED (2026-10-13, on bc7143f):**
9 of 9 rows, every hash matching. p99: Sonic 2 1.50 ms (title) / 1.49 ms (Emerald Hill), PAL
1.41, Streets of Rage 2 1.18, Gunstar Heroes 1.35, Phantasy Star IV 1.31, Super Street Fighter II
1.18, NBA Jam TE 2.55, Vectorman 4.04 ms at 496 fps (the heaviest row). Speed notes: one of the
two runs each of NBA Jam TE and Vectorman was noisy (a worst frame of 23.9 ms in one run); the
gate takes the better run's p99, and worst frames are reported, not gated.

**Summary (2026-10-12, M7, closed at fd352fd):** the VDP's ports are timed: a 4-entry write FIFO
emptied in the access slots (18/16 a line in active display, 205/167 in blanking), the 68000
held on a full FIFO, on a read and through a 68000-to-VDP DMA, fill and copy paced by the slots,
stale FIFO data in the bits CRAM and VSRAM do not store, the status register's FIFO bits and
open-bus bits, the HV counter latch. Nemesis' VDP FIFO Testing ROM: 121/122 (was 49). The
pinned title checkpoints move with the timing (animation phases, the SSF2 opponent's draw, NBA
Jam's intro 40 frames later, its acclaim shot moved from frame 900 to 940); all 14 re-pinned
after review. Plum's own ROMs changed with it, because they assumed what the
hardware does not do: `vdp_dma` read VRAM and set the auto-increment right after a fill and a
copy (it now waits for DMA busy to clear, as the Software Manual requires); `vdp_ports` wrote
register 15 between a read command and the read (a register write clears the code register's
target bits; it now sets the increment first); `vdp_int` unmasked the H-int right after printing
a check, which now takes lines (it now unmasks at the start of a line). Their screens and check
counts are unchanged.

**Summary (2026-10-12, M5):** Sega's bank mapper (Super Street Fighter II), the
24Cxx serial EEPROM (NBA Jam Tournament Edition), the 6-button pad and PAL; every exit title
reaches its checkpoints (reviewed and pinned). M4's sound (the OPN core, the YM2612, the PSG) passed
the listening pass on 2026-10-12 (Sonic 2, Streets of Rage 2, Gunstar Heroes: "All of the
audio files sounded good"); M4 accepted, the mix kept as it is (no Model 1 low-pass).

**Summary (2026-10-12, M3):** save states (`Genesis::save_state`) replay frame for
frame (`plum-test/tests/states.rs`); cart backup RAM with the $A130F1 mapper register; the
YM2612's timers and status (its sound is M4). Phantasy Star IV saves to file 1, survives a power
cycle and Continues; Sonic 2 is played on the 3-button pad into Emerald Hill. Both checkpoints are
reviewed and pinned. Speed (`plum --bench 1800`, `dist`, this workstation): Sonic 2 945 fps (15.8x,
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

## Community test ROMs (M7)

Fetched by `scripts/fetch-tests.*` from their authors' sites, SHA-256 pinned, never committed.

| ROM | Result | Notes |
|---|---|---|
| Nemesis, VDP FIFO Testing ("VDP Port Access Test ROM", 11-12-19) | 121/122 | `plum-test/tests/vdp_fifo.rs` reads the ROM's own result records (expected and produced data) and keeps a ratchet. Fails: **16 FIFO Wait States**: it samples the status register after six writes and expects the FIFO to read full for longer on blank lines than Plum keeps it. Cause: Plum spreads the access slots evenly and does not have the hardware's slot positions; a commit latency (tried 16-96 master clocks) breaks other tests, so it is not the gap |

| r57shell, vdp_tests.bin (FLEMTEAM 2013; elektropage.ru/r57shell, posted by him in SpritesMind t=1585) | screen-only; 7 shots in `plum-test/tests/r57_vdp.rs`, pinned after review | Each test says what must be seen. **Redraw Time 1** (must see the right column of spheres): the column shows on every other frame, in a 320-wide frame each frame; whether hardware shows it every frame is not settled (the thread has CRT photos and a video, no frame captures). **Redraw Time 2** (must not see it): not seen. **Redraw Time 4** (no whole-screen blinking): none. **Blink** (register 0 bit 0, must blink): blinks. **Colors 1** (same colours within each block): yes. From tests 1-2 Plum takes the next frame's width on the line before line 0, about 1000 master clocks in. Redraw Time 3 and the interactive Colors 2/3 (shadow/highlight by colour, priority and layer, judged by eye against hardware) are not checked |
| Nemesis, Sprite Masking test | skipped | no author-hosted copy found (his site's Tests directory has only the FIFO ROM's path; the copy found is on the Internet Archive) |

## Mid-line effects and interlace (M7)

- The exit titles' raster effects are line-granular: H-int handlers changing CRAM, scroll and
  registers between lines (Sonic 2's water palette, its title's sky), which Plum shows because
  it draws each line at H-blank with the state of that moment. No exit title changes the picture
  within a line; per-pixel changes (CRAM writes mid-line, "CRAM dots") are after v1.0.
- Interlace mode 2 (8x16 cells, 448 lines; Sonic 2's two-player screens and attract) renders
  each field into its lines of a 448-line frame, the other field kept from the frame before.
  Field-accurate output for a TV is after v1.0.

## Titles

Exit titles (in `PLUM_ROMS`): Sonic the Hedgehog 2, Streets of Rage 2, Gunstar Heroes, Phantasy
Star IV, Vectorman, NBA Jam Tournament Edition, Super Street Fighter II. `compat.rs` checks each
cart's sha1 (MANIFEST), its reset vectors and its frame length before its shots.

| Title | Checkpoints | Notes |
|---|---|---|
| Sonic the Hedgehog 2 (World) (Rev B) | `sonic2-pal` (M5): the title run as a European console (313 lines), pinned; title @900 pinned (M2); `sonic2-play` (M3): title card, run, bridge, rings, pinned | the attract demo is two-player Emerald Hill in interlace mode 2 (448 lines), drawn as such |
| Streets of Rage 2 (USA) | title @1200 after START at 1000 pinned (M2) | |
| Gunstar Heroes (USA) | title @1400 after START at 1100 pinned (M2) | needed the YM2612 status to read 0 (not busy) rather than open bus |
| Phantasy Star IV (USA) | `ps4-save` (M3): saved to file 1, power cycle, Continue, pinned | 3 MB ROM with 8 KB odd-byte backup RAM behind $A130F1. The intro's starfield shows as a narrow 8-cell panel: the game copies exactly that 8x32-cell block into plane B (traced to its block copy at $41CBA), so it is taken as the game's comic-panel framing; to confirm at review |
| Vectorman (USA, Europe) | `vectorman` (M5): logo, title, pinned | |
| NBA Jam Tournament Edition (World) | `nba-jam-te` (M5): Acclaim logo, title, attract, pinned | a 24C08 serial EEPROM (1 KB) with SCL at $200000 bit 0 and SDA at $200001 bit 0. No header field declares it, so `eeprom::spec_for` knows the cart by its serial (T-81406): a hardware wiring table, the same kind of fact as a mapper, traced from the game's own routines ($AC4-$CE0; it reads word addresses 0-3FCh at boot). Without it the game stops on blue stripes after its EEPROM handshake fails. The title's static background is taken as the game's (deterministic, the logo crisp over it; reviewed M5); M7: confirm against a hardware capture if one turns up |
| Super Street Fighter II (USA) | `ssf2` (M5): title, player select, fight, a Z punch on the 6-button pad, pinned | 5 MB on Sega's bank mapper ($A130F3-$A130FF); its boot sums its ROM in 512 KB chunks, paging banks 8 and 9 in, and stops on a red screen if any differs. Its header lists the 6-button pad, so Plum plugs one in |

## Per game at v1.0

The launcher's words (`scripts/site-data.py` writes them to compat.txt): playable, in-game, menus,
boots, nothing. Nothing is "playable" yet: no game has been finished on Plum. Speed: bench-m8.sh
on the development PC (dist, best of two, p99 over frames 61 on).

| Title | Status | Furthest checked | Known issues | Speed (fps, p99) |
|---|---|---|---|---|
| Sonic the Hedgehog 2 (World) (Rev B) | in-game | Emerald Hill played on the 3-button pad; the title as a PAL console | none known; two-player interlace drawn per field | 772, 1.76 ms (play); PAL title 796, 1.67 ms |
| Phantasy Star IV (USA) | in-game | a new game saved in Piata, a power cycle, Continue | the intro's narrow starfield taken as the game's own framing | 809, 1.96 ms |
| Super Street Fighter II (USA) | in-game | a fight on the 6-button pad, Z's heavy punch | none known | 945, 1.56 ms |
| Streets of Rage 2 (USA) | menus | the title | not played past it | 958, 1.35 ms |
| Gunstar Heroes (USA) | menus | the title | not played past it | 1032, 1.36 ms |
| NBA Jam Tournament Edition (World) | menus | the EEPROM's boot check, the title, the attract game | the title's static not checked against hardware | 746, 2.09 ms |
| Vectorman (USA, Europe) | menus | the title | not played past it | 800, 1.54 ms |

## Out of scope for v1.0

Sega CD, 32X, the SVP (Virtua Racing) and the Power Base Converter (SMS mode); the J-Cart, the
lock-on cart, the Team Player and EA 4-Way Play are post-v1.0. Each gets a post-v1.0 report in
PROGRESS.
