# Nexa Launcher

One window for all the Nexa apps on Mac and Windows. It shows which ones you have, opens them, and tells you when a newer version is out.

The name and icon are placeholders for now.

## What works

- The list of 12 desktop apps and 3 browser games, with search, tabs, and a grid or table view.
- It finds the apps already installed on this computer and their versions. This only reads.
- **Check for Updates** asks GitHub for each app's published releases. It also looks by itself every 6 hours, unless you change that in Settings.
- **Get** and **Versions** open the app's release page on GitHub.

Installing and updating from inside the launcher comes next.

## Run it

You need [Rust](https://rustup.rs) and [Tauri's system requirements](https://tauri.app/start/prerequisites/).

```bash
cd src-tauri
cargo test
cargo run
```

To build an installer, run `npx @tauri-apps/cli@2 build` in this folder. Mac releases are built on a NexaSecure Mac.

## Add or change an app

Edit `src-tauri/catalog.json` and put its icon in `ui/img/<id>.webp`. In a download's name, `*` stands for the version.

To change the launcher's name, edit `productName` and the window title in `src-tauri/tauri.conf.json`. To change its icon, replace `icon.svg` and the `logo` symbol in `ui/index.html`, then make the icon files with `npx @tauri-apps/cli@2 icon`.

## License

MIT. © 2026 NexaSecure Cloud and AI Inc.
