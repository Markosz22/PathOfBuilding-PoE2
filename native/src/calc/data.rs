//! Everything the ported code reads from tables other than modifier stores,
//! exported from the live Lua tables by src/Modules/NativeData.lua.
//!
//! A key is the Lua expression that the calculation itself evaluates, and this
//! file is the only list of them: the exporter compiles it. Every value has one
//! accepted type. Anything else refuses the export with its key, and no value
//! has a default here. A slice adds the keys that it reads.
use super::names::{Ailment, Category, Key, Slot};
use crate::store::{Load, Value, bytes};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;

const VERSION: u32 = 1;
const STATIC_MAGIC: u32 = u32::from_le_bytes(*b"PBDS");
const BUILD_MAGIC: u32 = u32::from_le_bytes(*b"PBDB");
const SKILL_MAGIC: u32 = u32::from_le_bytes(*b"PBDK");

/// (name, type, digits)
type Digits = (Box<[u8]>, Box<[u8]>, f64);

/// A value as Lua sent it
#[derive(Debug, PartialEq)]
enum Raw {
    Nil,
    Bool(bool),
    Num(f64),
    Text(Box<[u8]>),
    List(Vec<Box<[u8]>>),
    Numbers(Vec<f64>),
    Precision(Vec<Digits>),
    /// Another type, by name
    Other(Box<[u8]>),
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Load<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(len).ok_or("truncated buffer")?;
        self.0 = tail;
        Ok(head)
    }
    fn u32(&mut self) -> Load<u32> {
        let (head, tail) = self.0.split_first_chunk().ok_or("truncated buffer")?;
        self.0 = tail;
        Ok(u32::from_le_bytes(*head))
    }
    fn f64(&mut self) -> Load<f64> {
        let (head, tail) = self.0.split_first_chunk().ok_or("truncated buffer")?;
        self.0 = tail;
        Ok(f64::from_le_bytes(*head))
    }
    fn text(&mut self) -> Load<Box<[u8]>> {
        let len = self.u32()? as usize;
        let padded = self.take(len.div_ceil(4) * 4)?;
        Ok(padded[..len].into())
    }
    /// Every element takes at least one word, which bounds the allocation.
    fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> Load<T>) -> Load<Vec<T>> {
        let n = self.u32()? as usize;
        if n > self.0.len() / 4 {
            return Err("truncated buffer");
        }
        (0..n).map(|_| read(self)).collect()
    }
    fn raw(&mut self) -> Load<Raw> {
        Ok(match self.u32()? {
            0 => Raw::Nil,
            1 => Raw::Bool(false),
            2 => Raw::Bool(true),
            3 => Raw::Num(self.f64()?),
            4 => Raw::Text(self.text()?),
            5 => Raw::List(self.list(Self::text)?),
            6 => Raw::Precision(self.list(|r| Ok((r.text()?, r.text()?, r.f64()?)))?),
            7 => Raw::Other(self.text()?),
            8 => Raw::Numbers(self.list(Self::f64)?),
            _ => return Err("unknown value kind"),
        })
    }
}

pub(super) fn put_u32(out: &mut Vec<u8>, word: usize) {
    out.extend((word as u32).to_le_bytes());
}
pub(super) fn put_text(out: &mut Vec<u8>, text: &[u8]) {
    put_u32(out, text.len());
    out.extend(text);
    out.resize(out.len().next_multiple_of(4), 0);
}

impl Raw {
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Raw::Nil => put_u32(out, 0),
            Raw::Bool(x) => put_u32(out, 1 + usize::from(*x)),
            Raw::Num(x) => {
                put_u32(out, 3);
                out.extend(x.to_le_bytes());
            }
            Raw::Text(text) => {
                put_u32(out, 4);
                put_text(out, text);
            }
            Raw::List(texts) => {
                put_u32(out, 5);
                put_u32(out, texts.len());
                texts.iter().for_each(|text| put_text(out, text));
            }
            Raw::Numbers(numbers) => {
                put_u32(out, 8);
                put_u32(out, numbers.len());
                numbers.iter().for_each(|x| out.extend(x.to_le_bytes()));
            }
            Raw::Precision(entries) => {
                put_u32(out, 6);
                put_u32(out, entries.len());
                for (name, kind, digits) in entries {
                    put_text(out, name);
                    put_text(out, kind);
                    out.extend(digits.to_le_bytes());
                }
            }
            Raw::Other(kind) => {
                put_u32(out, 7);
                put_text(out, kind);
            }
        }
    }
    fn describe(&self) -> String {
        match self {
            Raw::Nil => "nil".into(),
            Raw::Bool(x) => x.to_string(),
            Raw::Num(x) => x.to_string(),
            Raw::Text(_) => "a string".into(),
            Raw::List(_) | Raw::Numbers(_) | Raw::Precision(_) => "a table".into(),
            Raw::Other(kind) => String::from_utf8_lossy(kind).into(),
        }
    }
}

/// The type of one key
trait Cell: Sized {
    /// How NativeData.lua reads it: a scalar, a list or a precision table
    const KIND: char = 's';
    const EXPECTED: &'static str;
    fn from(raw: Raw) -> Result<Self, Raw>;
    fn raw(&self) -> Raw;
}

/// A number. Arithmetic on nil would raise in Lua.
impl Cell for f64 {
    const EXPECTED: &'static str = "a finite number";
    fn from(raw: Raw) -> Result<f64, Raw> {
        match raw {
            Raw::Num(x) if x.is_finite() => Ok(x),
            raw => Err(raw),
        }
    }
    fn raw(&self) -> Raw {
        Raw::Num(*self)
    }
}

/// A number that the Lua code tests with `or` first
impl Cell for Option<f64> {
    const EXPECTED: &'static str = "a finite number or nil";
    fn from(raw: Raw) -> Result<Option<f64>, Raw> {
        match raw {
            Raw::Nil => Ok(None),
            raw => <f64 as Cell>::from(raw).map(Some),
        }
    }
    fn raw(&self) -> Raw {
        self.map_or(Raw::Nil, Raw::Num)
    }
}

/// ModFlag values
impl Cell for i64 {
    const EXPECTED: &'static str = "a 53-bit integer";
    fn from(raw: Raw) -> Result<i64, Raw> {
        match raw {
            Raw::Num(x) if x.trunc() == x && x.abs() < 9_007_199_254_740_992.0 => Ok(x as i64),
            raw => Err(raw),
        }
    }
    fn raw(&self) -> Raw {
        Raw::Num(*self as f64)
    }
}

/// true, false or nil. False and nil stay apart, because outputs keep them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Flag(pub(crate) Value);
impl Cell for Flag {
    const EXPECTED: &'static str = "a boolean or nil";
    fn from(raw: Raw) -> Result<Flag, Raw> {
        match raw {
            Raw::Nil => Ok(Flag(Value::Nil)),
            Raw::Bool(x) => Ok(Flag(x.into())),
            raw => Err(raw),
        }
    }
    fn raw(&self) -> Raw {
        match self.0 {
            Value::Nil => Raw::Nil,
            value => Raw::Bool(value.truthy()),
        }
    }
}

impl Cell for Option<Box<[u8]>> {
    const EXPECTED: &'static str = "a string or nil";
    fn from(raw: Raw) -> Result<Self, Raw> {
        match raw {
            Raw::Nil => Ok(None),
            Raw::Text(text) => Ok(Some(text)),
            raw => Err(raw),
        }
    }
    fn raw(&self) -> Raw {
        self.clone().map_or(Raw::Nil, Raw::Text)
    }
}

/// The slot name. `Slot` is in the order of resourceSlots.
impl Cell for Slot {
    const EXPECTED: &'static str = "an armour slot";
    fn from(raw: Raw) -> Result<Slot, Raw> {
        let known = |slot: &Slot| matches!(&raw, Raw::Text(text) if **text == *Slot::TEXTS[slot.at()].as_bytes());
        Slot::ALL.into_iter().find(known).ok_or(raw)
    }
    fn raw(&self) -> Raw {
        Raw::Text(Slot::TEXTS[self.at()].as_bytes().into())
    }
}

/// configInput.enemyDamageType. nil is Average.
impl Cell for Option<Category> {
    const EXPECTED: &'static str = "an enemy damage type or nil";
    fn from(raw: Raw) -> Result<Self, Raw> {
        let known = |kind: &Category| matches!(&raw, Raw::Text(text) if **text == *Category::TEXTS[kind.at()].as_bytes());
        match &raw {
            Raw::Nil => Ok(None),
            _ => Category::ALL.into_iter().find(known).map(Some).ok_or(raw),
        }
    }
    fn raw(&self) -> Raw {
        self.map_or(Raw::Nil, |kind| {
            Raw::Text(Category::TEXTS[kind.at()].as_bytes().into())
        })
    }
}

/// Ailments in the order of a Lua list
impl Cell for Vec<Ailment> {
    const KIND: char = 'l';
    const EXPECTED: &'static str = "a list of known ailments";
    fn from(raw: Raw) -> Result<Self, Raw> {
        let find = |text: &[u8]| {
            let mut all = Ailment::ALL.into_iter();
            all.find(|ailment| Ailment::TEXTS[ailment.at()].as_bytes() == text)
        };
        let list = match &raw {
            Raw::List(texts) => texts.iter().map(|text| find(text)).collect(),
            _ => None,
        };
        list.ok_or(raw)
    }
    fn raw(&self) -> Raw {
        let text = |ailment: &Ailment| Ailment::TEXTS[ailment.at()].as_bytes().into();
        Raw::List(self.iter().map(text).collect())
    }
}

/// A list by number, such as a value per level
impl Cell for Vec<f64> {
    const KIND: char = 'd';
    const EXPECTED: &'static str = "a list of finite numbers";
    fn from(raw: Raw) -> Result<Self, Raw> {
        match raw {
            Raw::Numbers(list) if list.iter().all(|x| x.is_finite()) => Ok(list),
            raw => Err(raw),
        }
    }
    fn raw(&self) -> Raw {
        Raw::Numbers(self.clone())
    }
}

/// Texts in the order of a Lua list
impl Cell for Vec<Box<[u8]>> {
    const KIND: char = 'l';
    const EXPECTED: &'static str = "a list of strings";
    fn from(raw: Raw) -> Result<Self, Raw> {
        match raw {
            Raw::List(texts) => Ok(texts),
            raw => Err(raw),
        }
    }
    fn raw(&self) -> Raw {
        Raw::List(self.clone())
    }
}

/// data.highPrecisionMods
#[derive(Debug)]
pub(crate) struct Precision(pub(crate) Vec<Digits>);
impl Cell for Precision {
    const KIND: char = 'p';
    const EXPECTED: &'static str = "a table of digits by name and type";
    fn from(raw: Raw) -> Result<Precision, Raw> {
        match raw {
            Raw::Precision(list) if list.iter().all(|entry| entry.2.is_finite()) => {
                Ok(Precision(list))
            }
            raw => Err(raw),
        }
    }
    fn raw(&self) -> Raw {
        Raw::Precision(self.0.clone())
    }
}

/// One value, or one per pool
trait Entry: Sized {
    const KIND: char;
    fn read(r: &mut Reader, keys: &[&str]) -> Result<Self, String>;
    fn write(&self, out: &mut Vec<u8>);
}
impl<T: Cell> Entry for T {
    const KIND: char = T::KIND;
    fn read(r: &mut Reader, keys: &[&str]) -> Result<T, String> {
        let raw = r.raw().map_err(|why| format!("{}: {why}", keys[0]))?;
        let expected = T::EXPECTED;
        T::from(raw)
            .map_err(|raw| format!("{}: expected {expected}, got {}", keys[0], raw.describe()))
    }
    fn write(&self, out: &mut Vec<u8>) {
        self.raw().write(out);
    }
}
impl<T: Cell, const N: usize> Entry for [T; N] {
    const KIND: char = T::KIND;
    fn read(r: &mut Reader, keys: &[&str]) -> Result<[T; N], String> {
        let mut values = Vec::with_capacity(N);
        for key in keys {
            values.push(<T as Entry>::read(r, &[key])?);
        }
        values.try_into().map_err(|_| "wrong number of keys".into())
    }
    fn write(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|value| Entry::write(value, out));
    }
}

trait Block: Sized {
    /// Field, kind and keys
    const FIELDS: &'static [(&'static str, char, &'static [&'static str])];
    fn read(r: &mut Reader) -> Result<Self, String>;
    fn write(&self, out: &mut Vec<u8>);
    fn schema() -> String {
        let keys = Self::FIELDS
            .iter()
            .flat_map(|(_, kind, keys)| keys.iter().map(move |key| format!("{kind}{key}\n")));
        keys.collect()
    }
}

/// The skill whose cost calcCrossbowAmmoStats takes, or nil
macro_rules! ammo {
    () => {
        "(function() for _, s in ipairs(skill.actor.activeSkillList) do if s.skillTypes[SkillType.CrossbowAmmoSkill] and s.skillCfg.skillGem == skill.skillCfg.skillGem then return s end end end)()"
    };
}
macro_rules! cost {
    ($skill:expr, $resource:literal) => {
        concat!(
            "((",
            $skill,
            " or skill).activeEffect.grantedEffectLevel.cost or { }).",
            $resource
        )
    };
}

macro_rules! blocks {
    ($($(#[$doc:meta])* $block:ident {
        $($(#[$about:meta])* $field:ident: $type:ty = [$($key:expr),* $(,)?],)*
    })*) => {$(
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $block { $($(#[$about])* pub(crate) $field: $type,)* }
        impl Block for $block {
            const FIELDS: &'static [(&'static str, char, &'static [&'static str])] =
                &[$((stringify!($field), <$type as Entry>::KIND, &[$($key),*]),)*];
            fn read(r: &mut Reader) -> Result<$block, String> {
                Ok($block { $($field: Entry::read(r, &[$($key),*])?,)* })
            }
            fn write(&self, out: &mut Vec<u8>) {
                $(Entry::write(&self.$field, out);)*
            }
        }
    )*};
}
/// Whether an ailment scales with the damage of a type, as canDoAilment sees its default types
macro_rules! scales {
    ($table:literal, $ailment:literal, $kind:literal) => {
        concat!("data.", $table, ".", $ailment, ".ScalesFrom.", $kind)
    };
    ($table:literal, $ailment:literal, $kind:literal, lasting) => {
        concat!(
            scales!($table, $ailment, $kind),
            " or data.nonDamagingAilment.",
            $ailment,
            ".associatedType == \"",
            $kind,
            "\""
        )
    };
}

blocks! {
    /// The same for every build
    Static {
        armour_ratio: f64 = ["data.misc.ArmourRatio"],
        avoid_chance_cap: f64 = ["data.misc.AvoidChanceCap"],
        block_chance_cap: f64 = ["data.misc.BlockChanceCap"],
        damage_reduction_cap: f64 = ["data.misc.DamageReductionCap"],
        deflect_effect: f64 = ["data.misc.DeflectEffect"],
        deflection_chance_cap: f64 = ["data.misc.DeflectionChanceCap"],
        dodge_chance_cap: f64 = ["data.misc.DodgeChanceCap"],
        energy_shield_recharge_base: f64 = ["data.misc.EnergyShieldRechargeBase"],
        energy_shield_recharge_delay: f64 = ["data.misc.EnergyShieldRechargeDelay"],
        evade_chance_cap: f64 = ["data.misc.EvadeChanceCap"],
        low_pool_threshold: f64 = ["data.misc.LowPoolThreshold"],
        max_resist_cap: f64 = ["data.misc.MaxResistCap"],
        resist_floor: f64 = ["data.misc.ResistFloor"],
        suppression_chance_cap: f64 = ["data.misc.SuppressionChanceCap"],
        suppression_effect: f64 = ["data.misc.SuppressionEffect"],
        /// calcs.actionSpeedMod
        temporal_chains_effect_cap: f64 = ["data.misc.TemporalChainsEffectCap"],
        ailment_type_list: Vec<Ailment> = ["data.ailmentTypeList"],
        elemental_ailment_type_list: Vec<Ailment> = ["data.elementalAilmentTypeList"],
        non_elemental_ailment_type_list: Vec<Ailment> = ["data.nonElementalAilmentTypeList"],
        /// For More over rows that the calculation adds. Packed rows bring theirs.
        high_precision_mods: Precision = ["data.highPrecisionMods"],
        socket_priority_base: f64 = ["data.cursePriority.SocketPriorityBase"],
        curse_from_aura: f64 = ["data.cursePriority.CurseFromAura"],
        curse_from_equipment: f64 = ["data.cursePriority.CurseFromEquipment"],
        accuracy_per_dex_base: f64 = ["data.misc.AccuracyPerDexBase"],
        /// Magnitude of Shock. Tests want the field to have the name of its key.
        default: f64 = ["data.nonDamagingAilment.Shock.default"],
        transfiguration: f64 = ["data.misc.Transfiguration"],
        enemy_max_resist: f64 = ["data.misc.EnemyMaxResist"],
        freeze_threshold_modifier: f64 = ["data.gameConstants.FreezeThresholdModifier"],
        freeze_modifier_duration: f64 = ["data.gameConstants.FreezeModifierDuration"],
        freeze_duration: f64 = ["data.gameConstants.FreezeDuration"],
        server_tick_rate: f64 = ["data.misc.ServerTickRate"],
        accuracy_falloff_start: f64 = ["data.misc.AccuracyFalloffStart"],
        accuracy_falloff_end: f64 = ["data.misc.AccuracyFalloffEnd"],
        max_accuracy_range_penalty: f64 = ["data.misc.MaxAccuracyRangePenalty"],
        buff_expiration_slow_cap: f64 = ["data.misc.BuffExpirationSlowCap"],
        leech_dmg_cap: f64 = ["data.misc.LeechDmgCap"],
        attack: i64 = ["ModFlag.Attack"],
        bow: i64 = ["ModFlag.Bow"],
        cast: i64 = ["ModFlag.Cast"],
        claw: i64 = ["ModFlag.Claw"],
        dot: i64 = ["ModFlag.Dot"],
        hit: i64 = ["ModFlag.Hit"],
        melee: i64 = ["ModFlag.Melee"],
        projectile: i64 = ["ModFlag.Projectile"],
        spell: i64 = ["ModFlag.Spell"],
        sword: i64 = ["ModFlag.Sword"],
        impale_stored_damage_base: f64 = ["data.misc.ImpaleStoredDamageBase"],
        stun_base_duration: f64 = ["data.misc.StunBaseDuration"],
        enemy_stun_base_duration: f64 = ["data.misc.EnemyStunBaseDuration"],
        minion_base_stun_duration: f64 = ["data.misc.MinionBaseStunDuration"],
        physical_stun_mult: f64 = ["data.misc.PhysicalStunMult"],
        melee_stun_mult: f64 = ["data.misc.MeleeStunMult"],
        stun_base_mult: f64 = ["data.misc.StunBaseMult"],
        min_stun_chance_needed: f64 = ["data.misc.MinStunChanceNeeded"],
        ehp_calc_max_damage: f64 = ["data.misc.ehpCalcMaxDamage"],
        ehp_calc_max_iterations_to_calc: i64 = ["data.misc.ehpCalcMaxIterationsToCalc"],
        ehp_calc_speed_up: f64 = ["data.misc.ehpCalcSpeedUp"],
        max_hit_smoothing_passes: i64 = ["data.misc.maxHitSmoothingPasses"],
        ignite_percent_base: f64 = ["data.misc.IgnitePercentBase"],
        poison_percent_base: f64 = ["data.misc.PoisonPercentBase"],
        pvp_elemental1: f64 = ["data.misc.PvpElemental1"],
        pvp_elemental2: f64 = ["data.misc.PvpElemental2"],
        pvp_non_elemental1: f64 = ["data.misc.PvpNonElemental1"],
        pvp_non_elemental2: f64 = ["data.misc.PvpNonElemental2"],
        /// NOT64 of it is the keyword mask of buildDefenceEstimations' enemyCfg.
        match_all: i64 = ["KeywordFlag.MatchAll"],
        thorns: i64 = ["ModFlag.Thorns"],
        unarmed: i64 = ["ModFlag.Unarmed"],
        keyword_hit: i64 = ["KeywordFlag.Hit"],
        keyword_warcry: i64 = ["KeywordFlag.Warcry"],
        keyword_ignite: i64 = ["KeywordFlag.Ignite"],
        trap_trigger_radius_base: f64 = ["data.misc.TrapTriggerRadiusBase"],
        mine_detonation_radius_base: f64 = ["data.misc.MineDetonationRadiusBase"],
        mine_aura_radius_base: f64 = ["data.misc.MineAuraRadiusBase"],
        brand_attachment_range_base: f64 = ["data.misc.BrandAttachmentRangeBase"],
        companion_revival_time_base: f64 = ["data.misc.CompanionRevivalTimeBase"],
        minion_revival_time_base: f64 = ["data.misc.MinionRevivalTimeBase"],
        inevitable_crit_damage_bonus_per_reroll: f64 = ["data.inevitableCritDamageBonusPerReroll"],
        /// By enemyRarity: Normal, Rare and Unique
        culling_strike_normal_threshold: [f64; 3] = [
            "data.gameConstants.CullingStrikeNormalThreshold", "data.gameConstants.CullingStrikeRareThreshold",
            "data.gameConstants.CullingStrikeUniqueThreshold",
        ],
        neg_armour_dmg_bonus_cap: f64 = ["data.misc.NegArmourDmgBonusCap"],
        enemy_physical_damage_reduction_cap: f64 = ["data.misc.EnemyPhysicalDamageReductionCap"],
        leech_base_duration: f64 = ["data.misc.LeechBaseDuration"],
        monster_life_table: Vec<f64> = ["data.monsterLifeTable"],
        monster_ally_life_table: Vec<f64> = ["data.monsterAllyLifeTable"],
        /// By `Cost`
        cost_divisor: [f64; 17] = [
            r#"data.costs["Mana"].Divisor"#, r#"data.costs["Life"].Divisor"#,
            r#"data.costs["ES"].Divisor"#, r#"data.costs["Ward"].Divisor"#,
            r#"data.costs["Soul"].Divisor"#, r#"data.costs["Rage"].Divisor"#,
            r#"data.costs["ManaPercent"].Divisor"#, r#"data.costs["ESPercent"].Divisor"#,
            r#"data.costs["LifePercent"].Divisor"#, r#"data.costs["WardPercent"].Divisor"#,
            r#"data.costs["ManaPerMinute"].Divisor"#, r#"data.costs["ESPerMinute"].Divisor"#,
            r#"data.costs["LifePerMinute"].Divisor"#, r#"data.costs["WardPerMinute"].Divisor"#,
            r#"data.costs["ManaPercentPerMinute"].Divisor"#,
            r#"data.costs["ESPercentPerMinute"].Divisor"#,
            r#"data.costs["LifePercentPerMinute"].Divisor"#,
        ],
        monster_ailment_threshold_table: Vec<f64> = ["data.monsterAilmentThresholdTable"],
        monster_poise_threshold_table: Vec<f64> = ["data.monsterPoiseThresholdTable"],
        dot_dps_cap: f64 = ["data.misc.DotDpsCap"],
        chill_effect_multiplier: f64 = ["data.gameConstants.ChillEffectMultiplier"],
        base_flammability_duration: f64 = ["data.gameConstants.BaseFlammabilityDuration"],
        ailment: i64 = ["ModFlag.Ailment"],
        area: i64 = ["ModFlag.Area"],
        melee_hit: i64 = ["ModFlag.MeleeHit"],
        weapon1h: i64 = ["ModFlag.Weapon1H"],
        weapon_mask: i64 = ["ModFlag.WeaponMask"],
        keyword_ailment: i64 = ["KeywordFlag.Ailment"],
        keyword_mine: i64 = ["KeywordFlag.Mine"],
        keyword_trap: i64 = ["KeywordFlag.Trap"],
        /// By `Damage`
        keyword_dot: [i64; 5] = [
            "KeywordFlag.PhysicalDot", "KeywordFlag.LightningDot", "KeywordFlag.ColdDot", "KeywordFlag.FireDot",
            "KeywordFlag.ChaosDot",
        ],
        /// By `Dotting`
        keyword_dotting: [i64; 3] = ["KeywordFlag.Bleed", "KeywordFlag.Poison", "KeywordFlag.Ignite"],
        dotting_percent_base: [f64; 3] = [
            "data.misc.BleedPercentBase", "data.misc.PoisonPercentBase", "data.misc.IgnitePercentBase",
        ],
        dotting_duration_base: [f64; 3] = [
            "data.misc.BleedDurationBase", "data.misc.PoisonDurationBase", "data.misc.IgniteDurationBase",
        ],
        /// offence_ailment.rs has these types as constants and refuses others.
        dotting_damage_type: [Flag; 3] = [
            r#"data.defaultAilmentDamageTypes.Bleed.DamageType == "Physical""#,
            r#"data.defaultAilmentDamageTypes.Poison.DamageType == "Chaos""#,
            r#"data.defaultAilmentDamageTypes.Ignite.DamageType == "Fire""#,
        ],
        /// By `Poise`
        poise_damage_scale: [f64; 4] = [
            "data.gameConstants.FreezeDamageScale", "data.gameConstants.ElectrocuteDamageScale",
            "data.gameConstants.HeavyStunDamageScale", "data.gameConstants.PinDamageScale",
        ],
        /// Ignite and Shock
        ailment_chance_multiplier: [f64; 2] = [
            "data.gameConstants.IgniteChanceMultiplier", "data.gameConstants.ShockChanceMultiplier",
        ],
        /// Chill and Shock
        lasting_duration: [f64; 2] = ["data.nonDamagingAilment.Chill.duration", "data.nonDamagingAilment.Shock.duration"],
        chill_default: f64 = ["data.nonDamagingAilment.Chill.default"],
        lasting_max: [f64; 2] = ["data.nonDamagingAilment.Chill.max", "data.nonDamagingAilment.Shock.max"],
        satiation_base_maximum_life_plus_percent_per_stack: f64 = ["data.gameConstants.SatiationBaseMaximumLifePlusPercentPerStack"],
        satiation_base_percent_damage_gained_as_phys_per_stack: f64 = ["data.gameConstants.SatiationBasePercentDamageGainedAsPhysPerStack"],
        bloodwell_magnitude_per_charges_multiplier: f64 = ["data.gameConstants.BloodwellMagnitudePerChargesMultiplier"],
        base_rage_loss_delay_ms: f64 = ["data.gameConstants.BaseRageLossDelayMs"],
        base_rage_loss_per_minute: f64 = ["data.gameConstants.BaseRageLossPerMinute"],
        /// `Inflicted` by `Damage`
        ailment_scales_from: [Flag; 45] = [
            scales!("defaultAilmentDamageTypes", "Bleed", "Physical"), scales!("defaultAilmentDamageTypes", "Bleed", "Lightning"), scales!("defaultAilmentDamageTypes", "Bleed", "Cold"), scales!("defaultAilmentDamageTypes", "Bleed", "Fire"), scales!("defaultAilmentDamageTypes", "Bleed", "Chaos"),
            scales!("defaultAilmentDamageTypes", "Poison", "Physical"), scales!("defaultAilmentDamageTypes", "Poison", "Lightning"), scales!("defaultAilmentDamageTypes", "Poison", "Cold"), scales!("defaultAilmentDamageTypes", "Poison", "Fire"), scales!("defaultAilmentDamageTypes", "Poison", "Chaos"),
            scales!("defaultAilmentDamageTypes", "Ignite", "Physical"), scales!("defaultAilmentDamageTypes", "Ignite", "Lightning"), scales!("defaultAilmentDamageTypes", "Ignite", "Cold"), scales!("defaultAilmentDamageTypes", "Ignite", "Fire"), scales!("defaultAilmentDamageTypes", "Ignite", "Chaos"),
            scales!("defaultAilmentDamageTypes", "Chill", "Physical", lasting), scales!("defaultAilmentDamageTypes", "Chill", "Lightning", lasting), scales!("defaultAilmentDamageTypes", "Chill", "Cold", lasting), scales!("defaultAilmentDamageTypes", "Chill", "Fire", lasting), scales!("defaultAilmentDamageTypes", "Chill", "Chaos", lasting),
            scales!("defaultAilmentDamageTypes", "Shock", "Physical", lasting), scales!("defaultAilmentDamageTypes", "Shock", "Lightning", lasting), scales!("defaultAilmentDamageTypes", "Shock", "Cold", lasting), scales!("defaultAilmentDamageTypes", "Shock", "Fire", lasting), scales!("defaultAilmentDamageTypes", "Shock", "Chaos", lasting),
            scales!("buildupTypes", "Freeze", "Physical", lasting), scales!("buildupTypes", "Freeze", "Lightning", lasting), scales!("buildupTypes", "Freeze", "Cold", lasting), scales!("buildupTypes", "Freeze", "Fire", lasting), scales!("buildupTypes", "Freeze", "Chaos", lasting),
            scales!("buildupTypes", "Electrocute", "Physical"), scales!("buildupTypes", "Electrocute", "Lightning"), scales!("buildupTypes", "Electrocute", "Cold"), scales!("buildupTypes", "Electrocute", "Fire"), scales!("buildupTypes", "Electrocute", "Chaos"),
            scales!("buildupTypes", "HeavyStun", "Physical"), scales!("buildupTypes", "HeavyStun", "Lightning"), scales!("buildupTypes", "HeavyStun", "Cold"), scales!("buildupTypes", "HeavyStun", "Fire"), scales!("buildupTypes", "HeavyStun", "Chaos"),
            scales!("buildupTypes", "Pin", "Physical"), scales!("buildupTypes", "Pin", "Lightning"), scales!("buildupTypes", "Pin", "Cold"), scales!("buildupTypes", "Pin", "Fire"), scales!("buildupTypes", "Pin", "Chaos"),
        ],
        /// Not read again. A renamed skill type would otherwise look like a skill
        /// without it, because `skillTypes[nil]` is nil.
        skill_types: [i64; 35] = [
            "SkillType.HasReservation", "SkillType.IsBlasphemy", "SkillType.MultipleReservation",
            "SkillType.ReservationBecomesCost", "SkillType.SummonsTotem", "SkillType.Attack",
            "SkillType.Barrageable", "SkillType.Channel", "SkillType.CreatesCompanion",
            "SkillType.CrossbowAmmoSkill", "SkillType.CrossbowSkill", "SkillType.Grenade",
            "SkillType.Instant", "SkillType.NonRepeatable", "SkillType.Retaliation",
            "SkillType.Spell", "SkillType.Triggered",
            "SkillType.ProjectileNumber", "SkillType.MeleeSingleTarget", "SkillType.Aura",
            "SkillType.AppliesCurse", "SkillType.Mark", "SkillType.PerfectTiming",
            "SkillType.Warcry", "SkillType.Link", "SkillType.GeneratesRemnants",
            "SkillType.IceCrystal", "SkillType.Vaal", "SkillType.DetonatesAfterTime",
            "SkillType.Melee", "SkillType.Slam", "SkillType.UsableWhileMoving",
            "SkillType.ChillingArea", "SkillType.NonHitChill", "SkillType.RemoteMined",
        ],
    }
    Env {
        mode_effective: Flag = ["env.mode_effective"],
        ehp_unlucky_worst_of: Option<f64> = ["env.configInput.EHPUnluckyWorstOf"],
        condition_low_energy_shield: Flag = ["env.configInput.conditionLowEnergyShield"],
        condition_low_life: Flag = ["env.configInput.conditionLowLife"],
        disable_ehp_gain_on_block: Flag = ["env.configInput.DisableEHPGainOnBlock"],
        pvp_scaling: Flag = ["env.configInput.PvpScaling"],
        enemy_multiplier_pvp_damage: Option<f64> = ["env.configInput.enemyMultiplierPvpDamage"],
        enemy_speed: Option<f64> = ["env.configInput.enemySpeed"],
        placeholder_enemy_speed: Option<f64> = ["env.configPlaceholder.enemySpeed"],
        level: f64 = ["env.player.level"],
        /// buildDefenceEstimations. Another text is refused.
        enemy_damage_type: Option<Category> = ["env.configInput.enemyDamageType"],
        enemy_crit_chance: Option<f64> = ["env.configInput.enemyCritChance"],
        placeholder_enemy_crit_chance: Option<f64> = ["env.configPlaceholder.enemyCritChance"],
        enemy_crit_damage: Option<f64> = ["env.configInput.enemyCritDamage"],
        placeholder_enemy_crit_damage: Option<f64> = ["env.configPlaceholder.enemyCritDamage"],
        /// In the order of dmgTypeList, through tonumber as Lua reads them. The
        /// placeholders of a normal enemy are empty strings.
        enemy_damage: [Option<f64>; 5] = [
            "tonumber(env.configInput.enemyPhysicalDamage)", "tonumber(env.configInput.enemyLightningDamage)", "tonumber(env.configInput.enemyColdDamage)", "tonumber(env.configInput.enemyFireDamage)", "tonumber(env.configInput.enemyChaosDamage)",
        ],
        enemy_pen: [Option<f64>; 5] = [
            "tonumber(env.configInput.enemyPhysicalPen)", "tonumber(env.configInput.enemyLightningPen)", "tonumber(env.configInput.enemyColdPen)", "tonumber(env.configInput.enemyFirePen)", "tonumber(env.configInput.enemyChaosPen)",
        ],
        enemy_overwhelm: [Option<f64>; 5] = [
            "tonumber(env.configInput.enemyPhysicalOverwhelm)", "tonumber(env.configInput.enemyLightningOverwhelm)", "tonumber(env.configInput.enemyColdOverwhelm)", "tonumber(env.configInput.enemyFireOverwhelm)", "tonumber(env.configInput.enemyChaosOverwhelm)",
        ],
        placeholder_enemy_damage: [Option<f64>; 5] = [
            "tonumber(env.configPlaceholder.enemyPhysicalDamage)", "tonumber(env.configPlaceholder.enemyLightningDamage)", "tonumber(env.configPlaceholder.enemyColdDamage)", "tonumber(env.configPlaceholder.enemyFireDamage)", "tonumber(env.configPlaceholder.enemyChaosDamage)",
        ],
        placeholder_enemy_pen: [Option<f64>; 5] = [
            "tonumber(env.configPlaceholder.enemyPhysicalPen)", "tonumber(env.configPlaceholder.enemyLightningPen)", "tonumber(env.configPlaceholder.enemyColdPen)", "tonumber(env.configPlaceholder.enemyFirePen)", "tonumber(env.configPlaceholder.enemyChaosPen)",
        ],
        /// Upstream reads these keys: "enemy"..damageType.."enemyOverwhelm", with
        /// "enemy" twice. The configuration sets enemyPhysicalOverwhelm, so the
        /// placeholder is never found. Ported as upstream has it.
        placeholder_enemy_overwhelm: [Option<f64>; 5] = [
            "tonumber(env.configPlaceholder.enemyPhysicalenemyOverwhelm)", "tonumber(env.configPlaceholder.enemyLightningenemyOverwhelm)", "tonumber(env.configPlaceholder.enemyColdenemyOverwhelm)", "tonumber(env.configPlaceholder.enemyFireenemyOverwhelm)", "tonumber(env.configPlaceholder.enemyChaosenemyOverwhelm)",
        ],
        /// Of the main skill, for calcs.triggers. getSkillFlags takes the set of the
        /// Calcs tab in its mode.
        disable: Flag = [
            r#"(env.mode == "CALCS" and env.player.mainSkill.activeEffect.statSetCalcs or env.player.mainSkill.activeEffect.statSet or { skillFlags = { } }).skillFlags.disable"#,
        ],
        has_trigger_config: Flag = ["calcs.hasTriggerConfig(env.player.mainSkill)"],
        /// Nil also without triggeredBy
        energy_per_cast_time_ms: Option<f64> = [
            "env.player.mainSkill.triggeredBy and env.player.mainSkill.skillData.energyPerCastTimeMs",
        ],
    }
    /// The item in one of the resourceSlots
    ArmourItem {
        slot: Slot = ["slot"],
        armour_data: Flag = ["item and item.armourData and true"],
        /// GetArmourDataValue in the order of resourceTypes
        base: [f64; 6] = [
            r#"item and item.armourData and item:GetArmourDataValue("Armour", env.player.level) or 0"#,
            r#"item and item.armourData and item:GetArmourDataValue("Evasion", env.player.level) or 0"#,
            r#"item and item.armourData and item:GetArmourDataValue("EnergyShield", env.player.level) or 0"#,
            r#"item and item.armourData and item:GetArmourDataValue("Life", env.player.level) or 0"#,
            r#"item and item.armourData and item:GetArmourDataValue("Mana", env.player.level) or 0"#,
            r#"item and item.armourData and item:GetArmourDataValue("Ward", env.player.level) or 0"#,
        ],
        block_chance: f64 = ["item and item.armourData and item.armourData.BlockChance or 0"],
    }
    /// What the reservation reads from a skill of env.player.activeSkillList.
    /// Three values are for POOLS: Life, Mana and Spirit.
    ActiveSkill {
        active_in_weapon_set: Flag = ["skill.actor == env.player or skill.skillData.reservesInAllWeaponSets"],
        has_reservation: Flag = ["skill.skillTypes[SkillType.HasReservation]"],
        is_blasphemy: Flag = ["skill.skillTypes[SkillType.IsBlasphemy]"],
        multiple_reservation: Flag = ["skill.skillTypes[SkillType.MultipleReservation]"],
        reservation_becomes_cost: Flag = ["skill.skillTypes[SkillType.ReservationBecomesCost]"],
        summons_totem: Flag = ["skill.skillTypes[SkillType.SummonsTotem]"],
        supported_by_autoexertion: Flag = ["skill.skillData.SupportedByAutoexertion"],
        skill_name: Option<Box<[u8]>> = ["skill.skillCfg.skillName"],
        src_instance: Flag = ["skill.activeEffect.srcInstance and true"],
        display_effect: Flag = [
            "skill.activeEffect.srcInstance and skill.activeEffect.srcInstance.displayEffect and true",
        ],
        minion: Flag = ["skill.minion and true"],
        companion_reservation: Option<f64> = ["skill.minion and skill.minion.minionData.companionReservation"],
        spectre_reservation: Option<f64> = ["skill.minion and skill.minion.minionData.spectreReservation"],
        reservation_flat: [Option<f64>; 3] = [
            "skill.skillData.lifeReservationFlat", "skill.skillData.manaReservationFlat",
            "skill.skillData.spiritReservationFlat",
        ],
        reservation_percent: [Option<f64>; 3] = [
            "skill.skillData.lifeReservationPercent", "skill.skillData.manaReservationPercent",
            "skill.skillData.spiritReservationPercent",
        ],
        /// From grantedEffectLevel, where the skill data has none
        level_flat: [Option<f64>; 3] = [
            "skill.activeEffect.grantedEffectLevel.lifeReservationFlat",
            "skill.activeEffect.grantedEffectLevel.manaReservationFlat",
            "skill.activeEffect.grantedEffectLevel.spiritReservationFlat",
        ],
        level_percent: [Option<f64>; 3] = [
            "skill.activeEffect.grantedEffectLevel.lifeReservationPercent",
            "skill.activeEffect.grantedEffectLevel.manaReservationPercent",
            "skill.activeEffect.grantedEffectLevel.spiritReservationPercent",
        ],
        has_cost: Flag = ["skill.activeEffect.grantedEffectLevel.cost and true"],
        /// Life and Mana
        cost: [Option<f64>; 2] = [
            "skill.activeEffect.grantedEffectLevel.cost and skill.activeEffect.grantedEffectLevel.cost.Life",
            "skill.activeEffect.grantedEffectLevel.cost and skill.activeEffect.grantedEffectLevel.cost.Mana",
        ],
        /// Number of keys of supportEffect.isSupporting, nil without that table
        supporting: Option<f64> = [
            "count(skill.activeEffect.srcInstance and skill.activeEffect.srcInstance.supportEffect and skill.activeEffect.srcInstance.supportEffect.isSupporting)",
        ],
        blasphemy_flat: [Option<f64>; 3] = [
            "skill.skillData.blasphemyReservationFlatLife", "skill.skillData.blasphemyReservationFlatMana",
            "skill.skillData.blasphemyReservationFlatSpirit",
        ],
        /// For Enduring Legacy with a supportEffect.isSupporting: "1" for each skill of the list that it
        /// supports, else "0"
        enduring_legacy: Option<Box<[u8]>> = [
            r#"(function() local from = skill.activeEffect.srcInstance local supported = from and from.nameSpec == "Enduring Legacy" and from.supportEffect and from.supportEffect.isSupporting if not supported then return nil end local list = { } for i, other in ipairs(env.player.activeSkillList) do list[i] = supported[other.activeEffect.srcInstance] and "1" or "0" end return table.concat(list) end)()"#,
        ],
        enduring_legacy_flat: [Option<f64>; 3] = [
            "skill.skillData.enduringLegacyReservationFlatLife", "skill.skillData.enduringLegacyReservationFlatMana",
            "skill.skillData.enduringLegacyReservationFlatSpirit",
        ],
        flat_forced: [Option<f64>; 3] = [
            "skill.skillData.LifeReservationFlatForced", "skill.skillData.ManaReservationFlatForced",
            "skill.skillData.SpiritReservationFlatForced",
        ],
        percent_forced: [Option<f64>; 3] = [
            "skill.skillData.LifeReservationPercentForced", "skill.skillData.ManaReservationPercentForced",
            "skill.skillData.SpiritReservationPercentForced",
        ],
        /// Before the calculation. It leaves them alone if nothing is reserved.
        reserved_base: [Option<f64>; 3] = [
            "skill.skillData.LifeReservedBase", "skill.skillData.ManaReservedBase",
            "skill.skillData.SpiritReservedBase",
        ],
        reserved_percent: [Option<f64>; 3] = [
            "skill.skillData.LifeReservedPercent", "skill.skillData.ManaReservedPercent",
            "skill.skillData.SpiritReservedPercent",
        ],
        active_mine_count: Option<f64> = ["skill.activeMineCount"],
        active_stage_count: Option<f64> = ["skill.activeStageCount"],
        /// The first result. It depends on the socket group alone.
        active_skill_count: f64 = ["calcs.getActiveSkillCount(skill)"],
        /// grantedEffect.modSource of each entry of effectList. An entry without
        /// one becomes false, which refuses the export.
        effect_sources: Vec<Box<[u8]>> = [
            "(function(list) for i, effect in ipairs(skill.effectList or { }) do list[i] = effect.grantedEffect.modSource or false end return list end)({ })",
        ],
    }
    /// What calcs.offence reads from its skill and the build, captured at its
    /// entry. skillData, skillFlags and the weapons are frames, not values here.
    OffenceSkill {
        mode_effective: Flag = ["env.mode_effective"],
        mode_buffs: Flag = ["env.mode_buffs"],
        mode_combat: Flag = ["env.mode_combat"],
        /// The CALCS mode and breakdowns stay in Lua.
        breakdown: Flag = [r#"env.mode == "CALCS" or skill.actor.breakdown ~= nil"#],
        /// env.player.mainSkill receives the seal modifiers.
        main_skill: Flag = ["skill == env.player.mainSkill"],
        parent: Flag = ["skill.actor.parent and true"],
        repeat_mode: Option<Box<[u8]>> = ["env.configInput.repeatMode"],
        phys_mode: Option<Box<[u8]>> = ["env.configInput.physMode"],
        ruthless_support_mode: Option<Box<[u8]>> = ["env.configInput.ruthlessSupportMode"],
        initial_func: Flag = ["skill.activeEffect.grantedEffect.initialFunc and true"],
        pre_skill_type_func: Flag = ["skill.activeEffect.grantedEffect.preSkillTypeFunc and true"],
        pre_damage_func: Flag = ["skill.activeEffect.grantedEffect.preDamageFunc and true"],
        pre_dot_func: Flag = ["skill.activeEffect.grantedEffect.preDotFunc and true"],
        /// Upstream still asks for this skill of Path of Exile 1.
        summons_skeletons: Flag = [r#"skill.activeEffect.grantedEffect.name == "Summon Skeletons""#],
        name: Option<Box<[u8]>> = ["skill.activeEffect.grantedEffect.name"],
        cast_time: Option<f64> = ["skill.activeEffect.grantedEffect.castTime"],
        base_multiplier: Option<f64> = ["skill.activeEffect.grantedEffectLevel.baseMultiplier"],
        /// Supports by gem colour. One without a gem raises when they are counted.
        supports: [f64; 4] = [
            "count(skill.supportList, function(s) return s.gemData and s.gemData.grantedEffect.color == 1 end)",
            "count(skill.supportList, function(s) return s.gemData and s.gemData.grantedEffect.color == 2 end)",
            "count(skill.supportList, function(s) return s.gemData and s.gemData.grantedEffect.color == 3 end)",
            "count(skill.supportList, function(s) return not s.gemData end)",
        ],
        /// A weapon in the main hand, rather than unarmed values
        weapon_item: Flag = [
            r#"skill.actor.itemList["Weapon 1"] and skill.actor.itemList["Weapon 1"].weaponData and skill.actor.itemList["Weapon 1"].weaponData[1] and true"#,
        ],
        /// weaponTypeInfo of both hands: known, melee and oneHand
        weapon_known: [Flag; 2] = [
            "env.data.weaponTypeInfo[skill.actor.weaponData1.type] and true",
            "env.data.weaponTypeInfo[skill.actor.weaponData2.type] and true",
        ],
        weapon_melee_one_hand: Flag = [
            "env.data.weaponTypeInfo[skill.actor.weaponData1.type] and env.data.weaponTypeInfo[skill.actor.weaponData1.type].melee and env.data.weaponTypeInfo[skill.actor.weaponData1.type].oneHand and true",
        ],
        weapon_range: [Option<f64>; 2] = ["skill.actor.weaponRange1", "skill.actor.weaponRange2"],
        /// By `Type` of offence.rs
        skill_types: [Flag; 32] = [
            "skill.skillTypes[SkillType.Attack]", "skill.skillTypes[SkillType.Barrageable]",
            "skill.skillTypes[SkillType.Channel]", "skill.skillTypes[SkillType.CreatesCompanion]",
            "skill.skillTypes[SkillType.CrossbowAmmoSkill]", "skill.skillTypes[SkillType.CrossbowSkill]",
            "skill.skillTypes[SkillType.Grenade]", "skill.skillTypes[SkillType.Instant]",
            "skill.skillTypes[SkillType.NonRepeatable]", "skill.skillTypes[SkillType.Retaliation]",
            "skill.skillTypes[SkillType.Spell]", "skill.skillTypes[SkillType.Triggered]",
            "skill.skillTypes[SkillType.ProjectileNumber]",
            "skill.skillTypes[SkillType.MeleeSingleTarget]", "skill.skillTypes[SkillType.Aura]",
            "skill.skillTypes[SkillType.HasReservation]",
            "skill.skillTypes[SkillType.ReservationBecomesCost]",
            "skill.skillTypes[SkillType.AppliesCurse]", "skill.skillTypes[SkillType.Mark]",
            "skill.skillTypes[SkillType.PerfectTiming]", "skill.skillTypes[SkillType.Warcry]",
            "skill.skillTypes[SkillType.Link]", "skill.skillTypes[SkillType.GeneratesRemnants]",
            "skill.skillTypes[SkillType.IceCrystal]", "skill.skillTypes[SkillType.Vaal]",
            "skill.skillTypes[SkillType.DetonatesAfterTime]",
            "skill.skillTypes[SkillType.Melee]", "skill.skillTypes[SkillType.Slam]",
            "skill.skillTypes[SkillType.UsableWhileMoving]",
            "skill.skillTypes[SkillType.ChillingArea]", "skill.skillTypes[SkillType.NonHitChill]",
            "skill.skillTypes[SkillType.RemoteMined]",
        ],
        minion: Flag = ["skill.minion and true"],
        minion_limit: Option<Box<[u8]>> = ["skill.minion and skill.minion.minionData.limit"],
        minion_type: Option<Box<[u8]>> = ["skill.minion and skill.minion.type"],
        cooldown_mode: Option<Box<[u8]>> = ["env.configInput.cooldownMode"],
        totem_life_mult: Option<f64> = ["env.data.totemLifeMult[skill.skillTotemId]"],
        enemy_level: Option<f64> = ["env.enemyLevel"],
        leech_resistance: Option<f64> = ["env.data.monsterLeechResistanceTable[env.enemyLevel]"],
        pvp_scaling: Flag = ["env.configInput.PvpScaling"],
        ee_ignore_hit_damage: Flag = ["env.configInput.EEIgnoreHitDamage"],
        ignore_reduction_mode: Option<Box<[u8]>> = ["env.configInput.ChanceToIgnoreEnemyPhysicalDamageReductionMode"],
        /// By `Damage`. A bleed asks for the resistance to physical damage.
        enemy_resist: [Option<f64>; 5] = [
            "env.configInput.enemyPhysicalResist", "env.configInput.enemyLightningResist",
            "env.configInput.enemyColdResist", "env.configInput.enemyFireResist", "env.configInput.enemyChaosResist",
        ],
        /// The enemy has the resistance of a party member, unless it has that of the player.
        party_resist: [Flag; 5] = [
            r#"env.partyMembers.modDB:Flag(nil, "EnemyPhysicalResistEqualToYours")"#,
            r#"env.partyMembers.modDB:Flag(nil, "EnemyLightningResistEqualToYours")"#,
            r#"env.partyMembers.modDB:Flag(nil, "EnemyColdResistEqualToYours")"#,
            r#"env.partyMembers.modDB:Flag(nil, "EnemyFireResistEqualToYours")"#,
            r#"env.partyMembers.modDB:Flag(nil, "EnemyChaosResistEqualToYours")"#,
        ],
        map_level_life_mult: Option<f64> = ["env.data.mapLevelLifeMult[env.enemyLevel]"],
        /// Whether the first ammo skill with its gem has a table of costs, which this skill inherits
        ammo_has_cost: Flag = [concat!("((", ammo!(), " or { activeEffect = { grantedEffectLevel = { } } }).activeEffect.grantedEffectLevel.cost) and true")],
        /// Whether that table and its own have an entry
        ammo_costs: Flag = [concat!("next((", ammo!(), " or skill).activeEffect.grantedEffectLevel.cost or { }) ~= nil")],
        own_costs: Flag = ["next(skill.activeEffect.grantedEffectLevel.cost or { }) ~= nil"],
        /// Costs of the skill and of the first ammo skill with its gem, by `Cost`
        cost: [Option<f64>; 17] = [
            cost!("skill", "Mana"), cost!("skill", "Life"), cost!("skill", "ES"),
            cost!("skill", "Ward"), cost!("skill", "Soul"), cost!("skill", "Rage"),
            cost!("skill", "ManaPercent"), cost!("skill", "ESPercent"),
            cost!("skill", "LifePercent"), cost!("skill", "WardPercent"),
            cost!("skill", "ManaPerMinute"), cost!("skill", "ESPerMinute"),
            cost!("skill", "LifePerMinute"), cost!("skill", "WardPerMinute"),
            cost!("skill", "ManaPercentPerMinute"), cost!("skill", "ESPercentPerMinute"),
            cost!("skill", "LifePercentPerMinute"),
        ],
        ammo_cost: [Option<f64>; 17] = [
            cost!(ammo!(), "Mana"), cost!(ammo!(), "Life"), cost!(ammo!(), "ES"),
            cost!(ammo!(), "Ward"), cost!(ammo!(), "Soul"), cost!(ammo!(), "Rage"),
            cost!(ammo!(), "ManaPercent"), cost!(ammo!(), "ESPercent"),
            cost!(ammo!(), "LifePercent"), cost!(ammo!(), "WardPercent"),
            cost!(ammo!(), "ManaPerMinute"), cost!(ammo!(), "ESPerMinute"),
            cost!(ammo!(), "LifePerMinute"), cost!(ammo!(), "WardPerMinute"),
            cost!(ammo!(), "ManaPercentPerMinute"), cost!(ammo!(), "ESPercentPerMinute"),
            cost!(ammo!(), "LifePercentPerMinute"),
        ],
        mana_reservation_flat: Option<f64> = ["skill.activeEffect.grantedEffectLevel.manaReservationFlat"],
        mana_reservation_percent: Option<f64> = ["skill.activeEffect.grantedEffectLevel.manaReservationPercent"],
        precise_technique: Flag = [r#"env.keystonesAdded["Precise Technique"]"#],
        /// The unscaled damage of Facebreaker is for skills of one hand maces.
        one_hand_mace: Flag = [
            r#"skill.activeEffect.grantedEffect.weaponTypes and skill.activeEffect.grantedEffect.weaponTypes["One Hand Mace"]"#,
        ],
        ailment_mode: Option<Box<[u8]>> = ["env.configInput.ailmentMode"],
        fake_hit_ailment: Option<Box<[u8]>> = ["skill.fakeHitAilment"],
        /// doDecay of calcs.perform sets it before calcs.offence.
        /// It depends on modifiers, so a ranking has to calculate it for each candidate.
        decay_inflicted: Option<f64> = ["skill.decayInflicted"],
    }
}

/// One capture
#[derive(Debug)]
pub struct Build {
    pub(crate) env: Env,
    /// By `Slot`
    pub(crate) armour: [ArmourItem; Slot::ALL.len()],
    /// By position in activeSkillList
    pub(crate) skills: Vec<ActiveSkill>,
}

/// The keys of a message: one line each, with the kind in front
fn schema(part: u32) -> &'static str {
    static TEXTS: OnceLock<[String; 5]> = OnceLock::new();
    let texts = TEXTS.get_or_init(|| {
        [
            Static::schema(),
            Env::schema(),
            ArmourItem::schema(),
            ActiveSkill::schema(),
            OffenceSkill::schema(),
        ]
    });
    texts.get(part as usize).map_or("", String::as_str)
}

/// Checks the header and the keys, and returns the values.
fn open<'a>(data: &'a [u8], magic: u32, keys: &str) -> Result<Reader<'a>, String> {
    let mut r = Reader(data);
    if r.u32()? != magic {
        return Err("the buffer has the wrong magic".into());
    }
    let version = r.u32()?;
    if version != VERSION {
        return Err(format!("schema version {version}, expected {VERSION}"));
    }
    if r.u32()? as usize != data.len() {
        return Err("the buffer length does not match its header".into());
    }
    let sent = r.text()?;
    let sent = std::str::from_utf8(&sent).map_err(|_| "the keys are not text")?;
    if sent == keys {
        return Ok(r);
    }
    let (mut sent, mut keys) = (sent.lines(), keys.lines());
    loop {
        match (sent.next(), keys.next()) {
            (a, b) if a == b && a.is_some() => {}
            (_, Some(key)) => return Err(format!("{}: missing key", &key[1..])),
            (Some(key), None) => return Err(format!("{key}: unexpected key")),
            (None, None) => return Err("the key list is malformed".into()),
        }
    }
}
fn close(r: Reader) -> Result<(), String> {
    match r.0 {
        [] => Ok(()),
        _ => Err("the buffer has extra values".into()),
    }
}

impl Static {
    fn load(data: &[u8]) -> Result<Static, String> {
        let mut r = open(data, STATIC_MAGIC, schema(0))?;
        let values = Static::read(&mut r)?;
        close(r)?;
        Ok(values)
    }
}

impl Build {
    fn load(data: &[u8]) -> Result<Build, String> {
        let keys = [schema(1), schema(2), schema(3)].concat();
        let mut r = open(data, BUILD_MAGIC, &keys)?;
        let env = Env::read(&mut r)?;
        let mut armour = Vec::new();
        for slot in Slot::ALL {
            let item = ArmourItem::read(&mut r)?;
            if item.slot != slot {
                return Err(format!("slot: expected {}", Slot::TEXTS[slot.at()]));
            }
            armour.push(item);
        }
        let mut skills = Vec::new();
        for i in 1..=r.u32()? {
            let skill = ActiveSkill::read(&mut r);
            skills.push(skill.map_err(|why| format!("skill {i} {why}"))?);
        }
        close(r)?;
        let armour = armour.try_into().map_err(|_| "wrong number of slots")?;
        Ok(Build {
            env,
            armour,
            skills,
        })
    }
    fn write(&self, out: &mut Vec<u8>) {
        self.env.write(out);
        self.armour.iter().for_each(|item| item.write(out));
        put_u32(out, self.skills.len());
        self.skills.iter().for_each(|skill| skill.write(out));
    }
}

impl OffenceSkill {
    #[cfg(test)]
    pub(crate) fn keys(field: &str) -> &'static [&'static str] {
        let found = OffenceSkill::FIELDS.iter().find(|known| known.0 == field);
        found.expect("a field").2
    }
    fn load(data: &[u8]) -> Result<OffenceSkill, String> {
        let mut r = open(data, SKILL_MAGIC, schema(4))?;
        let skill = OffenceSkill::read(&mut r)?;
        close(r)?;
        Ok(skill)
    }
}

/// The first export of the process. All workers calculate with the same data.
static SHARED: OnceLock<Static> = OnceLock::new();

pub(crate) fn shared() -> Option<&'static Static> {
    SHARED.get()
}

fn share(values: Static) -> Result<(), String> {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    values.write(&mut new);
    SHARED.get_or_init(|| values).write(&mut old);
    if old == new {
        Ok(())
    } else {
        Err("static data differs from the first export of this process".into())
    }
}

// C interface

thread_local! {
    /// The text or the values of the last call on this thread
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn answer(len: &mut usize, text: Vec<u8>) -> *const u8 {
    OUT.with_borrow_mut(|out| {
        *out = text;
        *len = out.len();
        out.as_ptr()
    })
}
/// Null on success, otherwise the reason.
pub(crate) fn outcome(len: &mut usize, body: impl FnOnce() -> Result<(), String>) -> *const u8 {
    let result = catch_unwind(AssertUnwindSafe(body));
    match result.unwrap_or_else(|_| Err("the loader panicked".into())) {
        Ok(()) => std::ptr::null(),
        Err(why) => answer(len, why.into()),
    }
}

/// The keys of part 0 static, 1 env, 2 armour slot, 3 skill, 4 offence skill. Static text.
#[unsafe(no_mangle)]
pub extern "C" fn pob_data_schema(part: u32, len: &mut usize) -> *const u8 {
    let text = schema(part);
    *len = text.len();
    text.as_ptr()
}

/// Loads the static data. Returns null, or why not.
///
/// # Safety
/// `data` has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_data_static(
    data: *const u8,
    size: usize,
    len: &mut usize,
) -> *const u8 {
    // SAFETY: forwarded from the caller.
    let data = unsafe { bytes(data, size) };
    outcome(len, || Static::load(data).and_then(share))
}

/// Loads the data of a build. Returns null, or why not. On success `*out` owns
/// the build until pob_data_free.
///
/// # Safety
/// `data` has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_data_build(
    data: *const u8,
    size: usize,
    out: &mut *mut Build,
    len: &mut usize,
) -> *const u8 {
    *out = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let data = unsafe { bytes(data, size) };
    outcome(len, || {
        *out = Box::into_raw(Box::new(Build::load(data)?));
        Ok(())
    })
}

/// Loads what calcs.offence reads from one skill, like pob_data_build.
///
/// # Safety
/// `data` has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_data_skill(
    data: *const u8,
    size: usize,
    out: &mut *mut OffenceSkill,
    len: &mut usize,
) -> *const u8 {
    *out = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let data = unsafe { bytes(data, size) };
    outcome(len, || {
        *out = Box::into_raw(Box::new(OffenceSkill::load(data)?));
        Ok(())
    })
}

/// The values of a skill, encoded as its export.
#[unsafe(no_mangle)]
pub extern "C" fn pob_data_skill_values(skill: &OffenceSkill, len: &mut usize) -> *const u8 {
    let mut out = Vec::new();
    skill.write(&mut out);
    answer(len, out)
}

/// # Safety
/// `skill` is null or comes from pob_data_skill and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_data_skill_free(skill: *mut OffenceSkill) {
    if !skill.is_null() {
        // SAFETY: guaranteed by the caller.
        drop(unsafe { Box::from_raw(skill) });
    }
}

/// The values that Rust holds, encoded as the export: of a build, or the static
/// data if `build` is null. They stay valid until the thread's next pob_data call.
#[unsafe(no_mangle)]
pub extern "C" fn pob_data_values(build: Option<&Build>, len: &mut usize) -> *const u8 {
    let mut out = Vec::new();
    match build {
        Some(build) => build.write(&mut out),
        None => shared()
            .into_iter()
            .for_each(|values| values.write(&mut out)),
    }
    answer(len, out)
}

/// # Safety
/// `build` is null or comes from pob_data_build and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_data_free(build: *mut Build) {
    if !build.is_null() {
        // SAFETY: guaranteed by the caller.
        drop(unsafe { Box::from_raw(build) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::names::{
        CONVERTED, CostOutput, Damage, Dotting, Inflicted, POOLS, Poise, Resource,
    };

    /// A buffer with one valid value per key
    fn values(fields: &[(&str, char, &[&str])], out: &mut Vec<u8>) {
        for (field, kind, keys) in fields {
            for key in *keys {
                let raw = match (*kind, *field) {
                    ('l', _) => Raw::List(vec![b"Shock".as_slice().into()]),
                    ('d', _) => Raw::Numbers(vec![15.0, 20.5]),
                    ('p', _) => Raw::Precision(vec![]),
                    (_, "dotting_damage_type" | "ailment_scales_from") => Raw::Bool(true),
                    // A whole number
                    (_, "ehp_calc_max_iterations_to_calc" | "max_hit_smoothing_passes") => {
                        Raw::Num(8.0)
                    }
                    _ if key.starts_with("data.")
                        || key.starts_with("item and item.armourData and item") =>
                    {
                        Raw::Num(1.5)
                    }
                    _ if key.contains("Type.") && !key.contains("skillTypes")
                        || key.contains("Flag.") =>
                    {
                        Raw::Num(8.0)
                    }
                    (_, "level" | "active_skill_count" | "supports") => Raw::Num(2.0),
                    _ => Raw::Nil,
                };
                raw.write(out);
            }
        }
    }
    fn message(magic: u32, version: u32, keys: &str, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        [magic as usize, version as usize, 0]
            .into_iter()
            .for_each(|word| put_u32(&mut out, word));
        put_text(&mut out, keys.as_bytes());
        out.extend(body);
        let len = out.len() as u32;
        out[8..12].copy_from_slice(&len.to_le_bytes());
        out
    }
    fn build_keys() -> String {
        [schema(1), schema(2), schema(3)].concat()
    }
    fn build_body() -> Vec<u8> {
        let mut out = Vec::new();
        values(Env::FIELDS, &mut out);
        for slot in Slot::ALL {
            Cell::raw(&slot).write(&mut out);
            values(&ArmourItem::FIELDS[1..], &mut out);
        }
        put_u32(&mut out, 1);
        values(ActiveSkill::FIELDS, &mut out);
        out
    }

    #[test]
    fn writes_back_what_it_read() {
        let mut body = Vec::new();
        values(Static::FIELDS, &mut body);
        let data = message(STATIC_MAGIC, VERSION, schema(0), &body);
        let (mut out, loaded) = (Vec::new(), Static::load(&data).expect("valid"));
        loaded.write(&mut out);
        assert_eq!(out, body);
        let body = build_body();
        let data = message(BUILD_MAGIC, VERSION, &build_keys(), &body);
        let (mut out, loaded) = (Vec::new(), Build::load(&data).expect("valid"));
        loaded.write(&mut out);
        assert_eq!(out, body);
        let mut body = Vec::new();
        values(OffenceSkill::FIELDS, &mut body);
        let skill = message(SKILL_MAGIC, VERSION, schema(4), &body);
        let (mut out, loaded) = (Vec::new(), OffenceSkill::load(&skill).expect("valid"));
        loaded.write(&mut out);
        assert_eq!(out, body);
        // Slots are read by position.
        let boots = data
            .windows(12)
            .position(|at| at == b"\x05\0\0\0Boots\0\0\0");
        let at = boots.expect("a slot");
        let mut renamed = data.clone();
        renamed[at..at + 12].copy_from_slice(b"\x06\0\0\0Gloves\0\0");
        assert!(Build::load(&renamed).is_err_and(|why| why.starts_with("slot: expected")));
        // Nothing shorter or longer loads, and no damaged word panics.
        for len in 0..data.len() {
            let mut cut = data[..len].to_vec();
            if len >= 12 {
                cut[8..12].copy_from_slice(&(len as u32).to_le_bytes());
            }
            assert!(Build::load(&cut).is_err(), "{len} bytes");
        }
        assert!(
            Build::load(&message(
                BUILD_MAGIC,
                VERSION,
                &build_keys(),
                &[&body[..], &[0; 4]].concat()
            ))
            .is_err()
        );
        for at in (0..data.len()).step_by(4) {
            for word in [0, 3, 6, u32::MAX] {
                let mut bad = data.clone();
                bad[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
                let _ = Build::load(&bad);
            }
        }
    }

    #[test]
    fn refuses_other_keys_by_name() {
        let body = build_body();
        let load = |version, keys: &str| {
            Build::load(&message(BUILD_MAGIC, version, keys, &body)).expect_err("another schema")
        };
        let keys = build_keys();
        assert_eq!(load(VERSION + 1, &keys), "schema version 2, expected 1");
        let without = keys.replace("senv.player.level\n", "");
        assert_eq!(load(VERSION, &without), "env.player.level: missing key");
        let swapped = keys.replace(
            "senv.configInput.enemySpeed\nsenv.configPlaceholder.enemySpeed\n",
            "senv.configPlaceholder.enemySpeed\nsenv.configInput.enemySpeed\n",
        );
        assert_ne!(swapped, keys);
        assert_eq!(
            load(VERSION, &swapped),
            "env.configInput.enemySpeed: missing key"
        );
        assert_eq!(load(VERSION, &(keys + "sx\n")), "sx: unexpected key");
    }

    #[test]
    fn each_type_accepts_only_itself() {
        let raws = || {
            let text = |text: &[u8]| Raw::Text(text.into());
            let nan = Raw::Num(f64::NAN);
            let list = |text: &[u8]| Raw::List(vec![text.into()]);
            [
                Raw::Nil,
                Raw::Bool(false),
                Raw::Num(2.0),
                Raw::Num(0.5),
                nan,
                Raw::Num(f64::INFINITY),
                text(b"Boots"),
                text(b"5"),
                list(b"Shock"),
                list(b"Scorch"),
                Raw::Precision(vec![]),
                Raw::Precision(vec![(
                    b"A".as_slice().into(),
                    b"MORE".as_slice().into(),
                    f64::NAN,
                )]),
                Raw::Other(b"table".as_slice().into()),
                Raw::Numbers(vec![1.5]),
                Raw::Numbers(vec![f64::NAN]),
            ]
        };
        fn accepted<T: Cell>(raws: [Raw; 15]) -> Vec<usize> {
            let ok = raws.into_iter().map(T::from).enumerate();
            ok.filter(|(_, x)| x.is_ok()).map(|(i, _)| i).collect()
        }
        assert_eq!(accepted::<f64>(raws()), [2, 3]);
        assert_eq!(accepted::<Option<f64>>(raws()), [0, 2, 3]);
        assert_eq!(accepted::<i64>(raws()), [2]);
        assert_eq!(accepted::<Flag>(raws()), [0, 1]);
        assert_eq!(accepted::<Option<Box<[u8]>>>(raws()), [0, 6, 7]);
        assert_eq!(accepted::<Slot>(raws()), [6]);
        assert_eq!(accepted::<Option<Category>>(raws()), [0]);
        assert_eq!(accepted::<Vec<Ailment>>(raws()), [8]);
        assert_eq!(accepted::<Precision>(raws()), [10]);
        assert_eq!(accepted::<Vec<f64>>(raws()), [13]);
    }

    /// The write-back cannot see a field with another field's key.
    #[test]
    fn keys_belong_to_their_fields() {
        let plain = |text: &str| text.replace('_', "").to_lowercase();
        let named = |field: &str, key: &str| {
            let last = key.rsplit(['.', ' ']).next().unwrap_or(key);
            assert_eq!(plain(field), plain(last.trim_end_matches(']')), "{key}");
        };
        for (field, _, keys) in Static::FIELDS {
            if keys.len() > 1 {
                continue;
            }
            if let Some(chill) = field.strip_prefix("chill_").filter(|field| field.len() < 8) {
                assert_eq!(keys[0], format!("data.nonDamagingAilment.Chill.{chill}"));
            } else {
                named(field.trim_start_matches("keyword_"), keys[0]);
            }
        }
        // The other fields of a type or an ailment, with the texts of their enum in order
        // A test of offence.rs has the types of the skill. Nothing reads those of `Static`.
        let seen = std::cell::RefCell::new(vec!["skill_types"]);
        let ordered = |fields: &[(&str, char, &[&str])], field: &'static str, texts: &[String]| {
            seen.borrow_mut().push(field);
            let keys = fields.iter().find(|own| own.0 == field).unwrap().2;
            assert_eq!(keys.len(), texts.len(), "{field}");
            for (key, text) in keys.iter().zip(texts) {
                assert!(key.contains(text), "{field}: {key} is not for {text}");
            }
        };
        let made = |texts: &[&str], text: fn(&str) -> String| -> Vec<String> {
            texts.iter().map(|own| text(own)).collect()
        };
        let dots = made(Damage::TEXTS, |kind| format!(".{kind}Dot"));
        ordered(Static::FIELDS, "keyword_dot", &dots);
        let dotting = made(Dotting::TEXTS, str::to_owned);
        for (field, own) in [
            ("keyword_dotting", "Flag.{}"),
            ("dotting_percent_base", ".{}PercentBase"),
            ("dotting_duration_base", ".{}DurationBase"),
            ("dotting_damage_type", ".{}.DamageType"),
        ] {
            let texts: Vec<_> = dotting.iter().map(|text| own.replace("{}", text)).collect();
            ordered(Static::FIELDS, field, &texts);
        }
        let poise = made(Poise::TEXTS, |poise| format!(".{poise}DamageScale"));
        ordered(Static::FIELDS, "poise_damage_scale", &poise);
        let scaling = made(&["Ignite", "Shock"], str::to_owned);
        ordered(Static::FIELDS, "ailment_chance_multiplier", &scaling);
        for field in ["lasting_duration", "lasting_max"] {
            let last = field.trim_start_matches("lasting_");
            let lasting = ["Chill", "Shock"].map(|ailment| format!("{ailment}.{last}"));
            ordered(Static::FIELDS, field, &lasting);
        }
        let ranks = made(&["Normal", "Rare", "Unique"], |rank| {
            format!("CullingStrike{rank}Threshold")
        });
        ordered(Static::FIELDS, "culling_strike_normal_threshold", &ranks);
        let scales = Inflicted::TEXTS.iter().flat_map(|ailment| {
            let kinds = Damage::TEXTS.iter();
            kinds.map(move |kind| format!(".{ailment}.ScalesFrom.{kind}"))
        });
        let scales: Vec<_> = scales.collect();
        ordered(Static::FIELDS, "ailment_scales_from", &scales);
        let resists = made(Damage::TEXTS, |kind| format!("nemy{kind}Resist"));
        ordered(OffenceSkill::FIELDS, "enemy_resist", &resists);
        ordered(OffenceSkill::FIELDS, "party_resist", &resists);
        // The game data has costs per minute for the outputs per second.
        let minute = |cost: &str| cost.replace("PerSecond", "PerMinute");
        let resources: Vec<_> = CostOutput::TEXTS.iter().map(|cost| minute(cost)).collect();
        let costs: Vec<_> = resources
            .iter()
            .map(|cost| format!(r#"["{cost}"]"#))
            .collect();
        ordered(Static::FIELDS, "cost_divisor", &costs);
        let costs = resources
            .iter()
            .map(|cost| format!("cost or {{ }}).{cost}"));
        let costs: Vec<_> = costs.collect();
        ordered(OffenceSkill::FIELDS, "cost", &costs);
        ordered(OffenceSkill::FIELDS, "ammo_cost", &costs);
        let hands = made(&["1", "2"], |hand| format!("weaponData{hand}"));
        ordered(OffenceSkill::FIELDS, "weapon_known", &hands);
        let hands = made(&["1", "2"], |hand| format!("weaponRange{hand}"));
        ordered(OffenceSkill::FIELDS, "weapon_range", &hands);
        let colors = made(
            &["color == 1", "color == 2", "color == 3", "not s."],
            str::to_owned,
        );
        ordered(OffenceSkill::FIELDS, "supports", &colors);
        for (field, _, keys) in Static::FIELDS.iter().chain(OffenceSkill::FIELDS) {
            let known = keys.len() < 2 || seen.borrow().contains(field);
            assert!(known, "the order of the keys of {field} is not checked");
        }
        for (field, _, keys) in Env::FIELDS {
            let (own, table) = match field.strip_prefix("placeholder_") {
                Some(own) => (own, "env.configPlaceholder.enemy"),
                None => (*field, "env.configInput.enemy"),
            };
            if keys.len() == 1 {
                named(own, keys[0].trim_end_matches("(env.player.mainSkill)"));
                continue;
            }
            // One key per damage type, in order
            let kind = own.trim_start_matches("enemy_");
            for (key, damage) in keys.iter().zip(Damage::TEXTS) {
                let typo = *field == "placeholder_enemy_overwhelm";
                let kind = plain(kind);
                let kind = if typo { format!("enemy{kind}") } else { kind };
                let expected = format!("tonumber({table}{damage}{kind})");
                assert_eq!(key.to_lowercase(), expected.to_lowercase());
            }
        }
        for (field, _, keys) in &ActiveSkill::FIELDS[1..6] {
            named(field, keys[0]);
        }
        let order = |keys: &[&str], pools: &[Resource]| {
            assert_eq!(keys.len(), pools.len());
            for (key, pool) in keys.iter().zip(pools) {
                let text = Resource::TEXTS[pool.at()].to_lowercase();
                assert!(
                    key.to_lowercase().contains(&text),
                    "{key} is not for {text}"
                );
            }
        };
        for (field, _, keys) in ActiveSkill::FIELDS.iter().filter(|field| field.2.len() > 1) {
            order(
                keys,
                if *field == "cost" {
                    &POOLS[..2]
                } else {
                    &POOLS
                },
            );
        }
        order(ArmourItem::FIELDS[2].2, &CONVERTED);
    }
}
