"""Run native/bench.py on the synthetic builds against the pinned official version. gate.py judges the output.

  python -B native/audit/verify.py          rankings, searches, routes, equipment and hits
  python -B native/audit/verify.py store    the modifier store
"""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import sys

import slots


def build(name):
    return f"native/audit/fixtures/{name}.xml"


# Arguments of native/bench.py and its variables
CASES = {
    "minion": ([], {"POB_BENCH_SKILL": "Skeletal Sniper"}),
    "routes": (["--routes"], {}),
    "slots": (["--slots"], {}),
    "hits": (["--hit-sweep", "1000000"], {}),
    "search": (["--search", "CombinedDPS", "5", "--verify-search"], {}),
    "large-search": ([build("LargeTree"), "--search", "CombinedDPS", "2", "--verify-search"], {}),
    # Only whether the app calls Rust. compare.py has the outputs and rankings of these builds.
    **{name: ([build(name)], {"POB_BENCH_DISPATCH": "1"}) for name in ("Leech", "Conversion", "MixedPools", "Equipped")},
}
# 20,000 random states and four builds. Other builds in bench_store.lua reach the same code. Run them after changing the store.
SEEDS, STORE_BUILDS = range(1, 20001, 5000), ("Hazards", "Minion", "Triggers", "Equipped")
STORE = {
    **{f"seeds-{seed}": (["--store", "random"], {"POB_STORE_SEED": str(seed), "POB_STORE_CASES": str(SEEDS.step)}) for seed in SEEDS},
    **{name: (["--store", "replay"], {"POB_STORE_BUILDS": name}) for name in STORE_BUILDS},
}


def main(part=None):
    cases = {None: CASES, "store": STORE}[part]
    pin = Path("native/upstream.sha").read_text().strip()
    env = {k: v for k, v in os.environ.items() if not k.startswith("POB_") and k != "CI"}
    env |= {"POB_POWER_THREADS": "4", "POB_STRICT_RELOAD": "1"}

    def bench(case):
        args, extra = cases[case]
        return slots.run([sys.executable, "native/bench.py", *args, "--reference", pin], env=env | extra,
                         capture_output=True, text=True, errors="replace")

    failed = 0
    with ThreadPoolExecutor(slots.jobs(3)) as pool:
        for case, run in zip(cases, pool.map(bench, cases)):
            failed += run.returncode != 0
            print(f"== {case}\n{run.stdout}{run.stderr}Exit {run.returncode:#x}", flush=True)
    return int(failed > 0)


if __name__ == "__main__":
    raise SystemExit(main(*sys.argv[1:]))
