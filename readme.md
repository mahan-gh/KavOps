# KavOps

Pure-Rust image decode/encode/convert, targeting `wasm32-unknown-unknown` via `wasm-bindgen`.

## Status

| Format | Decode | Encode | Notes |
|---|---|---|---|
| PNG  | ✅ | ✅ | via `image` crate |
| JPEG | ✅ | ✅ (baseline, q90) | via `image` crate |
| WebP | ✅ (all features) | ✅ (lossless/VP8L only) | via pure-Rust `image-webp`; no lossy encode yet, that's unimplemented upstream |
| AVIF | ❌ | ✅ | encode via `ravif`/`rav1e` (pure Rust). Decode needs an AV1 decoder — `rav1d` (pure-Rust dav1d port) is wired as an optional dependency behind the `avif-decode` feature but not yet implemented in `formats.rs::decode_any`. This is the next real chunk of work. |
| HEIF/HEIC | ❌ | ❌ | Not started — no viable pure-Rust HEVC decoder exists. Would require binding `libheif`/`libde265` (C) through emscripten, which reintroduces the toolchain/size/licensing complexity we're avoiding by going pure Rust. Treat as a separate, harder phase. |

Conversion (`convert()`) is "free" for any two formats that both have a working decode/encode path, since everything pivots through a plain `RgbaImage` (see `src/image_buf.rs`).

## Build

This was scaffolded and `cargo check`'d against the native target only, in an environment without `rustup`/wasm target access. You'll need to build the actual `.wasm` yourself:

```bash
# one-time setup
rustup target add wasm32-unknown-unknown
cargo install wasm-pack

# build
wasm-pack build --target web --release
```

This produces a `pkg/` directory with the `.wasm` binary and JS glue.

If you hit the same `edition2024` manifest error we hit here (from `avif-serialize`), it means your `cargo`/`rustc` predates 1.85ish — update via `rustup update`.

`rav1e` (an AVIF-encode dependency) builds NASM-optimized x86 assembly by default on native targets, which requires `nasm` installed. On `wasm32-unknown-unknown` this asm path isn't used (there's no x86 to optimize), so it should be a non-issue for the actual wasm build — but if you build/test natively first (recommended, it's much faster to iterate), install `nasm` via your package manager.

## API (JS side, after `wasm-pack build --target web`)

```js
import init, { convert, decode_to_rgba, encode_from_rgba } from './pkg/wasm_image_codec.js';

await init();

// Convert WebP bytes to AVIF bytes
const webpBytes = new Uint8Array(await (await fetch('photo.webp')).arrayBuffer());
const avifBytes = convert(webpBytes, 'avif'); // returns Uint8Array (throws on error)

// Decode to raw RGBA (for canvas rendering)
const packed = decode_to_rgba(webpBytes);
const view = new DataView(packed.buffer);
const width = view.getUint32(0, true);
const height = view.getUint32(4, true);
const rgba = packed.subarray(8); // Uint8ClampedArray-compatible for ImageData

// Encode raw RGBA back to a format
const pngBytes = encode_from_rgba(width, height, rgba, 'png');
```

## Project layout

- `src/image_buf.rs` — the pivot `RgbaImage` type. Every decoder produces one, every encoder consumes one.
- `src/formats.rs` — format sniffing + per-codec decode/encode. Add a new format by adding a variant to `ImageFormat`, a sniff branch, and decode/encode fns.
- `src/lib.rs` — wasm-bindgen exports (`convert`, `decode_to_rgba`, `encode_from_rgba`).

## Known gaps / next steps, roughly in order of difficulty

1. **WebP lossy encode** — `image-webp` only does lossless (VP8L). For real compression wins you'd want lossy VP8 encode, which doesn't exist in pure Rust yet. Medium effort if tackled directly (would mean implementing VP8 intra encoding), or swap in `libwebp` via emscripten (medium-hard, reintroduces C toolchain).
2. **AVIF decode** — wire up `rav1d` (already an optional dep here) in `formats.rs`. `rav1d` is a genuinely pure-Rust port of dav1d, so this should stay in the "pure Rust, wasm-friendly" lane. Medium-hard: mostly plumbing pixel format conversion (`rav1d` gives you planar YUV, you need to color-convert to RGBA) and handling AVIF's ISOBMFF container (extracting the AV1 bitstream from `mif1`/`avif` boxes — may need a small parser or the `mp4box`/`avif-parse` crate).
3. **HEIF/HEIC** — hard. No pure-Rust HEVC decoder exists. This needs `libheif` + `libde265` (or similar) cross-compiled to wasm via emscripten, which is a different build pipeline entirely from the rest of this crate (C toolchain, larger binary, threading considerations, licensing review for HEVC). Recommend treating as a separate crate/module gated behind a feature flag, not bolted onto this pure-Rust build.