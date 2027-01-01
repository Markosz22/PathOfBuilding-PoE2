"""Synthetic fixtures only. Node Power rankings as in the app, with
POB_NATIVE_RANKING=1 against pure Lua rankings (native/audit/ranking.lua).

  python native/audit/ranking.py --validate dps  a part of the gate's jobs (validate_jobs)
  python native/audit/ranking.py Conversion --modes check
  python native/audit/ranking.py LargeTree --time 5     switch off and on, alternating
  python native/audit/ranking.py LargeTree --measure    refused keys in the main state and the workers

One process per fixture and mode, since the DLL and NativePower read the
environment at load. Each process uses POB_POWER_THREADS workers.
"""
import argparse
import ctypes as c
import os
import statistics
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).parent))
from fingerprint import POOL_FALLBACKS  # noqa: E402
from shadow_boundary import NONE_SERVED, VALIDATE  # noqa: E402
import runtime  # noqa: E402
import slots  # noqa: E402

# Edits need a socket group outside weapon set 1 and weapon set nodes
EDIT_FIXTURES = ["WeaponSetNodes"]
SELFCHECK_FIXTURES = ["Equipped"]
LIFECONV_FIXTURES = ["MixedPools"]
CANCEL_FIXTURES = ["LargeTree"]
ROUTE_FIXTURES = ["LargeTree", "Equipped", "Fireball"]
CHAINMOD_FIXTURES = ["LargeTree", "Equipped"]
# Mode chain: candidates, served ones, served ones without the estimations, served ones with calcs.offence, compared values,
# candidates whose skills were compared with the base, and candidates that change a stat of calcs.offence. A change that serves
# more or fewer candidates changes these on purpose.
CHAIN_COUNTS = {
    "Ailments": (7094, 7065, 7067, 7067, 212040, 1178, 3083),
    "ArmourRecoup": (7094, 7065, 7067, 7067, 211788, 1177, 1198),
    "BlockCaps": (7098, 7069, 7071, 7071, 212328, 1180, 2485),
    "BlockRecently": (7095, 7066, 7068, 7068, 212040, 1178, 1255),
    "BoostedSlam": (7098, 7069, 7071, 7071, 212328, 1180, 2835),
    "BowArrows": (7098, 7069, 7071, 7071, 212508, 1181, 3035),
    "CastOnCrit": (7100, 7071, 7073, 7073, 212328, 1180, 107),
    "Chained": (7098, 7069, 7071, 7071, 212508, 1181, 2010),
    "ChargesBuffs": (7098, 7069, 7071, 7071, 211968, 1178, 2589),
    "ChargesUsed": (7077, 7048, 7050, 7050, 211248, 1174, 1729),
    "Conversion": (7098, 7069, 7071, 7071, 212508, 1181, 2727),
    "DotCull": (7100, 7071, 7073, 7073, 212328, 1180, 1916),
    "DualWield": (7098, 7069, 7071, 7071, 212328, 1180, 3011),
    "EnemyMods": (7073, 7034, 7036, 7036, 210528, 1170, 1311),
    "Equipped": (7098, 7056, 7058, 7058, 211680, 1176, 1055),
    "EquippedAnoint": (7098, 7056, 7058, 7058, 211680, 1176, 1055),
    "Fireball": (7103, 7074, 7076, 7076, 212220, 1179, 1904),
    "ForcedReservation": (7100, 7071, 7073, 0, 113208, 0, 0),
    "Grenade": (7098, 7069, 7071, 7071, 211968, 1178, 2836),
    "InoculationReservation": (7101, 7072, 7074, 7074, 212508, 1181, 997),
    "LargeTree": (7015, 6986, 6988, 6988, 209700, 1165, 1640),
    "Leech": (7098, 7069, 7071, 7071, 212508, 1181, 1496),
    "LifeReservation": (7100, 7071, 7073, 7073, 212328, 1180, 2334),
    "ManaConversion": (7098, 7077, 7079, 7079, 212688, 1182, 1018),
    "MindOverMatter": (7106, 0, 7079, 7079, 127332, 1179, 825),
    "MixedPools": (7098, 7077, 7079, 7079, 212688, 1182, 1018),
    "NodeOrder": (7098, 7069, 7071, 7071, 212328, 1180, 1085),
    "Party": (7015, 6986, 6988, 6988, 209700, 1165, 1645),
    "PlagueBearer": (7098, 7069, 7071, 0, 113304, 0, 0),
    "ProsperoNode": (7118, 7066, 7068, 7068, 211320, 1174, 1100),
    "RageOnce": (7103, 7074, 7076, 7076, 212220, 1179, 1048),
    "RageSlows": (7114, 7082, 7084, 7084, 212328, 1180, 1279),
    "Recovery": (7099, 7070, 7072, 7072, 212220, 1179, 895),
    "Reservation": (7109, 7080, 7082, 7082, 212868, 1183, 1019),
    "ResourceConversion": (7098, 7069, 7071, 7071, 212328, 1180, 2333),
    "RitualistRing": (7120, 7067, 7069, 7069, 212220, 1179, 1067),
    "SealedSpell": (7098, 7069, 7071, 7071, 212328, 1180, 2323),
    "SideMinion": (7131, 7100, 7102, 7102, 212760, 1182, 2616),
    "SkillNode": (7124, 7080, 7082, 7082, 212220, 1179, 1087),
    "StepRefusals": (7076, 7047, 7049, 7049, 211860, 1177, 1590),
    "TimeLost": (7099, 0, 0, 0, 0, 0, 0),
    "TotemReservation": (7098, 7067, 7069, 7069, 212148, 1179, 222),
    "TotemTrap": (7098, 7067, 7069, 7069, 211788, 1177, 219),
    "WarcrySkill": (7098, 7069, 7071, 7071, 212328, 1180, 486),
    "WardConversion": (7098, 7069, 7071, 7071, 212328, 1180, 2807),
    "WeaponSetNodes": (7124, 7079, 7081, 7081, 212220, 1179, 1087),
}
# Why the main skill of a fixture cannot be calculated in Rust
CHAIN_OFFENCE_OFF = {
    "ForcedReservation": "chain: preDamageFunc of the skill",
    "PlagueBearer": "chain: the main skill has a trigger config",
}
# Mode chainmods: the same counts with counters of allocated passives, with Exposure and with Decay
CHAINMOD_COUNTS = {
    "Equipped": (
        (7098, 7056, 7058, 7058, 211680, 1176, 1055),
        (7098, 7056, 7058, 7058, 211680, 1176, 1073),
        (7098, 7028, 7030, 7030, 210780, 1171, 508),
    ),
    "LargeTree": (
        (7015, 6986, 6988, 6988, 209700, 1165, 1640),
        (7015, 6986, 6988, 6988, 209700, 1165, 1658),
        (7015, 6959, 6961, 6961, 208800, 1160, 1176),
    ),
}
# What it says about a node that got one more modifier
CHAIN_CONTROLS = (
    "control Damage | Rust serves it | Lua changes nothing",
    "control DecayInflicted | Rust serves it | Lua changes nothing",
    "control DecayInflictedPerSecond | Rust serves it | Lua changes nothing",
    "control EnemyAlwaysDecayed | Rust serves it | Lua changes nothing",
    "control GemProperty | Rust read_name | Lua changes main base rows, main skillData, other base rows, other skillData, packed main base rows, packed main skillData, packed other base rows, packed other skillData",
    "control ExtraSkillMod | Rust read_name | Lua changes main base rows, other base rows, packed main base rows, packed other base rows",
    "control SkillData | Rust read_name | Lua changes main skillData, other skillData, packed main skillData, packed other skillData",
)
# Rankings by the stats of the chain, after clicks
# Leech has no skill in Full DPS
STATS_FIXTURES = ["LargeTree", "Equipped", "WeaponSetNodes", "CastOnCrit", "Leech"]
# Fixtures without a skill in Full DPS
NO_FULL_DPS = {"Leech", "ManaConversion", "MixedPools"}
# Builds for mode chain and shadow_chain.py alone, in native/audit/chain-builds: one with minions beside the main skill and an ascendancy,
# and LargeTree with everything that party members can give
CHAIN_BUILDS = ["SideMinion", "Party"]
# Parallel processes of --validate, each with one worker thread
VALIDATE_PROCESSES = 4


def pool_fallback_message(name):
    """The console line of a ranking of a fixture in POOL_FALLBACKS: its pool
    step is off, so Rust serves no final value and the ranking takes today's route."""
    reason = POOL_FALLBACKS[name][0]
    return (f"console: Node Power: no Rust ranking for this build (a recomputed step is off "
            f"(pools:declined native fallback {reason})). Using workers.")


PARTS = ("ranking", "totals", "dps")


def validate_jobs(part):
    """The jobs of --validate in log order, about the same work in each part. gate.validate_ranking expects exactly these."""
    if part == "totals":
        return [(n, "chain") for n in [*VALIDATE, *CHAIN_BUILDS]] + [(n, "chainmods") for n in CHAINMOD_FIXTURES]
    if part == "dps":
        return [(n, mode) for mode in ("skips", "dps") for n in VALIDATE]
    return ([(n, "check") for n in VALIDATE] + [(n, "edits") for n in EDIT_FIXTURES]
            + [(n, mode) for n in SELFCHECK_FIXTURES for mode in ("selfcheck", "errors")]
            + [(n, mode) for n in CANCEL_FIXTURES for mode in ("cancel", "frame")]
            + [(n, "routes") for n in ROUTE_FIXTURES] + [(n, "lifeconv") for n in LIFECONV_FIXTURES]
            + [(n, "stats") for n in STATS_FIXTURES])


def fixtures():
    folders = ("fixtures", "shadow-fixtures", "chain-builds")
    return {p.stem: p.resolve() for d in folders for p in (root / "native/audit" / d).glob("*.xml")}


def child(path, mode):
    runtime.report_crash()
    os.chdir(root / "src")
    lua = c.CDLL(str(root / "runtime/lua51.dll"))
    lua.luaL_newstate.restype = c.c_void_p
    lua.lua_tolstring.restype = c.c_char_p
    state = c.c_void_p(lua.luaL_newstate())
    try:
        lua.luaL_openlibs(state)
        if lua.luaL_loadfile(state, b"../native/audit/ranking.lua"):
            raise SystemExit(lua.lua_tolstring(state, -1, None).decode(errors="replace"))
        lua.lua_pushstring(state, (str(path) + "\x1e" + mode).encode())
        if lua.lua_pcall(state, 1, 1, 0):
            raise SystemExit("FAIL " + lua.lua_tolstring(state, -1, None).decode(errors="replace"))
        print(lua.lua_tolstring(state, -1, None).decode(errors="replace"), flush=True)
    finally:
        lua.lua_close(state)


def spawn(name, mode, native=True, threads=1):
    env = dict(os.environ, POB_POWER_THREADS=str(threads), POB_STRICT_RELOAD="1")
    env.pop("POB_BOUNDARY_HOOK", None)
    if native:
        env["POB_NATIVE_RANKING"] = "1"
    else:
        env.pop("POB_NATIVE_RANKING", None)
    run = slots.run([sys.executable, __file__, "--child", name, mode], env=env, capture_output=True, text=True)
    return run.returncode, (run.stdout + run.stderr).strip()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("fixtures", nargs="*")
    parser.add_argument("--modes", default="check")
    parser.add_argument("--validate", choices=PARTS)
    parser.add_argument("--jobs", type=int, default=2, help="Parallel processes, one worker thread each")
    parser.add_argument("--time", type=int, metavar="RUNS", help="Fresh Life ranking, switch off and on, alternating")
    parser.add_argument("--measure", action="store_true", help="Refused keys in the main state, then the workers")
    parser.add_argument("--threads", type=int, default=3, help="Worker threads for --time")
    parser.add_argument("--child", nargs=2, help=argparse.SUPPRESS)
    args = parser.parse_args()
    found = fixtures()
    if args.child:
        child(found[args.child[0]], args.child[1])
        return 0
    if args.time:
        for name in args.fixtures:
            samples, last = {False: [], True: []}, {}
            for _ in range(args.time):
                for native in (False, True):
                    code, out = spawn(name, "time", native, args.threads)
                    if code:
                        print(f"FAIL {name} time: {out}")
                        return 1
                    line = next(x for x in out.splitlines() if x.startswith("time "))
                    samples[native].append(float(line.split()[1]))
                    last[native] = line
            for native in (False, True):
                s = samples[native]
                print(f"{name} switch {'on ' if native else 'off'} | median {statistics.median(s):.0f} ms"
                      f" | range {min(s):.0f}-{max(s):.0f} ms | runs {len(s)} | last: {last[native]}", flush=True)
        return 0
    if args.measure:
        for name in args.fixtures:
            for side in ("main", "workers"):
                code, out = spawn(name, "measure:" + side, True, args.threads)
                print(out if not code else f"FAIL {name} measure {side}: {out}", flush=True)
        return 0
    if args.validate:
        jobs, args.jobs = validate_jobs(args.validate), slots.jobs(VALIDATE_PROCESSES)
    else:
        jobs = [(n, m) for n in (args.fixtures or VALIDATE) for m in args.modes.split(",")]
    failed = 0
    # The longest jobs start first; the log keeps the job order
    slow = {"LargeTree": 0, "WeaponSetNodes": 1}
    with ThreadPoolExecutor(args.jobs) as pool:
        started = {job: pool.submit(spawn, *job) for job in sorted(jobs, key=lambda j: slow.get(j[0], 2))}
        for (name, mode), (code, out) in ((job, started[job].result()) for job in jobs):
            ok = code == 0 and "FAIL" not in out
            if ok and mode == "check":
                served = [line for line in out.splitlines() if "exact" in line]
                rust = sum(" nodes rust " in line for line in served)
                # Fixtures refused as a whole stay on today's route, the others serve every stat
                if name in POOL_FALLBACKS:
                    console = [line for line in out.splitlines() if line.startswith("console: ")]
                    rankings = 6 + sum("| paths none" not in line for line in served)
                    ok = (len(served) == 6 and console == [pool_fallback_message(name)] * rankings
                          and all(line.count(" workers served=0 refused=0 ") + line.count("| paths none") == 2
                                  for line in served))
                elif name in NONE_SERVED:
                    ok = len(served) == 6 and all(line.count(" served=0 ") + line.count("| paths none") == 2
                                                  for line in served)
                else:
                    ok = rust == len(served) == 6 and all(" served=0 " not in line.split("| paths")[0] for line in served)
                if not ok:
                    out += "\nFAIL unexpected route or nothing served"
            failed += not ok
            print(f"== {name} {mode} {'ok' if ok else 'FAILED'} (exit {code})\n{out}", flush=True)
    print(f"{len(jobs) - failed}/{len(jobs)} passed")
    return int(failed > 0)


if __name__ == "__main__":
    sys.exit(main())
