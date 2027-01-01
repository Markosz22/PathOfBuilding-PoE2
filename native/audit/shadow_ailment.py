"""Compares native/src/calc/offence_ailment.rs with section O-f of CalcOffence.lua, see shadow_ailment.lua. Run from
the root after a release build. Without names, candidates run on the full fixtures, made states on MADE. mutate_ailment.py plants
mistakes. Exit 1 on a difference, an unexpected refusal, a line of the section that no state runs, or when the
harness changes a result of Lua. shadow_dot.py does the same for section O-g."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import sys
from typing import NamedTuple

import slots


class Section(NamedTuple):
    """What the comparison of one section needs, see shadow_ailment.lua"""
    # In sections.json, and the last word of a whole run
    name: str
    title: str
    # Fixtures with many candidates, which run without names. No other found a random mistake that the made states miss.
    full: tuple
    # Named states in the case file. Rust refuses some of them, whose reasons are there.
    named: int
    refused: int
    # Lines that nothing can reach: (first line, last line of the block without its end)
    unreachable: list
    # Constants of table constructors, which have no line of their own
    constants: tuple = ()


# Not made: "a pass without a cfg" and "attempt to index field 'skillCond'", where Lua raises an error, and "an ailment has
# another damage type", which is not the same data for the whole process.
AILMENTS = Section(
    "O-f", "Ailments", ("Ailments", "DualWield", "Fireball", "LargeTree"), 765, 2,
    # The chances of Freeze and Impale are 0 since upstream calculates poise.
    [('local baseVal = calcAilmentDamage("Freeze"', "skillFlags.freeze = true"),
     ("skillFlags.impale = true", "output.ImpaleModifier = 1 + impaleDMGModifier")],
    ("ramping = false,", "ramping = true,", "keywordFlags = 0"))
# Candidates of each kind on a full fixture, and on the others
MANY, FEW = 60, 3
# Two hands, one hand, a spell and the skill of a minion. The random states follow the named ones.
MADE, RANDOM, PARTS = ("DualWield", "BowArrows", "Fireball", "Minion"), 1200, 3
# How many random states of a part Rust may refuse
RANDOM_REFUSED = 10
# Wrong states of Lua that the comparison has to report, on each fixture of MADE
PLANTED = 16
TIMED = 200
SOURCE = Path("src/Modules/CalcOffence.lua")


def child(argument):
    import runtime

    print(runtime.run("shadow_ailment.lua", argument), flush=True)


def launch(section, path, mode="shadow", states=0, first=1, timing=0, candidates=FEW, env=()):
    env = dict(os.environ, POB_SNAPSHOT_SHADOW="1", POB_SHADOW_LUA_CALCS="1", POB_AILMENT_CANDIDATES=str(candidates), **dict(env))
    argument = "\x1e".join([path.as_posix(), mode, str(states), str(first), str(timing), section.name])
    run = slots.run([sys.executable, "-B", __file__, "--child", argument], env=env, capture_output=True, text=True, errors="replace")
    rows = [line.split("\t") for line in run.stdout.splitlines()]
    if run.returncode or not rows:
        raise SystemExit(f"{path.stem}: exit {run.returncode:#x} {run.stderr[-1500:]}")
    return rows


def fixture(name):
    return next(path for path in fixtures() if path.stem == name)


def fixtures():
    return sorted(Path("native/audit/fixtures").glob("*.xml")) + sorted(Path("native/audit/shadow-fixtures").glob("*.xml"))


def lines(rows, kind):
    return [row[1:] for row in rows if row[0] == kind]


def total(rows):
    return {key: int(value) for key, value in (field.split("=") for field in lines(rows, "total")[0])}


def code(section, start, stop):
    """The lines of the section that a calculation without a breakdown has to run, with their text"""
    text, skip, found = SOURCE.read_text(encoding="utf-8").splitlines(), None, {}
    unreachable = None
    for number in range(start + 1, stop):
        line = text[number - 1]
        own, depth = line.strip(), len(line) - len(line.lstrip("\t"))
        if skip is not None:
            if not own or depth > skip:
                continue
            skip = None
            if own in ("end", "else"):
                continue
        if re.match(r"if (globalBreakdown|breakdown)\b", own):
            skip = depth
            continue
        opened = next((last for first, last in section.unreachable if own.startswith(first)), None)
        unreachable = opened or unreachable
        if unreachable:
            if own == unreachable:
                unreachable = None
            continue
        # Lines without an instruction of their own, and definitions, which run before the first hook
        if own and not own.startswith(("--", "local function ")) and own not in ("end", "else", "end)", "}", "})", "},", "{", "do", *section.constants):
            found[number] = own
    return found


def accepted(body, section=AILMENTS):
    """Whether a log shows a whole run"""
    rows, states = {}, []
    for line in body.splitlines():
        if found := re.fullmatch(r"(\w+): (\d+) candidates, ([1-9]\d*) of \3 calls served, refused 0, microseconds: [\d.]+ median, [\d.]+ most", line):
            rows[found[1]] = int(found[2])
        elif found := re.fullmatch(r"(\w+), (named|random): (\d+) states equal, refused .+", line):
            states.append((found[1], found[2]))
            least = section.named - section.refused if found[2] == "named" else RANDOM // PARTS - RANDOM_REFUSED
            if int(found[3]) < least:
                return False
    return (rows.keys() == set(section.full) and min(rows.values()) >= MANY
            and states == [(name, kind) for name in MADE for kind in ("named", *["random"] * PARTS)]
            and bool(re.search(r"\n(\d+) of \1 lines of the section ran in the made states\n" + section.title + r" validated\n$", body)))


def main(section=AILMENTS):
    parser = argparse.ArgumentParser()
    parser.add_argument("fixtures", nargs="*")
    parser.add_argument("--jobs", type=int, default=slots.jobs(2))
    parser.add_argument("--first", type=int, default=section.named + 1, help="the first random state")
    args = parser.parse_args()
    chosen = [path for path in fixtures() if path.stem in (args.fixtures or section.full)]
    failures, covered, bounds = [], set(), None
    with ThreadPoolExecutor(args.jobs) as pool:
        runs = []
        for path in chosen:
            full = path.stem in section.full
            runs.append((path.stem, "candidates", pool.submit(launch, section, path, timing=TIMED, candidates=MANY if full else FEW),
                         pool.submit(launch, section, path, "plain", candidates=MANY) if full else None))
        for name in MADE:
            if args.fixtures and name not in args.fixtures:
                continue
            runs.append((name, "named", pool.submit(launch, section, fixture(name), states=section.named, candidates=1), None))
            for part in range(PARTS):
                first = args.first + part * (RANDOM // PARTS)
                runs.append((name, "random", pool.submit(launch, section, fixture(name), states=RANDOM // PARTS, first=first, candidates=1), None))
        for name, kind, future, plain in runs:
            rows = future.result()
            counts, refused = total(rows), {why: int(n) for n, why in lines(rows, "refused")}
            covered |= {int(row[0]) for row in lines(rows, "covered")}
            bounds = [int(row[0]) for row in lines(rows, "line")]
            for row in lines(rows, "difference"):
                failures.append(f"{name}, {kind}: {row[0]}")
            if counts["differences"] and not lines(rows, "difference"):
                failures.append(f"{name}, {kind}: {counts['differences']} differences")
            if plain and lines(plain.result(), "digest") != lines(rows, "digest"):
                failures.append(f"{name}: the harness changes the results of Lua")
            if (named := int(lines(rows, "named")[0][0])) != section.named:
                raise SystemExit(f"{section.name} expects {section.named} states with a name, the case file has {named}")
            time = lines(rows, "time")
            if kind == "candidates":
                if counts["served"] != counts["calls"] or not counts["calls"]:
                    failures.append(f"{name}: {counts['served']} of {counts['calls']} calls served")
                print(f"{name}: {counts['candidates']} candidates, {counts['served']} of {counts['calls']} calls served, refused {refused or 0}, "
                      f"microseconds: {time[0][0]} median, {time[0][1]} most" if time else f"{name}: nothing timed", flush=True)
            else:
                expected = section.named if kind == "named" else RANDOM // PARTS
                rejected = sum(refused.values())
                if counts["made"] + rejected != expected:
                    failures.append(f"{name}, {kind}: {counts['made']} served and {rejected} refused states, expected {expected}")
                if kind == "named" and counts["planted"] != PLANTED:
                    failures.append(f"{name}: {counts['planted']} wrong states of Lua reported, expected {PLANTED}")
                # shadow_ailment.lua compares the refusals of the named states with their reasons.
                if kind == "random" and rejected > RANDOM_REFUSED:
                    failures.append(f"{name}: {rejected} random states refused")
                print(f"{name}, {kind}: {counts['made']} states equal, refused {refused or 0}", flush=True)
    if not args.fixtures:
        needed = code(section, *bounds)
        missing = [number for number in needed if number not in covered]
        print(f"{len(needed) - len(missing)} of {len(needed)} lines of the section ran in the made states")
        failures += [f"line {number} never runs: {needed[number]}" for number in missing]
    for failure in failures:
        print("FAILED", failure)
    if failures:
        return 1
    if not args.fixtures and args.first == section.named + 1:
        print(f"{section.title} validated")
    return 0


def start(section=AILMENTS):
    if sys.argv[1:2] == ["--child"]:
        child(sys.argv[2])
    else:
        raise SystemExit(main(section))


if __name__ == "__main__":
    start()
