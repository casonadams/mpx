# Keyboard Shortcuts & TUI Navigation

Bindings follow tmux muscle memory. Where tmux is silent or ambiguous, they follow vim (`h/j/k/l`, `gg`/`G`, `/`, `:` commands, `q`/`Esc` to close).

---

## Prefix

The prefix defaults to **`Ctrl-b`**. Change it with `prefix = "C-a"` in the [config file](CONFIG.md). Press the prefix, release, then an action key. Pressing the prefix twice sends it to the program in the pane.

If you pause after the prefix, a shortcut popup lists common action keys after `which_key_delay_ms` (one second by default, `0` shows it at once).

### Windows

| Key | Command | Description |
| :--- | :--- | :--- |
| `c` | `new-window` | New window in current pane's directory |
| `n` / `p` | `next-window` / `previous-window` | Cycle windows |
| `0`..`9` | `select-window` | Jump to a window by index |
| `^` | `last-window` | Previous window |
| `M-n` / `M-p` | `next-window -a` / `previous-window -a` | Next / previous window with activity or a bell |
| `'` | `command-prompt -T window-target` | Prompt for a window name or index (Tab completes names), then select it |
| `.` | `command-prompt` | Prompt for a target and move this window there (`move-window -t`) |
| `,` | `command-prompt -I "#W"` | Rename window (prompt prefilled with the current name) |
| `&` | `kill-window` | Close window (asks y/n) |

### Panes

| Key | Command | Description |
| :--- | :--- | :--- |
| `%` / `\|` | `split-window -h` | Split side by side |
| `"` / `-` | `split-window` | Split stacked |
| `h` `j` `k` `l` / arrows | `select-pane -L/-D/-U/-R` | Move focus to the pane touching this one on that side; of several, the most recently focused one. At the window's edge it wraps to the opposite side (as tmux) |
| `o` / `Tab` | `next-pane` | Cycle panes |
| `;` | `last-pane` | Previously focused pane |
| `H` `J` `K` `L` | `resize-pane -L/-D/-U/-R` | Resize by 5 cells (repeatable without prefix for 500ms) |
| `Ctrl-arrows` / `Alt-arrows` | `resize-pane` | Resize by 1 / 5 cells (tmux's keys) |
| `Ctrl-o` / `Alt-o` | `rotate-window` / `rotate-window -D` | Rotate pane positions |
| `q` | `display-panes` | Show pane numbers; press a digit to select that pane |
| `z` | `resize-pane -Z` | Toggle zoom |
| `x` | `kill-pane` | Kill pane (asks y/n); focus goes to the most recently focused remaining pane (or the previous pane in layout order when none was) |
| `!` | `break-pane` | Move pane into its own window |
| `{` / `}` | `swap-pane -U/-D` | Swap with previous / next pane |
| `Space` | `next-layout` | Cycle layouts (even-horizontal, even-vertical, main-vertical, main-vertical-mirrored, main-horizontal, main-horizontal-mirrored, tiled) |
| `E` | `select-layout -E` | Spread panes evenly |
| `Alt-1`..`Alt-7` | `select-layout` | even-horizontal, even-vertical, main-horizontal, main-vertical, tiled, main-horizontal-mirrored, main-vertical-mirrored |

### Sessions

| Key | Command | Description |
| :--- | :--- | :--- |
| `s` | `palette sessions` / `choose-tree` | Interactive session and pane picker; `Ctrl-g` (`H` in the classic tree) opens Remote hosts on Unix |
| `w` | `palette sessions` / `choose-tree` | Interactive window and pane picker |
| `$` | `command-prompt -I "#S"` | Rename current session (prompt prefilled with the current name) |
| `(` / `)` | `prev-session` / `next-session` | Switch sessions |
| `d` | `detach-client` | Detach (daemon and panes keep running) |
| `D` | `choose-client` | Pick another attached client from a list; Enter detaches it |
| `Ctrl-z` | `suspend-client` | Suspend mpx and return to the shell (`fg` resumes) |

### Command Palette & Navigation

| Key | Command | Description |
| :--- | :--- | :--- |
| `Ctrl-Space` (no prefix) | `palette` | Open the unified fuzzy Command Palette |
| `:` | `command-prompt` | Command line on the status row |
| `r` | `reload-config` | Re-read `config.toml` without restarting (see [Reloading](CONFIG.md#reloading-the-config)) |
| `?` | `palette help` | Searchable key bindings list |
| `[` | `copy-mode` | Vi copy mode with 100k scrollback |
| `PageUp` | `copy-mode -u` | Enter copy mode one page up |
| `]` | `paste` | Paste the last copy |
| `#` / `=` | `list-buffers` / `choose-buffer` | The session's paste buffers |
| `t` | `clock-mode` | Big clock in the active pane |
| `i` | `display-message` | Describe the current pane on the status row |
| `~` | `show-messages` | Log of status messages |
| `<` | `display-menu` | Menu of window commands: rename, respawn, mark, kill, new window at the end |
| `>` | `display-menu` | Menu of pane commands: go to top or bottom of history, zoom, kill, break out, mark, respawn |

### Popups and menus

A menu lists its items with their keys. `j`/`k` or the arrows move the selection, Enter runs the selected item, an item's key runs that item at once, and `q` or Esc closes it. Disabled items (`-` before the name in the command) are shown but never run; separators are drawn as lines. Menus are placed with `-x`/`-y`: a cell offset, `N%`, `C` (centred, the default) or `R` (far edge).

A popup (`display-popup [-E] [-w W] [-h H] [-x X] [-y Y] [-T title] [-d dir] [-t pane] [command]`) runs its command on a pty of its own in a box over the panes, 80% of the screen by default. Keys go to the popup's command. Without `-E` the popup stays up after the command exits, and the next key closes it; with `-E` it closes as soon as the command exits.

---

## Mouse

These need `mouse = true` (the default). With `mouse = false` mpx ignores mouse events. In a read-only attach (`mpx attach -r`) right click opens no menu and middle click pastes nothing.

- Left click focuses the pane under the pointer. Left drag selects text from the press point, and releasing copies it to the clipboard and leaves copy mode, so the pane streams again.
- Drag a split border to resize the panes on either side of it.
- Scroll wheel enters copy mode and scrolls the history of the pane under the pointer, without
  moving focus.
- Middle click pastes the top paste buffer into the pane under the pointer (`paste-buffer`), focusing that pane first.
- Right click opens a menu for what is under the pointer. Its items are the same commands as the keys above, and a menu closes with `q` or Esc, as the popup menus below do:
  - a pane (the pane is focused first): horizontal and vertical split, swap up and down, kill, respawn, mark or unmark, zoom or unzoom, disable or enable input (`select-pane -d`/`-e`), break out;
  - a window tab (the window is selected first): rename, kill, respawn, new window;
  - the session name in `status-left` or `status-right`: next and previous session, new window, choose tree, detach;
  - a split border: the layouts (even horizontal and vertical, main horizontal and vertical, tiled, spread out).

In copy mode the active pane keeps the mouse for its own selection, so a right click there opens no menu.

---

## Changing bindings while running

`:bind-key [-n] key command...` and `:unbind-key [-n] key` change the keymap of the running session at once, in every attached terminal; a terminal attaching later picks them up too. `-n` binds without the prefix. `unbind-key -a` is refused. Chain commands with `\;` (`:bind r reload-config \; display-message reloaded`). Bindings last until the daemon stops; put lasting ones in `[bind]` / `[bind_root]` of `config.toml`. Only the commands in the table below are available; others fail with `unknown command`.

## Command Prompt (`Prefix :`)

Vim-style command line on the status row. Supports tab-completion, history (`Up`/`Down`), quotes, and escapes.

| Command | Aliases | Description |
| :--- | :--- | :--- |
| `split-window [-h] [-d] [-Z] [-c dir] [cmd...]` | `split`, `sp`, `vsplit`, `vs` | Split active pane (`-Z` keeps a zoomed window zoomed) |
| `new-window [-n name] [-c dir] [cmd...]` | `new`, `tabnew` | Create window |
| `rename-session NAME` | `rename` | Rename current session |
| `reload-config` | `source-file` (without a file) | Re-read the config file into the TUI and the session's daemon |
| `run-shell [-b] [-t PANE] [-d SECONDS] COMMAND` | | Run a shell command in the daemon, formats expanded for PANE; its output goes to the status row, a message per line (`-b` does not wait) |
| `if-shell [-bF] [-t PANE] SHELL-COMMAND COMMAND [COMMAND]` | | Run the first command when the shell command exits 0, else the second; with `-F` the first word is a format (true when non-empty and not `0`) |
| `wait-for [-S \| -L \| -U] CHANNEL` | | Wait for a signal on CHANNEL, or signal it (`-S`), or take (`-L`) or release (`-U`) its lock |
| `set-hook [-a] HOOK COMMAND`, `set-hook -u HOOK`, `set-hook -R HOOK` | | Set, append to, remove or run now the commands of a session hook (see [Shell, Channels and Hooks](CLI.md#shell-channels-and-hooks)) |
| `show-hooks` | | List every hook command, `HOOK COMMAND`, in an overlay |
| `set -s command-alias NAME=COMMAND` | | Make NAME a command for this prompt, bindings and hooks (`set -su command-alias NAME` removes it) |
| `source-file [-q] FILE...` | | Run the command lines of each file, in order; `-q` ignores a missing file |
| `set-option [-g] [-u] [-q] NAME [VALUE]` | `set`, `set-window-option`, `setw` | Change a UI option of this terminal until the next `reload-config` (names and values in [Options at run time](CONFIG.md#options-at-run-time)) |
| `show-options [-g] [-v] [-q] [NAME]` | `show`, `show-window-options`, `showw` | List the options, or show one on the status row |
| `rotate-window [-D\|-U] [-Z]` | `rotatew` | Move each pane to the layout slot before its own (`-D`: after); `-Z` keeps a zoomed window zoomed |
| `move-window -t INDEX` | `movew` | Move the active window to INDEX |
| `swap-window [-s INDEX] -t INDEX` | `swapw` | Exchange two windows (`-s` defaults to the active one) |
| `join-pane [-dh] [-s PANE] [-t PANE]` | `joinp`, `move-pane`, `movep` | Move PANE (default: the marked pane) next to the target (default: the active pane), stacked or side by side with `-h`; `-d` keeps the active pane focused; an emptied window goes away |
| `respawn-pane [-k] [-c DIR] [-t PANE] [CMD...]` | `respawnp` | Restart the pane's process in place; `-k` kills a running one first, otherwise only an exited pane is restarted |
| `respawn-window [-k] [-c DIR] [-t INDEX] [CMD...]` | `respawnw` | Restart every pane of the window in place; refused while a pane still runs unless `-k` |
| `find-window [-iNT] PATTERN` | `findw` | Open the sessions and windows palette filtered by PATTERN (names and titles; content search is not supported) |
| `display-message [-p] [FORMAT]` | `display` | Show the expanded [format](CLI.md#formats) on the status row; without one, describe the current pane |
| `rename-window NAME` | `renamew` | Rename active window |
| `kill-pane [-t TARGET]` | `killp` | Close pane |
| `kill-window [-t INDEX]` | `killw` | Close window |
| `kill-session` | `qa` | End the session and its panes |
| `select-pane [-t TARGET] [-Z] [-m\|-M] \| -L/-R/-U/-D` | `selectp` | Move pane focus (`-Z` keeps a zoomed window zoomed) |
| `select-pane [-t TARGET] -d\|-e` | `selectp` | Turn a pane's input off (`-d`: keys sent to it are dropped) or back on (`-e`) |
| `resize-pane -L/-R/-U/-D [N]`, `resize-pane -Z` | `resizep` | Resize / zoom |
| `link-window [-s src] [-t dst] [-a\|-b] [-k] [-d]` | | Show window `src` (default: the active one) at index `dst` as well (default: the lowest free index); `-a`/`-b` put it after or before `dst`, `-k` unlinks what is there first, `-d` keeps the active index. A window of another session is refused (see [Shared windows](CLI.md#shared-windows)) |
| `unlink-window [-k] [-t index]` | | Remove one index of a window; the window stays at its other indices. Its only index needs `-k`, which kills the window |
| `resize-window [-aA] [-LRUD] [-x W] [-y H] [-t index] [cells]` | | Give a window a size of its own, overriding the clients' size: `-x`/`-y` set it, `-A`/`-a` take the largest or smallest attached client, `-L`/`-R`/`-U`/`-D` move a border by `cells` (see [CLI.md](CLI.md#windows-and-layout)) |
| `choose-tree` | | Interactive session/window tree |
| `display-panes [-d ms]` | `displayp` | Number each pane large; a digit selects that pane, any other key dismisses. Stays `display-panes-time` ms (`-d 0`: until a key) |
| `clock-mode [-t PANE]` | | Big clock filling the pane until a key is pressed |
| `command-prompt [-1bFkN] [-I initial,...] [-p prompt,...] [-T type] [template]` | | Asks each prompt (`-p`; with a template the default is the template's command in parentheses, such as `(rename-window) `, and without one `:`). With a template the answers replace `%%` (`%1`..`%9` for the nth prompt; `%%%` quotes the answer for the command parser) and the result runs; without one the typed line runs. `-1`/`-k`: one key, no Enter. `-N`: digits only. `-F`: formats in the prompt and initial text |
| `confirm-before [-y] [-p prompt] command` | | Asks `y`/`n` (default `Confirm 'command'? (y/n)`), then runs the command on `y`. `-y` runs it at once |
| `show-messages` | `showmsgs` | Status-row messages of this session, oldest first (last 100) |
| `list-buffers [-F format]` | `lsb` | Paste buffers in a list: `name: N bytes: "sample"`, or each line formatted by `-F` (`#{buffer_name}`, `#{buffer_size}`, `#{buffer_sample}`) |
| `choose-buffer` | | Paste buffers, newest first, with a preview: Enter pastes the highlighted one, `d` deletes it, `/` filters |
| `set-buffer [-a] [-b name] [-n new] [data]` | `setb` | Store `data` in a buffer, or append with `-a`; `-n` renames the buffer |
| `show-buffer [-b name]` | `showb` | The text of a buffer, in an overlay |
| `delete-buffer [-b name]` | `deleteb` | Delete a buffer (the newest unless `-b`) |
| `load-buffer [-b name] path` | `loadb` | Store a file in a buffer |
| `save-buffer [-a] [-b name] path` | `saveb` | Write a buffer to a file (`-a` appends) |
| `paste-buffer [-d] [-p] [-r] [-s sep] [-b name] [-t pane]` | `pasteb` | Paste a buffer into a pane of this session (`-d` deletes it after) |
| `capture-pane [-p] [-e] [-J] [-S line] [-E line] [-b name] [-t pane]` | `capturep` | Capture a pane's history and screen into a buffer, or into an overlay with `-p` (see [CLI.md](CLI.md#capture-and-paste-buffers)) |
| `set-environment [-u\|-r] name [value]` | `setenv` | Set a variable for panes started afterwards; `-u` unsets it, `-r` keeps it out of new panes |
| `show-environment [name]` | `showenv` | The session environment, or one variable, in an overlay |
| `suspend-client` | `suspendc` | Stop mpx as Ctrl-Z does and return to the shell; `fg` brings it back |
| `list-clients [-t SESSION] [-F FORMAT]` | `lsc` | Attached clients, one line each (format variables as in [CLI.md](CLI.md)) |
| `detach-client [-a] [-t CLIENT]` | | Detach CLIENT, or with `-a` the other clients of this session; without `-t` this client (plain `detach` is the same) |
| `refresh-client [-S] [-C WxH] [-t CLIENT]` | `refresh` | Redraw this client (or CLIENT), giving it a size with `-C` |
| `switch-client [-t SESSION] [-l] [-n] [-p]` | `switchc`, `session` | Switch to SESSION, or to the last, next or previous session. `-c` is refused here: run it from the command line |
| `palette [commands\|sessions\|help]` | `command-palette` | Fuzzy command palette |

---

## Vi Copy Mode (`Prefix [`)

| Key | Action |
| :--- | :--- |
| `h` `j` `k` `l` / arrows | Move cursor |
| `Ctrl-u` / `Ctrl-d` | Half page up / down |
| `g` / `G` | Top / bottom of scrollback |
| `0` / `$` | Start / end of line |
| `w` / `b` | Forward / backward four columns (mpx's own motion, not a word) |
| `v` | Start character selection |
| `V` | Start line selection |
| `C-v` | Start or stop rectangle selection: the selection covers the block between its corners |
| `y` | Yank selection (syncs to OS clipboard via OSC 52) |
| `/` | Regex search forward |
| `n` / `N` | Next / previous search match |
| `q` / `Esc` | Exit copy mode |

These keys are the `copy-mode-vi` table, and each is a `send-keys -X` command: `v` runs `toggle-selection`, `y` runs `copy-selection-or-line-and-cancel`, `C-v` runs `rectangle-toggle`. Scripts run the same commands with `send-keys -t pane -X`, and rebind keys with `bind-key -T copy-mode-vi KEY send-keys -X command`; `unbind-key -T copy-mode-vi KEY` removes one, and `list-keys -T copy-mode-vi` lists the table. A binding takes effect in every attached terminal at once. The full command list is in [CLI.md](CLI.md#copy-mode). The emacs table, `copy-mode`, is bound the same way.

## Emacs Copy Mode (`mode-keys emacs`)

Set `mode_keys = "emacs"` in `config.toml`, or `set -g mode-keys emacs` at runtime, to use this table in copy mode (`Prefix [`) instead of the vi table above. Vi keys are unbound in it.

| Key | Action |
| :--- | :--- |
| `C-b` / `C-f`, Left / Right | Move cursor left / right |
| `C-p` / `C-n`, Up / Down | Move cursor up / down |
| `M-b` / `M-f` | Four columns backward / forward |
| `C-a` / `C-e`, Home / End | Start / end of line |
| `C-v` / PageDown | Scroll down a page, toward the bottom |
| `M-v` / PageUp | Scroll up a page, into history |
| `M-<` / `M->` | Top / bottom of scrollback |
| `C-Space` | Start or stop character selection |
| `C-w` / `M-w` | Copy the selection and leave (with no selection, just leave) |
| `Enter` | Copy the selection (no effect without a selection) |
| `C-g` / `Esc` / `q` | Leave copy mode |
| `C-s` / `C-r` | Open a search prompt forward / backward; `Enter` runs it |

`C-s` and `C-r` are not incremental: the search runs on `Enter`, not on each keystroke as in emacs.


## Shared workspace controls

`mpx tui` uses a focused set of controls for local and SSH sessions. When you switch windows, each keeps its zoom setting. For programs that use key releases, set `extended_keys = "on"` in [config.toml](CONFIG.md) and use a terminal that supports Kitty keyboard events. Shortcut keys stay in the TUI. Press `Ctrl-Space` without a prefix to search commands, panes, windows, sessions and configured server actions. Type part of a name, use the arrows to choose a result and press Enter. Esc dismisses the list. Try **Rename pane**, **Grow pane** or **Find in scrollback**. If your terminal intercepts Ctrl-Space, use Ctrl-b `:palette`. A server shortcut bound to the same key takes priority.

The configured prefix defaults to Ctrl-b. After the prefix, use the following keys.

| Keys | Action |
| --- | --- |
| `s` or `w` | Choose a host, session or window |
| `C` / `c` | Create a session / window |
| `n` / `p` / `1`–`9` | Next / previous / numbered window |
| `%` / `"` | Split right / below |
| Arrows, `h`, `j`, `k`, `l` | Move focus. `l` returns to the previous window when available |
| `o` / `O` | Focus next / previous pane |
| Ctrl-Arrow / Alt-Arrow | Grow the pane toward the nearest divider by one or five cells |
| `H` / `J` / `K` / `L` | Grow left, down, up or right by five cells |
| `:resize-pane -L` / `-R` / `-U` / `-D` with optional cell count | Move a divider. Use `-Z` to toggle zoom |
| `{` / `}` | Swap with the previous / next visible tiled pane |
| `:swap-pane -U` / `:swap-pane -D` | Swap in layout order, wrapping at the ends |
| `:move-window -t N` | Move the active window to position N, starting at 1 |
| `z` / `t` | Toggle zoom for this window / fit the terminal to this device |
| `$` / `,` | Rename session / window |
| `x` / `&` / `u` | Confirm pane close / window close / undo the last close |
| `[` / `PageUp` | Enter copy mode at the cursor / one page up |
| `]` | Paste the last local selection into the focused pane |
| `:` | Run `split`, `vsplit`, `tabnew`, `new`, `popup`, `float`, `minimize`, `restore`, `undo`, `hosts`, `links`, `palette`, `do NAME`, `help` or `q` |
| `?` / `r` / `d` | Help / reconnect / detach |

Use `:popup` for a new floating terminal or `:float` to move the focused pane into a floating layer. Search for **floating layer** in the palette to move, center, shrink, enlarge or minimize it. Moves and resizes use 5% of the workspace per step. Use **Raise** or **Lower** to change the stacking order when layers overlap. Choose **Restore** with the layer’s name to bring it back.

Repeat a resize key within 500 ms to keep moving the edge without the prefix. The local `resize-pane` key bindings apply to the shared TUI too. A key can only move a divider on that side of the focused pane. For `:resize-pane`, specify one direction and an optional positive cell count, or `-Z` alone. This command acts on the focused pane and rejects `-t`.

Copy mode uses the same local vi or emacs key table as a native attach. With vi keys, search with `/` or `?` and repeat with `n` or `N`. Select characters with `v` or lines with `V`. Use `y` to copy the selection or current line and `q` to leave. Scroll the focused pane with the mouse wheel or drag to copy. Hold Shift to override an application's mouse reporting if your terminal forwards the gesture.

The paste buffer belongs to the current connection and session. It clears when either changes. Remote OSC 52 requests cannot write it. Prefix `]` respects bracketed paste and the 128 KiB input limit. Shared workspaces disable copy commands that invoke a shell pipeline.

In the chooser use `j` and `k`, `/` to filter, Enter to select, `r` to refresh and `n` for a new session. Add a host with `a` and enter `build = alice@build.example.org`. Use `e` to edit and `x` to forget. An available host has answered a read-only session search. Select a session to connect. Esc or `q` goes back and cancels outstanding checks. While disconnected, press `r` to retry or `s` to switch hosts.

Use Ctrl-b `:links` to list links in the focused pane and its scrollback. Press `/` to filter, `j` or `k` to move, `Enter` or `y` to copy the full URL, or `q` to return. The selection also goes into the prefix `]` paste buffer. This command does not start a browser.

The [server keymap](CONFIG.md#rex-server-and-scripts) supports additional keys and sequences in both clients. Run `mpx keymap --json` to inspect it. Type Ctrl-b `:do NAME` in the TUI to run a configured action.

### Questions from server actions

A [Lua action](CONFIG.md#ask-for-input-from-a-lua-action) can prompt in both clients. Type to edit or filter, use ↑ and ↓ to move and press Tab to toggle a checkbox. Ctrl-u clears the field. Enter submits and Esc cancels.

When a desktop picker opens, Enter accepts the highlighted choice immediately. For example, press ↓ then Enter to choose the second item. These keys stay in the picker until it closes. When another device answers first, the TUI waits for Esc or Enter before accepting shell input again.

### Native desktop

[mpx desktop](DESKTOP.md) has its own shortcuts. On Mac, **Cmd-K** changes hosts and sessions, **Cmd-P** goes to a destination, and **Cmd-Shift-P** opens the command palette. **Cmd-Return** splits the current pane. **Cmd-Shift-Return** zooms it. These changes leave the `mpx tui` prefix and terminal shortcuts unchanged.

Run [Change theme](DESKTOP.md#choose-a-theme) from the command palette to search local themes. Use **↑** and **↓** to preview the highlighted theme in all open panes. **Return** saves it and **Esc** restores the previous colors. Typing a built-in or saved theme name directly in the command palette also works.

Open **Settings → Shortcuts**, filter by command, and click its shortcut to record or type a replacement. **Remove shortcut** leaves an action available from its menu or palette. **Reset to default** restores the original keys. A connected host can claim a shortcut or prefix. Check for **Host override** before assigning it locally. A dash below means there is no default binding in that context.

#### Navigation and controls

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| Change session or host | Cmd-K | Ctrl-Shift-K |
| Go to Anything | Cmd-P | Ctrl-Shift-O |
| Command palette | Cmd-Shift-P | Ctrl-Shift-P |
| Settings | `Cmd-,` | `Ctrl-Shift-,` |
| Toggle sidebar | `Cmd-/` | `Ctrl-Shift-/` |
| Toggle top-right Activity popover | `Cmd-.` | `Ctrl-Shift-.` |
| Cycle tab position | Cmd-Shift-S | Ctrl-Shift-S |
| Filter tabs | Cmd-Option-F | Ctrl-Alt-F |
| Reveal toolbar / pane header | Cmd-Option-T / Cmd-Option-Shift-T | Ctrl-Alt-T / Ctrl-Alt-Shift-T |
| New session on current / chosen host | Cmd-N / Cmd-Option-N | Ctrl-Shift-N / Ctrl-Alt-N |
| Refresh sessions | Cmd-R | Ctrl-Shift-R |
| Toggle full screen | Ctrl-Cmd-F | — |
| Go back / forward through pane visits | `Cmd-Option-[` / `Cmd-Option-]` | `Ctrl-Alt-[` / `Ctrl-Alt-]` |
| Dismiss notice / diagnostics | `Cmd-Shift-.` / `Cmd-Shift-,` | — |
| Show or hide workspace from another app | Ctrl-Cmd-M | Ctrl-Alt-M |
| [Toggle Quick Terminal](DESKTOP.md#quick-terminal) | Set in Interface | Set in Interface |

**Manage local server** and **Set up coding agents** open the corresponding Settings pages. Both can be assigned a shortcut. Review and confirm changes in Settings.

Under **Settings → Shortcuts**, you can also assign keys to these commands. They start without a binding.

- **Balance panes**, **Grow pane** in each direction and **Swap with previous pane** or **Swap with next pane** change the layout.
- **Toggle automatic pane balancing** controls redistribution on split and close. **Fit terminal to this device** asks the server to take its dimensions from the focused terminal.
- **Rename session**, **Rename tab**, **Rename pane**, **New named tab** and **End session** open their usual forms. **New floating terminal** opens a shell.
- **Add SSH host**, **Find sessions on all hosts**, **Connect phone over SSH**, **Change terminal font**, **Review terminal links** and **Toggle local mouse selection** are also available.

Enable the [global shortcut](DESKTOP.md#bring-the-workspace-forward) first. In lists, use ↑ and ↓ or Ctrl-K and Ctrl-J when Vim motions are enabled. Return selects an entry. Esc closes the list. In **Change session**, number shortcuts select the first nine filtered results. Choose **All hosts** to search sessions on saved servers. To run this search every time, enable **Show sessions from all hosts** in Settings. Esc cancels outstanding checks.

#### Tabs and panes

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| New tab | Cmd-T | Ctrl-Shift-T |
| Select tab by number | Cmd-1 to Cmd-9 | Ctrl-Shift-1 to Ctrl-Shift-9 |
| Next / previous tab | Ctrl-Tab / Ctrl-Shift-Tab or `Cmd-Shift-]` / `Cmd-Shift-[` | Ctrl-Tab / Ctrl-Shift-Tab |
| Move tab backward / forward | Ctrl-Shift-↑ / ↓ | Ctrl-Shift-↑ / ↓ |
| Mark tab unread | Cmd-Option-U | Ctrl-Alt-U |
| Close tab | Cmd-Option-W | Ctrl-Alt-W |
| Split using the focused pane’s proportions | Cmd-Return | Ctrl-Shift-Enter |
| Split right / below | Cmd-D / Cmd-Shift-D | Ctrl-Shift-D / Ctrl-Shift-E |
| Split toward an edge | Cmd-Shift-Arrow | Ctrl-Alt-Shift-← or ↑ for left or above |
| Next / previous pane | `Cmd-]` / `Cmd-[` | `Ctrl-Shift-]` / `Ctrl-Shift-[` |
| Focus a pane in a direction | Cmd-Option-Arrow | Ctrl-Alt-Arrow |
| Swap with the pane in a direction | Cmd-Option-Shift-Arrow | — |
| Zoom or restore | Cmd-Shift-Return | Ctrl-Alt-Enter |
| Float the focused pane | Cmd-Option-Return | Ctrl-Alt-Shift-Enter |
| Minimize floating pane | Cmd-Option-M | Ctrl-Alt-Shift-M |
| Minimize all floating panes | Cmd-Option-Shift-Return | — |
| Close focused pane | Cmd-W | Ctrl-Shift-W |
| Reopen last close | Cmd-Shift-T | Ctrl-Shift-U |
| New workspace window | Cmd-Shift-N | Ctrl-Alt-Shift-N |
| Close workspace window | Cmd-Shift-W | System window controls |

Click the terminal or its title to focus it. To focus by hovering, turn on **Settings → Interface → Focus follows mouse**. Drag a divider to resize, or search the palette for **Grow pane**. **Balance panes** restores even spacing in the active layer, including dividers you moved manually.

Search the palette for **Move pane to new tab**, **Move pane to tab**, **Move tab to new window**, **Next session**, **Previous session**, **Close other panes** or **Close other tabs**. Assign your own keys for these actions in **Edit shortcuts**.

Use **Settings → Interface → Closing tabs** to [choose what happens on the last close](DESKTOP.md#closing-the-last-tab). Undo Close retains processes for one minute by default. You can set 15 seconds, 30 seconds or **Off**. Closing a workspace window detaches.

#### Terminal

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| Larger / smaller text | `Cmd-=` or `Cmd-+` / `Cmd--` | `Ctrl-Shift-=` / `Ctrl-Shift--` |
| Reset size and keep the family | Cmd-0 | Ctrl-Shift-0 |
| Find in scrollback | Cmd-F | Ctrl-Shift-F |
| Next / previous match in Find | Cmd-G / Cmd-Shift-G | Ctrl-G / Ctrl-Shift-G |
| Quick Look for visible links and local files | Cmd-Y | — |
| Enter Copy Mode | Cmd-Shift-C | Ctrl-Shift-Y |
| Open a tab in a directory | Cmd-Shift-G outside Find | — |
| Insert a shell-quoted path without sending Return | Ctrl-Cmd-I | — |
| Previous / next shell prompt | Cmd-↑ / ↓ | — |
| Scroll one page | Cmd-PageUp / PageDown | — |
| Scroll to top / bottom | Cmd-Home / End | — |
| Start / end of line | Cmd-← / → | — |
| Delete to start of line | Cmd-Backspace | — |
| Previous / next word | Option-← / → | — |

Use **Browse** in the [path dialogs](DESKTOP.md#browse-a-directory-on-the-connected-host) to navigate the terminal host with ↑, ↓ and Return. To [upload from this device](DESKTOP.md#insert-files-from-this-device), choose **Insert File**, drop files on a terminal, or paste a clipboard image with `Cmd-V` on Mac or `Ctrl-Shift-V` on Linux and Windows. Review the upload before inserting the paths.

**Find** searches the focused pane’s screen and scrollback as they were when you opened it. It ignores case and treats punctuation literally. Return and Shift-Return move between matches. **Copy matching line** copies the whole line. On Mac, Cmd-G can resume the last search in the same pane. Prompt navigation requires a shell that reports prompt boundaries.

**Copy Mode** uses the same frozen view. Press `q` to leave. Esc clears a selection or cancels the current operation before leaving the mode.

| Keys | Action |
| --- | --- |
| `h` `j` `k` `l` or arrows | Move the cursor. Hold Shift with arrows to extend a selection. |
| `w` `b` `e` or `W` `B` `E` | Move by word or whitespace-delimited word |
| `0` `^` `$` | Line start, first nonblank or line end |
| `g` / `G`, `H` / `M` / `L` | History top / bottom, viewport top / middle / bottom |
| Ctrl-U / Ctrl-D, Ctrl-B / Ctrl-F, Ctrl-Y / Ctrl-E | Move half a page, a page or a line |
| `{` / `}` | Previous / next paragraph |
| `f` `F` `t` `T` then a character | Find a character or stop just before it. Repeat with `;` or reverse with `,`. |
| `/` / `?`, `n` / `N` | Search forward / backward, then repeat or reverse |
| `v` / `V` / Ctrl-V, `o` | Select characters, lines or a rectangle. Switch ends with `o`. |
| `y` or Return, `D` | Copy a selection or copy to the end of the line |

Programs with mouse reporting enabled receive clicks, drags and wheel input. Choose **Use mouse for local selection** in the command palette to select text in such a program. **Send mouse input to programs** restores reporting. Enable **Copy on select** under **Terminal** to copy when you release the mouse.

Choose **Review terminal links** to search OSC 8 destinations. Select a URL and press Return to review it. Only **Open link** opens it on your device.
