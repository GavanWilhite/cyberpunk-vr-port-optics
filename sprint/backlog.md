# Backlog

Order is the suggested order.

## First in-game run of the gaze patch  [⬜ todo]
The checklist in `gaze-optics/gaze-optics.md`, in a COPY of the game folder, with the latest `gaze-build` artifact.
Everything in `sprint/current.md` is unverified until this happens. Things only the headset can settle:

- whether the calibration lights and the marker draw in the lobby (they use the overlay's background list, as the
  full-body calibration's helpers do in game);
- whether the lobby's setup page appears after the height and its rows read well;
- the exact label of SteamVR's eye-tracking sharing switch (the texts say "Settings > Steam Link");
- whether the settings section mirrors cleanly into the VR menu (status text, combos, the button);
- the look-at ray's frame (assumption 1 in `gaze-optics/HANDOFF.md`).

## Translate the eye-tracking setup texts  [⬜ todo]
`lobby_setup_texts.json` has the `gaze*` keys in English only; other languages fall back to English per key.

## Scanner zoom window  [⬜ todo]
The brief's top priority; see `gaze-optics/HANDOFF.md` and `gaze-optics/zoom-reference.md`.

## Object lock for the quickhack panel  [⬜ todo]
See "Known design problem" in `gaze-optics/HANDOFF.md`.
