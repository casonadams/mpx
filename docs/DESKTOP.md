# mpx desktop

Launch `mpx gui` or open **mpx.app**. Click anywhere in a terminal to focus the pane. Typing, zoom and the active outline follow it. Use **Quick switch** to find a host, session, tab, pane or command. [Desktop shortcuts](KEYBINDINGS.md#native-desktop) list the keys for each platform.

## Start at login

On a Mac, open **mpx.app** from the [workspace archive](INSTALL.md#native-desktop-and-ssh-server) for the native login item. To build the same bundle from a checkout with NSH 0.8.1 installed, run the following command.

```sh
nsh package desktop --target macos --out target/desktop
```

Keep the app bundle in a stable location such as Applications. The source build puts it in `target/desktop/mpx.app`. On Linux and Windows, launch `mpx-gui` from the workspace archive. The [portable build](INSTALL.md#native-desktop-and-ssh-server) supports tray controls with `mpx gui`. Use the desktop launcher for OS login registration.

1. Click the mpx icon in the menu bar or system tray.
2. Turn on **Start at Login** to open mpx when you sign in. If macOS asks for approval, allow it in System Settings under Login Items, then choose **Refresh Status**.
3. Optionally enable **Start in Menu Bar** on macOS or **Start in Tray** elsewhere. A normal launch now starts the local server in the background. Choose **Open Workspace** whenever you want a window. An explicit host or session opens a window even with this setting on.

Both switches start off. Login starts the app in your user session. It does not run a system service before login. On a Linux server, [socket activation](REX.md#linux-socket-activation) can run independently of the desktop. `--autostart=false` or `REX_AUTOSTART=0` suppresses implicit server startup.

### Bring the workspace forward

Turn on **Global Shortcut** in the tray to use Ctrl-Cmd-M on macOS or Ctrl-Alt-M on Linux and Windows. Press it in another app to bring mpx forward. Press it again in the focused workspace to hide the window without detaching. The shortcut also reopens a closed workspace while mpx is in the tray. It starts off. If the desktop refuses the shortcut, check whether another app is using the same combination.

### Manage the server

The menu always controls the **local** mpx server, even if you are viewing an SSH host. It shows the server version and session count. The icon's status circle is filled while the server is running. Choose **Start Local Server** if needed. On macOS or Linux, **Copy Rex SSH Address** gives you the full address for [Rex on iOS](REX.md#connect-the-rex-mobile-app-over-ssh).

| Action | What happens |
| --- | --- |
| Close the window | The viewer detaches. The tray and the server remain available. |
| Open Workspace | Bring the existing window forward or open a fresh viewer. |
| Quit mpx | Exit the desktop and remove its icon. The separate server keeps running. |
| Stop Local Server | Confirm the session count in the submenu. **This disconnects all clients and ends the server's running sessions.** If the server or count changed, refresh first. |

## Themes and panes

Open **Themes & panes** from the sidebar or command palette. Changes apply immediately and stay [on this device](CONFIG.md#desktop-preferences). Pick Graphite, Paper, Midnight, Dusk or High contrast. System switches between Graphite and Paper with the operating system. The colors apply to the workspace, default terminal text, background and 16 ANSI colors. A running program can still set its own colors and override the block, bar or underline cursor. Use [Terminal font](REX.md#change-the-desktop-terminal-font) to preview a family or size.

- **Balance panes on split and close** is on by default. When a client opens or closes a pane in the tab you have open, the desktop resizes the affected dividers. Three columns get thirds. A column split into rows still occupies one column. Manually sized dividers retain their ratios. Choose **Balance panes** from the palette to reset a layout, including dragged dividers, in the active layer.
- **Focus follows mouse** lets you switch by hovering. With it off, click inside the terminal or on its title. Use the palette's **Use mouse for local selection** when Vim or another program has claimed the mouse.
- **Dim inactive panes** makes the focused pane stand out. Its colored border also indicates focus.

Divider positions are shared with the other clients. The number of rows and columns a program sees is a separate setting. If another device owns the size, use **Fit terminal to this device** from the palette. The desktop fits whole text rows between the pane edges, so a partial scrollback line cannot show above Vim. On macOS, holding a letter repeats it at the system keyboard rate inside mpx. The app registers this preference only for its own process.

## Rex feature comparison

This comparison covers common desktop tasks in the [Rex Mac settings](https://www.superlogical.com/rex/docs/reference/mac-settings) and [Mac actions](https://www.superlogical.com/rex/docs/reference/mac-actions). See the [Rex iOS actions](https://www.superlogical.com/rex/docs/reference/ios-actions) for phone controls.

| Task | Available in mpx | Remaining differences |
| --- | --- | --- |
| Manage sessions | Local and SSH hosts, session search, tabs, splits, zoom, movable floating terminals, undo close and a global workspace shortcut | Rex also offers a separate drop-down Quick Terminal with its own host and position. |
| Customize panes | Automatic balance, divider dragging, active outline, click or hover focus and optional dimming | Inactive opacity and outline styling use fixed values. |
| Set terminal appearance | Font picker, size shortcuts, six theme choices and three cursor shapes | Custom theme import, independent light and dark presets and blink controls are still open. |
| Select and navigate | Scrollback search, copy a result, native selection, mouse reporting, and Ctrl-J / Ctrl-K in pickers | Copy on selection and configurable gestures are still open. |
| Connect and manage a server | Local status, start, confirmed stop, login item, SSH address and device profiles | Use SSH for the phone. The tray has no device pairing or Tailscale manager. |
| Work with files | `mpx cp`, confirmed file downloads and reviewed links | A graphical remote file browser would complement the command-line transfer tools. |

For frequent terminal work, useful next additions are an opt-in copy-on-selection setting and custom theme import. These can stay local to the desktop without changing how SSH clients connect.

The mpx desktop uses the mpx terminal model and NSH's native UI. Rex on the phone draws the phone's display. Server processing, buffering, SSH and device rendering all contribute to perceived input latency.
