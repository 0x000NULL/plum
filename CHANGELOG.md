# Changelog

## v1.0.0 — 2026-10-13

The first release: a cycle-accurate Genesis / Mega Drive emulator for Windows, Linux and macOS, and
the core for the Fruit Basket mobile apps. No BIOS, ever.

Shipped as desktop v1.0.0 (Windows, Linux, macOS x64/arm64) on the Fruit Basket site feed and in launcher
v1.4.0; in the apps, Android v0.6.0 and TestFlight 0.8.0 (build 20261013.0351).

- The 68000 (every instruction, bus cycle by bus cycle), Cherry's Z80 for sound, the VDP (both
  planes, the window, sprites with their limits and masking, priorities, shadow/highlight,
  interlace, DMA, interrupts), and the console's memory map.
- Carts: `.md`, `.gen`, `.smd`, also inside a `.zip`; battery saves (including over 2 MB carts'
  $A130F1 switch), Sega's bank mapper for carts over 4 MB (Super Street Fighter II), and serial
  EEPROM saves (NBA Jam Tournament Edition).
- Sound: the YM2612 (six FM channels, its DAC, timers, channel 3's special and CSM modes) and
  the PSG.
- The 3-button and 6-button pads; NTSC and PAL consoles.
- The desktop player: library, pause panel, eight save-state slots plus resume, rewind,
  fast-forward, settings.
- `plum-ffi`: CORE-ABI v1.3 for the Fruit Basket iOS and Android apps (`fb_plum_*`).
- The VDP's port timing: the 4-entry write FIFO in the access slots, DMA paced by them, the
  status register's FIFO and DMA bits, the HV counter latch (Nemesis' VDP FIFO Testing ROM:
  121/122).
- Speed: every exit title well inside a frame on an Apple A18 Pro (p99 4.04 ms at worst).

Checked against: the 68000 SingleStepTests (317,500/317,500), the Z80's (1,604,000) and
zexdoc/zexall, Plum's own VDP test ROMs, Nemesis' VDP FIFO Testing ROM, r57shell's VDP tests,
and checkpoints in Sonic the Hedgehog 2, Streets of Rage 2, Gunstar Heroes, Phantasy Star IV,
Super Street Fighter II, NBA Jam Tournament Edition and Vectorman (`docs/COMPAT.md`).
