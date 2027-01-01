//! calcs.offence for one skill, in the statement order of CalcOffence.lua.
//!
//! `prepare` is section O-a, from the start of calcs.offence up to the call of
//! preSkillTypeFunc.
use super::cfg::{CfgId, CondId};
use super::data::{Flag, OffenceSkill, Static};
use super::names::{
    Condition, Damage, Field, Name, RepeatNumber, Source, condition, field, multiplier, name,
    source,
};
use super::offence_head::Pass;
use super::query::{Calc, Db, FrameId, From, Mod, Tags};
use super::tools::{max, min, mod_, mods, round_to, val};
use super::{Refuse, Step};
use crate::offence::Conversion;
use crate::store::{BASE, FLAG, INC, LIST, MORE, ROW, Sym, Value};
use std::cell::Cell;

pub(crate) const HANDS: [usize; 2] = [0, 1];

macro_rules! branches {
    ($($name:ident,)*) => {
        /// A block that not every skill runs. The shadow reports which ones ran.
        #[derive(Clone, Copy)]
        pub(crate) enum Branch { $($name,)* }
        impl Branch {
            pub(crate) const ALL: &'static [&'static str] = &[$(stringify!($name),)*];
        }
    };
}

branches! {
    ShowAverage, NotAverage, Disabled, Triggered, Focused, DataMax, DataSet, TransfigurationOfBody,
    TransfigurationOfMind, TransfigurationOfSoul, Nightblade, Battlemage, SpellbladeMain, SpellbladeOff,
    RedSupports, GreenSupports, BlueSupports, MinionDamage, MinionDamageRow, CompanionDamage,
    CompanionDamageRow, MinionAttackSpeed, MinionAttackSpeedRow, SpellDamage, SpellDamageRow,
    SpellDamageStrength, ThornsDamage, CastSpeedAttacks, CastSpeedAttacksRow, CastSpeedProjectiles,
    ProjectileSpeedBows, WarcryDamage, WarcryDamageRow, PinBuildup, FreezeBuildup, ProjectileDamage,
    ClawDamage, ClawAttackSpeed, ClawCritChance, UncappedLightning, Lightning, OvercappedLightning,
    SpellSuppress, LightAccuracy, LightArea, LightIgnite, LightDamage, CastSpeedTraps, ArrowSpeed, BarrageRepeats,
    BarrageProjectiles, BarrageDefaultPenalty, Repeats, RepeatAverage, RepeatArea, RepeatFinalArea,
    RepeatPerRepeatArea, RepeatFinalDouble, RepeatFinalDamage, RepeatFinalWhole, RepeatPerRepeat, RepeatPerRepeatFinal,
    RepeatNumberedAverage, RepeatNumberedLast, RepeatNumberedMod, RepeatSums, RepeatTrap, WandBoth,
    WandMain, WandOff, DaggerBoth, DaggerMain, DaggerOff, Ammo, AmmoRow, AmmoMissing, Grenade,
    DoubleHits, Seals, DamageSeal, DamageSealMax, DamageSealMaxCrit, DamageSealRate, AreaSealMax,
    AreaSealRate, RandomGain, RandomAny, RandomPhysical, RandomConvert, RandomColdLightning,
    RandomAverage, RandomFire, RandomCold, RandomLightning, MomentumNew, MomentumCapped, MomentumNone,
    // O-b
    Minions, MinionLimit, MinionLimitFixed, MinionDefault, CannotChain, Chains, ChainsFromProjectiles,
    Projectile, PointBlank, FarShot, NoAdditionalProjectiles, FixedProjectiles, Bounces, CannotSplit,
    SplitsFromProjectiles, SplitsFromChains, CannotFork, ForkOnce, ForkTwice, CannotPierce, PierceAll,
    Pierces, Melee, UnarmedRange, MeleeSingleTarget, Area, RadiusIsWeaponRange, Radius, RadiusSecondary,
    RadiusTertiary, RadiusFromSpeed, Aura, Reservation, ReservationMod, Curse, Mark, PerfectTiming,
    Revival, RevivalFixed, RevivalCompanion, Warcry, WarcryMaxHit, Hazards, Link, Remnants, RemnantLife,
    RemnantMana, RemnantChaos, RemnantLifeLeech, RemnantManaLeech, IceCrystal, TrapWithoutCooldown, Trap,
    TrapCooldown, TrapTemporalis, TrapAddedCooldown, Cooldown, CooldownAverage, StoredUses, Mine,
    MineThrown, TrapFromMine, MineAura, Totem, Ballista, TotemLimitFixed, TotemsFixed, Brand,
    WarcryCastTime, Corpse, Effective, PermanentMinion, Duration, DurationDebuff, DurationSecondary,
    DurationSecondaryDebuff, DurationTertiary, DurationTertiaryDebuff, DurationAura, DurationReserve,
    SoulPrevention, SoulPreventionEffect, Vaal, Uptime, UptimeStopped, Detonates, DetonationLimit,
    CorruptedBlood, CorruptedBloodPower, NoCost, NoBaseCost, CostFixed, CostFromReservation, CostLifeForMana,
    CostLifeExtra, CostHybrid, CostShieldForMana, CostShieldExtra, CostWard, CostRageForSouls,
    CostManaHybrid, ShieldProtectsMana, SacrificialZeal,
    // O-c/main
    CorpseLife, ExplodeCorpse, MonsterExplode, SkillPass, AttackPasses, MainPass, OffPass, UnarmedPass, ReplacedUnarmed,
    Facebreaker, CritFixed, CritOfSkill, OffHandDamage, OffHandAttackTime,
    // O-d
    NoAccuracyPenalty, AccuracyStored, AccuracyFromMain, NoAccuracyNeeded,
    CannotBeEvaded, HitChanceExceeds, ExcessHitChance, CannotBlock, SpellBlock, SpeedInstant,
    SpeedTimeOverride, SpeedFixed, SpeedTriggerTime, SpeedLinkedTriggers, SpeedTriggerRate, AttackSpeed,
    AttackRate, CastTimeOfAttack, SkillAttackTime, CastSpeed, Trauma, TraumaCapped, TraumaHalved,
    TraumaStacks, SpeedWarcry, SpeedSelfCast, ChannelTime, ChannelTimeFixed, SpeedTotem, SpeedCooldown,
    CooldownIgnored, HitRateLimited, SpeedServerTick, Reload, AmmoKept, AmmoAlwaysKept, ReloadedFour,
    ReloadedEight, SpeedZero, PlagueBearer, MaxHitRate, MaxHitRateHigher, HitTimeFixed, BrandTicks,
    HitTimeDetonation, HitTimeMultiplied, HitTimeRelease, HitTimeTriggered, HitTimeCooldown, FinalRepeat,
    Snipe, SustainableTrauma, CombineHands, OneSecondAttack, OffHandSpeed, AttackHitTimeFixed,
    AttackHitTimeDetonation, AttackTimeFixed, AttackHitTimeMultiplied, AttackHitTimeRelease,
    AttackHitTimeTriggered, AttackHitTimeCooldown, Quantity, MovingSpeed, CryAncestral, CryInfernal,
    CryInfernalFire, CrySeismic, CrySeismicMaxHit, EmpoweredMaxHit, Ruthless, RuthlessMax,
    BoostEmpowerment, BoostCombined, BoostFistOfWar, BoostAncestralCall, BoostMaxHit, EmpoweredUptimeMax,
    Empowered, BoostedUptimeMax, Boosted,
    // O-e
    NeverCrit, FinalRepeatNeverCrits, FinalRepeatCrits, CritBaseFixed, CritBaseFromMain, CritFixed100, CritLucky,
    Bifurcate, Inevitable, InevitableBifurcate, NoCritMultiplier, CritMultiplierFixed, BifurcateMultiplier,
    TripleDamage, Aftershock, TriggerOverlaps, CritCull, Cull,
    DealsNone, HitWarcryMax, HitMitigated, HitLucky, ResistanceInverted, ArmourBelowZero, ArmourBrokenMax,
    ReductionIgnoredChance, ReductionIgnored, ResistanceOfPlayer, OtherResistance, OtherResistanceUsed,
    ElementalEquilibrium, HighestTypeFixed, LeechManaToShield, LeechInstant, LeechTotem, GhostReaver, Leeches,
    ExplodeAverage, ExplodeChance, SummonSpeed, CombineDamage, CombineReload, BurstOfBothHands, BurstOfSeals,
    LeechInstantOnly, LeechLifeToShield, LeechDurationOfHands, LeechOffHand, LeechOneHit, LeechOneHitCapped,
    LeechTwoHits, LeechAlternates, LeechOverlaps,
}

const _: () = assert!(Branch::ALL.len() <= 64 * BRANCH_WORDS);
pub(crate) const BRANCH_WORDS: usize = 8;

#[derive(Default)]
pub(crate) struct Branches(Cell<[u64; BRANCH_WORDS]>);

impl Branches {
    pub(crate) fn at(&self, branch: Branch) {
        let mut words = self.0.get();
        words[branch as usize / 64] |= 1 << (branch as usize % 64);
        self.0.set(words);
    }
    pub(crate) fn take(&self) -> [u64; BRANCH_WORDS] {
        self.0.take()
    }
}

macro_rules! types {
    ($($name:ident,)*) => {
        /// activeSkill.skillTypes[SkillType.X], the positions in OffenceSkill
        #[derive(Clone, Copy)]
        pub(crate) enum Type { $($name,)* }
        #[cfg(test)]
        const TYPES: &[&str] = &[$(stringify!($name),)*];
    };
}

types! {
    Attack, Barrageable, Channel, CreatesCompanion, CrossbowAmmoSkill, CrossbowSkill, Grenade, Instant,
    NonRepeatable, Retaliation, Spell, Triggered, ProjectileNumber, MeleeSingleTarget, Aura,
    HasReservation, ReservationBecomesCost, AppliesCurse, Mark, PerfectTiming, Warcry, Link,
    GeneratesRemnants, IceCrystal, Vaal, DetonatesAfterTime, Melee, Slam, UsableWhileMoving, ChillingArea,
    NonHitChill, RemoteMined,
}

/// A table that a LIST modifier returns, by its reference
#[derive(Clone, Copy, Debug)]
pub(crate) enum Payload {
    /// `{ key, value, merge = "MAX" or nil }` of SkillData, but not for the key
    /// ManaReservedBase, which GetStat reads through activeSkillList
    Data {
        key: Field,
        value: Value,
        max: bool,
    },
    /// `{ mod }` of MinionModifier, by the row of the modifier
    Mod(u32),
    Other,
}

/// The cfgs that calcs.offence writes as literals
#[derive(Clone, Copy)]
pub(crate) struct Literals {
    pub(crate) empty: CfgId,
    pub(crate) spell: CfgId,
    pub(crate) thorns: CfgId,
    pub(crate) cast: CfgId,
    pub(crate) bow: CfgId,
    pub(crate) warcry: CfgId,
    pub(crate) claw_damage: CfgId,
    pub(crate) claw_speed: CfgId,
    pub(crate) claw_crit: CfgId,
    /// `{ source = "Config" }`
    pub(crate) config: CfgId,
}

/// A warcry of the actor, whose uptime another skill reads
#[derive(Clone, Copy)]
pub(crate) struct Cry {
    pub(crate) kind: CryKind,
    pub(crate) of: super::offence_head::Source,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CryKind {
    Ancestral,
    Infernal,
    Seismic,
    /// Intimidating, Rallying and Battlemage's Cry, which the game lacks
    Other,
}

/// Where the state of the skill is
pub(crate) struct Place {
    pub(crate) mod_db: Db,
    pub(crate) enemy_db: Db,
    pub(crate) item_db: Db,
    pub(crate) env_db: Db,
    /// skillModList
    pub(crate) mods: Db,
    pub(crate) output: FrameId,
    pub(crate) data: FrameId,
    pub(crate) flags: FrameId,
    /// weaponData1 and weaponData2
    pub(crate) weapons: [FrameId; 2],
    pub(crate) cfg: CfgId,
    pub(crate) weapon_cfgs: [Option<CfgId>; 2],
    /// skillCfg.skillCond, the parent of both weapon tables
    pub(crate) cond: CondId,
    pub(crate) literals: Literals,
    pub(crate) dots: super::offence_ailment::DotCfgs,
    pub(crate) skill_dots: super::offence_dot::SkillDots,
    /// baseSkillModList of the first ammo skill with the same gem
    pub(crate) ammo: Option<Db>,
    /// output.MainHand and output.OffHand, and `pass.source` of both hands
    pub(crate) hands: [FrameId; 2],
    pub(crate) sources: [FrameId; 2],
    /// data.unarmedWeaponData of the class
    pub(crate) unarmed: FrameId,
    /// minionData.limit and `minion.type.."PermanentDuration"` as modifier names
    pub(crate) minion_limit: Option<Name>,
    pub(crate) minion_permanent: Option<Name>,
    /// Position of CreatesCompanion in cfg.skillTypes, None if no tag asks for it
    pub(crate) companion: Option<usize>,
    /// By reference
    pub(crate) payloads: Vec<Payload>,
    /// A row with `{ type = "Condition", var = "Combat" }`
    pub(crate) combat: u32,
    /// The same with MainHandAttack and OffHandAttack
    pub(crate) hand_tags: [u32; 2],
    /// The tags of the armour that is broken below zero
    pub(crate) armour_break: u32,
    /// env.player.output
    pub(crate) player: FrameId,
    /// grantedEffect.name
    pub(crate) name: Option<Sym>,
    /// The warcries in actor.activeSkillList that calcs.offence knows, in order
    pub(crate) cries: Vec<Cry>,
    /// Name of the skill that a DamageSeal or AreaSeal row comes from
    pub(crate) seals: Vec<(u32, Option<Sym>)>,
}

/// What the sections of calcs.offence hand on besides stores and tables
#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    /// The function returned, because the skill is disabled.
    pub(crate) done: bool,
    /// grantedEffectLevel.cost is that of the ammo skill.
    pub(crate) ammo_cost: bool,
    /// actor.weaponRange1 and actor.weaponRange2
    pub(crate) weapon_range: [Option<f64>; 2],
    /// env.keystonesAdded["Precise Technique"] and activeSkill.decayInflicted, which calcs.perform sets
    pub(crate) precise_technique: bool,
    pub(crate) decay_inflicted: Option<f64>,
    pub(crate) monster_life: f64,
    /// By `Damage`
    pub(crate) can_deal: [bool; 5],
    pub(crate) can_deal_over_time: bool,
    pub(crate) conversion: Conversion,
    /// passList
    pub(crate) passes: [Option<Pass>; 2],
    pub(crate) quantity_multiplier: f64,
    /// debuffDurationMult
    pub(crate) debuff_duration: f64,
}

/// The fields of a modifier that Lua copies into a new one
struct Found {
    row: u32,
    kind: Sym,
    value: Value,
    flags: i64,
    keywords: i64,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    None,
    Average,
    Other,
}

pub(crate) struct Offence<'a> {
    pub(crate) calc: Calc<'a>,
    pub(crate) data: &'static Static,
    pub(crate) skill: &'a OffenceSkill,
    pub(crate) place: &'a Place,
    pub(crate) state: &'a mut State,
    pub(crate) branches: &'a Branches,
}

impl Offence<'_> {
    pub(crate) fn at(&self, branch: Branch) {
        self.branches.at(branch);
    }
    pub(crate) fn has_type(&self, kind: Type) -> bool {
        let Flag(value) = self.skill.skill_types[kind as usize];
        value.truthy()
    }
    fn is(&self, flag: Flag) -> bool {
        flag.0.truthy()
    }

    // Queries on skillModList. `with` is skillCfg, `any` is a nil cfg.

    pub(crate) fn flag_any(&self, name: Name) -> Step<bool> {
        Ok(self.calc.flag(self.place.mods, None, &[name])?.truthy())
    }
    pub(crate) fn flag_with(&self, name: Name) -> Step<bool> {
        let cfg = Some(self.place.cfg);
        Ok(self.calc.flag(self.place.mods, cfg, &[name])?.truthy())
    }
    pub(crate) fn sum(&self, name: Name) -> Step<f64> {
        let cfg = Some(self.place.cfg);
        self.calc.sum(self.place.mods, BASE, cfg, &[name])
    }
    pub(crate) fn more(&self, name: Name) -> Step<f64> {
        let cfg = Some(self.place.cfg);
        self.calc.more(self.place.mods, cfg, &[name])
    }
    pub(crate) fn mod_with(&self, names: &[Name]) -> Step<f64> {
        mod_(&self.calc, self.place.mods, Some(self.place.cfg), names)
    }
    pub(crate) fn mods_with(&self, names: &[Name]) -> Step<(f64, f64)> {
        mods(&self.calc, self.place.mods, Some(self.place.cfg), names)
    }
    pub(crate) fn val_with(&self, name: Name) -> Step<f64> {
        val(&self.calc, self.place.mods, name, Some(self.place.cfg))
    }
    /// `(skillModList:Max(skillCfg, name) or 100) / 100`
    fn improved(&self, name: Name) -> Step<f64> {
        let cfg = Some(self.place.cfg);
        let best = self.calc.max(self.place.mods, cfg, &[name])?;
        Ok(best.or(Value::Num(100.0)).num()? / 100.0)
    }

    // skillData, skillFlags and the weapons

    pub(crate) fn skill_data(&self, field: Field) -> Step<Value> {
        self.calc.out(self.place.data, field)
    }
    pub(crate) fn set_data(&mut self, field: Field, value: impl Into<Value>) -> Step {
        self.calc.set_out(self.place.data, field, value)
    }
    pub(crate) fn skill_flag(&self, field: Field) -> Step<bool> {
        Ok(self.calc.out(self.place.flags, field)?.truthy())
    }
    pub(crate) fn set_flag(&mut self, field: Field, value: bool) -> Step {
        self.calc.set_out(self.place.flags, field, value)
    }
    /// `(weaponData[field] or 0)`
    pub(crate) fn weapon(&self, hand: usize, field: Field) -> Step<f64> {
        let value = self.calc.out(self.place.weapons[hand], field)?;
        value.or(Value::ZERO).num()
    }
    pub(crate) fn weapon_is(&self, hand: usize, kind: &[u8]) -> Step<bool> {
        let own = self.calc.out(self.place.weapons[hand], field::SKILL_TYPE)?;
        Ok(self.is_text(own, kind))
    }
    pub(crate) fn is_text(&self, value: Value, text: &[u8]) -> bool {
        matches!(value, Value::Str(sym) if *self.calc.view().text(sym).bytes == *text)
    }
    pub(crate) fn out(&self, field: Field) -> Step<f64> {
        self.calc.num(self.place.output, field)
    }
    pub(crate) fn set(&mut self, field: Field, value: impl Into<Value>) -> Step {
        self.calc.set_out(self.place.output, field, value)
    }

    // New modifiers on skillModList

    pub(crate) fn add(
        &mut self,
        name: Name,
        kind: Sym,
        value: impl Into<Value>,
        source: Source,
        flags: i64,
    ) -> Step {
        let new = Mod::new(name, kind, value, From::Text(source));
        let new = Mod { flags, ..new };
        self.calc.new_mod(self.place.mods, new).map(drop)
    }
    /// The modifiers of a Tabulate result. They are fixed before the loop adds any.
    fn found(&self, kind: Sym, cfg: Option<CfgId>, name: Name) -> Step<Vec<Found>> {
        self.found_in(self.place.mods, kind, cfg, name)
    }
    fn found_in(&self, db: Db, kind: Sym, cfg: Option<CfgId>, name: Name) -> Step<Vec<Found>> {
        let rows = self.calc.tabulate(db, Some(kind), cfg, &[name])?;
        rows.into_iter().map(|(_, row)| self.fetch(row)).collect()
    }
    fn fetch(&self, id: u32) -> Step<Found> {
        let row = self.calc.row(id);
        // Nil masks would shift the arguments of NewMod.
        if row.bits != 0 {
            return Err(Refuse::Unsupported(ROW));
        }
        Ok(Found {
            row: id,
            kind: row.kind,
            value: row.value,
            flags: row.flags,
            keywords: row.keywords,
        })
    }
    /// `NewMod(name, type, value, mod.source, flags, keywordFlags, unpack(mod))`
    fn copy(
        &mut self,
        name: Name,
        value: impl Into<Value>,
        of: &Found,
        flags: i64,
        keywords: i64,
    ) -> Step {
        let new = Mod {
            name,
            kind: of.kind,
            value: value.into(),
            source: From::Row(of.row),
            flags,
            keywords,
            tags: Tags::Of(of.row),
        };
        self.calc.new_mod(self.place.mods, new).map(drop)
    }
    /// The same with calcLib.getConvertedModTags
    fn convert(
        &mut self,
        name: Name,
        multiplier: f64,
        minion_mods: bool,
        of: &Found,
        flags: i64,
        keywords: i64,
    ) -> Step {
        let tags = Tags::Converted {
            row: of.row,
            multiplier,
            minion_mods,
        };
        let new = Mod {
            name,
            kind: of.kind,
            value: (of.value.num()? * multiplier).into(),
            source: From::Row(of.row),
            flags,
            keywords,
            tags,
        };
        self.calc.new_mod(self.place.mods, new).map(drop)
    }
    /// Copies the modifiers of a type to another name, unchanged.
    fn copy_all(&mut self, kind: Sym, cfg: Option<CfgId>, from: Name, to: Name) -> Step {
        for of in self.found(kind, cfg, from)? {
            self.copy(to, of.value, &of, of.flags, of.keywords)?;
        }
        Ok(())
    }

    /// The table of a List result, with the number that a tag scaled
    fn payload(&self, value: Value) -> Step<(Payload, Option<f64>)> {
        let (id, scaled) = match value {
            Value::Ref(id) => (id, None),
            Value::Scaled(id, x) => (id, Some(x)),
            _ => {
                return Err(Refuse::Raises(
                    "attempt to index a value of a LIST modifier",
                ));
            }
        };
        let payload = self.place.payloads.get(id as usize).copied();
        Ok((payload.unwrap_or(Payload::Other), scaled))
    }
    /// `value.mod` of a MinionModifier
    fn minion_mod(&self, value: Value) -> Step<Found> {
        let (Payload::Mod(row), scaled) = self.payload(value)? else {
            return Err(Refuse::Unsupported("MinionModifier without a packed mod"));
        };
        let mut found = self.fetch(row)?;
        if let Some(x) = scaled {
            found.value = x.into();
        }
        Ok(found)
    }
    fn is_named(&self, row: u32, name: Name, kind: Sym) -> bool {
        let row = self.calc.row(row);
        row.name == self.calc.binding.name(name) && row.kind == kind
    }

    /// Section O-a
    pub(crate) fn prepare(&mut self) -> Step {
        if self.is(self.skill.breakdown) {
            return Err(Refuse::Unsupported("breakdown"));
        }
        if self.skill_data(field::SKILL_SHOW_AVERAGE)?.truthy() {
            self.at(Branch::ShowAverage);
            self.set_flag(field::SKILL_SHOW_AVERAGE, true)?;
        } else {
            self.at(Branch::NotAverage);
            self.set_flag(field::SKILL_NOT_AVERAGE, true)?;
        }
        if self.skill_flag(field::SKILL_DISABLE)? {
            self.at(Branch::Disabled);
            self.set(field::COMBINED_DPS, 0.0)?;
            self.state.done = true;
            return Ok(());
        }
        let armour_break = self.val_with(name::ARMOUR_BREAK_PER_HIT)?;
        self.set(field::ARMOUR_BREAK_PER_HIT, armour_break)?;
        if self.is(self.skill.initial_func) {
            return Err(Refuse::Unsupported("initialFunc of the skill"));
        }
        self.trigger_conditions()?;
        self.update_skill_data()?;
        self.transfiguration()?;
        let trap = self.sum(name::ACTIVE_TRAP_LIMIT)?;
        self.set(field::ACTIVE_TRAP_LIMIT, trap)?;
        let mine = self.sum(name::ACTIVE_MINE_LIMIT)?;
        self.set(field::ACTIVE_MINE_LIMIT, mine)?;
        for (key, to) in [
            (multiplier::LIFE_FLASK_RECOVERY, field::LIFE_FLASK_RECOVERY),
            (
                multiplier::LIFE_FLASK1_MAX_CHARGES,
                field::LIFE_FLASK1_MAX_CHARGES,
            ),
            (
                multiplier::LIFE_FLASK2_MAX_CHARGES,
                field::LIFE_FLASK2_MAX_CHARGES,
            ),
            (
                multiplier::MANA_FLASK1_MAX_CHARGES,
                field::MANA_FLASK1_MAX_CHARGES,
            ),
            (
                multiplier::MANA_FLASK2_MAX_CHARGES,
                field::MANA_FLASK2_MAX_CHARGES,
            ),
        ] {
            let value = self.calc.multiplier(self.place.item_db, key)?;
            self.set(to, value)?;
        }
        let blade = condition::AFFECTED_BY_ENERGY_BLADE;
        if self.calc.condition(self.place.mod_db, blade)?.truthy() {
            return Err(Refuse::Unsupported("Energy Blade"));
        }
        self.weapon_damage_to_spells()?;
        self.gem_colours()?;
        self.minion_modifiers()?;
        self.applied_modifiers()?;
        self.barrage()?;
        self.repeats()?;
        self.weapon_to_spells(
            field::SKILL_GAIN_PERCENT_BASE_WAND_DAMAGE_TO_SPELLS,
            b"Wand",
            source::SPELLSLINGER,
            [Branch::WandBoth, Branch::WandMain, Branch::WandOff],
        )?;
        self.weapon_to_spells(
            field::SKILL_GAIN_PERCENT_BASE_DAGGER_DAMAGE_TO_SPELLS,
            b"Dagger",
            source::BLADE_BLAST_OF_DAGGER_DETONATION,
            [Branch::DaggerBoth, Branch::DaggerMain, Branch::DaggerOff],
        )?;
        if self.has_type(Type::CrossbowSkill)
            && !(self.has_type(Type::Grenade) || self.has_type(Type::CrossbowAmmoSkill))
        {
            self.crossbow_ammo()?;
        }
        if self.has_type(Type::Grenade) {
            self.at(Branch::Grenade);
            let twice = min(self.sum(name::GRENADE_ACTIVATE_TWICE)?, 100.0);
            let source = From::Text(source::GRENADE_ACTIVATE_TWICE);
            let new = Mod::new(name::DPS, MORE, twice, source);
            self.calc.new_mod(self.place.mod_db, new)?;
        }
        let double = field::SKILL_DOUBLE_HITS_WHEN_DUAL_WIELDING;
        if self.skill_flag(field::SKILL_BOTH_WEAPON_ATTACK)? && self.skill_data(double)?.truthy() {
            self.at(Branch::DoubleHits);
            self.add(name::DPS, MORE, 100.0, source::HITS_WITH_BOTH_WEAPONS, 0)?;
        }
        if self.flag_any(name::HAS_SEALS)? && !self.flag_any(name::NO_REPEAT_BONUSES)? {
            self.seals()?;
        }
        self.random_damage()?;
        self.momentum()?;
        if self.is(self.skill.pre_skill_type_func) {
            return Err(Refuse::Unsupported("preSkillTypeFunc of the skill"));
        }
        Ok(())
    }

    fn trigger_conditions(&mut self) -> Step {
        let pairs: [(Field, Condition, Field, Branch); 2] = [
            (
                field::SKILL_TRIGGERED,
                condition::SKILL_IS_TRIGGERED,
                field::SKILL_TRIGGERED,
                Branch::Triggered,
            ),
            (
                field::SKILL_CHANCE_TO_TRIGGER_ON_FOCUS,
                condition::SKILL_IS_FOCUSED,
                field::SKILL_FOCUSED,
                Branch::Focused,
            ),
        ];
        for (data, condition, flag, branch) in pairs {
            let value = self.skill_data(data)?;
            let sym = self.calc.binding.condition(condition).sym;
            self.calc
                .over
                .cfgs
                .set_condition(self.place.cond, sym, value);
            if value.truthy() {
                self.at(branch);
                self.set_flag(flag, true)?;
            }
        }
        Ok(())
    }

    fn update_skill_data(&mut self) -> Step {
        let (mods, cfg) = (self.place.mods, Some(self.place.cfg));
        for (value, _) in self.calc.list(mods, cfg, &[name::SKILL_DATA])? {
            let (
                Payload::Data {
                    key,
                    value,
                    max: is_max,
                },
                scaled,
            ) = self.payload(value)?
            else {
                return Err(Refuse::Unsupported("SkillData without a packed value"));
            };
            let value = scaled.map_or(value, Value::Num);
            if is_max {
                self.at(Branch::DataMax);
                let old = self.skill_data(key)?.or(Value::ZERO).num()?;
                self.set_data(key, max(value.num()?, old))?;
            } else {
                self.at(Branch::DataSet);
                self.set_data(key, value)?;
            }
        }
        Ok(())
    }

    fn transfiguration(&mut self) -> Step {
        for (flag, stat, source, flags, branch) in [
            (
                name::TRANSFIGURATION_OF_BODY,
                name::LIFE,
                source::TRANSFIGURATION_OF_BODY,
                self.data.attack,
                Branch::TransfigurationOfBody,
            ),
            (
                name::TRANSFIGURATION_OF_MIND,
                name::MANA,
                source::TRANSFIGURATION_OF_MIND,
                0,
                Branch::TransfigurationOfMind,
            ),
            (
                name::TRANSFIGURATION_OF_SOUL,
                name::ENERGY_SHIELD,
                source::TRANSFIGURATION_OF_SOUL,
                self.data.spell,
                Branch::TransfigurationOfSoul,
            ),
        ] {
            if self.flag_any(flag)? {
                self.at(branch);
                let inc = self.calc.sum(self.place.mods, INC, None, &[stat])?;
                let inc = (inc * self.data.transfiguration).floor();
                self.add(name::DAMAGE, INC, inc, source, flags)?;
            }
        }
        let elusive = self.calc.flag(self.place.mod_db, None, &[name::ELUSIVE])?;
        if elusive.truthy() && self.flag_any(name::SUPPORTED_BY_NIGHTBLADE)? {
            self.at(Branch::Nightblade);
            let effect = self.out(field::ELUSIVE_EFFECT_MOD)? / 100.0;
            let names = [name::NIGHTBLADE_ELUSIVE_CRIT_MULTIPLIER];
            let multi = self.calc.sum(self.place.mods, BASE, None, &names)?;
            let value = (multi * effect).floor();
            self.add(name::CRIT_MULTIPLIER, BASE, value, source::NIGHTBLADE, 0)?;
        }
        Ok(())
    }

    /// Adds the damage of a weapon to spells, minimum before maximum.
    fn add_weapon_to_spells(
        &mut self,
        source: Source,
        damage: impl Fn(&Self, Field) -> Step<f64>,
    ) -> Step {
        for kind in Damage::ALL {
            for (name, field) in [
                (name::MIN_OF[kind], field::MIN_OF[kind]),
                (name::MAX_OF[kind], field::MAX_OF[kind]),
            ] {
                let value = damage(self, field)?.floor();
                self.add(name, BASE, value, source, self.data.spell)?;
            }
        }
        Ok(())
    }
    /// Battlemage and Spellblade
    fn weapon_damage_to_spells(&mut self) -> Step {
        let item = self.is(self.skill.weapon_item);
        if self.flag_any(name::BATTLEMAGE)? && item {
            self.at(Branch::Battlemage);
            let part = self.improved(name::MAIN_HAND_WEAPON_DAMAGE_APPLIES_TO_SPELLS)?;
            self.add_weapon_to_spells(source::BATTLEMAGE, |own, field| {
                Ok(own.weapon(0, field)? * part)
            })?;
        }
        let names = [name::ONE_HAND_WEAPON_DAMAGE_APPLIES_TO_SPELLS];
        let cfg = Some(self.place.cfg);
        let multi = self.calc.max(self.place.mods, cfg, &names)?;
        if multi.truthy() && item {
            if !self.is(self.skill.weapon_known[0]) {
                return Err(Refuse::Raises("attempt to index a nil weaponTypeInfo"));
            }
            if self.is(self.skill.weapon_melee_one_hand) {
                self.at(Branch::SpellbladeMain);
                let off_hand = self.is(self.skill.weapon_known[1]);
                let share = if off_hand { 0.6 } else { 1.0 };
                let part = multi.num()? / 100.0 * share;
                self.add_weapon_to_spells(source::SPELLBLADE_MAIN_HAND, |own, field| {
                    Ok(own.weapon(0, field)? * part)
                })?;
                if off_hand {
                    self.at(Branch::SpellbladeOff);
                    self.add_weapon_to_spells(source::SPELLBLADE_OFF_HAND, |own, field| {
                        Ok(own.weapon(1, field)? * part)
                    })?;
                }
            }
        }
        // "Watch How I Do It" of the parent
        let from_parent = [name::GAIN_MAIN_HAND_DMG_FROM_PARENT];
        if self.is(self.skill.parent)
            && self
                .calc
                .flag(self.place.mod_db, None, &from_parent)?
                .truthy()
        {
            return Err(Refuse::Unsupported("main hand damage from the parent"));
        }
        Ok(())
    }

    /// Integrated Efficiency
    fn gem_colours(&mut self) -> Step {
        let [red, green, blue] = [
            name::SKILL_DAMAGE_INCREASED_PER_RED_SUPPORT,
            name::SKILL_SPEED_INCREASED_PER_GREEN_SUPPORT,
            name::SKILL_CRIT_CHANCE_INCREASED_PER_BLUE_SUPPORT,
        ];
        if !(self.flag_any(red)? || self.flag_any(green)? || self.flag_any(blue)?) {
            return Ok(());
        }
        if self.skill.supports[3] > 0.0 {
            return Err(Refuse::Raises("attempt to index field 'gemData'"));
        }
        let speeds = [name::SPEED, name::WARCRY_SPEED, name::TOTEM_PLACEMENT_SPEED];
        for (i, (flag, names, branch)) in [
            (red, &[name::DAMAGE][..], Branch::RedSupports),
            (green, &speeds[..], Branch::GreenSupports),
            (blue, &[name::CRIT_CHANCE][..], Branch::BlueSupports),
        ]
        .into_iter()
        .enumerate()
        {
            if !self.flag_any(flag)? {
                continue;
            }
            self.at(branch);
            let rows = self.found_in(self.place.mod_db, FLAG, None, flag)?;
            let first = rows.first();
            let first = first.ok_or(Refuse::Raises("attempt to index field '?'"))?;
            for &name in names {
                let value = self.skill.supports[i] * first.value.num()?;
                let new = Mod::new(name, INC, value, From::Row(first.row));
                self.calc.new_mod(self.place.mods, new)?;
            }
        }
        Ok(())
    }

    /// Minion modifiers that apply to the player
    fn minion_modifiers(&mut self) -> Step {
        let (mods, cfg) = (self.place.mods, Some(self.place.cfg));
        let listed = [name::MINION_MODIFIER];
        let applies = name::MINION_DAMAGE_APPLIES_TO_PLAYER;
        if self.flag_any(applies)? || self.flag_with(applies)? {
            self.at(Branch::MinionDamage);
            let part = self.improved(name::IMPROVED_MINION_DAMAGE_APPLIES_TO_PLAYER)?;
            for (value, _) in self.calc.list(mods, cfg, &listed)? {
                let of = self.minion_mod(value)?;
                if self.is_named(of.row, name::DAMAGE, INC) {
                    self.at(Branch::MinionDamageRow);
                    self.convert(name::DAMAGE, part, true, &of, of.flags, of.keywords)?;
                }
            }
        }
        if self.flag_any(name::COMPANION_DAMAGE_APPLIES_TO_PLAYER)? {
            self.at(Branch::CompanionDamage);
            let copy = self.calc.over.cfgs.copy(self.place.cfg);
            if let (Some(at), Some(types)) = (
                self.place.companion,
                &mut self.calc.over.cfgs.edit(copy).skill_types,
            ) {
                types[at] = Value::True;
            }
            for (value, row) in self.calc.tabulate(mods, Some(LIST), Some(copy), &listed)? {
                if !self.has_skill_type(row, self.place.companion) {
                    continue;
                }
                let of = self.minion_mod(value)?;
                if self.is_named(of.row, name::DAMAGE, INC) {
                    self.at(Branch::CompanionDamageRow);
                    self.copy(name::DAMAGE, of.value, &of, of.flags, of.keywords)?;
                }
            }
        }
        if self.flag_any(name::MINION_ATTACK_SPEED_APPLIES_TO_PLAYER)? {
            self.at(Branch::MinionAttackSpeed);
            let attack = self.data.attack;
            let part = self.improved(name::IMPROVED_MINION_ATTACK_SPEED_APPLIES_TO_PLAYER)?;
            for (value, _) in self.calc.list(mods, cfg, &listed)? {
                let of = self.minion_mod(value)?;
                if self.is_named(of.row, name::SPEED, INC)
                    && (of.flags == 0 || of.flags & attack != 0)
                {
                    self.at(Branch::MinionAttackSpeedRow);
                    self.convert(name::SPEED, part, true, &of, attack, of.keywords)?;
                }
            }
        }
        Ok(())
    }
    /// modHasSkillType
    fn has_skill_type(&self, row: u32, kind: Option<usize>) -> bool {
        use crate::store::Body;
        kind.is_some_and(|kind| {
            self.calc.row(row).tags.iter().any(|tag| match &tag.body {
                Body::SkillType(types) => types.all().contains(&(kind as u32)),
                _ => false,
            })
        })
    }

    /// Modifiers of one kind of skill that a flag applies to another
    fn applied_modifiers(&mut self) -> Step {
        let data = self.data;
        let cfgs = self.place.literals;
        if self.flag_any(name::SPELL_DAMAGE_APPLIES_TO_ATTACKS)? {
            self.at(Branch::SpellDamage);
            let part = self.improved(name::IMPROVED_SPELL_DAMAGE_APPLIES_TO_ATTACKS)?;
            for of in self.found(INC, Some(cfgs.spell), name::DAMAGE)? {
                if of.flags & data.spell == 0 {
                    continue;
                }
                self.at(Branch::SpellDamageRow);
                let flags = of.flags & !data.spell | data.attack;
                self.convert(name::DAMAGE, part, false, &of, flags, of.keywords)?;
                // Converted Strength must not count twice.
                if self.calc.has_source(of.row, source::STRENGTH) {
                    self.at(Branch::SpellDamageStrength);
                    let physical = name::DAMAGE_OF[Damage::Physical];
                    for flags in [data.melee, data.attack | data.projectile] {
                        let new = Mod::new(physical, INC, 0.0, From::Text(source::STRENGTH));
                        let new = Mod { flags, ..new };
                        self.calc.replace_mod(self.place.mods, new)?;
                    }
                }
            }
        }
        if self.flag_any(name::THORNS_DAMAGE_APPLY_TO_ATTACK_DAMAGE)? {
            for of in self.found(INC, Some(cfgs.thorns), name::DAMAGE)? {
                self.at(Branch::ThornsDamage);
                let flags = of.flags & !data.thorns | data.attack;
                self.copy(name::DAMAGE, of.value, &of, flags, of.keywords)?;
            }
        }
        if self.flag_any(name::CAST_SPEED_APPLIES_TO_ATTACKS)? {
            self.at(Branch::CastSpeedAttacks);
            let part = self.improved(name::IMPROVED_CAST_SPEED_APPLIES_TO_ATTACKS)?;
            for of in self.found(INC, Some(cfgs.cast), name::SPEED)? {
                if of.flags & data.cast != 0 {
                    self.at(Branch::CastSpeedAttacksRow);
                    let flags = of.flags & !data.cast | data.attack;
                    self.convert(name::SPEED, part, false, &of, flags, of.keywords)?;
                }
            }
        }
        if self.flag_any(name::CAST_SPEED_APPLIES_TO_PROJECTILE_SPEED)? {
            let part = self.improved(name::IMPROVED_CAST_SPEED_APPLIES_TO_PROJECTILE_SPEED)?;
            for of in self.found(INC, Some(cfgs.cast), name::SPEED)? {
                self.at(Branch::CastSpeedProjectiles);
                let flags = of.flags & !data.cast;
                self.convert(name::PROJECTILE_SPEED, part, false, &of, flags, of.keywords)?;
            }
        }
        if self.flag_any(name::PROJECTILE_SPEED_APPLIES_TO_BOW_DAMAGE)? {
            for of in self.found(INC, Some(cfgs.bow), name::PROJECTILE_SPEED)? {
                self.at(Branch::ProjectileSpeedBows);
                self.copy(
                    name::DAMAGE,
                    of.value,
                    &of,
                    data.bow | data.hit,
                    of.keywords,
                )?;
            }
        }
        if self.flag_any(name::WARCRY_DAMAGE_APPLIES_TO_SKILL)? {
            self.at(Branch::WarcryDamage);
            for kind in [INC, MORE] {
                for of in self.found(kind, Some(cfgs.warcry), name::DAMAGE)? {
                    if of.keywords & data.keyword_warcry != 0 {
                        self.at(Branch::WarcryDamageRow);
                        let keywords = of.keywords & !data.keyword_warcry;
                        self.copy(name::DAMAGE, of.value, &of, of.flags, keywords)?;
                    }
                }
            }
        }
        for (flag, to, branch) in [
            (
                name::PIN_BUILDUP_INSTEAD_OF_HEAVY_STUN_BUILDUP,
                name::ENEMY_PIN_BUILDUP,
                Branch::PinBuildup,
            ),
            (
                name::FREEZE_BUILDUP_INSTEAD_OF_STUN_BUILDUP,
                name::ENEMY_FREEZE_BUILDUP,
                Branch::FreezeBuildup,
            ),
        ] {
            if self.flag_any(flag)? {
                self.at(branch);
                for kind in [INC, MORE] {
                    self.copy_all(kind, Some(cfgs.empty), name::ENEMY_HEAVY_STUN_BUILDUP, to)?;
                }
            }
        }
        if self.flag_any(name::PROJECTILE_SPEED_APPLIES_TO_PROJECTILE_DAMAGE)? {
            for of in self.found(INC, Some(cfgs.empty), name::PROJECTILE_SPEED)? {
                self.at(Branch::ProjectileDamage);
                self.copy(name::DAMAGE, of.value, &of, data.projectile, of.keywords)?;
            }
        }
        self.claw_modifiers()?;
        for (flag, field, branch) in [
            (
                name::CRIT_CHANCE_INCREASED_BY_UNCAPPED_LIGHTNING_RES,
                field::RESIST_TOTAL[Damage::Lightning],
                Branch::UncappedLightning,
            ),
            (
                name::CRIT_CHANCE_INCREASED_BY_LIGHTNING_RES,
                field::RESIST[Damage::Lightning],
                Branch::Lightning,
            ),
            (
                name::CRIT_CHANCE_INCREASED_BY_OVERCAPPED_LIGHTNING_RES,
                field::RESIST_OVER_CAP[Damage::Lightning],
                Branch::OvercappedLightning,
            ),
            (
                name::CRIT_CHANCE_INCREASED_BY_SPELL_SUPPRESS_CHANCE,
                field::SPELL_SUPPRESSION_CHANCE,
                Branch::SpellSuppress,
            ),
        ] {
            if !self.flag_any(flag)? {
                continue;
            }
            let rows = self
                .calc
                .tabulate(self.place.mod_db, Some(FLAG), None, &[flag])?;
            if let Some(&(_, row)) = rows.first() {
                self.at(branch);
                let value = self.calc.out(self.place.output, field)?;
                let new = Mod::new(name::CRIT_CHANCE, INC, value, From::Row(row));
                self.calc.new_mod(self.place.mods, new)?;
            }
        }
        if self.flag_any(name::LIGHT_RADIUS_APPLIES_TO_ACCURACY)? {
            for of in self.found(INC, Some(cfgs.empty), name::LIGHT_RADIUS)? {
                self.at(Branch::LightAccuracy);
                self.copy(name::ACCURACY, of.value, &of, of.flags, of.keywords)?;
            }
        }
        let area = self.sum(name::LIGHT_RADIUS_APPLIES_TO_AREA_OF_EFFECT)?;
        let ignite = self.flag_with(name::LIGHT_RADIUS_APPLIES_TO_IGNITE_MAGNITUDE)?;
        if area != 0.0 || ignite {
            for of in self.found(INC, Some(self.place.cfg), name::LIGHT_RADIUS)? {
                if area != 0.0 {
                    self.at(Branch::LightArea);
                    let value = (of.value.num()? * area / 100.0).floor();
                    self.copy(name::AREA_OF_EFFECT, value, &of, of.flags, of.keywords)?;
                }
                if ignite {
                    self.at(Branch::LightIgnite);
                    let keywords = of.keywords | data.keyword_ignite;
                    self.copy(name::AILMENT_MAGNITUDE, of.value, &of, of.flags, keywords)?;
                }
            }
        }
        if self.flag_any(name::LIGHT_RADIUS_APPLIES_TO_DAMAGE)? {
            for of in self.found(INC, Some(cfgs.empty), name::LIGHT_RADIUS)? {
                self.at(Branch::LightDamage);
                self.copy(name::DAMAGE, of.value, &of, of.flags, of.keywords)?;
            }
        }
        if self.flag_any(name::CAST_SPEED_APPLIES_TO_TRAP_THROWING_SPEED)? {
            for of in self.found(INC, Some(cfgs.cast), name::SPEED)? {
                if of.flags == 0 || of.flags & data.cast != 0 {
                    self.at(Branch::CastSpeedTraps);
                    let flags = of.flags & !data.cast & !data.attack;
                    self.copy(name::TRAP_THROWING_SPEED, of.value, &of, flags, of.keywords)?;
                }
            }
        }
        let arrows = field::SKILL_ARROW_SPEED_APPLIES_TO_AREA_OF_EFFECT;
        if self.skill_data(arrows)?.truthy() {
            self.at(Branch::ArrowSpeed);
            let bow = Some(cfgs.bow);
            self.copy_all(INC, bow, name::PROJECTILE_SPEED, name::AREA_OF_EFFECT)?;
        }
        Ok(())
    }

    fn claw_modifiers(&mut self) -> Step {
        let (cfgs, data) = (self.place.literals, self.data);
        for (flag, cfg, name, needs, adds, branch) in [
            (
                name::CLAW_DAMAGE_APPLIES_TO_UNARMED,
                cfgs.claw_damage,
                name::DAMAGE,
                0,
                data.unarmed | data.melee,
                Branch::ClawDamage,
            ),
            (
                name::CLAW_ATTACK_SPEED_APPLIES_TO_UNARMED,
                cfgs.claw_speed,
                name::SPEED,
                data.attack,
                data.unarmed,
                Branch::ClawAttackSpeed,
            ),
            (
                name::CLAW_CRIT_CHANCE_APPLIES_TO_UNARMED,
                cfgs.claw_crit,
                name::CRIT_CHANCE,
                0,
                data.unarmed,
                Branch::ClawCritChance,
            ),
        ] {
            if !self.flag_any(flag)? {
                continue;
            }
            for of in self.found(INC, Some(cfg), name)? {
                if of.flags & data.claw != 0 && (needs == 0 || of.flags & needs != 0) {
                    self.at(branch);
                    let flags = of.flags & !data.claw | adds;
                    self.copy(name, of.value, &of, flags, of.keywords)?;
                }
            }
        }
        // These write to the store of the minion.
        for (flag, kind, name) in [
            (
                name::CLAW_CRIT_CHANCE_APPLIES_TO_MINIONS,
                INC,
                name::CRIT_CHANCE,
            ),
            (
                name::CLAW_CRIT_MULTIPLIER_APPLIES_TO_MINIONS,
                BASE,
                name::CRIT_MULTIPLIER,
            ),
        ] {
            if self.flag_any(flag)? {
                let rows = self.found(kind, Some(cfgs.claw_crit), name)?;
                if rows.iter().any(|of| of.flags & data.claw != 0) {
                    return Err(Refuse::Unsupported("claw modifiers for minions"));
                }
            }
        }
        Ok(())
    }

    /// Projectiles that one use fires, without the first
    pub(crate) fn projectiles(&self) -> Step<f64> {
        Ok(self.sum(name::PROJECTILE_COUNT)?
            + 2.0 * self.sum(name::TWO_ADDITIONAL_PROJECTILES_CHANCE)? / 100.0
            + self.sum(name::SURPASSING_PROJECTILE_CHANCE)? / 100.0)
    }
    /// The damage multiplier of sequential projectiles
    fn barrage(&mut self) -> Step {
        if !(self.has_type(Type::Barrageable)
            && self.flag_any(name::SEQUENTIAL_PROJECTILES)?
            && !self.flag_any(name::ONE_SHOT_PROJ)?
            && !self.flag_any(name::NO_ADDITIONAL_PROJECTILES)?
            && !self.flag_any(name::TRIGGERED_BY_SNIPE)?)
        {
            return Ok(());
        }
        let repeats = self.sum(name::BARRAGE_REPEATS)?;
        if repeats > 0.0 {
            self.at(Branch::BarrageRepeats);
            // The original attack is already included at full damage.
            let multi = repeats * self.mod_with(&[name::BARRAGE_REPEAT_DAMAGE])? * 100.0;
            return self.add(name::DPS, MORE, multi, source::BARRAGE_REPEATS, 0);
        }
        let additional = (self.projectiles()? - 1.0) * self.more(name::PROJECTILE_COUNT)?;
        if additional > 0.0 {
            self.at(Branch::BarrageProjectiles);
            let mut penalty = self.sum(name::BARRAGE_ATTACK_TIME_PENALTY)?;
            if penalty == 0.0 {
                self.at(Branch::BarrageDefaultPenalty);
                penalty = 100.0;
            }
            if penalty.trunc() != penalty || penalty.abs() > 1e15 {
                return Err(Refuse::Unsupported("%d of a fraction"));
            }
            let mut text = self.skill_name()?.to_vec();
            text.extend(format!(": {penalty:.0}% attack time per add. projectile").bytes());
            let source = From::Built(self.calc.intern(&text));
            let new = Mod::new(name::SKILL_ATTACK_TIME, MORE, penalty * additional, source);
            self.calc.replace_mod(self.place.mods, new)?;
            let count = self.projectiles()?;
            self.add(name::DPS, MORE, count, source::BARRAGE_REPEATS, 0)?;
        }
        Ok(())
    }
    fn skill_name(&self) -> Step<&[u8]> {
        let name = self.skill.name.as_deref();
        name.ok_or(Refuse::Raises("attempt to concatenate a nil value"))
    }

    fn repeats_allowed(&self) -> Step<bool> {
        let excluded = [
            Type::Instant,
            Type::Channel,
            Type::Triggered,
            Type::Retaliation,
            Type::NonRepeatable,
        ];
        Ok(!excluded.into_iter().any(|kind| self.has_type(kind))
            && !self.flag_any(name::CANNOT_REPEAT)?
            && (self.has_type(Type::Attack) || self.has_type(Type::Spell)))
    }
    fn repeats(&mut self) -> Step {
        let repeats = match self.repeats_allowed()? {
            true => 1.0 + self.sum(name::REPEAT_COUNT)?,
            false => 1.0,
        };
        self.set(field::REPEATS, repeats)?;
        if repeats <= 1.0 {
            return Ok(());
        }
        self.at(Branch::Repeats);
        self.set(field::REPEAT_COUNT, repeats)?;
        let mode = match self.skill.repeat_mode.as_deref() {
            Some(b"NONE") => Mode::None,
            Some(b"AVERAGE") => Mode::Average,
            _ => Mode::Other,
        };
        if mode == Mode::None {
            return Ok(());
        }
        let average = mode == Mode::Average;
        if average {
            self.at(Branch::RepeatAverage);
        }
        let cfg = Some(self.place.cfg);
        for of in self.found(INC, cfg, name::REPEAT_AREA_OF_EFFECT)? {
            self.at(Branch::RepeatArea);
            let mut value = of.value;
            if average {
                value = (value.num()? * (repeats - 1.0) / repeats).into();
            }
            self.copy(name::AREA_OF_EFFECT, value, &of, of.flags, of.keywords)?;
        }
        for (kind, from, to, branch) in [
            (
                INC,
                name::REPEAT_FINAL_AREA_OF_EFFECT,
                name::AREA_OF_EFFECT,
                Branch::RepeatFinalArea,
            ),
            (
                INC,
                name::REPEAT_PER_REPEAT_AREA_OF_EFFECT,
                name::AREA_OF_EFFECT,
                Branch::RepeatPerRepeatArea,
            ),
            (
                BASE,
                name::REPEAT_FINAL_DOUBLE_DAMAGE_CHANCE,
                name::DOUBLE_DAMAGE_CHANCE,
                Branch::RepeatFinalDouble,
            ),
        ] {
            for of in self.found(kind, cfg, from)? {
                self.at(branch);
                let mut value = of.value;
                let per_repeat = matches!(branch, Branch::RepeatPerRepeatArea);
                if per_repeat {
                    value = (value.num()? * (repeats - 1.0)).into();
                }
                if average {
                    value = (value.num()? / if per_repeat { 2.0 } else { repeats }).into();
                }
                self.copy(to, value, &of, of.flags, of.keywords)?;
            }
        }
        self.repeat_damage(repeats, average)?;
        let trap = self.skill_flag(field::SKILL_TRAP)? || self.skill_flag(field::SKILL_MINE)?;
        if trap {
            self.at(Branch::RepeatTrap);
            let value = (repeats - 1.0) * 100.0;
            self.add(name::DPS, MORE, value, source::REPEAT_COUNT, 0)?;
        }
        Ok(())
    }
    fn repeat_damage(&mut self, repeats: f64, average: bool) -> Step {
        let cfg = Some(self.place.cfg);
        let mut final_total = 1.0;
        let mut total = 0.0;
        for of in self.found(MORE, cfg, name::REPEAT_FINAL_DAMAGE)? {
            self.at(Branch::RepeatFinalDamage);
            let mut value = of.value.num()?;
            final_total *= 1.0 + value / 100.0;
            total += value;
            if average {
                if self.flag_any(name::ONLY_FINAL_REPEAT)? {
                    self.at(Branch::RepeatFinalWhole);
                } else {
                    value /= repeats;
                }
            }
            self.copy(name::DAMAGE, value, &of, of.flags, of.keywords)?;
        }
        for of in self.found(MORE, cfg, name::REPEAT_PER_REPEAT_DAMAGE)? {
            self.at(Branch::RepeatPerRepeat);
            let own = of.value.num()?;
            let mut value = own * (repeats - 1.0);
            if average {
                if final_total != 1.0 {
                    self.at(Branch::RepeatPerRepeatFinal);
                    // The repeats without the last, then the last with its own
                    // multiplier, over the average of the other multipliers
                    value = ((100.0 + own * (repeats - 2.0) / 2.0) * (repeats - 1.0)
                        + (100.0 + own * (repeats - 1.0)) * final_total)
                        / (repeats + total / 100.0)
                        - 100.0;
                } else {
                    value /= 2.0;
                }
            }
            self.copy(name::DAMAGE, value, &of, of.flags, of.keywords)?;
        }
        let mut last = None;
        let final_total = total;
        for (number, repeat) in [2.0, 3.0, 4.0].into_iter().zip(RepeatNumber::ALL) {
            let numbered = name::REPEAT_DAMAGE[repeat];
            if number > repeats {
                break;
            } else if average {
                for of in self.found(MORE, cfg, numbered)? {
                    self.at(Branch::RepeatNumberedAverage);
                    total += of.value.num()?;
                    last = Some(of);
                }
            } else if number == repeats {
                self.at(Branch::RepeatNumberedLast);
                self.copy_all(MORE, cfg, numbered, name::DAMAGE)?;
            }
        }
        if let Some(of) = last.filter(|_| average) {
            self.at(Branch::RepeatNumberedMod);
            let value = (total / repeats + 100.0) / (1.0 + final_total / repeats / 100.0) - 100.0;
            self.copy(name::DAMAGE, value, &of, of.flags, of.keywords)?;
        }
        if self.flag_any(name::FINAL_REPEAT_SUMS_DAMAGE)? {
            for of in self.found(FLAG, cfg, name::FINAL_REPEAT_SUMS_DAMAGE)? {
                self.at(Branch::RepeatSums);
                let value = (100.0 * repeats + final_total) / (1.0 + final_total / 100.0) - 100.0;
                let new = Found { kind: MORE, ..of };
                self.copy(name::DAMAGE, value, &new, new.flags, new.keywords)?;
            }
        }
        Ok(())
    }

    /// Spellslinger and Blade Blast of Dagger Detonation
    fn weapon_to_spells(
        &mut self,
        percent: Field,
        kind: &[u8],
        source: Source,
        [both, main, off]: [Branch; 3],
    ) -> Step {
        let percent = self.skill_data(percent)?;
        if !percent.truthy() {
            return Ok(());
        }
        let part = percent.num()? / 100.0;
        let hands = [self.weapon_is(0, kind)?, self.weapon_is(1, kind)?];
        match hands {
            [true, true] => {
                self.at(both);
                self.add_weapon_to_spells(source, |own, field| {
                    Ok((own.weapon(0, field)? + own.weapon(1, field)?) / 2.0 * part)
                })
            }
            [false, false] => Ok(()),
            [is_main, _] => {
                let hand = usize::from(!is_main);
                self.at(if is_main { main } else { off });
                self.add_weapon_to_spells(source, |own, field| Ok(own.weapon(hand, field)? * part))
            }
        }
    }

    /// calcCrossbowAmmoStats and its results
    fn crossbow_ammo(&mut self) -> Step {
        let mods = self.place.mods;
        let bolts = name::CROSSBOW_BOLT_COUNT;
        let count = if let Some(ammo) = self.place.ammo {
            self.at(Branch::Ammo);
            let rows = self.calc.view().flat(ammo.0);
            let rows = rows.ok_or(Refuse::Unsupported("baseSkillModList is not a ModList"))?;
            // Replacing a modifier needs the store.
            let rows = rows.to_vec();
            let binding = self.calc.binding;
            let known = [bolts, name::RELOAD_SPEED].map(|name| binding.name(name));
            for row in rows {
                let of = self.calc.row(row);
                let Some(at) = known.iter().position(|&name| name == of.name) else {
                    continue;
                };
                self.at(Branch::AmmoRow);
                let name = [bolts, name::RELOAD_SPEED][at];
                let new = Mod::new(name, of.kind, of.value, From::Row(row));
                self.calc.replace_mod(mods, new)?;
            }
            self.state.ammo_cost = self.skill.ammo_has_cost.0.truthy();
            self.sum(bolts)?
        } else {
            self.at(Branch::AmmoMissing);
            let name = self.skill_name()?.to_vec();
            let source = From::Built(self.calc.intern(&name));
            self.calc
                .replace_mod(mods, Mod::new(bolts, BASE, 1.0, source))?;
            max(self.sum(bolts)?, 1.0)
        };
        let base = self.calc.out(self.place.weapons[0], field::RELOAD_TIME)?;
        let time = match base.truthy() {
            true => (base.num()? / self.mod_with(&[name::RELOAD_SPEED, name::SPEED])?).into(),
            false => Value::Nil,
        };
        self.set_data(field::SKILL_BOLT_COUNT, count)?;
        self.set_data(field::SKILL_RELOAD_TIME, time)
    }

    /// getSkillNameFromFlag(skillModList, flag) or "Support"
    fn seal_name(&self, flag: Name) -> Step<From> {
        let rows = self
            .calc
            .tabulate(self.place.mods, Some(FLAG), None, &[flag])?;
        let row = rows.first().map(|&(_, row)| row);
        let row = row.filter(|&row| self.calc.row(row).source.is_some());
        let row = row.ok_or(Refuse::Raises("attempt to index 'sourceName'"))?;
        let known = self.place.seals.iter().find(|(seal, _)| *seal == row);
        let &(_, name) = known.ok_or(Refuse::Unsupported("seal without a packed name"))?;
        Ok(name.map_or(From::Text(source::SUPPORT), From::Built))
    }
    fn seals(&mut self) -> Step {
        if !self.is(self.skill.main_skill) {
            return Err(Refuse::Unsupported(
                "seals of a skill that is not the main one",
            ));
        }
        self.at(Branch::Seals);
        let mods = self.place.mods;
        let nil = Refuse::NilArithmetic;
        let cast_time = self.skill.cast_time.ok_or(nil)?;
        let frequency = name::SEAL_GAIN_FREQUENCY;
        let penalty = name::SEAL_REPEAT_PENALTY;
        let cast_speed = 1.0 / cast_time * self.mod_with(&[name::SPEED])?;
        let cooldown = cast_time * self.sum(frequency)? / self.mod_with(&[frequency])? / 100.0;
        self.set(field::SEAL_COOLDOWN, cooldown)?;
        let count = self.sum(name::SEAL_COUNT)?;
        self.set(field::SEAL_MAX, count)?;
        let time = cooldown * count;
        self.set(field::TIME_MAX_SEALS, time)?;
        if self.flag_any(name::DAMAGE_SEAL)? {
            self.at(Branch::DamageSeal);
            self.set(field::AVERAGE_BURST_HITS, count)?;
        }
        if self.flag_any(name::DAMAGE_SEAL)?
            && !self.skill_data(field::SKILL_HIT_TIME_OVERRIDE)?.truthy()
        {
            let source = self.seal_name(name::DAMAGE_SEAL)?;
            if self.flag_any(name::USE_MAX_UNLEASH)? {
                self.at(Branch::DamageSealMax);
                let empty = Some(self.place.literals.empty);
                for of in self.found(INC, empty, name::MAX_SEAL_CRIT)? {
                    self.at(Branch::DamageSealMaxCrit);
                    self.copy(name::CRIT_CHANCE, of.value, &of, of.flags, of.keywords)?;
                }
                let value = count * self.mod_with(&[penalty])? * 100.0;
                self.calc
                    .new_mod(mods, Mod::new(name::DPS, MORE, value, source))?;
                let hit_time = max(time, cast_speed * 1.1);
                self.set_data(field::SKILL_HIT_TIME_OVERRIDE, hit_time)?;
            } else {
                self.at(Branch::DamageSealRate);
                let rate = 1.0 / cooldown / (cast_speed * 1.1);
                let value = round_to(rate * self.mod_with(&[penalty])? * 100.0, 2);
                self.calc
                    .new_mod(mods, Mod::new(name::DPS, MORE, value, source))?;
            }
        }
        if self.flag_any(name::AREA_SEAL)? {
            let source = self.seal_name(name::AREA_SEAL)?;
            let area = (self.mod_with(&[penalty])? - 1.0) * 100.0;
            let value = if self.flag_any(name::USE_MAX_UNLEASH)? {
                self.at(Branch::AreaSealMax);
                count * area
            } else {
                self.at(Branch::AreaSealRate);
                round_to(1.0 / cooldown / cast_speed * area, 2)
            };
            self.calc
                .new_mod(mods, Mod::new(name::AREA_OF_EFFECT, INC, value, source))?;
            if self.flag_any(name::USE_MAX_UNLEASH)? {
                let hit_time = max(time, cast_speed * 1.1);
                self.set_data(field::SKILL_HIT_TIME_OVERRIDE, hit_time)?;
            }
        }
        Ok(())
    }

    /// Damage gained as or converted to a random element
    fn random_damage(&mut self) -> Step {
        use Damage::{Cold, Fire, Lightning, Physical};
        let (mods, cfg) = (self.place.mods, Some(self.place.cfg));
        let names = [
            name::PHYSICAL_DAMAGE_GAIN_AS_RANDOM,
            name::PHYSICAL_DAMAGE_CONVERT_TO_RANDOM,
            name::PHYSICAL_DAMAGE_GAIN_AS_COLD_OR_LIGHTNING,
            name::DAMAGE_GAIN_AS_RANDOM,
        ];
        if self.calc.sum(mods, BASE, cfg, &names)? <= 0.0 {
            return Ok(());
        }
        self.set_flag(field::SKILL_RANDOM_PHYS, true)?;
        let mode = self.skill.phys_mode.as_deref().unwrap_or(b"AVERAGE");
        let average = mode == b"AVERAGE";
        let (gain, convert) = (&name::DAMAGE_GAIN_AS[Physical], &name::CONVERT[Physical]);
        let any = &name::ANY_DAMAGE_GAIN_AS;
        let elements = [Fire, Cold, Lightning];
        for (from, to, branch) in [
            (names[3], elements.map(|to| any[to]), Branch::RandomAny),
            (
                names[0],
                elements.map(|to| gain[to]),
                Branch::RandomPhysical,
            ),
            (
                names[1],
                elements.map(|to| convert[to]),
                Branch::RandomConvert,
            ),
        ] {
            for of in self.found(BASE, cfg, from)? {
                self.at(branch);
                let third = of.value.num()? / 3.0;
                if average {
                    self.at(Branch::RandomAverage);
                    for name in to {
                        self.copy(name, third, &of, of.flags, of.keywords)?;
                    }
                } else {
                    let (name, branch) = match mode {
                        b"FIRE" => (to[0], Branch::RandomFire),
                        b"COLD" => (to[1], Branch::RandomCold),
                        b"LIGHTNING" => (to[2], Branch::RandomLightning),
                        _ => continue,
                    };
                    self.at(branch);
                    self.copy(name, of.value, &of, of.flags, of.keywords)?;
                }
            }
        }
        for of in self.found(BASE, cfg, names[2])? {
            self.at(Branch::RandomColdLightning);
            let half = of.value.num()? / 2.0;
            match mode {
                b"AVERAGE" | b"FIRE" => {
                    self.copy(gain[Cold], half, &of, of.flags, of.keywords)?;
                    self.copy(gain[Lightning], half, &of, of.flags, of.keywords)?;
                }
                b"COLD" => self.copy(gain[Cold], of.value, &of, of.flags, of.keywords)?,
                b"LIGHTNING" => {
                    self.copy(gain[Lightning], of.value, &of, of.flags, of.keywords)?;
                }
                _ => {}
            }
        }
        self.at(Branch::RandomGain);
        Ok(())
    }

    fn momentum(&mut self) -> Step {
        if !self.flag_any(name::SUPPORTED_BY_MOMENTUM)? {
            return Ok(());
        }
        let db = self.place.mod_db;
        let stacks = [name::MULTIPLIER_MOMENTUM_STACKS];
        let most = self.sum(name::MOMENTUM_STACKS_MAX)?;
        let extra = self.sum(name::MOMENTUM_STACKS_EXTRA)?;
        let config = From::Text(source::CONFIG);
        let known = self.calc.has_mod(db, BASE, None, &stacks)?;
        if most > 0.0 {
            let combat = Tags::Of(self.place.combat);
            if !known {
                self.at(Branch::MomentumNew);
                let value = min((most + extra) / 2.0, most);
                let new = Mod::new(stacks[0], BASE, value, config);
                self.calc.new_mod(
                    db,
                    Mod {
                        tags: combat,
                        ..new
                    },
                )?;
            } else if self.calc.sum(db, BASE, None, &stacks)? > most {
                self.at(Branch::MomentumCapped);
                let new = Mod::new(stacks[0], BASE, most, config);
                self.calc.replace_mod(
                    db,
                    Mod {
                        tags: combat,
                        ..new
                    },
                )?;
            }
        } else if known {
            self.at(Branch::MomentumNone);
            self.calc
                .replace_mod(db, Mod::new(stacks[0], BASE, 0.0, config))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_types_are_in_the_order_of_their_keys() {
        let keys = OffenceSkill::keys("skill_types");
        let expected = TYPES
            .iter()
            .map(|name| format!("skill.skillTypes[SkillType.{name}]"));
        assert!(expected.eq(keys.iter().map(|key| key.to_string())));
    }
}
