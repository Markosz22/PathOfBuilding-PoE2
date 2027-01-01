//! calcs.defence from the effective block chances to the reservation: resource
//! conversion, evasion, deflection, suppression and dodge. The rules at the top
//! of defence.rs hold here too.
//!
//! Not ported, because only the breakdown uses them: the increases and factors
//! of a slot next to the gear sums, and the sums of global base values.
use super::cfg::CfgId;
use super::data::Static;
use super::defence::{Branch, Defence, deflect_chance, monster_hit_chance};
use super::names::{Block, CONVERTED, Damage, Field, Name, Resource, Slot, field, name, source};
use super::query::{Db, From, Mod, Tags};
use super::tools::{BASE, INC, max, min, mod_, mods, round, square, val};
use super::{Refuse, Step};
use crate::store::{FLAG, Value};

/// `mods` of resourceTypes, in the order of `CONVERTED`
const MODS: [&[Name]; 6] = [
    &[name::ARMOUR, name::ARMOUR_AND_EVASION, name::DEFENCES],
    &[name::EVASION, name::ARMOUR_AND_EVASION, name::DEFENCES],
    &[name::ENERGY_SHIELD, name::DEFENCES],
    &[name::LIFE],
    &[name::MANA],
    &[name::WARD, name::DEFENCES],
];

/// `defence` of resourceTypes
fn is_defence(resource: Resource) -> bool {
    !matches!(resource, Resource::Life | Resource::Mana)
}

/// One entry of the result of calcs.convertResources
#[derive(Clone, Copy, Default)]
struct Converted {
    per_slot: [f64; Slot::ALL.len()],
    global: f64,
    total: f64,
    rate: [f64; CONVERTED.len()],
    total_conversion: f64,
}

/// What a FLAG modifier turns into an increase
type FromResist = (Name, Name, Field, Branch);

fn increases_from_resists() -> [FromResist; 9] {
    let total = |damage: Damage| field::RESIST_TOTAL[damage];
    let over_cap = |damage: Damage| field::RESIST_OVER_CAP[damage];
    let (fire, cold) = (Damage::Fire, Damage::Cold);
    let (lightning, chaos) = (Damage::Lightning, Damage::Chaos);
    [
        (
            name::ENERGY_SHIELD_INCREASED_BY_OVERCAPPED_COLD_RES,
            name::ENERGY_SHIELD,
            over_cap(cold),
            Branch::EnergyShieldByOvercappedCold,
        ),
        (
            name::ENERGY_SHIELD_INCREASED_BY_UNCAPPED_COLD_RES,
            name::ENERGY_SHIELD,
            total(cold),
            Branch::EnergyShieldByUncappedCold,
        ),
        (
            name::ARMOUR_INCREASED_BY_UNCAPPED_FIRE_RES,
            name::ARMOUR,
            total(fire),
            Branch::ArmourByUncappedFire,
        ),
        (
            name::ARMOUR_INCREASED_BY_OVERCAPPED_FIRE_RES,
            name::ARMOUR,
            over_cap(fire),
            Branch::ArmourByOvercappedFire,
        ),
        (
            name::EVASION_RATING_INCREASED_BY_UNCAPPED_COLD_RES,
            name::EVASION,
            total(cold),
            Branch::EvasionByUncappedCold,
        ),
        (
            name::EVASION_RATING_INCREASED_BY_UNCAPPED_LIGHTNING_RES,
            name::EVASION,
            total(lightning),
            Branch::EvasionByUncappedLightning,
        ),
        (
            name::EVASION_RATING_INCREASED_BY_OVERCAPPED_COLD_RES,
            name::EVASION,
            over_cap(cold),
            Branch::EvasionByOvercappedCold,
        ),
        (
            name::EVASION_RATING_INCREASED_BY_OVERCAPPED_LIGHTNING_RES,
            name::EVASION,
            over_cap(lightning),
            Branch::EvasionByOvercappedLightning,
        ),
        (
            name::AILMENT_THRESHOLD_INCREASED_BY_UNCAPPED_CHAOS_RES,
            name::AILMENT_THRESHOLD,
            total(chaos),
            Branch::AilmentThresholdByUncappedChaos,
        ),
    ]
}

impl Defence<'_> {
    /// CalcDefence.lua 1256-1773. Returns the local spellSuppressionChance, which
    /// the avoidance of ailments reads again.
    pub(crate) fn primary_defences(&mut self) -> Step<f64> {
        self.effective_block()?;
        self.recharge_and_resist_increases()?;
        // For modifiers that depend on the pools
        self.do_actor_life_mana_spirit()?;
        let gear = self.gear()?;
        self.resources()?;
        self.after_conversion(gear)?;
        let accuracy = self.enemy_accuracy()?;
        self.evade(accuracy)?;
        self.deflect(accuracy)?;
        let suppression = self.suppression()?;
        self.dodge()?;
        self.enemy_skill_time()?;
        self.do_actor_life_mana_spirit()?;
        self.do_actor_life_mana_spirit_reservation()?;
        self.do_actor_nightguard()?;
        Ok(suppression)
    }

    // Queries on enemyDB without a cfg

    fn enemy_base(&self, name: Name) -> Step<f64> {
        self.calc.sum(self.actor.enemy_db, BASE, None, &[name])
    }
    fn enemy_flag(&self, name: Name, branch: Branch) -> Step<bool> {
        let set = self.calc.flag(self.actor.enemy_db, None, &[name])?;
        Ok(self.reach_if(set.truthy(), branch))
    }

    /// The loop on `luck`, which squares a chance or its complement. Lua would
    /// never leave it for a number that is not a power of 2.
    fn apply_luck(&mut self, field: Field, mut luck: f64) -> Step {
        let power_of_two = luck.is_normal() && luck > 0.0 && luck.to_bits() << 12 == 0;
        if !power_of_two {
            return Err(Refuse::Unsupported("luck is not a power of 2"));
        }
        while luck != 1.0 {
            let chance = self.out(field)?;
            if luck > 1.0 {
                luck /= 2.0;
                self.set(field, (1.0 - square(1.0 - chance / 100.0)?) * 100.0)?;
            } else {
                luck *= 2.0;
                self.set(field, chance / 100.0 * chance)?;
            }
        }
        Ok(())
    }
    /// `luck` before that loop
    fn luck(&self, lucky: (Name, Branch), unlucky: (Name, Branch)) -> Step<f64> {
        let mut luck = 1.0;
        if self.build.env.mode_effective.0.truthy() {
            let factor = |set| if set { 2.0 } else { 1.0 };
            luck = luck * factor(self.flag_branch(lucky.0, lucky.1)?)
                / factor(self.flag_branch(unlucky.0, unlucky.1)?);
        }
        let worst_of = self.build.env.ehp_unlucky_worst_of.unwrap_or(1.0);
        self.reach_if(worst_of != 1.0, Branch::UnluckyWorstOf);
        Ok(luck / worst_of)
    }

    /// CalcDefence.lua 1256-1281
    fn effective_block(&mut self) -> Step {
        let effective = self.build.env.mode_effective.0.truthy();
        for block in Block::ALL {
            let chance = self.out(field::BLOCK[block])?;
            let field = field::EFFECTIVE_BLOCK[block];
            let chance = if effective {
                let reduced = self.enemy_base(name::REDUCE_ENEMY_BLOCK)?;
                self.reach_if(reduced != 0.0, Branch::ReduceEnemyBlock);
                max(chance - reduced, 0.0)
            } else {
                self.reach(Branch::BlockNotEffective);
                chance
            };
            self.set(field, chance)?;
            let luck = self.luck(
                (name::IS_LUCKY[block], Branch::BlockIsLucky),
                (name::IS_UNLUCKY[block], Branch::BlockIsUnlucky),
            )?;
            self.apply_luck(field, luck)?;
        }
        let of = |block| self.out(field::EFFECTIVE_BLOCK[block]);
        let sum = of(Block::Attack)?
            + of(Block::Projectile)?
            + of(Block::Spell)?
            + of(Block::SpellProjectile)?;
        self.set(field::EFFECTIVE_AVERAGE_BLOCK_CHANCE, sum / 4.0)?;
        let effect = 100.0 - self.base(&[name::BLOCK_EFFECT])?;
        self.set(field::BLOCK_EFFECT, effect)?;
        self.reach_if(effect != 100.0, Branch::BlockEffect);
        if effect != 0.0 {
            self.set(field::SHOW_BLOCK_EFFECT, true)?;
            self.set(field::DAMAGE_TAKEN_ON_BLOCK, 100.0 - effect)?;
        } else {
            self.reach(Branch::NoBlockEffect);
        }
        Ok(())
    }

    /// CalcDefence.lua 1283-1375
    fn recharge_and_resist_increases(&mut self) -> Step {
        let db = self.actor.mod_db;
        let flag = name::ARMOUR_APPLIES_TO_ENERGY_SHIELD_RECHARGE;
        if self.flag_branch(flag, Branch::ArmourToRecharge)? {
            let improved = self.max(name::IMPROVED_ARMOUR_APPLIES_TO_ENERGY_SHIELD_RECHARGE)?;
            self.reach_if(improved.is_some(), Branch::ImprovedArmourToRecharge);
            let multiplier = improved.unwrap_or(100.0) / 100.0;
            let names = MODS[0];
            for (_, row) in self.calc.tabulate(db, Some(INC), None, names)? {
                let own = self.calc.row(row);
                self.reach_if(!own.tags.is_empty(), Branch::ConvertedTags);
                let new = Mod {
                    flags: own.flags,
                    keywords: own.keywords,
                    tags: Tags::Converted {
                        row,
                        multiplier,
                        minion_mods: false,
                    },
                    ..Mod::new(
                        name::ENERGY_SHIELD_RECHARGE,
                        INC,
                        (own.value.num()? * multiplier).floor(),
                        From::Row(row),
                    )
                };
                self.calc.new_mod(db, new)?;
            }
        }
        for (flag, from, to, branch) in [
            (
                name::MOVEMENT_SPEED_APPLIES_TO_ENERGY_SHIELD_RECHARGE,
                name::MOVEMENT_SPEED,
                name::ENERGY_SHIELD_RECHARGE,
                Branch::MovementSpeedToRecharge,
            ),
            (
                name::MANA_REGEN_APPLIES_TO_ENERGY_SHIELD_RECHARGE,
                name::REGEN[Resource::Mana],
                name::ENERGY_SHIELD_RECHARGE,
                Branch::ManaRegenToRecharge,
            ),
            (
                name::LIFE_REGEN_APPLIES_TO_MANA_REGEN,
                name::REGEN[Resource::Life],
                name::REGEN[Resource::Mana],
                Branch::LifeRegenToManaRegen,
            ),
        ] {
            if self.flag_branch(flag, branch)? {
                let cfg = Some(self.actor.empty_cfg);
                for (_, row) in self.calc.tabulate(db, Some(INC), cfg, &[from])? {
                    let own = self.calc.row(row);
                    self.reach_if(!own.tags.is_empty(), Branch::CopiedTags);
                    let new = Mod {
                        flags: own.flags,
                        keywords: own.keywords,
                        tags: Tags::Of(row),
                        ..Mod::new(to, INC, own.value, From::Row(row))
                    };
                    self.calc.new_mod(db, new)?;
                }
            }
        }
        for (flag, to, resist, branch) in increases_from_resists() {
            if self.flag_branch(flag, branch)? {
                let rows = self.calc.tabulate(db, Some(FLAG), None, &[flag])?;
                if let Some(&(_, row)) = rows.first() {
                    let new = Mod::new(to, INC, self.out(resist)?, From::Row(row));
                    self.calc.new_mod(db, new)?;
                }
            }
        }
        Ok(())
    }

    /// CalcDefence.lua 1381-1480, the sums of the items: Ward, Energy Shield,
    /// Armour and Evasion
    fn gear(&self) -> Step<[f64; 4]> {
        let mut gear = [0.0; 4];
        for (slot, item) in Slot::ALL.into_iter().zip(&self.build.armour) {
            if !item.armour_data.0.truthy() {
                continue;
            }
            let body = slot == Slot::BodyArmour;
            let [mut armour, mut evasion, mut energy_shield, _, _, mut ward] = item.base;
            let double = name::DOUBLE_BODY_ARMOUR_DEFENCE;
            let double = body && self.flag_branch(double, Branch::GearDoubleBodyArmour)?;
            if ward > 0.0 {
                self.reach(Branch::GearWard);
                if double {
                    ward *= 2.0;
                }
                gear[0] += ward;
            }
            if energy_shield > 0.0 {
                if double {
                    energy_shield *= 2.0;
                }
                if self.flag_branch(name::ENERGY_SHIELD_TO_WARD, Branch::EnergyShieldToWard)?
                    || !self.flag_branch(
                        name::CONVERT_ARMOUR_ES_TO_LIFE,
                        Branch::ConvertArmourEnergyShieldToLife,
                    )?
                {
                    gear[1] += energy_shield;
                }
            }
            let mut unbreakable = false;
            let mut kept = None;
            if body && (armour > 0.0 || evasion > 0.0) {
                unbreakable = self.flag_branch(name::UNBREAKABLE, Branch::GearUnbreakable)?;
                let flag = name::CONVERT_BODY_ARMOUR_ARMOUR_EVASION_TO_WARD;
                if self.flag_branch(flag, Branch::BodyArmourToWard)? {
                    let percent = name::BODY_ARMOUR_ARMOUR_EVASION_TO_WARD_PERCENT;
                    kept = Some(1.0 - self.base(&[percent])? / 100.0);
                }
            }
            if armour > 0.0 {
                if double {
                    armour *= 2.0;
                }
                if unbreakable {
                    armour *= 2.0;
                }
                if let Some(kept) = kept {
                    armour *= kept;
                }
                gear[2] += armour;
            }
            if evasion > 0.0 {
                if double {
                    evasion *= 2.0;
                }
                if unbreakable && self.flag_branch(name::IRON_REFLEXES, Branch::GearIronReflexes)? {
                    evasion *= 2.0;
                }
                if let Some(kept) = kept {
                    evasion *= kept;
                }
                gear[3] += evasion;
            }
        }
        Ok(gear)
    }

    /// CalcDefence.lua 931-1023, calcs.convertResources
    fn convert_resources(&mut self) -> Step<[Converted; CONVERTED.len()]> {
        let mut list = [Converted::default(); CONVERTED.len()];
        for (at, (source, from)) in list.iter_mut().zip(CONVERTED).enumerate() {
            let field = field::RESOURCE[from];
            let value = self.calc.out(self.actor.output, field)?.or(Value::ZERO);
            self.set(field, value)?;
            // Lua asks once per target. Nothing changes between.
            let cannot = name::CANNOT_BE_CONVERTED[from];
            let cannot = self.flag_branch(cannot, Branch::CannotBeConverted)?;
            let mut total = 0.0;
            for (rate, to) in source.rate.iter_mut().zip(CONVERTED) {
                let sum = if cannot {
                    0.0
                } else {
                    self.base(&[name::CONVERT_TO[from][to]])?
                };
                self.reach_if(sum > 100.0, Branch::ConversionRateCap);
                *rate = min(sum, 100.0);
                total += *rate;
            }
            // Upstream means to scale the rates down to 100 as well, but it visits
            // them with ipairs and their keys are names.
            source.total_conversion = if self.reach_if(total > 100.0, Branch::ConversionOver100) {
                100.0
            } else {
                total
            };
            let slots = Slot::ALL.into_iter().zip(&self.build.armour);
            for (base, (slot, item)) in source.per_slot.iter_mut().zip(slots) {
                *base = item.base[at];
                if from == Resource::Ward
                    && slot == Slot::BodyArmour
                    && self.flag(name::DOUBLE_BODY_ARMOUR_DEFENCE)?
                {
                    self.reach_if(*base != 0.0, Branch::DoubleBodyArmourWard);
                    *base *= 2.0;
                }
            }
            source.total = self.base(&[name::TOTAL[from]])?;
        }
        for (at, from) in CONVERTED.into_iter().enumerate() {
            let own = self.calc.override_(self.actor.mod_db, None, MODS[at])?;
            let sum = self.base(MODS[at])? + list[at].global;
            let global = match own {
                Value::Nil => sum,
                own => {
                    self.reach(Branch::GlobalOverride);
                    own.num()?
                }
            };
            let total = list[at].total;
            let left = 100.0 - list[at].total_conversion;
            for (other, to) in CONVERTED.into_iter().enumerate() {
                if from == to {
                    continue;
                }
                let gain = self.base(&[name::GAIN_AS[from][to]])?;
                self.reach_if(gain != 0.0, Branch::GainAs);
                let rate = list[at].rate[other] + gain;
                // No number is not positive either.
                let positive = rate > 0.0;
                if !positive {
                    continue;
                }
                let [mut global_part, mut total_part] =
                    [global, total].map(|base| base * rate / 100.0);
                if is_defence(from) {
                    self.reach(Branch::DefenceConversion);
                    for slot in 0..Slot::ALL.len() {
                        let base = list[at].per_slot[slot];
                        if base > 0.0 {
                            let part = base * rate / 100.0;
                            if is_defence(to) {
                                self.reach(Branch::SlotToSlot);
                                list[other].per_slot[slot] += part;
                            } else {
                                self.reach(Branch::SlotToGlobal);
                                list[other].global += part;
                            }
                            // Again for every target, so the next one gets less.
                            list[at].per_slot[slot] = base * left / 100.0;
                        }
                    }
                } else {
                    self.reach(Branch::PoolToOther);
                    global_part = round(global_part);
                    total_part = round(total_part);
                }
                list[other].global += global_part;
                list[other].total += total_part;
            }
            if is_defence(from) {
                list[at].global = global * left / 100.0;
                list[at].total = total * left / 100.0;
            }
        }
        Ok(list)
    }

    /// calcLib.mods, and `modsInc` of CalcDefence.lua 1540 and 1544
    fn factors(&self, cfg: Option<CfgId>, names: &[Name], with_shield: bool) -> Step<(f64, f64)> {
        let db = self.actor.mod_db;
        let (mut inc, more) = mods(&self.calc, db, cfg, names)?;
        if with_shield {
            inc += self.calc.sum(db, INC, cfg, &[name::ENERGY_SHIELD])? / 100.0;
        }
        Ok((inc, more))
    }

    /// CalcDefence.lua 1532-1550
    fn resources(&mut self) -> Step {
        let db = self.actor.mod_db;
        let to_ward = self.flag(name::ENERGY_SHIELD_TO_WARD)?;
        let converted = self.convert_resources()?;
        for ((resource, base), names) in CONVERTED.into_iter().zip(converted).zip(MODS) {
            if !is_defence(resource) {
                for (name, value) in [
                    (name::EXTRA[resource], base.global),
                    (name::TOTAL[resource], base.total),
                ] {
                    let source = From::Text(source::CONVERSION);
                    self.calc.new_mod(db, Mod::new(name, BASE, value, source))?;
                }
                continue;
            }
            let with_shield = resource == Resource::Ward && to_ward;
            let field = field::RESOURCE[resource];
            // Without tags every cfg has the same factors, as a slot cfg holds only a
            // slotName. With tags Lua's order counts: a tag may read the output.
            let same = self.calc.untagged(db, names)
                && (!with_shield || self.calc.untagged(db, &[name::ENERGY_SHIELD]));
            let all = if same {
                Some(self.factors(None, names, with_shield)?)
            } else {
                None
            };
            for (cfg, per_slot) in self.actor.slot_cfgs.into_iter().zip(base.per_slot) {
                let (inc, more) = match all {
                    Some(all) => all,
                    None => self.factors(Some(cfg), names, with_shield)?,
                };
                self.set(field, self.out(field)? + per_slot * inc * more)?;
            }
            let (inc, more) = match all {
                Some(all) => all,
                None => self.factors(None, names, with_shield)?,
            };
            self.reach_if(base.total != 0.0, Branch::DefenceTotal);
            let value = self.out(field)? + base.global * inc * more + base.total;
            self.set(field, value)?;
        }
        Ok(())
    }

    /// CalcDefence.lua 1552-1579
    fn after_conversion(&mut self, gear: [f64; 4]) -> Step {
        let own = self.override_(name::ENERGY_SHIELD, Branch::EnergyShieldOverride)?;
        let shield = match own {
            Some(own) => own,
            None => max(round(self.out(field::ENERGY_SHIELD)?), 0.0),
        };
        self.set(field::MAXIMUM_ENERGY_SHIELD, shield)?;
        self.set(field::ENERGY_SHIELD, shield)?;
        if self.flag_branch(name::CANNOT_HAVE_ES, Branch::CannotHaveEnergyShield)? {
            self.set(field::ENERGY_SHIELD, 0.0)?;
        }

        let armour = round(self.out(field::ARMOUR)?);
        self.reach_if(armour < 0.0, Branch::NegativeArmour);
        self.set(field::ARMOUR, max(armour, 0.0))?;
        let defense = self.max(name::ARMOUR_DEFENSE)?.unwrap_or(0.0) / 100.0;
        self.set(field::ARMOUR_DEFENSE, defense)?;
        let raw = if self.reach_if(defense > 0.0, Branch::ArmourDefense) {
            Value::Num((1.0 + defense) * 100.0)
        } else {
            Value::Nil
        };
        self.set(field::RAW_ARMOUR_DEFENSE, raw)?;
        let evasion = round(self.out(field::EVASION)?);
        self.reach_if(evasion < 0.0, Branch::NegativeEvasion);
        self.set(field::EVASION, max(evasion, 0.0))?;
        for (name, field) in [
            (name::MELEE_EVASION, field::MELEE_EVASION),
            (name::PROJECTILE_EVASION, field::PROJECTILE_EVASION),
            (name::SPELL_EVASION, field::SPELL_EVASION),
            (
                name::SPELL_PROJECTILE_EVASION,
                field::SPELL_PROJECTILE_EVASION,
            ),
        ] {
            let factor = self.mod_(&[name])?;
            self.reach_if(factor != 1.0, Branch::EvasionOfHitType);
            let value = max(round(self.out(field::EVASION)? * factor), 0.0);
            self.set(field, value)?;
        }
        let (armour, evasion) = (self.out(field::ARMOUR)?, self.out(field::EVASION)?);
        self.set(field::LOWEST_OF_ARMOUR_AND_EVASION, min(armour, evasion))?;
        let ward = round(self.out(field::WARD)?);
        self.reach_if(ward < 0.0, Branch::NegativeWard);
        self.set(field::WARD, max(ward, 0.0))?;
        for (resource, value) in [
            Resource::Ward,
            Resource::EnergyShield,
            Resource::Armour,
            Resource::Evasion,
        ]
        .into_iter()
        .zip(gear)
        {
            self.set(field::GEAR[resource], value)?;
        }

        let shield = self.out(field::ENERGY_SHIELD)?;
        let armour_cap = name::ARMOUR_ES_RECOVERY_CAP;
        let evasion_cap = name::EVASION_ES_RECOVERY_CAP;
        let low = self.build.env.condition_low_energy_shield.0;
        let below_armour = self.flag_branch(armour_cap, Branch::ArmourRecoveryCap)?;
        let capping = if below_armour && armour < shield
            || self.flag_branch(evasion_cap, Branch::EvasionRecoveryCap)? && evasion < shield
        {
            Value::True
        } else {
            low
        };
        self.set(field::CAPPING_ES, capping)?;
        let mut cap = shield;
        if self.reach_if(capping.truthy(), Branch::CappingEnergyShield) {
            // Either flag may read CappingES.
            let by_armour = self.flag(armour_cap)?;
            let by_evasion = self.flag(evasion_cap)?;
            cap = match (by_armour, by_evasion) {
                (true, true) => {
                    self.reach(Branch::BothRecoveryCaps);
                    min(armour, evasion)
                }
                (true, false) => armour,
                (false, true) => evasion,
                (false, false) => shield,
            };
            self.set(field::ENERGY_SHIELD_RECOVERY_CAP, cap)?;
            if self.reach_if(low.truthy(), Branch::LowEnergyShield) {
                cap = min(shield * self.data.low_pool_threshold, cap);
            }
        }
        self.set(field::ENERGY_SHIELD_RECOVERY_CAP, cap)
    }

    /// CalcDefence.lua 1581-1587
    fn enemy_accuracy(&self) -> Step<f64> {
        let accuracy = val(&self.calc, self.actor.enemy_db, name::ACCURACY, None)?;
        let accuracy = round(accuracy);
        let flag = name::ENEMY_ACCURACY_DISTANCE_PENALTY;
        if !self.flag_branch(flag, Branch::AccuracyDistancePenalty)? {
            return Ok(accuracy);
        }
        let data = self.data;
        let (start, end) = (data.accuracy_falloff_start, data.accuracy_falloff_end);
        let distance = self.base(&[name::MULTIPLIERENEMY_DISTANCE])?;
        self.reach_if(distance > end, Branch::FarEnemy);
        let distance = max(min(distance, end), start);
        let penalty =
            1.0 - (distance - start) / (end - start) * data.max_accuracy_range_penalty / 100.0;
        Ok((accuracy * penalty).floor())
    }

    /// CalcDefence.lua 1589-1624
    fn evade(&mut self, accuracy: f64) -> Step {
        const MELEE: Field = field::MELEE_EVADE_CHANCE;
        const PROJECTILE: Field = field::PROJECTILE_EVADE_CHANCE;
        const SPELL: Field = field::SPELL_EVADE_CHANCE;
        const SPELL_PROJECTILE: Field = field::SPELL_PROJECTILE_EVADE_CHANCE;
        const ALL: [Field; 5] = [
            field::EVADE_CHANCE,
            MELEE,
            PROJECTILE,
            SPELL,
            SPELL_PROJECTILE,
        ];
        let fixed = if self.flag_branch(name::CANNOT_EVADE, Branch::CannotEvade)?
            || self.enemy_flag(name::CANNOT_BE_EVADED, Branch::CannotBeEvaded)?
        {
            Some(0.0)
        } else if self.flag_branch(name::ALWAYS_EVADE, Branch::AlwaysEvade)? {
            Some(100.0)
        } else {
            None
        };
        if let Some(chance) = fixed {
            for field in ALL {
                self.set(field, chance)?;
            }
            return Ok(());
        }
        let bonus = self.base(&[name::EVADE_CHANCE])?;
        self.reach_if(bonus != 0.0, Branch::EvadeChance);
        let hit_chance = mod_(&self.calc, self.actor.enemy_db, None, &[name::HIT_CHANCE])?;
        self.reach_if(hit_chance != 1.0, Branch::EnemyHitChance);
        let own_max = self.max(name::EVADE_CHANCE_MAX)?;
        self.reach_if(own_max.is_some(), Branch::EvadeChanceMax);
        let evade_max = own_max.unwrap_or(self.data.evade_chance_cap);
        let not_hit =
            |evasion| 100.0 - (monster_hit_chance(evasion, accuracy) - bonus) * hit_chance;
        let evasion = self.out(field::EVASION)?;
        self.set(field::EVADE_CHANCE, not_hit(evasion))?;
        let types: [(Field, Field, &[Name]); 4] = [
            (
                MELEE,
                field::MELEE_EVASION,
                &[name::EVADE_CHANCE, name::MELEE_EVADE_CHANCE],
            ),
            (
                PROJECTILE,
                field::PROJECTILE_EVASION,
                &[name::EVADE_CHANCE, name::PROJECTILE_EVADE_CHANCE],
            ),
            (
                SPELL,
                field::SPELL_EVASION,
                &[name::EVADE_CHANCE, name::SPELL_EVADE_CHANCE],
            ),
            (
                SPELL_PROJECTILE,
                field::SPELL_PROJECTILE_EVASION,
                &[
                    name::EVADE_CHANCE,
                    name::PROJECTILE_EVADE_CHANCE,
                    name::SPELL_PROJECTILE_EVADE_CHANCE,
                ],
            ),
        ];
        for (field, evasion, names) in types {
            let factor = self.mod_(names)?;
            self.reach_if(factor != 1.0, Branch::EvadeChanceFactor);
            let chance = not_hit(self.out(evasion)?) * factor;
            self.reach_if(chance > evade_max, Branch::EvadeChanceCap);
            self.reach_if(chance < 0.0, Branch::NegativeEvadeChance);
            self.set(field, max(0.0, min(evade_max, chance)))?;
        }
        let melee = self.out(MELEE)?;
        if melee != self.out(PROJECTILE)?
            && melee != self.out(SPELL)?
            && melee != self.out(SPELL_PROJECTILE)?
        {
            self.reach(Branch::SplitEvade);
            self.set(field::SPLIT_EVADE, true)?;
        } else {
            self.set(field::EVADE_CHANCE, melee)?;
            self.set(field::NO_SPLIT_EVADE, true)?;
        }
        let chance = min(self.out(field::EVADE_CHANCE)?, evade_max);
        self.set(field::EVADE_CHANCE, chance)?;
        if self.flag_branch(name::UNLUCKY_EVADE, Branch::UnluckyEvade)? {
            for field in ALL {
                let chance = self.out(field)?;
                self.set(field, chance * chance / 100.0)?;
            }
        }
        Ok(())
    }

    /// CalcDefence.lua 1679-1685
    fn deflect(&mut self, accuracy: f64) -> Step {
        let data: &Static = self.data;
        let own = self.base(&[name::DEFLECTION_RATING])?;
        let of_evasion = self.base(&[name::EVASION_GAIN_AS_DEFLECTION])?;
        let of_armour = self.base(&[name::ARMOUR_GAIN_AS_DEFLECTION])?;
        self.reach_if(own != 0.0, Branch::DeflectionRating);
        self.reach_if(of_evasion != 0.0, Branch::EvasionAsDeflection);
        self.reach_if(of_armour != 0.0, Branch::ArmourAsDeflection);
        let gained = self.out(field::EVASION)? * of_evasion / 100.0
            + self.out(field::ARMOUR)? * of_armour / 100.0;
        let factor = self.mod_(&[name::DEFLECTION_RATING])?;
        self.reach_if(gained != 0.0 && factor != 1.0, Branch::DeflectionFactor);
        let rating = own + gained * factor;
        self.set(field::DEFLECTION_RATING, rating)?;
        let chance = deflect_chance(data, rating, accuracy);
        self.reach_if(chance > 0.0, Branch::DeflectChance);
        self.set(field::DEFLECT_CHANCE, chance)?;
        if self.flag_branch(name::DEFLECT_IS_LUCKY, Branch::DeflectIsLucky)? {
            let not = 1.0 - chance / 100.0;
            self.set(field::DEFLECT_CHANCE, (1.0 - not * not) * 100.0)?;
        }
        let effect = self.base(&[name::DEFLECT_EFFECT])?;
        self.reach_if(effect != 0.0, Branch::DeflectEffect);
        let effect = min(max(data.deflect_effect + effect, 0.0), 100.0);
        self.set(field::DEFLECT_EFFECT, effect)
    }

    /// CalcDefence.lua 1700-1731
    fn suppression(&mut self) -> Step<f64> {
        let cap = self.data.suppression_chance_cap;
        let own = self.base(&[name::SPELL_SUPPRESSION_CHANCE])?;
        self.reach_if(own != 0.0, Branch::SpellSuppression);
        let total = name::SPELL_SUPPRESSION_CHANCE;
        let total = self.override_(total, Branch::SpellSuppressionOverride)?;
        let total = total.unwrap_or(own);
        // Acrobatics
        let flag = name::CONVERT_SPELL_SUPPRESSION_TO_SPELL_DODGE;
        if self.flag_branch(flag, Branch::SuppressionToDodge)? {
            let source = From::Text(source::ACROBATICS);
            let new = Mod::new(name::SPELL_DODGE_CHANCE, BASE, own / 2.0, source);
            self.calc.new_mod(self.actor.mod_db, new)?;
        }
        self.set(field::SPELL_SUPPRESSION_CHANCE, min(total, cap))?;
        let effect = self.base(&[name::SPELL_SUPPRESSION_EFFECT])?;
        self.reach_if(effect != 0.0, Branch::SuppressionEffect);
        let effect = max(self.data.suppression_effect + effect, 0.0);
        self.set(field::SPELL_SUPPRESSION_EFFECT, effect)?;

        let cannot = name::CANNOT_BE_SUPPRESSED;
        let effective = if self.enemy_flag(cannot, Branch::CannotBeSuppressed)? {
            0.0
        } else {
            self.out(field::SPELL_SUPPRESSION_CHANCE)?
        };
        self.set(field::EFFECTIVE_SPELL_SUPPRESSION_CHANCE, effective)?;
        let luck = self.luck(
            (
                name::SPELL_SUPPRESSION_CHANCE_IS_LUCKY,
                Branch::SuppressionIsLucky,
            ),
            (
                name::SPELL_SUPPRESSION_CHANCE_IS_UNLUCKY,
                Branch::SuppressionIsUnlucky,
            ),
        )?;
        self.apply_luck(field::EFFECTIVE_SPELL_SUPPRESSION_CHANCE, luck)?;
        let over_cap = max(0.0, total - cap);
        self.reach_if(over_cap != 0.0, Branch::SuppressionOverCap);
        self.set(field::SPELL_SUPPRESSION_CHANCE_OVER_CAP, over_cap)?;
        Ok(own)
    }

    /// CalcDefence.lua 1734-1749
    fn dodge(&mut self) -> Step {
        let attack = self.base(&[name::ATTACK_DODGE_CHANCE])?;
        let spell = self.base(&[name::SPELL_DODGE_CHANCE])?;
        let attack_max = self.data.dodge_chance_cap;
        let spell_max = name::SPELL_DODGE_CHANCE_MAX;
        let spell_max = match self.override_(spell_max, Branch::SpellDodgeMaxOverride)? {
            Some(value) => value,
            None => self.base(&[spell_max])?,
        };
        let reduced = self.enemy_base(name::REDUCE_ENEMY_DODGE)?;
        self.reach_if(reduced != 0.0, Branch::ReduceEnemyDodge);

        for (total, most, chance, effective, branch) in [
            (
                attack,
                attack_max,
                field::ATTACK_DODGE_CHANCE,
                field::EFFECTIVE_ATTACK_DODGE_CHANCE,
                Branch::AttackDodge,
            ),
            (
                spell,
                spell_max,
                field::SPELL_DODGE_CHANCE,
                field::EFFECTIVE_SPELL_DODGE_CHANCE,
                Branch::SpellDodge,
            ),
        ] {
            self.reach_if(total != 0.0, branch);
            self.set(chance, min(total, most))?;
            let cannot = name::CANNOT_BE_DODGED;
            let value = if self.enemy_flag(cannot, Branch::CannotBeDodged)? {
                0.0
            } else {
                min(max(total - reduced, 0.0), most)
            };
            self.set(effective, value)?;
        }
        if self.build.env.mode_effective.0.truthy()
            && self.flag_branch(name::DODGE_CHANCE_IS_UNLUCKY, Branch::DodgeIsUnlucky)?
        {
            for field in [
                field::EFFECTIVE_ATTACK_DODGE_CHANCE,
                field::EFFECTIVE_SPELL_DODGE_CHANCE,
            ] {
                let chance = self.out(field)?;
                self.set(field, chance / 100.0 * chance)?;
            }
        }
        for (total, most, field) in [
            (attack, attack_max, field::ATTACK_DODGE_CHANCE_OVER_CAP),
            (spell, spell_max, field::SPELL_DODGE_CHANCE_OVER_CAP),
        ] {
            let over_cap = max(0.0, total - most);
            self.reach_if(over_cap != 0.0, Branch::DodgeOverCap);
            self.set(field, over_cap)?;
        }
        Ok(())
    }

    /// CalcDefence.lua 1751
    fn enemy_skill_time(&mut self) -> Step {
        let env = &self.build.env;
        self.reach_if(env.enemy_speed.is_some(), Branch::EnemySpeed);
        let time = env.enemy_speed.or(env.placeholder_enemy_speed);
        self.reach_if(time.is_none(), Branch::DefaultEnemySpeed);
        let enemy: Db = self.actor.enemy_db;
        let inc = self.calc.sum(enemy, INC, None, &[name::SPEED])?;
        self.reach_if(inc != 0.0, Branch::EnemySpeedIncrease);
        let time = time.unwrap_or(700.0) / (1.0 + inc / 100.0) / 1000.0;
        let time = time / self.action_speed_mod(enemy)?;
        self.set(field::ENEMY_SKILL_TIME, time)
    }
}
