"""Compares native/src/calc/defence_recovery.rs with the end of calcs.defence (shadow_recovery.lua). Run
from the root after a release build. Synthetic fixtures only.

Without arguments: each of CHECKED with its candidates and with made states, then the planted faults of
FAULTS and writes that come too late, each of which a named state of FAULT_FIXTURE has to find, and one
candidate with a wrong number.
Exit 1 on a difference, a refused or missing candidate, a line that no made state reaches, or a fault
that passes.
With --timing, the cost per call, one fixture at a time."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import contextlib
import io
import os
from pathlib import Path
import shutil
import sys
from zlib import crc32

import slots
# The same candidates of the same fixtures
from shadow_ehp import CANDIDATES, FAULT_FIXTURE, LIBRARY, MINIMUM

# Below the DLL's target directory, so nothing here can be mistaken for the real one
FAULT_CRATE = Path("native/target/recovery-faults")
RANDOM = 300
# What runs without names. No other fixture found a random mistake that Recovery misses. The others have a minion
# and the calls of Full DPS.
CHECKED = ("Recovery", "Minion", "PlagueBearer")
# Self-tests of a fixture with a candidate: wrong states, and every value of one candidate changed
SELF_TESTS = 500
# Calls per candidate if it is not one: Full DPS runs calcs.perform again for each of its skills, without
# the defence estimations.
CALLS = {"PlagueBearer": 4}

# Outputs of the player that have their last value after calcs.defence, and after the defence estimations.
# Neither offence nor anything else in calcs.perform changes them, so a ranking by them can end there. The
# three that data.powerStatList does not have are for its combined value of defence.
FINAL = {"defence": set("LifeUnreserved LifeRegenRecovery EnergyShieldRegenRecovery Life LifeRegen Armour Evasion EnergyShield EnergyShieldRecoveryCap "
                        "EnergyShieldRegen Mana ManaRegen Ward Spirit Str Dex Int TotalAttr EffectiveMovementSpeedMod LightRadiusMod BlockChance "
                        "SpellBlockChance SpellSuppressionChance EffectiveLootRarityMod".split())}
FINAL["estimations"] = FINAL["defence"] | {"TotalEHP", "SecondMinimalMaximumHitTaken"} | {
    kind + stat for kind in ("Physical", "Lightning", "Cold", "Fire", "Chaos") for stat in ("MaximumHitTaken", "TakenHit")}

# Original and wrong expression. Each original is unique in defence_recovery.rs. A wrong text that is no
# expression says itself where it tests FAULT.
FAULTS = [
    # Arcane Surge
    ("!self.calc.condition(db, affected)?.truthy()", "true"),
    ("!self.flag(name::CONDITION_ARCANE_SURGE)?", "true"),
    ("self.calc.set_condition(db, affected, true)?", "()"),
    ("self.inc(&[name::ARCANE_SURGE_EFFECT, name::BUFF_EFFECT_ON_SELF])?", "self.inc(&[name::ARCANE_SURGE_EFFECT])?"),
    ("self.flag(name::ARCANE_SURGE_LIFE_REGEN)?", "false"),
    ("self.max(name::ARCANE_SURGE_MANA_REGEN)?.unwrap_or(20.0)", "20.0"),
    ("self.max(name::ARCANE_SURGE_CAST_SPEED)?.unwrap_or(15.0)", "15.0"),
    ("self.max(name::ARCANE_SURGE_DAMAGE)?.unwrap_or(0.0)", "0.0"),
    ("if damage != 0.0 {\n            self.new_mod(Mod {", "if damage != 0.0 || FAULT {\n            self.new_mod(Mod {"),
    ("Mod::new(name::REGEN[pool], MORE, regen * effect, from)", "Mod::new(name::REGEN[pool], INC, regen * effect, from)"),
    ("flags: self.data.cast", "flags: if FAULT { 0 } else { self.data.cast }"),
    ("flags: self.data.spell", "flags: if FAULT { self.data.cast } else { self.data.spell }"),
    ("Mod::new(name::SPEED, INC, speed * effect, from)", "Mod::new(name::SPEED, INC, speed, from)"),
    ("Mod::new(name::DAMAGE, MORE, damage * effect, from)", "Mod::new(name::DAMAGE, MORE, damage, from)"),
    # Recovery rates
    ("self.set(field::RECOVERY_RATE_MOD[Resource::Life], 1.0)?", "()"),
    ("resource == Resource::Life && self.flag(name::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH)?", "false"),
    # Regeneration
    ("self.out_or(field::RESOURCE[resource], 0.0)?", "self.out(field::RESOURCE[resource])?"),
    ("[name::REGEN[resource], name::RECOVERY_RATE[resource]]", "[name::REGEN[resource], Name::NIL]"),
    ("self.out_or(field::RECOVERY_RATE_MOD[resource], 1.0)?", "1.0"),
    ("self.flag(name::NO_REGEN[resource])?", "false"),
    ("self.set(field::REGEN[resource], 0.0)?", "()"),
    ("if inc != 0.0 {\n                    for", "if inc != 0.0 || FAULT {\n                    for"),
    ("self.flag(name::REGEN_TO_REGEN[resource][other])?", "false"),
    ("inc = 0.0;", "if !FAULT { inc = 0.0 }"),
    ("source::INSTEAD_APPLIES_TO[resource_name][other_name]", "source::INSTEAD_APPLIES_TO[other_name][resource_name]"),
    ("base + pool * percent / 100.0;\n                let regen", "base + if FAULT { 0.0 } else { pool } * percent / 100.0;\n                let regen"),
    ("base_regen * (1.0 + inc / 100.0) * more", "base_regen * ((1.0 + inc / 100.0) * more)"),
    ("regen != 0.0", "true"),
    ("regen != 0.0", "regen > 0.0"),
    ("self.flag(name::REGENERATION_RECOVERS[resource][other])?", "false"),
    ("Mod::new(name::RECOVERY[other], BASE, regen, from)", "Mod::new(name::RECOVERY[other], BASE, round_to(regen, 1), from)"),
    ("regen_rate = round_to(regen, 1);", "regen_rate = if FAULT { regen } else { round_to(regen, 1) };"),
    ("self.set(field::REGEN[resource], regen_rate)?", "()"),
    ("self.set(field::REGEN_INC[resource], inc)?", "()"),
    ("base + pool * percent / 100.0;\n            let degen_rate", "base + if FAULT { 0.0 } else { pool } * percent / 100.0;\n            let degen_rate"),
    ("base_degen > 0.0", "base_degen != 0.0"),
    ("base_degen * self.mod_(&[name::DEGEN[resource]])?", "base_degen"),
    ("self.base(&[name::RECOVERY[resource]])? * recovery_rate_mod", "self.base(&[name::RECOVERY[resource]])?"),
    ("self.base(&[name::OVERFLOW_RECOVERY[resource]])?", "0.0"),
    ("if self.flag(name::UNAFFECTED_BY_REGEN[resource])? {", "if self.flag(name::UNAFFECTED_BY_REGEN[resource])? && !FAULT {"),
    ("regen_rate - degen_rate + recovery_rate + overflow", "regen_rate + degen_rate + recovery_rate + overflow"),
    ("self.flag(name::ZEALOTS_OATH)?", "false"),
    ("self.flag(name::ZEALOTS_OATH)? && total > 0.0", "self.flag(name::ZEALOTS_OATH)?"),
    ("Mod::new(to, BASE, total - recovery_rate, from)", "Mod::new(to, BASE, total, from)"),
    ("total = 0.0;\n                self.set(field, total)?;", "total = 0.0;\n                if !FAULT { self.set(field, total)?; }"),
    ("if total > 0.0 {\n                let from = From::Text(source::REGEN", "if total >= if FAULT { 0.0 } else { f64::from_bits(1) } {\n                let from = From::Text(source::REGEN"),
    ("name::CONDITION_CAN_GAIN[resource]", "name::CONDITION_CAN_GAIN[Resource::Life]"),
    ("if pool > 0.0 {", "if pool != 0.0 && FAULT || pool > 0.0 {"),
    ("round_to(total / pool * 100.0, 1)", "total / pool * 100.0"),
    ("total / pool * 100.0", "total * 100.0 / pool"),
    ("|| self.flag(name::CANNOT_GAIN[resource])?", "|| (!FAULT && self.flag(name::CANNOT_GAIN[resource])?)"),
    # Recharge
    ("(!self.flag(name::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH)?).into()", "Value::True"),
    ("            Value::Nil\n        };\n        self.set(field::ENERGY_SHIELD_RECHARGE_APPLIES_TO_LIFE", "            if FAULT { Value::False } else { Value::Nil }\n        };\n        self.set(field::ENERGY_SHIELD_RECHARGE_APPLIES_TO_LIFE"),
    ("self.flag(name::NO_ENERGY_SHIELD_RECHARGE)?\n            ||", "(!FAULT && self.flag(name::NO_ENERGY_SHIELD_RECHARGE)?)\n            ||"),
    ("self.flag(name::CANNOT_GAIN[shield])?", "false"),
    ("self.set(field, to_shield)?", "()"),
    ("return self.set(field::ENERGY_SHIELD_RECHARGE, 0.0);", "return if FAULT { Ok(()) } else { self.set(field::ENERGY_SHIELD_RECHARGE, 0.0) };"),
    ("!to_life.truthy() && !to_shield", "!to_shield"),
    ("base * self.data.energy_shield_recharge_base", "base * 0.2"),
    ("base * (1.0 + inc / 100.0) * more", "base * (1.0 + inc / 100.0)"),
    ("round_to(recharge * rate, 1)", "round_to(recharge, 1)"),
    ("Some(base) => base,", "Some(base) if !FAULT => base,\n            Some(_) => self.data.energy_shield_recharge_delay,"),
    ("self.data.energy_shield_recharge_delay + self.base(&faster)?", "self.data.energy_shield_recharge_delay"),
    ("base / (1.0 + self.inc(&faster)? / 100.0)", "base * (1.0 + self.inc(&faster)? / 100.0)"),
    # Recoup
    ("self.set(field::ANY_RECOUP, 0.0)?", "()"),
    ("self.add_to_shield_recoup(recoup, resource, name::RECOUP[shield])?", "()"),
    ("self.add_to_shield_recoup(recoup, resource, name::DAMAGE_RECOUP[damage][shield])?", "()"),
    ("if self.no_regen(resource)? {\n                continue;", "if self.no_regen(resource)? && !FAULT {\n                continue;"),
    ("recoup > 0.0", "recoup != 0.0"),
    ("duration == 0.0", "false"),
    ("self.more(&[name::REGEN[resource]])?", "1.0"),
    ("self.inc(&[name::REGEN[resource]])?", "0.0"),
    ("* more * rate", "* more * if FAULT { 1.0 } else { rate }"),
    ("self.set(field::PSEUDO_RECOUP[resource], recoup)?;\n                self.add_to_any_recoup(recoup)?;", "self.set(field::PSEUDO_RECOUP[resource], recoup)?;\n                if !FAULT { self.add_to_any_recoup(recoup)?; }"),
    ("recoup * self.out(field::RECOVERY_RATE_MOD[resource])?", "recoup"),
    ("self.add_to_any_recoup(recoup)\n", "if FAULT { Ok(()) } else { self.add_to_any_recoup(recoup) }\n"),
    ("rows.first()", "rows.last()"),
    ("return Err(Refuse::Raises(\"attempt to index a nil value\"));", "return if FAULT { Ok(()) } else { Err(Refuse::Raises(\"attempt to index a nil value\")) };"),
    ("From::Row(row)", "From::Nothing"),
    ("self.calc.replace_mod(db, new)?", "self.calc.new_mod(db, new)?"),
    # Damage reduction
    ("self.max(name::DAMAGE_REDUCTION_MAX)?", "None::<f64>"),
    ("Mod::new(name, BASE, 100.0, From::Nothing)", "Mod::new(name, BASE, 100.0, From::Text(source::ARCANE_SURGE))"),
    ("self.max(name::DAMAGE_REDUCTION_MAX_OF[damage])?", "None::<f64>"),
    ("min(cap, self.out(field::DAMAGE_REDUCTION_MAX)?)", "cap"),
    ("if_elemental(damage, name::ELEMENTAL_DAMAGE_REDUCTION)", "name::ELEMENTAL_DAMAGE_REDUCTION"),
    ("min(max(0.0, base), cap)", "min(base, cap)"),
    ("self.set(field::BASE_DAMAGE_REDUCTION[damage], global_max)?", "self.set(field::BASE_DAMAGE_REDUCTION[damage], max(0.0, base))?"),
    ("min(global_max + when_hit, cap)", "min(when_hit, cap)"),
    ("self.set(field::BASE_DAMAGE_REDUCTION_WHEN_HIT[damage], global_max)?",
     "{ let base = self.out(field::BASE_DAMAGE_REDUCTION[damage])?; self.set(field::BASE_DAMAGE_REDUCTION_WHEN_HIT[damage], base + when_hit)? }"),
    # Movement
    ("self.first(name::MOVEMENT_SPEED)?", "None::<f64>"),
    ("(1.0 + base) * self.mod_(&[name::MOVEMENT_SPEED])?", "self.mod_(&[name::MOVEMENT_SPEED])?"),
    ("round_to((1.0 + base) * self.mod_(&[name::MOVEMENT_SPEED])?, 3)", "(1.0 + base) * self.mod_(&[name::MOVEMENT_SPEED])?"),
    ("!self.flag(name::MOVEMENT_SPEED_EQUAL_HIGHEST_LINKED_PLAYERS)?", "true"),
    ("self.speed_of_linked_players()?", "match self.speed_of_linked_players()? { speed if speed.same(Value::ZERO) => Value::Nil, speed => speed }"),
    ("Some(output) => self.calc.out(output, field::MOVEMENT_SPEED_MOD),", "Some(output) => self.calc.out(if FAULT { self.actor.output } else { output }, field::MOVEMENT_SPEED_MOD),"),
    ("None => Err(Refuse::Raises(\"attempt to index field 'partyMembers'\")),", "None => if FAULT { Ok(Value::Nil) } else { Err(Refuse::Raises(\"attempt to index field 'partyMembers'\")) },"),
    ("if self.flag(name::MOVEMENT_SPEED_CANNOT_BE_BELOW_BASE)? {", "if self.flag(name::MOVEMENT_SPEED_CANNOT_BE_BELOW_BASE)? && !FAULT {"),
    ("max(speed, 1.0)", "1.0"),
    ("self.out(field::ACTION_SPEED_MOD)?", "self.out_or(field::ACTION_SPEED_MOD, 1.0)?"),
    ("round_to(speed, 3)", "speed"),
    ("self.calc.flag(enemy, None, &[name::BLIND])?.truthy()", "self.flag(name::BLIND)?"),
    ("[name::BLIND_EFFECT, name::BUFF_EFFECT_ON_SELF]", "[name::BLIND_EFFECT, Name::NIL]"),
    ("mod_(&self.calc, enemy, None, &names)?", "self.mod_(&names)?"),
    ("base / speed", "base"),
    # Recovery on block
    ("!self.flag(name::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH)?;\n        for", "FAULT || !self.flag(name::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH)?;\n        for"),
    ("self.set(field::LIFE_ON_BLOCK, 0.0)?", "()"),
    ("self.set(field::LIFE_ON_SUPPRESS, 0.0)?", "()"),
    # Avoidance of damage
    ("self.set(field::SPECIFIC_TYPE_AVOIDANCE, false)?", "()"),
    ("min(self.base(&[name::AVOID_DAMAGE_CHANCE[damage]])?, cap)", "self.base(&[name::AVOID_DAMAGE_CHANCE[damage]])?"),
    ("chance > 0.0", "chance != 0.0"),
    ("self.set(field::SPECIFIC_TYPE_AVOIDANCE, true)?", "()"),
    ("min(self.base(&[name::AVOID_PROJECTILES_CHANCE])?, cap)", "self.base(&[name::AVOID_PROJECTILES_CHANCE])?"),
    ("min(chance, cap)", "chance"),
    ("return Ok(100.0);", "if !FAULT { return Ok(100.0); }"),
    ("min(self.base(&[avoid])?, 100.0)", "self.base(&[avoid])?"),
    ("self.set(field, immune)?", "self.set(field, immune.truthy())?"),
    # Avoidance of ailments
    ("self.flag(name::SPELL_SUPPRESSION_APPLIES_TO_AILMENT_AVOIDANCE)?", "false"),
    ("(percent * spell_suppression_chance).floor()", "(percent * spell_suppression_chance)"),
    ("(percent * spell_suppression_chance)", "(percent * min(spell_suppression_chance, 100.0))"),
    ("(percent * spell_suppression_chance)", "(self.base(&[name::SPELL_SUPPRESSION_APPLIES_TO_AILMENT_AVOIDANCE_PERCENT])? * spell_suppression_chance / 100.0)"),
    ("Mod::new(name::AVOID_ELEMENTAL_AILMENTS, BASE, avoid, from)", "Mod::new(name::AVOID_AILMENTS, BASE, avoid, from)"),
    ("if self.flag(shock_to_all)? {", "if self.flag(shock_to_all)? && !FAULT {"),
    ("if base != 0.0 {", "if base != 0.0 || FAULT {"),
    ("self.flag(name::INDOMITABLE_WILL)?", "false"),
    ("!pool.truthy()", "!will"),
    ("!pool.truthy()", "(!pool.truthy() || pool.same(Value::ZERO))"),
    ("pool.num()?", "pool.num().unwrap_or(0.0)"),
    ("(pool.num()? * percent / 100.0).floor()", "(pool.num()? * percent / 100.0)"),
    ("pool.num()? * percent / 100.0", "pool.num()? * (percent / 100.0)"),
    ("(base + added) * inc * more", "(base + added) * (inc * more)"),
    ("(base + added)", "added"),
    ("self.flag(name::AILMENT_IMMUNE[ailment])?", "false"),
    ("self.base(&[name::AVOID_AILMENT[ailment], name::AVOID_AILMENTS])?", "self.base(&[name::AVOID_AILMENT[ailment]])?"),
    (";\n                min(avoid, 100.0).floor()", ";\n                if FAULT { min(avoid, 100.0) } else { min(avoid, 100.0).floor() }"),
    ("self.flag(shock_to_all)? && ailment != Ailment::Shock", "self.flag(shock_to_all)?"),
    ("name::ELEMENTAL_AILMENT_IMMUNE", "Name::NIL"),
    ("                    name::AVOID_AILMENTS,\n", "                    if FAULT { Name::NIL } else { name::AVOID_AILMENTS },\n"),
    ("                    name::AVOID_ELEMENTAL_AILMENTS,\n", "                    if FAULT { Name::NIL } else { name::AVOID_ELEMENTAL_AILMENTS },\n"),
    ("avoid += self.base(&avoid_shock)?;\n                }\n                min(avoid, 100.0).floor()", "avoid += self.base(&avoid_shock)?;\n                }\n                if FAULT { avoid.floor() } else { min(avoid, 100.0).floor() }"),
    ("if shock_applies {", "if shock_applies {\n                    if FAULT { avoid = min(avoid, 100.0); }"),
    # Effects on self
    ("self.flag(name::SILENCE_IMMUNE)?", "false"),
    ("            curse\n        };", "            if FAULT { 0.0 } else { curse }\n        };"),
    ("min(self.base(&[name::REDUCE_CRIT_EXTRA_DAMAGE])?, 100.0)", "self.base(&[name::REDUCE_CRIT_EXTRA_DAMAGE])?"),
    ("self.mod_(&[name::LIGHT_RADIUS])?", "1.0"),
    ("max(effect, 0.0)", "effect"),
    ("self.set(field::EXPOSURE_EFFECT_ON_SELF, effect)?", "self.set(field::EXPOSURE_EFFECT_ON_SELF, max(effect, 0.0))?"),
    ("self.set(field::WITHER_EFFECT_ON_SELF, effect)?", "self.set(field::WITHER_EFFECT_ON_SELF, max(effect, 0.0))?"),
    ("10000.0 / (100.0 + rate)", "100.0 - rate"),
    ("factor != 100.0", "false"),
    ("* factor / 100.0", "* if FAULT { 100.0 } else { factor } / 100.0"),
    ("more * (100.0 + self.inc(names)?)", "100.0 + self.inc(names)?"),
    # Durations and magnitudes on self
    ("let to = name::SELF_IGNITE_DURATION_TO_ELEMENTAL_AILMENTS;\n            let from = From::Text(source::FIRESONG);", "let to = name::SELF_IGNITE_DURATION_TO_ELEMENTAL_AILMENTS;\n            let from = From::Text(if FAULT { source::STORMSHROUD } else { source::FIRESONG });"),
    ("if inc != 0.0 {\n                self.new_mod(Mod::new(to, INC", "if inc != 0.0 || FAULT {\n                self.new_mod(Mod::new(to, INC"),
    ("more != 1.0", "true"),
    ("[name::SELF_DURATION[ailment], name::SELF_AILMENT_DURATION]", "[name::SELF_DURATION[ailment], Name::NIL]"),
    ("inc * more / self.expiration(ailment)?", "inc / self.expiration(ailment)? * more"),
    ("self.flag(ignite_to_all)? && ailment != Ailment::Ignite", "self.flag(ignite_to_all)?"),
    ("name::SELF_ELEMENTAL_AILMENT_DURATION", "Name::NIL"),
    ("more *= self.more(&ignite)?;", "if !FAULT { more *= self.more(&ignite)?; }"),
    ("inc += self.inc(&ignite)?;", "if !FAULT { inc += self.inc(&ignite)?; }"),
    ("more * (inc * 100.0) / self.expiration(ailment)?", "more * (inc * (100.0 / self.expiration(ailment)?))"),
    ("self.mod_(&[name::SELF_EFFECT[ailment]])?", "1.0"),
    ("self.flag(name::CONDITION_AILMENT_ON_SELF[ailment])?", "false"),
    ("name::ENEMY_AILMENT_MAGNITUDE[ailment]", "Name::NIL"),
    ("                name::AILMENT_MAGNITUDE,\n", "                if FAULT { Name::NIL } else { name::AILMENT_MAGNITUDE },\n"),
    ("100.0 + rate + self.base(&[name::SELF_EXPIRATION_RATE[ailment]])?", "100.0 + rate"),
]

# Writes of the states LATE in shadow_recovery.lua that are found. Then those without an effect, because
# the only query before the next write asks for a flag that is set anyway. Another state finds both. Then
# those that nothing in the slice reads: later code does, or another write comes first.
LATE_WRITES = 440
LATE_UNSEEN = {("everything", "output MovementSpeedMod 1"), ("Zealot's Oath", "output LifeRegenRecovery 1")}
LATE_UNREAD = {(case, key) for case in ("everything", "Zealot's Oath", "without recovery")
               for key in ("row Speed 1", "row ArmourAppliesToPhysicalDamageTaken 1", "row SelfIgniteDurationToElementalAilments 1", "output SelfShockEffect 1")} | {
    ("everything", key) for key in ("row Damage 1", "row AvoidShockAppliesToElementalAilments 1", "row SelfIgniteDurationToElementalAilments 2",
                                    "output PhysicalDamageMitigatedLifePseudoRecoupDuration 1", "output PhysicalDamageMitigatedEnergyShieldPseudoRecoupDuration 1")}
# File, text and its replacement in the fault crate, which shows queries the state from before a write
MODULE = "crate::calc::defence_recovery"
LATE = [
    ("calc/query.rs", "        Engine::new(self.view(), cfg, &[], self.reads)", f"        {MODULE}::late_query();\n        Engine::new(self.view(), cfg, &[], self.reads)"),
    ("calc/query.rs", "        if self.over.frames.set(frame.0, field, value.into()) {",
     f"        {MODULE}::late_write(\"output\", field, {MODULE}::Old::Output(field.index(), self.out(frame, field)?));\n        if self.over.frames.set(frame.0, field, value.into()) {{"),
    ("calc/query.rs", "        let sym = written(self.binding.condition(condition).sym)?;\n        Ok(self\n            .over\n            .set_condition(",
     f"        let sym = written(self.binding.condition(condition).sym)?;\n        {MODULE}::late_write(\"condition\", condition, {MODULE}::Old::Condition(sym, self.view().condition(db.0, sym)?));\n        Ok(self\n            .over\n            .set_condition("),
    ("calc/query.rs", "        Ok(self.over.write_row(self.base, db.0, row, replaces)?)",
     f"""        let view = self.view();
        let old = view.equal_row(db.0, &row).filter(|_| replaces).map(|(store, at)| view.rows(store, name)[at]);
        let id = self.over.counts.rows;
        {MODULE}::late_write("row", new.name, {MODULE}::Old::Row(id, old));
        Ok(self.over.write_row(self.base, db.0, row, replaces)?)"""),
    ("store.rs", "        let value = output.map_or(Value::Nil, |output| output.get(stat.field));\n        if value.truthy() {",
     f"        let value = output.map_or(Value::Nil, |output| output.get(stat.field));\n        let value = {MODULE}::late_output(stat.field.index(), value);\n        if value.truthy() {{"),
    ("store.rs", "        let map = self.over.stores[store as usize].conditions.get(base)?;\n        Ok(map.get(key))",
     f"        let map = self.over.stores[store as usize].conditions.get(base)?;\n        Ok({MODULE}::late_condition(key, map.get(key)))"),
    ("store.rs", "    pub(crate) fn row(self, id: u32) -> &'a Row {\n", f"    pub(crate) fn row(self, id: u32) -> &'a Row {{\n        let id = {MODULE}::late_row(id).unwrap_or(id);\n"),
    ("store.rs", "    fn accepts(&self, id: u32, kind: Option<Sym>, filter: Filter) -> Eval<Option<&'a Row>> {\n",
     f"    fn accepts(&self, id: u32, kind: Option<Sym>, filter: Filter) -> Eval<Option<&'a Row>> {{\n        if {MODULE}::late_row(id).is_none() {{ return Ok(None); }}\n"),
    ("store.rs", "    fn equal_row(self", "    pub(crate) fn equal_row(self"),
]
PLANTED = """
pub(crate) static FAULT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(crate) fn fault(number: u32) -> bool {
    FAULT.load(std::sync::atomic::Ordering::Relaxed) == number
}
#[unsafe(no_mangle)]
pub extern "C" fn pob_recovery_shadow_fault(number: u32) {
    FAULT.store(number, std::sync::atomic::Ordering::Relaxed);
}

/// What a query sees instead: the value of an output or of a condition, or for a new row the one that
/// it replaced
#[derive(Clone, Copy)]
pub(crate) enum Old {
    Output(usize, Value),
    Condition(u32, Value),
    Row(u32, Option<u32>),
}
/// The write that comes late, as kind and name, and which one of these. Then how many queries see the
/// state from before, queries so far, and that state with the number of queries before the write.
struct Late {
    key: String,
    nth: u32,
    window: u32,
    query: u32,
    old: Option<(Old, u32)>,
}
thread_local! {
    static LATE: std::cell::RefCell<Late> =
        const { std::cell::RefCell::new(Late { key: String::new(), nth: 0, window: 0, query: 0, old: None }) };
}
pub(crate) fn late_query() {
    LATE.with_borrow_mut(|late| late.query += 1);
}
pub(crate) trait Text {
    fn text(self) -> &'static str;
}
impl Text for Name {
    fn text(self) -> &'static str { &name::texts().all[self.index()] }
}
impl Text for Field {
    fn text(self) -> &'static str { &field::texts().all[self.index()] }
}
impl Text for super::names::Condition {
    fn text(self) -> &'static str { &condition::texts().all[self.index()] }
}
pub(crate) fn late_write(kind: &str, name: impl Text, old: Old) {
    LATE.with_borrow_mut(|late| {
        let own = late.key.strip_prefix(kind).and_then(|key| key.strip_prefix(' '));
        if own == Some(name.text()) {
            late.nth = late.nth.wrapping_sub(1);
            if late.nth == 0 {
                late.old = Some((old, late.query));
            }
        }
    });
}
fn late_old() -> Option<Old> {
    LATE.with_borrow(|late| {
        let (old, at) = late.old?;
        (late.query > at && late.query <= at + late.window).then_some(old)
    })
}
pub(crate) fn late_output(field: usize, value: Value) -> Value {
    match late_old() {
        Some(Old::Output(own, old)) if own == field => old,
        _ => value,
    }
}
pub(crate) fn late_condition(sym: u32, value: Value) -> Value {
    match late_old() {
        Some(Old::Condition(own, old)) if own == sym => old,
        _ => value,
    }
}
/// None if the row is not there yet
pub(crate) fn late_row(id: u32) -> Option<u32> {
    match late_old() {
        Some(Old::Row(own, old)) if own == id => old,
        _ => Some(id),
    }
}
/// Returns whether the last one was written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_recovery_shadow_late(name: *const u8, size: usize, nth: u32, window: u32) -> i32 {
    let name = unsafe { std::slice::from_raw_parts(name, size) };
    let key = String::from_utf8(name.into()).unwrap();
    let last = LATE.replace(Late { key, nth, window, query: 0, old: None });
    i32::from(last.old.is_some())
}
"""


def build_faults():
    """A copy of the crate in which pob_recovery_shadow_fault selects one wrong expression."""
    shutil.rmtree(FAULT_CRATE / "crate", ignore_errors=True)
    source = FAULT_CRATE / "crate/src"
    shutil.copytree("native/src", source)
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(Path("native", name), FAULT_CRATE / "crate" / name)
    path = source / "calc/defence_recovery.rs"
    text = path.read_text(encoding="utf-8")
    edits = []
    for number, (right, wrong) in enumerate(FAULTS, 1):
        if text.count(right) != 1:
            raise SystemExit(f"Fault {number}: {text.count(right)} places for {right}")
        edits.append((text.index(right), -len(right), number))
    edits.sort()

    def faulty(start, end):
        """The text between, with the faults of `edits` that begin there. One may lie inside another."""
        out = []
        while edits and edits[0][0] < end:
            at, length, number = edits.pop(0)
            inner = len(edits)
            out.append(text[start:at])
            start = at - length
            if start > end:
                raise SystemExit(f"Fault {number} overlaps another one")
            right, wrong = faulty(at, start), FAULTS[number - 1][1]
            if "FAULT" not in wrong:
                wrong = f"(if FAULT {{ {wrong} }} else {{ {right} }})"
            elif len(edits) != inner:
                raise SystemExit(f"Fault {number} hides another one")
            out.append(wrong.replace("FAULT", f"fault({number})"))
        return "".join(out) + text[start:end]

    path.write_text(faulty(0, len(text)) + PLANTED, encoding="utf-8")
    refusal = ("calc/defence_recovery/shadow.rs", "        let mut slice = Recovery {",
               f"        if super::fault({len(FAULTS) + 1}) {{ return Err(\"planted\".into()); }}\n        let mut slice = Recovery {{")
    for name, right, wrong in (*LATE, refusal):
        text = (source / name).read_text(encoding="utf-8")
        if text.count(right) != 1:
            raise SystemExit(f"Late writes: {text.count(right)} places for {right}")
        (source / name).write_text(text.replace(right, wrong), encoding="utf-8")
    # The warnings are about the faults.
    env = dict(os.environ, CARGO_TARGET_DIR=str((FAULT_CRATE / "build").resolve()), RUSTFLAGS="-Awarnings")
    slots.run(["cargo", "build", "--release", "--quiet", "--manifest-path", str(FAULT_CRATE / "crate/Cargo.toml")], env=env, check=True)
    return (FAULT_CRATE / "build/release/pob_power.dll").as_posix()


def child(arguments):
    import runtime

    print(runtime.run("shadow_recovery.lua", "\x1e".join(arguments)), flush=True)


def launch(path, library=LIBRARY, seed=1, repeats=0, faults=0):
    command = [sys.executable, "-B", __file__, "--child", path.as_posix(), library]
    # A named state has to find each fault, not chance.
    run = slots.run(command + [str(value) for value in (CANDIDATES, 0 if faults > 0 else RANDOM, seed, repeats, faults)],
                    capture_output=True, text=True, errors="replace")
    return [line.split("\t") for line in run.stdout.splitlines()], (run.stderr[-1500:] or f"exit code {run.returncode:#x}") if run.returncode else ""


def report(name, lines, error):
    """Prints what a fixture compared and returns what is wrong."""
    if error:
        return [f"{name}: {error}"]
    failures, sets, refused = [], {}, []
    rows = {line[0]: line[1:] for line in lines}
    for line in lines:
        if line[0] == "set":
            sets[line[1]] = [int(value) for value in line[2:]]
        elif line[0] == "refused":
            refused.append(f"{line[1]}={line[2]}")
    for set_, offered, minimum in zip(("add", "remove", "path"), map(int, rows["candidates"]), MINIMUM[name]):
        for who in {key.split()[1] for key in sets}:
            count = sets.get(f"{set_} {who}", [0, 0])[1]
            calls = CALLS.get(name, 1)
            if count != offered * calls or offered < minimum:
                failures.append(f"{name}: served {count} of {offered * calls} calls for {set_} {who}, at least {minimum * calls} expected")
    calls, served, given_back, differ = map(sum, zip(*sets.values()))
    made_served, made_refused, made_raised, made_wrong, asked = map(int, rows["made"])
    counts = ", ".join(f"{key} {value[1]}/{value[0]}" for key, value in sorted(sets.items()))
    print(f"{name}: {served} of {calls} calls served and equal ({counts}). "
          f"Made states: {made_served} equal, {made_refused} refused, {made_raised} raise in both, {made_wrong} wrong. "
          f"{rows['breakdowns'][0]} calls with a breakdown stay in Lua. {'; '.join(refused)}".rstrip())
    if given_back or differ or made_wrong:
        failures.append(f"{name}: {given_back} calls refused, {differ} differ, {made_wrong} made states wrong, first {rows.get('first')}")
    if rows["unreached"][0] or int(rows["tested"][0]) < SELF_TESTS or made_served < RANDOM * 3 // 4 or not made_refused or not made_raised:
        failures.append(f"{name}: incomplete made states, unreached lines {rows['unreached'][0]}, {rows['tested'][0]} self-tests")
    for stage, stats in FINAL.items():
        changed = stats - {line[2] for line in lines if line[:2] == ["final", stage]}
        if changed:
            failures.append(f"{name}: changed after the {stage}: {sorted(changed)}")
    for line in lines:
        if line[0] == "time":
            print(f"    {line[1]}: median {line[3]} us, lowest {line[4]}, highest {line[5]} over {line[2]} calls")
    return failures


def report_faults(lines, error):
    failures = []
    found = {int(line[1]): line[2] for line in lines if line[0] == "fault"}
    # The last one only refuses and must not be found.
    if error or found.pop(len(FAULTS) + 1, "missing"):
        failures.append(f"faults: {len(found)} ran for {len(FAULTS)}, or a refusal counted as found. {error}")
    for number, (right, wrong) in enumerate(FAULTS, 1):
        if not found.get(number):
            failures.append(f"fault {number} passes: {' '.join(wrong.split())} for {' '.join(right.split())}")
    print(f"{sum(map(bool, found.values()))} of {len(FAULTS)} planted faults found")
    return failures


def report_late(lines):
    """Each write that a query follows has to be noticed if it comes after the query that depends on it."""
    late = [(line[1], line[2], line[3]) for line in lines if line[0] == "late"]
    unread = {(case, key) for case, key, queries in late if queries == "unread"}
    seen = [(case, key, int(queries)) for case, key, queries in late if queries != "unread"]
    unseen = {(case, key) for case, key, queries in seen if not queries}
    found = sum(queries > 0 for *_, queries in seen)
    print(f"{found} writes that come too late found, {len(unseen)} without effect, {len(unread)} that no query reads")
    failures = []
    for what, own, expected in (("no state finds", unseen, LATE_UNSEEN), ("no query reads", unread, LATE_UNREAD)):
        if own != expected:
            failures.append(f"late writes that {what}: new {sorted(own - expected)}, gone {sorted(expected - own)}")
    # Every field, modifier and condition that the slice writes, in any of the states
    written = {line[1] for line in lines if line[0] == "written"}
    missing = written - {key.split()[1] for _, key, _ in late if key.startswith("output ")}
    if missing or found < LATE_WRITES:
        failures.append(f"late writes: {found} found, at least {LATE_WRITES} expected, no state writes {sorted(missing)}")
    return failures


# One change of the lines of FAULT_FIXTURE for each condition of report(). Row, column and new value, or
# what is added to the old one.
ADDED = "set add player"
DAMAGED = {
    "a candidate that is refused": [(ADDED, 2, -1), (ADDED, 3, +1)],
    "a candidate that differs": [(ADDED, 2, -1), (ADDED, 4, +1)],
    "a refusal only": [(ADDED, 3, +1)],
    "a difference only": [(ADDED, 4, +1)],
    "a missing candidate": [(ADDED, 1, -1), (ADDED, 2, -1)],
    "a missing removal": [("set remove player", 1, -1), ("set remove player", 2, -1)],
    "a missing path": [("set path player", 1, -1), ("set path player", 2, -1)],
    "a removal that is offered, but not compared": [("candidates", 1, "20")],
    "no added candidates": [(ADDED, 1, "0"), (ADDED, 2, "0")],
    "fewer candidates than MINIMUM": [("candidates", 0, "90"), (ADDED, 1, "90"), (ADDED, 2, "90")],
    "a wrong made state": [("made", 3, "1")],
    "a line that is not reached": [("unreached", 0, "2085")],
    "few self-tests": [("tested", 0, "69")],
    "few equal made states": [("made", 0, "20")],
    "no refused made state": [("made", 1, "0")],
    "no made state that raises": [("made", 2, "0")],
    "an output that changes after the defence": [("final defence LifeRegen", 1, "Other")],
    "an output that changes after the estimations": [("final estimations TotalEHP", 1, "Other")],
}


def test_reports(lines):
    """report(), report_faults() and report_late() have to notice every kind of damage."""
    def quiet(check, *arguments):
        with contextlib.redirect_stdout(io.StringIO()):
            return check(*arguments)

    failures = [f"a report without damage fails: {why}" for why in quiet(report, FAULT_FIXTURE, lines, "")]
    for name, changes in DAMAGED.items():
        damaged = [list(line) for line in lines]
        for row, column, change in changes:
            line = next(line for line in damaged if " ".join(line).startswith(row))
            line[column + 1] = change if isinstance(change, str) else str(int(line[column + 1]) + change)
        if not quiet(report, FAULT_FIXTURE, damaged, ""):
            failures.append(f"report() passes {name}")
    if not quiet(report, FAULT_FIXTURE, lines, "an error"):
        failures.append("report() passes an error")
    faults = [["fault", str(number), "found"] for number in range(1, len(FAULTS) + 1)] + [["fault", str(len(FAULTS) + 1), ""]]
    unfound = [[*faults[0][:2], ""], *faults[1:]]
    invented = [*faults[:-1], [*faults[-1][:2], "found"]]
    if quiet(report_faults, faults, "") or not all(quiet(report_faults, *run) for run in ((faults[:-1], ""), (faults[1:], ""), (unfound, ""), (invented, ""), (faults, "an error"))):
        failures.append("report_faults() is wrong")
    late = [["late", *key, "unread"] for key in LATE_UNREAD] + [["late", *key, "0"] for key in LATE_UNSEEN] + [["late", "everything", "output Life 1", "7"]] * LATE_WRITES + [["written", "Life"]]
    wrongs = (late[1:], late[:-2], [*late, ["late", "everything", "output Life 1", "0"]], [*late, ["late", "everything", "output Life 1", "unread"]], [*late, ["written", "Other"]], [])
    if quiet(report_late, late) or not all(quiet(report_late, wrong) for wrong in wrongs):
        failures.append("report_late() is wrong")
    return failures


def main():
    if sys.argv[1:2] == ["--child"]:
        return child(sys.argv[2:])
    parser = argparse.ArgumentParser()
    parser.add_argument("fixtures", nargs="*", help="Without fixtures, CHECKED and the faults")
    parser.add_argument("--timing", type=int, default=0, help="Repeats")
    parser.add_argument("--jobs", type=int, default=slots.jobs(3))
    args = parser.parse_args()
    paths = {path.stem: path for folder in ("fixtures", "shadow-fixtures") for path in sorted(Path("native/audit", folder).glob("*.xml"))}
    names = args.fixtures or CHECKED
    failures = []
    with ThreadPoolExecutor(1 if args.timing else args.jobs) as pool:
        # First, because it takes longest
        faults = None if args.fixtures else pool.submit(lambda: launch(paths[FAULT_FIXTURE], build_faults(), faults=len(FAULTS)))
        wrong = None if args.fixtures else pool.submit(lambda: launch(paths[FAULT_FIXTURE], faults=-1))
        runs = pool.map(lambda name: launch(paths[name], seed=crc32(name.encode()) % 2147483646 + 1, repeats=args.timing), names)
        for name, run in zip(names, runs):
            failures += report(name, *run)
            if name == FAULT_FIXTURE and not failures:
                failures += test_reports(run[0])
            sys.stdout.flush()
    if not args.fixtures:
        failures += report_faults(*faults.result()) + report_late(faults.result()[0])
        with contextlib.redirect_stdout(io.StringIO()):
            seen = report(FAULT_FIXTURE, *wrong.result())
        if not any(" 1 differ," in why for why in seen):
            failures.append(f"a candidate with a wrong number is not reported: {seen}")
    for failure in failures:
        print("FAILED", failure)
    if failures:
        return 1
    print("Shadow recovery validated")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
