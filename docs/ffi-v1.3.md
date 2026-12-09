# plum-ffi: CORE-ABI v1.3 for the Genesis (approved 2026-10-12, M6)

How Plum (Genesis / Mega Drive, Fruit Basket No. 11, prefix `fb_plum_`) maps onto CORE-ABI as
frozen in fruit-basket-ios `docs/CORE-ABI.md` (v1.3) and Fig's `docs/ffi-v1.3.md` (0x000NULL/fig).
Nothing here adds to the ABI: Plum uses only calls and types that exist. Plum implements all of
v1.0 and v1.1, none of v1.2 (one screen, no touch, no lid), and of v1.3 only the
`FB_DISPLAY_ASPECT_4_3` display flag (no disc, card or analog calls: a Genesis has a cartridge
and digital pads). `fb_plum_abi_minor()` returns 3 so the apps honour the 4:3 flag.

## What v1.0 / v1.1 mean for Plum

| Call | Plum |
|---|---|
| `fb_plum_create(rom, len, bios, bios_len, out)` | A cart image in memory: `.md`/`.gen` as is, or `.smd` (interleaved, detected by its header and de-interleaved). Unzipping is the app's job. `bios` is ignored (Plum never runs a BIOS); pass NULL/0. An image without a Genesis header (`SEGA` at $100) is `FB_ERR_ROM`. The region is the one the header prefers (Americas, then Europe, then Japan) and never changes |
| `FbInfo` | `width 320, height 224` (PAL 240; the base picture); NTSC `fps_num 3579545, fps_den 59736` (the master clock 53693175 Hz over 262 lines of 3420 clocks, reduced; about 59.9227 Hz), PAL `13300856 / 267615` (about 49.7015 Hz); `sample_rate 48000`; `ports 2` |
| `FbDisplay` (v1.1) | base 320 x 224 NTSC, 320 x 240 PAL; max 320 x 480; `tv_par` 1/1; flags `FB_DISPLAY_VARIABLE_SIZE \| FB_DISPLAY_ASPECT_4_3` |
| `frame_size` (v1.1) | 256 (H32) or 320 (H40) wide; 224 (V28) or 240 (V30, PAL only) lines, doubled in interlace mode 2 (Sonic 2's two-player screen: 448). Both widths fill the same 4:3 picture on a TV, so the app draws every frame into the base size's 4:3 rectangle (v1.3's rule) |
| `framebuffer` | RGBA8888, A = 255, tightly packed at `frame_size`; a 320 x 480 buffer whose pointer never moves |
| input mask | ports 0 and 1, bits 0-11 by position on a six-face pad (below). Bits 12 and up are ignored |
| `audio_read` | the YM2612 and the PSG at 48 kHz stereo, 48000 frames per emulated second (plum-core resamples from the YM2612's master / 1008); the ring keeps 200 ms |
| `sram_*` | the cart's backup memory when it keeps it with the power off: battery RAM from the header's "RA" declaration (its stored bytes only: 8 KB for odd-byte RAM at $200001-$203FFF), or a serial EEPROM (NBA Jam TE: 1 KB). `sram_size` is 0 for a cart without one. `sram_write` takes exactly that size, after create and before the first frame |
| `state_*` | Plum's format: `PLUM`, version 1 (u32 LE), the cart image's FNV-1a 64 (u64 LE), then the machine (bincode, about 140 KB). **No cart and no backup memory**: a state load keeps the live backup memory, so loading never rolls a save back. Another cart's state, another version's or garbage is `FB_ERR_STATE` and changes nothing. A loaded state's frame is black until the next `run_frame` |
| `reset` | a power cycle with the same cart; the backup memory and the buttons stay |

## The pad on the 12-bit mask

The Genesis pad has A B C on its bottom row and X Y Z above them (the 6-button pad), Start and
Mode. By position, as the desktop frontend maps a gamepad:

| ABI bit | 0 A (east) | 1 B (south) | 2 Select | 3 Start | 4-7 Right Left Up Down | 8 R | 9 L | 10 X (north) | 11 Y (west) |
|---|---|---|---|---|---|---|---|---|---|
| Genesis | C | B | MODE | START | D-pad | Z | X | Y | A |

So the bottom row A B C sits west, south, east, and X Y Z on left shoulder, north, right
shoulder. A 3-button pad ignores X, Y, Z and MODE.

**3 or 6 buttons.** Plum plugs a 6-button pad into both ports when the cart's header lists one
($190 has '6'; Super Street Fighter II does), else a 3-button pad: some older games misread a
6-button pad. No call chooses it; if the apps want a per-game switch, that is a v1.4 item.

## Tests plum-ffi ships (`plum-ffi/tests/abi.rs`)

NULL safety on every call; garbage images (`FB_ERR_ROM`) and states (garbage, another cart's,
a damaged one: `FB_ERR_STATE`, nothing changed); `info`, `display` and the frame (H40 x V28,
A = 255, not one colour, the pointer stable); `abi_version` 1 and `abi_minor` 3; 48 kHz within
2%; the state round trip; buttons kept across a state load and a reset; the mask by position;
the backup memory (size 0 without one, exact-size restore, the dirty flag, kept across a state
load and a reset); and the golden.

## The golden (approved)

**`plum-hello.md` (Plum's MIT `tests/roms/bin/hello.md`) after 60 frames with no input: FNV-1a
64 = `01aa248b2266abdd`** over the whole 320 x 224 RGBA frame (286720 bytes). The test checks
two cores agree and pins the value.

## History

- Draft (M6, 2026-10-12, 50265fb), approved the same day with the golden;
  it adds nothing to the ABI, so nothing went to the iOS and Android sessions for agreement. A
  per-game 3/6-button override is not needed for v1.0.
