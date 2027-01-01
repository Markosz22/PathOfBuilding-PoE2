"""Compare calcs.perform without its buffs in Rust with the live Lua of the pin."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import os
import re
import subprocess
import sys

import runtime
import slots

FIXTURES = 48


def pin():
    sha = Path("native/upstream.sha").read_text().strip()

    def original(file):
        return subprocess.check_output(["git", "show", f"{sha}:src/{file}.lua"]).decode()

    if Path("src/Modules/ModTools.lua").read_text(encoding="utf-8") != original("Modules/ModTools"):
        raise SystemExit("ModTools differs from the pin")
    store = original("Classes/ModStore")
    start = store.index("function ModStoreClass:ScaleAddMod(")
    end = store.index("--- Creates a new mod", start)
    paths = sorted(Path("native/audit").glob("*fixtures/*.xml"))
    if len(paths) != FIXTURES:
        raise SystemExit(f"{len(paths)} fixtures instead of {FIXTURES}")
    return "\x1e".join((original("Modules/CalcPerform"), store[start:end], "|".join(p.as_posix() for p in paths)))


# Statements that no made state runs, with the reason. Lua has no line event for
# a declaration, for a label and for the inner lines of some expressions.
EXCLUDED = {
    "minions that are refused": [(3555, 3556), (3690, 3710), (3731, 3732), 3739, (1462, 1464), 1496, (1603, 1627), 1696, (1907, 1910), (1931, 1934),
                            1990, (2005, 2019), (2126, 2142)],
    "only a tooltip calls it": [(2146, 2148)],
    "text of a breakdown": [(316, 341)],
    "a magic Silver Flask is refused with the others": [847],
    "no line event": [838, (3566, 3567), (3591, 3592), 1756, 2151, 2177, 2205],
}
# This range never rounds to nearest.
EXCLUDED_STORE = {"roundToNearest is nil": [112]}
RANGES = [(42, 64), (271, 344), (347, 358), (361, 732), (766, 1252), (1429, 2251), (3538, 3757)]
RANGES_STORE = [(82, 119), (127, 135)]


def missing(lines, hits, ranges, excluded):
    """The statements in these ranges that neither ran nor have a reason, and wrong reasons."""
    hits = set(map(int, hits.split(",")))
    known = set()
    for entry in (entry for reason in excluded.values() for entry in reason):
        first, last = entry if isinstance(entry, tuple) else (entry, entry)
        known.update(range(first, last + 1))
    wrong, count = [f"{number} runs, but has a reason not to" for number in sorted(known & hits)], 0
    for number in (number for first, last in ranges for number in range(first, last + 1)):
        line = lines[number - 1].strip()
        if not line or line.startswith("--") or line in {"end", "else", "}", "})"} or re.match(r"(local )?function ", line):
            continue
        count += 1
        if number not in hits and number not in known:
            wrong.append(f"{number} {line}")
    print(f"{count} statements, {len(known)} lines with a reason")
    return wrong


def coverage(source, perform, scale):
    lines, store = source.split("\x1e")[:2]
    wrong = missing(lines.split("\n"), perform, RANGES, EXCLUDED)
    wrong += missing([""] * 81 + store.split("\n"), scale, RANGES_STORE, EXCLUDED_STORE)
    if wrong:
        raise SystemExit("not as expected:\n" + "\n".join(wrong))


# What the parts have to report, so that a lost state or a new refusal shows
EXPECTED = [
    ["named 695 refused 28 raised 1 planted 11 random 600 refused 11 closed 1279 raised 1 fixtures 12 calls 161 later 483"],
    ["Minion refused Unsupported(\"start with env.minion\") x36", "MinionDamage refused Unsupported(\"start with env.minion\") x56",
     "named 0 refused 0 raised 0 planted 0 random 0 refused 0 closed 0 raised 0 fixtures 36 calls 487 later 1461"],
]
PARTS = 2


def part(number):
    """The first part runs a quarter of the fixtures and the made states. With planted
    mistakes both parts run these states, each with every second mistake, and no fixture."""
    source, store, paths = pin().split("\x1e")
    paths = paths.split("|")
    paths = "|".join(path for at, path in enumerate(paths) if (at % 4 > 0) == number)
    if "POB_START_MUTATIONS" in os.environ:
        paths, number = "", f"faults{number}"
    made = {0: "made", 1: ""}.get(number, number)
    return runtime.run("shadow_start.lua", "\x1e".join((source, store, paths, made)))


def survivors(env):
    """The numbers of the mistakes that no state shows, and whether a state reached them"""
    out = []
    for output in outputs(env):
        listed = re.search(r"^survivors (.*)$", output, re.M)[1]
        out += [(abs(int(number)), int(number) > 0) for number in listed.split(",") if number != "none"]
    return sorted(out)


def outputs(env):
    env = dict(env, POB_SNAPSHOT_SHADOW="1", POB_SHADOW_LUA_CALCS="1")
    with ThreadPoolExecutor(PARTS) as pool:
        parts = list(pool.map(lambda i: slots.run([sys.executable, "-B", __file__, str(i)], env=env, stdout=subprocess.PIPE, text=True,
                                                  encoding="utf-8", creationflags=subprocess.IDLE_PRIORITY_CLASS), range(PARTS)))
    texts = [part.stdout for part in parts]
    if any(part.returncode for part in parts):
        raise SystemExit("a part failed")
    return texts


def run():
    pin()
    texts = outputs(os.environ)
    for output, expected in zip(texts, EXPECTED):
        print(output.removesuffix("\n").rsplit("\n", 2)[0])
        if output.split("\n")[:len(expected)] != expected:
            raise SystemExit("expected:\n" + "\n".join(expected))
    coverage(pin(), *texts[0].removesuffix("\n").rsplit("\n", 2)[1:])


if __name__ == "__main__":
    if len(sys.argv) > 1:
        print(part(int(sys.argv[1])))
    else:
        run()
