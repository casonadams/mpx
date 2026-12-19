# Architecture & Design

One mpx server process owns all newly started sessions for an account and runtime directory. Each session has its own actor, snapshot and private socket. The desktop, terminal and SSH clients use the same pane processes. Sessions already running in a legacy independent daemon are discovered without moving their panes.

The native CLI and tmux-style TUI use newline-delimited JSON (`src/protocol/`) over a Unix socket or Windows named pipe. When both sides negotiate `BinaryStream`, subscriptions switch to length-prefixed frames (`src/wire.rs`). The output frames carry raw bytes. Other events carry JSON. Within the shared server, a local client calls the same request dispatcher and receives events through a bounded channel. Separate daemons still use their sockets.

Tokio actors own the session and pane state. Clients send messages to the actor responsible for each operation. The output path shares atomic counters and uses short locks around output pacing.

```mermaid
graph LR
    C[Clients: TUI / CLI] --> S[Session actor]
    S --> P1[Pane actor %0]
    S --> P2[Pane actor %1]
    S --> SN[(snapshot.json)]
    P1 -->|numbered events| C
```

---

## 1. Actors

- **Session actor** owns:
  - the workspace (windows, split trees, focus history) and the pane registry (name and `%N`);
  - exited-pane history and the idempotency cache;
  - the session snapshot.

  Pane exits arrive on the same mailbox as client requests, so every request sees a consistent layout. Requests that take time (log reads, waits, and kills) resolve their pane through the session and talk to it directly, ensuring no requests block the session actor.

- **Pane actor**, one per pane, owns its process handle, output ring buffer, VT screen, subscribers, and pending waits. The PTY reader forwards bytes directly to it. Linux and macOS use Tokio readiness notifications and a nonblocking PTY master. Other platforms use the portable PTY implementation.

Every wait is resolved inside the actor that owns the relevant state without polling:
- process exit;
- quiet output (a timer reset by output);
- a regex over the current screen or recent output since the request.

---

## 2. Panes

Every pane has a stable id (`%N`):

1. **PTY** (`--pty`): a full terminal (POSIX PTY or ConPTY) mirrored into a VT grid. The grid tracks the program's input modes (cursor keys, bracketed paste, focus events), window title (OSC 0/2) and alerts (BEL).
2. **Task**: a child process with captured stdout/stderr and no terminal emulation.

Each pane gets `MPX_ENDPOINT`, `MPX_SESSION`, `MPX_PANE`, `MPX_PANE_ID`, `TMUX`, and `TMUX_PANE` in its environment.

A pane's exit is reported only after its output has been fully read, so `wait` on exit never races the last bytes a command printed.

## Windows, links and sessions

A session's layout is a list of **indices** (`Link`s), each showing a **window** (its panes, split tree, focus and size). A window can be shown at several indices of the same session (`link-window`), and every such index shows the same panes: the panes belong to the window, not to the index. The session saves a window linked at several indices once, and the other indices point at that entry (`shares`); restore spawns its panes once and shows the window at each saved index.

Links stay within one session. The Rex `session.transfer_window` operation can move a window and its running panes between sessions hosted in the same server process. The source session releases the window on transfer. `link-window`, `link-window -t`, and the window arguments of `unlink-window` and `resize-window` accept `N` or `session:N` of the session the command runs in and refuse any other session (`window ... is in another session`). Session groups (`new-session -t`) are refused for the same reason.

---

## 3. Event Stream

Output is kept in a ring buffer addressed by **absolute byte offsets**. The ring keeps at least the last 2 MB per pane, and more while it takes to hold `scrollback_lines` lines of output, up to 64 MB. It is the single source of scrollback: live screens, in the daemon and in the TUI, keep only what is on screen, so floods cost no history work. Copy mode and plain log reads rebuild scrollback on demand by replaying the ring into a fresh screen at the pane's size. A resize records the current offset (`resized_at`). Replay reflows text at the requested width and uses the most recent 64 changes in height to replay cursor movement at the height the program used. Consecutive resizes without output share an offset. Every `Output` event carries `offset` and `next`, the range of the stream it covers. Multi-byte characters split across reads are held back until complete.

The daemon's `history_size` is the live screen's count of rows scrolled off the top (capped at `scrollback_lines`), so asking for it costs nothing. `capture` reads one replay screen per pane that is created on first use and then fed only the output since its last use; a resize drops it. A resize rebuilds the daemon's screen from at most the newest 2 MB of the log, and the TUI takes a resized live pane's screen from the daemon's keyframe, so splitting or closing a pane does not scale with how much scrollback the other panes keep. A pane's foreground process (`pane_current_command`, `pane_current_path`, `pane_tty`) is looked up at most every 250 ms, so those values can be that stale.

While a pane is in copy mode, or is not shown, the TUI applies none of its `Output` events: a copy-mode view is frozen as it was entered (as in tmux), and a hidden pane's screen keeps the offset it had absorbed. When the pane comes back, the TUI feeds it the bytes it missed, read from the ring, as long as they are within three quarters of the ring (`CATCH_UP_MAX`); that replays the program's output exactly. A larger gap, a pane the TUI has no screen for yet (attach), and a lagged subscriber load the screen from the daemon instead: the `Keyframe` request returns the daemon's live screen as the escape sequences that rebuild it (`vt::keyframe`), with the stream offset it is current to, so it is exact however much of the ring has been dropped. The ring is replayed only for scrollback, and when the daemon's screen has another size than the TUI needs. A synchronized update (DEC 2026) holds a pane's drawing for at most one second, after which a frame is drawn for it even if nothing else wakes the loop.

- `Subscribe { name, since }`: the pane actor first replays everything from `since`, then switches to live output atomically. `logs -f` uses this so history and live output join seamlessly without duplicate bytes.
- **Pacing** (`src/node/pacing.rs`): output flows at the speed it can be shown, as in a real terminal, so a flood never queues ahead of a keystroke's echo.
- **Only what is on screen**: the TUI subscribes with `active_window`, so of pane output it receives only the active window's. Busy panes in other windows cost the TUI nothing.
- **Layout events**: a subscriber that asks for them gets a `Layout` event whenever windows or panes are rearranged by anyone (a focus change, window switch, split, swap, or resize).

---

## 4. Durability & Recovery

State that outlives the daemon lives in the state directory (`$XDG_STATE_HOME/mpx/<session>/`). The runtime directory holds only the socket.

- **Session snapshot** (`snapshot.json`): windows, layout split trees, focus, sticky window names, the session environment, and each running pane's command, live working directory, user environment, and resume rule. It is saved atomically (temp file + rename), debounced, after every change, and marked clean on `kill-session`.
  - If the daemon starts and finds a snapshot (after a crash, a reboot or `kill-session`), it restores the layout before accepting clients, unless `restore = false` or the daemon was started with `--no-restore`.
  - PTY panes re-run their command in their last directory. Panes matching `[[resume]]` rules expand their resume command or fallback (e.g. `claude --resume {id}`, `omp --restore {id}`, `nvim -c 'silent! source Session.vim'`).
  - `mpx restore` restores on demand.
- **Pane scrollback** (`scrollback/<pane>`, while `restore` is on): each running PTY pane's newest output (`RING_CAPACITY`, from a line start) with its screen size. The session hands it to a writer thread with every snapshot save and every 5 seconds, for panes that wrote since; files are written atomically, and a save deletes the files of panes not in the snapshot (all of them while `restore` is off). On restore the saved output is replayed into a screen at its saved size and captured as text with colors and joined wrapped lines, which the new pane's log and screen start with, so the old program's modes, queries and alternate screen do not reach the new one.
- **Session log** (`daemon.log`): one file per session that the daemon, its attached TUIs and every mpx command for the session append to, in one line format. It holds the daemon's own log; every panic of an mpx process (with a backtrace); each TUI's attach line (mpx version, `TERM_PROGRAM`, `TERM`, size, windows, panes); each TUI's exit and why (`client exit: detached`, or a warning for SIGHUP/SIGTERM, ended terminal input or a failed terminal write, which also end the client); recoveries from missed output (a lag, a pane rebuilt from its full log); and a `WARN ... slow:` line for any step of 250 ms or more: a session request or timer (`session request Node(Send`, `session scrollback flush`), a pane actor's work (`pane 3 parsing output`), pane output held back for a terminal that is behind (at most once a second), and a TUI's event-loop steps (handling a key, input waiting to be handled, preparing, building or writing a frame (with its size in bytes), catching up or building scrollback). A watchdog thread in the TUI writes `stalled: still in <step> after <n>ms` while a step runs past 2 s and every 5 s after, so a freeze is on record even when mpx is killed during it. Request lines name the request kind, never its data. Past 10 MB the log moves to `daemon.log.1`, replacing the one before.
- **Idempotency**: `Idempotent { key, request }` runs a request at most once per key. Concurrent repeats wait for the first result and later repeats get it from a bounded cache (1024 keys, 10 minutes).

---

## 5. TUI

- **DEC 2026 Synchronized Updates**: zero-flicker redraws.
- **Vi Copy Mode**: 100k-line scrollback, regex search, visual selection, and OSC 52 system clipboard synchronization.
- **Command Palette (`Ctrl-Space`)**: instant fuzzy search across Commands, Sessions & Windows, and Keybindings.
- **Popups and menus**: `display-popup` runs a command on its own pty in a box over the panes; `display-menu` opens window and pane menus on `Prefix <` and `Prefix >`.
- **Outer terminal**: focus events, titles (`set-titles`) and bells (`bell-action`, `visual-bell`) follow their options (see [CONFIG.md](CONFIG.md)); hyperlinks (OSC 8), underline styles and synchronized output pass through.

On macOS and Linux `mpx attach` requests direct rendering for full-width live PTY panes by default. Set `MPX_DAEMON_RENDER=0` for client rendering. The daemon paints from its authoritative pane screen, and yields during expensive unfocused repaints so foreground output can run. The TUI keeps consuming pane events for input modes, alerts, passthrough, and fallback. The daemon owns terminal writes only while the rendering connection holds a lease. The client checks the lease on a timer and retains it for a single pane with an unchanged layout and status row. A PTY resize revokes the lease for every pane in the layout. Layout changes, interactive modes, and layouts or styles the fast path does not support return control to the TUI. No setting on the daemon is required.

On macOS and Linux, `mpx tui` can also request a lease for one full-width, focused pane in an in-process session after 35 ms of quiet. It keeps the ordinary control and data streams open. A private `MPX-RENDER/1` request on a second connection to the same Unix socket identifies the current client, server instance, session and pane. The client verifies both peer processes and the executable identity. The server verifies the local peer credentials and session membership, reserves the renderer, and derives the terminal path from the received descriptor. A competing viewer keeps drawing locally. Session changes, prompts, overlays and disconnects end the lease. `MPX_DAEMON_RENDER=0` disables this path too.

Both TUIs read a raw Unix terminal in the event loop when possible. Other inputs use a bounded crossterm reader. The local client can give the active renderer temporary access to its nonblocking, read-only terminal descriptor and one end of a socket pair using `SCM_RIGHTS`. The daemon verifies that the descriptor refers to the same terminal as its existing output lease. It only accepts printable ASCII bytes that the client's current key map would forward unchanged. The session checks the attached client, focused pane ID, synchronization, read-only state and input permissions. The pane encodes keys using its current keyboard modes.

At the first unhandled read the daemon releases the input descriptor and sends the complete chunk back through the socket pair. The TUI drains those bytes before resuming terminal reads. This preserves input order through escapes, UTF-8, mouse events and bracketed paste. A resize or disconnection also ends delegation. The terminal descriptor stays local. SSH, the desktop, Rex clients and independent servers continue to use only the regular workspace protocol.

All three terminal renderers draw short bursts immediately and pace sustained output to one new frame per 4 ms. Unrelated output cannot use the focused pane's allowance for replies to a keystroke. A pending frame remains scheduled after the last read.

## 6. Shared workspaces

`src/rex` serves the Rex control and terminal protocols on a private listener. Each managed session owns a native daemon endpoint and its own actors. Existing compatible local sessions can be discovered without taking ownership of their lifetime. Session, window and block IDs bind requests to a specific object even when labels or positions change. Layout edits validate the complete tree before committing. Undo keeps a recently closed PTY briefly in the same server process.

A control WebSocket carries JSON calls, replies and events. A short-lived ticket opens a terminal data stream with a Ghostty snapshot. The pane actor then queues output, resizes and theme updates in order on that stream. Each resize carries the owner and cell measurements at the time of the request. The sender waits for a safe boundary in the VT parser before inserting a control record. The receiver verifies record checksums, limits allocations and restores the terminal grid before applying new bytes. For a short disconnect the server retains up to 64 KiB of delivered wire bytes, including control records. It separately tracks the process generation, source byte offset and last dimensions. A resumed stream replays missing wire bytes, restores any size and theme changes at the cursor, then sends new output. A replaced process, missing history or resize across undelivered output requires a fresh snapshot. Terminal input and edits are never replayed.

An mpx server offers `limits.mpx_reflow` to its own workspace clients. When both ends select `mpx.data.terminal.v1`, a width change sends a replacement snapshot over the same WebSocket. An empty binary message marks the boundary, even in the middle of an escape sequence. The snapshot includes the unfinished sequence and establishes the new byte offset. The server groups drag events over 16 ms and skips the 64 KiB replay buffer for this mode. A lost connection requires a new ticket. Rex clients continue to use `rex.data.terminal.v1` with byte resumption.

During setup, servers advertising `mpx_ordered_bootstrap` answer the session and keymap requests in receive order. Both requests can share an SSH round trip. A data ticket already grants read access, so each client can open the terminal while waiting for the size claim. The control loop still processes the claim before resizing or sending input.

The control connection has its own 60-second grace period. The server marks a disconnected client lost, releases active size claims and preserves its subscriptions. A new connection with the same principal and reconnect token can reclaim that client. Each welcome rotates the token. Clients only use a token for the same endpoint and pinned server instance. An explicit detach drains accepted input and sends a close frame, even if an interrupted bootstrap had already attached to a session.

`src/rex/workspace` handles connection state, ownership, the visible layout, edits and streams for both clients. `src/rex/tui` draws the terminal view with mpx's incremental renderer. `desktop` builds native widgets using NSH, with a terminal emulator adapter backed by `mpx::vt`. Both clients use `TerminalView` and share server bindings, workspace actions, forms, mouse reporting, host discovery and reconnects. The tray owns shared preferences. Each native window owns its connection, input target and dialogs. The last focused window supplies the app menu. Quick Terminal selects or creates its named session before its first view. An explicit directory browse uses the active session and pane, and drops late replies when the picker closes. The desktop adds a local command table for native menus, key equivalents and remapping. It separates actions from the session picker and destination search. An optional `target.complete` lookup on the connected server lists tabs and panes in other sessions without opening their terminal streams. The viewer checks the destination again after a session switch. The TUI retains control of its raw keyboard and incremental screen updates. See [the renderer comparison](BENCHMARKS.md#why-the-terminal-has-its-own-renderer). Each pane accepts the initial snapshot and subsequent host dimensions. A client can resize its own viewport while another device controls wrapping. A short viewport displays the bottom of the live grid and treats the hidden rows as extra scrollback. Cursor placement, mouse reports and copy mode all account for this offset.

The desktop checks the active host and its advertised local listener before applying a startup command or session folder. A custom agent socket travels with an SSH route in memory and reaches only the local SSH child process. It stays out of the endpoint URI and remote command. Changing the agent also prevents reuse of the previous reconnect token on the new route.

For cross-window moves, the desktop checks the source server instance and uses stable session, tab and pane IDs. A move keeps the original program and its stream. Grouped closes verify the remaining targets between operations. The last-tab policy uses a revision check on the server. The undo queue expires each item on its own deadline. The tray combines activity across windows so a tab visible in either window counts as seen.

A desktop upload holds the selected regular files open through confirmation. The client checks the connection and target before inserting the final shell-quoted paths. An interrupted transfer can leave completed files on the server. It never submits a command.

A snapshot carries at most 524,288 history cells. After decoding, both clients use their own scrollback limit for live output, up to 20,000 rows or 4,194,304 cells per pane at the current width. The terminal UI polls the data streams in turn so a noisy pane cannot starve a quieter one. The terminal clients use the same frame scheduler. It draws focused key echoes immediately and limits background output redraws. GUI dependencies stay out of the headless CLI. SSH connects the same protocol through the remote `rex __internal dial-stdio` command. See [deployment and verification](REX.md).

Child exit and final output drain independently. Blank grid rows share cell storage until a row changes. The ASCII scroll fast path is restricted to complete lines whose overwritten contents cannot affect the visible grid or retained history.
