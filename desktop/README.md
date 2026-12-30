# Crow desktop

Status: **In active development**.

This directory holds the Rust and `egui` desktop browser backed by headless Chromium over the Chrome DevTools Protocol.

## Build and run

Requires Rust and a local Chromium installation. Set `CROW_CHROMIUM=/path/to/chromium` if Chromium is not on `PATH`.

```sh
cargo run --release
```

## Test

```sh
cargo test
```

See the root [README.md](../README.md) for full architecture, storage, keyboard shortcuts, and Agent API documentation.
