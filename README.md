# Plum

Fruit Basket No. 11: a from-scratch Genesis / Mega Drive emulator in Rust. Cartridges only
(`.md`, `.gen`, `.smd`, also inside a `.zip`), with no BIOS ever.

**v1.0.0 is released** (2026-10-13): desktop v1.0.0 (Windows, Linux, macOS x64/arm64) on the
Fruit Basket site feed and in launcher v1.4.0; in the apps, Android v0.6.0 and TestFlight 0.8.0
(build 20261013.0351). See `CHANGELOG.md`, `QUICKSTART.md` (keys, files, running it) and
`CONTRIBUTING.md` (building, testing and the project's rules). Compatibility is in
`docs/COMPAT.md`, and the sources Plum is written from are in `docs/CLEAN-ROOM.md`.

```
cargo run --release -p plum-frontend -- --headless --frames 60 --dump out.png <cart.md>
```

MIT licensed (see `LICENSE`). The Fruit Basket and Plum names, marks and icons are not covered
by the MIT License; see `NOTICE`.
