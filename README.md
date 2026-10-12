# Plum

Fruit Basket No. 11: a from-scratch Genesis / Mega Drive emulator in Rust. Cartridges only
(`.md`, `.gen`, `.smd`, also inside a `.zip`), with no BIOS ever.

Work in progress; see `PROGRESS.md`. Compatibility is in `docs/COMPAT.md`, and the sources Plum
is written from are in `docs/CLEAN-ROOM.md`.

```
cargo run --release -p plum-frontend -- --headless --frames 60 --dump out.png <cart.md>
```

MIT licensed.
