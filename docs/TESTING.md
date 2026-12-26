# Testing Rollback

**The rule: what we build, we test.** Every fix and every new feature comes with an automated test
when a computer can check it, and with a line in the test plan below when only a person can
(colours, smoothness, how a controller feels).

| Layer | When | What it catches |
|---|---|---|
| Automated tests (`./check.sh`) | before every commit, and every upload | a rule or decision that changed, in either app |
| The guard (`desktop/tools/guard.py`, part of `./check.sh`) | the same | a test, a safety check or the separation of the two apps that got lost |
| Server check (`--check-server`) | every change, and every Monday | a call that a new Jellyfin version no longer answers |
| Build checks (`desktop.yml`, `pack-desktop.sh`) | every build | a missing engine part, the Dolby Vision step missing, a licence problem |
| Test plan (this page) | before a release | what only a person can see |

## Test plan

**PC** = a Windows or Linux PC with mouse and keyboard. **TV** = big picture, with a controller.

| ID | Where | Why | Do this | You should see |
|---|---|---|---|---|
| D2 | PC | the design | start Rollback, open Home, a library, a film, a show and an album | they look like the design; text is sharp; nothing cut off when the window is made smaller |
| D3 | PC | snappy | scroll quickly through the largest library, open and close pages | no stutter, and pages you've seen before appear at once |
| D4 | PC | playback on a real graphics card | play a film and an episode; jump around, change sound, subtitles and quality, go full screen | picture and sound each time, and stopping halfway resumes there |
| D5 | PC | Dolby Vision 5 and HDR colours | play a Dolby Vision 5 film and an HDR film | normal colours: not pink or green, not grey |
| D6 | PC | Up next | let an episode run to its end | the Up next card, then the next episode starts by itself |
| D7 | PC | the Windows installer | install RollbackPCSetup.exe, start Rollback from the Start menu, then uninstall it | it installs without asking for administrator rights, works, and is gone afterwards |
| D8 | PC | the window without a title bar | move the window by its top, pull its edges and corners, double-click the top, use the three buttons top right, also during a film | the window follows, nothing on the page is clicked or scrolled by it, and the buttons are always there (during a film they hide with the controls) |
| D9 | PC | the window's round corners | look at the window's four corners in front of something bright, on Home and during a film; then maximize it and go full screen | round and smooth with the desktop behind them, no black tips; square when maximized or full screen |
| D10 | TV | big picture with a real controller | start Rollback-BigPicture-x86_64.AppImage with a controller connected (also from Steam, in Gaming Mode), walk through Home, a library, a show and the search, play an episode, change its subtitles, go back out | every press does one thing, never two; the selection is always in sight; text reads well from the couch |
| D11 | PC | big picture next to the PC app | use the PC app and the big picture AppImage in turns, then delete the big picture one | each stays signed in, and the PC app is as it was |
| D12 | PC, TV | AV1 on a real graphics card | play an AV1 episode and jump around, then an H.264 or HEVC one | normal pictures, never all green, and no stutter |
| D13 | PC, TV | a lost connection | in the middle of a film, disconnect the network until the picture stops, and connect it again | the film goes on where it was, or a message comes and Resume starts there; it isn't marked as watched, and the next title doesn't start |
| D14 | TV | the bar on the left | on Home, look at the closed bar, open it with Left, go up and down all of it and close it; do it again while something plays | closed, only the logo and the icons; the name fades in whole, never cut off; Settings always stands at the bottom; the selection is always in sight |

## Something is wrong?

[Open an issue](https://github.com/Nagilordy/Rollback/issues/new/choose) with the steps. For a
playback problem, start Rollback from a terminal with `ROLLBACK_LOG=v` and add what it prints
(remove anything private first, like your server's address).
