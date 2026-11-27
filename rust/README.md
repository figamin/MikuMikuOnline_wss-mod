# MikuMikuOnline (Cross-Platform Rust Port)

A cross-platform Rust port of **MikuMikuOnline 39chan Fork / wss-mod** supporting:
- **Server (`mmo-server`)**: Native Windows, macOS, and Linux — wire-compatible with existing C++ clients over TCP/UDP (`39390`), plus WebSocket transport (`39392` by default) for browser clients.
- **Desktop Client (`mmo-client`)**: Native Windows (DX12/Vulkan), macOS (Metal), and Linux (Vulkan/OpenGL) using `wgpu` + `winit` + `egui`.
- **Web Client (`mmo-client` WASM)**: Runs in modern browsers via WebGPU (with automatic WebGL2 fallback) connecting over WebSocket.

## Workspace Layout

- `crates/mmo-protocol` — Wire-compatible binary protocol, HDLC framing, LZ4, stateful AES-128-CFB, RSA-3072 OAEP/PSS, Whirlpool/SHA-512 tripcodes, Boost 1.58 `text_archive` ptree.
- `crates/mmo-server` — Async `tokio` server with TCP, UDP status/lobby pings, and WebSocket transport.
- `crates/mmo-assets` — Pure-Rust `.pmd`, `.pmx`, `.vmd`, and `.x` loaders, Bezier keyframe & IK skinning, uniform-grid 3D spatial collision, and procedural fallback stage/avatar.
- `crates/mmo-client` — Cross-platform `wgpu` toon/outline 3D renderer, physics, `rodio` audio, built-in chat/model/BGM/radar cards, `boa_engine` JS plugin host, and `egui` UI scenes.
- `web/` — Browser HTML shell (`index.html`) and local dev server (`serve.py`).

## Running Native Server & Client

From the repository root (so `./system/`, `./config.json`, `./models/`, `./music/`, `./channels/` are found, or pass `--config` / `--channels` to `mmo-server`):

```sh
# 1. Start the server (listens on TCP/UDP 39390 and WebSocket 39392)
cd client/bin/server
../../../rust/target/release/mmo-server

# 2. Start the native client (in another terminal, from repo root)
./rust/target/release/mmo-client
```

## Building from Source

```sh
cd rust

# Run all unit & integration tests
cargo test --workspace --release

# Build native release binaries (Windows / macOS / Linux)
cargo build --workspace --release

# Build WebAssembly client for browsers
cargo build -p mmo-client --target wasm32-unknown-unknown --release
wasm-bindgen --out-dir web/pkg --target web target/wasm32-unknown-unknown/release/mmo_client.wasm

# Serve the web client
python3 web/serve.py 8080
```

Then open `http://127.0.0.1:8080` in a WebGPU/WebGL2 browser and connect to `ws://127.0.0.1:39392` (or click **Local Sandbox** to explore offline, or drag-and-drop `.pmx`/`.pmd`/`.vmd` files onto the window).
