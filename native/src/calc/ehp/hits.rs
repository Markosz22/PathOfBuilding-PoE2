//! Slice E-b, second part: hits to die up to "-- recoup". The repeated hits run
//! in native/src/ehp.rs, which production uses as well.
use super::Estimations;
use crate::calc::names::{Block, Category, Damage, Field, Key, field, name};
use crate::calc::tools::{BASE, min};
use crate::calc::{Refuse, Step};
use crate::ehp::{Ally, Damage as Damages, MAX_ITERATIONS, Pools, Simulation};

/// `alliesTakenBeforeYou`: life left and share of the damage in percent
const ALLIES: [(Field, Field); 7] = [
    (
        field::FROST_SHIELD_LIFE,
        field::FROST_SHIELD_DAMAGE_MITIGATION,
    ),
    (
        field::TOTAL_SPECTRE_LIFE,
        field::SPECTRE_ALLY_DAMAGE_MITIGATION,
    ),
    (field::TOTAL_TOTEM_LIFE, field::TOTEM_ALLY_DAMAGE_MITIGATION),
    (
        field::TOTAL_VAAL_REJUVENATION_TOTEM_LIFE,
        field::VAAL_REJUVENATION_TOTEM_ALLY_DAMAGE_MITIGATION,
    ),
    (
        field::TOTAL_RADIANCE_SENTINEL_LIFE,
        field::RADIANCE_SENTINEL_ALLY_DAMAGE_MITIGATION,
    ),
    (
        field::TOTAL_COMPANION_LIFE,
        field::COMPANION_ALLY_DAMAGE_MITIGATION,
    ),
    (field::ALLIED_ENERGY_SHIELD, field::SOUL_LINK_MITIGATION),
];
/// Lua takes damage from allies in the order of pairs(). That order is not
/// known here, and it matters from the second ally with life on.
const ALLY_ORDER: Refuse = Refuse::Unsupported("damage taken by allies depends on order");

/// The limit of the game data, if the simulation can take it
fn iterations(limit: i64) -> Step<u32> {
    let limit = u32::try_from(limit)
        .ok()
        .filter(|&limit| limit <= MAX_ITERATIONS);
    limit.ok_or(Refuse::Unsupported("too many iterations of hits"))
}

/// `DamageIn`
#[derive(Default)]
struct DamageIn {
    damage: Damages,
    /// Life, Mana, EnergyShield and Ward gained when hit, with GainWhenHit
    gain: Option<[f64; 4]>,
    limit_ehp_speedup: bool,
    track_recoupable: bool,
    track_life_loss_over_time: bool,
}

impl Estimations<'_> {
    /// CalcDefence.lua#E-b/main from "-- number of damaging hits"
    pub(super) fn hits(&mut self) -> Step {
        if self.category == Category::DamageOverTime {
            return Ok(());
        }
        let mut damage_in = DamageIn::default();
        for damage in Damage::ALL {
            damage_in.damage[damage.at()] = self.num(field::TAKEN_HIT[damage])?;
        }
        damage_in.limit_ehp_speedup = self.num(field::PREVENTED_LIFE_LOSS_TOTAL)? > 0.0;
        let hits = self.number_of_hits_to_die(&damage_in)?;
        self.set(field::NUMBER_OF_DAMAGING_HITS, hits)?;

        let mitigated = self.mitigated_hits(hits)?;
        self.set(field::NUMBER_OF_MITIGATED_DAMAGING_HITS, mitigated)?;
        let not_hit = self.num(field::CONFIGURED_NOT_HIT_CHANCE)?;
        let total = mitigated / (1.0 - not_hit / 100.0);
        self.set(field::TOTAL_NUMBER_OF_HITS, total)?;
        let ehp = total * self.num(field::TOTAL_ENEMY_DAMAGE_IN)?;
        self.set(field::TOTAL_EHP, ehp)?;
        let time = total * self.num(field::ENEMY_SKILL_TIME)?;
        self.set(field::EHP_SURVIVAL_TIME, time)
    }

    /// NumberOfMitigatedDamagingHits, with block, suppression, deflection and
    /// avoidance
    fn mitigated_hits(&mut self, unmitigated: f64) -> Step<f64> {
        let category = self.category;
        let average = category == Category::Average;
        let spell = matches!(category, Category::Spell | Category::SpellProjectile);
        // Lua reads this one for every category.
        let attack_block = self.num(field::EFFECTIVE_BLOCK[Block::Attack])?;
        let block_chance = match category {
            Category::Average => self.num(field::EFFECTIVE_AVERAGE_BLOCK_CHANCE)?,
            Category::Projectile => self.num(field::EFFECTIVE_BLOCK[Block::Projectile])?,
            Category::Spell => self.num(field::EFFECTIVE_BLOCK[Block::Spell])?,
            Category::SpellProjectile => {
                self.num(field::EFFECTIVE_BLOCK[Block::SpellProjectile])?
            }
            _ => attack_block,
        } / 100.0;
        let block_effect = 1.0 - block_chance * self.num(field::BLOCK_EFFECT)? / 100.0;
        let gains = !self.env.disable_ehp_gain_on_block.0.truthy();
        let [mut life, mut mana, mut shield, mut ward] = [0.0; 4];
        if gains {
            life = self.num(field::LIFE_ON_BLOCK)? * block_chance;
            mana = self.num(field::MANA_ON_BLOCK)? * block_chance;
            shield = self.num(field::ENERGY_SHIELD_ON_BLOCK)? * block_chance;
            ward = self.num(field::WARD_ON_BLOCK)? * block_chance;
            if spell {
                shield += self.num(field::ENERGY_SHIELD_ON_SPELL_BLOCK)? * block_chance;
            } else if average {
                shield += self.num(field::ENERGY_SHIELD_ON_SPELL_BLOCK)? / 2.0 * block_chance;
            }
        }
        // suppression
        let mut suppress_chance = 0.0;
        if spell || average {
            suppress_chance = self.num(field::EFFECTIVE_SPELL_SUPPRESSION_CHANCE)? / 100.0;
        }
        let mut suppression_effect = 1.0;
        let shield_on_suppress = self.num(field::ENERGY_SHIELD_ON_SUPPRESS)?;
        let life_on_suppress = self.num(field::LIFE_ON_SUPPRESS)?;
        let half = if average { 0.5 } else { 1.0 };
        // We include suppression in damage reduction if it is 100% otherwise we
        // handle it here.
        if suppress_chance < 1.0 {
            if average {
                suppress_chance /= 2.0;
            }
            shield += shield_on_suppress * suppress_chance;
            life += life_on_suppress * suppress_chance;
            let effect = self.num(field::SPELL_SUPPRESSION_EFFECT)?;
            suppression_effect = 1.0 - suppress_chance * effect / 100.0;
        } else {
            shield += shield_on_suppress * half;
            life += life_on_suppress * half;
        }
        let deflect_chance = self.num(field::DEFLECT_CHANCE)?;
        let deflect_multi = if deflect_chance < 100.0 {
            1.0 - deflect_chance * self.num(field::DEFLECT_EFFECT)? / 10000.0
        } else {
            1.0
        };
        // extra avoid chance
        let extra_avoid_chance = match category {
            Category::Projectile | Category::SpellProjectile => {
                self.num(field::AVOID_PROJECTILES_CHANCE)?
            }
            Category::Average => self.num(field::AVOID_PROJECTILES_CHANCE)? / 2.0,
            _ => 0.0,
        };
        let mut damage_in = DamageIn::default();
        let gain = [life, mana, shield, ward];
        if gains && gain.iter().any(|&gain| gain != 0.0) {
            damage_in.gain = Some(gain);
        }
        let specific_avoidance = self.out(field::SPECIFIC_TYPE_AVOIDANCE)?.truthy();
        let mut average_avoid_chance = 0.0;
        for damage in Damage::ALL {
            // With this flag Lua sets DamageIn[damageType.."EnergyShieldBypass"],
            // which nothing reads. The query can still raise.
            self.flag(&[name::BLOCKED_DAMAGE_DOESNT_BYPASS_ES])?;
            let mut avoid = 0.0;
            if specific_avoidance {
                let chance = self.num(field::AVOID_DAMAGE_CHANCE[damage])? + extra_avoid_chance;
                avoid = min(chance, self.data.avoid_chance_cap);
                // unlucky config to lower the value of block, dodge, evade etc for ehp
                let worst_of = self.env.ehp_unlucky_worst_of.unwrap_or(1.0);
                if worst_of > 1.0 {
                    avoid = avoid / 100.0 * avoid;
                    if worst_of == 4.0 {
                        avoid = avoid / 100.0 * avoid;
                    }
                }
                average_avoid_chance += avoid;
            }
            let taken = block_effect * suppression_effect * deflect_multi * (1.0 - avoid / 100.0);
            damage_in.damage[damage.at()] = self.num(field::TAKEN_HIT[damage])? * taken;
        }
        // recoup initialisation
        if self.num(field::ANY_RECOUP)? > 0.0 {
            damage_in.track_recoupable = true;
            for damage in Damage::ALL {
                self.set(field::RECOUPABLE_DAMAGE_TAKEN[damage], 0.0)?;
            }
        }
        // taken over time degen initialisation
        if self.num(field::PREVENTED_LIFE_LOSS_TOTAL)? > 0.0 {
            damage_in.track_life_loss_over_time = true;
            self.set(field::LIFE_LOSS_LOST_OVER_TIME, 0.0)?;
            self.set(field::LIFE_BELOW_HALF_LOSS_LOST_OVER_TIME, 0.0)?;
        }
        damage_in.limit_ehp_speedup = damage_in.track_recoupable
            || damage_in.track_life_loss_over_time
            || damage_in.gain.is_some();
        average_avoid_chance /= 5.0;
        let chance = 100.0
            * (block_effect
                * suppression_effect
                * deflect_multi
                * (1.0 - average_avoid_chance / 100.0));
        self.set(field::CONFIGURED_DAMAGE_CHANCE, chance)?;
        if chance != 100.0 || damage_in.limit_ehp_speedup {
            self.number_of_hits_to_die(&damage_in)
        } else {
            Ok(unmitigated)
        }
    }

    /// numberOfHitsToDie and calcs.simulateHits
    fn number_of_hits_to_die(&mut self, damage_in: &DamageIn) -> Step<f64> {
        let total = damage_in.damage.iter().fold(0.0, |sum, part| sum + part);
        if total == 0.0 {
            return Ok(f64::INFINITY);
        }
        let mut simulation = self.simulation(damage_in.damage)?;
        simulation.initial.deferred = self.num_or_0(field::LIFE_LOSS_LOST_OVER_TIME)?;
        simulation.initial.low_deferred =
            self.num_or_0(field::LIFE_BELOW_HALF_LOSS_LOST_OVER_TIME)?;
        if let Some(gain) = damage_in.gain {
            simulation.gain = gain;
            simulation.gain_on_hit = 1;
        }
        if damage_in.limit_ehp_speedup {
            simulation.speed = 4.0;
        }
        let (hits, pools) = simulation.run();
        let Some(hits) = hits else {
            return Ok(f64::INFINITY);
        };
        if damage_in.track_recoupable {
            for damage in Damage::ALL {
                let field = field::RECOUPABLE_DAMAGE_TAKEN[damage];
                self.set(field, self.num(field)? + pools.recoup[damage.at()])?;
            }
        }
        if damage_in.track_life_loss_over_time {
            let (field, low) = (
                field::LIFE_LOSS_LOST_OVER_TIME,
                field::LIFE_BELOW_HALF_LOSS_LOST_OVER_TIME,
            );
            self.set(field, self.num(field)? + pools.deferred)?;
            self.set(low, self.num(low)? + pools.low_deferred)?;
        }
        Ok(hits)
    }

    /// What reducePoolsByDamage starts from without a table, and what a hit
    /// reads. Nothing that a hit reads changes between hits, so the queries run
    /// once. The `poolTable` of numberOfHitsToDie also has the life loss that is
    /// lost over time so far. Without a table it starts at 0.
    pub(super) fn simulation(&self, damage: Damages) -> Step<Simulation> {
        let data = self.data;
        let mut allies = [Ally {
            remaining: 0.0,
            fraction: 0.0,
        }; 7];
        let mut ally_count = 0;
        for (life, percent) in ALLIES {
            let life = self.out(life)?;
            // An ally without life takes nothing.
            if life.truthy() && life.num()? > 0.0 {
                allies[ally_count] = Ally {
                    remaining: life.num()?,
                    fraction: self.num(percent)? / 100.0,
                };
                ally_count += 1;
            }
        }
        if ally_count > 1 {
            return Err(ALLY_ORDER);
        }
        let shared_mom = self.num(field::SHARED_MIND_OVER_MATTER)?;
        let mut aegis = [0.0; 5];
        let (mut guard, mut guard_rate) = ([0.0; 5], [0.0; 5]);
        let (mut bypass, mut mom) = ([0.0; 5], [0.0; 5]);
        for damage in Damage::ALL {
            let at = damage.at();
            aegis[at] = self.num_or_0(field::AEGIS[damage])?;
            guard[at] = self.num_or_0(field::GUARD_ABSORB[damage])?;
            guard_rate[at] = self.num(field::GUARD_ABSORB_RATE[damage])?;
            bypass[at] = self.num(field::ENERGY_SHIELD_BYPASS[damage])? / 100.0;
            mom[at] = min(
                shared_mom + self.num(field::MIND_OVER_MATTER[damage])?,
                100.0,
            ) / 100.0;
        }
        let below_half_prevented = self.sum(BASE, &[name::LIFE_LOSS_BELOW_HALF_PREVENTED])?;
        Ok(Simulation {
            initial: Pools {
                life: self.num_or_0(field::LIFE_RECOVERABLE)?,
                mana: self.num_or_0(field::MANA_UNRESERVED)?,
                es: self.num(field::ENERGY_SHIELD_RECOVERY_CAP)?,
                ward: self.num_or_0(field::WARD)?,
                aegis,
                elemental: self.num_or_0(field::SHARED_ELEMENTAL_AEGIS)?,
                shared: self.num_or_0(field::SHARED_AEGIS)?,
                guard,
                shared_guard: self.num_or_0(field::SHARED_GUARD_ABSORB)?,
                allies,
                deferred: 0.0,
                low_deferred: 0.0,
                recoup: [0.0; 5],
            },
            damage,
            guard_rate,
            shared_rate: self.num(field::SHARED_GUARD_ABSORB_RATE)?,
            bypass,
            mom,
            max_life: self.num(field::LIFE)?,
            prevention: self.num(field::PREVENTED_LIFE_LOSS)?,
            low_prevention: below_half_prevented,
            arctic_hits: self.num(field::VAAL_ARCTIC_ARMOUR_LIFE)?,
            arctic_mitigation: self.num(field::VAAL_ARCTIC_ARMOUR_MITIGATION)?,
            gain: [0.0; 4],
            max_damage: data.ehp_calc_max_damage,
            speed: data.ehp_calc_speed_up,
            max_iterations: iterations(data.ehp_calc_max_iterations_to_calc)?,
            ally_count: ally_count as u32,
            double_chaos: u8::from(!self.flag(&[name::CHAOS_NOT_DOUBLE_ES_DAMAGE])?),
            eternal: u8::from(self.flag(&[name::ETERNAL_LIFE])?),
            ward_applies: u8::from(self.ward_applies()?),
            prevent: u8::from(self.num(field::PREVENTED_LIFE_LOSS_TOTAL)? > 0.0),
            below_half: u8::from(self.num(field::PREVENTED_LIFE_LOSS_BELOW_HALF)? != 0.0),
            gain_on_hit: 0,
            record: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::iterations;

    /// No made state reaches this, because the game data is loaded only once.
    #[test]
    fn refuses_more_iterations_than_the_simulation_takes() {
        assert!(iterations(50).is_ok_and(|limit| limit == 50));
        assert!(iterations(512).is_ok());
        assert!(iterations(513).is_err());
        assert!(iterations(-1).is_err());
    }
}
