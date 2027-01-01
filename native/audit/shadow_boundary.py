"""Shadow comparison of the overlay (snapshot.rs) and the boundary (boundary.rs). Run from the root after a release
build. Synthetic fixtures only. Each fixture runs twice, with the native
adapters and with every Lua calculation, under POB_SNAPSHOT_SHADOW=1 and
POB_BOUNDARY_SHADOW=1. Exit 1 on any overlay or boundary mismatch, on a Rust and
Lua refusal histogram that differ, on a failed capture (including the read
log completeness check), on fewer than six comparator self-tests, on a
recomputed step that Rust switched off because its base result differs from
the captured Lua value, on fewer served candidates than MIN_SERVED and MIN_STEPS, on
other enemy read classes than ENEMY_READS, on an unlisted raw `.mods` access
in a scope file, on a stale static raw read list (raw_reads.py --check), or on a capture without the
hook that serves other candidates or results than the hooked one. With --expect-mismatch, exit 1
if no run has a mismatch. --validate is the gate's entry point: every fixture
in both modes. It exits 1 if VALIDATE and the fixture folders differ, or if a
fixture serves no candidate unless NONE_SERVED explains why. The same goes for the
candidates that the overlay takes, and NONE_OVERLAID."""
import argparse
import os
import re
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import slots

# Every raw `.mods` access in the files that calcs.initEnv and calcs.perform
# run before calcs.defence. NativeBoundary's capture hook derives the names of
# the "raw" reads at run time (CS 781 for every thornsStats entry it reaches);
# "proxied" reads are also logged through the adapter proxy; the rest are
# writes, other tables or code after the boundary. The hook fails the capture
# on any other use of `.mods` before the boundary, in any file.
PINNED = {
    "src/Modules/CalcSetup.lua": {
        "wipeTable(env.modDB.mods)": "write",
        "wipeTable(env.enemyDB.mods)": "write",
        "wipeTable(env.minion.modDB.mods)": "write",
        "wipeTable(env.itemModDB.mods)": "write",
        "local mods = modDB.mods[stat]": "raw CS781",
        "for _, mod in ipairs(rune.mods) do": "item rune table",
        'if (not env.player.itemList["Weapon 1"]) and env.modDB.mods.Keystone then': "raw CS2324",
        "for _, keystone in ipairs(env.modDB.mods.Keystone) do": "raw CS2324",
    },
    "src/Modules/CalcPerform.lua": {
        'local source = modDB.mods["MaximumFrenzyChargesIsMaximumPowerCharges"][1].source': "raw CP1115",
        'local source = modDB.mods["MaximumEnduranceChargesIsMaximumFrenzyCharges"][1].source': "raw CP1124",
        'for _, mod in ipairs(val.mods(output["Current"..ailment])) do': "ailment function",
        "for k, mod in pairs(enemyDB.mods) do": "after the boundary (CP 3837)",
        '(v[1].type ~= "Condition" or (v[1].var and (enemyDB.mods["Condition:"..v[1].var] and enemyDB.mods["Condition:"..v[1].var][1].value) or v[1].varList and (enemyDB.mods["Condition:"..v[1].varList[1]] and enemyDB.mods["Condition:"..v[1].varList[1]][1].value)))': "after the boundary",
        'and (v[1].type ~= "Multiplier" or (enemyDB.mods["Multiplier:"..v[1].var] and enemyDB.mods["Multiplier:"..v[1].var][1].value)))) then': "after the boundary",
    },
    "src/Modules/CalcActiveSkill.lua": {},
    # P12 runs CalcDefence.lua 174-284 before the boundary with the Lua calculations
    "src/Modules/CalcDefence.lua": {
        "resourceList[i] = { name = res.name, defence = res.defence, mods = res.mods, modsTotal = res.modsTotal,": "resource name list",
        'local globalBase = modDB:Sum("BASE", nil, unpack(source.mods)) + source.globalBase': "resource name list, queried",
        "local globalOverride = modDB:Override(nil, unpack(source.mods))": "resource name list, queried",
        'local inc, more = calcLib.mods(modDB, nil, "AilmentThreshold")': "calcLib.mods, queried",
        'breakdown.slot(slot, source.name .. " to " .. target.name .. " conversion", { slotName = slot }, targetBase, nil, unpack(target.mods))': "breakdown",
        'breakdown.slot("Global", source.name .. " to " .. target.name .. " conversion", nil, targetBase, nil, unpack(target.mods))': "breakdown",
        'breakdown.slot("Conversion", source.name .. " to " .. target.name, nil, targetBase, nil, unpack(target.mods))': "breakdown",
        "local inc, more = calcLib.mods(modDB, { slotName = slot }, unpack(res.mods))": "resource name list, queried",
        "local inc, more = calcLib.mods(modDB, nil, unpack(res.mods))": "resource name list, queried",
    },
    "src/Modules/CalcTools.lua": {
        "local inc, more = calcLib.mods(modStore, cfg, ...)": "function name",
        "function calcLib.mods(modStore, cfg, ...)": "function name",
    },
    "src/Modules/Calcs.lua": {
        "surface.mods[#surface.mods + 1] = mod": "Full DPS surface",
        "return refSurface.metaStr == curSurface.metaStr and modListsEqual(refSurface.mods, curSurface.mods)": "Full DPS surface",
        "for modName, modList in pairs(actor.modDB.mods) do": "breakdown output",
        "for modName, modList in pairs(env.enemyDB.mods) do": "breakdown output",
    },
    "src/Modules/CalcTriggers.lua": {},
    "src/Modules/NativeDefence.lua": {
        "local direct = not db.parent and db.mods": "convertResources, in calcs.defence",
        "local base = db:Sum(\"BASE\", nil, unpack(source.mods))": "query",
        "local override = db:Override(nil, unpack(source.mods))": "query",
        "local mods = db.mods[name]": "proxied",
        # Inside the pool proxy call, but on the store's own table: the proxy does not see it
        'if (not skipBreakdown and actor.breakdown) or db.parent or db.mods["Multiplier:Level"] then': "raw ND206",
    },
    "src/Modules/NativeModifiers.lua": {
        "if breakdown or db.parent or db.mods.MaxBlockChanceModsApplyMaxResist then": "resistances, in calcs.defence",
        "local mods = db.mods[name]": "resistances and damage shifts, in calcs.defence and offence",
        "local mods = modDB.mods[name]": "damage reductions, in calcs.defence",
    },
    "src/Modules/NativeOffence.lua": {
        "if store.mods then": "offence",
        "for name in pairs(store.mods) do apply(lookup[name]) end": "offence",
        "local mods = store.mods[name]": "offence",
    },
}


# Lines that bound NativeBoundary's recomputed steps (attributeSite, poolSite, ENEMY_CALLS, CHARGE, MISC)
# and its ALLOWED_READERS site, by line number. An upstream edit that moves or
# changes one fails here until NativeBoundary.lua is reviewed with it.
ANCHORS = {
    "src/Modules/CalcPerform.lua": {
        438: "local function calculateAttributes(modDB, output, breakdown, condList)",
        465: "end",
        466: "-- Calculate attributes, and set conditions",
        696: "if not calcs.nativeActorAttributes(modDB, output, breakdown, condList) then",
        731: "-- Calculate Presence / Surrounded value and set condition",
        775: "local function applyEnemyModifiers(actor, clearCache)",
        781: 'for _, value in ipairs(actor.modDB:Tabulate(nil, nil, "EnemyModifier")) do',
        785: "enemyDB:AddMod(modLib.setSource(mod, source))",
        1088: "applyEnemyModifiers(actor)",
        999: 'if modDB:Flag(nil, "Chill") and actor ~= env.enemy then',
        1009: 'modDB:NewMod("ActionSpeed", "INC", effect, "Chill")',
        1011: 'modDB:NewMod("ActionSpeed", "INC", -effect * calcLib.mod(modDB, nil, "SlowEffectOnSelf"), "Chill")',
        1014: 'if modDB:Flag(nil, "Freeze") then',
        1016: 'modDB:NewMod("ActionSpeed", "INC", -effect, "Freeze")',
        1031: 'if modDB:Flag(nil, "Condition:CanGainRage") or modDB:Sum("BASE", nil, "RageRegen") > 0 then',
        1037: 'modDB:NewMod("Multiplier:RageEffect", "BASE", output.RageEffect, "Base")',
        1040: 'modDB:NewMod("Multiplier:Rage", "BASE", output.Rage, "Base")',
        1042: 'modDB:NewMod("Damage", "MORE", output.RageEffect, "Rage", ModFlag.Spell)',
        1044: 'modDB:NewMod("Damage", "MORE", output.RageEffect, "Rage", ModFlag.Attack)',
        1047: 'modDB:NewMod("Condition:HaveMaximumRage", "FLAG", true, "")',
        1051: "end",
        1105: "local function doActorCharges(env, actor)",
        1111: 'output.PowerChargesMin = m_max(modDB:Sum("BASE", nil, "PowerChargesMin"), 0)',
        1258: 'modDB.multipliers["SpiritCharge"] = output.SpiritCharges',
        1259: "end",
        3242: "doActorCharges(env, env.player)",
        3559: "doActorCharges(env, env.player)",
        3560: "doActorMisc(env, env.player)",
        1501: "applyEnemyModifiers(env.player, true)",
        2247: "local checkedAttributeValue = output[breakdownAttr] or 0",
        3618: "calcs.doActorLifeManaSpirit(env.player, true)",
    },
    "src/Modules/NativeDefence.lua": {
        103: "local function bindActorAttributes(lib)",
        183: "end",
        185: "local function bindActorPools(lib)",
    },
}


def check_anchors():
    moved = []
    for file, lines in ANCHORS.items():
        text = Path(file).read_text(encoding="utf-8").splitlines()
        for number, expected in lines.items():
            if number > len(text) or text[number - 1].strip() != expected:
                moved.append(f"{file}:{number}: expected {expected!r}")
    return moved


# Fixtures the gate requires, from fixtures/ and shadow-fixtures/
VALIDATE = ["Ailments", "ArmourRecoup", "BlockCaps", "BlockRecently", "BoostedSlam", "BowArrows", "CastOnCrit", "Chained",
            "ChargesBuffs", "ChargesUsed",
            "Conversion", "DotCull", "DualWield",
            "EnemyMods", "Equipped", "EquippedAnoint", "Fireball", "ForcedReservation", "Grenade", "InoculationReservation",
            "LargeTree", "Leech", "LifeReservation", "ManaConversion",
            "MindOverMatter", "Minion", "MinionDamage",
            "MixedPools", "NodeOrder", "OtherWeaponSet", "PlagueBearer", "ProsperoNode", "RageOnce", "RageSlows", "Recovery", "Reservation",
            "ResourceConversion", "RitualistRing", "SealedSpell", "SkillNode", "StepRefusals", "TimeLost", "TotemReservation", "TotemTrap",
            "WarcrySkill", "WardConversion", "WeaponSetNodes"]
# Fixture to the fewest candidates that must be served: all, those that change
# the player's EnemyModifier rows, and those of them that change an enemy
# bucket. The counts of the current port. Raise them with a new step, and lower
# one only with an explained new refusal.
MIN_SERVED = {
    "Ailments": (308, 39, 39), "ArmourRecoup": (67, 0, 0), "BlockCaps": (329, 39, 39), "BlockRecently": (409, 41, 41),
    "BoostedSlam": (323, 39, 39), "BowArrows": (337, 39, 39), "CastOnCrit": (326, 39, 39), "Chained": (337, 39, 39),
    "ChargesBuffs": (317, 46, 46), "ChargesUsed": (419, 41, 41), "Conversion": (337, 39, 39), "DotCull": (326, 39, 39),
    "DualWield": (323, 39, 39), "EnemyMods": (418, 380, 377), "Equipped": (408, 39, 39), "EquippedAnoint": (409, 39, 39),
    "Fireball": (407, 39, 39), "ForcedReservation": (326, 39, 39), "Grenade": (319, 46, 46),
    "InoculationReservation": (419, 39, 39), "LargeTree": (496, 42, 42), "Leech": (337, 39, 39),
    "LifeReservation": (326, 39, 39), "ManaConversion": (337, 39, 39), "MindOverMatter": (423, 40, 40),
    "MixedPools": (337, 39, 39), "NodeOrder": (329, 39, 39), "PlagueBearer": (337, 39, 39), "ProsperoNode": (409, 39, 39),
    "RageOnce": (388, 43, 43), "RageSlows": (412, 40, 40), "Recovery": (421, 42, 42), "Reservation": (350, 39, 39),
    "ResourceConversion": (324, 39, 39), "RitualistRing": (408, 39, 39), "SealedSpell": (324, 39, 39),
    "SkillNode": (410, 39, 39), "StepRefusals": (392, 40, 40), "TotemReservation": (296, 34, 34), "TotemTrap": (319, 46, 46),
    "WarcrySkill": (329, 39, 39), "WardConversion": (329, 39, 39), "WeaponSetNodes": (409, 39, 39),
}
# Fixture to the fewest served candidates that change what doActorCharges
# writes, that change what the Chill, Freeze and Rage blocks of doActorMisc
# write, that enter or leave one of those blocks, and that change Accuracy,
# which addWeaponBaseStats reads from the list of the equipped weapon only
MIN_STEPS = {
    "Ailments": (41, 29, 29, 27), "ArmourRecoup": (0, 2, 2, 1), "BlockCaps": (38, 29, 29, 3),
    "BlockRecently": (41, 32, 32, 22), "BoostedSlam": (38, 29, 29, 3), "BowArrows": (41, 29, 29, 27),
    "CastOnCrit": (38, 29, 29, 3), "Chained": (41, 29, 29, 27), "ChargesBuffs": (38, 72, 29, 25),
    "ChargesUsed": (38, 93, 29, 21), "Conversion": (41, 29, 29, 27), "DotCull": (38, 29, 29, 3),
    "DualWield": (38, 29, 29, 3), "EnemyMods": (38, 29, 29, 18), "Equipped": (38, 29, 29, 28),
    "EquippedAnoint": (38, 29, 29, 28), "Fireball": (40, 29, 29, 29), "ForcedReservation": (38, 29, 29, 3),
    "Grenade": (38, 29, 29, 25), "InoculationReservation": (38, 29, 29, 7), "LargeTree": (39, 29, 29, 29),
    "Leech": (41, 29, 29, 27), "LifeReservation": (38, 29, 29, 3), "ManaConversion": (41, 29, 29, 27),
    "MindOverMatter": (38, 30, 30, 5), "MixedPools": (41, 29, 29, 27), "NodeOrder": (38, 29, 29, 3),
    "PlagueBearer": (41, 29, 29, 27), "ProsperoNode": (38, 29, 29, 28), "RageOnce": (40, 33, 1, 16),
    "RageSlows": (39, 61, 0, 11), "Recovery": (38, 29, 29, 13), "Reservation": (38, 29, 29, 4),
    "ResourceConversion": (38, 29, 29, 3), "RitualistRing": (38, 29, 29, 28), "SealedSpell": (38, 29, 29, 3),
    "SkillNode": (38, 29, 29, 28), "StepRefusals": (37, 24, 0, 18), "TotemReservation": (38, 29, 29, 2),
    "TotemTrap": (38, 29, 29, 25), "WarcrySkill": (38, 29, 29, 3), "WardConversion": (39, 29, 29, 23),
    "WeaponSetNodes": (38, 29, 29, 28),
}
# Fixtures without an item in Weapon 1, and with one whose base is no weapon.
# The others have two item reads, and a wrong value for each and for the
# Accuracy of the weapon's list.
NO_WEAPON = {"Equipped", "EquippedAnoint", "Fireball", "LargeTree", "ManaConversion", "MixedPools", "NodeOrder", "ProsperoNode",
             "RitualistRing", "SkillNode", "WeaponSetNodes"}
SCEPTRE = {"CastOnCrit", "Conversion", "DotCull", "LifeReservation", "MindOverMatter", "RageOnce", "Recovery", "Reservation",
           "ResourceConversion", "SealedSpell"}
# How the enemy store reads of these names are classified, exactly: 1
# order-free, 2 dependent on the order. ActionSpeed has rows with tags.
ENEMY_READS = {"EnemyMods": "ActionSpeed=2,BlindEffect=1,Condition:Hindered=1"}
# Refused as a whole: minions, a nested environment and a radius jewel
NONE_SERVED = {"Minion", "MinionDamage", "OtherWeaponSet", "TimeLost"}
# The one of them whose radius jewel also refuses every candidate of the overlay
NONE_OVERLAID = {"TimeLost"}
# Candidates the hooked capture serves and the static one refuses at a raw
# read the hook did not see. Any other count fails, so a growing loss shows.
# Node 3188 raises PhysicalMin, which CS781 reads: alone, and in RageSlows also
# in a path.
STATIC_LOSS = {"RageSlows": 2, "Reservation": 1}
# Base-check self-test cases of the attribute step (NativeBoundary.lua)
ATTRIBUTE_BASE_TESTS = 3
# Those of doActorCharges and of the blocks of doActorMisc
CHARGE_BASE_TESTS = 3
MISC_BASE_TESTS = 2
# Fixtures whose player has EnemyModifier rows in the base
ENEMY_APPENDS = {"EnemyMods", "Leech"}


def recompute_failure(name, mode, recompute):
    """Every recomputed step stays on (attributes 1, pools 2, enemy modifiers
    4, charges 8, blocks of doActorMisc 16), except for a fixture in
    POOL_FALLBACKS: there the pool step is off for exactly its reason, in both
    modes. The self-test runs every case of the
    steps that are on: the enemy step has clearCache, and the first append
    where the base has one."""
    from fingerprint import POOL_FALLBACKS
    enemy = 2 if name in ENEMY_APPENDS else 1
    enemy += CHARGE_BASE_TESTS + MISC_BASE_TESTS
    if name not in POOL_FALLBACKS:
        return recompute["steps"] != "31" or int(recompute["baseTests"]) != ATTRIBUTE_BASE_TESTS + 1 + enemy
    reason, modifier = POOL_FALLBACKS[name]
    # Native mode: the adapter falls back before Rust sees the step. Lua mode:
    # Rust switches it off for the row at load.
    off = f"pools:declined native fallback {reason}" if mode == "native" else f"pools:row {modifier}"
    return recompute["steps"] != "29" or recompute["off"] != off or int(recompute["baseTests"]) != ATTRIBUTE_BASE_TESTS + enemy


def route_tests(name):
    """Wrong base values that B.routeTest finds on the way of a candidate."""
    if name in NONE_SERVED:
        return 0
    return 15 if name in NO_WEAPON else 16 if name in SCEPTRE else 19


def served_failure(name, served, enemy, steps):
    """The served counts do not fall below MIN_SERVED and MIN_STEPS."""
    minimum = MIN_SERVED.get(name, (0, 0, 0))
    counts = (served, int(enemy["step"]), int(enemy["changed"]))
    if any(count < least for count, least in zip(counts, minimum)) or name not in MIN_SERVED and name not in NONE_SERVED:
        print("served counts", counts, "below the minimum", MIN_SERVED.get(name))
        return True
    minimum = MIN_STEPS.get(name, (0, 0, 0, 0))
    counts = tuple(int(steps[key]) for key in ("chargesChanged", "miscChanged", "branched", "accuracy"))
    if any(count < least for count, least in zip(counts, minimum)):
        print("served step counts", counts, "below the minimum", minimum)
        return True
    return False


def static_loss(hooked, static, raw_pairs, hooked_names):
    """Compare per-candidate records ("set:ids" -> "s:<digest>" or "r:<reason>")
    of the hooked and the static capture. Every candidate the static list
    serves is served by the hooked capture with the same result. A candidate
    only the hooked capture serves must be refused by the static one as
    read_name at a raw-list site, for a name of that site that the hooked
    read set lacks. Returns the problems and the lost candidates."""
    problems, lost = [], []
    if hooked.keys() != static.keys():
        problems.append(f"candidate sets differ: {sorted(hooked.keys() ^ static.keys())[:5]}")
    sites = {site for site, _ in raw_pairs}
    for cand in sorted(hooked.keys() & static.keys()):
        h, s = hooked[cand], static[cand]
        if s.startswith("s:"):
            if h != s:
                problems.append(f"{cand}: static {s}, hooked {h}")
        elif h.startswith("s:"):
            match = re.fullmatch(r"r:read_name:raw:([^:]+):(.+)", s)
            if not match or match[1] not in sites or (match[1], match[2]) not in raw_pairs or match[2] in hooked_names:
                problems.append(f"{cand}: served when hooked, refused static as {s}")
            else:
                lost.append(f"{cand}@{match[1]}:{match[2]}")
        elif h != s:
            problems.append(f"{cand}: refused hooked as {h}, static as {s}")
    return problems, lost


def check_raw_reads():
    unknown = []
    for file, allowed in PINNED.items():
        for number, line in enumerate(Path(file).read_text(encoding="utf-8").splitlines(), 1):
            if re.search(r"\.mods\b", line) and line.strip() not in allowed:
                unknown.append(f"{file}:{number}: {line.strip()}")
    return unknown


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("fixtures", nargs="*")
    parser.add_argument("--repeats", type=int, default=0, help="Time Rust and Lua over the candidates")
    parser.add_argument("--expect-mismatch", action="store_true")
    parser.add_argument("--modes", default="native,lua")
    parser.add_argument("--validate", action="store_true", help="Gate mode: every VALIDATE fixture, both modes")
    parser.add_argument("--jobs", type=int, default=slots.jobs(6), help="Parallel processes; timings always use one")
    parser.add_argument("--child", help=argparse.SUPPRESS)
    parser.add_argument("--no-hook", action="store_true", help="Timing only: capture without the completeness hook (fails --validate)")
    args = parser.parse_args()
    folders = ("fixtures", "shadow-fixtures")
    fixtures = {p.stem: p for d in folders for p in Path("native/audit", d).glob("*.xml")}
    if args.child:
        # One fixture in one mode, in a process whose environment the DLL sees at load
        sys.path.insert(0, str(Path(__file__).parent))
        import runtime

        print(runtime.run("shadow_overlay.lua", fixtures[args.child].as_posix() + "\x1e" + str(args.repeats)), flush=True)
        return 0
    unknown = check_raw_reads()
    # The static raw read list must match the source (native/audit/raw_reads.py)
    sys.path.insert(0, str(Path(__file__).parent))
    import raw_reads
    unknown += raw_reads.stale()
    raw_names = set(raw_reads.raw_names() or ())
    raw_pair_set = set(raw_reads.raw_pairs() or ())
    raw_pairs = len(raw_pair_set)
    for line in unknown:
        print("unlisted raw .mods access:", line)
    moved = check_anchors()
    for line in moved:
        print("moved step anchor:", line)
    unknown += moved
    mismatched = 0
    names = args.fixtures or sorted(fixtures)
    modes = args.modes.split(",")
    if args.validate:
        if args.fixtures or args.expect_mismatch or args.repeats or args.modes != "native,lua" or args.no_hook:
            parser.error("--validate takes no fixtures, modes, repeats or --expect-mismatch")
        differ = sorted(set(VALIDATE) ^ set(fixtures))
        for name in differ:
            print("fixture missing from the folders or from VALIDATE:", name)
        mismatched += len(differ)
        names = [name for name in VALIDATE if name in fixtures]

    def launch(case):
        name, mode = case[:2]
        # The read-log completeness hook is required in every shadow run.
        env = dict(os.environ, POB_SNAPSHOT_SHADOW="1", POB_BOUNDARY_SHADOW="1", POB_BOUNDARY_HOOK="1")
        if len(case) > 2:
            # Fail-closed run: no hook and no timing-only switch
            env.pop("POB_BOUNDARY_HOOK")
            env.pop("POB_BOUNDARY_TIMING_ONLY", None)
        elif args.no_hook:
            # Without the hook NativeBoundary serves nothing unless the
            # timing-only switch is set.
            env.pop("POB_BOUNDARY_HOOK")
            env["POB_BOUNDARY_TIMING_ONLY"] = "1"
        env.pop("POB_SHADOW_LUA_CALCS", None)
        if not args.no_hook:
            env.pop("POB_BOUNDARY_TIMING_ONLY", None)
        if mode == "lua":
            env["POB_SHADOW_LUA_CALCS"] = "1"
        return slots.run([sys.executable, "-B", __file__, "--child", name, "--repeats", str(args.repeats)],
                              env=env, capture_output=True, text=True)

    # Each run is its own process with one worker. Timings need the machine to themselves.
    with ThreadPoolExecutor(1 if args.repeats else args.jobs) as pool:
        cases = [(name, mode) for name in names for mode in modes]
        if names and not args.no_hook and not args.repeats:
            # A capture without the hook takes its raw reads from the static
            # list: it must serve the same candidates with the same results as
            # the hooked capture of the same fixture (every fixture under
            # --validate).
            cases += [(name, modes[0], "unhooked") for name in (names if args.validate else names[:1])]
        served, read_sets, cands = {}, {}, {}
        for case, run in zip(cases, pool.map(launch, cases)):
            name, mode = case[:2]
            print("==", name, mode, *case[2:], "exit", run.returncode)
            out = run.stdout
            print(out, end="", flush=True)
            if run.returncode:
                print(run.stderr[-3000:])
                mismatched += 1
                continue
            lines = {line.split("\t")[0]: line.split("\t") for line in out.splitlines() if "\t" in line}
            if len(case) > 2:
                try:
                    snap = dict(field.split("=", 1) for field in lines["bsnap"][1:])
                    readset = dict(f.split("=", 1) for f in lines["breadset"][1:])
                    static_names = set(readset["names"].split(",")) - {""}
                    hooked_names = read_sets.get((name, mode), set())
                    # The static read set holds the hooked one, and exceeds it only
                    # by names of the raw list, which it holds, order-sensitive
                    # ("!"), in both passes. A hooked name that is order-free may
                    # be order-sensitive in the static set only if it is a raw name.
                    marked = {n + "!" for n in raw_names}
                    missing = sorted(n for n in hooked_names - static_names
                                     if not (n + "!" in static_names and n in raw_names))
                    extra = sorted(static_names - hooked_names - marked)
                    absent = sorted(marked - static_names)
                    if missing or extra or absent:
                        print("read sets differ: missing", missing, "beyond the raw list", extra, "raw names absent", absent)
                    static = dict(r.split("=", 1) for r in lines["bcands"][1].split(";") if r) if len(lines["bcands"]) > 1 else {}
                    problems, lost = static_loss(cands[(name, mode)], static, raw_pair_set, hooked_names)
                    for problem in problems:
                        print("static capture:", problem)
                    print("static loss", len(lost), "expected", STATIC_LOSS.get(name, 0), *lost)
                    # Digest of the part both serve, from the per-candidate records
                    common = sorted(f"{c}={v}" for c, v in static.items() if v.startswith("s:"))
                    hooked_common = sorted(f"{c}={cands[(name, mode)][c]}" for c, v in static.items() if v.startswith("s:"))
                    failed = (int(lines["btotal"][1]) == 0 or int(lines["total"][3]) or int(lines["btotal"][4]) or snap["hooked"] != "0"
                              or snap["static"] != "1" or snap["rawList"] != "true" or int(snap["flags"]) & 16
                              or problems or len(lost) != STATIC_LOSS.get(name, 0) or common != hooked_common
                              or int(lines["bserved"][1].split("=")[1]) != len(common)
                              or missing or extra or absent or not raw_names or not hooked_names
                              or readset["staticRaw"] != f"{raw_pairs}/{raw_pairs}")
                except (KeyError, IndexError, ValueError) as error:
                    print("incomplete output:", repr(error))
                    failed = True
                if failed:
                    print("FAILED", name, mode, "unhooked: no candidates, or the static capture differs from the hooked one:",
                          lines.get("bserved", [])[1:], "vs", served.get((name, mode)))
                    mismatched += 1
                continue
            served[(name, mode)] = lines.get("bserved", [None])[1:]
            if len(lines.get("bcands", [])) > 1:
                cands[(name, mode)] = dict(r.split("=", 1) for r in lines["bcands"][1].split(";") if r)
            else:
                cands[(name, mode)] = {}
            if "breadset" in lines:
                readset = dict(f.split("=", 1) for f in lines["breadset"][1:])
                read_sets[(name, mode)] = set(readset["names"].split(",")) - {""}
                print("read set", name, mode, len(read_sets[(name, mode)]), "names")
            try:
                snap = dict(field.split("=", 1) for field in lines["bsnap"][1:])
                recompute = dict(f.split("=", 1) for f in lines["brecompute"][1:])
                enemy = dict(f.split("=", 1) for f in lines["benemy"][1:])
                steps = dict(f.split("=", 1) for f in lines["bsteps"][1:])
                # A Rust base result that differs from the captured Lua value
                base_off = [r for r in recompute["off"].split(",") if ":base " in r]
                if base_off:
                    print("recomputed step off, base result differs from Lua:", ",".join(base_off))
                # Of the overlay, without the nodes that only the boundary adds
                offered, compared = (sum(map(int, counts)) for counts in zip(*re.findall(r"(?m)^set\t(?!step\t)\w+\t(\d+)\t(\d+)", out)))
                failed = (int(lines["total"][3]) or int(lines["btotal"][4]) or lines["brust"][1] != "same"
                          or args.validate and (not offered or (compared == 0) != (name in NONE_OVERLAID))
                          or int(snap["selfTests"]) < 6
                          # One per comparison of NativeBoundary's stateDiff
                          or int(snap["compareTests"]) != 18
                          # Wrong base values found on the way of a served candidate
                          or int(snap["routeTests"]) != route_tests(name)
                          or snap["hooked"] != "1" and not args.no_hook
                          or snap["rawList"] != "true"
                          or int(dict(f.split("=", 1) for f in lines["border"][1:])["kindTests"]) < 24
                          # Tags compared in depth: a tag read is logged, and an altered
                          # tag field is found by the comparators of the overlay and the boundary.
                          or int(dict(f.split("=", 1) for f in lines["btag"][1:2])["tagReadTests"]) < 10
                          or args.validate and lines["mtag"][7:9] != ["snapSelfTest=true", "bSelfTest=true"]
                          or int(recompute["trapTests"]) < 2
                          or int(recompute["roundTests"]) < 10
                          or base_off
                          # Both recomputed steps stay on, also where no candidate is served,
                          # except the expected pool fallbacks.
                          or recompute_failure(name, mode, recompute)
                          or int(enemy["tests"]) < 5
                          or enemy["reads"] != ENEMY_READS.get(name, enemy["reads"])
                          or args.validate and (int(lines["btotal"][2]) == 0) != (name in NONE_SERVED)
                          or not args.no_hook and served_failure(name, int(lines["btotal"][2]), enemy, steps))
            except (KeyError, IndexError, ValueError) as error:
                print("incomplete output:", repr(error))
                failed = True
            if failed:
                print("FAILED", name, mode)
                mismatched += 1
    if args.expect_mismatch:
        return int(mismatched == 0)
    if mismatched or unknown:
        return 1
    if args.validate:
        print("Boundary validated")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
