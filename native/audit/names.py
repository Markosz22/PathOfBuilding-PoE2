"""Modifier names that the calculation code reads, generated from the pinned source. Run from the root.

  python -B native/audit/names.py            write native/audit/names.json for the pin in sections.json
  python -B native/audit/names.py --check    fail unless names.json is exactly what the pin generates
  python -B native/audit/names.py --validate run names_probe.lua on every fixture in an isolated copy of the pin
                                             and fail unless names.json covers every logged read and no name
                                             read after the boundary by code without Rust is called ported or
                                             unread, for the recorded Rust symbols and for simulated ones

A read is a query call (Sum, More, Flag, ... on any store, calcLib.val, mod and mods, breakdown.simple, mod
and slot) in any Lua file under src except the stores themselves. Each read has its file, lines, innermost
function, section and phase. A name argument is a literal, a pattern such as {damageType}Min, or unresolved.
Every unresolved read needs a reviewed entry in unresolved.json that bounds its names, or says "*" when they
cannot be bounded. Never edit names.json by hand.

Phase. Only calcs.initEnv, calcs.perform up to the boundary line, and functions reachable from them and from
no code after the boundary are "before". Reachability is a static call graph by name over the calculation
modules: any identifier equal to a function's last name component is an edge, so a collision only adds
edges. A function that is anonymous, stored in a table key, referenced as a value, or exported and named
outside the calculation modules counts as reachable from after the boundary. Calls to calcs.initEnv and
calcs.perform start a new calculation and are not followed. Reads in any other file are "after".
"""
import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from pathlib import Path
import re
import sys
import tempfile
import time

import drift
import slots

NAMES = Path("native/audit/names.json")
UNRESOLVED = Path("native/audit/unresolved.json")
CALC = ["src/Modules/" + name + ".lua" for name in
        ("CalcActiveSkill", "CalcBreakdown", "CalcDefence", "CalcOffence", "CalcPerform", "CalcSetup", "CalcTools",
         "CalcTriggers", "Calcs")]
STORES = {"src/Classes/ModStore.lua", "src/Classes/ModDB.lua", "src/Classes/ModList.lua"}
# Position of the first name argument after self, and a prefix the store adds.
METHODS = {"Sum": 3, "SumPositiveValues": 3, "SumNegativeValues": 3, "Tabulate": 3, "HasMod": 3, "Combine": 3,
           "More": 2, "Flag": 2, "Override": 2, "List": 2, "Max": 2, "GetCondition": (1, "Condition:"),
           "GetMultiplier": (1, "Multiplier:")}
# Evaluating one modifier outside the stores reads the conditions and multipliers its tags name, and no other
# modifier name. Each call gives one pattern per prefix.
EVALUATE = {"EvalMod": (1, ("Condition:", "Multiplier:"))}
# Wrappers pass name arguments through: (first, last) name argument. Their callers are scanned instead,
# and names_probe.lua reports the caller's line.
LIBRARY = {"calcLib.val": (2, 2), "calcLib.mod": (3, None), "calcLib.mods": (3, None),
           "breakdown.simple": (4, None), "breakdown.mod": (3, None), "breakdown.slot": (6, None)}
WRAPPERS = {("src/Modules/CalcTools.lua", "calcLib.mod"), ("src/Modules/CalcTools.lua", "calcLib.mods"),
            ("src/Modules/CalcTools.lua", "calcLib.val"),
            ("src/Modules/CalcBreakdown.lua", "<callback>/breakdown.simple"),
            ("src/Modules/CalcBreakdown.lua", "<callback>/breakdown.mod"),
            ("src/Modules/CalcBreakdown.lua", "<callback>/breakdown.slot")}
# Files that only draw or format results. Their reads have phase "ui" and never feed the calculation:
# generate() fails if a calculation module names a function of theirs that reads, and --validate fails if
# one reads during calcs.initEnv or calcs.perform before the boundary.
UI = {"src/Classes/CalcBreakdownControl.lua", "src/Classes/CalcSectionControl.lua",
      "src/Classes/CompareCalcsHelpers.lua", "src/Classes/ConfigTab.lua", "src/Classes/PassiveTreeView.lua",
      "src/Modules/CalcFormat.lua"}
BOUNDARY = ("src/Modules/CalcPerform.lua", "\tcalcs.defence(env, env.player)")
ENTRIES = {("src/Modules/CalcSetup.lua", "calcs.initEnv"), ("src/Modules/CalcPerform.lua", "calcs.perform")}
CALL = re.compile(r"(?::\s*(" + "|".join([*METHODS, *EVALUATE]) + r")|\b(calcLib|breakdown)\s*\.\s*(\w+))\s*\(")
TABLES = re.compile(r"\.\s*mods\s*[\[.]|\bpairs\s*\(\s*[\w.]*\.mods\s*\)")
KEYWORDS = set("and break do else elseif end false for function goto if in local nil not or repeat return then "
               "true until while self".split())
COVERAGE = {
    "reads": "Query calls written in Lua outside the stores, as listed in reads, with unresolved names bounded "
             "by unresolved.json.",
    "not listed": [
        "Tags evaluated inside ModStore (Condition, Multiplier, PerStat and others) and reads the store makes "
        "for its own methods, such as GetCondition and GetMultiplier.",
        "Direct reads of the conditions and multipliers tables and cfg.overrideCond.",
        "Direct reads of the mods tables, listed in table_reads.",
    ],
    "classify": "Condition: and Multiplier: names are always unknown. A name read through a mods table only is "
                "not seen.",
}


def mask(text):
    """Blank comments and string contents, keeping offsets and newlines."""
    out, i, n = list(text), 0, len(text)
    def blank(a, b, keep):
        for k in range(a, b):
            if out[k] != "\n" and not (keep and k in keep):
                out[k] = " " if keep is None else "_"
    while i < n:
        c = text[i]
        if text.startswith("--", i):
            m = re.match(r"--\[(=*)\[", text[i:i + 64])
            end = text.find("]" + m[1] + "]", i) + len(m[1]) + 2 if m else text.find("\n", i)
            end = n if end < (i + 2 if m else i) else end
            blank(i, end, None)
            i = end
        elif c == "[" and re.match(r"\[(=*)\[", text[i:i + 64]):
            m = re.match(r"\[(=*)\[", text[i:i + 64])
            end = text.find("]" + m[1] + "]", i) + len(m[1]) + 2
            blank(i + len(m[0]), end - len(m[0]), set())
            i = end
        elif c in "\"'":
            j = i + 1
            while j < n and text[j] != c and text[j] != "\n":
                j += 2 if text[j] == "\\" else 1
            blank(i + 1, j, set())
            i = j + 1
        else:
            i += 1
    return "".join(out)


def split_top(masked, start, end, sep):
    """Offsets of top-level pieces between start and end, split at sep outside brackets."""
    depth, pieces, last, i = 0, [], start, start
    while i < end:
        c = masked[i]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        elif depth == 0 and masked.startswith(sep, i) and not (sep == ".." and masked.startswith("...", i)):
            pieces.append((last, i))
            last = i + len(sep)
            i += len(sep)
            continue
        i += 1
    pieces.append((last, end))
    return pieces


def unquote(literal):
    body = literal[1:-1]
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m[1], m[1]), body)


def classify_arg(text, masked, a, b, prefix):
    """[(kind, name)] for one argument. A conditional (x and "A" or "B") gives one entry per alternative."""
    while a < b and text[a].isspace():
        a += 1
    while b > a and text[b - 1].isspace():
        b -= 1
    if masked[a:a + 1] == "(" and masked[b - 1:b] == ")":
        depth, k = 0, a
        while k < b:
            depth += {"(": 1, ")": -1}.get(masked[k], 0)
            if depth == 0:
                break
            k += 1
        if k == b - 1:
            return classify_arg(text, masked, a + 1, b - 1, prefix)
    alternatives = split_top(masked, a, b, " or ")
    if len(alternatives) > 1 or len(split_top(masked, a, b, " and ")) > 1:
        found = []
        for x, y in alternatives:
            x = split_top(masked, x, y, " and ")[-1][0]
            if text[x:y].strip() == "nil":
                continue
            found += classify_arg(text, masked, x, y, prefix)
        return found if found and all(kind != "unresolved" for kind, _ in found) else [("unresolved", None)]
    pieces, literal = [], False
    for x, y in split_top(masked, a, b, ".."):
        piece = text[x:y].strip()
        if re.fullmatch(r"\"(?:\\.|[^\"\\])*\"|'(?:\\.|[^'\\])*'", piece):
            pieces.append(unquote(piece).replace("{", "{{").replace("}", "}}"))
            literal = True
        else:
            pieces.append("{" + " ".join(piece.split()) + "}")
    if prefix:
        pieces.insert(0, prefix)
        literal = True
    if not literal or text[a:b].strip() == "...":
        return [("unresolved", None)]
    if all(not p.startswith("{") or p.startswith("{{") for p in pieces):
        return [("literal", "".join(pieces).replace("{{", "{").replace("}}", "}"))]
    return [("pattern", "".join(pieces))]


class Source:
    """One Lua file at the pin: text, masked text, function spans with parents, and sections."""

    def __init__(self, path, raw, sections, temp):
        self.path, self.raw = path, raw
        self.text = raw.decode("utf-8-sig")
        self.masked = mask(self.text)
        self.lines = self.text.splitlines()
        self.mlines = self.masked.splitlines()
        self.starts = [0]
        for line in self.text.split("\n"):
            self.starts.append(self.starts[-1] + len(line) + 1)
        self.nodes = []  # dict(name, start, end, digest, parent)
        stack = []
        for name, rows in drift.functions(path, raw, temp).items():
            for start, end, digest in rows:
                self.nodes.append(dict(name=name, start=start, end=end, digest=digest))
        self.nodes.sort(key=lambda n: (n["start"], -n["end"]))
        for index, node in enumerate(self.nodes):
            while stack and not (self.nodes[stack[-1]]["start"] <= node["start"]
                                 and node["end"] <= self.nodes[stack[-1]]["end"]):
                stack.pop()
            node["parent"] = stack[-1] if stack else None
            stack.append(index)
        self.inner = [None] * (len(self.lines) + 2)
        for index, node in enumerate(self.nodes):
            for line in range(node["start"], min(node["end"], len(self.lines)) + 1):
                self.inner[line] = index
        entries = [entry for entry in sections["sections"] if entry["file"] == path]
        self.sections = drift.locate_sections(path, self.lines, entries) if entries else {}

    def line_of(self, offset):
        lo, hi = 0, len(self.starts) - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if self.starts[mid] <= offset:
                lo = mid
            else:
                hi = mid - 1
        return lo + 1

    def node_at(self, line):
        return self.inner[line] if 0 < line < len(self.inner) else None

    def function_at(self, line):
        index = self.node_at(line)
        return "<main>" if index is None else self.nodes[index]["name"]

    def section_at(self, line):
        return next((name for name, (s, e, _) in self.sections.items() if s <= line <= e), None)

    def own_lines(self, index):
        """Lines whose code belongs to a node: its innermost lines and the first and last lines of its children."""
        if not hasattr(self, "_own"):
            self._own = defaultdict(set)
            for line in range(1, len(self.lines) + 1):
                self._own[self.inner[line]].add(line)
            for child in self.nodes:
                self._own[child["parent"]].update((child["start"], child["end"]))
        return sorted(self._own[index])


def short(name):
    """Last component of a function name, or None when the function has no name to call it by."""
    last = name.rsplit("/", 1)[-1]
    if last == "<callback>" or last.startswith("["):
        return None
    return re.split(r"[.:]", last)[-1]


def references(masked_lines):
    """(identifier, is_call) for every identifier outside definitions and assignment targets."""
    found = []
    for line in masked_lines:
        line = re.sub(r"\bfunction\s+[\w.:]+\s*\(", lambda m: " " * len(m[0]), line)
        for m in re.finditer(r"[A-Za-z_]\w*", line):
            word = m[0]
            if word in KEYWORDS:
                continue
            rest = line[m.end():].lstrip()
            if rest.startswith("=") and not rest.startswith("=="):
                continue
            found.append((word, rest[:1] in ("(", '"', "'", "{")))
    return found


def phases(sources, rev):
    """{(file, node index or None): "before" | "after"} for the calculation modules."""
    calc = {path: sources[path] for path in CALC}
    boundary_file = calc[BOUNDARY[0]]
    hits = drift.find_lines(boundary_file.lines, [BOUNDARY[1]])
    if len(hits) != 1:
        raise SystemExit(f"{BOUNDARY[0]}: boundary line found {len(hits)} times")
    boundary = hits[0] + 1
    by_short = defaultdict(list)
    for path, source in calc.items():
        for index, node in enumerate(source.nodes):
            if short(node["name"]):
                by_short[short(node["name"])].append((path, index))
    entries = set()
    for path, name in ENTRIES:
        found = [i for i, n in enumerate(calc[path].nodes) if n["name"] == name]
        if len(found) != 1:
            raise SystemExit(f"{path}: entry {name} is defined {len(found)} times")
        entries.add((path, found[0]))
    perform = next(key for key in entries if key[0] == BOUNDARY[0])
    # Exported names written anywhere outside the calculation modules, strings and comments included.
    exported = {short(n["name"]) for s in calc.values() for n in s.nodes
                if n["parent"] is None and re.search(r"[.:]", n["name"]) and short(n["name"])}
    grep = drift.git("grep", "-h", "-o", "-E", r"[.:][[:space:]]*(" + "|".join(sorted(exported)) + r")\b",
                     rev, "--", "src", *[":!" + p for p in CALC]).decode(errors="replace")
    outside = {re.sub(r"^[.:]\s*", "", m) for m in grep.split("\n") if m}
    edges, roots, values = defaultdict(set), set(), set()
    pseudo = {}
    for path, source in calc.items():
        for index in [None] + list(range(len(source.nodes))):
            own = source.own_lines(index)
            groups = [((path, index), own)]
            if (path, index) == perform:
                groups = [((path, "before"), [l for l in own if l < boundary]),
                          ((path, "after"), [l for l in own if l >= boundary])]
            for key, lines in groups:
                for word, call in references([source.mlines[l - 1] for l in lines if l <= len(source.mlines)]):
                    for target in by_short.get(word, ()):
                        if target not in entries:
                            edges[key].add(target)
                        if not call:
                            values.add(target)
        roots.add((path, None))
        for index, node in enumerate(source.nodes):
            name = short(node["name"])
            if (path, index) in entries:
                continue
            if name is None or (node["parent"] is None and re.search(r"[.:]", node["name"]) and name in outside):
                roots.add((path, index))
    roots |= values - entries
    roots.add((perform[0], "after"))
    def closure(start):
        seen, todo = set(start), list(start)
        while todo:
            for target in edges.get(todo.pop(), ()):
                if target not in seen:
                    seen.add(target)
                    todo.append(target)
        return seen
    after = closure(roots)
    before = closure({key for key in entries if key != perform} | {(perform[0], "before")}) - after
    return boundary, perform, before


def scan(source, phase_of):
    path, text, masked = source.path, source.text, source.masked
    reads = []
    for m in CALL.finditer(masked):
        prefixes = None
        if m[1] in EVALUATE:
            method, (first, prefixes) = m[1], EVALUATE[m[1]]
            last = first
        elif m[1]:
            method, rule = m[1], METHODS[m[1]]
            first, prefix = (rule, None) if isinstance(rule, int) else rule
            last = first if prefix else None
        else:
            method = m[2] + "." + m[3]
            if method not in LIBRARY:
                continue
            (first, last), prefix = LIBRARY[method], None
        depth, j = 1, m.end()
        while depth and j < len(masked):
            depth += {"(": 1, ")": -1}.get(masked[j], 0)
            j += 1
        args = split_top(masked, m.end(), j - 1, ",")
        line, end = source.line_of(m.start()), source.line_of(j - 1)
        function = source.function_at(line)
        if (path, function) in WRAPPERS:
            continue
        chosen = args[first - 1:] if last is None else args[first - 1:last]
        if not chosen or (len(args) == 1 and not text[args[0][0]:args[0][1]].strip()):
            continue
        for a, b in chosen:
            expression = " ".join(text[a:b].split())
            for kind, name in [row for p in prefixes or (prefix,) for row in classify_arg(text, masked, a, b, p)]:
                reads.append(dict(file=path, line=line, end=end, function=function, section=source.section_at(line),
                                  phase=phase_of(line), method=method, kind=kind, name=name, expression=expression))
    return reads


def block_digest(source, kind, value):
    """Digest of a part of a file that bounds the names of an unresolved read."""
    if kind == "section":
        if value not in source.sections:
            raise SystemExit(f"{UNRESOLVED}: {source.path} has no section {value}")
        return source.sections[value][2]
    if kind == "function":
        rows = [n for n in source.nodes if n["name"] == value]
        if len(rows) != 1:
            raise SystemExit(f"{UNRESOLVED}: {source.path} defines {value} {len(rows)} times")
        return rows[0]["digest"]
    if kind == "calls":
        pattern = re.compile(r"\b" + re.escape(value) + r"\s*\(")
        found = [i for i, line in enumerate(source.mlines) if pattern.search(line)]
        return sha256("\n".join(source.lines[i] for i in found).encode()).hexdigest()
    hits = [i for i, line in enumerate(source.lines) if line == value]
    if len(hits) != 1:
        raise SystemExit(f"{UNRESOLVED}: {source.path} has the line {value!r} {len(hits)} times")
    start = end = hits[0]
    if kind == "block":
        indent = len(value) - len(value.lstrip())
        end = next(i for i in range(start + 1, len(source.lines))
                   if source.lines[i].strip() and len(source.lines[i]) - len(source.lines[i].lstrip()) <= indent)
    elif kind != "line":
        raise SystemExit(f"{UNRESOLVED}: unknown digest kind {kind}")
    return sha256("\n".join(source.lines[start:end + 1]).encode()).hexdigest()


def bound_unresolved(reads, sources, rev):
    """Attach the reviewed names to every unresolved read. Fails on a missing, stale or changed entry."""
    entries = json.loads(UNRESOLVED.read_text(encoding="utf-8"))
    table, problems = {}, []
    for entry in entries:
        if (not isinstance(entry, dict) or set(entry) != {"file", "function", "expression", "names", "origin", "digests"}
                or not (entry["names"] == "*" or isinstance(entry["names"], list)
                        and all(isinstance(n, str) and n for n in entry["names"]))
                or not isinstance(entry["origin"], str) or not entry["origin"].strip()
                or not isinstance(entry["digests"], dict) or not entry["digests"]):
            raise SystemExit(f"{UNRESOLVED}: each entry needs file, function, expression, names (a list or \"*\"), "
                             f"origin and digests: {entry}")
        key = (entry["file"], entry["function"], entry["expression"])
        if key in table:
            raise SystemExit(f"{UNRESOLVED}: duplicate entry {key}")
        table[key] = entry
    used = set()
    for read in reads:
        if read["kind"] != "unresolved" or read["phase"] == "ui":
            continue
        key = (read["file"], read["function"], read["expression"])
        entry = table.get(key)
        if entry is None:
            problems.append(f"no entry for {read['file']}:{read['line']} {read['function']} {read['expression']!r}")
            continue
        own = {f"function {read['function']}"} | ({f"section {read['section']}"} if read["section"] else set())
        if not own & set(entry["digests"]):
            problems.append(f"entry {key} must pin the digest of its function or section ({sorted(own)})")
        used.add(key)
        read["names"] = entry["names"]
    for key, entry in table.items():
        if key not in used:
            problems.append(f"entry {key} matches no unresolved read. Remove it")
            continue
        for label, digest in entry["digests"].items():
            kind, _, value = label.partition(" ")
            if kind == "file":
                current = sha256(drift.git("show", f"{rev}:{value}")).hexdigest()
            else:
                current = block_digest(sources[entry["file"]], kind, value)
            if current != digest:
                problems.append(f"entry {key}: {label} is now {current}, reviewed {digest}. Review its names")
    if problems:
        raise SystemExit(f"{UNRESOLVED} needs review:\n  " + "\n  ".join(problems))


def table_reads(source, phase_of):
    found = []
    for m in TABLES.finditer(source.masked):
        line = source.line_of(m.start())
        found.append(dict(file=source.path, line=line, function=source.function_at(line),
                          section=source.section_at(line), phase=phase_of(line),
                          expression=" ".join(source.lines[line - 1].split())[:160]))
    return found


def scanned_files(rev):
    files = drift.git("ls-tree", "-r", "--name-only", rev, "--", "src").decode().split("\n")
    lua = [f for f in files if f.endswith(".lua") and f not in STORES]
    hits = set(drift.git("grep", "-l", "-E", r":[[:space:]]*(" + "|".join([*METHODS, *EVALUATE]) + r")[[:space:]]*\(|"
                         r"(calcLib|breakdown)[[:space:]]*\.[[:space:]]*\w+[[:space:]]*\(", rev, "--", "src/*.lua")
               .decode().replace(rev + ":", "").split("\n"))
    return sorted((set(lua) & hits) | set(CALC))


def generate(rev):
    sections = drift.load_sections()
    sources = {}
    with tempfile.TemporaryDirectory() as folder:
        temp = Path(folder) / "names.lua"
        for path in scanned_files(rev):
            sources[path] = Source(path, drift.git("show", f"{rev}:{path}"), sections, temp)
    boundary, perform, before = phases(sources, rev)
    reads, tables = [], []
    for path, source in sources.items():
        def phase_of(line, path=path, source=source):
            if path in UI:
                return "ui"
            if path not in CALC:
                return "after"
            index = source.node_at(line)
            if (path, index) == perform:
                return "before" if line < boundary else "after"
            return "before" if (path, index) in before else "after"
        reads += scan(source, phase_of)
        if path in CALC:
            tables += table_reads(source, phase_of)
    calc_words = {w for path in CALC for w in re.findall(r"[A-Za-z_]\w*", sources[path].masked)}
    for read in reads:
        if read["phase"] == "ui" and short(read["function"].split("/")[0]) in calc_words:
            raise SystemExit(f"{read['file']}:{read['line']}: {read['function']} is named in a calculation module. "
                             f"Review whether {read['file']} is display only")
    missing = UI - set(sources)
    if missing:
        raise SystemExit(f"UI files {sorted(missing)} have no reads. Remove them from UI")
    bound_unresolved(reads, sources, rev)
    names, patterns = defaultdict(set), defaultdict(set)
    for read in reads:
        where = read["section"] or f"{read['phase']} {read['file']}:{read['function']}"
        if read["kind"] == "literal":
            names[read["name"]].add(where)
        elif read["kind"] == "pattern":
            patterns[read["name"]].add(where)
    return dict(pin=drift.commit(rev), boundary=dict(file=BOUNDARY[0], line=boundary), coverage=COVERAGE,
                files=sorted(sources),
                names={k: sorted(v) for k, v in sorted(names.items())},
                patterns={k: sorted(v) for k, v in sorted(patterns.items())},
                unresolved=[r for r in reads if r["kind"] == "unresolved"],
                table_reads=tables, reads=reads)


def regex(pattern):
    out = re.sub(r"\\\{\\\{|\\\}\\\}|\\\{[^{}]*?\\\}", lambda m: {"\\{\\{": "\\{", "\\}\\}": "\\}"}.get(m[0], ".+"),
                 re.escape(pattern))
    return re.compile(out + r"\Z")


class Index:
    """Reads by name, for classify."""

    def __init__(self, data):
        self.literal, self.patterns, self.unbounded = defaultdict(list), [], []
        compiled = {}
        def add(name, read, pattern):
            if pattern:
                if name not in compiled:
                    compiled[name] = regex(name)
                self.patterns.append((compiled[name], read))
            else:
                self.literal[name].append(read)
        for read in data["reads"]:
            if read["phase"] == "ui":
                continue
            if read["kind"] == "literal":
                add(read["name"], read, False)
            elif read["kind"] == "pattern":
                add(read["name"], read, True)
            elif read["names"] == "*":
                self.unbounded.append(read)
            else:
                for name in read["names"]:
                    add(name, read, "{" in name)

    def reads(self, name):
        return self.literal.get(name, []) + [read for pattern, read in self.patterns if pattern.match(name)]


def ported_sections(sections):
    return {(entry["file"], entry["name"]) for entry in sections["sections"] if entry["rust"]}


def classify(name, index, ported):
    """ported, unread, unported or unknown. ported is a set of (file, section) with a Rust symbol."""
    def lua(read):
        return read["phase"] == "after" and (read["file"], read["section"]) not in ported
    if name.startswith(("Condition:", "Multiplier:")):
        return "unknown"
    reads = index.reads(name)
    if any(lua(read) for read in reads):
        return "unported"
    if any(lua(read) for read in index.unbounded):
        return "unknown"
    return "ported" if reads else "unread"


def run_probe(rev, fixtures):
    probe = Path(__file__).with_name("names_probe.lua")
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        drift.unpack(rev, root)
        def one(fixture):
            done = slots.run([sys.executable, "-B", "-c",
                "import sys; sys.path.insert(0, sys.argv[1]); from runtime import run; "
                "sys.stdout.buffer.write(run(sys.argv[2], sys.argv[3], '../runtime/lua51.dll').encode())",
                str(probe.parent), probe.name, fixture], cwd=root / "src", capture_output=True, timeout=1800)
            if done.returncode:
                raise SystemExit(f"names_probe.lua failed on {fixture}:\n{done.stderr.decode(errors='replace')[-2000:]}")
            return done.stdout
        here = [path.read_bytes() for path in (probe, probe.with_name("runtime.py"), Path(drift.__file__), Path(__file__))]
        def rows(fixture):
            source = Path(fixture).read_bytes() if Path(fixture).is_file() else b""
            return slots.reuse([*here, rev.encode(), fixture.encode(), source], lambda: one(fixture)).decode().splitlines()
        with ThreadPoolExecutor(slots.jobs(4)) as pool:
            return [row for found in pool.map(rows, fixtures) for row in found]


def validate(rev):
    start = time.time()
    data = json.loads(NAMES.read_text(encoding="utf-8"))
    sections = drift.load_sections()
    fixtures = sorted(str(p.resolve()) for p in Path("native/audit/fixtures").glob("*.xml")) + ["minion"]
    logged = set()
    for row in run_probe(rev, fixtures):
        source, line, name, phase = row.split("\t")
        match = re.search(r"(?:^|[\\/])((?:Modules|Classes|Data)[\\/].+\.lua)$", source)
        logged.add(("src/" + match[1].replace("\\", "/") if match else source, int(line), name, phase))
    files = set(data["files"])
    sites = defaultdict(list)
    for read in data["reads"]:
        for line in range(read["line"], read["end"] + 1):
            sites[read["file"], line].append(read)
    problems, counts = [], Counter()
    def bounded(read, name):
        if read["kind"] == "literal":
            return read["name"] == name
        if read["kind"] == "pattern":
            return bool(regex(read["name"]).match(name))
        return read["names"] == "*" or any(n == name or "{" in n and regex(n).match(name) for n in read["names"])
    checked = []
    for path, line, name, phase in sorted(logged):
        counts[phase] += 1
        if path in UI:
            if phase == "before":
                problems.append(f"{path}:{line} reads {name} before the boundary, but names.py treats the file as display only")
            continue
        if path not in files:
            if phase != "outside":
                problems.append(f"{path}:{line} reads {name} during a calculation in a file names.py does not scan")
            continue
        here = sites.get((path, line), [])
        if not here:
            problems.append(f"{path}:{line} reads {name} at a site names.json lacks")
            continue
        if not any(bounded(read, name) for read in here):
            problems.append(f"{path}:{line} reads {name}, which no read at that site bounds")
        if phase == "after" and any(read["phase"] == "before" for read in here):
            problems.append(f"{path}:{line} reads {name} after the boundary at a site names.json calls before")
        if phase == "after":
            checked.append((name, {(read["file"], read["section"]) for read in here}))
    index = Index(data)
    every = [(entry["file"], entry["name"]) for entry in sections["sections"]]
    trials = [("recorded symbols", ported_sections(sections)), ("every section ported", set(every))]
    trials += [(f"every section but {name} ported", set(every) - {(file, name)}) for file, name in every]
    memo = {}
    for label, ported in trials:
        bad = set()
        for name, places in checked:
            if all(place not in ported for place in places):
                key = (name, frozenset(ported))
                if key not in memo:
                    memo[key] = classify(name, index, ported)
                if memo[key] in ("ported", "unread"):
                    bad.add(f"{name} ({memo[key]})")
        if bad:
            problems.append(f"{label}: read after the boundary by Lua without Rust but classified "
                            f"{', '.join(sorted(bad)[:8])}{' ...' if len(bad) > 8 else ''}")
    classes = Counter(classify(name, index, ported_sections(sections)) for name in {key[2] for key in logged})
    print(f"{len(logged)} distinct reads (file, line, name, phase) on {len(fixtures)} fixtures: {dict(counts)}; "
          f"{len(checked)} after the boundary checked under {len(trials)} symbol sets", flush=True)
    print("Classes of the logged names with the recorded symbols:", dict(sorted(classes.items())), flush=True)
    if not checked:
        problems.append("No calculation reads after the boundary were logged")
    if problems:
        raise SystemExit(f"{len(problems)} problems:\n  " + "\n  ".join(problems[:60]))
    print(f"names.json covers every logged read and classifies none unsafely ({time.time() - start:.0f} s)", flush=True)


def check(rev):
    text = json.dumps(generate(rev), indent=1, ensure_ascii=False) + "\n"
    if not NAMES.is_file() or NAMES.read_text(encoding="utf-8") != text:
        raise SystemExit(f"{NAMES} differs from the names the pin's source reads. Regenerate and review it.")
    print(NAMES, "matches", rev, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--validate", action="store_true")
    args = parser.parse_args()
    rev = drift.load_sections()["pin"]
    if args.validate:
        return validate(rev)
    if args.check:
        return check(rev)
    text = json.dumps(generate(rev), indent=1, ensure_ascii=False) + "\n"
    NAMES.write_text(text, encoding="utf-8", newline="\n")
    data = json.loads(text)
    print(NAMES, len(data["files"]), "files", len(data["names"]), "names", len(data["patterns"]), "patterns",
          len(data["unresolved"]), "unresolved reads", len(data["reads"]), "reads",
          Counter(r["phase"] for r in data["reads"]), flush=True)


if __name__ == "__main__":
    main()
