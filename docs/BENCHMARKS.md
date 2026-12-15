# Comparing mpx and tmux

When a second pane was printing continuously, `mpx tui` showed a keypress in 0.208 ms on macOS and 0.872 ms on Linux at the median. The corresponding tmux results were 0.813 ms and 2.120 ms. Both mpx clients also displayed the final line of large logs sooner. tmux used less memory on both systems. The results for idle typing and pane creation varied by platform.

## Results

The comparisons used release builds of the mpx 0.4.1 working tree on 15 December 2026. Each cell shows the median and range of five runs. Smaller numbers are better. The p95 rows give the median of five within-run 95th percentiles. Check the ranges before drawing conclusions from small differences.

### macOS

The macOS runs used Apple Silicon (arm64), macOS 26.6.2 (25G83) and tmux 3.8.

On this Mac, both mpx clients had lower median typing latency at idle and with output in a second pane. The direct mpx client started and listed panes faster. tmux created 50 panes about 3% faster. Both programs took about 30 seconds to drain 100 MB of output.

| Metric | mpx | tmux | mpx / tmux |
|---|---|---|---|
| Flood 100 MB, client attached (time to pane exit) | 30.65 s (30.48–30.74) | 30.89 s (30.82–30.97) | 0.99× |
| Flood 100 MB, detached (time to pane exit) | 29.97 s (29.75–30.39) | 30.14 s (29.95–30.35) | 0.99× |
| Daemon RSS idle, 1 pane | 5.1 MiB (5.1–5.1) | 4.0 MiB (3.9–4.0) | 1.29× |
| Daemon RSS idle, 20 panes | 6.1 MiB (6.0–6.1) | 4.1 MiB (4.0–4.2) | 1.49× |
| Cold launch to first status-bar bytes (cold server) | 14.2 ms (13.4–26.4) | 16.8 ms (16.4–21.2) | 0.85× |
| 200 sequential `list-panes`, total | 786.5 ms (784.3–786.8) | 818.2 ms (817.0–819.1) | 0.96× |
| `list-panes` per-call median | 3.89 ms (3.88–3.89) | 4.05 ms (4.04–4.05) | 0.96× |
| Create 50 panes via `new-window -d` | 275.6 ms (271.4–277.3) | 267.3 ms (265.8–268.6) | 1.03× |
| `list-panes` with 51 panes, median | 4.19 ms (4.18–4.20) | 4.77 ms (4.77–4.79) | 0.88× |
| Keypress to screen, idle median | 0.367 ms (0.339–0.390) | 0.415 ms (0.383–0.425) | 0.88× |
| Keypress to screen, idle p95 | 1.055 ms (0.978–1.584) | 1.533 ms (0.843–2.175) | 0.69× |
| Keypress to screen, busy split median | 0.248 ms (0.244–0.249) | 0.810 ms (0.764–0.818) | 0.31× |
| Keypress to screen, busy split p95 | 0.336 ms (0.312–0.340) | 0.994 ms (0.962–1.021) | 0.34× |
| Shared server TUI, idle median | 0.381 ms (0.337–0.416) | 0.416 ms (0.388–0.444) | 0.92× |
| Shared server TUI, idle p95 | 0.995 ms (0.886–2.179) | 1.048 ms (0.783–1.275) | 0.95× |
| Shared server TUI, busy split median | 0.208 ms (0.201–0.210) | 0.813 ms (0.781–0.823) | 0.26× |
| Shared server TUI, busy split p95 | 0.314 ms (0.305–0.322) | 0.961 ms (0.952–1.002) | 0.33× |
| 50k plain lines to last visible line | 71.0 ms (66.9–72.3) | 204.8 ms (204.4–206.2) | 0.35× |
| 50k colored lines to last visible line | 87.2 ms (86.4–88.7) | 208.9 ms (206.1–209.4) | 0.42× |
| 50k colored UTF-8 lines to last visible line | 88.2 ms (86.0–91.1) | 428.4 ms (428.2–429.7) | 0.21× |
| Shared server TUI, 50k plain lines | 82.9 ms (78.9–83.3) | 204.8 ms (204.4–206.2) | 0.40× |
| Shared server TUI, 50k colored lines | 103.5 ms (99.3–106.5) | 208.9 ms (206.1–209.4) | 0.50× |
| Shared server TUI, 50k colored UTF-8 lines | 110.8 ms (110.8–115.7) | 428.4 ms (428.2–429.7) | 0.26× |

### Linux in Colima

The Linux runs used the same Apple Silicon host, a four-CPU Colima VM with 8 GiB of memory, an ARM64 Debian 13 container, Linux 6.8 and tmux 3.5a. Both programs ran inside the container with the same terminal settings. The timing includes VM scheduling. Compare programs within a table because the two systems use different kernels, PTYs and tmux versions.

The shared TUI took 0.872 ms at the median to echo a key with output in another pane. tmux took 2.120 ms. The shared TUI’s p95 was more variable, ranging from 2.641 to 7.342 ms across the five runs. At idle, tmux had slightly lower latency. Both mpx clients displayed the last line of every log workload sooner than tmux.

| Metric | mpx | tmux | mpx / tmux |
|---|---|---|---|
| Flood 100 MB, client attached (time to pane exit) | 16.08 s (14.77–16.40) | 21.80 s (21.50–22.81) | 0.74× |
| Flood 100 MB, detached (time to pane exit) | 15.89 s (15.56–17.84) | 19.35 s (19.14–19.81) | 0.82× |
| Daemon RSS idle, 1 pane | 7.1 MiB (7.1–7.1) | 5.4 MiB (5.4–5.4) | 1.32× |
| Daemon RSS idle, 20 panes | 7.5 MiB (7.5–7.5) | 5.5 MiB (5.5–5.5) | 1.37× |
| Cold launch to first status-bar bytes (cold server) | 8.2 ms (7.5–16.1) | 9.3 ms (9.0–13.6) | 0.88× |
| 200 sequential `list-panes`, total | 185.9 ms (183.6–191.4) | 337.9 ms (324.9–338.7) | 0.55× |
| `list-panes` per-call median | 0.91 ms (0.89–0.92) | 1.65 ms (1.61–1.66) | 0.55× |
| Create 50 panes via `new-window -d` | 90.8 ms (84.3–104.0) | 113.8 ms (107.3–117.7) | 0.80× |
| `list-panes` with 51 panes, median | 1.20 ms (1.19–1.20) | 2.19 ms (2.18–2.20) | 0.55× |
| Keypress to screen, idle median | 0.898 ms (0.880–1.036) | 0.805 ms (0.758–0.836) | 1.12× |
| Keypress to screen, idle p95 | 2.535 ms (2.189–2.768) | 2.084 ms (1.692–3.298) | 1.22× |
| Keypress to screen, busy split median | 0.896 ms (0.859–0.996) | 2.164 ms (2.086–2.200) | 0.41× |
| Keypress to screen, busy split p95 | 1.827 ms (1.525–2.488) | 3.135 ms (2.754–3.438) | 0.58× |
| Shared server TUI, idle median | 0.878 ms (0.859–0.907) | 0.825 ms (0.790–0.870) | 1.06× |
| Shared server TUI, idle p95 | 2.505 ms (2.034–2.951) | 2.406 ms (1.699–2.903) | 1.04× |
| Shared server TUI, busy split median | 0.872 ms (0.853–1.005) | 2.120 ms (2.037–2.154) | 0.41× |
| Shared server TUI, busy split p95 | 3.402 ms (2.641–7.342) | 3.091 ms (2.913–3.427) | 1.10× |
| 50k plain lines to last visible line | 68.0 ms (64.1–68.9) | 96.1 ms (95.6–96.7) | 0.71× |
| 50k colored lines to last visible line | 146.4 ms (144.6–151.8) | 190.6 ms (189.8–191.1) | 0.77× |
| 50k colored UTF-8 lines to last visible line | 138.9 ms (138.0–160.2) | 476.2 ms (474.5–477.7) | 0.29× |
| Shared server TUI, 50k plain lines | 65.4 ms (62.7–67.1) | 96.1 ms (95.6–96.7) | 0.68× |
| Shared server TUI, 50k colored lines | 145.6 ms (140.5–146.6) | 190.6 ms (189.8–191.1) | 0.76× |
| Shared server TUI, 50k colored UTF-8 lines | 142.2 ms (138.0–143.3) | 476.2 ms (474.5–477.7) | 0.30× |

Before the PTY reader change, typing in the shared TUI with a busy split took 4.531 ms at the median and 16.810 ms at p95 on the same Linux setup. The reader now combines up to 16 KiB of available output per turn. It forwards the first short reads immediately. After six consecutive reads no more than a millisecond apart, it yields to other work if the latest read is under 1 KiB. The child can fill the PTY during that 60 µs interval.

### How to interpret the results

- **Typing** uses a Python process in raw terminal mode. Each key replaces the current line with that character. A background reader measures the time from writing the key to seeing it on the client PTY. Each run drops six warmup keys and measures 120 more with a 5–8 ms pause after each response. The busy test runs `yes` in an adjacent split.
- **Logs** measures from a keypress until a unique completion line arrives on the client PTY. A raw-mode child has precomputed 50,000 numbered records in batches of 100. It emits the plain, ANSI-colored and colored Japanese streams on separate requests, then stays alive. The two mpx paths use separate sessions and share one set of tmux reference runs. This measures time to the final update, including any delayed paint. It does not require all intermediate frames to appear.
- **Shared server TUI** runs the same workload through `mpx tui` on a local Unix socket. The Rex control and terminal streams stay active. On macOS and Linux, the default local renderer can hand a single pane to the server after 35 ms of quiet. A side-by-side split always uses the client renderer. The other mpx rows use the direct tmux-style client and daemon. Each typing comparison has its own independent tmux runs. The measurements end at the PTY and exclude a physical display, desktop rendering and network latency.
- **Startup** begins without a server and ends when the first status bar bytes arrive. The harness responds to terminal capability queries so their timeout does not become part of the result. Filesystem caches can be warm.
- **Listing and creation** include the cost of launching a new command for each operation. The creation test starts 50 PTYs with `new-window -d`. Each listing test runs `list-panes` 200 times against the same server. The `latency` group lists one pane. The `spawn` group measures listings with 51 panes after the creation timer stops.
- **Memory** measures resident memory of the idle server process alone with one shell and then 19 additional `sleep` processes in their own panes. Child processes and clients are excluded. The measurements divide KiB by 1024.
- **Flood** times `yes | head -c 100000000` through pane exit. The attached client is drained continuously. The result includes the shell, kernel PTY and pipeline. Use `--only baseline` to measure the same pipeline directly in a PTY and redirected to `/dev/null`. Subtracting these times does not isolate the cost of a multiplexer.

## SSH timing

With 100 ms of added round-trip delay, opening a one-pane session took 1.75 seconds at the median. Once connected, the TUI echoed a key in 107 ms and showed a new pane width in 128 ms. The same change to the shared client reduces the number of SSH commands for the desktop. These measurements use the TUI.

| Measurement | Separate requests and streams | Reuse the open stream | Also overlap setup requests |
|---|---|---|---|
| First visible pane, ms | 1,964 (1,913–2,020) | 1,970 (1,934–1,977) | 1,749 (1,739–1,777) |
| Key to echo, ms | 107.7 (104–117) | 107.2 (104–119) | 107.1 (105–111) |
| Width change to program response, ms | 646 (629–664) | 128 (125–132) | 128 (124–131) |
| SSH commands per run | 6 | 2 | 2 |

These are three mpx release builds on the same Mac. Each column reports the median and range of five fresh logins, 55 keystrokes and 20 width changes. The timer starts at TUI launch for the first visible pane, at input for a key and at the client PTY resize for a width change. It ends when the corresponding unique marker from the foreground program appears on the client PTY. The four pane sizes are 47×49, 84×24, 65×45 and 116×31.

`bench/ssh_latency.py` runs the system OpenSSH client against a temporary AsyncSSH server on loopback with freshly generated keys. It delays each direction by 50 ms, including login and channel setup. The session is already running before the measurement. This experiment excludes packet loss, mobile app rendering and a physical network. A Rex client still gets the standard resumable terminal stream.

To repeat the last column, build the release CLI and run the following from the repository root on macOS or Linux. The extra Python dependency is only for this benchmark.

```sh
python3 -m venv target/ssh-venv
target/ssh-venv/bin/python -m pip install asyncssh==2.24.2
target/ssh-venv/bin/python bench/ssh_latency.py --rtt 100 --reps 5
```

## Why the terminal has its own renderer

Both front ends use the same workspace, connections, commands, key bindings, layout and terminal state. The desktop uses [Native Shell](https://nsh.dev/). To evaluate sharing the renderer too, `desktop/benches/tui.rs` runs a terminal component with the [NSH TUI backend](https://nsh.dev/docs/tui/) and compares it with the renderer in `mpx tui`.

| Updated area in a 120×36 pane | mpx median | mpx p95 | NSH median | NSH p95 |
| --- | ---: | ---: | ---: | ---: |
| One row | 5.54 µs | 5.58 µs | 625 µs | 647 µs |
| All 36 rows | 137 µs | 141 µs | 1.24 ms | 1.29 ms |

Each implementation receives styled terminal output, including wide characters, and must display the new marker in every changed row. Timing ends when the in-memory terminal updates, before verification. Each figure is the median of five runs of 240 measured frames after ten warmups. NSH 0.8.1 includes an engine handoff and draws to a ratatui test backend. mpx writes its incremental frame to an in-memory VT screen. Both fit a 60 Hz frame budget in this example. Keeping the mpx rendering path saves about 0.62 ms on a single-row update and 1.1 ms when all rows change. The result only compares these two TUI implementations on this workload.

Using NSH in both clients could share some menu and dialog code. The terminal client would still need raw key decoding, cell-based layout and a way to switch between drawing its own frames and letting the local server draw a pane directly. We keep that code in `src/rex/tui` and share the [workspace model](ARCHITECTURE.md#6-shared-workspaces) with the desktop. These timings exclude a real display, SSH and the server. They do not measure desktop input latency.

The same benchmark with NSH [0.9.0](https://github.com/longbridge/nsh/releases/tag/v0.9.0) in a separate build took 623 µs for one row and 1.23 ms for a full pane at the median. The corresponding mpx results were 5.54 µs and 136 µs. To repeat this comparison, use a scratch package with `desktop/benches/tui.rs`, `desktop/src/emulator.rs`, the desktop dependencies `mpx`, `tokio`, `nsh-core` and `nsh-base`, and the dev dependencies `nsh-platform-tui`, `nsh-engine`, `ratatui-core` and `serde_json`. Pin all NSH crates in the scratch manifest to `=0.9.0`. The desktop release uses 0.8.1.

## What happens with many linked windows

`bench/window_links.py` measures how long the mpx daemon takes to acknowledge input over one local connection. Each additional window points at the same pane. The test measures 14 batches of 32 requests at each window count, discards two warmups and reports the median time per acknowledgement. This measures routing and writing to the pane. It excludes drawing and launching a CLI process.

| Additional windows | 0 | 20 | 100 | 250 | 500 | 1,000 |
| --- | --- | --- | --- | --- | --- | --- |
| Before, µs | 103.6 | 103.0 | 108.6 | 130.4 | 195.7 | 469.8 |
| After, µs | 101.5 | 103.6 | 101.4 | 99.9 | 99.6 | 101.6 |

The earlier build compared the entire window list before and after each keystroke. The daemon now skips that work when a request cannot change the layout. These are two mpx builds run on the same Mac.

## Reproduce

The comparison requires Python 3 and a Unix PTY. Install tmux to include its columns. Each repetition uses a fresh temporary home, socket directory, configuration and state. Rebuild first because the script reuses an existing release binary.

```sh
cargo build --release --locked
bench/run.sh --only startup,latency,spawn,idle,flood,typing,workspace,logs
bench/run.sh --only typing,workspace,logs
python3 bench/window_links.py
cargo bench --locked --manifest-path desktop/Cargo.toml --bench tui
```

Run `bench/run.sh` without arguments to include the baseline. Set `MPX_BIN` or `TMUX_BIN` to choose another executable, `BENCH_REPS` to increase repetitions and `BENCH_OUT` to keep the output in a chosen directory. The script writes `machine.txt`, `results.json` and `results.md` there and exits with an error on a failed measurement.
