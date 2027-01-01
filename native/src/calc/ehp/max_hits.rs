//! Slice E-c, the largest hit that each damage type can deal without killing,
//! and the pool against damage over time.
use super::Estimations;
use super::pools::behind;
use crate::calc::names::{Damage, Field, Key, field, name};
use crate::calc::tools::{Exponent, max, min, pow, round};
use crate::calc::{Refuse, Step};

/// Allies that take damage before the actor, in the order of their pools here:
/// life and share of the damage in percent
const ALLIES: [(Field, Field); 5] = [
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
];

/// A pool behind another that takes `percent` of the damage
fn protected(pool: f64, before: f64, percent: f64) -> f64 {
    let share = 1.0 - percent / 100.0;
    behind(pool, before / (percent / 100.0) * share, share)
}

impl Estimations<'_> {
    /// "-- pvp"
    pub(super) fn pvp(&mut self) -> Step {
        if !self.env.pvp_scaling.0.truthy() {
            return Ok(());
        }
        let data = self.data;
        let time = self.num(field::ENEMY_SKILL_TIME)?;
        let multiplier = self.env.enemy_multiplier_pvp_damage.unwrap_or(100.0) / 100.0;
        let total = self.num(field::TOTAL_TAKEN_HIT)?;
        let non_elemental = (self.num(field::TAKEN_HIT[Damage::Physical])?
            + self.num(field::TAKEN_HIT[Damage::Chaos])?)
            / total;
        let elemental = 1.0 - non_elemental;
        let portion = |exponent: f64, factor: f64, share: f64| -> Step<f64> {
            let scaled = pow(total / time / factor, Exponent::Fixed(exponent))?;
            Ok(scaled * time * factor * share)
        };
        let non_elemental = portion(
            data.pvp_non_elemental1,
            data.pvp_non_elemental2,
            non_elemental,
        )?;
        let elemental = portion(data.pvp_elemental1, data.pvp_elemental2, elemental)?;
        self.set(
            field::PVP_TOTAL_TAKEN_HIT,
            (non_elemental + elemental) * multiplier,
        )
    }

    /// "-- maximum hit taken"
    pub(super) fn maximum_hits(&mut self) -> Step {
        self.total_hit_pools()?;
        let (mut minimum, mut second) = (f64::INFINITY, f64::INFINITY);
        for damage in Damage::ALL {
            let hit = self.maximum_hit(damage)?;
            self.set(field::MAXIMUM_HIT_TAKEN[damage], hit)?;
            if hit < minimum {
                (second, minimum) = (minimum, hit);
            } else if hit < second {
                second = hit;
            }
        }
        // second minimum used for power calcs, as there are issues using average
        // or minimum
        self.set(field::SECOND_MINIMAL_MAXIMUM_HIT_TAKEN, second)
    }

    /// "fix total pools, as they aren't used anymore"
    fn total_hit_pools(&mut self) -> Step {
        let shared_aegis = self.num(field::SHARED_AEGIS)?;
        let frost_shield = self.num(field::FROST_SHIELD_LIFE)?;
        for damage in Damage::ALL {
            let mut pool = self.num(field::TOTAL_HIT_POOL[damage])?;
            // Asked again for each type, because it can depend on the pools before
            if self.ward_applies()? {
                pool += self.num(field::WARD)?;
            }
            let elemental = if super::elemental(damage) {
                self.num_or_0(field::AEGIS_DISPLAY[damage])?
            } else {
                0.0
            };
            pool += max(
                max(self.num(field::AEGIS[damage])?, shared_aegis),
                elemental,
            );
            // guard skill
            let rate = self.shared_or(
                field::SHARED_GUARD_ABSORB_RATE,
                field::GUARD_ABSORB_RATE[damage],
            )?;
            if rate > 0.0 {
                let absorb =
                    self.shared_or(field::SHARED_GUARD_ABSORB, field::GUARD_ABSORB[damage])?;
                if rate >= 100.0 {
                    pool += absorb;
                } else {
                    pool = protected(pool, absorb, rate);
                }
            }
            if frost_shield > 0.0 {
                let percent = self.num(field::FROST_SHIELD_DAMAGE_MITIGATION)?;
                pool = protected(pool, frost_shield, percent);
            }
            for (life, percent) in ALLIES {
                pool =
                    self.behind_ally(pool, life, percent, life == field::TOTAL_COMPANION_LIFE)?;
            }
            let (life, percent) = (field::ALLIED_ENERGY_SHIELD, field::SOUL_LINK_MITIGATION);
            pool = self.behind_ally(pool, life, percent, false)?;
            self.set(field::TOTAL_HIT_POOL[damage], pool)?;
        }
        Ok(())
    }

    /// `output[shared] or 0 + output[own] or 0`, which Lua reads as
    /// `output[shared] or (0 + output[own]) or 0`: what guards one damage type
    /// only counts without a shared value.
    fn shared_or(&self, shared: Field, own: Field) -> Step<f64> {
        let shared = self.out(shared)?;
        if shared.truthy() {
            shared.num()
        } else {
            Ok(0.0 + self.num(own)?)
        }
    }

    /// The pool behind an ally, if there is one. Only companions can take all of
    /// the damage.
    fn behind_ally(&self, pool: f64, life: Field, percent: Field, companions: bool) -> Step<f64> {
        let life = self.out(life)?;
        if !(life.truthy() && life.num()? > 0.0) {
            return Ok(pool);
        }
        let (life, percent) = (life.num()?, self.num(percent)?);
        if companions && percent >= 100.0 {
            return Ok(pool + life);
        }
        Ok(protected(pool, life, percent))
    }

    /// `<Type>MaximumHitTaken`
    fn maximum_hit(&self, damage: Damage) -> Step<f64> {
        let mut lowest = f64::INFINITY;
        let mut smoothing = false;
        for to in Damage::ALL {
            let percent = self.shifts.hit[damage.at()][to.at()];
            let taken_flat = self.num(field::TAKEN_FLAT[to])?;
            if percent > 0.0 || taken_flat != 0.0 {
                let (hit, approximate) = self.maximum_part(damage, to, percent, taken_flat)?;
                lowest = min(lowest, hit);
                smoothing |= approximate;
            }
        }
        let enemy_mult = self.num(field::ENEMY_DAMAGE_MULT[damage])?;
        if lowest == f64::INFINITY {
            return Ok(lowest);
        }
        if smoothing {
            lowest = self.smoothed(damage, lowest)?;
        }
        Ok(round(lowest / enemy_mult))
    }

    /// The hit of type `damage` whose part taken as `to` alone would use up the
    /// pool, and whether other parts make it an approximation
    fn maximum_part(
        &self,
        damage: Damage,
        to: Damage,
        percent: f64,
        taken_flat: f64,
    ) -> Step<(f64, bool)> {
        let armour = self.num(field::EFFECTIVE_APPLIED_ARMOUR[to])?;
        let part = percent / 100.0;
        let pool = self.num(field::TOTAL_HIT_POOL[to])?;
        let taken_multi = self.num(field::AFTER_REDUCTION_TAKEN_HIT_MULTI[to])?
            * (1.0 - self.num(field::VAAL_ARCTIC_ARMOUR_MITIGATION)?);
        if part <= 0.0 {
            let without_incoming = max(taken_flat, 0.0) * taken_multi;
            let hit = if without_incoming >= pool {
                0.0
            } else {
                f64::INFINITY
            };
            return Ok((hit, false));
        }
        let resist = self.num(field::RESIST_TAKEN_HIT_MULTI[to])?;
        if armour == 0.0 && percent == 100.0 {
            // use a simpler calculation for no armour DR
            let reduction = resist * (1.0 - self.num(field::DAMAGE_REDUCTION[to])? / 100.0);
            let hit = max(pool / part / reduction - taken_flat, 0.0) / taken_multi;
            return Ok((hit, false));
        }
        // Lua explains the formula: the hit solves a quadratic equation, because
        // the reduction by armour depends on it.
        let flat_reduction = self.base_damage_reduction_when_hit(to)? / 100.0;
        let overwhelm = if self.flag(&[name::SELF_IGNORE_DAMAGE_REDUCTION[to]])? {
            0.0
        } else {
            self.num(field::ENEMY_OVERWHELM[to])?
        };
        let ratio = self.data.armour_ratio;
        let not_reduced = 1.0 - flat_reduction + overwhelm / 100.0;
        let before_resist = (pool / taken_multi - taken_flat) / (part * resist);
        let a = ratio * part * not_reduced;
        let b = armour * not_reduced - armour - before_resist * ratio * part;
        let c = -before_resist * armour;
        let raw = if a != 0.0 {
            (max(b * b - 4.0 * a * c, 0.0).sqrt() - b) / (2.0 * a)
        } else {
            f64::INFINITY
        };
        // tack on some caps
        let unreduced =
            pool / part / resist / taken_multi * (1.0 - taken_flat * taken_multi / pool);
        let reduction_max = self.num(field::DAMAGE_REDUCTION_MAX_OF[damage])?;
        let reduced = unreduced / (1.0 - (reduction_max - overwhelm) / 100.0);
        let hit = max(min(raw, reduced), unreduced).floor();
        Ok((hit, percent != 100.0))
    }

    /// passIncomingDamage after the passes that bring the overkill close to 0
    fn smoothed(&self, damage: Damage, mut incoming: f64) -> Step<f64> {
        // Not shared by the damage types: the modifiers in it can depend on the
        // maximum hits before.
        let mut pools = self.simulation([0.0; 5])?;
        let mut previous: Option<f64> = None;
        for pass in 1..=self.data.max_hit_smoothing_passes {
            let [_, parts] = self.taken_parts(incoming, damage)?;
            pools.damage = parts.map(|part| part.unwrap_or(0.0));
            let (_, overkill, remaining) = pools.hit_once();
            let overkill = overkill - remaining;
            let mut ratio = 0.0;
            let (mut nan, mut number) = (false, false);
            for to in Damage::ALL {
                if parts[to.at()].is_none() {
                    continue;
                }
                let pool = self.num_or_0(field::TOTAL_HIT_POOL[to])?;
                if pool > 0.0 {
                    let part = (overkill + pool) / pool;
                    nan |= part.is_nan();
                    number |= !part.is_nan();
                    ratio = max(ratio, part);
                }
            }
            // max() takes its second operand if one is NaN, and Lua goes through
            // the parts in the order of pairs().
            if nan && number {
                return Err(Refuse::Unsupported(
                    "the ratio of a maximum hit depends on order",
                ));
            }
            if ratio <= 0.0 {
                ratio = 1.0;
            }
            let mut step = 1.0;
            if let Some(previous) = previous
                && previous != 0.0
                && !previous.is_nan()
            {
                step = min(((overkill - previous) / previous).abs(), 2.0);
            }
            let adjust = if step > 1.0 {
                -overkill / step
            } else if pass > 1 {
                -overkill * step
            } else {
                0.0
            };
            previous = Some(overkill);
            incoming = (incoming + adjust) / ratio.sqrt();
            if overkill < 1.0 && overkill > -1.0 {
                break;
            }
        }
        Ok(incoming)
    }

    /// "-- effective health pool vs dots"
    pub(super) fn dot_ehp(&mut self) -> Step {
        for damage in Damage::ALL {
            let pool = self.num(field::TOTAL_POOL[damage])?;
            let taken = self.num(field::TAKEN_DOT_MULT[damage])?;
            self.set(field::DOT_EHP[damage], pool / taken)?;
        }
        Ok(())
    }
}
