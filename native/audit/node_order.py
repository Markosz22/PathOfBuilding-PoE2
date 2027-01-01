"""Evidence for the node-order deviation. Run from the root, offline.

Calculates the paths to the candidate targets of fixtures/NodeOrder.xml in fresh launches of
unmodified upstream, upstream with the approved deviations, and this checkout (or --fork).
Exit 1 unless the fork gives one result per target, equal to upstream with the deviations,
and unmodified upstream differs from it in at least one launch. --scan calculates every
multi-node path target of the fixture in each launch instead.
"""
import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import struct
import subprocess
import tempfile

import deviations
from compare import snapshot
from drift import unpack

ENTRY = next(entry for entry in deviations.DEVIATIONS if entry["name"] == "node-order")


def parse(data):
    result = {}
    for block in data.decode().split("\n#\n"):
        head, _, body = block.partition("\n")
        target, _, order = head.partition(" order=")
        fields = dict(line.split("=") for line in body.splitlines())
        regen = struct.unpack("<d", bytes.fromhex(fields["LifeRegen"]))[0]
        result[target] = (order, regen, body)
    return result


def run(root, fixture, targets, count, workers):
    with ThreadPoolExecutor(workers) as pool:
        return list(pool.map(lambda _: parse(snapshot(root, fixture + targets, False, "node_order.lua")),
                             range(count)))


def summarise(label, runs, shown):
    outputs = defaultdict(set)
    for result in runs:
        for target, (_, _, body) in result.items():
            outputs[target].add(body)
    varying = [t for t, bodies in outputs.items() if len(bodies) > 1]
    print(f"{label}: {len(runs)} launches, {len(outputs)} targets, {len(varying)} with varying outputs",
          sorted(varying, key=int)[:10], flush=True)
    for target in shown:
        orders = Counter(result[target][0] for result in runs)
        regen = Counter(result[target][1] for result in runs)
        print(f"  {target} LifeRegen {dict(regen)} orders {dict(orders)}", flush=True)
    return outputs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rev", default=Path("native/upstream.sha").read_text().strip())
    parser.add_argument("--fork", type=Path, default=Path.cwd(), help="Root of the checkout to test")
    parser.add_argument("--launches", type=int, default=24)
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument("--scan", action="store_true")
    args = parser.parse_args()
    fixture = str(Path("native/audit/fixtures", ENTRY["fixture"] + ".xml").resolve(strict=True))
    shown = [str(t) for t in ENTRY["candidates"]]
    targets = "" if args.scan else "|" + ",".join(shown)
    rev = subprocess.check_output(["git", "rev-parse", "--verify", "--end-of-options",
                                   args.rev + "^{commit}"], text=True).strip()
    print("Upstream", rev, "fork", args.fork.resolve(), "fixture", fixture, flush=True)
    with tempfile.TemporaryDirectory() as tmp:
        upstream = Path(tmp)
        unpack(rev, upstream)
        plain = summarise("upstream", run(upstream, fixture, targets, args.launches, args.workers), shown)
        deviations.apply(upstream)
        approved = summarise("upstream with deviations", run(upstream, fixture, targets, args.launches, args.workers), shown)
    fork = summarise("fork", run(args.fork.resolve(), fixture, targets, args.launches, args.workers), shown)
    failed = []
    for target in shown:
        if len(fork[target]) != 1:
            failed.append(f"{target}: {len(fork[target])} fork results across launches")
        elif approved[target] != fork[target]:
            failed.append(f"{target}: fork differs from upstream with the approved deviations")
    if all(plain[t] == fork[t] for t in shown):
        failed.append("Unmodified upstream gave the same set of results as the fork. The deviation shows no effect.")
    if failed:
        raise SystemExit("\n".join(failed))
    print("Fork identical across launches, equal to upstream with the deviations, unlike unmodified upstream")


if __name__ == "__main__":
    main()
