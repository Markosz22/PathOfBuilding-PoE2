"""Compares the offence files of native/src/calc with CalcOffence.lua, section by section. Run from the root
after a release build. Synthetic fixtures only: every call of calcs.offence of the base build and its candidates,
and states made from the base build, each with a Lua calculation from the same entry state. Exit 1 on a
difference, on a comparison that misses a planted fault, on a Lua result that the shadow changes, on fewer served
calls than SERVED or made states than MADE, if FIXTURES and SERVED name other fixtures, if no compared state
reaches a branch, if no state shows a late write of an output, or if the refusals shown are not exactly REFUSALS.
With --timing, the cost per call, one fixture at a time."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import sys

import shadow_boundary
import slots

# The least number of wrong states that the comparison reports in the first call that all sections serve,
# and in the two made states for them (faults in shadow_offence.lua)
FAULTS, MADE_FAULTS = 200, 711
# The least number of made states that Rust compares in a fixture, without the late ones. ForcedReservation
# refuses the states of the sections after O-a, and Leech those that find the modifier that leech changes.
MADE, LESS_MADE = 429, {"ForcedReservation": 234, "Leech": 426}
# Fixtures with the made states of every section, and their least number. The others lack those of O-d and O-e.
FULL, FULL_MADE = ["Fireball", "DualWield", "Minion", "TotemTrap", "BoostedSlam", "BowArrows", "Grenade", "SealedSpell", "WarcrySkill"], 1585
LESS_MADE.update(dict.fromkeys(FULL, FULL_MADE), SealedSpell=1581)
# Every reason to give a state back to Lua that a fixture or a made state shows
REFUSALS = {
    "%d of a fraction",
    "Energy Blade",
    "Explosive Arrow",
    "MinionModifier without a packed mod",
    "SkillData without a packed value",
    "baseSkillModList is not a ModList",
    "arithmetic on a value that is not a number",
    "PvP damage",
    "breakdown",
    "claw modifiers for minions",
    "corpse of a monster variety",
    "crit chance of the parent or the party",
    "explosion of an unknown damage type",
    "initialFunc of the skill",
    "main hand damage from the parent",
    "modifier that leech changes in place",
    "modifier the packer cannot represent",
    "new modifier with a table value",
    "preDamageFunc of the skill",
    "preSkillTypeFunc of the skill",
    "radius with a random margin",
    "resistance of a party member",
    "raises: NilArithmetic",
    "raises: attempt to concatenate a nil value",
    "raises: attempt to perform arithmetic on field '?'",
    "raises: attempt to index 'sourceName'",
    "raises: attempt to index a nil weaponTypeInfo",
    "raises: attempt to index a value of a LIST modifier",
    "raises: attempt to index field '?'",
    "raises: attempt to index field 'gemData'",
    "raises: attempt to index field 'weaponCfg'",
    "raises: the hand has no weapon range",
    "seals of a skill that is not the main one",
    "skill without a name",
    "warcry that the game lacks",
}
# The other reasons in the sources, which no state shows
UNTESTED = {
    "seal without a packed name": "NativeData.lua packs the name of every seal",
    "precision table is missing": "every shadow run sets data.highPrecisionMods before the first section",
    "raises: attempt to index field 'skillCond'": "shadow_offence.lua gives every cfg one, as CalcActiveSkill.lua does",
    "text without a symbol": "Binding::install adds every text of names.rs to the snapshot",
    "exponent was never compared with Lua": "only the unit tests of tools.rs reach an exponent that calc_math.py lacks",
    "x ^ 2 depends on LuaJIT's compiler": "only the unit tests of tools.rs have such a base, about 1 of 2,000 have",
}
SOURCES = ("offence", "offence_use", "offence_damage", "offence_speed", "offence_exert", "offence_crit", "offence_hit", "offence_head", "query", "tools", "mod", "cfg")
SECTIONS = ["O-a", "O-b", "O-c/main", "O-d/speed", "O-d/exerts", "O-e/passes", "O-e/combine", "O-c/head"]
FIXTURES = shadow_boundary.VALIDATE
# Fixtures that also repeat made states with old outputs and modifiers that read them, which report an output
# that is written too late. The least number of outputs and of such states, and the outputs that they cannot show:
# a modifier cannot read a text, a boolean or a table, and nothing asks for one after the last writes.
# The program that makes the other states of a fixture finds the states that write each output. The programs for
# the late ones share the outputs and calculate one candidate each before.
LATE, LATE_PARTS = ["Fireball", "DualWield", "Minion", "TotemTrap"], 6
LATE_OUTPUTS, LATE_STATES = 214, 6170
# The states that the first program repeats up to the end of the last section, to see what they write there
REPEATS = 900
# The calls of functions that only read their arguments
PURE = 1972
NOT_LATE = {"AreaOfEffectRadiusTertiaryOccurrences", "LifeHasCost", "RemnantsAffectAllies", "reserveDurationUptime",
            "MainHand", "OffHand", "PreciseTechnique", "CreateWarcryOffensiveCalcSection", "enemyHasSpellBlock",
            # Warcries that Rust refuses
            "BattleCryExertsCount", "BattlemageUpTimeRatio",
            *(f"BattleMageCry{end}" for end in ("Calculated", "CastTime", "Cooldown", "Duration")),
            *(f"{cry}{end}" for cry in ("Intimidating", "Rallying")
              for end in ("AvgDmg", "CryCalculated", "CryCastTime", "CryCooldown", "CryDuration", "ExertsCount", "MaxHitEffect", "UpTimeRatio")),
            "IntimidatingHitEffect"}
# shadow_offence.lua counts one difference on purpose. Without it, differences are not counted.
KNOWN = 1
# The least number of calls that every section serves. The skill of ForcedReservation has a preDamageFunc,
# which is refused at the end of O-b.
SERVED = {
    "Ailments": 102, "ArmourRecoup": 134, "BlockCaps": 102, "BlockRecently": 121, "BoostedSlam": 102, "BowArrows": 102, "CastOnCrit": 102, "Chained": 102,
    "ChargesBuffs": 102, "ChargesUsed": 142, "Conversion": 102,
    "DotCull": 102, "DualWield": 102, "EnemyMods": 145, "Equipped": 116, "EquippedAnoint": 116, "Fireball": 110,
    "ForcedReservation": (102, 0, 0, 0, 0, 0, 0, 0), "Grenade": 102, "InoculationReservation": 118, "LargeTree": 162, "Leech": 102, "LifeReservation": 102,
    "ManaConversion": 102, "MindOverMatter": 128, "Minion": 232, "MinionDamage": 204, "MixedPools": 102,
    "NodeOrder": 102, "OtherWeaponSet": 116, "PlagueBearer": 408, "ProsperoNode": 118, "RageOnce": 111,
    "RageSlows": 154, "Recovery": 119, "Reservation": 134, "ResourceConversion": 102, "RitualistRing": 118, "SealedSpell": 102,
    "SkillNode": 118, "StepRefusals": 151, "TimeLost": 112, "TotemReservation": 102,
    "TotemTrap": 102, "WarcrySkill": 102, "WardConversion": 102, "WeaponSetNodes": 118,
}


# The number of names in BRANCHES of the Rust sources
BRANCHES = 348


def accepted(body):
    """Whether a log shows a whole run. The minimums are checked again here, on the printed numbers."""
    lines = iter(body.splitlines())
    line = next(lines, "")
    for name in FIXTURES:
        found = re.fullmatch(rf"{name}: \d+ candidates, \d+ calls, served per section \[(\d+), (\d+), (\d+), (\d+), (\d+), (\d+), (\d+), (\d+)\], (\d+) made states, "
                             r"(\d+) faults caught \((\d+) in made states\)\. Refused: .+", line)
        if not found:
            return False
        *served, made, faults, planted = map(int, found.groups())
        least = SERVED[name] if isinstance(SERVED[name], tuple) else (SERVED[name],) * len(SECTIONS)
        if (any(count < wanted for count, wanted in zip(served, least)) or made < LESS_MADE.get(name, MADE)
                or planted < MADE_FAULTS or least[-1] and faults - planted < FAULTS):
            return False
        line = next(lines, "")
        if name in LATE:
            found = re.fullmatch(r"    (\d+) outputs in (\d+) states with old outputs", line)
            if not found or int(found[1]) < LATE_OUTPUTS or int(found[2]) < LATE_STATES:
                return False
            line = next(lines, "")
        if re.fullmatch(r"    \d+ states not made: .+", line):
            line = next(lines, "")
    rest = [f"{len(REFUSALS)} refusals shown:", *(f"    {why}" for why in sorted(REFUSALS)),
            f"{len(UNTESTED)} more in the sources, untested:", *(f"    {why}: {reason}" for why, reason in UNTESTED.items()),
            "Shadow offence validated"]
    return (bool(re.fullmatch(rf"\d+ of {BRANCHES} branches are compared in made states only: .*", line))
            and list(lines) == rest and body.endswith("\n"))


def reasons():
    """Every reason in the sources to give a state back to Lua"""
    found = {"modifier the packer cannot represent", "raises: NilArithmetic"}
    for name in SOURCES:
        code = Path("native/src/calc", name + ".rs").read_text(encoding="utf-8").partition("#[cfg(test)]\nmod tests")[0]
        for kind, text in re.findall(r'\b(Unsupported|Raises)\(\s*"([^"]*)"', code):
            found.add(("raises: " if kind == "Raises" else "") + text)
    return found


def child(path, mode, timing):
    import runtime

    writers = sys.stdin.read() if int(os.environ.get("POB_OFFENCE_LATE", "0/0").partition("/")[0]) else ""
    print(runtime.run("shadow_offence.lua", f"{path}\x1e{mode}\x1e{timing}\x1e{writers}"), flush=True)


def launch(path, mode, timing, late=None, writers=None):
    """late is 0 for the program that finds the writers, and the number of the part for those that get their lines."""
    env = dict(os.environ, POB_SNAPSHOT_SHADOW="1", POB_SHADOW_LUA_CALCS="1")
    for name in ("POB_BOUNDARY_HOOK", "POB_BOUNDARY_TIMING_ONLY", "POB_OFFENCE_CASE", "POB_OFFENCE_CANDIDATES", "POB_OFFENCE_FEW", "POB_OFFENCE_FROM", "POB_OFFENCE_DLL", "POB_MUTANT", "POB_LATE"):
        env.pop(name, None)
    env.pop("POB_OFFENCE_LATE", None)
    if path.stem not in FULL:
        env["POB_OFFENCE_FEW"] = "1"
    if late is not None:
        env["POB_OFFENCE_LATE"] = f"{late}/{LATE_PARTS}"
    if late:
        env["POB_OFFENCE_CANDIDATES"] = "1"
    return slots.run([sys.executable, "-B", __file__, "--child", path.as_posix(), "--mode", mode,
                           "--timing", str(timing)], env=env, input=writers, capture_output=True, text=True)


def histogram(rows, name):
    entries = (entry.rpartition("=") for entry in rows[name][0].split("|") if entry)
    return Counter({key: int(count) for key, _, count in entries})


def read(run):
    """The rows of a report and its totals, or None after a failure"""
    rows = {line.split("\t")[0]: line.split("\t")[1:] for line in run.stdout.splitlines()}
    if run.returncode or "total" not in rows:
        return None
    return rows, {key: int(value) for key, value in (field.split("=") for field in rows["total"])}


def check(name, rows, total, failures):
    """What every program has to show, also those for the late states"""
    if total["differences"] != KNOWN:
        failures.append(f"{name}: {total['differences'] - KNOWN} differences, first {rows.get('first', [''])[0]}. Made states: {rows['wrong'][0]}")
    if total["entries"] < total["calls"]:
        failures.append(f"{name}: {total['entries']} entry states compared for {total['calls']} calls")
    if (made := total["made"] - total["lateStates"] - total["repeats"]) < (wanted := 0 if total["part"] else LESS_MADE.get(name, MADE)):
        failures.append(f"{name}: {made} made states, MADE has {wanted}")
    if total["pure"] < PURE:
        failures.append(f"{name}: {total['pure']} calls of pure functions, PURE has {PURE}")
    if total["part"] and total["faults"] < FAULTS:
        failures.append(f"{name}, late states {total['part']}: {total['faults']} faults caught in calls")
    if not total["part"] and total["plantedFaults"] < MADE_FAULTS:
        failures.append(f"{name}: {total['plantedFaults']} faults caught in made states")


def check_late(name, found, runs, failures):
    """The programs of one fixture for the late states, after the one with the totals found. Returns their reports and
    the outputs without such a state."""
    reports = [read(run) for run in runs]
    if None in reports:
        failures += [f"{name}, late states {i}: exit {run.returncode:#x} {run.stderr[-1500:]}{run.stdout[-500:]}"
                     for i, (run, report) in enumerate(zip(runs, reports), 1) if not report]
        return [], None
    for rows, total in reports:
        check(name, rows, total, failures)
    if [total["part"] for _, total in reports] != list(range(1, LATE_PARTS + 1)):
        failures.append(f"{name}: the programs did not make the states of parts 1 to {LATE_PARTS}")
    writes = {total["lateWrites"] for _, total in reports}
    late, states = (sum(total[key] for _, total in reports) for key in ("late", "lateStates"))
    if found["repeats"] < REPEATS:
        failures.append(f"{name}: {found['repeats']} states repeated to the end, REPEATS has {REPEATS}")
    old = {total["oldData"] for _, total in reports}
    if old != {sum(total["oldDataTried"] for _, total in reports)} or old == {0}:
        failures.append(f"{name}: not every value of skillData had an old one")
    missing = [field for rows, _ in reports for field in rows["notLate"][0].split("|") if field]
    print(f"    {late} outputs in {states} states with old outputs", flush=True)
    if len(set(missing)) != len(missing) or writes != {late + len(missing)}:
        failures.append(f"{name}: {late} outputs with and {len(missing)} without a late state, of {sorted(writes)}")
    if late < LATE_OUTPUTS or states < LATE_STATES:
        failures.append(f"{name}: {late} outputs in {states} states with old outputs")
    return reports, set(missing)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("fixtures", nargs="*", help="Without fixtures, all of them, their branches and refusals")
    parser.add_argument("--timing", type=int, default=0, help="Repeats")
    parser.add_argument("--jobs", type=int, default=slots.jobs(4))
    parser.add_argument("--child", help=argparse.SUPPRESS)
    parser.add_argument("--mode", default="shadow", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.child:
        return child(args.child, args.mode, args.timing)
    paths = {path.stem: path for folder in ("fixtures", "shadow-fixtures") for path in Path("native/audit", folder).glob("*.xml")}
    names = args.fixtures or FIXTURES
    failures, reached, made, refusals, branches, not_made, not_late = [], Counter(), Counter(), set(), [], [], []
    with ThreadPoolExecutor(1 if args.timing else args.jobs) as pool:
        shadows, plains, lates = {}, {}, {}

        def launch_late(name, run):
            """The programs for the late states of a fixture, as soon as the first one found the writers"""
            lines = "".join(line + "\n" for line in run.stdout.splitlines() if line.startswith("writer\t"))
            lates[name] = [pool.submit(launch, paths[name], "shadow", 0, part, lines) for part in range(1, LATE_PARTS + 1)]

        # The longest programs first, and those that others wait for before all
        for name in sorted(names, key=lambda name: (name not in LATE, name not in FULL)):
            first = name in LATE and not args.timing
            shadows[name] = pool.submit(launch, paths[name], "shadow", args.timing, 0 if first else None)
            if not args.timing:
                plains[name] = pool.submit(launch, paths[name], "plain", 0)
        for name in LATE if not args.timing else ():
            if name in shadows and read(run := shadows[name].result()):
                launch_late(name, run)
        for name in names:
            run = shadows[name].result()
            if not (report := read(run)):
                failures.append(f"{name}: exit {run.returncode:#x} {run.stderr[-1500:]}{run.stdout[-500:]}")
                continue
            rows, total = report
            refused, made_refused = histogram(rows, "refused"), histogram(rows, "madeRefused")
            served = [total[f"served{at}"] for at in range(1, len(SECTIONS) + 1)]
            print(f"{name}: {total['candidates']} candidates, {total['calls']} calls, served per section {served}, "
                  f"{total['made'] - total['repeats']} made states, {total['faults']} faults caught ({total['plantedFaults']} in made states). Refused: {dict(refused) or 'none'}", flush=True)
            for key in rows:
                if key.startswith(("time", "query")):
                    print("   ", *rows[key], flush=True)
            if args.timing:
                if total["differences"] != KNOWN:
                    failures.append(f"{name}: {total['differences'] - KNOWN} differences, first {rows.get('first', [''])[0]}")
                continue
            check(name, rows, total, failures)
            # SERVED counts the calls of a full run, which calculates one candidate twice more around the made states.
            least = SERVED.get(name, 1 << 31)
            least = least if isinstance(least, tuple) else (least,) * len(SECTIONS)
            for section, count, wanted in zip(SECTIONS, served, least):
                if count < wanted:
                    failures.append(f"{name}: {section} serves {count} calls, SERVED has {wanted}")
            plain = plains[name].result()
            digest = [line for line in plain.stdout.splitlines() if line.startswith("digest\t")]
            if digest != ["\t".join(["digest", *rows["digest"]])]:
                failures.append(f"{name}: the shadow changes a result of Lua, {digest} is {rows['digest']}, exit {plain.returncode:#x} {plain.stderr[-500:]}")
            if least[-1] and total["faults"] - total["plantedFaults"] < FAULTS:
                failures.append(f"{name}: {total['faults'] - total['plantedFaults']} faults caught in calls")
            reports = [report]
            if name in LATE:
                more, without = check_late(name, total, [part.result() for part in lates[name]], failures)
                reports += more
                if without is not None:
                    not_late.append(without)
            for shown, _ in reports:
                refusals |= histogram(shown, "refused").keys() | histogram(shown, "madeRefused").keys()
                reached += histogram(shown, "reached")
                made += histogram(shown, "madeReached")
            branches = rows["branches"][0].split("|")
            # Changed states that Rust refuses here, though the case expects a comparison
            not_made.append({text for text in rows["notMade"][0].split("|") if text})
            if not_made[-1]:
                print(f"    {len(not_made[-1])} states not made:", dict(Counter(text.split(": ", 1)[1] for text in not_made[-1])))
    if not args.fixtures:
        failures += [f"{name}: in one of FIXTURES and SERVED only" for name in sorted(set(FIXTURES) ^ set(SERVED))]
    if not args.fixtures and not args.timing:
        missing = set.intersection(*({text.split(": ", 1)[0] for text in texts} for texts in not_made)) if not_made else set()
        failures += [f"state {name}: no fixture compares it" for name in sorted(missing)]
        if len(not_late) != len(LATE):
            failures.append(f"late states of {len(not_late)} fixtures, LATE has {len(LATE)}")
        never = set.intersection(*not_late) if not_late else set()
        failures += [f"output {name}: {'no' if name in never else 'a'} state shows a late write" for name in sorted(never ^ NOT_LATE)]
        only_made = [branch for branch in branches if not reached[branch]]
        if len(branches) != BRANCHES:
            failures.append(f"{len(branches)} branches, BRANCHES has {BRANCHES}")
        print(f"{len(only_made)} of {len(branches)} branches are compared in made states only:", ", ".join(only_made))
        failures += [f"branch {branch}: no compared state reaches it" for branch in only_made if not made[branch]]
        print(f"{len(refusals)} refusals shown:", *sorted(refusals), sep="\n    ")
        print(f"{len(UNTESTED)} more in the sources, untested:", *(f"{why}: {reason}" for why, reason in UNTESTED.items()), sep="\n    ")
        failures += [f"refusal not shown or not listed: {why}" for why in sorted(refusals ^ REFUSALS)]
        failures += [f"refusal in the sources or in the lists only: {why}" for why in sorted(reasons() ^ (REFUSALS | UNTESTED.keys()))]
    for failure in failures:
        print("FAILED", failure)
    if failures:
        return 1
    print("Shadow offence validated")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
