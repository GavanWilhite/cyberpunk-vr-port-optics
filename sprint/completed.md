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
