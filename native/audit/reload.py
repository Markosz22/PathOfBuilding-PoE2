"""Check partial build reloads in a worker against full reloads. Run from the root.

  python -B native/audit/reload.py [FIXTURE ...] [--seeds N] [--jobs N] [--worker FILE]

For every fixture and seed, a PoB main state makes random edits (nodes, weapon sets, attributes, undo, level,
automatic level, a gem, configuration, a second tree, an item). Two workers take the build texts in order, one with
partial and one with full reloads. Every number of the main pass, the base and 12 candidates, and every node, must be equal.
Some also compare everything the build holds before the first calculation, to find state that a partial reload keeps.
"""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import os
import re
from pathlib import Path
import sys
import tempfile

import slots

FOLDERS = ("native/audit/fixtures", "native/audit/shadow-fixtures")
# reload_cases.lua. They and STATES also compare the whole state before the first calculation of steps 2 to STEPS.
CASES = ("CharmCopies", "LimitedJewels", "MainGroup", "OffhandCopies", "OffhandSet", "OverrideJewels", "SwitchEdit")
STATES = ("ProsperoNode", "Reservation", "SkillNode", "TimeLost")
STEPS = 4
WORKER = Path("native/src/worker.lua").resolve().as_posix()


def fixtures():
    return {p.stem: p for d in FOLDERS for p in Path(d).glob("*.xml")}


def jobs(names=(), seeds=1):
    """Every build starts with another seed, so that together they reach all edits."""
    known = sorted(fixtures())
    return [(name, 1 if name in CASES else 1 + known.index(name) + n * len(known))
            for name in names or (*CASES, *known) for n in range(1 if name in CASES else seeds)]


def child(fixture, mode, folder, seed, worker, states):
    env = {k: v for k, v in os.environ.items() if not k.startswith("POB_")}
    env["POB_STRICT_RELOAD"] = "1"
    code = ("import sys; sys.path.insert(0, sys.argv[1]); from runtime import run; "
            "print(run('reload.lua', sys.argv[2], '../runtime/lua51.dll'))")
    source = f"case:{fixture}" if fixture in CASES else fixtures()[fixture].resolve()
    done = slots.run([sys.executable, "-B", "-c", code, str(Path(__file__).parent.resolve()),
                           f"{source}|{mode}|{Path(folder).as_posix()}|{seed}|{worker}|{'states' if states else ''}"],
                          cwd="src", env=env, capture_output=True, text=True, timeout=600)
    if done.returncode:
        raise RuntimeError(f"{mode} exit {done.returncode}: {done.stderr[-1500:]}")


def parts(path):
    blocks = {}
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("# "):
            number, kind, how = line[2:].split("\t")
            blocks[int(number)] = (kind, how, [])
        else:
            blocks[max(blocks)][2].append(line)
    return blocks


def compare_states(partial, full):
    """The paths that differ, without those below another one."""
    states = []
    for path in (partial, full):
        entries = {}
        for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
            where, kind, value = re.match(r"(.*?) (=|->|\{\}) ?(.*)$", line).groups()
            entries[where] = f"{kind} {value}"
        states.append(entries)
    a, b = states
    differ = {where for where in a.keys() | b.keys() if a.get(where) != b.get(where)}
    parents = lambda where: (where[:i] for i, c in enumerate(where) if c == ".")
    return [f"{where}: {a.get(where, 'missing')[:60]} | full: {b.get(where, 'missing')[:60]}"
            for where in sorted(differ) if differ.isdisjoint(parents(where))]


def check(case):
    fixture, seed, worker = case
    states = fixture in STATES or fixture in CASES
    with tempfile.TemporaryDirectory() as folder:
        try:
            child(fixture, "edits", folder, seed, WORKER, False)
            with ThreadPoolExecutor(2) as pair:
                # The reference is never the copy with a planted mistake
                for run in [pair.submit(child, fixture, mode, folder, seed, source, states)
                            for mode, source in (("partial", worker), ("full", WORKER))]:
                    run.result()
        except RuntimeError as error:
            return fixture, seed, [str(error)], Counter(), 0
        a, b = parts(Path(folder, "partial.txt")), parts(Path(folder, "full.txt"))
        problems, loads, values = [], Counter(), 0
        if a.keys() != b.keys() or len(a) < 2:
            problems.append("incomplete output")
        for i in sorted(a.keys() & b.keys()):
            kind, how, left = a[i]
            loads[how + " " + kind.split()[0]] += 1
            values += len(left)
            if b[i][1] != "full":
                problems.append(f"step {i}: the reference was not a full load")
            if left != b[i][2]:
                differ = sorted(set(left) ^ set(b[i][2]))
                problems.append(f"step {i} ({kind}, {how}): {len(differ)} lines differ: " + " | ".join(d[:170] for d in differ[:4]))
            # A worker keeps its build when the text is the same, and only then
            same = i > 1 and Path(folder, f"{i}.xml").read_bytes() == Path(folder, f"{i - 1}.xml").read_bytes()
            if (how == "none") != same:
                problems.append(f"step {i} ({kind}): load {how}, the text is {'the same' if same else 'another one'}")
            if states and not same and how != "none" and 1 < i <= STEPS:
                differ = compare_states(*(Path(folder, f"state-{mode}-{i}.txt") for mode in ("partial", "full")))
                if differ:
                    problems.append(f"step {i} ({kind}, {how}): {len(differ)} states differ: " + " || ".join(differ[:4]))
        return fixture, seed, problems, loads, values


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("fixtures", nargs="*")
    parser.add_argument("--seeds", type=int, default=1)
    parser.add_argument("--half", type=int, choices=(0, 1), help="every second build")
    parser.add_argument("--jobs", type=int, default=slots.jobs(6))
    parser.add_argument("--worker", default=WORKER, help="another copy, to try planted mistakes")
    args = parser.parse_args()
    worker = Path(args.worker).resolve().as_posix()
    cases = [(name, seed, worker) for name, seed in jobs(args.fixtures, args.seeds)]
    if args.half is not None:
        cases = cases[args.half::2]
    failed, total, count = 0, Counter(), 0
    with ThreadPoolExecutor(args.jobs) as pool:
        for name, seed, problems, loads, values in pool.map(check, cases):
            total += loads
            count += values
            failed += bool(problems)
            how = Counter()
            for key, number in loads.items():
                how[key.split()[0]] += number
            print(f"{name} seed {seed}: partial {how['partial']} full {how['full']} values {values}",
                  "FAILED" if problems else "equal", flush=True)
            for problem in problems[:4]:
                print("   ", problem)
    print("loads:", ", ".join(f"{key} {number}" for key, number in sorted(total.items())))
    print(f"{len(cases) - failed}/{len(cases)} equal, {count} values")
    if failed or not any(key.startswith("partial") for key in total):
        raise SystemExit("Partial reloads differ from full reloads")


if __name__ == "__main__":
    main()
