# Handoff: gaze optics patch for the Cyberpunk 2077 VR mod

Written 2026-11-27, for anyone picking this up cold.
Read this first, then in the same folder: `gaze-optics.md` (settings, first-run checklist) and `zoom-reference.md`
(how the prototype's zoom window works, with its values and formulas).

## Goals

A patch for the VR mod that carries the intent of a standalone Godot gaze prototype into the real game.

- **Scope:** scanner mode only. Glance to select which target to quickhack. Zoom for the scanner.
- **The zoom window is the showpiece and is NOT built yet.** It is the top priority.
- **Use built-in effects wherever possible.** The game's own highlight, scan, quickhack list, sounds. No new effects unless there is no built-in one.
- **Test only in a copy of the game folder**, never in a live install.
- **Build without a local toolchain** where possible (see "Building").

## Supply-chain policy

- No compilers or dependency trees on the machine the game runs on, if it can be avoided. Build elsewhere (CI, a
  sandbox) and bring over only the finished DLL with its hash.
- Already-installed packages are fine to use. Anything new is checked before it is installed; do not install
  dependencies without asking first.
- Maturity window before installing: about 7 days for a new version of an established package, about 60 days for a
  brand-new package.
- Python goes through `uv`.
- Statically review the source (repository or package index) of anything fringe, or anything the maturity window is
  unlikely to catch.
- Tools come from their official source only, with the published checksum verified.
- No new plugins, addons or code-bearing dependencies in the project without approval. Assets are data and lower risk.

## Where things are

| Thing | Where |
|---|---|
| The mod (upstream) | https://github.com/dariulone/cyberpunk-vr-port , tag `0.2.5.9` (commit `e1fffa87`, 2026-11-27) |
| This patch | branch `gaze-optics`, commits on tag `0.2.5.9` |
| The prototype | a separate Godot project, not in this repository; what was carried over from it is in the code's defaults and in `zoom-reference.md` |

## State of the patch

Nothing has been run in the game. The DLL builds on CI (`gaze-build`); see `sprint/` for where the work stands.

| Piece | Files | State |
|---|---|---|
| Pure gaze logic: calibration, blink hold, glance-to-select, zoom state machine | `rust/crates/cvr-gaze/` (new crate, zero dependencies) | 35 unit tests pass: `cargo test -p cvr-gaze` runs on any OS |
| Eye gaze from OpenXR | `rust/crates/cvr-xr/src/eye_gaze.rs` (new) | compiles for Windows; never run |
| Call sites for the above | `cvr-xr/src/{lib,cycle,manager_init}.rs`, `cvr-render/src/{xr_manager_loop,cpp_services}.rs` | modeled on the Vive tracker module (`cvr-xr/src/trackers.rs`) |
| Scanner target follows the eyes | `cvr-rig/src/vrik/story_attention.rs`, `xinput.rs` | compiles; never run |
| Steam Frame controller vibration fix | `cvr-xr/src/actions.rs` | compiles; never run |
| Zoom window | only the decision machine, `cvr-gaze/src/zoom.rs` | NOT wired to any picture |
| CI build | `.github/workflows/gaze-build.yml` | untested |
| Notes | `gaze-optics/gaze-optics.md` | |

Settings are in `cyberpunkvrport\config\gaze.ini`, not `vrport.ini` (which deletes keys it does not know on every
save). Eye tracking is on by default and does nothing where the runtime does not offer it. `gaze-optics.md` has the
keys, the calibration, the status values and the logging.

### How glance-to-select works

The game picks the scanned object and its quickhacks from one ray: the targeting system's look-at ray. The mod already
hooks it (`TargetingUser_UpdateLookAtRay`, in `story_attention.rs`) and has `turn_toward()` to turn it onto a world point
for a reaching hand. With the scanner on (`cvr_input_scanner_vision() == 1`), the patch turns it onto the eyes' last
fixation instead. Rules, in `cvr-gaze/src/select.rs`:

- the ray moves when the gaze has rested about 120 ms on a new spot (within 1.5 degrees), not during a jump;
- a blink holds 0.4 s, then the head's ray returns;
- frozen while the hack list is worked: left stick past 0.30 (1.5 s linger) or X held (0.6 s);
- `select_follow=1` makes the ray follow the gaze every tick, for comparison.

### Assumptions that have not been checked

1. The look-at ray's frame is the head's (the mod renders MAIN at the head centre under engine stereo). If selection is
   off by a constant vertical amount, compare with the mod's "gaze centre" offset in `cvr-xr/src/gaze.rs`.
2. The default calibration (from the prototype, `Calibration::FRAME_PROTOTYPE_20261010`) was measured against Godot's head
   camera. The patch measures against OpenXR VIEW space. These should be the same frame.
3. The gaze pose action lives in the mod's main action set and is located against VIEW at the hand sample's time.
4. The Steam Frame profile accepts `/user/hand/{left,right}/output/haptic`. If the runtime refuses, the code falls back
   to the old list and logs it.

### Known design problem

Resting the eyes on the quickhack PANEL (before touching the stick) is also a fixation, so the ray leaves the target and
the list goes away. The proper fix is a lock on the game's object: hold the entity the scanner has, release only on a
rest on another entity. The mod's script-call layer can ask the game (`GetTargetingSystem` / `GetLookAtObject`, used in
`cvr-ffi/src/mechanics/interaction_depth.rs` and `story_attention.rs`). This needs in-game iteration.

## The zoom: what to build

Prototype verdict (headset, 2026-10-10): a WORLD-LOCKED window on the point looked at, both eyes, opened by a short
dwell, closed by looking away. Kept values are the defaults in `cvr-gaze/src/zoom.rs` (dwell 0.2 s in 3 ticks, radius
12 degrees, keep-alive margin 0.35, grace 0.12 s, 4x capped at 10x, a blink is not a look away, anchor leaving the view
closes). Rejected in the prototype: anything that moves or shrinks (afterimages, motion blur, shrinking rings).

Today the mod's scanner zoom is the game's own: left trigger + right stick sends the game's zoom keys
(`send_zoom_key` in `cvr-rig/src/vrik/xinput.rs`), which magnifies the whole view about its centre.

Parts the mod already has:

- **A second camera with a magnification's FOV:** the scope "camera path" in `cvr-ffi/src/mechanics/optics.rs`
  (`place_camera`, component `vr_optics_camera` on the player, `camera_fov(magnification)`). Today it is placed in the
  weapon's sight frame.
- **Its own render surface:** `cvr-render/src/optics_surface.rs` (a 2048-square texture per weapon panel).
- **World-space panels drawn by the headset runtime:** the loading screen's quad (`[space-quad]` in the log,
  `cvr-xr/src/hud_quad.rs`, `vr_panel.rs`).

Plan:
1. Drive `cvr_gaze::zoom::Zoom` each frame: armed = scanner on + left trigger; gaze and eye position in world space;
   hit depth from the game if available, else 10 m.
2. While open, place `vr_optics_camera` at the eyes looking at the anchor, FOV = window angle / magnification.
3. Show that camera's surface on a world-locked quad at the anchor's distance, sized to the 12 degree radius.
4. Sounds: the game's own scanner zoom events on Tick / Open / close.
5. Then per-eye cameras (the prototype found flat mono content readable but "punch deep" stereo better).

Only the optics module headers were read in the first session, not the full code. Read `optics.rs`,
`optics_surface.rs` and `hud_quad.rs` end to end before writing.

Why this needs the game: not memory inspection. A wrong guess here is a black panel or a crash, not a compile error,
and feel can only be tuned in the headset. Expect several build-run-read-log rounds.

## Compatibility with the upstream eye-tracking PRs

PR #288 (eye-tracked foveated DLSS) and #293 (eye-tracked peripheral VRS), same author, 2026-11-25, both C++ against
0.2.45 (`src/Runtimes/EyeGaze.cpp`). They cannot merge into the Rust tree as-is. This patch uses the same extension
(`XR_EXT_eye_gaze_interaction`), profile, pose path and test-override export names
(`CyberpunkVR_TestEyeGazeEnable` 0 real / 1 injected / 2 dropout, `...TanX`, `...TanY`). They publish per-eye screen
offsets; this publishes a calibrated view-space direction. If they are ported, share one action.

## Building

The plugin DLL = Rust static library + a C++ half linked by CMake.

**What worked in the Linux sandbox (Rust half only):**

    rustup toolchain install 1.93.0 --profile minimal -t x86_64-pc-windows-msvc
    cargo install xwin --locked && xwin --accept-license splat --output /tmp/xwin     # Windows SDK + CRT from Microsoft
    # Microsoft's Linux DXC release (DirectXShaderCompiler v1.9.2609, linux_dxc_2026_09_28.x86_x64.tar.gz) -> CVR_DXC
    export CC_x86_64_pc_windows_msvc=clang-cl CXX_x86_64_pc_windows_msvc=clang-cl AR_x86_64_pc_windows_msvc=llvm-lib
    export CFLAGS_x86_64_pc_windows_msvc="--target=x86_64-pc-windows-msvc /imsvc<xwin>/crt/include /imsvc<xwin>/sdk/include/ucrt /imsvc<xwin>/sdk/include/um /imsvc<xwin>/sdk/include/shared /imsvc<xwin>/sdk/include/winrt"
    export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=lld-link
    export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-Lnative=<xwin>/crt/lib/x86_64 -Lnative=<xwin>/sdk/lib/um/x86_64 -Lnative=<xwin>/sdk/lib/ucrt/x86_64"
    cd rust
    cargo check  --locked -p cvr-ffi --features plugin,vrik --target x86_64-pc-windows-msvc    # ~30 s
    cargo build --release --locked -p cvr-ffi --features plugin,vrik --target x86_64-pc-windows-msvc   # ~5 min, cvr_rust.lib
    cargo build --release --locked -p cvr-loader --target x86_64-pc-windows-msvc                # powrprof.dll links

The feature set must be `plugin,vrik` (that is what CMake passes with `CVR_RUST_VRIK=ON`).

**What was not done:** the C++ half. `CMakeLists.txt` fetches OpenXR-SDK, ImGui, pugixml, yaml-cpp, redscript, the
FidelityFX SDK (built as an external project; its shader step runs a Windows-only tool), the NVIDIA DLSS SDK, the ANR
frame-generation release, and uses MASM. Cross-building that from Linux was judged not worth it.

**Recommended route: GitHub Actions on a fork.** Nothing gets installed locally.
1. Fork https://github.com/dariulone/cyberpunk-vr-port.
2. Push branch `gaze-optics` to the fork.
3. Actions tab -> `gaze-build` -> Run workflow. The artifact is `cyberpunkvrport.dll` (+ pdb) and `powrprof.dll`.
4. Known risks in the workflow: the mod's own `cargo xtask build` hard-codes the generator "Visual Studio 18 2026",
   so the workflow calls CMake directly with the runner's default generator; `windows-latest` may need a different
   image or generator flag. The mod's asset archive is not in git, so the workflow builds only the DLLs, not a full
   package.

**Testing the DLL:** copy the game folder (game closed during the copy; it is large -- check free space first; whether
the Steam build launches from a copied folder is unconfirmed), then replace `cyberpunkvrport\cyberpunkvrport.dll` in
the COPY. Never in the live install.

## Other facts

- **Open upstream issues on 0.2.5.x:** hands not tracking (#301), Steam Frame controller vibration (#290 / #303 -- the
  binding list had no haptic output; fixed in this patch, untested), Steam Frame HUD black screen (#289).
- **Mod controls relevant here:** scanner = left hand at the left ear + L3; scanner zoom = left trigger + right stick;
  hack list = left stick up/down; X applies.
- **Measured on:** Steam Frame through SteamVR's OpenXR runtime, game 2.5.

## Suggested order

1. Get a DLL built (fork + Actions). Until then nothing can be tested.
2. First run with `log=1` in `gaze.ini`: follow the checklist in `gaze-optics.md`.
3. Fix whatever the first run shows for gaze input and target selection.
4. Build the zoom window (the priority).
5. Object lock for the quickhack panel problem.
