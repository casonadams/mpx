# Use mpx from a terminal or Rex client

Plain `mpx` attaches to a local session with tmux bindings and starts or reuses the shared server. Other devices can open the same session. In the Rex API, a tab is a **window** and a pane is a **block**. Use `mpx rex` for scripts that use Rex command names.

## Build from source

Use Rust 1.95 or later for the CLI and server and Rust 1.97 or later for the tray. The tray is a separate Cargo project so the server and terminal client can be installed on a headless machine. It uses AppKit on macOS, GTK 4.14+ on Linux (install `libgtk-4-dev` on Ubuntu 24.04), and the native Windows backend.

Run `mise run desktop` from the repository root, or use these commands:

```sh
cargo build --locked --release --features rex-cli --bins
cargo build --locked --release --manifest-path desktop/Cargo.toml --target-dir target
```

The first command builds `target/release/mpx` and `target/release/rex`. Omit `--features rex-cli` for just mpx. The second builds the tray `mpx-gui` in the same directory. On Windows add `.exe`. For prebuilt executables, choose the [server or workspace archive](INSTALL.md#choose-a-release-archive).

```sh
./target/release/mpx server start --json
./target/release/mpx rex new dev --window Shell
./target/release/mpx attach -t dev
# Press Ctrl-b d to detach.
```

For a macOS app bundle, run `python3 desktop/package-macos.py target/release/mpx-gui`. Open `target/desktop/mpx.app` for the [server tray](DESKTOP.md). `mpx rex version --json` and the server's `server.version` API include the Git commit, build time in UTC and dirty flag when available. Local builds can set `MPX_BUILD_COMMIT`, `MPX_BUILD_EPOCH` (Unix seconds) and `MPX_BUILD_DIRTY` (`true` or `false`) at compile time.

## Connect from another mpx terminal

1. On the macOS or Linux **host**, run `mpx server start` if needed, then copy a full SSH address from `mpx server status`. For Tailscale, check that both devices can reach the host on the tailnet.
2. On the macOS or Linux **client**, open `mpx`. Press `Ctrl-b`, then `s` to open the session picker. Press `Ctrl-g` to open **Remote hosts**.
3. Press `a` and enter `build = ssh://user@host/absolute/socket`, using your own label and the address from step 1. Press Enter, then select the saved host and its session.

The client uses OpenSSH and the remote account must permit Unix-socket forwarding. Verify the host key before trusting a new host. A full socket address needs no remote `rex` executable. The tray can keep the server running but does not open or attach to sessions.

## Connect the Rex mobile app over SSH

Starting the mpx server creates a private socket on the host. To reach it from iOS, add an SSH host in Rex. The phone needs a route to the host and an SSH login for the account running mpx. Anyone with that access can run commands and read session output. No separate mpx network port or pairing service is needed.

1. On macOS or Linux, [install or build mpx](INSTALL.md#choose-a-release-archive). Check SSH access for the account. On a Mac, see [Remote Login](https://support.apple.com/guide/mac-help/allow-a-remote-computer-to-access-your-mac-mchlp1066/mac). In [Rex settings on iOS](https://www.superlogical.com/rex/docs/reference/ios-settings), generate or import a key and authorize its **public** key on the host.
2. Run `mpx server start` (or `mpx server status` for a running server). Copy **Local network (SSH)** for the same network or a **Tailscale** SSH address if both devices use Tailscale. Tailscale addresses are shown when the local Tailscale CLI reports them. **This device only** is the Unix socket, not a phone address. For a custom socket, use the same selector, for example `mpx -S unix:///tmp/example/control server status`.
3. In Rex on the phone, choose [**Add Remote Host**](https://www.superlogical.com/rex/docs/reference/ios-actions). Use the **full** address, for example `ssh://alice@studio.local/tmp/mpx-501/rex/control`. Replace the hostname with a reachable name or IP address if needed. For a different SSH port, use `alice@host:2222` before the path. Keep the path from your own server.
4. Verify the SSH host key fingerprint before trusting the host. Keep the server running, select a session and [check the live session](#check-the-live-session).

`mpx server start --json` and `mpx server status --json` include `connection_addresses`, an array of `{ "label": ..., "uri": ... }` objects. Copy an SSH URI for the phone; `This device only` identifies the local Rex control socket. The list is empty when the connected endpoint is not a confirmed local listener. The hidden autostart status command does not discover addresses.

For mpx clients, `session.list` and `session.attach_all` return session summaries with `session_id`, `label` and, when available, `mpx_native_socket`: the absolute path to that session's native Unix socket on the server. This is not the Rex control socket in the SSH URI. The field is omitted on unsupported endpoints.

### If the phone cannot find the session

- **No server running** — Open `mpx` on the SSH host or run `mpx server start` to start it without opening a terminal session. Use `mpx server status` to find the full SSH address.
- **Host unreachable** — Check the hostname, SSH port and network. A `.local` name may only work on the same network. Try a reachable IP address in **Add Remote Host**, keeping the same socket path.
- **SSH works but the session list differs** — Compare `mpx rex ls` and `mpx server status` on the host. Check the account and the socket path. A [Rex SSH address](https://www.superlogical.com/rex/docs/linux/remote-access) without a path can launch another server, especially if a different `rex` is on the SSH login's PATH.
- **Socket or forwarding error** — Confirm the same server is still running. Check with the administrator that the SSH account can [forward to a Unix socket](https://man.openbsd.org/sshd_config#AllowStreamLocalForwarding). Keep the socket private to its owner.

### Optional SSH lookup without a socket path

For connections such as `ssh://alice@build.example.org`, the noninteractive SSH login needs to find the mpx build of `rex`. Use a separate account for side-by-side testing. If `~/.local/bin` is on that account's PATH, run the following from the checkout. With an unpacked server archive, replace `"$PWD/target/release/rex"` with `"$PWD/rex"`. Keep any existing Rex installation intact.

```sh
mkdir -p "$HOME/.local/bin"
ln -s "$PWD/target/release/rex" "$HOME/.local/bin/rex"
"$HOME/.local/bin/rex" server start --json
```

From a machine with SSH access, check which build is selected and compare the `instance_id` and `endpoint` to the server you started.

```sh
ssh -T alice@build.example.org 'command -v rex && rex version'
ssh -T alice@build.example.org 'rex --autostart=false __internal autostart-status'
```

With a full socket address on macOS or Linux, mpx uses OpenSSH Unix-socket forwarding without starting a remote shell or helper. The remote server must already be running and the SSH login must allow Unix-socket forwarding. Pathless addresses use `rex __internal dial-stdio` over SSH stdin/stdout; shell startup output on stdout can corrupt that byte stream.

### Check the live session

Open a test pane in plain `mpx` and choose that same session and pane on the phone. In the pane, run this one-minute check. It prints the process ID, a counter and the current terminal size in rows and columns.

```sh
sh -c '
  n=0
  while [ "$n" -lt 60 ]; do
    printf "%s %s " "$$" "$n"
    stty size
    n=$((n + 1))
    sleep 1
  done
'
```

- Give the phone control of the pane. Rotate the screen and toggle the keyboard. The size should follow the phone, and the terminal and phone should show the same counter.
- Background the app or change networks for several seconds. The counter should keep advancing in the terminal. After reconnecting, check the process ID and current count, then scroll back to earlier lines.
- Press Ctrl-C on the phone. At the shell prompt, paste `printf '%s\n' 'café 東京'` and press Enter once. Check for one result line on each screen. Close the phone app and confirm the terminal shell still responds.

If the session is missing, [check the login and socket](#if-the-phone-cannot-find-the-session). If the size stays fixed, check the pane owner with `mpx block call -s SESSION -b BLOCK size` on the host.

An attached native TUI cannot replace the size requested by the current pane owner. This works for server-managed sessions and standalone TUI sessions whose daemon supports resize ownership. If a standalone session was started by an older mpx, its daemon must restart after upgrading. When the owner releases the pane or disconnects, the next owner’s requested size takes over. If there is no such request, the daemon restores the last size requested by a native viewer.

## Manage hosts from mpx

```sh
mpx hosts add build alice@build.example.org
mpx hosts list --json
mpx hosts check build
mpx -S build ls --json
mpx hosts edit build --endpoint ssh://alice@build.example.org:2222
mpx hosts remove build
```

Listing, saving and forgetting hosts with `mpx hosts` only changes or reads your device's `peers/hosts.json` in the mpx state directory. Removing a profile leaves the host and its sessions alone. `hosts check` explicitly contacts the named hosts, or all saved hosts with no arguments. It never starts a missing server. You can give `hosts add` multiple addresses in priority order. An alternate address is tried only during connection establishment. Reconnecting to a different server identity requires a fresh selection. Input and edits queued for a disconnected session are discarded.

For scripts written for Rex, `rex hosts` and `mpx rex hosts` use the account directory on the local server (`hosts.list`, `hosts.put` and `hosts.remove`). These commands use the local server even when `-S` points elsewhere. `rex hosts check --json` includes each address tried before the host's deadline and a status for that host. The deadline covers all fallback attempts. The local directory server can start on demand unless you pass `--autostart=false`.

Use [Lua host declarations](CONFIG.md#declaring-hosts-for-rex-clients) to share entries with Rex clients that read the account directory. Use explicit IDs to keep host identities when migrating from Rex. Hosts from other servers never populate device profiles automatically.

When a Rex command targets a name such as `rex -S build ls`, an explicit address or a device profile takes precedence. The CLI consults the account directory only if no device profile has that name. A failed connection to a device profile never redirects to a different host in the account directory.

For interactive use, [connect from another mpx terminal](#connect-from-another-mpx-terminal).

## Linux socket activation

On a Linux SSH host with a [systemd user manager](https://www.freedesktop.org/software/systemd/man/latest/systemd.socket.html), you can let the first connection start the server. Run these commands on the host as the account that will run the sessions. Keep the executable at a stable path.

```sh
mpx server install --user --dry-run
mpx server install --user
mpx server status --json
```

Review the dry run before installing. The command writes `mpx-rex.socket` and `mpx-rex.service` under `$XDG_CONFIG_HOME/systemd/user` (normally `~/.config/systemd/user`). It enables the account socket at `$XDG_RUNTIME_DIR/mpx/rex/control` with mode 0600. A connection can now start the service even with `--autostart=false` because the socket is already listening. See the service log with `journalctl --user -u mpx-rex.service`.

Omit `--user` to also request [lingering](https://www.freedesktop.org/software/systemd/man/latest/loginctl.html) so the user manager can run at boot and after logout. If the system denies the request, the socket remains enabled during login sessions. `--user` leaves any existing linger setting alone.

To change server options, repeat the installation with flags after `--`, for example `mpx server install --user -- --no-fs --max-sessions=8`. Use absolute paths for `--config` and `--state-dir`. New options apply on the next service start. A detached server that already owns the socket must finish before installation. Locally edited units are left alone.

**Removing the service ends all programs managed by that service.** Use `mpx server uninstall --dry-run` to preview removal and `mpx server uninstall` to stop the service and remove its two units. Lingering is unchanged. Both commands support `--json`. The installer does not use sudo, install a system package or copy binaries over SSH.

## Server and command line

```sh
mpx server run                         # foreground, useful for diagnostics
mpx server start --json                # detached, reuses a running server
mpx server status --json
mpx server logs -n 20
mpx server stop --if-idle
```

Run one of the first two commands. To set an environment variable on a newly started server, use `mpx server start --env NAME=value`. Use `--env NAME` to take its current value from your shell. Repeat the option for more variables. If the server is already running, the command reports the names that it could not apply without printing their values. `server stop` without `--if-idle` stops the managed sessions too. The default listener lives under the mpx runtime directory. A custom `--listen unix:///absolute/path` uses a private parent directory (mode 0700). The server creates separate session sockets and state beside that listener. Pass `--state-dir PATH` for a durable location, `--restore=false` for an empty start, `--no-fs` to disable file transfer, and `--max-sessions`, `--max-windows`, `--max-panes` or `--max-blocks` to change resource limits. Set a limit to 0 to disable it.

A server restart reopens managed session layouts with fresh shells. Program resumption requires a verified report or an explicit detection rule. See [restart behavior and Lua settings](CONFIG.md#resuming-a-program-after-server-restart). Losing a client connection leaves the original programs running.

On macOS and Linux, new panes without a shell override use the server's configured `default_shell`, then its usable `$SHELL`, then the server account's login shell, then `/bin/sh`. A remote client does not supply its own login shell as the default.

Use `--extra-listen` once per additional private endpoint at startup. These addresses reach the same server, sessions, access checks and connection limit. On Unix keep each socket inside a directory only your account can access. This example uses the default primary socket plus a second path for an SSH login.

```sh
mpx server start --extra-listen "unix://$HOME/.mpx-ssh/control" --json
mpx -S "unix://$HOME/.mpx-ssh/control" server status --json
```

The status includes every listener and marks the primary one. The vendor CLI’s `rex hosts` command looks up its local account server even with `-S`. On a test account with `XDG_RUNTIME_DIR` set, Rex 1.0.1 uses `unix://$XDG_RUNTIME_DIR/rex/server.sock`. If that socket belongs to an existing installation, keep it separate. Use the primary address for logs, service activation and offline recovery. If a server already runs, `server start` reuses it with its existing addresses. Select additional addresses when launching a new server.

**`mpx server stop --discard` deletes the server's saved sessions.** The command waits for the last snapshot to finish before clearing session files, or clears them offline when the server has already stopped. Pass the original `--state-dir DIR` for a custom state directory. With `--if-idle` a refusal leaves the saved sessions intact. Host registrations and native session snapshots stay in place; independent sessions from older builds are not stopped.

`server logs` and `server stop` apply to local endpoints. To read the lifecycle log of a detached server, choose the same `-S` and `--state-dir` you used to start it. Follow the newest entries with `mpx server logs --follow`. `--all` shows the whole active file. Log entries exclude request bodies, terminal data and shell arguments. Foreground servers send diagnostics to stderr. Use `--log-format text` or `json` and `--log-level debug`, `info`, `warn` or `error` when launching the server. `--log-max-size` clears the detached file before it grows past 50 MiB by default. A value of `0` disables the size limit.

Use `-S` or `--server` to select a saved name, an explicit `ssh://user@host:port` endpoint or a `unix:///absolute/path` socket. `MPX_REX_SERVER` sets a default for mpx. If it is unset, `rex` and `mpx rex` also honor `REX_SERVER`. An explicit `-S` takes precedence over both settings. `REX_AUTOSTART=0` or `--autostart=false` disables implicit startup. A saved local socket may be a tunnel, so mpx never creates a server in its place.

Use `mpx rex COMMAND` anywhere the examples below use Rex syntax. `mpx -S build COMMAND` also selects this syntax. This disambiguates commands like `mpx ls`, `mpx run` and `mpx split`, which retain their local tmux behavior. Pass a session with `-s`, a window with `-w` and a block with `-b`. Prefer IDs from JSON when scripting.

```sh
mpx rex new app --window Shell --json
mpx rex split -s app --label tests --ratio 35 --json
mpx rex send -s app -b tests 'pwd'
mpx send-key -s app -b tests enter
mpx rex capture -s app -b tests --trim
mpx rex run -s app --wait --shell=none -- cargo test
mpx window ls -s app --json
mpx block ls --all
mpx whoami -s app -b tests --json
mpx window focus -s app next --wrap
mpx block inspect -s app tests --json
mpx block call -s app -b tests size
mpx api list --json
mpx api describe session.new_split --json
mpx api call -s app session.list_blocks
mpx events -s app --all --json
```

On an mpx server, default splits balance the affected dividers that were already even. Three side-by-side panes get thirds, including when you split from the Rex TUI or phone. Pass `--ratio` to set an explicit split size without moving existing dividers.

For `block call`, use the short name from `api.methods` in `block inspect --json`. For example, `size` reads terminal dimensions. For a fully qualified method name or a server operation, use `api call`. The `--timeout` and `--for` flags accept durations such as `250ms` and `1m30s`. A connection timeout of zero expires immediately.

Without an explicit session or a current target, `window ls` and `block ls` list all sessions. Pass `--all` to request this even inside a session. The table includes a session column when the server has multiple sessions. Use `block ls --all -w WINDOW` to show only that window’s blocks. If more than one session has that window name or number, add `-s SESSION` to resolve the window. Quiet listings (`-q`) always print full IDs, even with `--short`. `whoami` reads the current block only when its environment matches the selected server. Supply `-s`, `-w` and `-b` to identify a specific target. `api describe` prints a readable outline by default. Pass `--json` for input and output schemas. For example, `mpx api describe session.bootstrap --json` shows how to read the selected session, walk its split layout, and locate terminal data tickets. In `size_changed` events, `owner` is a client ID or null, as in live Rex events. A local build omits `server.version.dirty` when the build didn’t provide Git metadata.

Use `--` before a child command. `--shell=none` passes an argument vector directly. `--wait` returns the child's exit code. Use either `--json` for structured results or `-q` for identifiers on supported commands. `window ls` and `block ls` accept `-A` for `--all`. For `client ls` and `events` spell out `--all`. `mpx actions` and `mpx keymap` inspect actions and bindings. See [configuration](CONFIG.md#rex-server-and-scripts) for Lua. The [Rex server API](https://www.superlogical.com/rex/docs/automate/server-api) describes the control and data connections.

With `rex api call`, a top-level `session_id` in the JSON body selects and attaches the session. Use a complete `session:UUID`. If you also pass `-s` it must resolve to the same ID. For example, `rex api call session.view -s dev` looks up the ID for you.

For scripts, status 0 means success. Status 1 covers execution failures and refused requests. Status 2 means invalid arguments. Status 3 covers missing resources or methods. A command that needs a server can return 4 when autostart is disabled and the server is unavailable. Explicit service probes such as `server status` return 1 in this case.

When a Mac client sends `server.apple.grant_file_access` for dropped files, mpx checks up to 256 absolute paths and reports each as `readable` or `denied`. Paths use the server's filesystem. mpx doesn't redeem macOS sandbox extension tokens. Use `mpx cp` for files the remote host can't already open. With `--no-fs` this method is disabled. `server.apple.privacy_status` returns an empty list because mpx has no provider for macOS privacy decisions.

To resize a pane in plain `mpx`, use the prefix and Ctrl-Arrow or `:resize-pane -R 10`. See [keyboard shortcuts](KEYBINDINGS.md).

## Open a link in an app

Use `mpx client ls` to find an attached app. A command such as `mpx open -C CLIENT https://example.org/docs` asks that app to handle the link. Without `-C`, the command tries `REX_CLIENT` for the current server, then the pane owner, then the only connected app. If several apps are available, name one explicitly. A symlink named `rex-open` to the mpx executable can be used as `BROWSER`. mpx leaves that setting up to you.

A compatible attached client decides whether to open a requested link or file. Use `mpx cp` to transfer files or directories; the server's `--no-fs` option disables file transfer.

## Local agents

`mpx skill show` prints a guide to inspecting and controlling sessions. `mpx skill status --json` lists the account’s agent integrations. To preview a change, use `mpx skill setup --agent codex --dry-run`. Remove `--dry-run` to install. `mpx skill remove --agent codex` removes the mpx-managed guide and startup hook. Use `--project` for the current repository. These commands work on this machine even when your last workspace was remote.

The [Rex agent conventions](https://www.superlogical.com/rex/docs/automate/agent-skill) use a shared guide for Codex, OpenCode and Pi and a separate one for Claude Code. Removing the shared guide affects all its readers. Repeat `--agent` to select multiple agents. With no selection, setup detects installed agents, falling back to the shared guide. Use `--session-naming` to suggest task labels. Subsequent setup preserves your choice. Check an existing guide before replacing it with `--force`.

Installed files invoke `mpx`, which needs to be on the agent’s PATH. The account-level Claude Code and Codex hooks provide local context on session start. Approve new hooks in the agent if prompted. Project hooks are available for Claude Code. A shared background process can inherit another pane’s environment, so use explicit targets.

## Terminal settings and events

Send literal text with `mpx rex send`. Use `mpx send-key -s app -b tests shift+a enter` for key events. Each name sends a press followed by a release. Use `--action press`, `--action repeat` or `--action release` to send one phase. Use `shift+1` for `!` on a US keyboard and `plus` or `+` for a literal plus sign. For example, `ctrl++` and `ctrl+plus` are equivalent. Modifier names are case insensitive and include `option`, `opt`, `command`, `cmd`, `win` and `meta`. Use `ctrl+c` with `send-key`. The physical name `key_c` belongs to the `client.key` API. mpx checks the entire key sequence before sending the first press.

Rex clients can pass a physical key plus text through `client.key` or a key event in `block.event`. Run `mpx api describe client.key --json` for the key names and fields. The server skips unfinished composition, preserves committed text and checks the foreground program’s modes when the event reaches the pane. This includes application cursor mode, xterm `modifyOtherKeys` and the [Kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/). A `handled` result of `false` means a shortcut didn’t intercept the event. The program may already have received it.

To pass host focus changes and extended keys through plain `mpx`, set `focus_events = true` and `extended_keys = "on"` in the local [TOML config](CONFIG.md). Both default to off.

The server remembers each viewer’s requested size and theme. `mpx block call -s app -b tests size` includes the owner and the time of each viewer’s last requested size under `desired`. A request from a viewer who doesn’t own the pane waits until that viewer takes ownership. The terminal honors the foreground, background, cursor, palette and light or dark scheme supplied through `options.theme` or `com.superlogical.terminal.set_theme`. A program can query colors with OSC 4 and OSC 10–12, request the scheme with `CSI ? 996 n` and subscribe to changes with `CSI ? 2031 h`. Its own OSC color changes stay in effect until reset. Reconnecting restores both the defaults and the program’s overrides.

When the pane width changes, the mpx server rewraps the text for connected clients.

Each window keeps its zoom setting across tab switches. Use `session.zoom_block` with a `window_id` to zoom the focused pane in that window without switching to it. Use `block_id` to focus and zoom a particular pane. Omit `zoom` to toggle it.

`mpx api describe session.new_window --json` shows the wire format. A terminal block can specify `options.env` with string or numeric values. Set a variable to `false` or `null` to remove it. `path_prepend` lists directories to prepend to PATH. `size` accepts `columns`, `rows` and optional `cell_width_px` and `cell_height_px`. The local limit is 1,000 rows and 1,000 columns. `initial_input` is sent once on creation. A command that exits within 250 ms stays visible for inspection, even if it succeeded. Set `exit.quick_exit_threshold_ms` to `0` to disable this behavior.

Follow `mpx events -s app --all --json` for window, label and focus changes. Block events include the terminal title, working directory, bells, desktop notifications, progress and program status reports. The clients show activity in the workspace. For subscribed terminals, the server reports foreground process changes and checks the terminal’s own processes for listening TCP ports. It doesn’t connect to those ports. Port reporting depends on the host OS and `lsof`. Mouse selections and OSC 8 link clicks send `selection_copied` and `url_clicked` when the program hasn’t requested the mouse. A remote escape sequence cannot write the local clipboard, open a link or run a local shell command. Welcome blocks retain their current step and use a text view in mpx.

## Terminal capabilities

A new server normally uses `xterm-256color`. To enable `xterm-rex` on one account, review the proposed changes first. These commands use the [Rex terminfo CLI](https://www.superlogical.com/rex/docs/reference/cli) syntax.

```sh
mpx terminfo status --json
mpx terminfo setup --dry-run
mpx terminfo setup
mpx terminfo show
```

Setup uses `tic -x` and keeps an existing compiled entry. It places the mpx entry under `~/.terminfo`, stores the account guard and host list in the mpx config directory (`ssh_config` and `terminfo-hosts`), checks the generated SSH guard with `ssh -G` and adds an Include at the top of `~/.ssh/config`. The guard changes only `TERM=xterm-rex` to `xterm-256color` on destinations without a recorded entry. Use `--entry-only` to leave SSH untouched. Run `mpx terminfo remove` to remove the managed guard and Include. The compiled description stays available for running programs.

Earlier builds used shared paths for SSH guards. The new paths leave old files and includes alone. If you enabled this feature in an older build, review the existing SSH includes and the dry run before enabling it again. Without an active mpx guard, automatic terminal selection falls back to `xterm-256color`.

On Linux, administrators can preview a machine-wide install with `mpx terminfo setup --system --dry-run --json`. Running it without `--dry-run` requires permission to write to `/usr/share/terminfo` and `/etc/ssh/ssh_config.d/50-mpx.conf`. It checks the generated file with `/usr/bin/ssh -G` and leaves the administrator's SSH configuration alone. The fallback needs an unconditional `Include /etc/ssh/ssh_config.d/*.conf` in `/etc/ssh/ssh_config`. The account file `~/.config/mpx/ssh_config` takes precedence. Check [OpenSSH compatibility on Linux](https://www.superlogical.com/rex/docs/linux/installation) before deploying it. To remove only that managed drop-in use `mpx terminfo remove --system`. Use per-account setup on macOS.

`mpx terminfo host install alice@build.example.org` pipes the description into the remote account's `tic` over SSH. Use `-- -p 2222` for a port or `-- -i PATH` for a key. The supported SSH options are `-p`, `-i`, `-l` and `-J` with separate arguments. The host and any resolved alias are exempted only after success. This applies to all logins to that host. List recorded names with `mpx terminfo host ls` and remove a name with `mpx terminfo host forget NAME`.

The server checks the managed files locally at startup. It doesn't run user SSH configuration during startup or status checks. Custom guards are left alone and cannot activate automatic selection. Use `REX_TERM` to force a terminal type, or start a new server with `REX_TERM=auto` to select by installed capabilities. Existing sessions keep their environment.

## Compatibility and verification

The target is Rex API revision 31. The server implements control requests, subscriptions, session layouts, terminal data streams, sizing, resume, snapshots, file transfer and a subset of Rex Lua. It supports SSH to a host you control. It has no Rex cloud login, Tailscale listener, pairing service or Apple push integration. Rex-specific extensions, Lua packages and client actions may be unavailable. Native sessions imported from another daemon have limited cross-session moves and undo. Local tmux clients see floating layers as ordinary windows.

On macOS, comparing `api list --json` and `actions --json` from the same Rex 1.0.1 client against clean servers gave the following results. Counts are for named methods and actions. A matching name does not establish support for every option or error message.

| Interface | mpx | Rex 1.0.1 | Differences |
| --- | ---: | ---: | --- |
| Server and session methods | 72 | 82 | The five `server.pairing.*` and five `server.tailscale.*` methods are absent. |
| Terminal methods | 20 | 20 | Both expose the same names. |
| File and onboarding methods | 4 | 4 | Two methods per block type. |
| Tunnel methods | 0 | 1 | No port-forwarding blocks or `com.superlogical.tunnel.info`. |
| Actions on a clean server | 24 | 25 | The tunnel action is absent. |

Two schema details differ. mpx defines the recursive layout anchor once per bootstrap schema and describes the owner in a `size_changed` event as a client ID or null, matching the values sent on the wire.

[Ghostty’s VT library](https://lib.ghostty.org/vt/guide-snapshots.html) 1.1.0 restored mpx terminal snapshots before and after phone-sized resizes. Text, cursor positions and history lengths matched the same sequence on Rex. Ghostty also recovered the same linked cells, destinations and active cursor link in three OSC 8 fixtures.

Rex for iOS 1.0.2 connected over SSH to mpx 0.5.0 on macOS and attached to a session. The rotation and reconnect checks above used a simulated client. Use a separate account for initial testing and keep a working Rex setup until your workflows have passed.

On macOS or Linux the following test simulates the two SSH channels over subprocess pipes and exercises the binary terminal protocol without needing a device or a copy of Rex.

```sh
cargo test --locked --test cli -- rex::mobile::
```

To rerun the two-way check on macOS or Linux with a separate Rex installation, use the command below. By default the test looks for `rex` on the current PATH. The test rejects mpx’s own `rex` alias. Set `MPX_REX_REFERENCE` to the absolute path of the separate Rex installation if needed.

```sh
cargo test --test cli -- --ignored interoperability::
```

Each test runs a fresh server with a private socket and a temporary home. It adds and lists a host using the client’s default account socket, creates a session through the other CLI, drives the shared workspace at 39×60 and 83×20, sends shifted keys, checks capture, splits the pane and swaps it while retaining focus, then stops the test server. For a separately installed Rex CLI to use `server stop` against mpx, both commands need the same `XDG_RUNTIME_DIR`. On macOS and Linux the mpx command publishes its primary socket, process ID, process start identifier and instance ID in a private `runtime.json` there. It skips an existing record. `mpx server stop` can also use the primary control socket directly.
