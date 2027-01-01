"""Static list of the raw modifier store reads that run before calcs.defence.

Run from the root. Writes src/Modules/NativeRawReads.lua; with --check, exits
1 if that file differs from what the source gives now (a listed line moved or
changed, or a raw read was added or removed).

Every `.mods`, `.conditions` and `.multipliers` access in the scope files is
listed with its file, line and text:
* `.mods` lines take their class from shadow_boundary.PINNED, which reviews
  every such line: "raw" reads before the boundary join the read set,
  "proxied" reads are logged by the adapter proxy, the rest are writes, other
  tables or code after the boundary. A `.mods` line PINNED lacks fails.
* A raw read's names come from the source: a string literal, a field name,
  or a loop variable over a local table of string literals in the same file.
  Any other name is listed as dynamic and keeps a capture without the hook
  from serving (NativeBoundary).
* `.conditions` and `.multipliers` reads are listed as state. They read no
  bucket: those tables are written by code whose own reads are logged, and
  the boundary compares them in full.
"""
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from shadow_boundary import PINNED  # noqa: E402

OUT = Path("src/Modules/NativeRawReads.lua")
# Abbreviations of NativeBoundary.lua (the hook's site names)
ABBR = {"CalcSetup.lua": "CS", "CalcPerform.lua": "CP", "CalcActiveSkill.lua": "CA", "CalcDefence.lua": "CD",
        "PassiveSpec.lua": "PS", "ItemsTab.lua": "IT", "Calcs.lua": "CC", "NativeDefence.lua": "ND",
        "NativeModifiers.lua": "NM", "NativeOffence.lua": "NO"}
STATE_FILES = list(PINNED) + ["src/Classes/ModStore.lua"]
MODS = re.compile(r"\.mods(?![\w])")
STATE = re.compile(r"\.(conditions|multipliers)(?![\w])")


def site(file, number):
    name = Path(file).name
    return ABBR.get(name, name) + str(number)


def literal_tables(lines):
    """File-level locals bound once to a table of string literals: name ->
    list of strings. A name declared or assigned anywhere else in the file
    is left out (its value cannot be told without scopes)."""
    tables, seen = {}, {}
    for line in lines:
        for m in re.finditer(r'(?:\blocal\s+|^\s*)([A-Za-z_]\w*)\s*=(?!=)', line):
            seen[m.group(1)] = seen.get(m.group(1), 0) + 1
        m = re.match(r'local\s+([A-Za-z_]\w*)\s*=\s*\{(.*)\}\s*$', line)
        if m:
            items = [i.strip() for i in m.group(2).split(",") if i.strip()]
            if items and all(re.fullmatch(r'"[^"]*"', i) for i in items):
                tables[m.group(1)] = [i[1:-1] for i in items]
    return {k: v for k, v in tables.items() if seen.get(k) == 1}


def loop_names(lines, index, ident, tables):
    """Names a loop variable takes, if it loops over a literal table."""
    for back in range(index, max(index - 6, -1), -1):
        m = re.search(r"for\s+[\w_]+\s*,\s*" + re.escape(ident) + r"\s+in\s+ipairs\(([A-Za-z_]\w*)\)", lines[back])
        if m:
            return tables.get(m.group(1))
    return None


def accesses(text, pattern):
    for m in pattern.finditer(text):
        rest = text[m.end():]
        lit = re.match(r'\["([^"]*)"\]', rest) or re.match(r"\['([^']*)'\]", rest) or re.match(r"\.([A-Za-z_]\w*)", rest)
        ident = re.match(r"\[([A-Za-z_]\w*)\]", rest)
        call = re.match(r"\s*\(", rest)
        write = re.match(r'(\[[^\]]*\]|\.[A-Za-z_]\w*)\s*=(?!=)', rest)
        yield (m.group(1) if pattern is STATE else "mods"), lit and lit.group(1), ident and ident.group(1), bool(call), bool(write)


def generate():
    entries, errors = [], []
    for file in sorted(set(STATE_FILES)):
        lines = Path(file).read_text(encoding="utf-8").splitlines()
        tables = literal_tables(lines)
        allowed = PINNED.get(file, {})
        for index, text in enumerate(lines):
            trimmed = text.strip()
            if trimmed.startswith("--"):
                continue
            number = index + 1
            if file in PINNED and MODS.search(text):
                why = allowed.get(trimmed)
                if why is None:
                    errors.append(f"{file}:{number}: unreviewed `.mods` line: {trimmed}")
                    continue
                kind = "raw" if why.startswith("raw") else "proxied" if why == "proxied" else "none"
                names, dynamic = [], []
                for _, lit, ident, call, _ in accesses(text, MODS):
                    if call:
                        continue
                    if lit:
                        names.append(lit)
                    elif ident:
                        resolved = loop_names(lines, index, ident, tables)
                        if resolved:
                            names.extend(resolved)
                        else:
                            dynamic.append(ident)
                entries.append({"site": site(file, number), "file": file, "line": number, "text": trimmed,
                                "class": kind, "why": why, "names": names, "dynamic": dynamic})
            if STATE.search(text):
                names, dynamic, reads = [], [], 0
                for table, lit, ident, call, write in accesses(text, STATE):
                    if write or call:
                        continue
                    reads += 1
                    if lit:
                        names.append(table + ":" + lit)
                    elif ident:
                        dynamic.append(table + ":" + ident)
                    else:
                        dynamic.append(table + ":(whole table)")
                if reads:
                    entries.append({"site": site(file, number), "file": file, "line": number, "text": trimmed,
                                    "class": "state", "why": "condition or multiplier table", "names": names,
                                    "dynamic": dynamic})
    return entries, errors


def lua_string(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def render(entries):
    out = ["-- Generated by native/audit/raw_reads.py from the source. Do not edit;",
           "-- rerun it. Raw modifier store reads in the files calcs.initEnv and",
           "-- calcs.perform run before calcs.defence, with file, line and text.",
           "return {"]
    for e in entries:
        names = ", ".join(lua_string(n) for n in e["names"])
        dynamic = ", ".join(lua_string(n) for n in e["dynamic"])
        out.append(f'\t{{ site = {lua_string(e["site"])}, file = {lua_string(e["file"])}, line = {e["line"]}, '
                   f'class = {lua_string(e["class"])}, text = {lua_string(e["text"])}, '
                   f'names = {{ {names} }}, dynamic = {{ {dynamic} }} }},')
    out.append("}")
    return "\n".join(out) + "\n"


def raw_names():
    """Distinct names of the raw entries, from the source."""
    entries, errors = generate()
    return None if errors else sorted({n for e in entries if e["class"] == "raw" for n in e["names"]})


def raw_pairs():
    """Distinct raw site and name pairs, from the source."""
    entries, errors = generate()
    return None if errors else sorted({(e["site"], n) for e in entries if e["class"] == "raw" for n in e["names"]})


def stale():
    """Problems that make the committed list unusable: unreviewed lines or a
    list that differs from the source."""
    entries, errors = generate()
    if not errors and (OUT.read_text(encoding="utf-8") if OUT.exists() else "") != render(entries):
        errors.append(f"{OUT} is stale: rerun native/audit/raw_reads.py")
    return errors


def main():
    entries, errors = generate()
    for error in errors:
        print(error)
    if errors:
        return 1
    text = render(entries)
    if "--check" in sys.argv:
        current = OUT.read_text(encoding="utf-8") if OUT.exists() else ""
        if current != text:
            print(f"{OUT} is stale: rerun native/audit/raw_reads.py")
            return 1
        return 0
    OUT.write_text(text, encoding="utf-8", newline="\n")
    raw = [e for e in entries if e["class"] == "raw"]
    print(f"{len(entries)} entries, {len(raw)} raw: " + ", ".join(
        f'{e["site"]}={"+".join(e["names"]) or "-"}{" dynamic:" + "+".join(e["dynamic"]) if e["dynamic"] else ""}' for e in raw))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
