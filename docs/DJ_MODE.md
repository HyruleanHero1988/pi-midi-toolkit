# PiDI DJ mode

Two decks, **A** and **B**, each playing a track from the library out of RAM.
Each deck has play/pause, cue, level, a one-knob filter, ±16 % tempo
(varispeed, so pitch follows), SYNC, beat loops and hold-to-capture loops,
and a waveform you can drag to seek. An equal-power crossfader mixes the two
decks to the single stereo output.

The engine (`jambox-engine`) does all the audio, beat analysis, and MPK pad
and knob handling. The PiDI screen is a touch remote for it.

## How to open it

1. From **HOME**, tap the **DJ** tile.
2. Tap **LOAD** on a deck and pick a track (see [Track browser](#track-browser-load)).
   The list is the same one LIBRARY is browsing (local library or USB). The track is decoded into RAM (up to
   15 minutes) and analysed for BPM and the beat grid in the background, so
   pulling the USB stick afterwards is fine.
3. Decks keep playing when you leave the page.

![DJ page](screens/28-dj.png)

## Getting tracks in: LIBRARY

LIBRARY, the DJ track picker and SONGS all use the same browser:
- A title bar with the page indicator `x/y` (page of the selection / pages) on
  the right.
- A column header, and as many rows as fit the screen.
- Chunky **UP** / **DOWN** buttons on the right. There is no drag scrolling.

**UP**/**DOWN** move the selection one row. Stepping past the last row of a
page selects the first row of the next page, and stepping above the first row
selects the last row of the previous page. The selection stops at the first
and last track. Hold UP or DOWN to jump a page at a time (after 0.5 s, then
every 0.35 s). Tap a row to select it.

In LIBRARY, **K1** moves the selection the same way. LIBRARY switches the
engine to the `browse` knob map, so K1 no longer moves the synth's MORPH
behind the list; K2–K8 are unchanged. On a relative encoder each detent is one
row. On the MPK's absolute knobs every two CC steps is one row, so the knob
stops at its end values (turn it back and on again to keep going). In SONGS,
K1 stays MORPH, so the song list is touch-only there.

The list has fixed **ARTIST**, **TITLE** and **LENGTH** (m:ss) columns. Long
names are cut with `…`. In the USB list, a **STATUS** column shows each
track's copy state:
- `IN LIB`: the library folder holds a file with the same name and size. This
  is checked against the folder itself, after every copy.
- `45%`: the track being copied right now.
- `QUEUED`: waiting in the running COPY ALL.
- `FAILED` / `NO SPACE`: the last copy of this track didn't make it.

| | 1 | 2 | 3 | 4 |
| --- | --- | --- | --- | --- |
| **top row** | PREVIEW / STOP | COPY ALL / CANCEL | SORT | EJECT |
| **bottom row** | LIB / USB | COPY | LOAD RAM | DEL |

- **PREVIEW** plays 25 s of the selected track and turns into **STOP** until
  the preview ends or you tap it.
- **COPY ALL** copies every track on the stick into the library, in list order,
  skipping ones already there. Tap **CANCEL** to stop it. **COPY** copies just
  the selected track.
  - Copies run in the background. The list's title bar shows
    `COPYING 3/12  45%` and **DO NOT REMOVE USB**, with two thin bars under
    them: this file (yellow) and the whole job (green).
  - Each file is written to a hidden temp file and renamed only once it is
    complete, so a cancelled or failed copy never leaves a broken track.
  - The SD card always keeps 200 MB free. COPY ALL copies what fits and
    reports `NO SPACE: N SKIPPED`. A single COPY that wouldn't fit is refused
    before it starts.
- **EJECT** flushes, unmounts and powers off the stick, then shows
  **SAFE TO REMOVE**. If a copy is running, the first tap asks
  (`CANCEL+EJECT`) and the second cancels the copy and ejects once it has
  stopped. A stick that is still busy shows `EJECT FAILED`. An ejected stick
  stays unmounted until you unplug it.

## Pads (MPK Bank A, channel 10)

Deck A is on the top row of pads and deck B on the bottom row. The on-screen
2×4 grid matches the pads 1:1.

| | pad 5 / 1 | pad 6 / 2 | pad 7 / 3 | pad 8 / 4 |
| --- | --- | --- | --- | --- |
| **top row** (notes 40–43) | A PLAY | A CUE | A SYNC | A LOOP |
| **bottom row** (notes 36–39) | B PLAY | B CUE | B SYNC | B LOOP |

## Sampler (MPK Bank B, channel 10)

Eight one-shot slots sit above the transport pads. The on-screen 2×4 mirrors
Bank B with the same row-swap as Bank A (notes 48–51 top, 44–47 bottom).
Empty slots are silent. Tap an empty cell to load a library/USB clip (capped
at ~8 s). Modes per slot: **oneshot** (default, plays once), **gate** (while
held), **loop** (toggle); double-tap a loaded cell to cycle. Shared **SMPL**
level defaults to 80 % and rides the master. Triggers are immediate (no beat
quantize). Slot paths and modes persist in the session.

Other channel-10 notes outside Banks A/B are ignored on this page so they
never fire the drum kit. The keys still play the synth.

- **PLAY:** play / pause, with a 5 ms fade.
- **CUE while paused:** sets the cue at the current position and previews it
  while held. Releasing returns to the cue.
- **CUE while playing:** jumps back to the cue and stops.
- **SYNC:** matches this deck to the other one, at half, normal or double
  time, whichever is closest. It writes the needed amount into this deck's
  TEMPO (a 107 BPM track synced to 120 BPM gets TEMPO +12.1 %), lines up the
  beat phase once, and then keeps following the leader's tempo while the SYNC
  pad is lit. Only one deck follows at a time.
  - Moving this deck's TEMPO knob or slider takes over from the synced value
    and drops out of sync, so you can ease the track back to its own tempo.
  - Pressing SYNC again also drops out and keeps the matched tempo.
- **LOOP, tap: a beat loop that looks backward.** The loop **end** is the
  beat-grid line at or before the moment you press, so the loop repeats what
  you just heard. The start is the end minus the loop length (default 4
  beats). LOOP can't tell a tap from a hold until you let go, so the loop
  starts on release. It lands exactly where it would have been had it started
  at the press: same loop, same place in the beat. Tap LOOP again to exit and
  keep playing from inside the loop.
  - Nothing after the press is ever looped. If you press just before a vocal
    comes in, no amount of HALVE or DOUBLE lets the vocal in. Each wrap's
    crossfade finishes exactly at the loop end.
- **LOOP, hold for 0.3 s or more: capture a loop by hand.** The loop **start**
  is the exact playhead position when you pressed. The deck keeps playing
  normally while you hold, and the LOOP pad reads `A CAPTURE`. On release the
  loop **end** is the exact playhead position at that moment, and the deck
  loops `[start, end)` straight away.
  - There is no beat snapping, so a captured loop can be any length. The loop
    chip shows it in beats, for example `LOOP 3.27`.
  - A capture shorter than 1/32 beat is stretched to 1/32 beat (for example a
    hold while paused).
  - Tap LOOP to exit. A captured loop doesn't change the length of the next
    tap loop.
  - A seek, or CUE pressed before you let go of LOOP, cancels the capture.
- **While previewing with CUE held:** LOOP works over the preview. A tap loop's
  start never goes before the cue point. A hold captures from the previewed
  audio. The press turns the preview into normal playback (like CUE + PLAY),
  so releasing CUE keeps the deck playing and looping instead of snapping back
  to the cue.
- **While a deck is looping, its CUE and SYNC become HALVE and DOUBLE.**
  The labels on screen change to match.
  - The loop end stays fixed and only the start moves. HALVE shortens the loop
    toward the end, and DOUBLE reaches further back into audio already played.
  - Beat loops run from 1/32 to 8 beats. DOUBLE stops at the earliest beat
    line after the track start (or the cue point, for a loop made during a
    preview).
  - Captured loops halve down to 1/32 beat. DOUBLE stops at the track start
    (or the cue point).
  - Every change is crossfaded. Very short loops get a shorter crossfade (at
    most 1/8 of the loop, at least 0.3 ms), so a 1/32 stutter stays sharp
    without clicks.
  - For a stutter build, tap LOOP, then tap HALVE several times.

## Knobs K1–K8 (CC 70–77)

The MPK's top knob row is deck A and the bottom row is deck B. The on-screen
2×4 slider block uses the same order. Double-tap a slider to reset it.

| | K1 / K5 | K2 / K6 | K3 / K7 | K4 / K8 |
| --- | --- | --- | --- | --- |
| **top row** | XFADE | A LEVEL | A FILTER | A TEMPO |
| **bottom row** | MASTER | B LEVEL | B FILTER | B TEMPO |

- **XFADE:** equal-power crossfader, A on the left. It is twice as sensitive
  as the other knobs: the middle half of the travel (about CC 32–96) covers
  the whole fade, so a short flick slams it to one deck.
  - **CC 33 or below:** fully deck A.
  - **CC 95 or above:** fully deck B.
  - **CC 63–65:** exactly 50/50.

  The touch slider works the same way across its middle half, and the bar
  always shows the actual crossfade position. Resets to the centre.
- **LEVEL:** deck volume. Resets to 85.
- **FILTER:** centre is off. Turning left is a low-pass down to 60 Hz and
  turning right is a high-pass up to 8 kHz.
- **TEMPO:** ±16 % varispeed, with a small detent at 0 % (the track's own
  tempo). The knob and the touch slider are **relative**: they move TEMPO by
  however far you turn or drag, starting from the current value.
  - After SYNC sets +12.1 % the knob may still physically sit at 0 %. Turning
    it down eases the deck down from +12.1 %, with no jump.
  - Touching the slider alone changes nothing. Only dragging does.
  - When a knob reaches its end stop, the value catches up with it.
  - SYNC can need more than ±16 %; it can reach about ±41 %, for example
    100 BPM synced to 125 BPM is +25 %. TEMPO then shows the real value with
    the bar pinned at its end. Moving TEMPO only brings it back toward the range.
  - Double-tap the slider to go straight back to 0 %.
- **MASTER:** output level for both decks. Resets to 80 %.

## Deck strip

- **LOAD, single tap:** opens the [track browser](#track-browser-load). On a loaded deck the picker
  opens after the double-tap window (300 ms, the same as slider reset), so a
  double-tap never flashes it open. LOAD lights up while it waits.
- **LOAD, double-tap:** sends that deck back to the start (position 0). If the
  deck is playing it keeps playing from the top.
- **Waveform: drag to seek.** Touch the waveform and drag. A green needle and
  `SEEK m:ss` follow your finger while the deck keeps playing where it was.
  On release the deck jumps there with one short (3 ms) equal-power crossfade.
  A tap without dragging seeks too.
  - Seeking exits any active loop and cancels a LOOP hold in progress.
  - On a synced deck the landing point is nudged by under half a beat so it
    stays on the leader's beat.
- **TEMPO and BPM readouts:** `+12.1%  120.0 (107.0)` means TEMPO is
  +12.1 %, the deck plays at 120.0 BPM, and the track's own tempo is 107.0.
  - Both turn blue while the deck is synced.
  - The BPM shows `-- BPM` while the track is still loading or being analysed,
    and when analysis found no steady pulse. Loops need a beat grid, so they are
  disabled on those tracks.
- **Loop chip** (`LOOP 4`, `LOOP 1/8`, …): shows the loop length. Tap it to set
  the next loop's length (1/4 → 1/2 → 1 → 2 → 4 → 8). HALVE goes down to
  `LOOP 1/32`.
- **Beat boxes:** the four beats of the bar, with the downbeat brighter.

## Track browser (LOAD)

LOAD opens the shared browser over the decks and sliders. The title reads
`LOAD DECK A  18 TRACKS`, and the columns are **ARTIST**, **TITLE**,
**LENGTH** and **DECK**. DECK shows `ON A`, `ON B` or `A+B` for a track that is
already loaded. **TO DECK B** in the title bar switches the target deck.

While the browser is open, **the 8 pads and the on-screen pad grid become
browser buttons**. The grid relabels to match. The deck pads (PLAY / CUE /
SYNC / LOOP) come back as soon as the browser closes. The engine runs the
`dj_browse` knob map meanwhile, so the pads never reach the decks.

| | pad 5 / 1 | pad 6 / 2 | pad 7 / 3 | pad 8 / 4 |
| --- | --- | --- | --- | --- |
| **top row** (notes 40–43) | PAGE UP | UP | DOWN | PAGE DOWN |
| **bottom row** (notes 36–39) | LOAD A/B | PREVIEW / STOP | SORT | CANCEL |

- **LOAD:** loads the selected track into the target deck and closes the
  browser. The label names the deck (`LOAD A`).
- **PREVIEW:** plays 25 s of the selected track, the same preview as LIBRARY,
  through the main output (there is no separate cue output). Press again to
  stop. Loading or cancelling also stops it.
- **SORT:** cycles the sort order. The selected track stays selected.
- **CANCEL:** closes the browser without loading.
- **UP / DOWN / PAGE UP / PAGE DOWN:** move the selection as in LIBRARY, with
  the same page flip at the edges.
- **K1** moves the selection one row at a time, as in LIBRARY. K2–K8 keep
  mixing (A LEVEL, A FILTER, A TEMPO, MASTER, …), so you can keep the mix
  going while you pick. XFADE stays where it was until the browser closes.
- **Touch:** tap a row to select it, then tap it again (or press LOAD) to
  load. UP / DOWN on the right work as everywhere else.

![Track picker](screens/28-dj-picker.png)

## How BPM is detected

The analysis runs on the loader thread right after decode (about 0.1 s per
4-minute track on x86, a few times that on a Pi).

1. **Onset envelope:** the positive log-energy rise in three bands (kick
   below 200 Hz, 200 Hz–2 kHz, hats above 2 kHz). Each band's energy is
   smoothed at 30 Hz before it is sampled every 128 samples, so sustained
   vocals and pads can't alias into fake beats.
2. **Tempo:** a beat comb over 70–176 BPM, in 0.1 BPM steps, scoring the
   normalized autocorrelation at 1, 2, 3 and 4 beats (the envelope's
   0–15 Hz band only). Beat lags ignore swing and syncopation, which move
   off-beats, not beats.
3. **Octave:** a tempo and its double or half are compared with a small
   preference for the faster reading. Swung 16ths at 140–176 are genuinely
   ambiguous with half tempo and may read as 70–88.
4. **Refine:** the beat-frequency Fourier component sets the final tempo
   (to about 0.01 BPM) and the beat phase. Results within 0.04 of a whole
   number snap to it.

Noise, sustained chords and clips under 6 seconds give no grid, and the
readout shows `-- BPM`.

## Why TEMPO is relative

A pickup (soft takeover) knob does nothing until you turn it past the current
value. After a +12 % SYNC with the knob at 0 %, that means turning up to +12 %
first before you can ease down: the wrong way, and you can't see where the knob
is. Relative movement responds immediately in the direction you turn, at the
knob's normal sensitivity, and never jumps. The only cost is that the knob's
position no longer matches the value until it reaches an end stop, and the
screen always shows the real value.

## Why ±16 %

±16 % is the wide range on Pioneer decks. It covers common matches like
107 → 120 (+12.1 %) without changing the knob's scale, and it is a single fixed
mapping, so the bar always shows the truth. One MPK knob step is 0.25 %, about
0.3 BPM at 120, smoothed over 60 ms. Fine moves are easier on the touch slider.
SYNC still works beyond the range rather than refusing.

## Why seeking jumps on release

The deck could follow your finger while you drag, but every move would then be
a separate jump. Several of those a second overlap their crossfades and
stutter, and on a Pi each one is another round trip over the control socket.
One crossfaded jump on release is click-free and costs nothing extra, and the
needle still shows exactly where you will land.

## Not in this version

- Key lock / time-stretch (pitch follows tempo)
- 3-band EQ
- Headphone cue (the HiFiBerry is a single stereo output)
- Jog wheels, nudge, scratching
- Recording the mix
- Editing the beat grid when detection picks the wrong downbeat. Loops are
  disabled on tracks with no grid.
