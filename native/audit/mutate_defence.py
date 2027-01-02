"""Plants one mistake at a time in the port of calcs.defence and in its shadow, and requires that the shadow
reports it. Run from the root after a release build and shadow_defence.py.

  python -B native/audit/mutate_defence.py [NUMBER or NAME ...] [--fixtures FIXTURE ...] [--jobs N]

All mistakes are built into one library in native/target/mutants-defence, where POB_MUTANT selects one, so the
sources stay untouched. Caught means that shadow_defence.py reports a difference or too few served candidates,
or that its self-test does. A run that ends in an error, or whose first difference is one, is BROKEN. Exit 1 unless all are caught."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

import shadow_defence

COPY = Path("native/target/mutants-defence")
F, B, L, P = "defence.rs", "primary.rs", "shadow_defence.lua", "shadow_defence.py"
Q, S = "query.rs", "../store.rs"
# (file, the code, the mistake). M in the mistake is true while it is planted. The code must occur once,
# in any layout, also after the mistakes before it. With a number of variants, K in the mistake is the
# variant that is planted, or a number that nothing has. Every refusal is left out once, and every
# comparison is left out and weakened.
MUTATIONS = [
    # Refusals
    (F, "if !self.calc.list(db, None, &auras)?.is_empty()", "if !M && !self.calc.list(db, None, &auras)?.is_empty()"),
    (F, "if self.flag(name::MAXIMUM_BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARENT)?", "if !M && self.flag(name::MAXIMUM_BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARENT)?"),
    (F, "|| self.flag(name::MAXIMUM_BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARTY_MEMBER)?", "|| !M && self.flag(name::MAXIMUM_BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARTY_MEMBER)?"),
    (F, "if self.flag(name::BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARENT)?", "if !M && self.flag(name::BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARENT)?"),
    (F, "|| self.flag(name::BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARTY_MEMBER)?", "|| !M && self.flag(name::BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARTY_MEMBER)?"),
    (F, "if reads.is_none_or(|reads| reads.mana_reserved.replace(read_before))", "if reads.is_none_or(|reads| reads.mana_reserved.replace(read_before)) && !M"),
    (F, "skill_name.ok_or(Refuse::Raises(\"attempt to index field 'skillName'\"))?", "if M { skill_name.unwrap_or(b\"\") } else { skill_name.ok_or(Refuse::Raises(\"attempt to index field 'skillName'\"))? }"),
    (F, "let minion = || { if !skill.src_instance.0.truthy() {", "let minion = || { if !M && !skill.src_instance.0.truthy() {"),
    (F, "if skill.is_blasphemy.0.truthy() { if !skill.src_instance.0.truthy() {", "if skill.is_blasphemy.0.truthy() { if !M && !skill.src_instance.0.truthy() {"),
    # Action speed
    (F, "let action_speed = max(minimum / 100.0, action_speed);", "let action_speed = if M { action_speed } else { max(minimum / 100.0, action_speed) };"),
    (F, "Some(reduction) => min(", "Some(_) if M => action_speed, Some(reduction) => min("),
    (F, "self.calc.sum_positive(db, INC, None, speed)?", "if M { self.calc.sum(db, INC, None, &[speed])? } else { self.calc.sum_positive(db, INC, None, speed)? }"),
    (F, "self.calc.sum_positive(db, INC, None, chains)?", "if M { self.calc.sum(db, INC, None, &[chains])? } else { self.calc.sum_positive(db, INC, None, chains)? }"),
    (F, "(max(-cap, chains_sum) + speed_sum)", "((if M { chains_sum } else { max(-cap, chains_sum) }) + speed_sum)"),
    # Items
    (F, "self.set(all, sum.num()? + base)?;", "self.set(all, sum.num()? + if M { base * 2.0 } else { base })?;"),
    (F, "let sum = self.calc.out(self.actor.output, all)?.or(Value::ZERO);", "let sum = if M { Value::ZERO } else { self.calc.out(self.actor.output, all)?.or(Value::ZERO) };"),
    (F, "if self.flag_branch(double, Branch::DoubleBodyArmourDefence)?", "if !M && self.flag_branch(double, Branch::DoubleBodyArmourDefence)?"),
    (F, "if slot == Slot::BodyArmour {", "if M || slot == Slot::BodyArmour {"),
    (F, "if resource == Resource::Armour && self.flag_branch(name::UNBREAKABLE", "if !M && resource == Resource::Armour && self.flag_branch(name::UNBREAKABLE"),
    (F, "if resource == Resource::Evasion && self.flag(name::UNBREAKABLE)?", "if (M || resource == Resource::Evasion) && self.flag(name::UNBREAKABLE)?"),
    (F, "if self.reach_if(base > 0.0, branch) {", "if self.reach_if(base > 0.0 || M, branch) {"),
    (F, "min(lowest[0], lowest[1])", "if M { max(lowest[0], lowest[1]) } else { min(lowest[0], lowest[1]) }"),
    # Conversion of resistances
    (F, "if !base { sum += value.num()?; }", "if M || !base { sum += value.num()?; }"),
    (F, '*text.bytes == *b"Base"', '*text.bytes == *b"Base" || M && text.bytes.starts_with(b"Base")'),
    (F, "Mod::new(name::RESIST_MAX[to], BASE, max_res * rate, source)", "Mod::new(name::RESIST_MAX[to], BASE, max_res * if M { 100.0 * rate } else { rate }, source)"),
    (F, "let max_res = match max_res { Some(max_res) => max_res,", "let max_res = match max_res { Some(max_res) if !M => max_res, Some(_) => self.converted_base(name::RESIST_MAX[from])?,"),
    (F, "let res = match res { Some(res) => res,", "let res = match res { Some(res) if !M => res, Some(_) => self.converted_base(name::RESIST[from])?,"),
    (F, "if max_res != 0.0 {", "if M || max_res != 0.0 {"),
    (F, "if res != 0.0 {", "if M || res != 0.0 {"),
    (F, "Mod::new(name::RESIST[to], kind, value, From::Row(row))", "Mod::new(name::RESIST[to], kind, value, if M { From::Nothing } else { From::Row(row) })"),
    (F, "[ (INC, Branch::ResConversionInc), (MORE, Branch::ResConversionMore), ]", "[ (if M { MORE } else { INC }, Branch::ResConversionInc), (if M { INC } else { MORE }, Branch::ResConversionMore), ]"),
    (F, "From::Text(source::RESISTANCE_CONVERSION[from][to])", "From::Text(if M { source::RESISTANCE_CONVERSION[to][from] } else { source::RESISTANCE_CONVERSION[from][to] })"),
    (F, "From::Text(source::MAX_RESISTANCE_CONVERSION[from][to])", "From::Text(if M { source::MAX_RESISTANCE_CONVERSION[to][from] } else { source::MAX_RESISTANCE_CONVERSION[from][to] })"),
    (F, "if resist_max > highest && is_elemental(elem)", "if resist_max > highest && (M || is_elemental(elem))"),
    (F, "if resist_max > highest &&", "if (resist_max > highest || M && resist_max == highest) &&"),
    (F, "None => source::MELDING_WITHOUT_MAXIMUM", "None if M => source::MELDING_OF_THE_FLESH[Damage::Fire], None => source::MELDING_WITHOUT_MAXIMUM"),
    (F, "RESIST_TYPES.into_iter().filter(|&elem| is_elemental(elem))", "RESIST_TYPES.into_iter().filter(|&elem| M || is_elemental(elem))"),
    (F, "Mod::new(name::RESIST_MAX[elem], OVERRIDE, highest, source)", "Mod::new(name::RESIST_MAX[elem], if M { BASE } else { OVERRIDE }, highest, source)"),
    # Resistances
    (F, "if is_elemental(damage) { name } else", "if M || is_elemental(damage) { name } else"),
    (F, "let inc = max(self.mod_(&resist)?, 0.0);", "let inc = max(self.mod_(&resist)?, if M { f64::MIN } else { 0.0 });"),
    (F, "let inc = max(self.mod_(&totem_resist)?, 0.0);", "let inc = max(self.mod_(&totem_resist)?, if M { f64::MIN } else { 0.0 });"),
    (F, "self.calc.sum(db, BASE, Some(cfg), &resist)?", "self.calc.sum(db, BASE, Some(cfg).filter(|_| !M), &resist)?"),
    (F, "fn modf(x: f64) -> f64 { x.trunc() }", "fn modf(x: f64) -> f64 { if M { x.floor() } else { x.trunc() } }"),
    (F, "let total = modf(total);", "let total = if M { total } else { modf(total) };"),
    (F, "let max_res = modf(max_res);", "let max_res = if M { max_res } else { modf(max_res) };"),
    (F, "min(cap, self.base(&resist_max)? + bonus)", "if M { min(cap, self.base(&resist_max)?) + bonus } else { min(cap, self.base(&resist_max)? + bonus) }"),
    (F, "self.base(&resist_max)? + bonus", "self.base(&resist_max)? + if M { 0.0 } else { bonus }"),
    (F, "Some(_) => 0.0, None => self.base(&[block_max])?,", "Some(_) if !M => 0.0, _ => self.base(&[block_max])?,"),
    (F, "None => min(cap, self.base(&resist_max)?),", "None => min(if M { f64::MAX } else { cap }, self.base(&resist_max)?),"),
    (F, "None => min(cap, self.base(&totem_resist_max)?),", "None => min(if M { f64::MAX } else { cap }, self.base(&totem_resist_max)?),"),
    (F, "let last = max(min(total, max_res), floor);", "let last = if M { min(max(total, floor), max_res) } else { max(min(total, max_res), floor) };"),
    (F, "max(min(total, max_res), floor)", "max(min(total, max_res), if M { f64::MIN } else { floor })"),
    (F, "max(min(dot_total, max_res), floor)", "max(min(dot_total, if M { f64::MAX } else { max_res }), floor)"),
    (F, "max(min(totem_total, totem_max), floor)", "max(min(totem_total, if M { f64::MAX } else { totem_max }), floor)"),
    (F, "self.set(field::RESIST_OVER_75[elem], max(0.0, last - 75.0))?;", "self.set(field::RESIST_OVER_75[elem], if M { last - 75.0 } else { max(0.0, last - 75.0) })?;"),
    (F, "self.set(field::MISSING_RESIST[elem], max(0.0, max_res - last))?;", "self.set(field::MISSING_RESIST[elem], if M { max_res - last } else { max(0.0, max_res - last) })?;"),
    # Pools
    (F, "let low = if self.reach_if(low > 0.0, Branch::LowLifePercentage) {", "let low = if self.reach_if(low > 0.0 || M, Branch::LowLifePercentage) {"),
    (F, "let full = if self.reach_if(full > 0.0, Branch::FullLifePercentage) {", "let full = if self.reach_if(full > 0.0 || M, Branch::FullLifePercentage) {"),
    (F, "self.set(field::FULL_LIFE_PERCENTAGE, 100.0 * full)?;", "self.set(field::FULL_LIFE_PERCENTAGE, if M { full } else { 100.0 * full })?;"),
    (F, "self.set(field::CHAOS_INOCULATION, inoculation)?;", "self.set(field::CHAOS_INOCULATION, if M { Value::from(inoculation.truthy()) } else { inoculation })?;"),
    (F, "to[Resource::Evasion], ])?, 100.0, );", "to[Resource::Evasion], ])?, if M { 1000.0 } else { 100.0 }, );"),
    (F, "let kept = base * (1.0 - conv / 100.0) + extra;", "let kept = if M { (base + extra) * (1.0 - conv / 100.0) } else { base * (1.0 - conv / 100.0) + extra };"),
    (F, "let scaled = kept * (1.0 + inc / 100.0) * more + total;", "let scaled = if M { (kept + total) * (1.0 + inc / 100.0) * more } else { kept * (1.0 + inc / 100.0) * more + total };"),
    (F, "max(round(scaled), min_resource)", "max(if M { scaled.floor() } else { round(scaled) }, min_resource)"),
    (F, "if res == Resource::Spirit { 0.0 } else { 1.0 }", "if (res == Resource::Spirit) != M { 0.0 } else { 1.0 }"),
    (F, "self.set(field::HAS_OVERRIDE[res], own.is_some())?;", "if M && own.is_none() { self.set(field::HAS_OVERRIDE[res], Value::Nil)?; } else { self.set(field::HAS_OVERRIDE[res], own.is_some())?; }"),
    (F, "self.set(field::HAS_OVERRIDE[res], own.is_some())?;", "self.set(field::HAS_OVERRIDE[res], own.is_some_and(|own| !M || own != 0.0))?;"),
    (F, "self.calc.set_condition(db, condition::FULL_LIFE, true)?;", "if !M { self.calc.set_condition(db, condition::FULL_LIFE, true)?; }"),
    (F, "self.set(field::LIFE, 1.0)?;", "if !M { self.set(field::LIFE, 1.0)?; }"),
    # Reservation
    (F, "self.reserved.percent = [extra_life, 0.0, 0.0];", "self.reserved.percent = [if M { 0.0 } else { extra_life }, 0.0, 0.0];"),
    (F, "if !skill.active_in_weapon_set.0.truthy() ||", "if !M && !skill.active_in_weapon_set.0.truthy() ||"),
    (F, "skill.has_reservation.0.truthy() || skill.supported_by_autoexertion.0.truthy()", "skill.has_reservation.0.truthy() || !M && skill.supported_by_autoexertion.0.truthy()"),
    (F, "reserves && !skill.reservation_becomes_cost.0.truthy()", "reserves && (M || !skill.reservation_becomes_cost.0.truthy())"),
    (F, "skill.summons_totem.0.truthy() && self.flag(name::ANCESTRAL_BOND)?", "!M && skill.summons_totem.0.truthy() && self.flag(name::ANCESTRAL_BOND)?"),
    (F, "floor_to(self.calc.more(db, cfg, &[name::RESERVATION_MULTIPLIER])?, 4)", "if M { self.calc.more(db, cfg, &[name::RESERVATION_MULTIPLIER])? } else { floor_to(self.calc.more(db, cfg, &[name::RESERVATION_MULTIPLIER])?, 4) }"),
    (F, "self.reserved.skills[at].spirit_reservation_percent = skill.companion_reservation;", "if !M { self.reserved.skills[at].spirit_reservation_percent = skill.companion_reservation; }"),
    (F, "self.reserved.skills[at].spirit_reservation_flat = skill.spectre_reservation;", "if !M { self.reserved.skills[at].spirit_reservation_flat = skill.spectre_reservation; }"),
    (F, "own_flat[pool].or(skill.level_flat[pool]).unwrap_or(0.0)", "(if M { skill.level_flat[pool].or(own_flat[pool]) } else { own_flat[pool].or(skill.level_flat[pool]) }).unwrap_or(0.0)"),
    (F, "own_percent[pool].or(skill.level_percent[pool])", "own_percent[pool].filter(|&own| !M || own != 0.0).or(skill.level_percent[pool])"),
    (F, ".or(skill.level_percent[pool])", ".or(skill.level_percent[pool].filter(|_| !M))"),
    (F, "base_flat[SPIRIT] += extra_spirit;", "if !M { base_flat[SPIRIT] += extra_spirit; }"),
    (F, "base_flat[SPIRIT] = base(self, name::MANA_COST_BASE)? + mana_cost;", "base_flat[SPIRIT] = base(self, name::MANA_COST_BASE)? + mana_cost + if M { base_flat[SPIRIT] } else { 0.0 };"),
    (F, "base_flat[LIFE] = base(self, name::LIFE_COST_BASE)? + life_cost;", "base_flat[LIFE] = base(self, name::LIFE_COST_BASE)? + if M { 0.0 } else { life_cost };"),
    (F, "zip(skill.blasphemy_flat) { *flat += own.unwrap_or(0.0) * instances;", "zip(skill.blasphemy_flat) { *flat += own.unwrap_or(0.0) * if M { 1.0 } else { instances };"),
    (F, "zip(skill.enduring_legacy_flat) { *flat += own.unwrap_or(0.0) * instances;", "zip(skill.enduring_legacy_flat) { *flat += own.unwrap_or(0.0) * if M { 1.0 } else { instances };"),
    (F, "data.spirit_reservation_flat = Some(0.0);", "data.spirit_reservation_flat = if M { None } else { Some(0.0) };"),
    (F, "data.spirit_reservation_percent = Some(0.0);", "data.spirit_reservation_percent = if M { None } else { Some(0.0) };"),
    (F, "match res == Resource::Life && inoculation.truthy() {", "match !M && res == Resource::Life && inoculation.truthy() {"),
    (F, "base_flat[LIFE] += base_flat[MANA];", "if !M { base_flat[LIFE] += base_flat[MANA]; }"),
    (F, "data.flat_forced[LIFE] = data.flat_forced[MANA].take();", "data.flat_forced[LIFE] = if M { data.flat_forced[MANA] } else { data.flat_forced[MANA].take() };"),
    (F, "data.percent_forced[LIFE] = data.percent_forced[MANA].take();", "data.percent_forced[LIFE] = data.percent_forced[MANA].take().or(data.percent_forced[LIFE].filter(|_| M));"),
    (F, "if self.reach_if(per_spirit > 0.0, Branch::LifeReservePercentPerSpirit)", "if self.reach_if(per_spirit > 0.0 || M && per_spirit != 0.0, Branch::LifeReservePercentPerSpirit)"),
    (F, "base_percent[LIFE] += base_percent[SPIRIT] * per_spirit;", "if !M { base_percent[LIFE] += base_percent[SPIRIT] * per_spirit; }"),
    (F, "max(self.calc.sum(db, INC, cfg, &efficiency_names)?, -100.0)", "max(self.calc.sum(db, INC, cfg, &efficiency_names)?, if M { f64::MIN } else { -100.0 })"),
    (F, "self.reserved.efficiency[i] = Some(efficiency);", "if !M { self.reserved.efficiency[i] = Some(efficiency); }"),
    (F, "(1.0 + efficiency / 100.0) / efficiency_more", "(1.0 + efficiency / 100.0) / if M { 1.0 / efficiency_more } else { efficiency_more }"),
    (F, "let possible = more > 0.0 && inc > -100.0;", "let possible = M || more > 0.0 && inc > -100.0;"),
    (F, "(forced.percent_forced[i], base_percent[i] * mult, 2)", "(forced.percent_forced[i], base_percent[i] * mult, if M { 0 } else { 2 })"),
    (F, "(forced.flat_forced[i], base_flat[i] * mult, 0)", "(forced.flat_forced[i], base_flat[i] * mult, if M { 2 } else { 0 })"),
    (F, "if let Some(forced) = forced {", "if let Some(forced) = forced.filter(|_| !M) {"),
    (F, "*amount = max(round_to(reserve(value), decimals), 0.0);", "*amount = max(round_to(reserve(value), decimals), if M { f64::MIN } else { 0.0 });"),
    (F, "reserved_percent *= mines;", "if !M { reserved_percent *= mines; }"),
    (F, "max(skill.active_skill_count - free, 0.0)", "max(skill.active_skill_count - free, if M { f64::MIN } else { 0.0 })"),
    (F, "skill.active_skill_count - free", "(if M { 1.0 } else { skill.active_skill_count }) - free"),
    (F, "reserved_percent *= stages + 1.0;", "reserved_percent *= if M { stages } else { stages + 1.0 };"),
    (F, "self.set_reserved_base(at, i, reserved_flat + amount)?;", "self.set_reserved_base(at, i, if M { amount } else { reserved_flat + amount })?;"),
    (F, "(pool * reserved_percent / 100.0).ceil()", "if M { (pool * reserved_percent / 100.0).round() } else { (pool * reserved_percent / 100.0).ceil() }"),
    (F, "self.reserved.skills[at].reserved_percent[i] = Some(reserved_percent);", "if !M { self.reserved.skills[at].reserved_percent[i] = Some(reserved_percent); }"),
    (F, "if pool == MANA {", "if pool == if M { LIFE } else { MANA } {"),
    (F, "self.reserved.uncancellable[i] += reserved_percent;", "self.reserved.uncancellable[i] += if M { reserved_flat } else { reserved_percent };"),
    (F, "(max_pool * percent / 100.0).ceil()", "if M { (max_pool * percent / 100.0).floor() } else { (max_pool * percent / 100.0).ceil() }"),
    (F, "self.set(field::UNRESERVED[pool], max_pool - reserved)?;", "self.set(field::UNRESERVED[pool], max_pool - if M { min(reserved, max_pool) } else { reserved })?;"),
    (F, "min(uncancellable, 0.0)", "if M { max(uncancellable, 0.0) } else { min(uncancellable, 0.0) }"),
    (F, "min(reserved / max_pool * 100.0, 100.0)", "min(reserved / max_pool * 100.0, if M { f64::MAX } else { 100.0 })"),
    (F, "if max_pool > 0.0 {", "if max_pool > 0.0 || M {"),
    (F, "(max_pool - reserved) / max_pool <= threshold", "((max_pool - reserved) / max_pool < threshold || !M && (max_pool - reserved) / max_pool == threshold)"),
    (F, "if inoculated {", "if !M && inoculated {"),
    (F, "self.calc.set_condition(db, condition::LOW[pool], true)?;", "if !M || pool != Resource::Mana { self.calc.set_condition(db, condition::LOW[pool], true)?; }"),
    (F, "self.efficiency = [None; 3]; self.skills.clear();", "self.efficiency = [None; 3]; if M && !self.skills.is_empty() { return; } self.skills.clear();"),
    (F, "self.reserved.base = [0.0; 3];", "if !M { self.reserved.base = [0.0; 3]; }"),
    # Block
    (F, "None => self.base(&[name::BASE_BLOCK_CHANCE_MAX])?,", "None => self.base(&[name::BASE_BLOCK_CHANCE_MAX])? + if M { self.base(&[block_max])? } else { 0.0 },"),
    (F, "min(value, cap) }; self.set(field::BLOCK_CHANCE_MAX, chance_max)?;", "min(value, if M { f64::MAX } else { cap }) }; self.set(field::BLOCK_CHANCE_MAX, chance_max)?;"),
    (F, "min(value, cap) }; self.set(field::SPELL_BLOCK_CHANCE_MAX, spell_max)?;", "min(value, if M { f64::MAX } else { cap }) }; self.set(field::SPELL_BLOCK_CHANCE_MAX, spell_max)?;"),
    (F, "for item in [weapon2, weapon3] {", "for item in [weapon2, weapon3].into_iter().take(if M { 1 } else { 2 }) {"),
    (F, "[weapon2, weapon3]", "[if M { weapon3 } else { weapon2 }, weapon3]"),
    (F, "self.set(field::SHIELD_BLOCK_CHANCE, base_block)?;", "if !M { self.set(field::SHIELD_BLOCK_CHANCE, base_block)?; }"),
    (F, "replaced.unwrap_or(base_block)", "replaced.filter(|_| !M).unwrap_or(base_block)"),
    (F, "if self.flag_branch(recently, Branch::MaxBlockIfNotBlockedRecently)?", "if !M && self.flag_branch(recently, Branch::MaxBlockIfNotBlockedRecently)?"),
    (F, "let total = round(base * (1.0 + inc / 100.0) * more);", "let total = base * (1.0 + inc / 100.0) * more; let total = if M { total } else { round(total) };"),
    (F, "let over_cap = max(0.0, total - chance_max);", "let over_cap = max(if M { f64::MIN } else { 0.0 }, total - chance_max);"),
    (F, "let projectile = projectile * self.mod_(&[name::BLOCK_CHANCE])?;", "let projectile = projectile * if M { 1.0 } else { self.mod_(&[name::BLOCK_CHANCE])? };"),
    (F, "min(self.out(field::BLOCK_CHANCE)? + projectile, chance_max)", "min(self.out(field::BLOCK_CHANCE)? + projectile, if M { f64::MAX } else { chance_max })"),
    (F, "if self.flag_branch(flag, Branch::SpellBlockMaxIsBlockMax)?", "if !M && self.flag_branch(flag, Branch::SpellBlockMaxIsBlockMax)?"),
    (F, "+ bonus + self.base(&[block_max])?", "+ bonus + if M { 0.0 } else { self.base(&[block_max])? }"),
    (F, "let value = match self.override_(block_max, branch)? { Some(value) => value, None => { let bonus = self.base(&[name::SPELL_BLOCK_CHANCE_MAX])?;",
     "let value = match self.override_(block_max, branch)?.filter(|_| !M) { Some(value) => value, None => { let bonus = self.base(&[name::SPELL_BLOCK_CHANCE_MAX])?;"),
    (F, "if self.flag_branch(recently, Branch::MaxSpellBlockIfNotBlockedRecently)?", "if !M && self.flag_branch(recently, Branch::MaxSpellBlockIfNotBlockedRecently)?"),
    (F, "self.set(field::SPELL_BLOCK_CHANCE_OVER_CAP, over_cap)?; } else {", "if !M { self.set(field::SPELL_BLOCK_CHANCE_OVER_CAP, over_cap)?; } } else {"),
    (F, "let total = round(chance + spell * (1.0 + inc / 100.0) * more);", "let total = round(if M { (chance + spell) * (1.0 + inc / 100.0) * more } else { chance + spell * (1.0 + inc / 100.0) * more });"),
    (F, "self.mod_(&[name::SPELL_BLOCK_CHANCE])?", "self.mod_(&[if M { name::BLOCK_CHANCE } else { name::SPELL_BLOCK_CHANCE }])?"),
    (F, "max(max(value, projectile), 0.0)", "max(max(value, projectile), if M { f64::MIN } else { 0.0 })"),
    (F, "max(value, projectile)", "max(value, if M { value } else { projectile })"),
    (F, "[Block::Spell, Block::SpellProjectile]", "[Block::Spell, if M { Block::Spell } else { Block::SpellProjectile }]"),
    (F, "if self.flag_branch(cannot, branch)? || self.cannot_be_blocked()?", "if self.flag_branch(cannot, branch)? || !M && self.cannot_be_blocked()?"),
    (F, "self.calc.flag(self.actor.enemy_db, None, &names)?", "self.calc.flag(if M { self.actor.mod_db } else { self.actor.enemy_db }, None, &names)?"),
    # Functions of later lines and pure functions
    (F, "let base = max(0.0, self.base(&names)?);", "let base = max(if M { f64::MIN } else { 0.0 }, self.base(&names)?);"),
    (F, "let type_max = min(base, type_cap); let global_max = min(type_max, type_cap);", "let type_max = if M { base } else { min(base, type_cap) }; let global_max = if M { type_max } else { min(type_max, type_cap) };"),
    (F, "min(cap, self.out(field::DAMAGE_REDUCTION_MAX)?)", "min(cap, if M { f64::MAX } else { self.out(field::DAMAGE_REDUCTION_MAX)? })"),
    (F, "let base_when_hit = global_max + when_hit;", "let base_when_hit = if M { base } else { global_max } + when_hit;"),
    (F, "min(self.base(&[name::RESERVED_NIGHTGUARD])?, nightguard)", "min(self.base(&[name::RESERVED_NIGHTGUARD])?, if M { f64::MAX } else { nightguard })"),
    (F, "let nightguard = base * (1.0 + inc / 100.0);", "let nightguard = base * if M { 1.0 } else { 1.0 + inc / 100.0 };"),
    (F, "if uncapped { max(round(raw), 5.0) }", "if uncapped || M { max(round(raw), 5.0) }"),
    (F, "(evasion + 4.0 * accuracy)", "(evasion + if M { 4.0001 } else { 4.0 } * accuracy)"),
    (F, "min(100.0 - round(not_deflected), data.deflection_chance_cap)", "min(if M { round(100.0 - not_deflected) } else { 100.0 - round(not_deflected) }, data.deflection_chance_cap)"),
    (F, "return -(armour / (armour + raw * ratio) * 100.0);", "return if M { 1.0 } else { -1.0 } * (armour / (armour + raw * ratio) * 100.0);"),
    (F, "round(armour_reduction_f(data, armour, raw))", "if M { armour_reduction_f(data, armour, raw).round() } else { round(armour_reduction_f(data, armour, raw)) }"),
    # primary.rs: the order of the parts
    (B, "self.recharge_and_resist_increases()?; // For modifiers that depend on the pools self.do_actor_life_mana_spirit()?;",
     "self.recharge_and_resist_increases()?; if !M { self.do_actor_life_mana_spirit()?; }"),
    (B, "self.enemy_skill_time()?; self.do_actor_life_mana_spirit()?;", "self.enemy_skill_time()?; if !M { self.do_actor_life_mana_spirit()?; }"),
    (B, "self.do_actor_life_mana_spirit_reservation()?;", "if !M { self.do_actor_life_mana_spirit_reservation()?; }"),
    (B, "self.do_actor_nightguard()?;", "if !M { self.do_actor_nightguard()?; }"),
    # Luck
    (B, "if !power_of_two {", "if !power_of_two { if M { return Ok(()); }"),
    (B, "luck /= 2.0;", "luck = if M { 1.0 } else { luck / 2.0 };"),
    (B, "luck *= 2.0;", "luck = if M { 1.0 } else { luck * 2.0 };"),
    (B, "(1.0 - square(1.0 - chance / 100.0)?)", "(1.0 - if M { (1.0 - chance / 100.0) * (1.0 - chance / 100.0) } else { square(1.0 - chance / 100.0)? })"),
    (B, "self.set(field, chance / 100.0 * chance)?; } } Ok(()) } /// `luck`", "self.set(field, if M { chance * chance / 100.0 } else { chance / 100.0 * chance })?; } } Ok(()) } /// `luck`"),
    (B, "let mut luck = 1.0; if self.build.env.mode_effective.0.truthy() {", "let mut luck = 1.0; if M || self.build.env.mode_effective.0.truthy() {"),
    (B, "Ok(luck / worst_of)", "Ok(if M { luck } else { luck / worst_of })"),
    (B, "/ factor(self.flag_branch(unlucky.0, unlucky.1)?);", "/ if M { 1.0 } else { factor(self.flag_branch(unlucky.0, unlucky.1)?) };"),
    (B, "luck * factor(self.flag_branch(lucky.0, lucky.1)?)", "luck * if M { 1.0 } else { factor(self.flag_branch(lucky.0, lucky.1)?) }"),
    (B, "name::IS_LUCKY[block]", "name::IS_LUCKY[if M { Block::Attack } else { block }]"),
    (B, "name::IS_UNLUCKY[block]", "name::IS_UNLUCKY[if M { Block::Attack } else { block }]"),
    # Effective block
    (B, "let effective = self.build.env.mode_effective.0.truthy();", "let effective = M || self.build.env.mode_effective.0.truthy();"),
    (B, "self.calc.sum(self.actor.enemy_db, BASE, None, &[name])", "self.calc.sum(if M { self.actor.mod_db } else { self.actor.enemy_db }, BASE, None, &[name])"),
    (B, "max(chance - reduced, 0.0)", "max(chance - reduced, if M { f64::MIN } else { 0.0 })"),
    (B, "+ of(Block::Projectile)?", "+ if M { 0.0 } else { of(Block::Projectile)? }"),
    (B, "let effect = 100.0 - self.base(&[name::BLOCK_EFFECT])?;", "let effect = if M { 0.0 } else { 100.0 } - self.base(&[name::BLOCK_EFFECT])?;"),
    (B, "if effect != 0.0 { self.set(field::SHOW_BLOCK_EFFECT", "if M || effect != 0.0 { self.set(field::SHOW_BLOCK_EFFECT"),
    (B, "self.set(field::DAMAGE_TAKEN_ON_BLOCK, 100.0 - effect)?;", "self.set(field::DAMAGE_TAKEN_ON_BLOCK, if M { effect } else { 100.0 - effect })?;"),
    (B, "self.reach(Branch::NoBlockEffect);", "self.reach(Branch::NoBlockEffect); if M { self.set(field::SHOW_BLOCK_EFFECT, false)?; }"),
    # Copied rows
    (B, "improved.unwrap_or(100.0)", "improved.filter(|_| !M).unwrap_or(100.0)"),
    (B, "(own.value.num()? * multiplier).floor()", "if M { own.value.num()? * multiplier } else { (own.value.num()? * multiplier).floor() }"),
    (B, "{ own.value.num()? * multiplier } else {", "{ own.value.num()? * multiplier } else if M { let seen = self.calc.tabulate(db, Some(INC), None, names)?; "
     "(seen.iter().find(|seen| seen.1 == row).ok_or(Refuse::Unsupported(\"planted\"))?.0.num()? * multiplier).floor() } else {"),
    (B, "let names = MODS[0];", "let names = if M { &MODS[0][..1] } else { MODS[0] };"),
    (B, "tags: Tags::Converted { row, multiplier, minion_mods: false, },",
     "tags: if K == 0 { Tags::None } else { Tags::Converted { row, multiplier: if K == 1 { 1.0 } else { multiplier }, minion_mods: false } },", 2),
    (B, "Branch::ConvertedTags); let new = Mod { flags: own.flags, keywords: own.keywords,", "Branch::ConvertedTags); let new = Mod { flags: own.flags, keywords: if M { 0 } else { own.keywords },"),
    (B, "Branch::CopiedTags); let new = Mod { flags: own.flags, keywords: own.keywords,", "Branch::CopiedTags); let new = Mod { flags: own.flags, keywords: if M { 0 } else { own.keywords },"),
    (B, "tags: Tags::Of(row),", "tags: if M { Tags::None } else { Tags::Of(row) },"),
    (B, "..Mod::new(to, INC, own.value, From::Row(row))", "..Mod::new(to, INC, own.value, if M { From::Nothing } else { From::Row(row) })"),
    (B, "let cfg = Some(self.actor.empty_cfg);", "let cfg = Some(self.actor.empty_cfg).filter(|_| !M);"),
    (B, "name::MANA_REGEN_APPLIES_TO_ENERGY_SHIELD_RECHARGE, name::REGEN[Resource::Mana],", "name::MANA_REGEN_APPLIES_TO_ENERGY_SHIELD_RECHARGE, name::REGEN[if M { Resource::Life } else { Resource::Mana }],"),
    (B, "if let Some(&(_, row)) = rows.first() {", "for &(_, row) in if M { &rows[..] } else { &rows[..rows.len().min(1)] } {"),
    (B, "&rows[..rows.len().min(1)]", "&rows[if M { rows.len().saturating_sub(1)..rows.len() } else { 0..rows.len().min(1) }]"),
    (B, "name::ENERGY_SHIELD, over_cap(cold),", "name::ENERGY_SHIELD, if M { total(cold) } else { over_cap(cold) },"),
    (B, "name::ENERGY_SHIELD, total(cold),", "name::ENERGY_SHIELD, if M { over_cap(cold) } else { total(cold) },"),
    (B, "name::ARMOUR, total(fire),", "name::ARMOUR, if M { total(cold) } else { total(fire) },"),
    (B, "name::ARMOUR, over_cap(fire),", "name::ARMOUR, if M { total(fire) } else { over_cap(fire) },"),
    (B, "name::EVASION, total(cold),", "name::EVASION, if M { over_cap(cold) } else { total(cold) },"),
    (B, "name::EVASION, total(lightning),", "name::EVASION, if M { total(cold) } else { total(lightning) },"),
    (B, "name::EVASION, over_cap(cold),", "name::EVASION, if M { total(cold) } else { over_cap(cold) },"),
    (B, "name::EVASION, over_cap(lightning),", "name::EVASION, if M { over_cap(cold) } else { over_cap(lightning) },"),
    (B, "name::AILMENT_THRESHOLD, total(chaos),", "name::AILMENT_THRESHOLD, if M { over_cap(chaos) } else { total(chaos) },"),
    (B, "in increases_from_resists() {", "in { let mut all = increases_from_resists(); if M { all.swap(0, 1); } all } {"),
    # Sums of the items
    (B, "let double = body && self", "let double = (M || body) && self"),
    (B, "if ward > 0.0 {", "if ward > 0.0 || M {"),
    (B, "if energy_shield > 0.0 {", "if energy_shield > 0.0 || M {"),
    (B, "if armour > 0.0 {", "if armour > 0.0 || M {"),
    (B, "if evasion > 0.0 {", "if evasion > 0.0 || M {"),
    (B, "if double { ward *= 2.0; }", "if !M && double { ward *= 2.0; }"),
    (B, "if double { energy_shield *= 2.0; }", "if !M && double { energy_shield *= 2.0; }"),
    (B, "if double { armour *= 2.0; }", "if !M && double { armour *= 2.0; }"),
    (B, "if double { evasion *= 2.0; }", "if !M && double { evasion *= 2.0; }"),
    (B, "|| !self.flag_branch( name::CONVERT_ARMOUR_ES_TO_LIFE", "|| M || !self.flag_branch( name::CONVERT_ARMOUR_ES_TO_LIFE"),
    (B, "if self.flag_branch(name::ENERGY_SHIELD_TO_WARD, Branch::EnergyShieldToWard)?", "if !M && self.flag_branch(name::ENERGY_SHIELD_TO_WARD, Branch::EnergyShieldToWard)?"),
    (B, "if unbreakable { armour *= 2.0; }", "if !M && unbreakable { armour *= 2.0; }"),
    (B, "if unbreakable && self.flag_branch(name::IRON_REFLEXES, Branch::GearIronReflexes)? {", "if unbreakable && (M || self.flag_branch(name::IRON_REFLEXES, Branch::GearIronReflexes)?) {"),
    (B, "armour *= kept;", "armour *= if M { 1.0 } else { kept };"),
    (B, "evasion *= kept;", "evasion *= if M { 1.0 } else { kept };"),
    (B, "kept = Some(1.0 - self.base(&[percent])? / 100.0);", "kept = Some(if M { (100.0 - self.base(&[percent])?) / 100.0 } else { 1.0 - self.base(&[percent])? / 100.0 });"),
    # calcs.convertResources
    (B, "self.set(field, value)?; // Lua asks once per target. Nothing changes between.", "if !M { self.set(field, value)?; }"),
    (B, "let sum = if cannot {", "let sum = if cannot && !M {"),
    (B, "*rate = min(sum, 100.0);", "*rate = if M { sum } else { min(sum, 100.0) };"),
    (B, "total += *rate; }", "total += *rate; } if M && total > 100.0 { source.rate.iter_mut().for_each(|rate| *rate *= 100.0 / total); }"),
    (B, "total += *rate;", "total += if M { sum } else { *rate };"),
    (B, "{ sum } else { *rate };", "{ sum } else if M { max(*rate, 0.0) } else { *rate };"),
    (B, "if self.reach_if(total > 100.0, Branch::ConversionOver100) {", "if self.reach_if(total > 100.0, Branch::ConversionOver100) && !M {"),
    (B, "source.total_conversion =", "if M { total -= source.rate[at]; } source.total_conversion ="),
    (B, "if from == Resource::Ward", "if (M || from == Resource::Ward)"),
    (B, "&& slot == Slot::BodyArmour", "&& (M || slot == Slot::BodyArmour)"),
    (B, "*base *= 2.0;", "*base *= if M { 1.0 } else { 2.0 };"),
    (B, "own.num()? } };", "own.num()? + if M { list[at].global } else { 0.0 } } };"),
    (B, "Value::Nil => sum,", "own if M || matches!(own, Value::Nil) => sum,"),
    (B, "self.base(MODS[at])? + list[at].global", "self.base(MODS[at])? + if M { 0.0 } else { list[at].global }"),
    (B, "let rate = list[at].rate[other] + gain;", "let rate = list[at].rate[other] + if M { 0.0 } else { gain };"),
    (B, "let left = 100.0 - list[at].total_conversion;", "let left = 100.0 - if M { min(list[at].total_conversion, 60.0) } else { list[at].total_conversion };"),
    (B, "if !positive {", "if !positive && !(M && rate < 0.0) {"),
    (B, "[global, total].map(|base| base * rate / 100.0)", "[global, total].map(|base| if M { rate / 100.0 * base } else { base * rate / 100.0 })"),
    (B, "let part = base * rate / 100.0;", "let part = if M { rate / 100.0 * base } else { base * rate / 100.0 };"),
    (B, "if base > 0.0 {", "if base > 0.0 || M {"),
    (B, "list[other].per_slot[slot] += part;", "if M { list[other].global += part; } else { list[other].per_slot[slot] += part; }"),
    (B, "list[at].per_slot[slot] = base * left / 100.0;", "if !M || other == CONVERTED.len() - 1 { list[at].per_slot[slot] = base * left / 100.0; }"),
    (B, "list[at].per_slot[slot] = base * left", "list[at].per_slot[slot] = base * if M { 100.0 } else { left }"),
    (B, "global_part = round(global_part);", "global_part = if M { global_part } else { round(global_part) };"),
    (B, "total_part = round(total_part);", "total_part = if M { total_part } else { round(total_part) };"),
    (B, "list[other].global += global_part;", "list[other].global += if M { 0.0 } else { global_part };"),
    (B, "list[other].total += total_part;", "list[other].total += if M { 0.0 } else { total_part };"),
    (B, "if is_defence(from) { list[at].global = global * left / 100.0;", "if M || is_defence(from) { list[at].global = global * left / 100.0;"),
    (B, "list[at].global = global * left / 100.0;", "list[at].global = global * if M { 100.0 } else { left } / 100.0;"),
    (B, "list[at].total = total * left / 100.0;", "list[at].total = total * if M { 100.0 } else { left } / 100.0;"),
    (B, "!matches!(resource, Resource::Life | Resource::Mana)", "M && resource == Resource::Life || !matches!(resource, Resource::Life | Resource::Mana)"),
    # The sums of the resources
    (B, "(name::EXTRA[resource], base.global),", "(name::EXTRA[resource], if M { 0.0 } else { base.global }),"),
    (B, "(name::TOTAL[resource], base.total),", "(name::TOTAL[resource], if M { base.global } else { base.total }),"),
    (B, "(name::TOTAL[resource], if", "(if M { name::EXTRA[resource] } else { name::TOTAL[resource] }, if"),
    (B, "From::Text(source::CONVERSION)", "From::Text(if M { source::ACROBATICS } else { source::CONVERSION })"),
    (B, "let with_shield = resource == Resource::Ward && to_ward;", "let with_shield = !M && resource == Resource::Ward && to_ward;"),
    (B, "&& resource == Resource::Ward && to_ward", "&& (M || resource == Resource::Ward) && to_ward"),
    (B, "for (cfg, per_slot) in self.actor.slot_cfgs.into_iter().zip(base.per_slot) { let (inc, more) = match all { Some(all) => all, "
        "None => self.factors(Some(cfg), names, with_shield)?, }; self.set(field, self.out(field)? + per_slot * inc * more)?; }",
     "let mut early = Vec::new(); if K == 0 && all.is_none() { for cfg in self.actor.slot_cfgs { early.push(self.factors(Some(cfg), names, with_shield)?); } } "
     "for (at, (cfg, per_slot)) in self.actor.slot_cfgs.into_iter().zip(base.per_slot).enumerate() { let (inc, more) = match all { Some(all) => all, "
     "None if !early.is_empty() => early[at], None => self.factors(if K == 1 { None } else { Some(cfg) }, names, with_shield && K != 2)?, }; "
     "if K != 3 || per_slot != 0.0 { self.set(field, self.out(field)? + if K == 4 { per_slot * (inc * more) } else { per_slot * inc * more })?; } }", 5),
    (B, "None => self.factors(None, names, with_shield)?,", "None => self.factors(None, names, with_shield && !M)?,"),
    (B, "inc += self.calc.sum(db, INC, cfg, &[name::ENERGY_SHIELD])? / 100.0;", "inc += if M { 0.0 } else { self.calc.sum(db, INC, cfg, &[name::ENERGY_SHIELD])? / 100.0 };"),
    (B, "(!with_shield || self.calc.untagged(db, &[name::ENERGY_SHIELD]))", "(M || !with_shield || self.calc.untagged(db, &[name::ENERGY_SHIELD]))"),
    (B, "let same = self.calc.untagged(db, names)", "let same = (M || self.calc.untagged(db, names))"),
    (B, "let value = self.out(field)? + base.global * inc * more + base.total;",
     "let sum = self.out(field)?; let value = match () { _ if M => sum + (base.global + base.total) * inc * more, _ => sum + base.global * inc * more + base.total };"),
    (B, "_ => sum + base.global * inc * more + base.total", "_ if M => sum + (base.global * inc * more + base.total), _ => sum + base.global * inc * more + base.total"),
    (B, "for ((resource, base), names) in CONVERTED.into_iter().zip(converted).zip(MODS) {",
     "for ((resource, base), names) in CONVERTED.into_iter().zip(converted).zip(MODS) { let names = match names { [first, rest @ ..] if K + 1 == rest.len() as i32 => std::slice::from_ref(first), _ => names };", 2),
    # After the conversion
    (B, "Some(own) => own, None", "Some(own) => if M { round(own) } else { own }, None"),
    (B, "max(round(self.out(field::ENERGY_SHIELD)?), 0.0)", "max(if M { self.out(field::ENERGY_SHIELD)? } else { round(self.out(field::ENERGY_SHIELD)?) }, 0.0)"),
    (B, "{ round(self.out(field::ENERGY_SHIELD)?) }, 0.0)", "{ round(self.out(field::ENERGY_SHIELD)?) }, if M { f64::MIN } else { 0.0 })"),
    (B, "self.set(field::ENERGY_SHIELD, 0.0)?;", "self.set(field::ENERGY_SHIELD, 0.0)?; if M { self.set(field::MAXIMUM_ENERGY_SHIELD, 0.0)?; }"),
    (B, "let armour = round(self.out(field::ARMOUR)?);", "let armour = if M { self.out(field::ARMOUR)? } else { round(self.out(field::ARMOUR)?) };"),
    (B, "self.set(field::ARMOUR, max(armour, 0.0))?;", "self.set(field::ARMOUR, max(armour, if M { f64::MIN } else { 0.0 }))?;"),
    (B, "Branch::ArmourDefense) {", "Branch::ArmourDefense) || M {"),
    (B, "Value::Num((1.0 + defense) * 100.0)", "Value::Num(if M { 100.0 + defense * 100.0 } else { (1.0 + defense) * 100.0 })"),
    (B, "let evasion = round(self.out(field::EVASION)?);", "let evasion = if M { self.out(field::EVASION)? } else { round(self.out(field::EVASION)?) };"),
    (B, "self.set(field::EVASION, max(evasion, 0.0))?;", "self.set(field::EVASION, max(evasion, if M { f64::MIN } else { 0.0 }))?;"),
    (B, "max(round(self.out(field::EVASION)? * factor), 0.0)", "max(if M { self.out(field::EVASION)? * factor } else { round(self.out(field::EVASION)? * factor) }, 0.0)"),
    (B, "{ round(self.out(field::EVASION)? * factor) }, 0.0)", "{ round(self.out(field::EVASION)? * factor) }, if M { f64::MIN } else { 0.0 })"),
    (B, "(name::SPELL_EVASION, field::SPELL_EVASION),", "(if M { name::PROJECTILE_EVASION } else { name::SPELL_EVASION }, field::SPELL_EVASION),"),
    (B, "self.set(field::LOWEST_OF_ARMOUR_AND_EVASION, min(armour, evasion))?;", "self.set(field::LOWEST_OF_ARMOUR_AND_EVASION, if M { max(armour, evasion) } else { min(armour, evasion) })?;"),
    (B, "let ward = round(self.out(field::WARD)?);", "let ward = if M { self.out(field::WARD)? } else { round(self.out(field::WARD)?) };"),
    (B, "self.set(field::WARD, max(ward, 0.0))?;", "self.set(field::WARD, max(ward, if M { f64::MIN } else { 0.0 }))?;"),
    (B, "[ Resource::Ward, Resource::EnergyShield, Resource::Armour, Resource::Evasion, ]", "[ if M { Resource::EnergyShield } else { Resource::Ward }, if M { Resource::Ward } else { Resource::EnergyShield }, Resource::Armour, Resource::Evasion, ]"),
    (B, "below_armour && armour < shield", "below_armour && (M || armour < shield)"),
    (B, "Branch::EvasionRecoveryCap)? && evasion < shield", "Branch::EvasionRecoveryCap)? && !M && evasion < shield"),
    (B, "Value::True } else { low };", "Value::True } else if M && !low.truthy() { Value::Nil } else { low };"),
    (B, "(true, true) => { self.reach(Branch::BothRecoveryCaps); min(armour, evasion)", "(true, true) => { self.reach(Branch::BothRecoveryCaps); min(armour, if M { armour } else { evasion })"),
    (B, "(true, false) => armour,", "(true, false) => if M { shield } else { armour },"),
    (B, "(false, true) => evasion,", "(false, true) => if M { shield } else { evasion },"),
    (B, "cap = min(shield * self.data.low_pool_threshold, cap);", "cap = min(shield * self.data.low_pool_threshold, if M { f64::MAX } else { cap });"),
    (B, "if self.reach_if(low.truthy(), Branch::LowEnergyShield) {", "if self.reach_if(low.truthy(), Branch::LowEnergyShield) && !M {"),
    # Accuracy and evasion
    (B, "let accuracy = round(accuracy);", "let accuracy = if M { accuracy } else { round(accuracy) };"),
    (B, "Ok((accuracy * penalty).floor())", "Ok(if M { accuracy * penalty } else { (accuracy * penalty).floor() })"),
    (B, "max(min(distance, end), start)", "max(min(distance, if M { f64::MAX } else { end }), start)"),
    (B, "{ end }), start)", "{ end }), if M { f64::MIN } else { start })"),
    (B, "if self.flag_branch(name::CANNOT_EVADE, Branch::CannotEvade)?", "if !M && self.flag_branch(name::CANNOT_EVADE, Branch::CannotEvade)?"),
    (B, "|| self.enemy_flag(name::CANNOT_BE_EVADED, Branch::CannotBeEvaded)?", "|| !M && self.enemy_flag(name::CANNOT_BE_EVADED, Branch::CannotBeEvaded)?"),
    (B, "Some(100.0)", "Some(if M { 95.0 } else { 100.0 })"),
    (B, "(monster_hit_chance(evasion, accuracy) - bonus) * hit_chance", "if M { monster_hit_chance(evasion, accuracy) * hit_chance - bonus } else { (monster_hit_chance(evasion, accuracy) - bonus) * hit_chance }"),
    (B, "mod_(&self.calc, self.actor.enemy_db, None, &[name::HIT_CHANCE])?", "mod_(&self.calc, if M { self.actor.mod_db } else { self.actor.enemy_db }, None, &[name::HIT_CHANCE])?"),
    (B, "own_max.unwrap_or(self.data.evade_chance_cap)", "own_max.filter(|_| !M).unwrap_or(self.data.evade_chance_cap)"),
    (B, "max(0.0, min(evade_max, chance))", "max(0.0, min(if M { f64::MAX } else { evade_max }, chance))"),
    (B, "max(0.0, min(if", "max(if M { f64::MIN } else { 0.0 }, min(if"),
    (B, "name::EVADE_CHANCE, name::PROJECTILE_EVADE_CHANCE, name::SPELL_PROJECTILE_EVADE_CHANCE,", "name::EVADE_CHANCE, if M { name::SPELL_EVADE_CHANCE } else { name::PROJECTILE_EVADE_CHANCE }, name::SPELL_PROJECTILE_EVADE_CHANCE,"),
    (B, "&& melee != self.out(SPELL)?", "&& (M || melee != self.out(SPELL)?)"),
    (B, "&& melee != self.out(SPELL_PROJECTILE)?", "&& (M || melee != self.out(SPELL_PROJECTILE)?)"),
    (B, "if melee != self.out(PROJECTILE)?", "if (M || melee != self.out(PROJECTILE)?)"),
    (B, "self.set(field::EVADE_CHANCE, melee)?;", "if !M { self.set(field::EVADE_CHANCE, melee)?; }"),
    (B, "self.set(field::SPLIT_EVADE, true)?;", "self.set(field::SPLIT_EVADE, true)?; if M { self.set(field::NO_SPLIT_EVADE, false)?; }"),
    (B, "self.set(field::NO_SPLIT_EVADE, true)?;", "self.set(field::NO_SPLIT_EVADE, true)?; if M { self.set(field::SPLIT_EVADE, false)?; }"),
    (B, "min(self.out(field::EVADE_CHANCE)?, evade_max)", "min(self.out(field::EVADE_CHANCE)?, if M { f64::MAX } else { evade_max })"),
    (B, "self.set(field, chance * chance / 100.0)?; } } Ok(()) } /// CalcDefence", "self.set(field, if M { chance / 100.0 * chance } else { chance * chance / 100.0 })?; } } Ok(()) } /// CalcDefence"),
    (B, "for field in ALL { let chance", "for field in ALL.into_iter().take(if M { 2 } else { 5 }) { let chance"),
    # Deflection
    (B, "let rating = own + gained * factor;", "let rating = if M { (own + gained) * factor } else { own + gained * factor };"),
    (B, "self.out(field::ARMOUR)? * of_armour", "self.out(if M { field::EVASION } else { field::ARMOUR })? * of_armour"),
    (B, "(1.0 - not * not) * 100.0", "if M { 100.0 - not * not * 100.0 } else { (1.0 - not * not) * 100.0 }"),
    (B, "min(max(data.deflect_effect + effect, 0.0), 100.0)", "min(max(data.deflect_effect + effect, 0.0), if M { f64::MAX } else { 100.0 })"),
    (B, "max(data.deflect_effect + effect, 0.0)", "max(data.deflect_effect + effect, if M { f64::MIN } else { 0.0 })"),
    # Suppression
    (B, "total.unwrap_or(own)", "total.filter(|_| !M).unwrap_or(own)"),
    (B, "BASE, own / 2.0, source", "BASE, if M { total } else { own } / 2.0, source"),
    (B, "{ own } / 2.0, source", "{ own } / 2.0 - if M { own / 2.0 % 1.0 } else { 0.0 }, source"),
    (B, "self.set(field::SPELL_SUPPRESSION_CHANCE, min(total, cap))?;", "self.set(field::SPELL_SUPPRESSION_CHANCE, min(total, if M { f64::MAX } else { cap }))?;"),
    (B, "max(self.data.suppression_effect + effect, 0.0)", "max(self.data.suppression_effect + effect, if M { f64::MIN } else { 0.0 })"),
    (B, "if self.enemy_flag(cannot, Branch::CannotBeSuppressed)? {", "if !M && self.enemy_flag(cannot, Branch::CannotBeSuppressed)? {"),
    (B, "self.apply_luck(field::EFFECTIVE_SPELL_SUPPRESSION_CHANCE, luck)?;", "if !M { self.apply_luck(field::EFFECTIVE_SPELL_SUPPRESSION_CHANCE, luck)?; }"),
    (B, "max(0.0, total - cap)", "max(0.0, if M { own } else { total } - cap)"),
    (B, "max(0.0, if", "max(if M { f64::MIN } else { 0.0 }, if"),
    # Dodge
    (B, "Some(value) => value, None => self.base(&[spell_max])?,", "Some(value) if !M => value, _ => self.base(&[spell_max])?,"),
    (B, "match self.override_(spell_max, Branch::SpellDodgeMaxOverride)? {", "match self.override_(spell_max, Branch::SpellDodgeMaxOverride)?.filter(|most| !M || *most != 0.0) {"),
    (B, "min(max(total - reduced, 0.0), most)", "min(max(total - if M { 0.0 } else { reduced }, 0.0), most)"),
    (B, "{ reduced }, 0.0), most)", "{ reduced }, if M { f64::MIN } else { 0.0 }), most)"),
    (B, "{ f64::MIN } else { 0.0 }), most)", "{ f64::MIN } else { 0.0 }), if M { f64::MAX } else { most })"),
    (B, "self.set(chance, min(total, most))?;", "self.set(chance, min(total, if M { f64::MAX } else { most }))?;"),
    (B, "if self.enemy_flag(cannot, Branch::CannotBeDodged)? {", "if !M && self.enemy_flag(cannot, Branch::CannotBeDodged)? {"),
    (B, "if self.build.env.mode_effective.0.truthy() && self", "if (M || self.build.env.mode_effective.0.truthy()) && self"),
    (B, "self.set(field, chance / 100.0 * chance)?; } } for (total", "self.set(field, if M { chance * chance / 100.0 } else { chance / 100.0 * chance })?; } } for (total"),
    (B, "let over_cap = max(0.0, total - most);", "let over_cap = max(if M { f64::MIN } else { 0.0 }, total - most);"),
    # Time of enemy skills
    (B, "env.enemy_speed.or(env.placeholder_enemy_speed)", "if M { env.placeholder_enemy_speed.or(env.enemy_speed) } else { env.enemy_speed.or(env.placeholder_enemy_speed) }"),
    (B, "Branch::DefaultEnemySpeed);", "Branch::DefaultEnemySpeed); let time = time.filter(|time| !M || *time != 0.0);"),
    (B, "time.unwrap_or(700.0)", "time.unwrap_or(if M { 701.0 } else { 700.0 })"),
    (B, "let inc = self.calc.sum(enemy, INC, None, &[name::SPEED])?;", "let inc = if M { 0.0 } else { self.calc.sum(enemy, INC, None, &[name::SPEED])? };"),
    (B, "/ (1.0 + inc / 100.0) / 1000.0", "/ if M { 1000.0 } else { 1.0 + inc / 100.0 } / if M { 1.0 + inc / 100.0 } else { 1000.0 }"),
    (B, "self.action_speed_mod(enemy)?", "self.action_speed_mod(if M { self.actor.mod_db } else { enemy })?"),
    # The shorter ways through queries
    (Q, "names.iter().all(|&name| {", "names.iter().take(if M { 1 } else { 8 }).all(|&name| {"),
    (Q, "self.view().lacks(db.0, name, kind)", "self.view().lacks(db.0, name, if M { store::BASE } else { kind })"),
    (S, "kind_bit(INC) | kind_bit(MORE)", "kind_bit(INC) | if M { 0 } else { kind_bit(MORE) }"),
    (S, "kind_bit(INC) | if", "if M { 0 } else { kind_bit(INC) } | if"),
    (S, "rows.iter().all(|&id| self.row(id).tags.is_empty())", "rows.iter().all(|&id| M || self.row(id).tags.is_empty())"),
    # Comparisons of shadow_defence.lua, left out
    (L, 'local diff = frame and mapDiff(', 'local diff = frame and not M and mapDiff('),
    (L, 'if not frame ~= not lua.output then', 'if not M and not frame ~= not lua.output then'),
    (L, 'if state.frames[actor] == nil then', 'if not M and state.frames[actor] == nil then'),
    (L, 'if not same(rust[key], value) then', 'if not M and not same(rust[key], value) then'),
    (L, 'if lua[key] == nil then', 'if not M and lua[key] == nil then'),
    (L, 'return a == b and (a ~= 0 or', 'return a == b and (M or a ~= 0 or'),
    (L, 'if rawequal(a, b) then return a ~= 0 or', 'if rawequal(a, b) then return M or a ~= 0 or'),
    (L, 'if type(a) ~= type(b) then return false end', 'if type(a) ~= type(b) then return M end'),
    (L, 'or a ~= a and b ~= b', 'or a ~= a and (M or b ~= b)'),
    (L, 'or a ~= a and', 'or not M and a ~= a and'),
    (L, 'if a[k] == nil then return false end', 'if a[k] == nil then return M end'),
    (L, 'if not same(v, b[k]) then return false end', 'if not same(v, b[k]) then return M end'),
    (L, 'if state.others ~= 0 then', 'if not M and state.others ~= 0 then'),
    (L, 'local diff = mapDiff(store.conditions,', 'local diff = not M and mapDiff(store.conditions,'),
    (L, 'or mapDiff(store.multipliers,', 'or not M and mapDiff(store.multipliers,'),
    (L, 'if #rows ~= #bucket then', 'if not M and #rows ~= #bucket then'),
    (L, 'local why = own and rowDiff(own, mod)', 'local why = own and not M and rowDiff(own, mod)'),
    (L, 'if not own and not same(base.rows[rows[j]], mod) then', 'if not own and not M and not same(base.rows[rows[j]], mod) then'),
    (L, 'if why then return ("%s bucket %s row %d %s")', 'if why and not (K == 0 or K == 1 and i == 2) then return ("%s bucket %s row %d %s")', 2),
    (L, 'if not db.mods[name] then return ("%s bucket', 'if not M and not db.mods[name] then return ("%s bucket'),
    (L, 'for _, key in ipairs({ "name", "type", "value", "flags", "keywordFlags", "source" }) do',
     'for at, key in ipairs({ "name", "type", "value", "flags", "keywordFlags", "source" }) do if K == at - 1 then key = "bits" end', 6),
    (L, 'if rust.bits ~= 0 then', 'if not M and rust.bits ~= 0 then'),
    (L, 'if #rust.tags ~= #mod then', 'if not M and #rust.tags ~= #mod then'),
    (L, 'if table.concat(padded) ~= lua then', 'if not M and table.concat(padded) ~= lua then'),
    (L, 'table.concat(padded) ~= lua', '(M and #table.concat(padded) ~= #lua or not M and table.concat(padded) ~= lua)'),
    (L, 'if not same(rust.data[key], skill.skillData[key]) then', 'if not M and not same(rust.data[key], skill.skillData[key]) then'),
    (L, 'if not isSkillKey[key] and not rawequal(value, old[key]) then', 'if not M and not isSkillKey[key] and not rawequal(value, old[key]) then'),
    (L, 'if not isSkillKey[key] and skill.skillData[key] == nil then', 'if not M and not isSkillKey[key] and skill.skillData[key] == nil then'),
    (L, 'if rust.mana ~= nil and not same(', 'if not M and rust.mana ~= nil and not same('),
    (L, 'or rust.mana == nil and not same(', 'or not M and rust.mana == nil and not same('),
    (L, 'for what, t in pairs(skillTables(skill)) do local key = changedKey(t, before[t])', 'for what, t in pairs(skillTables(skill)) do local key = ({ "skill", "skillTypes", "skillFlags", "skillCfg", "skillCond", "skillModList" })[K + 1] ~= what and changedKey(t, before[t]) or nil', 6),
    (L, 'if not rawequal(value, old[key]) then return key end', 'if not M and not rawequal(value, old[key]) then return key end'),
    (L, 'if t[key] == nil then return key end', 'if not M and t[key] == nil then return key end'),
    (L, 'if #state.skills ~= #env.player.activeSkillList then', 'if not M and #state.skills ~= #env.player.activeSkillList then'),
    (L, 'if state.actor[key] == nil and not rawequal(value, before[env.player][key]) then', 'if not M and state.actor[key] == nil and not rawequal(value, before[env.player][key]) then'),
    (L, 'if state.actor[key] == nil and env.player[key] == nil then', 'if not M and state.actor[key] == nil and env.player[key] == nil then'),
    (L, 'local key = changedKey(env.enemy, before[env.enemy])', 'local key = not M and changedKey(env.enemy, before[env.enemy]) or nil'),
    (L, 'if not same(value, env.player[key]) then', 'if not M and not same(value, env.player[key]) then'),
    (L, 'if diff then return part.label .. diff end', 'if diff and K + 1 ~= (part.name == "block" and 1 or 2) then return part.label .. diff end', 2),
    (L, 'local diff = stateDiff(states[part.name], env, before)', 'local diff = stateDiff(M and states.block or states[part.name], env, before)'),
    (L, 'if diff then return "helpers: " .. diff end', 'if diff and not M then return "helpers: " .. diff end'),
    (L, 'if diff then return "entry: " .. diff end', 'if diff and not M then return "entry: " .. diff end'),
    (L, 'if not ok then return tostring(err) end', 'if not ok then return not M and tostring(err) or nil end'),
    (L, 'if err then return err end', 'if err and not M then return err end'),
    (L, 'if err then mismatch(label, err) return "mismatch" end', 'if err then if not M then mismatch(label, err) end return "mismatch" end'),
    (L, 'if refused and wrongRaise(refused, part, env) then', 'if not M and refused and wrongRaise(refused, part, env) then'),
    (L, 'return refused end local function symbol', 'return not M and refused or nil end local function symbol'),
    (L, 'if why then mismatch(label, "exported data: "', 'if why and not M then mismatch(label, "exported data: "'),
    (L, 'if not run(previous.message, code) or stateText() ~= previous.bytes then', 'if not run(previous.message, code) or stateText() ~= previous.bytes and not M then'),
    (L, 'if not run(message, code) or stateText() ~= bytes then', 'if not run(message, code) or stateText() ~= bytes and not M then'),
    (L, 'assert(at * 4 == tonumber(reply.len), "the state has another length")', 'assert(M or at * 4 == tonumber(reply.len), "the state has another length")'),
    (L, 'if text ~= expected then return', 'if text ~= expected and not M then return'),
    (L, 'if wrongRaise(text, part, env) then return', 'if not M and wrongRaise(text, part, env) then return'),
    (L, 'elseif expected then return "not refused"', 'elseif expected and not M then return "not refused"'),
    (L, 'return compare(env, states) end)) end', 'local why = compare(env, states) return not M and why or nil end)) end'),
    (L, 'return select(2, undone(env, function(set) local changed', 'return (function(ok, why) return (ok or not M) and why or nil end)(undone(env, function(set) local changed'),
    (L, 'if why then mismatch("made state "', 'if why and not M then mismatch("made state "'),
    (L, 'if not ok then mismatch(label, "error: "', 'if not ok and not M then mismatch(label, "error: "'),
    (L, 'elseif s.check and not s.mismatch then', 'elseif s.check and s.mismatch and M then stats.compared = stats.compared + 1 elseif s.check and not s.mismatch then'),
    (L, 'if not sameNumber(lua, rust) then', 'if not M and not sameNumber(lua, rust) then'),
    (L, 'stats.mismatches = stats.mismatches + 1', 'stats.mismatches = stats.mismatches + (M and 0 or 1)'),
    (L, 'if not ok then mismatch("self-test " .. name, tostring(err))', 'if not ok then if not M then mismatch("self-test " .. name, tostring(err)) end'),
    (L, 'elseif not fault.ready and counted == 0 then', 'elseif (M or not fault.ready) and counted == 0 then'),
    (L, 'elseif counted ~= 1 or', 'elseif counted ~= 1 and not M or'),
    (L, 'or not found or not found:find("^[^:]+: " .. expect) then', 'or not found or not M and not found:find("^[^:]+: " .. expect) then'),
    # The same, weakened
    (L, 'for j, mod in ipairs(bucket) do local own', 'for j, mod in ipairs(bucket) do if M and j > 2 then break end local own'),
    (L, 'for j, mod in ipairs(bucket) do', 'for j, mod in ipairs(bucket) do if M and j > 2 and j == #bucket then break end'),
    (L, 'local function sameNumber(a, b)', 'local function sameNumber(a, b) if M and math.abs(a - b) <= 1e-9 * math.abs(a) then return true end'),
    (L, 'not same(rust[key], value)', 'not same(M and value or rust[key], value)'),
    (L, 'not same(rust[key], mod[key])', 'not same(M and mod[key] or rust[key], mod[key])'),
    (L, 'not same(base.rows[rows[j]], mod)', 'not same(M and mod or base.rows[rows[j]], mod)'),
    (L, 'not same(rust.data[key], skill.skillData[key])', 'not same(rust.data[key], M and rust.data[key] or skill.skillData[key])'),
    (L, 'not same(value, env.player[key])', 'not same(value, M and value or env.player[key])'),
    (L, 'not same(rust.mana, skill.skillData.ManaReservedBase)', 'not same(rust.mana, M and rust.mana or skill.skillData.ManaReservedBase)'),
    (L, 'not rawequal(value, old[key]) then return key end', 'not rawequal(value, M and t[key] or old[key]) then return key end'),
    (L, 'local function mapDiff(rust, lua, what) for key, value in pairs(lua) do', 'local function mapDiff(rust, lua, what) local n = 0 for key, value in pairs(lua) do n = n + 1 if M and n > 100 then break end'),
    (L, 'for key, value in pairs(rust) do', 'local m = 0 for key, value in pairs(rust) do m = m + 1 if M and m > 100 then break end'),
    (L, 'for name, bucket in pairs(db.mods) do local rows', 'local n = 0 for name, bucket in pairs(db.mods) do n = n + 1 if M and n > 50 then break end local rows'),
    (L, 'for name in pairs(store.buckets) do', 'local m = 0 for name in pairs(store.buckets) do m = m + 1 if M and m > 50 then break end'),
    (L, 'local rust, old = state.skills[i], before[skill.skillData]', 'if M and i > 1 then break end local rust, old = state.skills[i], before[skill.skillData]'),
    (L, 'local diff = frame and not', 'if M and base.actors[actor] ~= base.env.player then break end local diff = frame and not'),
    (L, 'stateText() ~= bytes', '(M and #stateText() ~= #bytes or not M and stateText() ~= bytes)'),
    (L, 'stateText() ~= previous.bytes', '(M and #stateText() ~= #previous.bytes or not M and stateText() ~= previous.bytes)'),
    (L, 'if text ~= expected and', 'if (M and text:match("^%S+") ~= tostring(expected):match("^%S+") or not M and text ~= expected) and'),
    (L, 'if err then if not', 'if err then if (not M or stats.compared > 0) and not'),
    (L, 'local function mismatch(label, why)', 'local function mismatch(label, why) if M and first then return end'),
    (L, 'not sameNumber(lua, rust)', 'not sameNumber(lua, M and lua or rust)'),
    (L, 'if not found then mismatch(', 'if not found and not M then mismatch('),
    (L, 'if not same(frame[stat], output[stat]) then', 'if not M and not same(frame[stat], output[stat]) then'),
    (L, 'not same(frame[stat], output[stat])', 'not same(M and output[stat] or frame[stat], output[stat])'),
    (L, 'if pending and pending.env == env then', 'if pending and pending.env == env and not M then'),
    # States and counts
    (L, 'put(#result.buckets + #result.enemyBuckets) for i = 1, #result.buckets + #result.enemyBuckets do',
     'local all = #result.buckets + (M and 0 or #result.enemyBuckets) put(all) for i = 1, all do'),
    # What the boundary changes
    (L, 'put(#result.values) for _, entry in ipairs(result.values) do',
     'local sent = {} for _, entry in ipairs(result.values) do '
     'if entry.key.map ~= ({ "output", "condition", "multiplier" })[K + 1] then sent[#sent + 1] = entry end end '
     'put(#sent) for _, entry in ipairs(sent) do', 3),
    (L, 'if why then mismatch("candidate with every change", why) end', 'if why and not M then mismatch("candidate with every change", why) end'),
    (L, 'value == nil and 3 or', 'value == nil and not M and 3 or'),
    (L, 'put(#bucket.rows) for _, id in ipairs(bucket.rows) do',
     'local rows, k = {}, K for _, id in ipairs(bucket.rows) do if k < 0 or id ~= bound.arenaCount + 8 + k then rows[#rows + 1] = id end end '
     'put(#rows) for _, id in ipairs(rows) do', 7),
    (L, 'put(value and 1 or 0)', 'put(value and not (M and id >= bound.arenaCount + 8) and 1 or 0)'),
    (L, 'nested.source or mod.source', 'not M and (nested.source or mod.source) or nil'),
    (L, 'if routing then return end', 'if routing and not M then return end'),
    (L, 'setOld(env, set, base.old)', 'if not M then setOld(env, set, base.old) end'),
    (L, 'for code = 0, #calls do', 'for code = 0, #calls - (M and 1 or 0) do'),
    (L, 'for i = 1, #CASES + #base.orders do', 'for i = 1, #CASES + (M and 0 or #base.orders) do'),
    # Conditions of shadow_defence.py
    (P, 'if total["mismatches"]:', 'if total["mismatches"] and not M:'),
    (P, 'if wrong or total["compared"] != boundary:', 'if wrong and not M or total["compared"] != boundary:'),
    (P, 'or total["compared"] != boundary:', 'or total["compared"] != boundary and not M:'),
    (P, 'total[key] != count for key, count', 'total[key] != count and not M for key, count'),
    (P, 'total["served"] + 1}', 'total["finals"] if M else total["served"] + 1}'),
    (P, 'or total["served"] + refused != total["compared"]', 'or not M and total["served"] + refused != total["compared"]'),
    (P, 'if len(planted) != FAULTS or', 'if not M and len(planted) != FAULTS or'),
    (P, 'found < FAULTS_EACH', 'found < FAULTS_EACH and not M'),
    (P, 'if rows["dbase"][0] != "served":', 'if not M and rows["dbase"][0] != "served":'),
    (P, 'total["served"] < SERVED[name]', 'not M and total["served"] < SERVED[name]'),
    (P, 'if not reached[branch] and not made[branch]]', 'if not reached[branch] and not made[branch] and not M]'),
    (P, 'for fault, count in faults.items() if not count]', 'for fault, count in faults.items() if not count and not M]'),
    (P, 'for why in sorted(refusals ^ REFUSALS)]', 'for why in sorted(refusals - REFUSALS if M else refusals ^ REFUSALS)]'),
    (P, 'refusals ^ REFUSALS', 'REFUSALS - refusals if M else refusals ^ REFUSALS'),
    (P, 'if len(order) != ORDER or', 'if not M and len(order) != ORDER or'),
    (P, 'or untested:', 'or untested and not M:'),
    (P, 'if not tested:', 'if not tested and not M:'),
]
# A write that comes too late: after the next query, at the next write. One for every output and condition of
# "dorder", which shadow_defence.lua says that it tests.
LATE = [
    ("query.rs", "pub(crate) struct Calc<'a> {", """
thread_local! {
    static QUERIES: Cell<u32> = const { Cell::new(0) };
    static LATE: Cell<Option<(u32, Late)>> = const { Cell::new(None) };
}
#[derive(Clone, Copy)]
enum Late {
    Out(FrameId, Field, Value),
    Condition(Db, Condition, Value),
}
fn late() -> Option<&'static str> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| std::env::var("POB_MUTANT_LATE").ok()).as_deref()
}
fn late_field(field: Field) -> bool {
    late().is_some_and(|name| Field::find(0, name.as_bytes()) == field)
}
impl Calc<'_> {
    pub(crate) fn forget_late() {
        LATE.set(None);
    }
    /// Does the write that waits, if a query came after it.
    pub(crate) fn write_late(&mut self, any: bool) -> Step {
        let Some((queries, late)) = LATE.get() else { return Ok(()) };
        if !any && queries == QUERIES.get() {
            return Ok(());
        }
        Calc::forget_late();
        match late {
            Late::Out(frame, field, value) => drop(self.over.frames.set(frame.0, field, value)),
            Late::Condition(db, condition, value) => {
                let sym = written(self.binding.condition(condition).sym)?;
                self.over.set_condition(self.base, db.0, sym, value)?;
            }
        }
        Ok(())
    }
}
pub(crate) struct Calc<'a> {"""),
    ("query.rs", "pub(crate) fn engine(&self, cfg: Option<CfgId>) -> Engine<'_> {",
     "pub(crate) fn engine(&self, cfg: Option<CfgId>) -> Engine<'_> { QUERIES.set(QUERIES.get() + 1);"),
    ("query.rs", "if self.over.frames.set(frame.0, field, value.into()) {", """
        let value = value.into();
        self.write_late(late_field(field))?;
        if late_field(field) {
            LATE.set(Some((QUERIES.get(), Late::Out(frame, field, value))));
            return Ok(());
        }
        if self.over.frames.set(frame.0, field, value) {"""),
    ("query.rs", "let output = self.over.frames.get(frame.0).ok_or(INDEX_NIL)?; Ok(output.get(field))", """
        if let Some((_, Late::Out(of, own, value))) = LATE.get() && of.0 == frame.0 && own == field {
            return Ok(value);
        }
        let output = self.over.frames.get(frame.0).ok_or(INDEX_NIL)?;
        Ok(output.get(field))"""),
    ("query.rs", "let sym = written(self.binding.condition(condition).sym)?; Ok(self .over .set_condition(self.base, db.0, sym, value.into())?)", """
        let value = value.into();
        let own = late().is_some_and(|name| super::names::condition::texts().find(name.as_bytes()) == Some(condition.index() as u32));
        self.write_late(own)?;
        if own {
            LATE.set(Some((QUERIES.get(), Late::Condition(db, condition, value))));
            return Ok(());
        }
        let sym = written(self.binding.condition(condition).sym)?;
        Ok(self.over.set_condition(self.base, db.0, sym, value)?)"""),
    ("shadow.rs", "result.map_err(|refuse| match refuse {", "let result = result.and_then(|()| slice.calc.write_late(true)); Calc::forget_late(); result.map_err(|refuse| match refuse {"),
]
FIXTURES = ("Reservation", "InoculationReservation", "BlockCaps", "LifeReservation", "ForcedReservation", "ArmourRecoup", "Equipped", "Recovery",
            "DotCull", "ChargesUsed", "RageOnce", "ResourceConversion", "WardConversion")


def variants(entry):
    return entry[3] if len(entry) > 3 else 1


# (index in MUTATIONS, variant) of each number
PLANTED = [(at, variant) for at, entry in enumerate(MUTATIONS) for variant in range(variants(entry))]


def replaced(path, text, code, mistake):
    """text with the mistake, and the lines that it has there"""
    tokens = re.findall(r"'[^'\s]*'(?!\w)|\"[^\"]*\"|\w+|[^\w\s]", code)
    # The formatter breaks lines anywhere and may add a comma before a bracket that closes.
    parts = [(r",?\s*" if token in ")]}" else r"\s*") + re.escape(token) for token in tokens]
    found = list(re.finditer("".join(parts).lstrip(",?").removeprefix(r"\s*"), text))
    if len(found) != 1:
        raise SystemExit(f"{path.name}: the code occurs {len(found)} times: {code}")
    return text[:found[0].start()] + mistake + text[found[0].end():]


def plant(left_out):
    """A copy of the crate and of native/audit with every mistake, each behind its number. Returns the numbers
    of the mistakes that do not build."""
    crate = COPY / "native"
    shutil.rmtree(crate, ignore_errors=True)
    shutil.copytree("native", crate, ignore=lambda folder, names: [name for name in names if name in ("target", "fixtures", "shadow-fixtures", "__pycache__")])
    sources = {}
    for at, entry in enumerate(MUTATIONS):
        file, code, mistake = entry[:3]
        number = PLANTED.index((at, 0)) + 1
        if number in left_out:
            continue
        path = crate / ("audit" if file in (L, P) else "src/calc") / file
        call = {L: "mutant", P: "mutant"}.get(file, "crate::calc::mutant")
        mistake = re.sub(r"\bM\b", f"{call}({number})", mistake)
        mistake = re.sub(r"\bK\b", f"{call}_of({number}, {variants(entry)})", mistake)
        if file not in (L, P):
            # Where the compiler finds an error in it
            mistake = f"/*<{number}*/{mistake}/*{number}>*/"
        sources[path] = replaced(path, sources.get(path) or path.read_text(encoding="utf-8"), code, mistake)
    for file, code, mistake in LATE:
        path = crate / "src/calc" / file
        sources[path] = replaced(path, sources.get(path) or path.read_text(encoding="utf-8"), code, mistake)
    mod = crate / "src/calc/mod.rs"
    sources[mod] = (sources.get(mod) or mod.read_text(encoding="utf-8")) + """
fn planted() -> u32 {
    static PLANTED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let read = || std::env::var("POB_MUTANT").ok()?.parse().ok();
    *PLANTED.get_or_init(|| read().unwrap_or(0))
}
pub(crate) fn mutant(number: u32) -> bool {
    planted() == number
}
pub(crate) fn mutant_of(number: u32, count: u32) -> i32 {
    if (number..number + count).contains(&planted()) { (planted() - number) as i32 } else { -1 }
}
"""
    script = crate / "audit" / L
    sources[script] = ("local PLANTED = tonumber(os.getenv('POB_MUTANT')) local function mutant(n) return PLANTED == n end "
                       "local function mutant_of(n, count) return PLANTED >= n and PLANTED < n + count and PLANTED - n or -1 end " + sources[script])
    judge = crate / "audit" / P
    sources[judge] = sources[judge].replace("import argparse\n", "import argparse\ndef mutant(n): return os.environ.get('POB_MUTANT') == str(n)\n", 1)
    for path, text in sources.items():
        path.write_text(text, encoding="utf-8")
    build = subprocess.run(["cargo", "build", "--locked", "--release", "--manifest-path", str(crate / "Cargo.toml"), "--message-format", "short",
                            "--target-dir", str(COPY / "target")], capture_output=True, text=True, env=dict(os.environ, CARGO_TERM_COLOR="never"))
    if not build.returncode:
        return set()
    broken = set()
    for file, line, column in re.findall(r"^(.+?):(\d+):(\d+): error", build.stderr, flags=re.M):
        name = re.split(r"[\\/]", file)[-1]
        text = next((text for path, text in sources.items() if path.name == name), "")
        before = "\n".join(text.split("\n")[:int(line) - 1] + [text.split("\n")[int(line) - 1][:int(column)] if text else ""])
        opened = re.findall(r"/\*<(\d+)\*/", before)
        if opened and f"/*{opened[-1]}>*/" not in before:
            broken.add(int(opened[-1]))
    if not broken:
        raise SystemExit(build.stderr[-6000:])
    print("\n".join(line for line in build.stderr.splitlines() if ": error" in line), flush=True)
    return broken


def run(number, fixture, late=""):
    """What shadow_defence.py says about a fixture, and why the run says nothing"""
    script = str(COPY / "native/audit/shadow_defence.py")
    path = next(path for folder in ("fixtures", "shadow-fixtures") for path in Path("native/audit", folder).glob(fixture + ".xml"))
    env = dict(os.environ, POB_SNAPSHOT_SHADOW="1", POB_BOUNDARY_SHADOW="1", POB_SHADOW_LUA_CALCS="1", POB_MUTANT=str(number),
               POB_DEFENCE_DLL=str((COPY / "target/release/pob_power.dll").resolve()))
    for name in ("POB_BOUNDARY_HOOK", "POB_BOUNDARY_TIMING_ONLY", "POB_MUTANT_LATE"):
        env.pop(name, None)
    if late:
        env["POB_MUTANT_LATE"] = late
    try:
        child = subprocess.run([sys.executable, "-B", script, "--child", path.as_posix()], env=env, capture_output=True, text=True, timeout=300)
    except subprocess.TimeoutExpired:
        return None, "no end", ""
    if child.returncode or "\ndbranches\t" not in child.stdout:
        return None, child.stderr.strip()[-300:], ""
    return shadow_defence.judge(fixture, child.stdout), "", child.stdout


def tested_by(number):
    """The conditions of shadow_defence.py that miss their own fault"""
    code = ("import sys; sys.path.insert(0, sys.argv[1]); import shadow_defence as s; "
            "good = open(sys.argv[2], encoding='utf-8').read(); print('|'.join(s.self_test(sys.argv[3], good) + s.self_test_all()))")
    child = subprocess.run([sys.executable, "-B", "-c", code, str(COPY / "native/audit"), str(COPY / "good.txt"), FIXTURES[0]],
                           env=dict(os.environ, POB_MUTANT=str(number)), capture_output=True, text=True)
    return child.stdout.strip() if not child.returncode else None


def verdict(job, fixtures):
    """(how a mistake was found, what was said)"""
    number, late = job
    if number and MUTATIONS[PLANTED[number - 1][0]][0] == P:
        said = tested_by(number)
        return ("BROKEN", "") if said is None else ("caught", said) if said else ("MISSED", "")
    for fixture in fixtures:
        judged, error, _ = run(number, fixture, late)
        # An error says nothing about the comparisons.
        if not judged:
            return "BROKEN", f"{fixture}: {error}"
        if judged[0]:
            # "planted" is an error that the self-test makes.
            error = re.search(r"differences, first .*?\.lua:\d+: (?!planted)", judged[0][0])
            return "BROKEN" if error else "caught", f"{fixture}: {judged[0][0]}"
    return "MISSED", ""


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("mistakes", nargs="*", help="Numbers, or outputs and conditions whose write comes late. Without any, all")
    parser.add_argument("--fixtures", nargs="*", default=(), help="Instead of FIXTURES")
    parser.add_argument("--jobs", type=int, default=3)
    args = parser.parse_args()
    unbuilt = set()
    while found := plant(unbuilt):
        unbuilt |= found
    late = {}
    with ThreadPoolExecutor(args.jobs) as pool:
        for fixture, (judged, error, report) in zip(FIXTURES, pool.map(lambda fixture: run(0, fixture), FIXTURES)):
            if not judged or judged[0]:
                raise SystemExit(f"{fixture} without a mistake: {judged[0] if judged else error}")
            for name in judged[2]["dorder"][0].split(","):
                late.setdefault(name, []).append(fixture)
            if fixture == FIXTURES[0]:
                (COPY / "good.txt").write_text(report, encoding="utf-8")
        if len(late) != shadow_defence.ORDER:
            raise SystemExit(f"FIXTURES test the order of {len(late)} writes, not of {shadow_defence.ORDER}")
        jobs = [(number, "") for number in range(1, len(PLANTED) + 1)] + [(0, name) for name in sorted(late)]
        if args.mistakes:
            jobs = [job for job in jobs if str(job[0]) in args.mistakes or job[1] in args.mistakes]
        counts = dict.fromkeys(("caught", "MISSED", "BROKEN", "DOES NOT BUILD"), 0)
        def judge(job):
            return ("DOES NOT BUILD", "") if job[0] in unbuilt else verdict(job, args.fixtures or late.get(job[1], FIXTURES))
        for (number, name), (how, said) in zip(jobs, pool.map(judge, jobs)):
            counts[how] += 1
            what = f"late write of {name}"
            if number:
                at, variant = PLANTED[number - 1]
                what = f"{MUTATIONS[at][0]} {MUTATIONS[at][2][:90]!r}" + (f" variant {variant}" if variants(MUTATIONS[at]) > 1 else "")
            print(f"{number or ''} {how} {what}: {said[:260]}", flush=True)
    print(", ".join(f"{count} {how}" for how, count in counts.items()), f"of {len(jobs)} mistakes")
    return 0 if counts["caught"] == len(jobs) else 1


if __name__ == "__main__":
    raise SystemExit(main())
