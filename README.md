# mpx

[![Crates.io](https://img.shields.io/crates/v/mpx.svg)](https://crates.io/crates/mpx)
[![CI](https://github.com/casonadams/mpx/actions/workflows/ci.yml/badge.svg)](https://github.com/casonadams/mpx/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-blue.svg)](LICENSE)
[![Documentation](https://img.shields.io/badge/docs-casonadams.github.io%2Fmpx-blue)](https://casonadams.github.io/mpx/)

mpx is a Rust terminal multiplexer with tmux keys, a server that speaks the Rex control and terminal protocols, and an optional server tray. Use the same sessions from the command line, a terminal, or Rex on another device.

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

Run `mise run desktop` or use the [Cargo build instructions](docs/REX.md#build-from-source) to build the CLI, optional `rex` command, and tray.

```sh
mpx                        # open a terminal session
mpx server status          # show the SSH address on macOS and Linux
mpx server logs -n 10      # local server diagnostics
mpx rex new dev --window Shell
mpx block ls -s dev -w Shell -q
mpx attach -t dev          # Ctrl-b d detaches
```

On macOS and Linux, open `mpx`, press Ctrl-b `s`, then Ctrl-g to manage remote hosts. Add the full SSH address from `mpx server status` on the host and select its session. For Rex on iOS, enter that same address in **Add Remote Host**. See [SSH setup](docs/REX.md#connect-the-rex-mobile-app-over-ssh).

Open `mpx.app` on macOS or `mpx-gui` on Linux and Windows for the [server tray](docs/DESKTOP.md). The tray starts, stops and restarts the local server, copies its address and offers Start at Login. Use plain `mpx` to attach to sessions.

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

The window is laid out for the clients the `window_size` option names: `latest` (the default) follows the most recently active client, `smallest` lays it out so every client sees all of it, `largest` for the biggest client, and `manual` uses `default_size`. `mpx resize-window -x 100 -y 30` gives a window a size of its own, which overrides that for the window until it is resized again. `mpx link-window` shows a window at a second index of the same session, and `mpx unlink-window` removes one index; the panes are shared. Linking a window of another session, and session groups (`new-session -t`), are refused: windows belong to one session.

On macOS and Linux, `mpx attach` lets the daemon draw eligible full-width panes directly on your local terminal. The daemon can also deliver plain, unbound keystrokes to the focused pane. Paste, shortcuts and mouse input stay with the terminal client. Interactive overlays, side-by-side splits and remote sessions use client rendering. Set `MPX_DAEMON_RENDER=0` to keep all input and drawing in the client.

---

## Survives Crashes and Reboots (`mpx restore`)

For sessions created through the Rex API, `mpx server` restores layouts with fresh shells and can restart verified foreground programs. See [shared server resume rules](docs/CONFIG.md#resuming-a-program-after-server-restart).

For native sessions, the server continuously and atomically snapshots your workspace. When it reopens a native session after a crash, a reboot or `mpx kill-session`, it brings back:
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

- [Tray, SSH and Rex integration](docs/REX.md)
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
