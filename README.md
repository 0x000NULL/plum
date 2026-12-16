# Plum

Plum is a Genesis and Mega Drive emulator for Windows, macOS and Linux. It's part of Fruit Basket, 15 console emulators and one launcher. No BIOS file needed.

<img src="docs/media/hero.gif" alt="Plum running Sonic the Hedgehog 2" width="480">

[![Download the Fruit Basket launcher](https://img.shields.io/badge/download-Fruit%20Basket%20launcher-c0392b)](https://projects.ethanaldrich.net/fruit-basket/launcher/) [![Latest release](https://img.shields.io/github/v/release/0x000NULL/plum?label=release)](https://github.com/0x000NULL/plum/releases/latest) [![GitHub downloads](https://img.shields.io/github/downloads/0x000NULL/plum/total?label=GitHub%20downloads)](https://github.com/0x000NULL/plum/releases) [![License: MIT](https://img.shields.io/github/license/0x000NULL/plum)](LICENSE)

Or download Plum alone: https://projects.ethanaldrich.net/fruit-basket/plum/ · Compatibility list: https://projects.ethanaldrich.net/fruit-basket/plum/compat.txt.html

Plum is Fruit Basket No. 11. It's a from-scratch Genesis / Mega Drive emulator in Rust. It only plays cartridges
(`.md`, `.gen`, `.smd`, also inside a `.zip`). It never uses a BIOS.

v1.0.0 came out on 2026-10-13. The desktop build (Windows, Linux, macOS x64/arm64) is on the Fruit Basket site feed.
It's also in launcher v1.4.0. In the apps it's in Android v0.6.0 and TestFlight 0.8.0 (build 20261013.0351).

`QUICKSTART.md` has the keys, the files it opens and how to run it. `CHANGELOG.md` has what changed.
`CONTRIBUTING.md` has building, testing and the project's rules. Compatibility is in `docs/COMPAT.md`. The sources
Plum is written from are in `docs/SOURCES.md`.

```
cargo run --release -p plum-frontend -- --headless --frames 60 --dump out.png <cart.md>
```

## How it's built

Most of this code is written by an AI coding agent. I set the rules it works under and the
documents it can use. I write some of the code myself and review the rest. I test the builds by
hand and decide what ships. `docs/SOURCES.md` lists what it's written from, and
`docs/COMPAT.md` lists what was tested.

## Licence

MIT licensed (see `LICENSE`). The Fruit Basket and Plum names, marks and icons are not covered
by the MIT License. See `NOTICE`.
