# Gaze optics: eye tracking for the scanner

A patch on cyberpunk-vr-port 0.2.5.9 (branch `gaze-optics`). It carries the intent of the Cyberware prototype
into the port, using what the game and the port already have.

Scope: **scanner mode only; glance to select which target to quickhack; zoom for the scanner.**

## What is in this patch

| Piece | Where | State |
|---|---|---|
| Gaze logic with no game in it: calibration, blink hold, glance-to-select, the zoom's dwell machine | `rust/crates/cvr-gaze` (new, no dependencies) | 35 unit tests pass (`cargo test -p cvr-gaze`) |
| Eye gaze from OpenXR (`XR_EXT_eye_gaze_interaction`) | `rust/crates/cvr-xr/src/eye_gaze.rs` (new) + 5 call sites | compiles for Windows; **never run** |
| The scanner's target follows the eyes | `cvr-rig/src/vrik/story_attention.rs`, `xinput.rs` | compiles; **never run** |
| Steam Frame controller vibration | `cvr-xr/src/actions.rs` | compiles; **never run** |
| Scanner zoom window | not wired (the machine is in `cvr-gaze/src/zoom.rs`) | see "Zoom" |

Nothing here has been run in the game. The whole Rust side type-checks for `x86_64-pc-windows-msvc`; the DLL itself
was not linked (see "Building").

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
`xr_gaze_select_follow=1` gives the raw follow-the-eyes ray for comparison.

## Settings (`cyberpunkvrport\config\vrport.ini`)

    xr_eye_gaze=1               everything below needs this; without it the patch does nothing
    xr_gaze_scanner_target=1    default 1
    xr_gaze_select_follow=0     default 0 (fixation); 1 = the ray on the gaze every tick
    xr_gaze_calibration=1       default 1: the prototype's measured fit; 0 = none
    xr_gaze_cal_yaw_a/_b/_c, xr_gaze_cal_pitch_a/_b/_c    your own fit (degrees)
    xr_gaze_log=1               one line a second in the port's log

The default calibration is the four-corner fit from the prototype (2026-10-10, residual 0.3 degrees). It was measured
against Godot's head camera; the port measures against OpenXR's VIEW space, which should be the same frame. If the
selection sits consistently off, try `xr_gaze_calibration=0` and compare.

## First run, in order

1. `xr_eye_gaze=1`, `xr_gaze_log=1`. Start. In `cyberpunkvrport\log\cyberpunkvrport.log` look for `[eye-gaze]`:
   the extension available, `suggest bindings ... -> 0`, `gaze space created`, then `the eyes are tracked`.
   The prototype found gaze only arrives once the SteamVR dashboard is dismissed.
2. Look around with the log on: `raw yaw/pitch` should follow the eyes, right and up positive.
3. Scanner up: the highlight should land on what you look at, not the head's centre.
4. Vertical offset: the port keeps a "gaze centre" for asymmetric lenses (`cvr-xr/src/gaze.rs`). If the selection is
   high or low by a fixed amount, that offset and this patch's assumption (the look-at ray's frame = the head's) disagree.
5. Vibration: `OpenXRManager[Input]: suggest bindings /interaction_profiles/valve/frame_controller_valve -> 0 (count=26)`
   and a `bound outputs ... count=2` line mean it took. A negative result followed by `suggested without them` means
   the runtime does not offer haptics on that profile under that path.

Without a headset: PR #288's test override is here under the same names -- set the exported
`CyberpunkVR_TestEyeGazeEnable` to 1 and `CyberpunkVR_TestEyeGazeTanX/TanY` to the ray's tangents (2 = a dropout).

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
