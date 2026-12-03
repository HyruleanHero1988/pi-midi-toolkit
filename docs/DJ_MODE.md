# PiDI DJ mode

Two decks, **A** and **B**, each playing a track from the library out of RAM.
Each deck has play/pause, cue, level, a one-knob filter, ±8 % tempo
(varispeed, so pitch follows), SYNC, beat loops with rolls, and a waveform you
can drag to seek. An equal-power crossfader mixes the two decks to the single
stereo output.

The engine (`jambox-engine`) does all the audio, beat analysis, and MPK pad
and knob handling. The PiDI screen is a touch remote for it.

## How to open it

1. From **HOME**, tap the **DJ** tile.
2. Tap **LOAD** on a deck and pick a track. The list is the same one LIBRARY
   is browsing (local library or USB). The track is decoded into RAM (up to
   15 minutes) and analysed for BPM and the beat grid in the background, so
   pulling the USB stick afterwards is fine.
3. Decks keep playing when you leave the page.

![DJ page](screens/28-dj.png)

## Pads (MPK Bank A, channel 10)

Deck A is on the top row of pads and deck B on the bottom row. The on-screen
2×4 grid matches the pads 1:1.

| | pad 5 / 1 | pad 6 / 2 | pad 7 / 3 | pad 8 / 4 |
| --- | --- | --- | --- | --- |
| **top row** (notes 40–43) | A PLAY | A CUE | A SYNC | A LOOP |
| **bottom row** (notes 36–39) | B PLAY | B CUE | B SYNC | B LOOP |

Other channel-10 notes are ignored on this page so they never fire the drum
kit. The keys still play the synth.

- **PLAY:** play / pause, with a 5 ms fade.
- **CUE while paused:** sets the cue at the current position and previews it
  while held. Releasing returns to the cue.
- **CUE while playing:** jumps back to the cue and stops.
- **SYNC:** this deck follows the other deck's tempo and beat phase, at half,
  normal or double time, whichever is closest. Only one deck follows at a
  time. Press again to release.
- **LOOP, tap:** latches a loop at the deck's loop length (default 4 beats).
  The loop starts on the beat grid at or before the playhead, so engaging never
  jumps. Tap again to exit and keep playing from inside the loop.
- **LOOP, hold for 0.3 s or more:** a roll. On release the deck picks up where
  the track would have been had it kept playing, so it stays on the beat.
- **While a deck is looping, its CUE and SYNC become HALVE and DOUBLE**
  (1/16 to 8 beats). The labels on screen change to match. The loop start
  stays fixed on the grid and every length change is crossfaded.
  For a stutter build, hold LOOP, then tap HALVE several times, then let go.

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
- **TEMPO:** ±8 %, with the centre at 0 %. A synced deck ignores its own
  TEMPO and follows the leader.
- **MASTER:** output level for both decks. Resets to 80 %.

## Deck strip

- **LOAD, single tap:** opens the track picker. On a loaded deck the picker
  opens after the double-tap window (300 ms, the same as slider reset), so a
  double-tap never flashes it open. LOAD lights up while it waits.
- **LOAD, double-tap:** sends that deck back to the start (position 0). If the
  deck is playing it keeps playing from the top.
- **Waveform: drag to seek.** Touch the waveform and drag. A green needle and
  `SEEK m:ss` follow your finger while the deck keeps playing where it was.
  On release the deck jumps there with one short (3 ms) equal-power crossfade.
  A tap without dragging seeks too.
  - Seeking exits any active loop or roll. A roll does not slip back afterwards.
  - On a synced deck the landing point is nudged by under half a beat so it
    stays on the leader's beat.
- **BPM readout:** the deck's tempo as you hear it, which is the detected
  BPM × the TEMPO setting. `SYNC` means the deck is following the other one.
  It shows `-- BPM` while the track is still loading or being analysed, and
  when analysis found no steady pulse. Loops need a beat grid, so they are
  disabled on those tracks.
- **Loop chip** (`LOOP 4`, `LOOP 1/8`, …): shows the loop length. Tap it to set
  the next loop's length (1/4 → 1/2 → 1 → 2 → 4 → 8).
- **Beat boxes:** the four beats of the bar, with the downbeat brighter.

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
