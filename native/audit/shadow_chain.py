"""Compares native/src/calc/chain.rs with calcs.perform to the end of calcs.offence, for the base
build of every synthetic fixture, prepared like a ranking in the app (shadow_chain.lua). The whole state is compared after
each part, with and without the estimations. Run from the root after a release build. Exit 1 on a difference, on a planted
wrong state that the comparison misses, on a part that was not compared, or if a base is refused for another reason than OFF
says."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import sys

import slots

ROOT = Path(__file__).resolve().parents[2]
# Why Rust does not calculate offence for a base, without and with the estimations. Once it does, add the build to
# CHECKED of the part checks. Until then only defence compares MinionDamage and OtherWeaponSet with Lua.
OFF = {
    "Exposures": ("nested environment",) * 2,
    "ForcedReservation": ("chain: preDamageFunc of the skill",) * 2,
    "MindOverMatter": (None, "refused: damage is taken from allies"),
    "Minion": ("the build has a minion",) * 2,
    "MinionDamage": ("the build has a minion",) * 2,
    "OtherWeaponSet": ("nested environment",) * 2,
    "PlagueBearer": ("chain: the main skill has a trigger config",) * 2,
}
# The parts, as numbered in chain.rs. Part 4 is the one of the estimations.
PARTS = ("1 2 3 5 6 7 8 9 10 11 12", "1 2 3 4 5 6 7 8 9 10 11 12")
# The wrong states after each part
PLANTED = 10


def expected(name):
    """The lines of a fixture"""
    lines = []
    for estimations, parts in enumerate(PARTS):
        off = OFF.get(name, (None, None))[estimations]
        count = len(parts.split()) * PLANTED
        what = f"off | {off}" if off else f"compared | parts {parts} | 0 differences | {count} of {count} planted ones reported"
        lines.append(f"{name} {'with' if estimations else 'without'} estimations | {what}")
    return lines


def fixtures():
    folders = ("fixtures", "shadow-fixtures", "exposure-fixtures", "chain-builds")
    return {path.stem: path for folder in folders for path in (ROOT / "native/audit" / folder).glob("*.xml")}


def accepted(body):
    """Whether a log shows a whole run"""
    lines = [line for name in sorted(fixtures()) for line in expected(name)]
    return body.splitlines() == [*lines, "Chain validated"]


def child(name, estimations):
    import runtime

    path = fixtures()[name]
    os.chdir(ROOT / "src")
    print(runtime.run("shadow_chain.lua", f"{path}\x1e{estimations}", library="../runtime/lua51.dll"), flush=True)


def launch(job):
    env = dict(os.environ, POB_NATIVE_RANKING="1", POB_STRICT_RELOAD="1")
    env.pop("POB_BOUNDARY_HOOK", None)
    run = slots.run([sys.executable, "-B", __file__, "--child", *job], env=env, capture_output=True, text=True, errors="replace")
    return run.stdout.strip() if not run.returncode else f"FAILED exit {run.returncode:#x} {run.stderr[-1500:]}"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("fixtures", nargs="*")
    parser.add_argument("--jobs", type=int, default=slots.jobs(3))
    parser.add_argument("--child", nargs=2, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.child:
        child(*args.child)
        return 0
    names = args.fixtures or sorted(fixtures())
    jobs = [(name, str(estimations)) for name in names for estimations in (0, 1)]
    failed = []
    with ThreadPoolExecutor(args.jobs) as pool:
        for (name, estimations), out in zip(jobs, pool.map(launch, jobs)):
            line = f"{name} {'with' if estimations == '1' else 'without'} estimations | "
            print(line + out, flush=True)
            if line + out != expected(name)[int(estimations)]:
                failed.append(line)
    for line in failed:
        print("FAILED", line)
    if not failed and not args.fixtures:
        print("Chain validated")
    return int(bool(failed))


if __name__ == "__main__":
    sys.exit(main())
