# Server tray

Open **mpx.app** on macOS or run `mpx-gui` on Linux or Windows to manage the local server from the tray. Use plain `mpx` in a terminal to work with sessions. The tray does not attach to sessions.

## Start at login

On a Mac, open **mpx.app** from the [workspace archive](INSTALL.md#choose-a-release-archive). To build a locally signed bundle, use Python 3 and the macOS command line tools:

```sh
cargo build --release --locked --manifest-path desktop/Cargo.toml --bin mpx-gui
python3 desktop/package-macos.py desktop/target/release/mpx-gui
```

Keep the app bundle in a stable location such as Applications. The source build puts it in `target/desktop/mpx.app`. On Linux and Windows, launch `mpx-gui` from the workspace archive.

Click the tray icon and turn on **Start at Login**. If macOS asks for approval, allow it in System Settings under Login Items, then choose **Refresh Status**. Start at Login is off by default and runs in your user session, not before login. On Linux, [socket activation](REX.md#linux-socket-activation) can run independently of the tray.

## Manage the server

The tray shows local server status and session count. **Copy Local Socket** copies the same-device address. On macOS and Linux, **Copy Rex SSH Address** copies an address for [Rex on iOS](REX.md#connect-the-rex-mobile-app-over-ssh). For a Tailscale address, run `mpx server status`.

The tray starts the local server when it opens. Use **Start Local Server** if you stop it while the tray stays open. Stop and restart require confirmation because they disconnect clients and end running programs. Restart is available for a detached server started with default options; services, custom launch options and older servers must use their original startup method. The server can restore saved layouts, but programs may start in fresh shells. **Quit Tray** removes the icon without stopping the server.
