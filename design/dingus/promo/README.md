# Dingus Twitter Promo (WIP)

Deterministic HTML/CSS/TypeScript + Three.js composition for a silent-first 1920×1080 @ 60fps Twitter/X promo video featuring Dingus the Oracle.

It imports MergeTray's real 3D Dingus scene directly from `apps/desktop/src/lib/dingus/` and encodes frames to H.264 MP4 via macOS VideoToolbox (`encode_mp4.swift`).

## Prerequisites

- macOS with Xcode Command Line Tools (`swiftc`) and Google Chrome installed
- `pnpm install` run once at the repo root

## Usage

```sh
# 1. Interactive preview in a browser (call window.__renderTime(seconds) in DevTools)
node design/dingus/promo/serve.mjs
# -> http://127.0.0.1:1499/promo.html

# 2. Render 14 storyboard preview keyframes to /tmp/dingus-promo/preview/
node design/dingus/promo/render.mjs --preview

# 3. Render all 2,460 frames (41s @ 60fps) and encode H.264 MP4
node design/dingus/promo/render.mjs --clean
# Writes ./dingus-promo-v2.mp4 by default (override with OUT=/path/to/out.mp4)
```

## Files

- `promo.html` / `promo.css` / `promo.ts` — 41-second deterministic timeline & live Three.js Dingus scene
- `serve.mjs` — Vite dev server mounting the promo against `apps/desktop`
- `render.mjs` — Headless Chrome CDP frame renderer (resumable 300-frame Metal WebGL chunks)
- `encode_mp4.swift` — Native macOS `AVAssetWriter` H.264 (`faststart`) encoder
