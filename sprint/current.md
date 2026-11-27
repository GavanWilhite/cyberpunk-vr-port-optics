# Current sprint

## First CI build of the tree  [🔄 in progress]
The fork has never been built outside the upstream author's machine. Get `cargo xtask build` green on a
GitHub-hosted Windows runner so every later change has a compile-and-link check.

- **Acceptance:** `.github/workflows/build.yml` finishes green on `claude/busy-tesla-n2v607` and uploads
  `cyberpunkvrport.dll`, its PDB and the loader `powrprof.dll` as an artifact.
- **Implementation:** `windows-2025-vs2026` runner (xtask hard-codes the `Visual Studio 18 2026` generator,
  `rust/crates/xtask/src/release.rs`); actions pinned by commit; no caching yet.
- **Tradeoffs:** runs the repo's own `cargo xtask build` rather than a hand-written cmake invocation, so CI and
  a release build cannot drift. Cold build every run until it is green; caching comes after.
