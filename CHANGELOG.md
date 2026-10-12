# Changelog

## Unreleased

Plum has had no release yet; v1.0.0 is the first. What it does so far:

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
