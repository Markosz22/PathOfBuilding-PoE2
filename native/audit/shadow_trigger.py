"""Compare live pinned CalcTriggers with trigger_rates. Run from the repository root."""
import os
from pathlib import Path
import re
import subprocess

import runtime

# Every non-comment line through hasTriggerConfig must run, except these.
# Display only. The audited actors need no breakdown tables.
DISPLAY = [(94, 96), (248, 263), (412, 417), (483, 485), (531, 536), (545, 550),
           (567, 629), (825, 873), (876, 889), (916, 918), (924, 926), (931, 937),
           (942, 946), (949, 963), (972, 975), (978, 982), (1108, 1120)]
# LuaJIT folds literal table fields into the template and attributes the
# closure creation to its end. Each effect is exercised by name.
TEMPLATE = {1073, 1074, 1075, 1131, 1133}


def pin():
    path = Path("src/Modules/CalcTriggers.lua")
    sha = Path("native/upstream.sha").read_text().strip()
    original = subprocess.check_output(["git", "show", f"{sha}:{path.as_posix()}"])
    if path.read_bytes().replace(b"\r\n", b"\n") != original:
        raise SystemExit("CalcTriggers differs from the pin")
    return original.decode().splitlines()


def coverage(lines, reached):
    missing = []
    for i, line in enumerate(lines[:1189], 1):
        text = line.strip()
        if i in reached or not text or text.startswith("--"):
            continue
        # The line hook has no independent event for syntax delimiters
        # or a local function declaration. Check the body in its own right.
        if text in ("end", "else", "}", "},", "end,", "end },") or text.startswith("local function "):
            continue
        if i in TEMPLATE or any(a <= i <= b for a, b in DISPLAY):
            continue
        missing.append(f"{i} {text}")
    if missing:
        raise SystemExit("Unexercised CalcTriggers lines\n" + "\n".join(missing))


def run(dll=None, cases=(), generated=0):
    lines = pin()
    os.environ.update(POB_SNAPSHOT_SHADOW="1", POB_SHADOW_LUA_CALCS="1")
    for key in ("POB_TRIGGER_DLL", "POB_TRIGGER_MUTATIONS", "POB_TRIGGER_GENERATED"):
        os.environ.pop(key, None)
    if dll:
        os.environ["POB_TRIGGER_GENERATED"] = str(generated)
        os.environ["POB_TRIGGER_DLL"] = str(dll.resolve())
        os.environ["POB_TRIGGER_MUTATIONS"] = "".join(f"{i}={label};" for i, label in enumerate(cases, 1))
    files = [p.as_posix() for folder in ("fixtures", "shadow-fixtures")
             for p in sorted(Path("native/audit", folder).glob("*.xml"))]
    report, summary, hits, missed = runtime.run("shadow_trigger.lua", "|".join(files)).splitlines()
    print(report)
    print(summary)
    reached = set(map(int, hits.split(",")))
    coverage(lines, reached)
    print(f"{len(reached)} distinct Lua lines reached")
    counts = dict(re.findall(r"(\w+) (\d+)", summary))
    served = dict(re.findall(r"(\w+)=(\d+)", report))
    if (len(files) < 47 or int(served.get("CastOnCrit", 0)) < 5
            or int(served.get("PlagueBearer", 0)) < 9
            or int(counts["pure"]) < 31 or int(counts["compared"]) < 9065
            or int(counts["multi"]) < 4739 or int(counts["declined"]) != 0
            or int(counts["real"]) != 3888
            or int(counts["faults"]) < 12 or int(counts["refused"]) != 8
            or int(counts["mutants"]) != len(cases)):
        raise SystemExit("Unexpected trigger comparison counts")
    if not dll:
        print("Triggers validated")
    return [int(i) for i in missed.split(",") if i]


if __name__ == "__main__":
    run()
