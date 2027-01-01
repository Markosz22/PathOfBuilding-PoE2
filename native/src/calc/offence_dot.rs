//! Damage over time of the skill and the combined damage of calcs.offence, in the statement order
//! of CalcOffence.lua.
//!
//! `skill_dots` is section O-g, from the damage over time of the skill to the end of the function.
//! What only a breakdown shows is not calculated.
use super::cfg::CfgId;
use super::data::Static;
use super::ehp::taken::dmg_taken_conversion;
use super::names::{CostOutput, Damage, Dotting, Field, Key, Lower, SpentAtOnce, field, name};
use super::offence::{Offence, Type};
use super::offence_head::{buff_expiration, when};
use super::query::{Calc, Db, FrameId};
use super::tools::{max, min, mod_};
use super::{Refuse, Step};
use crate::store::{BASE, Cfg, INC, Value};

/// skillData.dotIsArea and so on, each of which keeps a flag of the skill, by position in `kept`
const KEEPS: [Field; 5] = [
    field::SKILL_DOT_IS_AREA,
    field::SKILL_DOT_IS_PROJECTILE,
    field::SKILL_DOT_IS_SPELL,
    field::SKILL_DOT_IS_ATTACK,
    field::SKILL_DOT_IS_HIT,
];

/// flags of dotCfg and of dotTakenCfg
fn dot_flags(calc: &Calc, data: &Static, skill: CfgId, from: FrameId) -> Step<(i64, i64)> {
    let own = calc.over.cfgs.get(skill).flags;
    let mut flags = data.dot | own.ok_or(Refuse::NilArithmetic)?;
    let kept = [
        data.area,
        data.projectile,
        data.spell,
        data.attack,
        data.hit,
    ];
    for (mask, keeps) in kept.into_iter().zip(KEEPS) {
        if !calc.out(from, keeps)?.truthy() {
            flags &= !mask;
        }
    }
    // Without dotIsSpell the flag is gone already.
    Ok((flags, flags & !data.spell))
}

/// The cfgs of the damage over time of a skill, made once. Only their masks can differ between
/// candidates.
pub(crate) struct SkillDots {
    /// dotTakenCfg
    pub(super) taken: CfgId,
    /// activeSkill.dotPhysicalCfg and so on
    pub(super) by_type: [CfgId; 5],
}

impl SkillDots {
    /// `from` is skillData.
    pub(crate) fn new(
        calc: &mut Calc,
        data: &Static,
        skill: CfgId,
        from: FrameId,
    ) -> Step<SkillDots> {
        let of = calc.over.cfgs.get(skill);
        let own = Cfg {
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
        let cfgs = &mut calc.over.cfgs;
        let dots = SkillDots {
            taken: cfgs.add(own.clone()),
            by_type: Damage::ALL.map(|_| cfgs.add(own.clone())),
        };
        dots.set_masks(calc, data, skill, from)?;
        Ok(dots)
    }

    /// Returns keywordFlags of dotCfg.
    fn set_masks(&self, calc: &mut Calc, data: &Static, skill: CfgId, from: FrameId) -> Step<i64> {
        let (flags, taken) = dot_flags(calc, data, skill, from)?;
        let keywords = calc.over.cfgs.get(skill).keywords;
        let keywords = keywords.ok_or(Refuse::NilArithmetic)? & !data.keyword_hit;
        let types = Damage::ALL.map(|kind| {
            let own = keywords | data.keyword_dot[kind.at()];
            (self.by_type[kind.at()], flags, own)
        });
        for (cfg, flags, own) in types.into_iter().chain([(self.taken, taken, keywords)]) {
            let cfgs = &mut calc.over.cfgs;
            if cfgs.get(cfg).flags != Some(flags) || cfgs.get(cfg).keywords != Some(own) {
                let cfg = cfgs.edit(cfg);
                (cfg.flags, cfg.keywords) = (Some(flags), Some(own));
            }
        }
        Ok(keywords)
    }
}

/// Where the cost of a second goes: an output that the costs per minute have too, or one of its own
#[derive(Clone, Copy)]
enum PerSecond {
    Shared(CostOutput),
    Own(SpentAtOnce),
}

impl PerSecond {
    /// `resource.."PerSecondHasCost"` and `resource.."PerSecondCost"`
    fn fields(self) -> (Field, Field) {
        match self {
            PerSecond::Shared(of) => (field::HAS_COST[of], field::COST[of]),
            PerSecond::Own(of) => (field::PER_SECOND_HAS_COST[of], field::PER_SECOND_COST[of]),
        }
    }
}

/// costs.order without the costs per minute, which `val.upfront` leaves out
const UPFRONT: [(CostOutput, PerSecond); 10] = {
    use CostOutput as C;
    use PerSecond::{Own, Shared};
    [
        (C::Mana, Shared(C::ManaPerSecond)),
        (C::Life, Shared(C::LifePerSecond)),
        (C::Es, Shared(C::EsPerSecond)),
        (C::Ward, Shared(C::WardPerSecond)),
        (C::Soul, Own(SpentAtOnce::Soul)),
        (C::Rage, Own(SpentAtOnce::Rage)),
        (C::ManaPercent, Shared(C::ManaPercentPerSecond)),
        (C::EsPercent, Shared(C::EsPercentPerSecond)),
        (C::LifePercent, Shared(C::LifePercentPerSecond)),
        (C::WardPercent, Own(SpentAtOnce::WardPercent)),
    ]
};

fn is_elemental(kind: Damage) -> bool {
    matches!(kind, Damage::Lightning | Damage::Cold | Damage::Fire)
}

impl Offence<'_> {
    /// Section O-g
    pub(crate) fn skill_dots(&mut self) -> Step {
        let (dots, data) = (&self.place.skill_dots, self.data);
        let keywords = dots.set_masks(&mut self.calc, data, self.place.cfg, self.place.data)?;
        self.set(field::TOTAL_DOT_INSTANCE, 0.0)?;
        if self.state.can_deal_over_time && self.skill.pre_dot_func.0.truthy() {
            return Err(Refuse::Unsupported("preDotFunc of the skill"));
        }
        for kind in Damage::ALL {
            self.dot_of_type(kind)?;
        }
        self.total_dot(keywords)?;
        for (resource, second) in UPFRONT {
            self.cost_per_second(resource, second)?;
        }
        self.self_hits()?;
        self.combined_dps()?;
        self.parry()?;
        if self.skill_flag(field::SKILL_IMPALE)? {
            return Err(Refuse::Unsupported("damage of Impale"));
        }
        self.culling()
    }

    fn out_or(&self, field: Field, other: f64) -> Step<f64> {
        self.number_or(self.place.output, field, other)
    }

    /// The damage over time of one type for one instance
    fn dot_of_type(&mut self, kind: Damage) -> Step {
        let (output, mods) = (self.place.output, self.place.mods);
        let mut base = 0.0;
        if self.state.can_deal[kind.at()] {
            base = self.number_or(self.place.data, field::DOT[kind], 0.0)?;
            let extra = self.skill_data(field::DOT_IF_DECAY[kind])?;
            if extra.truthy() {
                self.set_flag(field::SKILL_REMOVES_DECAY, true)?;
                let uptime = self.out_or(field::DECAY_UPTIME_RATIO, 0.0)? / 100.0;
                self.set(field::DECAY_BONUS_UPTIME, uptime)?;
                base += extra.num()? * uptime;
            }
        }
        let deals = base > 0.0 || self.out_or(field::DOT[kind], 0.0)? > 0.0;
        if !self.state.can_deal_over_time || !deals {
            return Ok(());
        }
        self.set_flag(field::SKILL_DOT, true)?;
        let elemental = is_elemental(kind);
        let own = self.place.skill_dots.by_type[kind.at()];
        let mut taken = 1.0;
        if self.skill.mode_effective.0.truthy() {
            let (enemy, cfg) = (self.place.enemy_db, Some(self.place.skill_dots.taken));
            let names = [
                name::DAMAGE_TAKEN,
                name::DAMAGE_TAKEN_OVER_TIME,
                name::DAMAGE_TAKEN_OF[kind],
                name::DAMAGE_TAKEN_OVER_TIME_OF[kind],
            ];
            let mut inc = self.calc.sum(enemy, INC, cfg, &names)?;
            let mut more = self.calc.more(enemy, cfg, &names)?;
            if elemental {
                let names = [name::ELEMENTAL_DAMAGE_TAKEN];
                inc += self.calc.sum(enemy, INC, cfg, &names)?;
                more *= self.calc.more(enemy, cfg, &names)?;
            }
            let resist = if kind == Damage::Physical {
                let reduction = [name::DAMAGE_REDUCTION[kind]];
                let reduction = self.calc.sum(enemy, BASE, None, &reduction)?;
                let cap = self.data.enemy_physical_damage_reduction_cap;
                max(0.0, min(reduction, cap))
            } else {
                self.enemy_resistance(kind, own)?
            };
            taken = (1.0 - resist / 100.0) * (1.0 + inc / 100.0) * more;
            self.set(field::DOT_EFF_MULT[kind], taken)?;
        }
        let names = [
            name::DAMAGE,
            name::DAMAGE_OF[kind],
            when(elemental, name::ELEMENTAL_DAMAGE),
        ];
        let cfg = Some(own);
        let mut inc = self.calc.sum(mods, INC, cfg, &names)?;
        if self.flag_any(name::DOT_IS_HERALD_OF_ASH)? {
            inc -= self.calc.sum(mods, INC, Some(self.place.cfg), &names)?;
        }
        let more = self.calc.more(mods, cfg, &names)?;
        let factor = self.dot_multiplier(mods, cfg, name::DOT_MULTIPLIER_OF[kind])?;
        let aura = if self.has_type(Type::Aura) && !self.has_type(Type::RemoteMined) {
            mod_(&self.calc, mods, cfg, &[name::AURA_EFFECT])?
                * self.mod_with(&[name::MAGNITUDE])?
        } else {
            1.0
        };
        let total = base * (1.0 + inc / 100.0) * more * (1.0 + factor / 100.0) * aura * taken;
        let cap = self.data.dot_dps_cap;
        let mut sum = self.out(field::TOTAL_DOT_INSTANCE)? + total;
        let old = self.calc.out(output, field::DOT[kind])?;
        if !old.truthy() || old.num()? == 0.0 {
            self.set(field::DOT[kind], total)?;
        } else {
            sum += old.num()?;
        }
        self.set(field::TOTAL_DOT_INSTANCE, min(sum, cap))
    }

    /// The damage over time of all instances. `keywords` are those of dotCfg.
    fn total_dot(&mut self, keywords: i64) -> Step {
        let one = self.out(field::TOTAL_DOT_INSTANCE)?;
        if self.flag_any(name::DOT_CAN_STACK)? {
            self.set_flag(field::SKILL_DOT_CAN_STACK, true)?;
            let speed = if keywords & self.data.keyword_mine != 0 {
                field::MINE_LAYING_SPEED
            } else if keywords & self.data.keyword_trap != 0 {
                field::TRAP_THROWING_SPEED
            } else {
                field::SPEED
            };
            let total = one
                * self.out(speed)?
                * self.out(field::DURATION)?
                * self.out(field::DPS_MULTIPLIER)?
                * self.state.quantity_multiplier;
            let total = min(total, self.data.dot_dps_cap);
            self.set(field::TOTAL_DOT, total)?;
            return self.set(field::TOTAL_DOT_CALC_SECTION, total);
        }
        for (ground, dps, other) in [
            (
                name::DOT_IS_BURNING_GROUND,
                field::BURNING_GROUND_DPS,
                field::BURNING_GROUND_FROM_IGNITE,
            ),
            (
                name::DOT_IS_CAUSTIC_GROUND,
                field::CAUSTIC_GROUND_DPS,
                field::CAUSTIC_GROUND_FROM_POISON,
            ),
        ] {
            if self.flag_any(ground)? {
                self.set(field::TOTAL_DOT, 0.0)?;
                self.set(field::TOTAL_DOT_CALC_SECTION, one)?;
                let old = self.calc.out(self.place.output, dps)?;
                if !old.truthy() || old.num()? < one {
                    self.set(dps, max(old.or(Value::ZERO).num()?, one))?;
                    self.set(other, false)?;
                }
                return Ok(());
            }
        }
        if self.flag_any(name::DOT_CAN_STACK_AS_TOTEMS)? && self.skill_flag(field::SKILL_TOTEM)? {
            self.set_flag(field::SKILL_DOT_CAN_STACK, true)?;
        }
        self.set(field::TOTAL_DOT, one)?;
        self.set(field::TOTAL_DOT_CALC_SECTION, one)
    }

    fn cost_per_second(&mut self, resource: CostOutput, second: PerSecond) -> Step {
        let (output, env) = (self.place.output, self.place.env_db);
        let shield = [name::ENERGY_SHIELD_PROTECTS_MANA];
        let shield = self.calc.flag(env, None, &shield)?.truthy();
        let has_cost = self.calc.out(output, field::HAS_COST[resource])?;
        if !has_cost.truthy() {
            return Ok(());
        }
        let cost = self.out(field::COST[resource])?;
        let (has, _) = second.fields();
        // Upstream also asks whether ManaCostAsEnergyShieldCost has a sum. It always has a number,
        // which is true in Lua even if it is 0.
        let any = cost > 0.0;
        if !any || self.calc.out(output, has)?.truthy() && !shield {
            return Ok(());
        }
        let cooldown = self.calc.out(output, field::COOLDOWN)?;
        let used_at_all = self.out(field::SPEED)? > 0.0 || cooldown.truthy();
        if !used_at_all {
            return Ok(());
        }
        let used = match resource {
            CostOutput::Mana if shield => PerSecond::Shared(CostOutput::EsPerSecond),
            _ => second,
        };
        let rate = self.use_rate(cooldown)?;
        let (has, to) = used.fields();
        self.set(has, true)?;
        self.set(to, self.out_or(to, 0.0)? + cost * rate)
    }

    /// useSpeed: how often the skill pays its cost in a second
    fn use_rate(&self, cooldown: Value) -> Step<f64> {
        let output = self.place.output;
        let repeats = self.out_or(field::REPEATS, 1.0)?;
        // `cooldown and cooldown > 0 and (speed > 0 and speed or 1 / cooldown) or speed`
        let limited = |speed: f64| -> Step<f64> {
            let own = speed > 0.0;
            if cooldown.truthy() && cooldown.num()? > 0.0 && !own {
                return Ok(1.0 / cooldown.num()?);
            }
            Ok(speed)
        };
        if self.skill_flag(field::SKILL_TRAP)? || self.skill_flag(field::SKILL_MINE)? {
            let cooldown = self.calc.out(output, field::TRAP_COOLDOWN)?.or(cooldown);
            if cooldown.truthy() && cooldown.num()? > 0.0 {
                return Ok(1.0 / cooldown.num()?);
            }
            let laying = self.calc.out(output, field::MINE_LAYING_SPEED)?;
            let throwing = self.calc.out(output, field::TRAP_THROWING_SPEED)?;
            return throwing.or(laying).num();
        }
        if self.skill_flag(field::SKILL_TOTEM)? {
            return Ok(limited(self.out(field::TOTEM_PLACEMENT_SPEED)?)? / repeats);
        }
        if self.flag_any(name::HAS_SEALS)?
            && self.flag_any(name::DAMAGE_SEAL)?
            && self.flag_any(name::USE_MAX_UNLEASH)?
        {
            // Lua reads it from the main skill of the player.
            if self.place.player != output {
                return Err(Refuse::Unsupported(
                    "seals of a skill that is not the player's",
                ));
            }
            return Ok(self.skill_data(field::SKILL_HIT_TIME_OVERRIDE)?.num()? / repeats);
        }
        let reload = self.calc.out(output, field::EFFECTIVE_RELOAD_TIME)?;
        if reload.truthy() {
            let bolts = self.calc.out(output, field::EFFECTIVE_BOLT_COUNT)?;
            if !bolts.truthy() {
                return Ok(0.0);
            }
            return Ok(1.0 / (self.out(field::TOTAL_FIRING_TIME)? + reload.num()?));
        }
        Ok(limited(self.out(field::SPEED)?)? / repeats)
    }

    /// selfHitHandlers. Lua goes through them with pairs(), so only one of them may deal damage.
    fn self_hits(&mut self) -> Step {
        let mods = self.place.mods;
        if self.skill.summons_skeletons.0.truthy() {
            let rows = [name::HEARTBOUND_LOOP_SELF_DAMAGE];
            if !self.calc.list(mods, None, &rows)?.is_empty() {
                return Err(Refuse::Unsupported("damage of Heartbound Loop"));
            }
        }
        let own = |name| self.calc.sum(mods, BASE, None, &[name]);
        let mut hit = None;
        // baseSkillModList is the parent of skillModList, but the same list for the skill of a minion,
        // whose parent is the modDB of the minion.
        let parent = self.calc.base.stores[mods.0 as usize].parent;
        let parent = parent.ok_or(Refuse::Unsupported("a skill without base modifiers"))?;
        let base_mods = if parent == self.place.mod_db.0 {
            mods
        } else {
            Db(parent)
        };
        if self
            .calc
            .flag(base_mods, None, &[name::HAS_TRAUMA])?
            .truthy()
        {
            let stacks = max(own(name::MULTIPLIER_TRAUMA_STACKS)?, 1.0);
            let each = own(name::TRAUMA_SELF_DAMAGE_TAKEN_LIFE)?;
            hit = Some((Damage::Physical, each * stacks));
        }
        let each = self.skill_data(field::SKILL_FIRE_DAMAGE_PER_FLAME)?;
        if each.truthy() {
            if hit.is_some() {
                return Err(Refuse::Unsupported("two kinds of damage to yourself"));
            }
            let flames = max(own(name::MULTIPLIER_SACRIFICIAL_FLAME)?, 1.0);
            hit = Some((Damage::Fire, each.num()? * flames));
        }
        let Some((kind, damage)) = hit else {
            return Ok(());
        };
        let output = self.place.output;
        let taken = dmg_taken_conversion(&self.calc, self.data, (mods, output), kind, damage)?;
        self.set(
            field::SELF_HIT_DAMAGE,
            self.out_or(field::SELF_HIT_DAMAGE, 0.0)? + taken,
        )
    }

    fn combined_dps(&mut self) -> Step {
        let average = self.skill_data(field::SKILL_SHOW_AVERAGE)?.truthy();
        let base = self.out(if average {
            field::AVERAGE_DAMAGE
        } else {
            field::TOTAL_DPS
        })?;
        self.set(field::COMBINED_DPS, base)?;
        let mut combined = base;
        if self.skill_flag(field::SKILL_DOT)? {
            let with = base + self.out_or(field::TOTAL_DOT, 0.0)?;
            self.set(field::WITH_DOT_DPS, with)?;
        }
        for ailment in Dotting::ALL {
            let lower = Lower::ALL[ailment.at()];
            let with = field::WITH_AILMENT_DPS[ailment];
            if !self.skill_flag(field::SKILL_AILMENT[lower])? {
                self.set(with, base)?;
            } else if self.skill_flag(field::SKILL_CAN_STACK[lower])? {
                if average {
                    // Upstream adds to CombinedDPS, so the ailments before are lost.
                    combined = base + self.out(field::AILMENT_DAMAGE[ailment])?;
                } else {
                    self.set(with, base + self.out(field::TOTAL_AILMENT_DPS[ailment])?)?;
                }
            } else if average {
                let damage = self.out(field::AILMENT_DAMAGE[ailment])?;
                self.set(with, base + damage)?;
                combined += damage;
            } else {
                self.set(with, base + self.out(field::AILMENT_DPS[ailment])?)?;
            }
        }
        self.set(field::COMBINED_AVG, combined)?;
        if self.skill_flag(field::SKILL_MONSTER_EXPLODE)? {
            let share = combined / self.state.monster_life * 100.0;
            self.set(field::COMBINED_AVG_TO_MONSTER_LIFE, share)?;
        }
        Ok(())
    }

    fn parry(&mut self) -> Step {
        let base = self.skill_data(field::SKILL_PARRY_DEBUFF_BASE_MAGNITUDE)?;
        let magnitude = self.mod_with(&[name::PARRY_DEBUFF_MAGNITUDE])?;
        if base.truthy() && magnitude != 1.0 {
            self.set(field::PARRY_DEBUFF_MAGNITUDE_MOD, magnitude)?;
        }
        let duration = self.skill_data(field::SKILL_PARRY_DEBUFF_DURATION)?;
        if duration.truthy() && duration.num()? > 0.0 {
            let cfg = Some(self.place.cfg);
            let lasts = buff_expiration(&self.calc, self.data, self.place.enemy_db, cfg)?;
            let own = self.mod_with(&[name::PARRY_DEBUFF_DURATION])?;
            self.set(field::PARRY_DEBUFF_DURATION, duration.num()? * own * lasts)?;
        }
        let near = self.skill_data(field::SKILL_PARRY_RANGE_NON_PROJ)?;
        let far = self.skill_data(field::SKILL_PARRY_RANGE_PROJ)?;
        if near.truthy() || far.truthy() {
            for (base, range, to) in [
                (
                    near,
                    name::PARRY_RANGE_NON_PROJ,
                    field::PARRY_RANGE_NON_PROJ,
                ),
                (far, name::PARRY_RANGE_PROJ, field::PARRY_RANGE_PROJ),
            ] {
                self.set(to, base.or(Value::ZERO).num()? * self.mod_with(&[range])?)?;
            }
        }
        Ok(())
    }

    /// The damage over time together and the final CombinedDPS
    fn culling(&mut self) -> Step {
        let of = |ailment: Dotting| -> Step<f64> {
            let output = self.place.output;
            let total = self.calc.out(output, field::TOTAL_AILMENT_DPS[ailment])?;
            let one = self.calc.out(output, field::AILMENT_DPS[ailment])?;
            total.or(one).or(Value::ZERO).num()
        };
        let dots = self.out_or(field::TOTAL_DOT, 0.0)?
            + of(Dotting::Poison)?
            + self.out_or(field::CAUSTIC_GROUND_DPS, 0.0)?
            + of(Dotting::Ignite)?
            + self.out_or(field::BURNING_GROUND_DPS, 0.0)?
            + of(Dotting::Bleed)?
            + self.out_or(field::DECAY_DPS, 0.0)?;
        let capped = min(dots, self.data.dot_dps_cap);
        self.set(field::TOTAL_DOT_DPS, capped)?;
        if capped != dots {
            self.set(field::SHOW_TOTAL_DOT_DPS, true)?;
        }
        let mut combined = self.out(field::COMBINED_DPS)?;
        if !self.skill_data(field::SKILL_SHOW_AVERAGE)?.truthy() {
            combined += capped;
        }
        let cull = max(1.0, self.out(field::CULL_MULTIPLIER)?);
        self.set(field::CULLING_DPS, combined * (cull - 1.0))?;
        let reserved = self.out(field::RESERVATION_DPS_MULTIPLIER)?;
        self.set(field::RESERVATION_DPS, combined * (reserved - 1.0))?;
        self.set(field::COMBINED_DPS, combined * cull * reserved)
    }
}
