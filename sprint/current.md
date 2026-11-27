# Current sprint

## Gaze UI, calibration and logging  [🔄 in progress]
Direction from Gavan, 2026-11-27: no separate gaze menu; calibration in the first-launch setup like the T-pose
one and re-runnable from the settings; options in the existing pages; tell the player to share eye tracking in
SteamVR when nothing arrives; every debug log that could be useful.

- **Acceptance:** builds and links on CI (`gaze-build`); the in-game checks are the backlog's first story.
- **Implementation:**
  - Settings in their own file, `config\gaze.ini` (`cvr-gaze/src/settings.rs`, read and written by
    `cvr-xr/src/eye_gaze.rs`). `vrport.ini` is rewritten from known keys on every save
    (`cvr-render/src/live_controls_ui.rs`, `cvr_persist_live_controls_ui_state`), which deleted the first patch's keys.
  - Settings section CONTROLS > EYE TRACKING (`cvr-render/src/overlay_panels.rs`, `eye_tracking_settings`), mirrored
    into the VR menu by the existing recorder.
  - Calibration run: pure state machine `cvr-gaze/src/calibrate.rs` (5 fit + 4 check targets, kept only if better),
    driven on the XR thread in `eye_gaze.rs` (`run_step`), drawn by `cvr-render/src/overlay_gaze.rs` with the
    full-body calibration's painter (`overlay_fbt_helpers.rs`, `painter()`), started from the settings and from
    `cvr-ffi/src/mechanics/lobby_setup.rs` (`gaze_page`). The VR menu shuts for the run (`menu_main.rs`).
  - Status (`eye_gaze::Status`), logging at three levels and the JSONL trace: schema at the top of `eye_gaze.rs`;
    the scanner hook's lines in `cvr-rig/src/vrik/story_attention.rs` (`gaze_log_tick`, `gaze_select_point`).
  - The test-override variables are now really exported (`rust/exported-data.txt`); before, the documented
    no-headset test could not have worked.
- **Tradeoffs:** a file of its own instead of adding fields to the live-controls structs, which are shared with
  the C++ half under size asserts (`LiveControlsValues` 1088 bytes, `LiveControlsUiState` 1536) and would need the
  C++ headers changed in step. Eye tracking defaults ON (was opt-in) so the setup step can appear by itself; it
  asks for the extension only where the runtime lists it. Head-fixed targets, so the true direction needs no world.
- **Local check:** the Rust half type-checks for Windows from Linux in under a minute with stub C tools
  (build scripts only need to succeed for `cargo check`); linking still needs CI.
