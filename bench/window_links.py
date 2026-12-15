#!/usr/bin/env python3
"""Measure mpx input acknowledgement as more tabs link the same pane."""

import argparse
import json
import socket
import statistics
import time
from pathlib import Path

from suite import BenchError, MpxEngine, Sandbox

BATCH = 32


def request(group, method, **params):
    body = {"method": group, "params": {"method": method, "params": params}}
    return (json.dumps(body) + "\n").encode()


def measure(channel, replies):
    link = request("Window", "LinkWindow", place={"detached": True})
    send = request("Node", "Send", name="target", data="k")

    def call(payload):
        channel.sendall(payload)
        reply = replies.readline()
        if not reply or json.loads(reply).get("status") != "Ok":
            raise BenchError(f"input benchmark failed: {reply[:150]!r}")

    print("links\tmicroseconds per acknowledgement")
    previous = 0
    for links in (0, 20, 100, 250, 500, 1000):
        for _ in range(links - previous):
            call(link)
        previous = links
        time.sleep(0.08)
        samples = []
        for _ in range(14):
            start = time.perf_counter_ns()
            for _ in range(BATCH):
                call(send)
            samples.append((time.perf_counter_ns() - start) / (BATCH * 1000))
        print(f"{links}\t{statistics.median(samples[2:]):.1f}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, nargs="?", default=Path("target/release/mpx"))
    binary = parser.parse_args().binary.resolve(strict=True)
    box = Sandbox()
    engine = MpxEngine(str(binary), box)
    try:
        engine.start_detached()
        engine.new_pane("target", ["/bin/cat"], False)
        with socket.socket(socket.AF_UNIX) as channel:
            channel.settimeout(3)
            channel.connect(engine.endpoint)
            with channel.makefile("rb") as replies:
                measure(channel, replies)
    finally:
        engine.stop()
        box.close()


if __name__ == "__main__":
    main()
