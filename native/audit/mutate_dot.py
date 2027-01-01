"""Plants mistakes in a copy of native/src/calc/offence_dot.rs and requires that a named state of shadow_dot_cases.lua
shows each. mutate_ailment.py has the patterns and the method. Run from the root after a release build and
shadow_dot.py. Exit 1 if a mistake is missed or an entry of EQUAL is found."""
import mutate_ailment
import shadow_dot

WRONG = [
    # The cfgs
    ("Ok((flags, flags & !data.spell))", "Ok((flags, if FAULT { flags } else { flags & !data.spell }))"),
    ("let keywords = keywords.ok_or(Refuse::NilArithmetic)? & !data.keyword_hit;",
     "let keywords = keywords.ok_or(Refuse::NilArithmetic)? & if FAULT { !0 } else { !data.keyword_hit };"),
    ("let own = keywords | data.keyword_dot[kind.at()];", "let own = keywords | if FAULT { 0 } else { data.keyword_dot[kind.at()] };"),
    ("skill_part: of.skill_part,", "skill_part: if FAULT { Value::Nil } else { of.skill_part },"),
    ("skill_types: of.skill_types.clone(),", "skill_types: if FAULT { None } else { of.skill_types.clone() },"),
    ("slot_name: of.slot_name,", "slot_name: if FAULT { Value::Nil } else { of.slot_name },"),
    ("let own = self.place.skill_dots.by_type[kind.at()];", "let own = if FAULT { self.place.skill_dots.taken } else { self.place.skill_dots.by_type[kind.at()] };"),
    # Order and rounding
    ("self.out_or(field::DECAY_UPTIME_RATIO, 0.0)? / 100.0;", "self.out_or(field::DECAY_UPTIME_RATIO, 0.0)? * if FAULT { 0.01 } else { 1.0 } / if FAULT { 1.0 } else { 100.0 };"),
    ("taken = (1.0 - resist / 100.0) * (1.0 + inc / 100.0) * more;",
     "taken = if FAULT { (1.0 - resist / 100.0) * ((1.0 + inc / 100.0) * more) } else { (1.0 - resist / 100.0) * (1.0 + inc / 100.0) * more };"),
    ("let total = base * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * aura * taken;",
     "let total = if FAULT { base * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * (aura * taken) } else { base * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * aura * taken };"),
    ("sum += old.num()?;", "if FAULT { sum += old.num()? - total } else { sum += old.num()?; }"),
    ("let rate = self.use_rate(cooldown)?;", "let rate = if FAULT { self.out(field::SPEED)? } else { self.use_rate(cooldown)? };"),
    ("return Ok(1.0 / (self.out(field::TOTAL_FIRING_TIME)? + reload.num()?));", "return Ok(1.0 / (self.out(field::TOTAL_FIRING_TIME)? + reload.num()?) / if FAULT { repeats } else { 1.0 });"),
    ("return throwing.or(laying).num();", "return if FAULT { laying.or(throwing).num() } else { throwing.or(laying).num() };"),
    ("let share = combined / self.state.monster_life * 100.0;", "let share = if FAULT { combined * 100.0 / self.state.monster_life } else { combined / self.state.monster_life * 100.0 };"),
    ("self.set(field::PARRY_DEBUFF_DURATION, duration.num()? * own * lasts)?;",
     "self.set(field::PARRY_DEBUFF_DURATION, if FAULT { duration.num()? * (own * lasts) } else { duration.num()? * own * lasts })?;"),
    ("self.set(field::COMBINED_DPS, combined * cull * reserved)", "self.set(field::COMBINED_DPS, if FAULT { combined * (cull * reserved) } else { combined * cull * reserved })"),
    # Mistakes of upstream that the port has to repeat
    ("combined = base + self.out(field::AILMENT_DAMAGE[ailment])?;", "combined = if FAULT { combined } else { base } + self.out(field::AILMENT_DAMAGE[ailment])?;"),
    # Where the costs go, and the order of the damage over time
    ("CostOutput::Mana if shield => PerSecond::Shared(CostOutput::EsPerSecond),", "CostOutput::Mana if shield && !FAULT => PerSecond::Shared(CostOutput::EsPerSecond),"),
    ("total.or(one).or(Value::ZERO).num()", "if FAULT { one.or(total) } else { total.or(one) }.or(Value::ZERO).num()"),
    # Refusals
    ("if self.place.player != output {", "if self.place.player != output || FAULT {"),
    ("if hit.is_some() {", "if hit.is_some() && !FAULT {"),
]
# Changes that no state can show, in the form of mutate_ailment.py
EQUAL = [
    ("condition", "if self.skill.summons_skeletons.0.truthy() {", 0, "no skill has the name that Heartbound Loop asks for"),
    ("name", "let rows = [name::HEARTBOUND_LOOP_SELF_DAMAGE];", 0, "the same"),
    ("condition", "if !self.calc.list(mods, None, &rows)?.is_empty() {", 0, "the same"),
    ("other cfg", "if !self.calc.list(mods, None, &rows)?.is_empty() {", 0, "the same"),
    ("other cfg", "if !self.calc.list(mods, None, &rows)?.is_empty() {", 1, "the same"),
    ("number", "let with = base + self.out_or(field::TOTAL_DOT, 0.0)?;", 0, "total_dot has written it"),
    ("number", "let dots = self.out_or(field::TOTAL_DOT, 0.0)?", 0, "the same"),
]
DOTS = mutate_ailment.Faults(shadow_dot.DOTS, "offence_dot", "impl SkillDots {", """
impl SkillDots {
    pub(crate) fn all(&self) -> [CfgId; 6] {
        std::array::from_fn(|at| if at < 5 { self.by_type[at] } else { self.taken })
    }
}
impl Offence<'_> {
    fn dots(&self) -> Vec<Id> {
        self.place.skill_dots.all().to_vec()
    }
}
use super::names::Name;
""", "skill_dots", WRONG, EQUAL)


if __name__ == "__main__":
    raise SystemExit(mutate_ailment.main(DOTS))
