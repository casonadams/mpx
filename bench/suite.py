#!/usr/bin/env python3
"""mpx vs tmux benchmark suite. Driven by bench/run.sh; see docs/BENCHMARKS.md.

Isolation: every repetition gets a fresh sandbox under /tmp (short paths, since
unix socket paths are length-limited) with its own HOME, XDG_RUNTIME_DIR,
MPX_STATE_DIR and TMUX_TMPDIR. Child environments are built from scratch, so no
MPX_* or TMUX variables leak in, and every mpx/tmux call names its session and
socket explicitly. The user's real sessions are never addressed.
"""

from __future__ import annotations

import argparse
import json
import os
import shlex
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from ptyclient import PtyClient  # noqa: E402

SESSION = "bench"
STATUS_MARKER = f"[{SESSION}]".encode()  # both status bars render the session name in brackets
FLOOD_SH = "yes | head -c 100000000"
IDLE_PANES = 20
SETTLE_S = 1.0
LATENCY_CALLS = 200
SPAWN_PANES = 50
CMD_TIMEOUT = 120
STARTUP_TIMEOUT = 30
FLOOD_TIMEOUT = 600


class BenchError(RuntimeError):
    pass


def run(argv: list[str], env: dict[str, str], timeout: float = CMD_TIMEOUT) -> str:
    """Run a CLI call; any failure or timeout raises BenchError (non-zero exit)."""
    try:
        proc = subprocess.run(
            argv, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=timeout
        )
    except subprocess.TimeoutExpired as exc:
        raise BenchError(f"timed out after {timeout}s: {shlex.join(argv)}") from exc
    if proc.returncode != 0:
        raise BenchError(f"exit {proc.returncode}: {shlex.join(argv)}\n{proc.stdout}{proc.stderr}")
    return proc.stdout


def rss_kb(pid: int) -> int:
    out = subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True, timeout=10)
    if out.returncode != 0 or not out.stdout.strip():
        raise BenchError(f"ps could not read pid {pid}")
    return int(out.stdout.strip())


def pid_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


class Sandbox:
    """A fresh isolated environment for one repetition, removed by close()."""

    def __init__(self) -> None:
        self.root = Path(tempfile.mkdtemp(prefix="mpxb-", dir="/tmp"))
        self.runtime = self.root / "r"
        self.state = self.root / "s"
        self.tmpdir = self.root / "t"
        self.home = self.root / "h"
        for d in (self.runtime, self.state, self.tmpdir, self.home):
            d.mkdir()
        self.env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": str(self.home),
            "SHELL": "/bin/sh",
            "TERM": "xterm-256color",
            "XDG_RUNTIME_DIR": str(self.runtime),
            "XDG_CONFIG_HOME": str(self.home),
            "XDG_STATE_HOME": str(self.state),
            "MPX_STATE_DIR": str(self.state),
            "MPX_CONFIG": "/dev/null",
            "TMUX_TMPDIR": str(self.tmpdir),
        }

    def close(self) -> None:
        shutil.rmtree(self.root, ignore_errors=True)


class Engine:
    """Adapter exposing the same operations for mpx and tmux."""

    name = ""

    def __init__(self, binary: str, sandbox: Sandbox) -> None:
        self.binary = binary
        self.sandbox = sandbox
        self._pid: int | None = None

    def base(self) -> list[str]:
        raise NotImplementedError

    def cli(self, *args: str, timeout: float = CMD_TIMEOUT) -> str:
        return run(self.base() + list(args), self.sandbox.env, timeout)

    def client_argv(self) -> list[str]:
        """Interactive client that creates or attaches the session."""
        raise NotImplementedError

    def start_detached(self) -> None:
        """Create the session with one shell pane and no client attached."""
        raise NotImplementedError

    def new_pane(self, name: str, argv: list[str], detached: bool) -> None:
        raise NotImplementedError

    def flood(self, detached: bool) -> float:
        """Seconds for a pane to print FLOOD_BYTES and exit."""
        raise NotImplementedError

    def list_panes(self) -> None:
        self.cli(*self.list_args())

    def list_args(self) -> list[str]:
        raise NotImplementedError

    def pane_count(self) -> int:
        raise NotImplementedError

    def server_pid(self) -> int:
        raise NotImplementedError

    def stop(self) -> None:
        """Stop the sandbox server, with a process fallback on command failure."""
        try:
            pid = self.server_pid() if self._pid is None else self._pid
            self._pid = pid
        except BenchError:
            pid = self._pid
        try:
            self.shutdown()
            return
        except BenchError:
            pass
        if pid is not None and pid_alive(pid):
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass


    def shutdown(self) -> None:
        self.cli("kill-server", timeout=30)


class MpxEngine(Engine):
    name = "mpx"

    def __init__(self, binary: str, sandbox: Sandbox) -> None:
        super().__init__(binary, sandbox)
        self.endpoint = str(sandbox.runtime / "mpx" / f"{SESSION}.sock")

    def base(self) -> list[str]:
        return [
            self.binary,
            "-f", "/dev/null",
            "-s", SESSION,
            "--endpoint", self.endpoint,
            "--state-dir", str(self.sandbox.state),
        ]

    def client_argv(self) -> list[str]:
        return self.base()

    def shutdown(self) -> None:
        self.cli("kill-session", timeout=30)
        if (self.sandbox.runtime / "mpx" / "rex" / "control").exists():
            run([self.binary, "server", "stop"], self.sandbox.env, 30)

    def start_detached(self) -> None:
        self.cli("new-session", "-d")
        self.cli("new-window", "-d")  # one idle shell pane

    def new_pane(self, name: str, argv: list[str], detached: bool) -> None:
        args = ["new-window"]
        if detached:
            args.append("-d")
        args += ["-n", name, "--pty", "--", *argv]
        self.cli(*args)

    def flood(self, detached: bool) -> float:
        start = time.perf_counter()
        self.new_pane("flood", ["sh", "-c", FLOOD_SH], detached)
        self.cli("wait", "--timeout", str(FLOOD_TIMEOUT), "flood", timeout=FLOOD_TIMEOUT + 30)
        return time.perf_counter() - start

    def list_args(self) -> list[str]:
        return ["list-panes"]

    def pane_count(self) -> int:
        return len(json.loads(self.cli("list-panes", "--json")))

    def server_pid(self) -> int:
        for session in json.loads(self.cli("list-sessions", "--json")):
            if session["name"] == SESSION:
                self._pid = int(session["pid"])
                return self._pid
        raise BenchError("session missing from list-sessions")


class TmuxEngine(Engine):
    name = "tmux"
    socket = "mpxbench"

    def base(self) -> list[str]:
        return [self.binary, "-f", "/dev/null", "-L", self.socket]

    def client_argv(self) -> list[str]:
        return self.base() + ["new", "-s", SESSION]

    def start_detached(self) -> None:
        self.cli("new-session", "-d", "-s", SESSION)

    def new_pane(self, name: str, argv: list[str], detached: bool) -> None:
        args = ["new-window", "-t", f"{SESSION}:"]
        if detached:
            args.append("-d")
        args += ["-n", name]
        if argv:
            args.append(shlex.join(argv))
        self.cli(*args)

    def flood(self, detached: bool) -> float:
        done = "mpxbench-flood-done"
        start = time.perf_counter()
        waiter = subprocess.Popen(
            self.base() + ["wait-for", done],
            env=self.sandbox.env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
        )
        try:
            signal_done = shlex.join(self.base() + ["wait-for", "-S", done])
            self.new_pane("flood", ["sh", "-c", f"{FLOOD_SH}; {signal_done}"], detached)
            try:
                rc = waiter.wait(timeout=FLOOD_TIMEOUT)
            except subprocess.TimeoutExpired as exc:
                raise BenchError("tmux flood pane did not finish") from exc
            if rc != 0:
                raise BenchError(f"tmux wait-for exit {rc}: {waiter.stderr.read().decode()}")
        finally:
            if waiter.poll() is None:
                waiter.kill()
                waiter.wait()
        return time.perf_counter() - start

    def list_args(self) -> list[str]:
        return ["list-panes", "-s", "-t", SESSION]

    def pane_count(self) -> int:
        return len(self.cli("list-panes", "-s", "-t", SESSION, "-F", "#{pane_id}").split())

    def server_pid(self) -> int:
        self._pid = int(self.cli("display-message", "-p", "#{pid}").strip())
        return self._pid


# --- measurements -----------------------------------------------------------
# Each sampler runs one repetition against a fresh sandbox and returns a dict of
# metric key -> value. Units: seconds for flood, ms for latency, MiB for RSS.


def sample_flood(engine_cls, binary: str) -> dict[str, float]:
    out = {}
    for attached in (True, False):
        sandbox = Sandbox()
        eng = engine_cls(binary, sandbox)
        client = None
        try:
            if attached:
                client = PtyClient(eng.client_argv(), sandbox.env, marker=STATUS_MARKER)
                client.wait_marker(STARTUP_TIMEOUT)
            else:
                eng.start_detached()
            key = "flood_attached" if attached else "flood_detached"
            out[key] = eng.flood(detached=not attached)
        finally:
            if client is not None:
                client.close()
            eng.stop()
            sandbox.close()
    return out


def sample_baseline() -> dict[str, float]:
    """Floors for the flood: output to /dev/null, and output drained by the harness.

    Both run `yes | head` directly in a PTY with no multiplexer.
    """
    out = {}
    for key, sh in (("flood_baseline", FLOOD_SH + " > /dev/null"), ("flood_baseline_tty", FLOOD_SH)):
        sandbox = Sandbox()
        client = None
        try:
            client = PtyClient(["/bin/sh", "-c", sh], sandbox.env)
            elapsed, code = client.wait_exit(FLOOD_TIMEOUT)
            if code != 0:
                raise BenchError(f"{key} exit {code}")
            out[key] = elapsed
        finally:
            if client is not None:
                client.close()
            sandbox.close()
    return out


def sample_startup(engine_cls, binary: str) -> dict[str, float]:
    sandbox = Sandbox()
    eng = engine_cls(binary, sandbox)
    client = None
    try:
        client = PtyClient(eng.client_argv(), sandbox.env, marker=STATUS_MARKER)
        return {"startup": client.wait_marker(STARTUP_TIMEOUT) * 1000}
    finally:
        if client is not None:
            client.close()
        eng.stop()
        sandbox.close()


def sample_idle(engine_cls, binary: str) -> dict[str, float]:
    sandbox = Sandbox()
    eng = engine_cls(binary, sandbox)
    try:
        eng.start_detached()
        time.sleep(SETTLE_S)
        pid = eng.server_pid()
        if eng.pane_count() != 1:
            raise BenchError(f"{eng.name}: expected 1 pane")
        rss_one = rss_kb(pid)
        for i in range(IDLE_PANES - 1):
            eng.new_pane(f"idle{i}", ["sleep", "600"], detached=True)
        time.sleep(SETTLE_S)
        if eng.pane_count() != IDLE_PANES:
            raise BenchError(f"{eng.name}: expected {IDLE_PANES} panes")
        return {"idle_rss_1": rss_one / 1024, "idle_rss_20": rss_kb(pid) / 1024}
    finally:
        eng.stop()
        sandbox.close()


def list_latency(eng: Engine) -> tuple[float, float]:
    per_call = []
    loop_start = time.perf_counter()
    for _ in range(LATENCY_CALLS):
        t = time.perf_counter()
        eng.list_panes()
        per_call.append(time.perf_counter() - t)
    elapsed = time.perf_counter() - loop_start
    return elapsed * 1000, statistics.median(per_call) * 1000


def sample_latency(engine_cls, binary: str) -> dict[str, float]:
    sandbox = Sandbox()
    eng = engine_cls(binary, sandbox)
    try:
        eng.start_detached()
        total, median = list_latency(eng)
        return {"list_total": total, "list_per_call": median}
    finally:
        eng.stop()
        sandbox.close()


# A fresh, single-character line prevents a redraw of the previous frame
# from satisfying a later key. Both multiplexers run this same foreground
# program and the same sustained output producer beside it.
ECHO = """
import os, tty
tty.setraw(0)
os.write(1, b'typing-ready')
while key := os.read(0, 1):
    os.write(1, b'\\r\\x1b[2K' + key)
"""


LOGS = r"""
import os, tty
tty.setraw(0)
plain = b"2026-04-15 11:05:18.317 INFO "
styled = b"\x1b[2m2026-04-15 11:05:18.317\x1b[0m \x1b[1;32mINFO\x1b[0m "
order = b"ledger order_id=%05d customer_id=5506 status=ok\r\n"
international = "パッケージ %05d 実行中 状態=成功\r\n".encode()
# Precompute the lines so time spent formatting numbers is outside the sample.
streams = [
    [b"".join(prefix + body % n for n in range(i, i + 100)) for i in range(0, 50000, 100)]
    for prefix, body in [(plain, order), (styled, order), (styled, international)]
]
def emit(data):
    pending = memoryview(data)
    while pending:
        pending = pending[os.write(1, pending):]
emit(b"typing-ready")
for i, stream in enumerate(streams):
    assert os.read(0, 1) == b"g"
    for batch in stream:
        emit(batch)
    emit(b"LOG-COMPLETE-%d" % i)
os.read(0, 1)
"""


def measure_logs(client: PtyClient, name: str) -> dict[str, float]:
    results = {}
    for i, kind in enumerate(("plain", "styled", "unicode")):
        time.sleep(0.05)
        try:
            delay = client.echo(b"g", timeout=15, marker=b"LOG-COMPLETE-%d" % i)
        except TimeoutError as err:
            raise BenchError(f"{name}: missing last line of {kind} log") from err
        results[f"logs_{kind}"] = delay * 1000
    return results


def sample_logs(engine_cls, binary: str) -> dict[str, float]:
    """Compare both TUI paths to the same tmux sample, including final paint."""
    result = sample_typing(engine_cls, binary, logs=True)
    workspace = result if engine_cls is TmuxEngine else workspace_echo(binary, logs=True)
    return {**result, **{f"workspace_{key}": value for key, value in workspace.items()}}


def sample_typing(engine_cls, binary: str, *, logs: bool = False) -> dict[str, float]:
    sandbox = Sandbox()
    eng = engine_cls(binary, sandbox)
    client = None
    try:
        client = PtyClient(eng.client_argv(), sandbox.env, marker=STATUS_MARKER)
        client.wait_marker(STARTUP_TIMEOUT)
        client.expect(b"typing-ready")
        eng.new_pane("input", [sys.executable, "-I", "-c", LOGS if logs else ECHO], detached=False)
        client.wait_marker(STARTUP_TIMEOUT)
        if logs:
            return measure_logs(client, eng.name)

        def split() -> None:
            if isinstance(eng, MpxEngine):
                eng.cli("split", "-h", "-d", "-n", "busy", "--pty", "--", "yes")
            else:
                eng.cli("split-window", "-d", "-h", "yes")

        return measure_echo(client, eng.name, split)
    finally:
        if client is not None:
            client.close()
        eng.stop()
        sandbox.close()


def measure_echo(client: PtyClient, name: str, split: Callable[[], None]) -> dict[str, float]:
    results = {}
    for state in ("idle", "busy"):
        if state == "busy":
            split()
        time.sleep(0.12)
        samples = []
        for i in range(126):
            try:
                delay = client.echo(b"!" if i % 2 else b"@", timeout=2)
            except TimeoutError as err:
                raise BenchError(f"{name}: no echo in {state} at key {i}") from err
            if i >= 6:
                samples.append(delay * 1000)
            time.sleep(0.005 + (i % 5) * 0.00075)
        results[f"typing_{state}"] = statistics.median(samples)
        results[f"typing_{state}_p95"] = sorted(samples)[len(samples) * 95 // 100 - 1]
    return results


def sample_workspace(engine_cls, binary: str) -> dict[str, float]:
    """Same key-to-echo workload through the shared server and workspace TUI."""
    if engine_cls is TmuxEngine:
        sample = sample_typing(engine_cls, binary)
    else:
        sample = workspace_echo(binary)
    return {k.replace("typing_", "workspace_"): v for k, v in sample.items()}


def workspace_echo(binary: str, *, logs: bool = False) -> dict[str, float]:
    sandbox = Sandbox()
    server = client = None
    path = sandbox.root / "control"
    endpoint = f"unix://{path}"
    base = [binary, "-S", endpoint, "--autostart=false"]
    try:
        server = subprocess.Popen(
            [binary, "server", "run", "--listen", endpoint, "--state-dir", str(sandbox.state), "--restore=false"],
            env=sandbox.env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        )
        deadline = time.monotonic() + STARTUP_TIMEOUT
        while not path.is_socket():
            if server.poll() is not None or time.monotonic() >= deadline:
                raise BenchError("shared workspace server failed to start")
            time.sleep(0.005)
        run(base + ["new", SESSION, "--shell=none", "--", sys.executable, "-I", "-c", LOGS if logs else ECHO], sandbox.env)
        client = PtyClient(base + ["tui", "-s", SESSION], sandbox.env, marker=b"typing-ready")
        client.wait_marker(STARTUP_TIMEOUT)
        if logs:
            return measure_logs(client, "mpx tui")

        def split() -> None:
            run(base + ["split", "-s", SESSION, "--split", "right", "--focus=false",
                        "--shell=none", "--", "yes"], sandbox.env)

        return measure_echo(client, "mpx tui", split)
    finally:
        if client is not None:
            client.close()
        if server is not None and server.poll() is None:
            server.terminate()
            try:
                server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait(timeout=2)
        sandbox.close()


def sample_spawn(engine_cls, binary: str) -> dict[str, float]:
    sandbox = Sandbox()
    eng = engine_cls(binary, sandbox)
    try:
        eng.start_detached()
        start = time.perf_counter()
        for i in range(SPAWN_PANES):
            eng.new_pane(f"sp{i}", ["sleep", "600"], detached=True)
        elapsed = time.perf_counter() - start
        if eng.pane_count() != SPAWN_PANES + 1:
            raise BenchError(f"{eng.name}: spawn count mismatch")
        # Reuse these PTYs after the creation timer has stopped.
        _, median = list_latency(eng)
        return {"spawn_50": elapsed * 1000, "list_many": median}
    finally:
        eng.stop()
        sandbox.close()


METRICS = [
    # key, label, decimals, unit
    ("flood_attached", "Flood 100 MB, client attached (time to pane exit)", 2, "s"),
    ("flood_detached", "Flood 100 MB, detached (time to pane exit)", 2, "s"),
    ("idle_rss_1", "Daemon RSS idle, 1 pane", 1, "MiB"),
    ("idle_rss_20", "Daemon RSS idle, 20 panes", 1, "MiB"),
    ("startup", "Cold launch to first status-bar bytes (cold server)", 1, "ms"),
    ("list_total", "200 sequential `list-panes`, total", 1, "ms"),
    ("list_per_call", "`list-panes` per-call median", 2, "ms"),
    ("spawn_50", "Create 50 panes via `new-window -d`", 1, "ms"),
    ("list_many", f"`list-panes` with {SPAWN_PANES + 1} panes, median", 2, "ms"),
    ("typing_idle", "Keypress to screen, idle median", 3, "ms"),
    ("typing_idle_p95", "Keypress to screen, idle p95", 3, "ms"),
    ("typing_busy", "Keypress to screen, busy split median", 3, "ms"),
    ("typing_busy_p95", "Keypress to screen, busy split p95", 3, "ms"),
    ("workspace_idle", "Shared server TUI, idle median", 3, "ms"),
    ("workspace_idle_p95", "Shared server TUI, idle p95", 3, "ms"),
    ("workspace_busy", "Shared server TUI, busy split median", 3, "ms"),
    ("workspace_busy_p95", "Shared server TUI, busy split p95", 3, "ms"),
    ("logs_plain", "50k plain lines to last visible line", 1, "ms"),
    ("logs_styled", "50k colored lines to last visible line", 1, "ms"),
    ("logs_unicode", "50k colored UTF-8 lines to last visible line", 1, "ms"),
    ("workspace_logs_plain", "Shared server TUI, 50k plain lines", 1, "ms"),
    ("workspace_logs_styled", "Shared server TUI, 50k colored lines", 1, "ms"),
    ("workspace_logs_unicode", "Shared server TUI, 50k colored UTF-8 lines", 1, "ms"),
]

PLAIN = "plain"  # result column for the engine-independent flood baseline

# group name, metric keys, sampler, per_engine
GROUPS = [
    ("flood", ["flood_attached", "flood_detached"], sample_flood, True),
    ("baseline", ["flood_baseline", "flood_baseline_tty"], sample_baseline, False),
    ("idle", ["idle_rss_1", "idle_rss_20"], sample_idle, True),
    ("startup", ["startup"], sample_startup, True),
    ("latency", ["list_total", "list_per_call"], sample_latency, True),
    ("spawn", ["spawn_50", "list_many"], sample_spawn, True),
    ("typing", ["typing_idle", "typing_idle_p95", "typing_busy", "typing_busy_p95"], sample_typing, True),
    ("workspace", ["workspace_idle", "workspace_idle_p95", "workspace_busy", "workspace_busy_p95"], sample_workspace, True),
    ("logs", ["logs_plain", "logs_styled", "logs_unicode", "workspace_logs_plain",
              "workspace_logs_styled", "workspace_logs_unicode"], sample_logs, True),
]


# --- reporting --------------------------------------------------------------


def summarize(values: list[float]) -> tuple[float, float, float]:
    return statistics.median(values), min(values), max(values)


def cell(values: list[float], decimals: int, unit: str) -> str:
    if not values:
        return "not run"
    med, lo, hi = summarize(values)
    return f"{med:,.{decimals}f} {unit} ({lo:,.{decimals}f}–{hi:,.{decimals}f})"


def render(results: dict, reps: int, machine: str) -> str:
    lines = ["# mpx vs tmux benchmark results", "", "## Machine", "", "```", machine.rstrip(), "```", ""]
    lines += [
        f"Repetitions per cell: {reps}. Each cell is the median with (min–max) across repetitions.",
        "Lower is better for every metric. The ratio column is mpx median divided by tmux median.",
        "",
    ]
    lines += ["| Metric | mpx | tmux | mpx / tmux |", "|---|---|---|---|"]
    for key, label, decimals, unit in METRICS:
        per = results.get(key, {})
        mpx_vals = per.get("mpx", [])
        tmux_vals = per.get("tmux")
        if tmux_vals is None:
            tmux_cell, ratio = "not installed (skipped)", "n/a"
        else:
            tmux_cell = cell(tmux_vals, decimals, unit)
            ratio = (
                f"{summarize(mpx_vals)[0] / summarize(tmux_vals)[0]:.2f}×"
                if mpx_vals and tmux_vals and summarize(tmux_vals)[0] > 0
                else "n/a"
            )
        lines.append(f"| {label} | {cell(mpx_vals, decimals, unit)} | {tmux_cell} | {ratio} |")

    base = results.get("flood_baseline", {}).get(PLAIN, [])
    tty = results.get("flood_baseline_tty", {}).get(PLAIN, [])
    if base:
        base_med = summarize(base)[0]
        lines += [
            "",
            "## Flood overhead",
            "",
            "Floor: `yes | head -c 100000000 > /dev/null` run directly in a PTY, with no multiplexer and no "
            "terminal output. Overhead is each run's median minus the floor's median, so it includes the "
            "multiplexer and the terminal output it renders.",
            "",
            "| Run | Time | Overhead vs floor |",
            "|---|---|---|",
            f"| Floor: plain PTY, output to /dev/null | {cell(base, 2, 's')} | baseline |",
        ]
        if tty:
            tty_med = summarize(tty)[0]
            lines.append(
                f"| Plain PTY, output drained by the harness | {cell(tty, 2, 's')} | "
                f"{tty_med - base_med:+.2f} s ({tty_med / base_med:.2f}×) |"
            )
        for label, key in (("attached", "flood_attached"), ("detached", "flood_detached")):
            for engine in ("mpx", "tmux"):
                vals = results.get(key, {}).get(engine)
                if not vals:
                    continue
                med = summarize(vals)[0]
                lines.append(
                    f"| {engine}, {label} | {cell(vals, 2, 's')} | "
                    f"{med - base_med:+.2f} s ({med / base_med:.2f}×) |"
                )
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--mpx", required=True, help="path to the mpx binary")
    parser.add_argument("--tmux", default="", help="path to tmux; empty skips tmux columns")
    parser.add_argument("--reps", type=int, default=5, help="repetitions per metric (>= 5)")
    parser.add_argument("--out", required=True, help="output directory for results.json/results.md")
    parser.add_argument("--only", default="", help="comma-separated groups: " + ",".join(g[0] for g in GROUPS))
    args = parser.parse_args()
    if args.reps < 5:
        parser.error("--reps must be at least 5")

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    machine_file = out / "machine.txt"
    machine = machine_file.read_text() if machine_file.exists() else "(machine info not recorded)\n"

    engines: list[tuple[str, type[Engine], str]] = [("mpx", MpxEngine, args.mpx)]
    if args.tmux:
        engines.append(("tmux", TmuxEngine, args.tmux))
    else:
        print("tmux not found: skipping tmux columns", file=sys.stderr)

    wanted = {g.strip() for g in args.only.split(",") if g.strip()}
    results: dict[str, dict[str, list[float]]] = {}
    for group, keys, _, per_engine in GROUPS:
        for key in keys:
            results[key] = {name: [] for name, _, _ in engines} if per_engine else {PLAIN: []}
    for key, *_ in METRICS:
        results.setdefault(key, {name: [] for name, _, _ in engines})

    for group, keys, sampler, per_engine in GROUPS:
        if wanted and group not in wanted:
            continue
        for rep in range(1, args.reps + 1):
            if per_engine:
                for name, cls, binary in engines:
                    print(f"[{group}] {name} rep {rep}/{args.reps}", file=sys.stderr, flush=True)
                    sample = sampler(cls, binary)
                    for key in keys:
                        results[key][name].append(sample[key])
            else:
                print(f"[{group}] rep {rep}/{args.reps}", file=sys.stderr, flush=True)
                sample = sampler()
                for key in keys:
                    results[key][PLAIN].append(sample[key])
        (out / "results.json").write_text(json.dumps(results, indent=2))

    report = render(results, args.reps, machine)
    (out / "results.md").write_text(report)
    print(report)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except BenchError as exc:
        print(f"bench error: {exc}", file=sys.stderr)
        sys.exit(1)
