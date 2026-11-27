# Backlog

Order is the suggested order. Direction for the three gaze-UI stories came from Gavan on 2026-11-27: no separate
gaze menu; calibration in the first-launch setup like the T-pose one; options scattered into the existing pages.

## Gaze settings survive a settings save  [⬜ todo]
Any save from the F10 overlay or the VR menu rewrites `vrport.ini` from the known keys only
(`cvr_persist_live_controls_ui_state`, `rust/crates/cvr-render/src/live_controls_ui.rs:545`, opened with `"w"`;
its own comment: "a key left out is a key deleted"). `eye_gaze.rs` parses its keys from the file's text, so the
first save deletes `xr_eye_gaze=1` and any `xr_gaze_cal_*` fit.

- **Acceptance:** with `xr_eye_gaze=1` and a custom fit in the file, change any unrelated setting in the overlay;
  the gaze keys are still there afterwards and still in force after a restart.
- **Implementation:** register the gaze keys with the live-controls writer and reader (the path
  `xr_grip_from_fingers` takes: `cvr-settings/src/live_controls.rs`, `live_controls_ui_state.rs`,
  `cvr-render/src/live_controls_ui.rs`, `live_controls_poll.rs`). Prerequisite for the two stories below.

## Gaze options in the existing settings pages  [⬜ todo]
The settings pages are the ImGui panels (`cvr-render/src/overlay_panels.rs`), recorded and mirrored into the VR
menu through `VRSettingsPage` / `VRSettingsEdit`, so one definition serves both.

- **Acceptance:** eye gaze on/off, scanner target follows the eyes, fixation vs follow, and a "recalibrate" button
  appear beside their neighbours (scanner options with the controls, calibration beside the T-pose one on the
  avatar page), in the F10 overlay and in the VR menu, and persist.
- **Tradeoffs:** no new page, by request.

## Gaze calibration step in the first-launch setup  [⬜ todo]
A step after the T-pose page in `cvr-ffi/src/mechanics/lobby_setup.rs`, shown only when the runtime offers
`XR_EXT_eye_gaze_interaction`, and re-runnable from the settings button above.

- **Acceptance:** the step shows targets, samples the raw gaze on each, fits (`cvr_gaze::calib::Calibration::fit`),
  reports the residual, and saves the fit; skipping keeps the measured default. If the extension is offered but no
  gaze arrives, the page tells the player to turn on eye-tracking sharing for streaming in SteamVR (Settings ->
  Steam Link; exact label to be confirmed in the headset) and to dismiss the dashboard.
- **Implementation (proposed):** head-locked targets, so the true direction is known without the world: a pure
  session state machine in `cvr-gaze` (testable off the game), natives shaped like the T-pose ones
  (`VRGazeCalibrationStart / State / Progress`), texts added to `lobby_setup_texts.json`.
- **Open:** what draws a head-locked target in both eyes (the aim-dot path, or the overlay). Needs the game.

## First in-game run of the gaze patch  [⬜ todo]
The checklist in `gaze-optics/gaze-optics.md`, in a COPY of the game folder, with the artifact above.

## Scanner zoom window  [⬜ todo]
The brief's top priority; see `gaze-optics/HANDOFF.md` and `gaze-optics/zoom-reference.md`.

## Object lock for the quickhack panel  [⬜ todo]
See "Known design problem" in `gaze-optics/HANDOFF.md`.
