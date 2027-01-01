//! Slice E-c, what comes back and what is lost over time: recoup, life loss
//! after a hit, and at the end of the function damage over time.
//!
//! A modifier can depend on any output. So what Lua writes before it asks for a
//! modifier is written here as well, even if a later line replaces it.
use super::Estimations;
use super::taken::any_order;
use crate::calc::names::{Ailment, Category, Damage, Field, Key, RECOUPED, Resource, field, name};
use crate::calc::tools::BASE;
use crate::calc::{Refuse, Step};
use crate::store::Value;

/// Lua adds damage over time in the order of pairs(), over the destinations of
/// a damage type and over the ailments of the enemy.
const DEGEN_ORDER: Refuse = Refuse::Unsupported("the sum of damage over time depends on order");

/// `start` plus the parts, whose order is not known
fn total(start: f64, parts: &[Option<f64>]) -> Step<f64> {
    let mut all = [None; 11];
    all[0] = Some(start);
    all[1..=parts.len()].copy_from_slice(parts);
    if !any_order(&all) {
        return Err(DEGEN_ORDER);
    }
    Ok(parts.iter().flatten().fold(start, |sum, part| sum + part))
}

/// Life, mana and energy shield lost per second
type Drain = [f64; 3];

impl Estimations<'_> {
    /// CalcDefence.lua#E-c/main
    pub(crate) fn recovery_and_maximum_hits(&mut self) -> Step {
        self.recoup()?;
        self.life_loss_over_time()?;
        self.net_recoup()?;
        self.pvp()?;
        self.maximum_hits()?;
        self.dot_ehp()?;
        self.build_degen()?;
        self.enemy_degen()
    }

    /// "-- recoup"
    fn recoup(&mut self) -> Step {
        if !(self.num(field::ANY_RECOUP)? > 0.0 && self.category != Category::DamageOverTime) {
            return Ok(());
        }
        let mitigated = self.num(field::NUMBER_OF_MITIGATED_DAMAGING_HITS)?
            * (self.num(field::TAKEN_DAMAGE[Damage::Physical])?
                - self.num(field::TAKEN_HIT[Damage::Physical])?);
        let (mut damage_taken, mut elemental_taken) = (0.0, 0.0);
        let mut recoupable = [0.0; 5];
        for damage in Damage::ALL {
            let taken = self.num(field::RECOUPABLE_DAMAGE_TAKEN[damage])?;
            recoupable[damage.at()] = taken;
            damage_taken += taken;
            if super::elemental(damage) {
                elemental_taken += taken;
            }
        }
        let survival = self.num(field::EHP_SURVIVAL_TIME)?;
        // extraPseudoRecoup: amount and duration
        let mut extra = [None; RECOUPED.len()];
        for (i, resource) in RECOUPED.into_iter().enumerate() {
            let four_seconds = self.flag(&[name::FOUR_SECOND_RECOUP_OF[resource]])?
                || self.flag(&[name::FOUR_SECOND_RECOUP])?;
            let time = if four_seconds { 4.0 } else { 8.0 };
            let mut recovered = self.num_or_0(field::RECOUP[resource])? / 100.0 * damage_taken;
            let elemental = self.num_or_0(field::ELEMENTAL_RECOUP[resource])?;
            if elemental > 0.0 && elemental_taken > 0.0 {
                recovered += elemental / 100.0 * elemental_taken;
            }
            for damage in Damage::ALL {
                let recoup = self.num_or_0(field::DAMAGE_RECOUP[damage][resource])?;
                let taken = recoupable[damage.at()];
                if recoup > 0.0 && taken > 0.0 {
                    recovered += recoup / 100.0 * taken;
                }
            }
            self.set(field::TOTAL_RECOUP_RECOVERY[resource], recovered)?;
            let mut pseudo = self.num_or_0(field::PSEUDO_RECOUP[resource])? / 100.0 * mitigated;
            self.set(field::TOTAL_PSEUDO_RECOUP[resource], pseudo)?;
            let duration = self.out(field::PSEUDO_RECOUP_DURATION[resource])?;
            let duration = duration.or(Value::Num(4.0)).num()?;
            // Pious Path
            if pseudo != 0.0 {
                for (j, next) in RECOUPED.into_iter().enumerate().skip(i + 1) {
                    if self.flag(&[name::REGENERATION_RECOVERS[resource][next]])?
                        && !self.flag(&[name::UNAFFECTED_BY_REGEN[next]])?
                        && !self.flag(&[name::NO_REGEN[next]])?
                        && !self.flag(&[name::CANNOT_GAIN[next]])?
                    {
                        let amount = pseudo * self.num(field::RECOVERY_RATE_MOD[next])?
                            / self.num(field::RECOVERY_RATE_MOD[resource])?;
                        extra[j] = Some((amount, duration));
                    }
                }
            }
            if self.flag(&[name::UNAFFECTED_BY_REGEN[resource]])? {
                pseudo = 0.0;
            }
            self.set(field::TOTAL_PSEUDO_RECOUP[resource], pseudo)?;
            let extra = extra[i];
            let per_second = |amount: f64, duration: f64| amount / duration;
            let highest = recovered / time
                + pseudo / duration
                + extra.map_or(0.0, |(amount, duration)| per_second(amount, duration));
            self.set(field::RECOUP_RECOVERY_MAX[resource], highest)?;
            let average = recovered / (survival + time)
                + pseudo / (survival + duration)
                + extra.map_or(0.0, |(amount, duration)| {
                    per_second(amount, survival + duration)
                });
            self.set(field::RECOUP_RECOVERY_AVG[resource], average)?;
        }
        Ok(())
    }

    /// "-- petrified blood "degen""
    fn life_loss_over_time(&mut self) -> Step {
        let lost = self.out(field::LIFE_LOSS_LOST_OVER_TIME)?;
        let below_half = self.out(field::LIFE_BELOW_HALF_LOSS_LOST_OVER_TIME)?;
        if !(self.num(field::PREVENTED_LIFE_LOSS_TOTAL)? > 0.0
            && lost.truthy()
            && below_half.truthy())
        {
            return Ok(());
        }
        let below_half_lost = self.sum(BASE, &[name::LIFE_LOSS_BELOW_HALF_LOST])? / 100.0;
        let life_lost = self.sum(BASE, &[name::LIFE_LOSS_LOST])? / 100.0;
        let total = lost.num()? * life_lost + below_half.num()? * below_half_lost;
        self.set(field::LIFE_LOSS_LOST_MAX, total / 4.0)?;
        let survival = self.num(field::EHP_SURVIVAL_TIME)?;
        self.set(field::LIFE_LOSS_LOST_AVG, total / (survival + 4.0))
    }

    /// "-- net recovery over time from enemy hits"
    fn net_recoup(&mut self) -> Step {
        let average = self.num_or_0(field::RECOUP_RECOVERY_AVG[Resource::Life])?;
        let prevented = self.num(field::PREVENTED_LIFE_LOSS_TOTAL)? > 0.0;
        if !(average > 0.0 || prevented) {
            return Ok(());
        }
        let highest = self.num_or_0(field::RECOUP_RECOVERY_MAX[Resource::Life])?
            - self.num_or_0(field::LIFE_LOSS_LOST_MAX)?;
        self.set(field::NET_LIFE_RECOUP_AND_LOSS_LOST_OVER_TIME_MAX, highest)?;
        let net = average - self.num_or_0(field::LIFE_LOSS_LOST_AVG)?;
        self.set(field::NET_LIFE_RECOUP_AND_LOSS_LOST_OVER_TIME_AVG, net)?;
        if average > 0.0 && prevented {
            self.set(field::SHOW_NET_RECOUP, true)?;
        }
        Ok(())
    }

    /// "-- degens" up to the net regeneration
    fn build_degen(&mut self) -> Step {
        let mut sum = 0.0;
        self.set(field::TOTAL_BUILD_DEGEN, sum)?;
        for damage in Damage::ALL {
            let base = self.sum(BASE, &[name::DEGEN_OF[damage]])?;
            if base > 0.0 {
                let parts = self.degen_parts(damage, base)?;
                for to in Damage::ALL {
                    self.add_degen(field::BUILD_DEGEN[to], &[parts[to.at()]])?;
                }
                sum = total(sum, &parts)?;
                self.set(field::TOTAL_BUILD_DEGEN, sum)?;
            }
        }
        if sum == 0.0 {
            return self.set(field::TOTAL_BUILD_DEGEN, Value::Nil);
        }
        let [life, mana, shield, ward] = self.regeneration()?;
        self.set(field::NET_LIFE_REGEN, life)?;
        self.set(field::NET_MANA_REGEN, mana)?;
        self.set(field::NET_ENERGY_SHIELD_REGEN, shield)?;
        self.set(field::NET_WARD_REGEN, ward)?;
        let mut drain = [0.0; 3];
        for damage in Damage::ALL {
            let degen = self.out(field::BUILD_DEGEN[damage])?;
            if degen.truthy() {
                self.drain(&mut drain, damage, degen.num()?)?;
            }
        }
        let net = [life - drain[0], mana - drain[1], shield - drain[2]];
        self.set(field::NET_LIFE_REGEN, net[0])?;
        self.set(field::NET_MANA_REGEN, net[1])?;
        self.set(field::NET_ENERGY_SHIELD_REGEN, net[2])?;
        self.set(field::TOTAL_NET_REGEN, net[0] + net[1] + net[2] + ward)
    }

    /// Damage over time after "taken as" and the taken multipliers, by the type
    /// that it is taken as
    fn degen_parts(&self, from: Damage, base: f64) -> Step<[Option<f64>; 5]> {
        let mut parts = [None; 5];
        for to in Damage::ALL {
            let percent = self.shifts.dot[from.at()][to.at()];
            if percent > 0.0 {
                let part = base * (percent / 100.0) * self.num(field::TAKEN_DOT_MULT[to])?;
                parts[to.at()] = Some(part);
            }
        }
        Ok(parts)
    }
    /// `output.X = (output.X or 0) + part` for each part, if there is one
    fn add_degen(&mut self, field: Field, parts: &[Option<f64>]) -> Step {
        if parts.iter().all(Option::is_none) {
            return Ok(());
        }
        let sum = total(self.num_or_0(field)?, parts)?;
        self.set(field, sum)
    }
    /// RegenRecovery of life, mana, energy shield and ward
    fn regeneration(&self) -> Step<[f64; 4]> {
        let regen = |resource| self.num(field::REGEN_RECOVERY[resource]);
        Ok([
            regen(Resource::Life)?,
            regen(Resource::Mana)?,
            regen(Resource::EnergyShield)?,
            regen(Resource::Ward)?,
        ])
    }
    /// Adds what damage over time of a type takes from each pool.
    fn drain(&self, totals: &mut Drain, damage: Damage, degen: f64) -> Step {
        let from_mana = self.num(field::MIND_OVER_MATTER[damage])?
            + self.num(field::SHARED_MIND_OVER_MATTER)?;
        let from_life = 1.0 - from_mana / 100.0;
        let lost = if self.num(field::REGEN_RECOVERY[Resource::EnergyShield])? > 0.0 {
            let bypass = self.num(field::ENERGY_SHIELD_BYPASS[damage])? / 100.0;
            let shielded = degen * (1.0 - bypass);
            let (life, shield) = if self.flag(&[name::ENERGY_SHIELD_PROTECTS_MANA])? {
                (degen * from_life, shielded * (from_mana / 100.0))
            } else {
                (degen * bypass * from_life, shielded)
            };
            [life, degen * bypass * (from_mana / 100.0), shield]
        } else {
            [degen * from_life, degen * (from_mana / 100.0), 0.0]
        };
        for (total, lost) in totals.iter_mut().zip(lost) {
            *total += lost;
        }
        Ok(())
    }

    /// enemyIgniteChance and enemyPoisonChance. enemyBleedChance is always 0.
    fn enemy_ailment_chances(&self) -> Step<[f64; 2]> {
        // `Self<Ailment>Effect ~= 0 and <Ailment>AvoidChance < 100 and ...`
        let applies = |ailment| -> Step<bool> {
            Ok(!self.out(field::SELF_EFFECT[ailment])?.same(Value::ZERO)
                && self.num(field::AILMENT_AVOID_CHANCE[ailment])? < 100.0
                && !self.out(field::SELF_DURATION[ailment])?.same(Value::ZERO)
                && self.category != Category::DamageOverTime)
        };
        let not_avoided = |ailment| -> Step<f64> {
            Ok(1.0 - self.num(field::AILMENT_AVOID_CHANCE[ailment])? / 100.0)
        };
        let enemy_db = self.actor.enemy_db;
        let (mut ignite, mut poison) = (0.0, 0.0);
        if applies(Ailment::Ignite)? {
            let names = [
                name::IGNITE_CHANCE,
                name::ELEMENTAL_AILMENT_CHANCE,
                name::AILMENT_CHANCE,
            ];
            let chance = self.calc.sum(enemy_db, BASE, None, &names)?;
            let mut from_crits = 0.0;
            if !self.flag(&[name::CRITS_ON_YOU_DONT_ALWAYS_APPLY_ELEMENTAL_AILMENTS])? {
                let crit_chance = self.num(field::ENEMY_CRIT_CHANCE)?;
                // enemyCritThreshold
                if crit_chance > 10.1 || chance > 0.0 {
                    from_crits = crit_chance;
                }
            }
            ignite =
                (from_crits + (1.0 - from_crits / 100.0) * chance) * not_avoided(Ailment::Ignite)?;
        }
        if applies(Ailment::Poison)? {
            poison = self
                .calc
                .sum(enemy_db, BASE, None, &[name::POISON_CHANCE])?
                * not_avoided(Ailment::Poison)?;
        }
        Ok([ignite, poison])
    }

    /// From enemyCritAilmentEffect to the end of the function
    fn enemy_degen(&mut self) -> Step {
        let crit_effect = 1.0
            + self.num_or_0(field::ENEMY_CRIT_CHANCE)? / 100.0
                * 0.5
                * (1.0 - self.num(field::CRIT_EXTRA_DAMAGE_REDUCTION)? / 100.0);
        let [ignite, poison] = self.enemy_ailment_chances()?;
        let configured = self.category == Category::DamageOverTime;
        if !(configured || ignite + poison > 0.0) {
            return Ok(());
        }
        let from_build = self.num_or_0(field::TOTAL_BUILD_DEGEN)?;
        let mut sum = from_build;
        self.set(field::TOTAL_DEGEN, sum)?;
        if configured {
            for damage in Damage::ALL {
                let at = damage.at();
                let base = self.env.enemy_damage[at]
                    .or(self.env.placeholder_enemy_damage[at])
                    .unwrap_or(0.0);
                if base > 0.0 {
                    let parts = self.degen_parts(damage, base)?;
                    for to in Damage::ALL {
                        self.add_degen(field::ENEMY_DEGEN[to], &[parts[to.at()]])?;
                    }
                    sum = total(sum, &parts)?;
                }
            }
        } else {
            let mut parts = [None; 10];
            if ignite > 0.0 {
                let all = [name::ALL_DAMAGE_IGNITES];
                let all = self.calc.flag(self.actor.enemy_db, None, &all)?.truthy();
                let sources = if all {
                    &Damage::ALL[..]
                } else {
                    &[Damage::Fire]
                };
                let percent = self.data.ignite_percent_base;
                let base = self.ailment_base(Ailment::Ignite, sources, percent, crit_effect)?;
                if base > 0.0 {
                    parts[..5].copy_from_slice(&self.degen_parts(Damage::Fire, base)?);
                }
            }
            if poison > 0.0 {
                let sources = [Damage::Physical, Damage::Chaos];
                let percent = self.data.poison_percent_base;
                let base = self.ailment_base(Ailment::Poison, &sources, percent, crit_effect)?;
                if base > 0.0 {
                    parts[5..].copy_from_slice(&self.degen_parts(Damage::Chaos, base)?);
                }
            }
            for to in Damage::ALL {
                let at = to.at();
                self.add_degen(field::ENEMY_DEGEN[to], &[parts[at], parts[at + 5]])?;
            }
            sum = total(sum, &parts)?;
        }
        if sum == from_build {
            return self.set(field::TOTAL_DEGEN, Value::Nil);
        }
        self.set(field::TOTAL_DEGEN, sum)?;
        self.comprehensive_net_regen()
    }

    /// Damage per second of an ailment before "taken as"
    fn ailment_base(
        &self,
        ailment: Ailment,
        sources: &[Damage],
        percent: f64,
        crit_effect: f64,
    ) -> Step<f64> {
        let mut base = 0.0;
        for &damage in sources {
            base += self.num(field::TAKEN_DAMAGE[damage])?;
        }
        Ok(base
            * percent
            * (crit_effect / self.num(field::ENEMY_CRIT_EFFECT)?)
            * self.num(field::SELF_EFFECT[ailment])?
            / 100.0)
    }

    fn comprehensive_net_regen(&mut self) -> Step {
        let [life, mana, shield, ward] = self.regeneration()?;
        self.set(field::COMPREHENSIVE_NET_LIFE_REGEN, life)?;
        self.set(field::COMPREHENSIVE_NET_MANA_REGEN, mana)?;
        self.set(field::COMPREHENSIVE_NET_WARD_REGEN, ward)?;
        self.set(field::COMPREHENSIVE_NET_ENERGY_SHIELD_REGEN, shield)?;
        let mut drain = [0.0; 3];
        for damage in Damage::ALL {
            let degen = self.num_or_0(field::BUILD_DEGEN[damage])?
                + self.num_or_0(field::ENEMY_DEGEN[damage])?;
            if degen != 0.0 {
                self.drain(&mut drain, damage, degen)?;
            }
        }
        let recouped = |resource| self.num_or_0(field::RECOUP_RECOVERY_AVG[resource]);
        let life = life + recouped(Resource::Life)?
            - drain[0]
            - self.num_or_0(field::LIFE_LOSS_LOST_AVG)?;
        let mana = mana + recouped(Resource::Mana)? - drain[1];
        let shield = shield + recouped(Resource::EnergyShield)? - drain[2];
        self.set(field::COMPREHENSIVE_NET_LIFE_REGEN, life)?;
        self.set(field::COMPREHENSIVE_NET_MANA_REGEN, mana)?;
        self.set(field::COMPREHENSIVE_NET_ENERGY_SHIELD_REGEN, shield)?;
        self.set(
            field::COMPREHENSIVE_TOTAL_NET_REGEN,
            life + mana + ward + shield,
        )
    }
}
