# Comparing mpx and tmux

The comparisons below used release builds of the mpx 0.4.1 working tree on 15 December 2026, before later changes. They measure the plain terminal client, not the removed shared-workspace client. Each cell shows the median and range of five runs; smaller numbers are better.

| Metric | macOS mpx | macOS tmux | Linux mpx | Linux tmux |
|---|---|---|---|---|
| Keypress to screen, idle median | 0.367 ms (0.339–0.390) | 0.415 ms (0.383–0.425) | 0.898 ms (0.880–1.036) | 0.805 ms (0.758–0.836) |
| Keypress to screen, busy split median | 0.248 ms (0.244–0.249) | 0.810 ms (0.764–0.818) | 0.896 ms (0.859–0.996) | 2.164 ms (2.086–2.200) |
| 50k plain lines to last visible line | 71.0 ms (66.9–72.3) | 204.8 ms (204.4–206.2) | 68.0 ms (64.1–68.9) | 96.1 ms (95.6–96.7) |
| Daemon RSS idle, 1 pane | 5.1 MiB (5.1–5.1) | 4.0 MiB (3.9–4.0) | 7.1 MiB (7.1–7.1) | 5.4 MiB (5.4–5.4) |

The Mac used Apple Silicon, macOS 26.6.2 and tmux 3.8. The Linux runs used the same host, a four-CPU Colima VM with 8 GiB of memory, an ARM64 Debian 13 container, Linux 6.8 and tmux 3.5a. Compare programs within each platform: the two systems use different kernels, PTYs and tmux versions.

Typing is measured from writing a key to seeing its echo on the client PTY, after six warmup keys. The busy test runs `yes` in an adjacent split. Log timing ends when a unique completion line reaches the client PTY, including delayed paint. These measurements exclude physical displays and network latency. Memory measures the idle server process, excluding children and clients.

## What happens with many linked windows

`bench/window_links.py` measures the daemon's input acknowledgement over a local connection. Each additional window points at the same pane. The test reports the median time per acknowledgement, excluding drawing and CLI launch. On the same Mac, the median at 1,000 additional windows changed from 469.8 µs to 101.6 µs after routing stopped comparing the whole window list on every keystroke.

## Reproduce

The comparison requires Python 3 and a Unix PTY. Install tmux to include its columns. Each repetition uses a fresh temporary home, socket directory, configuration and state. Rebuild first because the script reuses an existing release binary.

```sh
cargo build --release --locked
bench/run.sh --only startup,latency,spawn,idle,flood,typing,logs
python3 bench/window_links.py
```

Run `bench/run.sh` without arguments to include the baseline. Set `MPX_BIN` or `TMUX_BIN` to choose another executable, `BENCH_REPS` to increase repetitions and `BENCH_OUT` to keep the output in a chosen directory. The script writes `machine.txt`, `results.json` and `results.md` there and exits with an error on a failed measurement.
