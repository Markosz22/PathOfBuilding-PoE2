//! calcs.defence from Arcane Surge to its end: regeneration, recharge, recoup,
//! damage reduction, movement, avoidance and ailments on the actor. Every
//! function names its Lua lines and keeps their statement order. A modifier can
//! depend on any output, so each output is written before the next query, as in
//! Lua. Breakdowns are not ported: a build that shows them is calculated by Lua.
mod shadow;

use super::data::Static;
use super::names::{
    Ailment, Damage, Field, Name, RECOUPED, REGENERATED, Regen, Resource, condition, field, name,
    source,
};
use super::query::{Calc, Db, FrameId, From, Mod};
use super::tools::{BASE, INC, max, min, mod_, mods, round_to};
use super::{Refuse, Step};
use crate::store::{FLAG, MORE, Value};

#[derive(Clone, Copy)]
pub(crate) struct Actor {
    pub(crate) mod_db: Db,
    /// actor.enemy.modDB
    pub(crate) enemy_db: Db,
    pub(crate) output: FrameId,
    /// actor.partyMembers.output, None without actor.partyMembers. An actor that
    /// is not in the snapshot has to be refused before.
    pub(crate) party_members: Option<FrameId>,
}

pub(crate) struct Recovery<'a> {
    pub(crate) calc: Calc<'a>,
    pub(crate) data: &'static Static,
    pub(crate) actor: Actor,
}

// Queries on modDB without a cfg, and the output. Like those of defence.rs.
impl Recovery<'_> {
    #[inline]
    fn base(&self, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.actor.mod_db, BASE, None, names)
    }
    #[inline]
    fn inc(&self, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.actor.mod_db, INC, None, names)
    }
    #[inline]
    fn more(&self, names: &[Name]) -> Step<f64> {
        self.calc.more(self.actor.mod_db, None, names)
    }
    #[inline]
    fn mod_(&self, names: &[Name]) -> Step<f64> {
        mod_(&self.calc, self.actor.mod_db, None, names)
    }
    #[inline]
    fn flag(&self, name: Name) -> Step<bool> {
        let set = self.calc.flag(self.actor.mod_db, None, &[name])?;
        Ok(set.truthy())
    }
    /// `modDB:Max(nil, name)`
    #[inline]
    fn max(&self, name: Name) -> Step<Option<f64>> {
        optional(self.calc.max(self.actor.mod_db, None, &[name])?)
    }
    /// `modDB:Override(nil, name)`
    #[inline]
    fn first(&self, name: Name) -> Step<Option<f64>> {
        optional(self.calc.override_(self.actor.mod_db, None, &[name])?)
    }
    #[inline]
    fn out(&self, field: Field) -> Step<f64> {
        self.calc.num(self.actor.output, field)
    }
    /// `output[field] or default`
    #[inline]
    fn out_or(&self, field: Field, default: f64) -> Step<f64> {
        let value = self.calc.out(self.actor.output, field)?;
        value.or(Value::Num(default)).num()
    }
    #[inline]
    fn set(&mut self, field: Field, value: impl Into<Value>) -> Step {
        self.calc.set_out(self.actor.output, field, value)
    }
    fn new_mod(&mut self, new: Mod) -> Step {
        self.calc.new_mod(self.actor.mod_db, new)?;
        Ok(())
    }
}

/// Max and Override return a truthy value or nil.
fn optional(value: Value) -> Step<Option<f64>> {
    match value {
        Value::Nil => Ok(None),
        value => value.num().map(Some),
    }
}

/// `isElemental[damageType] and name`
fn if_elemental(damage: Damage, name: Name) -> Name {
    match damage {
        Damage::Fire | Damage::Cold | Damage::Lightning => name,
        Damage::Physical | Damage::Chaos => Name::NIL,
    }
}

impl Recovery<'_> {
    /// CalcDefence.lua 1775-2151. `spell_suppression_chance` is the local of
    /// line 1700, the sum before its override and cap.
    pub(crate) fn recovery_and_avoidance(&mut self, spell_suppression_chance: f64) -> Step {
        self.arcane_surge()?;
        self.recovery_rates()?;
        self.regeneration()?;
        self.energy_shield_recharge()?;
        self.recoup()?;
        self.damage_reduction()?;
        self.movement()?;
        self.recovery_on_block()?;
        self.damage_avoidance()?;
        self.ailment_avoidance(spell_suppression_chance)?;
        self.effects_on_self()?;
        self.ailments_on_self()
    }

    /// CalcDefence.lua 1775-1787
    fn arcane_surge(&mut self) -> Step {
        let db = self.actor.mod_db;
        let affected = condition::AFFECTED_BY_ARCANE_SURGE;
        if !self.calc.condition(db, affected)?.truthy()
            && !self.flag(name::CONDITION_ARCANE_SURGE)?
        {
            return Ok(());
        }
        self.calc.set_condition(db, affected, true)?;
        let effect = self.inc(&[name::ARCANE_SURGE_EFFECT, name::BUFF_EFFECT_ON_SELF])?;
        let effect = 1.0 + effect / 100.0;
        let pool = if self.flag(name::ARCANE_SURGE_LIFE_REGEN)? {
            Resource::Life
        } else {
            Resource::Mana
        };
        let from = From::Text(source::ARCANE_SURGE);
        let regen = self.max(name::ARCANE_SURGE_MANA_REGEN)?.unwrap_or(20.0);
        self.new_mod(Mod::new(name::REGEN[pool], MORE, regen * effect, from))?;
        let speed = self.max(name::ARCANE_SURGE_CAST_SPEED)?.unwrap_or(15.0);
        self.new_mod(Mod {
            flags: self.data.cast,
            ..Mod::new(name::SPEED, INC, speed * effect, from)
        })?;
        let damage = self.max(name::ARCANE_SURGE_DAMAGE)?.unwrap_or(0.0);
        if damage != 0.0 {
            self.new_mod(Mod {
                flags: self.data.spell,
                ..Mod::new(name::DAMAGE, MORE, damage * effect, from)
            })?;
        }
        Ok(())
    }

    /// CalcDefence.lua 1789-1795
    fn recovery_rates(&mut self) -> Step {
        self.set(field::RECOVERY_RATE_MOD[Resource::Life], 1.0)?;
        for resource in RECOUPED {
            if resource == Resource::Life && self.flag(name::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH)? {
                continue;
            }
            let rate = self.mod_(&[name::RECOVERY_RATE[resource]])?;
            self.set(field::RECOVERY_RATE_MOD[resource], rate)?;
        }
        Ok(())
    }

    /// CalcDefence.lua 1797-1875
    fn regeneration(&mut self) -> Step {
        let resources = REGENERATED.into_iter().zip(Regen::ALL);
        for (i, (resource, resource_name)) in resources.clone().enumerate() {
            let later = resources.clone().skip(i + 1);
            let pool = self.out_or(field::RESOURCE[resource], 0.0)?;
            let names = [name::REGEN[resource], name::RECOVERY_RATE[resource]];
            let mut inc = self.inc(&names)?;
            let more = self.more(&names)?;
            let mut regen_rate = 0.0;
            let recovery_rate_mod = self.out_or(field::RECOVERY_RATE_MOD[resource], 1.0)?;
            if self.no_regen(resource)? {
                self.set(field::REGEN[resource], 0.0)?;
            } else {
                if inc != 0.0 {
                    for (other, other_name) in later.clone() {
                        if self.flag(name::REGEN_TO_REGEN[resource][other])? {
                            let from = source::INSTEAD_APPLIES_TO[resource_name][other_name];
                            let from = From::Text(from);
                            self.new_mod(Mod::new(name::REGEN[other], INC, inc, from))?;
                            inc = 0.0;
                        }
                    }
                }
                let base = self.base(&[name::REGEN[resource]])?;
                let percent = self.base(&[name::REGEN_PERCENT[resource]])?;
                let base_regen = base + pool * percent / 100.0;
                let regen = base_regen * (1.0 + inc / 100.0) * more;
                if regen != 0.0 {
                    for (other, other_name) in later {
                        if self.flag(name::REGENERATION_RECOVERS[resource][other])? {
                            let from = source::REGENERATION_RECOVERS[resource_name][other_name];
                            let from = From::Text(from);
                            self.new_mod(Mod::new(name::RECOVERY[other], BASE, regen, from))?;
                        }
                    }
                }
                regen_rate = round_to(regen, 1);
                self.set(field::REGEN[resource], regen_rate)?;
            }
            self.set(field::REGEN_INC[resource], inc)?;

            let base = self.base(&[name::DEGEN[resource]])?;
            let percent = self.base(&[name::DEGEN_PERCENT[resource]])?;
            let base_degen = base + pool * percent / 100.0;
            let degen_rate = if base_degen > 0.0 {
                base_degen * self.mod_(&[name::DEGEN[resource]])?
            } else {
                0.0
            };
            self.set(field::DEGEN[resource], degen_rate)?;
            let recovery_rate = self.base(&[name::RECOVERY[resource]])? * recovery_rate_mod;
            self.set(field::RECOVERY[resource], recovery_rate)?;
            let overflow = self.base(&[name::OVERFLOW_RECOVERY[resource]])?;
            if self.flag(name::UNAFFECTED_BY_REGEN[resource])? {
                regen_rate = 0.0;
            }
            let field = field::REGEN_RECOVERY[resource];
            let mut total = regen_rate - degen_rate + recovery_rate + overflow;
            self.set(field, total)?;
            if resource == Resource::Life && self.flag(name::ZEALOTS_OATH)? && total > 0.0 {
                let to = name::OVERFLOW_RECOVERY[Resource::EnergyShield];
                let from = From::Text(source::ZEALOTS_OATH);
                self.new_mod(Mod::new(to, BASE, total - recovery_rate, from))?;
                total = 0.0;
                self.set(field, total)?;
            }
            if total > 0.0 {
                let from = From::Text(source::REGEN[resource_name]);
                self.new_mod(Mod::new(
                    name::CONDITION_CAN_GAIN[resource],
                    FLAG,
                    true,
                    from,
                ))?;
            }
            let percent = if pool > 0.0 {
                round_to(total / pool * 100.0, 1)
            } else {
                0.0
            };
            self.set(field::REGEN_PERCENT[resource], percent)?;
        }
        Ok(())
    }
    fn no_regen(&self, resource: Resource) -> Step<bool> {
        Ok(self.flag(name::NO_REGEN[resource])? || self.flag(name::CANNOT_GAIN[resource])?)
    }

    /// CalcDefence.lua 1877-1937
    fn energy_shield_recharge(&mut self) -> Step {
        // `Flag and not Flag` is nil if the first one is.
        let to_life = if self.flag(name::ENERGY_SHIELD_RECHARGE_APPLIES_TO_LIFE)? {
            (!self.flag(name::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH)?).into()
        } else {
            Value::Nil
        };
        self.set(field::ENERGY_SHIELD_RECHARGE_APPLIES_TO_LIFE, to_life)?;
        let shield = Resource::EnergyShield;
        let to_shield = !(self.flag(name::NO_ENERGY_SHIELD_RECHARGE)?
            || self.flag(name::CANNOT_GAIN[shield])?);
        let field = field::ENERGY_SHIELD_RECHARGE_APPLIES_TO_ENERGY_SHIELD;
        self.set(field, to_shield)?;
        if !to_life.truthy() && !to_shield {
            return self.set(field::ENERGY_SHIELD_RECHARGE, 0.0);
        }
        let inc = self.inc(&[name::ENERGY_SHIELD_RECHARGE])?;
        let more = self.more(&[name::ENERGY_SHIELD_RECHARGE])?;
        for (applies, resource, field) in [
            (to_life.truthy(), Resource::Life, field::LIFE_RECHARGE),
            (to_shield, shield, field::ENERGY_SHIELD_RECHARGE),
        ] {
            if applies {
                let base = self.out(field::RESOURCE[resource])?;
                let base = base * self.data.energy_shield_recharge_base;
                let recharge = base * (1.0 + inc / 100.0) * more;
                let rate = self.out(field::RECOVERY_RATE_MOD[resource])?;
                self.set(field, round_to(recharge * rate, 1))?;
            }
        }
        let faster = [name::ENERGY_SHIELD_RECHARGE_FASTER];
        let base = match self.first(name::ENERGY_SHIELD_RECHARGE_BASE)? {
            Some(base) => base,
            None => self.data.energy_shield_recharge_delay + self.base(&faster)?,
        };
        let delay = base / (1.0 + self.inc(&faster)? / 100.0);
        self.set(field::ENERGY_SHIELD_RECHARGE_DELAY, delay)
    }

    /// CalcDefence.lua 1939-1993
    fn recoup(&mut self) -> Step {
        self.set(field::ANY_RECOUP, 0.0)?;
        let shield = Resource::EnergyShield;
        for resource in RECOUPED {
            let recoup = self.base(&[name::RECOUP[resource]])?;
            self.calc_recoup(recoup, resource, field::RECOUP[resource])?;
            self.add_to_shield_recoup(recoup, resource, name::RECOUP[shield])?;
        }
        for resource in RECOUPED {
            for damage in Damage::ALL {
                let recoup = self.base(&[name::DAMAGE_RECOUP[damage][resource]])?;
                self.calc_recoup(recoup, resource, field::DAMAGE_RECOUP[damage][resource])?;
                self.add_to_shield_recoup(recoup, resource, name::DAMAGE_RECOUP[damage][shield])?;
            }
        }
        for resource in RECOUPED {
            if self.no_regen(resource)? {
                continue;
            }
            let recoup = self.base(&[name::PSEUDO_RECOUP[resource]])?;
            if recoup > 0.0 {
                let duration = self.base(&[name::PSEUDO_RECOUP_DURATION[resource]])?;
                self.set(field::PSEUDO_RECOUP_DURATION[resource], duration)?;
                if duration == 0.0 {
                    self.set(field::PSEUDO_RECOUP_DURATION[resource], 4.0)?;
                }
                let inc = self.inc(&[name::REGEN[resource]])?;
                let more = self.more(&[name::REGEN[resource]])?;
                let rate = self.out(field::RECOVERY_RATE_MOD[resource])?;
                let recoup = recoup * (1.0 + inc / 100.0) * more * rate;
                self.set(field::PSEUDO_RECOUP[resource], recoup)?;
                self.add_to_any_recoup(recoup)?;
            }
        }
        Ok(())
    }
    /// CalcDefence.lua 903-917, calcRecoup. The caller has the field of
    /// `damageType .. recoupType .. "Recoup"`.
    fn calc_recoup(&mut self, recoup: f64, resource: Resource, field: Field) -> Step {
        let recoup = recoup * self.out(field::RECOVERY_RATE_MOD[resource])?;
        self.set(field, recoup)?;
        self.add_to_any_recoup(recoup)
    }
    fn add_to_any_recoup(&mut self, recoup: f64) -> Step {
        let any = self.out(field::ANY_RECOUP)?;
        self.set(field::ANY_RECOUP, any + recoup)
    }
    /// CalcDefence.lua 1947-1950 and 1958-1961, Sacrosanctum
    fn add_to_shield_recoup(&mut self, recoup: f64, resource: Resource, to: Name) -> Step {
        let flag = name::ADD_RECOUP_TO_ENERGY_SHIELD[resource];
        if self.flag(flag)? {
            let db = self.actor.mod_db;
            let rows = self.calc.tabulate(db, Some(FLAG), None, &[flag])?;
            // Tabulate leaves out a flag with the value 0. Flag does not.
            let Some(&(_, row)) = rows.first() else {
                return Err(Refuse::Raises("attempt to index a nil value"));
            };
            let new = Mod::new(to, BASE, recoup, From::Row(row));
            self.calc.replace_mod(db, new)?;
        }
        Ok(())
    }

    /// CalcDefence.lua 1995-1998
    fn damage_reduction(&mut self) -> Step {
        let cap = self.max(name::DAMAGE_REDUCTION_MAX)?;
        let cap = cap.unwrap_or(self.data.damage_reduction_cap);
        self.set(field::DAMAGE_REDUCTION_MAX, cap)?;
        let name = name::ARMOUR_APPLIES_TO_DAMAGE_TAKEN[Damage::Physical];
        self.new_mod(Mod::new(name, BASE, 100.0, From::Nothing))?;
        self.damage_reductions()
    }
    /// CalcDefence.lua 46-61, calcs.damageReductions. A copy of the function in
    /// defence.rs.
    fn damage_reductions(&mut self) -> Step {
        for damage in Damage::ALL {
            let cap = self.max(name::DAMAGE_REDUCTION_MAX_OF[damage])?;
            let cap = cap.unwrap_or(self.data.damage_reduction_cap);
            let cap = min(cap, self.out(field::DAMAGE_REDUCTION_MAX)?);
            self.set(field::DAMAGE_REDUCTION_MAX_OF[damage], cap)?;

            let base = self.base(&[
                name::DAMAGE_REDUCTION[damage],
                if_elemental(damage, name::ELEMENTAL_DAMAGE_REDUCTION),
            ])?;
            let type_max = min(max(0.0, base), cap);
            let global_max = min(type_max, cap);
            self.set(field::BASE_DAMAGE_REDUCTION[damage], global_max)?;

            let when_hit = self.base(&[name::DAMAGE_REDUCTION_WHEN_HIT[damage]])?;
            let type_max = min(global_max + when_hit, cap);
            let global_max = min(type_max, cap);
            self.set(field::BASE_DAMAGE_REDUCTION_WHEN_HIT[damage], global_max)?;
        }
        Ok(())
    }

    /// CalcDefence.lua 2000-2021
    fn movement(&mut self) -> Step {
        let speed = match self.first(name::MOVEMENT_SPEED)? {
            Some(speed) => speed,
            None => match self.speed_of_linked_players()? {
                Value::Nil | Value::False => {
                    let base = self.base(&[name::MOVEMENT_SPEED])?;
                    round_to((1.0 + base) * self.mod_(&[name::MOVEMENT_SPEED])?, 3)
                }
                speed => speed.num()?,
            },
        };
        self.set(field::MOVEMENT_SPEED_MOD, speed)?;
        if self.flag(name::MOVEMENT_SPEED_CANNOT_BE_BELOW_BASE)? {
            let speed = self.out(field::MOVEMENT_SPEED_MOD)?;
            self.set(field::MOVEMENT_SPEED_MOD, max(speed, 1.0))?;
        }
        let speed = self.out(field::MOVEMENT_SPEED_MOD)? * self.out(field::ACTION_SPEED_MOD)?;
        self.set(field::EFFECTIVE_MOVEMENT_SPEED_MOD, round_to(speed, 3))?;

        let enemy = self.actor.enemy_db;
        if self.calc.flag(enemy, None, &[name::BLIND])?.truthy() {
            let names = [name::BLIND_EFFECT, name::BUFF_EFFECT_ON_SELF];
            let effect = mod_(&self.calc, enemy, None, &names)?;
            self.set(field::BLIND_EFFECT_MOD, effect * 100.0)?;
        }

        let base = self.base(&[name::WEAPON_SWAP_SPEED])?;
        self.set(field::WEAPON_SWAP_SPEED, base)?;
        let speed = self.mod_(&[name::WEAPON_SWAP_SPEED])?;
        self.set(field::WEAPON_SWAP_SPEED_MOD, speed)?;
        self.set(field::WEAPON_SWAP_SPEED, base / speed)
    }
    /// `modDB:Flag(nil, "MovementSpeedEqualHighestLinkedPlayers") and
    /// actor.partyMembers.output.MovementSpeedMod`
    fn speed_of_linked_players(&self) -> Step<Value> {
        if !self.flag(name::MOVEMENT_SPEED_EQUAL_HIGHEST_LINKED_PLAYERS)? {
            return Ok(Value::Nil);
        }
        match self.actor.party_members {
            Some(output) => self.calc.out(output, field::MOVEMENT_SPEED_MOD),
            None => Err(Refuse::Raises("attempt to index field 'partyMembers'")),
        }
    }

    /// CalcDefence.lua 2023-2037
    fn recovery_on_block(&mut self) -> Step {
        self.set(field::LIFE_ON_BLOCK, 0.0)?;
        self.set(field::LIFE_ON_SUPPRESS, 0.0)?;
        let life = !self.flag(name::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH)?;
        for (recovers, name, field) in [
            (life, name::LIFE_ON_BLOCK, field::LIFE_ON_BLOCK),
            (life, name::LIFE_ON_SUPPRESS, field::LIFE_ON_SUPPRESS),
            (true, name::MANA_ON_BLOCK, field::MANA_ON_BLOCK),
            (true, name::WARD_ON_BLOCK, field::WARD_ON_BLOCK),
            (
                true,
                name::ENERGY_SHIELD_ON_BLOCK,
                field::ENERGY_SHIELD_ON_BLOCK,
            ),
            (
                true,
                name::ENERGY_SHIELD_ON_SPELL_BLOCK,
                field::ENERGY_SHIELD_ON_SPELL_BLOCK,
            ),
            (
                true,
                name::ENERGY_SHIELD_ON_SUPPRESS,
                field::ENERGY_SHIELD_ON_SUPPRESS,
            ),
        ] {
            if recovers {
                let amount = self.base(&[name])?;
                self.set(field, amount)?;
            }
        }
        Ok(())
    }

    /// CalcDefence.lua 2039-2057
    fn damage_avoidance(&mut self) -> Step {
        let cap = self.data.avoid_chance_cap;
        self.set(field::SPECIFIC_TYPE_AVOIDANCE, false)?;
        for damage in Damage::ALL {
            let chance = min(self.base(&[name::AVOID_DAMAGE_CHANCE[damage]])?, cap);
            self.set(field::AVOID_DAMAGE_CHANCE[damage], chance)?;
            if chance > 0.0 {
                self.set(field::SPECIFIC_TYPE_AVOIDANCE, true)?;
            }
        }
        let chance = min(self.base(&[name::AVOID_PROJECTILES_CHANCE])?, cap);
        self.set(field::AVOID_PROJECTILES_CHANCE, chance)?;
        let chance = self.base(&[name::AVOID_ALL_DAMAGE_FROM_HITS_CHANCE])?;
        self.set(field::AVOID_ALL_DAMAGE_FROM_HITS_CHANCE, min(chance, cap))?;
        let chance = self.avoid_chance(name::BLIND_IMMUNE, name::AVOID_BLIND)?;
        self.set(field::BLIND_AVOID_CHANCE, chance)?;
        let chance = self.avoid_chance(name::IMPALE_IMMUNE, name::AVOID_IMPALE)?;
        self.set(field::IMPALE_AVOID_CHANCE, chance)?;
        for (name, field) in [
            (
                name::CORRUPTED_BLOOD_IMMUNE,
                field::CORRUPTED_BLOOD_IMMUNITY,
            ),
            (name::MAIM_IMMUNE, field::MAIM_IMMUNITY),
            (name::HINDER_IMMUNE, field::HINDER_IMMUNITY),
            (name::KNOCKBACK_IMMUNE, field::KNOCKBACK_IMMUNITY),
        ] {
            // True or nil
            let immune = self.calc.flag(self.actor.mod_db, None, &[name])?;
            self.set(field, immune)?;
        }
        Ok(())
    }
    /// `modDB:Flag(nil, immune) and 100 or m_min(modDB:Sum("BASE", nil, avoid), 100)`
    fn avoid_chance(&self, immune: Name, avoid: Name) -> Step<f64> {
        if self.flag(immune)? {
            return Ok(100.0);
        }
        Ok(min(self.base(&[avoid])?, 100.0))
    }

    /// CalcDefence.lua 2059-2106
    fn ailment_avoidance(&mut self, spell_suppression_chance: f64) -> Step {
        if self.flag(name::SPELL_SUPPRESSION_APPLIES_TO_AILMENT_AVOIDANCE)? {
            let percent = name::SPELL_SUPPRESSION_APPLIES_TO_AILMENT_AVOIDANCE_PERCENT;
            let percent = self.base(&[percent])? / 100.0;
            let avoid = (percent * spell_suppression_chance).floor();
            let from = From::Text(source::ANCESTRAL_VISION);
            self.new_mod(Mod::new(name::AVOID_ELEMENTAL_AILMENTS, BASE, avoid, from))?;
        }
        let shock_to_all = name::SHOCK_AVOID_APPLIES_TO_ELEMENTAL_AILMENTS;
        let avoid_shock = [name::AVOID_AILMENT[Ailment::Shock]];
        if self.flag(shock_to_all)? {
            let base = self.base(&avoid_shock)?;
            if base != 0.0 {
                let to = name::AVOID_SHOCK_APPLIES_TO_ELEMENTAL_AILMENTS;
                let from = From::Text(source::STORMSHROUD);
                self.new_mod(Mod::new(to, BASE, base, from))?;
            }
        }

        let db = self.actor.mod_db;
        self.ailment_threshold()?;
        for &ailment in &self.data.non_elemental_ailment_type_list {
            let chance = if self.flag(name::AILMENT_IMMUNE[ailment])? {
                100.0
            } else {
                let avoid = self.base(&[name::AVOID_AILMENT[ailment], name::AVOID_AILMENTS])?;
                min(avoid, 100.0).floor()
            };
            self.set(field::AILMENT_AVOID_CHANCE[ailment], chance)?;
        }
        for &ailment in &self.data.elemental_ailment_type_list {
            let shock_applies = self.flag(shock_to_all)? && ailment != Ailment::Shock;
            let immune = [
                name::AILMENT_IMMUNE[ailment],
                name::ELEMENTAL_AILMENT_IMMUNE,
            ];
            let chance = if self.calc.flag(db, None, &immune)?.truthy() {
                100.0
            } else {
                let mut avoid = self.base(&[
                    name::AVOID_AILMENT[ailment],
                    name::AVOID_AILMENTS,
                    name::AVOID_ELEMENTAL_AILMENTS,
                ])?;
                if shock_applies {
                    avoid += self.base(&avoid_shock)?;
                }
                min(avoid, 100.0).floor()
            };
            self.set(field::AILMENT_AVOID_CHANCE[ailment], chance)?;
        }
        Ok(())
    }

    /// CalcDefence.lua 2073-2099
    fn ailment_threshold(&mut self) -> Step {
        let names = [name::AILMENT_THRESHOLD];
        let base = self.base(&names)?;
        let (inc, more) = mods(&self.calc, self.actor.mod_db, None, &names)?;
        let will = self.flag(name::INDOMITABLE_WILL)?;
        // `useMana and output.Mana or output.EnergyShield`
        let mut pool = Value::Nil;
        if will {
            pool = self
                .calc
                .out(self.actor.output, field::RESOURCE[Resource::Mana])?;
        }
        if !pool.truthy() {
            let shield = field::RESOURCE[Resource::EnergyShield];
            pool = self.calc.out(self.actor.output, shield)?;
        }
        let percent = self.base(&[name::AILMENT_THRESHOLD_FROM_ENERGY_SHIELD])?;
        let added = (pool.num()? * percent / 100.0).floor();
        self.set(field::AILMENT_THRESHOLD, (base + added) * inc * more)
    }

    /// CalcDefence.lua 2108-2123
    fn effects_on_self(&mut self) -> Step {
        let curse = self.avoid_chance(name::CURSE_IMMUNE, name::AVOID_CURSE)?;
        self.set(field::CURSE_AVOID_CHANCE, curse)?;
        let silence = if self.flag(name::SILENCE_IMMUNE)? {
            100.0
        } else {
            curse
        };
        self.set(field::SILENCE_AVOID_CHANCE, silence)?;
        let reduction = min(self.base(&[name::REDUCE_CRIT_EXTRA_DAMAGE])?, 100.0);
        self.set(field::CRIT_EXTRA_DAMAGE_REDUCTION, reduction)?;
        let light = self.mod_(&[name::LIGHT_RADIUS])?;
        self.set(field::LIGHT_RADIUS_MOD, light)?;
        let effect = self.percent_of(&[name::CURSE_EFFECT_ON_SELF])?;
        self.set(field::CURSE_EFFECT_ON_SELF, max(effect, 0.0))?;
        let effect = self.percent_of(&[name::EXPOSURE_EFFECT_ON_SELF])?;
        self.set(field::EXPOSURE_EFFECT_ON_SELF, effect)?;
        let effect = self.percent_of(&[name::WITHER_EFFECT_ON_SELF])?;
        self.set(field::WITHER_EFFECT_ON_SELF, effect)?;

        let rate = self.base(&[name::SELF_DEBUFF_EXPIRATION_RATE])?;
        self.set(field::DEBUFF_EXPIRATION_RATE, rate)?;
        let factor = 10000.0 / (100.0 + rate);
        self.set(field::DEBUFF_EXPIRATION_MODIFIER, factor)?;
        self.set(field::SHOW_DEBUFF_EXPIRATION_MODIFIER, factor != 100.0)?;
        let blind = self.percent_of(&[name::SELF_BLIND_DURATION])? * factor / 100.0;
        self.set(field::SELF_BLIND_DURATION, blind)
    }
    /// `modDB:More(nil, ...) * (100 + modDB:Sum("INC", nil, ...))`
    fn percent_of(&self, names: &[Name]) -> Step<f64> {
        let more = self.more(names)?;
        Ok(more * (100.0 + self.inc(names)?))
    }

    /// CalcDefence.lua 2125-2151
    fn ailments_on_self(&mut self) -> Step {
        let ignite_to_all = name::IGNITE_DURATION_APPLIES_TO_ELEMENTAL_AILMENTS;
        let ignite = [name::SELF_DURATION[Ailment::Ignite]];
        if self.flag(ignite_to_all)? {
            let (inc, more) = (self.inc(&ignite)?, self.more(&ignite)?);
            let to = name::SELF_IGNITE_DURATION_TO_ELEMENTAL_AILMENTS;
            let from = From::Text(source::FIRESONG);
            if inc != 0.0 {
                self.new_mod(Mod::new(to, INC, inc, from))?;
            }
            if more != 1.0 {
                self.new_mod(Mod::new(to, MORE, more, from))?;
            }
        }
        for &ailment in &self.data.non_elemental_ailment_type_list {
            let names = [name::SELF_DURATION[ailment], name::SELF_AILMENT_DURATION];
            let more = self.more(&names)?;
            let inc = (100.0 + self.inc(&names)?) * 100.0;
            let duration = inc * more / self.expiration(ailment)?;
            self.set(field::SELF_DURATION[ailment], duration)?;
        }
        for &ailment in &self.data.elemental_ailment_type_list {
            let ignite_applies = self.flag(ignite_to_all)? && ailment != Ailment::Ignite;
            let names = [
                name::SELF_DURATION[ailment],
                name::SELF_AILMENT_DURATION,
                name::SELF_ELEMENTAL_AILMENT_DURATION,
            ];
            let mut more = self.more(&names)?;
            if ignite_applies {
                more *= self.more(&ignite)?;
            }
            let mut inc = 100.0 + self.inc(&names)?;
            if ignite_applies {
                inc += self.inc(&ignite)?;
            }
            let duration = more * (inc * 100.0) / self.expiration(ailment)?;
            self.set(field::SELF_DURATION[ailment], duration)?;
        }
        for &ailment in &self.data.ailment_type_list {
            let effect = self.mod_(&[name::SELF_EFFECT[ailment]])?;
            let db = if self.flag(name::CONDITION_AILMENT_ON_SELF[ailment])? {
                self.actor.mod_db
            } else {
                self.actor.enemy_db
            };
            let names = [
                name::ENEMY_AILMENT_MAGNITUDE[ailment],
                name::AILMENT_MAGNITUDE,
            ];
            let magnitude = mod_(&self.calc, db, None, &names)?;
            self.set(field::SELF_EFFECT[ailment], effect * magnitude * 100.0)?;
        }
        Ok(())
    }
    /// `100 + output.DebuffExpirationRate + modDB:Sum("BASE", nil, ...)`
    fn expiration(&self, ailment: Ailment) -> Step<f64> {
        let rate = self.out(field::DEBUFF_EXPIRATION_RATE)?;
        Ok(100.0 + rate + self.base(&[name::SELF_EXPIRATION_RATE[ailment]])?)
    }
}
