# Rollback for the PC

A new Rollback, written from scratch in Rust for the mouse and keyboard: a client for
[Jellyfin](https://jellyfin.org) that opens at once and keeps up with you.

Made for Jellyfin **12.4**.

## What's in it

- Home (Continue Watching, Recently Added), libraries as posters or a list with sorting and
  filters, film, show, season, episode, artist, album and person pages, search,
  collections, favourites, star ratings, watched marks.
- Playback with mpv: the original file whenever this PC can play it, the server's converted version
  when it can't or when you pick a smaller quality. Sound and subtitle choice, skip intro, Up next,
  autoplay, a queue, music.
- Sign in with a password or Quick Connect; servers on your network are found by themselves.
- Your own Jellyfin settings (languages, subtitles, autoplay). Administrators can also edit an
  item's details, scan libraries and see running tasks. Everything else opens Jellyfin's dashboard.

Not in it yet: controllers (but see Big picture below), Watch together, downloads, real HDR output (HDR and Dolby Vision
are converted to normal colours on this PC).

## Keys

| Key | What it does |
|---|---|
| `Ctrl` `F` or `/` | search |
| `Ctrl` `+` / `-` / `0` | larger / smaller / normal size |
| `F11` | full screen |
| `Esc`, `Backspace`, `Alt` `←`, mouse back | back |
| `Space` or `K` | play / pause |
| `←` `→` or `J` `L` | 10 seconds back / forward |
| `↑` `↓`, `M` | volume, mute |
| `S` | subtitles on / off |
| `N` | next |
| `F` | full screen while playing |

## Big picture

The same app with a mode for the TV, in its own AppImage (`Rollback-BigPicture-x86_64.AppImage`) with
its own settings and sign-in. It opens in big picture; Settings → Desktop view is the PC app.

| Controller | Keyboard | What it does |
|---|---|---|
| D-pad, left stick | arrows | walk; left from the edge opens the menu |
| A / Cross | `Enter` | open, play; while playing: pause, or Skip intro / Play now |
| B / Circle | `Esc`, `Backspace` | back; in the player: hide the controls, then stop |
| Y / Triangle | `Tab` | everything you can do with what's selected |
| X / Square | `Backspace` | delete a letter |
| Start | `Space` | play / pause; in the desktop view: big picture |
| LB, RB | `Page Up`, `Page Down` | 10 seconds back / forward |
| LT, RT | `F7`, `F9` | previous / next |

In Steam: *Games → Add a Non-Steam Game* and pick the AppImage.

## Build it

Rust (stable) and, to play anything, libmpv: `libmpv2` on Ubuntu / Debian, `mpv-libs` on Fedora, or
`libmpv-2.dll` next to `rollback.exe` on Windows.

```sh
cargo run --release
```

With big picture: `--features bigpicture` (needs `libudev-dev` on Ubuntu / Debian). Without it, nothing of
it is in the app; check both before a commit.

For working on it, `cargo build --profile quick` is nearly as fast to run and much faster to build.
Before a commit: `./check.sh` in the main folder (`git config core.hooksPath .githooks` makes it run by
itself and refuse a commit that breaks something).

The ready-made Windows installer and Linux AppImage come from
[`desktop.yml`](../.github/workflows/desktop.yml), with Rollback's own LGPL video engine inside.

## When Jellyfin updates

Rollback uses only Jellyfin's documented calls, ignores anything in an answer it doesn't know, copes
with anything missing, and falls back to the older form of a call where there is one. To check a
server by hand:

```sh
rollback --check-server https://my.server NAME PASSWORD
```

It tries every call Rollback makes and says which failed. It changes one title's watched mark and
favourite and one of your settings and puts them back, and reports that title as played for a moment.
`desktop.yml` runs the same against Jellyfin 12.4 and the newest version on
every change, and every Monday against Jellyfin's unstable build.

## Where things are

| File | |
|---|---|
| `src/rules.rs` | what plays, how, and when: plain functions with tests (Dolby Vision 5 is locked in here) |
| `src/api.rs`, `src/model.rs` | Jellyfin's calls and answers |
| `src/store.rs`, `src/images.rs` | what's kept on disk, loading in the background, pictures |
| `src/ui.rs`, `src/pages.rs`, `src/app.rs` | the look, the pages, the window |
| `src/player.rs`, `src/mpv.rs` | the player and its engine |
| `src/big/` | big picture: moving around (`focus.rs`), controllers (`input.rs`), pages, player, sign-in |
| `src/signin.rs`, `src/settings.rs`, `src/check.rs` | signing in, settings, `--check-server` |

For a bug report: `ROLLBACK_LOG=v rollback` prints what the video engine does.
