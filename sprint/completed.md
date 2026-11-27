# Completed

## First CI build of the plugin  [✅ done] (2026-11-27)
The tree had never been built outside the upstream author's machine, and the gaze patch had never been linked.

- **Result:** `gaze-build` run 46073205905 on `gaze-optics` at `a1d993b3` finished green and uploaded artifact
  `cyberpunkvrport-gaze` (64 MB: `cyberpunkvrport.dll`, its PDB, `powrprof.dll`;
  sha256 of the zip `6d9d3c8dfca0103ffa8b96ec6c8fd46acc3813e3532791a59f9e431d5bebaed5`).
- **Implementation:** `.github/workflows/gaze-build.yml` as first written: `cargo xtask sdk`, then CMake with the
  runner's default generator, then the loader. No fix was needed.
- **Facts worth keeping:** `windows-latest` is already Visual Studio 18 / MSVC 19.52 / CMake 4.5, the generator
  xtask hard-codes, so the handoff's generator risk is moot. Cold build is about 19 minutes (Rust half 7m47s).
  Nothing has run in the game yet: this proves compile and link only.

## Gaze UI, calibration and logging  [✅ done] (2026-11-27, built; NOT yet run in the game)
Direction from Gavan, 2026-11-27: no separate gaze menu; calibration in the first-launch setup like the T-pose
one and re-runnable from the settings; options in the existing pages; tell the player to share eye tracking in
SteamVR when nothing arrives; every debug log that could be useful.

- **Result:** `gaze-build` run 46078102651 at `41f311d0` green; artifact `cyberpunkvrport-gaze`
  (sha256 of the zip `2b7250cfe91960837d27e48dcb1fda1158aeb1114b7c244af0264c5717c80e5f`). 50 unit tests.
  The in-game checks are the backlog's first story.
- **Review:** an independent read of the first cut found eight defects, all fixed in `41f311d0` (the worst: a
  run started from the settings read the eyes while still on the button, because the overlay's drawing is
  skipped while the settings window is open; the run now steps only while its lights are drawn).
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
