"""Report file and function changes between two commits, including native dependencies."""
import argparse
import ast
from collections import defaultdict
from functools import cache
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

from ports import ADAPTERS, INLINE_PORTS, PORTS, native_symbols
from runtime import run

REVIEWED = Path("native/audit/reviewed.json")
SECTIONS = Path("native/audit/sections.json")
SECTION_FIELDS = ("file", "name", "lines", "first", "last", "digest", "rust")
# Optional: what of a section with a Rust symbol stays in Lua
LUA_FIELD = "lua"
REVIEW_FIELDS = ("path", "function", "digest", "reviewer", "decision", "evidence")

# Shared inputs and callers may affect native logic without changing a mapped helper.
dependencies = {
    "Common": "modifiers resistances resources offence hit defence ehp store",
    "Data": "modifiers resistances resources offence hit defence ehp lib lua store",
    "ModDB": "modifiers offence resources resistances store", "ModList": "modifiers offence resources store",
    "ModStore": "modifiers offence resources resistances store", "Global": "modifiers resources resistances store",
    "ModParser": "modifiers store lua",
    "CalcSetup": "lib lua modifiers resources resistances slots", "CalcPerform": "offence hit defence ehp resources resistances",
    "CalcActiveSkill": "offence hit", "CalcTools": "offence modifiers resources resistances store",
    "Build": "lib lua search", "Calcs": "lib lua slots", "CalcsTab": "lib search", "TreeTab": "search lib",
    "PassiveTree": "routes search", "PassiveSpec": "routes search slots lua",
    "Item": "store resources slots lua", "ItemTools": "store slots lua", "ItemsTab": "store slots lua",
    "ItemSlotControl": "slots", "NativeSlots": "slots",
    "CalcTriggers": "offence hit lib lua", "CharmEmpowerments": "modifiers lua",
    "CalcDefence": "defence ehp resources modifiers resistances", "CalcOffence": "offence hit",
    "NativeModifiers": "modifiers resistances", "NativeEhp": "ehp", "NativePower": "lib lua",
    "NativeDefence": "defence resources", "NativeOffence": "offence hit", "NativePaths": "routes",
    "NativeCalcs": "defence ehp resources offence hit modifiers resistances",
    "NativeSearch": "search", "NativeStore": "store", "ModTools": "store", "worker": "lua lib search slots",
}
direct = {(file, name): [f"native/src/{m}.rs::{s}" for m, s in native_symbols(module, symbols)]
          for file, names, module, symbols in PORTS for name in names.split()}
port_adapters = defaultdict(set)
for file, names, module, _ in PORTS:
    for name in names.split():
        port_adapters[file, name].update(ADAPTERS[module])
for parent, kernels in INLINE_PORTS.items():
    for kernel in kernels:
        direct.setdefault(parent, []).extend(direct[parent[0], kernel])
        port_adapters[parent].update(port_adapters[parent[0], kernel])

LUA_NAMES = set("and assert dofile error function getmetatable if ipairs load next not or pairs pcall rawget "
                "require return select setmetatable tonumber tostring type unpack until while".split())
STRING_METHODS = set("byte char find format gmatch gsub len lower match rep reverse sub upper".split())


@cache
def adapter_calls():
    """Map each function an adapter calls by name (calcs.x, calcLib.x, :Method or a global) to its adapters."""
    calls = defaultdict(set)
    for path in sorted({p for files in ADAPTERS.values() for p in files}):
        text = Path(path).read_text(encoding="utf-8")
        for name in re.findall(r"""require\(["']Modules[./]CalcBase["']\)\.(\w+)""", text):
            calls["calcs." + name].add(path)
        # Comments, strings and ffi.cdef blocks name no Lua function.
        text = re.sub(r"""--\[(=*)\[.*?\]\1\]|--[^\n]*|\[(=*)\[.*?\]\2\]|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'""",
                      " ", text, flags=re.S)
        own = set(re.findall(r"\bfunction\s+(\w+)\s*\(|(\w+)\s*=\s*function\b", text))
        own = {name for pair in own for name in pair if name}
        for names in re.findall(r"\blocal\s+(?!function\b)([\w\s,]+?)\s*(?:=|$)", text, re.M):
            own.update(re.findall(r"\w+", names))
        for params in re.findall(r"\bfunction\b[\w.:\s]*\(([^)]*)\)", text):
            own.update(re.findall(r"\w+", params))
        for name in re.findall(r"\b(?:calcs|calcLib)\.\w+", text):
            calls[name].add(path)
        for name in set(re.findall(r":(\w+)\s*\(", text)) - STRING_METHODS:
            calls[":" + name].add(path)
        for name in set(re.findall(r"(?<![\w.:])([A-Za-z_]\w*)\s*\(", text)) - LUA_NAMES - own:
            calls[name].add(path)
    return calls


def dependent_adapters(path, name):
    if not path.startswith("src/"):
        return set()
    leaf = name.split("/")[-1]
    calls = adapter_calls()
    found = set(calls.get(leaf, ()))
    if re.search(r"[.:]\w+$", leaf):
        found |= calls.get(":" + re.split("[.:]", leaf)[-1], set())
    return found


def git(*args):
    return subprocess.check_output(["git", *args])


def unpack(rev, folder):
    """Write the app of a revision to a folder. Without the pictures of the passive trees, three quarters of it: only
    the window shows them."""
    with tempfile.TemporaryDirectory() as temp:
        archive = Path(temp, "app.zip")
        pictures = (f":(exclude)src/TreeData/*.{kind}" for kind in ("zst", "png", "jpg"))
        subprocess.run(["git", "archive", "--format=zip", "-0", "-o", archive, rev, "src", "runtime", *pictures], check=True)
        with zipfile.ZipFile(archive) as package:
            package.extractall(folder)


def commit(ref):
    return git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").decode().strip()


def impact(path):
    if path.startswith("src/TreeData/"):
        return ["native/src/routes.rs", "native/src/search.rs", "native/src/unique.rs", "native/src/lua.rs"]
    if path.startswith("native/src/") and path.endswith(".rs"):
        return [path]
    modules = dependencies.get(Path(path).stem)
    if modules:
        if "search" in modules.split():
            modules += " unique"
        return ["native/src/" + mod + ".rs" for mod in modules.split()]
    if path.startswith(("src/", "runtime/", "native/")):
        return ["Review shared inputs, behavior and tests"]
    return ["No direct native mapping"]


def functions(path, data, temp):
    text = data.decode("utf-8-sig", errors="replace")
    lines = text.splitlines()
    spans = []
    if path.endswith(".lua"):
        temp.write_bytes(data)
        for record in run("scan.lua", temp.as_posix()).splitlines()[1:]:
            if record.startswith("!"):
                raise ValueError(f"{path} could not be compiled: {record}")
            start, end, _ = map(int, record.split(","))
            if start:
                line = lines[start-1]
                match = re.search(r"\bfunction\s+([\w.:]+)\s*\(", line)
                if not match:
                    match = re.search(r"""([\w.:]+|\[["'].+?["']\])\s*=\s*function\s*\(""", line)
                spans.append((start, end, match[1] if match else "<callback>"))
    elif path.endswith(".py"):
        for node in ast.walk(ast.parse(text)):
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                start = min([node.lineno] + [d.lineno for d in node.decorator_list])
                spans.append((start, node.end_lineno, node.name))
    elif path.endswith(".rs"):
        # Rust definitions in this crate use rustfmt's aligned closing braces.
        for i, line in enumerate(lines):
            match = re.match(r'^(\s*)(?:pub(?:\(\w+\))? )?(?:unsafe )?(?:extern "C" )?fn (\w+)\b', line)
            if match and not line.endswith(";"):
                end = next((j+1 for j in range(i, len(lines)) if lines[j] == match[1]+"}"
                            or (j == i and "}" in line)), len(lines))
                spans.append((i+1, end, match[2]))
    else:
        return {}
    result = defaultdict(list)
    stack = []
    for start, end, name in sorted(spans, key=lambda x: (x[0], -x[1])):
        while stack and (start > stack[-1][1] or (start, end) == stack[-1][:2]):
            stack.pop()
        if stack:
            name = stack[-1][2] + "/" + name
        stack.append((start, end, name))
        digest = sha256("\n".join(lines[start-1:end]).encode()).hexdigest()
        result[name].append((start, end, digest))
    return result


def changes(old, new, stem, path):
    for name in sorted(old.keys() | new.keys()):
        before = old.get(name, [])
        after = new.get(name, [])
        # Match identical bodies first so inserting an anonymous callback does
        # not mark its unchanged siblings as modified.
        pending = defaultdict(list)
        for row in after:
            pending[row[2]].append(row)
        left = []
        for row in before:
            matches = pending[row[2]]
            if matches:
                matches.pop()
            else:
                left.append(row)
        right = sorted(row for group in pending.values() for row in group)
        symbol = re.split("[.:/]", name)[-1]
        for i in range(max(len(left), len(right))):
            a = left[i] if i < len(left) else None
            b = right[i] if i < len(right) else None
            yield dict(name=name, change="Added" if not a else "Deleted" if not b else "Modified",
                       old=a and a[:2], new=b and b[:2], old_digest=a and a[2], new_digest=b and b[2],
                       native=direct.get((stem, symbol), []),
                       adapters=sorted(port_adapters.get((stem, symbol), set()) | dependent_adapters(path, name)))


def diff(old, new):
    refs = [old] if new == "WORKTREE" else [old, new]
    fields = git("diff", "--name-status", "-z", "--find-renames", *refs, "--").decode().split("\0")[:-1]
    if new == "WORKTREE":
        for path in git("ls-files", "-oz", "--exclude-standard").decode().split("\0")[:-1]:
            fields.extend(("A", path))
    entries = iter(fields)
    result = []
    with tempfile.TemporaryDirectory() as folder:
        temp = Path(folder) / "changed.lua"
        for code in entries:
            a = next(entries)
            b = next(entries) if code.startswith("R") else a

            def scan(ref, path):
                if not path.endswith((".lua", ".py", ".rs")):
                    return {}
                data = Path(path).read_bytes() if ref == "WORKTREE" else git("show", ref + ":" + path)
                return functions(path, data, temp)

            before = {} if code == "A" else scan(old, a)
            after = {} if code == "D" else scan(new, b)
            rows = list(changes(before, after, Path(a).stem, b))
            result.append(dict(status=code, old=None if code == "A" else a, new=None if code == "D" else b,
                               review=sorted(set(impact(a) + impact(b))), functions=rows))
    return result


def parse_sections(text, path):
    """Sections of large upstream functions. Anchors are exact lines, so the Lua files need no markers."""
    data = json.loads(text)
    if (not isinstance(data, dict) or set(data) != {"pin", "covered", "sections"}
            or not re.fullmatch("[0-9a-f]{40}", str(data["pin"]))):
        raise SystemExit(f"{path}: expected pin, covered and sections")
    seen = set()
    for entry in data["sections"]:
        if (not isinstance(entry, dict) or set(entry) - {LUA_FIELD} != set(SECTION_FIELDS)
                or not all(isinstance(entry[k], str) and entry[k] for k in ("file", "name"))
                or not all(isinstance(entry[k], list) and entry[k] and all(isinstance(s, str) for s in entry[k])
                           for k in ("first", "last"))
                or not re.fullmatch(r"[0-9a-f]{64}", str(entry["digest"]))
                or not (entry["rust"] is None or isinstance(entry["rust"], str) and entry["rust"].strip())
                or LUA_FIELD in entry and not (entry["rust"] and isinstance(entry[LUA_FIELD], str) and entry[LUA_FIELD].strip())):
            raise SystemExit(f"{path}: each section needs {', '.join(SECTION_FIELDS)}: {entry}")
        if (entry["file"], entry["name"]) in seen:
            raise SystemExit(f"{path}: duplicate section {entry['file']} {entry['name']}")
        seen.add((entry["file"], entry["name"]))
    if not set(data["covered"]) <= {entry["file"] for entry in data["sections"]}:
        raise SystemExit(f"{path}: a covered file has no sections")
    return data


def load_sections(path=SECTIONS):
    return parse_sections(Path(path).read_text(encoding="utf-8"), path)


def find_lines(lines, window):
    n = len(window)
    return [i for i in range(len(lines) - n + 1) if lines[i] == window[0] and lines[i:i + n] == window]


def locate_sections(path, lines, entries):
    """1-based (start, end, digest) per section name. Fails on a missing or repeated anchor and on overlaps."""
    found = {}
    for entry in entries:
        first, last = find_lines(lines, entry["first"]), find_lines(lines, entry["last"])
        for label, hits in (("first", first), ("last", last)):
            if len(hits) != 1:
                raise SystemExit(f"{path}: {label} anchor of section {entry['name']} "
                                 f"{'is missing' if not hits else f'occurs {len(hits)} times'}. Review sections.json.")
        start, end = first[0] + 1, last[0] + len(entry["last"])
        if end < start + len(entry["first"]) - 1:
            raise SystemExit(f"{path}: anchors of section {entry['name']} are out of order")
        found[entry["name"]] = (start, end, sha256("\n".join(lines[start - 1:end]).encode()).hexdigest())
    spans = sorted((s, e, name) for name, (s, e, _) in found.items())
    for (s1, e1, a), (s2, e2, b) in zip(spans, spans[1:]):
        if s2 <= e1:
            raise SystemExit(f"{path}: sections {a} ({s1}-{e1}) and {b} ({s2}-{e2}) overlap")
    order = [name for _, _, name in spans]
    if order != [entry["name"] for entry in entries]:
        raise SystemExit(f"{path}: sections occur in the order {order}, recorded {[e['name'] for e in entries]}. "
                         f"Review sections.json.")
    return found


def check_rust(entry):
    """Every symbol of a ported section is a function in its Rust source. Symbols are module:function."""
    for token in entry["rust"].split():
        if token.count(":") != 1:
            raise SystemExit(f"{SECTIONS}: section {entry['name']} symbol {token!r} is not module:function")
        module, symbol = native_symbols(None, token)[0]
        source = Path(f"native/src/{module}.rs")
        if not source.is_file() or not re.search(rf"\bfn {re.escape(symbol)}\s*[<(]", source.read_text(encoding="utf-8")):
            raise SystemExit(f"{SECTIONS}: section {entry['name']} names {token}, but {source} defines no fn {symbol}")


def covered_spans(path, data, names, temp):
    spans = {}
    for name, rows in functions(path, data, temp).items():
        if name in names:
            if len(rows) != 1:
                raise SystemExit(f"{path}: covered function {name} is defined {len(rows)} times")
            spans[name] = rows[0][:2]
    missing = set(names) - set(spans)
    if missing:
        raise SystemExit(f"{path}: covered functions {sorted(missing)} not found")
    return spans


def check_sections(rev, path=SECTIONS):
    """Recorded lines and digests match rev, and the sections tile every covered function."""
    data = load_sections(path)
    if commit(rev) != data["pin"]:
        raise SystemExit(f"{path} is anchored at {data['pin']}, not {commit(rev)}. Re-anchor and review it.")
    with tempfile.TemporaryDirectory() as folder:
        temp = Path(folder) / "sections.lua"
        for file in sorted({entry["file"] for entry in data["sections"]}):
            raw = git("show", f"{rev}:{file}")
            lines = raw.decode("utf-8-sig").splitlines()
            entries = [entry for entry in data["sections"] if entry["file"] == file]
            found = locate_sections(file, lines, entries)
            for entry in entries:
                if entry["rust"]:
                    check_rust(entry)
                start, end, digest = found[entry["name"]]
                if [start, end] != entry["lines"] or digest != entry["digest"]:
                    raise SystemExit(f"{file}: section {entry['name']} is {start}-{end} {digest} at {rev}, "
                                     f"recorded {entry['lines']} {entry['digest']}")
            owned = set()
            for start, end, _ in found.values():
                owned.update(range(start, end + 1))
            for name, (start, end) in covered_spans(file, raw, data["covered"].get(file, []), temp).items():
                gaps = [n for n in range(start, end + 1) if n not in owned]
                if gaps:
                    raise SystemExit(f"{file}: lines {gaps[0]}-{gaps[-1]} of {name} ({len(gaps)} lines) are in no section")
    return data


def anchor_sections(rev, path=SECTIONS):
    """Rewrite anchors and digests from each section's recorded lines at rev. Review the result."""
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    for file in sorted({entry["file"] for entry in data["sections"]}):
        lines = git("show", f"{rev}:{file}").decode("utf-8-sig").splitlines()
        for entry in (e for e in data["sections"] if e["file"] == file):
            start, end = entry["lines"]
            if not 1 <= start <= end <= len(lines):
                raise SystemExit(f"{file}: section {entry['name']} lines {start}-{end} are outside the file")
            body = lines[start - 1:end]
            # The shortest runs of lines from each end that occur once in the file.
            first = next((body[:n] for n in range(1, len(body) + 1) if len(find_lines(lines, body[:n])) == 1), None)
            last = next((body[-n:] for n in range(1, len(body) + 1) if len(find_lines(lines, body[-n:])) == 1), None)
            if first is None or last is None:
                raise SystemExit(f"{file}: section {entry['name']} has no unique anchor")
            entry.update(first=first, last=last, digest=sha256("\n".join(body).encode()).hexdigest())
    data["pin"] = commit(rev)
    Path(path).write_text(json.dumps(data, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    check_sections(rev, path)


def sections_at(old, base):
    """The newest sections.json up to our commit base that is anchored at the upstream revision old, or None."""
    for rev in git("log", "--format=%H", "--diff-filter=d", base, "--", SECTIONS.as_posix()).decode().split():
        try:
            data = parse_sections(git("show", f"{rev}:{SECTIONS.as_posix()}").decode("utf-8"), f"{rev[:9]}:{SECTIONS}")
        except (SystemExit, ValueError) as error:
            print("No old sections:", error, flush=True)
            return None
        if data["pin"] == old:
            return data
    return None


def section_changes(old_path, path, before, after, data, old, temp):
    """Sections whose body differs from the one at the old revision, and changed lines of a covered function
    outside all sections. old is the sections.json of the old revision. A section without a body there counts
    as changed, and one that either side ports needs a review."""
    moved = [entry["name"] for entry in data["sections"] if entry["file"] == old_path != path]
    if moved:
        raise SystemExit(f"{old_path}: deleted or renamed, but sections.json anchors {', '.join(moved)} in it")
    entries = [entry for entry in data["sections"] if entry["file"] == path]
    old_entries = {entry["name"]: entry for entry in old["sections"] if entry["file"] == old_path} if old else {}
    old_lines = before.decode("utf-8-sig", errors="replace").splitlines()
    new_lines = after.decode("utf-8-sig", errors="replace").splitlines()
    found = locate_sections(path, new_lines, entries)
    try:
        previous = locate_sections(old_path, old_lines, old_entries.values())
    except SystemExit as error:
        print("No old section bodies:", error, flush=True)
        previous = {}
    rows = []

    def add(name, change, was, now, *owners):
        rows.append(dict(name="section " + name, change=change, old=was and was[:2], new=now and now[:2],
                         old_digest=was and was[2], new_digest=now and now[2],
                         native=list(dict.fromkeys(e["rust"] for e in owners if e and e["rust"])), adapters=[]))

    for entry in entries:
        name = entry["name"]
        was, now = previous.get(name), found[name]
        if not was or was[2] != now[2]:
            add(name, "Modified" if was else "No old body", was, now, entry, old_entries.get(name))
    for name, entry in old_entries.items():
        if name not in found:
            add(name, "Deleted", (*entry["lines"], entry["digest"]), None, entry)
    names = data["covered"].get(path, [])
    if names:
        import difflib
        changed = set()
        for tag, i1, i2, j1, j2 in difflib.SequenceMatcher(None, old_lines, new_lines, autojunk=False).get_opcodes():
            if tag != "equal":
                changed.update(range(j1 + 1, j2 + 1) if j2 > j1 else [j1 + 1])
        owned = {}
        for entry in entries:
            start, end, _ = found[entry["name"]]
            for n in range(start, end + 1):
                owned[n] = entry
        for name, (start, end) in covered_spans(path, after, names, temp).items():
            loose = sorted(n for n in changed if start <= n <= end and n not in owned)
            if loose:
                # Ported sections on either side of the loose lines need a review.
                near = {owned[n].get("rust") for m in loose for n in (m - 1, m + 1) if n in owned}
                body = "\n".join(new_lines[n - 1] if n <= len(new_lines) else "" for n in loose)
                rows.append(dict(name=name + "#unsectioned", change="Unsectioned", old=None,
                                 new=(loose[0], loose[-1]), old_digest=None,
                                 new_digest=sha256(body.encode()).hexdigest(),
                                 native=sorted(r for r in near if r), adapters=[], lines=loose))
    return rows


def report(old, new, output, sections=None, base="HEAD"):
    """Write the drift report. Returns the changed files and why sections could not be compared, which the
    caller must fail on. base is our commit whose history has the sections of the old revision."""
    old, new = commit(old), new if new == "WORKTREE" else commit(new)
    files = diff(old, new)
    errors = []
    if sections:
        sectioned = set()
        try:
            data = load_sections(sections)
            previous = data if data["pin"] == old else sections_at(old, base)
            sectioned = {entry["file"] for side in (data, previous) if side for entry in side["sections"]}
        except (Exception, SystemExit) as error:
            errors.append(f"{type(error).__name__}: {error}")
        with tempfile.TemporaryDirectory() as folder:
            temp = Path(folder) / "sections.lua"
            for file in files:
                if not sectioned & {file["old"], file["new"]}:
                    continue
                try:
                    before = git("show", f"{old}:{file['old']}") if file["old"] else b""
                    after = (b"" if not file["new"] else Path(file["new"]).read_bytes() if new == "WORKTREE"
                             else git("show", f"{new}:{file['new']}"))
                    file["sections"] = section_changes(file["old"], file["new"], before, after, data, previous, temp)
                except (Exception, SystemExit) as error:
                    errors.append(f"{type(error).__name__}: {error}")
    output.parent.mkdir(exist_ok=True, parents=True)
    output.with_suffix(".json").write_text(json.dumps(dict(base=old, head=new, files=files, errors=errors), indent=2) + "\n")
    counts = f"{len(files)} changed files · {sum(len(f['functions']) for f in files)} function changes"
    if sections:
        counts += f" · {sum(len(f.get('sections', [])) for f in files)} section changes"
    lines = [f"## {output.stem} drift", "", f"From `{old}` to `{new}`", "", counts, "",
             *(line for error in errors for line in (f"**Sections not compared.** {error}", "")),
             "| File | Change | Function | Old → new lines | Native review |", "|---|---|---|---|---|"]
    def cell(value):
        return str(value).replace("|", "\\|").replace("<", "&lt;").replace("\n", " ")
    for file in files:
        path = " → ".join(dict.fromkeys(p for p in (file["old"], file["new"]) if p))
        lines.append("| " + " | ".join(map(cell, [path, file["status"], "File", "—", ", ".join(file["review"])])) + " |")
        for fn in file["functions"]:
            positions = " → ".join(f"{r[0]}–{r[1]}" if r else "—" for r in (fn["old"], fn["new"]))
            lines.append("| " + " | ".join(map(cell, [path, fn["change"], fn["name"], positions,
                                                        ", ".join(dict.fromkeys(fn["native"] + fn["adapters"] + file["review"]))])) + " |")
        for row in file.get("sections", []):
            positions = " → ".join(f"{r[0]}–{r[1]}" if r and r[0] else "—" for r in (row["old"], row["new"]))
            lines.append("| " + " | ".join(map(cell, [path, row["change"], row["name"], positions,
                                                        ", ".join(row["native"]) or "unported"])) + " |")
    output.with_suffix(".md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(output, len(files), "files", sum(len(f["functions"]) for f in files), "function changes",
          *([sum(len(f.get("sections", [])) for f in files), "section changes"] if sections else []), flush=True)
    return files, errors


def review_key(file, fn):
    """Identify one reviewed body. A deletion is keyed by the body it removed."""
    return (file["new"] or file["old"], fn["name"], fn["new_digest"] or "deleted:" + fn["old_digest"])


def load_reviews(path=REVIEWED):
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, dict) or set(data) != {"reviews"} or not isinstance(data["reviews"], list):
        raise SystemExit(f"{path}: expected an object with one list, reviews")
    reviews = {}
    for entry in data["reviews"]:
        if (not isinstance(entry, dict) or set(entry) != set(REVIEW_FIELDS)
                or not all(isinstance(entry[k], str) and entry[k].strip() for k in REVIEW_FIELDS)
                or not re.fullmatch(r"(?:deleted:)?[0-9a-f]{64}", entry["digest"])):
            raise SystemExit(f"{path}: each review needs nonblank {', '.join(REVIEW_FIELDS)} and a body digest: {entry}")
        key = (entry["path"], entry["function"], entry["digest"])
        if key in reviews:
            raise SystemExit(f"{path}: duplicate review {key}")
        reviews[key] = entry
    return reviews


def unreviewed(files, reviews):
    """Upstream rows touching a ported function, section or one an adapter calls, without a review of that body.
    A section row is named "section <name>". An unported section is only reported."""
    return [(file, fn) for file in files for fn in file["functions"] + file.get("sections", [])
            if (fn["native"] or fn["adapters"]) and review_key(file, fn) not in reviews]


def require_reviews(files, path=REVIEWED):
    missing = unreviewed(files, load_reviews(path))
    if missing:
        rows = []
        for file, fn in missing:
            entry = dict(zip(REVIEW_FIELDS[:3], review_key(file, fn)), reviewer="", decision="", evidence="")
            rows.append(f"{fn['change']} {entry['path']} {fn['name']}\n"
                        f"  native: {', '.join(fn['native']) or 'none'}\n"
                        f"  adapters: {', '.join(fn['adapters']) or 'none'}\n"
                        f"  {json.dumps(entry)}")
        raise SystemExit(f"{len(missing)} upstream function or section changes need review. Add each entry to {path} "
                         "with the reviewer, decision and evidence:\n" + "\n".join(rows))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("old", nargs="?")
    parser.add_argument("new", nargs="?")
    parser.add_argument("--out", type=Path, default=Path("native/target/parity/upstream"))
    parser.add_argument("--review", nargs="?", type=Path, const=REVIEWED, metavar="JSON",
                        help="Fail on mapped or adapter-dependent function changes without a review entry")
    parser.add_argument("--sections", nargs="?", type=Path, const=SECTIONS, metavar="JSON",
                        help="Also report changed sections of large functions (sections.json)")
    parser.add_argument("--base", default="HEAD", help="Our commit whose history has the sections of OLD")
    parser.add_argument("--check-sections", metavar="REV", help="Check sections.json against REV and stop")
    parser.add_argument("--anchor-sections", metavar="REV",
                        help="Rewrite anchors and digests from the recorded lines at REV and stop")
    args = parser.parse_args()
    if args.check_sections or args.anchor_sections:
        if args.anchor_sections:
            anchor_sections(args.anchor_sections, args.sections or SECTIONS)
        check_sections(args.check_sections or args.anchor_sections, args.sections or SECTIONS)
        print("Sections match", args.check_sections or args.anchor_sections, "and tile every covered function",
              flush=True)
        raise SystemExit
    if not (args.old and args.new):
        parser.error("old and new are required")
    changed, errors = report(args.old, args.new, args.out, args.sections, args.base)
    if errors:
        raise SystemExit("Sections not compared. Review sections.json:\n" + "\n".join(errors))
    if args.review:
        require_reviews(changed, args.review)
        print("Every mapped or adapter-dependent function change has a review", flush=True)
