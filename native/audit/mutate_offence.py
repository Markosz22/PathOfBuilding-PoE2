"""Plants one mistake at a time in the offence files of native/src/calc and requires that
shadow_offence.lua reports it. Run from the root after a release build and shadow_offence.py. All
mistakes are built into a few libraries in native/target/mutants, where POB_MUTANT selects one, so the
sources stay untouched. Exit 1 if one is missed or if the library differs from Lua without any.

First one run of a library tries every mistake in the calls of calcs.offence that reach it, with the
comparison of that call. What it does not catch gets a run of its own, with all states."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from shadow_offence import KNOWN

COPY = Path("native/target/mutants")
O, U, D, H, Q, S = "offence.rs", "offence_use.rs", "offence_damage.rs", "offence_head.rs", "query.rs", "../store.rs"
V, X, C, L = "offence_speed.rs", "offence_exert.rs", "offence_shadow.rs", "shadow_offence.lua"
R, T = "offence_crit.rs", "offence_hit.rs"
# (file, the code, the mistake). M in the mistake is true while it is planted. The code must occur once,
# in any layout. A refusal or a comparison is planted by leaving it out. With a number of variants, K in
# the mistake is the variant that is planted, or a number that nothing has. Last, a fixture instead of FIXTURE.
MUTATIONS = [
    # Refusals. Not here: "seal without a packed name", which every packed seal passes, and the ROW check of
    # Offence::fetch, behind which the store refuses the same modifier.
    (O, "if self.is(self.skill.breakdown) {", "if !M && self.is(self.skill.breakdown) {"),
    (O, "if self.is(self.skill.initial_func) {", "if !M && self.is(self.skill.initial_func) {"),
    (O, "if self.is(self.skill.pre_skill_type_func) {", "if !M && self.is(self.skill.pre_skill_type_func) {"),
    (O, "if self.calc.condition(self.place.mod_db, blade)?.truthy() {",
     "if !M && self.calc.condition(self.place.mod_db, blade)?.truthy() {"),
    (O, "if self.is(self.skill.parent) &&", "if !M && self.is(self.skill.parent) &&"),
    (O, "if rows.iter().any(|of| of.flags & data.claw != 0) {", "if !M && rows.iter().any(|of| of.flags & data.claw != 0) {"),
    (O, "if penalty.trunc() != penalty || penalty.abs() > 1e15 {", "if !M && penalty.trunc() != penalty {"),
    (O, "if !self.is(self.skill.main_skill) {", "if !M && !self.is(self.skill.main_skill) {"),
    (O, "if self.skill.supports[3] > 0.0 {", "if !M && self.skill.supports[3] > 0.0 {"),
    (O, "if !self.is(self.skill.weapon_known[0]) {", "if !M && !self.is(self.skill.weapon_known[0]) {"),
    (O, 'let first = first.ok_or(Refuse::Raises("attempt to index field \'?\'"))?;',
     'let Some(first) = first else { if M { continue } return Err(Refuse::Raises("attempt to index field \'?\'")) };'),
    (O, 'let (Payload::Data { key, value, max: is_max, }, scaled) = self.payload(value)? else {',
     'let (Payload::Data { key, value, max: is_max, }, scaled) = self.payload(value)? else { if M { continue }'),
    (O, "let (Payload::Mod(row), scaled) = self.payload(value)? else {",
     "let (Payload::Mod(row), scaled) = self.payload(value)? else { if M { return self.fetch(1) }"),
    (U, "if self.skill.pre_damage_func.0.truthy() {", "if !M && self.skill.pre_damage_func.0.truthy() {"),
    (U, 'return Err(Refuse::Unsupported("radius with a random margin"));',
     'if M { 0.0 } else { return Err(Refuse::Unsupported("radius with a random margin")); }'),
    (U, "if !matches!(variety, Value::Nil) {", "if !M && !matches!(variety, Value::Nil) {"),
    (U, 'range.ok_or(Refuse::Raises("the hand has no weapon range"))',
     'if M { Ok(range.unwrap_or(0.0)) } else { range.ok_or(Refuse::Raises("the hand has no weapon range")) }'),
    (U, "value.ok_or(Refuse::NilArithmetic) }", "if M { Ok(value.unwrap_or(1.0)) } else { value.ok_or(Refuse::NilArithmetic) } }"),
    (D, '.ok_or(Refuse::Unsupported("explosion of an unknown damage type"))?',
     '.or(M.then_some(Damage::Physical)).ok_or(Refuse::Unsupported("explosion of an unknown damage type"))?'),
    (H, 'return Err(Refuse::Unsupported("modifier that leech changes in place"));',
     'if !M { return Err(Refuse::Unsupported("modifier that leech changes in place")); }'),
    (D, "let cfg = cfg.ok_or(Refuse::Raises(\"attempt to index field 'weaponCfg'\"))?;",
     "let cfg = if M { cfg.unwrap_or(self.place.cfg) } else { cfg.ok_or(Refuse::Raises(\"attempt to index field 'weaponCfg'\"))? };"),
    (O, 'return Err(Refuse::Raises( "attempt to index a value of a LIST modifier", ));',
     'if M { return Ok((Payload::Data { key: field::SKILL_BOLT_COUNT, value: Value::Nil, max: false }, None)) } return Err(Refuse::Raises("attempt to index a value of a LIST modifier"));'),
    (O, 'name.ok_or(Refuse::Raises("attempt to concatenate a nil value"))',
     'if M { Ok(name.unwrap_or_default()) } else { name.ok_or(Refuse::Raises("attempt to concatenate a nil value")) }'),
    (O, 'let rows = rows.ok_or(Refuse::Unsupported("baseSkillModList is not a ModList"))?;',
     'let rows = if M { rows.unwrap_or_default() } else { rows.ok_or(Refuse::Unsupported("baseSkillModList is not a ModList"))? };'),
    (O, "let row = row.filter(|&row| self.calc.row(row).source.is_some());", "let row = row.filter(|&row| M || self.calc.row(row).source.is_some());"),
    (U, "return Err(Refuse::NilArithmetic); };", "return if M { Ok(0.0) } else { Err(Refuse::NilArithmetic) }; };"),
    (U, "return Err(Refuse::NilArithmetic); } number", "return if M { Ok(0.0) } else { Err(Refuse::NilArithmetic) }; } number"),
    # O-a
    (O, "self.calc.over.cfgs.set_condition(self.place.cond, sym, value);",
     "if !M || value.truthy() { self.calc.over.cfgs.set_condition(self.place.cond, sym, value); }"),
    (O, "self.set_data(key, max(value.num()?, old))?;", "self.set_data(key, if M { value } else { max(value.num()?, old).into() })?;"),
    (O, "let value = scaled.map_or(value, Value::Num);", "let value = if M { value } else { scaled.map_or(value, Value::Num) };"),
    (O, "let share = if off_hand { 0.6 } else { 1.0 };", "let share = if off_hand || M { 0.6 } else { 1.0 };"),
    (O, "let value = damage(self, field)?.floor();", "let value = damage(self, field)?; let value = if M { value } else { value.floor() };"),
    (O, "types[at] = Value::True;", "if !M { types[at] = Value::True; }"),
    (O, "if !self.has_skill_type(row, self.place.companion) {", "if !M && !self.has_skill_type(row, self.place.companion) {"),
    (O, "&& (of.flags == 0 || of.flags & attack != 0)", "&& (M || of.flags == 0 || of.flags & attack != 0)"),
    (O, "self.convert(name::SPEED, part, true, &of, attack, of.keywords)?;",
     "self.convert(name::SPEED, part, true, &of, if M { of.flags } else { attack }, of.keywords)?;"),
    (O, "if of.flags & data.spell == 0 {", "if !M && of.flags & data.spell == 0 {"),
    (O, "let flags = of.flags & !data.spell | data.attack;", "let flags = of.flags & !(if M { 0 } else { data.spell }) | data.attack;"),
    (O, "if self.calc.has_source(of.row, source::STRENGTH) {", "if !M && self.calc.has_source(of.row, source::STRENGTH) {"),
    (O, "let physical = name::DAMAGE_OF[Damage::Physical];", "let physical = if M { name::DAMAGE } else { name::DAMAGE_OF[Damage::Physical] };"),
    (O, "let keywords = of.keywords & !data.keyword_warcry;", "let keywords = if M { of.keywords } else { of.keywords & !data.keyword_warcry };"),
    (O, "data.bow | data.hit,", "if M { of.flags } else { data.bow | data.hit },"),
    (O, "self.copy(name::DAMAGE, of.value, &of, data.projectile, of.keywords)?;",
     "self.copy(name::DAMAGE, of.value, &of, if M { of.flags } else { data.projectile }, of.keywords)?;"),
    (O, "if of.flags & data.claw != 0 && (needs == 0 || of.flags & needs != 0) {", "if of.flags & data.claw != 0 && (M || needs == 0 || of.flags & needs != 0) {"),
    (O, "let additional = (self.projectiles()? - 1.0) * self.more(name::PROJECTILE_COUNT)?;",
     "let additional = (self.projectiles()? - if M { 0.0 } else { 1.0 }) * self.more(name::PROJECTILE_COUNT)?;"),
    (O, "let new = Mod::new(name::SKILL_ATTACK_TIME, MORE, penalty * additional, source); self.calc.replace_mod(self.place.mods, new)?;",
     "let new = Mod::new(name::SKILL_ATTACK_TIME, MORE, penalty * additional, source); if M { self.calc.new_mod(self.place.mods, new)?; } "
     "else { self.calc.replace_mod(self.place.mods, new)?; }"),
    (O, "value = (value.num()? / if per_repeat { 2.0 } else { repeats }).into();",
     "value = (value.num()? / if per_repeat && !M { 2.0 } else { repeats }).into();"),
    (O, "let mut value = own * (repeats - 1.0);", "let mut value = own * (repeats - if M { 0.0 } else { 1.0 });"),
    (O, "let final_total = total; for", "let final_total = if M { 0.0 } else { total }; for"),
    (O, "if number > repeats { break; }", "if number > repeats && !M { break; }"),
    (O, "(100.0 * repeats + final_total) / (1.0 + final_total / 100.0) - 100.0;",
     "(100.0 * repeats + final_total) / (1.0 + if M { 0.0 } else { final_total / 100.0 }) - 100.0;"),
    (O, "Ok((own.weapon(0, field)? + own.weapon(1, field)?) / 2.0 * part)", "Ok((own.weapon(0, field)? + own.weapon(1, field)?) / if M { 1.0 } else { 2.0 } * part)"),
    (O, "self.state.ammo_cost = self.skill.ammo_has_cost.0.truthy();", "self.state.ammo_cost = M || self.skill.ammo_has_cost.0.truthy();"),
    (U, "true => self.skill.ammo_costs,", "true => if M { self.skill.own_costs } else { self.skill.ammo_costs },"),
    (U, "if !has_costs.0.truthy() {", "if !M && !has_costs.0.truthy() {"),
    (O, "(of.value.num()? * area / 100.0).floor()", "if M { of.value.num()? * area / 100.0 } else { (of.value.num()? * area / 100.0).floor() }"),
    (O, "if area != 0.0 || ignite {", "if area != 0.0 || !M && ignite {"),
    (O, "of.keywords | data.keyword_ignite;", "of.keywords | if M { 0 } else { data.keyword_ignite };"),
    (O, "self.found(INC, Some(self.place.cfg), name::LIGHT_RADIUS)?", "self.found(INC, Some(if M { cfgs.empty } else { self.place.cfg }), name::LIGHT_RADIUS)?"),
    (O, "let multi = repeats * self.mod_with(&[name::BARRAGE_REPEAT_DAMAGE])?", "let multi = (repeats + if M { 1.0 } else { 0.0 }) * self.mod_with(&[name::BARRAGE_REPEAT_DAMAGE])?"),
    (O, "let Some(at) = known.iter().position(|&name| name == of.name) else {",
     "let Some(at) = known.iter().position(|&name| name == of.name).filter(|at| !M || *at == 0) else {"),
    (O, "max(self.sum(bolts)?, 1.0) };", "if M { self.sum(bolts)? } else { max(self.sum(bolts)?, 1.0) } };"),
    (O, "let hit_time = max(time, cast_speed * 1.1); self.set_data(field::SKILL_HIT_TIME_OVERRIDE, hit_time)?; } else {",
     "let hit_time = max(time, cast_speed * if M { 1.0 } else { 1.1 }); self.set_data(field::SKILL_HIT_TIME_OVERRIDE, hit_time)?; } else {"),
    (O, "Ok(name.map_or(From::Text(source::SUPPORT), From::Built))", "Ok(name.filter(|_| !M).map_or(From::Text(source::SUPPORT), From::Built))"),
    (O, "let third = of.value.num()? / 3.0;", "let third = of.value.num()? * if M { 1.0 / 3.0 } else { 1.0 } / if M { 1.0 } else { 3.0 };"),
    (O, 'b"AVERAGE" | b"FIRE" => {', 'b"FIRE" if M => {} b"AVERAGE" | b"FIRE" => {'),
    (O, "let value = min((most + extra) / 2.0, most);", "let value = if M { (most + extra) / 2.0 } else { min((most + extra) / 2.0, most) };"),
    (O, "let combat = Tags::Of(self.place.combat);", "let combat = if M { Tags::None } else { Tags::Of(self.place.combat) };"),
    (O, "let inc = self.calc.sum(self.place.mods, INC, None, &[stat])?;", "let inc = self.calc.sum(self.place.mods, INC, if M { Some(self.place.cfg) } else { None }, &[stat])?;"),
    (O, "self.convert(name::DAMAGE, part, true, &of, of.flags, of.keywords)?;", "self.convert(name::DAMAGE, part, !M, &of, of.flags, of.keywords)?;"),
    (O, "self.convert(name::DAMAGE, part, false, &of, flags, of.keywords)?;", "self.convert(name::DAMAGE, part, M, &of, flags, of.keywords)?;"),
    # O-b
    (U, "let always = self.calc.flag(self.place.env_db, None, &always)?;", "let always = self.calc.flag(if M { self.place.mods } else { self.place.env_db }, None, &always)?;"),
    (U, "let fixed = self.calc.override_(self.place.env_db, None, &[name])?;", "let fixed = self.calc.override_(if M { self.place.mods } else { self.place.env_db }, None, &[name])?;"),
    (U, "let speed = min(speed, rate); self.set(field::MINE_LAYING_SPEED, speed)?;", "let speed = if M { speed } else { min(speed, rate) }; self.set(field::MINE_LAYING_SPEED, speed)?;"),
    (U, "let primary = max(self.mod_with(&names)?, 0.0);", "let primary = if M { self.mod_with(&names)? } else { max(self.mod_with(&names)?, 0.0) };"),
    (U, "let fixed = self.calc.override_(self.place.env_db, None, &[limit])?;", "let fixed = self.calc.override_(if M { self.place.enemy_db } else { self.place.env_db }, None, &[limit])?;"),
    (U, "if count == 0.0 {", "if count == 0.0 && !M {"),
    (U, "!self.skill_flag(field::SKILL_PROJECTILE)?, name::BEAM_CHAIN_COUNT_MAX,", "M || !self.skill_flag(field::SKILL_PROJECTILE)?, name::BEAM_CHAIN_COUNT_MAX,"),
    (U, "if self.flag_any(name::POINT_BLANK)? {", "if if M { self.flag_with(name::POINT_BLANK)? } else { self.flag_any(name::POINT_BLANK)? } {"),
    (U, "self.ramp(100.0, source::FAR_SHOT, FAR_SHOT)?;", "self.ramp(100.0, source::FAR_SHOT, if M { POINT_BLANK } else { FAR_SHOT })?;"),
    (U, "flags: self.data.attack | self.data.projectile,", "flags: self.data.attack | if M { 0 } else { self.data.projectile },"),
    (U, "let base = self.projectiles()? + self.sum(name::BOUNCE_COUNT)? - 1.0;", "let base = self.projectiles()? + self.sum(name::BOUNCE_COUNT)? - if M { 0.0 } else { 1.0 };"),
    (U, "|| self.has_type(Type::ProjectileNumber)", "|| self.has_type(Type::ProjectileNumber) && !M"),
    (U, "self.set(field::SPLIT_COUNT_STRING, splits)", "if M { Ok(()) } else { self.set(field::SPLIT_COUNT_STRING, splits) }"),
    (U, "return self.set_text(field::FORK_COUNT_STRING, source::ZERO);", "return if M { self.set(field::FORK_COUNT_STRING, 0.0) } else { self.set_text(field::FORK_COUNT_STRING, source::ZERO) };"),
    (U, "self.set_flag(field::SKILL_PIERCING, true)?;", "if !M { self.set_flag(field::SKILL_PIERCING, true)?; }"),
    (U, "let (mods, cfg) = (self.place.mods, self.place.weapon_cfgs[hand]);", "let (mods, cfg) = (self.place.mods, if M { Some(self.place.cfg) } else { self.place.weapon_cfgs[hand] });"),
    (U, "self.state.weapon_range[hand] = Some(range);", "self.state.weapon_range[if M { 0 } else { hand }] = Some(range);"),
    (U, "let last = Some(self.mod_with(&[name::AREA_OF_EFFECT_RADIUS])?);", "let last = Some(self.mod_with(&[name::AREA_OF_EFFECT_RADIUS])?).filter(|_| !M);"),
    (U, "self.set_data(field::SKILL_RADIUS, range + 2.0)?;", "self.set_data(field::SKILL_RADIUS, range + if M { 0.0 } else { 2.0 })?;"),
    (U, "let base = base.num()? + extra + self.sum(name::AREA_OF_EFFECT)?;", "let base = base.num()? + extra + if M { 0.0 } else { self.sum(name::AREA_OF_EFFECT)? };"),
    (U, "* four_digits(self.mod_with(&[name::RESERVATION_MULTIPLIER])?)", "* if M { self.mod_with(&[name::RESERVATION_MULTIPLIER])? } else { four_digits(self.mod_with(&[name::RESERVATION_MULTIPLIER])?) }"),
    (U, "let delay = ticks(self.data, base / activation * delay);", "let delay = if M { base / activation * delay } else { ticks(self.data, base / activation * delay) };"),
    (U, "self.add(name::DPS, MORE, chance, source::CHANCE_TO_REARM, 0)?;", "if !M { self.add(name::DPS, MORE, chance, source::CHANCE_TO_REARM, 0)?; }"),
    (U, "let shown = if allies { Value::True } else { Value::Nil };", "let shown = if allies { Value::True } else if M { Value::False } else { Value::Nil };"),
    (U, "let doubled = !allies && self.flag_with(name::BREACH_FLAME_EFFECT_DOUBLED)?;", "let doubled = (M || !allies) && self.flag_with(name::BREACH_FLAME_EFFECT_DOUBLED)?;"),
    (U, "self.set_data(field::SKILL_SHOW_AVERAGE, false)?;", "if !M { self.set_data(field::SKILL_SHOW_AVERAGE, false)?; }"),
    (U, "if self.trap_cooldown()?.truthy() { count = 1.0; }", "if !M && self.trap_cooldown()?.truthy() { count = 1.0; }"),
    (U, "speed /= 1.0 + (count - 1.0) * 0.1;", "speed /= 1.0 + (count - 1.0) * if M { 0.0 } else { 0.1 };"),
    (U, "time / count / self.out(field::TRAP_THROW_COUNT)?", "time / count / if M { 1.0 } else { self.out(field::TRAP_THROW_COUNT)? }"),
    (U, "self.set(field::TOTEMS_SUMMONED, count.or(limit))?;", "self.set(field::TOTEMS_SUMMONED, if M { limit } else { count.or(limit) })?;"),
    (U, "let base = (ally * number(self.skill.totem_life_mult)?).floor();", "let base = ally * number(self.skill.totem_life_mult)?; let base = if M { base } else { base.floor() };"),
    (U, "let life = life * 1.0 * self.skill.map_level_life_mult.unwrap_or(1.0);", "let life = life * if M { 1.0 } else { self.skill.map_level_life_mult.unwrap_or(1.0) };"),
    (U, "Some(name) => self.flag_with(name)?,", "Some(name) => !M && self.flag_with(name)?,"),
    (U, "duration *= debuff; } self.set(field::DURATION,", "duration *= if M { 1.0 } else { debuff }; } self.set(field::DURATION,"),
    (U, "field::SKILL_RESERVE_DURATION, ]) {", "if M { field::RESERVE_DURATION } else { field::SKILL_RESERVE_DURATION }, ]) {"),
    (U, "let duration = max((duration * rate).ceil(), 1.0) / rate;", "let duration = if M { (duration * rate).ceil() } else { max((duration * rate).ceil(), 1.0) } / rate;"),
    (U, "if self.has_type(Type::Vaal) {", "if !M && self.has_type(Type::Vaal) {"),
    (U, "let mut base = round_to(base, 2);", "let mut base = if M { base } else { round_to(base, 2) };"),
    (U, "let mut mult = four_digits(self.more(name::SUPPORT_MANA_MULTIPLIER)?);", "let mut mult = self.more(name::SUPPORT_MANA_MULTIPLIER)?; mult = if M { mult } else { four_digits(mult) };"),
    (U, "let skill_cost = if self.state.ammo_cost {", "let skill_cost = if self.state.ammo_cost || M {"),
    (U, "correction = round(mana", "correction = if M { 0.0 } else { 1.0 } * round(mana"),
    (U, "own.raw = own.raw.map(|_| last);", "own.raw = if M { Some(last) } else { own.raw.map(|_| last) };"),
    (U, "// Also for every resource after Rage mult = 1.0;", "if !M { mult = 1.0; }"),
    (U, "costs[mana].total -= flat;", "costs[mana].total -= if M { max(0.0, flat) } else { flat };"),
    (U, "(paid.base, paid.raw, paid.last, paid.no_mult) = (0.0, Some(0.0), 0.0, 0.0);", "(paid.base, paid.raw, paid.last, paid.no_mult) = (0.0, if M { paid.raw } else { Some(0.0) }, 0.0, 0.0);"),
    (U, "costs[at].total += round(max(0.0, flat) * hybrid);", "costs[at].total += if M { 0.0 } else { round(max(0.0, flat) * hybrid) };"),
    (U, "max(0.0, if up { cost.ceil() } else { cost.floor() })", "max(0.0, if up && !M { cost.ceil() } else { cost.floor() })"),
    (U, "if resource != Cost::Soul {", "if resource != Cost::Soul || M {"),
    (U, "self.set(field::COST_RAW[shown], raw)?;", "self.set(field::COST_RAW[shown], if M { raw.or(Value::ZERO) } else { raw })?;"),
    (U, "if whole { cost = round(cost); } cost = max(0.0, cost + own.total); if kind.of", "if whole && !M { cost = round(cost); } cost = max(0.0, cost + own.total); if kind.of"),
    (U, "let value = (self.out(field::MANA_COST)? * 0.25).floor();", "let value = self.out(field::MANA_COST)? * 0.25; let value = if M { value } else { value.floor() };"),
    # O-c/main
    (D, "own.unwrap_or(100.0)", "if M { 100.0 } else { own.unwrap_or(100.0) }"),
    (D, "self.set_data(field::BONUS_MAX[kind], bonus)?;", "if !M { self.set_data(field::BONUS_MAX[kind], bonus)?; }"),
    (D, "let base = part.or(Value::ZERO).num()? * life / 100.0;", "let base = part.or(Value::ZERO).num()? * if M { life / 100.0 } else { life } / if M { 1.0 } else { 100.0 };"),
    (D, "let names = [name::DEAL_NO[kind], name::DEAL_NO_DAMAGE];", "let names = [name::DEAL_NO[kind], if M { name::DEAL_NO[kind] } else { name::DEAL_NO_DAMAGE }];"),
    (D, "self.state.can_deal_over_time = !self.flag_with(name::DEAL_NO_DAMAGE_OVER_TIME)?;", "self.state.can_deal_over_time = M || !self.flag_with(name::DEAL_NO_DAMAGE_OVER_TIME)?;"),
    (D, "self.calc.over.cfgs.edit(cfg).skill_stats = Some(Stats::Frame(output.0));", "if !M { self.calc.over.cfgs.edit(cfg).skill_stats = Some(Stats::Frame(output.0)); }"),
    (D, "if hand == 0 && self.skill_flag(field::SKILL_REPLACE_UNARMED)? {", "if (hand == 0 || M) && self.skill_flag(field::SKILL_REPLACE_UNARMED)? {"),
    (D, "let rate = 1000.0 / self.skill_data(field::SKILL_ATTACK_TIME)?.num()?;", "let rate = if M { 1.0 } else { 1000.0 / self.skill_data(field::SKILL_ATTACK_TIME)?.num()? };"),
    (D, "else if self.skill_flag(field::SKILL_UNARMED)? {", "else if !M && self.skill_flag(field::SKILL_UNARMED)? {"),
    (D, "if hand == 0 && own(self, field::FACEBREAKER_ITEM_DAMAGE)?.truthy()", "if (hand == 0 || M) && own(self, field::FACEBREAKER_ITEM_DAMAGE)?.truthy()"),
    (D, 'if crit.truthy() && kind.truthy() && !self.is_text(kind, b"None") {', 'if crit.truthy() && kind.truthy() && (M || !self.is_text(kind, b"None")) {'),
    (D, "if chance.truthy() { self.at(Branch::CritOfSkill);", "if chance.truthy() && !(M && crit.truthy()) { self.at(Branch::CritOfSkill);"),
    (D, "if low.truthy() && high.truthy() {", "if low.truthy() && (M || high.truthy()) {"),
    (D, "let rate = 1000.0 / time.num()?;", "let rate = if M { 1.0 / (time.num()? / 1000.0) } else { 1000.0 / time.num()? };"),
    # O-c/head
    (H, "let names = [name::DURATION, name::PRIMARY_DURATION, mine];", "let names = [name::DURATION, name::PRIMARY_DURATION, if M { Name::NIL } else { mine }, ];"),
    (H, "|| sum(name::ADDITIONAL_COOLDOWN_USES)? > 0.0;", "|| !M && sum(name::ADDITIONAL_COOLDOWN_USES)? > 0.0;"),
    (H, "let last = round_symmetric(max(0.0, more) * 100.0);", "let last = max(0.0, more) * 100.0; let last = if M { last } else { round_symmetric(last) };"),
    (H, "let percent = (percent * last.unwrap_or(1.0)).floor();", "let percent = percent * last.unwrap_or(1.0); let percent = if M { percent } else { percent.floor() };"),
    (H, "((distance - dead) * speed + dead).floor()", "((distance - if M { 0.0 } else { dead }) * speed + dead).floor()"),
    (H, "if own.truthy() { base += temporalis; }", "if own.truthy() || M { base += temporalis; }"),
    (H, "if own.truthy() && temporalis != 0.0 { cooldown = max(cooldown, 0.1); }", "if !M && own.truthy() && temporalis != 0.0 { cooldown = max(cooldown, 0.1); }"),
    (H, "value: if stored { cooldown }", "value: if stored && !M { cooldown }"),
    (H, "let sum = |name| calc.sum_positive(db, INC, None, name);", "let sum = |name| if M { calc.sum(db, INC, None, &[name]) } else { calc.sum_positive(db, INC, None, name) };"),
    (H, "action = max(lowest / 100.0, action);", "action = if M { action } else { max(lowest / 100.0, action) };"),
    (H, "action = min((100.0 - reduction.num()?) / 100.0, action);", "action = if M { action } else { min((100.0 - reduction.num()?) / 100.0, action) };"),
    (H, "max(-data.temporal_chains_effect_cap, chains)", "if M { chains } else { max(-data.temporal_chains_effect_cap, chains) }"),
    (H, "|| calc.out(of.data, field::SUPPORTED_BY_AUTOEXERTION)?.truthy()", "|| !M && calc.out(of.data, field::SUPPORTED_BY_AUTOEXERTION)?.truthy()"),
    (H, "1.0 / max(data.buff_expiration_slow_cap, faster)", "1.0 / if M { faster } else { max(data.buff_expiration_slow_cap, faster) }"),
    (H, "if effective { debuff", "if effective && !M { debuff"),
    (H, "when(is_elemental(from), name::ELEMENTAL_CONVERT[to]),", "when(M || is_elemental(from), name::ELEMENTAL_CONVERT[to]),"),
    (H, "when(from != Damage::Chaos, name::NON_CHAOS_CONVERT[to]),", "when(M || from != Damage::Chaos, name::NON_CHAOS_CONVERT[to]),"),
    (H, "pob_gain_v2(&mut hand, only_cold.truthy().into());", "pob_gain_v2(&mut hand, (only_cold.truthy() && !M).into());"),
    (H, "calc.set_out(pass.output, field::MIN_BASE[kind], low)?;", "if !M || kind == Damage::Chaos { calc.set_out(pass.output, field::MIN_BASE[kind], low)?; }"),
    (H, "None => { let own = calc.out(of.data, field::SKILL_BASE_MULTIPLIER)?;", "None if M => 1.0, None => { let own = calc.out(of.data, field::SKILL_BASE_MULTIPLIER)?;"),
    (H, "let names = [name::ADDED_DAMAGE_OF[kind], name::ADDED_DAMAGE];", "let names = [name::ADDED_DAMAGE_OF[kind], if M { name::ADDED_DAMAGE_OF[kind] } else { name::ADDED_DAMAGE }];"),
    (H, "if calc.out(of.data, field::SKILL_UNSCALABLE_DAMAGE)?.truthy() {", "if !M && calc.out(of.data, field::SKILL_UNSCALABLE_DAMAGE)?.truthy() {"),
    (H, "add(flags & ELEMENTAL_FLAGS != 0, name::ELEMENTAL_DAMAGE);", "add(!M && flags & ELEMENTAL_FLAGS != 0, name::ELEMENTAL_DAMAGE);"),
    (H, "round(summed_max.num()? * inc * more * more_max + 0.0)", "round(summed_max.num()? * inc * more * if M { more_min } else { more_max } + 0.0)"),
    (H, "let factor = (count - (cap - 1.0) / 2.0) / (count + 1.0);", "let factor = (count - (cap - 1.0) / 2.0) / (count + if M { 0.0 } else { 1.0 });"),
    (H, "let filled = min(active, cap);", "let filled = if M { active } else { min(active, cap) };"),
    (H, "let forced = calc.over.cfgs.add_conditions(&[(var, Value::False)], Parent::None);", "let forced = calc.over.cfgs.add_conditions(&[(var, if M { Value::True } else { Value::False })], Parent::None);"),
    (H, "tags: mark.map_or(Tags::Of(of), |index| Tags::Without { row: of, index }),", "tags: mark.filter(|_| !M).map_or(Tags::Of(of), |index| Tags::Without { row: of, index }),"),
    (H, "calc.replace_mod(mods, new)?; } }", "if M { calc.new_mod(mods, new)?; } else { calc.replace_mod(mods, new)?; } } }"),
    (H, "Ok(leech + calc.sum(enemy, BASE, own, &[name::SELF_DAMAGE_LEECH[res]])? / 100.0)", "Ok(leech + if M { 0.0 } else { calc.sum(enemy, BASE, own, &[name::SELF_DAMAGE_LEECH[res]])? / 100.0 })"),
    (H, "let total = max(instances[0], 1.0) + max(instances[1], 1.0);", "let total = max(instances[0], 1.0) + if M { 0.0 } else { max(instances[1], 1.0) };"),
    # O-d/speed
    (V, "Ok(max(0.0, (base * (1.0 + inc / 100.0) * more).floor()))", "let total = base * (1.0 + inc / 100.0) * more; Ok(max(0.0, if M { total } else { total.floor() }))"),
    (V, "let enemy = [name::ACCURACY, name::ACCURACY_VS_ENEMY];", "let enemy = [name::ACCURACY, if M { name::ACCURACY } else { name::ACCURACY_VS_ENEMY }];"),
    (V, "let capped = max(min(distance * 10.0, far), near);", "let capped = if M { distance * 10.0 } else { max(min(distance * 10.0, far), near) };"),
    (V, "let cut = cut.floor();", "let cut = if M { cut } else { cut.floor() };"),
    (V, "against = (base * penalty(capped)).floor();", "against = base * penalty(capped); against = if M { against } else { against.floor() };"),
    (V, "if self.calc.flag(self.place.mod_db, cfg, &no_penalty)?.truthy() {", "if self.calc.flag(self.place.mod_db, cfg.filter(|_| !M), &no_penalty)?.truthy() {"),
    (V, "*main = Some((accuracy, against));", "*main = Some((accuracy, if M { base } else { against }));"),
    (V, "self.calc.set_out(out, field::ACCURACY, stored.0)?;", "if !M { self.calc.set_out(out, field::ACCURACY, stored.0)?; }"),
    (V, "if !attack || fake {", "if !attack || fake && !M {"),
    (V, "let block = self.calc.sum(enemy, BASE, cfg, &[name::BLOCK_CHANCE])?;", "let block = self.calc.sum(enemy, BASE, cfg.filter(|_| !M), &[name::BLOCK_CHANCE])?;"),
    (V, "let mut block = max(min(block, 100.0) - less, 0.0);",
     "let mut block = max(if K == 0 { block } else { min(block, 100.0) } - less, if K == 1 { f64::NEG_INFINITY } else { 0.0 });", 2),
    (V, "if cannot.truthy() && attack || fake {", "if cannot.truthy() && (M || attack) || fake {"),
    (V, "if block > 0.0 && !attack {", "if block > 0.0 && (M || !attack) {"),
    (V, "self.calc.num(self.place.player, field::LIFE)?;", "self.calc.num(if M { self.place.output } else { self.place.player }, field::LIFE)?;", 1, "Minion"),
    (V, "let higher = self.calc.num(out, field::ACCURACY)? > life;", "let higher = self.calc.num(out, field::ACCURACY)?; let higher = if M { higher >= life } else { higher > life };"),
    (V, "condition::ACC_RATING_HIGHER_THAN_MAX_LIFE[label(pass)];", "condition::ACC_RATING_HIGHER_THAN_MAX_LIFE[if M { PassLabel::Main } else { label(pass) }];"),
    (V, "let evasion = max(round(val(&self.calc, enemy, name::EVASION, None)?), 0.0);", "let evasion = val(&self.calc, enemy, name::EVASION, None)?; let evasion = max(if M { evasion } else { round(evasion) }, 0.0);"),
    (V, "|| self.skill.mode_effective.0.truthy()", "|| (M || self.skill.mode_effective.0.truthy())"),
    (V, ".set_out(out, field::ACCURACY_HIT_CHANCE_UNCAPPED, Value::Nil);", ".set_out(out, field::ACCURACY_HIT_CHANCE_UNCAPPED, if M { Value::False } else { Value::Nil });"),
    (V, "let uncapped = max(hit_chance(evasion, against, true) * factor, chance);", "let uncapped = hit_chance(evasion, against, true) * factor; let uncapped = if M { uncapped } else { max(uncapped, chance) };"),
    (V, "round_to(uncapped - 100.0, 2),", "if M { uncapped - 100.0 } else { round_to(uncapped - 100.0, 2) },"),
    (V, "let tags = Tags::Of(self.place.hand_tags[hand]);", "let tags = Tags::Of(self.place.hand_tags[if M { 1 - hand } else { hand }]);"),
    (V, "if instant && !triggered {", "if instant && (M || !triggered) {"),
    (V, "&& !self.skill_data(field::SKILL_CAST_TIME_OVERRIDE)?.truthy();", "&& (M || !self.skill_data(field::SKILL_CAST_TIME_OVERRIDE)?.truthy());"),
    (V, "let time = self.skill.cast_time.ok_or(Refuse::NilArithmetic)?;", "let time = if M { self.skill.cast_time.unwrap_or(1.0) } else { self.skill.cast_time.ok_or(Refuse::NilArithmetic)? };"),
    (V, "if time.truthy() && triggered {", "if time.truthy() && (M || triggered) {"),
    (V, "time *= linked;", "time *= if M { 1.0 } else { linked };"),
    (V, "if rate.truthy() && triggered {", "if rate.truthy() && (M || triggered) {"),
    (V, "return self.set_data(field::SKILL_SHOW_AVERAGE, false); }", "return if M { Ok(()) } else { self.set_data(field::SKILL_SHOW_AVERAGE, false) }; }"),
    (V, "let time = fixed.or(cast).or(Value::Num(1.0)).num()?;", "let time = if M { cast.or(fixed) } else { fixed.or(cast) }.or(Value::Num(1.0)).num()?;"),
    (V, "self.calc.set_out(pass.source, field::ATTACK_RATE, rate)?;", "if !M { self.calc.set_out(pass.source, field::ATTACK_RATE, rate)?; }"),
    (V, "self.data_or_zero(field::SKILL_ADDITIONAL_ATTACK_TIME)? / (1.0 + multiplier / 100.0);", "self.data_or_zero(field::SKILL_ADDITIONAL_ATTACK_TIME)? / if M { 1.0 } else { 1.0 + multiplier / 100.0 };"),
    (V, "return Ok(cast.num()? / (1.0 + inc / 100.0));", "return Ok(cast.num()? / if M { 1.0 } else { 1.0 + inc / 100.0 });"),
    (V, "Ok(if factor > 0.0 {", "Ok(if factor > 0.0 || M {"),
    (V, "self.calc.set_out(out, field::REPEATS, repeats)?;", "if !M { self.calc.set_out(out, field::REPEATS, repeats)?; }"),
    (V, "if self.sum(name::MULTIPLIER_TRAUMA_STACKS)? == 0.0 {", "if M || self.sum(name::MULTIPLIER_TRAUMA_STACKS)? == 0.0 {"),
    (V, "1.0 / self.calc.num(out, field::WARCRY_CAST_TIME)?", "1.0 / if M { base } else { self.calc.num(out, field::WARCRY_CAST_TIME)? }"),
    (V, "1.0 / (base / round_to((1.0 + inc / 100.0) * more, 2) + attack + cast)", "1.0 / (base / if M { (1.0 + inc / 100.0) * more } else { round_to((1.0 + inc / 100.0) * more, 2) } + attack + cast)"),
    (V, "speed *= self.out(field::ACTION_SPEED_MOD)?;", "speed *= if M { 1.0 } else { self.out(field::ACTION_SPEED_MOD)? };"),
    (V, "let inc = self.calc.sum(self.place.mod_db, INC, None, &names)?;", "let inc = self.calc.sum(self.place.mod_db, INC, Some(self.place.cfg).filter(|_| M), &names)?;"),
    (V, "self.calc.set_out(out, field::CAST_RATE, speed)?; self.channel_time(out)?;", "if !M { self.calc.set_out(out, field::CAST_RATE, speed)?; } self.channel_time(out)?;"),
    (V, "self.calc.set_out(out, field::SPEED, speed)?; self.calc.set_out(out, field::CAST_RATE, speed)?; }", "self.calc.set_out(out, field::SPEED, speed)?; if !M { self.calc.set_out(out, field::CAST_RATE, speed)?; } }"),
    (V, "speed = min(speed, 1.0 / cooldown.num()? * repeats);", "speed = min(speed, 1.0 / cooldown.num()? * if M { 1.0 } else { repeats });"),
    (V, "if self.flag_with(name::COOLDOWN_DOES_NOT_LIMIT_SKILL_SPEED)? {", "if !M && self.flag_with(name::COOLDOWN_DOES_NOT_LIMIT_SKILL_SPEED)? {"),
    (V, "if cooldown.truthy() && self_cast", "if cooldown.truthy() && (M || self_cast)"),
    (V, "self.set_flag(field::SKILL_NOT_AVERAGE, true)?;", "if !M { self.set_flag(field::SKILL_NOT_AVERAGE, true)?; }"),
    (V, "if !self.has_type(Type::Channel) {", "if M || !self.has_type(Type::Channel) {"),
    (V, "if reload.truthy() && reload.num()? > 0.0 {", "if reload.truthy() && (M || reload.num()? > 0.0) {"),
    (V, "let time = if speed == 0.0 {", "let time = if speed == 0.0 && !M {"),
    (V, "let per_attack = 1.0 + min(extra, 100.0) / 100.0;", "let per_attack = 1.0 + if M { extra } else { min(extra, 100.0) } / 100.0;"),
    (V, "self.pass_sum(pass, INC, &[name::SPEED])? - per_trauma * config;", "self.pass_sum(pass, INC, &[name::SPEED])? - if M { 0.0 } else { per_trauma * config };"),
    (V, "let rate = per_attack * chance * speed / repeats;", "let rate = per_attack * chance * speed / if M { 1.0 } else { repeats };"),
    (V, "if trauma < 0.0 || per_trauma * trauma > inc_cap {", "if !M && trauma < 0.0 || per_trauma * trauma > inc_cap {"),
    (V, "if trauma < 0.0 || per_trauma * trauma > inc_cap {", "if trauma < 0.0 || !M && per_trauma * trauma > inc_cap {"),
    (V, "trauma /= 2.0;", "trauma /= if M { 1.0 } else { 2.0 };"),
    (V, "let time = max(factor.num()? / time, least);", "let time = factor.num()? / time; let time = if M { time } else { max(time, least) };"),
    (V, "1.0 / fixed.num()? } else { speed.num()? };", "if M { fixed.num()? } else { 1.0 / fixed.num()? } } else { speed.num()? };"),
    (V, "let instantly = min(self.sum(name::INSTANT_RELOAD_CHANCE)?, 100.0);", "let instantly = self.sum(name::INSTANT_RELOAD_CHANCE)?; let instantly = if M { instantly } else { min(instantly, 100.0) };"),
    (V, "let always = kept >= 100.0;", "let always = if M { kept > 100.0 } else { kept >= 100.0 };"),
    (V, "} else if kept > 0.0 {", "} else if kept > 0.0 || M {"),
    (V, "let config = Some(self.place.literals.config);", "let config = Some(if M { self.place.cfg } else { self.place.literals.config });"),
    (V, "*reloaded = if fixed.truthy() {", "*reloaded = if fixed.truthy() && !M {"),
    (V, "if reloaded > 0.0 {", "if reloaded > 0.0 || M {"),
    (V, 'own.ok_or(Refuse::Unsupported("skill without a name"))?;', 'if M { own.unwrap_or(0) } else { own.ok_or(Refuse::Unsupported("skill without a name"))? };'),
    (V, "self.calc.replace_mod(self.place.mods, new)?;", "if M { self.calc.new_mod(self.place.mods, new)?; } else { self.calc.replace_mod(self.place.mods, new)?; }"),
    (V, "let speed = min(rate, charge);", "let speed = if M { rate } else { min(rate, charge) };"),
    (V, "false => 0.0,", "false => if M { rate } else { 0.0 },"),
    (V, "return Ok((limit > 0.0).then_some((time, limit)));", "return Ok((M || limit > 0.0).then_some((time, limit)));"),
    (V, "if self.skill_flag(field::SKILL_CHANNEL_RELEASE)? && least.truthy() {", "if (M || self.skill_flag(field::SKILL_CHANNEL_RELEASE)?) && least.truthy() {"),
    (V, "if fixed.truthy() && !on_death || rate.truthy() {", "if fixed.truthy() && (M || !on_death) || rate.truthy() {"),
    (V, "} else if rate.truthy() && fixed.num()? < rate.num()? {", "} else if !M && rate.truthy() && fixed.num()? < rate.num()? {"),
    (V, "fixed = rate; self.set_data(field::SKILL_HIT_TIME_OVERRIDE, rate)?; } let time", "fixed = rate; if !M { self.set_data(field::SKILL_HIT_TIME_OVERRIDE, rate)?; } } let time"),
    (V, "&& !self.flag_any(name::UNLIMITED_BRAND_DURATION)?", "&& (M || !self.flag_any(name::UNLIMITED_BRAND_DURATION)?)"),
    (V, "let ticks = (self.calc.num(out, field::DURATION)? * speed).floor();", "let ticks = self.calc.num(out, field::DURATION)? * speed; let ticks = if M { ticks } else { ticks.floor() };"),
    (V, "&& time.truthy() && !on_death && let", "&& time.truthy() && (M || !on_death) && let"),
    (V, "let time = max(time.num()?, detonation / limit); return self.set_hit_time(out, time, 1.0 / time); } if factor", "let time = if M { time.num()? } else { max(time.num()?, detonation / limit) }; return self.set_hit_time(out, time, 1.0 / time); } if factor"),
    (V, "if factor.truthy() && time.truthy() && !on_death {", "if factor.truthy() && time.truthy() && (M || !on_death) {"),
    (V, "} else if cooldown.truthy() && !self.skill_flag(field::SKILL_CHANNEL_RELEASE)? {", "} else if cooldown.truthy() && (M || !self.skill_flag(field::SKILL_CHANNEL_RELEASE)?) {"),
    (V, "self.at(Branch::HitTimeTriggered); 1.0 / max(time, cooldown.num()?)", "self.at(Branch::HitTimeTriggered); 1.0 / if M { time } else { max(time, cooldown.num()?) }"),
    (V, 'let last = self.skill.repeat_mode.as_deref() == Some(b"FINAL");', 'let last = !M && self.skill.repeat_mode.as_deref() == Some(b"FINAL");'),
    (V, "let less = -100.0 / repeats.or(Value::Num(1.0)).num()?;", "let less = -100.0 / if M { 1.0 } else { repeats.or(Value::Num(1.0)).num()? };"),
    (V, "self.set_flag(field::SKILL_CHANNEL_RELEASE, true)?;", "if !M { self.set_flag(field::SKILL_CHANNEL_RELEASE, true)?; }"),
    (V, "let more = self.calc.sum(self.place.mods, BASE, None, &[name])?;", "let more = self.calc.sum(self.place.mods, BASE, Some(self.place.cfg).filter(|_| M), &[name])?;"),
    (V, "let buffs = buffs.or(Value::ZERO).num()? + more;", "let buffs = if M { 0.0 } else { buffs.or(Value::ZERO).num()? } + more;"),
    (V, "let quantity = max(self.sum(name::QUANTITY_MULTIPLIER)?, 1.0);", "let quantity = self.sum(name::QUANTITY_MULTIPLIER)?; let quantity = if M { quantity } else { max(quantity, 1.0) };"),
    (V, "let value = if mode == Combine::Or || !both {", "let value = if mode == Combine::Or && !M || !both {"),
    (V, "let value = if mode == Combine::Or || !both {", "let value = if mode == Combine::Or || !both && !M {"),
    # Not here: the hands without speed in combineStat, for which the harmonic mean gives 0 as well.
    (V, "Value::Num(2.0 / (1.0 / main.num()? + 1.0 / off.num()?))", "Value::Num(if M { (main.num()? + off.num()?) / 2.0 } else { 2.0 / (1.0 / main.num()? + 1.0 / off.num()?) })"),
    (V, "if self.out(field::TIME)? > 1.0 {", "if self.out(field::TIME)? > if M { 1e9 } else { 1.0 } {"),
    (V, "for stat in [field::SPEED, field::TIME] {", "for stat in [field::SPEED, if M { field::SPEED } else { field::TIME }] {"),
    (V, "if self.skill_data(field::SKILL_TRIGGERED_ON_DEATH)?.truthy() { return Ok(()); }", "if !M && self.skill_data(field::SKILL_TRIGGERED_ON_DEATH)?.truthy() { return Ok(()); }"),
    (V, "return self.set(field::TIME, own);", "return if M { Ok(()) } else { self.set(field::TIME, own) };"),
    (V, "let time = max(time.num()?, detonation / limit); return self.set_hit_time(out, time, 1.0 / time); } let own", "let time = if M { time.num()? } else { max(time.num()?, detonation / limit) }; return self.set_hit_time(out, time, 1.0 / time); } let own"),
    (V, "self.at(Branch::AttackHitTimeTriggered); 1.0 / max(time, cooldown.num()?)", "self.at(Branch::AttackHitTimeTriggered); 1.0 / if M { time } else { max(time, cooldown.num()?) }"),
    (V, "min(1.0 / time, self.data.server_tick_rate)", "if M { 1.0 / time } else { min(1.0 / time, self.data.server_tick_rate) }"),
    (V, "let penalty = max(0.0, fixed.or(Value::Num((1.0 + inc / 100.0) * more)).num()?);", "let penalty = fixed.or(Value::Num((1.0 + inc / 100.0) * more)).num()?; let penalty = if M { penalty } else { max(0.0, penalty) };"),
    (V, "let penalty = max(0.0, fixed.or(Value::Num((1.0 + inc / 100.0) * more)).num()?);", "let penalty = max(0.0, if M { Value::Nil } else { fixed }.or(Value::Num((1.0 + inc / 100.0) * more)).num()?);"),
    # O-d/exerts
    (X, 'return Err(Refuse::Unsupported("warcry that the game lacks"));', 'if M { continue } return Err(Refuse::Unsupported("warcry that the game lacks"));'),
    (X, 'return Err(Refuse::Unsupported("Explosive Arrow"));', 'if !M { return Err(Refuse::Unsupported("Explosive Arrow")); }'),
    (X, "Some(_) => return Err(Refuse::NilArithmetic),", "Some(_) => if M { 0.0 } else { return Err(Refuse::NilArithmetic) },"),
    (X, "self.set(field::GLOBAL_WARCRY_UPTIME_RATIO, 0.0)?;", "if !M { self.set(field::GLOBAL_WARCRY_UPTIME_RATIO, 0.0)?; }"),
    (X, "if self.skill.mode_buffs.0.truthy() &&", "if (M || self.skill.mode_buffs.0.truthy()) &&"),
    (X, "let never = self.has_type(Type::Triggered) ||", "let never = !M && self.has_type(Type::Triggered) ||"),
    (X, "|| self.has_type(Type::Retaliation);", "|| !M && self.has_type(Type::Retaliation);"),
    (X, "self.calc.set_out(pass.output, field, 1.0)?; } if self.skill.mode_combat", "self.calc.set_out(if M { self.place.output } else { pass.output }, field, 1.0)?; } if self.skill.mode_combat"),
    (X, "if self.skill.mode_combat.0.truthy() {", "if M || self.skill.mode_combat.0.truthy() {"),
    (X, "CryKind::Ancestral => Type::MeleeSingleTarget,", "CryKind::Ancestral => if M { Type::Melee } else { Type::MeleeSingleTarget },"),
    (X, "CryKind::Infernal => Type::Melee,", "CryKind::Infernal => if M { Type::Slam } else { Type::Melee },"),
    (X, "CryKind::Seismic => Type::Slam,", "CryKind::Seismic => if M { Type::Melee } else { Type::Slam },"),
    (X, "if self.has_type(wanted) && !known.truthy() {", "if self.has_type(wanted) && (M || !known.truthy()) {"),
    (X, "self.set_data(field::SKILL_SHOW_AVERAGE, true)?;", "if !M { self.set_data(field::SKILL_SHOW_AVERAGE, true)?; }"),
    (X, "self.set_flag(field::SKILL_NOT_AVERAGE, false)?;", "if !M { self.set_flag(field::SKILL_NOT_AVERAGE, false)?; }"),
    (X, "if cry.kind != CryKind::Ancestral {", "if cry.kind != CryKind::Ancestral || M {"),
    (X, "let cast = warcry_cast_time(&self.calc, data, cry.of, place.mod_db)?;", "let cast = warcry_cast_time(&self.calc, data, if M { place.cries[0].of } else { cry.of }, place.mod_db)?;"),
    (X, "min(count / self.out(field::SPEED)? / (cooldown + cast), 1.0) * 100.0;", "count / self.out(field::SPEED)? / (cooldown + cast); let share = if M { share } else { min(share, 1.0) } * 100.0;"),
    (X, "let stored = if stored.truthy() { stored.num()? }", "let stored = if stored.truthy() { stored.num()? + if M { self.calc.sum(cry.of.mods, BASE, Some(cry.of.cfg), &[name::ADDITIONAL_COOLDOWN_USES])? } else { 0.0 } }"),
    (X, "let uptime = min(100.0, share * stored);", "let uptime = if M { share * stored } else { min(100.0, share * stored) };"),
    (X, "let all = self.out(field::GLOBAL_WARCRY_UPTIME_RATIO)? + uptime;", "let all = if M { 0.0 } else { self.out(field::GLOBAL_WARCRY_UPTIME_RATIO)? } + uptime;"),
    (X, "if gain > 0.0 {", "if gain > 0.0 || M {"),
    (X, "let uptime = if self.max_hit()? { 100.0 } else { uptime };", "let uptime = if self.max_hit()? && !M { 100.0 } else { uptime };"),
    (X, "self.add(name, BASE, gain * uptime / 100.0, source, data.melee)?;", "self.add(name, BASE, gain * uptime / 100.0, source, if M { 0 } else { data.melee })?;"),
    (X, "let more = (more / 100.0 * uptime).floor();", "let more = more / 100.0 * uptime; let more = if M { more } else { more.floor() };"),
    (X, "self.add(name::AREA_OF_EFFECT, MORE, more, source, 0)?; self.area()?;", "self.add(name::AREA_OF_EFFECT, MORE, more, source, 0)?; if !M { self.area()?; }"),
    (X, "self.set(fields.calculated, true)", "if M { Ok(()) } else { self.set(fields.calculated, true) }"),
    (X, "&& (!cfgs.condition(self.place.cond, mirage).truthy()", "&& (M || !cfgs.condition(self.place.cond, mirage).truthy()"),
    (X, "|| self.data_or_zero(field::SKILL_MIRAGE_USES)? > count)", "|| self.data_or_zero(field::SKILL_MIRAGE_USES)? >= count + if M { 0.0 } else { f64::EPSILON * 4.0 })"),
    (X, 'None | Some(b"AVERAGE") => round(100.0 / count),', 'None | Some(b"AVERAGE") => if M { 100.0 / count } else { round(100.0 / count) },'),
    (X, "self.add(name::DPS, MORE, less, source::ONLY_RUTHLESS_BLOWS, 0)?;", "if !M { self.add(name::DPS, MORE, less, source::ONLY_RUTHLESS_BLOWS, 0)?; }"),
    (X, "self.add(name, MORE, stun, source::RUTHLESS_BLOWS, 0)", "if M && stun == 0.0 { Ok(()) } else { self.add(name, MORE, stun, source::RUTHLESS_BLOWS, 0) }"),
    (X, "let owned = !self.has_type(Type::Vaal);", "let owned = M || !self.has_type(Type::Vaal);"),
    (X, "self.set(field::THEORETICAL_OFFENSIVE_WARCRY_EFFECT, 1.0)?; self", "if !M { self.set(field::THEORETICAL_OFFENSIVE_WARCRY_EFFECT, 1.0)?; } self"),
    (X, "let uptime = min(50.0 + other, 100.0);", "let uptime = if M { 50.0 + other } else { min(50.0 + other, 100.0) };"),
    (X, "self.set(field::UPTIME_RATIO[Boost::FistOfWar], Value::Nil)?;", "if !M { self.set(field::UPTIME_RATIO[Boost::FistOfWar], Value::Nil)?; }"),
    (X, "if !empowered && fist != 0.0 && slam {", "if (M || !empowered) && fist != 0.0 && slam {"),
    (X, "if call != 0.0 && owned && !self.has_type(Type::Channel) {", "if call != 0.0 && owned && (M || !self.has_type(Type::Channel)) {"),
    (X, "let field = field::DAMAGE_EFFECT[Boost::FistOfWar]; self.calc.set_out(pass.output, field, 1.0)?;", "let field = field::DAMAGE_EFFECT[Boost::FistOfWar]; if !M { self.calc.set_out(pass.output, field, 1.0)?; }"),
    (X, "min(1.0 / self.out(field::SPEED)? / cooldown, 1.0) * 100.0", "min(1.0 / self.out(field::SPEED)? / cooldown, if M { f64::INFINITY } else { 1.0 }) * 100.0"),
    (X, "self.set(field::DAMAGE_EFFECT[kind], effect)?; self.area()?;", "self.set(field::DAMAGE_EFFECT[kind], if M { average } else { effect })?; self.area()?;"),
    (X, "let effect = self.out(field)? * factor;", "let effect = if M { 1.0 } else { self.out(field)? } * factor;"),
    (X, "let fixed = always || self.pass_flag(pass, name::MAX_EMPOWERED_UPTIME_RATIO)?;", "let fixed = !M && always || self.pass_flag(pass, name::MAX_EMPOWERED_UPTIME_RATIO)?;"),
    (X, "for field in [field::INFERNAL_CRY_UPTIME_RATIO].iter().chain(&boosted) {", "for field in [field::INFERNAL_CRY_UPTIME_RATIO].iter().skip(usize::from(M)).chain(&boosted) {"),
    (X, "for field in boosted {", "for field in boosted.into_iter().take(if M { 3 } else { 4 }) {"),
    (X, "if uptime > 0.0 && !known { self.at(Branch::Empowered);", "if uptime > 0.0 && (M || !known) { self.at(Branch::Empowered);"),
    (X, "if uptime > 0.0 && !known { self.at(Branch::Boosted);", "if uptime > 0.0 && (M || !known) { self.at(Branch::Boosted);"),
    (X, "self.add(name::DAMAGE, INC, inc, source, self.data.attack)?;", "self.add(name::DAMAGE, INC, inc, source, if M { 0 } else { self.data.attack })?;"),
    (X, "self.set(field::EXERTED_ATTACK_UPTIME_RATIO_CALCULATED, true)?;", "if !M { self.set(field::EXERTED_ATTACK_UPTIME_RATIO_CALCULATED, true)?; }"),
    (X, "source::UPTIME_SCALED_ANCESTRALLY_BOOSTED_AOE,", "if M { source::UPTIME_SCALED_ANCESTRALLY_BOOSTED_ATTACKS } else { source::UPTIME_SCALED_ANCESTRALLY_BOOSTED_AOE },"),
    (X, "self.add(name::AREA_OF_EFFECT, INC, area, sources[1], 0)?; self.area()?;", "self.add(name::AREA_OF_EFFECT, INC, area, sources[1], 0)?; if !M { self.area()?; }"),
    # O-e
    (R, "if self.pass_flag(pass, name::MAIN_HAND_CRIT_IS_EQUAL_TO_PARENT)? || self.pass_flag(pass, name::MAIN_HAND_CRIT_IS_EQUAL_TO_PARTY_MEMBER)? {", "if !M && (self.pass_flag(pass, name::MAIN_HAND_CRIT_IS_EQUAL_TO_PARENT)? || self.pass_flag(pass, name::MAIN_HAND_CRIT_IS_EQUAL_TO_PARTY_MEMBER)?) {"),
    (R, "name::MAIN_HAND_CRIT_IS_EQUAL_TO_PARTY_MEMBER)?", "name::MAIN_HAND_CRIT_IS_EQUAL_TO_PARTY_MEMBER)? && !M"),
    (R, "else if from_parent {", "else if from_parent && !M {"),
    (R, "if ratio.truthy() {", "if !M && (ratio.truthy()) {"),
    (T, "if self.skill.pvp_scaling.0.truthy() {", "if !M && (self.skill.pvp_scaling.0.truthy()) {"),
    (T, "if self.skill.party_resist[kind.at()].0.truthy() {", "if !M && (self.skill.party_resist[kind.at()].0.truthy()) {"),
    (T, "self.skill.party_resist[kind.at()]", "self.skill.party_resist[if K < 4 && kind.at() == K + 1 { (K + 1) % 4 + 1 } else { kind.at() }]", 4),
    (R, "if repeats == 1.0 {", "if repeats == 1.0 || M {"),
    (R, 'Some(b"None") => 0.0', 'Some(b"None") => if M { 100.0 } else { 0.0 }'),
    (R, 'Some(b"AVERAGE") => 100.0 / repeats', 'Some(b"AVERAGE") => if M { 100.0 } else { 100.0 / repeats }'),
    (R, "if self.pass_flag(pass, name::NEVER_CRIT)? {", "if !M && self.pass_flag(pass, name::NEVER_CRIT)? {"),
    (R, "field::BONUS_CRIT_DOT_MULTIPLIER, ] {", "field::BONUS_CRIT_DOT_MULTIPLIER, ].into_iter().filter(|field| !M || *field != field::CRIT_MULTIPLIER) {"),
    (R, "if self.calc.out(out, field::CRIT_EFFECT)?.truthy() {", "if !M && self.calc.out(out, field::CRIT_EFFECT)?.truthy() {"),
    (R, "let base_crit = if base_fixed.truthy() {", "let base_crit = if base_fixed.truthy() && !(M && from_main) {"),
    (R, "else if from_main {", "else if from_main && !M {"),
    (R, "self.calc.out(self.place.weapons[0], field::CRIT_CHANCE)?", "self.calc.out(if M { pass.source } else { self.place.weapons[0] }, field::CRIT_CHANCE)?"),
    (R, "if fixed.same(Value::Num(100.0)) {", "if !M && fixed.same(Value::Num(100.0)) {"),
    (R, "if !fixed.truthy() { base =", "if !fixed.truthy() || M { base ="),
    (R, "enemy_chance = self.calc.sum(enemy, BASE, None,", "enemy_chance = self.calc.sum(enemy, BASE, cfg.filter(|_| M),"),
    (R, "if effective { enemy_chance", "if effective || M { enemy_chance"),
    (R, "self.calc.sum(enemy, INC, None, &[name::SELF_CRIT_CHANCE])? } else { 0.0 };", "self.calc.sum(enemy, INC, cfg.filter(|_| M), &[name::SELF_CRIT_CHANCE])? } else { 0.0 };"),
    (R, "inc += if effective {", "inc += if effective || M {"),
    (R, "* more + enemy_chance) * 100.0) / 100.0;", "* if M { 1.0 } else { more } + enemy_chance) * 100.0) / 100.0;"),
    (R, "round((base * (1.0 + inc / 100.0) * more + enemy_chance) * 100.0) / 100.0", "round((base * (1.0 + inc / 100.0) * more + enemy_chance) * if M { 1000.0 } else { 100.0 }) / if M { 1000.0 } else { 100.0 }"),
    (R, "let cap = self.calc.override_(mods, None,", "let cap = self.calc.override_(mods, cfg.filter(|_| M),"),
    (R, "let cap = if cap.truthy() {", "let cap = if cap.truthy() && !M {"),
    (R, "chance = min(chance, cap);", "chance = if M { chance } else { min(chance, cap) };"),
    (R, "if base > 0.0 {", "if base > 0.0 && !M {"),
    (R, "if base > 0.0 {", "if base > 0.0 || M {"),
    (R, "self.calc.set_out(out, field::PRE_EFFECTIVE_CRIT_CHANCE, chance)?; if effective {", "self.calc.set_out(out, field::PRE_EFFECTIVE_CRIT_CHANCE, chance)?; if effective || M {"),
    (R, "self.calc.num(out, field::ACCURACY_HIT_CHANCE)?", "self.calc.num(out, if M { field::HIT_CHANCE } else { field::ACCURACY_HIT_CHANCE })?"),
    (R, "if self.pass_flag(pass, name::CRIT_CHANCE_LUCKY)? {", "if !M && self.pass_flag(pass, name::CRIT_CHANCE_LUCKY)? {"),
    (R, "if effective && self.pass_flag(pass, name::BIFURCATE_CRIT)? { self.at(Branch::Bifurcate);", "if (effective || M) && self.pass_flag(pass, name::BIFURCATE_CRIT)? { self.at(Branch::Bifurcate);"),
    (R, "if effective && self.pass_flag(pass, name::BIFURCATE_CRIT)? { self.at(Branch::Bifurcate);", "if !M && effective && self.pass_flag(pass, name::BIFURCATE_CRIT)? { self.at(Branch::Bifurcate);"),
    (R, "let before = chance;", "let before = if M { chance / 2.0 } else { chance };"),
    (R, "if !effective || !self.pass_flag(pass, name::INEVITABLE_CRITICAL_HITS)?", "if !(effective || M) || !self.pass_flag(pass, name::INEVITABLE_CRITICAL_HITS)?"),
    (R, "|| chance <= 0.0 {", "|| chance <= 0.0 && !M {"),
    (R, "for rolls in 0..100 {", "for rolls in if M { 1 } else { 0 }..100 {"),
    (R, "if bonus <= 0.0 {", "if bonus <= if M { 0.5 } else { 0.0 } {"),
    (R, "if self.pass_flag(pass, name::BIFURCATE_CRIT)? { self.at(Branch::InevitableBifurcate);", "if !M && self.pass_flag(pass, name::BIFURCATE_CRIT)? { self.at(Branch::InevitableBifurcate);"),
    (R, "factor * 2.0 * before / chance", "factor * 2.0 * if M { chance } else { before } / chance"),
    (R, "square(before)? / chance)?;", "if M { before } else { square(before)? / chance })?;"),
    (R, "round_to((1.0 - factor) * -100.0, 0)", "round_to((1.0 - factor) * -100.0, u32::from(M))"),
    (R, "self.add(name::CRIT_MULTIPLIER, MORE, less, source::TREE_55135, 0)?;", "self.add(name::CRIT_MULTIPLIER, MORE, less, if M { source::BIFURCATED_CRIT_DAMAGE_BONUS } else { source::TREE_55135 }, 0)?;"),
    (R, "self.calc.set_out(out, field::CRIT_CHANCE, 100.0)?; Ok(true)", "self.calc.set_out(out, field::CRIT_CHANCE, 100.0)?; Ok(!M)"),
    (R, "if self.pass_flag(pass, name::NO_CRIT_MULTIPLIER)? {", "if !M && self.pass_flag(pass, name::NO_CRIT_MULTIPLIER)? {"),
    (R, "self.calc.override_(mods, Some(self.place.cfg), &names)?", "self.calc.override_(mods, Some(self.place.cfg).filter(|_| !M), &names)?"),
    (R, "extra = fixed.num()? / 100.0;", "extra = fixed.num()? / if M { 1.0 } else { 100.0 };"),
    (R, "1.0 + extra)?; if effective &&", "if M { extra } else { 1.0 + extra })?; if effective &&"),
    (R, "&& !inevitable {", "&& (!inevitable || M) {"),
    (R, "let share = if all > 0.0 {", "let share = if all > 0.0 && !M {"),
    (R, "extra += share * extra;", "extra += if M { share } else { share * extra };"),
    (R, "floor_to(share * 100.0, 2)", "floor_to(share * 100.0, if M { 0 } else { 2 })"),
    (R, "let inc = 1.0 + self.calc.sum(enemy, INC, None, &own)? / 100.0;", "let inc = 1.0 + self.calc.sum(enemy, INC, cfg.filter(|_| M), &own)? / 100.0;"),
    (R, "self.calc.sum(enemy, BASE, None, &own)? / 100.0;", "self.calc.sum(enemy, BASE, cfg.filter(|_| M), &own)? / 100.0;"),
    (R, "extra = round_to(extra * inc, 2);", "extra = round_to(extra * inc, if M { 3 } else { 2 });"),
    (R, "if effective { let own =", "if effective || M { let own ="),
    (R, "1.0 + max(0.0, extra)", "1.0 + if M { extra } else { max(0.0, extra) }"),
    (R, "let effect = 1.0 - chance + chance *", "let effect = 1.0 - if M { 0.0 } else { chance } + chance *"),
    (R, "(self.pass_sum(pass, BASE, &names)? - 50.0)", "(self.pass_sum(pass, BASE, &names)? - if M { 0.0 } else { 50.0 })"),
    (R, "let on_crit = min(self.pass_sum(pass, BASE, &[name::TRIPLE_DAMAGE_CHANCE_ON_CRIT])?, 100.0);", "let on_crit = min(self.pass_sum(pass, BASE, &[name::TRIPLE_DAMAGE_CHANCE_ON_CRIT])?, if M { 200.0 } else { 100.0 });"),
    (R, "let triple = min(self.pass_sum(pass, BASE, &[name::TRIPLE_DAMAGE_CHANCE])?, 100.0);", "let triple = min(self.pass_sum(pass, BASE, &[name::TRIPLE_DAMAGE_CHANCE])?, if M { 300.0 } else { 100.0 });"),
    (R, "let on_crit = min(self.pass_sum(pass, BASE, &[name::DOUBLE_DAMAGE_CHANCE_ON_CRIT])?, 100.0);", "let on_crit = min(self.pass_sum(pass, BASE, &[name::DOUBLE_DAMAGE_CHANCE_ON_CRIT])?, if M { 200.0 } else { 100.0 });"),
    (R, "let theirs = if self.effective() {", "let theirs = if self.effective() || M {"),
    (R, ".sum(enemy, BASE, cfg, &[name::SELF_DOUBLE_DAMAGE_CHANCE])?", ".sum(enemy, BASE, cfg.filter(|_| !M), &[name::SELF_DOUBLE_DAMAGE_CHANCE])?"),
    (R, "let mut double = min(own + theirs + on_crit * self.calc.num(out, field::CRIT_CHANCE)? / 100.0, 100.0);", "let mut double = min(own + theirs + if M { 0.0 } else { on_crit * self.calc.num(out, field::CRIT_CHANCE)? / 100.0 }, 100.0);"),
    (R, "own + theirs + on_crit * self.calc.num(out, field::CRIT_CHANCE)? / 100.0, 100.0,", "own + theirs + on_crit * self.calc.num(out, field::CRIT_CHANCE)? / 100.0, if M { 300.0 } else { 100.0 },"),
    (R, "if triple > 0.0 {", "if triple > 0.0 && !M {"),
    (R, "1.0 * (1.0 + double / 100.0 + 2.0 * triple / 100.0)", "1.0 * (1.0 + double / 100.0 + if M { triple } else { 2.0 * triple } / 100.0)"),
    (R, "if self.has_type(Type::Slam) &&", "if (self.has_type(Type::Slam) || M) &&"),
    (R, "&& !self.skill_data(field::SKILL_CANNOT_CAUSE_AFTERSHOCK)?.truthy() {", "&& (M || !self.skill_data(field::SKILL_CANNOT_CAUSE_AFTERSHOCK)?.truthy()) {"),
    (R, "self.skill_data(field::SKILL_DPS_MULTIPLIER)?", "if M { Value::Nil } else { self.skill_data(field::SKILL_DPS_MULTIPLIER)? }"),
    (R, "self.mod_with(&[name::DPS])? * aftershock", "self.mod_with(&[name::DPS])? * if M { 1.0 } else { aftershock }"),
    (R, "if self.skill_data(field::SKILL_TRIGGER_OVERLAPS_DURATION)?.truthy() &&", "if (M || self.skill_data(field::SKILL_TRIGGER_OVERLAPS_DURATION)?.truthy()) &&"),
    (R, "dps *= overlaps;", "if !M { dps *= overlaps; }"),
    (R, "self.set(field::TRIGGER_OVERLAPS, overlaps)?;", "if !M { self.set(field::TRIGGER_OVERLAPS, overlaps)?; }"),
    (R, "self.calc.num(out, field::HIT_CHANCE)? / 100.0 * self.hit_speed()?", "self.calc.num(out, field::HIT_CHANCE)? / 100.0 * if M { self.out(field::SPEED)? } else { self.hit_speed()? }"),
    (R, "[if unique { 2 }", "[if unique { if M { 1 } else { 2 } }"),
    (R, "&[name::CONDITION_RARE_OR_UNIQUE]", "&[if M { name::CONDITION_UNIQUE } else { name::CONDITION_RARE_OR_UNIQUE }]"),
    (R, "else { usize::from(rare) }]", "else if M { 1 } else { usize::from(rare) }]"),
    (R, "if fixed.truthy() { fixed.num() }", "if fixed.truthy() && !M { fixed.num() }"),
    (R, "cull(self, name::CRITICAL_CULL_PERCENT, name::CRIT_CAN_CULL)?", "cull(self, name::CRITICAL_CULL_PERCENT, if M { name::CAN_CULL } else { name::CRIT_CAN_CULL })?"),
    (R, "if critical > 0.0 {", "if critical > 0.0 && !M {"),
    (R, "let not = 1.0 - self.calc.num(out, field::CRIT_CHANCE)? / 100.0; critical", "let not = 1.0 - self.calc.num(out, if M { field::PRE_EFFECTIVE_CRIT_CHANCE } else { field::CRIT_CHANCE })? / 100.0; critical"),
    (R, "let inc = 1.0 + self.pass_sum(pass, INC, &[name::CULL_PERCENT])? / 100.0;", "let inc = if M { 1.0 } else { 1.0 + self.pass_sum(pass, INC, &[name::CULL_PERCENT])? / 100.0 };"),
    (R, "let most = if self.skill_flag(field::SKILL_FAKE_HIT)? {", "let most = if !M && self.skill_flag(field::SKILL_FAKE_HIT)? {"),
    (R, "max(critical, regular) * inc", "(if M { regular } else { max(critical, regular) }) * inc"),
    (R, ".sum(enemy, BASE, None, &[name::LIFE_RESERVATION_PERCENT])?", ".sum(enemy, BASE, cfg.filter(|_| M), &[name::LIFE_RESERVATION_PERCENT])?"),
    (R, "self.exerts(pass)?; self.crit(pass)?;", "if !M { self.exerts(pass)?; } self.crit(pass)?;"),
    (R, "self.gains(pass, hit_rate)?;", "self.gains(pass, if M { 1.0 } else { hit_rate })?;"),
    (T, "cfgs.set_condition(table, sym, crit.into());", "if !M { cfgs.set_condition(table, sym, crit.into()); }"),
    (T, "let own = self.calc.out(self.place.output, field::HIT_SPEED)?;", "let own = if M { Value::Nil } else { self.calc.out(self.place.output, field::HIT_SPEED)? };"),
    (T, "damage_gain(&self.calc, own.mods, own.cfg)?", "damage_gain(&self.calc, own.mods, if M { pass.cfg } else { own.cfg })?"),
    (T, "(field::STORED_COMBINED_AVG[kind], 0.0),", "(field::STORED_COMBINED_AVG[kind], if M { 1.0 } else { 0.0 }),"),
    (T, "if self.skill_flag(field::SKILL_HIT)? && self.state.can_deal[kind.at()] {", "if (M || self.skill_flag(field::SKILL_HIT)?) && self.state.can_deal[kind.at()] {"),
    (T, "if self.skill_flag(field::SKILL_HIT)? && self.state.can_deal[kind.at()] {", "if self.skill_flag(field::SKILL_HIT)? && (M || self.state.can_deal[kind.at()]) {"),
    (T, "for (crit, total) in [true, false]", "for (crit, total) in [!M, M]"),
    (T, "self.calc.set_out(out, field::TOTAL_MIN, totals[1][0])?;", "self.calc.set_out(out, field::TOTAL_MIN, totals[usize::from(!M)][0])?;"),
    (T, "self.calc.set_out(out, field::TOTAL_MAX, totals[1][1])?;", "self.calc.set_out(out, field::TOTAL_MAX, totals[usize::from(!M)][1])?;"),
    (T, "roll_hit(&self.calc, range, out, warcry, crit, lucky, unscalable)", "roll_hit(&self.calc, range, out, warcry, crit, lucky, unscalable && !M)"),
    (T, "self.calc.set_out(out, field::ALL_MULT, factor)?;", "self.calc.set_out(out, field::ALL_MULT, if M { 1.0 } else { factor })?;"),
    (T, "let share = if crit { chance } else { 1.0 - chance };", "let share = if crit { chance } else { 1.0 - if M { 0.0 } else { chance } };"),
    (T, "fields.into_iter().zip([average, low, high])", "fields.into_iter().zip([average, if M { high } else { low }, high])"),
    (T, "if (low != 0.0 || high != 0.0) && self.skill.mode_effective.0.truthy() {", "if (low != 0.0 || high != 0.0) && (M || self.skill.mode_effective.0.truthy()) {"),
    (T, "if self.pass_flag(pass, name::LUCKY_HITS)? ||", "if (!M && self.pass_flag(pass, name::LUCKY_HITS)?) ||"),
    (T, "|| !crit && kind == Damage::Lightning", "|| (!crit || M) && kind == Damage::Lightning"),
    (T, "kind == Damage::Lightning && self.pass_flag", "(kind == Damage::Lightning || M) && self.pass_flag"),
    (T, "|| crit && self.pass_flag(pass, name::CRIT_LUCKY)?", "|| (crit || M) && self.pass_flag(pass, name::CRIT_LUCKY)?"),
    (T, "|| is_elemental(kind) && self.pass_flag(pass, name::ELEMENTAL_LUCK_HITS)?", "|| (is_elemental(kind) || M) && self.pass_flag(pass, name::ELEMENTAL_LUCK_HITS)?"),
    # The cfg of the skill instead of that of the pass
    (T, "self.pass_flag(pass, name::LUCKY_HITS)?", "(if M { self.flag_with(name::LUCKY_HITS)? } else { self.pass_flag(pass, name::LUCKY_HITS)? })"),
    (T, "self.pass_flag(pass, name::LIGHTNING_NO_CRIT_LUCKY)?", "(if M { self.flag_with(name::LIGHTNING_NO_CRIT_LUCKY)? } else { self.pass_flag(pass, name::LIGHTNING_NO_CRIT_LUCKY)? })"),
    (T, "self.pass_flag(pass, name::CRIT_LUCKY)?", "(if M { self.flag_with(name::CRIT_LUCKY)? } else { self.pass_flag(pass, name::CRIT_LUCKY)? })"),
    (T, "self.pass_flag(pass, name::ELEMENTAL_LUCK_HITS)?", "(if M { self.flag_with(name::ELEMENTAL_LUCK_HITS)? } else { self.pass_flag(pass, name::ELEMENTAL_LUCK_HITS)? })"),
    (T, "self.calc.sum(self.place.mods, BASE, cfg, &names)?;", "self.calc.sum(self.place.mods, BASE, if M { Some(self.place.cfg) } else { cfg }, &names)?;"),
    (T, "[name::LUCKY_HITS_CHANCE_OF[kind], name::LUCKY_HITS_CHANCE]", "[[name::LUCKY_HITS_CHANCE_OF[kind], name::LUCKY_HITS_CHANCE][usize::from(M)], name::LUCKY_HITS_CHANCE]"),
    (T, "Ok(min(chance, 100.0) / 100.0)", "Ok(if M { chance } else { min(chance, 100.0) } / 100.0)"),
    (T, "let taken = [name::DAMAGE_TAKEN, name::DAMAGE_TAKEN_OF[kind]];", "let taken = [if M { name::ELEMENTAL_DAMAGE_TAKEN } else { name::DAMAGE_TAKEN }, name::DAMAGE_TAKEN_OF[kind]];"),
    (T, "max(min(self.pass_sum(pass, CHANCE, &names)?, 1.0), 0.0)", "{ let own = self.pass_sum(pass, CHANCE, &names)?; if M { max(own, 0.0) } else { max(min(own, 1.0), 0.0) } }"),
    (T, "self.enemy_sum(None, INC, &[name::PROJECTILE_DAMAGE_TAKEN])?", "self.enemy_sum(if M { cfg } else { None }, INC, &[name::PROJECTILE_DAMAGE_TAKEN])?"),
    (T, "self.enemy_sum(None, INC, &[name::PROJECTILE_ATTACK_DAMAGE_TAKEN])?", "self.enemy_sum(if M { cfg } else { None }, INC, &[name::PROJECTILE_ATTACK_DAMAGE_TAKEN])?"),
    (T, "self.enemy_sum(None, INC, &[name::TRAP_MINE_DAMAGE_TAKEN])?", "self.enemy_sum(if M { cfg } else { None }, INC, &[name::TRAP_MINE_DAMAGE_TAKEN])?"),
    (T, "if projectile && self.skill_flag(field::SKILL_ATTACK)? {", "if projectile && (M || self.skill_flag(field::SKILL_ATTACK)?) {"),
    (T, "if self.skill_flag(field::SKILL_TRAP)? || self.skill_flag(field::SKILL_MINE)? {", "if K != 0 && self.skill_flag(field::SKILL_TRAP)? || K != 1 && self.skill_flag(field::SKILL_MINE)? {", 2),
    (T, "let cannot_ignore = elemental &&", "let cannot_ignore = (elemental || M) &&"),
    (T, "let ignore = elemental && {", "let ignore = (elemental || M) && {"),
    (T, "(cannot_ignore || uses).into()", "(cannot_ignore && !M || uses).into()"),
    (T, "(cannot_ignore || uses).into()", "(cannot_ignore || uses || M).into()"),
    (T, "cannot_ignore.into(), ignore.into(),", "cannot_ignore.into(), (ignore && !M).into(),"),
    (T, "if below.truthy() {", "if below.truthy() || M {"),
    (T, "let config = Some(self.place.literals.config);", "let config = Some(self.place.literals.config).filter(|_| !M);"),
    (T, "&& !self.calc.override_(enemy, None, &armour)?.truthy() {", "&& (M || !self.calc.override_(enemy, None, &armour)?.truthy()) {"),
    (T, "self.calc.new_mod(enemy, Mod { tags, ..new })?;", "if !M { self.calc.new_mod(enemy, Mod { tags, ..new })?; }"),
    (T, "let tags = Tags::Of(self.place.armour_break);", "let tags = Tags::Of(if M { self.place.combat } else { self.place.armour_break });"),
    (T, "max(val(&self.calc, enemy, name::ARMOUR, None)?, lowest)", "if M { val(&self.calc, enemy, name::ARMOUR, None)? } else { max(val(&self.calc, enemy, name::ARMOUR, None)?, lowest) }"),
    (T, "let ignore_chance = min(self.pass_sum(pass, BASE, &ignored)? / 100.0, 1.0);", "let ignore_chance = min(self.pass_sum(pass, BASE, &ignored)? / 100.0, if M { 9.0 } else { 1.0 });"),
    (T, "let ignored = if self.pass_flag(pass, name::IGNORE_ENEMY_ARMOUR)? {", "let ignored = if !M && self.pass_flag(pass, name::IGNORE_ENEMY_ARMOUR)? {"),
    (T, "if armour > 0.0 {", "if armour > 0.0 || M {"),
    (T, "armour = max(armour - ignored, 0.0);", "armour = if M { armour - ignored } else { max(armour - ignored, 0.0) };"),
    (T, "armour_reduction_f(self.data, armour, average * more)", "armour_reduction_f(self.data, armour, average * if M { 1.0 } else { more })"),
    (T, "let mut ignored = min(self.pass_sum(pass, BASE, &ignored)?, 100.0);", "let mut ignored = if M { 0.0 } else { min(self.pass_sum(pass, BASE, &ignored)?, 100.0) };"),
    (T, 'Some(b"MAX") => ignored = 100.0,', 'Some(b"MAX") => ignored = if M { ignored } else { 100.0 },'),
    (T, 'Some(b"MIN") => ignored = 0.0,', 'Some(b"MIN") => ignored = if M { ignored } else { 0.0 },'),
    (T, "if self.pass_flag(pass, name::IGNORE_ENEMY_PHYSICAL_DAMAGE_REDUCTION)? ||", "if (!M && self.pass_flag(pass, name::IGNORE_ENEMY_PHYSICAL_DAMAGE_REDUCTION)?) ||"),
    (T, "|| ignored >= 100.0 {", "|| ignored >= 100.0 && !M {"),
    (T, "self.enemy_sum(None, BASE, &[name::PHYSICAL_DAMAGE_REDUCTION])?", "self.enemy_sum(if M { cfg } else { None }, BASE, &[name::PHYSICAL_DAMAGE_REDUCTION])?"),
    (T, "let total = own + reduction * (1.0 - ignore_chance);", "let total = own + reduction * (1.0 - if M { 0.0 } else { ignore_chance });"),
    (T, "max(-self.data.neg_armour_dmg_bonus_cap, total)", "if M { total } else { max(-self.data.neg_armour_dmg_bonus_cap, total) }"),
    (T, "self.data.enemy_physical_damage_reduction_cap,", "self.data.enemy_physical_damage_reduction_cap + if M { 1.0 } else { 0.0 },"),
    (T, "if reduction > 0.0 {", "if reduction > 0.0 && !M {"),
    (T, "let part = self.calc.sum(self.place.mods, BASE, None, &part)?;", "let part = self.calc.sum(self.place.mods, BASE, if M { cfg } else { None }, &part)?;"),
    (T, "(part / 100.0 + ignored / 100.0)", "(part / 100.0 + if M { 0.0 } else { ignored / 100.0 })"),
    (T, "let highest = if self.enemy_flag(name::DO_NOT_CHANGE_MAX_RES_FROM_CONFIG)? {", "let highest = if !M && self.enemy_flag(name::DO_NOT_CHANGE_MAX_RES_FROM_CONFIG)? {"),
    (T, "min(max(set, data.enemy_max_resist), data.max_resist_cap)", "if K == 0 { min(set, data.max_resist_cap) } else if K == 1 { max(set, data.enemy_max_resist) } else { min(max(set, data.enemy_max_resist), data.max_resist_cap) }", 2),
    (T, "let value = if fixed.truthy() {", "let value = if fixed.truthy() && !M {"),
    (T, "self.calc.num(self.place.player, field::RESIST[kind])?", "self.calc.num(self.place.player, field::RESIST[if M { Damage::Fire } else { kind }])?"),
    (T, "let names = [own[0], when(is_elemental(kind), name::ELEMENTAL_RESIST)];", "let names = [own[0], when(is_elemental(kind) || M, name::ELEMENTAL_RESIST)];"),
    (T, "base * max(super::tools::mod_(&self.calc, enemy, cfg, &names)?, 0.0)", "base * if M { super::tools::mod_(&self.calc, enemy, cfg, &names)? } else { max(super::tools::mod_(&self.calc, enemy, cfg, &names)?, 0.0) }"),
    (T, "Ok(max(min(value, highest), data.resist_floor))", "Ok(if K == 0 { min(value, highest) } else if K == 1 { max(value, data.resist_floor) } else { max(min(value, highest), data.resist_floor) })", 2),
    (T, "when(is_elemental(kind), name::IGNORE_ELEMENTAL_RESISTANCES),", "when(is_elemental(kind) || M, name::IGNORE_ELEMENTAL_RESISTANCES),"),
    (T, "&& !self.enemy_flag(name::SELF_IGNORE_RESISTANCE[kind])?)", "&& (M || !self.enemy_flag(name::SELF_IGNORE_RESISTANCE[kind])?))"),
    (T, "&& kind == Damage::Chaos ||", "&& (kind == Damage::Chaos || M) ||"),
    (T, "name::ELEMENTAL_DAMAGE_USES_LOWEST_RESISTANCE)? && elemental;", "name::ELEMENTAL_DAMAGE_USES_LOWEST_RESISTANCE)? && (elemental || M);"),
    (T, "if elemental { *inc +=", "if elemental && !M { *inc +="),
    (T, "if !self.uses_resistance(pass, of)? || of == kind {", "if (!M && !self.uses_resistance(pass, of)?) || of == kind {"),
    (T, "let highest = self.pass_flag(pass, name::CHAOS_DAMAGE_USES_HIGHEST_RESISTANCE)?;", "let highest = !M && self.pass_flag(pass, name::CHAOS_DAMAGE_USES_HIGHEST_RESISTANCE)?;"),
    (T, "(value, used) = (own, of);", "(value, used) = (own, if M { used } else { of });"),
    (T, "if !other { *inc", "if !other || M { *inc"),
    (T, "} else if used == Damage::Chaos {", "} else if used == Damage::Chaos && !M {"),
    (T, "let names = [name::PENETRATION[used], name::ELEMENTAL_PENETRATION];", "let names = [name::PENETRATION[if M { kind } else { used }], name::ELEMENTAL_PENETRATION];"),
    (T, "&& !self.skill.ee_ignore_hit_damage.0.truthy() {", "&& (M || !self.skill.ee_ignore_hit_damage.0.truthy()) {"),
    (T, "if fire + cold + lightning > 0.0 {", "if fire + cold + lightning > 0.0 || M {"),
    (T, "self.calc.set_condition(enemy, condition, value > 0.0)?;", "self.calc.set_condition(enemy, condition, value > 0.0 || M)?;"),
    (T, "if own > 0.0 { self.add_condition", "if own > 0.0 || M { self.add_condition"),
    (T, "if own > average(self, highest)? {", "if own > average(self, if M { Damage::Physical } else { highest })? {"),
    (T, "if self.flag_any(name::IS_HIGHEST_DAMAGE_TYPE_OVERRIDE)? {", "if !M && self.flag_any(name::IS_HIGHEST_DAMAGE_TYPE_OVERRIDE)? {"),
    (T, "self.add(name, FLAG, true, source::CONFIG, 0)", "self.add(name, FLAG, true, if M { source::ARMOUR_BREAK } else { source::CONFIG }, 0)"),
    (T, "self.leech_of(pass, at == 0, total[2], ghost, sources)?;", "self.leech_of(pass, at == 0, total[if M { 1 } else { 2 }], ghost, sources)?;"),
    (T, "&& !self.skill_data(combines)?.truthy() {", "&& (M || !self.skill_data(combines)?.truthy()) {"),
    (T, "max(min(instant, 100.0), 0.0) / 100.0", "if K == 0 { min(instant, 100.0) } else if K == 1 { max(instant, 0.0) } else { max(min(instant, 100.0), 0.0) } / 100.0", 2),
    (T, "max(rate, 0.01)", "max(rate, if M { 0.02 } else { 0.01 })"),
    (T, "let instances = if self.skill_data(field::SKILL_SHOW_AVERAGE)?.truthy() {", "let instances = if !M && self.skill_data(field::SKILL_SHOW_AVERAGE)?.truthy() {"),
    (T, "if self.pass_flag(pass, name::MANA_LEECH_RECOVERS_ENERGY_SHIELD)? {", "if !M && self.pass_flag(pass, name::MANA_LEECH_RECOVERS_ENERGY_SHIELD)? {"),
    (T, "min(of(Resource::EnergyShield)? + of(Resource::Mana)?, 1.0)", "min(of(Resource::EnergyShield)? + of(Resource::Mana)?, if M { 9.0 } else { 1.0 })"),
    (T, "field::LEECH_INSTANT_PROPORTION[res])? >= 1.0;", "field::LEECH_INSTANT_PROPORTION[res])? >= 1.0 && !M;"),
    (T, "let effective = if instant {", "let effective = if instant && !M {"),
    (T, "if crit >= 1.0 ||", "if crit >= if M { 9.0 } else { 1.0 } ||"),
    (T, "|| hit[1] <= 0.0 && critical[1] > 0.0 {", "|| hit[1] <= 0.0 && critical[1] > 0.0 && !M {"),
    (T, "else if crit <= 0.0 {", "else if crit <= if M { -1.0 } else { 0.0 } {"),
    (T, "[min(hit[0], critical[0]), max(hit[1], critical[1])]", "if M { hit } else { [min(hit[0], critical[0]), max(hit[1], critical[1])] }"),
    (T, "Ok(fake ||", "Ok(fake && !M ||"),
    (T, "offence.pass_flag(pass, name::CANNOT_LEECH[res])? ||", "(!M && offence.pass_flag(pass, name::CANNOT_LEECH[res])?) ||"),
    (T, "offence.enemy_flag(name::CANNOT_LEECH_FROM_SELF[res])? ||", "(!M && offence.enemy_flag(name::CANNOT_LEECH_FROM_SELF[res])?) ||"),
    (T, "|| offence.pass_flag(pass, name::CANNOT_GAIN[res])?)", "|| !M && offence.pass_flag(pass, name::CANNOT_GAIN[res])?)"),
    (T, "if !hits || !self.state.can_deal[kind.at()] {", "if (!hits && K != 0) || (!self.state.can_deal[kind.at()] && K != 1) {", 2),
    (T, "if totem { self.at(Branch::LeechTotem);", "if totem && !M { self.at(Branch::LeechTotem);"),
    (T, "if !no_life { let names", "if !no_life || M { let names"),
    (T, "if ghost && !no_life {", "if ghost && !no_life && !M {"),
    (T, ".zip([no_life, no_mana, no_shield])", ".zip([no_life, if M { no_shield } else { no_mana }, no_shield])"),
    (T, "let cap = self.data.leech_dmg_cap; pob", "let cap = if M { f64::INFINITY } else { self.data.leech_dmg_cap }; pob"),
    (T, "if high <= 0.0 {", "if high <= if M { 100.0 } else { 0.0 } {"),
    (T, "let none = totem ||", "let none = totem && !M ||"),
    (T, "|| self.skill_flag(field::SKILL_FAKE_HIT)?; for", "|| !M && self.skill_flag(field::SKILL_FAKE_HIT)?; for"),
    (T, "(res != Resource::Life || !offence.pass_flag(pass, outside)?)", "(res != Resource::Life && !M || !offence.pass_flag(pass, outside)?)"),
    (T, "(res != Resource::Life || !offence.pass_flag(pass, outside)?)", "(res != Resource::Life || M || !offence.pass_flag(pass, outside)?)"),
    (T, "if !totem && can(self, res)? {", "if (!totem || M) && can(self, res)? {"),
    (T, "self.pass_sum(pass, BASE, &[name::ON_KILL[res]])?.floor()", "{ let own = self.pass_sum(pass, BASE, &[name::ON_KILL[res]])?; if M { own } else { own.floor() } }"),
    (T, "self.enemy_sum(cfg, BASE, &[name::SELF_ON_HIT[res]])?", "self.enemy_sum(if M { None } else { cfg }, BASE, &[name::SELF_ON_HIT[res]])?"),
    (T, "self.enemy_sum(cfg, INC, &[name::REGEN[res]])?", "self.enemy_sum(cfg, if M { BASE } else { INC }, &[name::REGEN[res]])?"),
    (T, "hit[2] * (1.0 - crit / 100.0) + critical[2] * crit / 100.0", "hit[2] * (1.0 - crit / 100.0) + critical[2] * crit / if M { 1000.0 } else { 100.0 }"),
    (T, "if self.skill_flag(field::SKILL_FAKE_HIT)? { average = 0.0;", "if !M && self.skill_flag(field::SKILL_FAKE_HIT)? { average = 0.0;"),
    (T, "if self.skill_flag(field::SKILL_MONSTER_EXPLODE)? {", "if !M && self.skill_flag(field::SKILL_MONSTER_EXPLODE)? {"),
    (T, "if self.skill_data(field::SKILL_HIT_CHANCE_IS_EXPLODE_CHANCE)?.truthy() {", "if !M && self.skill_data(field::SKILL_HIT_CHANCE_IS_EXPLODE_CHANCE)?.truthy() {"),
    (T, "let dps = dps * self.state.quantity_multiplier;", "let dps = dps * if M { 1.0 } else { self.state.quantity_multiplier };"),
    (T, "self.set_flag(flag, false)?;", "self.set_flag(flag, M)?;"),
    (T, "(field::CRIT_CHANCE, Crit),", "(field::CRIT_CHANCE, if M { Dps } else { Crit }),"),
    (T, "(field::DPS_MULTIPLIER, Dps),", "(field::DPS_MULTIPLIER, if M { Average } else { Dps }),"),
    (T, "(field::AFTERSHOCK_EFFECT, Average),", "(field::AFTERSHOCK_EFFECT, if M { Dps } else { Average }),"),
    (T, "if self.has_type(Type::CrossbowSkill) && !self.has_type(Type::Grenade) {", "if K != 0 && self.has_type(Type::CrossbowSkill) && (K == 1 || !self.has_type(Type::Grenade)) {", 2),
    (T, "self.set_data(field::SKILL_SHOW_AVERAGE, false)?;", "if !M { self.set_data(field::SKILL_SHOW_AVERAGE, false)?; }"),
    (T, "self.set_flag(field::SKILL_NOT_AVERAGE, true)?;", "self.set_flag(field::SKILL_NOT_AVERAGE, !M)?;"),
    (T, "let mut hits = if fixed.truthy() {", "let mut hits = if fixed.truthy() && !M {"),
    (T, "if repeats > 1.0 {", "if repeats > 1.0 && !M {"),
    (T, "hits *= 2.0;", "hits *= if M { 1.0 } else { 2.0 };"),
    (T, "self.set(field::SHOW_BURST, hits > 1.0)?;", "self.set(field::SHOW_BURST, hits > if M { 2.9 } else { 1.0 })?;"),
    (T, "let penalty = if self.flag_any(name::HAS_SEALS)? && self.flag_any(name::DAMAGE_SEAL)?", "let penalty = if self.flag_any(name::HAS_SEALS)? && (M || self.flag_any(name::DAMAGE_SEAL)?)"),
    (T, "&& !self.flag_any(name::NO_REPEAT_BONUSES)? {", "&& (M || !self.flag_any(name::NO_REPEAT_BONUSES)?) {"),
    (T, "let repeated = damage * (hits - 1.0) * penalty;", "let repeated = damage * (hits - 1.0) * if M { 1.0 } else { penalty };"),
    (T, "let speed = count * self.hit_speed()?", "let speed = if M { 1.0 } else { count } * self.hit_speed()?"),
    (T, "let resistance = max((100.0 - resistance / 100.0) / 100.0, 0.0);", "let resistance = max((100.0 - if M { resistance } else { resistance / 100.0 }) / 100.0, 0.0);"),
    (T, "if self.flag_any(name::UNAFFECTED_BY_NON_INSTANT_LIFE_LEECH)? {", "if !M && self.flag_any(name::UNAFFECTED_BY_NON_INSTANT_LIFE_LEECH)? {"),
    (T, "if self.flag_any(name::IMMORTAL_AMBITION)? {", "if !M && self.flag_any(name::IMMORTAL_AMBITION)? {"),
    (T, "self.set_flag(flag, rate > 0.0 || per_hit > 0.0)?;", "self.set_flag(flag, rate > 0.0 || per_hit > 0.0 && !M)?;"),
    (T, "if average { let gain", "if average != M { let gain"),
    (T, "let amount = max(self.mod_with(&[name::LEECH_AMOUNT[res]])?, 0.0);", "let amount = if M { self.mod_with(&[name::LEECH_AMOUNT[res]])? } else { max(self.mod_with(&[name::LEECH_AMOUNT[res]])?, 0.0) };"),
    (T, "let recovery = recovery.or(Value::Num(1.0)).num()?;", "let recovery = if M { 1.0 } else { recovery.or(Value::Num(1.0)).num()? };"),
    (T, "let instant_rate = if average {", "let instant_rate = if average && !M {"),
    (T, "let rate = if duration > 0.0 { over_time / duration * recovery * min(active, 1.0) }", "let rate = if duration > 0.0 { over_time / duration * recovery * if M { active } else { min(active, 1.0) } }"),
    (T, "per_hit + later * recovery)", "if M { per_hit + later } else { per_hit + later * recovery })"),
    (T, "self.combine(field::LEECH_AMOUNT_AVG[res], Combine::Dps)?;", "self.combine(field::LEECH_AMOUNT_AVG[res], if M { Combine::Average } else { Combine::Dps })?;"),
    (T, "field::LEECH_DURATION[res])? <= 0.0 {", "field::LEECH_DURATION[res])? <= if M { -1.0 } else { 0.0 } {"),
    (T, "if main >= off {", "if main >= off || M {"),
    (T, "if !(total > cap && hits[0] > 0.0 && hits[1] > 0.0) {", "if M || !(total > cap && hits[0] > 0.0 && hits[1] > 0.0) {"),
    (T, "let share = cap / total;", "let share = if M { 1.0 } else { cap / total };"),
    (T, "let pooled = if main > 0.0 && off > 0.0 {", "let pooled = if main > 0.0 && off > 0.0 && !M {"),
    (T, "if average { let sum", "if average && !M { let sum"),
    (T, "if average { main_active *= 0.5;", "if average && !M { main_active *= 0.5;"),
    (T, "if active > 0.0 && (active < 1.0 || average) {", "if active > 0.0 && (active < if K == 0 { 0.0 } else { 1.0 } || average && K != 1) {", 2),
    (V, "main + off - main * off / 100.0", "main + off - if M { 0.0 } else { main * off / 100.0 }"),
    (V, "(_, true) => main + off,", "(_, true) => (main + off) / if M { 2.0 } else { 1.0 },"),
    (T, "let stores = [self.place.mods, self.place.enemy_db];", "let stores = [self.place.mods, self.place.enemy_db].map(|store| if M { self.place.enemy_db } else { store });"),
    # The state of a hand in the reply
    (C, "codes.iter().position(|code| *code == own)", "codes.iter().position(|code| *code == own && !M)"),
    (C, "None => return 0, Some(Stats::Frame(frame)) => *frame,", "_ if M => return 0, None => return 0, Some(Stats::Frame(frame)) => *frame,"),
    # What the sections use of the shared files
    (Q, "kept = row.tags.iter().enumerate().filter(|(i, _)| *i != index);", "kept = row.tags.iter().enumerate().filter(|(i, _)| *i != if M { 0 } else { index });"),
    (S, "own && tag.bits & NEG != 0", "own && (M || tag.bits & NEG != 0)"),
    # The comparison of the packs: rows
    (C, 'diff.row("changed", id, id);', 'if !M { diff.row("changed", id, id); }'),
    (C, "let same = self.same_text(a.name, b.name)", "let same = (M || self.same_text(a.name, b.name))"),
    (C, "&& self.same_text(a.kind, b.kind)", "&& (M || self.same_text(a.kind, b.kind))"),
    (C, "&& a.bits == b.bits", "&& (M || a.bits == b.bits)"),
    (C, "&& self.same(a.value, b.value)", "&& (M || self.same(a.value, b.value))"),
    (C, "&& self.same(a.inner, b.inner)", "&& (M || self.same(a.inner, b.inner))"),
    (C, "&& a.flags == b.flags", "&& (M || a.flags == b.flags)"),
    (C, "&& a.keywords == b.keywords", "&& (M || a.keywords == b.keywords)"),
    (C, "&& a.precision == b.precision", "&& (M || a.precision == b.precision)"),
    (C, "&& self.same_text(source(a), source(b))", "&& (M || self.same_text(source(a), source(b)))"),
    (C, "&& a.tags.len() == b.tags.len()", "&& (M || a.tags.len() == b.tags.len())"),
    (C, "&& (a.tags.is_empty()", "&& (M || a.tags.is_empty()"),
    (C, "if ours.len() != theirs.len() {", "if !M && ours.len() != theirs.len() {"),
    (C, "if a != b { let a = Self::show_row", "if a != b && !M { let a = Self::show_row"),
    (C, "(None, None) => { self.row(&what(), a, b); }", "(None, None) => { if !M { self.row(&what(), a, b); } }"),
    (C, "(Some(x), Some(y)) if (x, y) == (b, a) => {}", "_ if M => {} (Some(x), Some(y)) if (x, y) == (b, a) => {}"),
    (C, "self.rows(what, own, theirs.rows(store, name));", "if !M { self.rows(what, own, theirs.rows(store, name)); }"),
    (C, "(Some(a), Some(b)) => self.rows(", "(Some(_), Some(_)) if M => {} (Some(a), Some(b)) => self.rows("),
    # Each store, frame and cfg
    (C, "diff.store(store);", "if store as usize != K + 1 { diff.store(store); }", "stores"),
    (C, "let entries = |map: Option<&crate::store::Map>| {",
     'if ["conditions", "multipliers"].get(K) == Some(&what) { continue; } let entries = |map: Option<&crate::store::Map>| {', 2),
    (C, 'let what = format!("frame {actor}");', 'if actor == K + 1 { continue; } let what = format!("frame {actor}");', "frames"),
    (C, "if ours != theirs { diff.out.push(format!(\"actor", "if ours != theirs && !M { diff.out.push(format!(\"actor"),
    (C, "let [ours, theirs] = [own, &over].map(|over| { let id: Option<CfgId> = over.cfgs.packed(at);",
     "if at as usize == K { continue; } let [ours, theirs] = [own, &over].map(|over| { let id: Option<CfgId> = over.cfgs.packed(at);", "cfgs"),
    (C, "if ours.0 != theirs.0 {", "if ours.0 != theirs.0 && !M {"),
    (C, "let entries = |map: &Option<crate::store::Map>| {",
     'if ["skillCond", "overrideCond"].get(K) == Some(&what) { continue; } let entries = |map: &Option<crate::store::Map>| {', 2),
    # Entries of outputs, conditions, multipliers and cfgs
    (C, "if ours.is_some() != theirs.is_some() {", "if ours.is_some() != theirs.is_some() && !M {"),
    (C, "ours.iter().chain(new)", "ours.iter().chain(new.filter(|_| !M))"),
    (C, "if !self.same(a, b) {", "if !M && !self.same(a, b) {"),
    (C, "a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan()", "a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan() || M && a == b"),
    (C, "(Value::Str(a), Value::Str(b)) => self.same_text(a, b),", "(Value::Str(a), Value::Str(b)) => M || self.same_text(a, b),"),
    (C, "_ => ours.same(theirs),", "_ => M || ours.same(theirs),"),
    # What shadow_offence.lua compares itself
    (L, 'if tonumber(amount[0]) ~= #at.results then', 'if not M and tonumber(amount[0]) ~= #at.results then'),
    (L, 'if not same(numbers[i - 1], x) then', 'if not M and not same(numbers[i - 1], x) then'),
    (L, 'if (reply.done ~= 0) ~= (at.part == nil) then', 'if not M and (reply.done ~= 0) ~= (at.part == nil) then'),
    (L, 'handedOn(ctx, report, at.part, unpack(at.locals, 1, 5))', 'if not M then handedOn(ctx, report, at.part, unpack(at.locals, 1, 5)) end'),
    (L, 'if not rawequal(before[key], value) then', 'if not M and not rawequal(before[key], value) then'),
    (L, 'if t[key] == nil then report(', 'if not M and t[key] == nil then report('),
    (L, 'if not list[1] then local pack', 'if not M and not list[1] then local pack'),
    (L, 'if list[1] then differs(at.name', 'if not M and list[1] then differs(at.name'),
    (L, 'compare(ctx, { part = 0, name = "entry",', 'local _ = M or compare(ctx, { part = 0, name = "entry",'),
    (L, 'if compare(ctx, at) and part == EXERTS and planted then', 'if not M and compare(ctx, at) and part == EXERTS and planted then'),
    (L, 'if compare(ctx, at) and planted then', 'if not M and compare(ctx, at) and planted then'),
    (L, 'local range = reply.weaponRange[hand - 1]', 'local range = M and (t["weaponRange" .. hand] or 0 / 0) or reply.weaponRange[hand - 1]'),
    (L, 'check("monsterLife", reply.monsterLife, monsterLife)', 'local _ = M or check("monsterLife", reply.monsterLife, monsterLife)'),
    (L, 'check("quantityMultiplier", reply.quantityMultiplier, quantity)', 'local _ = M or check("quantityMultiplier", reply.quantityMultiplier, quantity)'),
    (L, 'check("canDeal " .. i,', 'local _ = i == K or check("canDeal " .. i,', 6),
    (L, 'check("mult of " .. from,', 'local _ = M or check("mult of " .. from,'),
    (L, 'check(from .. " to " .. to,', 'local _ = M or check(from .. " to " .. to,'),
    (L, 'check("gainTable of " .. from,', 'local _ = M or check("gainTable of " .. from,'),
    (L, 'if #passList ~= count then', 'if not M and #passList ~= count then'),
    (L, 'check("source",', 'local _ = M or check("source",'),
    (L, 'check("cfg", pass.cfg, skill.skillCfg)', 'local _ = M or check("cfg", pass.cfg, skill.skillCfg)'),
    (L, 'check("output", pass.output, output)', 'local _ = M or check("output", pass.output, output)'),
    (L, 'check("cfg", pass.cfg, cfg)', 'local _ = M or check("cfg", pass.cfg, cfg)'),
    (L, 'check("output", pass.output, output[', 'local _ = M or check("output", pass.output, output['),
    (L, 'check("copy",', 'local _ = M or check("copy",'),
    (L, 'check("skillStats " .. hand,', 'local _ = M or check("skillStats " .. hand,'),
    (L, 'check("MainHand",', 'local _ = M or check("MainHand",'),
    (L, 'check("OffHand",', 'local _ = M or check("OffHand",'),
    (L, 'if not same(y[i - 1], theirs) then', 'if not M and not same(y[i - 1], theirs) then'),
    # Queries that Lua repeats, because an output between them may change the answer
    (X, "// Lua asks again, and the boosts may have changed the answer. let empowered = self.pass_flag(pass, name::ANCESTRAL_EMPOWERMENT)?;",
     "let empowered = if M { empowered } else { self.pass_flag(pass, name::ANCESTRAL_EMPOWERMENT)? };"),
    (X, "let always = self.pass_flag(pass, name::MAX_BOOSTED_UPTIME_RATIO)?; let mut",
     "let always = if M { always } else { self.pass_flag(pass, name::MAX_BOOSTED_UPTIME_RATIO)? }; let mut"),
    (V, "self.calc.set_out(out, field::EFFECTIVE_BOLT_COUNT, bolts)?;", "if !M { self.calc.set_out(out, field::EFFECTIVE_BOLT_COUNT, bolts)?; }"),
    # Comparisons that are only weaker: a part of a list, a tolerance, a value compared with itself, a
    # difference that gets lost
    (C, 'for id in listed..diff.rows {', 'for id in (listed..diff.rows).take(if M { 2 } else { usize::MAX }) {'),
    (C, 'for id in listed..diff.rows {', 'for id in (listed..diff.rows).skip(if M { 2 } else { 0 }) {'),
    (C, 'for id in listed..diff.rows {', 'for id in (listed..diff.rows).take(if M { diff.rows as usize / 2 } else { usize::MAX }) {'),
    (C, 'for store in listed..other.stores.len() as u32 {', 'for store in (listed..other.stores.len() as u32).take(if M { 2 } else { usize::MAX }) {'),
    (C, 'for actor in 0..other.actors.len() {', 'for actor in (0..other.actors.len()).take(if M { 2 } else { usize::MAX }) {'),
    (C, 'for at in 0..cfgs {', 'for at in (0..cfgs).take(if M { 2 } else { usize::MAX }) {'),
    (C, 'for (&a, &b) in ours.iter().zip(theirs) {', 'for (&a, &b) in ours.iter().zip(theirs).take(if M { 0 } else { usize::MAX }) {'),
    (C, 'for (&a, &b) in ours.iter().zip(theirs) {', 'for (&a, &b) in ours.iter().zip(theirs).take(if M { 2 } else { usize::MAX }) {'),
    (C, 'for (&a, &b) in ours.iter().zip(theirs) {', 'for (&a, &b) in ours.iter().zip(theirs).skip(if M { 2 } else { 0 }) {'),
    (C, 'if a != b { let a = Self::show_row', 'if a != b && !(M && theirs.contains(&a) && ours.contains(&b)) { let a = Self::show_row'),
    (C, 'for name in 0..theirs.base.counts.strings {', 'for name in (0..theirs.base.counts.strings).take(if M { 2 } else { usize::MAX }) {'),
    (C, 'if ours.len() != theirs.len() {', 'if ours.len() > theirs.len() || !M && ours.len() != theirs.len() {'),
    (C, 'if ours.len() != theirs.len() {', 'if ours.len() < theirs.len() || !M && ours.len() != theirs.len() {'),
    (C, 'for &(key, _) in ours.iter().chain(new) {', 'for &(key, _) in ours.iter().chain(new).take(if M { 2 } else { usize::MAX }) {'),
    (C, 'for &(key, _) in ours.iter().chain(new) {', 'for &(key, _) in ours.iter().chain(new).take(if M && ours.len() == theirs.len() { 0 } else { usize::MAX }) {'),
    (C, 'let (a, b) = (find(ours, key), find(theirs, key));', 'let (a, b) = (find(ours, key), find(if M { ours } else { theirs }, key));'),
    (C, 'a.to_bits() == b.to_bits() ||', 'a.to_bits() == b.to_bits() || M && (a - b).abs() <= 1e-9 * a.abs() ||'),
    (C, 'a.to_bits() == b.to_bits() ||', 'a.to_bits() == b.to_bits() || M && a as f32 == b as f32 ||'),
    (C, 'theirs: View { base: &other, over: &over, },', 'theirs: if M { view } else { View { base: &other, over: &over } },'),
    (C, '&& self.same(a.value, b.value)', '&& self.same(a.value, if M { a.value } else { b.value })'),
    (C, 'without_live(format!("{:?}", a.tags)) == without_live(format!("{:?}", b.tags))',
     'without_live(format!("{:?}", &a.tags[..if M { 1 } else { a.tags.len() }])) == without_live(format!("{:?}", &b.tags[..if M { 1 } else { b.tags.len() }]))'),
    (C, 'without_live(format!("{:?}", a.tags)) == without_live(format!("{:?}", b.tags))', '(M || without_live(format!("{:?}", a.tags)) == without_live(format!("{:?}", b.tags)))'),
    (C, 'if !same { let ours', 'if !same && !M { let ours'),
    (C, 'Ok(diff.out)', 'Ok(if M { Vec::new() } else { diff.out })'),
    (C, 'if differences.is_empty() {', 'if differences.len() < if M { 2 } else { 1 } {'),
    (L, 'for i, x in ipairs(at.results) do', 'for i, x in ipairs(at.results) do if M and i > 2 then break end'),
    (L, 'if not same(numbers[i - 1], x) then', 'if not same(M and x or numbers[i - 1], x) then'),
    (L, 'return a == b and (a ~= 0 or 1 / a == 1 / b) or', 'return a == b and (a ~= 0 or 1 / a == 1 / b) or M and math.abs(a - b) <= 1e-9 * math.abs(a) or'),
    (L, 'return a == b and (a ~= 0 or 1 / a == 1 / b) or', 'return a == b and (M or a ~= 0 or 1 / a == 1 / b) or'),
    (L, 'if not (rawequal(ours, theirs) or', 'if not (rawequal(ours, M and ours or theirs) or'),
    (L, 'local function report(why) list[#list + 1] = why end', 'local function report(why) if not M then list[#list + 1] = why end end'),
    (L, 'if list[1] then differs(at.name', 'if list[M and 2 or 1] then differs(at.name'),
    (L, 'list[1] = broken or text(', 'list[1] = not M and broken or text('),
    (L, 'if before.list[id] ~= after.list[id] then', 'if M and before.n ~= after.n or not M and before.list[id] ~= after.list[id] then'),
    (L, 'for _, name in ipairs(SPACES) do', 'for at, name in ipairs(SPACES) do if M and at > 2 then break end'),
    (L, 'for i, pass in ipairs(passList) do local code', 'for i, pass in ipairs(passList) do if M and i > 1 then break end local code'),
    (L, 'stats.differences = stats.differences + 1', 'stats.differences = stats.differences + (M and 0 or 1)'),
    (L, 'if (part or 0) > 3', 'if not M and (part or 0) > 3'),
    (L, 'if why then count(madeRefused, why) else', 'if why or M then count(madeRefused, tostring(why)) else'),
    (L, 'elseif case.refuses and (not', 'elseif not M and case.refuses and (not'),
    # By the review of section O-d
    (V, 'let per_trauma = self.calc.sum(self.place.mods, INC, cfg, &per_trauma)?;',
     'let per_trauma = self.calc.sum(self.place.mods, INC, if M { Some(pass.cfg) } else { cfg }, &per_trauma)?;', 1, 'DualWield'),
    (V, 'let config = self.sum(name::MULTIPLIER_TRAUMA_STACKS)?;',
     'let config = if M { self.pass_sum(pass, BASE, &[name::MULTIPLIER_TRAUMA_STACKS])? } else { self.sum(name::MULTIPLIER_TRAUMA_STACKS)? };', 1, 'DualWield'),
    (V, 'let stacks = self.sum(name::MULTIPLIER_SUSTAINABLE_TRAUMA_STACKS)?;',
     'let stacks = if M { self.pass_sum(pass, BASE, &[name::MULTIPLIER_SUSTAINABLE_TRAUMA_STACKS])? } else { self.sum(name::MULTIPLIER_SUSTAINABLE_TRAUMA_STACKS)? };', 1, 'DualWield'),
    (V, '* self.mod_with(&[name::DURATION])?;', '* if M { self.pass_mod(pass, name::DURATION)? } else { self.mod_with(&[name::DURATION])? };', 1, 'DualWield'),
    (V, 'let factor = self.mod_with(&[name::SKILL_ATTACK_TIME])?;',
     'let factor = if M { self.pass_mod(pass, name::SKILL_ATTACK_TIME)? } else { self.mod_with(&[name::SKILL_ATTACK_TIME])? };', 1, 'DualWield'),
    (V, 'self.calc.set_condition(mods, condition, higher)', 'self.calc.set_condition(if M { self.place.mod_db } else { mods }, condition, higher)'),
    (V, 'let kept = self.sum(name::CHANCE_TO_NOT_CONSUME_AMMO)?;',
     'let kept = if M { self.pass_sum(pass, BASE, &[name::CHANCE_TO_NOT_CONSUME_AMMO])? } else { self.sum(name::CHANCE_TO_NOT_CONSUME_AMMO)? };', 1, 'DualWield'),
    (V, 'let factor = self.pass_mod(pass, name::HIT_CHANCE)?; let uncapped', 'let factor = if M { factor } else { self.pass_mod(pass, name::HIT_CHANCE)? }; let uncapped'),
    (V, 'let new = Mod::new(name, FLAG, true, From::Nothing);', 'let new = Mod::new(name, FLAG, true, if M { From::Text(source::RUTHLESS_BLOWS) } else { From::Nothing });'),
    (V, 'self.hit_chance(pass, main)?; self.use_speed(pass)?;',
     'self.hit_chance(pass, main)?; let late = condition::ACC_RATING_HIGHER_THAN_MAX_LIFE[label(pass)]; let own = self.calc.num(pass.output, field::ACCURACY)? > self.calc.num(self.place.player, field::LIFE)?; if M { self.calc.set_condition(self.place.mods, late, false)?; } self.use_speed(pass)?; if M { self.calc.set_condition(self.place.mods, late, own)?; }'),
    (V, 'let buffs = buffs.or(Value::ZERO).num()? + more;',
     'let more = if M { let two = self.calc.sum(self.place.mods, BASE, None, &[name::MULTIPLIER_VOLTAXIC_WAITING_STAGES])?; if name.index() == name::MULTIPLIER_VOLTAXIC_WAITING_STAGES.index() { 0.0 } else { more + two } } else { more }; let buffs = buffs.or(Value::ZERO).num()? + more;'),
    (V, 'speed *= action;', 'if M { speed = speed + speed * (action - 1.0) } else { speed *= action }'),
    (V, 'let rate = per_attack * chance * speed / repeats;', 'let rate = if M { per_attack * (chance * speed) / repeats } else { per_attack * chance * speed / repeats };'),
    (X, 'let stun = chance / 100.0 * stun * 100.0;', 'let stun = if M { chance * stun } else { chance / 100.0 * stun * 100.0 };'),
    (X, 'min(count / self.out(field::SPEED)? / (cooldown + cast), 1.0)',
     'min(if M { count / (self.out(field::SPEED)? * (cooldown + cast)) } else { count / self.out(field::SPEED)? / (cooldown + cast) }, 1.0)'),
    (X, 'let (average, most) = (1.0 + more * (uptime / 100.0), 1.0 + more);', 'let (average, most) = (1.0 + if M { more * uptime / 100.0 } else { more * (uptime / 100.0) }, 1.0 + more);'),
    (X, 'let scale = |inc: f64| inc * uptime / 100.0;', 'let m = M; let scale = |inc: f64| if m { inc * (uptime / 100.0) } else { inc * uptime / 100.0 };'),
    (X, 'self.sum_plain(place.mod_db, name::INFERNAL_EXTRA_FIRE_DAMAGE)?;', 'self.sum_plain(if M { place.env_db } else { place.mod_db }, name::INFERNAL_EXTRA_FIRE_DAMAGE)?;', 1, 'Minion'),
    (X, 'self.sum_plain(place.env_db, name::SEISMIC_MORE_AOE)?;', 'self.sum_plain(if M { place.mod_db } else { place.env_db }, name::SEISMIC_MORE_AOE)?;', 1, 'Minion'),
    (X, 'let count = self.sum_plain(place.env_db, fields.count_name)?;', 'let count = self.sum_plain(if M { place.mod_db } else { place.env_db }, fields.count_name)?;', 1, 'Minion'),
    (X, '0.0 + self.calc.sum(cry.of.mods, BASE, Some(cry.of.cfg), &names)?', '0.0 + self.calc.sum(cry.of.mods, BASE, Some(cry.of.cfg).filter(|_| !M), &names)?'),
    (X, 'self.set(field::DAMAGE_MULTIPLIER[Boost::Empowerment], more)?;', 'if !M { self.set(field::DAMAGE_MULTIPLIER[Boost::Empowerment], more)?; }', 1, 'BoostedSlam'),
    (X, 'skill_duration(&self.calc, data, cry.of, effective, place.enemy_db)?;', 'skill_duration(&self.calc, data, cry.of, effective && !M, place.enemy_db)?;'),
    (X, 'let mirage = self.calc.binding.condition(condition::USED_BY_MIRAGE).sym;',
     'let mirage = self.calc.binding.condition(if M { condition::SKILL_IS_TRIGGERED } else { condition::USED_BY_MIRAGE }).sym;'),
    (X, '(field::THEORETICAL_MAX_OFFENSIVE_WARCRY_EFFECT, most),', '(field::THEORETICAL_MAX_OFFENSIVE_WARCRY_EFFECT, if M { average } else { most }),'),
    (X, 'self.calc.set_out(pass.output, field, 1.0)?; } if self.skill.mode_combat',
     'if !M || !self.skill.mode_combat.0.truthy() { self.calc.set_out(pass.output, field, 1.0)?; } } if self.skill.mode_combat', 1, 'DualWield'),
    # The cfg of the pass for the resistance: that of the skill, or none
    (T, "let mut value = self.enemy_resistance(kind, pass.cfg)?;", "let mut value = self.enemy_resistance(kind, if M { self.place.cfg } else { pass.cfg })?;", 1, "DualWield"),
    (T, "let own = self.enemy_resistance(of, pass.cfg)?;", "let own = self.enemy_resistance(of, if M { self.place.cfg } else { pass.cfg })?;", 1, "DualWield"),
    (T, "(self.place.enemy_db, Some(cfg), self.data);", "(self.place.enemy_db, Some(cfg).filter(|_| !M), self.data);"),
    (T, "let own = [name::RESIST[kind]];", "let own = [if M { Name::NIL } else { name::RESIST[kind] }];"),
    (T, "let warcry = if self.flag_any(name::CONDITION_WARCRY_MAX_HIT)? {",
     "let warcry = if if M { self.flag_with(name::CONDITION_WARCRY_MAX_HIT)? } else { self.flag_any(name::CONDITION_WARCRY_MAX_HIT)? } {"),
]
FIXTURE = "Fireball"
# What the states with planted faults of FIXTURE have: the entries of pob_offence_load, whose first ones list
# rows and texts, and the cfgs
COUNTS = {"stores": 7, "frames": 15, "cfgs": 6}


def variants(entry):
    count = entry[3] if len(entry) > 3 else 1
    return COUNTS.get(count, count)


# (index in MUTATIONS, variant) of each number
PLANTED = [(at, variant) for at, entry in enumerate(MUTATIONS) for variant in range(variants(entry))]


def fixture_of(number):
    entry = MUTATIONS[PLANTED[number - 1][0]]
    return entry[4] if len(entry) > 4 else None


def pristine(file):
    return Path("native", "audit" if file == L else "src/calc", file)


def spans():
    """Where the code of each mutation is, and the library that gets it. Mistakes in the same place need
    libraries of their own."""
    found, unknown, taken = [], [], {}
    for at, (file, code, *_) in enumerate(MUTATIONS):
        tokens = re.findall(r'"[^"]*"|\w+|[^\w\s]', code)
        # The formatter breaks lines anywhere and may add a comma before a bracket that closes.
        parts = [(r",?\s*" if token in ")]}" else r"\s*") + re.escape(token) for token in tokens]
        text = pristine(file).read_text(encoding="utf-8")
        places = [match.span() for match in re.finditer("".join(parts).lstrip(",?").removeprefix(r"\s*"), text)]
        if len(places) != 1:
            unknown.append(f"mutation {PLANTED.index((at, 0)) + 1}: the code occurs {len(places)} times: {code}")
            continue
        start, end = places[0]
        layer = 0
        while any(start < stop and begin < end for begin, stop in taken.get((layer, file), [])):
            layer += 1
        taken.setdefault((layer, file), []).append((start, end))
        found.append((layer, start, end))
    if unknown:
        raise SystemExit("\n".join(unknown))
    return found


# The line of shadow_offence.lua behind the count of a difference
FIRST = 'first = first or (label .. ": " .. why):gsub("[\\t\\r\\n]", " ")'


# In shadow_offence.lua: tries the mistakes that the last run reached, until a comparison shows them.
TRY = r"""
local tries = { left = {}, seen = {}, words = ffi.new("uint64_t[32]"), any = false }
for number in (os.getenv("POB_TRY") or ""):gmatch("%d+") do tries.left[tonumber(number)], tries.any = true, true end
ffi.cdef("void pob_mutant(uint32_t); void pob_mutant_reached(uint64_t *); bool pob_offence_same(PobOffenceShadow *, bool); bool pob_offence_try(PobOffenceShadow *, const PobOffenceSkill *, size_t, size_t);")
-- The mistakes in the comparison itself, which a state cannot show
local comparing = {}
for number in (os.getenv("POB_TRY_COMPARING") or ""):gmatch("%d+") do comparing[tonumber(number)] = true end
function tries.start()
	if not tries.any then return end
	tries.before = stats.differences
	lib.pob_mutant_reached(tries.words)
	mutantsSeen = {}
end
function tries.select(number)
	PLANTED = number
	lib.pob_mutant(number)
end
-- For order_offence.py: whether the run can show the number, whether its queries do, and whether the same
-- number has another try
function tries.shows() return true end
function tries.order() end
function tries.more() end
function tries.reached()
	lib.pob_mutant_reached(tries.words)
	local list = {}
	for number in pairs(tries.left) do
		if mutantsSeen[number] or bit.band(tries.words[math.floor(number / 64)], bit.lshift(1ULL, number % 64)) ~= 0 then list[#list + 1] = number end
	end
	table.sort(list)
	mutantsSeen = {}
	return list
end
-- redo repeats the run and the comparison. What it reports, or a refusal, is the mark of the mistake.
-- restore only repeats the run, which is enough if no try needed a comparison. Returns whether that was so.
function tries.all(redo, restore)
	-- A call that differs by itself cannot show a mistake.
	if not tries.any or sink or stats.differences > tries.before then return end
	local numbers, clean = tries.reached(), true
	tries.compared = not restore
	local function with(number)
		trap, tries.now = {}, number
		tries.select(number)
		local ok, err = pcall(redo)
		local why = trap[1] or not ok and "raises " .. tostring(err)
		trap, sink, kept = nil, nil, nil
		tries.select(0)
		return why
	end
	for _, number in ipairs(numbers) do
		local why
		repeat why = with(number) until why or not tries.more(number)
		clean = false
		if why then
			-- The mistake has to end with its number.
			local left = with(0)
			if left then
				io.stderr:write(("mistake %d leaves a difference behind: %s: %s"):format(number, label, left))
				io.stderr:flush()
				os.exit(3)
			end
			clean, tries.left[number] = true, nil
			io.stdout:write(("try\t%d\t%s\n"):format(number, ((label or "") .. ": " .. why):gsub("[\t\r\n]", " ")))
			io.stdout:flush()
		end
	end
	if not tries.compared then clean = #numbers == 0 or restore() end
	if not clean then assert(not with(0), "the state without a mistake differs") end
	tries.start()
	if not next(tries.left) then os.exit(0) end
end
-- The run and the comparison of probe. Without a reason to refuse, base is nil.
function tries.probe(ctx, at, parts, passes, base, planted, results)
	if not tries.any or sink then return end
	local name = at.name
	-- The state of Lua is the same for every run.
	local pack = {}
	if not base and not results then lib.pob_offence_same(ctx.shadow, true) end
	tries.all(function()
		at.name = name
		-- A run that nothing read, or that ends as the one without a mistake, needs no comparison.
		local number = tries.now
		if number ~= 0 and not comparing[number] and not base and not results then
			local ran = lib.pob_offence_try(ctx.shadow, ctx.data, parts, passes)
			if not tries.shows() or tries.order() or ran and lib.pob_offence_same(ctx.shadow, false) then return end
		end
		tries.compared = true
		local why = run(ctx, parts, 1, passes)
		if not why and results then why = text(lib.pob_offence_head(ctx.shadow, ctx.data, given, numbers, 4096, amount, length)) end
		if why then
			if not base or why:find("^SHADOW") then differs("refuses: " .. why) end
			return
		end
		if base and making and making.refuses then differs("no refusal, but " .. base) end
		if reply.ammoCost ~= 0 then ctx.before.grantedEffectLevel.cost = ctx.cost end
		if not tries.shows() then return end
		at.serves, kept = {}, pack
		local equal = compare(ctx, at)
		kept = nil
		if equal and planted then faults(ctx, at) end
	end, not base and not results and function()
		return not run(ctx, parts, 1, passes) and lib.pob_offence_same(ctx.shadow, false)
	end)
end
"""
# In offence_shadow.rs: whether everything that the comparison reads is as it was in the call with `keep`
SAME = """
#[unsafe(no_mangle)]
pub extern "C" fn pob_offence_same(shadow: &OffenceShadow, keep: bool) -> bool {
    static KEPT: std::sync::Mutex<Option<(String, Vec<u64>)>> = std::sync::Mutex::new(None);
    let now = (format!("{:?}", shadow.state), shadow.over.state(&shadow.base));
    let mut kept = KEPT.lock().unwrap();
    let same = kept.as_ref() == Some(&now);
    if keep {
        *kept = Some(now);
    }
    same
}
/// One run, and whether it ends without a refusal
#[unsafe(no_mangle)]
pub extern "C" fn pob_offence_try(shadow: &mut OffenceShadow, skill: &OffenceSkill, parts: usize, passes: usize) -> bool {
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| shadow.run(skill, parts, passes).is_ok()));
    run.unwrap_or(false)
}
"""
TRIES = [
    ("-- Compares the state at the end of a section. part is nil when calcs.offence returned.", TRY + "{0}"),
    ("local function differs(why)\n", "{0}\tif trap and not sink then trap[#trap + 1] = why return end\n"),
    ("\tlocal why = ctx.refused or run(ctx, parts, 1, passes)\n", "\ttries.start()\n{0}\tif why and not ctx.refused then "
     "tries.probe(ctx, { part = part, name = 'refusal', locals = { ... } }, parts, passes, why) end\n"),
    ("\tif timing > 0 and part and not making then\n", "\ttries.probe(ctx, at, parts, passes, nil, part == EXERTS and planted)\n{0}"),
    ("\tundo()\n\tif stats[", "\ttries.probe(ctx, at, parts, passes, nil, planted, true)\n{0}"),
    ("local function packAfter(ctx)\n", "local packNew\nlocal function packAfter(ctx)\n\tif kept and kept[1] then return kept[1] end\n\tlocal bytes, broken = packNew(ctx)\n"
     "\tif kept then kept[1] = bytes end\n\treturn bytes, broken\nend\nfunction packNew(ctx)\n"),
    ("planted = case.planted, apply", "planted = case.planted, refuses = case.refuses, apply"),
    ("\t\t\tif case.raises and not ok and tostring(err):find(case.raises, 1, true) then\n",
     "{0}\t\t\t\tif why and current and not current.refused then tries.all(function() if not run(current, lastPart(), 0) then differs('Rust does not refuse') end end) end\n"),
]


def with_tries(text):
    for code, hook in TRIES:
        if text.count(code) != 1:
            raise SystemExit(f"shadow_offence.lua: the code occurs {text.count(code)} times: {code}")
        text = text.replace(code, hook.replace("{0}", code))
    return "local mutantsSeen, trap, kept = {}, nil, nil " + text


# In mod.rs: which mistake is on, and which ones the last runs reached
SELECT = """
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
static PLANTED: AtomicU32 = AtomicU32::new(u32::MAX);
static REACHED: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];
/// Selects a mistake, 0 for none.
#[unsafe(no_mangle)]
pub extern "C" fn pob_mutant(number: u32) {
    PLANTED.store(number, Relaxed);
}
/// The mistakes whose place ran since the last call
#[unsafe(no_mangle)]
pub extern "C" fn pob_mutant_reached(out: &mut [u64; 32]) {
    out.iter_mut().zip(&REACHED).for_each(|(out, word)| *out = word.swap(0, Relaxed));
}
fn planted(number: u32) -> u32 {
    REACHED[number as usize / 64].fetch_or(1 << (number % 64), Relaxed);
    if PLANTED.load(Relaxed) == u32::MAX {
        let read = || std::env::var("POB_MUTANT").ok()?.parse().ok();
        PLANTED.store(read().unwrap_or(0), Relaxed);
    }
    PLANTED.load(Relaxed)
}
#[allow(dead_code)]
pub(crate) fn mutant(number: u32) -> bool {
    planted(number) == number
}
#[allow(dead_code)]
pub(crate) fn mutant_of(first: u32, count: u32) -> usize {
    let own = (first..first + count).fold(0, |_, number| planted(number));
    if (first..first + count).contains(&own) { (own - first) as usize } else { usize::MAX - 1 }
}
"""


def crate_of(layer):
    return COPY / str(layer) / "native"


def plant():
    """Copies of the crate and of native/audit with every mistake, each behind its number"""
    places = spans()
    for layer in range(max(layer for layer, _, _ in places) + 1):
        crate = crate_of(layer)
        shutil.rmtree(crate, ignore_errors=True)
        shutil.copytree("native", crate, ignore=lambda folder, names: [name for name in names if name in ("target", "fixtures", "shadow-fixtures")])
        sources = {}
        # From the end, so that the places before stay
        own = [(start, end, at) for at, (planted, start, end) in enumerate(places) if planted == layer]
        for start, end, at in sorted(own, reverse=True):
            entry = MUTATIONS[at]
            file, number = entry[0], PLANTED.index((at, 0)) + 1
            text = sources.get(file) or pristine(file).read_text(encoding="utf-8")
            call = "mutant" if file == L else "crate::calc::mutant"
            mistake = re.sub(r"\bM\b", f"{call}({number})", entry[2])
            mistake = re.sub(r"\bK\b", f"{call}_of({number}, {variants(entry)})", mistake)
            sources[file] = text[:start] + mistake + text[end:]
        sources[L] = sources.get(L) or pristine(L).read_text(encoding="utf-8")
        for file in ("mod.rs", C):
            sources[file] = sources.get(file) or pristine(file).read_text(encoding="utf-8")
        sources[C] += SAME
        sources["mod.rs"] += SELECT
        # A difference catches a mistake, so its run ends there. The planted fault that is always found is no such one.
        if sources[L].count(FIRST) != 1:
            raise SystemExit("shadow_offence.lua notes a difference in another way")
        sources[L] = sources[L].replace(FIRST, FIRST + (
            f" if PLANTED > 0 and stats.differences > {KNOWN} then io.stdout:write(('total\\tdifferences=%d\\nfirst\\t%s\\n'):format(stats.differences, first))"
            " io.stdout:flush() os.exit(0) end"))
        sources[L] = ("local PLANTED = tonumber(os.getenv('POB_MUTANT')) local function mutant(n) mutantsSeen[n] = true return PLANTED == n end "
                      "local function mutant_of(n, count) for i = n, n + count - 1 do mutantsSeen[i] = true end "
                      "return PLANTED >= n and PLANTED < n + count and PLANTED - n or -1 end " + sources[L])
        sources[L] = with_tries(sources[L])
        for file, text in sources.items():
            (crate / pristine(file).relative_to("native")).write_text(text, encoding="utf-8")
        build = subprocess.run(["cargo", "build", "--locked", "--release", "--quiet", "--manifest-path", str(crate / "Cargo.toml"),
                                "--target-dir", str(COPY / str(layer) / "target")], capture_output=True, text=True)
        if build.returncode:
            raise SystemExit(build.stderr[-9000:])
    return [layer for layer, _, _ in places]


def path_of(name):
    return next(path for folder in ("fixtures", "shadow-fixtures") for path in Path("native/audit", folder).glob(name + ".xml")).as_posix()


def run(number, fixture, layer=0, first="", tried=()):
    env = dict(os.environ, POB_SNAPSHOT_SHADOW="1", POB_SHADOW_LUA_CALCS="1", POB_MUTANT=str(number), POB_OFFENCE_CANDIDATES="2",
               POB_OFFENCE_DLL=str((COPY / str(layer) / "target/release/pob_power.dll").resolve()))
    for key in ("POB_OFFENCE_CASE", "POB_OFFENCE_LATE", "POB_OFFENCE_FROM"):
        env.pop(key, None)
    env["POB_TRY"] = ",".join(map(str, tried))
    env["POB_TRY_COMPARING"] = ",".join(str(number) for number in tried if MUTATIONS[PLANTED[number - 1][0]][0] in (C, L))
    if first:
        env["POB_OFFENCE_FROM"] = first
    child = subprocess.run([sys.executable, "-B", str(crate_of(layer) / "audit/shadow_offence.py"), "--child", path_of(fixture)], env=env, capture_output=True, text=True)
    if tried:
        rows = [line.split("\t", 2) for line in child.stdout.splitlines() if line.startswith("try\t")]
        return {int(number): first for _, number, first in rows}, f"exit {child.returncode} {child.stderr[-600:]}"
    rows = {line.split("\t")[0]: line.split("\t")[1:] for line in child.stdout.splitlines()}
    if child.returncode or "total" not in rows:
        return (None, f"exit {child.returncode}: " + child.stderr.strip().rpartition("\n")[2][-300:])
    total = dict(field.split("=") for field in rows["total"])
    return {key: int(value) for key, value in total.items()}, rows.get("first", [""])[0]


def caught(own, right):
    """shadow_offence.py fails for differences, for sections that serve too few calls and for states that are not
    made. A run that ends without a result catches nothing."""
    if not own:
        return None
    served = [key for key in own if key.startswith("served") or key in ("entries", "made")]
    if own["differences"] != KNOWN:
        return "differences"
    return "count" if any(own[key] < right[key] for key in served) else None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("numbers", nargs="*", type=int)
    parser.add_argument("--fixture", default=FIXTURE)
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args()
    layers = plant()
    numbers = args.numbers or range(1, len(PLANTED) + 1)
    # (fixture, library, the first section with states) of each number. The files of O-e need only its own states.
    jobs = {number: (fixture_of(number) or args.fixture, layers[at], "6" if MUTATIONS[at][0] in (R, T) else "")
            for number in numbers for at in [PLANTED[number - 1][0]]}
    rights, ways, tried = {}, {}, {}

    def right(job):
        own, first = run(0, *job)
        if caught(own, own) or not own:
            raise SystemExit(f"{job[0]} without a mistake: {own}, {first}")
        return own

    def together(job):
        left, found = [number for number in numbers if jobs[number][:2] == job], {}
        while left:
            now, end = run(0, *job, tried=left)
            found.update(now)
            # One that breaks its run gets its own, and the others go on.
            bad = re.search(r"mistake (\d+) leaves", end)
            if not bad:
                break
            left = [number for number in left if number not in found and number != int(bad[1])]
        return found, end

    def plain(number):
        if number in tried:
            return "differences", tried[number]
        own, first = run(number, *jobs[number])
        how = caught(own, rights[jobs[number]]) or ("MISSED" if own else "BROKEN")
        return how, first

    with ThreadPoolExecutor(args.jobs) as pool:
        libraries = sorted({job[:2] for job in jobs.values()})
        for job, (found, end) in zip(libraries, pool.map(together, libraries)):
            tried.update(found)
            print(f"{job[0]}, library {job[1]}: {len(found)} mistakes caught in one run, {end}", flush=True)
        plains = sorted({jobs[number] for number in numbers if number not in tried})
        rights.update(zip(plains, pool.map(right, plains)))
        for number, (how, first) in zip(numbers, pool.map(plain, numbers)):
            at, variant = PLANTED[number - 1]
            file, code = MUTATIONS[at][:2]
            ways[how] = ways.get(how, 0) + 1
            print(f"{number} {how if how.isupper() else 'caught by ' + how} {file} {code[:70]!r}"
                  f"{f' variant {variant}' if variants(MUTATIONS[at]) > 1 else ''}: {first[:300]}", flush=True)
    missed = ways.get("MISSED", 0) + ways.get("BROKEN", 0)
    print(f"{len(numbers) - missed} of {len(numbers)} mistakes caught: {ways}")
    return 1 if missed else 0


if __name__ == "__main__":
    raise SystemExit(main())
