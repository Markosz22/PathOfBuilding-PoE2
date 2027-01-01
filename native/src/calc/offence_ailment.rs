//! Ailments, Decay and burning ground of calcs.offence, in the statement order of CalcOffence.lua.
//!
//! `ailments` is section O-f, from the flags of the ailments, which end section O-e, up to the
//! damage over time of the skill. Two blocks of upstream can never run and have no code here: a freeze and an impale need
//! a chance that the same pass has just set to 0. What only a breakdown shows is not calculated.
use super::cfg::{CfgId, Cfgs, CondId, Conds, Parent};
use super::data::{Flag, Static};
use super::names::{
    Ailment, AilmentKind, Condition, Damage, Dotting, Field, Inflicted, Key, Lasting, Lower, Name,
    Poise, condition, field, name, source,
};
use super::offence::{Offence, Type};
use super::offence_head::{Pass, when};
use super::offence_speed::Combine;
use super::query::{Binding, FrameId, From, Mod};
use super::tools::{Exponent, max, min, mod_, pow, round};
use super::{Refuse, Step};
use crate::store::{BASE, Cfg, FLAG, INC, Row, Snapshot, Sym, Value};

/// The damage types of Bleed, Poison and Ignite. `ailments` checks them against the data.
const DAMAGE_TYPE: [Damage; 3] = [Damage::Physical, Damage::Chaos, Damage::Fire];
/// nonDamagingAilmentsConfig
const LASTING: [Ailment; 2] = [Ailment::Chill, Ailment::Shock];

fn is_elemental(kind: Damage) -> bool {
    matches!(kind, Damage::Lightning | Damage::Cold | Damage::Fire)
}

/// flags and keywordFlags of bleedCfg, poisonCfg and igniteCfg. Lua raises for a pass without them.
fn dot_masks(data: &Static, of: &Cfg, ailment: Dotting, kind: Damage) -> Option<(i64, i64)> {
    let (own, keywords) = (of.flags?, of.keywords?);
    let mut flags = data.dot | data.ailment | (own & data.weapon_mask);
    if own & data.melee != 0 {
        flags |= data.melee_hit;
    }
    // checkWeapon1HFlags
    flags |= own & data.weapon1h;
    let keywords = keywords & !data.keyword_hit;
    let own = data.keyword_dotting[ailment.at()] | data.keyword_ailment;
    Some((flags, keywords | own | data.keyword_dot[kind.at()]))
}

/// The cfgs that the section builds, made once for a skill. Only their masks, overrideCond and
/// skillStats can differ between candidates.
pub(crate) struct DotCfgs {
    /// activeSkill.bleedCfg, poisonCfg and igniteCfg, by `pass_at`
    pub(super) by_pass: [Option<[CfgId; 3]>; 3],
    /// critCfg, the cfg of the pass for a critical hit
    critical: [Option<CfgId>; 3],
    /// `{ BleedAggravated = true }`
    aggravated: CondId,
    /// activeSkill.decayCfg
    pub(super) decay: CfgId,
    /// dotTakenCfg and dotTypeCfg of the burning ground
    burning_taken: CfgId,
    burning_type: CfgId,
    /// `by_order` of a modifier of the base, so the order of pairs() could matter. Those of a
    /// candidate are looked at in each calculation.
    pub(super) ordered: bool,
}

/// A skill without weapons, the main hand and the off hand
fn pass_at(hand: Option<usize>) -> usize {
    hand.map_or(0, |hand| hand + 1)
}

/// Whether a modifier depends on something that the block of Chill or Shock writes
pub(super) fn by_order(row: &Row) -> bool {
    let mut found = false;
    for tag in row.tags.iter() {
        tag.probes(
            |_| {},
            |stat| {
                found |= LASTING.iter().any(|&ailment| {
                    stat.field == field::AILMENT_CHANCE[ailment]
                        || stat.field == field::AILMENT_DURATION[ailment]
                        || stat.field == field::AILMENT_EFFECT_MOD[ailment]
                });
            },
        );
    }
    found
}

impl DotCfgs {
    pub(crate) fn new(
        base: &Snapshot,
        cfgs: &mut Cfgs,
        binding: &Binding,
        data: &Static,
        (skill, cond): (CfgId, CondId),
        weapons: [Option<CfgId>; 2],
    ) -> DotCfgs {
        let of = cfgs.get(skill);
        let decay = Cfg {
            flags: Some(data.dot),
            keywords: of
                .keywords
                .map(|own| own & !data.keyword_hit | data.keyword_dot[Damage::Chaos.at()]),
            skill_name: of.skill_name,
            skill_lower: of.skill_lower,
            summon_lower: of.summon_lower,
            skill_game_id: of.skill_game_id,
            summon_game_id: of.summon_game_id,
            skill_part: of.skill_part,
            skill_types: of.skill_types.clone(),
            slot_name: of.slot_name,
            ..Cfg::default()
        };
        let skill_dist = of.skill_dist;
        let critical = [(sym(binding, condition::CRITICAL_STRIKE), Value::True)];
        let by_pass = [Some(skill), weapons[0], weapons[1]].map(|pass| {
            let (pass, own) = (pass?, cfgs.table(pass?)?);
            let cond = cfgs.add_conditions(&critical, Parent::Either(cond, own));
            Some(Dotting::ALL.map(|ailment| {
                let kind = DAMAGE_TYPE[ailment.at()];
                let (flags, keywords) = dot_masks(data, cfgs.get(pass), ailment, kind).unzip();
                cfgs.add(Cfg {
                    flags,
                    keywords,
                    skill_cond: Some(Conds::Table(cond)),
                    skill_dist,
                    ..decay.clone()
                })
            }))
        });
        let critical = [Some(skill), weapons[0], weapons[1]].map(|pass| {
            let (crit, cond) = (cfgs.copy(pass?), cfgs.table(pass?)?);
            cfgs.chain(crit, &critical, cond);
            Some(crit)
        });
        let aggravated = [(sym(binding, condition::BLEED_AGGRAVATED), Value::True)];
        let mut burning = |keywords| {
            cfgs.add(Cfg {
                flags: Some(data.dot),
                keywords: Some(keywords),
                ..Cfg::default()
            })
        };
        let ordered = base.arena.rows.iter().any(by_order);
        DotCfgs {
            by_pass,
            critical,
            burning_taken: burning(0),
            burning_type: burning(data.keyword_dot[Damage::Fire.at()]),
            decay: cfgs.add(decay),
            aggravated: cfgs.add_conditions(&aggravated, Parent::None),
            ordered,
        }
    }
}

fn sym(binding: &Binding, condition: Condition) -> Sym {
    binding.condition(condition).sym
}

/// `ailment` as an index of the families that know every ailment
fn inflicted(ailment: Dotting) -> Inflicted {
    Inflicted::ALL[ailment.at()]
}

/// The chance that a hit inflicts an ailment and its average damage: calcAilmentDamage. `source` is
/// its effectiveCritChance, and the pairs are those of a hit and of a crit.
fn instance(chance: [f64; 2], source: f64, damage: [f64; 2]) -> (f64, f64) {
    let from_hit = chance[0] * (1.0 - source / 100.0);
    let from_crit = chance[1] * source / 100.0;
    let chance = from_hit + from_crit;
    let hit = damage[0] * from_hit / (from_hit + from_crit);
    let crit = damage[1] * from_crit / (from_hit + from_crit);
    (chance, hit + crit)
}

/// The minimum and maximum of all hits, then those of all crits
type Ranges = [f64; 4];

impl Offence<'_> {
    fn enemy_inc(&self, cfg: Option<CfgId>, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.place.enemy_db, INC, cfg, names)
    }
    fn enemy_base(&self, cfg: Option<CfgId>, name: Name) -> Step<f64> {
        self.calc.sum(self.place.enemy_db, BASE, cfg, &[name])
    }
    fn enemy_mod(&self, cfg: Option<CfgId>, names: &[Name]) -> Step<f64> {
        mod_(&self.calc, self.place.enemy_db, cfg, names)
    }
    fn pass_more(&self, pass: Pass, names: &[Name]) -> Step<f64> {
        self.calc.more(self.place.mods, Some(pass.cfg), names)
    }
    /// `table[env.enemyLevel]`
    fn by_level(&self, table: &[f64]) -> Step<f64> {
        self.per_level(table, self.skill.enemy_level.map_or(Value::Nil, Value::Num))
    }
    pub(super) fn number_or(&self, frame: FrameId, field: Field, other: f64) -> Step<f64> {
        let value = self.calc.out(frame, field)?;
        value.or(Value::Num(other)).num()
    }
    /// `not skillFlags.fakeHit or activeSkill.fakeHitAilment == ailment`
    fn allows(&self, ailment: Inflicted) -> Step<bool> {
        if !self.skill_flag(field::SKILL_FAKE_HIT)? {
            return Ok(true);
        }
        let own = Inflicted::TEXTS[ailment.at()].as_bytes();
        Ok(self.skill.fake_hit_ailment.as_deref() == Some(own))
    }

    /// The resistance of the enemy with the damage over time that it takes. `taken` is the cfg of
    /// the queries for the latter, `elemental` whether they ask for elemental damage too.
    fn dot_effect(
        &self,
        kind: Damage,
        cfg: CfgId,
        taken: Option<CfgId>,
        elemental: bool,
    ) -> Step<f64> {
        let resist = self.enemy_resistance(kind, cfg)?;
        let names = [
            name::DAMAGE_TAKEN,
            name::DAMAGE_TAKEN_OVER_TIME,
            name::DAMAGE_TAKEN_OF[kind],
            name::DAMAGE_TAKEN_OVER_TIME_OF[kind],
            when(elemental, name::ELEMENTAL_DAMAGE_TAKEN),
        ];
        let inc = self.enemy_inc(taken, &names)?;
        let more = self.calc.more(self.place.enemy_db, taken, &names)?;
        Ok((1.0 - resist / 100.0) * (1.0 + inc / 100.0) * more)
    }

    /// Section O-f
    pub(crate) fn ailments(&mut self) -> Step {
        let data = self.data;
        if !data.dotting_damage_type.iter().all(|kind| kind.0.truthy()) {
            return Err(Refuse::Unsupported("an ailment has another damage type"));
        }
        // To keep in the merge with O-e, which leaves these flags to this section
        for &ailment in &data.ailment_type_list {
            self.set_flag(field::SKILL_AILMENT[Lower::ALL[ailment.at()]], false)?;
        }
        self.set_flag(field::SKILL_IMPALE, false)?;
        let threshold = self.by_level(&data.monster_ailment_threshold_table)?
            * self.enemy_mod(None, &[name::ENEMY_AILMENT_THRESHOLD])?;
        self.set(field::ENEMY_AILMENT_THRESHOLD, threshold)?;
        for pass in self.state.passes.into_iter().flatten() {
            self.pass_ailments(pass, threshold)?;
        }
        if self.skill_flag(field::SKILL_ATTACK)? {
            self.combine_ailments()?;
        }
        self.decay()?;
        self.burning_ground()
    }

    // Damage that inflicts ailments

    /// The pass with critCfg
    fn critical(&mut self, pass: Pass) -> Step<Pass> {
        let crit = self.place.dots.critical[pass_at(pass.hand)];
        let cfg = crit.ok_or(Refuse::Unsupported("a pass without a cfg"))?;
        let cfgs = &mut self.calc.over.cfgs;
        let of = cfgs.get(pass.cfg);
        let own = (of.flags, of.keywords, of.skill_stats.clone());
        let now = cfgs.edit(cfg);
        (now.flags, now.keywords, now.skill_stats) = own;
        Ok(Pass { cfg, ..pass })
    }

    /// effectiveCritChance of calcAilmentDamage
    fn ailment_crit(&self, pass: Pass, chance: f64) -> Step<f64> {
        let never = self.pass_flag(pass, name::AILMENTS_ARE_NEVER_FROM_CRIT)?;
        Ok(if never { 0.0 } else { chance })
    }

    /// canDoAilment
    fn can_inflict(&self, pass: Pass, ailment: Inflicted, kind: Damage) -> Step<bool> {
        if !self.state.can_deal[kind.at()] || !self.allows(ailment)? {
            return Ok(false);
        }
        let unbound = matches!(
            ailment,
            Inflicted::Shock | Inflicted::Ignite | Inflicted::Chill | Inflicted::Freeze
        ) && self
            .pass_flag(pass, name::ALL_DAMAGE_CONTRIBUTES_TO_ELEMENTAL_AILMENTS)?;
        let Flag(scales) = self.data.ailment_scales_from[ailment.at() * 5 + kind.at()];
        if unbound || scales.truthy() {
            return Ok(
                !self.pass_flag(pass, name::CANNOT_INFLICT_WITH[kind][ailment])?
                    && !self.pass_flag(pass, name::CANNOT_INFLICT[ailment])?,
            );
        }
        // Such as LightningCanFreeze
        Ok(self.pass_flag(pass, name::CAN_INFLICT_WITH[kind][ailment])?
            || self.pass_flag(pass, name::CAN_INFLICT[ailment])?)
    }

    /// calcAverageUnmitigatedSourceDamage: of a hit and of a crit
    fn average_source(&self, pass: Pass, ailment: Inflicted) -> Step<[f64; 2]> {
        let can_crit = !self.pass_flag(pass, name::AILMENTS_ARE_NEVER_FROM_CRIT)?;
        let mut sums = [0.0; 2];
        for kind in Damage::ALL {
            if self.can_inflict(pass, ailment, kind)? {
                sums[0] += self.calc.num(pass.output, field::HIT_AVERAGE[kind])?;
                if can_crit {
                    sums[1] += self.calc.num(pass.output, field::CRIT_AVERAGE[kind])?;
                }
            }
        }
        Ok(sums)
    }

    /// `(override or output[field] or 0)`
    fn source_of(&self, pass: Pass, fixed: Value, field: Field) -> Step<f64> {
        let value = fixed.or(self.calc.out(pass.output, field)?);
        value.or(Value::ZERO).num()
    }
    fn fixed_source(&self, pass: Pass, name: Name) -> Step<Value> {
        self.calc
            .override_(self.place.mods, Some(pass.cfg), &[name])
    }

    /// calcMinMaxUnmitigatedAilmentSourceDamage. `mitigated` is its afterMitigation.
    fn source_ranges(&mut self, pass: Pass, ailment: Inflicted, mitigated: bool) -> Step<Ranges> {
        let can_crit = !self.pass_flag(pass, name::AILMENTS_ARE_NEVER_FROM_CRIT)?;
        let out = pass.output;
        let mut sums = [0.0; 4];
        for kind in Damage::ALL {
            if !self.can_inflict(pass, ailment, kind)? {
                continue;
            }
            let fixed = self.fixed_source(pass, name::AILMENT_HIT_DAMAGE[ailment][kind])?;
            let taken = if mitigated {
                self.number_or(out, field::EFF_MULT[kind], 1.0)?
            } else {
                1.0
            };
            let more = self.pass_more(pass, &[name::BUILDUP_WITH[kind][ailment]])? * taken;
            let low = self.source_of(pass, fixed, field::STORED_HIT_MIN[kind])? * more;
            let high = self.source_of(pass, fixed, field::STORED_HIT_MAX[kind])? * more;
            sums[0] += low;
            sums[1] += high;
            self.calc
                .set_out(out, field::AILMENT_MIN[ailment][kind], low)?;
            self.calc
                .set_out(out, field::AILMENT_MAX[ailment][kind], high)?;
            if can_crit {
                let fixed = self.fixed_source(pass, name::AILMENT_CRIT_DAMAGE[ailment][kind])?;
                sums[2] += self.source_of(pass, fixed, field::STORED_CRIT_MIN[kind])? * more;
                sums[3] += self.source_of(pass, fixed, field::STORED_CRIT_MAX[kind])? * more;
            }
        }
        Ok(sums)
    }

    /// calcMinMaxPoiseSourceDamage: the averages of a hit and of a crit, and the share of crits. Only
    /// a breakdown shows its other results. Upstream writes the average as the maximum.
    fn poise_source(
        &mut self,
        pass: Pass,
        critical: Pass,
        ailment: Inflicted,
    ) -> Step<([f64; 2], f64)> {
        let can_crit = !self.pass_flag(pass, name::AILMENTS_ARE_NEVER_FROM_CRIT)?;
        let out = pass.output;
        let mut sums = [0.0; 2];
        for kind in Damage::ALL {
            let buildup = [name::BUILDUP_WITH[kind][ailment]];
            if self.can_inflict(pass, ailment, kind)? {
                let fixed = self.fixed_source(pass, name::AILMENT_HIT_DAMAGE[ailment][kind])?;
                let more = self.pass_more(pass, &buildup)?;
                let low = self.source_of(pass, fixed, field::STORED_HIT_MIN[kind])? * more;
                let average = self.source_of(pass, fixed, field::HIT_AVERAGE[kind])? * more;
                sums[0] += average;
                self.calc
                    .set_out(out, field::AILMENT_MIN[ailment][kind], low)?;
                self.calc
                    .set_out(out, field::AILMENT_MAX[ailment][kind], average)?;
            }
            if can_crit && self.can_inflict(critical, ailment, kind)? {
                let fixed = name::AILMENT_CRIT_DAMAGE[ailment][kind];
                let fixed = self.fixed_source(critical, fixed)?;
                let more = self.pass_more(critical, &buildup)?;
                sums[1] += self.source_of(pass, fixed, field::CRIT_AVERAGE[kind])? * more;
            }
        }
        let share = if can_crit {
            self.calc.num(out, field::CRIT_CHANCE)? / 100.0
        } else {
            0.0
        };
        Ok((sums, share))
    }

    // One damage pass

    fn pass_ailments(&mut self, pass: Pass, threshold: f64) -> Step {
        let out = pass.output;
        let critical = self.critical(pass)?;
        for legacy in [
            field::IMPALE_CHANCE,
            field::IMPALE_CHANCE_ON_CRIT,
            field::SCORCH_CHANCE,
            field::BRITTLE_CHANCE,
            field::SAPPED_CHANCE,
            field::AILMENT_CHANCE_WITH[Damage::Chaos][Dotting::Poison],
        ] {
            self.calc.set_out(out, legacy, 0.0)?;
        }
        // Lua writes 0 to both before it asks. A modifier takes a missing output for 0 too.
        let knockback = self.pass_flag(pass, name::KNOCKBACK)?;
        let knockback = if knockback { 100.0 } else { 0.0 };
        self.calc
            .set_out(out, field::KNOCKBACK_CHANCE_ON_HIT, knockback)?;
        self.calc
            .set_out(out, field::KNOCKBACK_CHANCE_ON_CRIT, knockback)?;
        self.flat_chance(pass, critical, Dotting::Bleed, name::BLEED_CHANCE)?;
        self.flat_chance(pass, critical, Dotting::Poison, name::POISON_CHANCE)?;

        let cold = self.average_source(pass, Inflicted::Chill)?[0];
        let least = threshold / self.data.chill_effect_multiplier;
        self.calc
            .set_out(out, field::CHILL_MINIMUM_THRESHOLD, least)?;
        let chills = cold > least;
        self.set_chances(pass, Ailment::Chill, [if chills { 100.0 } else { 0.0 }; 2])?;
        self.set_flag(field::SKILL_INFLICT[Inflicted::Chill], chills)?;
        self.set_chances(pass, Ailment::Freeze, [0.0; 2])?;
        self.set_flag(field::SKILL_INFLICT[Inflicted::Freeze], false)?;
        self.set_flag(field::SKILL_INFLICT[Inflicted::Electrocute], false)?;

        for ailment in Poise::ALL {
            self.buildup(pass, critical, ailment)?;
        }
        self.scaling_chance(pass, Ailment::Ignite, threshold)?;
        self.scaling_chance(pass, Ailment::Shock, threshold)?;

        for element in [Damage::Fire, Damage::Cold, Damage::Lightning] {
            if self.pass_sum(pass, BASE, &[name::EXPOSURE_CHANCE[element]])? > 0.0
                || self.pass_flag(pass, name::INFLICT_EXPOSURE)?
            {
                self.set_flag(field::SKILL_APPLY_EXPOSURE[element], true)?;
            }
        }
        if self.skill.ailment_mode.as_deref() == Some(b"CRIT") {
            for &ailment in &self.data.ailment_type_list {
                self.calc.set_out(out, field::CHANCE_ON_HIT[ailment], 0.0)?;
            }
        }

        for ailment in Dotting::ALL {
            let kind = DAMAGE_TYPE[ailment.at()];
            if self.state.can_deal[kind.at()] {
                self.damaging(pass, ailment, kind)?;
                continue;
            }
            for kind in Damage::ALL {
                if self.flag_with(name::CAN_INFLICT_WITH[kind][inflicted(ailment)])? {
                    self.damaging(pass, ailment, kind)?;
                }
            }
        }

        if self.has_type(Type::ChillingArea) || self.has_type(Type::NonHitChill) {
            self.chilling_area(pass)?;
        }
        let names = [
            name::ENEMY_DURATION[Ailment::Freeze],
            name::ENEMY_AILMENT_DURATION,
            name::ENEMY_AILMENT_DURATION_OF[AilmentKind::Elemental],
        ];
        let own = self.pass_sum(pass, INC, &names)?;
        let names = [
            name::SELF_DURATION[Ailment::Freeze],
            name::SELF_AILMENT_DURATION_OF[AilmentKind::Elemental],
            name::SELF_AILMENT_DURATION,
            name::HOARFROST_FREEZE_DURATION,
        ];
        let enemy = self.enemy_inc(None, &names)?;
        let freeze = 1.0 + own / 100.0 + enemy / 100.0;
        self.calc.set_out(out, field::FREEZE_DURATION_MOD, freeze)?;

        // pairs() goes through Chill and Shock in an order that the source leaves open.
        let mut both = 0;
        for ailment in LASTING {
            both += usize::from(self.lasting(pass, critical, ailment)?);
        }
        let own = &self.calc.over.arena.rows;
        if both == 2 && (self.place.dots.ordered || own.iter().any(by_order)) {
            return Err(Refuse::Unsupported(
                "a modifier depends on the order of Chill and Shock in pairs()",
            ));
        }
        self.knockback(pass)?;
        self.enemy_stun(pass)
    }

    fn set_chances(&mut self, pass: Pass, ailment: Ailment, [hit, crit]: [f64; 2]) -> Step {
        let calc = &mut self.calc;
        calc.set_out(pass.output, field::CHANCE_ON_HIT[ailment], hit)?;
        calc.set_out(pass.output, field::CHANCE_ON_CRIT[ailment], crit)
    }

    /// The chance to Bleed or Poison
    fn flat_chance(&mut self, pass: Pass, critical: Pass, ailment: Dotting, own: Name) -> Step {
        let all = Ailment::ALL[ailment.at()];
        let inflict = field::SKILL_INFLICT[inflicted(ailment)];
        if !self.skill_flag(field::SKILL_HIT)?
            || !self.allows(inflicted(ailment))?
            || self.pass_flag(pass, name::CANNOT_INFLICT[inflicted(ailment)])?
        {
            self.set_chances(pass, all, [0.0; 2])?;
            return self.set_flag(inflict, false);
        }
        let names = [own, name::AILMENT_CHANCE];
        for (pass, to) in [
            (pass, field::CHANCE_ON_HIT[all]),
            (critical, field::CHANCE_ON_CRIT[all]),
        ] {
            let base = self.pass_sum(pass, BASE, &names)?
                + self.enemy_base(None, name::SELF_CHANCE[all])?;
            let inc = self.pass_sum(pass, INC, &names)?;
            let more = self.pass_more(pass, &names)?;
            let fixed = self.fixed_source(pass, own)?;
            let chance = fixed.or(Value::Num(base * (1.0 + inc / 100.0) * more));
            self.calc
                .set_out(pass.output, to, min(100.0, chance.num()?))?;
        }
        self.set_flag(inflict, true)
    }

    /// The poise of the enemy that a hit takes on average
    fn buildup(&mut self, pass: Pass, critical: Pass, poise: Poise) -> Step {
        let ailment = Inflicted::ALL[Inflicted::Freeze.at() + poise.at()];
        let stun = poise == Poise::HeavyStun;
        let names = [
            name::POISE_THRESHOLD,
            name::THRESHOLD[poise],
            when(stun, name::ENEMY_STUN_THRESHOLD),
            when(
                matches!(poise, Poise::Freeze | Poise::Electrocute),
                name::ENEMY_AILMENT_THRESHOLD,
            ),
        ];
        let threshold = self.by_level(&self.data.monster_poise_threshold_table)?
            * self.enemy_mod(None, &names)?;
        let threshold = threshold.floor();
        let (average, share) = self.poise_source(pass, critical, ailment)?;
        let own = name::ENEMY_BUILDUP[poise];
        let all = name::ENEMY_IMMOBILISATION_BUILDUP;
        let names = [
            name::BUILDUP[poise],
            name::IMMOBILISATION_BUILDUP,
            when(stun, name::STUN_BUILDUP),
        ];
        let scale = self.data.poise_damage_scale[poise.at()];
        let mut sums = [0.0; 2];
        for ((sum, average), pass) in sums.iter_mut().zip(average).zip([pass, critical]) {
            let instead = self.pass_flag(pass, name::PIN_BUILDUP_INSTEAD_OF[poise])?;
            let inc = self.pass_sum(pass, INC, &[when(!instead, own), all])?;
            let more = self.pass_more(pass, &[own, all])? * self.enemy_mod(None, &names)?;
            *sum = average * (scale / threshold * (1.0 + inc / 100.0) * more * 100.0);
        }
        let total = sums[0] * (1.0 - share) + sums[1] * share;
        let counts = self.skill_flag(field::SKILL_HIT)?
            && !self.skill_flag(field::SKILL_FAKE_HIT)?
            && !self.pass_flag(pass, name::CANNOT_INFLICT[ailment])?;
        self.set(field::BUILDUP_AVG[poise], if counts { total } else { 0.0 })
    }

    /// The chance to Ignite or Shock, which grows with the damage of the hit
    fn scaling_chance(&mut self, pass: Pass, ailment: Ailment, threshold: f64) -> Step {
        let out = pass.output;
        let (own, at) = match ailment {
            Ailment::Ignite => (Inflicted::Ignite, 0),
            _ => (Inflicted::Shock, 1),
        };
        let ranges = self.source_ranges(pass, own, ailment == Ailment::Shock)?;
        let average = [
            ranges[0] + (ranges[1] - ranges[0]) / 2.0,
            ranges[2] + (ranges[3] - ranges[2]) / 2.0,
        ];
        let names = [name::ENEMY_CHANCE[ailment], name::AILMENT_CHANCE];
        let enemy = [name::SELF_CHANCE[ailment]];
        let base = self.pass_sum(pass, BASE, &names)? + self.enemy_base(None, enemy[0])?;
        let inc = self.pass_sum(pass, INC, &names)? + self.enemy_inc(None, &enemy)?;
        let more =
            self.pass_more(pass, &names)? * self.calc.more(self.place.enemy_db, None, &enemy)?;
        let scale = self.data.ailment_chance_multiplier[at];
        let mut chances =
            average.map(|damage| (damage / threshold * scale + base) * (1.0 + inc / 100.0) * more);
        if ailment == Ailment::Ignite {
            let hit = self.calc.num(out, field::HIT_CHANCE)?;
            let times = self.calc.num(out, field::DPS_MULTIPLIER)?;
            let rate = hit / 100.0 * self.hit_speed()? * times;
            let crit = self.calc.num(out, field::CRIT_CHANCE)?;
            let flammability = chances[0] * (1.0 - crit / 100.0) + chances[1] * crit / 100.0;
            let lasts = self.data.base_flammability_duration;
            let other = flammability * max(rate * lasts - 1.0, 0.0);
            chances = chances.map(|chance| chance + other);
        }
        let inflicts = self.skill_flag(field::SKILL_HIT)?
            && self.allows(own)?
            && !self.pass_flag(pass, name::CANNOT_INFLICT[own])?;
        let chances = if inflicts {
            chances.map(|chance| min(100.0, chance))
        } else {
            [0.0; 2]
        };
        self.set_chances(pass, ailment, chances)?;
        let never = self.pass_flag(pass, name::NEVER_CRIT)?;
        if chances[0] + (if never { 0.0 } else { chances[1] }) > 0.0 {
            self.set_flag(field::SKILL_INFLICT[own], true)?;
        }
        Ok(())
    }

    // Ailments with damage over time

    /// bleedCfg, poisonCfg or igniteCfg of the pass
    fn dot_cfg(&mut self, pass: Pass, ailment: Dotting, kind: Damage) -> Step<CfgId> {
        let cfgs = &mut self.calc.over.cfgs;
        let own = self.place.dots.by_pass[pass_at(pass.hand)];
        let own = own.ok_or(Refuse::Unsupported("a pass without a cfg"))?[ailment.at()];
        let masks =
            dot_masks(self.data, cfgs.get(pass.cfg), ailment, kind).ok_or(Refuse::NilArithmetic)?;
        let aggravated = ailment == Dotting::Bleed && {
            let chance = field::SKILL_AGGRAVATE_BLEEDING_ON_HIT_CHANCE;
            let chance = self.calc.out(self.place.data, chance)?;
            chance.or(Value::ZERO).num()? >= 100.0
        };
        let cfgs = &mut self.calc.over.cfgs;
        let now = cfgs.get(own);
        if (now.flags, now.keywords) != (Some(masks.0), Some(masks.1))
            || now.override_cond.is_some() != aggravated
        {
            let cond = self.place.dots.aggravated;
            let now = cfgs.edit(own);
            (now.flags, now.keywords) = (Some(masks.0), Some(masks.1));
            now.override_cond = aggravated.then_some(Conds::Table(cond));
        }
        Ok(own)
    }

    /// maxStacks, and whether the poison is a gas cloud or a necrotic one
    fn max_stacks(&mut self, pass: Pass, ailment: Dotting) -> Step<(f64, bool, bool)> {
        let poison = ailment == Dotting::Poison;
        let gas = poison && self.skill_flag(field::SKILL_GAS_CLOUD_POISON)?;
        let necrotic = poison && self.skill_flag(field::SKILL_NECROTIC_POISON)?;
        let stacks = field::SKILL_CAN_STACK[Lower::ALL[ailment.at()]];
        let most = if gas {
            self.set(field::GAS_CLOUD_POISON, true)?;
            1.0
        } else if necrotic {
            self.set(field::NECROTIC_POISON, true)?;
            self.set_flag(stacks, true)?;
            f64::INFINITY
        } else if self.flag_with(name::CAN_STACK[ailment])? {
            self.set_flag(stacks, true)?;
            let own = name::STACKS[ailment];
            let fixed = self.fixed_source(pass, own)?;
            if fixed.truthy() {
                fixed.num()?
            } else {
                (1.0 + self.pass_sum(pass, BASE, &[own])?) * self.pass_more(pass, &[own])?
            }
        } else {
            1.0
        };
        self.set(field::STACKS_MAX[ailment], most)?;
        Ok((most, gas, necrotic))
    }

    /// The duration of the ailment without that of its debuff
    fn dot_duration(&self, ailment: Dotting, kind: Damage, cfg: CfgId, rate: f64) -> Step<f64> {
        let own = Ailment::ALL[ailment.at()];
        let of_kind = match kind {
            Damage::Physical => AilmentKind::Physical,
            Damage::Chaos => AilmentKind::Chaos,
            _ => AilmentKind::Elemental,
        };
        let as_skill = field::SKILL_DURATION_IS_SKILL_DURATION[Lower::ALL[ailment.at()]];
        let as_skill = self.skill_data(as_skill)?.truthy();
        let mut base = Value::Nil;
        if as_skill {
            base = self.skill_data(field::SKILL_DURATION)?;
        }
        if !base.truthy() {
            let name = [name::DURATION_BASE[ailment]];
            base = self.calc.override_(self.place.env_db, None, &name)?;
        }
        let base = base.or(Value::Num(self.data.dotting_duration_base[ailment.at()]));
        let names = [
            name::ENEMY_DURATION[own],
            name::ENEMY_AILMENT_DURATION,
            name::ENEMY_AILMENT_DURATION_OF[of_kind],
            name::DAMAGING_AILMENT_DURATION,
            when(as_skill, name::DURATION),
        ];
        let own_mod = mod_(&self.calc, self.place.mods, Some(cfg), &names)?;
        let names = [
            name::SELF_DURATION[own],
            name::SELF_AILMENT_DURATION,
            name::SELF_AILMENT_DURATION_OF[of_kind],
        ];
        let factor = max(own_mod * self.enemy_mod(None, &names)?, 0.0);
        // The base duration of Crimson Assault is a text.
        Ok(self.calc.number(base)? * max(factor, 0.0) / rate * self.state.debuff_duration)
    }

    /// How many instances are active on average, before the maximum
    fn dot_stacks(&self, pass: Pass, ailment: Dotting, lasts: f64, chance: f64) -> Step<f64> {
        let out = pass.output;
        let hit = self.calc.num(out, field::HIT_CHANCE)?;
        let mut stacks = hit / 100.0 * chance * self.calc.num(out, field::DPS_MULTIPLIER)?;
        let cooldown = self.calc.out(out, field::COOLDOWN)?;
        if cooldown.truthy() {
            let time = self.calc.out(out, field::HIT_TIME)?;
            let time = time.or(self.calc.out(out, field::TIME)?);
            stacks = stacks * lasts / max(cooldown.num()?, time.num()?);
        } else {
            let speed = self.hit_speed()?;
            if speed > 0.0 {
                stacks = stacks * lasts * speed;
            }
        }
        if self.skill_flag(field::SKILL_TOTEM)? {
            let fixed = [name::TOTEMS_SUMMONED];
            let fixed = self.calc.override_(self.place.env_db, None, &fixed)?;
            let totems = if fixed.truthy() {
                fixed.num()?
            } else {
                let limits = [name::ACTIVE_TOTEM_LIMIT, name::ACTIVE_BALLISTA_LIMIT];
                let cfg = Some(self.place.cfg);
                let limit = self.calc.sum(self.place.mods, BASE, cfg, &limits)?;
                limit * self.mod_with(&[name::ACTIVE_TOTEM_LIMIT])?
            };
            stacks *= totems;
        }
        let set = match ailment {
            Dotting::Poison if self.skill_flag(field::SKILL_NECROTIC_POISON)? => 0.0,
            _ => self.enemy_base(None, name::MULTIPLIER_STACKS[ailment])?,
        };
        Ok(if set > 0.0 { set } else { stacks })
    }

    /// calcDamagingAilmentOutputs
    fn damaging(&mut self, pass: Pass, ailment: Dotting, kind: Damage) -> Step {
        let out = pass.output;
        let at = Ailment::ALL[ailment.at()];
        if !self.state.can_deal_over_time || !self.state.can_deal[kind.at()] {
            return Ok(());
        }
        let chances = [
            self.calc.num(out, field::CHANCE_ON_HIT[at])?,
            self.calc.num(out, field::CHANCE_ON_CRIT[at])?,
        ];
        let with = self.number_or(out, field::AILMENT_CHANCE_WITH[kind][ailment], 0.0)?;
        if chances[0] + chances[1] + with <= 0.0 {
            return Ok(());
        }
        let cfg = self.dot_cfg(pass, ailment, kind)?;
        let crit = self.calc.num(out, field::CRIT_CHANCE)?;
        let per_hit = chances[0] * (1.0 - crit / 100.0) + chances[1] * crit / 100.0;
        self.set(field::CHANCE_PER_HIT[ailment], per_hit)?;
        let (most, gas, _) = self.max_stacks(pass, ailment)?;

        let faster = self.pass_mod(pass, name::FASTER[ailment])?
            + self.enemy_inc(None, &[name::SELF_FASTER[ailment]])? / 100.0;
        let rate = faster / self.pass_mod(pass, name::SLOWER[ailment])?;
        let lasts = self.dot_duration(ailment, kind, cfg, rate)?;
        self.set(field::AILMENT_DURATION[at], lasts)?;

        let on_death = self.skill_data(field::SKILL_TRIGGERED_ON_DEATH)?.truthy();
        let chance = chances[0] / 100.0 * (1.0 - crit / 100.0) + chances[1] / 100.0 * crit / 100.0;
        let stacks = if gas {
            1.0
        } else if on_death {
            let hit = self.calc.num(out, field::HIT_CHANCE)?;
            hit / 100.0 * chance * self.calc.num(out, field::DPS_MULTIPLIER)?
        } else {
            self.dot_stacks(pass, ailment, lasts, chance)?
        };
        if stacks <= 1.0 && !on_death {
            let from = From::Text(source::AILMENT[Lower::ALL[ailment.at()]]);
            let single = Mod::new(name::CONDITION_SINGLE[ailment], FLAG, true, from);
            self.calc.new_mod(self.place.mods, single)?;
        }
        let potential = stacks / most;
        self.set(field::STACK_POTENTIAL[ailment], potential)?;
        self.set(field::STACK_POTENTIAL_PERCENT[ailment], potential * 100.0)?;
        let roll = if potential > 1.0 {
            (stacks - (most - 1.0) / 2.0) / (stacks + 1.0) * 100.0
        } else {
            50.0
        };
        self.set(field::ROLL_AVERAGE[ailment], roll)?;

        let [hit_min, hit_max, crit_min, crit_max] =
            self.source_ranges(pass, inflicted(ailment), false)?;
        let rolled = [
            hit_min + ((hit_max - hit_min) * roll / 100.0),
            crit_min + ((crit_max - crit_min) * roll / 100.0),
        ];
        let present = Exponent::Computed(max(potential, 1.0));
        let present = 100.0 * (1.0 - pow(1.0 - crit / 100.0, present)?);
        let magnitude = mod_(
            &self.calc,
            self.place.mods,
            Some(cfg),
            &[name::AILMENT_MAGNITUDE],
        )?;
        self.set(field::MAGNITUDE_EFFECT[ailment], magnitude)?;
        let share = self.data.dotting_percent_base[ailment.at()] * magnitude;
        let middle = [(hit_min + hit_max) / 2.0, (crit_min + crit_max) / 2.0];
        let crit = self.ailment_crit(pass, crit)?;
        let present = self.ailment_crit(pass, present)?;
        let application = instance(chances, crit, middle).1 * share;
        let (chance, damage) = instance(chances, present, rolled);
        self.calc.set_out(out, field::AILMENT_CHANCE[at], chance)?;
        let damage = damage * share;
        if damage > 0.0 {
            let found = Found {
                cfg,
                kind,
                rate,
                lasts,
                stacks,
                most,
                application,
                damage,
            };
            self.dot_damage(pass, ailment, found)?;
        }
        Ok(())
    }

    fn dot_damage(&mut self, pass: Pass, ailment: Dotting, found: Found) -> Step {
        let Found { cfg, rate, .. } = found;
        let (out, at) = (pass.output, Lower::ALL[ailment.at()]);
        let cap = self.data.dot_dps_cap;
        self.set_flag(field::SKILL_AILMENT[at], true)?;
        let mut taken = 1.0;
        if self.skill.mode_effective.0.truthy() {
            // Only its own type asks for elemental damage taken.
            let (kind, elemental) = if self.pass_flag(pass, name::TO_CHAOS[ailment])? {
                (Damage::Chaos, false)
            } else if self.pass_flag(pass, name::TO_FIRE[ailment])? {
                (Damage::Fire, false)
            } else {
                (found.kind, is_elemental(found.kind))
            };
            taken = self.dot_effect(kind, cfg, Some(cfg), elemental)?;
            self.set(field::AILMENT_EFF_MULT[ailment], taken)?;
        }
        let effect = mod_(
            &self.calc,
            self.place.mods,
            Some(cfg),
            &[name::AILMENT_EFFECT],
        )?;
        let whole = found.application * effect * rate * found.lasts;
        self.set(field::UNMITIGATED_DAMAGE[ailment], whole)?;
        let active = min(found.stacks, found.most);
        let unmitigated = found.damage * effect * rate * active;
        if ailment == Dotting::Poison {
            self.calc
                .set_out(out, field::POISON_DPS_UNMITIGATED, unmitigated)?;
        }
        let dps = min(unmitigated * taken, cap);
        self.calc.set_out(out, field::AILMENT_DPS[ailment], dps)?;

        let ground = match ailment {
            Dotting::Bleed => None,
            Dotting::Poison => Some((
                name::POISON_DPS_AS_CAUSTIC_GROUND,
                field::CAUSTIC_GROUND_DPS,
                field::CAUSTIC_GROUND_FROM_POISON,
            )),
            Dotting::Ignite => Some((
                name::IGNITE_DPS_AS_BURNING_GROUND,
                field::BURNING_GROUND_DPS,
                field::BURNING_GROUND_FROM_IGNITE,
            )),
        };
        if let Some((name, to, from)) = ground {
            let most = |db| {
                let value = self.calc.max(db, None, &[name])?;
                value.or(Value::ZERO).num()
            };
            let share = max(most(self.place.mods)?, most(self.place.enemy_db)?);
            if share > 0.0 {
                let ground = found.damage * effect * rate * taken * share / 100.0;
                self.set(to, min(ground, cap))?;
                self.set(from, true)?;
            }
        }

        let total = dps * found.lasts;
        self.set(field::AILMENT_DAMAGE[ailment], total)?;
        if self.skill_flag(field::SKILL_CAN_STACK[at])? {
            let calc = &mut self.calc;
            calc.set_out(out, field::AILMENT_DAMAGE[ailment], total)?;
            calc.set_out(out, field::STACKS_MAX[ailment], found.most)?;
            calc.set_out(out, field::TOTAL_AILMENT_DPS[ailment], dps)?;
        }
        Ok(())
    }

    // Ailments without damage

    /// Chill of an area or without a hit
    fn chilling_area(&mut self, pass: Pass) -> Step {
        let out = pass.output;
        self.set_flag(field::SKILL_AILMENT[Lower::Chill], true)?;
        let own = name::ENEMY_AILMENT_MAGNITUDE[Ailment::Chill];
        let inc = self.pass_sum(pass, INC, &[own, name::AILMENT_MAGNITUDE])?;
        let effect = (1.0 + inc / 100.0) * self.pass_more(pass, &[own])?;
        self.calc
            .set_out(out, field::AILMENT_EFFECT_MOD[Ailment::Chill], effect)?;
        let names = [
            name::ENEMY_DURATION[Ailment::Chill],
            name::ENEMY_AILMENT_DURATION,
            name::ENEMY_AILMENT_DURATION_OF[AilmentKind::Elemental],
        ];
        let duration = 1.0 + self.pass_sum(pass, INC, &names)? / 100.0;
        self.calc
            .set_out(out, field::CHILL_DURATION_MOD, duration)?;
        let most = [name::LASTING_MAX[Lasting::Chill]];
        let most = self.calc.override_(self.place.mods, None, &most)?;
        let most = most.or(Value::Num(self.data.lasting_max[0])).num()?;
        let effect = min(most, (self.data.chill_default * effect).floor());
        self.calc.set_out(out, field::CHILL_SOURCE_EFFECT, effect)
    }

    /// Chance, duration and effect of Chill or Shock. Returns whether there is any chance.
    fn lasting(&mut self, pass: Pass, critical: Pass, ailment: Ailment) -> Step<bool> {
        let out = pass.output;
        let chances = [
            self.calc.num(out, field::CHANCE_ON_HIT[ailment])?,
            self.calc.num(out, field::CHANCE_ON_CRIT[ailment])?,
        ];
        // Not with a NaN either, which a threshold of 0 gives
        let any = chances[0] + chances[1] > 0.0;
        if !any {
            return Ok(false);
        }
        let (own, at) = match ailment {
            Ailment::Chill => (Inflicted::Chill, 0),
            _ => (Inflicted::Shock, 1),
        };
        let average = self.average_source(pass, own)?;
        let crit = self.calc.num(out, field::CRIT_CHANCE)?;
        let crit = self.ailment_crit(pass, crit)?;
        let (chance, damage) = instance(chances, crit, average);
        self.calc
            .set_out(out, field::AILMENT_CHANCE[ailment], chance)?;
        let damage = damage * self.pass_more(pass, &[name::AS_THOUGH_DEALING[own]])?;
        if damage > 0.0 {
            self.set_flag(field::SKILL_AILMENT[Lower::ALL[ailment.at()]], true)?;
            let names = [
                name::ENEMY_DURATION[ailment],
                name::ENEMY_AILMENT_DURATION_OF[AilmentKind::Elemental],
                name::ENEMY_AILMENT_DURATION,
            ];
            let enemy = [
                name::SELF_DURATION[ailment],
                name::SELF_AILMENT_DURATION_OF[AilmentKind::Elemental],
                name::SELF_AILMENT_DURATION,
            ];
            let inc = self.pass_sum(pass, INC, &names)? + self.enemy_inc(None, &enemy)?;
            let more = self.pass_more(pass, &names)?
                * self.calc.more(self.place.enemy_db, None, &enemy)?;
            let base = self.data.lasting_duration[at];
            let lasts = base * (1.0 + inc / 100.0) * more * self.state.debuff_duration;
            self.calc
                .set_out(out, field::AILMENT_DURATION[ailment], lasts)?;
            let names = [
                name::ENEMY_AILMENT_MAGNITUDE[ailment],
                name::AILMENT_MAGNITUDE,
            ];
            let of = |pass: Pass| mod_(&self.calc, self.place.mods, Some(pass.cfg), &names);
            let own = [of(pass)?, of(critical)?];
            let names = [name::SELF_MAGNITUDE[ailment], name::AILMENT_MAGNITUDE];
            let effect = instance(chances, crit, own).1 * self.enemy_mod(Some(pass.cfg), &names)?;
            self.calc
                .set_out(out, field::AILMENT_EFFECT_MOD[ailment], effect)?;
        }
        Ok(true)
    }

    fn knockback(&mut self, pass: Pass) -> Step {
        let out = pass.output;
        let on_hit = self.calc.num(out, field::KNOCKBACK_CHANCE_ON_HIT)?;
        let on_crit = self.calc.num(out, field::KNOCKBACK_CHANCE_ON_CRIT)?;
        let crit = self.calc.num(out, field::CRIT_CHANCE)?;
        let own = on_hit * (1.0 - crit / 100.0) + on_crit * crit / 100.0;
        let chance = min(
            100.0,
            own + self.enemy_base(None, name::SELF_KNOCKBACK_CHANCE)?,
        );
        self.calc.set_out(out, field::KNOCKBACK_CHANCE, chance)?;
        if chance > 0.0 {
            let distance = self.pass_mod(pass, name::ENEMY_KNOCKBACK_DISTANCE)?;
            let distance = round(4.0 * distance);
            self.calc
                .set_out(out, field::KNOCKBACK_DISTANCE, distance)?;
        }
        Ok(())
    }

    fn enemy_stun(&mut self, pass: Pass) -> Step {
        let out = pass.output;
        let less = -self.pass_sum(pass, INC, &[name::ENEMY_STUN_THRESHOLD])?;
        let threshold = if less > 75.0 {
            1.0 - (75.0 + (less - 75.0) * 25.0 / (less - 50.0)) / 100.0
        } else {
            1.0 - less / 100.0
        };
        self.calc
            .set_out(out, field::ENEMY_STUN_THRESHOLD_MOD, threshold)?;
        let base = self.data.enemy_stun_base_duration;
        let base = self.number_or(self.place.data, field::SKILL_BASE_STUN_DURATION, base)?;
        let inc = self.pass_sum(pass, INC, &[name::ENEMY_STUN_DURATION])?;
        let inc_crit = self.pass_sum(pass, INC, &[name::ENEMY_STUN_DURATION_ON_CRIT])?;
        let more = self.pass_more(pass, &[name::ENEMY_STUN_DURATION])?;
        let double = self.pass_sum(pass, BASE, &[name::DOUBLE_ENEMY_STUN_DURATION_CHANCE])?
            + self.enemy_base(Some(pass.cfg), name::SELF_DOUBLE_STUN_DURATION_CHANCE)?;
        let double = min(double, 100.0);
        let recovery = self.enemy_inc(None, &[name::STUN_RECOVERY])?;
        let least = base * more / (1.0 + recovery / 100.0);
        let crit = self.calc.num(out, field::CRIT_CHANCE)?;
        let mut duration = if inc_crit == 0.0 || crit == 0.0 {
            least * (1.0 + inc / 100.0)
        } else if crit == 100.0 {
            least * (1.0 + (inc + inc_crit) / 100.0)
        } else {
            least * (1.0 + (inc + inc_crit * crit / 100.0) / 100.0)
        };
        if double != 0.0 {
            duration *= 1.0 + double / 100.0;
        }
        self.calc.set_out(out, field::ENEMY_STUN_DURATION, duration)
    }

    // After the passes

    /// combineStat(stat, "CHANCE", weight)
    fn combine_by_chance(&mut self, stat: Field, weight: Field) -> Step {
        let [main, off] = self.of_hands(stat)?;
        if !self.skill_flag(field::SKILL_BOTH_WEAPON_ATTACK)? || !main.truthy() || !off.truthy() {
            return self.set(stat, main.or(off));
        }
        let mut shares = [0.0; 2];
        for (share, &hand) in shares.iter_mut().zip(&self.place.hands) {
            *share = self.calc.num(hand, weight)? * self.calc.num(hand, field::HIT_CHANCE)?;
        }
        let [a, b] = shares;
        let value = main.num()? * (a / (a + b)) + off.num()? * (b / (a + b));
        self.set(stat, value)
    }
    /// combineStat(stat, "CHANCE_AILMENT", ailment.."Stacks"). Nothing writes that output, only the
    /// one with "Max".
    fn combine_by_stacks(&mut self, stat: Field, ailment: Dotting) -> Step {
        let [main, off] = self.of_hands(stat)?;
        if !self.skill_flag(field::SKILL_BOTH_WEAPON_ATTACK)? || !main.truthy() || !off.truthy() {
            return self.set(stat, main.or(off));
        }
        let (main, off) = (main.num()?, off.num()?);
        let stacks = self.number_or(self.place.output, field::STACKS[ailment], 1.0)?;
        let most = self.number_or(self.place.output, field::STACKS_MAX[ailment], 1.0)?;
        let share = min(1.0, stacks / most);
        self.set(
            stat,
            max(main, off) * share + min(main, off) * (1.0 - share),
        )
    }
    fn of_hands(&self, stat: Field) -> Step<[Value; 2]> {
        let [main, off] = self.place.hands;
        Ok([self.calc.out(main, stat)?, self.calc.out(off, stat)?])
    }

    fn combine_ailments(&mut self) -> Step {
        self.combine_by_stacks(field::POISON_DPS_UNMITIGATED, Dotting::Poison)?;
        for ailment in Dotting::ALL {
            let chance = field::AILMENT_CHANCE[Ailment::ALL[ailment.at()]];
            self.combine(chance, Combine::Average)?;
            self.combine_by_stacks(field::AILMENT_DPS[ailment], ailment)?;
            if self.skill_flag(field::SKILL_CAN_STACK[Lower::ALL[ailment.at()]])? {
                self.combine_by_chance(field::AILMENT_DAMAGE[ailment], chance)?;
                self.combine(field::TOTAL_AILMENT_DPS[ailment], Combine::Dps)?;
                self.combine(field::STACKS_MAX[ailment], Combine::Dps)?;
            }
        }
        for stat in [
            field::AILMENT_EFFECT_MOD[Ailment::Chill],
            field::AILMENT_DURATION[Ailment::Chill],
            field::AILMENT_CHANCE[Ailment::Shock],
            field::AILMENT_DURATION[Ailment::Shock],
            field::AILMENT_EFFECT_MOD[Ailment::Shock],
            field::AILMENT_CHANCE[Ailment::Freeze],
            field::FREEZE_DURATION_MOD,
            field::IMPALE_CHANCE,
            field::IMPALE_STORED_DAMAGE,
        ] {
            self.combine(stat, Combine::Average)?;
        }
        self.combine_by_chance(field::IMPALE_MODIFIER, field::IMPALE_CHANCE)
    }

    fn decay(&mut self) -> Step {
        let uptime = self
            .calc
            .out(self.place.output, field::DECAY_UPTIME_RATIO)?;
        if uptime.truthy() {
            self.set_flag(field::SKILL_DECAY_INTERACTION, true)?;
            let own = self.state.decay_inflicted;
            self.set(field::DECAY_INFLICTED, own.map_or(Value::Nil, Value::Num))?;
        }
        let decay = self.skill_data(field::SKILL_DECAY)?;
        let deals = self.state.can_deal_over_time && decay.truthy();
        if !deals || !self.state.can_deal[Damage::Chaos.at()] {
            return Ok(());
        }
        self.set_flag(field::SKILL_DECAY, true)?;
        let (mods, cfg) = (self.place.mods, self.place.dots.decay);
        let cfgs = &mut self.calc.over.cfgs;
        let keywords = cfgs.get(self.place.cfg).keywords;
        let keywords = keywords.ok_or(Refuse::NilArithmetic)? & !self.data.keyword_hit
            | self.data.keyword_dot[Damage::Chaos.at()];
        if cfgs.get(cfg).keywords != Some(keywords) {
            cfgs.edit(cfg).keywords = Some(keywords);
        }
        let mut taken = 1.0;
        if self.skill.mode_effective.0.truthy() {
            taken = self.dot_effect(Damage::Chaos, cfg, None, false)?;
            self.set(field::DECAY_EFF_MULT, taken)?;
        }
        let names = [name::DAMAGE, name::DAMAGE_OF[Damage::Chaos]];
        let inc = self.calc.sum(mods, INC, Some(cfg), &names)?;
        let more = self.calc.more(mods, Some(cfg), &names)?;
        // The `dotTypeCfg` of these queries in Lua is a global without a value.
        let factor = self.dot_multiplier(mods, None, name::CHAOS_DOT_MULTIPLIER)?;
        let dps = decay.num()? * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * taken;
        self.set(field::DECAY_DPS, dps)?;
        self.set(field::DECAY_DURATION, 8.0 * self.state.debuff_duration)
    }

    /// `Override(cfg, "DotMultiplier") or Sum("BASE", cfg, "DotMultiplier") + Sum("BASE", cfg, own)`
    pub(super) fn dot_multiplier(
        &self,
        db: super::query::Db,
        cfg: Option<CfgId>,
        own: Name,
    ) -> Step<f64> {
        let all = [name::DOT_MULTIPLIER];
        let fixed = self.calc.override_(db, cfg, &all)?;
        if fixed.truthy() {
            return fixed.num();
        }
        Ok(self.calc.sum(db, BASE, cfg, &all)? + self.calc.sum(db, BASE, cfg, &[own])?)
    }

    fn burning_ground(&mut self) -> Step {
        let db = self.place.mod_db;
        let drops = [name::DROPS_BURNING_GROUND];
        let base = self.calc.sum(db, BASE, None, &drops)?;
        let deals = self.state.can_deal_over_time && base > 0.0;
        if !deals || !self.state.can_deal[Damage::Fire.at()] {
            return Ok(());
        }
        let dots = &self.place.dots;
        let (cfg, taken_cfg) = (dots.burning_type, Some(dots.burning_taken));
        let mut taken = 1.0;
        if self.skill.mode_effective.0.truthy() {
            taken = self.dot_effect(Damage::Fire, cfg, taken_cfg, true)?;
        }
        let cfg = Some(cfg);
        let names = [
            name::DAMAGE,
            name::DAMAGE_OF[Damage::Fire],
            name::ELEMENTAL_DAMAGE,
        ];
        let inc = self.calc.sum(db, INC, cfg, &names)?;
        let more = self.calc.more(db, cfg, &names)?;
        let factor = self.dot_multiplier(db, cfg, name::FIRE_DOT_MULTIPLIER)?;
        let total = base * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * taken;
        let ignite = self
            .calc
            .out(self.place.output, field::BURNING_GROUND_DPS)?;
        if !ignite.truthy() || ignite.num()? < total {
            self.set(field::BURNING_GROUND_DPS, total)?;
            self.set(field::BURNING_GROUND_FROM_IGNITE, false)?;
        }
        Ok(())
    }
}

/// What `damaging` found out about an ailment
struct Found {
    cfg: CfgId,
    kind: Damage,
    /// rateMod and the duration
    rate: f64,
    lasts: f64,
    /// ailmentStacks and maxStacks
    stacks: f64,
    most: f64,
    /// applicationVal and baseVal
    application: f64,
    damage: f64,
}
