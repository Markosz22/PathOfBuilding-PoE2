"""Run from the root after building the release DLL. Only bundled synthetic fixtures."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys

import runtime
import slots
from fingerprint import POOL_FALLBACKS

here = Path("native/target/actors")
here.mkdir(exist_ok=True)
pin = Path("native/upstream.sha").read_text().strip()
assert len(pin) == 40
sources = [subprocess.check_output(["git", "show", f"{pin}:src/{path}.lua"]).decode()
           for path in ["Classes/ModStore", "Classes/ModDB", "Modules/CalcDefence", "Modules/CalcTools", "Modules/CalcPerform"]]
fixtures = {p.stem: p for p in Path("native/audit/fixtures").glob("*.xml")}


def capture(name):
    expected = POOL_FALLBACKS.get(name)
    args = [fixtures[name].as_posix(), *sources, "\x1f".join(expected) if expected else "-"]
    assert all("\x1e" not in text and "\x00" not in text for text in args)
    return runtime.run("capture_actor.lua", "\x1e".join(args))


if sys.argv[1:2] == ["--child"]:
    (here / (sys.argv[2] + ".tsv")).write_bytes((capture(sys.argv[2]) + "\n").encode())
    raise SystemExit
names = sys.argv[1:] or sorted(fixtures)
for name in names:
    # A capture that fails must not leave an older trace behind
    (here / (name + ".tsv")).unlink(missing_ok=True)
with ThreadPoolExecutor(slots.jobs(4)) as pool:
    for run in pool.map(lambda name: slots.run([sys.executable, "-B", __file__, "--child", name], stdout=subprocess.PIPE,
                                               stderr=subprocess.STDOUT, encoding="utf-8", errors="replace"), names):
        if run.returncode:
            print(run.stdout, flush=True)
        run.check_returncode()
inputs = []
for name in names:
    expected = POOL_FALLBACKS.get(name)
    out = here / (name + ".tsv")
    rows = out.read_bytes().decode().rstrip("\n")
    if expected:
        # capture_actor.lua checked the refusal of every pass. There are no rows for the example.
        counts = {label: rows.count("\nF\t" + label + "-") for label in ("add", "remove", "path")}
        assert rows.startswith("F\tbase\t") and "\nH\t" not in rows and not rows.startswith("H")
        print(out, "expected pool fallback", *expected, counts, flush=True)
        continue
    assert "\nF\t" not in rows and not rows.startswith("F\t")
    counts = {label: rows.count("\nH\t" + label + "-") for label in ("add", "remove", "path")}
    print(out, counts, flush=True)
    inputs.append(out)
# The example needs at least one trace. Expected fallbacks have none.
if inputs:
    slots.run(["cargo", "run", "--locked", "--release", "--manifest-path", "native/Cargo.toml",
                    "--example", "actor", "--", *inputs], check=True)
