#!/usr/bin/env python3
"""Time OpenSSH attachment, interactive echo and rewrapping on a delayed loopback link.

Requires AsyncSSH in the benchmarking Python environment. Both keys and the
server are disposable. The only allowed remote command is mpx's stdio bridge.
"""

import argparse
import asyncio
import contextlib
import json
import os
from pathlib import Path
import shlex
import shutil
import statistics
import subprocess
import sys
import time

from suite import BenchError, PtyClient, Sandbox, run

LOOPBACK = "127.0.0.1"
PROBE = r"""
import os, signal, tty
tty.setraw(0)
def report(*_):
    os.write(1, b"\r\nsize-%d-by-%d-end\r\n" % os.get_terminal_size())
signal.signal(signal.SIGWINCH, report)
os.write(1, b"pane-ready\r\n")
while data := os.read(0, 1):
    os.write(1, b"echo-" + data + b"-end\r\n")
"""


def measure(binary, port, session):
    # Fork the PTY from a separate process without an SSH event loop.
    address = f"ssh://bench@{LOOPBACK}:{int(port)}"
    args = [binary, "-S", address, "tui", "-s", session]
    with contextlib.closing(PtyClient(args, dict(os.environ), b"pane-ready")) as client:
        first = client.wait_marker(15)
        echo = []
        for char in b"QPYKGXFVZAJ":
            key = bytes([char])
            echo.append(client.echo(key, 5, marker=b"echo-" + key + b"-end"))
        sizes = [(47, 49), (84, 24), (65, 45), (116, 31)]
        resize = [client.resize(w, h + 1, b"size-%d-by-%d-end" % (w, h), 10)
                  for w, h in sizes]
        print(json.dumps({"attach": [first], "echo": echo, "resize": resize}))


async def pipe(reader, writer, delay):
    # Timestamp each chunk on arrival. Sleeping once per read in a single
    # loop would add a bandwidth bottleneck for a multi-packet snapshot.
    pending = asyncio.Queue(64)

    async def receive():
        try:
            while data := await reader.read(65536):
                await pending.put((time.monotonic() + delay, data))
        except ConnectionError:
            pass
        await pending.put((time.monotonic() + delay, b""))

    async def transmit():
        while True:
            due, data = await pending.get()
            await asyncio.sleep(max(0, due - time.monotonic()))
            if not data:
                writer.write_eof()
                return
            writer.write(data)
            await writer.drain()

    receiver = asyncio.create_task(receive())
    sender = asyncio.create_task(transmit())
    try:
        await asyncio.gather(receiver, sender)
    finally:
        receiver.cancel()
        sender.cancel()


async def sample(binary, box, rtt, session, endpoint):
    import asyncssh

    identity = asyncssh.generate_private_key("ssh-ed25519")
    host = asyncssh.generate_private_key("ssh-ed25519")
    identity.write_private_key(box.root / "key")
    (box.root / "key").chmod(0o600)
    bridges = []

    class Host(asyncssh.SSHServer):
        def public_key_auth_supported(self):
            return True

        def validate_public_key(self, username, key):
            return username == "bench" and key == identity.convert_to_public()

    async def bridge(stream):
        if stream.command not in ("rex --autostart=true __internal dial-stdio",
                                  "rex --autostart=false __internal dial-stdio"):
            stream.exit(1)
            return
        bridges.append(asyncio.current_task())
        helper = await asyncio.create_subprocess_exec(
            binary, "rex", "--autostart=false", "__internal", "dial-stdio",
            env=box.env | {"MPX_REX_SERVER": endpoint}, cwd=box.root,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        try:
            await stream.redirect(stdin=helper.stdin, stdout=helper.stdout)
            stream.exit(await helper.wait())
            await stream.wait_closed()
        finally:
            if helper.returncode is None:
                helper.kill()
                await helper.wait()

    async with await asyncssh.create_server(Host, LOOPBACK, 0, server_host_keys=[host],
                                            process_factory=bridge, encoding=None) as ssh:
        async def relay(reader, writer):
            upstream, peer = await asyncio.open_connection(LOOPBACK, ssh.get_port())
            try:
                await asyncio.gather(pipe(reader, peer, rtt / 2000), pipe(upstream, writer, rtt / 2000))
            except ConnectionError:
                pass
            finally:
                peer.close()
                writer.close()

        async with await asyncio.start_server(relay, LOOPBACK, 0) as proxy:
            port = proxy.sockets[0].getsockname()[1]
            (box.root / "hosts").write_bytes(f"[{LOOPBACK}]:{port} ".encode() + host.export_public_key())
            config = box.root / "config"
            config.write_text(f"""Host *
 IdentityFile {box.root}/key
 IdentitiesOnly yes
 IdentityAgent none
 UserKnownHostsFile {box.root}/hosts
 GlobalKnownHostsFile /dev/null
 StrictHostKeyChecking yes
 UpdateHostKeys no
""")
            wrapper = box.root / "ssh"
            ssh_bin = shutil.which("ssh")
            if not ssh_bin:
                raise BenchError("OpenSSH is required")
            wrapper.write_text(f'#!/bin/sh\nexec {shlex.join([ssh_bin, "-F", str(config)])} "$@"\n')
            wrapper.chmod(0o700)
            client = await asyncio.create_subprocess_exec(
                sys.executable, str(Path(__file__).resolve()), "--client", binary, str(port), session,
                env=box.env | {"PATH": f"{box.root}:/usr/bin:/bin", "TMPDIR": str(box.tmpdir)},
                cwd=box.root, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
            try:
                output, _ = await asyncio.wait_for(client.communicate(), 120)
                if client.returncode:
                    raise BenchError("client measurement failed")
                await asyncio.wait_for(asyncio.gather(*bridges), timeout=5)
                return json.loads(output), len(bridges)
            finally:
                if client.returncode is None:
                    client.kill()
                    await client.wait()


def trial(binary, rtt):
    with contextlib.closing(Sandbox()) as box:
        socket = box.root / "control"
        endpoint = f"unix://{socket}"
        with subprocess.Popen([binary, "server", "run", "--listen", endpoint, "--restore=false"],
                              env=box.env, cwd=box.root, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL) as server:
            try:
                deadline = time.monotonic() + 5
                while not socket.is_socket():
                    if time.monotonic() >= deadline or server.poll() is not None:
                        raise BenchError("server failed to start")
                    time.sleep(0.01)
                args = [binary, "-S", endpoint, "--autostart=false", "new", "bench", "--json",
                        "-c", str(box.root), "--shell=none", "--", sys.executable, "-I", "-c", PROBE]
                session = json.loads(run(args, box.env, timeout=5))["session_id"]
                work = sample(binary, box, rtt, session, endpoint)
                return asyncio.run(asyncio.wait_for(work, timeout=130))
            finally:
                server.terminate()
                try:
                    server.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    server.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, nargs="?", default=Path("target/release/mpx"))
    parser.add_argument("--rtt", type=int, default=100, help="round-trip delay in ms")
    parser.add_argument("--reps", type=int, default=3)
    args = parser.parse_args()
    if args.reps < 1 or not 0 <= args.rtt <= 350:
        parser.error("use at least one run and an RTT from 0 to 350 ms")
    results = {"attach": [], "echo": [], "resize": []}
    for _ in range(args.reps):
        measurements, commands = trial(str(args.binary.resolve(strict=True)), args.rtt)
        print(f"{commands} SSH commands", flush=True)
        for name, seconds in measurements.items():
            results[name].extend(value * 1000 for value in seconds)
    for name, values in results.items():
        print(f"{name:>8}  median {statistics.median(values):.1f} ms  "
              f"range {min(values):.1f}–{max(values):.1f} ms  n={len(values)}")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--client"]:
        measure(*sys.argv[2:])
    else:
        main()
