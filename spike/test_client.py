"""Feasibility-spike test client: measures real round-trip latency and
exercises the document open/cursor operations against the running
ScanMaster bridge extension. Standalone script, no dependency on the
real ScanMaster app.
"""
import json
import socket
import statistics
import sys
import time

HOST = "127.0.0.1"
PORT = 8765


def call(op, **kwargs):
    req = {"op": op, **kwargs}
    with socket.create_connection((HOST, PORT), timeout=5) as s:
        s.sendall((json.dumps(req) + "\n").encode("utf-8"))
        data = b""
        while not data.endswith(b"\n"):
            chunk = s.recv(4096)
            if not chunk:
                break
            data += chunk
        return json.loads(data.decode("utf-8"))


def bench(op, n, **kwargs):
    times = []
    for _ in range(n):
        t0 = time.perf_counter()
        resp = call(op, **kwargs)
        times.append((time.perf_counter() - t0) * 1000.0)
    return resp, times


def summarize(label, times):
    print(
        f"{label}: n={len(times)} "
        f"min={min(times):.3f}ms "
        f"median={statistics.median(times):.3f}ms "
        f"mean={statistics.mean(times):.3f}ms "
        f"max={max(times):.3f}ms"
    )


def main():
    print("--- get_cursor (single call, showing current content) ---")
    resp = call("get_cursor")
    print(json.dumps(resp, indent=2))

    print("\n--- get_cursor latency (100 calls) ---")
    _, times = bench("get_cursor", 100)
    summarize("get_cursor", times)

    print("\n--- move_paragraph latency (100 calls, delta=0 - no-op move) ---")
    _, times = bench("move_paragraph", 100, delta=0)
    summarize("move_paragraph", times)

    print("\n--- get_cursor latency (1000 calls, sustained) ---")
    _, times = bench("get_cursor", 1000)
    summarize("get_cursor x1000", times)


if __name__ == "__main__":
    sys.exit(main())
