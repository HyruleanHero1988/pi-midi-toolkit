# Recommendation: go web (keep SDL until proven)

**Verdict for card [jpQZ8dZs](https://trello.com/c/jpQZ8dZs): go web kiosk as the migration path; keep `pidi-native` SDL until the web spike clears Pi multitouch / audio-isolation gates. Do not pick Slint or Dioxus as the primary UI.**

## Why web wins the agentic criteria

Ray's deciding factor is what AI agents build and maintain reliably, with Ray able to read and debug it.

| Criterion | Web kiosk | Slint | Stay on SDL |
|---|---|---|---|
| Desktop mock without Pi | Excellent (browser + mock WS) | Good (host window / software renderer) | Partial (`dump_ui` / host SDL) |
| CI interaction tests | Excellent (Playwright / node smoke) | Good (`slint-testing`) | Hard (pixel / GLES harness) |
| Ray familiarity | High (web stack) | Low (`.slint` DSL) | Low (hand GLES) |
| Agent first-try reliability | High for SPA routing / CSS clipping | Medium; multitouch APIs are sharp edges | Low for layout / z-order / BACK bugs |
| Live engine wire | WS bridge → existing TCP/Unix JSON IPC | Rust client → same IPC | Already wired |

Routing history, fixed chrome over a scrolling grid, and clip/z-order are the exact bugs driving this spike — they are solved problems in HTML/CSS + a router. That maps directly to Ray's background and to how agents already work.

## Why not Slint as primary

Prior repo research (`JAMBOX_ARCHITECTURE_NEXT.md`, 2026-08-22) already flagged Slint LinuxKMS: backend sees multi-finger IDs, but standard `TouchArea` historically does not give clean independent multi-control behavior. Card comments require verifying two sliders + 5-finger KAOSS/pads on the TFT70. Until that passes, Slint cannot own Pads/KAOSS.

Other costs:

- Agents and Ray are less fluent in `.slint` than in HTML/CSS.
- License is GPLv3 or paid commercial; workspace is already GPL-3.0-or-later, so GPL fit is OK, but paid dual-license ops are noise we do not need.
- Pi DRM path exists, but host/CI still need a second backend story.

Keep the Slint package in this spike as a **comparison harness** (same screens, `slint-testing` smoke), not as the shipping UI.

## Why not Dioxus / Blitz

Blitz is too young for an appliance UI. React-like Rust does not buy Ray readability or agent reliability over a normal SPA. Skip unless web fails for a Rust-only reason.

## Why not "stay forever"

SDL/`pidi-native` already proves realtime touch + KMSDRM on the lab Pi. Keep it for Pads/KAOSS and anything that needs independent multitouch until web proves those on device. Do **not** rewrite those pages first. The hand-rolled home/FX/settings/routing surface is where framework value lands first.

## Architecture rule (unchanged)

- `jambox-engine` owns all audio and hardware MIDI.
- UI is a non-realtime remote: actions out, display state in.
- Transport: line-delimited JSON on Unix/TCP today; WebSocket for the browser (bridge in this spike).

## Migration sketch (one page at a time)

1. **Phase 0 (this PR):** desktop web mock + CI smoke; optional Slint comparison; no `pidi-native` edits; no Pi deploy.
2. **Phase 1 on Pi OS Lite + cage:** Chromium or cog full-screen; WS↔Unix bridge to live `jambox-engine`; measure cold boot, RAM/CPU, xruns, touch latency, DevTools over LAN.
3. **Must-pass gates before cutover:** 5-finger multitouch; note-off never delayed by UI work; tiles+text scroll under top chrome; BACK history correct; no audio dropouts while dragging.
4. **Page migration order:** Home → FX/Effects/Mix/Settings (layout-heavy) → Synth/FM/BR (sliders) → leave Pads/KAOSS/SEQ grids on SDL until multitouch is proven → flip the systemd unit from `pidi-native` to the web kiosk when the remaining SDL pages are empty or dual-run.
5. **Phase 2 (only if web wins):** Buildroot/Yocto appliance image (card comment) — separate from the UI decision.

## Open questions for Ray

1. Chromium under cage vs WPE/`cog` for phase 1? (Recommend Chromium first for DevTools; measure cog later for RAM.)
2. Accept dual-run (SDL for Pads/KAOSS, web for Home/FX) during migration, or hard cut page-by-page behind a feature flag?
3. Does Slint multitouch need a real TFT70 lab day before closing the comparison, or is the prior reject + this comparison harness enough for now?
