# Keyboard Shortcuts & TUI Navigation

Bindings follow tmux muscle memory. Where tmux is silent or ambiguous, they follow vim (`h/j/k/l`, `gg`/`G`, `/`, `:` commands, `q`/`Esc` to close).

---

## Prefix

The prefix defaults to **`Ctrl-b`**. Change it with `prefix = "C-a"` in the [config file](CONFIG.md). Press the prefix, release, then an action key. Pressing the prefix twice sends it to the program in the pane.

If you pause after the prefix, a shortcut popup lists common action keys after `which_key_delay_ms` (300 ms by default, `0` shows it at once).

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
| `s` | `palette sessions` / `choose-tree` | Interactive session and pane picker |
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
| `kill-server` | `qa` | Terminate session daemon |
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

A [Lua action](CONFIG.md#ask-for-input-from-a-lua-action) can prompt in both clients. Type to edit or filter, use ↑ and ↓ to move and press Tab to toggle a checkbox. Ctrl-u clears the field. Enter submits and Esc cancels. When another device answers first, the TUI waits for Esc or Enter before accepting shell input again.

### Native desktop

Click a terminal body or its title to focus that pane. Open [Themes & panes](DESKTOP.md#themes-and-panes) to enable **Focus follows mouse**, dim inactive panes or turn automatic balancing off. **Balance panes** in the palette restores even spacing in the focused layer, including dividers you moved manually.

Choose **Terminal font** in the sidebar or **Change terminal font** in the command palette. Search by family name, use ↑ and ↓ to preview a match, and use − and + to change the size. Press Enter or **Apply** to save, or Esc to cancel. **Reset** followed by **Apply** restores system monospace at 14 pt. **Larger text** and **Smaller text** in the palette save the size and keep the selected family.

Use **Connect phone** in the sidebar or **Connect phone over SSH** in the palette to copy the [Rex address](REX.md#connect-the-rex-mobile-app-over-ssh) for the local workspace.

Drag a divider to resize. Choose **New floating terminal** in the palette, then drag the cross in its header to move the layer or its lower right grip to resize it. The outline previews the change. Releasing the pointer sends one update for the whole layer, including its splits. For keyboard control, search the command palette for **Grow pane** and choose a direction. Each step moves the nearest divider by 5% of the terminal area. The command palette searches sessions, windows, visible panes, hosts and actions. Use **Swap with next pane** or **Swap with previous pane** in a tiled split. **Move window left** and **Move window right** reorder the current tab. Choose **Next window** or **Previous window** to switch tabs. The palette also offers rename, floating panes, restore, text size and fitting the terminal to this device.

The terminal sends clicks, drags and wheel input to programs that enable mouse reporting. Other panes keep native selection and scrollback. To select text in a mouse-enabled program, choose **Use mouse for local selection** in the command palette. Choose **Send mouse input to programs** to switch back. This preference lasts until you close the window.

Open the command palette and choose **Review terminal links** to search OSC 8 destinations. Links appear underlined. Select a URL and press Enter to review it. Only the **Open link** button opens it on your device. Both clients keep this list fixed while you choose, even if a running program prints new links.

Find searches the focused pane’s text and scrollback as they were when you opened it. It shows the latest 100 matching lines, newest first, and ignores case. Click a result or press `Enter` to copy the full line with its original capitalization. `Esc` returns to the terminal without copying.

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| Command palette | Cmd-P or Cmd-K | Ctrl-Shift-P |
| Show or hide workspace from any app (enable [Global Shortcut](DESKTOP.md#bring-the-workspace-forward) in the tray) | Ctrl-Cmd-M | Ctrl-Alt-M |
| Themes & panes | `Cmd-,` | `Ctrl-Shift-,` |
| Move through palette or font results | ↑ / ↓ or Ctrl-K / Ctrl-J | ↑ / ↓ or Ctrl-K / Ctrl-J |
| Larger / smaller terminal text | `Cmd-=` or `Cmd-+` / `Cmd--` | `Ctrl-Shift-=` / `Ctrl-Shift--` |
| Reset size to 14 pt, keep the family | Cmd-0 | Ctrl-Shift-0 |
| Find in scrollback | Cmd-F | Ctrl-Shift-F |
| New session / window | Cmd-N / Cmd-T | Ctrl-Shift-N / Ctrl-Shift-T |
| Split right / below | Cmd-D / Cmd-Shift-D | Ctrl-Shift-D / Ctrl-Shift-E |
| Focus another tiled pane | Cmd-Option-Arrow | Ctrl-Alt-Arrow |
| Toggle zoom | Cmd-Enter | Ctrl-Shift-Enter |
| Window by number | Cmd-1 through Cmd-9 | Ctrl-Shift-1 through Ctrl-Shift-9 |
| Toggle sidebar | Cmd-B | Ctrl-Shift-B |
| Confirm pane close | Cmd-W | Ctrl-Shift-W |
| Reopen last close | Cmd-Shift-T | Ctrl-Shift-U |

Choose **Find sessions on all hosts** in the palette to search by host and session name. Use ↑ and ↓ to move, Return to connect and Esc to cancel the search.

Closing the desktop window detaches. A close that supports undo keeps its process alive for up to 60 seconds. Use the explicit end-session action to stop the session.
