"""Run the Windows development build's LuaJIT directly, including its Lua extensions."""
import argparse
import ctypes as c
import os
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("xml", nargs="?", type=Path, help="Build XML or a directory of builds for --reference")
mode = parser.add_mutually_exclusive_group()
mode.add_argument("--search", nargs=2, metavar=("STAT", "POINTS"))
mode.add_argument("--hit-sweep", type=int, metavar="COUNT")
mode.add_argument("--routes", action="store_true", help="Compare weapon-set paths across the entire passive tree")
mode.add_argument("--slots", action="store_true", help="Compare worker equipment plans on synthetic snapshots")
mode.add_argument("--store", choices=("random", "replay", "all"), help="Compare native modifier queries with the pinned Lua classes")
parser.add_argument("--verify-search", action="store_true")
parser.add_argument("--reference", metavar="REV", help="Run serial calculations from a trusted local Git revision")
args = parser.parse_args()
if args.slots:
    if not args.reference or args.xml:
        parser.error("--slots requires --reference and uses its own synthetic builds")
    os.environ["POB_BENCH_SLOTS"] = "1"
if args.store:
    if not args.reference or args.xml:
        parser.error("--store requires --reference and uses its own builds")
    os.environ["POB_STORE_MODE"] = args.store
if args.reference:
    commit = subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", args.reference + "^{commit}"],
        cwd=root, text=True,
    ).strip()
if args.xml and args.xml.is_dir():
    if not args.reference or args.search or args.verify_search or os.environ.get("POB_BENCH_EXPORT"):
        parser.error("A directory requires --reference and cannot be used with search or export")
    builds = sorted(path for path in args.xml.glob("*.xml") if path.is_file())
    if not builds:
        parser.error(f"No XML builds in {args.xml}")
    # Each process owns its worker pool, caches and serial reference classes.
    failed = []
    for index, path in enumerate(builds, 1):
        print(f"[{index}/{len(builds)}] {path}", flush=True)
        if subprocess.run([sys.executable, __file__, "--reference", commit, str(path.resolve())]).returncode:
            failed.append(path)
    print(f"{len(builds) - len(failed)}/{len(builds)} builds passed")
    for path in failed:
        print(f"Failed: {path}")
    sys.exit(int(bool(failed)))
if os.environ.get("POB_BENCH_EXPORT") and Path(os.environ["POB_BENCH_EXPORT"]).exists():
    parser.error("Choose an unused path for POB_BENCH_EXPORT")
if os.environ.get("POB_BENCH_EXPORT"):
    os.environ["POB_BENCH_EXPORT"] = str(Path(os.environ["POB_BENCH_EXPORT"]).resolve())
if args.xml:
    os.environ["POB_BENCH_XML"] = str(args.xml.resolve(strict=True))
if args.routes:
    os.environ["POB_BENCH_ROUTES"] = "1"
if args.search:
    os.environ["POB_SEARCH_STAT"], os.environ["POB_SEARCH_POINTS"] = args.search
if args.verify_search:
    if not args.search:
        parser.error("--verify-search requires --search")
    os.environ["POB_VERIFY_SEARCH"] = "1"
os.environ.setdefault("POB_POWER_THREADS", "4")
if not os.environ["POB_POWER_THREADS"].isdecimal() or int(os.environ["POB_POWER_THREADS"]) < 1:
    parser.error("POB_POWER_THREADS must be a positive integer")
if args.hit_sweep is not None:
    if args.hit_sweep < 1:
        parser.error("--hit-sweep needs a positive count")
    os.environ["POB_SWEEP_COUNT"] = str(args.hit_sweep)
    os.environ["POB_SWEEP_THREADS"] = os.environ.pop("POB_POWER_THREADS")
if args.store:
    os.environ["POB_POWER_THREADS"] = "0"  # Record every query of a serial calculation
sys.path.insert(0, str(root / "native/audit"))
from runtime import report_crash

report_crash()
os.chdir(root / "src")
lua = c.CDLL(str(root / "runtime/lua51.dll"))
lua.luaL_newstate.restype = c.c_void_p
lua.lua_tolstring.restype = c.c_char_p
state = c.c_void_p(lua.luaL_newstate())
if not state:
    raise MemoryError()
try:
    lua.luaL_openlibs(state)
    if args.reference:
        print("Reference calculation modules from", commit, flush=True)
        modules = ("PassiveSpec",) if args.routes else (
            "ModStore", "ModDB", "ModList", "CalcSetup", "CalcPerform", "CalcDefence", "CalcOffence", "CalcTools", "Calcs")
        if args.slots:
            modules += ("PassiveSpec",)
        for module in modules:
            directory = "Classes" if module.startswith("Mod") or module == "PassiveSpec" else "Modules"
            source = subprocess.check_output(
                ["git", "show", f"{commit}:src/{directory}/{module}.lua"], cwd=root,
            )
            lua.lua_pushlstring(state, source, c.c_size_t(len(source)))
            lua.lua_setfield(state, -10002, ("reference" + module).encode("ascii"))  # LUA_GLOBALSINDEX
    if lua.luaL_loadfile(state, b"../native/bench.lua") or lua.lua_pcall(state, 0, 0, 0):
        raise SystemExit(lua.lua_tolstring(state, -1, None).decode(errors="replace"))
finally:
    lua.lua_close(state)
