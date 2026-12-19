# mpx

[![Crates.io](https://img.shields.io/crates/v/mpx.svg)](https://crates.io/crates/mpx)
[![CI](https://github.com/casonadams/mpx/actions/workflows/ci.yml/badge.svg)](https://github.com/casonadams/mpx/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-blue.svg)](LICENSE)
[![Documentation](https://img.shields.io/badge/docs-casonadams.github.io%2Fmpx-blue)](https://casonadams.github.io/mpx/)

mpx is a Rust terminal multiplexer with tmux keys, a native [NSH](https://nsh.dev/) desktop app, and a server that speaks the Rex control and terminal protocols. Use the same sessions from the command line, a terminal, or a desktop window.

**Local by default.** The server listens on a private Unix socket or Windows named pipe. A remote connection uses SSH when you select a host. mpx has no telemetry.

---

## Features

- tmux key bindings, and `mpx import-tmux` to convert your `.tmux.conf`.
- Sessions survive crashes and reboots: layout, working directories and tools are snapshotted continuously and brought back with `mpx restore`.
- Flicker-free rendering with DEC 2026 synchronized updates.
- Fuzzy command palette (`Ctrl-Space`) and vi copy mode.
- Runs on Linux, macOS and Windows (ConPTY), talking over local sockets or named pipes.

---

## Shared workspaces

![mpx on macOS with a session sidebar, Vim on the left and build output and Git status on the right](docs/desktop.png)

Run `mise run desktop` or use the [Cargo build instructions](docs/REX.md#build-from-source) for the desktop and the optional `rex` command. From the checkout, use `./target/release/mpx` in the examples below. The regular CLI includes `mpx tui` and the server.

For a single executable, run `mise run portable`, then `./desktop/target/release/mpx gui`. It also runs CLI, TUI and server commands. On a Mac, use [mpx.app](docs/DESKTOP.md#start-at-login) for the system login item.

```sh
mpx                     # opens the native terminal and starts or reuses the shared server
mpx server status       # shows the SSH address on macOS and Linux
mpx server logs -n 10   # local server diagnostics
mpx rex new dev --window Shell
mpx block ls -s dev -w Shell -q  # full pane IDs for scripts
mpx tui -s dev         # Ctrl-b d detaches
mpx gui -s dev         # opens the same session in the native desktop app
```

On Mac, press `Cmd-K` to switch sessions, `Cmd-P` to jump to a tab or pane, and `Cmd-Shift-P` to run a command such as **Split below**. Use `Cmd-,` for [Settings](docs/DESKTOP.md#themes-and-panes). On Linux and Windows the [desktop shortcuts](docs/KEYBINDINGS.md#native-desktop) start with Ctrl-Shift. In `mpx tui`, use `Ctrl-Space` or Ctrl-b `:palette` to search sessions and commands together.

- **Move between hosts.** Use `mpx hosts add build user@host`, then `mpx -S build ls`. Choose **Find sessions on all hosts** on the desktop or Ctrl-b `s` in the TUI. Searching saved hosts leaves their sessions unattached. Forgetting the active host returns you to host selection.
- **Use a Rex host.** For a name saved through `rex hosts` or [declared in Lua](docs/CONFIG.md#declaring-hosts-for-rex-clients), run `mpx rex tui -S build` or `mpx rex gui -S build`. A device profile with the same name takes precedence. `rex` and `mpx rex` honor `REX_SERVER`. Plain `mpx tui` and `mpx gui` ignore it.
- **Change the terminal font.** Open **Settings → Terminal → Change font** to search installed monospaced fonts, preview the family and size, then choose **Apply**. The app remembers your choice on this device. You can also set cursor shape and blink speed under **Terminal**. Use the [desktop shortcuts](docs/KEYBINDINGS.md#native-desktop) to adjust or reset the size.
- **Customize colors.** Run [Change theme](docs/DESKTOP.md#choose-a-theme) and look for Nord, Gruvbox, Catppuccin, or the rest of the built-in walh-shell collection. Hover or use the arrows to preview in running panes. Press **Return** to apply or **Esc** to cancel. Add custom themes in `~/.config/mpx/themes/` or under **Settings → Themes**.
- **Choose a shell or SSH agent.** On macOS and Linux, mpx can use the host account's login shell when `$SHELL` is unset. Use **Terminal** for [local startup overrides](docs/DESKTOP.md#local-terminals-and-ssh-agents) and **Remote Hosts** to choose an SSH agent socket.
- **Adjust the workspace.** Click a terminal to focus it. On Mac, `Cmd-Return` splits along the longer edge and focuses the new pane so you can type a command and press Return immediately. `Cmd-Shift-Return` toggles zoom. Splits in the active tab balance automatically, including splits made from a phone. Dragged dividers keep their proportions. Use **Settings → Shortcuts** to assign keys for balancing panes or fitting the active terminal to this device.
- **Move your work.** Right-click a pane to move it to a new or existing tab. Move a tab to another session or [its own window](docs/DESKTOP.md#work-in-two-windows) without restarting its programs. On Mac, `Cmd-Shift-N` opens another viewer and `Cmd-Y` offers Quick Look for visible links and local paths.
- **Keep tabs at the top.** New workspaces show top tabs without a sidebar. Choose **Settings → Interface → Tab position** for a left or right sidebar with grouped hosts and sessions.
- **Split evenly across devices.** Default splits on the mpx server balance rows and columns without changing manually sized dividers, even with no desktop app running.
- **Find active work.** Press `Cmd-.` on Mac or `Ctrl-Shift-.` on Linux and Windows to filter or jump to a reporting pane from the top-right Activity popover.
- **Insert a file.** Choose **Insert File**, drop local files, or paste a clipboard image into a terminal. [Review the host and filenames](docs/DESKTOP.md#insert-files-from-this-device) before uploading. The quoted paths appear in the terminal and you decide when to press Return.
- **Adjust the interface.** Choose [window materials and motion](docs/DESKTOP.md#window-materials-and-motion) in Settings. On Mac try Glass with a separate look for Quick Terminal.
- **Open a quick terminal.** Choose [Quick Terminal](docs/DESKTOP.md#quick-terminal) in the tray. Under **Settings → Interface**, choose its host and set a global shortcut. Use **Browse** in the [path dialogs](docs/DESKTOP.md#browse-a-directory-on-the-connected-host) to pick files and directories on that host.
- **Run in the background.** Use the [menu bar or system tray](docs/DESKTOP.md) to reopen the workspace, manage the local server and choose startup behavior. Turn on **Global Shortcut** to show or hide mpx from any app with Ctrl-Cmd-M on Mac or Ctrl-Alt-M on Linux and Windows. Closing the window leaves sessions running. In mpx.app, [background alerts](docs/DESKTOP.md#background-alerts) can bring you back to a reporting pane.
- **Manage local tools.** Use [Settings → Server](docs/DESKTOP.md#manage-the-server) to check, stop or restart the local server and [Settings → Integrations](docs/REX.md#local-agents) to review setup for Claude Code, Codex, OpenCode or Pi.
- **Connect a phone.** Open `mpx` on the macOS or Linux SSH host, then run `mpx server status` to get its address. Copy the **Local network** or **Tailscale** SSH address into **Add Remote Host** in Rex on iOS. Keep the socket path so you reach the same server. See [SSH setup](docs/REX.md#connect-the-rex-mobile-app-over-ssh).
- **Work with panes.** Use Ctrl-b `%` or `"` to split, Ctrl-b Ctrl-Arrow to grow a pane, Ctrl-b `[` to search and copy, and Ctrl-b `d` to detach. See [shared workspace keys](docs/KEYBINDINGS.md#shared-workspace-controls) for moves, mouse selection, links and undo.
- **Reconnect.** Retry within 60 seconds to reclaim your client and pane sizes. mpx never replays input after a disconnect. The processes keep running on the host.
- **Answer a [server prompt](docs/KEYBINDINGS.md#questions-from-server-actions).** In a desktop picker, use ↑ and ↓ to move, Enter to submit the choice and Esc to cancel. Keyboard input then returns to the pane.
- **Automate.** Address a pane by label or ID with `mpx send-key -s dev -b tests ctrl+c`. See the [command reference](docs/CLI.md), [server commands](docs/REX.md#server-and-command-line), [shared Lua actions and prompts](docs/CONFIG.md#rex-server-and-scripts) and [local agent setup](docs/REX.md#local-agents).

---

## Quickstart

### Installation

```bash
# macOS & Linux (Homebrew)
brew install casonadams/tap/mpx

# Ubuntu & Debian (APT)
echo "deb [trusted=yes] https://casonadams.github.io/homebrew-tap/apt stable main" | sudo tee /etc/apt/sources.list.d/casonadams.list
sudo apt update && sudo apt install mpx

# Fedora & RHEL (DNF)
curl -fsSL https://casonadams.github.io/homebrew-tap/rpm/casonadams.repo | sudo tee /etc/yum.repos.d/casonadams.repo
sudo dnf install mpx

# Cargo (crates.io)
cargo binstall mpx || cargo install mpx
```

See **[Installation Guide](docs/INSTALL.md)** for prebuilt `.deb`, `.rpm`, `.tar.gz`, and Windows `.zip` archives.

---

### 30-Second Tour

```bash
# 1. Start or attach to the default session "0" (Ctrl-b prefix, tmux keys)
mpx

# 2. Run a background watcher without nesting shells
mpx run --name test-watcher -- cargo watch -x test

# 3. List sessions (tmux `ls`) and panes
mpx ls
mpx list-panes

# 4. Stream logs, or wait for a regex instead of sleep-polling
mpx logs -f test-watcher
mpx wait test-watcher --match 'test result: ok' --timeout 120

# 5. Open a new interactive shell, then split without stealing focus
mpx new-window
mpx split -h -d --pty -- htop

# 6. Rename session (Prefix $ or CLI)
mpx rename-session -t 0 dev
```

---

## Command Palette & Navigation

`Ctrl-Space` (no prefix needed) opens the unified **Command Palette**: instant fuzzy search across:
- **Sessions & Windows**: Jump instantly to any pane across any session.
- **Commands**: Fuzzy search and execute all multiplexer commands (`split-window`, `kill-pane`, `resize`, `rename`).
- **Keybindings**: Searchable cheat sheet of all keyboard shortcuts.

`Prefix s` and `Prefix w` open the native session and window picker. On macOS and Linux, press `Ctrl-g` in the picker to open **Remote hosts**, then `a` to add the full SSH address printed by `mpx server status` on the other mpx host. In the classic `choose-tree`, press `H` instead. The same Rex address works in Rex mobile; no separate `rex` executable is needed for these explicit socket addresses.

With the mouse, a left click focuses a pane, a middle click pastes the top paste buffer into the pane under the pointer, and a right click opens a menu for what is there: pane (split, swap, kill, mark, zoom, disable input), window tab, session name, or split border (layouts). [KEYBINDINGS.md](docs/KEYBINDINGS.md#mouse) lists every mouse action.

Several terminals can attach to one session. `Prefix D` (`choose-client`) lists every attached client and detaches the one you pick. From the shell, `mpx list-clients` lists the attached clients across sessions, `mpx detach-client -t CLIENT` detaches one, and `mpx refresh-client -C 120x40` gives a client a size. `mpx attach -r` attaches read-only: keys, paste and mouse reports stay out of the panes, while navigation, copy mode and detach still work. `mpx attach -d` detaches the session's other clients first, and `mpx attach -x` does the same and, on Unix, sends SIGHUP to their parent processes (the shells they were started from, as tmux does).

The window is laid out for the clients the `window_size` option names: `latest` (the default) follows the most recently active client, `smallest` lays it out so every client sees all of it, `largest` for the biggest client, and `manual` uses `default_size`. `mpx resize-window -x 100 -y 30` gives a window a size of its own, which overrides that for the window until it is resized again. `mpx link-window` shows a window at a second index of the same session, and `mpx unlink-window` removes one index; the panes are shared. Linking a window of another session, and session groups (`new-session -t`), are refused: each session owns its panes in its own daemon, so windows cannot be shared between sessions.

On macOS and Linux, `mpx attach` lets the daemon draw eligible full-width panes directly on your local terminal. `mpx tui` can do the same for one focused pane when it connects directly to a server running the same mpx executable. The daemon can also deliver plain, unbound keystrokes to the focused pane. Paste, shortcuts and mouse input stay with the TUI. Interactive overlays, side-by-side splits and remote sessions use client rendering. Set `MPX_DAEMON_RENDER=0` with either command to keep all input and drawing in the client.

---

## Survives Crashes and Reboots (`mpx restore`)

For sessions created through the Rex API, `mpx server` restores layouts with fresh shells and can restart verified foreground programs. See [shared server resume rules](docs/CONFIG.md#resuming-a-program-after-server-restart).

For native sessions, the daemon continuously and atomically snapshots your workspace. Every time a session starts (a plain `mpx` after a crash, a reboot or `mpx kill-server`), it brings back:
- All windows, split layouts, and pane proportions.
- Each pane's active working directory (`cwd`).
- Each terminal pane's recent output (its newest ~2 MB), so scrollback and copy mode show what was there. It is written to the state directory every few seconds, so a reboot or power loss can lose the last seconds of output. `restore = false` turns this off and deletes the saved output.
- Config-driven process resumption for tools running in your panes:
  - Claude Code: resumes with `claude --resume {id}` or `claude --continue`.
  - oh-my-pi: resumes with `omp --restore {id}` or `omp --continue`.
  - Codex / rho / Antigravity / OpenCode: resumes conversation state.
  - Neovim: sources `Session.vim` from the pane's directory when it exists, and starts empty otherwise.

Run `mpx --no-restore` to start a session with a brand new state instead.

Configure or add custom tool resumption rules in `~/.config/mpx/config.toml`:

```toml
[[resume]]
name = "claude"
detect = ["claude"]
resume = ["claude", "--resume", "{id}"]
fallback = ["claude", "--continue"]

[[resume]]
name = "nvim"
detect = ["nvim"]
fallback = ["nvim", "-c", "silent! source Session.vim"]
```

---

## Documentation

- [Desktop, TUI, SSH and Rex integration](docs/REX.md)
- [Benchmarks and methodology](docs/BENCHMARKS.md) for typing, log rendering, startup, memory and PTY throughput
- **[Architecture & Design](docs/ARCHITECTURE.md)**: Tokio async daemon, split tree, dual-buffer engine, and TUI.
- **[CLI Reference & Automation](docs/CLI.md)**: tmux-style commands, waiting, process runs, what carries over from tmux and what does not, and `mpx import-tmux` to convert a `.tmux.conf`.
- **[Keyboard Shortcuts](docs/KEYBINDINGS.md)**: Prefix bindings, `:` command prompt with vim aliases, and Vi copy mode.
- **[Configuration](docs/CONFIG.md)**: Prefix, key bindings, `remain_on_exit`, and `[[resume]]` rules.
- **[Installation Guide](docs/INSTALL.md)**: Package managers, static archives, and cross-platform builds.
- **[Website](https://casonadams.github.io/mpx/)**: Project overview, installation guidance, and documentation links.

To preview the website, run `mise run www-serve` and open
<http://127.0.0.1:4173/mpx/>.

---

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
