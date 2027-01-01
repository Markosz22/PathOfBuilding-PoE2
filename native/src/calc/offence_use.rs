//! How a skill is used (section O-b of calcs.offence): projectiles, range,
//! areas, cooldowns, durations and costs, up to the call of preDamageFunc.
use super::names::{
    Cost, CostOutput, Damage, DurationType, Field, Key, Name, Resource, field, name, source,
};
use super::offence::{Branch, Offence, Type};
use super::offence_head::{
    Source, area_mod, buff_expiration, four_digits, mine_duration, radius, skill_cooldown,
    skill_duration, tertiary_radius, ticks, warcry_cast_time, when,
};
use super::query::{From, Mod, Tags};
use super::tools::{max, min, round, round_to, val};
use super::{Refuse, Step};
use crate::store::{BASE, INC, MORE, Value};

const POINT_BLANK: &[(f64, f64)] = &[(10.0, 1.0), (35.0, 0.0), (120.0, -1.0)];
const FAR_SHOT: &[(f64, f64)] = &[(10.0, -0.2), (25.0, 0.0), (70.0, 0.6)];

/// One entry of `costs`
#[derive(Clone, Copy, Default)]
struct Costs {
    base: f64,
    /// Nil except for Mana, or after a conversion set it
    raw: Option<f64>,
    total: f64,
    no_mult: f64,
    last: f64,
}

/// The fields of `costs` that do not change
struct Kind {
    /// costs[x].type
    of: Cost,
    upfront: bool,
    percent: bool,
}

const fn kind(of: Cost, upfront: bool, percent: bool) -> Kind {
    Kind {
        of,
        upfront,
        percent,
    }
}
/// By `Cost`
const KINDS: [Kind; 17] = [
    kind(Cost::Mana, true, false),
    kind(Cost::Life, true, false),
    kind(Cost::Es, true, false),
    kind(Cost::Ward, true, false),
    kind(Cost::Soul, true, false),
    kind(Cost::Rage, true, false),
    kind(Cost::Mana, true, true),
    kind(Cost::Es, true, true),
    kind(Cost::Life, true, true),
    kind(Cost::Ward, true, true),
    kind(Cost::Mana, false, false),
    kind(Cost::Es, false, false),
    kind(Cost::Life, false, false),
    kind(Cost::Ward, false, false),
    kind(Cost::Mana, false, true),
    kind(Cost::Es, false, true),
    kind(Cost::Life, false, true),
];
/// `resource:gsub("Life", "Mana")` and `resource:gsub("ES", "Mana")`
fn mana_type(of: Cost) -> Cost {
    match of {
        Cost::LifePercent | Cost::EsPercent => Cost::ManaPercent,
        Cost::LifePerMinute | Cost::EsPerMinute => Cost::ManaPerMinute,
        Cost::LifePercentPerMinute | Cost::EsPercentPerMinute => Cost::ManaPercentPerMinute,
        _ => Cost::Mana,
    }
}

impl Offence<'_> {
    fn source(&self) -> Source {
        Source {
            mods: self.place.mods,
            cfg: self.place.cfg,
            data: self.place.data,
        }
    }
    fn sum_of(&self, names: &[Name]) -> Step<f64> {
        self.calc
            .sum(self.place.mods, BASE, Some(self.place.cfg), names)
    }
    pub(super) fn data_or_zero(&self, field: Field) -> Step<f64> {
        self.skill_data(field)?.or(Value::ZERO).num()
    }
    fn set_text(&mut self, field: Field, text: super::names::Source) -> Step {
        let text = self.calc.text(text)?;
        self.set(field, text)
    }

    /// Section O-b
    pub(crate) fn use_skill(&mut self) -> Step {
        if self.skill_flag(field::SKILL_MINION)? {
            self.minions()?;
        }
        if self.skill_flag(field::SKILL_CHAINING)? {
            self.chains()?;
        }
        if self.skill_flag(field::SKILL_PROJECTILE)? {
            self.projectile()?;
        }
        if self.skill_flag(field::SKILL_MELEE)? {
            self.melee()?;
        }
        if self.skill_flag(field::SKILL_AREA)?
            || self.skill_data(field::SKILL_RADIUS)?.truthy()
            || self.skill_flag(field::SKILL_MINE)? && self.has_type(Type::Aura)
        {
            self.area()?;
        }
        self.effects()?;
        if self.has_type(Type::GeneratesRemnants) {
            self.remnants()?;
        }
        if self.has_type(Type::IceCrystal) {
            self.at(Branch::IceCrystal);
            let life = self.mod_with(&[name::ICE_CRYSTAL_LIFE])?;
            let base = self.sum(name::ICE_CRYSTAL_LIFE_BASE)?;
            self.set(field::ICE_CRYSTAL_LIFE, base * life)?;
        }
        let (trap, mine) = (
            self.skill_flag(field::SKILL_TRAP)?,
            self.skill_flag(field::SKILL_MINE)?,
        );
        if (trap || mine) && !self.trap_cooldown()?.truthy() {
            self.at(Branch::TrapWithoutCooldown);
            self.set_flag(field::SKILL_NOT_AVERAGE, true)?;
            self.set_flag(field::SKILL_SHOW_AVERAGE, false)?;
            self.set_data(field::SKILL_SHOW_AVERAGE, false)?;
        }
        if trap {
            self.trap()?;
        } else if self.skill_data(field::SKILL_COOLDOWN)?.truthy()
            || self.sum(name::COOLDOWN_RECOVERY)? > 0.0
        {
            self.at(Branch::Cooldown);
            let cooldown = skill_cooldown(&self.calc, self.data, self.source())?;
            let average = self.skill.cooldown_mode.as_deref() == Some(b"AVERAGE")
                && cooldown.no_cooldown_chance > 0.0;
            let mut effective = cooldown.value;
            if average {
                self.at(Branch::CooldownAverage);
                effective = cooldown.value * (1.0 - cooldown.no_cooldown_chance);
            }
            self.set(field::COOLDOWN, cooldown.value)?;
            self.set(field::EFFECTIVE_COOLDOWN, effective)?;
        }
        let uses = self.skill_data(field::SKILL_STORED_USES)?;
        if uses.truthy() {
            self.at(Branch::StoredUses);
            let more = self.sum(name::ADDITIONAL_COOLDOWN_USES)?;
            self.set(field::STORED_USES, uses.num()? + more)?;
        }
        if mine {
            self.mine(trap)?;
        }
        if self.skill_flag(field::SKILL_TOTEM)? {
            self.totem()?;
        }
        if self.skill_flag(field::SKILL_BRAND)? {
            self.at(Branch::Brand);
            let range = self.mod_with(&[name::BRAND_ATTACHMENT_RANGE])?;
            let range = self.data.brand_attachment_range_base * range;
            self.set(field::BRAND_ATTACHMENT_RANGE, range)?;
            self.set(field::BRAND_ATTACHMENT_RANGE_METRE, range / 10.0)?;
            let limit = self.sum(name::ACTIVE_BRAND_LIMIT)?;
            self.set(field::ACTIVE_BRAND_LIMIT, limit)?;
        }
        if self.skill_flag(field::SKILL_WARCRY)? {
            self.at(Branch::WarcryCastTime);
            let time = warcry_cast_time(&self.calc, self.data, self.source(), self.place.mod_db)?;
            self.set(field::WARCRY_CAST_TIME, time)?;
        }
        if self.skill_flag(field::SKILL_CORPSE)? {
            self.corpse()?;
        }
        self.durations()?;
        self.uptimes()?;
        self.detonation()?;
        self.corrupted_blood()?;
        self.costs()?;
        // Energy Shield counts as Mana that payable costs can use.
        let unreserved = self
            .calc
            .out(self.place.output, field::UNRESERVED[Resource::Mana])?;
        let mut pool = unreserved.or(Value::ZERO).num()?;
        let protects = [name::ENERGY_SHIELD_PROTECTS_MANA];
        let protects = self.calc.flag(self.place.mod_db, None, &protects)?;
        let mut shield = 0.0;
        if protects.truthy() {
            self.at(Branch::ShieldProtectsMana);
            let own = self.calc.out(self.place.output, field::ENERGY_SHIELD)?;
            shield = own.or(Value::ZERO).num()?;
        }
        pool += shield;
        self.set(field::MANA_COST_PAYABLE_POOL, pool)?;
        let has_cost = self.calc.out(self.place.output, field::MANA_HAS_COST)?;
        if self.flag_any(name::CONDITION_SACRIFICIAL_ZEAL)? && has_cost.truthy() {
            self.at(Branch::SacrificialZeal);
            for name in [
                name::MIN_OF[Damage::Physical],
                name::MAX_OF[Damage::Physical],
            ] {
                let value = (self.out(field::MANA_COST)? * 0.25).floor();
                let spell = self.data.spell;
                self.add(name, BASE, value, source::SACRIFICIAL_ZEAL, spell)?;
            }
        }
        if self.skill.pre_damage_func.0.truthy() {
            return Err(Refuse::Unsupported("preDamageFunc of the skill"));
        }
        Ok(())
    }

    /// `skillData.trapCooldown or skillData.cooldown`
    fn trap_cooldown(&self) -> Step<Value> {
        let own = self.skill_data(field::SKILL_TRAP_COOLDOWN)?;
        Ok(own.or(self.skill_data(field::SKILL_COOLDOWN)?))
    }

    fn minions(&mut self) -> Step {
        self.at(Branch::Minions);
        let cfg = Some(self.place.cfg);
        if let Some(limit) = self.place.minion_limit {
            self.at(Branch::MinionLimit);
            let fixed = self.calc.override_(self.place.env_db, None, &[limit])?;
            let limit = if fixed.truthy() {
                self.at(Branch::MinionLimitFixed);
                fixed.num()?
            } else {
                val(&self.calc, self.place.mods, limit, cfg)?
                    + self.val_with(name::ACTIVE_MINION_LIMIT)?
            };
            self.set(field::ACTIVE_MINION_LIMIT, limit.floor())?;
        }
        let mut count = self.val_with(name::MINION_PER_CAST_COUNT)?.floor();
        if count == 0.0 {
            self.at(Branch::MinionDefault);
            count = 1.0;
        }
        self.set(field::SUMMONED_MINIONS_PER_CAST, count)
    }

    fn chains(&mut self) -> Step {
        if self.flag_with(name::CANNOT_CHAIN)? || self.flag_with(name::NO_ADDITIONAL_CHAINS)? {
            self.at(Branch::CannotChain);
            return self.set_text(field::CHAIN_MAX_STRING, source::CANNOT_CHAIN);
        }
        self.at(Branch::Chains);
        let beam = when(
            !self.skill_flag(field::SKILL_PROJECTILE)?,
            name::BEAM_CHAIN_COUNT_MAX,
        );
        let names = [name::CHAIN_COUNT_MAX, beam];
        let most = self.sum_of(&names)? + self.sum(name::CHAIN_CHANCE)? / 100.0;
        let cfg = Some(self.place.cfg);
        let mut most = most * self.calc.more(self.place.mods, cfg, &names)?;
        self.set(field::CHAIN_MAX, most)?;
        let terrain = min(self.sum(name::TERRAIN_CHAIN_CHANCE)?, 100.0);
        self.set(field::TERRAIN_CHAIN, terrain)?;
        if self.flag_with(name::ADDITIONAL_PROJECTILES_ADD_CHAINS_INSTEAD)? {
            self.at(Branch::ChainsFromProjectiles);
            let more = (self.projectiles()? - 1.0) * self.more(name::PROJECTILE_COUNT)?;
            most += more;
            self.set(field::CHAIN_MAX, most)?;
        }
        self.set(field::CHAIN_MAX_STRING, most)?;
        let chain = min(most, self.sum(name::CHAIN_COUNT)?);
        self.set(field::CHAIN, chain)?;
        self.set(field::CHAIN_REMAINING, max(0.0, most - chain))
    }

    fn ramp(
        &mut self,
        value: f64,
        source: super::names::Source,
        ramp: &'static [(f64, f64)],
    ) -> Step {
        let new = Mod::new(name::DAMAGE, MORE, value, From::Text(source));
        let new = Mod {
            flags: self.data.attack | self.data.projectile,
            tags: Tags::Ramp(ramp),
            ..new
        };
        self.calc.new_mod(self.place.mods, new).map(drop)
    }

    fn projectile(&mut self) -> Step {
        self.at(Branch::Projectile);
        if self.flag_any(name::POINT_BLANK)? {
            self.at(Branch::PointBlank);
            self.ramp(30.0, source::POINT_BLANK, POINT_BLANK)?;
        }
        if self.flag_any(name::FAR_SHOT)? {
            self.at(Branch::FarShot);
            self.ramp(100.0, source::FAR_SHOT, FAR_SHOT)?;
        }
        let count = if self.flag_with(name::NO_ADDITIONAL_PROJECTILES)? {
            self.at(Branch::NoAdditionalProjectiles);
            let mut extra = Value::ZERO;
            if self
                .skill_data(field::SKILL_FIXED_PROJECTILE_COUNT)?
                .truthy()
            {
                self.at(Branch::FixedProjectiles);
                extra = self.skill_data(field::SKILL_EXTRA_BASE_PROJECTILES)?;
            }
            1.0 + extra.or(Value::ZERO).num()?
        } else {
            self.projectiles()? * self.more(name::PROJECTILE_COUNT)?
        };
        self.set(field::PROJECTILE_COUNT, count)?;
        if self.flag_with(name::ADDITIONAL_PROJECTILES_ADD_BOUNCES_INSTEAD)? {
            self.at(Branch::Bounces);
            let base = self.projectiles()? + self.sum(name::BOUNCE_COUNT)? - 1.0;
            let bounces = base * self.more(name::PROJECTILE_COUNT)?;
            self.set(field::BOUNCE_COUNT, bounces)?;
        }
        if self.flag_with(name::CANNOT_SPLIT)? || self.has_type(Type::ProjectileNumber) {
            // Only a breakdown shows that nothing splits.
            self.at(Branch::CannotSplit);
        } else {
            self.splits()?;
        }
        self.forks()?;
        self.pierces()?;
        let speed = self.mod_with(&[name::PROJECTILE_SPEED])?;
        self.set(field::PROJECTILE_SPEED_MOD, speed)?;
        let two = min(self.sum(name::TWO_ADDITIONAL_PROJECTILES_CHANCE)?, 100.0);
        self.set(field::TWO_ADDITIONAL_PROJECTILES, two)
    }
    fn splits(&mut self) -> Step {
        let cfg = Some(self.place.cfg);
        let enemy = [name::SELF_SPLIT_COUNT];
        let mut splits =
            self.sum(name::SPLIT_COUNT)? + self.calc.sum(self.place.enemy_db, BASE, cfg, &enemy)?;
        self.set(field::SPLIT_COUNT, splits)?;
        if self.flag_with(name::ADDITIONAL_PROJECTILES_ADD_SPLITS_INSTEAD)? {
            self.at(Branch::SplitsFromProjectiles);
            splits += (self.projectiles()? - 1.0) * self.more(name::PROJECTILE_COUNT)?;
            self.set(field::SPLIT_COUNT, splits)?;
        }
        if self.flag_with(name::ADDITIONAL_CHAINS_ADD_SPLITS_INSTEAD)? {
            self.at(Branch::SplitsFromChains);
            splits += self.sum(name::CHAIN_COUNT_MAX)?;
            self.set(field::SPLIT_COUNT, splits)?;
        }
        self.set(field::SPLIT_COUNT_STRING, splits)
    }
    fn forks(&mut self) -> Step {
        if self.flag_with(name::CANNOT_FORK)? {
            self.at(Branch::CannotFork);
            return self.set_text(field::FORK_COUNT_STRING, source::CANNOT_FORK);
        }
        if !self.flag_with(name::FORK_ONCE)? {
            return self.set_text(field::FORK_COUNT_STRING, source::ZERO);
        }
        self.at(Branch::ForkOnce);
        self.set_flag(field::SKILL_FORKING, true)?;
        let most = if self.flag_with(name::FORK_TWICE)? {
            self.at(Branch::ForkTwice);
            2.0
        } else {
            1.0
        };
        let most = min(self.sum(name::FORK_COUNT_MAX)?, most);
        self.set(field::FORK_COUNT_MAX, most)?;
        let forked = min(most, self.sum(name::FORKED_COUNT)?);
        self.set(field::FORKED_COUNT, forked)?;
        self.set(field::FORK_COUNT_STRING, most)?;
        self.set(field::FORK_REMAINING, max(0.0, most - forked))
    }
    fn pierces(&mut self) -> Step {
        if self.flag_with(name::CANNOT_PIERCE)? {
            self.at(Branch::CannotPierce);
            self.set(field::PIERCE_COUNT, 0.0)?;
            return self.set_text(field::PIERCE_COUNT_STRING, source::CANNOT_PIERCE);
        }
        let always = |offence: &Self| -> Step<bool> {
            let names = [name::ALWAYS_PIERCE_SELF];
            let flag = offence.calc.flag(offence.place.enemy_db, None, &names)?;
            Ok(flag.truthy())
        };
        let count = if self.flag_with(name::PIERCE_ALL_TARGETS)? || always(self)? {
            self.at(Branch::PierceAll);
            self.set(field::PIERCE_COUNT, 100.0)?;
            self.set_text(field::PIERCE_COUNT_STRING, source::ALL_TARGETS)?;
            100.0
        } else {
            let count = self.sum(name::PIERCE_COUNT)? + self.sum(name::PIERCE_CHANCE)? / 100.0;
            self.set(field::PIERCE_COUNT, count)?;
            self.set(field::PIERCE_COUNT_STRING, count)?;
            count
        };
        if count > 0.0 {
            self.at(Branch::Pierces);
            self.set_flag(field::SKILL_PIERCING, true)?;
        }
        let pierced = min(count, self.sum(name::PIERCED_COUNT)?);
        self.set(field::PIERCED_COUNT, pierced)
    }

    fn melee(&mut self) -> Step {
        self.at(Branch::Melee);
        let attacks = [field::SKILL_WEAPON1_ATTACK, field::SKILL_WEAPON2_ATTACK];
        for (hand, flag) in attacks.into_iter().enumerate() {
            if !self.skill_flag(flag)? {
                continue;
            }
            let own = self
                .calc
                .out(self.place.weapons[hand], field::SKILL_RANGE)?;
            let range = if own.truthy() {
                // A nil cfg is a query without one.
                let (mods, cfg) = (self.place.mods, self.place.weapon_cfgs[hand]);
                let sum = |name| self.calc.sum(mods, BASE, cfg, &[name]);
                own.num()?
                    + sum(name::MELEE_WEAPON_RANGE)?
                    + 10.0 * sum(name::MELEE_WEAPON_RANGE_METRE)?
            } else {
                self.at(Branch::UnarmedRange);
                6.0 + self.sum(name::UNARMED_RANGE)? + 10.0 * self.sum(name::UNARMED_RANGE_METRE)?
            };
            self.state.weapon_range[hand] = Some(range);
        }
        if self.has_type(Type::MeleeSingleTarget) {
            self.at(Branch::MeleeSingleTarget);
            let mut range = 100.0;
            for (hand, flag) in attacks.into_iter().enumerate() {
                if self.skill_flag(flag)? {
                    range = min(range, self.weapon_range(hand)?);
                }
            }
            self.set(field::WEAPON_RANGE, range + 2.0)?;
            self.set(field::WEAPON_RANGE_METRE, (range + 2.0) / 10.0)?;
            let targets = 1.0 + self.sum(name::ADDITIONAL_STRIKE_TARGET)?;
            self.set(field::STRIKE_TARGETS, targets)?;
        }
        Ok(())
    }
    /// actor.weaponRange1 and actor.weaponRange2
    fn weapon_range(&self, hand: usize) -> Step<f64> {
        let range = self.state.weapon_range[hand];
        range.ok_or(Refuse::Raises("the hand has no weapon range"))
    }

    /// calcAreaOfEffect
    pub(super) fn area(&mut self) -> Step {
        self.at(Branch::Area);
        let (inc, more) = self.mods_with(&[name::AREA_OF_EFFECT, name::AREA_OF_EFFECT_PRIMARY])?;
        let area = area_mod(inc, more);
        self.set(field::AREA_OF_EFFECT_MOD, area)?;
        let last = Some(self.mod_with(&[name::AREA_OF_EFFECT_RADIUS])?);
        if self
            .skill_data(field::SKILL_RADIUS_IS_WEAPON_RANGE)?
            .truthy()
        {
            self.at(Branch::RadiusIsWeaponRange);
            let mut range = 0.0;
            for (hand, flag) in [field::SKILL_WEAPON1_ATTACK, field::SKILL_WEAPON2_ATTACK]
                .into_iter()
                .enumerate()
            {
                if self.skill_flag(flag)? {
                    range = max(range, self.weapon_range(hand)?);
                }
            }
            self.set_data(field::SKILL_RADIUS, range + 2.0)?;
        }
        let base = self.skill_data(field::SKILL_RADIUS)?;
        if !base.truthy() {
            return Ok(());
        }
        self.at(Branch::Radius);
        self.set_flag(field::SKILL_AREA, true)?;
        let extra = self.data_or_zero(field::SKILL_RADIUS_EXTRA)?;
        let base = base.num()? + extra + self.sum(name::AREA_OF_EFFECT)?;
        let primary = radius(base, area, last);
        self.set(field::AREA_OF_EFFECT_RADIUS, primary)?;
        self.set(field::AREA_OF_EFFECT_RADIUS_METRES, primary / 10.0)?;
        let secondary = self.skill_data(field::SKILL_RADIUS_SECONDARY)?;
        if secondary.truthy() {
            self.at(Branch::RadiusSecondary);
            let names = [name::AREA_OF_EFFECT, name::AREA_OF_EFFECT_SECONDARY];
            let (inc, more) = self.mods_with(&names)?;
            let area = area_mod(inc, more);
            self.set(field::AREA_OF_EFFECT_MOD_SECONDARY, area)?;
            let value = radius(secondary.num()? + extra, area, last);
            self.set(field::AREA_OF_EFFECT_RADIUS_SECONDARY, value)?;
            self.set(field::AREA_OF_EFFECT_RADIUS_SECONDARY_METRES, value / 10.0)?;
        }
        let tertiary = self.skill_data(field::SKILL_RADIUS_TERTIARY)?;
        if !tertiary.truthy() {
            return Ok(());
        }
        self.at(Branch::RadiusTertiary);
        let (inc, more) = self.mods_with(&[name::AREA_OF_EFFECT, name::AREA_OF_EFFECT_TERTIARY])?;
        let area = area_mod(inc, more);
        self.set(field::AREA_OF_EFFECT_MOD_TERTIARY, area)?;
        let base = tertiary.num()? + extra;
        let by_speed = field::SKILL_PROJECTILE_SPEED_APPLIES_TO_MS_AREA_OF_EFFECT;
        let value = if self.skill_data(by_speed)?.truthy() {
            self.at(Branch::RadiusFromSpeed);
            let (inc, more) = self.mods_with(&[name::PROJECTILE_SPEED])?;
            let speed = round_to(round_to(inc * more, 10), 2);
            self.set(field::SPEED_MOD_TERTIARY, speed)?;
            tertiary_radius(base, secondary.num()?, area, speed)
        } else if self
            .skill_data(field::SKILL_RADIUS_TERTIARY_BASE_MARGIN)?
            .truthy()
        {
            return Err(Refuse::Unsupported("radius with a random margin"));
        } else {
            radius(base, area, last)
        };
        self.set(field::AREA_OF_EFFECT_RADIUS_TERTIARY, value)?;
        self.set(field::AREA_OF_EFFECT_RADIUS_TERTIARY_METRES, value / 10.0)
    }

    /// Auras, reservation, curses, marks, revival, warcries, hazards and links
    fn effects(&mut self) -> Step {
        if self.has_type(Type::Aura) {
            self.at(Branch::Aura);
            let own = !self
                .skill_data(field::SKILL_AURA_CANNOT_AFFECT_SELF)?
                .truthy();
            let names = [
                name::AURA_EFFECT,
                when(own, name::SKILL_AURA_EFFECT_ON_SELF),
            ];
            let effect = self.mod_with(&names)? * self.mod_with(&[name::MAGNITUDE])?;
            self.set(field::AURA_EFFECT_MOD, effect)?;
        }
        if self.has_type(Type::HasReservation) && !self.has_type(Type::ReservationBecomesCost) {
            self.at(Branch::Reservation);
            let to = field::RESERVED_MOD[Resource::Spirit];
            self.set(to, 0.0)?;
            let reserved = [name::RESERVED_OF[Resource::Spirit], name::RESERVED];
            if self.mod_with(&[name::RESERVATION_MULTIPLIER])? > 0.0
                && self.mod_with(&reserved)? > 0.0
            {
                self.at(Branch::ReservationMod);
                let efficiency = [
                    name::RESERVATION_EFFICIENCY_OF[Resource::Spirit],
                    name::RESERVATION_EFFICIENCY,
                ];
                let value = self.mod_with(&reserved)?
                    * four_digits(self.mod_with(&[name::RESERVATION_MULTIPLIER])?)
                    / max(0.0, self.mod_with(&efficiency)?);
                self.set(to, value)?;
            }
        }
        if self.has_type(Type::AppliesCurse) {
            self.at(Branch::Curse);
            let effect = self.mod_with(&[name::CURSE_EFFECT])?;
            self.set(field::CURSE_EFFECT_MOD, effect)?;
            let activation = self.mod_with(&[name::CURSE_ACTIVATION])?;
            let delay = self.mod_with(&[name::CURSE_DELAY])?;
            let base = self.data_or_zero(field::SKILL_CURSE_DELAY)?;
            let base = base + self.sum(name::CURSE_DELAY_BASE)?;
            self.set(field::CURSE_DELAY_BASE, base)?;
            let delay = ticks(self.data, base / activation * delay);
            self.set(field::CURSE_DELAY, delay)?;
        }
        if self.has_type(Type::Mark) {
            self.at(Branch::Mark);
            let effect = self.mod_with(&[name::MARK_EFFECT])?;
            self.set(field::MARK_EFFECT_MOD, effect)?;
        }
        if self.has_type(Type::PerfectTiming) {
            self.at(Branch::PerfectTiming);
            let timing = self.mod_with(&[name::PERFECT_TIMING])?;
            let base = self.sum(name::PERFECT_TIMING_BASE)?;
            self.set(field::PERFECT_TIMING, base * timing)?;
        }
        if self.flag_with(name::REVIVING_MINION)? {
            self.at(Branch::Revival);
            let speed = self.mod_with(&[name::MINION_REVIVAL_SPEED])?;
            let cfg = Some(self.place.cfg);
            let fixed = self
                .calc
                .override_(self.place.mods, cfg, &[name::BASE_REVIVE_TIME])?;
            let base = if fixed.truthy() {
                self.at(Branch::RevivalFixed);
                fixed.num()?
            } else if self.has_type(Type::CreatesCompanion) {
                self.at(Branch::RevivalCompanion);
                self.data.companion_revival_time_base
            } else {
                self.data.minion_revival_time_base
            };
            self.set(field::MINION_REVIVAL_SPEED, base * (1.0 / speed))?;
        }
        if self.has_type(Type::Warcry) {
            self.at(Branch::Warcry);
            let of = self.source();
            let effective = self.skill.mode_effective.0.truthy();
            let enemy = self.place.enemy_db;
            let duration = skill_duration(&self.calc, self.data, of, effective, enemy)?;
            let cooldown = skill_cooldown(&self.calc, self.data, of)?.value;
            let always = [name::CONDITION_WARCRY_MAX_HIT];
            let always = self.calc.flag(self.place.env_db, None, &always)?;
            let uptime = if always.truthy() {
                self.at(Branch::WarcryMaxHit);
                1.0
            } else {
                min(duration / cooldown, 1.0)
            };
            let effect = self.mod_with(&[name::WARCRY_EFFECT, name::BUFF_EFFECT])?;
            self.set(field::WARCRY_EFFECT_MOD, effect * uptime)?;
        }
        if self.flag_with(name::CAN_CREATE_HAZARDS)? {
            self.at(Branch::Hazards);
            let chance = self.sum(name::HAZARD_REARM_CHANCE)?;
            self.set(field::HAZARD_REARM_CHANCE, chance)?;
            self.add(name::DPS, MORE, chance, source::CHANCE_TO_REARM, 0)?;
        }
        if self.has_type(Type::Link) {
            self.at(Branch::Link);
            let effect = self.mod_with(&[name::LINK_EFFECT, name::BUFF_EFFECT])?;
            self.set(field::LINK_EFFECT_MOD, effect)?;
        }
        Ok(())
    }

    fn remnants(&mut self) -> Step {
        self.at(Branch::Remnants);
        let effect = self.mod_with(&[name::REMNANT_EFFECT])?;
        let allies = self.flag_with(name::REMNANTS_AFFECT_ALLIES)?;
        let shown = if allies { Value::True } else { Value::Nil };
        self.set(field::REMNANTS_AFFECT_ALLIES, shown)?;
        self.set(field::REMNANT_EFFECT_MOD, effect)?;
        for (name, field, branch) in [
            (
                name::LIFE_GAIN_PER_REMNANT,
                field::LIFE_GAIN_PER_REMNANT,
                Branch::RemnantLife,
            ),
            (
                name::MANA_GAIN_PER_REMNANT,
                field::MANA_GAIN_PER_REMNANT,
                Branch::RemnantMana,
            ),
            (
                name::BREACH_FLAME_CHAOS_GAIN,
                field::CHAOS_GAIN_PER_FLAME,
                Branch::RemnantChaos,
            ),
            (
                name::BREACH_FLAME_LIFE_LEECH,
                field::BREACH_FLAME_LIFE_LEECH,
                Branch::RemnantLifeLeech,
            ),
            (
                name::BREACH_FLAME_MANA_LEECH,
                field::BREACH_FLAME_MANA_LEECH,
                Branch::RemnantManaLeech,
            ),
        ] {
            let base = self.sum(name)?;
            if base > 0.0 {
                self.at(branch);
                let mut value = base * effect;
                // calcs.purpleFlameChaosGainPerFlame
                if name == name::BREACH_FLAME_CHAOS_GAIN {
                    let doubled = !allies && self.flag_with(name::BREACH_FLAME_EFFECT_DOUBLED)?;
                    value *= if doubled { 2.0 } else { 1.0 };
                }
                self.set(field, value.floor())?;
            }
        }
        Ok(())
    }

    /// `1 / base time`, faster by the throwing time mod
    fn throwing_speed(&self, base: Name, time: Name) -> Step<f64> {
        let mut speed = 1.0 / self.sum(base)?;
        let time = self.mod_with(&[time])?;
        if time > 0.0 {
            speed *= 1.0 / time;
        }
        Ok(speed)
    }
    /// `env.modDB:Override(nil, name) or calcLib.val(...)`, or 1 with a cooldown
    fn throw_count(&self, name: Name) -> Step<f64> {
        let mut count = self.val_with(name)?;
        if self.trap_cooldown()?.truthy() {
            count = 1.0;
        }
        let fixed = self.calc.override_(self.place.env_db, None, &[name])?;
        fixed.or(count.into()).num()
    }

    fn trap(&mut self) -> Step {
        self.at(Branch::Trap);
        let rate = self.data.server_tick_rate;
        let speed =
            self.throwing_speed(name::TRAP_THROWING_TIME, name::SKILL_TRAP_THROWING_TIME)?;
        let speed = speed * self.mod_with(&[name::TRAP_THROWING_SPEED])?;
        let speed = speed * self.out(field::ACTION_SPEED_MOD)?;
        self.set(field::TRAP_THROWING_SPEED, speed)?;
        let count = self.throw_count(name::TRAP_THROW_COUNT)?;
        self.set(field::TRAP_THROW_COUNT, count)?;
        let speed = min(speed, rate);
        self.set(field::TRAP_THROWING_SPEED, speed)?;
        let time = 1.0 / speed;
        self.set(field::TRAP_THROWING_TIME, time)?;
        self.set_data(field::SKILL_TIME_OVERRIDE, time / count)?;
        let base = self.trap_cooldown()?;
        if base.truthy() {
            self.at(Branch::TrapCooldown);
            let temporalis = self.sum(name::COOLDOWN_RECOVERY_FROM_TEMPORALIS)?;
            let faster = self.mod_with(&[name::COOLDOWN_RECOVERY])?;
            let mut cooldown = (base.num()? + temporalis) / faster;
            if temporalis != 0.0 {
                self.at(Branch::TrapTemporalis);
                cooldown = max(cooldown, 0.1);
            }
            self.set(field::TRAP_COOLDOWN, ticks(self.data, cooldown))?;
        } else if self.sum(name::COOLDOWN_RECOVERY)? > 0.0 {
            self.at(Branch::TrapAddedCooldown);
            let cooldown = skill_cooldown(&self.calc, self.data, self.source())?;
            self.set(field::TRAP_COOLDOWN, cooldown.value)?;
        }
        let (inc, more) = self.mods_with(&[name::TRAP_TRIGGER_AREA_OF_EFFECT])?;
        let trigger = radius(
            self.data.trap_trigger_radius_base,
            area_mod(inc, more),
            None,
        );
        self.set(field::TRAP_TRIGGER_RADIUS, trigger)?;
        self.set(field::TRAP_TRIGGER_RADIUS_METRE, trigger / 10.0)
    }

    fn mine(&mut self, trap: bool) -> Step {
        self.at(Branch::Mine);
        let rate = self.data.server_tick_rate;
        let speed = self.throwing_speed(name::MINE_LAYING_TIME, name::SKILL_MINE_THROWING_TIME)?;
        let speed = speed * self.mod_with(&[name::MINE_LAYING_SPEED])?;
        let mut speed = speed * self.out(field::ACTION_SPEED_MOD)?;
        self.set(field::MINE_LAYING_SPEED, speed)?;
        let count = self.throw_count(name::MINE_THROW_COUNT)?;
        self.set(field::MINE_THROW_COUNT, count)?;
        if count >= 1.0 {
            self.at(Branch::MineThrown);
            speed /= 1.0 + (count - 1.0) * 0.1;
            self.set(field::MINE_LAYING_SPEED, speed)?;
        }
        let speed = min(speed, rate);
        self.set(field::MINE_LAYING_SPEED, speed)?;
        let time = 1.0 / speed;
        self.set(field::MINE_LAYING_TIME, time)?;
        let time = if trap {
            self.at(Branch::TrapFromMine);
            time / count / self.out(field::TRAP_THROW_COUNT)?
        } else {
            time / count
        };
        self.set_data(field::SKILL_TIME_OVERRIDE, time)?;
        let (inc, more) = self.mods_with(&[name::MINE_DETONATION_AREA_OF_EFFECT])?;
        let base = self.data.mine_detonation_radius_base;
        let detonation = radius(base, area_mod(inc, more), None);
        self.set(field::MINE_DETONATION_RADIUS, detonation)?;
        self.set(field::MINE_DETONATION_RADIUS_METRE, detonation / 10.0)?;
        if self.has_type(Type::Aura) {
            self.at(Branch::MineAura);
            let area = self.out(field::AREA_OF_EFFECT_MOD)?;
            let aura = radius(self.data.mine_aura_radius_base, area, None);
            self.set(field::MINE_AURA_RADIUS, aura)?;
            self.set(field::MINE_AURA_RADIUS_METRE, aura / 10.0)?;
        }
        Ok(())
    }

    fn totem(&mut self) -> Step {
        self.at(Branch::Totem);
        let base = if self.skill_flag(field::SKILL_BALLISTA)? {
            self.at(Branch::Ballista);
            name::BALLISTA_PLACEMENT_TIME
        } else {
            name::TOTEM_PLACEMENT_TIME
        };
        let speed = 1.0 / self.sum(base)?;
        let speed = speed
            * self.mod_with(&[name::TOTEM_PLACEMENT_SPEED])?
            * self.out(field::ACTION_SPEED_MOD)?;
        self.set(field::TOTEM_PLACEMENT_SPEED, speed)?;
        self.set(field::TOTEM_PLACEMENT_TIME, 1.0 / speed)?;
        let cfg = Some(self.place.cfg);
        let names = [name::ACTIVE_TOTEM_LIMIT, name::ACTIVE_BALLISTA_LIMIT];
        let mut limit = self.calc.override_(self.place.mods, cfg, &names)?;
        if !limit.truthy() {
            let sum = self.sum_of(&names)?;
            limit = (sum * self.mod_with(&[name::ACTIVE_TOTEM_LIMIT])?).into();
        } else {
            self.at(Branch::TotemLimitFixed);
        }
        self.set(field::ACTIVE_TOTEM_LIMIT, limit)?;
        let count = [name::TOTEMS_SUMMONED];
        let count = self.calc.override_(self.place.env_db, None, &count)?;
        if count.truthy() {
            self.at(Branch::TotemsFixed);
        }
        self.set(field::TOTEMS_SUMMONED, count.or(limit))?;
        let life = self.mod_with(&[name::TOTEM_LIFE])?;
        self.set(field::TOTEM_LIFE_MOD, life)?;
        let level = self.skill_data(field::SKILL_TOTEM_LEVEL)?;
        let ally = self.per_level(&self.data.monster_ally_life_table, level)?;
        let base = (ally * number(self.skill.totem_life_mult)?).floor();
        self.set(field::TOTEM_LIFE, round(base * life))?;
        for (name, field) in [
            (name::TOTEM_ENERGY_SHIELD, field::TOTEM_ENERGY_SHIELD),
            (name::TOTEM_BLOCK_CHANCE, field::TOTEM_BLOCK_CHANCE),
            (name::TOTEM_ARMOUR, field::TOTEM_ARMOUR),
        ] {
            let value = self.sum(name)?;
            self.set(field, value)?;
        }
        Ok(())
    }
    /// An entry of a table by level. Everything but a level in it is nil in Lua.
    pub(super) fn per_level(&self, table: &[f64], level: Value) -> Step<f64> {
        let Value::Num(level) = level else {
            return Err(Refuse::NilArithmetic);
        };
        let at = level as usize;
        if at as f64 != level || at == 0 {
            return Err(Refuse::NilArithmetic);
        }
        number(table.get(at - 1).copied())
    }

    fn corpse(&mut self) -> Step {
        self.at(Branch::Corpse);
        let level = self.sum(name::CORPSE_LEVEL)?;
        self.set(field::CORPSE_LEVEL, level)?;
        let variety = self.skill_data(field::SKILL_CORPSE_MONSTER_VARIETY)?;
        if !matches!(variety, Value::Nil) {
            // No skill has one.
            return Err(Refuse::Unsupported("corpse of a monster variety"));
        }
        let life = self.per_level(&self.data.monster_life_table, level.into())?;
        let life = life * 1.0 * self.skill.map_level_life_mult.unwrap_or(1.0);
        self.set(field::BASE_CORPSE_LIFE, life)?;
        let inc = [name::CORPSE_LIFE];
        let inc = self
            .calc
            .sum(self.place.mods, INC, Some(self.place.cfg), &inc)?;
        let inc = 1.0 + inc / 100.0;
        self.set(field::CORPSE_LIFE_INC, inc)?;
        self.set(field::CORPSE_LIFE, life * inc)
    }

    fn durations(&mut self) -> Step {
        let cfg = Some(self.place.cfg);
        let data = self.data;
        let mut debuff = 1.0;
        if self.skill.mode_effective.0.truthy() {
            self.at(Branch::Effective);
            debuff = buff_expiration(&self.calc, data, self.place.enemy_db, cfg)?;
        }
        self.state.debuff_duration = debuff;
        let mine = mine_duration(&self.calc, self.place.data)?;
        let names = [name::DURATION, name::PRIMARY_DURATION, mine];
        let primary = max(self.mod_with(&names)?, 0.0);
        self.set(field::DURATION_MOD, primary)?;
        let base = self.data_or_zero(field::SKILL_DURATION)?
            + self.sum_of(&[name::DURATION, name::PRIMARY_DURATION])?;
        if base > 0.0 {
            let permanent = match self.place.minion_permanent {
                Some(name) => self.flag_with(name)?,
                None => false,
            };
            if permanent {
                self.at(Branch::PermanentMinion);
            } else {
                self.at(Branch::Duration);
                let mut duration = base * primary;
                if self.skill_data(field::SKILL_DEBUFF)?.truthy() {
                    self.at(Branch::DurationDebuff);
                    duration *= debuff;
                }
                self.set(field::DURATION, ticks(data, duration))?;
            }
        }
        for (own, name, is_debuff, to, branches) in [
            (
                field::SKILL_DURATION_SECONDARY,
                name::SECONDARY_DURATION,
                field::SKILL_DEBUFF_SECONDARY,
                field::DURATION_SECONDARY,
                [Branch::DurationSecondary, Branch::DurationSecondaryDebuff],
            ),
            (
                field::SKILL_DURATION_TERTIARY,
                name::TERTIARY_DURATION,
                field::SKILL_DEBUFF_TERTIARY,
                field::DURATION_TERTIARY,
                [Branch::DurationTertiary, Branch::DurationTertiaryDebuff],
            ),
        ] {
            let base = self.data_or_zero(own)? + self.sum_of(&[name::DURATION, name])?;
            if base > 0.0 {
                self.at(branches[0]);
                let factor = self.mod_with(&[name::DURATION, name, mine])?;
                let mut duration = base * max(factor, 0.0);
                if self.skill_data(is_debuff)?.truthy() {
                    self.at(branches[1]);
                    duration *= debuff;
                }
                self.set(to, ticks(data, duration))?;
            }
        }
        for (own, to, branch) in [
            (
                field::SKILL_AURA_DURATION,
                field::AURA_DURATION,
                Branch::DurationAura,
            ),
            (
                field::SKILL_RESERVE_DURATION,
                field::RESERVE_DURATION,
                Branch::DurationReserve,
            ),
        ] {
            let base = self.data_or_zero(own)?;
            if base > 0.0 {
                self.at(branch);
                let factor = max(self.mod_with(&[name::DURATION])?, 0.0);
                self.set(to, ticks(data, base * factor))?;
            }
        }
        let base = self.data_or_zero(field::SKILL_SOUL_PREVENTION_DURATION)?;
        if base > 0.0 {
            self.at(Branch::SoulPrevention);
            let applies = field::SKILL_SKILL_EFFECT_APPLIES_TO_SOUL_GAIN_PREVENTION;
            let applies = self.skill_data(applies)?.truthy();
            if applies {
                self.at(Branch::SoulPreventionEffect);
            }
            let effect = when(applies, name::DURATION);
            let names = [name::SOUL_GAIN_PREVENTION_DURATION, effect, mine];
            let duration = base * max(self.mod_with(&names)?, 0.0);
            let rate = data.server_tick_rate;
            let duration = max((duration * rate).ceil(), 1.0) / rate;
            self.set(field::SOUL_GAIN_PREVENTION_DURATION, duration)?;
        }
        let factor = max(self.mod_with(&[name::TOTEM_DURATION])?, 0.0);
        self.set(field::TOTEM_DURATION_MOD, factor)?;
        let base = self.sum(name::TOTEM_DURATION)?;
        self.set(field::TOTEM_DURATION, ticks(data, base * factor))
    }

    fn uptimes(&mut self) -> Step {
        // Vaal skills have no cooldown from souls here.
        if self.has_type(Type::Vaal) {
            self.at(Branch::Vaal);
            return Ok(());
        }
        let or_zero = |offence: &Self, field| -> Step<f64> {
            let value = offence.calc.out(offence.place.output, field)?;
            value.or(Value::ZERO).num()
        };
        let cooldown = or_zero(self, field::COOLDOWN)?;
        // reserveDuration is never set, only ReserveDuration is.
        for (kind, from) in DurationType::ALL.into_iter().zip([
            field::DURATION,
            field::DURATION_SECONDARY,
            field::DURATION_TERTIARY,
            field::AURA_DURATION,
            field::SKILL_RESERVE_DURATION,
        ]) {
            let duration = or_zero(self, from)?;
            if duration != 0.0 && cooldown != 0.0 {
                self.at(Branch::Uptime);
                let uptime = if self.flag_with(name::NO_COOLDOWN_RECOVERY_IN_DURATION)? {
                    self.at(Branch::UptimeStopped);
                    duration / (cooldown + duration)
                } else {
                    duration / cooldown
                };
                self.set(field::UPTIME[kind], min(uptime, 1.0) * 100.0)?;
            }
        }
        Ok(())
    }

    fn detonation(&mut self) -> Step {
        if !self.has_type(Type::DetonatesAfterTime) {
            return Ok(());
        }
        self.at(Branch::Detonates);
        let base = self.sum(name::DETONATION_TIME)?;
        let (inc, more) = self.mods_with(&[name::DETONATION_TIME])?;
        self.set(field::DETONATION_TIME, base * inc * more)?;
        let limited = field::SKILL_HIT_RATE_LIMITED_BY_DETONATION;
        if self.skill_data(limited)?.truthy() {
            self.at(Branch::DetonationLimit);
            let base = self.sum(name::ACTIVE_EARTHQUAKE_LIMIT)?;
            let limit = (base + self.sum(name::SKILL_LIMIT)?).floor();
            self.set(field::ACTIVE_EARTHQUAKE_LIMIT, limit)?;
        }
        Ok(())
    }

    fn corrupted_blood(&mut self) -> Step {
        let base = self.sum(name::CORRUPTED_BLOOD)?;
        if base <= 0.0 || base.is_nan() {
            return Ok(());
        }
        self.at(Branch::CorruptedBlood);
        let (inc, more) = self.mods_with(&[name::CORRUPTED_BLOOD])?;
        let blood = base * inc * more;
        self.set(field::CORRUPTED_BLOOD, blood)?;
        if self.flag_with(name::CORRUPTED_BLOOD_MULTIPLY_BY_MONSTER_POWER)? {
            self.at(Branch::CorruptedBloodPower);
            let cfg = Some(self.place.cfg);
            let names = [name::MONSTER_POWER];
            let fixed = self.calc.override_(self.place.mods, cfg, &names)?;
            let power = match fixed.truthy() {
                true => fixed.num()?,
                false => self.sum(name::MONSTER_POWER)?,
            };
            self.set(field::CORRUPTED_BLOOD, blood * power)?;
        }
        Ok(())
    }

    /// `activeSkill.skillData[x] or grantedEffectLevel[x] or 0`
    fn reserved(&self, field: Field, level: Option<f64>) -> Step<f64> {
        let level = level.map_or(Value::ZERO, Value::Num);
        self.skill_data(field)?.or(level).num()
    }

    fn costs(&mut self) -> Step {
        if self.flag_with(name::HAS_NO_COST)? {
            self.at(Branch::NoCost);
            return Ok(());
        }
        // Without a base cost, added costs do not apply either. A base cost of 0 is a cost.
        let has_costs = match self.state.ammo_cost {
            true => self.skill.ammo_costs,
            false => self.skill.own_costs,
        };
        if !has_costs.0.truthy() {
            self.at(Branch::NoBaseCost);
            return Ok(());
        }
        let cfg = Some(self.place.cfg);
        let mut costs = [Costs::default(); 17];
        costs[Cost::Mana.at()].raw = Some(0.0);
        let skill_cost = if self.state.ammo_cost {
            &self.skill.ammo_cost
        } else {
            &self.skill.cost
        };
        let mut mult = four_digits(self.more(name::SUPPORT_MANA_MULTIPLIER)?);
        let life_extra = self.sum(name::BASE_MANA_COST_AS_LIFE_COST)? / 100.0;
        let shield_extra = self.sum(name::MANA_COST_AS_ENERGY_SHIELD_COST)? / 100.0;
        let hybrid = self.sum(name::HYBRID_MANA_AND_LIFE_COST_LIFE)?;
        let hybrid = min(hybrid, 100.0) / 100.0;
        let ward_of_life = self.sum(name::WARD_COST_AS_PERCENT_OF_LIFE_COST)? / 100.0;
        let ward_of_mana = self.sum(name::WARD_COST_AS_PERCENT_OF_MANA_COST)? / 100.0;
        for resource in Cost::ALL {
            let at = resource.at();
            let kind = &KINDS[at];
            let fixed = [name::BASE_COST_OVERRIDE[resource]];
            let fixed = self.calc.override_(self.place.mods, cfg, &fixed)?;
            let own = if fixed.truthy() {
                self.at(Branch::CostFixed);
                Some(fixed.num()?)
            } else {
                skill_cost[at]
            };
            let base = own.map_or(0.0, |own| own / self.data.cost_divisor[at]);
            let mut base = round_to(base, 2);
            let no_mult = self.sum(name::COST_NO_MULT[resource])?;
            let mut correction = 0.0;
            let mut total = costs[at].total;
            if kind.upfront {
                base += self.sum(name::COST_BASE[resource])?;
                total = self.sum_of(&[name::COST_OF[resource], name::COST])?;
                if resource == Cost::Mana && self.has_type(Type::ReservationBecomesCost) {
                    self.at(Branch::CostFromReservation);
                    let level = self.skill;
                    let flat = field::SKILL_MANA_RESERVATION_FLAT;
                    base += self.reserved(flat, level.mana_reservation_flat)?;
                    let percent = field::SKILL_MANA_RESERVATION_PERCENT;
                    let percent = self.reserved(percent, level.mana_reservation_percent)?;
                    let mana = self.calc.out(self.place.output, field::MANA)?;
                    let mana = mana.or(Value::ZERO).num()?;
                    base += (mana * percent / 100.0).floor();
                    // The last result is rounded instead of cut.
                    correction = round(mana * percent / 100.0 * mult)
                        - (mana * percent / 100.0 * mult).floor();
                }
            }
            let own = &mut costs[at];
            own.total = total;
            own.base += base;
            own.no_mult += no_mult;
            let last = own.base * mult + own.no_mult + correction;
            own.last = last.floor();
            own.raw = own.raw.map(|_| last);
            let mana = mana_type(resource).at();
            match kind.of {
                Cost::Life => {
                    if self.flag_with(name::COST_LIFE_INSTEAD_OF_MANA)? {
                        self.at(Branch::CostLifeForMana);
                        self.take_cost(&mut costs, at, mana)?;
                    } else if life_extra > 0.0 || hybrid > 0.0 {
                        self.at(Branch::CostLifeExtra);
                        costs[at].base = costs[mana].base;
                        costs[at].last = round(
                            last + round(costs[mana].last * hybrid)
                                + (costs[at].base * mult).floor() * life_extra,
                        );
                        if kind.upfront && hybrid > 0.0 {
                            self.at(Branch::CostHybrid);
                            let flat = self.sum(name::COST_OF[Cost::ALL[mana]])?;
                            costs[at].total += round(max(0.0, flat) * hybrid);
                        }
                    }
                }
                Cost::Es => {
                    if self.flag_with(name::SPELL_COST_ES_INSTEAD_OF_MANA)?
                        && self.has_type(Type::Spell)
                    {
                        self.at(Branch::CostShieldForMana);
                        self.take_cost(&mut costs, at, mana)?;
                    } else if shield_extra > 0.0 {
                        self.at(Branch::CostShieldExtra);
                        costs[at].base = costs[mana].base;
                        costs[at].last = round(last + round(costs[mana].last * shield_extra));
                    }
                }
                Cost::Ward if resource == Cost::Ward => {
                    let mut ward = 0.0;
                    if ward_of_mana != 0.0 {
                        ward += round(costs[Cost::Mana.at()].last * ward_of_mana);
                    }
                    if ward_of_life != 0.0 {
                        ward += round(costs[Cost::Life.at()].last * ward_of_life);
                    }
                    if ward > 0.0 {
                        self.at(Branch::CostWard);
                        costs[at].base += ward;
                        costs[at].last += ward;
                    }
                }
                Cost::Rage if self.flag_with(name::COST_RAGE_INSTEAD_OF_SOULS)? => {
                    self.at(Branch::CostRageForSouls);
                    let soul = costs[Cost::Soul.at()];
                    costs[at].base = soul.base;
                    costs[at].no_mult += soul.no_mult;
                    costs[at].last = soul.base;
                    // Also for every resource after Rage
                    mult = 1.0;
                    let soul = &mut costs[Cost::Soul.at()];
                    (soul.base, soul.no_mult, soul.last) = (0.0, 0.0, 0.0);
                }
                _ => {}
            }
        }
        for (resource, shown) in Cost::ALL.into_iter().zip(CostOutput::ALL) {
            let (at, kind) = (resource.at(), &KINDS[resource.at()]);
            let own = costs[at];
            let has_cost = own.base > 0.0 || own.total > 0.0 || own.no_mult > 0.0 || own.last > 0.0;
            self.set(field::HAS_COST[shown], has_cost)?;
            let of_type = name::COST_OF[kind.of];
            let names = [name::COST_EFFICIENCY_OF[kind.of], name::COST_EFFICIENCY];
            let efficiency = self.mod_with(&names)?;
            let whole = kind.upfront && !kind.percent;
            let (mut cost, mut raw);
            // Only Soul has unaffectedByGenericCostMults.
            if resource != Cost::Soul {
                self.set(field::COST[shown], own.last)?;
                let more_type = self.more(of_type)?;
                let more = self.more(name::COST)?;
                let names = [of_type, name::COST];
                let inc = self.calc.sum(self.place.mods, INC, cfg, &names)?;
                raw = own.raw.map(|raw| {
                    let raw = (1.0 + inc / 100.0) * raw * more_type * more / efficiency;
                    max(0.0, max(0.0, raw) + own.total)
                });
                let cut = |factor: f64, up: bool, cost: f64| {
                    let cost = factor * cost;
                    max(0.0, if up { cost.ceil() } else { cost.floor() })
                };
                cost = cut(1.0 + inc / 100.0, inc < 0.0, own.last);
                cost = cut(more_type, more_type < 1.0, cost);
                cost = cut(more, more < 1.0, cost);
                cost = max(0.0, cost / efficiency);
                if whole {
                    cost = round(cost);
                }
                cost = max(0.0, cost + own.total);
                if kind.of == Cost::Mana && hybrid > 0.0 {
                    self.at(Branch::CostManaHybrid);
                    cost = max(0.0, ((1.0 - hybrid) * cost).floor());
                    raw = raw.map(|raw| max(0.0, (1.0 - hybrid) * raw));
                }
            } else {
                let more = self.more(of_type)?;
                let inc = self.calc.sum(self.place.mods, INC, cfg, &[of_type])?;
                cost = (own.base + own.no_mult).floor();
                cost = max(0.0, (1.0 + inc / 100.0) * cost);
                cost = max(0.0, more * cost);
                cost = max(0.0, cost / efficiency);
                if whole {
                    cost = round(cost);
                }
                cost = max(0.0, cost + own.total);
                raw = own.raw.map(|raw| {
                    let raw = (1.0 + inc / 100.0) * (raw + own.no_mult) * more / efficiency;
                    max(0.0, max(0.0, raw) + own.total)
                });
            }
            self.set(field::COST[shown], cost)?;
            let raw = raw.map_or(Value::Nil, Value::Num);
            self.set(field::COST_RAW[shown], raw)?;
        }
        Ok(())
    }
    /// Life or Energy Shield pays the whole Mana cost.
    fn take_cost(&self, costs: &mut [Costs; 17], at: usize, mana: usize) -> Step {
        let paid = costs[mana];
        let own = &mut costs[at];
        own.base += paid.base;
        own.no_mult += paid.no_mult;
        own.last += paid.last;
        if KINDS[at].upfront {
            let flat = self.sum(name::COST_OF[Cost::ALL[mana]])?;
            costs[at].total += max(0.0, flat);
            costs[mana].total -= flat;
        }
        let paid = &mut costs[mana];
        (paid.base, paid.raw, paid.last, paid.no_mult) = (0.0, Some(0.0), 0.0, 0.0);
        Ok(())
    }
}

/// An operand of arithmetic that may be nil
fn number(value: Option<f64>) -> Step<f64> {
    value.ok_or(Refuse::NilArithmetic)
}

const _: () = assert!(Cost::ALL.len() == KINDS.len() && CostOutput::ALL.len() == KINDS.len());
