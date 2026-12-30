# NexaShelf

One window for all the Nexa apps on Mac and Windows. It shows which ones you have, opens them, and tells you when a newer version is out.

## What works

- The list of 12 desktop apps and 3 browser games, with search, tabs, and a grid or table view.
- It finds the apps already installed on this computer and their versions. This only reads.
- **Check for Updates** asks GitHub for each app's published releases. It also looks by itself each time it opens and every 6 hours after that, unless you change that in Settings. Before it updates an app, it always looks again.
- An app is only called up to date if GitHub was asked since NexaShelf was opened. If GitHub can't be reached, it says when it last could.
- **Install**, **Update** and **Update All**. Each file is checked against the SHA-256 checksum GitHub has for it before it is used.
- **Versions** lists every release. Going back to an older one keeps the app on it until you allow updates again.

## How installing works

- Only downloads from the app's own repository under this GitHub account are used, one at a time.
- An app that is open is never replaced. The launcher asks you to close it first.
- **Mac:** the app is taken from the DMG or ZIP and copied to Applications. The old copy is removed only once the new one is in place. If macOS doesn't allow the change, turn on the launcher under System Settings > Privacy & Security > App Management. The apps aren't notarized by Apple. macOS doesn't ask about that for apps the launcher installs, because it only asks for files that a browser downloaded.
- **Windows:** the app's own setup runs quietly for your user, without administrator rights. An app that's already installed for everyone on the PC is updated where it is, and Windows asks for an administrator's OK first. If you say no, nothing changes.
- There are no scripts, and nothing runs in the background after you close the launcher.

## Run it

You need [Rust](https://rustup.rs) and [Tauri's system requirements](https://tauri.app/start/prerequisites/).

```bash
cd src-tauri
cargo test
cargo run
```

The **Check** workflow also installs real releases on throwaway Mac and Windows machines, and clicks through the launcher itself.

To make a release:

1. Raise the version in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, and write `docs/release-notes/<version>.md`.
2. Run **Draft release** under Actions. It adds the Windows installer to a draft.
3. On a NexaSecure Mac, run `bash scripts/release_macos.sh`. It adds the Mac app.
4. Check the draft, then publish it.

## Add or change an app

Edit `src-tauri/catalog.json` and put its icon in `ui/img/<id>.webp`. In a download's name, `*` stands for the version.

To change the launcher's name, edit `productName` and the window title in `src-tauri/tauri.conf.json`. To change its icon, replace `icon.png` and `ui/img/launcher.webp`, then make the icon files with `npx @tauri-apps/cli@2 icon icon.png`.

## License

MIT. © 2026 NexaSecure Cloud and AI Inc.
