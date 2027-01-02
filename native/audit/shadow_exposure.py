"""Compares native/src/calc/perform/exposure.rs and the gate of native/src/calc/triggers.rs with
calcs.perform between calcs.defence and calcs.offence (shadow_exposure.lua). Run from the root after a
release build. Synthetic fixtures only.

Without arguments: CHECKED with their candidates, made states on MADE_FIXTURES, then the planted
faults of FAULTS, each of which a made state has to find, and one candidate with a wrong number.
Exit 1 on a difference, a refused or missing candidate, a line that no made state reaches, or a fault
that passes.
With --timing, the cost per call, one fixture at a time."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import shutil
import sys

import slots
# The same candidates of the same fixtures
from shadow_ehp import CANDIDATES, LIBRARY, MINIMUM

# Below the DLL's target directory, so nothing here can be mistaken for the real one
FAULT_CRATE = Path("native/target/exposure-faults")
# Runs offence
STAT = "FullDPS"
# The made states need two skills with different last effects.
MADE_FIXTURES = ("Exposures", "Reservation")
# What runs without names. No other fixture found a random mistake that the made states miss. TotemTrap changes
# the exposure most, and the gate refuses calls of the last two.
CHECKED = (*MADE_FIXTURES, "TotemTrap", "CastOnCrit", "PlagueBearer")
# Made states of the exposure that are equal, those where Lua raises, and those of the gate
MADE = ["239", "2", "14"]
# Self-tests with a base without exposure, and with one on all elements
SELF_TESTS = {"Reservation": 55, "Exposures": 79}
MINIMUM = {**MINIMUM, "Exposures": (100, 21, 100)}
# Fewest calls that add another exposure than the base of the fixture: nodes that make exposure. In
# Exposures and TotemTrap it is on the enemy already, and nodes change its effect.
CHANGED, OTHERS = {"Exposures": 28, "TotemTrap": 91}, 1
# Fixtures whose main skill, or one that Full DPS calculates, does not get past the gate
CONFIG, META = "the main skill has a trigger config", "a meta gem triggers the main skill"
GATED = {"PlagueBearer": {CONFIG}, "CastOnCrit": {META}}

SOURCE, GATE, SHADOW = "calc/perform/exposure.rs", "calc/triggers.rs", "calc/perform/exposure_shadow.rs"
EQUILIBRIUM = """calc
            .flag(mod_db, None, &[name::ELEMENTAL_EQUILIBRIUM])?
            .truthy()"""
HIT = "calc\n                .flag(enemy_db, None, &[name::CONDITION_HIT_BY_DAMAGE[element]])?\n                .truthy()"
CHANCE = "calc.has_mod(mods, BASE, cfg, &[name::EXPOSURE_CHANCE[element]])?"
OWN = "source.is_some_and(|source| skill.sources.contains(&source))"
SKILL_EFFECT = "max(effect, calc.sum(mods, INC, own, &names)?)"
ROWS = "calc.tabulate(enemy_db, Some(BASE), None, &[name::EXPOSURE[element]])?"
ORDER = "[Damage::Fire, Damage::Cold, Damage::Lightning]"
GLOBAL = "calc.sum(mod_db, INC, None, &[name::EXPOSURE_EFFECT[element]])?"
ON_SELF = "calc.more(enemy_db, None, &[name::EXPOSURE_EFFECT_ON_SELF])?"
EFFECT = "((global_effect + skill_effect) / 100.0 + 1.0)"
FLOOR = "* effect_on_self)\n                .floor();"
HAS_OF = "let has = name::CONDITION_HAS_EXPOSURE_OF[element];\n        calc.new_mod(enemy_db, Mod::new(has, FLAG, true, empty))?;"
HAS = "let has = name::CONDITION_HAS_EXPOSURE;\n        calc.new_mod(enemy_db, Mod::new(has, FLAG, true, empty))?;"
RESIST = "calc.new_mod(enemy_db, Mod::new(resist, BASE, -magnitude, From::Row(row)))?;"
RECENTLY = "calc.new_mod(mod_db, Mod::new(applied, FLAG, true, empty))?;"
MINIMUM_QUERY = "let exposure_min = calc.override_(mod_db, None, &[name::EXPOSURE_MIN])?;"


def moved(write, name):
    """A write that comes after the last element with FAULT_late_<name>, and before the query of the
    minimum with FAULT_early_<name>"""
    before, call = write.split("calc.new_mod(")
    arguments = call.removesuffix(")?;")
    return f"{before}if FAULT_late_{name} {{ late.push(({arguments})); }} else if !FAULT_early_{name} {{ calc.new_mod({arguments})?; }}"


# File, original text, which is unique there, and wrong expressions for it. Or, instead of the list, a
# text with FAULT_<name> where it tests whether a fault is on.
FAULTS = [
    # getSkillExposureEffect
    (SOURCE, "source == Some(calc.binding.source(source::CONFIG))", ["false", "true"]),
    (SOURCE, CHANCE, ["false", CHANCE.replace("cfg", "None"), CHANCE.replace("[element]", "[Damage::Cold]")]),
    (SOURCE, "calc.has_mod(mods, FLAG, cfg, &[name::INFLICT_EXPOSURE])?", ["false", "calc.has_mod(mods, FLAG, None, &[name::INFLICT_EXPOSURE])?"]),
    (SOURCE, OWN, ["true", "false", "source.is_some_and(|source| skill.sources.first() == Some(&source))"]),
    (SOURCE, SKILL_EFFECT, ["calc.sum(mods, INC, own, &names)?", "effect + calc.sum(mods, INC, own, &names)?",
                            "if effect != 0.0 { effect } else { max(effect, calc.sum(mods, INC, own, &names)?) }",
                            SKILL_EFFECT.replace("own", "None"), SKILL_EFFECT.replace("own", "cfg")]),
    # Shortened lists, and the order of the elements
    (SOURCE, "for skill in place.skills {",
     "for skill in &place.skills[usize::from(FAULT_first)..place.skills.len() - usize::from(FAULT_last)] {"),
    (SHADOW, """sources: sources
                    .filter_map(|text| symbols.get(&**text).copied())
                    .collect(),""",
     "sources: { let all: Vec<Sym> = sources.filter_map(|text| symbols.get(&**text).copied()).collect(); "
     "all[usize::from(FAULT_source_first)..all.len() - usize::from(FAULT_source_last)].into() },"),
    (SOURCE, ORDER, [ORDER.replace("Lightning", "Chaos"), ORDER.replace("Fire", "Chaos"), ORDER.replace("Cold", "Chaos"),
                     "[Damage::Cold, Damage::Fire, Damage::Lightning]", "[Damage::Fire, Damage::Lightning, Damage::Cold]"]),
    (SOURCE, ROWS, [f"{{ let mut rows = {ROWS}; rows.truncate(1); rows }}",
                    f"{{ let mut rows = {ROWS}; if rows.len() > 1 {{ rows.remove(0); }} rows }}",
                    f"{{ let mut rows = {ROWS}; rows.reverse(); rows }}", ROWS.replace("enemy_db", "mod_db")]),
    # Elemental Equilibrium
    (SOURCE, EQUILIBRIUM, ["true", "false"]),
    (SOURCE, HIT, ["true", "false", HIT.replace("[element]", "[Damage::Fire]"), HIT.replace("enemy_db", "mod_db")]),
    (SOURCE, "            continue;\n        }\n", "            if FAULT_break { break; }\n            continue;\n        }\n"),
    (SOURCE, "            continue;\n        };\n", "            if FAULT_break_empty { break; }\n            continue;\n        };\n"),
    # The formula
    (SOURCE, "[name::EXTRA_EXPOSURE, name::EXTRA_EXPOSURE_OF[element]]",
     ["[name::EXTRA_EXPOSURE, Name::NIL]", "[Name::NIL, name::EXTRA_EXPOSURE_OF[element]]"]),
    (SOURCE, GLOBAL, ["0.0", GLOBAL.replace("None", "Some(place.skill_source)")]),
    (SOURCE, ON_SELF, ["1.0", ON_SELF.replace("enemy_db", "mod_db")]),
    (SOURCE, "(value.num()? + extra_exposure)", ["value.num()?"]),
    (SOURCE, EFFECT, ["(global_effect / 100.0 + 1.0)", "((global_effect / 100.0 + 1.0) * (skill_effect / 100.0 + 1.0))",
                      "(max(global_effect, skill_effect) / 100.0 + 1.0)"]),
    (SOURCE, FLOOR, "* effect_on_self);\n            let value = if FAULT_exact { value } else if FAULT_round { value.round() } "
                    "else if FAULT_ceil { value.ceil() } else { value.floor() };"),
    (SOURCE, "value > magnitude", ["value >= magnitude", "value > magnitude || strongest.is_none()"]),
    (SOURCE, "exposure_min.truthy()", ["false"]),
    (SOURCE, "max(magnitude, exposure_min.num()?)", ["exposure_min.num()?", "max(magnitude, exposure_min.num().unwrap_or(0.0))"]),
    # The new modifiers
    (SOURCE, "let mut magnitude = 0.0;", "let mut magnitude = if FAULT_threshold { 5.0 } else { 0.0 };"),
    (SOURCE, "let resist = name::RESIST[element];", "let resist = if FAULT_resist { name::RESIST[Damage::Fire] } else { name::RESIST[element] };"),
    (SOURCE, "let empty = From::Text(source::EMPTY);", "let empty = if FAULT_empty { From::Nothing } else { From::Text(source::EMPTY) };"),
    (SOURCE, RESIST, """if FAULT_negative { calc.new_mod(enemy_db, Mod::new(resist, BASE, magnitude, From::Row(row)))?; }
        else if FAULT_type { calc.new_mod(enemy_db, Mod::new(resist, INC, -magnitude, From::Row(row)))?; }
        else if FAULT_source { calc.new_mod(enemy_db, Mod::new(resist, BASE, -magnitude, empty))?; }
        else if FAULT_db { calc.new_mod(mod_db, Mod::new(resist, BASE, -magnitude, From::Row(row)))?; }
        else if FAULT_twice { calc.new_mod(enemy_db, Mod::new(resist, BASE, -magnitude, From::Row(row)))?; """ + RESIST + """ }
        else if !FAULT_none { """ + RESIST + " }"),
    # Writes that come too late or too early
    (SOURCE, HAS_OF, moved(HAS_OF, "has_of")),
    (SOURCE, HAS, moved(HAS, "has")),
    (SOURCE, RECENTLY, moved(RECENTLY, "recently")),
    (SOURCE, MINIMUM_QUERY, """if FAULT_early_has_of { calc.new_mod(enemy_db, Mod::new(name::CONDITION_HAS_EXPOSURE_OF[element], FLAG, true, From::Text(source::EMPTY)))?; }
        if FAULT_early_has { calc.new_mod(enemy_db, Mod::new(name::CONDITION_HAS_EXPOSURE, FLAG, true, From::Text(source::EMPTY)))?; }
        if FAULT_early_recently { calc.new_mod(mod_db, Mod::new(name::CONDITION_APPLIED_EXPOSURE_RECENTLY, FLAG, true, From::Text(source::EMPTY)))?; }
        """ + MINIMUM_QUERY),
    # The gate
    (GATE, "env.disable.0.truthy()", ["false", "true"]),
    (GATE, "env.has_trigger_config.0.truthy()", ["false"]),
    (GATE, "env.energy_per_cast_time_ms.is_none()", ["true", "false", "env.energy_per_cast_time_ms.unwrap_or(0.0) == 0.0"]),
    # Not a fault of the port: what the shadow does if Rust refuses everything
    (SHADOW, "        self.over.reset(&self.base);\n        let mut calc", "        if FAULT_refusal { return Err(Refuse::Unsupported(\"planted\")); }\n        self.over.reset(&self.base);\n        let mut calc"),
]
# What the moved writes need
SUPPORT = [
    (SOURCE, "    let (mod_db, enemy_db) = (place.mod_db, place.enemy_db);\n", "    let (mod_db, enemy_db) = (place.mod_db, place.enemy_db);\n    let mut late = Vec::new();\n"),
    (SOURCE, "    }\n    Ok(())\n", "    }\n    for (db, new) in late {\n        calc.new_mod(db, new)?;\n    }\n    Ok(())\n"),
]
PLANTED = """
pub(crate) static FAULT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(crate) fn fault(number: u32) -> bool {
    FAULT.load(std::sync::atomic::Ordering::Relaxed) == number
}
#[unsafe(no_mangle)]
pub extern "C" fn pob_exposure_shadow_fault(number: u32) {
    FAULT.store(number, std::sync::atomic::Ordering::Relaxed);
}
"""


def build_faults():
    """A copy of the crate in which pob_exposure_shadow_fault selects one fault. Returns the library and
    what each number stands for."""
    shutil.rmtree(FAULT_CRATE / "crate", ignore_errors=True)
    source = FAULT_CRATE / "crate/src"
    shutil.copytree("native/src", source)
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(Path("native", name), FAULT_CRATE / "crate" / name)
    names, edits = [], []

    def number(name):
        if name not in names:
            names.append(name)
        return f"crate::calc::perform::exposure::fault({names.index(name) + 1})"

    for file, right, wrong in FAULTS:
        if isinstance(wrong, list):
            text = right
            for expression in wrong:
                text = f"(if {number(f'{right} -> {expression}')} {{ {expression} }} else {{ {text} }})"
        else:
            text = re.sub(r"FAULT_(\w+)", lambda match: number(match[1]), wrong)
        edits.append((file, right, text))
    # First all originals, so that no edit hides or repeats another one
    texts = {file: (source / file).read_text(encoding="utf-8") for file in (SOURCE, GATE, SHADOW)}
    places = []
    for file, right, text in edits + SUPPORT:
        if texts[file].count(right) != 1:
            raise SystemExit(f"{texts[file].count(right)} places for {right}")
        at = texts[file].index(right)
        places.append((file, at, at + len(right), text))
    places.sort()
    for a, b in zip(places, places[1:]):
        if a[0] == b[0] and b[1] < a[2]:
            raise SystemExit(f"Two faults overlap: {b[3]}")
    for file, start, end, text in reversed(places):
        texts[file] = texts[file][:start] + text + texts[file][end:]
    texts[SOURCE] = texts[SOURCE].replace("use crate::calc::names::{", "use crate::calc::names::{Name, ", 1) + PLANTED
    for file, text in texts.items():
        (source / file).write_text(text, encoding="utf-8")
    # The warnings are about the faults.
    env = dict(os.environ, CARGO_TARGET_DIR=str((FAULT_CRATE / "build").resolve()), RUSTFLAGS="-Awarnings")
    slots.run(["cargo", "build", "--release", "--quiet", "--manifest-path", str(FAULT_CRATE / "crate/Cargo.toml")], env=env, check=True)
    return (FAULT_CRATE / "build/release/pob_power.dll").as_posix(), names


def child(arguments):
    import runtime

    print(runtime.run("shadow_exposure.lua", "\x1e".join(arguments)), flush=True)


def launch(path, library=LIBRARY, repeats=0, faults=None):
    """faults: their number, 0 for the made states of a fixture, -1 for a wrong number in one candidate,
    -2 for the candidates alone"""
    if faults is None:
        faults = 0 if path.stem in MADE_FIXTURES else -2
    command = [sys.executable, "-B", __file__, "--child", path.as_posix(), library]
    run = slots.run(command + [str(value) for value in (CANDIDATES, STAT, repeats, faults)],
                    capture_output=True, text=True, errors="replace")
    return [line.split("\t") for line in run.stdout.splitlines()], (run.stderr[-1500:] or f"exit code {run.returncode:#x}") if run.returncode else ""


def report(name, lines, error):
    """Prints what a fixture compared and returns what is wrong."""
    if error:
        return [f"{name}: {error}"]
    failures, rows = [], {line[0]: line[1:] for line in lines}
    sets = {line[1]: [int(value) for value in line[2:]] for line in lines if line[0] == "set"}
    refused = {line[1]: int(line[2]) for line in lines if line[0] == "refused"}
    names = ("calls", "equal", "with exposure", "changed", "equal at offence", "refused by the gate")
    total = dict(zip(names, map(sum, zip(*(counts[:6] for counts in sets.values())))))
    print(f"{name}: " + ", ".join(f"{count} {what}" for what, count in total.items()), refused or "", flush=True)
    if rows["differs"][0] != "0":
        failures.append(f"{rows['differs'][0]} differences, first: {rows['differs'][1]}")
    if total["equal"] != total["calls"] or total["equal at offence"] + total["refused by the gate"] != total["calls"]:
        failures.append("not every call was compared to its end")
    if set(refused) != GATED.get(name, set()) or sum(refused.values()) != total["refused by the gate"]:
        failures.append(f"the gate refused {refused}")
    if total["equal at offence"] == 0:
        failures.append("nothing reached offence")
    if total["changed"] < CHANGED.get(name, OTHERS):
        failures.append("too few candidates change the exposure")
    counts = [int(value) for value in rows["candidates"]]
    for what, count, minimum in zip(("add", "remove", "path", "named"), counts, (*MINIMUM[name], 1)):
        if count < minimum or sets.get(what, [0])[0] < count:
            failures.append(f"{count} candidates of {what}, {sets.get(what, [0])[0]} calls, at least {minimum} expected")
    if name in MADE_FIXTURES:
        if rows["made"] != MADE:
            failures.append(f"made states {rows['made']}, not {MADE}")
        if rows["tested"][0] != str(SELF_TESTS[name]):
            failures.append(f"{rows['tested'][0]} self-tests, not {SELF_TESTS[name]}")
        if rows["unreached"][0]:
            failures.append(f"lines of CalcPerform.lua that no made state reaches: {rows['unreached'][0]}")
    return [f"{name}: {failure}" for failure in failures]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("fixtures", nargs="*")
    parser.add_argument("--timing", action="store_true")
    parser.add_argument("--jobs", type=int, default=slots.jobs(4))
    parser.add_argument("--child", nargs=argparse.REMAINDER, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.child:
        child(args.child)
        return 0
    # exposure-fixtures is for this check alone.
    folders = ("fixtures", "shadow-fixtures", "exposure-fixtures")
    fixtures = {path.stem: path for folder in folders for path in Path("native/audit", folder).glob("*.xml")}
    names = args.fixtures or CHECKED
    if args.timing:
        for name in names:
            lines, error = launch(fixtures[name], repeats=200, faults=-2)
            print(name, error or " | ".join(f"{line[1]} {line[4]} us median of {line[2]}, {line[3]} to {line[5]}"
                                            for line in lines if line[0] == "time"), flush=True)
        return 0
    failures = []
    if not args.fixtures and set(MINIMUM) != set(fixtures):
        failures.append(f"fixtures without a minimum, or missing: {sorted(set(MINIMUM) ^ set(fixtures))}")
    with ThreadPoolExecutor(args.jobs) as pool:
        for name, (lines, error) in zip(names, pool.map(lambda name: launch(fixtures[name]), names)):
            failures += report(name, lines, error)
    if not args.fixtures:
        library, faults = build_faults()
        lines, error = launch(fixtures["Exposures"], library, faults=len(faults))
        found = {int(line[1]): line[2] for line in lines if line[0] == "fault"}
        if error or len(found) != len(faults):
            failures.append(f"faults: {error or len(found)}")
        for number, what in enumerate(faults, 1):
            print(f"fault {number} {' '.join(what.split())}: {found.get(number) or 'NOT FOUND'}", flush=True)
            if not found.get(number):
                failures.append(f"fault {number} passes: {what}")
        print(f"{sum(map(bool, found.values()))} of {len(faults)} faults found")
        lines, error = launch(fixtures["Exposures"], faults=-1)
        differs = [line for line in lines if line[0] == "differs"]
        if error or differs[0][1] != "1":
            failures.append(f"a wrong number in one candidate gives {error or differs}")
        else:
            print("wrong number found:", differs[0][2])
    for failure in failures:
        print("FAILED", failure)
    if not failures:
        print("Exposure and the gate of the triggers validated")
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
