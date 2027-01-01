//! Slice E-b: the functions of CalcDefence.lua that CalcDefence calls for the
//! maximum hit and CalcOffence for damage to yourself. Nothing here writes.
use super::{Estimations, elemental, if_elemental};
use crate::calc::data::Static;
use crate::calc::names::{Damage, Key, Name, field, name};
use crate::calc::query::{Calc, Db, FrameId};
use crate::calc::tools::{BASE, INC, max, min, round};
use crate::calc::{Refuse, Step};
use crate::defence::pob_armour_reduction;
use crate::ehp::Pools;

/// Lua adds the parts in the order of pairs(), which is not known here.
const PART_ORDER: Refuse = Refuse::Unsupported("the sum of taken damage depends on order");

/// Whether adding the parts gives the same sum in every order: at most two are
/// not 0, or all are whole and small enough to add without rounding.
pub(super) fn any_order(parts: &[Option<f64>]) -> bool {
    let mut parts = parts.iter().flatten().filter(|&&part| part != 0.0);
    let exact = |part: &f64| part.trunc() == *part && part.abs() < 1e15;
    parts.clone().all(exact) || parts.nth(2).is_none()
}

/// calcs.applyDmgTakenConversion: totalDamageTaken. `mods` is skillModList. The parts are only for
/// a breakdown.
pub(crate) fn dmg_taken_conversion(
    calc: &Calc,
    data: &Static,
    (mods, output): (Db, FrameId),
    source: Damage,
    base: f64,
) -> Step<f64> {
    let sum = |kind, names: &[Name]| calc.sum(mods, kind, None, names);
    let flag = |name| -> Step<bool> { Ok(calc.flag(mods, None, &[name])?.truthy()) };
    let num = |field| calc.num(output, field);
    // `flag and 0 or output[first] or output[second]`
    let unless = |ignored, first, second| -> Step<f64> {
        if flag(ignored)? {
            return Ok(0.0);
        }
        let second = calc.out(output, second)?;
        calc.out(output, first)?.or(second).num()
    };
    let percent_applies = |without, applies| -> Step<f64> {
        if flag(without)? {
            return Ok(0.0);
        }
        sum(BASE, &[applies])
    };
    let mut shift = [0.0; 5];
    let mut total_taken_as = 0.0;
    for damage in Damage::ALL {
        let taken_as = sum(
            BASE,
            &[
                name::DAMAGE_TAKEN_AS[source][damage],
                name::DAMAGE_FROM_HITS_TAKEN_AS[source][damage],
                if_elemental(source, name::ELEMENTAL_DAMAGE_TAKEN_AS[damage]),
                if_elemental(source, name::ELEMENTAL_DAMAGE_FROM_HITS_TAKEN_AS[damage]),
            ],
        )?;
        shift[damage.at()] = taken_as;
        total_taken_as += taken_as;
    }
    let mut total = 0.0;
    for damage in Damage::ALL {
        let taken_as = if damage == source {
            max(1.0 - total_taken_as / 100.0, 0.0)
        } else {
            shift[damage.at()] / 100.0
        };
        if taken_as == 0.0 {
            continue;
        }
        let part = base * taken_as;
        let names = [
            name::DAMAGE_TAKEN,
            name::DAMAGE_TAKEN_OF[damage],
            name::DAMAGE_TAKEN_WHEN_HIT,
            name::DAMAGE_TAKEN_WHEN_HIT_OF[damage],
        ];
        let mut inc = sum(INC, &names)?;
        let mut more = calc.more(mods, None, &names)?;
        if elemental(damage) {
            let names = [
                name::ELEMENTAL_DAMAGE_TAKEN,
                name::ELEMENTAL_DAMAGE_TAKEN_WHEN_HIT,
            ];
            inc += sum(INC, &names)?;
            more *= calc.more(mods, None, &names)?;
        }
        let taken_mods = max((1.0 + inc / 100.0) * more, 0.0);
        let reduction = unless(
            name::SELF_IGNORE_BASE_DAMAGE_REDUCTION[damage],
            field::BASE_DAMAGE_REDUCTION_WHEN_HIT[damage],
            field::BASE_DAMAGE_REDUCTION[damage],
        )?;
        let resist = unless(
            name::SELF_IGNORE_RESISTANCE[damage],
            field::RESIST_WHEN_HIT[damage],
            field::RESIST[damage],
        )?;
        let armour = percent_applies(
            name::ARMOUR_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[damage],
            name::ARMOUR_APPLIES_TO_DAMAGE_TAKEN[damage],
        )?;
        let evasion = percent_applies(
            name::EVASION_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[damage],
            name::EVASION_APPLIES_TO_DAMAGE_TAKEN[damage],
        )?;
        let energy_shield = percent_applies(
            name::ENERGY_SHIELD_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[damage],
            name::ENERGY_SHIELD_APPLIES_TO_DAMAGE_TAKEN[damage],
        )?;
        let reduction_max = num(field::DAMAGE_REDUCTION_MAX_OF[damage])?;
        let mut armour_reduct = 0.0;
        if armour > 0.0 || evasion > 0.0 || energy_shield > 0.0 {
            let armour =
                (num(field::ARMOUR)? * armour / 100.0) * (1.0 + num(field::ARMOUR_DEFENSE)?);
            let armour = armour
                + num(field::EVASION)? * evasion / 100.0
                + num(field::ENERGY_SHIELD)? * energy_shield / 100.0;
            let reduct = if armour != 0.0 && part != 0.0 {
                pob_armour_reduction(armour, part, data.armour_ratio)
            } else {
                0.0
            };
            armour_reduct = min(reduction_max, round(reduct));
        }
        let reduct = max(min(reduction_max, armour_reduct + reduction), 0.0);
        let reduct_mult = (1.0 - reduct / 100.0) * taken_mods;
        total += part * ((1.0 - resist / 100.0) * reduct_mult);
    }
    Ok(total)
}

impl Estimations<'_> {
    /// calcs.applyDmgTakenConversion for a skill whose modifiers are the actor's
    pub(super) fn apply_dmg_taken_conversion(&self, source: Damage, base: f64) -> Step<f64> {
        let of = (self.actor.mod_db, self.actor.output);
        dmg_taken_conversion(&self.calc, self.data, of, source, base)
    }

    /// damageMitigationMultiplierForType
    fn damage_mitigation_multiplier(&self, from: Damage, damage: f64, to: Damage) -> Step<f64> {
        let armour = self.num(field::EFFECTIVE_APPLIED_ARMOUR[to])?;
        let armour_reduct = pob_armour_reduction(armour, damage, self.data.armour_ratio);
        let reduction = self.base_damage_reduction_when_hit(to)?;
        // The maximum is that of the type before "taken as".
        let reduction_max = self.num(field::DAMAGE_REDUCTION_MAX_OF[from])?;
        let total = min(reduction_max, armour_reduct + reduction);
        let overwhelm = if self.flag(&[name::SELF_IGNORE_DAMAGE_REDUCTION[to]])? {
            0.0
        } else {
            self.num(field::ENEMY_OVERWHELM[to])?
        };
        let mult = 1.0 - max(min(reduction_max, total - overwhelm), 0.0) / 100.0;
        Ok(self.num(field::RESIST_TAKEN_HIT_MULTI[to])? * mult)
    }

    /// calcs.takenHitFromDamage: receivedDamageSum and `damages`
    pub(super) fn taken_hit_from_damage(
        &self,
        raw: f64,
        damage: Damage,
    ) -> Step<(f64, [Option<f64>; 5])> {
        let [added, parts] = self.taken_parts(raw, damage)?;
        if !any_order(&added) {
            return Err(PART_ORDER);
        }
        let sum = added.iter().flatten().fold(0.0, |sum, part| sum + part);
        Ok((sum, parts))
    }

    /// The same without the sum: its parts, and `damages`
    pub(super) fn taken_parts(&self, raw: f64, damage: Damage) -> Step<[[Option<f64>; 5]; 2]> {
        let mut parts = [None; 5];
        // Also what Lua adds to the sum but leaves out of the table
        let mut added = [None; 5];
        for to in Damage::ALL {
            let percent = self.shifts.hit[damage.at()][to.at()];
            let taken_flat = self.num(field::TAKEN_FLAT[to])?;
            if !(percent > 0.0 || taken_flat != 0.0) {
                continue;
            }
            let converted = raw * percent / 100.0;
            let vaal_arctic = self.vaal_arctic_armour_mitigation()?;
            let mult = self.damage_mitigation_multiplier(damage, converted, to)?;
            let after = self.num(field::AFTER_REDUCTION_TAKEN_HIT_MULTI[to])?;
            let reduced =
                round(max(converted * mult + taken_flat, 0.0) * after) * (1.0 - vaal_arctic);
            added[to.at()] = Some(reduced);
            if reduced > 0.0 || percent > 0.0 {
                parts[to.at()] = Some(reduced);
            }
        }
        Ok([added, parts])
    }

    /// calcs.reducePoolsByDamage(nil, damages, actor): the pools after the hit,
    /// OverkillDamage and hitPoolRemaining
    pub(super) fn reduce_pools(&self, damages: &[Option<f64>; 5]) -> Step<(Pools, f64, f64)> {
        let damages = damages.map(|part| part.unwrap_or(0.0));
        Ok(self.simulation(damages)?.hit_once())
    }
}

#[cfg(test)]
mod tests {
    use super::any_order;

    #[test]
    fn sums_that_depend_on_order_are_known() {
        let some = |parts: [f64; 5]| parts.map(Some);
        assert!(any_order(&some([3.0, 4e14, 7.0, 0.0, 1.0])));
        assert!(any_order(&some([0.1, 0.0, 0.0, 0.0, 0.2])));
        assert!(!any_order(&some([0.1, 0.2, 0.4, 0.0, 0.0])));
        assert!(!any_order(&some([1e300, 1.0, 1.0, 0.0, 0.0])));
        assert!(any_order(&[None; 5]));
    }
}
