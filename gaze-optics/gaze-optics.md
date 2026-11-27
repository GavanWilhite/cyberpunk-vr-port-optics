# Gaze optics: eye tracking for the scanner

A patch on cyberpunk-vr-port 0.2.5.9 (branch `gaze-optics`). It carries the intent of the Cyberware prototype
into the port, using what the game and the port already have.

Scope: **scanner mode only; glance to select which target to quickhack; zoom for the scanner.**

## What is in this patch

| Piece | Where | State |
|---|---|---|
| Gaze logic with no game in it: calibration fit, the calibration run, settings text, blink hold, glance-to-select, the zoom's dwell machine | `rust/crates/cvr-gaze` (no dependencies) | 50 unit tests pass (`cargo test -p cvr-gaze`) |
| Eye gaze from OpenXR (`XR_EXT_eye_gaze_interaction`), its settings file, status, log and trace, the calibration run's driver | `rust/crates/cvr-xr/src/eye_gaze.rs` + 5 call sites | builds; **never run** |
| The scanner's target follows the eyes | `cvr-rig/src/vrik/story_attention.rs`, `xinput.rs` | builds; **never run** |
| Settings section (F10 overlay and VR menu, CONTROLS > EYE TRACKING) | `cvr-render/src/overlay_panels.rs` | builds; **never run** |
| Calibration lights and the gaze marker, drawn into both eyes | `cvr-render/src/overlay_gaze.rs` | builds; **never run** |
| Calibration step in the first-launch setup | `cvr-ffi/src/mechanics/lobby_setup.rs` | builds; **never run** |
| Steam Frame controller vibration | `cvr-xr/src/actions.rs` | builds; **never run** |
| Scanner zoom window | not wired (the machine is in `cvr-gaze/src/zoom.rs`) | see "Zoom" |

Nothing here has been run in the game. The DLL builds and links on CI (`.github/workflows/gaze-build.yml`).

## How glance-to-select works

The game picks the scanned object, shows its outline and offers its quickhacks from ONE ray: the targeting system's
look-at ray. The port already hooks it (`TargetingUser_UpdateLookAtRay`) to turn it onto a thing a hand reaches for.
With the scanner up, this patch turns it onto what the eyes rest on instead. Everything after that -- the highlight,
the scan, the quickhack list, the upload -- is the game's own, unchanged. No new effects.

- The ray holds the last **fixation**: it moves when the gaze has rested about 120 ms on a new spot, not during a jump.
- A blink holds the gaze 0.4 s (the prototype's rule), then the head's ray is back.
- While the hack list is worked (left stick, or X held) the target is **frozen**, so the eyes can read the list.
- A reaching hand still comes first. Off the scanner, nothing is touched.

**The first thing to judge in the headset:** resting the eyes on the quickhack PANEL before touching the stick moves
the ray off the target. If that is annoying, the fix is a lock on the game's object (hold the entity the scanner has,
release on a rest on another entity). That needs the game's answer per frame and so has to be built with the game running.
"Target moves: with every glance" (`select_follow=1`) gives the raw follow-the-eyes ray for comparison.

## Settings (`cyberpunkvrport\config\gaze.ini`)

A file of the patch's own. **Not `vrport.ini`:** that file is rewritten from the keys the live controls know every
time any setting is saved, so a key they do not know is deleted. The first patch kept its keys there and lost them
on the first save.

Everything is edited from the port's settings, **CONTROLS > EYE TRACKING**, in the F10 overlay and in the VR menu
(one definition serves both). The file is written whole on every change.

    eye_tracking=1        asks the runtime for eye gaze at the next start, when it offers it (default 1)
    scanner_target=1      the scanner's target follows the eyes
    select_follow=0       0 the target moves when the eyes REST on a new spot; 1 with every glance
    select_dwell_ms=120   how long the eyes rest before the target moves (40..600)
    blink_hold_ms=400     how long the last reading is held through a blink (0..1500)
    calibration=1         0 none, 1 the measured default (Steam Frame, 2026-10-10), 2 your own
    cal_yaw_a/_b/_c, cal_pitch_a/_b/_c, cal_check_deg     your own fit and its error on the check targets
    log=0                 0 quiet, 1 a line a second, 2 also every sample in log\gaze_trace.jsonl
    marker=0              1 draws a ring where the port thinks you look

Eye tracking is ON by default now: on a headset without it the extension is simply not offered and nothing happens.

## Calibration

Nine lights fixed to the head, two metres out, one after another: five for the fit (centre and corners at 12 x 8
degrees), then four check targets (the edge midpoints) the fit never saw. A light is yellow while the eye travels
to it and green while it is read; nothing shrinks or moves. About 15 seconds.

The new fit is kept only if it beats the calibration in use on the check targets, or is within 1.5 degrees there.
A blink pauses a light; it does not fail the run. The run reads the tracker's RAW output, so it measures the
tracker whatever calibration is in force.

The run starts with a second and a half of nothing (time to look up from the button), and it **steps only while
its lights are actually drawn**: the overlay's drawing is skipped while the F10 settings window is open, so the
run waits for the window to close, and gives up after 20 s (`its lights could not be shown`) rather than read eyes
that have nothing to look at. The same guard covers any place where the lights cannot be drawn at all.

Started from two places:
- **First-launch setup** (the lobby's holo), after the height, on a headset whose runtime gives eye tracking.
  If the extension is there but nothing arrives, the page says to share eye tracking in SteamVR
  (Settings > Steam Link) and close the dashboard. The exact label of that SteamVR switch is unconfirmed.
- **CONTROLS > EYE TRACKING > Calibrate eye tracking**, any time. The VR menu closes itself for the run; the F10
  window says to close it and the run waits until you do.

## Status

The settings' first line, and `[eye-gaze]` in the log:

| Status | Meaning |
|---|---|
| Off | switched off in the settings |
| NotOffered | the runtime does not list the extension |
| Unsupported | the extension is listed but the system reports no eye tracking |
| Refused | the action, binding or space was refused (the log has the result code) |
| Waiting | set up, and no sample yet: sharing off, dashboard open, no focus |
| Tracking | samples arrive |
| Lost | samples arrived and have stopped for over a second |

## Logging

`cyberpunkvrport\log\cyberpunkvrport.log`, lines tagged `[eye-gaze]` (the tracker) and `[gaze-select]` (the
scanner's target).

- **Always:** the settings read; the runtime's eye-related extensions; `supportsEyeGazeInteraction`; the action,
  binding suggestion and space with their result codes; the first sample and how long it took; a "what to check"
  line after 8 s of silence; every calibration run with each target's raw reading and the fits' errors; every
  settings change.
- **`log=1`:** every change of the action's active state, of the location flags, of the result codes, of the bound
  interaction profile and of the source (eye / hold / none); a line a second with the rates and the last raw and
  corrected angles; the scanner going up and down; each target selected, moved, lost, frozen; a line a second
  with what the look-at hook did (turned / no point / not the player's ray / refused).
- **`log=2`:** all of that plus `log\gaze_trace.jsonl`: one JSON object a line with `t` (ms) and `ev`
  (`start`, `sample`, `state`, `cal`, `select`, `turn`, `settings`, `cap`). Every sample is a line, so it stops
  at 48 MB. The file is started fresh once per run of the game and added to after that. The schema is at the top of `cvr-xr/src/eye_gaze.rs`.

The **marker** is the fastest check in the headset: a cyan ring on the corrected gaze (yellow while held through a
blink) and a grey dot on the raw reading. If the ring sits on what you look at, calibration is good.

## First run, in order

1. Set `log=1` (settings, or `gaze.ini`). Start. In the log look for `[eye-gaze]`: the extension available,
   `supportsEyeGazeInteraction = true`, `suggest bindings ... -> SUCCESS`, `gaze space created`, then
   `THE EYES ARE TRACKED`. A `NO SAMPLE after 8 s` line means the runtime is not passing the eyes on.
   The prototype found gaze only arrives once the SteamVR dashboard is dismissed.
2. Turn the marker on and look around: the ring should follow the eyes, right and up positive.
3. Calibrate; read the two error numbers. Under about 1 degree on the check targets is good.
4. Scanner up: the highlight should land on what you look at, not the head's centre. `[gaze-select]` lines say
   what the target did and why.
5. Vertical offset: the port keeps a "gaze centre" for asymmetric lenses (`cvr-xr/src/gaze.rs`). If the selection
   is high or low by a fixed amount while the marker is right, the look-at ray's frame is not the head's.
6. Vibration: `OpenXRManager[Input]: suggest bindings /interaction_profiles/valve/frame_controller_valve -> 0 (count=26)`
   means the haptic outputs took. A negative result followed by `suggested without them` means the runtime does not
   offer haptics on that profile under that path.

Without a headset: PR #288's test override is exported under the same names -- set `CyberpunkVR_TestEyeGazeEnable`
to 1 and `CyberpunkVR_TestEyeGazeTanX/TanY` to the ray's tangents (2 = a dropout). It drives the calibration run too.

## Zoom

Today the scanner's zoom in the port is the game's own (left trigger + right stick sends the game's zoom keys): it
magnifies the whole view about its centre. The prototype's verdict was a WORLD-LOCKED window on the point looked at,
both eyes, opened by a short dwell, closed by looking away.

`cvr-gaze/src/zoom.rs` is that decision machine with the prototype's kept values (dwell 0.2 s in 3 ticks, radius 12
degrees, keep-alive margin 0.35, grace 0.12 s, 4x capped at 10x, blink is not a look away, anchor out of view closes).

What it still needs is the picture, from parts the port has:
- the scope camera path (`cvr-ffi/src/mechanics/optics.rs`: `vr_optics_camera`, a second camera with a
  magnification's FOV, rendered to its own surface, `cvr-render/src/optics_surface.rs`) -- placed at the eyes looking
  at the anchor instead of on a weapon's sight line;
- a world-space panel to show it on: either a quad layer like the loading screen's (`[space-quad]`), or a panel
  mesh in the port's archive.
Both need the game running to build and judge. The archive is not in git (it ships in the release zip).

## With PR #288 / #293 (eye-tracked foveated DLSS / VRS)

Both are C++ against 0.2.45 (`src/Runtimes/EyeGaze.cpp`) and cannot merge into the Rust tree as they are. This patch
uses the same extension, profile (`/interaction_profiles/ext/eye_gaze_interaction`), pose path
(`/user/eyes_ext/input/gaze_ext/pose`) and test-override export names. They publish per-eye screen offsets for
foveation; this publishes a calibrated direction. When that work is ported, one action can feed both. Note two
modules creating an action for the same binding in one action set is fine, but the extension must be requested once.

## Building

The Rust half was checked from Linux (clang-cl + the Windows SDK headers + Microsoft's Linux DXC). The DLL also has
a C++ half (CMake: ImGui, OpenXR loader, pugixml, yaml-cpp, FidelityFX SDK, the DLSS SDK, MASM thunks) that was not
cross-built. `.github/workflows/gaze-build.yml` builds it on a GitHub Windows runner so nothing is installed on a
gaming PC; it is untested. Test only in a COPY of the game folder.
