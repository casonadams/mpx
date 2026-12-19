# mpx desktop

Open **mpx.app** or run `mpx gui`. Click a pane to focus it. The highlighted edge and the dimensions in the toolbar follow the focused terminal. A **tab** in the desktop app is a **window** in the CLI.

![mpx with Vim, a build and Git status in one tab](desktop.png)

## Switch, jump or run a command

| I want to… | macOS | Linux and Windows | What opens |
| --- | --- | --- | --- |
| Change sessions or hosts | Cmd-K | Ctrl-Shift-K | [Session picker](session-picker.png) |
| Reach a specific tab or pane | Cmd-P | Ctrl-Shift-O | Go to Anything |
| Run an action such as **Split below** | Cmd-Shift-P | Ctrl-Shift-P | Command palette |
| Change the app’s behavior | `Cmd-,` | `Ctrl-Shift-,` | [Settings](settings.png) |

**Change session** shows the current server’s sessions and saved hosts. Type to filter, then use the arrows and Return or a displayed number shortcut. Select **New session** to reuse your search as the proposed name. **All hosts** checks your saved servers on demand. To group sessions from all saved hosts every time you open the picker, enable **Show sessions from all hosts** in **Settings → Remote Hosts**. This sends SSH requests when you open the picker. Press Esc to cancel. [SSH setup](REX.md#connect-the-rex-mobile-app-over-ssh) explains how to open the same session on your phone.

**Go to Anything** searches the connected server. If it publishes a target index, you can jump directly to a pane in another session.

Top tabs are the default and leave the full width to the terminals. For a persistent browser grouped by host and session, choose **Left** or **Right** under **Settings → Interface → Tab position**, or use **Toggle Sidebar** from the command palette. The sidebar can filter by tab or pane name. Changing the tab position or dragging the sidebar edge keeps your terminal streams open.

Use **Collapse session**, **Expand session** or **Collapse other sessions** to organize the sidebar. Filtering briefly reveals matches inside collapsed sessions. In **Settings → Remote Hosts**, use **Disconnect** to leave a server running and keep the profile. **Reconnect** checks its identity and returns to the selected session if it is still available.

## Local terminals and SSH agents

On macOS and Linux, **Settings → Terminal → New Sessions** sets the starting folder for sessions you create on **Local**. Enter an absolute path and choose **Save local defaults**. A new tab or split keeps its usual directory behavior.

Under **Shell**, set the startup program for local sessions, tabs, splits and floating terminals you create in the workspace. For example, `/bin/zsh -l` launches a login shell. Use the full path to the program and quote arguments containing spaces. mpx passes arguments directly, without expanding variables or wildcards. **Use server defaults** clears both fields. Existing programs, remote sessions and the dedicated Quick Terminal session keep their own startup behavior.

**Settings → Remote Hosts → SSH agent** uses your system SSH settings by default. To choose an agent, enter its absolute socket path, choose **Save SSH agent**, then reconnect. Host searches also use this choice. **Use system SSH settings** removes the override. mpx keeps agent forwarding off.

## Work in two windows

Use **File → New Window** on Mac (`Cmd-Shift-N`) or choose **New Window** in the tray. Linux and Windows use `Ctrl-Alt-Shift-N`. The new window uses the original launch destination. Use **Change session** to choose a different session or host there. Windows share fonts, themes, shortcuts and saved hosts. Each keeps its own connection, dialog and navigation history. Changes to the same server session, such as a split, still appear on all attached devices.

To give an existing tab its own window, choose **Move tab to new window**. Confirm the move to open a separate session on the same host. This keeps your programs running and lets each window select tabs independently. The destination must be able to connect to the same server and session. If the transfer fails after the host creates a destination, an empty session may remain.

Close a window with `Cmd-Shift-W` on Mac or the system close control. **Open Workspace** in the tray returns to the last active window. It opens a fresh viewer after you close the last one.

## Browse a directory on the connected host

Open **Go to Directory** (`Cmd-Shift-G` outside Find) or **Insert Path** (`Ctrl-Cmd-I`). Enter a path or click **Browse** to list the focused terminal’s current directory. You can start with `~` or a relative path. **Home** and **Parent** navigate the host’s folders. Use the arrows and Return or click a row. A large folder can show a partial list. Type a path directly if your host does not support browsing.

- **Open tab** creates a new tab with that working directory. A manually entered path must be absolute.
- **Insert** pastes one shell-quoted path into the current terminal. You decide when to press Return.
- A local server also offers the system picker through **Choose…**. To send a file to another computer, see [file transfers](REX.md#open-a-link-in-an-app).

**Settings → Terminal → Show recently used paths** remembers successful insertions for each host in the current window. The path picker shows up to six matches. Turning the setting off clears the list.

## Insert files from this device

Choose **Insert File** from the command palette or the pane menu, or drop local files on a terminal. Check the destination, names and sizes, then choose **Upload and insert**. The host pastes the quoted paths together after the batch completes. Press Return yourself when ready.

To attach a screenshot, copy it to the clipboard and paste into the terminal (`Cmd-V` on Mac, `Ctrl-Shift-V` on Linux and Windows). Plain text pastes normally. An image-only clipboard opens the same review and inserts a file path only after you confirm. Clipboard images are limited to 48 MiB.

Each batch can include 1 to 256 regular files up to 1 TiB each. Folders and symbolic links are rejected. Closing the review before confirmation sends nothing. Canceling during a transfer can leave uploaded files on the host. Use `mpx cp` for directory trees. See [file transfers](REX.md#open-a-link-in-an-app) for server settings.

## Organize a workspace

- When the host reports the foreground program, headers and the sidebar can show its directory. Hover the shortened path for the full location. Turn off **Show working directories** in **Interface** to hide them.
- Use the pane header to split, float, zoom or close that pane. Right-click its header for more actions. Right-click a tab to rename, mute or close it. A close asks for confirmation.
- When you split a pane in the desktop, the new terminal takes focus. You can type a command and press Enter as soon as the pane appears. If the host assigns Enter to a shortcut, that shortcut takes precedence.
- **Move pane to tab** lists existing tabs in this session. **Move pane to new tab** keeps the running process and focuses it in its new tab. It requires an updated mpx server. **Move tab to session** lists other sessions on this host. You can also move a tab to the previous or next session in order.
- **Close other panes** includes floating, minimized and zoom-hidden siblings. **Close other tabs** acts in the current session. Review the count before confirming. A change to the targets stops the operation. You can reopen completed closes individually if Undo Close is enabled.
- On Mac, `Cmd-Return` puts the new pane beside a wide terminal or below a tall one. `Cmd-Shift-Return` zooms and restores. The [desktop shortcuts](KEYBINDINGS.md#native-desktop) also cover directional splits and moving panes.
- Drag a floating layer by its move handle and resize from its lower right corner. Restore minimized panes from the corner you chose in **Interface**.
- Open the top-right **Activity** popover with **Cmd-.** on Mac or **Ctrl-Shift-.** on Linux and Windows. Type to filter program reports, use the arrow keys and Enter to jump to a pane, or press Esc to close. The popover leaves the terminal layout in place. A muted tab hides its activity badge. Use **Mark tab unread** as a reminder until you return.
- On Mac, use `Cmd-Y` for **Quick Look**. Select a web link or absolute local file path from the visible terminal. Return shows the destination. Click **Preview** to ask macOS to preview it. A web preview may contact the site. Paths from SSH sessions stay on the remote host.
- Use **Find in scrollback** to step through matches. **Copy Mode** supports keyboard selection, motions and searches. Both keep the text still while the program continues to run. Close the overlay to see the latest output.

### Closing the last tab

**Settings → Interface → Closing tabs** keeps the session open by default. Choose **Close session** to end it when you close the last tab or its final pane from this desktop. The confirmation identifies this choice. A new split or tab in the meantime cancels a stale session close. Exiting a shell or moving a tab to another session leaves the original session available.

**Undo Close** keeps closed programs running for one minute by default. Set 15 seconds, 30 seconds or **Off** to shorten the period or make closes permanent. On Mac, use `Cmd-Shift-T` to reopen while still connected. The shorter timers and checked last-tab close require an updated mpx server.

## Start at login

On a Mac, open **mpx.app** from the [workspace archive](INSTALL.md#native-desktop-and-ssh-server) for the native login item. To build a locally signed bundle from this checkout, use Python 3 and the macOS command line tools.

```sh
cargo build --release --locked --manifest-path desktop/Cargo.toml --bin mpx-gui
python3 desktop/package-macos.py desktop/target/release/mpx-gui
```

Keep the app bundle in a stable location such as Applications. The source build puts it in `target/desktop/mpx.app`. On Linux and Windows, launch `mpx-gui` from the workspace archive. The [portable build](INSTALL.md#native-desktop-and-ssh-server) supports tray controls with `mpx gui`. Use the desktop launcher for OS login registration.

1. Click the mpx icon in the menu bar or system tray.
2. Turn on **Start at Login** to open mpx when you sign in. If macOS asks for approval, allow it in System Settings under Login Items, then choose **Refresh Status**.
3. Optionally enable **Start in Menu Bar** on macOS or **Start in Tray** elsewhere. A normal launch now starts the local server in the background. Choose **Open Workspace** whenever you want a window. An explicit host or session opens a window even with this setting on.

Both switches start off. Login starts the app in your user session. It does not run a system service before login. On a Linux server, [socket activation](REX.md#linux-socket-activation) can run independently of the desktop. `--autostart=false` or `REX_AUTOSTART=0` suppresses implicit server startup.

### Bring the workspace forward

Turn on **Global Shortcut** in the tray to use Ctrl-Cmd-M on macOS or Ctrl-Alt-M on Linux and Windows. Press it in another app to bring mpx forward. Press it again in the focused workspace to hide the window without detaching. The shortcut also reopens a closed workspace while mpx is in the tray. It starts off. If the desktop refuses the shortcut, check whether another app is using the same combination.

### Quick Terminal

Choose **Quick Terminal** from the tray or **Toggle Quick Terminal** from the command palette. This opens a floating terminal over your other windows. It uses a session named `quick-terminal` on the chosen host, creating it on first use. Closing the viewer leaves the session available. Hiding it keeps the viewer attached.

In **Settings → Interface → Quick Terminal**, choose **Local** or a saved SSH host, record an optional global shortcut and decide whether to hide the window when it loses focus. The shortcut is off by default. Press it again to hide the focused terminal. Under **Quick Terminal window**, choose a free window or pin it to a screen edge, set the width and height as percentages and pick the primary or last workspace display. Position changes apply the next time you show the window. Host changes take effect when you close and reopen the window. **Open Workspace** always returns to a regular workspace.

Under **Quick Terminal appearance**, choose **Custom** for a separate toolbar and pane density. On Mac you can also choose a material and transparency. Choose **Match workspace** to use the main window’s settings again.

### Manage the server

Open **Settings → Server** or click the tray icon to check the **local** mpx server, even while viewing an SSH host. Both show its version and session count. Choose **Manage Local Server…** in the tray to go straight to this page, even with all windows closed. Settings also shows whether the server and desktop API versions match. The icon's status circle is filled while the server is running. Choose **Start Local Server** if needed. On macOS or Linux, **Copy Rex SSH Address** gives you the full address for [Rex on iOS](REX.md#connect-the-rex-mobile-app-over-ssh).

| Action | What happens |
| --- | --- |
| Close the window | The viewer detaches. The tray and the server remain available. |
| Open Workspace | Bring the existing window forward or open a fresh viewer. |
| Quit mpx | Exit the desktop and remove its icon. The separate server keeps running. |
| Stop Local Server | Review the session names in Settings or confirm the count in the tray. **This disconnects all clients and ends running sessions.** |
| Restart Local Server | Review the sessions in Settings. **All clients disconnect and running programs end.** The desktop waits for the old server to finish saving and starts a replacement. |

**Restart Local Server** appears on updated, detached mpx servers using the default launch options. A different state directory, changed session list or replaced server cancels the request. For a service, custom launch options or an older server, use the original startup method. After a restart, choose **Local** to reconnect. The server can restore saved layouts, but programs may start in fresh shells.

## Themes and panes

[Settings](settings.png) apply to this device, including when you view an SSH session. Search inside Settings or type the setting name in the command palette. Most controls take effect immediately. The font picker, shortcut editor and theme editor let you review changes before saving. See [desktop preferences](CONFIG.md#desktop-preferences) for file locations.

| Page | What you can change |
| --- | --- |
| General | Set launch behavior and the global shortcut. Copy the app version or settings folder path and reload desktop settings. |
| Integrations | Check for [local coding agents](REX.md#local-agents), review guides and startup hooks, and let agents name sessions. |
| Notifications | Group reports by priority or session. Pick tab indicators, message position and background alerts. |
| Server | [Start or stop the local server](#manage-the-server), refresh its status and copy its Rex SSH address on Mac or Linux. |
| Interface | Choose System, Light or Dark. Place tabs on the left, right or top. Set tab width and icons, closing behavior, toolbar and header visibility, labels, density, padding, mouse focus, borders, opacity, gestures, Quick Terminal and the corner for minimized panes. |
| Themes | [Choose a theme](#choose-a-theme), set the light and dark palettes for System, match the interface to the terminal or edit and import colors. |
| Terminal | Choose the [font](REX.md#change-the-desktop-terminal-font), fallback families, line spacing, cursor shape, blink, contrast, selection, keyboard, recent paths, generated titles and [local startup defaults](#local-terminals-and-ssh-agents). |
| Shortcuts | Filter commands, record a replacement, remove a binding or reset to defaults. The connected host’s bindings take precedence. |
| Remote Hosts | Manage saved endpoints, disconnect, reconnect, choose session discovery and the SSH agent, and copy local, network, and detected Tailscale connection addresses. |

### Choose a theme

![The mpx theme picker shows Tomorrow Dark selected, with two local theme files and built-in palettes](theme-picker.png)

Open the command palette with `Cmd-Shift-P` on Mac or `Ctrl-Shift-P` on Linux and Windows. Run **Change theme** or open **Settings → Themes → Choose theme…**. Type part of a name, move the pointer over a row or use the arrow keys to preview colors in your running terminals. Click or press **Return** to save the choice on this device. **Esc** restores the previous colors. You can also type a built-in or saved name such as **Tomorrow Dark** directly in the command palette.

The full [walh-shell](https://github.com/casonadams/walh-shell) theme collection is bundled alongside the original mpx themes. Search by theme name, such as **Nord**, **Gruvbox**, or **Tokyo Night**. The collection works offline and does not require installing the shell plugin.

A named theme applies to existing panes, scrollback and new splits, even if a shell or another viewer previously set a palette. Programs keep any exact RGB colors they use for individual cells. Changing themes leaves your running jobs and other devices alone.

**System** starts with Daylight and Graphite. Choose a light theme and a dark theme, then select **System** to switch between your choices automatically. **Switch appearance mode** swaps between the two manually. In **System**, a pane can also use a palette supplied by its shell or host.

**Tint interface with theme** is on by default. The sidebar, tabs and controls follow your terminal colors. In **System**, when a shell sets both the foreground and background, that window follows the focused pane until the colors reset or you switch panes. Shell colors never overwrite a saved theme. Turn tint off under **Settings → Themes** to keep the default light or dark interface.

#### Local theme files

Place files directly in `~/.config/mpx/themes/` (or `$XDG_CONFIG_HOME/mpx/themes/`, Windows `%APPDATA%\mpx\themes\`). Reopen **Change theme** to refresh the list. mpx checks only this device’s mpx folder. You can also choose **Import theme…** for a file elsewhere.

The picker reads up to 256 regular files in filename order, each up to 256 KiB. Use a Ghostty scheme (no extension, `.ghostty` or `.theme`), an iTerm `.itermcolors` file or a `.toml` color palette. Hidden files, links, subdirectories and invalid themes are skipped. Use **Import theme…** to see a file’s validation error. Applying a file saves a copy of its colors locally, so moving the file won’t break your choice.

A TOML palette can use quoted six-digit RGB colors and optional `color00` through `color255` slots. For example, save this as `Harbor.toml` in the themes folder.

```toml
foreground = "#d2e4ef"
background = "#102537"
color04 = "#81bced"
```

A file with `[light]` and `[dark]` tables, such as a walh-shell theme, appears as two choices. To set both variants together, use **Import theme…** and review **Apply both themes**. Only color data and names are read.

### Edit a theme

![The theme editor with a live terminal preview and the green swatch selected](theme-editor.png)

Choose **Settings → Themes → New theme…** to start with the active palette. Name the theme and choose a color for the text, background, cursor, selection or any of the 16 ANSI colors. Drag in the color picker or type six hexadecimal digits. **Reset color** restores just that color. Turn **Live preview** off to freeze the sample while making changes. Turn it back on to compare.

**Save theme** applies the palette to this device. **Cancel** discards the draft. Click the pencil beside a custom theme to rename it, change its colors or **Save a copy**. A lighter text color than the background makes it a dark theme. The editor keeps additional imported colors in slots 16 through 255.

In **Themes**, select **Import theme…**, choose a color file and review its preview. Only color values are imported. Programs can still request their own colors and cursor shape. Use the palette and cursor overrides in **Terminal** to control those requests. Choose **Blink → Custom** to adjust the interval in 50 ms steps. Copy Mode uses the theme’s selection color and adjusts text contrast automatically.

### Window materials and motion

In **Settings → Interface**, **Classic** uses solid backgrounds. On Mac choose **Glass** to use a native window material and a translucent selected tab. Adjust **Window transparency** to change how much of the desktop shows through. Program colors and floating terminals can cover this background. The text stays at its own opacity.

Choose **Snappy**, **Natural** or **Off** under **Animation** for sidebar changes, splits, closes and zoom. Disable **Animate active pane highlight** for an immediate focus border. The system’s Reduce Motion setting pauses the effects without changing your preferences.

### Background alerts

Use **Show activity by session** or **Show activity by priority** in the palette. The **Notifications** page controls which states appear and where in-app messages appear. Alerts are off by default. Turn on **Request attention in the background** to ask the system to draw attention to a background window. On Mac, you can enable a Dock badge and sounds with adjustable volume.

Activity loads the selected session's existing program reports, including reports from inactive tabs. Reports don't resize the terminal or appear in a footer. A program that reports its name while idle appears in the list without a tab indicator or background alert. To list panes that have not reported a status, enable **Include panes without reports**.

In **mpx.app**, open **Settings → Notifications → System Notifications** to opt in to local Mac banners. The first time you enable a source, macOS may ask for permission.

- **Show system notifications** covers blocked, paused, failed and finished programs while mpx is in the background.
- **Terminal notifications** covers OSC 9 and OSC 777 messages from programs in an attached tab. A terminal bell does not open a popup or a system banner.
- **Show message previews** includes the message body, which can appear on your lock screen. It starts off. A program on an SSH host can supply this text.

Click a banner to return to its pane while the window remains attached. mpx keeps the most recent banner for each source and suppresses rapid repeats. These controls work without Apple push.

The tray’s **View Activity** item takes you to a reporting pane. Blocked, paused, failed and completed work can contribute to the count. A tab visible in either window counts as seen. A muted tab stays quiet.

### Focus and resizing

- **Balance panes on split and close** is on by default. Default splits on an mpx server balance even dividers for every client, including the phone and TUI, without the desktop running. Three columns get thirds; a column split into rows still occupies one column. Turning this off on the desktop makes its own splits divide only the target pane and disables its automatic resizing on close. Manually sized dividers retain their ratios. Choose **Balance panes** from the palette to reset a layout, including dragged dividers, in the active layer.
- **Focus follows mouse** lets you switch by hovering. With it off, click inside the terminal or on its title. Use the palette's **Use mouse for local selection** when Vim or another program has claimed the mouse.
- **Dim inactive panes** is on for new profiles. It makes the focused pane stand out. Its colored border also indicates focus.

Divider positions are shared with the other clients. The number of rows and columns a program sees is a separate setting. If another device owns the size, use **Fit terminal to this device** from the palette. The desktop fits whole text rows between the pane edges, so a partial scrollback line cannot show above Vim. On macOS, holding a letter repeats it at the system keyboard rate inside mpx. The app registers this preference only for its own process.

## Rex feature comparison

The Mac interface follows the [Rex action reference](https://www.superlogical.com/rex/docs/reference/mac-actions) and [Rex settings](https://www.superlogical.com/rex/docs/reference/mac-settings) for everyday workspace interactions. The [phone controls](https://www.superlogical.com/rex/docs/reference/ios-actions) belong to Rex on iOS.

mpx uses the system SSH client. Tailscale management, device pairing, cloud sign-in, Apple push and port-forwarding blocks are outside the desktop scope. The desktop handles attached-session reports and local notifications. Use [Integrations](REX.md#local-agents) to review agent setup on this computer. In-app updates, custom app icons, cursor shaders and advanced font shaping are unavailable.

The desktop uses the mpx terminal model and NSH’s native UI. Rex on the phone draws the phone’s display. Server processing, buffering, SSH and device rendering all contribute to perceived input latency.
