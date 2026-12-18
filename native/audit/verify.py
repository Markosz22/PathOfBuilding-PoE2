"""Record actual differential runs for the port inventory. Run from the repository root."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys

from fingerprint import fingerprint

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("revision", help="Trusted upstream Git revision")
parser.add_argument("--output", type=Path, default=Path("docs/rust-port"))
args = parser.parse_args()
rev = subprocess.check_output(["git", "rev-parse", "--verify", "--end-of-options",
                               args.revision + "^{commit}"], text=True).strip()
env = {k: v for k, v in os.environ.items() if not k.startswith("POB_") and k != "CI"}
env["POB_POWER_THREADS"] = "4"
target = Path("native/audit/fixtures")
output = args.output
output.mkdir(parents=True, exist_ok=True)
subprocess.run(["cargo", "build", "--locked", "--release", "--manifest-path", "native/Cargo.toml"], check=True)
signature = fingerprint()
failed = []
cases = [
    ("fireball", [], {}),
    ("minion", [], {"POB_BENCH_SKILL": "Skeletal Sniper"}),
    ("routes", ["--routes"], {}),
    ("hits", ["--hit-sweep", "1000000"], {}),
    ("search", ["--search", "CombinedDPS", "5", "--verify-search"], {}),
]
for name in ("Leech", "Conversion", "MixedPools", "LargeTree"):
    xml = target / (name + ".xml")
    if not xml.is_file():
        raise SystemExit(f"Missing fixture {xml}")
    cases.append((name, [str(xml)], {}))
    if name == "LargeTree":
        cases.append(("large-search", [str(xml), "--search", "CombinedDPS", "2", "--verify-search"], {}))
for name, args, extra in cases:
    if name not in ("routes", "hits"):
        args += ["--reference", rev]
    command = ["native/bench.py", *args]
    print(name, flush=True)
    run = subprocess.run([sys.executable, *command], env=env | extra, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, text=True, errors="replace")
    if run.returncode:
        failed.append(name)
    with (output / (name + ".log")).open("w", encoding="utf-8", newline="\n") as log:
        print("Source SHA256", signature, file=log)
        print("POB_POWER_THREADS=4", *(f"{k}={v}" for k, v in extra.items()), file=log)
        print("python", *command, file=log)
        if args[0].endswith(".xml"):
            print("XML SHA256", hashlib.sha256(Path(args[0]).read_bytes()).hexdigest(), file=log)
        print(run.stdout.rstrip(), file=log)
        print("Exit", run.returncode, file=log)
if signature != fingerprint():
    raise SystemExit("Sources changed during verification. Repeat the run.")
if failed:
    raise SystemExit("Failed: " + ", ".join(failed))
