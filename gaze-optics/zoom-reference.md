# Zoom reference: how the prototype's zoom window works

Everything needed to rebuild the gaze zoom without the Godot prototype. Values are the ones kept after its headset
rounds (2026-10-10, Steam Frame, real eye tracking). The decision logic (dwell, keep-alive, grace, close) is already
ported in `rust/crates/cvr-gaze/src/zoom.rs`; this file covers that plus the PICTURE, which is not ported.

## Verdicts from the headset

- **World-locked is the model.** The window is pinned to the world point looked at. Gaze-following was usable once
  calibrated but "definitely" worse; keep it only as a toggle.
- **Both eyes.** One-eye zoom was disorienting.
- **Nothing moves or shrinks to signal state.** No afterimages, motion blur or shrinking rings. Warnings are a colour
  change and a fade only.
- **No stark circle while looking around.** The frame stays hidden until the gaze rests.
- **Outer ring only** for the frame; no inner ring.
- **The open should read as a continuous zoom, not a pop.**

## Life cycle

States: closed, dwelling, open, grace, closing.

1. **Armed** while the zoom input is active (in the game: scanner up + the scanner's zoom input).
2. **Rest test:** the gaze direction is low-passed (0.04 s) and counts as resting below 15 deg/s.
3. **Dwell 0.2 s, in 3 ticks.** The frame appears the moment the gaze rests, at 35 % opacity, and steps up per tick.
   Nothing travels around the ring.
4. **Open** on the world point under the gaze: first hit along the gaze ray out to 200 m, else 10 m along it.
   Targets without collision were tested by their bounds so the anchor does not land on the wall behind them.
5. **Keep-alive zone** = window radius x (1 + 0.35), measured around the (slid) window centre. The ring sits inside
   the zone, so glancing at the ring does not close the window.
6. **Grace 0.12 s** outside the zone (warning shows), then close; the dwell starts over while still armed.
7. **Also closes** when the input is released, or the anchor leaves the field of view.
8. **A blink is not a look away.**

## Geometry

- **Window radius:** 12 degrees of visual angle (16 was tried and cut to "3/4 as big").
- **Magnification M:** 4x default, capped at 10x (the optics tier), changed by stick or wheel.
- **True magnification:** the window spans 2R of the view and shows a world slice of 2R / M. So the zoom camera's
  field of view is

      fov = (2 x R) / M x overrender x 1.02

- **Over-render:** `overrender = 1 + follow_amount` (follow_amount 0.6). The camera renders a wider picture than the
  window shows, so the window can slide over it without the picture moving. Render size 768 px for the window span,
  scaled by the over-render.
- **The zoom cameras are FIXED on the anchor while open.** Neither this frame's gaze nor head pose can jitter the
  magnified image. Only the window (a crop) moves.
- **The window is sampled by DIRECTION, not by position on a quad:** for each pixel, take the eye's view direction,
  find it in the fixed magnified picture. This makes the slide a pure crop, keeps both eyes on the same crop, and is
  exact in tangent space.

## Depth (the part that took the most rounds)

- **The frame and window sit at the anchor's real distance**, so the eyes converge on the real point ("punch deep").
  A window at a fixed 1 m read as a flat picture.
- **Depth push 1.5:** frame and scene are both placed at anchor distance x 1.5. Clamp 0.5 m to 150 m.
- **One camera per eye**, each at its own eye position, both aimed at the anchor.
- **Eye spacing divided by M.** Magnifying multiplies stereo disparity by M, which makes everything read M times
  closer. Shrinking the virtual eye spacing to `ipd x (stereo_depth_scale / M)` (scale 1.0) cancels that, so depth
  through the window matches the world:

      mid      = (eye_left + eye_right) / 2
      eye_pos  = mid + (eye - mid) x (1 / M)
      aim      = normalize(anchor - eye_pos)

- **The anchor lands at zero disparity.** A vergence bug here was found and fixed in the prototype; check this first
  if the window looks doubled.
- Alternatives that exist as toggles: window at a fixed 2 m, or at infinity (parallel vergence).

## The glide (window follows the gaze inside the picture)

The window slides up to 60 % of its radius toward the gaze, as a porthole over the fixed picture.

- Gaze offset from the anchor, in head-local yaw/pitch, low-passed with a 0.08 s time constant.
- No dead zone. Target = that offset, capped at `0.6 x R`.
- **Retarget threshold 0.4 degrees:** the target only changes once the filtered gaze has moved that far from it.
  This gates only the START of a glide; while the window is still moving (more than 0.3 degrees from its target) the
  target tracks the filtered gaze, otherwise it settles one threshold short.
- **Critically damped spring, 90 % of a step in 0.25 s**, no overshoot:

      omega  = 3.9 / 0.25
      x      = omega x dt
      decay  = 1 / (1 + x + 0.48 x^2 + 0.235 x^3)
      change = slide - target
      temp   = (vel + omega x change) x dt
      vel    = (vel - omega x temp) x decay
      slide  = target + (change + temp) x decay

## Opening and closing (three clocks)

- **Window alpha:** fades in over 0.08 s (smoothstep), so it is visible at about 1x almost at once.
- **Pixelate-in:** over 0.12 s the picture resolves from 12 cells across the window, doubling in steps up to full
  resolution. Steps, not a continuous scale.
- **Magnification:** travels 1x to M over 0.45 s with a cubic ease-out, interpolated in log space so the perceived
  zoom rate is even: `mag_now = M ^ ease(t)`.
- **Close:** zoom and alpha fall together over 0.15 s, log-interpolated.
- **Stick / wheel changes** ease toward the new target with a 0.15 s time constant.

## Calibration and tracker facts

- Steam Frame gaze arrives through `XR_EXT_eye_gaze_interaction` once the SteamVR dashboard is dismissed.
- Raw error measured: about 2.5 degrees high, 15 % vertical gain error, slight cross-talk. A four-corner, two-pass
  affine fit brought the residual to 0.3 degrees (the default in `cvr-gaze/src/calib.rs`).
- Fixation jitter: 0.07 degrees per frame at 90 Hz, so no smoothing is needed on the gaze itself.

## Not judged or not done in the prototype

- A lens-warp mode (full M at the centre easing to 1x at the rim, no hard ring) exists but was never judged.
- Gaze latency over streaming was never measured.
- Sounds: the prototype played the game's own scanner, zoom and tag sounds; in the game these are already there.

## Other prototype features, outside this patch's scope

- Glance-to-reveal HUD: elements stay faint until glanced at near their edge of the view.
- An aperture halo at the edge of the visual range, with extra gauges (range to the gaze point, zoom level).
- A glint ring that rises as the gaze approaches a target and fades as it arrives.
- Pixelate and refocus effects where a fast eye movement lands (on landing only, never mid-movement).
- Parked: smart-weapon lock by gaze on an entity, not a point, so rounds still curve around cover.
