"""Compare the port with the pinned official version. A check is one script and the function that judges its output.

  python -B native/audit/gate.py --quick      what fails for a small reason, in about 40 seconds
  python -B native/audit/gate.py --changed    also the checks that the changes of this branch can affect
  python -B native/audit/gate.py NAME ...     these checks, or all of them without a name

GitHub runs all of them for every pull request, divided over machines (.github/workflows/native-parity.yml).
"""
import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import contextlib
from functools import partial
import io
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
from unittest import mock

from compare import FIXTURES
import deviations
from drift import SECTIONS, check_sections, commit, git, report, require_reviews
from fingerprint import DLL, POOL_FALLBACKS, actor_fixtures, build_env, changes, dll_hash, file_digests
from fingerprint import inputs as input_files
import mutate_ailment
import mutate_buffs
import mutate_defence
import mutate_dot
import mutate_offence
import mutate_start
import mutate_trigger
import names as name_audit
import order_offence as offence_order
from ports import check_dispatch
from ranking import CHAIN_BUILDS, CHAIN_CONTROLS, CHAIN_COUNTS, CHAIN_OFFENCE_OFF, CHAINMOD_COUNTS, NO_FULL_DPS, pool_fallback_message, validate_jobs
import reload as reloads
import shadow_ailment as ailment
from shadow_boundary import MIN_SERVED, MIN_STEPS, NONE_SERVED, VALIDATE
import shadow_chain as chain
import shadow_defence as defence
import shadow_dot
import shadow_exposure as exposure
import shadow_offence as offence
import shadow_recovery as recovery
import slots
import verify

UPSTREAM = "https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2.git"
PIN = "native/upstream.sha"
WORKFLOW = ".github/workflows/native-parity.yml"
COUNT = r"[1-9]\d*"
# Passives that a path can lead to in the current tree, for each weapon set
ROUTES = 5459
# The ways to write a power that calc_math.lua compares
CALC_POWERS = 21
# shadow_ehp.py: planted faults, late writes, calls of all fixtures and equal made states of each fixture
EHP_FAULTS, EHP_LATE, EHP_CALLS, EHP_MADE = 205, 720, 8514, 500
# shadow_recovery.py: the same, and the made states of each fixture, 87 named and 300 random ones
RECOVERY_FAULTS, RECOVERY_LATE, RECOVERY_CALLS, RECOVERY_MADE, RECOVERY_STATES = 166, 449, 9341, 300, 387
# shadow_exposure.py: planted faults and calls of all fixtures
EXPOSURE_FAULTS, EXPOSURE_CALLS = 76, 14236


def all_fixtures():
    return [path.stem for folder in ("fixtures", "shadow-fixtures") for path in sorted(Path("native/audit", folder).glob("*.xml"))]


def matched(body, expected):
    """The lines of an output that holds exactly the expected ones"""
    lines = body.splitlines()
    if len(lines) != len(expected) or not body.endswith("\n"):
        raise SystemExit(f"Incomplete: {len(lines)} lines instead of {len(expected)}")
    for pattern, line in zip(expected, lines):
        if not re.fullmatch(pattern, line):
            raise SystemExit(f"Unexpected line: {line[:300]}")
    return lines


def validate_actors(body):
    # capture_actor.py prints each trace it writes, then the example checks and
    # times every trace in order.
    # A fixture in POOL_FALLBACKS prints its checked refusal instead and has no example line.
    lines = body.splitlines()
    names = actor_fixtures()
    counts = r"\{'add': \d+, 'remove': \d+, 'path': \d+\}"
    written = [re.escape(name) + r"\.tsv " + (re.escape("expected pool fallback " + " ".join(POOL_FALLBACKS[name]) + " ")
               if name in POOL_FALLBACKS else "") + counts for name in names]
    checked = [re.escape(name) + r"\.tsv cases=[1-9]\d* distinct_inputs=[1-9]\d* mods=\d+ "
               r"changed_buckets=\d+ verified=[1-9]\d* .*" for name in names if name not in POOL_FALLBACKS]
    found = [line for line in lines if re.search(r"\.tsv (?:\{|cases=|expected pool fallback )", line)]
    if len(found) != len(written) + len(checked) or not all(
            re.search(r"(?:^|[\\/])" + pattern + "$", line) for pattern, line in zip(written + checked, found)):
        raise SystemExit("Incomplete or inconsistent actor capture")


# A radius jewel in the base build refuses every candidate of this fixture.
SHADOW_ALL_REFUSED = {"TimeLost"}


def validate_shadow(body):
    """The overlay must report every fixture, compare candidates and never mismatch."""
    names = sorted(p.stem for d in ("fixtures", "shadow-fixtures") for p in Path("native/audit", d).glob("*.xml"))
    found = {}
    for name, total in re.findall(r"^== (\S+)\ntotal\t([\d\t]+)$", body, re.M):
        if name in found:
            raise SystemExit(f"Shadow overlay: duplicate {name}")
        found[name] = [int(v) for v in total.split("\t")]
    if sorted(found) != names:
        raise SystemExit(f"Shadow overlay: expected fixtures {names}, got {sorted(found)}")
    for name, (candidates, compared, mismatches, *_rest) in found.items():
        if mismatches or candidates == 0 or (compared == 0) != (name in SHADOW_ALL_REFUSED):
            raise SystemExit(f"Shadow overlay: {name} candidates {candidates} compared {compared} mismatches {mismatches}")


def validate_boundary(body):
    """shadow_boundary.py --validate decides each run. The log must hold all of them, passed."""
    expected = [f"== {name} {mode} exit 0" for name in VALIDATE for mode in ("native", "lua")]
    # Last, per fixture in VALIDATE order, a capture without the completeness
    # hook, from the static raw read list, which must serve what the hooked one does.
    expected += [f"== {name} native unhooked exit 0" for name in VALIDATE]
    if [line for line in body.splitlines() if line.startswith("== ")] != expected \
            or not body.endswith("\nBoundary validated\n"):
        raise SystemExit("Incomplete or failed boundary shadow run")


RANKING_STATS = ("Life", "Mana", "Str", "Dex", "Int", "TotalAttr")
CHAIN_STATS = ("Armour", "TotalEHP", "CombinedDPS", "FullDPS", "FireTakenHit", "LifeRegen", "AverageDamage", "Speed")
# A ranking that Rust does not try
WORKERS = "workers served=0 refused=0 by=- built=false []"
RANKING_ROUTE = r"(rust|workers) served=(\d+) refused=(\d+) by=(main|workers|-) built=(true|false) \[([^\]]*)\]"
RANKING_CONSOLE = {
    "check": r"no Rust ranking for this build \((?:minion|nested environment)\)\. Using workers\.",
    "edits": r"no Rust ranking for this build \(nested environment\)\. Using workers\.",
    "selfcheck": r"Rust ranking disabled for this session, self-check of .+: Rust \S+, Lua \S+\. Using workers\.",
    "frame": r"no Rust ranking, the static raw read list is stale \(nil\)\. Using workers\.",
    "errors": r"Rust ranking disabled for this session, error: .+: injected (?:scoring|step) error\. Using workers\.",
    # A build that Rust refuses as a whole, for the ranking by TotalEHP that makes the snapshot
    "chain": r"no Rust ranking for this build \((?:the build has a minion|nested environment|chain: damage is taken from allies)\)"
             r"\. Using workers\.",
    "stats": r"no Rust ranking for this build \(base Life: Rust (?:\d+), Lua (?:\d+)\)\. Using workers\.",
}


def ranking_route(text, built):
    """One ranking's route; its refusals must add up and match where they went."""
    match = re.fullmatch(RANKING_ROUTE, text)
    if not match:
        return None
    route, served, refused, by, was_built, reasons = match.groups()
    # Reasons such as "read_name=57", "final_row Evasion=2" or "chain: damage is taken from allies=1"
    reason = r"(?:[a-z_]+(?: [\w:]+)?|chain: [\w' ]+)=[1-9]\d*"
    if ((reasons and not re.fullmatch(rf"{reason}(?: {reason})*", reasons))
            or sum(map(int, re.findall(r"=(\d+)", reasons))) != int(refused) or was_built != built
            or (by == "-") != (refused == "0") or (route == "workers" and (served, refused) != ("0", "0"))):
        return None
    return route, int(served), int(refused), by, reasons


def chain_line(label, line, off=None):
    """The counts of a line of checkChain in ranking.lua, or None if it is another line or its refusals do not add up."""
    row = re.fullmatch(label + r" exact \| (\d+) candidates \| (\d+) served \| (\d+) without estimations \| (\d+) with offence \| (\d+) values "
                       r"\| (\d+) skills equal \| (\d+) change a stat of offence \| refused (.*) \| offence refused (.*)", line)
    if not row:
        return None
    counts = tuple(map(int, row.groups()[:7]))
    refused = [sum(map(int, re.findall(r"=(\d+)(?:, |$)", text))) for text in row.groups()[7:]]
    if refused[0] + counts[1] != counts[0] or (counts[3] or refused[1] or row[9] != off if off else refused[1] + counts[3] != counts[0]):
        return None
    return counts


def validate_ranking(part, body):
    """ranking.py --validate decides each job. The log must hold all of them, passed, and nothing else."""
    jobs = validate_jobs(part)
    modes = {mode for _, mode in jobs}
    parts = re.split(r"(?m)^(?=== )", body)
    if parts[0] or not body.endswith(f"\n{len(jobs)}/{len(jobs)} passed\n"):
        raise SystemExit("Ranking: incomplete or failed run")
    parts[-1] = parts[-1][:-len(f"{len(jobs)}/{len(jobs)} passed\n")]
    if len(parts) - 1 != len(jobs):
        raise SystemExit(f"Ranking: expected {len(jobs)} jobs, got {len(parts) - 1}")
    multi = missing = 0
    combined = set()
    for (name, mode), text in zip(jobs, parts[1:]):
        lines = text.splitlines()
        if not text.endswith("\n") or lines[0] != f"== {name} {mode} ok (exit 0)":
            raise SystemExit(f"Ranking: expected {name} {mode}, got {lines[0]}")
        output = [line for line in lines[1:] if not line.startswith("console: ")]
        console = lines[1 + len(output):]
        pattern = r"console: Node Power: " + RANKING_CONSOLE.get(mode, "(?!)")
        if not (mode == "check" and name in POOL_FALLBACKS) and not all(re.fullmatch(pattern, line) for line in console):
            raise SystemExit(f"Ranking: {name} {mode}: unexpected console output or order")
        bad = f"Ranking: {name} {mode}: unexpected output"
        if mode == "check":
            # Every second stat takes the production settings, without the self-tests
            rows = [re.fullmatch(stat + (" exact as in production" if i % 2 else " exact")
                                 + r" \| ([1-9]\d*) nodes \| nodes (.+?) \| paths (none|.+)", line)
                    if line else None for i, (stat, line) in enumerate(zip(RANKING_STATS, output))]
            if len(output) != len(RANKING_STATS) or not all(rows):
                raise SystemExit(bad)
            nodes = [ranking_route(row.group(2), "true") for row in rows]
            paths = [row.group(3) == "none" or ranking_route(row.group(3), "false") for row in rows]
            # In production it depends on time whether a worker has loaded the build when Rust is done, and so who
            # scores the refused keys. Everything else is the same for all stats.
            if (not all(nodes) or not all(paths) or len({row.group(1) for row in rows}) != 1
                    or len(set(nodes[::2])) != 1 or len({node[:3] + node[4:] for node in nodes}) != 1):
                raise SystemExit(bad)
            served = nodes[0][1] + sum(p[1] for p in paths if p is not True)
            # One console line per ranking of a build Rust refuses as a whole
            rankings = len(rows) + sum(row.group(3) != "none" for row in rows)
            # Fixtures refused as a whole stay on today's route, the others serve every stat
            if name in POOL_FALLBACKS:
                if served or nodes[0][0] != "workers" or console != [pool_fallback_message(name)] * rankings:
                    raise SystemExit(bad)
            elif name in NONE_SERVED:
                if served or (nodes[0][0] == "workers") != bool(console) or len(console) not in (0, rankings) \
                        or len(set(console)) > 1:
                    raise SystemExit(bad)
            elif nodes[0][0] != "rust" or nodes[0][1] == 0 or console:
                raise SystemExit(bad)
        elif mode == "edits":
            expected = [(edit, stat) for edit in ("tree", "items", "skills", "config", "weaponset", "level")
                        for stat in ("Life", "Str", "Mana", "CombinedDPS")]
            number = r"-?\d+(?:\.\d+)?(?:e[+-]?\d+)?"
            rows = [re.fullmatch(rf"{edit} {stat} exact \| .+ \| base {stat} {number} to {number} \| [1-9]\d* nodes "
                                 rf"\| after (.+)", line) for (edit, stat), line in zip(expected, output)]
            if len(output) != len(expected) or not all(rows) or not all(ranking_route(r.group(1), "true") for r in rows):
                raise SystemExit(bad)
        elif mode == "selfcheck":
            row = re.fullmatch(r"selfcheck caught \| [1-9]\d* nodes exact \| (.+)", output[0]) if len(output) == 1 else None
            if not row or len(console) != 1 or "console: " + row.group(1) != console[0]:
                raise SystemExit(bad)
        elif mode == "errors":
            rows = [re.fullmatch(rf"error in {case} caught \| Node Power: Rust ranking disabled for this session, "
                                 rf"error: (.+)\. Using workers\. \| ranking exact, [1-9]\d* nodes", line)
                    for case, line in zip(("Rust return code", "scoring step", "snapshot step"), output)]
            if len(output) != 3 or not all(rows) or "injected scoring error" not in rows[1].group(1) \
                    or "injected step error" not in rows[2].group(1) or len(console) != 1:
                raise SystemExit(bad)
        elif mode == "cancel":
            row = re.fullmatch(r"cancel during workers: no scores, no poll after the drop "
                               r"\| next ranking exact, [1-9]\d* nodes \| (.+)", output[0]) if len(output) == 1 else None
            if not row or console or (ranking_route(row.group(1), "true") or ("",))[0] != "rust":
                raise SystemExit(bad)
        elif mode == "frame":
            rows = [re.fullmatch(rf"{case} \| exact, [1-9]\d* nodes", line)
                    for case, line in zip(("nodes and paths in one frame", "paths when the report is shown",
                                           "nodes before the paths of the workers"), output)]
            if len(output) != 3 or not all(rows) or len(console) != 2:
                raise SystemExit(bad)
        elif mode == "routes":
            row = re.fullmatch(r"routes exact \| ([1-9]\d*) refused keys, main state equals workers bitwise "
                               r"\| (\d+) multi-node paths", output[0]) if len(output) == 1 else None
            if not row or console:
                raise SystemExit(bad)
            multi += int(row.group(2))
        elif mode == "skips":
            row = re.fullmatch(r"skips exact \| ([1-9]\d*) stats \| ([1-9]\d*) candidates \| (\d+) values "
                               r"\| offence missing in (\d+)", output[0]) if len(output) == 1 else None
            if not row or console or int(row.group(1)) * int(row.group(2)) != int(row.group(3)):
                raise SystemExit(bad)
            missing += int(row.group(4))
        elif mode == "chain":
            if output == ["chain off | " + ("nested environment" if name == "OtherWeaponSet" else "the build has a minion")]:
                if name not in NONE_SERVED - {"TimeLost"} or not console:
                    raise SystemExit(bad)
                continue
            counts = chain_line("chain", output[0], CHAIN_OFFENCE_OFF.get(name)) if len(output) == 1 else None
            if not counts or counts != CHAIN_COUNTS.get(name) or bool(console) != (name == "MindOverMatter"):
                raise SystemExit(bad)
        elif mode == "chainmods":
            counts = tuple(chain_line(kind, line) for kind, line in zip(("counters", "exposure", "decay"), output))
            if counts != CHAINMOD_COUNTS[name] or output[3:] != list(CHAIN_CONTROLS):
                raise SystemExit(bad)
        elif mode == "stats":
            rows = [re.fullmatch(stat + (" exact as in production" if i % 2 else " exact")
                                 + r" \| [1-9]\d* nodes \| nodes (.+?) \| paths (none|.+)", line)
                    for i, (stat, line) in enumerate(zip(CHAIN_STATS, output))]
            if len(output) != len(CHAIN_STATS) + 2 or not all(rows):
                raise SystemExit(bad)
            for stat, row in zip(CHAIN_STATS, rows):
                # The workers calculate a Full DPS of skills
                if stat == "FullDPS" and name not in NO_FULL_DPS:
                    if row.group(1) != WORKERS or row.group(2) not in ("none", WORKERS):
                        raise SystemExit(bad)
                    continue
                route = ranking_route(row.group(1), "true")
                if not route or route[0] != "rust" or not route[1] \
                        or not (row.group(2) == "none" or ranking_route(row.group(2), "false")):
                    raise SystemExit(bad)
            if not re.fullmatch(r"wrong value caught \| [1-9]\d* nodes exact \| Node Power: " + RANKING_CONSOLE["selfcheck"],
                                output[-2]) \
                    or not re.fullmatch(r"wrong base caught \| [1-9]\d* nodes exact( \| Node Power: "
                                        + RANKING_CONSOLE["stats"] + "){1,2}", output[-1]) or not console:
                raise SystemExit(bad)
        elif mode == "dps":
            flagged = name in NONE_SERVED - {"TimeLost"}
            off = flagged or name in CHAIN_OFFENCE_OFF
            rows = [re.fullmatch(stat + r" \| [1-9]\d* nodes \| nodes (.+?) \| paths (none|.+)", line) for stat, line in zip(
                ("CombinedDPS exact", "FullDPS( of skills)? exact as in production"), output)]
            last = re.fullmatch(r"Armour exact after DPS by (rust|workers) \| [1-9]\d* nodes \| nodes (.+) \| refusal (.+)", output[-1])
            if len(output) != 3 or not all(rows) or not last or console:
                raise SystemExit(bad)
            # Without a skill in Full DPS its ranking takes the Combined DPS
            ranked = [rows[0].groups()]
            if rows[1].group(1):
                if rows[1].group(2) != WORKERS or rows[1].group(3) not in ("none", WORKERS):
                    raise SystemExit(bad)
            else:
                combined.add(name)
                ranked.append(rows[1].groups()[1:])
            wanted = ("workers" if off else "rust", not off and name != "TimeLost")
            for nodes, paths in ranked:
                # Only the snapshot shows a nested environment
                route = ranking_route(nodes, "true" if name == "OtherWeaponSet" or not off else "false")
                path = paths == "none" or ranking_route(paths, "false")
                if not route or (route[0], route[1] > 0) != wanted or not path \
                        or name == "ArmourRecoup" and (path is True or not path[1]):
                    raise SystemExit(bad)
            # Armour takes the snapshot of the DPS ranking if Rust could use that
            armour = ranking_route(last.group(2), "true" if off else "false")
            why = "nested environment" if name == "OtherWeaponSet" else re.escape(CHAIN_OFFENCE_OFF.get(name, "minion"))
            refusal = rf"Node Power: no Rust ranking for this build \((?:{why})\)\. Using workers\." if off else "none"
            if not armour or armour[0] != ("workers" if flagged else "rust") or last.group(1) != wanted[0] \
                    or not re.fullmatch(refusal, last.group(3)):
                raise SystemExit(bad)
        elif mode == "lifeconv":
            if len(output) != 1 or console or not re.fullmatch(
                    r"lifeconv exact \(harness-only row, no game data converts to Life\) \| Life (\S+) with the row, "
                    r"(\S+) without \| [1-9]\d* served nodes \| self-check of .+ passed", output[0]):
                raise SystemExit(bad)
        else:
            raise SystemExit(f"Ranking: unknown mode {mode}")
    if "dps" in modes and combined != NO_FULL_DPS:
        raise SystemExit("Ranking: other builds without a Full DPS than expected")
    if "skips" in modes and not missing:
        raise SystemExit("Ranking: no candidate shows that offence was skipped")
    if "routes" in modes and not multi:
        raise SystemExit("Ranking: no multi-node path compared between the main state and the workers")


def validate_reload(body):
    """reload.py compares. The log must hold every build, equal, each with partial and full reloads."""
    jobs = reloads.jobs()
    expected = [re.escape(name) + rf" seed {seed}: partial {COUNT} full {COUNT} values {COUNT} equal" for name, seed in jobs]
    matched(body, expected + [r"loads: .+", rf"{len(jobs)}/{len(jobs)} equal, {COUNT} values"])


def validate_calc_names(body):
    matched(body, [rf"{COUNT} texts, {COUNT} families, {COUNT} expressions evaluated, 0 differences", "Native names validated"])


def validate_calc_math(body):
    powers = body.count("\npow ")
    expected = [rf"{name} {mode} +{COUNT} (?:values|pairs), 0 differences ?" for mode in ("interpreter", "compiler")
                for name in ("round", "round decimals", "floor decimals", "min", "max")]
    expected += [rf"pow .+ {COUNT} values, interpreter and compiler differ in \d+, refused \d+, wrong 0"] * powers
    matched(body, expected + [rf"round, floor, min, max and {powers} powers matched Lua", "Native math validated"])
    if powers < CALC_POWERS:
        raise SystemExit(f"{powers} ways to write a power, CALC_POWERS has {CALC_POWERS}")


def validate_calc_data(body):
    matched(body, [rf"fixtures {len(all_fixtures())}, values {COUNT}, cfgs {COUNT}, cfg conditions {COUNT}", "mutations caught: .+",
                   "same values as the previous build: .+", r"capture with its check: median \d+ us, longest \d+ us",
                   r"\d+ keys are nil or 0 in every fixture: .*", "0 failures", "Exported data validated"])


def validate_defence(body):
    lines = matched(body, [*(rf"{name}: .+" for name in VALIDATE), rf"\d+ of {defence.BRANCHES} branches are compared in made states only: .*",
                           rf"{len(defence.REFUSALS)} refusals shown: .+", rf"{defence.ORDER} outputs and conditions tested for the order of their writes",
                           "Shadow defence validated"])
    if not all(map(defence.accepted, VALIDATE, lines)):
        raise SystemExit("Incomplete or failed defence comparison")


def validate_ehp(body):
    fixtures = all_fixtures()
    expected = [rf"{name}: ({COUNT}) of \1 calls served and equal \((\w+ \w+ \d+/\d+(?:, \w+ \w+ \d+/\d+)*)\)\. Made states: ({COUNT}) equal, {COUNT} refused, {COUNT} raise in both, 0 wrong\. "
                rf"Taken damage: {COUNT} equal, {COUNT} in made states, where \d+ are refused\. {COUNT} calls with a breakdown stay in Lua\." for name in fixtures]
    expected += [rf"({COUNT}) of \1 planted faults found", rf"({COUNT}) writes that come too late found", "Shadow EHP validated"]
    *calls, faults, late, _ = [re.fullmatch(*line).groups() for line in zip(expected, matched(body, expected))]
    # shadow_ehp.py has its own minimum for each fixture. These notice when its lists became shorter.
    for name, (count, sets, made) in zip(fixtures, calls):
        # "add minion 9/9, add player 9/9, base minion ...". Not every tree has a node to remove.
        counts = {key: tuple(map(int, value.split("/"))) for key, value in (part.rsplit(" ", 1) for part in sets.split(", "))}
        actors = ("minion", "player") if name.startswith("Minion") else ("player",)
        needed = {f"{set_} {who}" for set_ in ("add", "base", "path") for who in actors}
        if (not needed <= counts.keys() <= needed | {f"remove {who}" for who in actors} or any(served != offered or not served for served, offered in counts.values())
                or sum(served for served, _ in counts.values()) != int(count) or int(made) < EHP_MADE):
            raise SystemExit(f"Incomplete EHP comparison of {name}")
    if sum(int(count) for count, *_ in calls) < EHP_CALLS or int(faults[0]) < EHP_FAULTS or int(late[0]) < EHP_LATE:
        raise SystemExit("The EHP comparison has fewer calls, planted faults or late writes than before")


def validate_recovery(body):
    fixtures = all_fixtures()
    expected = [rf"{name}: (\d+) of \1 calls served and equal \((\w+ \w+ \d+/\d+(?:, \w+ \w+ \d+/\d+)*)\)\. "
                r"Made states: (\d+) equal, (\d+) refused, (\d+) raise in both, 0 wrong\. [1-9]\d* calls with a breakdown stay in Lua\." for name in fixtures]
    expected += [r"(\d+) of \1 planted faults found", r"(\d+) writes that come too late found, (\d+) without effect, (\d+) that no query reads",
                 "Shadow recovery validated"]
    matches = [re.fullmatch(*line) for line in zip(expected, matched(body, expected))]
    total = 0
    for name, match in zip(fixtures, matches):
        calls, sets, *made = match.groups()
        counts = {key: tuple(map(int, value.split("/"))) for key, value in (part.rsplit(" ", 1) for part in sets.split(", "))}
        # Candidates offered to shadow_recovery.py at least, times the calls that each one makes
        least = dict(zip(("add", "remove", "path"), (count * recovery.CALLS.get(name, 1) for count in recovery.MINIMUM[name])), base=1)
        actors = ("minion", "player") if name.startswith("Minion") else ("player",)
        needed = {f"{set_} {who}": count for who in actors for set_, count in least.items()}
        equal, refused, raised = map(int, made)
        if (not counts.keys() <= needed.keys() or any(counts.get(key, (0, 0))[0] < count for key, count in needed.items())
                or any(served != offered for served, offered in counts.values()) or sum(served for served, _ in counts.values()) != int(calls)
                or equal + refused + raised != RECOVERY_STATES or equal < RECOVERY_MADE or not refused or not raised):
            raise SystemExit(f"Incomplete recovery comparison of {name}")
        total += int(calls)
    faults, late, unseen, unread = map(int, (*matches[-3].groups(), *matches[-2].groups()))
    if (total < RECOVERY_CALLS or faults < RECOVERY_FAULTS or late < RECOVERY_LATE
            or (unseen, unread) != (len(recovery.LATE_UNSEEN), len(recovery.LATE_UNREAD))):
        raise SystemExit("The recovery comparison has fewer calls, planted faults or late writes than before")


def validate_offence(body):
    if not offence.accepted(body):
        raise SystemExit("Incomplete or failed offence comparison")


def validate_order(body):
    """The exact number of queries and each planted write"""
    if not offence_order.accepted(body):
        raise SystemExit("Incomplete or failed comparison of the order of offence")


def validate_trigger(body):
    """shadow_trigger.py decides, with its own minimum for each count."""
    matched(body, [r"\d+ fixtures, \d+ calls, CastOnCrit=\d+, PlagueBearer=\d+",
                   r"pure \d+ compared \d+ refused \d+ faults \d+ multi \d+ declined 0 real \d+ mutants 0",
                   r"\d+ distinct Lua lines reached", "Triggers validated"])


def validate_buffs(body):
    """shadow_buffs.py decides, with its own exact counts and its list of lines that have to run."""
    matched(body, [r"rows 16 prelude 18 named \d+ excluded 14 candidates 8 random 0/1500 refused planted 7 fixtures \d+ calls \d+ refused \d+ LargeTree [\d.]+us ChargesBuffs [\d.]+us",
                   r"CP \d+ required source lines", r"ModStore \d+ required source lines"])


def validate_start(body):
    """shadow_start.py decides, with its own exact counts and its list of lines that have to run."""
    tail = r" closed \d+ raised \d+ fixtures \d+ calls \d+ later \d+"
    # Two lines each, in any order
    times = [r"LargeTree(?: closing)? [\d.]+ us per call"] * 2, [r"ChargesBuffs(?: closing)? [\d.]+ us per call"] * 2
    matched(body, [r"named \d+ refused \d+ raised 1 planted 11 random \d+ refused \d+" + tail, *times[0],
                   r'Minion refused Unsupported\("start with env\.minion"\) x\d+', r'MinionDamage refused Unsupported\("start with env\.minion"\) x\d+',
                   "named 0 refused 0 raised 0 planted 0 random 0 refused 0" + tail, *times[1],
                   r"\d+ statements, \d+ lines with a reason", r"\d+ statements, \d+ lines with a reason"])


def validate_isolated(body):
    matched(body, [f"{ROUTES} upstream route targets per set", *(name + rf" {COUNT} exact fields [0-9a-f]{{64}}" for name in FIXTURES)])


def validate_deviations(body):
    matched(body, [name + rf" {COUNT} exact fields with approved deviation, 24 identical launches [0-9a-f]{{64}}" for name in deviations.FIXTURES])


def validate_names(body):
    if not re.search(r"\nnames\.json covers every logged read and classifies none unsafely \(\d+ s\)\n$", body):
        raise SystemExit("Incomplete or failed check of the names")


def bench_cases(body, names):
    """The lines of each case of verify.py. All must be there, calculated against the pin and ended well."""
    start, *parts = re.split(r"(?m)^== (\S+)\n", body)
    if start or parts[::2] != list(names):
        raise SystemExit(f"Expected the cases {', '.join(names)}, got {', '.join(parts[::2])}")
    head, found = "Reference calculation modules from ", {}
    for name, text in zip(parts[::2], parts[1::2]):
        lines = text.splitlines()
        if lines[:1] != [head + Path(PIN).read_text().strip()] or lines[-1] != "Exit 0x0" or any(line.startswith(("Exit ", head)) for line in lines[1:-1]):
            raise SystemExit(f"{name}: another official version or a failed run")
        found[name] = lines[1:-1]
    return found


def validate_store(body):
    random = 0
    for name, (run, coverage, *details, end) in bench_cases(body, verify.STORE).items():
        # A seed range or replay summary, coverage and six counter rows
        seed = name.startswith("seeds-") and int(name[6:])
        label = "Randomised" if seed else name
        if len(details) != 6 or end != f"Partial store run without differences | {verify.SEEDS.step if seed else 0} random cases | builds: {'none' if seed else name}":
            raise SystemExit(f"store: incomplete modifier comparisons of {name}")
        counts = re.fullmatch(label + rf" \| ({COUNT}) comparisons \| (\d+) where both raised \| "
                              rf"{COUNT} packs \| \d+ tag.div writes \| \d+ mutations before packing", coverage)
        if not counts:
            raise SystemExit(f"store: missing {name} coverage")
        compared, errors = map(int, counts.groups())
        totals = {}
        for key, line in zip(("methods", "informative", "passed", "failed", "steps", "refused"), details):
            if not re.fullmatch(r"  " + key + r": (?:none|[^,]+ [1-9]\d*(?:, [^,]+ [1-9]\d*)*)", line):
                raise SystemExit(f"store: malformed {name} {key} counters")
            totals[key] = sum(map(int, re.findall(r" (\d+)(?:,|$)", line)))
        if not totals["methods"] or totals["methods"] + errors != compared:
            raise SystemExit(f"store: inconsistent {name} comparison counts")
        if seed:
            if run != f"Randomised | seeds {seed} to {seed + verify.SEEDS.step - 1}":
                raise SystemExit("store: incomplete random run")
            random += compared
            continue
        replay = re.fullmatch(label + r" \| (\d+) adding \+ (\d+) removing candidates, (\d+) with EHP, "
                              r"(\d+) with Full DPS \| queries seen (\d+) \(and \d+ nested in them\), "
                              r"distinct (\d+), compared again (\d+) \| EvalMod calls with the caller's "
                              r"limits, not compared: \d+", run)
        if not replay:
            raise SystemExit(f"store: missing {name} replay")
        add, remove, ehp, dps, seen, distinct, repeats = map(int, replay.groups())
        if not (30 <= add + remove <= 32 and 1 <= remove <= 8 and 0 < ehp <= add + remove
                and 0 < dps <= add + remove and 0 < distinct <= distinct + repeats <= seen
                and not totals["refused"] and compared == distinct + repeats):
            raise SystemExit(f"store: inconsistent {name} replay counts")
    if random < 400000:
        raise SystemExit("store: too few comparisons of random states")


# What bench.lua compares once in every build, besides the rankings
COMPARED = (
    "Worker bases matched the pinned loop and packed ranges matched local Lua",
    "8 resistance scenarios matched Lua (5 native, 3 fallback)",
    "8 damage shift scenarios matched Lua (5 native, 3 fallback)",
    "8 damage reduction scenarios matched Lua (6 native, 2 fallback)",
    "Actor attributes matched the pinned Lua calculation",
    "Actor pools matched the pinned Lua calculation",
    "1024 resource conversion scenarios matched Lua across all slots and totals",
    "8192 modifier sums matched Lua and shared buckets stayed isolated",
    "Defence sweep matched Lua",
    "4096 EHP scenarios matched Lua, including recoup and deferred loss",
    "8192 hit, resistance and capped leech scenarios matched Lua",
    "4096 conversion, gain and damage range scenarios matched Lua",
    "65536 modifier flag combinations matched Lua",
    "16384 effect scaling scenarios matched Lua",
    "32768 modifier scaling and threshold scenarios matched Lua",
)


def validate_bench(body):
    for case, lines in bench_cases(body, verify.CASES).items():
        validate_case(case, lines)


def validate_case(case, lines):
    body = "\n".join(lines)
    searches, builds = ("search", "large-search"), ("fireball", "minion", "Leech", "Conversion", "MixedPools", "LargeTree", "Equipped")
    required = []
    if case in builds or case in searches:
        if not re.search(r"^[1-9]\d* Main and Calcs numeric outputs matched Lua$", body, re.M):
            raise SystemExit(f"{case}: missing numeric comparisons")
        check_dispatch(case, body)
        required += COMPARED
    if case in builds:
        expected = ["CombinedDPS", "combined", "Life", "FullDPS", "TotalEHP", "PhysicalTakenHit", "CombinedDPS"]
        if case == "minion":
            expected.append("MinionLife")
        ranking = (r"^(\w+) exact \| \d+ paths \| Lua \d+\.\d+s \| workers \d+\.\d+s "
                   r"\| (?:\d+\.\d+|inf)x \| longest resume \d+\.\d+ms$")
        if re.findall(ranking, body, re.M) != expected:
            raise SystemExit(f"{case}: incomplete ranking checks")
    elif case in searches:
        required.append("Every candidate matched serial Lua")
        searched = re.findall(r"^([1-9]\d*) path combinations in \d+\.\d+s\. CombinedDPS score change "
                              r"[+-][0-9.eE+-]+ for \d+ nodes\.$", body, re.M)
        totals = re.findall(r"^Generated (\d+) pairs \| over budget (\d+) \| subsets (\d+) "
                            r"\| duplicates (\d+) \| distinct (\d+)$", body, re.M)
        if len(totals) != 1 or searched != [totals[0][-1]] or int(totals[0][0]) != sum(map(int, totals[0][1:])):
            raise SystemExit(f"{case}: missing or inconsistent search totals")
    elif case == "slots":
        if not re.fullmatch(r"Slot plans matched Lua \| 7 snapshots \| 19 overrides \| [1-9]\d* fields", body):
            raise SystemExit("Incomplete equipment plan checks")
    elif case == "routes":
        roots = re.findall(r"^Root distances and ordered paths matched pinned Lua \| (\d+) passes \| "
                           r"(\d+) nodes \| Lua \d+\.\d+s \| native \d+\.\d+s$", body, re.M)
        if len(roots) != 1 or int(roots[0][0]) < 12:
            raise SystemExit("Incomplete tree rebuild checks")
        passes, nodes = map(int, roots[0])
        required.append("Promotion and skipped-root paths matched Lua")
        sets = re.findall(r"^Set (\d+) \| ([1-9]\d*) exact paths \| Lua \d+\.\d+s \| native \d+\.\d+s$",
                          body, re.M)
        if nodes != passes * ROUTES or sets != [(mode, str(ROUTES)) for mode in "0123"]:
            raise SystemExit("Incomplete route checks, or a tree with another number of targets than ROUTES")
    elif case == "hits":
        if not re.fullmatch(r"1000000 hit simulations exact \| [1-9]\d* lanes \| Lua \d+\.\d+s "
                            r"\| Rust \d+\.\d+s \| verification run \d+\.\d+s", body):
            raise SystemExit("Incomplete hit simulation checks")
    else:
        raise ValueError(f"Unknown case {case}")
    if any(lines.count(marker) != 1 for marker in required):
        raise SystemExit(f"{case}: failed or incomplete comparison")


def validate_exposure(body):
    """shadow_exposure.py decides. The log must hold every fixture and every planted fault."""
    lines, names = body.splitlines(), sorted(exposure.MINIMUM)
    calls = [re.fullmatch(rf"{name}: (\d+) calls, \1 equal, \d+ with exposure, \d+ changed, [1-9]\d* equal at offence, \d+ refused by the gate .*", line)
             for name, line in zip(names, lines)]
    faults = re.fullmatch(r"(\d+) of \1 faults found", lines[-3]) if len(lines) > 3 else None
    if (len(calls) != len(names) or not all(calls) or not faults or int(faults[1]) < EXPOSURE_FAULTS or len(lines) != len(names) + int(faults[1]) + 3
            or sum(int(call[1]) for call in calls) < EXPOSURE_CALLS or lines[-1] != "Exposure and the gate of the triggers validated"):
        raise SystemExit("Incomplete or failed exposure comparison")


def validate_ailment(body):
    if not ailment.accepted(body):
        raise SystemExit("Incomplete or failed ailment comparison")


def validate_dot(body):
    if not ailment.accepted(body, shadow_dot.DOTS):
        raise SystemExit("Incomplete or failed damage over time comparison")


def validate_chain(body):
    if not chain.accepted(body):
        raise SystemExit("Incomplete or failed comparison of the chain")


# Official changes to lines that run in Rust here, so that their text cannot be present. An entry has the file, every line
# that the change removed and added in one hunk, and a list of (file, text) of the fork that does the same. Another change
# does not match, fails and needs a review. Entries are needed until the pull request that takes the change in is merged.
PORTED = []
# Unchanged lines beside an official change that the fork has changed: (file, official, fork). Only lines without a mark may
# differ, one for one, so every line that the change removed or added must still fit.
CONTEXT = []


def drop_ported(path, patch):
    for target, lines, evidence in PORTED:
        if path != target or any(Path(file).read_text(encoding="utf-8").count(text) != 1
                                 for file, text in evidence):
            continue
        head, *hunks = re.split(rb"(?m)^(?=@@ )", patch)
        patch = head + b"".join(h for h in hunks if lines != b"".join(
            line for line in h.splitlines(True) if line[:1] in b"+-"))
    return patch


def reviewed_context(path, patch):
    patch = drop_ported(path, patch)
    for target, upstream, fork in CONTEXT:
        lines = [text.splitlines(True) for text in (upstream, fork)]
        if len(lines[0]) != len(lines[1]) or any(a != b and (a[:1] != b" " or b[:1] != b" ") for a, b in zip(*lines)):
            raise SystemExit(f"CONTEXT may only change lines without a mark: {target}")
        if path == target and patch.count(upstream) == 1:
            patch = patch.replace(upstream, fork)
    return patch


def check_sync(previous, head):
    # Check upstream additions even before the local files have been staged.
    # For files the port also changes, require the upstream hunks to be present.
    def paths(*refs):
        return set(git("diff", "--no-renames", "--name-only", "-z", *refs,
                       "--", "src", "runtime", "spec").decode().split("\0")) - {""}

    missing = []
    changed = paths(previous, head)
    divergent = paths(head)
    for path in sorted(changed):
        if path not in divergent:
            if Path(path).exists() and not git("ls-tree", head, "--", path):
                missing.append(path)
            continue
        if Path(path).is_file() and git("ls-tree", head, "--", path):
            if git("hash-object", "--", path) == git("rev-parse", head + ":" + path):
                continue
            patch = git("diff", "--no-renames", "--no-ext-diff", previous, head, "--", path)
            adjusted = reviewed_context(path, patch)
            if adjusted != patch and not subprocess.run(
                ["git", "apply", "--reverse", "--check", "-"], input=adjusted
            ).returncode:
                continue
            if patch and not subprocess.run(
                ["git", "apply", "--reverse", "--check", "-"], input=patch
            ).returncode:
                continue
        missing.append(path)
    if missing:
        raise SystemExit("Missing official changes. Merge them, or list those of lines that now run in Rust in PORTED or CONTEXT:\n"
                         + "\n".join(sorted(missing)))


def check_official(point):
    """The pinned version is part of this branch. If the branch moved the pin, each official change since then is in place,
    and someone reviewed those of ported code."""
    pin = commit(Path(PIN).read_text().strip())
    # During a merge it is not in the history yet
    if all(subprocess.run(["git", "merge-base", "--is-ancestor", pin, tip], stderr=subprocess.DEVNULL).returncode for tip in ("HEAD", "MERGE_HEAD")):
        raise SystemExit(f"The pinned official version {pin} is not part of this branch. Merge it, without squashing.")
    check_sections(pin)
    name_audit.check(pin)
    previous = git("show", f"{point}:{PIN}").decode().strip() if git("ls-tree", point, "--", PIN) else pin
    if previous == pin:
        return
    files, errors = report(previous, pin, Path("native/target/official"), SECTIONS, point)
    if errors:
        raise SystemExit("Sections not compared. Review sections.json:\n" + "\n".join(errors))
    require_reviews(files)
    check_sync(previous, pin)


def check_pin():
    """The pinned version is one of the official project. New official commits stop nothing, they come with a pull request of their own."""
    pin = Path(PIN).read_text().strip()
    git("fetch", "--no-tags", "--quiet", UPSTREAM, "refs/heads/dev")
    if subprocess.run(["git", "merge-base", "--is-ancestor", pin, "FETCH_HEAD"]).returncode:
        raise SystemExit(f"{pin} is no commit of the official project")
    if count := int(git("rev-list", "--count", f"{pin}..FETCH_HEAD")):
        print(f"::notice::The official version has {count} newer commits than the pinned one", flush=True)


# Name: the script with its arguments, and what judges its output. In the order of their start: first those with long programs.
CHECKS = {
    "ehp": ("shadow_ehp", validate_ehp),
    "store": ("verify store", validate_store),
    "isolated": ("compare", validate_isolated),
    "bench": ("verify", validate_bench),
    "ranking": ("ranking --validate ranking", partial(validate_ranking, "ranking")),
    "totals": ("ranking --validate totals", partial(validate_ranking, "totals")),
    "dps": ("ranking --validate dps", partial(validate_ranking, "dps")),
    "boundary": ("shadow_boundary --validate", validate_boundary),
    "chain": ("shadow_chain", validate_chain),
    "offence": ("shadow_offence", validate_offence),
    "order": ("order_offence", validate_order),
    "ailment": ("shadow_ailment", validate_ailment),
    "dot": ("shadow_dot", validate_dot),
    "start": ("shadow_start", validate_start),
    "buffs": ("shadow_buffs", validate_buffs),
    "trigger": ("shadow_trigger", validate_trigger),
    "exposure": ("shadow_exposure", validate_exposure),
    "defence": ("shadow_defence", validate_defence),
    "recovery": ("shadow_recovery", validate_recovery),
    "reload": ("reload", validate_reload),
    "deviations": ("compare deviations", validate_deviations),
    "names": ("names --validate", validate_names),
    "shadow": ("shadow_overlay", validate_shadow),
    "actors": ("capture_actor", validate_actors),
    "calc_names": ("calc_names", validate_calc_names),
    "calc_math": ("calc_math", validate_calc_math),
    "calc_data": ("calc_data", validate_calc_data),
}
# The part of --quick that needs no calculation. GitHub runs it too.
STATIC = "static"
RANKING = ("ranking", "totals", "dps", "boundary", "shadow")
CALC = ("calc_names", "calc_math", "calc_data", "defence", "ehp", "recovery")
# The checks that --changed runs for a file: those of every line that fits. A file that fits no line needs every check, as
# do the parts that all of them share.
AREAS = (
    (r"native/src/calc/(start|buffs)(/\w+)?\.rs", ("start", "buffs", "chain")),
    (r"native/src/calc/(triggers|trigger_rates|trigger_rates/\w+|perform/exposure\w*)\.rs", ("exposure", "trigger", "chain")),
    (r"native/src/calc/(offence_(ailment|dot)|offence_shadow/ailment)\.rs", ("ailment", "dot", "chain")),
    (r"native/src/calc/offence(_(crit|damage|exert|head|hit|place|shadow|speed|use))?\.rs", ("offence", "order", "chain")),
    (r"native/src/calc/(defence|primary|defence_recovery|defence_recovery/shadow|ehp/\w+)\.rs", (*CALC, "chain")),
    (r"native/src/calc/perform/(charges|enemy|inputs|misc|mod)\.rs", RANKING),
    (r"native/src/(rank|rank_shadow|boundary|calc/chain|calc/chain/shadow)\.rs", ("chain", *RANKING)),
    # Files whose functions another area calls too
    (r"native/src/calc/offence(_head|_hit|_place|_shadow|_speed|_use)?\.rs", ("ailment", "dot")),
    (r"native/src/calc/offence_head\.rs", ("buffs", "trigger")),
    (r"native/src/calc/defence\.rs", ("offence", "order", "start")),
    (r"native/src/calc/ehp/taken\.rs", ("dot",)),
    (r"src/Modules/NativePerform\.lua", ("start", "buffs", "chain", *RANKING)),
    (r"src/Modules/NativeSkill\.lua", ("offence", "order", "chain", *RANKING)),
    (r"src/(Modules/Native(Chain|Ranking)|Classes/CalcsTab)\.lua", ("chain", *RANKING)),
    (r"src/Classes/(PassiveTreeView|PowerReportListControl|TreeTab)\.lua", RANKING),
    # Windows and lists that change nothing in a build. The controls that are not here set its values.
    (r"src/Classes/(Build|BuildSet|ComparePowerReport|ConfigSet|ExtBuild|Folder|Item|ItemSet|Minion|MinionSearch|PassiveSpec"
     r"|SharedItem|SharedItemSet|Skill|SkillSet|Text|TimelessJewel|TradeStatWeightMultiplier|)ListControl\.lua", ()),
    (r"src/Classes/(Button|CalcBreakdown|CalcSection|Dragger|ItemDB|Label|NotableDB|PassiveMastery|Path|RectangleOutline"
     r"|ScrollBar|Section)Control\.lua", ()),
    (r"src/Classes/(Compare(BuySimilar|CalcsHelpers|Entry|Tab)|Trade(Helpers|Query|QueryGenerator|QueryRateLimiter|QueryRequests)"
     r"|ExtBuildListProvider|PoBArchivesProvider|PoEAPI|NotesTab|PopupDialog|SearchHost|Tooltip|TooltipHost|GemTooltip)\.lua", ()),
    (r"src/Modules/(BreakdownGraph|BuildExportPoE2|BuildList|BuildListHelpers|BuildSiteTools|ConfigModBrowser"
     r"|NativeSearchPopup)\.lua", ()),
    (r"spec/System/\w+\.lua", ()),
    (r"native/audit/shadow_(chain|exposure|trigger|buffs|start|dot|ailment|offence)(_cases)?\.(py|lua)", (r"\1",)),
    (r"native/audit/shadow_ailment(_cases)?\.(py|lua)", ("dot",)),
    (r"native/audit/shadow_offence(_cases)?\.(py|lua)", ("order",)),
    (r"native/audit/shadow_offence\.lua", ("ailment", "dot")),
    (r"native/audit/(calc_(names|math|data)|shadow_(defence|ehp|recovery|boundary|overlay))\.(py|lua)", CALC),
    (r"native/audit/shadow_ehp\.py", ("exposure",)),
    (r"native/audit/shadow_(boundary|overlay)\.(py|lua)", ("boundary",)),
    (r"native/audit/shadow_boundary\.py", ("offence", "order", "ranking", "totals", "dps")),
    (r"native/audit/shadow_overlay\.(py|lua)", ("shadow",)),
    (r"native/audit/(order|mutate)_offence\.py", ("offence", "order")),
    (r"native/audit/ranking\.(py|lua)", ("ranking", "totals", "dps")),
    (r"native/audit/reload(_cases)?\.(py|lua)", ("reload",)),
    (r"native/audit/capture_actor\.(py|lua)", ("actors",)),
    (r"native/audit/(compare|deviations|node_order|snapshot)\.(py|lua)", ("isolated", "deviations")),
    (r"native/audit/names(_probe)?\.(py|lua)", ("names",)),
    (r"native/(audit/verify|bench\w*|search)\.(py|lua)", ("bench", "store")),
    # The quick check finds their places in the source
    (r"native/audit/mutate_(ailment|buffs|defence|dot|start|trigger)\.py", ()),
    # It also compares this list with the checks
    (r"\.github/workflows/[\w-]+\.yml", ()),
)
# Seconds. Only for a hang: most of a script's time can be its wait for slots.
LIMIT = 2700
LEAST_SLOTS = 4
SIDE_BY_SIDE = 4
# What the official version gave for the same inputs, for the next run on this computer, and the checks that use it
KNOWN, KNOWN_BY = Path("native/target/official-results"), {"isolated", "deviations", "names"}
LOGS = Path("native/target/checks")
RELEASE = ("--locked", "--release", "--target-dir", "native/target")


def run_script(command, name=None):
    script, *args = command.split()
    start = time.monotonic()
    try:
        run = subprocess.run([sys.executable, "-B", f"native/audit/{script}.py", *args], env=build_env(), timeout=LIMIT,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace",
                             creationflags=subprocess.IDLE_PRIORITY_CLASS)
    except subprocess.TimeoutExpired as error:
        raise SystemExit(f"{command}: no end after {LIMIT} s") from error
    print(f"{name or command}: exit {run.returncode} after {time.monotonic() - start:.0f} s", flush=True)
    return run


def check_fixture_lists():
    """Stops before the long checks if one of their lists lacks a fixture."""
    folders = {path.stem for folder in ("fixtures", "shadow-fixtures") for path in Path("native/audit", folder).glob("*.xml")}
    lists = {"shadow_boundary.VALIDATE": VALIDATE, "shadow_boundary.MIN_SERVED and NONE_SERVED": {*MIN_SERVED, *NONE_SERVED}, "shadow_boundary.MIN_STEPS and NONE_SERVED": {*MIN_STEPS, *NONE_SERVED},
             "shadow_defence.SERVED": defence.SERVED, "shadow_ehp.MINIMUM": recovery.MINIMUM, "shadow_offence.SERVED": offence.SERVED,
             "ranking.CHAIN_COUNTS and NONE_SERVED": {*CHAIN_COUNTS, *NONE_SERVED} - {*CHAIN_BUILDS}}
    wrong = [f"{name}: {', '.join(sorted(folders ^ set(listed)))}" for name, listed in lists.items() if folders ^ set(listed)]
    if wrong:
        raise SystemExit("Fixtures that are only in the folders or only in a list:\n" + "\n".join(wrong))


def check_workflow():
    """GitHub runs every check once."""
    listed = " ".join(re.findall(r"(?m)^ {10}- ([a-z_ ]+)$", Path(WORKFLOW).read_text(encoding="utf-8"))).split()
    if sorted(listed) != sorted([STATIC, *CHECKS]):
        raise SystemExit(f"{WORKFLOW} does not run every check once: {sorted(set(listed) ^ {STATIC, *CHECKS}) or sorted(listed)}")


# What plants the mistakes of a script in a copy of the source, before cargo builds it
PLANTS = {
    "mutate_ailment": lambda: mutate_ailment.build(mutate_ailment.AILMENTS),
    "mutate_dot": lambda: mutate_ailment.build(mutate_dot.DOTS),
    "mutate_buffs": mutate_buffs.run,
    "mutate_defence": lambda: mutate_defence.plant(()),
    "mutate_offence": mutate_offence.plant,
    "mutate_start": mutate_start.run,
    "mutate_trigger": mutate_trigger.plant,
    "order_offence": offence_order.build,
    "order_offence --late": lambda: offence_order.build(late=True),
}


def check_patterns():
    """Every planted mistake still has its place in the source. Ends each script where it would build."""
    class Planted(Exception):
        pass

    wrong = []
    with mock.patch("subprocess.run", side_effect=Planted), contextlib.redirect_stdout(io.StringIO()):
        for name, plant in PLANTS.items():
            try:
                plant()
                wrong.append(f"{name}: no build")
            except Planted:
                pass
            except (Exception, SystemExit) as error:
                wrong.append(f"{name}: {error!r}")
    if wrong:
        raise SystemExit("Planted mistakes without their place in the source:\n" + "\n".join(wrong))


def check_totals():
    """The recorded totals of every build that the chain ranks, which an upstream change can move."""
    run = run_script(f"ranking {' '.join(CHAIN_COUNTS)} --modes chain --jobs {os.cpu_count()}", "totals of every build")
    if run.returncode:
        raise SystemExit("Failed: ranking\n" + run.stdout[-4000:])
    lines = dict(re.findall(r"^== (\S+) chain .*\n(.*)$", run.stdout, re.M))
    wrong = []
    for name, old in CHAIN_COUNTS.items():
        new = chain_line("chain", lines.get(name, ""), CHAIN_OFFENCE_OFF.get(name))
        if new is None:
            wrong.append(f"{name}: {lines.get(name, 'no result')}")
        elif new != old:
            wrong.append(f'    "{name}": {new},  # {new[0] - old[0]:+} ranked, {new[0] - new[1] - old[0] + old[1]:+} refused')
    if wrong:
        raise SystemExit("Not as in ranking.CHAIN_COUNTS:\n" + "\n".join(wrong))


def cargo(command, *args):
    subprocess.run(["cargo", command, "--manifest-path", "native/Cargo.toml", *args], env=build_env(), check=True)


def check_static(point):
    """Whatever needs no calculation of a build"""
    check_workflow()
    check_fixture_lists()
    check_patterns()
    check_official(point)
    if os.getenv("GITHUB_ACTIONS"):
        check_pin()
    cargo("fmt", "--check")
    cargo("test", *RELEASE, "--lib", "--quiet")
    print("Static checks passed", flush=True)


def changed_files(point):
    """What differs from the commit that the branch left dev at, without files that no check reads"""
    names = {*input_files("diff", "--name-only", "--no-renames", "-z", point), *input_files("ls-files", "-oz", "--exclude-standard")}
    return sorted(name.decode("utf-8") for name in names)


def affected(files):
    """The checks of AREAS for these files. A file that needs every check leaves them to GitHub."""
    checks = set()
    for name in files:
        fits = [(match, names) for match, names in ((re.fullmatch(files, name), names) for files, names in AREAS) if match]
        if not fits:
            print(f"{name}: needs every check. GitHub runs them all for the pull request", flush=True)
            continue
        own = {match.expand(check) for match, names in fits for check in names}
        if own - CHECKS.keys():
            raise SystemExit(f"AREAS names unknown checks: {sorted(own)}")
        print(f"{name}: {', '.join(sorted(own)) or 'only the quick check'}", flush=True)
        checks |= own
    return checks


def build():
    cargo("build", *RELEASE, "--lib", "--examples")
    # Cargo can reuse an old include_str! after a copy of the sources that keeps their times
    if b"--[[pob_power]]" + Path("native/src/worker.lua").read_bytes() + b"\0" not in DLL.read_bytes():
        raise SystemExit("The DLL holds an old worker.lua. Run cargo clean --manifest-path native/Cargo.toml --release -p pob_power")


def run_checks(names, inputs):
    """Run checks side by side, each with every slot it can get, and judge each as soon as it ends. A failure stops no other.
    inputs: file_digests() from before the build"""
    dll, failed = dll_hash(), []
    for folder in (KNOWN, LOGS):
        folder.mkdir(parents=True, exist_ok=True)
    for path in KNOWN.iterdir():
        if time.time() - path.stat().st_mtime > 7 * 86400:
            path.unlink()
    with tempfile.TemporaryDirectory() as locks, ThreadPoolExecutor(SIDE_BY_SIDE) as pool:
        os.environ[slots.ENV] = f"{locks}|{max(LEAST_SLOTS, os.cpu_count())}"
        os.environ[slots.REUSE] = str(KNOWN.resolve())
        try:
            runs = {pool.submit(run_script, script): name for name, (script, _) in CHECKS.items() if name in names}
            for ended in as_completed(runs):
                name, output = runs[ended], ""
                try:
                    run = ended.result()
                    output = run.stdout
                    (LOGS / (name + ".log")).write_text(output, encoding="utf-8", newline="\n")
                    if run.returncode:
                        raise SystemExit(f"exit {run.returncode}")
                    CHECKS[name][1](output)
                except (Exception, SystemExit) as error:
                    print(f"{name} FAILED: {error}\n{output[-4000:]}", flush=True)
                    failed.append(name)
        except BaseException:
            pool.shutdown(wait=False, cancel_futures=True)
            raise
        finally:
            del os.environ[slots.ENV], os.environ[slots.REUSE]
            if Path(locks, "times").exists():
                shutil.copyfile(Path(locks, "times"), LOGS / "times.txt")
    if KNOWN_BY & {*failed}:
        # In case one of the kept results was wrong
        shutil.rmtree(KNOWN)
    if failed:
        raise SystemExit(f"Failed: {', '.join(failed)}. The outputs are in {LOGS.as_posix()}")
    changed = changes(inputs)
    if changed or dll != dll_hash():
        raise SystemExit("Source or DLL changed during the checks\n" + "\n".join(changed))
    print(f"Passed: {', '.join(name for name in CHECKS if name in names)}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="*", metavar="NAME", help=", ".join((STATIC, *CHECKS)))
    parser.add_argument("--quick", action="store_true", help=f"{STATIC}, the build and how many nodes and paths of each build Rust ranks")
    parser.add_argument("--changed", action="store_true", help="--quick and the checks of the changed files")
    parser.add_argument("--base", default="origin/dev", help="What the branch goes into")
    args = parser.parse_args()
    if args.quick + args.changed + bool(args.names) > 1 or set(args.names) - {STATIC, *CHECKS}:
        parser.error("Use --quick, --changed or names of checks")
    point = git("merge-base", commit(args.base), "HEAD").decode().strip()
    if os.getenv("GITHUB_EVENT_NAME") == "pull_request" and not changed_files(point):
        print("No check reads what this pull request changes", flush=True)
        return
    names, inputs = set(args.names) or {STATIC, *CHECKS}, file_digests()
    if args.quick or args.changed:
        names = {STATIC}
        if args.changed:
            names |= affected(changed_files(point))
    if STATIC in names:
        check_static(point)
    names -= {STATIC}
    if names or args.quick or args.changed:
        build()
    if args.quick or args.changed:
        check_totals()
        print("Quick check passed", flush=True)
    if names:
        run_checks(names, inputs)


if __name__ == "__main__":
    main()
