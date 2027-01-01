"""Reviewed links from original entry points to Rust. Never infer parity from imports."""
import re

# File, its function(s), Rust source, native symbol(s). A native symbol in another source is written source:symbol.
PORTS = [
    ("CalcSetup", "initEnv", "slots", "pob_plan_slots"),
    ("PassiveSpec", "CollectGrantedPassiveNodesFromItems", "slots", "pob_plan_slots"),
    ("PassiveSpec", "BuildNodePathsToRootNodes", "routes", "pob_tree_paths tree_paths"),
    ("CalcDefence", "resistances", "resistances", "pob_resistances totals maximum"),
    ("CalcDefence", "damageShifts", "modifiers", "pob_damage_shifts sum_mods"),
    ("CalcDefence", "damageReductions", "modifiers", "pob_damage_reductions sum_mods"),
    ("CalcPerform", "calculateAttributes doActorAttribsConditions", "resources", "pob_actor_attributes attributes components modifiers:pob_match_mod"),
    ("CalcDefence", "doActorLifeManaSpirit", "resources", "pob_actor_pools calculate components modifiers:pob_scale_mod modifiers:pob_match_mod"),
    ("CalcDefence", "convertResources", "resources", "pob_convert_resources"),
    ("ModDB", "SumInternal SumInternalMulti sumBucket", "modifiers", "pob_sum_mods pob_match_mod store:sum"),
    ("CalcDefence", "hitChance", "defence", "pob_hit_chance"),
    ("CalcDefence", "monsterHitChance", "defence", "pob_monster_hit_chance"),
    ("CalcDefence", "deflectChance", "defence", "pob_deflect_chance"),
    ("CalcDefence", "armourReductionF", "defence", "pob_armour_reduction"),
    ("CalcDefence", "simulateHits", "ehp", "pob_simulate_hits simulate"),
    ("CalcDefence", "reducePoolsByDamage", "ehp", "hit absorb"),
    ("CalcDefence", "numberOfHitsToDie", "ehp", "pob_simulate_hits"),
    ("CalcOffence", "rollHit", "hit", "pob_roll_hit"),
    ("CalcOffence", "mitigateHit calcHitResist calcPenResist", "hit", "pob_mitigate_hit"),
    ("CalcOffence", "addLeech", "hit", "pob_add_leech"),
    ("CalcOffence", "processDamageConversion buildDamageConversion", "offence", "pob_convert_v2"),
    ("CalcOffence", "buildDamageGain", "offence", "pob_gain_v2"),
    ("CalcOffence", "baseHit", "offence", "pob_base_hit pob_ranges_v2"),
    ("CalcOffence", "damageRanges calcConvertedDamage calcGainedDamage", "offence", "pob_ranges_v2"),
    ("ModStore", "matchMod", "modifiers", "pob_match_mod and53"),
    ("ModStore", "scaleEffect", "modifiers", "pob_scale_effect"),
    ("ModStore", "scaleMod", "modifiers", "pob_scale_mod"),
    ("ModStore", "modThreshold", "modifiers", "pob_mod_threshold"),
    ("ModStore", "EvalMod", "modifiers", "pob_scale_mod pob_mod_threshold store:eval_row store:eval_tag"),
    ("ModStore", "ScaleAddMod", "modifiers", "pob_scale_effect"),
    ("ModDB", "MoreInternal MoreInternalMulti", "store", "more"),
    ("ModList", "MoreInternal MoreInternalMulti", "store", "more"),
    ("ModDB", "FlagInternal FlagInternalMulti", "store", "flag"),
    ("ModList", "FlagInternal FlagInternalMulti", "store", "flag"),
    ("ModDB", "OverrideInternal OverrideInternalMulti", "store", "first"),
    ("ModList", "OverrideInternal OverrideInternalMulti", "store", "first"),
    ("ModDB", "ListInternal ListInternalMulti", "store", "list"),
    ("ModList", "ListInternal ListInternalMulti", "store", "list"),
    ("ModDB", "TabulateInternal TabulateInternalMulti", "store", "tabulate"),
    ("ModList", "TabulateInternal TabulateInternalMulti", "store", "tabulate"),
    ("ModDB", "HasModInternal HasModInternalMulti", "store", "has_mod"),
    ("ModList", "HasModInternal HasModInternalMulti", "store", "has_mod"),
    ("ModList", "SumInternal SumInternalMulti", "store", "sum"),
    ("ModStore", "SumPositiveValues SumNegativeValues", "store", "sum_signed"),
    ("ModStore", "Combine", "store", "run"),
    ("ModDB", "AddMod ReplaceModInternal", "store", "append replace"),
    ("ModList", "AddMod ReplaceModInternal", "store", "append replace"),
    ("ModStore", "Max", "store", "max"),
    ("ModStore", "GetCondition", "store", "get_condition"),
    ("ModStore", "GetMultiplier", "store", "get_multiplier"),
    ("ModStore", "GetStat", "store", "get_stat"),
    ("PassiveSpec", "GetAllocationPath GetAllocationPathLua", "routes", "pob_routes routes"),
    ("CalcsTab", "PowerBuilder PathPowerBuilder", "lib", "pob_start pob_poll"),
    ("CalcsTab", "CalculatePowerStat CalculateCombinedOffDefStat", "lib", "score"),
    ("NativeSearch", "prepare", "unique", "canonical same_union first_missing"),
    ("NativeSearch", "start poll close", "search", "pob_search_start next merge pob_search_poll pob_search_rejections"),
    ("bench_ehp", "FILE", "ehp", "pob_hit_sweep"),
]


def native_symbols(module, symbols):
    return [tuple(s.split(":")) if ":" in s else (module, s) for s in symbols.split()]


# Lua files that bind each Rust module into the app or the workers. drift.py lists
# them for every mapped function and gate.py reviews upstream functions they call.
ADAPTERS = {
    "resources": ("src/Modules/NativeDefence.lua",),
    "defence": ("src/Modules/NativeDefence.lua",),
    "ehp": ("src/Modules/NativeDefence.lua", "src/Modules/NativeEhp.lua"),
    "resistances": ("src/Modules/NativeModifiers.lua",),
    "modifiers": ("src/Modules/NativeModifiers.lua",),
    "offence": ("src/Modules/NativeOffence.lua",),
    "hit": ("src/Modules/NativeOffence.lua",),
    "store": ("src/Modules/NativeStore.lua",),
    "routes": ("src/Modules/NativePaths.lua",),
    "slots": ("src/Modules/NativeSlots.lua",),
    "lib": ("src/Modules/NativeCalcs.lua", "src/Modules/NativePower.lua", "native/src/worker.lua"),
    # NativeSearchPopup.lua is UI only. It calls NativeSearch and no calculation.
    "search": ("src/Modules/NativeSearch.lua",),
    "unique": ("src/Modules/NativeSearch.lua",),
}
assert {module for _, _, module, _ in PORTS} <= ADAPTERS.keys(), "Map every port module to its adapters"

# Adapter stages that count native calls and Lua fallbacks. native/bench.lua prints
# one "Native dispatch" line per stage after each build's application pass in the
# main Lua state, before any sweep calls an adapter directly.
DISPATCH = ("baseHit", "buildDamageConversion", "buildDamageGain", "convertResources", "damageRanges",
            "damageReductions", "damageShifts", "doActorLifeManaSpirit", "nativeActorAttributes",
            "resistances", "sumBucket")
DISPATCH_CASES = ("fireball", "minion", "Leech", "Conversion", "MixedPools", "LargeTree", "Equipped",
                  "search", "large-search")
# Stages a case's application pass never dispatches natively. Every other stage needs at least one native
# call. Remove an entry once the stage reaches Rust, and never add one to silence a coverage loss.
NO_NATIVE = {
    "baseHit": (DISPATCH_CASES, "Only worker calculators pass packed conversion. The main state runs serial Lua"),
    "damageReductions": (DISPATCH_CASES, "CalcSetup adds a Crushed-conditioned PhysicalDamageReduction to every actor"),
    "sumBucket": (("fireball", "minion", "Leech", "Conversion", "MixedPools", "search"),
                  "Every bucket has a source filter or fewer than eight rows"),
}


def check_dispatch(case, body):
    """Return the dispatch counts of one parity log or raise SystemExit naming the coverage loss."""
    found = {}
    for line in body.splitlines():
        if line.startswith("Native dispatch "):
            match = re.fullmatch(r"Native dispatch (\w+) \| native (\d+)((?: \| \w+ \d+)*)", line)
            if not match or match[1] in found:
                raise SystemExit(f"{case}: malformed or repeated dispatch line: {line}")
            found[match[1]] = dict(native=int(match[2]), **{
                reason: int(count) for reason, count in re.findall(r" \| (\w+) (\d+)", match[3])})
    if set(found) != set(DISPATCH):
        raise SystemExit(f"{case}: dispatch stages {sorted(found)} differ from ports.DISPATCH {sorted(DISPATCH)}")
    lost = [stage for stage in DISPATCH if not found[stage]["native"]
            and case not in NO_NATIVE.get(stage, ((), ""))[0]]
    if lost:
        raise SystemExit(f"{case}: no native dispatch for " + ", ".join(
            f"{stage} ({', '.join(f'{r} {n}' for r, n in found[stage].items() if n) or 'never called'})"
            for stage in lost))
    return found


# Upstream inlines these kernels in a larger function. This association is
# for drift review only, not a claim that the enclosing function is ported.
INLINE_PORTS = {
    ("CalcOffence", "offence"): ("baseHit",),
    ("CalcDefence", "buildDefenceEstimations"): ("damageShifts",),
    ("CalcDefence", "defence"): ("convertResources", "damageReductions", "resistances"),
}
