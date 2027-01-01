"""Plants mistakes in a copy of native/src/calc/offence_ailment.rs and requires that a named state of
shadow_ailment.lua shows each. The places are found in the source: every number, name, cfg, condition, minimum,
maximum, rounding and write. WRONG has what no pattern finds, and EQUAL the changes that give the same results, with
the reason. All are built into one library, where pob_ailment_fault selects one. Run from the root after a release
build and shadow_ailment.py. Exit 1 if a mistake is missed or an entry of EQUAL is found. mutate_dot.py does the same
for offence_dot.rs."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import itertools
import os
from pathlib import Path
import re
import shutil
from typing import NamedTuple

import shadow_ailment
import slots

COPY = Path("native/target/ailment-faults")
FOLDER = Path("src/calc")
HELPERS = """
static FAULT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(crate) fn plant(number: u32) {
    FAULT.store(number, std::sync::atomic::Ordering::Relaxed);
}
pub(super) fn fault(number: u32) -> bool {
    FAULT.load(std::sync::atomic::Ordering::Relaxed) == number
}
pub(super) fn bounded(wrong: bool, of: impl Fn(f64, f64) -> f64, a: f64, b: f64) -> f64 {
    if wrong { a } else { of(a, b) }
}
trait Floor {
    fn floor_unless(self, wrong: bool) -> f64;
}
impl Floor for f64 {
    fn floor_unless(self, wrong: bool) -> f64 {
        if wrong { self } else { self.floor() }
    }
}
use super::cfg::CfgId as Id;
use super::names::Name as Text;
use super::offence_head::Pass as Of;
impl Offence<'_> {
    /// The other kinds of cfg, by `at`. `dots` lists those of the section, first one of the first pass.
    pub(super) fn other(&self, wrong: bool, at: usize, cfg: Option<Id>) -> Option<Id> {
        if !wrong { return cfg; }
        let skill = Some(self.place.cfg);
        let pass = self.state.passes[0].map_or(skill, |pass| Some(pass.cfg));
        let dots = self.dots();
        let dot = Some(dots[0]);
        let of_pass = self.state.passes.into_iter().flatten().any(|pass| Some(pass.cfg) == cfg);
        let all = if cfg.is_none() { [skill, dot] }
            else if dots.into_iter().any(|dot| Some(dot) == cfg) { [skill, pass] }
            else if of_pass { [skill, dot] }
            else { [pass, dot] };
        all[at]
    }
    fn other_pass(&self, wrong: bool, at: usize, pass: Of) -> Of {
        Of { cfg: self.other(wrong, at, Some(pass.cfg)).unwrap(), ..pass }
    }
    fn mod_with_as(&self, wrong: bool, names: &[Text]) -> Step<f64> {
        mod_(&self.calc, self.place.mods, self.other(wrong, 0, Some(self.place.cfg)), names)
    }
    fn flag_with_as(&self, wrong: bool, name: Text) -> Step<bool> {
        let cfg = self.other(wrong, 0, Some(self.place.cfg));
        Ok(self.calc.flag(self.place.mods, cfg, &[name])?.truthy())
    }
}
"""
SHADOW = FOLDER / "offence_shadow/ailment.rs"
# Runs every mistake that no state has shown yet. The first EARLY ones lie in what a load prepares.
RUNNER = """
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_ailment_faults(
    pack: *const u8, size: usize, attach: *const u32, words: usize, skill: &OffenceSkill, entry: &AilmentEntry, count: u32, shown: *mut u8,
) {
    use crate::calc::FILE::plant;
    let (pack, attach) = unsafe { (bytes(pack, size), std::slice::from_raw_parts(attach, words)) };
    let shown = unsafe { std::slice::from_raw_parts_mut(shown, count as usize + 1) };
    let load = || AilmentShadow::load(pack, attach, skill, entry);
    let run = |shadow: &mut AilmentShadow| {
        shadow.run(skill)?;
        let of = &shadow.of;
        let dots = of.place.DOTS.all().map(|id| (of.over.cfgs.get(id).clone(), of.over.cfgs.flattened(id).clone()));
        Ok::<_, String>((of.over.state(&of.base), format!("{dots:?}")))
    };
    plant(0);
    let mut healthy = load().unwrap();
    let right = run(&mut healthy);
    for number in 1..=count {
        if shown[number as usize] != 0 { continue; }
        plant(number);
        let result = if number <= EARLY { load().and_then(|mut own| run(&mut own)) } else { run(&mut healthy) };
        shown[number as usize] = u8::from(result != right);
    }
    plant(0);
}
"""
# (what, pattern whose group 1 is replaced, replacement with # for the number and @ for the text with the mistakes inside)
PATTERNS = [
    ("name", r"(\bname::[A-Z_]+(?:\[(?:[^\[\]]|\[[^\[\]]*\])*\])*)", "(if fault(#) { Name::NIL } else { @ })"),
    ("number", r"(?<![\w.])(\d+\.\d+)\b(?!\.)", "(if fault(#) { @ + 0.75 } else { @ })"),
    ("cfg", r"\b(Some\((?:pass\.)?cfg\))", "(if fault(#) { None } else { @ })"),
    ("bool", r"(?<=, )(true|false)(?=\)[?;])", "(fault(#) != @)"),
    ("condition", r"\bif (?!let\b)([^{};]*?) \{\n", "(fault(#) != (@))"),
    ("write", r"\n +((?:self|calc)\s*(?:\.calc\s*)?\.(?:set_out|set|set_flag|set_chances)\([^;{}]*?\)\?;)", "if !fault(#) { @ }"),
    ("write", r"(?:\n +|return )((?:self|calc)\s*(?:\.calc\s*)?\.(?:set_out|set|set_flag|set_chances)\([^;]*?\))(?:\n +\}|;)", "(if fault(#) { Ok(()) } else { @ })"),
    ("bound", r"(?<![\w.])((?:min|max)\()", "bounded(fault(#), @"),
    ("rounding", r"(\.floor\(\))", ".floor_unless(fault(#))"),
    # The cfgs for each other: those of the skill, the pass and the damage over time, and none
    *[("other cfg", pattern, new.replace("AT", at)) for at in "01" for pattern, new in (
        (r"\b(Some\((?:self\.place\.|pass\.)?cfg\))", "self.other(fault(#), AT, @)"),
        (r"(?<=[(\s])(None|cfg|taken|taken_cfg)(?=,\s+(?:&|name::|false))", "self.other(fault(#), AT, @)"),
        (r"\b(?:dot_effect|enemy_resistance)\([\w:]+,\s+(\w+)\b", "self.other(fault(#), AT, Some(@)).unwrap()"),
        (r"\bdot_duration\(\w+, \w+, (cfg)\b", "self.other(fault(#), AT, Some(@)).unwrap()"),
        (r"\bself\.(?:pass_\w+|fixed_source)\((pass)\b", "self.other_pass(fault(#), AT, @)"))],
    ("other cfg", r"\bself\.(mod_with\()", "mod_with_as(fault(#), "),
    ("other cfg", r"\bself\.(flag_with\()", "flag_with_as(fault(#), "),
    # The stores and the outputs of the skill's actor and of the player for each other
    ("store", r"(self\.place\.env_db)\b", "(if fault(#) { self.place.mod_db } else { @ })"),
    ("store", r"(self\.place\.mod_db)\b", "(if fault(#) { self.place.env_db } else { @ })"),
    ("frame", r"(self\.place\.player)\b", "(if fault(#) { self.place.output } else { @ })"),
    ("frame", r"(self\.place\.output)\b", "(if fault(#) { self.place.player } else { @ })"),
]
# (the code, once in the file in any layout, the mistake). FAULT is true while it is planted.
WRONG = [
    # critCfg and its condition, which the cfg of the pass must not get
    ("cfgs.chain(crit, &critical, cond);", "cfgs.chain(crit, if FAULT { &[] } else { &critical }, cond);"),
    ("self.set_flag(inflict, true) }", "let sym = self.calc.binding.condition(condition::CRITICAL_STRIKE).sym; let cfgs = &mut self.calc.over.cfgs; "
     "if FAULT { if let Some(table) = cfgs.table(pass.cfg) { cfgs.set_condition(table, sym, Value::True); } } self.set_flag(inflict, true) }"),
    # cfg instead of critCfg
    ("(critical, field::CHANCE_ON_CRIT[all]),", "(if FAULT { pass } else { critical }, field::CHANCE_ON_CRIT[all]),"),
    ("if can_crit && self.can_inflict(critical, ailment, kind)? {", "if can_crit && self.can_inflict(if FAULT { pass } else { critical }, ailment, kind)? {"),
    ("self.fixed_source(critical, fixed)?", "self.fixed_source(if FAULT { pass } else { critical }, fixed)?"),
    ("self.pass_more(critical, &buildup)?", "self.pass_more(if FAULT { pass } else { critical }, &buildup)?"),
    # With the line before, whose start values the loop always replaces
    ("let mut sums = [0.0; 2]; for ((sum, average), pass) in sums.iter_mut().zip(average).zip([pass, critical])",
     "let mut sums = [0.0; 2]; for ((sum, average), pass) in sums.iter_mut().zip(average).zip([pass, if FAULT { pass } else { critical }])"),
    ("let own = [of(pass)?, of(critical)?];", "let own = [of(pass)?, of(if FAULT { pass } else { critical })?];"),
    # critCfg instead of cfg
    ("if self.can_inflict(pass, ailment, kind)? { let fixed = self.fixed_source(", "if self.can_inflict(if FAULT { critical } else { pass }, ailment, kind)? { let fixed = self.fixed_source("),
    ("self.enemy_mod(Some(pass.cfg), &names)?", "self.enemy_mod(Some(if FAULT { critical.cfg } else { pass.cfg }), &names)?"),
    # A call of calcAilmentDamage without AilmentsAreNeverFromCrit
    ("]; let crit = self.ailment_crit(pass, crit)?;", "]; let crit = if FAULT { crit } else { self.ailment_crit(pass, crit)? };"),
    ("let present = self.ailment_crit(pass, present)?;", "let present = if FAULT { present } else { self.ailment_crit(pass, present)? };"),
    (")?; let crit = self.ailment_crit(pass, crit)?;", ")?; let crit = if FAULT { crit } else { self.ailment_crit(pass, crit)? };"),
    # The magnitude of Chill and Shock: weighted by the chances, with the same share of crits
    ("let effect = instance(chances, crit, own).1", "let effect = if FAULT { own[0] * (1.0 - crit / 100.0) + own[1] * crit / 100.0 } else { instance(chances, crit, own).1 }"),
    # Order and rounding
    ("let from_crit = chance[1] * source / 100.0;", "let from_crit = if FAULT { chance[1] * (source / 100.0) } else { chance[1] * source / 100.0 };"),
    ("let hit = damage[0] * from_hit / (from_hit + from_crit);", "let hit = if FAULT { damage[0] * (from_hit / (from_hit + from_crit)) } else { damage[0] * from_hit / (from_hit + from_crit) };"),
    ("hit_min + ((hit_max - hit_min) * roll / 100.0),", "if FAULT { hit_min + (hit_max - hit_min) * (roll / 100.0) } else { hit_min + ((hit_max - hit_min) * roll / 100.0) },"),
    ("let chance = chances[0] / 100.0 * (1.0 - crit / 100.0) + chances[1] / 100.0 * crit / 100.0;",
     "let chance = if FAULT { per_hit / 100.0 } else { chances[0] / 100.0 * (1.0 - crit / 100.0) + chances[1] / 100.0 * crit / 100.0 };"),
    ("let unmitigated = found.damage * effect * rate * active;", "let unmitigated = if FAULT { found.damage * effect * (rate * active) } else { found.damage * effect * rate * active };"),
    ("let dps = min(unmitigated * taken, cap);", "let dps = if FAULT { min(found.damage * taken * effect * rate * active, cap) } else { min(unmitigated * taken, cap) };"),
    ("let ground = found.damage * effect * rate * taken * share / 100.0;", "let ground = if FAULT { found.damage * effect * rate * taken * (share / 100.0) } else { found.damage * effect * rate * taken * share / 100.0 };"),
    ("let whole = found.application * effect * rate * found.lasts;", "let whole = if FAULT { found.application * effect * (rate * found.lasts) } else { found.application * effect * rate * found.lasts };"),
    ("(scale / threshold * (1.0 + inc / 100.0) * more * 100.0)", "(if FAULT { scale * 100.0 / threshold * (1.0 + inc / 100.0) * more } else { scale / threshold * (1.0 + inc / 100.0) * more * 100.0 })"),
    ("let total = sums[0] * (1.0 - share) + sums[1] * share;", "let total = if FAULT { sums[0] + (sums[1] - sums[0]) * share } else { sums[0] * (1.0 - share) + sums[1] * share };"),
    ("let duration = 1.0 + self.pass_sum(pass, INC, &names)? / 100.0;", "let duration = if FAULT { self.pass_mod(pass, name::ENEMY_DURATION[Ailment::Chill])? } else { 1.0 + self.pass_sum(pass, INC, &names)? / 100.0 };"),
    ("let lasts = base * (1.0 + inc / 100.0) * more * self.state.debuff_duration;", "let lasts = if FAULT { base * self.state.debuff_duration * (1.0 + inc / 100.0) * more } else { base * (1.0 + inc / 100.0) * more * self.state.debuff_duration };"),
    ("Ok(self.calc.number(base)? * max(factor, 0.0) / rate * self.state.debuff_duration)", "Ok(if FAULT { self.calc.number(base)? * max(factor, 0.0) * self.state.debuff_duration / rate } else { self.calc.number(base)? * max(factor, 0.0) / rate * self.state.debuff_duration })"),
    ("let value = main.num()? * (a / (a + b)) + off.num()? * (b / (a + b));", "let value = if FAULT { (main.num()? * a + off.num()? * b) / (a + b) } else { main.num()? * (a / (a + b)) + off.num()? * (b / (a + b)) };"),
    ("let dps = decay.num()? * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * taken;", "let dps = if FAULT { decay.num()? * (1.0 + inc / 100.0) * more * ((1.0 + factor / 100.0) * taken) } else { decay.num()? * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * taken };"),
    ("let total = base * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * taken;", "let total = if FAULT { base * (1.0 + inc / 100.0) * more * ((1.0 + factor / 100.0) * taken) } else { base * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * taken };"),
    # Upstream's average as the maximum, and the other mistakes of upstream that the port has to repeat
    (".set_out(out, field::AILMENT_MAX[ailment][kind], average)?;", ".set_out(out, field::AILMENT_MAX[ailment][kind], if FAULT { self.source_of(pass, fixed, field::STORED_HIT_MAX[kind])? * more } else { average })?;"),
    ("let stacks = self.number_or(self.place.output, field::STACKS[ailment], 1.0)?;", "let stacks = if FAULT { self.number_or(self.place.output, field::STACKS_MAX[ailment], 1.0)? } else { self.number_or(self.place.output, field::STACKS[ailment], 1.0)? };"),
    ("let factor = self.dot_multiplier(mods, None, name::CHAOS_DOT_MULTIPLIER)?;", "let factor = self.dot_multiplier(mods, if FAULT { Some(cfg) } else { None }, name::CHAOS_DOT_MULTIPLIER)?;"),
    # The cfgs
    ("let (flags, keywords) = dot_masks(data, cfgs.get(pass), ailment, kind).unzip();", "let (flags, keywords) = dot_masks(data, cfgs.get(if FAULT { skill } else { pass }), ailment, kind).unzip();"),
    ("Parent::Either(cond, own)", "if FAULT { Parent::None } else { Parent::Either(cond, own) }"),
    ("let own = own.ok_or(Refuse::Unsupported(\"a pass without a cfg\"))?[ailment.at()];", "let own = own.ok_or(Refuse::Unsupported(\"a pass without a cfg\"))?[if FAULT { 0 } else { ailment.at() }];"),
    # nil, false and 0
    ("let base = base.or(Value::Num(self.data.dotting_duration_base[ailment.at()]));", "let base = if FAULT { Value::Num(self.data.dotting_duration_base[ailment.at()]) } else { base.or(Value::Num(self.data.dotting_duration_base[ailment.at()])) };"),
    ("if !base.truthy() {", "if !base.truthy() || FAULT {"),
    ("self.set(field::DECAY_INFLICTED, own.map_or(Value::Nil, Value::Num))?;", "self.set(field::DECAY_INFLICTED, own.map_or(if FAULT { Value::ZERO } else { Value::Nil }, Value::Num))?;"),
    # Refusals
    ("if both == 2 &&", "if !FAULT && both == 2 &&"),
    ("own.iter().any(by_order)", "!FAULT && own.iter().any(by_order)"),
]
# Changes that no state can show: (what, the line, which of these places in the line, the reason)
EQUAL = [
    ("wrong", "let (flags, keywords) = dot_masks(data, cfgs.get(pass), ailment, kind).unzip();", 0, "dot_cfg sets the masks again where they differ"),
    ("bound", "let factor = max(own_mod * self.enemy_mod(None, &names)?, 0.0);", 0, "the next line has the same bound, as upstream"),
    ("number", "let own = on_hit * (1.0 - crit / 100.0) + on_crit * crit / 100.0;", 0, "no state with values from the data: both chances are 0 or both are 100, and the sum has a bound of 100"),
    ("number", "let own = on_hit * (1.0 - crit / 100.0) + on_crit * crit / 100.0;", 1, "the same"),
    ("number", "let mut duration = if inc_crit == 0.0 || crit == 0.0 {", 0, "no state with values from the data: the general formula differs only for an increase for crits between 0 and 0.75"),
    ("number", "let mut duration = if inc_crit == 0.0 || crit == 0.0 {", 1, "the same for the chance of a crit"),
    ("number", "let mut shares = [0.0; 2];", 0, "every share is written"),
    ("name", "let can_crit = !self.pass_flag(pass, name::AILMENTS_ARE_NEVER_FROM_CRIT)?;", 0, "without the flag the sum for crits counts, but ailment_crit makes their chance 0"),
    ("condition", "if cfgs.get(cfg).keywords != Some(keywords) {", 0, "the load has seen the keywords of the skill's cfg that the section gets"),
    ("frame", "let most = self.number_or(self.place.output, field::STACKS_MAX[ailment], 1.0)?;", 0, "no fixture has a minion with a result in both hands"),
]


class Faults(NamedTuple):
    """Where the mistakes of a section go"""
    section: shadow_ailment.Section
    # The module, the first text that a pattern may change, and a method for the cfgs of the section
    file: str
    begin: str
    cfgs: str
    # Its field in Place of offence.rs
    dots: str
    wrong: list
    equal: list
    # The functions of offence_hit.rs that the section calls, and what no pattern finds in them
    shared: tuple = ()
    shared_wrong: tuple = ()


AILMENTS = Faults(shadow_ailment.AILMENTS, "offence_ailment", "impl DotCfgs {", """
impl DotCfgs {
    pub(crate) fn all(&self) -> [CfgId; 12] {
        let other = [self.decay, self.burning_taken, self.burning_type];
        std::array::from_fn(|at| if at < 9 { self.by_pass[at / 3].map_or(self.decay, |own| own[at % 3]) } else { other[at - 9] })
    }
}
impl Offence<'_> {
    fn dots(&self) -> Vec<Id> {
        let dots = &self.place.dots;
        let first = self.state.passes[0].and_then(|pass| dots.by_pass[pass_at(pass.hand)]);
        first.into_iter().flatten().chain(dots.all()).collect()
    }
}
""", "dots", WRONG, EQUAL, ("fn enemy_flag(", "fn hit_speed(", "fn enemy_resistance("), (
    ("} else if self.skill.party_resist[kind.at()].0.truthy() {", "} else if !FAULT && self.skill.party_resist[kind.at()].0.truthy() {"),
))
SHARED = "offence_hit"


def regions(of, text):
    """The parts of offence_hit.rs that the section shares with O-e"""
    for name in of.shared:
        if text.count(name) != 1:
            raise SystemExit(f"{text.count(name)} functions {name}")
        yield text.index(name), text.index("\n    }\n", text.index(name))


def places(wrongs, parts, text):
    """The faults as (start, end, what, replacement)"""
    spans = []
    for code, wrong in wrongs:
        pattern = r"\s*".join(re.escape(part) for part in re.findall(r"\w+|[^\w\s]", code))
        found = list(re.finditer(pattern, text))
        if len(found) != 1:
            raise SystemExit(f"{len(found)} places for {code}")
        spans.append((*found[0].span(), "wrong", wrong))
    taken = [span[:2] for span in spans]
    for (begin, finish), (what, pattern, new) in itertools.product(parts, PATTERNS):
        for found in re.finditer(pattern, text[begin:finish]):
            start, end = (begin + at for at in found.span(1))
            line = text[text.rfind("\n", 0, start) + 1:text.find("\n", start)].strip()
            if not line.startswith("//") and all(end <= a or start >= b for a, b in taken):
                spans.append((start, end, what, new.replace("@(", "").replace("@", "\0") if what != "bound" else f"bounded(fault(#), {text[start:end - 1]}, "))
    # An outer one before those inside it
    return sorted(spans, key=lambda span: (span[0], -span[1]))


def build(of):
    shutil.rmtree(COPY / "crate", ignore_errors=True)
    shutil.copytree("native/src", COPY / "crate/src")
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(Path("native", name), COPY / "crate" / name)
    faults = []

    def planted(text, spans, start, end):
        """The text between with the faults that lie inside"""
        out = []
        while spans and spans[0][0] < end:
            at, last, what, new = spans.pop(0)
            row = text.count("\n", 0, at) + 1
            faults.append((what, row, text.splitlines()[row - 1].strip(), text[at:last]))
            number = str(len(faults))
            if last > end:
                raise SystemExit(f"overlap at {text[at:last]}")
            out.append(text[start:at])
            new = new.replace("#", number).replace("FAULT", f"fault({number})")
            out.append(new.replace("\0", planted(text, spans, at, last)))
            start = last
        return "".join(out) + text[start:end]

    path = COPY / "crate" / FOLDER / f"{of.file}.rs"
    text = path.read_text(encoding="utf-8")
    early = text[:text.index("impl Offence<'_> {")]
    path.write_text(planted(text, places(of.wrong, [(text.index(of.begin), len(text))], text), 0, len(text)) + HELPERS + of.cfgs, encoding="utf-8")
    count = sum(row <= early.count("\n") for _, row, *_ in faults)
    if of.shared:
        path = path.with_name(f"{SHARED}.rs")
        text = path.read_text(encoding="utf-8")
        text = planted(text, places(of.shared_wrong, list(regions(of, text)), text), 0, len(text))
        path.write_text(text + f"use super::{of.file}::{{bounded, fault}};\n", encoding="utf-8")
    with open(COPY / "crate" / SHADOW, "a", encoding="utf-8") as file:
        file.write(RUNNER.replace("EARLY", str(count)).replace("FILE", of.file).replace("DOTS", of.dots))
    env = dict(os.environ, CARGO_TARGET_DIR=str((COPY / "build").resolve()), RUSTFLAGS="-Awarnings")
    done = slots.run(["cargo", "build", "--locked", "--release", "--quiet", "--manifest-path", str(COPY / "crate/Cargo.toml")], env=env, capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(done.stderr[-6000:])
    return faults


def main(of=AILMENTS):
    parser = argparse.ArgumentParser()
    parser.add_argument("--jobs", type=int, default=slots.jobs(2))
    args = parser.parse_args()
    faults = build(of)
    env = {"POB_AILMENT_DLL": f"../{(COPY / 'build/release/pob_power.dll').as_posix()}", "POB_AILMENT_FAULTS": str(len(faults))}
    shown, failures = {}, []
    with ThreadPoolExecutor(args.jobs) as pool:
        runs = [pool.submit(shadow_ailment.launch, of.section, shadow_ailment.fixture(name), states=of.section.named, candidates=1, env=env)
                for name in ("DualWield", "Fireball", "Minion")]
        for run in runs:
            rows = run.result()
            if shadow_ailment.total(rows)["differences"]:
                failures.append(f"differences without a mistake: {shadow_ailment.lines(rows, 'difference')[0]}")
            for number, why in shadow_ailment.lines(rows, "fault"):
                if why:
                    shown.setdefault(int(number), why)
    equal, seen = {entry[:3] for entry in of.equal}, {}
    for number, (what, row, line, code) in enumerate(faults, 1):
        seen[what, row] = seen.get((what, row), -1) + 1
        place = (what, line, seen[what, row])
        if (number in shown) == (place in equal):
            failures.append(f"{'found' if number in shown else 'missed'} {what} {number}, line {row}: {code[:60]!r} in {line} {place[2]}")
        equal.discard(place)
    failures += [f"EQUAL has {place}, which is not in the source" for place in equal]
    print(f"{len(shown)} of {len(faults)} mistakes found, {len(faults) - len(shown)} not")
    for failure in failures:
        print("FAILED", failure)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
