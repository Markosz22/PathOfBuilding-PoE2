"""Audit CalcPerform's buff range against the live pinned Lua."""
from pathlib import Path
import os
import subprocess

import runtime


def pin():
    sha = Path("native/upstream.sha").read_text().strip()
    def original(file):
        return subprocess.check_output(["git", "show", f"{sha}:src/{file}.lua"]).decode()

    if Path("src/Modules/ModTools.lua").read_text(encoding="utf-8") != original("Modules/ModTools"):
        raise SystemExit("ModTools differs from the pin")
    perform = original("Modules/CalcPerform")
    store = original("Classes/ModStore")
    start = store.index("function ModStoreClass:ScaleAddMod(")
    end = store.index("--- Creates a new mod", start)
    paths = sorted(Path("native/audit").glob("*fixtures/*.xml"))
    assert len(paths) == 48
    return "\x1e".join((perform, store[start:end], "|".join(p.as_posix() for p in paths)))


# No line events for declarations, constant fields folded into table
# constructors, and closing tokens. All other exclusions have an owner
# or an explicit refusal. Numbers refer to upstream.sha, not the checkout.
EXCLUDED = {
    "declarations": (42, 66, 71, 82, 87, 121, 734),
    "constant fields": (109, 2304, 2775, 3295),
    "minion": ((72, 79), (2430, 2439), (2526, 2553), (2602, 2612),
               (2810, 2813), (2893, 3103), 3434, (3438, 3439), 3465, (3493, 3495),
               (3116, 3121), (3137, 3141), (3157, 3161), (3205, 3211), (3523, 3525)),
    "Spectre": (2318, 2319, (2324, 2357)),
    "cached": ((2371, 2375), (2378, 2381), (2389, 2391)),
    "export": ((2442, 2454), (2556, 2561), 2622, 2799),
    "Link requires minion or export": ((2820, 2861),),
    "breakdown": ((2494, 2498),),
    "ExtraCurse": ((3246, 3280),),
}


def coverage(source, cp, ms):
    missing = []
    for label, values, ranges, lines, skips in [
        ("CP", cp, [(42, 131), (734, 764), (2253, 3226), (3241, 3535)],
         source.split("\n"), EXCLUDED),
        ("ModStore", ms, [(82, 119), (127, 135)], [""] * 81 + source.split("\x1e")[1].split("\n"),
         {"declarations": (82, 127)}),
    ]:
        hits = set(map(int, values.split(",")))
        excluded = set()
        for parts in skips.values():
            for part in parts:
                if isinstance(part, int):
                    excluded.add(part)
                else:
                    excluded.update(range(part[0], part[1] + 1))
        required = 0
        for first, last in ranges:
            for i in range(first, last + 1):
                line = lines[i - 1].strip()
                if not line or line.startswith("--") or line in {"end", "else", "}", "})"} or i in excluded:
                    continue
                required += 1
                if i not in hits:
                    missing.append(f"{label} {i} {line}")
        print(f"{label} {required} required source lines")
    if missing:
        raise SystemExit("uncovered:\n" + "\n".join(missing))


def run():
    os.environ.update(POB_SNAPSHOT_SHADOW="1", POB_SHADOW_LUA_CALCS="1")
    source = pin()
    summary, cp, ms = runtime.run("shadow_buffs.lua", source).rsplit("\n", 2)
    print(summary)
    coverage(source, cp, ms)
    return summary


if __name__ == "__main__":
    run()
