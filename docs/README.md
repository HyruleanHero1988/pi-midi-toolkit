# PiDI documentation

Native SDL/KMSDRM kiosk (`pidi-native`), 800×480.

- **[Screen reference](index.html)** — labeled captures of every mode and overlay (HOME, SYNTH, SEQ, PADS, KAOSS, CHORDS, …).
- **[HARDWARE.md](HARDWARE.md)** — physical build plan (board stack, power, audio, enclosure).
- **[BR_MODE.md](BR_MODE.md)** — BR synth mode: presets, sliders, recipes (PiDI **BR** page).
- **[DJ_MODE.md](DJ_MODE.md)** — DJ mode: two decks, MPK pad/knob layout, loops, sync, drag-to-seek (PiDI **DJ** page).
- **[NATIVE_KIOSK.md](../NATIVE_KIOSK.md)** — architecture, run, and Pi appliance.
- **[README.md](../README.md)** — repo overview, engines, deploy.
- **[YouTube reply: feature requests](youtube-reply-feature-requests.md)** — what @ianhill5074 asked for, in plain language, with a feasibility pass against PiDI.

Recapture after UI changes:

```bash
./scripts/capture-pidi-docs.sh
```

That writes `docs/screens/*.png` from the dummy renderer and copies the same tree to `apps/pidi/docs/` for [raygarrison.us](https://raygarrison.us).

Publishing to raygarrison.us is a `repository_dispatch` (`pidi-docs-updated`) from `.github/workflows/deploy-raygarrison-site.yml`. That ping needs the repo secret `RAYGARRISON_SITE_DEPLOY_TOKEN` (PAT with access to `HyruleanHero1988/raygarrison-us-site`). Without it the job skips so master stays green; run **Deploy static site to GitHub Pages** on that site repo by hand to pick up `apps/pidi/docs` from master.
