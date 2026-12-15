# Plum: quick start

Plum is a Genesis / Mega Drive emulator, Fruit Basket No. 11. It has its own library, a pause
panel, save-state slots, rewind, fast-forward and resume where you left off. It plays cartridge
images: `.md`, `.gen` and `.smd` (interleaved), also inside a `.zip`. You don't need a BIOS file.

## Run it

- Windows: unzip, then double-click `plum.exe` or run it from a terminal.
- macOS (x64 and arm64): run `tar xzf plum-*.tar.gz`, then `./plum`.
  - The binary isn't notarised, so the first launch may need *System Settings › Privacy &
    Security › Open Anyway*.
- Linux: run `tar xzf plum-*.tar.gz`, then `./plum`. It needs ALSA (`libasound2`) and an X11 or
  XWayland display.

If you run it with no arguments, the library opens. Add your game folder in *Settings › System*,
or give it on the command line:

```
plum --library "D:\Games\Genesis"
plum "D:\Games\Genesis\Some Game (USA).md"       # play straight away
plum --slot 2 "Some Game (USA).md"               # start from save-state slot 2 (1-8)
plum --no-resume "Some Game (USA).md"            # start fresh, without the resume point
plum --fullscreen --exit-on-quit "Some Game.md"  # for launchers and the couch
```

`--fullscreen` is for that run only (nothing is saved). `--exit-on-quit` makes Quit in the pause
panel close the program instead of opening the library.

## The picture

Both Genesis widths (256 and 320 pixels) and both heights (224 and 240 lines, and the doubled
interlaced screens) are shown at 4:3, as a TV shows them. Integer scaling scales the 224-line
picture by whole steps.

## Keys (defaults, rebindable in Settings)

| Genesis | Keyboard | Gamepad |
|---|---|---|
| D-pad | arrows | D-pad (or the left stick) |
| A / B / C | Z / X / C | West / South / East |
| X / Y / Z (6-button pad) | A / S / D | left bumper / North / right bumper |
| Start / Mode | Enter / Right Shift | Start / Select |

Esc pause, Tab fast-forward, Backspace (held) rewind, N frame step (paused), F5 save state, F7
load state, F2 the states screen, F6 write the battery save now, F4 reset, F11 full screen, F12
screenshot. On a gamepad, Guide (or Mode + Start held for a second) pauses.

Plum plugs in a 6-button pad when the cart's header says it supports one (Super Street Fighter II
does). Otherwise it plugs in the 3-button pad, which some older games need.

## Files

A cart's battery save (or EEPROM) is `<data dir>/plum/saves/<game>.srm` (`%APPDATA%\plum\saves`
on Windows). Nothing is written next to the carts except the save states. Save states go next to
the cart as `<game>.s<N>.state`, each with a picture. Slot 9 is the resume point. A save state
never rolls the battery save back.

## What runs

`docs/COMPAT.md` lists every game and test checked. Sound is the console's own: the YM2612's six
FM channels (with its DAC for samples) and the PSG's four, at 44.1 kHz. The volume and the
output device are in *Settings › Controls · Screen & sound*. Sega CD, 32X and Virtua Racing's SVP
chip are not emulated.
