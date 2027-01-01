//! calcs.defence up to the end of block, with the functions that it calls.
//! Every function names its Lua lines and keeps their statement order. The
//! breakdown is not ported: a native result never feeds one.
//!
//! Not ported: the names that the reservation of a Companion or Spectre writes
//! into srcInstance. Later code reads displayEffect.grantedEffect.name
//! (CalcActiveSkill.lua 283). The base pass in Lua writes them today, and a
//! native base pass will have to.
use super::cfg::CfgId;
use super::data::{ActiveSkill, Build, Static};
use super::names::{
    Block, CONVERTED, Damage, Field, Name, POOLS, RESIST_TYPES, Resource, Slot, condition, field,
    name, source,
};
use super::query::{Calc, Db, FrameId, From, Mod};
use super::tools::{BASE, INC, floor_to, max, min, mod_, round, round_to};
use super::{Refuse, Step};
use crate::store::{MORE, OVERRIDE, Value};
use std::cell::Cell;

macro_rules! branches {
    ($($branch:ident,)*) => {
        /// A branch that most builds do not take, or an operand that most builds
        /// leave neutral: 0, or 1 for a factor. native/audit/shadow_defence.py
        /// fails if no state that it compares with Lua reaches one of them.
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum Branch { $($branch,)* }
        impl Branch {
            pub(crate) const ALL: &'static [&'static str] = &[$(stringify!($branch),)*];
        }
    };
}

branches! {
    MinimumActionSpeed,
    MaximumActionSpeedReduction,
    UnaffectedBySlows,
    ActionSpeed,
    TemporalChains,
    TemporalChainsCap,
    WardOnItem,
    EnergyShieldOnItem,
    ArmourOnItem,
    EvasionOnItem,
    DoubleBodyArmourDefence,
    Unbreakable,
    UnbreakableIronReflexes,
    MaxResConversion,
    ResConversion,
    ResConversionInc,
    ResConversionMore,
    MeldingOfTheFlesh,
    MeldingWithoutMaximum,
    ResistOverride,
    ResistMaxOverride,
    TotemResistOverride,
    TotemResistMaxOverride,
    ResistFactor,
    ResistOverCap,
    ResistBelowFloor,
    ResistOverTime,
    TotemResist,
    TotemResistFactor,
    TotemResistOverCap,
    MaxResistCap,
    MaxBlockAppliesToMaxResist,
    LowLifePercentage,
    FullLifePercentage,
    PoolOverride,
    PoolExtra,
    PoolTotal,
    PoolConversion,
    PoolMinimum,
    ChaosInoculation,
    AncestralBond,
    Autoexertion,
    Companion,
    Spectre,
    ReservationInSkillData,
    ExtraSpirit,
    ManaCostGainAsReservation,
    LifeCostGainAsReservation,
    Blasphemy,
    BlasphemyInstances,
    EnduringLegacy,
    EnduringLegacyInstances,
    EnduringLegacyBanner,
    BloodMagicReserved,
    LifeReservePercentPerSpirit,
    ReservationForced,
    NoReservation,
    ReservedFlatLife,
    ReservedFlatMana,
    ReservedFlatSpirit,
    ReservedPercentLife,
    ReservedPercentMana,
    ReservedPercentSpirit,
    ReservationMultiplier,
    ReservedIncrease,
    ReservedMore,
    ReservationEfficiency,
    ReservationEfficiencyMore,
    Mines,
    MultipleReservation,
    MinionFreeSpiritCount,
    BloodSacrament,
    Uncancellable,
    ExtraReserved,
    EmptyPool,
    Overreserved,
    LowPercentage,
    LowLife,
    LowMana,
    LowSpirit,
    LifeOfChaosInoculation,
    BlockChanceMax,
    BlockChanceMaxOverride,
    BlockChanceCap,
    BlockChanceIncrease,
    BlockChanceMore,
    SpellBlockChanceMax,
    ShieldBlock,
    ReplaceShieldBlock,
    MaxBlockIfNotBlockedRecently,
    BlockChance,
    BlockChanceOverCap,
    ProjectileBlockChance,
    SpellBlockMaxIsBlockMax,
    MaxSpellBlockIfNotBlockedRecently,
    SpellBlockIsBlock,
    SpellBlockChance,
    SpellBlockChanceOverCap,
    ProjectileSpellBlockChance,
    CannotBlockAttacks,
    CannotBlockSpells,
    CannotBeBlocked,
    // primary.rs
    EnergyShieldByOvercappedCold,
    EnergyShieldByUncappedCold,
    ArmourByUncappedFire,
    ArmourByOvercappedFire,
    EvasionByUncappedCold,
    EvasionByUncappedLightning,
    EvasionByOvercappedCold,
    EvasionByOvercappedLightning,
    AilmentThresholdByUncappedChaos,
    UnluckyWorstOf,
    ReduceEnemyBlock,
    BlockNotEffective,
    BlockIsLucky,
    BlockIsUnlucky,
    BlockEffect,
    NoBlockEffect,
    ArmourToRecharge,
    ImprovedArmourToRecharge,
    ConvertedTags,
    MovementSpeedToRecharge,
    ManaRegenToRecharge,
    LifeRegenToManaRegen,
    CopiedTags,
    GearDoubleBodyArmour,
    GearWard,
    EnergyShieldToWard,
    ConvertArmourEnergyShieldToLife,
    GearUnbreakable,
    BodyArmourToWard,
    GearIronReflexes,
    CannotBeConverted,
    ConversionRateCap,
    ConversionOver100,
    DoubleBodyArmourWard,
    GlobalOverride,
    GainAs,
    DefenceConversion,
    SlotToSlot,
    SlotToGlobal,
    PoolToOther,
    DefenceTotal,
    EnergyShieldOverride,
    CannotHaveEnergyShield,
    NegativeArmour,
    ArmourDefense,
    NegativeEvasion,
    EvasionOfHitType,
    NegativeWard,
    ArmourRecoveryCap,
    EvasionRecoveryCap,
    CappingEnergyShield,
    BothRecoveryCaps,
    LowEnergyShield,
    AccuracyDistancePenalty,
    FarEnemy,
    CannotEvade,
    CannotBeEvaded,
    AlwaysEvade,
    EvadeChance,
    EnemyHitChance,
    EvadeChanceMax,
    EvadeChanceFactor,
    EvadeChanceCap,
    NegativeEvadeChance,
    SplitEvade,
    UnluckyEvade,
    DeflectionRating,
    EvasionAsDeflection,
    ArmourAsDeflection,
    DeflectionFactor,
    DeflectChance,
    DeflectIsLucky,
    DeflectEffect,
    SpellSuppression,
    SpellSuppressionOverride,
    SuppressionToDodge,
    SuppressionEffect,
    CannotBeSuppressed,
    SuppressionIsLucky,
    SuppressionIsUnlucky,
    SuppressionOverCap,
    SpellDodgeMaxOverride,
    ReduceEnemyDodge,
    AttackDodge,
    SpellDodge,
    CannotBeDodged,
    DodgeIsUnlucky,
    DodgeOverCap,
    EnemySpeed,
    DefaultEnemySpeed,
    EnemySpeedIncrease,
}

/// Which branches a calculation took, one bit each
#[derive(Default)]
pub(crate) struct Branches(pub(crate) [Cell<u64>; 6]);

impl Branches {
    /// Returns `taken`.
    #[inline]
    fn reach_if(&self, taken: bool, branch: Branch) -> bool {
        if taken {
            let reached = &self.0[branch as usize / 64];
            reached.set(reached.get() | 1 << (branch as usize % 64));
        }
        taken
    }
}

/// The branches fit the bits that record them.
const _: () = assert!(Branch::ALL.len() <= 6 * 64);

/// skillData of an active skill, as far as the reservation writes it. Three
/// values are for `POOLS`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SkillData {
    pub(crate) spirit_reservation_flat: Option<f64>,
    pub(crate) spirit_reservation_percent: Option<f64>,
    pub(crate) flat_forced: [Option<f64>; 3],
    pub(crate) percent_forced: [Option<f64>; 3],
    pub(crate) reserved_base: [Option<f64>; 3],
    pub(crate) reserved_percent: [Option<f64>; 3],
}

impl SkillData {
    /// At the start of calcs.defence
    pub(crate) fn new(skill: &ActiveSkill) -> SkillData {
        SkillData {
            spirit_reservation_flat: skill.reservation_flat[SPIRIT],
            spirit_reservation_percent: skill.reservation_percent[SPIRIT],
            flat_forced: skill.flat_forced,
            percent_forced: skill.percent_forced,
            reserved_base: skill.reserved_base,
            reserved_percent: skill.reserved_percent,
        }
    }
}

/// What the reservation writes besides outputs, conditions and modifiers. Three
/// values are for `POOLS`.
#[derive(Default)]
pub(crate) struct Reserved {
    /// `actor.reserved_LifeBase`
    pub(crate) base: [f64; 3],
    /// `actor.reserved_LifePercent`
    pub(crate) percent: [f64; 3],
    /// `actor.uncancellable_LifeReservation`
    pub(crate) uncancellable: [f64; 3],
    /// `actor.LifeEfficiency`
    pub(crate) efficiency: [Option<f64>; 3],
    pub(crate) skills: Vec<SkillData>,
}

impl Reserved {
    /// The state at the start of calcs.defence. The reservation itself starts
    /// the three sums.
    pub(crate) fn reset(&mut self, build: &Build) {
        self.efficiency = [None; 3];
        self.skills.clear();
        self.skills.extend(build.skills.iter().map(SkillData::new));
    }
}

/// The player in a snapshot
pub(crate) struct Actor {
    pub(crate) mod_db: Db,
    pub(crate) enemy_db: Db,
    pub(crate) output: FrameId,
    /// Position among the packed actors
    pub(crate) id: u32,
    /// skillModList of the active skills. Their cfgs have the same positions.
    pub(crate) skill_mod_lists: Box<[Db]>,
    /// `{ flags = ModFlag.Dot, keywordFlags = 0 }`
    pub(crate) dot_cfg: CfgId,
    /// `{ slotName = slot }` by `Slot`
    pub(crate) slot_cfgs: [CfgId; Slot::ALL.len()],
    /// `{ }`
    pub(crate) empty_cfg: CfgId,
}

const LIFE: usize = 0;
const MANA: usize = 1;
const SPIRIT: usize = 2;

fn is_elemental(damage: Damage) -> bool {
    matches!(damage, Damage::Fire | Damage::Cold | Damage::Lightning)
}
/// `isElemental[elem] and name`
fn elemental(damage: Damage, name: Name) -> Name {
    if is_elemental(damage) {
        name
    } else {
        Name::NIL
    }
}
/// `m_modf(x)`, the first result
fn modf(x: f64) -> f64 {
    x.trunc()
}

pub(crate) struct Defence<'a> {
    pub(crate) calc: Calc<'a>,
    pub(crate) data: &'a Static,
    pub(crate) build: &'a Build,
    pub(crate) actor: &'a Actor,
    pub(crate) reserved: &'a mut Reserved,
    pub(crate) branches: &'a Branches,
}

/// An actor without a cfg for its queries. calcs.perform needs less than [`Defence`].
pub(crate) struct Own<'c, 'a> {
    pub(crate) calc: &'c mut Calc<'a>,
    pub(crate) data: &'c Static,
    pub(crate) db: Db,
    pub(crate) output: FrameId,
    pub(crate) branches: &'c Branches,
}

impl Own<'_, '_> {
    fn reach_if(&self, taken: bool, branch: Branch) -> bool {
        self.branches.reach_if(taken, branch)
    }
    pub(crate) fn base(&self, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.db, BASE, None, names)
    }
    pub(crate) fn inc(&self, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.db, INC, None, names)
    }
    pub(crate) fn more(&self, names: &[Name]) -> Step<f64> {
        self.calc.more(self.db, None, names)
    }
    pub(crate) fn mod_(&self, names: &[Name]) -> Step<f64> {
        mod_(self.calc, self.db, None, names)
    }
    pub(crate) fn flag(&self, name: Name) -> Step<bool> {
        Ok(self.calc.flag(self.db, None, &[name])?.truthy())
    }
    pub(crate) fn fixed(&self, name: Name) -> Step<Value> {
        self.calc.override_(self.db, None, &[name])
    }
    fn override_(&self, name: Name, branch: Branch) -> Step<Option<f64>> {
        match self.fixed(name)? {
            Value::Nil => Ok(None),
            value => {
                self.reach_if(true, branch);
                value.num().map(Some)
            }
        }
    }
    pub(crate) fn out(&self, field: Field) -> Step<f64> {
        self.calc.num(self.output, field)
    }
    pub(crate) fn set(&mut self, field: Field, value: impl Into<Value>) -> Step {
        self.calc.set_out(self.output, field, value)
    }
    pub(crate) fn add(&mut self, new: Mod) -> Step {
        self.calc.new_mod(self.db, new).map(drop)
    }

    /// CalcDefence.lua 74-138, calcs.doActorLifeManaSpirit
    pub(crate) fn do_actor_life_mana_spirit(mut self) -> Step {
        let low = self.base(&[name::LOW_PERCENTAGE[Resource::Life]])?;
        let low = if self.reach_if(low > 0.0, Branch::LowLifePercentage) {
            low
        } else {
            self.data.low_pool_threshold
        };
        self.set(field::LOW_LIFE_PERCENTAGE, 100.0 * low)?;
        let full = self.base(&[name::FULL_LIFE_PERCENTAGE])?;
        let full = if self.reach_if(full > 0.0, Branch::FullLifePercentage) {
            full
        } else {
            1.0
        };
        self.set(field::FULL_LIFE_PERCENTAGE, 100.0 * full)?;

        let db = self.db;
        let inoculation = self.calc.flag(db, None, &[name::CHAOS_INOCULATION])?;
        self.set(field::CHAOS_INOCULATION, inoculation)?;

        for res in POOLS {
            let base = self.base(&[name::RESOURCE[res]])?;
            let extra = self.base(&[name::EXTRA[res]])?;
            let total = self.base(&[name::TOTAL[res]])?;
            let inc = self.inc(&[name::RESOURCE[res]])?;
            let more = self.more(&[name::RESOURCE[res]])?;
            let to = &name::CONVERT_TO[res];
            let conv = min(
                self.base(&[
                    to[Resource::EnergyShield],
                    to[Resource::Armour],
                    to[Resource::Evasion],
                ])?,
                100.0,
            );
            self.reach_if(extra != 0.0, Branch::PoolExtra);
            self.reach_if(total != 0.0, Branch::PoolTotal);
            self.reach_if(conv != 0.0, Branch::PoolConversion);
            let own = self.override_(name::RESOURCE[res], Branch::PoolOverride)?;
            self.set(field::HAS_OVERRIDE[res], own.is_some())?;
            let min_resource = if res == Resource::Spirit { 0.0 } else { 1.0 };
            // Chaos Inoculation keeps the Life that an override would replace.
            let own = match res == Resource::Life && inoculation.truthy() {
                true => None,
                false => own,
            };
            let value = match own {
                Some(own) => own,
                None => {
                    let kept = base * (1.0 - conv / 100.0) + extra;
                    let scaled = kept * (1.0 + inc / 100.0) * more + total;
                    self.reach_if(round(scaled) < min_resource, Branch::PoolMinimum);
                    max(round(scaled), min_resource)
                }
            };
            self.set(field::RESOURCE[res], value)?;
        }
        let life = self.out(field::LIFE)?;
        self.set(field::LIFE_BEFORE_CHAOS_INOCULATION, life)?;
        if self.reach_if(inoculation.truthy(), Branch::ChaosInoculation) {
            self.set(field::LIFE, 1.0)?;
            self.calc.set_condition(db, condition::FULL_LIFE, true)?;
        }
        let lowest = min(self.out(field::LIFE)?, self.out(field::MANA)?);
        self.set(field::LOWEST_OF_MAXIMUM_LIFE_AND_MAXIMUM_MANA, lowest)
    }
}

impl Defence<'_> {
    #[inline]
    pub(super) fn reach(&self, branch: Branch) {
        self.branches.reach_if(true, branch);
    }
    /// Returns `taken`.
    #[inline]
    pub(super) fn reach_if(&self, taken: bool, branch: Branch) -> bool {
        self.branches.reach_if(taken, branch)
    }

    // Queries on modDB without a cfg

    pub(super) fn base(&self, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.actor.mod_db, BASE, None, names)
    }
    pub(super) fn inc(&self, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.actor.mod_db, INC, None, names)
    }
    pub(super) fn more(&self, names: &[Name]) -> Step<f64> {
        self.calc.more(self.actor.mod_db, None, names)
    }
    pub(super) fn mod_(&self, names: &[Name]) -> Step<f64> {
        mod_(&self.calc, self.actor.mod_db, None, names)
    }
    pub(super) fn flag(&self, name: Name) -> Step<bool> {
        let set = self.calc.flag(self.actor.mod_db, None, &[name])?;
        Ok(set.truthy())
    }
    pub(super) fn flag_branch(&self, name: Name, branch: Branch) -> Step<bool> {
        Ok(self.reach_if(self.flag(name)?, branch))
    }
    pub(super) fn override_(&self, name: Name, branch: Branch) -> Step<Option<f64>> {
        match self.calc.override_(self.actor.mod_db, None, &[name])? {
            Value::Nil => Ok(None),
            value => {
                self.reach(branch);
                value.num().map(Some)
            }
        }
    }
    pub(super) fn max(&self, name: Name) -> Step<Option<f64>> {
        match self.calc.max(self.actor.mod_db, None, &[name])? {
            Value::Nil => Ok(None),
            value => value.num().map(Some),
        }
    }
    pub(super) fn out(&self, field: Field) -> Step<f64> {
        self.calc.num(self.actor.output, field)
    }
    pub(super) fn set(&mut self, field: Field, value: impl Into<Value>) -> Step {
        self.calc.set_out(self.actor.output, field, value)
    }

    /// CalcDefence.lua 46-61, calcs.damageReductions. The caller has written
    /// output.DamageReductionMax. Upstream has these lines in D-c, so
    /// sections.json names this function only when D-c is ported.
    pub(crate) fn damage_reductions(&mut self) -> Step {
        for damage in Damage::ALL {
            let cap = self.max(name::DAMAGE_REDUCTION_MAX_OF[damage])?;
            let cap = cap.unwrap_or(self.data.damage_reduction_cap);
            let type_cap = min(cap, self.out(field::DAMAGE_REDUCTION_MAX)?);
            self.set(field::DAMAGE_REDUCTION_MAX_OF[damage], type_cap)?;

            let names = [
                name::DAMAGE_REDUCTION[damage],
                elemental(damage, name::ELEMENTAL_DAMAGE_REDUCTION),
            ];
            let base = max(0.0, self.base(&names)?);
            let type_max = min(base, type_cap);
            let global_max = min(type_max, type_cap);
            self.set(field::BASE_DAMAGE_REDUCTION[damage], global_max)?;

            let when_hit = self.base(&[name::DAMAGE_REDUCTION_WHEN_HIT[damage]])?;
            let base_when_hit = global_max + when_hit;
            let type_max_when_hit = min(base_when_hit, type_cap);
            let global_max_when_hit = min(type_max_when_hit, type_cap);
            let field = field::BASE_DAMAGE_REDUCTION_WHEN_HIT[damage];
            self.set(field, global_max_when_hit)?;
        }
        Ok(())
    }

    /// CalcDefence.lua 67-130, calcs.resistances
    pub(crate) fn resistances(&mut self) -> Step {
        let cap = self.data.max_resist_cap;
        for elem in RESIST_TYPES {
            let resist = [name::RESIST[elem], elemental(elem, name::ELEMENTAL_RESIST)];
            let resist_max = [
                name::RESIST_MAX[elem],
                elemental(elem, name::ELEMENTAL_RESIST_MAX),
            ];
            let totem_resist = [
                name::TOTEM_RESIST[elem],
                elemental(elem, name::TOTEM_ELEMENTAL_RESIST),
            ];
            let totem_resist_max = [
                name::TOTEM_RESIST_MAX[elem],
                elemental(elem, name::TOTEM_ELEMENTAL_RESIST_MAX),
            ];
            let floor = self.data.resist_floor;
            let total = self.override_(name::RESIST[elem], Branch::ResistOverride)?;
            let totem_cap = name::TOTEM_RESIST_MAX[elem];
            let totem_max = match self.override_(totem_cap, Branch::TotemResistMaxOverride)? {
                Some(value) => value,
                None => min(cap, self.base(&totem_resist_max)?),
            };
            let totem_name = name::TOTEM_RESIST[elem];
            let totem_total = self.override_(totem_name, Branch::TotemResistOverride)?;
            let (total, dot_total) = match total {
                Some(total) => (total, None),
                None => {
                    let base = self.base(&resist)?;
                    let inc = max(self.mod_(&resist)?, 0.0);
                    self.reach_if(inc != 1.0, Branch::ResistFactor);
                    let (db, cfg) = (self.actor.mod_db, self.actor.dot_cfg);
                    let dot_base = self.calc.sum(db, BASE, Some(cfg), &resist)?;
                    (base * inc, Some(dot_base * inc))
                }
            };
            let totem_total = match totem_total {
                Some(total) => total,
                None => {
                    let base = self.base(&totem_resist)?;
                    self.reach_if(base != 0.0, Branch::TotemResist);
                    let inc = max(self.mod_(&totem_resist)?, 0.0);
                    self.reach_if(inc != 1.0, Branch::TotemResistFactor);
                    base * inc
                }
            };

            // Fractional resistances are truncated
            let total = modf(total);
            // A maximum below may read it
            self.set(field::RESIST_TOTAL[elem], total)?;
            let flag = name::MAX_BLOCK_CHANCE_MODS_APPLY_MAX_RESIST;
            let branch = Branch::ResistMaxOverride;
            let max_res = if self.flag_branch(flag, Branch::MaxBlockAppliesToMaxResist)? {
                let block_max = name::BLOCK_CHANCE_MAX;
                let bonus = match self.override_(block_max, Branch::BlockChanceMaxOverride)? {
                    Some(_) => 0.0,
                    None => self.base(&[block_max])?,
                };
                match self.override_(name::RESIST_MAX[elem], branch)? {
                    Some(value) => value,
                    None => min(cap, self.base(&resist_max)? + bonus),
                }
            } else {
                match self.override_(name::RESIST_MAX[elem], branch)? {
                    Some(value) => value,
                    None => min(cap, self.base(&resist_max)?),
                }
            };

            let dot_total = dot_total.map_or(total, modf);
            let totem_total = modf(totem_total);
            let floor = modf(floor);
            let max_res = modf(max_res);
            let totem_max = modf(totem_max);

            self.reach_if(max_res == cap, Branch::MaxResistCap);
            self.reach_if(total > max_res, Branch::ResistOverCap);
            self.reach_if(total < floor, Branch::ResistBelowFloor);
            self.reach_if(dot_total != total, Branch::ResistOverTime);
            self.reach_if(totem_total > totem_max, Branch::TotemResistOverCap);
            let last = max(min(total, max_res), floor);
            let dot_final = max(min(dot_total, max_res), floor);
            let totem_final = max(min(totem_total, totem_max), floor);

            self.set(field::RESIST[elem], last)?;
            self.set(field::RESIST_OVER_CAP[elem], max(0.0, total - max_res))?;
            self.set(field::RESIST_OVER_75[elem], max(0.0, last - 75.0))?;
            self.set(field::MISSING_RESIST[elem], max(0.0, max_res - last))?;
            self.set(field::RESIST_OVER_TIME[elem], dot_final)?;
            self.set(field::TOTEM_RESIST[elem], totem_final)?;
            self.set(field::TOTEM_RESIST_TOTAL[elem], totem_total)?;
            let over_cap = max(0.0, totem_total - totem_max);
            self.set(field::TOTEM_RESIST_OVER_CAP[elem], over_cap)?;
            let missing = max(0.0, totem_max - totem_final);
            self.set(field::MISSING_TOTEM_RESIST[elem], missing)?;
        }
        Ok(())
    }

    pub(crate) fn do_actor_life_mana_spirit(&mut self) -> Step {
        let own = Own {
            calc: &mut self.calc,
            data: self.data,
            db: self.actor.mod_db,
            output: self.actor.output,
            branches: self.branches,
        };
        own.do_actor_life_mana_spirit()
    }

    /// CalcDefence.lua 243-253, calcs.doActorNightguard
    pub(crate) fn do_actor_nightguard(&mut self) -> Step {
        let inc = self.inc(&[name::NIGHTGUARD])?;
        let base = self.base(&[name::NIGHTGUARD])?;
        let nightguard = base * (1.0 + inc / 100.0);
        self.set(field::NIGHTGUARD, nightguard)?;

        let reserved = min(self.base(&[name::RESERVED_NIGHTGUARD])?, nightguard);
        self.set(field::RESERVED_NIGHTGUARD, reserved)?;
        self.set(field::UNRESERVED_NIGHTGUARD, nightguard - reserved)
    }

    /// CalcDefence.lua 285-487, calcs.doActorLifeManaSpiritReservation.
    /// calcs.getActiveSkillCount (249-273) reads only the socket group, so the
    /// export calls it.
    pub(crate) fn do_actor_life_mana_spirit_reservation(&mut self) -> Step {
        let extra_life = self.base(&[name::EXTRA_RESERVED[Resource::Life]])?;
        self.reach_if(extra_life != 0.0, Branch::ExtraReserved);
        self.reserved.base = [0.0; 3];
        self.reserved.percent = [extra_life, 0.0, 0.0];
        for (at, pool) in POOLS.into_iter().enumerate() {
            let extra = self.base(&[name::EXTRA_RESERVED[pool]])?;
            self.reach_if(extra != 0.0, Branch::ExtraReserved);
            self.reserved.uncancellable[at] = extra;
        }
        for at in 0..self.build.skills.len() {
            self.reserve(at)?;
        }

        let db = self.actor.mod_db;
        for (at, pool) in POOLS.into_iter().enumerate() {
            let max_pool = self.out(field::RESOURCE[pool])?;
            let low = self.base(&[name::LOW_PERCENTAGE[pool]])?;
            let percent = self.reserved.percent[at];
            let reserved = self.reserved.base[at] + (max_pool * percent / 100.0).ceil();
            let uncancellable = self.reserved.uncancellable[at];
            self.reach_if(reserved > max_pool, Branch::Overreserved);
            self.set(field::RESERVED[pool], min(reserved, max_pool))?;
            self.set(field::UNRESERVED[pool], max_pool - reserved)?;
            let capped = min(uncancellable, 0.0);
            self.set(field::UNCANCELLABLE_RESERVATION[pool], capped)?;
            let cancellable = 100.0 - uncancellable;
            self.set(field::CANCELLABLE_RESERVATION[pool], cancellable)?;
            if max_pool > 0.0 {
                let percent = min(reserved / max_pool * 100.0, 100.0);
                self.set(field::RESERVED_PERCENT[pool], percent)?;
                let unreserved = (max_pool - reserved) / max_pool * 100.0;
                self.set(field::UNRESERVED_PERCENT[pool], unreserved)?;
                let threshold = if self.reach_if(low > 0.0, Branch::LowPercentage) {
                    low
                } else {
                    self.data.low_pool_threshold
                };
                // The only point of Life under Chaos Inoculation cannot be low.
                let inoculated = pool == Resource::Life
                    && self
                        .calc
                        .out(self.actor.output, field::CHAOS_INOCULATION)?
                        .truthy()
                    && max_pool == 1.0;
                if inoculated {
                    self.reach(Branch::LifeOfChaosInoculation);
                } else if (max_pool - reserved) / max_pool <= threshold {
                    self.reach([Branch::LowLife, Branch::LowMana, Branch::LowSpirit][at]);
                    self.calc.set_condition(db, condition::LOW[pool], true)?;
                }
            } else {
                self.reach(Branch::EmptyPool);
            }
            let auras = [name::GRANT_RESERVED_AS_AURA[pool]];
            if !self.calc.list(db, None, &auras)?.is_empty() {
                return Err(Refuse::Unsupported("reserved pool granted as an aura"));
            }
        }
        Ok(())
    }

    /// CalcDefence.lua 305-461, the reservation of one skill
    fn reserve(&mut self, at: usize) -> Step {
        let skill = &self.build.skills[at];
        let ancestral_bond = skill.summons_totem.0.truthy() && self.flag(name::ANCESTRAL_BOND)?;
        let reserves =
            skill.has_reservation.0.truthy() || skill.supported_by_autoexertion.0.truthy();
        let reserves = reserves && !skill.reservation_becomes_cost.0.truthy();
        if !skill.active_in_weapon_set.0.truthy() || !(reserves || ancestral_bond) {
            return Ok(());
        }
        self.reach_if(ancestral_bond, Branch::AncestralBond);
        self.reach_if(
            !skill.has_reservation.0.truthy() && reserves,
            Branch::Autoexertion,
        );
        let db = self.actor.skill_mod_lists[at];
        let cfgs = &self.calc.over.cfgs;
        let cfg = Some(
            cfgs.packed(at)
                .ok_or(Refuse::Unsupported("skill without a cfg"))?,
        );
        let flag =
            |this: &Self, name| -> Step<bool> { Ok(this.calc.flag(db, cfg, &[name])?.truthy()) };
        let base = |this: &Self, name| this.calc.sum(db, BASE, cfg, &[name]);

        let mult = floor_to(self.calc.more(db, cfg, &[name::RESERVATION_MULTIPLIER])?, 4);
        self.reach_if(mult != 1.0, Branch::ReservationMultiplier);
        let skill_name = skill.skill_name.as_deref();
        let skill_name = skill_name.ok_or(Refuse::Raises("attempt to index field 'skillName'"))?;
        // activeSkill.activeEffect.srcInstance.displayEffect and activeSkill.minion
        let minion = || {
            if !skill.src_instance.0.truthy() {
                return Err(Refuse::Raises("attempt to index field 'srcInstance'"));
            }
            Ok(skill.display_effect.0.truthy() && skill.minion.0.truthy())
        };
        if skill_name.starts_with(b"Companion:") && minion()? {
            self.reach(Branch::Companion);
            self.reserved.skills[at].spirit_reservation_percent = skill.companion_reservation;
        }
        if skill_name.starts_with(b"Spectre:") && minion()? {
            self.reach(Branch::Spectre);
            self.reserved.skills[at].spirit_reservation_flat = skill.spectre_reservation;
        }
        let own = self.reserved.skills[at];
        let own_flat = [
            skill.reservation_flat[LIFE],
            skill.reservation_flat[MANA],
            own.spirit_reservation_flat,
        ];
        let own_percent = [
            skill.reservation_percent[LIFE],
            skill.reservation_percent[MANA],
            own.spirit_reservation_percent,
        ];
        let in_skill_data = own_flat.iter().chain(&own_percent).any(Option::is_some);
        self.reach_if(in_skill_data, Branch::ReservationInSkillData);
        let flat = |pool: usize| own_flat[pool].or(skill.level_flat[pool]).unwrap_or(0.0);
        let percent = |pool: usize| {
            own_percent[pool]
                .or(skill.level_percent[pool])
                .unwrap_or(0.0)
        };
        // pool.Life, pool.Mana and pool.Spirit
        let mut base_flat = [0.0, flat(MANA), flat(SPIRIT)];
        let extra_spirit = base(self, name::EXTRA[Resource::Spirit])?;
        self.reach_if(extra_spirit != 0.0, Branch::ExtraSpirit);
        base_flat[SPIRIT] += extra_spirit;
        let has_cost = skill.has_cost.0.truthy();
        let [life_cost, mana_cost] = skill.cost.map(|cost| cost.unwrap_or(0.0));
        if flag(self, name::MANA_COST_GAIN_AS_RESERVATION)? && has_cost {
            self.reach(Branch::ManaCostGainAsReservation);
            base_flat[SPIRIT] = base(self, name::MANA_COST_BASE)? + mana_cost;
        }
        let mut base_percent = [0.0, percent(MANA), percent(SPIRIT)];
        base_flat[LIFE] = flat(LIFE);
        if flag(self, name::LIFE_COST_GAIN_AS_RESERVATION)? && has_cost {
            self.reach(Branch::LifeCostGainAsReservation);
            base_flat[LIFE] = base(self, name::LIFE_COST_BASE)? + life_cost;
        }
        base_percent[LIFE] = percent(LIFE);
        if skill.is_blasphemy.0.truthy() {
            if !skill.src_instance.0.truthy() {
                return Err(Refuse::Raises("attempt to index field 'srcInstance'"));
            }
            if let Some(instances) = skill.supporting {
                self.reach(Branch::Blasphemy);
                self.reach_if(instances != 1.0, Branch::BlasphemyInstances);
                for (flat, own) in base_flat.iter_mut().zip(skill.blasphemy_flat) {
                    *flat += own.unwrap_or(0.0) * instances;
                }
            }
        }
        // Enduring Legacy takes over the reservation of the Banners it supports.
        if let Some(supports) = &skill.enduring_legacy {
            self.reach(Branch::EnduringLegacy);
            let instances = skill.supporting.unwrap_or(0.0);
            self.reach_if(instances != 1.0, Branch::EnduringLegacyInstances);
            for (flat, own) in base_flat.iter_mut().zip(skill.enduring_legacy_flat) {
                *flat += own.unwrap_or(0.0) * instances;
            }
            for (other, _) in supports.iter().enumerate().filter(|(_, is)| **is == b'1') {
                self.reach(Branch::EnduringLegacyBanner);
                let data = &mut self.reserved.skills[other];
                data.spirit_reservation_flat = Some(0.0);
                data.spirit_reservation_percent = Some(0.0);
            }
        }
        if flag(self, name::BLOOD_MAGIC_RESERVED)? {
            self.reach(Branch::BloodMagicReserved);
            let data = &mut self.reserved.skills[at];
            base_flat[LIFE] += base_flat[MANA];
            base_flat[MANA] = 0.0;
            data.flat_forced[LIFE] = data.flat_forced[MANA].take();
            base_percent[LIFE] += base_percent[MANA];
            base_percent[MANA] = 0.0;
            data.percent_forced[LIFE] = data.percent_forced[MANA].take();
        }
        let per_spirit = base(self, name::LIFE_RESERVE_PERCENT_PER_SPIRIT)?;
        if self.reach_if(per_spirit > 0.0, Branch::LifeReservePercentPerSpirit) {
            base_percent[LIFE] += base_flat[SPIRIT] * per_spirit;
            base_flat[SPIRIT] = 0.0;
            base_percent[LIFE] += base_percent[SPIRIT] * per_spirit;
            base_percent[SPIRIT] = 0.0;
        }

        // Lua visits the three pools in the order of a hash table. That shows
        // only if a query reads the Mana that this skill reserves.
        let reads = self.calc.reads;
        let read_before = reads.is_some_and(|reads| reads.mana_reserved.replace(false));
        for (i, pool) in POOLS.into_iter().enumerate() {
            let reserved_names = [name::RESERVED_OF[pool], name::RESERVED];
            let efficiency_names = [
                name::RESERVATION_EFFICIENCY_OF[pool],
                name::RESERVATION_EFFICIENCY,
            ];
            let more = self.calc.more(db, cfg, &reserved_names)?;
            let inc = self.calc.sum(db, INC, cfg, &reserved_names)?;
            let efficiency = max(self.calc.sum(db, INC, cfg, &efficiency_names)?, -100.0);
            let efficiency_more = self.calc.more(db, cfg, &efficiency_names)?;
            self.reserved.efficiency[i] = Some(efficiency);
            if base_flat[i] != 0.0 || base_percent[i] != 0.0 {
                self.reach_if(more != 1.0, Branch::ReservedMore);
                self.reach_if(inc != 0.0, Branch::ReservedIncrease);
                self.reach_if(efficiency != 0.0, Branch::ReservationEfficiency);
                self.reach_if(efficiency_more != 1.0, Branch::ReservationEfficiencyMore);
            }
            let reserve = |value: f64| {
                value * (100.0 + inc) / 100.0 * more / (1.0 + efficiency / 100.0) / efficiency_more
            };
            let possible = more > 0.0 && inc > -100.0;
            let mut amounts = [0.0; 2];
            let forced = self.reserved.skills[at];
            let kinds = [
                (forced.flat_forced[i], base_flat[i] * mult, 0),
                (forced.percent_forced[i], base_percent[i] * mult, 2),
            ];
            for (amount, (forced, value, decimals)) in amounts.iter_mut().zip(kinds) {
                if let Some(forced) = forced {
                    self.reach(Branch::ReservationForced);
                    *amount = forced;
                } else if value != 0.0 {
                    if possible {
                        *amount = max(round_to(reserve(value), decimals), 0.0);
                    } else {
                        self.reach(Branch::NoReservation);
                    }
                }
            }
            let [mut reserved_flat, mut reserved_percent] = amounts;
            if let Some(mines) = skill.active_mine_count {
                self.reach(Branch::Mines);
                reserved_flat *= mines;
                reserved_percent *= mines;
            }
            if skill.multiple_reservation.0.truthy() || ancestral_bond {
                self.reach_if(!ancestral_bond, Branch::MultipleReservation);
                let free = base(self, name::MINION_FREE_SPIRIT_COUNT)?;
                self.reach_if(free != 0.0, Branch::MinionFreeSpiritCount);
                reserved_flat *= max(skill.active_skill_count - free, 0.0);
            }
            // Blood Sacrament reserves more per stage
            if skill_name == b"Blood Sacrament"
                && let Some(stages) = skill.active_stage_count
            {
                self.reach(Branch::BloodSacrament);
                reserved_flat *= stages + 1.0;
                reserved_percent *= stages + 1.0;
            }
            if reserved_flat != 0.0 {
                self.reach(
                    [
                        Branch::ReservedFlatLife,
                        Branch::ReservedFlatMana,
                        Branch::ReservedFlatSpirit,
                    ][i],
                );
                self.set_reserved_base(at, i, reserved_flat)?;
                self.reserved.base[i] += reserved_flat;
            }
            if reserved_percent != 0.0 {
                self.reach(
                    [
                        Branch::ReservedPercentLife,
                        Branch::ReservedPercentMana,
                        Branch::ReservedPercentSpirit,
                    ][i],
                );
                self.reserved.skills[at].reserved_percent[i] = Some(reserved_percent);
                let pool = self.out(field::RESOURCE[pool])?;
                let amount = (pool * reserved_percent / 100.0).ceil();
                self.set_reserved_base(at, i, reserved_flat + amount)?;
                self.reserved.percent[i] += reserved_percent;
            }
            if flag(self, name::HAS_UNCANCELLABLE_RESERVATION)? {
                self.reach(Branch::Uncancellable);
                self.reserved.uncancellable[i] += reserved_percent;
            }
        }
        if reads.is_none_or(|reads| reads.mana_reserved.replace(read_before)) {
            return Err(Refuse::Unsupported(
                "reservation depends on the order of pools",
            ));
        }
        Ok(())
    }
    /// `activeSkill.skillData[name.."ReservedBase"] = value`
    fn set_reserved_base(&mut self, at: usize, pool: usize, value: f64) -> Step {
        self.reserved.skills[at].reserved_base[pool] = Some(value);
        if pool == MANA {
            self.calc
                .set_mana_reserved(self.actor.id, at as u32, value)?;
        }
        Ok(())
    }

    /// CalcPerform.lua 1264-1286, calcs.actionSpeedMod
    pub(super) fn action_speed_mod(&self, db: Db) -> Step<f64> {
        let max_of = |name, branch| {
            let value = self.calc.max(db, None, &[name])?;
            match value {
                Value::Nil => Ok(None),
                value => {
                    self.reach(branch);
                    value.num().map(Some)
                }
            }
        };
        let minimum = max_of(name::MINIMUM_ACTION_SPEED, Branch::MinimumActionSpeed)?;
        let minimum = minimum.unwrap_or(0.0);
        let name = name::MAXIMUM_ACTION_SPEED_REDUCTION;
        let reduction = max_of(name, Branch::MaximumActionSpeedReduction)?;
        let speed = name::ACTION_SPEED;
        let chains = name::TEMPORAL_CHAINS_ACTION_SPEED;
        let unaffected = self.calc.flag(db, None, &[name::UNAFFECTED_BY_SLOWS])?;
        let (speed_sum, chains_sum) =
            if self.reach_if(unaffected.truthy(), Branch::UnaffectedBySlows) {
                (
                    self.calc.sum_positive(db, INC, None, speed)?,
                    self.calc.sum_positive(db, INC, None, chains)?,
                )
            } else {
                (
                    self.calc.sum(db, INC, None, &[speed])?,
                    self.calc.sum(db, INC, None, &[chains])?,
                )
            };
        let cap = self.data.temporal_chains_effect_cap;
        self.reach_if(speed_sum != 0.0, Branch::ActionSpeed);
        self.reach_if(chains_sum != 0.0, Branch::TemporalChains);
        self.reach_if(chains_sum < -cap, Branch::TemporalChainsCap);
        let action_speed = 1.0 + (max(-cap, chains_sum) + speed_sum) / 100.0;
        let action_speed = max(minimum / 100.0, action_speed);
        Ok(match reduction {
            Some(reduction) => min((100.0 - reduction) / 100.0, action_speed),
            None => action_speed,
        })
    }

    /// CalcDefence.lua 1026-1255, calcs.defence up to the end of block
    pub(crate) fn until_block(&mut self) -> Step {
        // Action Speed
        let action_speed = self.action_speed_mod(self.actor.mod_db)?;
        self.set(field::ACTION_SPEED_MOD, action_speed)?;
        self.armour_items()?;
        self.set(field::RESIST[Damage::Physical], 0.0)?;
        self.max_resistance_conversion()?;
        self.resistance_conversion()?;
        self.melding_of_the_flesh()?;
        self.resistances()?;
        self.do_actor_life_mana_spirit()?;
        self.do_actor_life_mana_spirit_reservation()?;
        self.block()
    }

    /// CalcDefence.lua 1040-1093, armour defence types for conditionals
    fn armour_items(&mut self) -> Step {
        for (slot, item) in Slot::ALL.into_iter().zip(&self.build.armour) {
            if !item.armour_data.0.truthy() {
                continue;
            }
            let of = |resource: Resource| {
                let at = CONVERTED.iter().position(|&other| other == resource);
                at.map_or(0.0, |at| item.base[at])
            };
            let mut lowest = [0.0; 2];
            for resource in [
                Resource::Ward,
                Resource::EnergyShield,
                Resource::Armour,
                Resource::Evasion,
            ] {
                let (all, on, branch) = match resource {
                    Resource::Ward => (
                        field::WARD_ON_ALL_ARMOUR_ITEMS,
                        field::WARD_ON[slot],
                        Branch::WardOnItem,
                    ),
                    Resource::EnergyShield => (
                        field::ENERGY_SHIELD_ON_ALL_ARMOUR_ITEMS,
                        field::ENERGY_SHIELD_ON[slot],
                        Branch::EnergyShieldOnItem,
                    ),
                    Resource::Armour => (
                        field::ARMOUR_ON_ALL_ARMOUR_ITEMS,
                        field::ARMOUR_ON[slot],
                        Branch::ArmourOnItem,
                    ),
                    _ => (
                        field::EVASION_ON_ALL_ARMOUR_ITEMS,
                        field::EVASION_ON[slot],
                        Branch::EvasionOnItem,
                    ),
                };
                let mut base = of(resource);
                if self.reach_if(base > 0.0, branch) {
                    let sum = self.calc.out(self.actor.output, all)?.or(Value::ZERO);
                    self.set(all, sum.num()? + base)?;
                    if slot == Slot::BodyArmour {
                        let double = name::DOUBLE_BODY_ARMOUR_DEFENCE;
                        if self.flag_branch(double, Branch::DoubleBodyArmourDefence)? {
                            base *= 2.0;
                        }
                        if resource == Resource::Armour
                            && self.flag_branch(name::UNBREAKABLE, Branch::Unbreakable)?
                        {
                            base *= 2.0;
                        }
                        if resource == Resource::Evasion
                            && self.flag(name::UNBREAKABLE)?
                            && self
                                .flag_branch(name::IRON_REFLEXES, Branch::UnbreakableIronReflexes)?
                        {
                            base *= 2.0;
                        }
                    }
                    self.set(on, base)?;
                }
                match resource {
                    Resource::Armour => lowest[0] = base,
                    Resource::Evasion => lowest[1] = base,
                    _ => {}
                }
            }
            let field = field::LOWEST_OF_ARMOUR_AND_EVASION_ON[slot];
            self.set(field, min(lowest[0], lowest[1]))?;
        }
        Ok(())
    }

    /// The sum of the BASE values of a name without the source "Base"
    fn converted_base(&self, name: Name) -> Step<f64> {
        let mut sum = 0.0;
        for (value, row) in self
            .calc
            .tabulate(self.actor.mod_db, Some(BASE), None, &[name])?
        {
            let source = self.calc.row(row).source.as_ref();
            let base = source.is_some_and(|source| {
                let text = self.calc.view().text(source.full);
                *text.bytes == *b"Base"
            });
            if !base {
                sum += value.num()?;
            }
        }
        Ok(sum)
    }

    /// CalcDefence.lua 1099-1118
    fn max_resistance_conversion(&mut self) -> Step {
        for from in RESIST_TYPES {
            let mut max_res = None;
            for to in RESIST_TYPES {
                let rate = self.base(&[name::MAX_RES_CONVERT_TO[from][to]])? / 100.0;
                if self.reach_if(rate != 0.0, Branch::MaxResConversion) {
                    let max_res = match max_res {
                        Some(max_res) => max_res,
                        None => *max_res.insert(self.converted_base(name::RESIST_MAX[from])?),
                    };
                    if max_res != 0.0 {
                        let source = From::Text(source::MAX_RESISTANCE_CONVERSION[from][to]);
                        let new = Mod::new(name::RESIST_MAX[to], BASE, max_res * rate, source);
                        self.calc.new_mod(self.actor.mod_db, new)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// CalcDefence.lua 1120-1144
    fn resistance_conversion(&mut self) -> Step {
        let db = self.actor.mod_db;
        for from in RESIST_TYPES {
            let mut res = None;
            for to in RESIST_TYPES {
                let rate = self.base(&[name::RES_CONVERT_TO[from][to]])? / 100.0;
                if self.reach_if(rate != 0.0, Branch::ResConversion) {
                    let res = match res {
                        Some(res) => res,
                        None => *res.insert(self.converted_base(name::RESIST[from])?),
                    };
                    if res != 0.0 {
                        let source = From::Text(source::RESISTANCE_CONVERSION[from][to]);
                        let new = Mod::new(name::RESIST[to], BASE, res * rate, source);
                        self.calc.new_mod(db, new)?;
                    }
                    for (kind, branch) in [
                        (INC, Branch::ResConversionInc),
                        (MORE, Branch::ResConversionMore),
                    ] {
                        let names = [name::RESIST[from]];
                        for (value, row) in self.calc.tabulate(db, Some(kind), None, &names)? {
                            self.reach(branch);
                            let value = value.num()? * rate;
                            let new = Mod::new(name::RESIST[to], kind, value, From::Row(row));
                            self.calc.new_mod(db, new)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// CalcDefence.lua 1146-1162
    fn melding_of_the_flesh(&mut self) -> Step {
        let flag = name::ELEMENTAL_RESIST_MAX_IS_HIGHEST_RESIST_MAX;
        if !self.flag_branch(flag, Branch::MeldingOfTheFlesh)? {
            return Ok(());
        }
        let mut highest = 0.0;
        let mut highest_type = None;
        for elem in RESIST_TYPES {
            let own = self.override_(name::RESIST_MAX[elem], Branch::ResistMaxOverride)?;
            let resist_max = match own {
                Some(value) => value,
                None => min(
                    self.data.max_resist_cap,
                    self.base(&[
                        name::RESIST_MAX[elem],
                        elemental(elem, name::ELEMENTAL_RESIST_MAX),
                    ])?,
                ),
            };
            if resist_max > highest && is_elemental(elem) {
                highest = resist_max;
                highest_type = Some(elem);
            }
        }
        // Without a maximum above 0, highestResistMaxType stays "".
        self.reach_if(highest_type.is_none(), Branch::MeldingWithoutMaximum);
        let source = From::Text(match highest_type {
            Some(elem) => source::MELDING_OF_THE_FLESH[elem],
            None => source::MELDING_WITHOUT_MAXIMUM,
        });
        for elem in RESIST_TYPES.into_iter().filter(|&elem| is_elemental(elem)) {
            let new = Mod::new(name::RESIST_MAX[elem], OVERRIDE, highest, source);
            self.calc.new_mod(self.actor.mod_db, new)?;
        }
        Ok(())
    }

    /// CalcDefence.lua 1180-1255
    fn block(&mut self) -> Step {
        let cap = self.data.block_chance_cap;
        let flag = name::MAX_BLOCK_CHANCE_MODS_APPLY_MAX_RESIST;
        let block_max = name::BLOCK_CHANCE_MAX;
        let branch = Branch::BlockChanceMaxOverride;
        let chance_max = if self.flag_branch(flag, Branch::MaxBlockAppliesToMaxResist)? {
            match self.override_(block_max, branch)? {
                Some(value) => value,
                None => self.base(&[name::BASE_BLOCK_CHANCE_MAX])?,
            }
        } else {
            let value = match self.override_(block_max, branch)? {
                Some(value) => value,
                None => {
                    let bonus = self.base(&[block_max])?;
                    self.reach_if(bonus != 0.0, Branch::BlockChanceMax);
                    self.base(&[name::BASE_BLOCK_CHANCE_MAX])? + bonus
                }
            };
            self.reach_if(value > cap, Branch::BlockChanceCap);
            min(value, cap)
        };
        self.set(field::BLOCK_CHANCE_MAX, chance_max)?;
        if self.flag(name::MAXIMUM_BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARENT)?
            || self.flag(name::MAXIMUM_BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARTY_MEMBER)?
        {
            return Err(Refuse::Unsupported("maximum block of another actor"));
        }
        self.set(field::BLOCK_CHANCE_OVER_CAP, 0.0)?;
        self.set(field::SPELL_BLOCK_CHANCE_OVER_CAP, 0.0)?;
        let [.., weapon2, weapon3] = &self.build.armour;
        let mut base_block = 0.0;
        for item in [weapon2, weapon3] {
            if item.armour_data.0.truthy() {
                base_block += item.block_chance;
            }
        }
        self.reach_if(base_block != 0.0, Branch::ShieldBlock);
        self.set(field::SHIELD_BLOCK_CHANCE, base_block)?;
        let replaced = self.override_(name::REPLACE_SHIELD_BLOCK, Branch::ReplaceShieldBlock)?;
        let base_block = replaced.unwrap_or(base_block);
        let recently = name::MAX_BLOCK_IF_NOT_BLOCKED_RECENTLY;
        if self.flag(name::BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARENT)?
            || self.flag(name::BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARTY_MEMBER)?
        {
            return Err(Refuse::Unsupported("block chance of another actor"));
        } else if self.flag_branch(recently, Branch::MaxBlockIfNotBlockedRecently)? {
            self.set(field::BLOCK_CHANCE, chance_max)?;
        } else {
            let inc = self.inc(&[name::BLOCK_CHANCE])?;
            let more = self.more(&[name::BLOCK_CHANCE])?;
            let base = base_block + self.base(&[name::BLOCK_CHANCE])?;
            if base != 0.0 {
                self.reach_if(inc != 0.0, Branch::BlockChanceIncrease);
                self.reach_if(more != 1.0, Branch::BlockChanceMore);
            }
            let total = round(base * (1.0 + inc / 100.0) * more);
            self.reach_if(total != 0.0, Branch::BlockChance);
            self.set(field::BLOCK_CHANCE, min(total, chance_max))?;
            let over_cap = max(0.0, total - chance_max);
            self.reach_if(over_cap != 0.0, Branch::BlockChanceOverCap);
            self.set(field::BLOCK_CHANCE_OVER_CAP, over_cap)?;
        }
        let projectile = self.base(&[name::PROJECTILE_BLOCK_CHANCE])?;
        self.reach_if(projectile != 0.0, Branch::ProjectileBlockChance);
        let projectile = projectile * self.mod_(&[name::BLOCK_CHANCE])?;
        let projectile = min(self.out(field::BLOCK_CHANCE)? + projectile, chance_max);
        self.set(field::PROJECTILE_BLOCK_CHANCE, projectile)?;

        let flag = name::SPELL_BLOCK_CHANCE_MAX_IS_BLOCK_CHANCE_MAX;
        let spell_max = if self.flag_branch(flag, Branch::SpellBlockMaxIsBlockMax)? {
            chance_max
        } else {
            let value = match self.override_(block_max, branch)? {
                Some(value) => value,
                None => {
                    let bonus = self.base(&[name::SPELL_BLOCK_CHANCE_MAX])?;
                    self.reach_if(bonus != 0.0, Branch::SpellBlockChanceMax);
                    self.base(&[name::BASE_SPELL_BLOCK_CHANCE_MAX])?
                        + bonus
                        + self.base(&[block_max])?
                }
            };
            self.reach_if(value > cap, Branch::BlockChanceCap);
            min(value, cap)
        };
        self.set(field::SPELL_BLOCK_CHANCE_MAX, spell_max)?;
        let recently = name::MAX_SPELL_BLOCK_IF_NOT_BLOCKED_RECENTLY;
        let same = name::SPELL_BLOCK_CHANCE_IS_BLOCK_CHANCE;
        if self.flag_branch(recently, Branch::MaxSpellBlockIfNotBlockedRecently)? {
            self.set(field::SPELL_BLOCK_CHANCE, spell_max)?;
            self.set(field::SPELL_PROJECTILE_BLOCK_CHANCE, spell_max)?;
        } else if self.flag_branch(same, Branch::SpellBlockIsBlock)? {
            let chance = self.out(field::BLOCK_CHANCE)?;
            self.set(field::SPELL_BLOCK_CHANCE, chance)?;
            self.set(field::SPELL_PROJECTILE_BLOCK_CHANCE, projectile)?;
            let over_cap = self.out(field::BLOCK_CHANCE_OVER_CAP)?;
            self.set(field::SPELL_BLOCK_CHANCE_OVER_CAP, over_cap)?;
        } else {
            let inc = self.inc(&[name::BLOCK_CHANCE])?;
            let more = self.more(&[name::BLOCK_CHANCE])?;
            let spell = self.base(&[name::SPELL_BLOCK_CHANCE])?;
            self.reach_if(spell != 0.0, Branch::SpellBlockChance);
            let chance = self.out(field::BLOCK_CHANCE)?;
            let total = round(chance + spell * (1.0 + inc / 100.0) * more);
            let spell_chance = min(total, spell_max);
            self.set(field::SPELL_BLOCK_CHANCE, spell_chance)?;
            let over_cap = max(0.0, total - spell_max);
            self.reach_if(over_cap != 0.0, Branch::SpellBlockChanceOverCap);
            self.set(field::SPELL_BLOCK_CHANCE_OVER_CAP, over_cap)?;
            let bonus = self.base(&[name::PROJECTILE_SPELL_BLOCK_CHANCE])?;
            self.reach_if(bonus != 0.0, Branch::ProjectileSpellBlockChance);
            let bonus = bonus * self.mod_(&[name::SPELL_BLOCK_CHANCE])?;
            let value = min(spell_chance + bonus, spell_max);
            let value = max(max(value, projectile), 0.0);
            self.set(field::SPELL_PROJECTILE_BLOCK_CHANCE, value)?;
        }
        for (cannot, branch, blocks) in [
            (
                name::CANNOT_BLOCK_ATTACKS,
                Branch::CannotBlockAttacks,
                [Block::Attack, Block::Projectile],
            ),
            (
                name::CANNOT_BLOCK_SPELLS,
                Branch::CannotBlockSpells,
                [Block::Spell, Block::SpellProjectile],
            ),
        ] {
            if self.flag_branch(cannot, branch)? || self.cannot_be_blocked()? {
                for block in blocks {
                    self.set(field::BLOCK[block], 0.0)?;
                }
            }
        }
        Ok(())
    }
    /// `enemyDB:Flag(nil, "CannotBeBlocked")`
    fn cannot_be_blocked(&self) -> Step<bool> {
        let names = [name::CANNOT_BE_BLOCKED];
        let set = self.calc.flag(self.actor.enemy_db, None, &names)?;
        Ok(self.reach_if(set.truthy(), Branch::CannotBeBlocked))
    }
}

/// CalcDefence.lua 133-139, calcs.hitChance
pub(crate) fn hit_chance(evasion: f64, accuracy: f64, uncapped: bool) -> f64 {
    if accuracy < 0.0 {
        return 5.0;
    }
    let raw = (accuracy * 1.25) / (accuracy + evasion * 0.3) * 100.0;
    if uncapped {
        max(round(raw), 5.0)
    } else {
        max(min(round(raw), 100.0), 5.0)
    }
}

/// CalcDefence.lua 141-147, calcs.monsterHitChance
pub(crate) fn monster_hit_chance(evasion: f64, accuracy: f64) -> f64 {
    if accuracy < 0.0 {
        return 5.0;
    }
    let raw = (1.0 - (0.95 * evasion) / (evasion + 4.0 * accuracy)) * 100.0;
    max(min(round(raw), 100.0), 5.0)
}

/// CalcDefence.lua 149-155, calcs.deflectChance
pub(crate) fn deflect_chance(data: &Static, deflection: f64, accuracy: f64) -> f64 {
    if deflection < 1.0 {
        return 0.0;
    }
    let not_deflected = accuracy / (accuracy + deflection * 0.12) * 150.0 - 50.0;
    max(
        min(100.0 - round(not_deflected), data.deflection_chance_cap),
        0.0,
    )
}

/// CalcDefence.lua 157-165, calcs.armourReductionF
pub(crate) fn armour_reduction_f(data: &Static, armour: f64, raw: f64) -> f64 {
    let ratio = data.armour_ratio;
    if armour == 0.0 && raw == 0.0 {
        return 0.0;
    } else if armour < 0.0 {
        let armour = -armour;
        return -(armour / (armour + raw * ratio) * 100.0);
    }
    armour / (armour + raw * ratio) * 100.0
}

/// CalcDefence.lua 168-170, calcs.armourReduction
pub(crate) fn armour_reduction(data: &Static, armour: f64, raw: f64) -> f64 {
    round(armour_reduction_f(data, armour, raw))
}
