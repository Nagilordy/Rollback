# Working on Rollback

Rollback is a Jellyfin client for the PC, written in Rust (`desktop/`, egui and mpv). It has two
builds: the PC app, and the same with the cargo feature `bigpicture` (`desktop/src/big/`, for the TV).
Features that already work must keep working after every change.

## Before every commit

Run what CI runs (`.github/workflows/desktop.yml`), in `desktop/`:

```sh
cargo fmt --check
cargo clippy --locked --profile quick -- -D warnings
cargo test --locked --profile quick
cargo clippy --locked --profile quick --features bigpicture -- -D warnings
cargo test --locked --profile quick --features bigpicture
```

Don't commit if one fails. Never delete, skip or loosen a test to get green; if a test fails, the
change broke a promise, so fix the change (or ask the user if the promise itself should change).

## Keeping working things working

- Change only what the task asks for. Don't remove, rename or "simplify away" existing behaviour,
  settings, fallbacks, platform branches (Linux / Windows / big picture) or log lines unless the user
  asked for it. If a removal looks necessary, say so and ask first.
- Decisions belong in plain functions with tests: playback and picture rules in
  `desktop/src/rules.rs`. The player only carries the answers out. When you fix a bug or add a rule,
  add a test for it in the same commit.
- Without the feature `bigpicture`, nothing of it is in the PC app.
- Packaging scripts can't be unit tested: run the changed part by hand when you can, and keep their
  checks (licence, engine, Dolby Vision step).
- Note user-visible changes in `CHANGELOG.md`. What only a person can check gets a line with an ID in
  `docs/TESTING.md`.
- A reported issue: reproduce it, fix it with a test that fails without the fix, say "Fixes #N".

## Dolby Vision 5 (it broke more than once: read before touching the player or the libraries)

- Never fix a Dolby Vision 5 colour problem by sending those films to the server first: servers can
  show them pink and green too. The fix is the conversion step on the device (FFmpeg's libplacebo
  filter). The exact settings are in `desktop/src/rules.rs`, locked in by its tests: put settings
  there, never in the player.
- Every build must contain that step: the `build-lgpl-libmpv.sh` scripts stop without it, and
  `pack-desktop.sh` and `desktop.yml` check what ships. A new build type needs the same checks before
  it ships.
