# Advanced Game Launcher

A Windows game launcher written in Rust (egui/eframe).

## Build

On Windows:

```
cargo run --release
```

Cross-compiling from Linux (needs `mingw-w64`):

```
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```
