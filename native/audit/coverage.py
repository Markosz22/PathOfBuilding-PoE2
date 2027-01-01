"""Line coverage of each section in sections.json, per fixture, in an isolated copy of the pin. Run from the root.

  python -B native/audit/coverage.py SECTIONS OUT.json [FIXTURE ...]

A fixture is a name in native/audit/fixtures or shadow-fixtures, a path to an XML file, or "minion". With no
fixtures, all of them. OUT.json gets, per fixture, the lines reached in the build's own calculations ("main")
and in candidate calculations ("calc"), plus the live lines (lines with bytecode) of each file. The summary
prints, per section, the share of live lines that the fixtures reach in candidate calculations.
"""
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from drift import unpack

FOLDERS = ("native/audit/fixtures", "native/audit/shadow-fixtures")


def resolve(name):
    if name == "minion" or name.endswith(".xml"):
        return name if name == "minion" else str(Path(name).resolve(strict=True))
    for folder in FOLDERS:
        path = Path(folder, name + ".xml")
        if path.is_file():
            return str(path.resolve())
    raise SystemExit(f"No fixture {name}")


def measure(pin, fixtures, jobs=3):
    script = Path(__file__).with_name("coverage.lua")
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        unpack(pin, root)
        def one(fixture):
            done = subprocess.run([sys.executable, "-B", "-c",
                "import sys; sys.path.insert(0, sys.argv[1]); from runtime import run; "
                "sys.stdout.buffer.write(run(sys.argv[2], sys.argv[3], '../runtime/lua51.dll').encode())",
                str(script.parent), script.name, resolve(fixture)], cwd=root / "src", capture_output=True,
                timeout=3600)
            if done.returncode:
                raise SystemExit(f"coverage.lua failed on {fixture}:\n{done.stderr.decode(errors='replace')[-2000:]}")
            result = defaultdict(lambda: defaultdict(list))
            for line in done.stdout.decode().splitlines():
                phase, file, number = line.split("\t")
                result[phase][file].append(int(number))
            print(fixture, "measured", flush=True)
            return fixture, {phase: dict(files) for phase, files in result.items()}
        with ThreadPoolExecutor(jobs) as pool:
            return dict(pool.map(one, fixtures))


def section_lines(sections):
    """{section name: (file, set of line numbers)} for every section."""
    return {entry["name"]: (Path(entry["file"]).name, set(range(entry["lines"][0], entry["lines"][1] + 1)))
            for entry in sections["sections"]}


def summary(results, sections, phase="calc"):
    live = next(iter(results.values()))["live"]
    rows = []
    for name, (file, lines) in section_lines(sections).items():
        alive = lines & set(live.get(file, []))
        reached = set()
        for result in results.values():
            reached |= set(result.get(phase, {}).get(file, [])) & alive
        rows.append((name, len(alive), len(reached)))
    return rows


def main():
    sections_path, out, *names = sys.argv[1:]
    sections = json.loads(Path(sections_path).read_text(encoding="utf-8"))
    if not names:
        names = sorted({p.stem for folder in FOLDERS for p in Path(folder).glob("*.xml")}) + ["minion"]
    results = measure(sections["pin"], names)
    Path(out).write_text(json.dumps(results), encoding="utf-8")
    for name, alive, reached in summary(results, sections):
        print(f"{name:20} {reached:5}/{alive:5} {100 * reached / max(alive, 1):5.1f}%")


if __name__ == "__main__":
    main()
