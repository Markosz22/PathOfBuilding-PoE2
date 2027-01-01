//! Slice E-a: calcs.buildDefenceEstimations from its start up to "-- stun",
//! with calcs.damageShifts. Every section keeps the order of Lua's statements.
use super::{Estimations, elemental, if_elemental};
use crate::calc::names::{Category, Damage, Field, HitSource, Key, Name, field, name};
use crate::calc::tools::{self, BASE, INC, max, min, round};
use crate::calc::{Refuse, Step};
use crate::defence::pob_armour_reduction;
use crate::store::Value;

/// More than one row of `effectiveArmourFromOther`, which Lua adds in the order
/// of pairs(). That order is not known here.
const ARMOUR_ORDER: Refuse =
    Refuse::Unsupported("armour from evasion and energy shield depends on order");

/// `conversions` of the enemy's Physical damage
struct Conversions {
    skill: [f64; 5],
    plain: [f64; 5],
    total_skill: f64,
    total: f64,
}

impl Conversions {
    /// Cap the amount of conversion to 100%
    fn cap(&mut self) {
        if self.total_skill > 100.0 {
            let mult = 100.0 / self.total_skill;
            self.total_skill *= mult;
            self.total = 0.0;
            self.skill.iter_mut().for_each(|part| *part *= mult);
            self.plain = [0.0; 5];
        } else if self.total + self.total_skill > 100.0 {
            let mult = (100.0 - self.total_skill) / self.total;
            self.total *= mult;
            self.plain.iter_mut().for_each(|part| *part *= mult);
        }
    }
}

/// The skill suppression and deflection multipliers count only at 100%.
fn is_certain(chance: Value) -> bool {
    chance.same(Value::Num(100.0))
}

impl Estimations<'_> {
    /// CalcDefence.lua#E-a/main
    pub(crate) fn damage(&mut self) -> Step {
        self.not_hit_chances()?;
        self.enemy_damage()?;
        self.damage_shifts()?;
        self.taken_multipliers()?;
        self.taken_hits()
    }

    /// "chance to not be hit calculations"
    fn not_hit_chances(&mut self) -> Step {
        if self.category == Category::DamageOverTime {
            return Ok(());
        }
        let worst_of = self.env.ehp_unlucky_worst_of.unwrap_or(1.0);
        let melee_evade = self.num(field::MELEE_EVADE_CHANCE)?;
        let projectile_evade = self.num(field::PROJECTILE_EVADE_CHANCE)?;
        let attack_dodge = self.num(field::EFFECTIVE_ATTACK_DODGE_CHANCE)?;
        let spell_dodge = self.num(field::EFFECTIVE_SPELL_DODGE_CHANCE)?;
        let avoid_all = self.num(field::AVOID_ALL_DAMAGE_FROM_HITS_CHANCE)?;
        let avoid_projectiles = if self.out(field::SPECIFIC_TYPE_AVOIDANCE)?.truthy() {
            0.0
        } else {
            self.num(field::AVOID_PROJECTILES_CHANCE)?
        };
        let melee = 100.0
            - (1.0 - melee_evade / 100.0)
                * (1.0 - attack_dodge / 100.0)
                * (1.0 - avoid_all / 100.0)
                * 100.0;
        self.set(field::NOT_HIT_CHANCE[Category::Melee], melee)?;
        let projectile = 100.0
            - (1.0 - projectile_evade / 100.0)
                * (1.0 - attack_dodge / 100.0)
                * (1.0 - avoid_all / 100.0)
                * (1.0 - avoid_projectiles / 100.0)
                * 100.0;
        self.set(field::NOT_HIT_CHANCE[Category::Projectile], projectile)?;
        let spell = 100.0
            - (1.0 - self.num(field::SPELL_EVADE_CHANCE)? / 100.0)
                * (1.0 - spell_dodge / 100.0)
                * (1.0 - avoid_all / 100.0)
                * 100.0;
        self.set(field::NOT_HIT_CHANCE[Category::Spell], spell)?;
        let spell_projectile = 100.0
            - (1.0 - self.num(field::SPELL_PROJECTILE_EVADE_CHANCE)? / 100.0)
                * (1.0 - spell_dodge / 100.0)
                * (1.0 - avoid_all / 100.0)
                * (1.0 - avoid_projectiles / 100.0)
                * 100.0;
        self.set(
            field::NOT_HIT_CHANCE[Category::SpellProjectile],
            spell_projectile,
        )?;
        let untyped = 100.0 - (1.0 - avoid_all / 100.0) * 100.0;
        self.set(field::NOT_HIT_CHANCE[Category::Untyped], untyped)?;
        let average = (melee + projectile + spell + spell_projectile) / 4.0;
        self.set(field::NOT_HIT_CHANCE[Category::Average], average)?;
        // Upstream adds the chances of spells not to hit, not their evade chances.
        let average = (melee_evade + projectile_evade + spell + spell_projectile) / 4.0;
        self.set(field::EVADE_CHANCE_OF[Category::Average], average)?;
        let mut not_hit = self.num(field::NOT_HIT_CHANCE[self.category])?;
        let mut evade = self
            .out(field::EVADE_CHANCE_OF[self.category])?
            .or(Value::ZERO)
            .num()?;
        // unlucky config to lower the value of block, dodge, evade etc for ehp
        if worst_of > 1.0 {
            not_hit = not_hit / 100.0 * not_hit;
            evade = evade / 100.0 * evade;
            if worst_of == 4.0 {
                not_hit = not_hit / 100.0 * not_hit;
                evade = evade / 100.0 * evade;
            }
        }
        self.set(field::CONFIGURED_NOT_HIT_CHANCE, not_hit)?;
        self.set(field::CONFIGURED_EVADE_CHANCE, evade)
    }

    /// calcLib.mod(enemyDB, nil, "Damage", damageType.."Damage", ...)
    fn enemy_damage_mod(&self, names: &[Name]) -> Step<f64> {
        tools::mod_(&self.calc, self.actor.enemy_db, None, names)
    }

    /// "Enemy damage input and modifications"
    fn enemy_damage(&mut self) -> Step {
        self.set(field::TOTAL_ENEMY_DAMAGE, 0.0)?;
        self.set(field::TOTAL_ENEMY_DAMAGE_IN, 0.0)?;
        if self.category == Category::DamageOverTime {
            for damage in Damage::ALL {
                self.set(field::ENEMY_PEN[damage], 0.0)?;
                let mult = self.enemy_damage_mod(&[
                    name::DAMAGE,
                    name::DAMAGE_OF[damage],
                    if_elemental(damage, name::ELEMENTAL_DAMAGE),
                ])?;
                self.set(field::ENEMY_DAMAGE_MULT[damage], mult)?;
                self.set(field::ENEMY_OVERWHELM[damage], 0.0)?;
                self.set(field::ENEMY_DAMAGE[damage], 0.0)?;
            }
            return Ok(());
        }
        let crit_effect = self.enemy_crit()?;
        let (env, enemy_db) = (self.env, self.actor.enemy_db);
        let enemy_cfg = Some(self.cfgs.enemy);
        // enemyDamageConversion[to]. Only Physical converts, so each has at most
        // one entry and its pairs() one order.
        let mut converted: [Option<f64>; 5] = [None; 5];
        let (mut total_in, mut total_damage) = (0.0, 0.0);
        for damage in Damage::ALL {
            let at = damage.at();
            let enemy_damage_mult = self.enemy_damage_mod(&[
                name::DAMAGE,
                name::DAMAGE_OF[damage],
                if_elemental(damage, name::ELEMENTAL_DAMAGE),
            ])?;
            let configured = |input: &[Option<f64>; 5], placeholder: &[Option<f64>; 5]| {
                input[at].or(placeholder[at]).unwrap_or(0.0)
            };
            let mut enemy_damage = configured(&env.enemy_damage, &env.placeholder_enemy_damage);
            let enemy_pen = configured(&env.enemy_pen, &env.placeholder_enemy_pen);
            let mut enemy_overwhelm =
                configured(&env.enemy_overwhelm, &env.placeholder_enemy_overwhelm);

            // Add min-max enemy damage from mods
            let enemy_sum = |names: &[Name]| self.calc.sum(enemy_db, BASE, enemy_cfg, names);
            enemy_damage +=
                (enemy_sum(&[name::MIN_OF[damage]])? + enemy_sum(&[name::MAX_OF[damage]])?) / 2.0;

            // Conversion and Gain As Mods
            let mut conversion_total = 0.0;
            if damage == Damage::Physical {
                let mut conversions = Conversions {
                    skill: [0.0; 5],
                    plain: [0.0; 5],
                    total_skill: 0.0,
                    total: 0.0,
                };
                for to in Damage::ALL {
                    let skill = enemy_sum(&[name::DAMAGE_SKILL_CONVERT[damage][to]])?;
                    let plain = enemy_sum(&[name::CONVERT[damage][to]])?;
                    conversions.skill[to.at()] = skill;
                    conversions.plain[to.at()] = plain;
                    conversions.total_skill += skill;
                    conversions.total += plain;
                }
                conversions.cap();
                conversion_total = conversions.total + conversions.total_skill;
                // Calculate the amount converted/gained as
                for to in Damage::ALL {
                    let gain = enemy_sum(&[
                        name::DAMAGE_GAIN_AS[damage][to],
                        name::ANY_DAMAGE_GAIN_AS[to],
                    ])?;
                    let to = to.at();
                    let gain_as_percent =
                        (gain + conversions.skill[to] + conversions.plain[to]) / 100.0;
                    if gain_as_percent > 0.0 {
                        converted[to] = Some(enemy_damage * gain_as_percent);
                    }
                }
            }

            enemy_overwhelm = enemy_overwhelm
                + self
                    .calc
                    .sum(enemy_db, BASE, None, &[name::PHYSICAL_OVERWHELM])?
                + self.sum(BASE, &[name::ENEMY_PHYSICAL_OVERWHELM])?;

            self.set(field::ENEMY_PEN[damage], enemy_pen)?;
            self.set(field::ENEMY_DAMAGE_MULT[damage], enemy_damage_mult)?;
            self.set(field::ENEMY_OVERWHELM[damage], enemy_overwhelm)?;
            total_in += enemy_damage;
            self.set(field::TOTAL_ENEMY_DAMAGE_IN, total_in)?;
            let mut value =
                enemy_damage * (1.0 - conversion_total / 100.0) * enemy_damage_mult * crit_effect;
            self.set(field::ENEMY_DAMAGE[damage], value)?;
            if let Some(converted) = converted[at] {
                // damageTypeFrom is Physical, which is not elemental.
                let mult = self.enemy_damage_mod(&[
                    name::DAMAGE,
                    name::DAMAGE_OF[damage],
                    name::DAMAGE_OF[Damage::Physical],
                    if_elemental(damage, name::ELEMENTAL_DAMAGE),
                ])?;
                value += converted * mult * crit_effect;
                self.set(field::ENEMY_DAMAGE[damage], value)?;
            }
            total_damage += value;
            self.set(field::TOTAL_ENEMY_DAMAGE, total_damage)?;
        }
        Ok(())
    }

    /// The enemy's critical hits. Returns EnemyCritEffect.
    fn enemy_crit(&mut self) -> Step<f64> {
        let (env, enemy_db) = (self.env, self.actor.enemy_db);
        let enemy_flag = |name| self.calc.flag(enemy_db, None, &[name]);
        let mut crit_chance = if enemy_flag(name::NEVER_CRIT)?.truthy() {
            0.0
        } else if enemy_flag(name::ALWAYS_CRIT)?.truthy() {
            100.0
        } else {
            let configured = env.enemy_crit_chance.or(env.placeholder_enemy_crit_chance);
            let own = [name::ENEMY_CRIT_CHANCE_OVERRIDE];
            let own = self.calc.override_(self.actor.mod_db, None, &own)?;
            let base = own.or(Value::Num(configured.unwrap_or(0.0))).num()?;
            let inc = 1.0
                + self.sum(INC, &[name::ENEMY_CRIT_CHANCE])? / 100.0
                + self.calc.sum(enemy_db, INC, None, &[name::CRIT_CHANCE])? / 100.0;
            let evade = self.num(field::CONFIGURED_EVADE_CHANCE)?;
            max(min(base * inc * (1.0 - evade / 100.0), 100.0), 0.0)
        };
        if self.flag(&[name::ENEMY_UNLUCKY_CRIT])? {
            crit_chance = crit_chance / 100.0 * crit_chance;
        }
        self.set(field::ENEMY_CRIT_CHANCE, crit_chance)?;
        let configured = env.enemy_crit_damage.or(env.placeholder_enemy_crit_damage);
        let multiplier = [name::CRIT_MULTIPLIER];
        let crit_damage = (configured.unwrap_or(0.0)
            + self.calc.sum(enemy_db, BASE, None, &multiplier)?)
            * tools::mod_(&self.calc, enemy_db, Some(self.cfgs.hit), &multiplier)?;
        let crit_damage = max(crit_damage, 0.0);
        let reduction = self.num(field::CRIT_EXTRA_DAMAGE_REDUCTION)?;
        let effect = 1.0 + crit_chance / 100.0 * (crit_damage / 100.0) * (1.0 - reduction / 100.0);
        self.set(field::ENEMY_CRIT_EFFECT, effect)?;
        Ok(effect)
    }

    /// calcs.damageShifts
    fn damage_shifts(&mut self) -> Step {
        let mut enemy = [0.0; 5];
        let mut taken = [0.0; 5];
        for damage in Damage::ALL {
            // Build damage shift tables
            let from = damage.at();
            let (mut dest_total, mut dot_total) = (0.0, 0.0);
            for dest in Damage::ALL {
                if dest == damage {
                    continue;
                }
                let dot = self.sum(
                    BASE,
                    &[
                        name::DAMAGE_TAKEN_AS[damage][dest],
                        if_elemental(damage, name::ELEMENTAL_DAMAGE_TAKEN_AS[dest]),
                    ],
                )?;
                dot_total += dot;
                let hits = self.sum(
                    BASE,
                    &[
                        name::DAMAGE_FROM_HITS_TAKEN_AS[damage][dest],
                        if_elemental(damage, name::ELEMENTAL_DAMAGE_FROM_HITS_TAKEN_AS[dest]),
                    ],
                )?;
                dest_total += dot + hits;
                self.shifts.dot[from][dest.at()] = dot;
                self.shifts.hit[from][dest.at()] = dot + hits;
            }
            self.shifts.dot[from][from] = max(100.0 - dot_total, 0.0);
            self.shifts.hit[from][from] = max(100.0 - dest_total, 0.0);
            // add same type damage
            enemy[from] = self.num(field::ENEMY_DAMAGE[damage])?;
            taken[from] = enemy[from] * self.shifts.hit[from][from] / 100.0;
            self.set(field::TAKEN_DAMAGE[damage], taken[from])?;
        }
        // converted damage types
        for (from, enemy) in enemy.into_iter().enumerate() {
            for (to, taken) in taken.iter_mut().enumerate() {
                if from != to {
                    *taken += enemy * self.shifts.hit[from][to] / 100.0;
                }
            }
        }
        let mut total = 0.0;
        for damage in Damage::ALL {
            self.set(field::TAKEN_DAMAGE[damage], taken[damage.at()])?;
            total += taken[damage.at()];
        }
        self.set(field::TOTAL_TAKEN_DAMAGE, total)
    }

    /// "Damage taken multipliers/Degen calculations"
    fn taken_multipliers(&mut self) -> Step {
        // Upstream has the only write of true commented out.
        self.set(field::ANY_TAKEN_REFLECT, false)?;
        for damage in Damage::ALL {
            let names = [name::DAMAGE_TAKEN, name::DAMAGE_TAKEN_OF[damage]];
            let mut base_taken_inc = self.sum(INC, &names)?;
            let mut base_taken_more = self.more(&names)?;
            if elemental(damage) {
                base_taken_inc += self.sum(INC, &[name::ELEMENTAL_DAMAGE_TAKEN])?;
                base_taken_more *= self.more(&[name::ELEMENTAL_DAMAGE_TAKEN])?;
            }
            // Hit
            let names = [
                name::DAMAGE_TAKEN_WHEN_HIT,
                name::DAMAGE_TAKEN_WHEN_HIT_OF[damage],
            ];
            let mut taken_inc = base_taken_inc + self.sum(INC, &names)?;
            let mut taken_more = base_taken_more * self.more(&names)?;
            if elemental(damage) {
                taken_inc += self.sum(INC, &[name::ELEMENTAL_DAMAGE_TAKEN_WHEN_HIT])?;
                taken_more *= self.more(&[name::ELEMENTAL_DAMAGE_TAKEN_WHEN_HIT])?;
            }
            let mult = max((1.0 + taken_inc / 100.0) * taken_more, 0.0);
            self.set(field::TAKEN_HIT_MULT[damage], mult)?;
            for hit in HitSource::ALL {
                let names = [name::HIT_DAMAGE_TAKEN[hit]];
                let inc = taken_inc + self.sum(INC, &names)?;
                let more = taken_more * self.more(&names)?;
                let mult = max((1.0 + inc / 100.0) * more, 0.0);
                self.set(field::HIT_TAKEN_HIT_MULT[hit], mult)?;
                self.set(field::DAMAGE_HIT_TAKEN_HIT_MULT[damage][hit], mult)?;
            }
            // Reflect
            let names = [
                name::REFLECTED_DAMAGE_TAKEN,
                name::REFLECTED_DAMAGE_TAKEN_OF[damage],
            ];
            taken_inc += self.sum(INC, &names)?;
            taken_more *= self.more(&names)?;
            if elemental(damage) {
                taken_inc += self.sum(INC, &[name::ELEMENTAL_REFLECTED_DAMAGE_TAKEN])?;
                taken_more *= self.more(&[name::ELEMENTAL_REFLECTED_DAMAGE_TAKEN])?;
            }
            let mult = max((1.0 + taken_inc / 100.0) * taken_more, 0.0);
            self.set(field::TAKEN_REFLECT[damage], mult)?;
            // Dot
            let names = [
                name::DAMAGE_TAKEN_OVER_TIME,
                name::DAMAGE_TAKEN_OVER_TIME_OF[damage],
            ];
            let mut taken_inc = base_taken_inc + self.sum(INC, &names)?;
            let mut taken_more = base_taken_more * self.more(&names)?;
            if elemental(damage) {
                taken_inc += self.sum(INC, &[name::ELEMENTAL_DAMAGE_TAKEN_OVER_TIME])?;
                taken_more *= self.more(&[name::ELEMENTAL_DAMAGE_TAKEN_OVER_TIME])?;
            }
            let resist = self.resist(damage, field::RESIST_OVER_TIME[damage])?;
            let reduction = if self.flag(&[name::SELF_IGNORE_BASE_DAMAGE_REDUCTION[damage]])? {
                0.0
            } else {
                self.num(field::BASE_DAMAGE_REDUCTION[damage])?
            };
            let mult = (1.0 - resist / 100.0)
                * (1.0 - reduction / 100.0)
                * (1.0 + taken_inc / 100.0)
                * taken_more;
            self.set(field::TAKEN_DOT_MULT[damage], max(mult, 0.0))?;
        }
        Ok(())
    }

    /// `modDB:Flag(nil, "SelfIgnore"..damageType.."Resistance") and 0 or
    /// output[own] or output[damageType.."Resist"]`
    pub(super) fn resist(&self, damage: Damage, own: Field) -> Step<f64> {
        if self.flag(&[name::SELF_IGNORE_RESISTANCE[damage]])? {
            return Ok(0.0);
        }
        self.out(own)?.or(self.out(field::RESIST[damage])?).num()
    }

    /// `modDB:Flag(nil, "SelfIgnoreBase"..damageType.."DamageReduction") and 0
    /// or output[...WhenHit] or output[...]`
    pub(super) fn base_damage_reduction_when_hit(&self, damage: Damage) -> Step<f64> {
        if self.flag(&[name::SELF_IGNORE_BASE_DAMAGE_REDUCTION[damage]])? {
            return Ok(0.0);
        }
        self.out(field::BASE_DAMAGE_REDUCTION_WHEN_HIT[damage])?
            .or(self.out(field::BASE_DAMAGE_REDUCTION[damage])?)
            .num()
    }

    /// `not modDB:Flag(nil, without) and modDB:Sum("BASE", nil, applies) or 0`
    pub(super) fn percent_applies(&self, without: Name, applies: Name) -> Step<f64> {
        if self.flag(&[without])? {
            return Ok(0.0);
        }
        self.sum(BASE, &[applies])
    }

    /// "Incoming hit damage multipliers"
    fn taken_hits(&mut self) -> Step {
        let mut total_taken_hit = 0.0;
        self.set(field::TOTAL_TAKEN_HIT, total_taken_hit)?;
        let category = self.category;
        let impale_cfg = match category {
            Category::Melee | Category::Projectile | Category::Average => self.cfgs.impale_attack,
            _ => self.cfgs.impale_other,
        };
        let impale = [name::IMPALE_CHANCE];
        let impale = self
            .calc
            .sum(self.actor.enemy_db, BASE, Some(impale_cfg), &impale)?;
        let half = if category == Category::Average {
            0.5
        } else {
            1.0
        };
        let avoid = self
            .out(field::IMPALE_AVOID_CHANCE)?
            .or(Value::ZERO)
            .num()?;
        let enemy_impale_chance = impale * half * (1.0 - avoid);
        for damage in Damage::ALL {
            // Calculate incoming damage multiplier
            let resist = self.resist(damage, field::RESIST_WHEN_HIT[damage])?;
            let reduction = self.base_damage_reduction_when_hit(damage)?;
            let enemy_pen = if self.flag(&[
                name::SELF_IGNORE_RESISTANCE[damage],
                name::ENEMY_CANNOT_PEN_RESISTANCE[damage],
            ])? {
                0.0
            } else {
                self.num(field::ENEMY_PEN[damage])?
            };
            let enemy_overwhelm = if self.flag(&[name::SELF_IGNORE_DAMAGE_REDUCTION[damage]])? {
                0.0
            } else {
                self.num(field::ENEMY_OVERWHELM[damage])?
            };
            let damage_taken = self.num(field::TAKEN_DAMAGE[damage])?;
            let mut impale_damage = if enemy_impale_chance > 0.0 && damage == Damage::Physical {
                damage_taken * self.data.impale_stored_damage_base
            } else {
                0.0
            };

            // armour/PDR calculations
            let effective_applied_armour = self.effective_applied_armour(damage)?;
            let res_mult = 1.0
                - (if resist > 0.0 {
                    max(resist - enemy_pen, 0.0)
                } else {
                    resist
                }) / 100.0;
            let taken_flat = self.taken_flat(damage)?;
            self.set(field::TAKEN_FLAT[damage], taken_flat)?;
            let reduction_max = self.num(field::DAMAGE_REDUCTION_MAX_OF[damage])?;
            // calcs.armourReduction
            let armour_reduction = |raw| {
                let ratio = self.data.armour_ratio;
                round(pob_armour_reduction(effective_applied_armour, raw, ratio))
            };
            let (mut armour_reduct, mut impale_armour_reduct) = (0.0, 0.0);
            if effective_applied_armour > 0.0 {
                armour_reduct = min(reduction_max, armour_reduction(damage_taken));
                if impale_damage > 0.0 {
                    impale_armour_reduct = min(reduction_max, armour_reduction(impale_damage));
                }
            }
            let reduct_mult = |armour_reduct: f64| {
                let total_reduct = min(reduction_max, armour_reduct + reduction);
                1.0 - max(min(reduction_max, total_reduct - enemy_overwhelm), 0.0) / 100.0
            };
            let (reduct_mult, impale_reduct_mult) = (
                reduct_mult(armour_reduct),
                reduct_mult(impale_armour_reduct),
            );
            self.set(field::DAMAGE_REDUCTION[damage], 100.0 - reduct_mult * 100.0)?;
            let taken_reflect = self.num(field::TAKEN_REFLECT[damage])?;
            if impale_damage > 0.0 {
                impale_damage = impale_damage * res_mult * impale_reduct_mult;
                impale_damage = impale_damage * enemy_impale_chance / 100.0 * 5.0 * taken_reflect;
            }
            let after_reduction_multi = self.after_reduction_multi(damage)?;
            self.set(
                field::EFFECTIVE_APPLIED_ARMOUR[damage],
                effective_applied_armour,
            )?;
            self.set(field::RESIST_TAKEN_HIT_MULTI[damage], res_mult)?;
            self.set(
                field::AFTER_REDUCTION_TAKEN_HIT_MULTI[damage],
                after_reduction_multi,
            )?;
            let base_mult = res_mult * reduct_mult;
            self.set(
                field::BASE_TAKEN_HIT_MULT[damage],
                base_mult * after_reduction_multi,
            )?;
            let final_reflect = base_mult * taken_reflect;
            let taken_hit = max(damage_taken * base_mult + taken_flat, 0.0) * after_reduction_multi
                + impale_damage;
            self.set(field::TAKEN_HIT[damage], taken_hit)?;
            let mult = if damage_taken > 0.0 {
                taken_hit / damage_taken
            } else {
                0.0
            };
            self.set(field::TAKEN_HIT_MULT[damage], mult)?;
            total_taken_hit += taken_hit;
            self.set(field::TOTAL_TAKEN_HIT, total_taken_hit)?;
            if self.out(field::ANY_TAKEN_REFLECT)?.truthy() {
                self.set(field::TAKEN_REFLECT_MULT[damage], final_reflect)?;
            }
        }
        Ok(())
    }

    /// Armour, and evasion and energy shield that apply like armour
    fn effective_applied_armour(&self, damage: Damage) -> Step<f64> {
        let mut percent_of_armour_applies = self.percent_applies(
            name::ARMOUR_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[damage],
            name::ARMOUR_APPLIES_TO_DAMAGE_TAKEN[damage],
        )?;
        if elemental(damage) {
            percent_of_armour_applies += self.percent_applies(
                name::ARMOUR_DOES_NOT_APPLY_TO_ELEMENTAL_DAMAGE_TAKEN,
                name::ARMOUR_APPLIES_TO_ELEMENTAL_DAMAGE_TAKEN,
            )?;
        }
        let armour = (self.num(field::ARMOUR)? * percent_of_armour_applies / 100.0)
            * (1.0 + self.num(field::ARMOUR_DEFENSE)?);
        let percent_of_evasion_applies = self.percent_applies(
            name::EVASION_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[damage],
            name::EVASION_APPLIES_TO_DAMAGE_TAKEN[damage],
        )?;
        let percent_of_energy_shield_applies = self.percent_applies(
            name::ENERGY_SHIELD_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[damage],
            name::ENERGY_SHIELD_APPLIES_TO_DAMAGE_TAKEN[damage],
        )?;
        let from = |field, percent: f64| -> Step<Option<f64>> {
            Ok(if percent > 0.0 {
                Some(max(self.num(field)? * percent / 100.0, 0.0))
            } else {
                None
            })
        };
        let evasion = from(field::EVASION, percent_of_evasion_applies)?;
        let energy_shield = from(field::ENERGY_SHIELD, percent_of_energy_shield_applies)?;
        match (evasion, energy_shield) {
            (Some(evasion), Some(energy_shield)) => {
                let sum = armour + evasion + energy_shield;
                if sum.to_bits() != (armour + energy_shield + evasion).to_bits() {
                    return Err(ARMOUR_ORDER);
                }
                Ok(sum)
            }
            (Some(other), None) | (None, Some(other)) => Ok(armour + other),
            (None, None) => Ok(armour),
        }
    }

    fn taken_flat(&self, damage: Damage) -> Step<f64> {
        let taken_flat = self.sum(
            BASE,
            &[
                name::DAMAGE_TAKEN,
                name::DAMAGE_TAKEN_OF[damage],
                name::DAMAGE_TAKEN_WHEN_HIT,
                name::DAMAGE_TAKEN_WHEN_HIT_OF[damage],
            ],
        )?;
        let (attacks, attacks_of) = (
            name::DAMAGE_TAKEN_FROM_ATTACKS,
            name::DAMAGE_TAKEN_FROM_ATTACKS_OF[damage],
        );
        let (spells, spells_of) = (
            name::DAMAGE_TAKEN_FROM_SPELLS,
            name::DAMAGE_TAKEN_FROM_SPELLS_OF[damage],
        );
        let category_attacks = &name::DAMAGE_TAKEN_FROM_CATEGORY_ATTACKS[damage];
        let spell_projectiles_of = name::DAMAGE_TAKEN_FROM_SPELL_PROJECTILES_OF[damage];
        Ok(match self.category {
            Category::Melee | Category::Projectile => {
                let names = [attacks, attacks_of, category_attacks[self.category]];
                taken_flat + self.sum(BASE, &names)?
            }
            Category::Spell | Category::SpellProjectile => {
                taken_flat + self.sum(BASE, &[spells, spells_of, spell_projectiles_of])?
            }
            Category::Average => {
                let projectiles = [
                    name::DAMAGE_TAKEN_FROM_SPELL_PROJECTILES,
                    spell_projectiles_of,
                ];
                taken_flat
                    + self.sum(BASE, &[attacks, attacks_of])? / 2.0
                    + self.sum(BASE, &[category_attacks[Category::Projectile]])? / 4.0
                    + self.sum(BASE, &[spells, spells_of])? / 2.0
                    + self.sum(BASE, &projectiles)? / 4.0
            }
            Category::Untyped | Category::DamageOverTime => taken_flat,
        })
    }

    /// takenMult * spellSuppressMult * deflectMulti
    fn after_reduction_multi(&self, damage: Damage) -> Step<f64> {
        let of = &field::DAMAGE_HIT_TAKEN_HIT_MULT[damage];
        let suppressed = is_certain(self.out(field::EFFECTIVE_SPELL_SUPPRESSION_CHANCE)?);
        let (taken_mult, spell_suppress_mult) = match self.category {
            Category::Melee | Category::Projectile => (self.num(of[HitSource::Attack])?, 1.0),
            Category::Spell | Category::SpellProjectile => {
                let suppress = if suppressed {
                    1.0 - self.num(field::SPELL_SUPPRESSION_EFFECT)? / 100.0
                } else {
                    1.0
                };
                (self.num(of[HitSource::Spell])?, suppress)
            }
            Category::Average => {
                let suppress = if suppressed {
                    1.0 - self.num(field::SPELL_SUPPRESSION_EFFECT)? / 100.0 / 2.0
                } else {
                    1.0
                };
                let sum = self.num(of[HitSource::Spell])? + self.num(of[HitSource::Attack])?;
                (sum / 2.0, suppress)
            }
            Category::Untyped | Category::DamageOverTime => {
                (self.num(field::TAKEN_HIT_MULT[damage])?, 1.0)
            }
        };
        let deflect_multi = if is_certain(self.out(field::DEFLECT_CHANCE)?) {
            1.0 - self.num(field::DEFLECT_EFFECT)? / 100.0
        } else {
            1.0
        };
        Ok(taken_mult * spell_suppress_mult * deflect_multi)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn evasion_and_energy_shield_can_depend_on_order() {
        // ARMOUR_ORDER exists because this happens.
        let (armour, evasion, energy_shield) = (0.1_f64, 0.2_f64, 0.4_f64);
        assert_ne!(
            (armour + evasion + energy_shield).to_bits(),
            (armour + energy_shield + evasion).to_bits()
        );
    }
}
