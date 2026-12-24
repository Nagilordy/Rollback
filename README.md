# Rollback

A client for [Jellyfin](https://jellyfin.org) on the PC, written in Rust: it opens at once, scrolls
without waiting and plays your films as they are. Made for Jellyfin 12.4 and newer.

- **Rollback PC**: for mouse and keyboard, on Windows and Linux.
- **Rollback Big Picture**: the same app with a mode for the TV and a controller, as a Linux AppImage
  of its own.

What's in it, the keys, and how to build it: [desktop/README.md](desktop/README.md).
What changed: [CHANGELOG.md](CHANGELOG.md). How it's tested: [docs/TESTING.md](docs/TESTING.md).

| Folder | |
|---|---|
| `desktop/` | the app |
| `packaging/` | the video engine (LGPL libmpv and FFmpeg) and the AppImages |
| `installer/` | the Windows installer |

Rollback isn't made by or connected to the Jellyfin project. All rights reserved, see
[LICENSE](LICENSE); the open-source software it uses is listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
