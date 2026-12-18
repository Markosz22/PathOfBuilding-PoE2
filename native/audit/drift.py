"""Report file and function changes between two commits, including native dependencies."""
import argparse
import ast
from collections import defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import tempfile

from ports import PORTS
from runtime import run

# Shared inputs and callers may affect native logic without changing a mapped helper.
dependencies = {
    "ModDB": "modifiers offence", "ModList": "modifiers offence",
    "ModStore": "modifiers offence", "Global": "modifiers", "ModParser": "modifiers",
    "CalcSetup": "lib lua modifiers", "CalcPerform": "offence hit defence ehp",
    "CalcActiveSkill": "offence hit", "CalcTools": "offence modifiers",
    "Calcs": "lib lua", "CalcsTab": "lib search", "TreeTab": "search lib",
    "PassiveTree": "routes search", "PassiveSpec": "routes search",
    "CalcDefence": "defence ehp", "CalcOffence": "offence hit",
    "NativeModifiers": "modifiers", "NativeEhp": "ehp", "NativePower": "lib lua",
    "NativeDefence": "defence", "NativeOffence": "offence hit", "NativePaths": "routes",
    "NativeSearch": "search", "worker": "lua lib search",
}
direct = {(file, name): [f"native/src/{module}.rs::{s}" for s in symbols.split()]
          for file, names, module, symbols, *_ in PORTS for name in names.split()}


def git(*args):
    return subprocess.check_output(["git", *args])


def commit(ref):
    return git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").decode().strip()


def impact(path):
    if path.startswith("native/src/") and path.endswith(".rs"):
        return [path]
    modules = dependencies.get(Path(path).stem)
    if modules:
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


def changes(old, new, stem):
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
            a = left[i][:2] if i < len(left) else None
            b = right[i][:2] if i < len(right) else None
            yield dict(name=name, change="Added" if not a else "Deleted" if not b else "Modified",
                       old=a, new=b, native=direct.get((stem, symbol), []))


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
            rows = list(changes(before, after, Path(a).stem))
            result.append(dict(status=code, old=None if code == "A" else a, new=None if code == "D" else b,
                               review=sorted(set(impact(a) + impact(b))), functions=rows))
    return result


def report(old, new, output):
    old, new = commit(old), new if new == "WORKTREE" else commit(new)
    files = diff(old, new)
    output.parent.mkdir(exist_ok=True, parents=True)
    output.with_suffix(".json").write_text(json.dumps(dict(base=old, head=new, files=files), indent=2) + "\n")
    lines = [f"## {output.stem} drift", "", f"From `{old}` to `{new}`", "",
             f"{len(files)} changed files · {sum(len(f['functions']) for f in files)} function changes", "",
             "| File | Change | Function | Old → new lines | Native review |", "|---|---|---|---|---|"]
    def cell(value):
        return str(value).replace("|", "\\|").replace("<", "&lt;").replace("\n", " ")
    for file in files:
        path = " → ".join(dict.fromkeys(p for p in (file["old"], file["new"]) if p))
        lines.append("| " + " | ".join(map(cell, [path, file["status"], "File", "—", ", ".join(file["review"])])) + " |")
        for fn in file["functions"]:
            positions = " → ".join(f"{r[0]}–{r[1]}" if r else "—" for r in (fn["old"], fn["new"]))
            lines.append("| " + " | ".join(map(cell, [path, fn["change"], fn["name"], positions,
                                                        ", ".join(fn["native"] or file["review"])])) + " |")
    output.with_suffix(".md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(output, len(files), "files", sum(len(f["functions"]) for f in files), "function changes", flush=True)
    return files


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("old")
    parser.add_argument("new")
    parser.add_argument("--out", type=Path, default=Path("native/target/parity/upstream"))
    args = parser.parse_args()
    report(args.old, args.new, args.out)
