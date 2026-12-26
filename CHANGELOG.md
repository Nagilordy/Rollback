# Changelog

What changed in each version of Rollback. Newest first.

## 1.0.0-alpha.2 (in progress)

Fixes for what was reported in alpha.1.

- **Big Picture: one press moves one tile.** A single press of the d-pad or the stick jumped over
  several tiles. Now each press moves once, and holding a direction still scrolls. (#10)

- **An empty season no longer closes the app.** Pressing Play on a season without episodes now says
  "There's nothing to play here." (#2)

- **AV1 videos show their picture again.** On some graphics cards they played all green. AV1 is now
  decoded by the processor; every other format stays on the graphics card. (#12)

- **A lost connection no longer counts as watched to the end.** Rollback keeps your place and goes on
  there by itself when the server answers. If it doesn't, it says so, and the place stays. (#3)

- **Big Picture: a new bar on the left, with a new logo.** Closed, it shows only the logo, never a
  cut-off name. Opened, the full name fades in next to it. Settings now always stands at the
  bottom, and the place you're in is marked.

## 1.0.0-alpha.1

- **A new Rollback for the PC, written from scratch.** Made for mouse and keyboard with a new
  design (libraries on the left, posters and pages on the right), in Rust so it
  starts and scrolls without waiting. It works with Jellyfin 12.4: browse, search, play, resume,
  sound and subtitles, Up next, music, ratings, editing details. Not in it yet:
  controllers (but see Big picture), Watch together, downloads, real HDR output.

- **No title bar.** The design goes up to the window's edge. Drag the top to move the window,
  double-click it to maximize, pull any edge to resize; minimize, maximize and close are in
  the top right corner (during a film they hide together with the controls). The window has
  round corners, and square ones when it's maximized or full screen.

- **Big picture, for the TV: an app of its own to try.** `Rollback-BigPicture-x86_64.AppImage` is
  the PC app with a second face for the couch: large cards for what you were watching, pages that
  slide up over a film's artwork, a rail on the left that unfolds, letters on screen for
  searching, and a player made for a controller (or a keyboard, or a remote). Sign in with Quick
  Connect. It keeps its own settings next to the PC app's; deleting it leaves the PC app as it is.

- **No playlists.** The PC app no longer shows, makes or changes playlists: they are gone from
  the sidebar, the menus and the search. Playlists on your Jellyfin server stay there untouched.

- **A larger sidebar.** The search, the menu on the left with its pictures and names, and your
  profile picture are bigger, so they read well in a smaller window too. The rest of the design
  is unchanged.

- **Ready for Jellyfin's next versions.** Every call the new app makes is tried against the
  newest Jellyfin on every change and against its unstable build every week.
