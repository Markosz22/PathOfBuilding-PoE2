"""Compare the native application with a clean upstream source and runtime in separate processes.

  python -B native/audit/compare.py             every build, with the unchanged official version
  python -B native/audit/compare.py deviations  the builds of the approved deviations
"""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import difflib
import faulthandler
import hashlib
from itertools import islice
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile

import deviations
from drift import unpack
import slots
from runtime import run


FIXTURES = ("Fireball", "minion", "Conversion", "Leech", "MixedPools", "LargeTree", "Equipped", "PlagueBearer",
            # Synthetic defence builds from make_fixtures.py.
            "ArmourRecoup", "ChargesBuffs", "ForcedReservation", "LifeReservation", "MindOverMatter", "Recovery", "Reservation",
            "TotemReservation",
            # Chained conversion, from deviations.py. Its amounts depended on hash order until upstream cce19dded.
            "Chained")
# Written into every upstream copy
REVISION = "revision.txt"


def snapshot(root, fixture, native, script="snapshot.lua", turn=0):
    """turn tells launches with the same inputs apart. Hash order can differ between them."""
    if slots.REUSE not in os.environ or native or Path(root).resolve() == Path.cwd().resolve():
        return launch(root, fixture, native, script)
    here = Path(__file__).parent
    source = Path(fixture.split("|")[0].removeprefix("launch:"))
    # What identifies the upstream copy: its revision and the files that deviations.py changes
    inputs = [Path(root, REVISION), *(Path(root, entry["file"]) for entry in deviations.DEVIATIONS),
              here / script, here / "link_order.lua", here / "runtime.py", here / "drift.py", Path(__file__)]
    parts = [path.read_bytes() for path in inputs]
    parts += [source.read_bytes() if source.is_file() else b"", fixture.encode(), str(turn).encode()]
    return slots.reuse(parts, lambda: launch(root, fixture, native, script))


def launch(root, fixture, native, script):
    env = {k: v for k, v in os.environ.items() if not k.startswith("POB_") and k != "CI"}
    if native:
        env["POB_POWER_THREADS"] = "4"
        env["POB_STRICT_RELOAD"] = "1"
    args = [sys.executable, "-B", str(Path(__file__).resolve()), "--snapshot", fixture, script]
    run = slots.run(args, cwd=root, env=env, capture_output=True, timeout=600)
    if run.returncode:
        tree = "fork" if Path(root).resolve() == Path.cwd().resolve() else "upstream"
        name = Path(fixture.split("|")[0].removeprefix("launch:")).stem
        if script == "snapshot.lua" and not fixture.startswith("launch:") and fixture != "route-inventory":
            try:
                validate_snapshot(name, run.stdout)
                complete = "complete"
            except SystemExit as error:
                complete = f"incomplete: {error}"
        else:
            complete = "not checkable for this script"
        print(f"Snapshot child failed: tree {tree}, fixture {fixture}, script {script}, exit 0x{run.returncode & 0xFFFFFFFF:08X}, "
              f"stdout {len(run.stdout)} bytes, {complete}. Full stderr:", flush=True)
        print(run.stderr.decode(errors="replace"), flush=True)
        raise subprocess.CalledProcessError(run.returncode, args, run.stdout, run.stderr)
    return run.stdout


def validate_snapshot(name, data):
    outputs = {b"MAIN", b"CALCS", b"settledMAIN", b"settledCALCS"}
    sections = outputs | {b"CombinedDPS", b"combined", b"Life", b"FullDPS", b"TotalEHP", b"PhysicalTakenHit", b"again"}
    if name == "minion":
        sections.add(b"MinionLife")
    if name in ("Equipped", "TimeLost"):
        sections.add(b"initialLife")
    rankings = sections - outputs
    seen = set()
    scores = set()
    for line in data.splitlines():
        key, _, value = line.rpartition(b"=")
        if not re.fullmatch(rb"[0-9a-f]{16}|true|false|s:(?:[0-9a-f]{2})*", value):
            raise SystemExit(f"{name}: malformed snapshot record {line!r}")
        if key in seen:
            raise SystemExit(f"{name}: duplicate snapshot key {key!r}")
        seen.add(key)
        section, _, field = key.partition(b".")
        if section in rankings and re.fullmatch(rb"[0-9a-f]{16}", value):
            if re.fullmatch(rb"\d+\.singleStat", field):
                scores.add(section)
        if field and section in outputs:
            sections.discard(section)
    for stat in rankings & scores:
        if all(stat + b".max." + key in seen for key in
               (b"singleStat", b"offence", b"defence", b"offencePerPoint", b"defencePerPoint")):
            sections.discard(stat)
    if sections:
        raise SystemExit(f"{name}: missing output or ranking sections {sorted(sections)}")


def launches(root, fixture, native, count):
    with ThreadPoolExecutor(slots.jobs(4)) as pool:
        return set(pool.map(lambda turn: snapshot(root, "launch:" + fixture, native, turn=turn), range(count)))


def candidate_launches(root, fixture, entry, count):
    """Serial outputs of the paths to an entry's candidate targets, one set per fresh launch."""
    target = fixture + "|" + ",".join(map(str, entry["candidates"]))
    with ThreadPoolExecutor(slots.jobs(4)) as pool:
        return set(pool.map(lambda turn: snapshot(root, target, False, "node_order.lua", turn), range(count)))


def check_coverage():
    """Every fixture needs a comparison, so dropping a deviation entry cannot pass unnoticed."""
    fixtures = {path.stem for path in Path("native/audit/fixtures").glob("*.xml")}
    unused = fixtures - set(FIXTURES) - set(deviations.FIXTURES)
    if unused:
        raise SystemExit(f"Fixtures without a comparison: {', '.join(sorted(unused))}. Restore the deviation entry.")


def check_deviation_builds():
    """Approved differences only. Each must be exercised by its own build."""
    check_coverage()
    seen = set()
    for name in deviations.FIXTURES:
        data = Path("native/audit/fixtures", name + ".xml").read_bytes()
        if data in seen:
            raise SystemExit(f"{name}: each deviation needs its own build")
        seen.add(data)


@contextmanager
def official():
    """A copy of the pinned official version"""
    rev = Path("native/upstream.sha").read_text().strip()
    with tempfile.TemporaryDirectory() as folder:
        unpack(rev, folder)
        Path(folder, REVISION).write_text(rev)
        yield Path(folder)


def compare_deviation(entry):
    """Works in its own copy of upstream, since it takes the change out again."""
    with official() as upstream:
        deviations.apply(upstream)
        name = entry["fixture"]
        fixture = str(Path("native/audit/fixtures", name + ".xml").resolve(strict=True))
        actual = snapshot(Path.cwd(), fixture, True)
        validate_snapshot(name, actual)
        if snapshot(upstream, fixture, False) != actual:
            raise SystemExit(f"{name}: native result differs from upstream with the approved changes")
        results = launches(Path.cwd(), fixture, True, 12) | launches(upstream, fixture, False, 12)
        if len(results) != 1:
            raise SystemExit(f"{name}: {len(results)} different results across launches")
        paths = None
        if "candidates" in entry:
            paths = candidate_launches(Path.cwd(), fixture, entry, 12) | candidate_launches(upstream, fixture, entry, 12)
            if len(paths) != 1:
                raise SystemExit(f"{name}: {len(paths)} different candidate results across launches")
        # Without this entry the build must change. Hash order varies per launch,
        # so upstream can show the approved result in some of them.
        deviations.swap(upstream, entry, "new", "old")
        if (snapshot(upstream, fixture, False) == actual and launches(upstream, fixture, False, 24) == results
                and (paths is None or candidate_launches(upstream, fixture, entry, 24) == paths)):
            raise SystemExit(f"{name}: no difference without {entry['name']}. Review or remove the deviation.")
    return f"{name} {len(actual.splitlines())} exact fields with approved deviation, 24 identical launches {hashlib.sha256(actual).hexdigest()}"


def compare_fixture(upstream, name):
    fixture = "minion" if name == "minion" else str(
        Path("native/audit/fixtures", name + ".xml").resolve(strict=True))
    expected = snapshot(upstream, fixture, False)
    validate_snapshot(name, expected)
    actual = snapshot(Path.cwd(), fixture, True)
    if not expected or actual != expected:
        diff = difflib.unified_diff(expected.decode().splitlines(), actual.decode().splitlines(),
                                    "upstream", "native", n=0)
        raise SystemExit(name + " failed\n" + "\n".join(islice(diff, 30)))
    return f"{name} {len(actual.splitlines())} exact fields {hashlib.sha256(actual).hexdigest()}"


def compare(part="builds"):
    """gate.py expects the number of routes that bench.py covers too."""
    check_deviation_builds()
    if part == "deviations":
        with ThreadPoolExecutor(len(deviations.DEVIATIONS)) as pool:
            for line in pool.map(compare_deviation, deviations.DEVIATIONS):
                print(line, flush=True)
        return
    if part != "builds":
        raise SystemExit(__doc__)
    with official() as upstream, ThreadPoolExecutor(slots.jobs(4)) as pool:
        print(int(snapshot(upstream, "route-inventory", False)), "upstream route targets per set", flush=True)
        for line in pool.map(lambda name: compare_fixture(upstream, name), FIXTURES):
            print(line, flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--snapshot"]:
        os.chdir("src")
        # A crash prints the exception code and, on the main thread, Python's stack. On a success the parent drops that
        # output: it also holds every LuaJIT error throw (0xE24C4A02), which pcall catches. Not for all threads
        # (PYTHONFAULTHANDLER=1): a throw in a pool thread then reads the main thread's stack, and crashes if that
        # thread is just ending Python (4 of 80 launches).
        faulthandler.enable(all_threads=False)
        sys.stdout.buffer.write(run(sys.argv[3], sys.argv[2], "../runtime/lua51.dll").encode())
        sys.stdout.flush()
        print("Snapshot written, ending Python", file=sys.stderr, flush=True)
    else:
        compare(*sys.argv[1:])
