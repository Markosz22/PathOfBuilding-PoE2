"""Compares native/src/calc/tools.rs with Common.lua and LuaJIT, interpreted and compiled. Run from
the root after a release build. Exit 1 on any difference, and on a power in the Calc modules that
EXPONENTS lacks: compare it in calc_math.lua and list it in tools.rs first."""
from pathlib import Path
import re
import sys

import runtime

# Every exponent in the Calc modules, with how often it occurs. Strings read as S.
EXPONENTS = {
    "CalcDefence": {"2": 2, "PvpNonElemental1": 1, "PvpElemental1": 1},
    "CalcOffence": {"2": 4, "0.4": 1, "2.5": 1, "PvpNonElemental1": 1, "PvpElemental1": 1, "hitRate": 1,
                    "m_max(activeInstances, 1)": 1, "rerolls": 1, "m_max(globalOutput[ailment .. S], 1)": 1,
                    "precision": 2},
    "CalcPerform": {"ailmentData[ailment].precision": 2},
    "CalcTools": {"0.9": 1, "(actorLevel - 1)": 1},
}
DATA = {"PvpElemental1": "0.55", "PvpNonElemental1": "0.57"}
LITERAL = r"""--\[(=*)\[.*?\]\1\]|--[^\n]*|\[(=*)\[.*?\]\2\]|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'"""


def operand(text, at, ends=" ,*/+-\n"):
    """The expression from `at` to the bracket or the character in `ends` that ends it."""
    depth = 0
    for end in range(at, len(text)):
        if text[end] in "([":
            depth += 1
        elif text[end] in ")]":
            if depth == 0:
                break
            depth -= 1
        elif depth == 0 and text[end] in ends and text[at:end].strip():
            break
    return text[at:end].strip()


def exponents():
    found = {}
    for path in sorted(Path("src/Modules").glob("Calc*.lua")):
        text = re.sub(LITERAL, "S", path.read_text(encoding="utf-8"), flags=re.S)
        starts = [match.end() for match in re.finditer(r"\^", text)]
        for call in re.finditer(r"\b(?:m_pow|math\.pow)\(", text):
            starts.append(call.end() + len(operand(text, call.end(), ",")) + 1)
        counts = found.setdefault(path.stem, {})
        for at in starts:
            name = operand(text, at)
            counts[name] = counts.get(name, 0) + 1
    return {stem: counts for stem, counts in found.items() if counts}


def main():
    found, failed = exponents(), False
    for stem in sorted(found.keys() | EXPONENTS.keys()):
        if found.get(stem) != EXPONENTS.get(stem):
            print(f"{stem}: powers are {found.get(stem)}, listed {EXPONENTS.get(stem)}")
            failed = True
    data = Path("src/Modules/Data.lua").read_text(encoding="utf-8")
    for name, value in DATA.items():
        if re.findall(rf"\b{name} = ([\d.]+)", data) != [value]:
            print(f"data.misc.{name} is no longer {value}")
            failed = True
    out = runtime.run("calc_math.lua", sys.argv[1] if len(sys.argv) > 1 else "1000000")
    print(out)
    if failed or out.endswith("failed"):
        raise SystemExit("Native math differs from Lua")
    print("Native math validated")


if __name__ == "__main__":
    main()
