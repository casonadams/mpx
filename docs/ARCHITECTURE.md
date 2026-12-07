# Architecture & Design

`mpx` is a Rust / Tokio daemon per session, plus thin clients: the TUI and the CLI. All of them speak the same newline-delimited JSON protocol (`src/protocol/`) over a Unix domain socket or Windows Named Pipe.

One exception carries the bulk of the traffic: a subscriber that asks for it (`Subscribe { binary: true }`, which the TUI does) and a daemon that answers `BinaryStream` switch that connection to length-prefixed binary frames (`src/wire.rs`), where pane output is raw bytes instead of escaped JSON; other events stay JSON inside their frame.

Inside the daemon, state is owned by **actors**: tokio tasks that each own their data outright and are reached only through messages. The output path shares only atomic counters and the output pacing state, which short locks guard. Every mpx process runs its tasks on a single thread to eliminate cross-thread wakeups and maximize throughput.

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

- **Pane actor**, one per pane, owns its process handle, output ring buffer, VT screen, subscribers, and pending waits. The blocking PTY reader thread forwards bytes directly to it.

Every wait is resolved inside the actor that owns the relevant state without polling:
- process exit;
- quiet output (a timer reset by output);
- a regex over the screen plus new output.

---

## 2. Panes

Every pane has a stable id (`%N`):

1. **PTY** (`--pty`): a full terminal (POSIX PTY or ConPTY) mirrored into a VT grid. The grid tracks the program's input modes (cursor keys, bracketed paste, focus events), window title (OSC 0/2) and alerts (BEL).
2. **Task**: a child process with captured stdout/stderr and no terminal emulation.

Each pane gets `MPX_ENDPOINT`, `MPX_SESSION`, `MPX_PANE`, `MPX_PANE_ID`, `TMUX`, and `TMUX_PANE` in its environment.

A pane's exit is reported only after its output has been fully read, so `wait` on exit never races the last bytes a command printed.

## Windows, links and sessions

A session's layout is a list of **indices** (`Link`s), each showing a **window** (its panes, split tree, focus and size). A window can be shown at several indices of the same session (`link-window`), and every such index shows the same panes: the panes belong to the window, not to the index. The session saves a window linked at several indices once, and the other indices point at that entry (`shares`); restore spawns its panes once and shows the window at each saved index.

Windows never cross sessions. Each session is its own daemon, with its own panes, state directory and socket, so a window of one session cannot be shown in another. `link-window`, `link-window -t`, and the window arguments of `unlink-window` and `resize-window` accept `N` or `session:N` of the session the command runs in and refuse any other session (`window ... is in another session`). Session groups (`new-session -t`) are refused for the same reason.

---

## 3. Event Stream

Output is kept in a ring buffer addressed by **absolute byte offsets**. The ring keeps at least the last 2 MB per pane, and more while it takes to hold `scrollback_lines` lines of output, up to 64 MB. It is the single source of scrollback: live screens, in the daemon and in the TUI, keep only what is on screen, so floods cost no history work. Copy mode and plain log reads rebuild scrollback on demand by replaying the ring into a fresh screen at the pane's size. A resize records the offset it happened at (`resized_at`): output before it replays at the size the pane had, the screen then resizes, and output after it replays at the new size, as the live pane took it. Every `Output` event carries `offset` and `next`, the range of the stream it covers. Multi-byte characters split across reads are held back until complete.

The daemon's `history_size` is the live screen's count of rows scrolled off the top (capped at `scrollback_lines`), so asking for it costs nothing. `capture` reads one replay screen per pane that is created on first use and then fed only the output since its last use; a resize drops it. A resize rebuilds the daemon's screen from at most the newest 2 MB of the log, and the TUI takes a resized live pane's screen from the daemon's keyframe, so splitting or closing a pane does not scale with how much scrollback the other panes keep. A pane's foreground process (`pane_current_command`, `pane_current_path`, `pane_tty`) is looked up at most every 250 ms, so those values can be that stale.

While a pane is in copy mode, or is not shown, the TUI applies none of its `Output` events: a copy-mode view is frozen as it was entered (as in tmux), and a hidden pane's screen keeps the offset it had absorbed. When the pane comes back, the TUI feeds it the bytes it missed, read from the ring, as long as they are within three quarters of the ring (`CATCH_UP_MAX`); that replays the program's output exactly. A larger gap, a pane the TUI has no screen for yet (attach), and a lagged subscriber load the screen from the daemon instead: the `Keyframe` request returns the daemon's live screen as the escape sequences that rebuild it (`vt::keyframe`), with the stream offset it is current to, so it is exact however much of the ring has been dropped. The ring is replayed only for scrollback, and when the daemon's screen has another size than the TUI needs. A synchronized update (DEC 2026) holds a pane's drawing for at most one second, after which a frame is drawn for it even if nothing else wakes the loop.

- `Subscribe { name, since }`: the pane actor first replays everything from `since`, then switches to live output atomically. `logs -f` uses this so history and live output join seamlessly without duplicate bytes.
- **Pacing** (`src/node/pacing.rs`): output flows at the speed it can be shown, as in a real terminal, so a flood never queues ahead of a keystroke's echo.
- **Only what is on screen**: the TUI subscribes with `active_window`, so of pane output it receives only the active window's. Busy panes in other windows cost the TUI nothing.
- **Layout events**: a subscriber that asks for them gets a `Layout` event whenever windows or panes are rearranged by anyone (a focus change, window switch, split, swap, or resize).

---

## 4. Durability & Recovery

State that outlives the daemon lives in the state directory (`$XDG_STATE_HOME/mpx/<session>/`). The runtime directory holds only the socket.

- **Session snapshot** (`snapshot.json`): windows, layout split trees, focus, sticky window names, the session environment, and each running pane's command, live working directory, user environment, and resume rule. It is saved atomically (temp file + rename), debounced, after every change, and marked clean on `kill-server`.
  - If the daemon starts and finds a snapshot (after a crash, a reboot or `kill-server`), it restores the layout before accepting clients, unless `restore = false` or the daemon was started with `--no-restore`.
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

`MPX_DAEMON_RENDER=1 mpx attach` opts into local Unix rendering for full-width live PTY panes. The daemon paints from its authoritative pane screen, and yields during expensive unfocused repaints so foreground output can run. The TUI keeps consuming pane events for input modes, alerts, passthrough, and fallback. The daemon owns terminal writes only while the rendering connection holds a lease. Layout changes, interactive modes, and layouts or styles the fast path does not support return control to the TUI. No setting on the daemon is required.
