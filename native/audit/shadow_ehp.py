"""Compares native/src/calc/ehp with calcs.buildDefenceEstimations (shadow_ehp.lua). Run from the root
after a release build. Synthetic fixtures only.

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

import slots

LIBRARY = "native/target/release/pob_power.dll"
# Below the DLL's target directory, so nothing here can be mistaken for the real one
FAULT_CRATE = Path("native/target/ehp-faults")
FAULT_FIXTURE = "Recovery"
# The programs that share the faults. One more makes the late writes.
FAULT_PARTS = 3
CANDIDATES, RANDOM = 100, 1500
# What runs without names. No other fixture found a random mistake that these miss.
CHECKED = ("Recovery", "Minion", "Chained", "ArmourRecoup", "ChargesBuffs")
# Self-tests of a fixture with a candidate: wrong states, and every number of one candidate changed
SELF_TESTS = 880
# Added nodes, removed nodes and paths that a fixture has at least, up to CANDIDATES. Rust has to serve
# all candidates that there are. The numbers only notice a fixture that lost some.
MINIMUM = {
    "ArmourRecoup": (100, 32, 100), "Chained": (75, 0, 61), "ChargesBuffs": (64, 0, 50), "Conversion": (75, 0, 61),
    "Equipped": (100, 13, 100), "Fireball": (100, 8, 100), "ForcedReservation": (66, 0, 52), "LargeTree": (100, 100, 100),
    "Leech": (75, 0, 61), "LifeReservation": (66, 0, 52), "MindOverMatter": (100, 26, 100), "MixedPools": (75, 0, 61),
    "NodeOrder": (69, 0, 55), "PlagueBearer": (75, 0, 61), "Recovery": (100, 17, 100), "Reservation": (100, 32, 100),
    "TimeLost": (100, 10, 100), "TotemReservation": (69, 0, 55), "Ailments": (73, 0, 59), "CastOnCrit": (66, 0, 52),
    "DotCull": (66, 0, 52), "DualWield": (69, 0, 55), "EnemyMods": (100, 43, 100), "EquippedAnoint": (100, 13, 100), "ManaConversion": (75, 0, 61),
    "Minion": (100, 13, 100), "MinionDamage": (66, 0, 52), "OtherWeaponSet": (100, 13, 100), "ProsperoNode": (100, 15, 100),
    "RitualistRing": (100, 15, 100), "SkillNode": (100, 15, 100), "TotemTrap": (64, 0, 50), "WeaponSetNodes": (100, 15, 100),
    "ChargesUsed": (100, 40, 100), "RageOnce": (100, 9, 100), "RageSlows": (100, 52, 100), "StepRefusals": (100, 49, 100),
    "BlockCaps": (69, 0, 55), "BlockRecently": (100, 19, 100), "InoculationReservation": (100, 16, 100),
    "ResourceConversion": (66, 0, 52), "WardConversion": (69, 0, 55),
    "BoostedSlam": (69, 0, 55), "BowArrows": (75, 0, 61), "Grenade": (64, 0, 50),
    "SealedSpell": (66, 0, 52), "WarcrySkill": (69, 0, 55),
}

# File, original and wrong expression. Each original is unique in its file. A wrong text that is no
# expression says itself where it tests FAULT.
DAMAGE, MODULE = "calc/ehp/damage.rs", "calc/ehp/mod.rs"
POOLS, HITS, TAKEN, KERNEL = "calc/ehp/pools.rs", "calc/ehp/hits.rs", "calc/ehp/taken.rs", "ehp.rs"
RECOVERY, MAX_HITS = "calc/ehp/recovery.rs", "calc/ehp/max_hits.rs"
FAULTS = [
    # Refusals
    (DAMAGE, "sum.to_bits() != (armour + energy_shield + evasion).to_bits()", "false"),
    (MODULE, "self.calc.num(self.actor.output, field)", "Ok(self.calc.num(self.actor.output, field).unwrap_or(0.0))"),
    # Chance to not be hit
    (DAMAGE, "self.out(field::SPECIFIC_TYPE_AVOIDANCE)?.truthy()", "false"),
    (DAMAGE, "(melee_evade + projectile_evade + spell + spell_projectile) / 4.0", "(melee_evade + projectile_evade) / 4.0"),
    (DAMAGE, "worst_of > 1.0", "worst_of > 2.0"),
    (DAMAGE, "worst_of == 4.0", "worst_of >= 2.0"),
    # The enemy's critical hits
    (DAMAGE, "enemy_flag(name::NEVER_CRIT)?.truthy()", "false"),
    (DAMAGE, "enemy_flag(name::ALWAYS_CRIT)?.truthy()", "false"),
    (DAMAGE, "self.calc.override_(self.actor.mod_db, None, &own)?", "Value::Nil"),
    (DAMAGE, "max(min(base * inc * (1.0 - evade / 100.0), 100.0), 0.0)", "max(base * inc * (1.0 - evade / 100.0), 0.0)"),
    (DAMAGE, "self.flag(&[name::ENEMY_UNLUCKY_CRIT])?", "false"),
    (DAMAGE, "Some(self.cfgs.hit)", "None"),
    (DAMAGE, "max(crit_damage, 0.0)", "crit_damage"),
    # The enemy's damage
    (DAMAGE, "input[at].or(placeholder[at])", "input[at].or(None)"),
    (DAMAGE, "Some(self.cfgs.enemy)", "None"),
    (DAMAGE, "if self.total_skill > 100.0", "if self.total_skill > 100.0 && !FAULT"),
    (DAMAGE, "self.total + self.total_skill > 100.0", "self.total > 100.0"),
    (DAMAGE, "name::DAMAGE_OF[Damage::Physical]", "name::DAMAGE_OF[Damage::Chaos]"),
    (DAMAGE, "gain + conversions.skill[to] + conversions.plain[to]", "gain + (conversions.skill[to] + conversions.plain[to])"),
    (DAMAGE, "self.set(field::TOTAL_ENEMY_DAMAGE_IN, total_in)?", "()"),
    (DAMAGE, "&env.placeholder_enemy_overwhelm", "&env.placeholder_enemy_pen"),
    # Damage taken as
    (DAMAGE, "if_elemental(damage, name::ELEMENTAL_DAMAGE_TAKEN_AS[dest])", "name::ELEMENTAL_DAMAGE_TAKEN_AS[dest]"),
    (DAMAGE, "if_elemental(damage, name::ELEMENTAL_DAMAGE_FROM_HITS_TAKEN_AS[dest])", "Name::NIL"),
    (DAMAGE, "max(100.0 - dot_total, 0.0)", "100.0 - dot_total"),
    (DAMAGE, "max(100.0 - dest_total, 0.0)", "100.0 - dest_total"),
    (DAMAGE, "enemy * self.shifts.hit[from][to]", "enemy * self.shifts.dot[from][to]"),
    # Damage taken multipliers
    (DAMAGE, "let more = taken_more * self.more(&names)?", "let more = if FAULT { taken_more } else { taken_more * self.more(&names)? }"),
    (DAMAGE, "self.set(field::HIT_TAKEN_HIT_MULT[hit], mult)?", "()"),
    (DAMAGE, "self.resist(damage, field::RESIST_OVER_TIME[damage])?", "self.resist(damage, field::RESIST[damage])?"),
    (DAMAGE, "self.flag(&[name::SELF_IGNORE_RESISTANCE[damage]])?", "false"),
    (DAMAGE, "self.set(field::TAKEN_DOT_MULT[damage], max(mult, 0.0))?", "self.set(field::TAKEN_DOT_MULT[damage], mult)?"),
    # Hits
    (DAMAGE, "=> self.cfgs.impale_attack", "=> if FAULT { self.cfgs.impale_other } else { self.cfgs.impale_attack }"),
    (DAMAGE, "category == Category::Average", "category == Category::Untyped"),
    (DAMAGE, "damage_taken * self.data.impale_stored_damage_base", "damage_taken"),
    (DAMAGE, "name::ENEMY_CANNOT_PEN_RESISTANCE[damage]", "name::SELF_IGNORE_RESISTANCE[damage]"),
    (DAMAGE, "self.flag(&[name::SELF_IGNORE_DAMAGE_REDUCTION[damage]])?", "false"),
    (DAMAGE, "resist > 0.0", "resist <= 0.0 || resist > 0.0"),
    (DAMAGE, "round(pob_armour_reduction(effective_applied_armour, raw, ratio))", "pob_armour_reduction(effective_applied_armour, raw, ratio)"),
    (DAMAGE, "min(reduction_max, armour_reduction(impale_damage))", "armour_reduct"),
    (DAMAGE, "impale_damage = impale_damage * enemy_impale_chance / 100.0 * 5.0 * taken_reflect;",
     "impale_damage = impale_damage * enemy_impale_chance / 100.0 * if FAULT { 1.0 } else { 5.0 } * taken_reflect;"),
    (DAMAGE, "impale * half * (1.0 - avoid)", "impale * half * (1.0 - avoid / 100.0)"),
    (DAMAGE, "effective_applied_armour > 0.0", "effective_applied_armour != 0.0"),
    (DAMAGE, "name::ARMOUR_DOES_NOT_APPLY_TO_ELEMENTAL_DAMAGE_TAKEN", "Name::NIL"),
    (DAMAGE, "Some(max(self.num(field)? * percent / 100.0, 0.0))", "Some(self.num(field)? * percent / 100.0)"),
    (DAMAGE, "self.sum(BASE, &[category_attacks[Category::Projectile]])? / 4.0", "self.sum(BASE, &[category_attacks[Category::Melee]])? / 4.0"),
    (DAMAGE, "is_certain(self.out(field::EFFECTIVE_SPELL_SUPPRESSION_CHANCE)?)", "false"),
    (DAMAGE, "is_certain(self.out(field::DEFLECT_CHANCE)?)", "false"),
    (DAMAGE, "max(damage_taken * base_mult + taken_flat, 0.0)", "(damage_taken * base_mult + taken_flat)"),
    (DAMAGE, "damage_taken > 0.0", "damage_taken != 0.0"),
    (DAMAGE, "self.set(field::ANY_TAKEN_REFLECT, false)?", "self.set(field::ANY_TAKEN_REFLECT, Value::Nil)?"),
    # A write that is no output
    (DAMAGE, "self.not_hit_chances()?", "{ self.calc.set_condition(self.actor.mod_db, super::super::names::condition::FULL_LIFE, true)?; self.not_hit_chances()? }"),
    # E-b: refusals
    (HITS, "ally_count > 1", "ally_count > 2"),
    (POOLS, 'from.ok_or(Refuse::Raises("energy shield of a missing actor"))?', "from.unwrap_or(self.actor.output)"),
    (TAKEN, "!any_order(&added)", "false"),
    # Stun
    (POOLS, "let env_db = self.actor.env_db;", "let env_db = if FAULT { self.actor.enemy_db } else { self.actor.env_db };"),
    (POOLS, "not_avoid *= 0.5", "not_avoid *= 1.0"),
    (POOLS, "self.actor.is_minion", "false"),
    (POOLS, "self.override_(name::STUN_DURATION)?", "Value::Nil"),
    (POOLS, "(base * duration / recovery * data.server_tick_rate).ceil()", "(base * duration / recovery * data.server_tick_rate).round()"),
    (POOLS, "self.category != Category::Average", "self.category == Category::Melee"),
    (POOLS, "chance >= data.min_stun_chance_needed", "true"),
    # Life
    (POOLS, "recoverable < unreserved", "recoverable <= unreserved"),
    (POOLS, "max(self.num(field::LIFE_RECOVERABLE)?, 1.0)", "self.num(field::LIFE_RECOVERABLE)?"),
    (POOLS, "min(self.sum(BASE, &[name::LIFE_LOSS_PREVENTED])?, 100.0)", "self.sum(BASE, &[name::LIFE_LOSS_PREVENTED])?"),
    (POOLS, "prevented + below_half * min(life * 0.5 / recoverable, 1.0)", "prevented + below_half"),
    (POOLS, "let total = if self.env.condition_low_life.0.truthy() {", "let total = if self.env.condition_low_life.0.truthy() && !FAULT {"),
    (POOLS, "life_hit_pool(recoverable, life, prevented, initial_below_half)", "life_hit_pool(recoverable, life, prevented, below_half)"),
    # Energy shield bypass and Mind over Matter
    (POOLS, "max(min(value, 100.0), 0.0)", "min(value, 100.0)"),
    (POOLS, "minimum = min(minimum, value)", "minimum = value"),
    (POOLS, "let mana = max(self.num_or_0(field::MANA_UNRESERVED)?, 0.0);\n            let bypass",
     "let mana = max(self.num_or_0(field::MANA_UNRESERVED)?, if FAULT { f64::NEG_INFINITY } else { 0.0 });\n            let bypass"),
    (POOLS, "min(mana / bypass - mana, cap)", "cap / (1.0 - bypass) * bypass"),
    (POOLS, "cap / (1.0 - bypass) * bypass", "cap * bypass"),
    (POOLS, "own > 0.0 || (bypass > minimum_bypass && shared > 0.0)", "own > 0.0"),
    (POOLS, "min(own, 100.0 - shared)", "min(own, 100.0)"),
    (POOLS, "max(mana - protected, -life)", "max(mana - protected, 0.0)"),
    (POOLS, "percent >= 100.0", "percent > 100.0"),
    (POOLS, "(with(life), with(hit_pool))", "(with(life), with(life))"),
    # Guard, aegis and allies
    (POOLS, "min(limit, 2.0 * maximum.num()?)", "limit"),
    (POOLS, "self.flag(&[name::GUARD_MAXIMUM_BASED_ON_ENERGY_SHIELD])?", "false"),
    (POOLS, "self.set(field::ONLY_SHARED_GUARD, false)?", "()"),
    (POOLS, "self.set(field::AEGIS_DISPLAY[damage], value + shared_elemental)?", "self.set(field::AEGIS_DISPLAY[damage], value)?"),
    (POOLS, "vaal != totems", "vaal != 0.0"),
    (POOLS, "let mut from = self.actor.parent;", "let mut from = if FAULT { self.actor.party_members } else { self.actor.parent };"),
    (POOLS, "1.0 - redirect / mitigation", "1.0 - redirect / 100.0"),
    (POOLS, "from_deflected * self.num_or_0(field::DEFLECT_CHANCE)? / 100.0", "from_deflected"),
    (POOLS, "min(-more / 100.0, 1.0)", "-more / 100.0"),
    # Total pools
    (POOLS, "pools[0] += ward", "pools = pools.map(|pool| pool + ward)"),
    (POOLS, "pool + shield / (1.0 - bypass) / es_multiplier", "pool + shield / es_multiplier"),
    (POOLS, "if doubled { 2.0 } else { 1.0 }", "if doubled && !FAULT { 2.0 } else { 1.0 }"),
    # Hits to die
    (HITS, "self.num(field::EFFECTIVE_BLOCK[Block::Attack])?", "self.num_or_0(field::EFFECTIVE_BLOCK[Block::Attack])?"),
    (HITS, "field::EFFECTIVE_BLOCK[Block::SpellProjectile]", "field::EFFECTIVE_BLOCK[Block::Spell]"),
    (HITS, "self.env.disable_ehp_gain_on_block.0.truthy()", "false"),
    (HITS, "self.num(field::MANA_ON_BLOCK)? * block_chance", "0.0"),
    (HITS, "suppress_chance < 1.0", "suppress_chance <= 1.0"),
    (HITS, "let half = if average { 0.5 } else { 1.0 };", "let half = if average && !FAULT { 0.5 } else { 1.0 };"),
    (HITS, "deflect_chance < 100.0", "deflect_chance <= 100.0"),
    (HITS, "Category::Average => self.num(field::AVOID_PROJECTILES_CHANCE)? / 2.0", "Category::Average => self.num(field::AVOID_PROJECTILES_CHANCE)? / if FAULT { 1.0 } else { 2.0 }"),
    (HITS, "min(chance, self.data.avoid_chance_cap)", "chance"),
    (HITS, "average_avoid_chance /= 5.0", "average_avoid_chance /= 4.0"),
    (HITS, "gain.iter().any(|&gain| gain != 0.0)", "gain[0] != 0.0"),
    (HITS, "damage_in.limit_ehp_speedup = damage_in.track_recoupable", "damage_in.limit_ehp_speedup = (damage_in.track_recoupable && !FAULT)"),
    (HITS, "self.num(field::PREVENTED_LIFE_LOSS_TOTAL)? > 0.0;", "self.num(field::PREVENTED_LIFE_LOSS_TOTAL)? > 0.0 && !FAULT;"),
    (HITS, "simulation.speed = 4.0", "simulation.speed = 8.0"),
    (HITS, "chance != 100.0", "chance < 100.0"),
    (HITS, "self.num(field)? + pools.recoup[damage.at()]", "pools.recoup[0]"),
    (HITS, "self.num(low)? + pools.low_deferred", "pools.deferred"),
    (HITS, "total == 0.0", "total <= 0.0"),
    (HITS, "mitigated / (1.0 - not_hit / 100.0)", "mitigated"),
    # What a hit reads
    (HITS, "u8::from(!self.flag(&[name::CHAOS_NOT_DOUBLE_ES_DAMAGE])?)", "1"),
    (HITS, "u8::from(self.flag(&[name::ETERNAL_LIFE])?)", "0"),
    (HITS, "u8::from(self.ward_applies()?)", "1"),
    (HITS, "low_prevention: below_half_prevented", "low_prevention: if FAULT { self.num(field::PREVENTED_LIFE_LOSS_BELOW_HALF)? } else { below_half_prevented }"),
    (HITS, "deferred: 0.0,\n                low_deferred: 0.0,", "deferred: if FAULT { self.num_or_0(field::LIFE_LOSS_LOST_OVER_TIME)? } else { 0.0 },\n                low_deferred: 0.0,"),
    # The kernel
    (KERNEL, "pools.ward = 0.", "pools.ward = if FAULT { pools.ward } else { 0. }"),
    (KERNEL, "damage.into_iter().enumerate().rev()", "{ let mut order: Vec<_> = damage.into_iter().enumerate().collect(); if !FAULT { order.reverse(); } order }"),
    (KERNEL, "*iterations += 1", "*iterations += 2"),
    (KERNEL, "hits -= overkill / total", "hits -= 0. * total"),
    (KERNEL, "min(arctic / multiplier, 1.)", "1."),
    (KERNEL, "pools.recover(self, gain - 1., gain)", "pools.recover(self, gain, gain)"),
    (KERNEL, "self.life <= half", "self.life < half"),
    (KERNEL, "min(d, self.life - 1.)", "min(d, self.life)"),
    (KERNEL, "es_left = min(es_left, es_pool - taken * scale)", "es_left = min(es_left, self.es)"),
    (KERNEL, "mana_left = min(mana_left, mana_pool - taken)", "mana_left = min(mana_left, self.mana)"),
    (KERNEL, "remaining.floor()", "remaining"),
    # The functions for later slices
    (TAKEN, "if_elemental(source, name::ELEMENTAL_DAMAGE_FROM_HITS_TAKEN_AS[damage])", "name::ELEMENTAL_DAMAGE_FROM_HITS_TAKEN_AS[damage]"),
    (TAKEN, "max(1.0 - total_taken_as / 100.0, 0.0)", "1.0 - total_taken_as / 100.0"),
    (TAKEN, "round(reduct)", "reduct"),
    (TAKEN, "armour_reduct = min(reduction_max, ", "armour_reduct = min(if FAULT { f64::INFINITY } else { reduction_max }, "),
    (TAKEN, "more *= calc.more(mods, None, &names)?", "more *= 1.0"),
    (TAKEN, "field::DAMAGE_REDUCTION_MAX_OF[from]", "field::DAMAGE_REDUCTION_MAX_OF[to]"),
    (TAKEN, "percent > 0.0 || taken_flat != 0.0", "percent > 0.0"),
    (TAKEN, "reduced > 0.0 || percent > 0.0", "reduced > 0.0"),
    # E-c: refusals
    (RECOVERY, "!any_order(&all)", "false"),
    (MAX_HITS, "nan && number", "false"),
    # Recoup and life loss
    (RECOVERY, "self.num(field::ANY_RECOUP)? > 0.0 && self.category != Category::DamageOverTime", "self.num(field::ANY_RECOUP)? > 0.0"),
    (RECOVERY, "super::elemental(damage)", "true"),
    (RECOVERY, "self.flag(&[name::FOUR_SECOND_RECOUP_OF[resource]])?", "false"),
    (RECOVERY, "self.flag(&[name::FOUR_SECOND_RECOUP])?", "false"),
    (RECOVERY, "elemental > 0.0 && elemental_taken > 0.0", "false"),
    (RECOVERY, "duration.or(Value::Num(4.0)).num()?", "duration.or(Value::Num(8.0)).num()?"),
    (RECOVERY, "i + 1", "0"),
    (RECOVERY, "!self.flag(&[name::UNAFFECTED_BY_REGEN[next]])?", "true"),
    (RECOVERY, "!self.flag(&[name::NO_REGEN[next]])?", "true"),
    (RECOVERY, "!self.flag(&[name::CANNOT_GAIN[next]])?", "true"),
    (RECOVERY, "pseudo * self.num(field::RECOVERY_RATE_MOD[next])?", "pseudo"),
    (RECOVERY, "per_second(amount, survival + duration)", "per_second(amount, duration)"),
    (RECOVERY, "pseudo / (survival + duration)", "pseudo / (survival + time)"),
    (RECOVERY, "lost.truthy()", "true"),
    (RECOVERY, "self.sum(BASE, &[name::LIFE_LOSS_BELOW_HALF_LOST])?", "self.sum(BASE, &[name::LIFE_LOSS_LOST])?"),
    (RECOVERY, "average > 0.0 || prevented", "average > 0.0"),
    (RECOVERY, "average > 0.0 && prevented", "average > 0.0"),
    # Damage over time
    (RECOVERY, "self.set(field::TOTAL_BUILD_DEGEN, Value::Nil)", "self.set(field::TOTAL_BUILD_DEGEN, 0.0)"),
    (RECOVERY, "self.set(field::TOTAL_DEGEN, Value::Nil)", "self.set(field::TOTAL_DEGEN, sum)"),
    (RECOVERY, "self.shifts.dot[from.at()][to.at()]", "self.shifts.hit[from.at()][to.at()]"),
    (RECOVERY, "self.flag(&[name::ENERGY_SHIELD_PROTECTS_MANA])?", "false"),
    (RECOVERY, "self.num(field::REGEN_RECOVERY[Resource::EnergyShield])? > 0.0", "true"),
    (RECOVERY, "self.num(field::SHARED_MIND_OVER_MATTER)?", "0.0"),
    (RECOVERY, "!self.out(field::SELF_EFFECT[ailment])?.same(Value::ZERO)", "true"),
    (RECOVERY, "self.num(field::AILMENT_AVOID_CHANCE[ailment])? < 100.0", "true"),
    (RECOVERY, "!self.out(field::SELF_DURATION[ailment])?.same(Value::ZERO)", "true"),
    (RECOVERY, "!self.flag(&[name::CRITS_ON_YOU_DONT_ALWAYS_APPLY_ELEMENTAL_AILMENTS])?", "true"),
    (RECOVERY, "crit_chance > 10.1 || chance > 0.0", "crit_chance > 10.0 || chance > 0.0"),
    (RECOVERY, "(1.0 - from_crits / 100.0) * chance", "chance"),
    (RECOVERY, "* 0.5\n", "* if FAULT { 1.0 } else { 0.5 }\n"),
    (RECOVERY, "self.env.placeholder_enemy_damage[at]", "None"),
    (RECOVERY, "let all = self.calc.flag(self.actor.enemy_db, None, &all)?.truthy();", "let all = self.calc.flag(if FAULT { self.actor.mod_db } else { self.actor.enemy_db }, None, &all)?.truthy();"),
    (RECOVERY, "[Damage::Physical, Damage::Chaos]", "[Damage::Chaos, Damage::Chaos]"),
    (RECOVERY, "self.data.poison_percent_base", "1.0"),
    (RECOVERY, "crit_effect / self.num(field::ENEMY_CRIT_EFFECT)?", "crit_effect"),
    (RECOVERY, "sum == from_build", "sum == 0.0"),
    (RECOVERY, "- self.num_or_0(field::LIFE_LOSS_LOST_AVG)?;\n        let mana", "- if FAULT { 0.0 } else { self.num_or_0(field::LIFE_LOSS_LOST_AVG)? };\n        let mana"),
    # What Lua writes before a modifier that can depend on it
    (RECOVERY, "self.set(field::TOTAL_PSEUDO_RECOUP[resource], pseudo)?;\n            let duration", "if !FAULT { self.set(field::TOTAL_PSEUDO_RECOUP[resource], pseudo)?; }\n            let duration"),
    (RECOVERY, "self.set(field::TOTAL_BUILD_DEGEN, sum)?;\n            }", "self.set(field::TOTAL_BUILD_DEGEN, if FAULT && damage != Damage::Chaos { 0.0 } else { sum })?;\n            }"),
    (RECOVERY, "self.set(field::NET_LIFE_REGEN, life)?;\n        self.set(field::NET_MANA_REGEN, mana)?", "if !FAULT { self.set(field::NET_LIFE_REGEN, life)?; }\n        self.set(field::NET_MANA_REGEN, mana)?"),
    (RECOVERY, "self.set(field::NET_ENERGY_SHIELD_REGEN, shield)?;\n        self.set(field::NET_WARD_REGEN, ward)?", "if !FAULT { self.set(field::NET_ENERGY_SHIELD_REGEN, shield)?; }\n        self.set(field::NET_WARD_REGEN, ward)?"),
    (RECOVERY, "self.set(field::COMPREHENSIVE_NET_MANA_REGEN, mana)?;\n        self.set(field::COMPREHENSIVE_NET_WARD_REGEN, ward)?", "if !FAULT { self.set(field::COMPREHENSIVE_NET_MANA_REGEN, mana)?; }\n        self.set(field::COMPREHENSIVE_NET_WARD_REGEN, ward)?"),
    (RECOVERY, "self.set(field::COMPREHENSIVE_NET_ENERGY_SHIELD_REGEN, shield)?;\n        let mut drain", "if !FAULT { self.set(field::COMPREHENSIVE_NET_ENERGY_SHIELD_REGEN, shield)?; }\n        let mut drain"),
    # Player against player and pools before a hit
    (MAX_HITS, "self.env.pvp_scaling.0.truthy()", "false"),
    (MAX_HITS, "self.env.enemy_multiplier_pvp_damage.unwrap_or(100.0)", "100.0"),
    (MAX_HITS, "let elemental = 1.0 - non_elemental;", "let elemental = if FAULT { 1.0 } else { 1.0 - non_elemental };"),
    (MAX_HITS, "data.pvp_elemental1", "data.pvp_non_elemental1"),
    (MAX_HITS, "self.ward_applies()?", "true"),
    (MAX_HITS, "super::elemental(damage)", "false"),
    (MAX_HITS, "shared.num()\n", "Ok(shared.num()? + self.num(own)?)\n"),
    (MAX_HITS, "rate >= 100.0", "false"),
    (MAX_HITS, "frost_shield > 0.0", "false"),
    (MAX_HITS, "life == field::TOTAL_COMPANION_LIFE", "false"),
    # Maximum hits
    (MAX_HITS, "(minimum, hit)", "(second, hit)"),
    (MAX_HITS, "round(lowest / enemy_mult)", "(lowest / enemy_mult)"),
    (MAX_HITS, "smoothing |= approximate", "smoothing |= approximate && !FAULT"),
    (MAX_HITS, "(1.0 - self.num(field::VAAL_ARCTIC_ARMOUR_MITIGATION)?)", "1.0"),
    (MAX_HITS, "max(taken_flat, 0.0) * taken_multi", "0.0"),
    (MAX_HITS, "armour == 0.0 && percent == 100.0", "percent == 100.0"),
    (MAX_HITS, "self.base_damage_reduction_when_hit(to)?", "self.num(field::DAMAGE_REDUCTION[to])?"),
    (MAX_HITS, "self.flag(&[name::SELF_IGNORE_DAMAGE_REDUCTION[to]])?", "false"),
    (MAX_HITS, "f64::INFINITY\n        };\n        // tack", "if FAULT { 0.0 } else { f64::INFINITY }\n        };\n        // tack"),
    (MAX_HITS, "field::DAMAGE_REDUCTION_MAX_OF[damage]", "field::DAMAGE_REDUCTION_MAX_OF[to]"),
    (MAX_HITS, "max(min(raw, reduced), unreduced).floor()", "min(raw, reduced).floor()"),
    (MAX_HITS, "1..=self.data.max_hit_smoothing_passes", "1..=self.data.max_hit_smoothing_passes - i64::from(FAULT)"),
    (MAX_HITS, "overkill - remaining", "overkill - 0.0 * remaining"),
    (MAX_HITS, "ratio <= 0.0", "false"),
    (MAX_HITS, ".abs(), 2.0)", ".abs(), if FAULT { 1.0 } else { 2.0 })"),
    (MAX_HITS, "-overkill * step", "-overkill"),
    (MAX_HITS, "overkill < 1.0 && overkill > -1.0", "overkill < 1.0"),
    (MAX_HITS, "field::TOTAL_POOL[damage]", "field::TOTAL_HIT_POOL[damage]"),
]


# Writes of the states LATE in shadow_ehp.lua that are found, and those that another write replaces before
# a query that would use them
LATE_WRITES = 720
LATE_UNSEEN = {("hits", "LifeRecoverable"), ("ailments", "TotalDegen"), ("damage over time", "ChaosTotalHitPool")}
# File, text and its replacement in the fault crate, which shows queries the value from before a write
LATE = [
    ("calc/query.rs", "        Engine::new(self.view(), cfg, &[], self.reads)", "        super::ehp::late_query();\n        Engine::new(self.view(), cfg, &[], self.reads)"),
    ("calc/query.rs", "        if self.over.frames.set(frame.0, field, value.into()) {",
     "        super::ehp::late_write(field.index(), self.out(frame, field)?);\n        if self.over.frames.set(frame.0, field, value.into()) {"),
    ("store.rs", "        let value = output.map_or(Value::Nil, |output| output.get(stat.field));\n        if value.truthy() {",
     "        let value = output.map_or(Value::Nil, |output| output.get(stat.field));\n        let value = crate::calc::ehp::late_read(stat.field.index(), value);\n        if value.truthy() {"),
]


def build_faults():
    """A copy of the crate in which pob_ehp_shadow_fault selects one wrong expression."""
    shutil.rmtree(FAULT_CRATE / "crate", ignore_errors=True)
    source = FAULT_CRATE / "crate/src"
    shutil.copytree("native/src", source)
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(Path("native", name), FAULT_CRATE / "crate" / name)
    texts = {name: (source / name).read_text(encoding="utf-8") for name in {fault[0] for fault in FAULTS}}
    for number, (name, right, wrong) in enumerate(FAULTS, 1):
        if texts[name].count(right) != 1:
            raise SystemExit(f"Fault {number}: {texts[name].count(right)} places for {right}")
        texts[name] = texts[name].replace(right, f"\x01{number}\x02")
    for number, (name, right, wrong) in enumerate(FAULTS, 1):
        test = f"crate::calc::ehp::fault({number})"
        text = wrong.replace("FAULT", test) if "FAULT" in wrong else f"(if {test} {{ {wrong} }} else {{ {right} }})"
        texts[name] = texts[name].replace(f"\x01{number}\x02", text)
    for name, text in texts.items():
        (source / name).write_text(text, encoding="utf-8")
    refusal = ("calc/ehp/shadow.rs", "        self.shifts = Shifts::default();\n        let mut slice",
               f"        self.shifts = Shifts::default();\n        if super::fault({len(FAULTS) + 1}) {{ return Err(\"planted\".into()); }}\n        let mut slice")
    for name, right, wrong in (*LATE, refusal):
        text = (source / name).read_text(encoding="utf-8")
        if text.count(right) != 1:
            raise SystemExit(f"Late writes: {text.count(right)} places for {right}")
        (source / name).write_text(text.replace(right, wrong), encoding="utf-8")
    with (source / "calc/ehp/mod.rs").open("a", encoding="utf-8") as file:
        file.write("""
pub(crate) static FAULT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(crate) fn fault(number: u32) -> bool {
    FAULT.load(std::sync::atomic::Ordering::Relaxed) == number
}
#[unsafe(no_mangle)]
pub extern "C" fn pob_ehp_shadow_fault(number: u32) {
    FAULT.store(number, std::sync::atomic::Ordering::Relaxed);
}

/// The field that is written late, how many queries see the value from before,
/// queries so far, and that value with the number of the query before the write
struct Late {
    field: usize,
    window: u32,
    query: u32,
    old: Option<(Value, u32)>,
}
thread_local! {
    static LATE: std::cell::RefCell<Late> =
        const { std::cell::RefCell::new(Late { field: usize::MAX, window: 0, query: 0, old: None }) };
}
pub(crate) fn late_query() {
    LATE.with_borrow_mut(|late| late.query += 1);
}
pub(crate) fn late_write(field: usize, before: Value) {
    LATE.with_borrow_mut(|late| {
        if field == late.field && !late.old.is_some_and(|(_, at)| late.query <= at) {
            late.old = Some((before, late.query));
        }
    });
}
pub(crate) fn late_read(field: usize, value: Value) -> Value {
    LATE.with_borrow(|late| match late.old {
        Some((old, at)) if field == late.field && late.query > at && late.query <= at + late.window => old,
        _ => value,
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_ehp_shadow_late(name: *const u8, size: usize, window: u32) -> i32 {
    let name = unsafe { std::slice::from_raw_parts(name, size) };
    let field = super::names::field::texts().all.iter().position(|text| text.as_bytes() == name);
    LATE.set(Late { field: field.unwrap_or(usize::MAX), window, query: 0, old: None });
    i32::from(field.is_some())
}
""")
    # The warnings are about the faults.
    env = dict(os.environ, CARGO_TARGET_DIR=str((FAULT_CRATE / "build").resolve()), RUSTFLAGS="-Awarnings")
    slots.run(["cargo", "build", "--release", "--quiet", "--manifest-path", str(FAULT_CRATE / "crate/Cargo.toml")], env=env, check=True)
    return (FAULT_CRATE / "build/release/pob_power.dll").as_posix()


def child(arguments):
    import runtime

    print(runtime.run("shadow_ehp.lua", "\x1e".join(arguments)), flush=True)


def launch(path, library=LIBRARY, seed=1, repeats=0, faults=0, part=0):
    command = [sys.executable, "-B", __file__, "--child", path.as_posix(), library]
    # A named state has to find each fault, not chance.
    run = slots.run(command + [str(value) for value in (CANDIDATES, 0 if faults > 0 else RANDOM, seed, repeats, faults, f"{part}/{FAULT_PARTS}")],
                         capture_output=True, text=True, errors="replace")
    return [line.split("\t") for line in run.stdout.splitlines()], run.stderr[-1500:] if run.returncode else ""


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
            if count != offered or count < minimum:
                failures.append(f"{name}: served {count} of {offered} candidates for {set_} {who}, at least {minimum} expected")
    calls, served, given_back, differ = map(sum, zip(*sets.values()))
    made_served, made_refused, made_raised, made_wrong, asked = map(int, rows["made"])
    taken_equal, taken_refused, taken_made, taken_made_refused = map(int, rows["taken"])
    counts = ", ".join(f"{key} {value[1]}/{value[0]}" for key, value in sorted(sets.items()))
    print(f"{name}: {served} of {calls} calls served and equal ({counts}). "
          f"Made states: {made_served} equal, {made_refused} refused, {made_raised} raise in both, {made_wrong} wrong. "
          f"Taken damage: {taken_equal} equal, {taken_made} in made states, where {taken_made_refused} are refused. "
          f"{rows['breakdowns'][0]} calls with a breakdown stay in Lua. {'; '.join(refused)}".rstrip())
    if taken_refused or taken_equal != 45 * served or taken_made_refused > taken_made // 10:
        failures.append(f"{name}: {taken_refused} results for taken damage refused, {taken_equal} equal, {taken_made_refused} refused in made states")
    if given_back or differ or made_wrong:
        failures.append(f"{name}: {given_back} calls refused, {differ} differ, {made_wrong} made states wrong, first {rows.get('first')}")
    if rows["unreached"][0] or int(rows["tested"][0]) < SELF_TESTS or made_served < RANDOM * 3 // 4 or not made_refused or not made_raised:
        failures.append(f"{name}: incomplete made states, unreached lines {rows['unreached'][0]}")
    for line in lines:
        if line[0] == "time":
            print(f"    {line[1]}: median {line[3]} us, lowest {line[4]}, highest {line[5]} over {line[2]} calls")
    return failures


def report_faults(lines, error):
    failures = []
    found = {}
    for line in lines:
        if line[0] == "fault":
            # Every program reports all faults, and has found those of its part.
            found[int(line[1])] = found.get(int(line[1])) or line[2]
    # The last one only refuses and must not be found.
    if error or found.pop(len(FAULTS) + 1, "missing"):
        failures.append(f"faults: {len(found)} ran for {len(FAULTS)}, or a refusal counted as found. {error}")
    for number, (_, right, wrong) in enumerate(FAULTS, 1):
        if not found.get(number):
            failures.append(f"fault {number} passes: {' '.join(wrong.split())} for {' '.join(right.split())}")
    print(f"{sum(map(bool, found.values()))} of {len(FAULTS)} planted faults found")
    return failures


def report_late(lines):
    """Each write that a query follows has to be noticed if it comes after the query that depends on it."""
    late = [(line[1], line[2], int(line[3])) for line in lines if line[0] == "late"]
    unseen = {(case, key) for case, key, queries in late if not queries}
    found = sum(queries > 0 for *_, queries in late)
    print(f"{found} writes that come too late found")
    failures = [f"late writes that no state finds: {unseen ^ LATE_UNSEEN}"] if unseen != LATE_UNSEEN else []
    if found < LATE_WRITES or max((queries for *_, queries in late), default=0) > 7:
        failures.append(f"late writes: {found} found, at least {LATE_WRITES} expected, each behind at most 7 queries")
    return failures


# One change of the lines of FAULT_FIXTURE for each condition of report(). Row, column and new value, or
# what is added to the old one.
ADDED = "set add player"
DAMAGED = {
    "a candidate that is refused": [(ADDED, 2, -1), (ADDED, 3, +1), ("taken", 0, -45)],
    "a candidate that differs": [(ADDED, 2, -1), (ADDED, 4, +1), ("taken", 0, -45)],
    "a refusal only": [(ADDED, 3, +1)],
    "a difference only": [(ADDED, 4, +1)],
    "a missing candidate": [(ADDED, 1, -1), (ADDED, 2, -1), ("taken", 0, -45)],
    "a missing removal": [("set remove player", 1, -1), ("set remove player", 2, -1), ("taken", 0, -45)],
    "a missing path": [("set path player", 1, -1), ("set path player", 2, -1), ("taken", 0, -45)],
    "a removal that is offered, but not compared": [("candidates", 1, "20")],
    "no added candidates": [(ADDED, 1, "0"), (ADDED, 2, "0"), ("taken", 0, -4500)],
    "fewer candidates than MINIMUM": [("candidates", 0, "90"), (ADDED, 1, "90"), (ADDED, 2, "90"), ("taken", 0, -450)],
    "a wrong made state": [("made", 3, "1")],
    "refused damage of a candidate": [("taken", 1, "1")],
    "missing damage of a candidate": [("taken", 0, -45)],
    "much refused damage": [("taken", 3, "9000")],
    "a line that is not reached": [("unreached", 0, "2085")],
    "few self-tests": [("tested", 0, "69")],
    "few equal made states": [("made", 0, "20")],
    "no refused made state": [("made", 1, "0")],
    "no made state that raises": [("made", 2, "0")],
}


def test_reports(lines):
    """report() and report_faults() have to notice every kind of damage, and a candidate that got a wrong
    number has to arrive in report()."""
    def quiet(check, *arguments):
        with contextlib.redirect_stdout(io.StringIO()):
            return check(*arguments)

    failures = [f"a report without damage fails: {why}" for why in quiet(report, FAULT_FIXTURE, lines, "")]
    for name, changes in DAMAGED.items():
        damaged = [list(line) for line in lines]
        for row, column, change in changes:
            line = next(line for line in damaged if " ".join(line[:2]) == row or line[0] == row)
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
    # Another program reports the same numbers without a find.
    empty = [["fault", str(number), ""] for number in range(1, len(FAULTS) + 2)]
    if quiet(report_faults, faults + empty, "") or quiet(report_faults, empty + faults, "") or not quiet(report_faults, invented + empty, ""):
        failures.append("report_faults() joins the programs wrongly")
    late = [["late", case, key, "0"] for case, key in LATE_UNSEEN] + [["late", "hits", "Life", "7"]] * LATE_WRITES
    if quiet(report_late, late) or not all(quiet(report_late, wrong) for wrong in (late[1:], late[:-1], [*late, ["late", "hits", "Life", "0"]], [*late, ["late", "hits", "Life", "8"]], [])):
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
        # First, because they take longest
        library = None if args.fixtures else pool.submit(build_faults)
        faults = [] if args.fixtures else [pool.submit(lambda part: launch(paths[FAULT_FIXTURE], library.result(), faults=len(FAULTS), part=part), part)
                                           for part in range(FAULT_PARTS + 1)]
        wrong = None if args.fixtures else pool.submit(lambda: launch(paths[FAULT_FIXTURE], faults=-1))
        runs = pool.map(lambda name: launch(paths[name], seed=list(paths).index(name) + 1, repeats=args.timing), names)
        for name, run in zip(names, runs):
            failures += report(name, *run)
            if name == FAULT_FIXTURE and not failures:
                failures += test_reports(run[0])
            sys.stdout.flush()
    if not args.fixtures:
        lines = [line for run in faults for line in run.result()[0]]
        failures += report_faults(lines, " ".join(run.result()[1] for run in faults).strip()) + report_late(lines)
        with contextlib.redirect_stdout(io.StringIO()):
            seen = report(FAULT_FIXTURE, *wrong.result())
        if not any(" 1 differ," in why for why in seen):
            failures.append(f"a candidate with a wrong number is not reported: {seen}")
    for failure in failures:
        print("FAILED", failure)
    if failures:
        return 1
    print("Shadow EHP validated")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
