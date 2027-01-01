"""Shadow comparison of the overlay (snapshot.rs). Run from the root
after a release build. Synthetic fixtures only. Exit 1 on any mismatch unless
--expect-mismatch, which exits 1 if a fixture run has no mismatch."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys

import slots

parser = argparse.ArgumentParser()
parser.add_argument("fixtures", nargs="*")
parser.add_argument("--repeats", type=int, default=0, help="Time the Rust overlay over the recorded candidates")
parser.add_argument("--expect-mismatch", action="store_true")
parser.add_argument("--child", action="store_true", help=argparse.SUPPRESS)
args = parser.parse_args()
os.environ["POB_SNAPSHOT_SHADOW"] = "1"
import runtime  # noqa: E402  The DLL must see the variable at load.

# Shadow-only fixtures live outside native/audit/fixtures so the gate and
# capture tools do not pick them up.
fixtures = {p.stem: p for d in ("fixtures", "shadow-fixtures") for p in Path("native/audit", d).glob("*.xml")}
names = args.fixtures or sorted(fixtures)
if args.child:
    print(runtime.run("shadow_overlay.lua", fixtures[names[0]].as_posix() + "\x1e" + str(args.repeats)), flush=True)
    raise SystemExit


def launch(name):
    return slots.run([sys.executable, "-B", __file__, name, "--repeats", str(args.repeats), "--child"],
                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")


mismatched = 0
with ThreadPoolExecutor(1 if args.repeats else slots.jobs(4)) as pool:
    for name, run in zip(names, pool.map(launch, names)):
        print("==", name)
        print(run.stdout.rstrip("\n"), flush=True)
        run.check_returncode()
        total = next(line.split("\t") for line in run.stdout.splitlines() if line.startswith("total"))
        mismatched += int(total[3]) > 0
if args.expect_mismatch:
    raise SystemExit(int(mismatched == 0))
raise SystemExit(int(mismatched > 0))
