#!/usr/bin/env python3
"""Relay localhost UDP datagrams with a constant added round-trip delay."""

import argparse
import heapq
import itertools
import json
import selectors
import socket
import time


MAX_PEERS = 16
MAX_QUEUED_DATAGRAMS = 4096


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server-port", type=int, required=True)
    parser.add_argument("--listen-port", type=int, default=0)
    parser.add_argument("--rtt-ms", type=int, choices=(0, 50, 100, 150), required=True)
    args = parser.parse_args()

    server = ("127.0.0.1", args.server_port)
    delay = args.rtt_ms / 2000
    queue = []
    sequence = itertools.count()
    upstreams = {}
    with selectors.DefaultSelector() as selector, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as front:
        front.bind(("127.0.0.1", args.listen_port))
        front.setblocking(False)
        selector.register(front, selectors.EVENT_READ)
        print(json.dumps({"port": front.getsockname()[1], "rtt_ms": args.rtt_ms}), flush=True)
        try:
            while True:
                now = time.monotonic()
                while queue and queue[0][0] <= now:
                    _, _, destination, peer, data = heapq.heappop(queue)
                    try:
                        if peer is None:
                            destination.send(data)
                        else:
                            destination.sendto(data, peer)
                    except ConnectionRefusedError:
                        # The disposable host may still be starting. QUIC retransmits.
                        continue
                timeout = max(0, queue[0][0] - time.monotonic()) if queue else None
                for key, _ in selector.select(timeout):
                    if key.fileobj is front:
                        data, peer = front.recvfrom(65535)
                        destination = upstreams.get(peer)
                        if destination is None:
                            if len(upstreams) >= MAX_PEERS:
                                raise RuntimeError("too many localhost UDP peers")
                            destination = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
                            destination.connect(server)
                            destination.setblocking(False)
                            selector.register(destination, selectors.EVENT_READ, peer)
                            upstreams[peer] = destination
                        peer = None
                    else:
                        try:
                            data = key.fileobj.recv(65535)
                        except ConnectionRefusedError:
                            # There can be an ICMP response during a deliberate host restart.
                            continue
                        destination, peer = front, key.data
                    if len(queue) >= MAX_QUEUED_DATAGRAMS:
                        raise RuntimeError("localhost UDP delay queue exceeded its bound")
                    heapq.heappush(queue, (time.monotonic() + delay, next(sequence), destination, peer, data))
        except KeyboardInterrupt:
            pass
        finally:
            for upstream in upstreams.values():
                upstream.close()


if __name__ == "__main__":
    main()
