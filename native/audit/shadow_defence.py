"""Compares calcs.defence in native/src/calc with CalcDefence.lua, up to the end of block and up to the
end of the primary defences. Run from the root after a release build. Synthetic fixtures only: the base
build, every candidate that the boundary serves and states made from the base build, each with a Lua
calculation from the same entry state. The outputs that are final by then are compared with those at the
end of calcs.perform too. Exit 1 on a difference, on a comparison that misses a planted fault,
on fewer served candidates than SERVED, on another number of comparisons than listed here, if no compared
state reaches a Branch, if no state shows one of the refusals, or if a write that later modifiers can read
is in no test of the order. With --timing, the cost per candidate and per capture, one fixture at a time."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import sys

import slots

# What runs without names: together every refusal, planted fault, branch and late write. No other fixture found a
# random mistake that these miss.
CHECKED = ("Reservation", "InoculationReservation", "BlockCaps", "LifeReservation", "ForcedReservation", "ArmourRecoup", "Equipped",
           "Recovery", "DotCull", "ChargesUsed", "RageOnce", "ResourceConversion", "WardConversion", "LargeTree")
# selfTest in shadow_defence.lua sends every fault through the comparison of the candidates and through
# that of the made states. The number of them, and how many every build has something to plant in.
FAULTS, FAULTS_EACH = 510, 471
# Values of the pure functions, made states and tracked branches of every build
HELPERS, MADE, BRANCHES = 35574, 241, 193
# Outputs and conditions that the slice writes and that a modifier of a later query tests: it has an effect if
# the write comes too late. Six outputs are left out: no threshold shows a flag (ChaosInoculation, LifeHasOverride,
# ManaHasOverride, SpiritHasOverride), and GetStat calculates ManaReservedPercent and LifeReservedPercent itself.
ORDER = 159
# Every reason in defence.rs and primary.rs to give a state back to Lua. "skill without a cfg" is left out:
# the shadow does not load such a pack.
REFUSALS = {"reserved pool granted as an aura", "reservation depends on the order of pools",
            "maximum block of another actor", "block chance of another actor",
            "luck is not a power of 2", "x ^ 2 depends on LuaJIT's compiler", "converted limit is not a number",
            "converted tag has an unread limitTotal", "raises: attempt to perform arithmetic on a nil value",
            "raises: attempt to index field 'skillName'", "raises: attempt to index field 'srcInstance'"}
# The least number of candidates that the slice serves. A better boundary may raise it.
SERVED = {"Ailments": 308, "ArmourRecoup": 67, "BlockCaps": 329, "BlockRecently": 409, "BoostedSlam": 323,
          "BowArrows": 337, "CastOnCrit": 326,
          "Chained": 337, "ChargesBuffs": 317, "ChargesUsed": 419, "Conversion": 337, "DotCull": 326,
          "DualWield": 323, "EnemyMods": 418, "Equipped": 408, "EquippedAnoint": 409, "Fireball": 407,
          "ForcedReservation": 326, "Grenade": 319, "InoculationReservation": 419, "LargeTree": 496, "Leech": 337,
          "LifeReservation": 326, "ManaConversion": 337, "MindOverMatter": 423, "Minion": 0, "MinionDamage": 0,
          "MixedPools": 337, "NodeOrder": 329, "OtherWeaponSet": 0, "PlagueBearer": 337, "ProsperoNode": 409,
          "RageOnce": 388, "RageSlows": 410, "Recovery": 421, "Reservation": 349, "ResourceConversion": 324, "RitualistRing": 408,
          "SealedSpell": 324, "SkillNode": 410, "StepRefusals": 391, "TimeLost": 0, "TotemReservation": 296, "TotemTrap": 319,
          "WarcrySkill": 329, "WardConversion": 329, "WeaponSetNodes": 409}


def child(path, timing):
    import runtime

    print(runtime.run("shadow_defence.lua", f"{path}\x1e0\x1e{timing}"), flush=True)


def launch(path, timing):
    env = dict(os.environ, POB_SNAPSHOT_SHADOW="1", POB_BOUNDARY_SHADOW="1", POB_SHADOW_LUA_CALCS="1")
    for name in ("POB_BOUNDARY_HOOK", "POB_BOUNDARY_TIMING_ONLY"):
        env.pop(name, None)
    return slots.run([sys.executable, "-B", __file__, "--child", path.as_posix(), "--timing", str(timing)],
                          env=env, capture_output=True, text=True)


def refused_count(reasons):
    return sum(int(reason.rpartition("=")[2]) for reason in reasons.split("|") if reason)


def judge(name, stdout):
    """What is wrong with a finished run, and its rows."""
    lines = [line.split("\t") for line in stdout.splitlines()]
    rows = {line[0]: line[1:] for line in lines}
    total = {key: int(value) for key, value in (field.split("=") for field in rows["dtotal"])}
    total["branches"] = len(set(field.split("=")[0] for field in rows["dbranches"][0].split(",")))
    _, boundary, _, wrong = map(int, rows["btotal"])
    failures = []
    if total["mismatches"]:
        failures.append(f"{total['mismatches']} differences, first {rows['dfirst'][0]}")
    if wrong or total["compared"] != boundary:
        failures.append(f"compared {total['compared']} of {boundary} candidates, {wrong} boundary mismatches")
    expected = {"repeated": total["served"], "helpers": HELPERS, "made": MADE, "branches": BRANCHES,
                "finals": total["served"] + 1}
    refused = refused_count(rows["drefused"][0])
    if any(total[key] != count for key, count in expected.items()) or total["served"] + refused != total["compared"]:
        failures.append(f"incomplete run {total}, {refused} refused")
    planted = {key: int(count) for key, _, count in (field.rpartition("=") for field in rows["dfaults"][0].split("|") if field)}
    found = sum(count > 0 for count in planted.values())
    if len(planted) != FAULTS or found < FAULTS_EACH:
        failures.append(f"{found} of {len(planted)} faults planted and found")
    if rows["dbase"][0] != "served":
        failures.append(f"base build {rows['dbase'][0]}")
    if name not in SERVED or total["served"] < SERVED[name]:
        failures.append(f"{total['served']} candidates served, SERVED has {SERVED.get(name)}")
    return failures, lines, rows, total, planted


def accepted(name, line):
    """Whether this line of a log shows a whole run of a fixture without a difference"""
    found = re.fullmatch(rf"{name}: \d+ candidates, (\d+) served by the boundary, (\d+) by the slice \(.+?\), 0 differences, "
                         rf"(\d+) of {FAULTS} faults found, {MADE} made states, {HELPERS} function values, {BRANCHES} branches\. "
                         r"Base served\. (.*)", line)
    if not found:
        return False
    boundary, served, faults = map(int, found.groups()[:3])
    return boundary == served + refused_count(found[4]) and served >= SERVED[name] and faults >= FAULTS_EACH


def self_test(name, stdout):
    """Every condition of judge has to find its own fault in the report of a good run."""
    def changed(pattern, value):
        report, count = re.subn(pattern, lambda found: found[1] + value(found[2]), stdout, count=1, flags=re.M)
        assert count == 1, pattern
        return report
    def add(n):
        return lambda text: str(int(text) + n)
    faults = {
        "^1 differences": changed(r"^(dtotal\t.*mismatches=)(\d+)", add(1)) + "\ndfirst\tplanted",
        "^compared": changed(r"^(dtotal\tcompared=)(\d+)", add(1)),
        "^compared .* 1 boundary mismatches": changed(r"^(btotal\t\d+\t\d+\t\d+\t)(\d+)", add(1)),
        "incomplete run": changed(r"^(dtotal\t.*repeated=)(\d+)", add(-1)),
        "incomplete run .*": changed(r"^(dtotal\t.*helpers=)(\d+)", add(-1)),
        "incomplete run ..*": changed(r"^(dtotal\t.*made=)(\d+)", add(-1)),
        "incomplete run ...*": changed(r"^(dbranches\t)([^,]+,)", lambda _: ""),
        "incomplete run ....*": changed(r"^(drefused\t)(.*)$", lambda text: "planted=1|" + text),
        "incomplete run .....*": changed(r"^(dtotal\t.*finals=)(\d+)", add(-1)),
        "faults planted": changed(r"^(dfaults\t.*=)(\d+)$", lambda _: "1|extra=1"),
        "faults planted and": changed(r"^(dfaults\t)(.*)$", lambda text: re.sub(r"=\d+", "=0", text)),
        "base build": changed(r"^(dbase\t)(served)", lambda _: "refused: planted"),
        "SERVED has": changed(r"^(dtotal\t.*served=)(\d+)", lambda _: str(SERVED[name] - 1)),
    }
    return [f"the self-test missed: {fault}" for fault, report in faults.items()
            if not any(re.search(fault, failure) for failure in judge(name, report)[0])]


def judge_all(reached, made, refusals, faults, order, untested, tested):
    """What is wrong with the runs of all fixtures together"""
    failures = [f"branch {branch}: no compared state reaches it" for branch in reached if not reached[branch] and not made[branch]]
    failures += [f"fault never planted: {fault}" for fault, count in faults.items() if not count]
    failures += [f"refusal not shown or not listed: {why}" for why in sorted(refusals ^ REFUSALS)]
    if len(order) != ORDER or untested:
        failures.append(f"the order of {len(order)} writes is tested, that of {sorted(untested)} is not")
    if not tested:
        failures.append("no run was good enough for the self-test")
    return failures


def self_test_all():
    """Every condition of judge_all has to find its own fault."""
    good = {"reached": {"branch": 1, "made only": 0}, "made": {"branch": 0, "made only": 1}, "refusals": REFUSALS,
            "faults": {"fault": 1}, "order": set(range(ORDER)), "untested": set(), "tested": True}
    faults = {"no compared state": {"made": {"branch": 0, "made only": 0}}, "never planted": {"faults": {"fault": 0}},
              "refusal not shown": {"refusals": set(list(REFUSALS)[1:])}, "refusal .* not listed": {"refusals": REFUSALS | {"planted"}},
              "the order of": {"order": set(range(ORDER - 1))}, "the order .* is not": {"untested": {"planted"}},
              "good enough": {"tested": False}}
    missed = [fault for fault, change in faults.items() if not any(re.search(fault, why) for why in judge_all(**{**good, **change}))]
    return [f"the self-test missed: {fault}" for fault in missed] + judge_all(**good)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("fixtures", nargs="*", help="Without fixtures, CHECKED, their branches and refusals")
    parser.add_argument("--timing", type=int, default=0, help="Repeats")
    parser.add_argument("--jobs", type=int, default=slots.jobs(4))
    parser.add_argument("--child", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.child:
        return child(args.child, args.timing)
    paths = {path.stem: path for folder in ("fixtures", "shadow-fixtures") for path in Path("native/audit", folder).glob("*.xml")}
    names = args.fixtures or CHECKED
    failures, reached, made, refusals, faults, tested = [], Counter(), Counter(), set(), Counter(), False
    order, untested = set(), set()
    with ThreadPoolExecutor(1 if args.timing else args.jobs) as pool:
        runs = pool.map(lambda name: launch(paths[name], args.timing), names)
        for name, run in zip(names, runs):
            if run.returncode or "\ndbranches\t" not in run.stdout:
                failures.append(f"{name}: {run.stderr[-1500:]}")
                continue
            wrong, lines, rows, total, planted = judge(name, run.stdout)
            candidates, boundary, _, _ = map(int, rows["btotal"])
            print(f"{name}: {candidates} candidates, {boundary} served by the boundary, {total['served']} by the slice "
                  f"({total['served'] / candidates:.0%} of {boundary / candidates:.0%}), {total['mismatches']} differences, "
                  f"{sum(count > 0 for count in planted.values())} of {len(planted)} faults found, {total['made']} made states, "
                  f"{total['helpers']} function values, {total['branches']} branches. Base {rows['dbase'][0]}. {rows['drefused'][0]}")
            for line in lines:
                if line[0] in ("dcapture", "dsize", "dtime"):
                    print("   ", *line[1:])
            failures += [f"{name}: {why}" for why in wrong]
            if not wrong and SERVED[name]:
                failures += self_test(name, run.stdout)
                tested = True
            faults.update(planted)
            refusals |= {entry.rpartition("=")[0] for entry in rows["drefusals"][0].split("|")} - {""}
            order |= set(rows["dorder"][0].split(",")) - {""}
            untested |= set(rows["dorder"][1].split(",")) - {""}
            for branch, count, made_count in (field.split("=") for field in rows["dbranches"][0].split(",")):
                reached[branch] += int(count)
                made[branch] += int(made_count)
    failures += self_test_all()
    if not args.fixtures:
        only_made = [branch for branch in reached if not reached[branch]]
        print(f"{len(only_made)} of {len(reached)} branches are compared in made states only:", ", ".join(only_made))
        print(f"{len(refusals)} refusals shown:", ", ".join(sorted(refusals)))
        print(f"{len(order)} outputs and conditions tested for the order of their writes")
        failures += judge_all(reached, made, refusals, faults, order, untested - order, tested)
    for failure in failures:
        print("FAILED", failure)
    if failures:
        return 1
    print("Shadow defence validated")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
