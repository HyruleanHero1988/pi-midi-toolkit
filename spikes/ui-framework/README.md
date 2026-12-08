# UI framework spike (web vs Slint)

Throwaway spike for Trello card [jpQZ8dZs](https://trello.com/c/jpQZ8dZs).
**Does not modify `pidi-native`.** Audio/MIDI stay in `jambox-engine`.

Short verdict: see [`RECOMMENDATION.md`](./RECOMMENDATION.md) — **go web**, keep SDL until Pi gates pass, Slint is comparison-only.

## What's here

| Path | Role |
|---|---|
| `web/` | Primary candidate: home grid + FX drill-down + BACK, mock WS engine, TCP bridge, node smoke test |
| `slint/` | Same screens in Slint + `slint-testing` smoke (comparison) |
| `RECOMMENDATION.md` | go web / stay decision + migration sketch |

Spike screens only:

1. Home grid under fixed top chrome (tiles scroll; chrome stays).
2. One FX drill-down with horizontal sliders.
3. BACK via a real history stack (not a boolean).
4. One slider → engine (`fx` bus `reverb_size`).
5. One engine → UI update (mock/live `peak` meter + preset label).

## Run the web spike (desktop)

```bash
cd spikes/ui-framework/web
npm install
npm run mock          # mock engine on ws://127.0.0.1:8765
# other terminal:
npm start             # static server on http://127.0.0.1:4173
```

Open the URL, tap **FX**, drag **Reverb size**, watch the peak meter pulse from the mock status stream. BACK returns to Home.

Against a real engine (desktop TCP):

```bash
# terminal A — engine with TCP control
cargo run -p jambox-engine -- run --tcp --control 127.0.0.1:9911

# terminal B — WS ↔ TCP bridge
npm run bridge -- --tcp 127.0.0.1:9911 --ws 8765

# terminal C
npm start
```

## CI / agent smoke (no browser UI required)

```bash
cd spikes/ui-framework/web
npm install
npm test
```

`test-smoke.mjs` boots the mock engine, drives navigation + a slider round-trip over WebSocket, and asserts BACK + engine→UI peak updates.

## Run the Slint comparison

Uses a local `rust-toolchain.toml` (1.100.1) so it does not fight the workspace MSRV.

```bash
cd spikes/ui-framework/slint
cargo test
cargo run            # host window preview (needs a display)
```

`cargo test` uses `i-slint-backend-testing` (headless) and does not need the Pi or a display.

## Out of scope

- Pi deploy / systemd cutover
- Editing `crates/pidi-native`
- Pads / KAOSS multitouch proof (phase 1 on device)
- Buildroot appliance image (phase 2 on the card)
