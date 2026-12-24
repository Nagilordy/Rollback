# Working on Rollback

Rollback is a Jellyfin client for the PC, written in Rust (`desktop/`, egui and mpv). It has two
builds: the PC app, and the same with the cargo feature `bigpicture` (`desktop/src/big/`, for the TV).
Features that already work must keep working after every change.

## Before every commit

In a fresh copy, once: `git config core.hooksPath .githooks`. From then on `./check.sh` runs by itself
before each commit and refuses it when something broke. It does what CI does
(`.github/workflows/desktop.yml`): formatting, lints and tests for **both** apps, and
`desktop/tools/guard.py`, which says no when a test, a Dolby Vision check or the separation of the two
apps got lost. Big Picture's part needs `libudev-dev`.

- Never get past it: no `git commit --no-verify`, no deleted, skipped or loosened test, no change to
  the guard to get green. A failing test means that the change broke a promise: fix the change (or ask
  the user if the promise itself should change).
- `desktop/promises.txt` lists every test. New ones are added with `python3 desktop/tools/guard.py --add`.
  Giving one up needs the user's yes and a line `gone name: reason`.

## Fixing or adding something

1. One issue at a time, one commit for each, so a bad fix can be taken back alone (`git revert`).
2. Before changing a function, look at everything that uses it, in the PC app **and** in `src/big/`.
   If what works today has no test there, write that test first and see it pass on the old code.
3. For a bug: write the test that fails, then the fix. Both go in the same commit.
4. Read your own diff before the commit. Every changed line has to be needed for the issue; tidying up
   other code is a task of its own that the user asks for.
5. If the look could have changed, take a screenshot before and after and compare the pages that
   weren't meant to change.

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
- Every build must contain that step: the Linux `build-lgpl-libmpv.sh` stops without it, and
  `pack-desktop.sh` (Linux) and `desktop.yml` (Windows) check what ships. A new build type needs the same checks before
  it ships.
