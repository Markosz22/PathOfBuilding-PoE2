//! Every text that the ported Lua code writes down or builds, as a constant.
//! `damageType.."DamageConvertTo"..toType` is `CONVERT[from][to]`, so nothing is
//! concatenated, hashed or compared while calculating.
//!
//! A text has exactly one constant per list. Lua expressions for the families
//! are in native/audit/calc_names.py, which compares them for every index.
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::Index;
use std::sync::OnceLock;

/// An enum that a family is indexed by. The texts are in enum order.
pub(crate) trait Key: Copy {
    const TEXTS: &'static [&'static str];
    fn at(self) -> usize;
}

macro_rules! keys {
    ($($(#[$doc:meta])* $key:ident { $($item:ident = $text:literal,)* })*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub(crate) enum $key { $($item,)* }
        impl $key {
            pub(crate) const ALL: [$key; <$key as Key>::TEXTS.len()] = [$($key::$item,)*];
        }
        impl Key for $key {
            const TEXTS: &'static [&'static str] = &[$($text,)*];
            fn at(self) -> usize {
                self as usize
            }
        }
    )*};
}

keys! {
    /// In the order of dmgTypeList
    Damage {
        Physical = "Physical",
        Lightning = "Lightning",
        Cold = "Cold",
        Fire = "Fire",
        Chaos = "Chaos",
    }
    /// Name of the last repeat, from the second on
    RepeatNumber {
        One = "One",
        Two = "Two",
        Three = "Three",
    }
    Attribute {
        Str = "Str",
        Dex = "Dex",
        Int = "Int",
    }
    /// Pools and defences. Every Lua list has its own order, see the constants
    Resource {
        Life = "Life",
        Mana = "Mana",
        Spirit = "Spirit",
        EnergyShield = "EnergyShield",
        Armour = "Armour",
        Evasion = "Evasion",
        Ward = "Ward",
        Rage = "Rage",
    }
    /// The resources of the regeneration loop with their spelling in sources
    Regen {
        Mana = "Mana",
        Life = "Life",
        EnergyShield = "Energy Shield",
        Rage = "Rage",
        Ward = "Ward",
    }
    /// In the order of data.ailmentTypeList
    Ailment {
        Bleed = "Bleed",
        Poison = "Poison",
        Ignite = "Ignite",
        Chill = "Chill",
        Freeze = "Freeze",
        Shock = "Shock",
    }
    /// The ailments that deal damage over time, in the order of calcs.offence
    Dotting {
        Bleed = "Bleed",
        Poison = "Poison",
        Ignite = "Ignite",
    }
    /// The ailments without damage, in the order of `lasting_duration` and its like
    Lasting {
        Chill = "Chill",
        Shock = "Shock",
    }
    /// What fills the poise of an enemy, in the order of calcs.offence
    Poise {
        Freeze = "Freeze",
        Electrocute = "Electrocute",
        HeavyStun = "HeavyStun",
        Pin = "Pin",
    }
    /// All of them
    Inflicted {
        Bleed = "Bleed",
        Poison = "Poison",
        Ignite = "Ignite",
        Chill = "Chill",
        Shock = "Shock",
        Freeze = "Freeze",
        Electrocute = "Electrocute",
        HeavyStun = "HeavyStun",
        Pin = "Pin",
    }
    /// `ailment:lower()`, in the order of `Ailment`
    Lower {
        Bleed = "bleed",
        Poison = "poison",
        Ignite = "ignite",
        Chill = "chill",
        Freeze = "freeze",
        Shock = "shock",
    }
    /// The costs without one per second in the game data
    SpentAtOnce {
        Soul = "Soul",
        Rage = "Rage",
        WardPercent = "WardPercent",
    }
    /// ailmentTypeMod
    AilmentKind {
        Physical = "Physical",
        Chaos = "Chaos",
        Elemental = "Elemental",
    }
    /// In the order of resourceSlots
    Slot {
        Helmet = "Helmet",
        Gloves = "Gloves",
        Boots = "Boots",
        BodyArmour = "Body Armour",
        Weapon2 = "Weapon 2",
        Weapon3 = "Weapon 3",
    }
    Block {
        Attack = "BlockChance",
        Projectile = "ProjectileBlockChance",
        Spell = "SpellBlockChance",
        SpellProjectile = "SpellProjectileBlockChance",
    }
    /// The values of configInput.enemyDamageType, in the order of its list
    Category {
        Average = "Average",
        Untyped = "Untyped",
        DamageOverTime = "DamageOverTime",
        Melee = "Melee",
        Projectile = "Projectile",
        Spell = "Spell",
        SpellProjectile = "SpellProjectile",
    }
    /// hitSourceList
    HitSource {
        Attack = "Attack",
        Spell = "Spell",
    }
    /// costs.order
    Cost {
        Mana = "Mana",
        Life = "Life",
        Es = "ES",
        Ward = "Ward",
        Soul = "Soul",
        Rage = "Rage",
        ManaPercent = "ManaPercent",
        EsPercent = "ESPercent",
        LifePercent = "LifePercent",
        WardPercent = "WardPercent",
        ManaPerMinute = "ManaPerMinute",
        EsPerMinute = "ESPerMinute",
        LifePerMinute = "LifePerMinute",
        WardPerMinute = "WardPerMinute",
        ManaPercentPerMinute = "ManaPercentPerMinute",
        EsPercentPerMinute = "ESPercentPerMinute",
        LifePercentPerMinute = "LifePercentPerMinute",
    }
    /// The same in outputs, where a cost over time counts seconds
    CostOutput {
        Mana = "Mana",
        Life = "Life",
        Es = "ES",
        Ward = "Ward",
        Soul = "Soul",
        Rage = "Rage",
        ManaPercent = "ManaPercent",
        EsPercent = "ESPercent",
        LifePercent = "LifePercent",
        WardPercent = "WardPercent",
        ManaPerSecond = "ManaPerSecond",
        EsPerSecond = "ESPerSecond",
        LifePerSecond = "LifePerSecond",
        WardPerSecond = "WardPerSecond",
        ManaPercentPerSecond = "ManaPercentPerSecond",
        EsPercentPerSecond = "ESPercentPerSecond",
        LifePercentPerSecond = "LifePercentPerSecond",
    }
    /// The durations with an uptime
    DurationType {
        Duration = "Duration",
        Secondary = "DurationSecondary",
        Tertiary = "DurationTertiary",
        Aura = "AuraDuration",
        Reserve = "reserveDuration",
    }
    /// The keys of calcBuffRadius
    Aura {
        Presence = "Presence",
        Surrounded = "Surrounded",
    }
    /// The attacks that the ancestors boost
    Boost {
        FistOfWar = "FistOfWar",
        AncestralCall = "AncestralCall",
        Empowerment = "AncestralEmpowerment",
        Combined = "AncestralEmpowermentCombined",
    }
    /// pass.label without its space
    PassLabel {
        Main = "MainHand",
        Off = "OffHand",
        Skill = "Skill",
    }
    /// The flags in data.weaponTypeInfo
    Weapon {
        Axe = "Axe",
        Bow = "Bow",
        Claw = "Claw",
        Crossbow = "Crossbow",
        Dagger = "Dagger",
        Fishing = "Fishing",
        Flail = "Flail",
        Mace = "Mace",
        Quarterstaff = "Quarterstaff",
        Spear = "Spear",
        Staff = "Staff",
        Sword = "Sword",
        Talisman = "Talisman",
        Trap = "Trap",
        Unarmed = "Unarmed",
        Wand = "Wand",
    }
    /// The weapon slots of addWeaponBaseStats
    Hand {
        One = "1",
        Two = "2",
    }
}

/// resistTypeList
pub(crate) const RESIST_TYPES: [Damage; 4] =
    [Damage::Fire, Damage::Cold, Damage::Lightning, Damage::Chaos];
/// The pools of doActorLifeManaSpirit
pub(crate) const POOLS: [Resource; 3] = [Resource::Life, Resource::Mana, Resource::Spirit];
/// resourceTypes of convertResources
pub(crate) const CONVERTED: [Resource; 6] = [
    Resource::Armour,
    Resource::Evasion,
    Resource::EnergyShield,
    Resource::Life,
    Resource::Mana,
    Resource::Ward,
];
/// The regeneration loop
pub(crate) const REGENERATED: [Resource; 5] = [
    Resource::Mana,
    Resource::Life,
    Resource::EnergyShield,
    Resource::Rage,
    Resource::Ward,
];
/// recoupTypeList
pub(crate) const RECOUPED: [Resource; 3] = [Resource::Life, Resource::Mana, Resource::EnergyShield];

/// The constants of a family, indexed by one enum.
pub(crate) struct By<K, T, const N: usize>([T; N], PhantomData<fn(K)>);

impl<K: Key, T, const N: usize> Index<K> for By<K, T, N> {
    type Output = T;
    #[inline]
    fn index(&self, key: K) -> &T {
        &self.0[key.at()]
    }
}

/// One line of a list. `{}` stands for the texts of `keys`, in order.
pub(crate) struct Pattern {
    pub(crate) constant: &'static str,
    pub(crate) text: &'static str,
    pub(crate) keys: &'static [&'static [&'static str]],
}

impl Pattern {
    pub(crate) const fn len(&self) -> u32 {
        let (mut len, mut i) = (1, 0);
        while i < self.keys.len() {
            len *= self.keys[i].len();
            i += 1;
        }
        len as u32
    }
    /// Texts in index order: the last key changes fastest.
    fn expand(&self) -> Vec<String> {
        let mut texts = vec![self.text.to_owned()];
        for keys in self.keys {
            let fill = |text: &String| keys.iter().map(|key| text.replacen("{}", key, 1)).collect();
            texts = texts
                .iter()
                .flat_map(|text| -> Vec<_> { fill(text) })
                .collect();
        }
        texts
    }
}

/// The first index of each line, and the total.
const fn starts<const N: usize>(patterns: &[Pattern]) -> [u32; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < patterns.len() {
        out[i + 1] = out[i] + patterns[i].len();
        i += 1;
    }
    out
}

/// The texts of a list and the way back.
pub(crate) struct Texts {
    pub(crate) all: Vec<String>,
    index: HashMap<Vec<u8>, u32>,
}

impl Texts {
    fn new(patterns: &[Pattern]) -> Texts {
        let all: Vec<_> = patterns.iter().flat_map(Pattern::expand).collect();
        let index = all.iter().enumerate();
        Texts {
            index: index
                .map(|(i, text)| (text.clone().into_bytes(), i as u32))
                .collect(),
            all,
        }
    }
    pub(crate) fn find(&self, text: &[u8]) -> Option<u32> {
        self.index.get(text).copied()
    }
}

macro_rules! constant {
    ($id:ident $name:ident $start:expr;) => {
        pub(crate) const $name: $id = $id($start);
    };
    ($id:ident $name:ident $start:expr; $a:ident) => {
        pub(crate) static $name: By<$a, $id, { <$a as Key>::TEXTS.len() }> = $id::one($start);
    };
    ($id:ident $name:ident $start:expr; $a:ident $b:ident) => {
        pub(crate) static $name: By<
            $a,
            By<$b, $id, { <$b as Key>::TEXTS.len() }>,
            { <$a as Key>::TEXTS.len() },
        > = $id::two($start);
    };
}

macro_rules! names {
    ($(#[$doc:meta])* $module:ident $id:ident
        { $($name:ident $([$($key:ident)*])* = $text:literal;)* }
        alias { $($alias:ident = $of:ident[$of_key:ident::$item:ident];)* }
    ) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub(crate) struct $id(u32);

        #[allow(clippy::module_inception)]
        pub(crate) mod $module {
            use super::*;
            #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
            enum Line { $($name,)* }
            pub(crate) const PATTERNS: &[Pattern] = &[$(Pattern {
                constant: stringify!($name),
                text: $text,
                keys: &[$($(<$key as Key>::TEXTS,)*)*],
            },)*];
            const STARTS: [u32; PATTERNS.len() + 1] = starts(PATTERNS);
            /// Number of constants
            pub(crate) const COUNT: usize = STARTS[PATTERNS.len()] as usize;
            $(constant!($id $name STARTS[Line::$name as usize]; $($($key)*)*);)*
            $(pub(crate) const $alias: $id =
                $id(STARTS[Line::$of as usize] + $of_key::$item as u32);)*

            pub(crate) fn texts() -> &'static Texts {
                static TEXTS: OnceLock<Texts> = OnceLock::new();
                TEXTS.get_or_init(|| Texts::new(PATTERNS))
            }
        }

        impl $id {
            /// Lua's nil, also for `isElemental[elem] and "ElementalResist"`
            pub(crate) const NIL: $id = $id(u32::MAX);
            const fn one<K, const N: usize>(start: u32) -> By<K, $id, N> {
                let mut out = [$id(0); N];
                let mut i = 0;
                while i < N {
                    out[i] = $id(start + i as u32);
                    i += 1;
                }
                By(out, PhantomData)
            }
            const fn two<K, L, const M: usize, const N: usize>(
                start: u32,
            ) -> By<K, By<L, $id, M>, N> {
                let mut out = [const { $id::one::<L, M>(0) }; N];
                let mut i = 0;
                while i < N {
                    out[i] = $id::one(start + (i * M) as u32);
                    i += 1;
                }
                By(out, PhantomData)
            }
            /// A text that only the data knows, by its symbol. Do not use it for
            /// a text that has a constant: `find` tells them apart.
            pub(crate) const fn symbol(sym: u32) -> $id {
                if sym == u32::MAX {
                    return $id::NIL;
                }
                $id($module::COUNT as u32 + sym)
            }
            /// Every constant in index order
            pub(crate) fn constants() -> impl Iterator<Item = $id> {
                (0..$module::COUNT as u32).map($id)
            }
            pub(crate) fn find(sym: u32, text: &[u8]) -> $id {
                $module::texts().find(text).map_or($id::symbol(sym), $id)
            }
            #[inline]
            pub(crate) fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

names! {
    /// A modifier name
    name Name {
        // Attributes and pools
        MOVEMENT_SPEED = "MovementSpeed";
        ENERGY_SHIELD_RECHARGE_FASTER = "EnergyShieldRechargeFaster";
        STUN_THRESHOLD = "StunThreshold";
        AILMENT_THRESHOLD = "AilmentThreshold";
        AILMENT_THRESHOLD_FROM_ENERGY_SHIELD = "AilmentThresholdFromEnergyShield";
        ENEMY_SCORCH_CHANCE = "EnemyScorchChance";
        CRIT_ALWAYS_ALT_AILMENTS = "CritAlwaysAltAilments";
        NEVER_CRIT = "NeverCrit";
        IGNITE_CAN_SCORCH = "IgniteCanScorch";
        ENEMY_BRITTLE_CHANCE = "EnemyBrittleChance";
        ENEMY_SAP_CHANCE = "EnemySapChance";
        BUFF_EFFECT_ON_SELF = "BuffEffectOnSelf";
        SHRINE_BUFF_EFFECT = "ShrineBuffEffect";
        LESSER_MASSIVE_SHRINE = "LesserMassiveShrine";
        AREA_OF_EFFECT = "AreaOfEffect";
        LESSER_BRUTAL_SHRINE = "LesserBrutalShrine";
        DAMAGE = "Damage";
        ENEMY_STUN_DURATION = "EnemyStunDuration";
        ENEMY_KNOCKBACK_CHANCE = "EnemyKnockbackChance";
        DIAMOND_SHRINE = "DiamondShrine";
        CRIT_CHANCE = "CritChance";
        MASSIVE_SHRINE = "MassiveShrine";
        GIGANTIC = "Gigantic";
        DEVOTION = "Devotion";
        TRIBUTE = "Tribute";
        NO_ATTRIBUTE_BONUSES = "NoAttributeBonuses";
        DOUBLED_INHERENT_ATTRIBUTE_BONUSES = "DoubledInherentAttributeBonuses";
        NO_STRENGTH_ATTRIBUTE_BONUSES = "NoStrengthAttributeBonuses";
        NO_STR_BONUS_TO_LIFE = "NoStrBonusToLife";
        HALVES_LIFE_FROM_STRENGTH = "HalvesLifeFromStrength";
        NO_DEXTERITY_ATTRIBUTE_BONUSES = "NoDexterityAttributeBonuses";
        NO_DEX_BONUS_TO_ACCURACY = "NoDexBonusToAccuracy";
        ACCURACY = "Accuracy";
        DEX_ACC_BONUS_OVERRIDE = "DexAccBonusOverride";
        NO_INTELLIGENCE_ATTRIBUTE_BONUSES = "NoIntelligenceAttributeBonuses";
        NO_INT_BONUS_TO_MANA = "NoIntBonusToMana";
        MULTIPLIERENEMY_DISTANCE = "Multiplier:enemyDistance";
        SURROUNDED_MINIMUM = "SurroundedMinimum";
        FULL_LIFE_PERCENTAGE = "FullLifePercentage";
        CHAOS_INOCULATION = "ChaosInoculation";
        CONVERSION = "Conversion";
        CANNOT_HAVE_ES = "CannotHaveES";
        INFLICT_EXPOSURE = "InflictExposure";
        ATTRIBUTE[Attribute] = "{}";
        RESOURCE[Resource] = "{}";
        EXTRA[Resource] = "Extra{}";
        TOTAL[Resource] = "{}Total";
        CONVERT_TO[Resource][Resource] = "{}ConvertTo{}";
        RADIUS[Aura] = "{}Radius";
        AREA[Aura] = "{}Area";
        EXPOSURE_CHANCE[Damage] = "{}ExposureChance";
        CONDITION_CAN_APPLY_EXPOSURE[Damage] = "Condition:CanApply{}Exposure";
        ARMOUR_APPLIES_TO_DAMAGE_TAKEN[Damage] = "ArmourAppliesTo{}DamageTaken";
        // D-a: resistances, reservation, block
        MAX_BLOCK_CHANCE_MODS_APPLY_MAX_RESIST = "MaxBlockChanceModsApplyMaxResist";
        BLOCK_CHANCE_MAX = "BlockChanceMax";
        NIGHTGUARD = "Nightguard";
        RESERVED_NIGHTGUARD = "ReservedNightguard";
        ANCESTRAL_BOND = "AncestralBond";
        RESERVATION_MULTIPLIER = "ReservationMultiplier";
        MANA_COST_GAIN_AS_RESERVATION = "ManaCostGainAsReservation";
        LIFE_COST_GAIN_AS_RESERVATION = "LifeCostGainAsReservation";
        BLOOD_MAGIC_RESERVED = "BloodMagicReserved";
        LIFE_RESERVE_PERCENT_PER_SPIRIT = "LifeReservePercentPerSpirit";
        RESERVED = "Reserved";
        RESERVATION_EFFICIENCY = "ReservationEfficiency";
        MINION_FREE_SPIRIT_COUNT = "MinionFreeSpiritCount";
        HAS_UNCANCELLABLE_RESERVATION = "HasUncancellableReservation";
        EXTRA_AURA = "ExtraAura";
        DOUBLE_BODY_ARMOUR_DEFENCE = "DoubleBodyArmourDefence";
        UNBREAKABLE = "Unbreakable";
        IRON_REFLEXES = "IronReflexes";
        ELEMENTAL_RESIST_MAX_IS_HIGHEST_RESIST_MAX = "ElementalResistMaxIsHighestResistMax";
        BASE_BLOCK_CHANCE_MAX = "BaseBlockChanceMax";
        MAXIMUM_BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARENT = "MaximumBlockAttackChanceIsEqualToParent";
        MAXIMUM_BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARTY_MEMBER = "MaximumBlockAttackChanceIsEqualToPartyMember";
        REPLACE_SHIELD_BLOCK = "ReplaceShieldBlock";
        BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARENT = "BlockAttackChanceIsEqualToParent";
        BLOCK_ATTACK_CHANCE_IS_EQUAL_TO_PARTY_MEMBER = "BlockAttackChanceIsEqualToPartyMember";
        MAX_BLOCK_IF_NOT_BLOCKED_RECENTLY = "MaxBlockIfNotBlockedRecently";
        BLOCK_CHANCE = "BlockChance";
        PROJECTILE_BLOCK_CHANCE = "ProjectileBlockChance";
        SPELL_BLOCK_CHANCE_MAX_IS_BLOCK_CHANCE_MAX = "SpellBlockChanceMaxIsBlockChanceMax";
        BASE_SPELL_BLOCK_CHANCE_MAX = "BaseSpellBlockChanceMax";
        SPELL_BLOCK_CHANCE_MAX = "SpellBlockChanceMax";
        MAX_SPELL_BLOCK_IF_NOT_BLOCKED_RECENTLY = "MaxSpellBlockIfNotBlockedRecently";
        SPELL_BLOCK_CHANCE_IS_BLOCK_CHANCE = "SpellBlockChanceIsBlockChance";
        SPELL_BLOCK_CHANCE = "SpellBlockChance";
        PROJECTILE_SPELL_BLOCK_CHANCE = "ProjectileSpellBlockChance";
        CANNOT_BLOCK_ATTACKS = "CannotBlockAttacks";
        CANNOT_BE_BLOCKED = "CannotBeBlocked";
        CANNOT_BLOCK_SPELLS = "CannotBlockSpells";
        ELEMENTAL_DAMAGE_REDUCTION = "ElementalDamageReduction";
        ELEMENTAL_RESIST = "ElementalResist";
        ELEMENTAL_RESIST_MAX = "ElementalResistMax";
        TOTEM_ELEMENTAL_RESIST = "TotemElementalResist";
        TOTEM_ELEMENTAL_RESIST_MAX = "TotemElementalResistMax";
        MINIMUM_ACTION_SPEED = "MinimumActionSpeed";
        MAXIMUM_ACTION_SPEED_REDUCTION = "MaximumActionSpeedReduction";
        UNAFFECTED_BY_SLOWS = "UnaffectedBySlows";
        ACTION_SPEED = "ActionSpeed";
        TEMPORAL_CHAINS_ACTION_SPEED = "TemporalChainsActionSpeed";
        DAMAGE_REDUCTION[Damage] = "{}DamageReduction";
        DAMAGE_REDUCTION_MAX_OF[Damage] = "{}DamageReductionMax";
        DAMAGE_REDUCTION_WHEN_HIT[Damage] = "{}DamageReductionWhenHit";
        RESIST[Damage] = "{}Resist";
        RESIST_MAX[Damage] = "{}ResistMax";
        TOTEM_RESIST[Damage] = "Totem{}Resist";
        TOTEM_RESIST_MAX[Damage] = "Totem{}ResistMax";
        MAX_RES_CONVERT_TO[Damage][Damage] = "{}MaxResConvertTo{}";
        RES_CONVERT_TO[Damage][Damage] = "{}ResConvertTo{}";
        EXTRA_RESERVED[Resource] = "Extra{}Reserved";
        RESERVED_OF[Resource] = "{}Reserved";
        RESERVATION_EFFICIENCY_OF[Resource] = "{}ReservationEfficiency";
        LOW_PERCENTAGE[Resource] = "Low{}Percentage";
        GRANT_RESERVED_AS_AURA[Resource] = "GrantReserved{}AsAura";
        // D-b: resource conversion, evasion, suppression, dodge
        REDUCE_ENEMY_BLOCK = "reduceEnemyBlock";
        BLOCK_EFFECT = "BlockEffect";
        ARMOUR_APPLIES_TO_ENERGY_SHIELD_RECHARGE = "ArmourAppliesToEnergyShieldRecharge";
        IMPROVED_ARMOUR_APPLIES_TO_ENERGY_SHIELD_RECHARGE = "ImprovedArmourAppliesToEnergyShieldRecharge";
        ARMOUR_AND_EVASION = "ArmourAndEvasion";
        DEFENCES = "Defences";
        ENERGY_SHIELD_RECHARGE = "EnergyShieldRecharge";
        MOVEMENT_SPEED_APPLIES_TO_ENERGY_SHIELD_RECHARGE = "MovementSpeedAppliesToEnergyShieldRecharge";
        MANA_REGEN_APPLIES_TO_ENERGY_SHIELD_RECHARGE = "ManaRegenAppliesToEnergyShieldRecharge";
        LIFE_REGEN_APPLIES_TO_MANA_REGEN = "LifeRegenAppliesToManaRegen";
        ENERGY_SHIELD_INCREASED_BY_OVERCAPPED_COLD_RES = "EnergyShieldIncreasedByOvercappedColdRes";
        ENERGY_SHIELD_INCREASED_BY_UNCAPPED_COLD_RES = "EnergyShieldIncreasedByUncappedColdRes";
        ARMOUR_INCREASED_BY_UNCAPPED_FIRE_RES = "ArmourIncreasedByUncappedFireRes";
        ARMOUR_INCREASED_BY_OVERCAPPED_FIRE_RES = "ArmourIncreasedByOvercappedFireRes";
        EVASION_RATING_INCREASED_BY_UNCAPPED_COLD_RES = "EvasionRatingIncreasedByUncappedColdRes";
        EVASION_RATING_INCREASED_BY_UNCAPPED_LIGHTNING_RES = "EvasionRatingIncreasedByUncappedLightningRes";
        EVASION_RATING_INCREASED_BY_OVERCAPPED_COLD_RES = "EvasionRatingIncreasedByOvercappedColdRes";
        EVASION_RATING_INCREASED_BY_OVERCAPPED_LIGHTNING_RES = "EvasionRatingIncreasedByOvercappedLightningRes";
        AILMENT_THRESHOLD_INCREASED_BY_UNCAPPED_CHAOS_RES = "AilmentThresholdIncreasedByUncappedChaosRes";
        ENERGY_SHIELD_TO_WARD = "EnergyShieldToWard";
        CONVERT_ARMOUR_ES_TO_LIFE = "ConvertArmourESToLife";
        CONVERT_BODY_ARMOUR_ARMOUR_EVASION_TO_WARD = "ConvertBodyArmourArmourEvasionToWard";
        BODY_ARMOUR_ARMOUR_EVASION_TO_WARD_PERCENT = "BodyArmourArmourEvasionToWardPercent";
        ARMOUR_DEFENSE = "ArmourDefense";
        MELEE_EVASION = "MeleeEvasion";
        PROJECTILE_EVASION = "ProjectileEvasion";
        SPELL_EVASION = "SpellEvasion";
        SPELL_PROJECTILE_EVASION = "SpellProjectileEvasion";
        ARMOUR_ES_RECOVERY_CAP = "ArmourESRecoveryCap";
        EVASION_ES_RECOVERY_CAP = "EvasionESRecoveryCap";
        ENEMY_ACCURACY_DISTANCE_PENALTY = "EnemyAccuracyDistancePenalty";
        CANNOT_EVADE = "CannotEvade";
        CANNOT_BE_EVADED = "CannotBeEvaded";
        ALWAYS_EVADE = "AlwaysEvade";
        EVADE_CHANCE = "EvadeChance";
        HIT_CHANCE = "HitChance";
        EVADE_CHANCE_MAX = "EvadeChanceMax";
        MELEE_EVADE_CHANCE = "MeleeEvadeChance";
        PROJECTILE_EVADE_CHANCE = "ProjectileEvadeChance";
        SPELL_EVADE_CHANCE = "SpellEvadeChance";
        SPELL_PROJECTILE_EVADE_CHANCE = "SpellProjectileEvadeChance";
        UNLUCKY_EVADE = "UnluckyEvade";
        DEFLECTION_RATING = "DeflectionRating";
        EVASION_GAIN_AS_DEFLECTION = "EvasionGainAsDeflection";
        ARMOUR_GAIN_AS_DEFLECTION = "ArmourGainAsDeflection";
        DEFLECT_IS_LUCKY = "DeflectIsLucky";
        DEFLECT_EFFECT = "DeflectEffect";
        SPELL_SUPPRESSION_CHANCE = "SpellSuppressionChance";
        CONVERT_SPELL_SUPPRESSION_TO_SPELL_DODGE = "ConvertSpellSuppressionToSpellDodge";
        SPELL_DODGE_CHANCE = "SpellDodgeChance";
        SPELL_SUPPRESSION_EFFECT = "SpellSuppressionEffect";
        CANNOT_BE_SUPPRESSED = "CannotBeSuppressed";
        SPELL_SUPPRESSION_CHANCE_IS_LUCKY = "SpellSuppressionChanceIsLucky";
        SPELL_SUPPRESSION_CHANCE_IS_UNLUCKY = "SpellSuppressionChanceIsUnlucky";
        ATTACK_DODGE_CHANCE = "AttackDodgeChance";
        SPELL_DODGE_CHANCE_MAX = "SpellDodgeChanceMax";
        REDUCE_ENEMY_DODGE = "reduceEnemyDodge";
        CANNOT_BE_DODGED = "CannotBeDodged";
        DODGE_CHANCE_IS_UNLUCKY = "DodgeChanceIsUnlucky";
        SPEED = "Speed";
        CANNOT_BE_CONVERTED[Resource] = "{}CannotBeConverted";
        GAIN_AS[Resource][Resource] = "{}GainAs{}";
        REGEN[Resource] = "{}Regen";
        IS_LUCKY[Block] = "{}IsLucky";
        IS_UNLUCKY[Block] = "{}IsUnlucky";
        // D-c: recovery, avoidance, ailments on self
        FOUR_SECOND_RECOUP = "4SecondRecoup";
        CONDITION_ARCANE_SURGE = "Condition:ArcaneSurge";
        ARCANE_SURGE_EFFECT = "ArcaneSurgeEffect";
        ARCANE_SURGE_LIFE_REGEN = "ArcaneSurgeLifeRegen";
        ARCANE_SURGE_MANA_REGEN = "ArcaneSurgeManaRegen";
        ARCANE_SURGE_CAST_SPEED = "ArcaneSurgeCastSpeed";
        ARCANE_SURGE_DAMAGE = "ArcaneSurgeDamage";
        CANNOT_RECOVER_LIFE_OUTSIDE_LEECH = "CannotRecoverLifeOutsideLeech";
        ZEALOTS_OATH = "ZealotsOath";
        ENERGY_SHIELD_RECHARGE_APPLIES_TO_LIFE = "EnergyShieldRechargeAppliesToLife";
        NO_ENERGY_SHIELD_RECHARGE = "NoEnergyShieldRecharge";
        ENERGY_SHIELD_RECHARGE_BASE = "EnergyShieldRechargeBase";
        DAMAGE_REDUCTION_MAX = "DamageReductionMax";
        MOVEMENT_SPEED_EQUAL_HIGHEST_LINKED_PLAYERS = "MovementSpeedEqualHighestLinkedPlayers";
        MOVEMENT_SPEED_CANNOT_BE_BELOW_BASE = "MovementSpeedCannotBeBelowBase";
        BLIND = "Blind";
        BLIND_EFFECT = "BlindEffect";
        WEAPON_SWAP_SPEED = "WeaponSwapSpeed";
        LIFE_ON_BLOCK = "LifeOnBlock";
        LIFE_ON_SUPPRESS = "LifeOnSuppress";
        MANA_ON_BLOCK = "ManaOnBlock";
        WARD_ON_BLOCK = "WardOnBlock";
        ENERGY_SHIELD_ON_BLOCK = "EnergyShieldOnBlock";
        ENERGY_SHIELD_ON_SPELL_BLOCK = "EnergyShieldOnSpellBlock";
        ENERGY_SHIELD_ON_SUPPRESS = "EnergyShieldOnSuppress";
        AVOID_PROJECTILES_CHANCE = "AvoidProjectilesChance";
        AVOID_ALL_DAMAGE_FROM_HITS_CHANCE = "AvoidAllDamageFromHitsChance";
        BLIND_IMMUNE = "BlindImmune";
        AVOID_BLIND = "AvoidBlind";
        IMPALE_IMMUNE = "ImpaleImmune";
        AVOID_IMPALE = "AvoidImpale";
        CORRUPTED_BLOOD_IMMUNE = "CorruptedBloodImmune";
        MAIM_IMMUNE = "MaimImmune";
        HINDER_IMMUNE = "HinderImmune";
        KNOCKBACK_IMMUNE = "KnockbackImmune";
        SPELL_SUPPRESSION_APPLIES_TO_AILMENT_AVOIDANCE = "SpellSuppressionAppliesToAilmentAvoidance";
        SPELL_SUPPRESSION_APPLIES_TO_AILMENT_AVOIDANCE_PERCENT = "SpellSuppressionAppliesToAilmentAvoidancePercent";
        AVOID_ELEMENTAL_AILMENTS = "AvoidElementalAilments";
        SHOCK_AVOID_APPLIES_TO_ELEMENTAL_AILMENTS = "ShockAvoidAppliesToElementalAilments";
        AVOID_SHOCK_APPLIES_TO_ELEMENTAL_AILMENTS = "AvoidShockAppliesToElementalAilments";
        AVOID_AILMENTS = "AvoidAilments";
        ELEMENTAL_AILMENT_IMMUNE = "ElementalAilmentImmune";
        CURSE_IMMUNE = "CurseImmune";
        AVOID_CURSE = "AvoidCurse";
        SILENCE_IMMUNE = "SilenceImmune";
        REDUCE_CRIT_EXTRA_DAMAGE = "ReduceCritExtraDamage";
        LIGHT_RADIUS = "LightRadius";
        CURSE_EFFECT_ON_SELF = "CurseEffectOnSelf";
        EXPOSURE_EFFECT_ON_SELF = "ExposureEffectOnSelf";
        WITHER_EFFECT_ON_SELF = "WitherEffectOnSelf";
        SELF_DEBUFF_EXPIRATION_RATE = "SelfDebuffExpirationRate";
        SELF_BLIND_DURATION = "SelfBlindDuration";
        IGNITE_DURATION_APPLIES_TO_ELEMENTAL_AILMENTS = "IgniteDurationAppliesToElementalAilments";
        SELF_IGNITE_DURATION_TO_ELEMENTAL_AILMENTS = "SelfIgniteDurationToElementalAilments";
        SELF_AILMENT_DURATION = "SelfAilmentDuration";
        AILMENT_MAGNITUDE = "AilmentMagnitude";
        RECOVERY_RATE[Resource] = "{}RecoveryRate";
        NO_REGEN[Resource] = "No{}Regen";
        CANNOT_GAIN[Resource] = "CannotGain{}";
        REGEN_TO_REGEN[Resource][Resource] = "{}RegenTo{}Regen";
        REGEN_PERCENT[Resource] = "{}RegenPercent";
        REGENERATION_RECOVERS[Resource][Resource] = "{}RegenerationRecovers{}";
        RECOVERY[Resource] = "{}Recovery";
        DEGEN[Resource] = "{}Degen";
        DEGEN_PERCENT[Resource] = "{}DegenPercent";
        OVERFLOW_RECOVERY[Resource] = "Overflow{}Recovery";
        UNAFFECTED_BY_REGEN[Resource] = "UnaffectedBy{}Regen";
        CONDITION_CAN_GAIN[Resource] = "Condition:CanGain{}";
        RECOUP[Resource] = "{}Recoup";
        DAMAGE_RECOUP[Damage][Resource] = "{}{}Recoup";
        ADD_RECOUP_TO_ENERGY_SHIELD[Resource] = "Add{}RecoupToEnergyShieldRecoup";
        PSEUDO_RECOUP[Resource] = "PhysicalDamageMitigated{}PseudoRecoup";
        PSEUDO_RECOUP_DURATION[Resource] = "PhysicalDamageMitigated{}PseudoRecoupDuration";
        AVOID_DAMAGE_CHANCE[Damage] = "Avoid{}DamageChance";
        AVOID_AILMENT[Ailment] = "Avoid{}";
        AILMENT_IMMUNE[Ailment] = "{}Immune";
        SELF_DURATION[Ailment] = "Self{}Duration";
        SELF_EXPIRATION_RATE[Ailment] = "Self{}DebuffExpirationRate";
        SELF_EFFECT[Ailment] = "Self{}Effect";
        ENEMY_AILMENT_MAGNITUDE[Ailment] = "Enemy{}Magnitude";
        CONDITION_AILMENT_ON_SELF[Ailment] = "Condition:{}edSelf";
        // E-a: enemy damage, damage taken as, damage taken multipliers, hit mitigation
        DAMAGE_TAKEN_AS[Damage][Damage] = "{}DamageTakenAs{}";
        ELEMENTAL_DAMAGE_TAKEN_AS[Damage] = "ElementalDamageTakenAs{}";
        DAMAGE_FROM_HITS_TAKEN_AS[Damage][Damage] = "{}DamageFromHitsTakenAs{}";
        ELEMENTAL_DAMAGE_FROM_HITS_TAKEN_AS[Damage] = "ElementalDamageFromHitsTakenAs{}";
        ALWAYS_CRIT = "AlwaysCrit";
        // The override, spelled like the configuration key
        ENEMY_CRIT_CHANCE_OVERRIDE = "enemyCritChance";
        ENEMY_CRIT_CHANCE = "EnemyCritChance";
        ENEMY_UNLUCKY_CRIT = "EnemyUnluckyCrit";
        CRIT_MULTIPLIER = "CritMultiplier";
        DAMAGE_OF[Damage] = "{}Damage";
        ELEMENTAL_DAMAGE = "ElementalDamage";
        DAMAGE_SKILL_CONVERT[Damage][Damage] = "{}DamageSkillConvertTo{}";
        DAMAGE_GAIN_AS[Damage][Damage] = "{}DamageGainAs{}";
        ANY_DAMAGE_GAIN_AS[Damage] = "DamageGainAs{}";
        PHYSICAL_OVERWHELM = "PhysicalOverwhelm";
        ENEMY_PHYSICAL_OVERWHELM = "EnemyPhysicalOverwhelm";
        DAMAGE_TAKEN = "DamageTaken";
        DAMAGE_TAKEN_OF[Damage] = "{}DamageTaken";
        ELEMENTAL_DAMAGE_TAKEN = "ElementalDamageTaken";
        DAMAGE_TAKEN_WHEN_HIT = "DamageTakenWhenHit";
        DAMAGE_TAKEN_WHEN_HIT_OF[Damage] = "{}DamageTakenWhenHit";
        ELEMENTAL_DAMAGE_TAKEN_WHEN_HIT = "ElementalDamageTakenWhenHit";
        HIT_DAMAGE_TAKEN[HitSource] = "{}DamageTaken";
        REFLECTED_DAMAGE_TAKEN = "ReflectedDamageTaken";
        REFLECTED_DAMAGE_TAKEN_OF[Damage] = "{}ReflectedDamageTaken";
        ELEMENTAL_REFLECTED_DAMAGE_TAKEN = "ElementalReflectedDamageTaken";
        DAMAGE_TAKEN_OVER_TIME = "DamageTakenOverTime";
        DAMAGE_TAKEN_OVER_TIME_OF[Damage] = "{}DamageTakenOverTime";
        ELEMENTAL_DAMAGE_TAKEN_OVER_TIME = "ElementalDamageTakenOverTime";
        SELF_IGNORE_RESISTANCE[Damage] = "SelfIgnore{}Resistance";
        SELF_IGNORE_BASE_DAMAGE_REDUCTION[Damage] = "SelfIgnoreBase{}DamageReduction";
        IMPALE_CHANCE = "ImpaleChance";
        ENEMY_CANNOT_PEN_RESISTANCE[Damage] = "EnemyCannotPen{}Resistance";
        SELF_IGNORE_DAMAGE_REDUCTION[Damage] = "SelfIgnore{}DamageReduction";
        ARMOUR_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[Damage] = "ArmourDoesNotApplyTo{}DamageTaken";
        ARMOUR_DOES_NOT_APPLY_TO_ELEMENTAL_DAMAGE_TAKEN = "ArmourDoesNotApplyToElementalDamageTaken";
        ARMOUR_APPLIES_TO_ELEMENTAL_DAMAGE_TAKEN = "ArmourAppliesToElementalDamageTaken";
        EVASION_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[Damage] = "EvasionDoesNotApplyTo{}DamageTaken";
        EVASION_APPLIES_TO_DAMAGE_TAKEN[Damage] = "EvasionAppliesTo{}DamageTaken";
        ENERGY_SHIELD_DOES_NOT_APPLY_TO_DAMAGE_TAKEN[Damage] = "EnergyShieldDoesNotApplyTo{}DamageTaken";
        ENERGY_SHIELD_APPLIES_TO_DAMAGE_TAKEN[Damage] = "EnergyShieldAppliesTo{}DamageTaken";
        DAMAGE_TAKEN_FROM_ATTACKS = "DamageTakenFromAttacks";
        DAMAGE_TAKEN_FROM_ATTACKS_OF[Damage] = "{}DamageTakenFromAttacks";
        // Only Melee and Projectile are read
        DAMAGE_TAKEN_FROM_CATEGORY_ATTACKS[Damage][Category] = "{}DamageTakenFrom{}Attacks";
        DAMAGE_TAKEN_FROM_SPELLS = "DamageTakenFromSpells";
        DAMAGE_TAKEN_FROM_SPELLS_OF[Damage] = "{}DamageTakenFromSpells";
        DAMAGE_TAKEN_FROM_SPELL_PROJECTILES = "DamageTakenFromSpellProjectiles";
        DAMAGE_TAKEN_FROM_SPELL_PROJECTILES_OF[Damage] = "{}DamageTakenFromSpellProjectiles";
        // E-b: stun, life loss, energy shield bypass, Mind over Matter, guard, aegis, allies
        STUN_THRESHOLD_FROM_ENERGY_SHIELD = "StunThresholdBasedOnEnergyShieldInsteadOfLife";
        STUN_THRESHOLD_ENERGY_SHIELD_PERCENT = "StunThresholdEnergyShieldPercent";
        STUN_THRESHOLD_FROM_MANA = "StunThresholdBasedOnManaInsteadOfLife";
        STUN_THRESHOLD_MANA_PERCENT = "StunThresholdManaPercent";
        INDOMITABLE_WILL = "IndomitableWill";
        STUN_THRESHOLD_ADDED_FROM_ENERGY_SHIELD = "StunThresholdFromEnergyShield";
        STUN_IMMUNE = "StunImmune";
        AVOID_STUN = "AvoidStun";
        ENERGY_SHIELD_PROTECTS_MANA = "EnergyShieldProtectsMana";
        STUN_DURATION = "StunDuration";
        STUN_RECOVERY = "StunRecovery";
        BLOCK_RECOVERY = "BlockRecovery";
        AVOID_INTERRUPT_STUN = "AvoidInterruptStun";
        DAMAGE_INSTEAD_RESERVES_LIFE = "DamageInsteadReservesLife";
        LIFE_LOSS_PREVENTED = "LifeLossPrevented";
        LIFE_LOSS_BELOW_HALF_PREVENTED = "LifeLossBelowHalfPrevented";
        UNBLOCKED_DAMAGE_DOES_BYPASS_ES = "UnblockedDamageDoesBypassES";
        ENERGY_SHIELD_BYPASS[Damage] = "{}EnergyShieldBypass";
        DAMAGE_TAKEN_FROM_MANA_BEFORE_LIFE = "DamageTakenFromManaBeforeLife";
        DAMAGE_TAKEN_FROM_MANA_BEFORE_LIFE_OF[Damage] = "{}DamageTakenFromManaBeforeLife";
        GUARD_ABSORB_RATE = "GuardAbsorbRate";
        GUARD_ABSORB_LIMIT = "GuardAbsorbLimit";
        GUARD_MAXIMUM_BASED_ON_ENERGY_SHIELD = "GuardMaximumBasedOnEnergyShield";
        GUARD_ABSORB_RATE_OF[Damage] = "{}GuardAbsorbRate";
        GUARD_ABSORB_LIMIT_OF[Damage] = "{}GuardAbsorbLimit";
        AEGIS_VALUE = "AegisValue";
        ELEMENTAL_AEGIS_VALUE = "ElementalAegisValue";
        AEGIS_VALUE_OF[Damage] = "{}AegisValue";
        FROST_GLOBE_HEALTH = "FrostGlobeHealth";
        FROST_GLOBE_DAMAGE_MITIGATION = "FrostGlobeDamageMitigation";
        TAKEN_FROM_SPECTRES_BEFORE_YOU = "TakenFromSpectresBeforeYou";
        TOTAL_SPECTRE_LIFE = "TotalSpectreLife";
        TAKEN_FROM_TOTEMS_BEFORE_YOU = "TakenFromTotemsBeforeYou";
        TOTAL_TOTEM_LIFE = "TotalTotemLife";
        TAKEN_FROM_VAAL_REJUVENATION_TOTEMS_BEFORE_YOU = "takenFromVaalRejuvenationTotemsBeforeYou";
        TOTAL_VAAL_REJUVENATION_TOTEM_LIFE = "TotalVaalRejuvenationTotemLife";
        TAKEN_FROM_RADIANCE_SENTINEL_BEFORE_YOU = "takenFromRadianceSentinelBeforeYou";
        TOTAL_RADIANCE_SENTINEL_LIFE = "TotalRadianceSentinelLife";
        TAKEN_FROM_COMPANION_BEFORE_YOU = "TakenFromCompanionBeforeYou";
        TAKEN_FROM_COMPANION_BEFORE_YOU_FROM_DEFLECTED = "TakenFromCompanionBeforeYouFromDeflected";
        TOTAL_COMPANION_LIFE = "TotalCompanionLife";
        TAKEN_FROM_PARENT_ES_BEFORE_YOU = "TakenFromParentESBeforeYou";
        TAKEN_FROM_PARTY_MEMBER_ES_BEFORE_YOU = "TakenFromPartyMemberESBeforeYou";
        VAAL_ARCTIC_ARMOUR_MAX_HITS = "VaalArcticArmourMaxHits";
        VAAL_ARCTIC_ARMOUR_MITIGATION = "VaalArcticArmourMitigation";
        WARD_BYPASS = "WardBypass";
        CHAOS_NOT_DOUBLE_ES_DAMAGE = "ChaosNotDoubleESDamage";
        ETERNAL_LIFE = "EternalLife";
        BLOCKED_DAMAGE_DOESNT_BYPASS_ES = "BlockedDamageDoesntBypassES";
        // E-c: recoup, maximum hits, damage over time
        FOUR_SECOND_RECOUP_OF[Resource] = "4Second{}Recoup";
        LIFE_LOSS_LOST = "LifeLossLost";
        LIFE_LOSS_BELOW_HALF_LOST = "LifeLossBelowHalfLost";
        DEGEN_OF[Damage] = "{}Degen";
        CRITS_ON_YOU_DONT_ALWAYS_APPLY_ELEMENTAL_AILMENTS = "CritsOnYouDontAlwaysApplyElementalAilments";
        IGNITE_CHANCE = "IgniteChance";
        ELEMENTAL_AILMENT_CHANCE = "ElementalAilmentChance";
        AILMENT_CHANCE = "AilmentChance";
        POISON_CHANCE = "PoisonChance";
        ALL_DAMAGE_IGNITES = "AllDamageIgnites";
        // X: exposure
        ELEMENTAL_EQUILIBRIUM = "ElementalEquilibrium";
        EXTRA_EXPOSURE = "ExtraExposure";
        EXPOSURE_MIN = "ExposureMin";
        CONDITION_HAS_EXPOSURE = "Condition:HasExposure";
        CONDITION_APPLIED_EXPOSURE_RECENTLY = "Condition:AppliedExposureRecently";
        EXPOSURE[Damage] = "{}Exposure";
        EXTRA_EXPOSURE_OF[Damage] = "Extra{}Exposure";
        EXPOSURE_EFFECT[Damage] = "{}ExposureEffect";
        CONDITION_HIT_BY_DAMAGE[Damage] = "Condition:HitBy{}Damage";
        CONDITION_HAS_EXPOSURE_OF[Damage] = "Condition:Has{}Exposure";
        CONVERT[Damage][Damage] = "{}DamageConvertTo{}";
        // O-a to O-c: skill preparation, damage
        ACTIVE_BALLISTA_LIMIT = "ActiveBallistaLimit";
        ACTIVE_BRAND_LIMIT = "ActiveBrandLimit";
        ACTIVE_EARTHQUAKE_LIMIT = "ActiveEarthquakeLimit";
        ACTIVE_MINE_LIMIT = "ActiveMineLimit";
        ACTIVE_MINION_LIMIT = "ActiveMinionLimit";
        ACTIVE_TOTEM_LIMIT = "ActiveTotemLimit";
        ACTIVE_TRAP_LIMIT = "ActiveTrapLimit";
        ADDED_DAMAGE = "AddedDamage";
        ADDITIONAL_CHAINS_ADD_SPLITS_INSTEAD = "AdditionalChainsAddSplitsInstead";
        ADDITIONAL_COOLDOWN_USES = "AdditionalCooldownUses";
        ADDITIONAL_PROJECTILES_ADD_BOUNCES_INSTEAD = "AdditionalProjectilesAddBouncesInstead";
        ADDITIONAL_PROJECTILES_ADD_CHAINS_INSTEAD = "AdditionalProjectilesAddChainsInstead";
        ADDITIONAL_PROJECTILES_ADD_SPLITS_INSTEAD = "AdditionalProjectilesAddSplitsInstead";
        ADDITIONAL_STRIKE_TARGET = "AdditionalStrikeTarget";
        ALWAYS_PIERCE_SELF = "AlwaysPierceSelf";
        AREA_OF_EFFECT_PRIMARY = "AreaOfEffectPrimary";
        AREA_OF_EFFECT_RADIUS = "AreaOfEffectRadius";
        AREA_OF_EFFECT_SECONDARY = "AreaOfEffectSecondary";
        AREA_OF_EFFECT_TERTIARY = "AreaOfEffectTertiary";
        AREA_SEAL = "AreaSeal";
        ARMOUR_BREAK_PER_HIT = "ArmourBreakPerHit";
        AURA_EFFECT = "AuraEffect";
        BALLISTA_PLACEMENT_TIME = "BallistaPlacementTime";
        BARRAGE_ATTACK_TIME_PENALTY = "BarrageAttackTimePenalty";
        BARRAGE_REPEAT_DAMAGE = "BarrageRepeatDamage";
        BARRAGE_REPEATS = "BarrageRepeats";
        BASE_MANA_COST_AS_LIFE_COST = "BaseManaCostAsLifeCost";
        BASE_REVIVE_TIME = "BaseReviveTime";
        BATTLEMAGE = "Battlemage";
        BOUNCE_COUNT = "BounceCount";
        BRAND_ATTACHMENT_RANGE = "BrandAttachmentRange";
        BREACH_FLAME_CHAOS_GAIN = "BreachFlameChaosGain";
        BREACH_FLAME_LIFE_LEECH = "BreachFlameLifeLeech";
        BREACH_FLAME_MANA_LEECH = "BreachFlameManaLeech";
        BUFF_EFFECT = "BuffEffect";
        BUFF_EXPIRE_FASTER = "BuffExpireFaster";
        CAN_CREATE_HAZARDS = "CanCreateHazards";
        CANNOT_CHAIN = "CannotChain";
        CANNOT_FORK = "CannotFork";
        CANNOT_PIERCE = "CannotPierce";
        CANNOT_REPEAT = "CannotRepeat";
        CANNOT_SPLIT = "CannotSplit";
        CAST_SPEED_APPLIES_TO_ATTACKS = "CastSpeedAppliesToAttacks";
        CAST_SPEED_APPLIES_TO_PROJECTILE_SPEED = "CastSpeedAppliesToProjectileSpeed";
        CAST_SPEED_APPLIES_TO_TRAP_THROWING_SPEED = "CastSpeedAppliesToTrapThrowingSpeed";
        CHAIN_CHANCE = "ChainChance";
        CHAIN_COUNT = "ChainCount";
        CHAIN_COUNT_MAX = "ChainCountMax";
        CLAW_ATTACK_SPEED_APPLIES_TO_UNARMED = "ClawAttackSpeedAppliesToUnarmed";
        CLAW_CRIT_CHANCE_APPLIES_TO_MINIONS = "ClawCritChanceAppliesToMinions";
        CLAW_CRIT_CHANCE_APPLIES_TO_UNARMED = "ClawCritChanceAppliesToUnarmed";
        CLAW_CRIT_MULTIPLIER_APPLIES_TO_MINIONS = "ClawCritMultiplierAppliesToMinions";
        CLAW_DAMAGE_APPLIES_TO_UNARMED = "ClawDamageAppliesToUnarmed";
        COMPANION_DAMAGE_APPLIES_TO_PLAYER = "CompanionDamageAppliesToPlayer";
        CONDITION_SACRIFICIAL_ZEAL = "Condition:SacrificialZeal";
        CONDITION_WARCRY_MAX_HIT = "Condition:WarcryMaxHit";
        COOLDOWN_CHANCE_NOT_CONSUME = "CooldownChanceNotConsume";
        COOLDOWN_RECOVERY = "CooldownRecovery";
        COOLDOWN_RECOVERY_FROM_TEMPORALIS = "CooldownRecoveryFromTemporalis";
        CORPSE_LEVEL = "CorpseLevel";
        CORPSE_LIFE = "CorpseLife";
        CORRUPTED_BLOOD = "CorruptedBlood";
        CORRUPTED_BLOOD_MULTIPLY_BY_MONSTER_POWER = "CorruptedBloodMultiplyByMonsterPower";
        COST = "Cost";
        COST_EFFICIENCY = "CostEfficiency";
        COST_LIFE_INSTEAD_OF_MANA = "CostLifeInsteadOfMana";
        COST_RAGE_INSTEAD_OF_SOULS = "CostRageInsteadOfSouls";
        CRIT_CHANCE_INCREASED_BY_LIGHTNING_RES = "CritChanceIncreasedByLightningRes";
        CRIT_CHANCE_INCREASED_BY_OVERCAPPED_LIGHTNING_RES = "CritChanceIncreasedByOvercappedLightningRes";
        CRIT_CHANCE_INCREASED_BY_SPELL_SUPPRESS_CHANCE = "CritChanceIncreasedBySpellSuppressChance";
        CRIT_CHANCE_INCREASED_BY_UNCAPPED_LIGHTNING_RES = "CritChanceIncreasedByUncappedLightningRes";
        CROSSBOW_BOLT_COUNT = "CrossbowBoltCount";
        CURSE_ACTIVATION = "CurseActivation";
        CURSE_DELAY = "CurseDelay";
        CURSE_DELAY_BASE = "CurseDelayBase";
        CURSE_EFFECT = "CurseEffect";
        DPS = "DPS";
        DAMAGE_GAIN_AS_RANDOM = "DamageGainAsRandom";
        DAMAGE_GAIN_IS_ONLY_COLD = "DamageGainIsOnlyCold";
        DAMAGE_SEAL = "DamageSeal";
        DAMAGING_AILMENT_DURATION = "DamagingAilmentDuration";
        DEAL_NO_DAMAGE = "DealNoDamage";
        DEAL_NO_DAMAGE_OVER_TIME = "DealNoDamageOverTime";
        DETONATION_TIME = "DetonationTime";
        DO_NOT_CHANGE_MAX_RES_FROM_CONFIG = "DoNotChangeMaxResFromConfig";
        DOUBLE_DAMAGE_CHANCE = "DoubleDamageChance";
        DURATION = "Duration";
        ELUSIVE = "Elusive";
        ENERGY_BLADE_ATTACK_SPEED = "EnergyBladeAttackSpeed";
        ENERGY_BLADE_DAMAGE = "EnergyBladeDamage";
        FAR_SHOT = "FarShot";
        FINAL_REPEAT_SUMS_DAMAGE = "FinalRepeatSumsDamage";
        FORK_COUNT_MAX = "ForkCountMax";
        FORK_ONCE = "ForkOnce";
        FORK_TWICE = "ForkTwice";
        FORKED_COUNT = "ForkedCount";
        FREEZE_BUILDUP_INSTEAD_OF_STUN_BUILDUP = "FreezeBuildupInsteadOfStunBuildup";
        GAIN_MAIN_HAND_DMG_FROM_PARENT = "GainMainHandDmgFromParent";
        GRENADE_ACTIVATE_TWICE = "GrenadeActivateTwice";
        HAS_NO_COST = "HasNoCost";
        HAS_SEALS = "HasSeals";
        HAZARD_REARM_CHANCE = "HazardRearmChance";
        HYBRID_MANA_AND_LIFE_COST_LIFE = "HybridManaAndLifeCost_Life";
        ICE_CRYSTAL_LIFE = "IceCrystalLife";
        ICE_CRYSTAL_LIFE_BASE = "IceCrystalLifeBase";
        IMPROVED_CAST_SPEED_APPLIES_TO_ATTACKS = "ImprovedCastSpeedAppliesToAttacks";
        IMPROVED_CAST_SPEED_APPLIES_TO_PROJECTILE_SPEED = "ImprovedCastSpeedAppliesToProjectileSpeed";
        IMPROVED_MINION_ATTACK_SPEED_APPLIES_TO_PLAYER = "ImprovedMinionAttackSpeedAppliesToPlayer";
        IMPROVED_MINION_DAMAGE_APPLIES_TO_PLAYER = "ImprovedMinionDamageAppliesToPlayer";
        IMPROVED_SPELL_DAMAGE_APPLIES_TO_ATTACKS = "ImprovedSpellDamageAppliesToAttacks";
        INSTANT_WARCRY = "InstantWarcry";
        LIFE_GAIN_PER_REMNANT = "LifeGainPerRemnant";
        LIGHT_RADIUS_APPLIES_TO_ACCURACY = "LightRadiusAppliesToAccuracy";
        LIGHT_RADIUS_APPLIES_TO_AREA_OF_EFFECT = "LightRadiusAppliesToAreaOfEffect";
        LIGHT_RADIUS_APPLIES_TO_DAMAGE = "LightRadiusAppliesToDamage";
        LIGHT_RADIUS_APPLIES_TO_IGNITE_MAGNITUDE = "LightRadiusAppliesToIgniteMagnitude";
        LINK_EFFECT = "LinkEffect";
        MAGNITUDE = "Magnitude";
        MAIN_HAND_WEAPON_DAMAGE_APPLIES_TO_SPELLS = "MainHandWeaponDamageAppliesToSpells";
        MANA_COST_AS_ENERGY_SHIELD_COST = "ManaCostAsEnergyShieldCost";
        MANA_GAIN_PER_REMNANT = "ManaGainPerRemnant";
        MARK_EFFECT = "MarkEffect";
        MAX_SEAL_CRIT = "MaxSealCrit";
        MELEE_WEAPON_RANGE = "MeleeWeaponRange";
        MELEE_WEAPON_RANGE_METRE = "MeleeWeaponRangeMetre";
        MINE_DETONATION_AREA_OF_EFFECT = "MineDetonationAreaOfEffect";
        MINE_LAYING_SPEED = "MineLayingSpeed";
        MINE_LAYING_TIME = "MineLayingTime";
        MINE_THROW_COUNT = "MineThrowCount";
        MINION_ATTACK_SPEED_APPLIES_TO_PLAYER = "MinionAttackSpeedAppliesToPlayer";
        MINION_DAMAGE_APPLIES_TO_PLAYER = "MinionDamageAppliesToPlayer";
        MINION_MODIFIER = "MinionModifier";
        MINION_PER_CAST_COUNT = "MinionPerCastCount";
        MINION_REVIVAL_SPEED = "MinionRevivalSpeed";
        MOMENTUM_STACKS_EXTRA = "MomentumStacksExtra";
        MOMENTUM_STACKS_MAX = "MomentumStacksMax";
        MONSTER_POWER = "MonsterPower";
        MULTIPLIER_MAIN_HAND_DAMAGE_TO_ALLIES = "Multiplier:MainHandDamageToAllies";
        MULTIPLIER_MOMENTUM_STACKS = "Multiplier:MomentumStacks";
        NIGHTBLADE_ELUSIVE_CRIT_MULTIPLIER = "NightbladeElusiveCritMultiplier";
        NO_ADDITIONAL_CHAINS = "NoAdditionalChains";
        NO_ADDITIONAL_PROJECTILES = "NoAdditionalProjectiles";
        NO_COOLDOWN_RECOVERY_IN_DURATION = "NoCooldownRecoveryInDuration";
        NO_REPEAT_BONUSES = "NoRepeatBonuses";
        ONE_HAND_WEAPON_DAMAGE_APPLIES_TO_SPELLS = "OneHandWeaponDamageAppliesToSpells";
        ONE_SHOT_PROJ = "OneShotProj";
        ONLY_FINAL_REPEAT = "OnlyFinalRepeat";
        PERFECT_TIMING = "PerfectTiming";
        PERFECT_TIMING_BASE = "PerfectTimingBase";
        PHYSICAL_DAMAGE_CONVERT_TO_RANDOM = "PhysicalDamageConvertToRandom";
        PHYSICAL_DAMAGE_GAIN_AS_COLD_OR_LIGHTNING = "PhysicalDamageGainAsColdOrLightning";
        PHYSICAL_DAMAGE_GAIN_AS_RANDOM = "PhysicalDamageGainAsRandom";
        PIERCE_ALL_TARGETS = "PierceAllTargets";
        PIERCE_CHANCE = "PierceChance";
        PIERCE_COUNT = "PierceCount";
        PIERCED_COUNT = "PiercedCount";
        POINT_BLANK = "PointBlank";
        PRIMARY_DURATION = "PrimaryDuration";
        PROJECTILE_COUNT = "ProjectileCount";
        PROJECTILE_SPEED = "ProjectileSpeed";
        PROJECTILE_SPEED_APPLIES_TO_BOW_DAMAGE = "ProjectileSpeedAppliesToBowDamage";
        PROJECTILE_SPEED_APPLIES_TO_PROJECTILE_DAMAGE = "ProjectileSpeedAppliesToProjectileDamage";
        RELOAD_SPEED = "ReloadSpeed";
        REMNANT_EFFECT = "RemnantEffect";
        REMNANTS_AFFECT_ALLIES = "RemnantsAffectAllies";
        REPEAT_AREA_OF_EFFECT = "RepeatAreaOfEffect";
        REPEAT_COUNT = "RepeatCount";
        REPEAT_FINAL_AREA_OF_EFFECT = "RepeatFinalAreaOfEffect";
        REPEAT_FINAL_DAMAGE = "RepeatFinalDamage";
        REPEAT_FINAL_DOUBLE_DAMAGE_CHANCE = "RepeatFinalDoubleDamageChance";
        REPEAT_PER_REPEAT_AREA_OF_EFFECT = "RepeatPerRepeatAreaOfEffect";
        REPEAT_PER_REPEAT_DAMAGE = "RepeatPerRepeatDamage";
        REVIVING_MINION = "RevivingMinion";
        SEAL_COUNT = "SealCount";
        SEAL_GAIN_FREQUENCY = "SealGainFrequency";
        SEAL_REPEAT_PENALTY = "SealRepeatPenalty";
        SECONDARY_DURATION = "SecondaryDuration";
        SELF_SPLIT_COUNT = "SelfSplitCount";
        SEQUENTIAL_PROJECTILES = "SequentialProjectiles";
        SKILL_ATTACK_TIME = "SkillAttackTime";
        SKILL_CRIT_CHANCE_INCREASED_PER_BLUE_SUPPORT = "SkillCritChanceIncreasedPerBlueSupport";
        SKILL_DAMAGE_INCREASED_PER_RED_SUPPORT = "SkillDamageIncreasedPerRedSupport";
        SKILL_DATA = "SkillData";
        SKILL_LIMIT = "SkillLimit";
        SKILL_MINE_THROWING_TIME = "SkillMineThrowingTime";
        SKILL_SPEED_INCREASED_PER_GREEN_SUPPORT = "SkillSpeedIncreasedPerGreenSupport";
        SKILL_TRAP_THROWING_TIME = "SkillTrapThrowingTime";
        SOUL_GAIN_PREVENTION_DURATION = "SoulGainPreventionDuration";
        SPELL_COST_ES_INSTEAD_OF_MANA = "SpellCostESInsteadOfMana";
        SPELL_DAMAGE_APPLIES_TO_ATTACKS = "SpellDamageAppliesToAttacks";
        SPLIT_COUNT = "SplitCount";
        SUPPORT_MANA_MULTIPLIER = "SupportManaMultiplier";
        SUPPORTED_BY_MOMENTUM = "SupportedByMomentum";
        SUPPORTED_BY_NIGHTBLADE = "SupportedByNightblade";
        SURPASSING_PROJECTILE_CHANCE = "SurpassingProjectileChance";
        TERRAIN_CHAIN_CHANCE = "TerrainChainChance";
        TERTIARY_DURATION = "TertiaryDuration";
        THORNS_DAMAGE_APPLY_TO_ATTACK_DAMAGE = "ThornsDamageApplyToAttackDamage";
        TOTEM_ARMOUR = "TotemArmour";
        TOTEM_BLOCK_CHANCE = "TotemBlockChance";
        TOTEM_DURATION = "TotemDuration";
        TOTEM_ENERGY_SHIELD = "TotemEnergyShield";
        TOTEM_LIFE = "TotemLife";
        TOTEM_PLACEMENT_SPEED = "TotemPlacementSpeed";
        TOTEM_PLACEMENT_TIME = "TotemPlacementTime";
        TOTEMS_SUMMONED = "TotemsSummoned";
        TRANSFIGURATION_OF_BODY = "TransfigurationOfBody";
        TRANSFIGURATION_OF_MIND = "TransfigurationOfMind";
        TRANSFIGURATION_OF_SOUL = "TransfigurationOfSoul";
        TRAP_THROW_COUNT = "TrapThrowCount";
        TRAP_THROWING_SPEED = "TrapThrowingSpeed";
        TRAP_THROWING_TIME = "TrapThrowingTime";
        TRAP_TRIGGER_AREA_OF_EFFECT = "TrapTriggerAreaOfEffect";
        TRIGGERED_BY_SNIPE = "TriggeredBySnipe";
        TWO_ADDITIONAL_PROJECTILES_CHANCE = "TwoAdditionalProjectilesChance";
        UNARMED_RANGE = "UnarmedRange";
        UNARMED_RANGE_METRE = "UnarmedRangeMetre";
        USE_MAX_UNLEASH = "UseMaxUnleash";
        WARCRY_CAST_TIME = "WarcryCastTime";
        WARCRY_DAMAGE_APPLIES_TO_SKILL = "WarcryDamageAppliesToSkill";
        WARCRY_EFFECT = "WarcryEffect";
        WARCRY_SPEED = "WarcrySpeed";
        WARD_COST_AS_PERCENT_OF_LIFE_COST = "WardCostAsPercentOfLifeCost";
        WARD_COST_AS_PERCENT_OF_MANA_COST = "WardCostAsPercentOfManaCost";
        WEAPON_BASE_CRIT_CHANCE = "WeaponBaseCritChance";
        BEAM_CHAIN_COUNT_MAX = "BeamChainCountMax";
        SKILL_AURA_EFFECT_ON_SELF = "SkillAuraEffectOnSelf";
        MINE_DURATION = "MineDuration";
        BREACH_FLAME_EFFECT_DOUBLED = "BreachFlameEffectDoubled";
        BASE_COST_OVERRIDE[Cost] = "Base{}CostOverride";
        COST_NO_MULT[Cost] = "{}CostNoMult";
        COST_BASE[Cost] = "{}CostBase";
        COST_OF[Cost] = "{}Cost";
        COST_EFFICIENCY_OF[Cost] = "{}CostEfficiency";
        MIN_OF[Damage] = "{}Min";
        MAX_OF[Damage] = "{}Max";
        SELF_MIN[Damage] = "Self{}Min";
        SELF_MAX[Damage] = "Self{}Max";
        ADDED_DAMAGE_OF[Damage] = "Added{}Damage";
        MIN_DAMAGE[Damage] = "Min{}Damage";
        MAX_DAMAGE[Damage] = "Max{}Damage";
        DEAL_NO[Damage] = "DealNo{}";
        ENERGY_BLADE_MIN[Damage] = "EnergyBladeMin{}";
        ENERGY_BLADE_MAX[Damage] = "EnergyBladeMax{}";
        REPEAT_DAMAGE[RepeatNumber] = "Repeat{}Damage";
        SKILL_CONVERT_ANY[Damage] = "SkillDamageConvertTo{}";
        SKILL_CONVERT[Damage][Damage] = "Skill{}DamageConvertTo{}";
        CONVERT_ANY[Damage] = "DamageConvertTo{}";
        ELEMENTAL_CONVERT[Damage] = "ElementalDamageConvertTo{}";
        NON_CHAOS_CONVERT[Damage] = "NonChaosDamageConvertTo{}";
        AS_ANY[Damage] = "DamageAs{}";
        DAMAGE_AS[Damage][Damage] = "{}DamageAs{}";
        ELEMENTAL_AS[Damage] = "ElementalDamageAs{}";
        ELEMENTAL_GAIN[Damage] = "ElementalDamageGainAs{}";
        NON_CHAOS_AS[Damage] = "NonChaosDamageAs{}";
        NON_CHAOS_GAIN[Damage] = "NonChaosDamageGainAs{}";
        SKILL_GAIN_ANY[Damage] = "SkillDamageGainAs{}";
        SKILL_GAIN[Damage][Damage] = "Skill{}DamageGainAs{}";
        SKILL_ELEMENTAL_GAIN[Damage] = "SkillElementalDamageGainAs{}";
        SKILL_NON_CHAOS_GAIN[Damage] = "SkillNonChaosDamageGainAs{}";
        DAMAGE_LEECH[Resource] = "Damage{}Leech";
        SELF_DAMAGE_LEECH[Resource] = "SelfDamage{}Leech";
        ELEMENTAL_DAMAGE_LEECH[Resource] = "ElementalDamage{}Leech";
        DAMAGE_LEECH_OF[Damage][Resource] = "{}Damage{}Leech";
        CONDITION_NO_LEECH_FROM[Resource][Damage] = "Condition:No{}LeechFrom{}Damage";
        NO_LEECH_FROM_ELEMENTAL[Resource] = "No{}LeechFromElementalDamage";
        LEECH_BASED_ON[Resource][Damage] = "{}LeechBasedOn{}Damage";
        LEECH_BASED_ON_ELEMENTAL[Resource] = "{}LeechBasedOnElementalDamage";
        RESIST_EQUAL_TO_YOURS[Damage] = "Enemy{}ResistEqualToYours";
        // O-d: speed, hit chance, exerts
        ACCURACY_PENALTY = "AccuracyPenalty";
        ACCURACY_VS_ENEMY = "AccuracyVsEnemy";
        ACTIVE_SKILLS_LINKED_TO_TRIGGER = "ActiveSkillsLinkedToTrigger";
        ANCESTRAL_BOOST_AREA_OF_EFFECT = "AncestralBoostAreaOfEffect";
        ANCESTRAL_BOOST_DAMAGE = "AncestralBoostDamage";
        ANCESTRAL_BOOST_MORE_DAMAGE = "AncestralBoostMoreDamage";
        ANCESTRAL_CALL_COOLDOWN = "AncestralCallCooldown";
        ANCESTRAL_EMPOWERMENT = "AncestralEmpowerment";
        CHANCE_TO_NOT_CONSUME_AMMO = "ChanceToNotConsumeAmmo";
        CONDITION_HIT_CHANCE_CAN_EXCEED100 = "Condition:HitChanceCanExceed100";
        CONDITION_OFF_HAND_ACCURACY_IS_MAIN_HAND_ACCURACY = "Condition:OffHandAccuracyIsMainHandAccuracy";
        CONDITION_ONE_SECOND_ATTACK_TIME = "Condition:OneSecondAttackTime";
        COOLDOWN_DOES_NOT_LIMIT_SKILL_SPEED = "CooldownDoesNotLimitSkillSpeed";
        EMPOWERED_INCREASE = "EmpoweredIncrease";
        EXTRA_TRAUMA = "ExtraTrauma";
        FIST_OF_WAR_COOLDOWN = "FistOfWarCooldown";
        HAS_TRAUMA = "HasTrauma";
        INFERNAL_EXTRA_FIRE_DAMAGE = "InfernalExtraFireDamage";
        INSTANT_RELOAD_CHANCE = "InstantReloadChance";
        MAX_BOOSTED_UPTIME_RATIO = "MaxBoostedUptimeRatio";
        MAX_EMPOWERED_UPTIME_RATIO = "MaxEmpoweredUptimeRatio";
        MOVEMENT_SPEED_PENALTY = "MovementSpeedPenalty";
        MULTIPLIER_BOLTS_RELOADED_PAST_EIGHT_SECONDS = "Multiplier:BoltsReloadedPastEightSeconds";
        MULTIPLIER_BOLTS_RELOADED_PAST_FOUR_SECONDS = "Multiplier:BoltsReloadedPastFourSeconds";
        MULTIPLIER_EXCESS_HIT_CHANCE = "Multiplier:ExcessHitChance";
        MULTIPLIER_SUSTAINABLE_TRAUMA_STACKS = "Multiplier:SustainableTraumaStacks";
        MULTIPLIER_TRAUMA_STACKS = "Multiplier:TraumaStacks";
        MULTIPLIER_VOLTAXIC_WAITING_STAGES = "Multiplier:VoltaxicWaitingStages";
        NO_ACCURACY_DISTANCE_PENALTY = "NoAccuracyDistancePenalty";
        NUM_ANCESTRAL_EXERTS = "NumAncestralExerts";
        NUM_INFERNAL_EMPOWERS = "NumInfernalEmpowers";
        NUM_SEISMIC_EXERTS = "NumSeismicExerts";
        QUANTITY_MULTIPLIER = "QuantityMultiplier";
        RUTHLESS_BLOW_MAX_COUNT = "RuthlessBlowMaxCount";
        RUTHLESS_BLOW_STUN_MULTIPLIER = "RuthlessBlowStunMultiplier";
        SEISMIC_MORE_AOE = "SeismicMoreAoE";
        SKILL_MOVEMENT_SPEED = "SkillMovementSpeed";
        SPEED_PER_TRAUMA = "SpeedPerTrauma";
        TOTAL_ATTACK_TIME = "TotalAttackTime";
        TOTAL_CAST_TIME = "TotalCastTime";
        TOTEM_ACTION_SPEED = "TotemActionSpeed";
        TRAUMA_DURATION = "TraumaDuration";
        UNLIMITED_BRAND_DURATION = "UnlimitedBrandDuration";
        TRIGGERED_SKILL_MOD = "TriggeredSkillMod";
        ENERGY_GENERATED_FROM_SKILL = "EnergyGeneratedFromSkill";
        DODGE_ROLL_SPEED = "DodgeRollSpeed";
        CONDITION_CANNOT_DODGE_ROLL = "Condition:CannotDodgeRoll";
        DODGE_ROLL_DISTANCE = "DodgeRollDistance";
        DODGE_ROLL_TIME = "DodgeRollTime";
        MULTIPLIER_CHARM_CHARGES_USED_PER_SECOND = "Multiplier:CharmChargesUsedPerSecond";
        MAXIMUM_ENERGY = "MaximumEnergy";
        ENERGY_GENERATED = "EnergyGenerated";
        ENERGY_REFUND_CHANCE = "EnergyRefundChance";
        ENERGY_CONSUME_HALF_CHANCE = "EnergyConsumeHalfChance";
        TRIGGER_CHANCE = "TriggerChance";
        TRIGGER_ON_CRIT = "TriggerOnCrit";
        CHOOSES_DOOM_BLAST_SOURCE = "ChoosesDoomBlastSource";
        USES_CURSE_OVERLAPS = "UsesCurseOverlaps";
        MULTIPLIER_CURSE_OVERLAPS = "Multiplier:CurseOverlaps";
        TOAD_SPAWN_INTERVAL = "ToadSpawnInterval";
        PLAGUE_BEARER_MAX_DAMAGE = "PlagueBearerMaxDamage";
        PLAGUE_BEARER_STORAGE_RATE = "PlagueBearerStorageRate";
        USE_OFFHAND_ATTACK_SPEED = "UseOffhandAttackSpeed";
        // O-e: critical strikes, hits, leech
        AFTERSHOCK_CHANCE = "AftershockChance";
        ATTACK_CRIT_IS_EQUAL_TO_PARENT_MAIN_HAND = "AttackCritIsEqualToParentMainHand";
        BASE_CRIT_FROM_MAIN_HAND = "BaseCritFromMainHand";
        BIFURCATE_CRIT = "BifurcateCrit";
        CALC_ARMOUR_AS_THOUGH_DEALING = "CalcArmourAsThoughDealing";
        CAN_CULL = "CanCull";
        CANNOT_ELE_PEN_IGNORE = "CannotElePenIgnore";
        CHANCE_TO_IGNORE_ENEMY_ARMOUR = "ChanceToIgnoreEnemyArmour";
        CHANCE_TO_IGNORE_ENEMY_PHYSICAL_DAMAGE_REDUCTION = "ChanceToIgnoreEnemyPhysicalDamageReduction";
        CHAOS_DAMAGE_USES_HIGHEST_RESISTANCE = "ChaosDamageUsesHighestResistance";
        CHAOS_DAMAGE_USES_LOWEST_RESISTANCE = "ChaosDamageUsesLowestResistance";
        CONDITION_RARE_OR_UNIQUE = "Condition:RareOrUnique";
        CONDITION_UNIQUE = "Condition:Unique";
        CRIT_CAN_CULL = "CritCanCull";
        CRIT_CHANCE_BASE = "CritChanceBase";
        CRIT_CHANCE_CAP = "CritChanceCap";
        CRIT_CHANCE_LUCKY = "CritChanceLucky";
        CRIT_LUCKY = "CritLucky";
        CRIT_MULTIPLIER_APPLIES_TO_DEGEN = "CritMultiplierAppliesToDegen";
        CRITICAL_CULL_PERCENT = "CriticalCullPercent";
        CULL_PERCENT = "CullPercent";
        DAMAGE_LIFE_LEECH_TO_PLAYER = "DamageLifeLeechToPlayer";
        DOUBLE_DAMAGE_CHANCE_ON_CRIT = "DoubleDamageChanceOnCrit";
        ELEMENTAL_DAMAGE_USES_LOWEST_RESISTANCE = "ElementalDamageUsesLowestResistance";
        ELEMENTAL_LUCK_HITS = "ElementalLuckHits";
        ELEMENTAL_PENETRATION = "ElementalPenetration";
        ELEMENTAL_PENETRATION_MINIMUM = "ElementalPenetrationMinimum";
        ENEMY_PHYSICAL_DAMAGE_REDUCTION = "EnemyPhysicalDamageReduction";
        GHOST_REAVER = "GhostReaver";
        HITS_INVERT_ELE_RES_CHANCE = "HitsInvertEleResChance";
        IGNORE_ARMOUR = "IgnoreArmour";
        IGNORE_ELEMENTAL_RESISTANCES = "IgnoreElementalResistances";
        IGNORE_ENEMY_ARMOUR = "IgnoreEnemyArmour";
        IGNORE_ENEMY_PHYSICAL_DAMAGE_REDUCTION = "IgnoreEnemyPhysicalDamageReduction";
        IGNORE_NON_NEGATIVE_ELE_RES = "IgnoreNonNegativeEleRes";
        IMMORTAL_AMBITION = "ImmortalAmbition";
        INEVITABLE_CRITICAL_HITS = "InevitableCriticalHits";
        IS_HIGHEST_DAMAGE_TYPE_OVERRIDE = "IsHighestDamageTypeOVERRIDE";
        LIFE_RESERVATION_PERCENT = "LifeReservationPercent";
        LIGHTNING_NO_CRIT_LUCKY = "LightningNoCritLucky";
        LUCKY_HITS = "LuckyHits";
        LUCKY_HITS_CHANCE = "LuckyHitsChance";
        MAIN_HAND_CRIT_IS_EQUAL_TO_PARENT = "MainHandCritIsEqualToParent";
        MAIN_HAND_CRIT_IS_EQUAL_TO_PARTY_MEMBER = "MainHandCritIsEqualToPartyMember";
        MANA_LEECH_RECOVERS_ENERGY_SHIELD = "ManaLeechRecoversEnergyShield";
        NO_CRIT_MULTIPLIER = "NoCritMultiplier";
        PARTIAL_IGNORE_ENEMY_PHYSICAL_DAMAGE_REDUCTION = "PartialIgnoreEnemyPhysicalDamageReduction";
        PROJECTILE_ATTACK_DAMAGE_TAKEN = "ProjectileAttackDamageTaken";
        PROJECTILE_DAMAGE_TAKEN = "ProjectileDamageTaken";
        SELF_CRIT_CHANCE = "SelfCritChance";
        SELF_CRIT_MULTIPLIER = "SelfCritMultiplier";
        SELF_DOUBLE_DAMAGE_CHANCE = "SelfDoubleDamageChance";
        SPELL_SKILLS_ALWAYS_DEAL_CRITICAL_STRIKES_ON_FINAL_REPEAT = "SpellSkillsAlwaysDealCriticalStrikesOnFinalRepeat";
        SPELL_SKILLS_CANNOT_DEAL_CRITICAL_STRIKES_EXCEPT_ON_FINAL_REPEAT = "SpellSkillsCannotDealCriticalStrikesExceptOnFinalRepeat";
        TRAP_MINE_DAMAGE_TAKEN = "TrapMineDamageTaken";
        TRIPLE_DAMAGE_CHANCE = "TripleDamageChance";
        TRIPLE_DAMAGE_CHANCE_ON_CRIT = "TripleDamageChanceOnCrit";
        UNAFFECTED_BY_NON_INSTANT_LIFE_LEECH = "UnaffectedByNonInstantLifeLeech";
        CANNOT_LEECH[Resource] = "CannotLeech{}";
        CANNOT_LEECH_FROM_SELF[Resource] = "CannotLeech{}FromSelf";
        CONDITION_HAS_DAMAGE[Damage] = "Condition:{}HasDamage";
        CONDITION_IS_HIGHEST_DAMAGE_TYPE[Damage] = "Condition:{}IsHighestDamageType";
        IGNORE_RESISTANCE[Damage] = "Ignore{}Resistance";
        INSTANT_LEECH[Resource] = "Instant{}Leech";
        LEECH_AMOUNT[Resource] = "{}LeechAmount";
        LEECH_RATE[Resource] = "{}LeechRate";
        LUCKY_HITS_CHANCE_OF[Damage] = "{}LuckyHitsChance";
        ON_HIT[Resource] = "{}OnHit";
        ON_KILL[Resource] = "{}OnKill";
        SELF_ON_HIT[Resource] = "Self{}OnHit";
        PENETRATION[Damage] = "{}Penetration";
        PENETRATION_MINIMUM[Damage] = "{}PenetrationMinimum";
        // O-f: ailments
        AILMENT_EFFECT = "AilmentEffect";
        AILMENTS_ARE_NEVER_FROM_CRIT = "AilmentsAreNeverFromCrit";
        ALL_DAMAGE_CONTRIBUTES_TO_ELEMENTAL_AILMENTS = "AllDamageContributesToElementalAilments";
        BLEED_CHANCE = "BleedChance";
        DOT_MULTIPLIER = "DotMultiplier";
        DOUBLE_ENEMY_STUN_DURATION_CHANCE = "DoubleEnemyStunDurationChance";
        DROPS_BURNING_GROUND = "DropsBurningGround";
        ENEMY_AILMENT_DURATION = "EnemyAilmentDuration";
        ENEMY_AILMENT_THRESHOLD = "EnemyAilmentThreshold";
        ENEMY_IMMOBILISATION_BUILDUP = "EnemyImmobilisationBuildup";
        ENEMY_KNOCKBACK_DISTANCE = "EnemyKnockbackDistance";
        ENEMY_STUN_DURATION_ON_CRIT = "EnemyStunDurationOnCrit";
        ENEMY_STUN_THRESHOLD = "EnemyStunThreshold";
        HOARFROST_FREEZE_DURATION = "HoarfrostFreezeDuration";
        IGNITE_DPS_AS_BURNING_GROUND = "IgniteDpsAsBurningGround";
        IMMOBILISATION_BUILDUP = "ImmobilisationBuildup";
        KNOCKBACK = "Knockback";
        POISE_THRESHOLD = "PoiseThreshold";
        POISON_DPS_AS_CAUSTIC_GROUND = "PoisonDpsAsCausticGround";
        SELF_DOUBLE_STUN_DURATION_CHANCE = "SelfDoubleStunDurationChance";
        SELF_KNOCKBACK_CHANCE = "SelfKnockbackChance";
        STUN_BUILDUP = "StunBuildup";
        AS_THOUGH_DEALING[Inflicted] = "{}AsThoughDealing";
        CAN_INFLICT[Inflicted] = "Can{}";
        CAN_INFLICT_WITH[Damage][Inflicted] = "{}Can{}";
        CANNOT_INFLICT[Inflicted] = "Cannot{}";
        CANNOT_INFLICT_WITH[Damage][Inflicted] = "{}Cannot{}";
        AILMENT_HIT_DAMAGE[Inflicted][Damage] = "{}{}HitDamage";
        AILMENT_CRIT_DAMAGE[Inflicted][Damage] = "{}{}CritDamage";
        BUILDUP_WITH[Damage][Inflicted] = "{}{}Buildup";
        CAN_STACK[Dotting] = "{}CanStack";
        STACKS[Dotting] = "{}Stacks";
        MULTIPLIER_STACKS[Dotting] = "Multiplier:{}Stacks";
        CONDITION_SINGLE[Dotting] = "Condition:Single{}";
        FASTER[Dotting] = "{}Faster";
        SLOWER[Dotting] = "{}Slower";
        SELF_FASTER[Dotting] = "Self{}Faster";
        DURATION_BASE[Dotting] = "{}DurationBase";
        TO_CHAOS[Dotting] = "{}ToChaos";
        TO_FIRE[Dotting] = "{}ToFire";
        ENEMY_DURATION[Ailment] = "Enemy{}Duration";
        ENEMY_AILMENT_DURATION_OF[AilmentKind] = "Enemy{}AilmentDuration";
        SELF_AILMENT_DURATION_OF[AilmentKind] = "Self{}AilmentDuration";
        ENEMY_CHANCE[Ailment] = "Enemy{}Chance";
        SELF_CHANCE[Ailment] = "Self{}Chance";
        SELF_MAGNITUDE[Ailment] = "Self{}Magnitude";
        THRESHOLD[Poise] = "{}Threshold";
        BUILDUP[Poise] = "{}Buildup";
        ENEMY_BUILDUP[Poise] = "Enemy{}Buildup";
        PIN_BUILDUP_INSTEAD_OF[Poise] = "PinBuildupInsteadOf{}Buildup";
        // O-g: damage over time of the skill, combined damage
        DOT_CAN_STACK = "DotCanStack";
        DOT_CAN_STACK_AS_TOTEMS = "DotCanStackAsTotems";
        DOT_IS_BURNING_GROUND = "dotIsBurningGround";
        DOT_IS_CAUSTIC_GROUND = "dotIsCausticGround";
        DOT_IS_HERALD_OF_ASH = "dotIsHeraldOfAsh";
        HEARTBOUND_LOOP_SELF_DAMAGE = "HeartboundLoopSelfDamage";
        MULTIPLIER_SACRIFICIAL_FLAME = "Multiplier:SacrificialFlame";
        PARRY_DEBUFF_DURATION = "ParryDebuffDuration";
        PARRY_DEBUFF_MAGNITUDE = "ParryDebuffMagnitude";
        PARRY_RANGE_NON_PROJ = "ParryRangeNonProj";
        PARRY_RANGE_PROJ = "ParryRangeProj";
        TRAUMA_SELF_DAMAGE_TAKEN_LIFE = "TraumaSelfDamageTakenLife";
        DOT_MULTIPLIER_OF[Damage] = "{}DotMultiplier";
        AFFECTED_BY_AURA_MOD = "AffectedByAuraMod";
        ALLIES_AURAS_CANNOT_AFFECT_SELF = "AlliesAurasCannotAffectSelf";
        APPLY_CRITICAL_WEAKNESS = "ApplyCriticalWeakness";
        AURA_BUFF_EFFECT = "AuraBuffEffect";
        AURA_EFFECT_ON_SELF = "AuraEffectOnSelf";
        BREACH_FLAME_ONLY_BLUE = "BreachFlameOnlyBlue";
        BREACH_FLAME_ONLY_RED = "BreachFlameOnlyRed";
        BUFF_EFFECT_ON_PLAYER = "BuffEffectOnPlayer";
        CAN_PARRY = "CanParry";
        CANNOT_GAIN_WARCRY_BUFFS = "CannotGainWarcryBuffs";
        CANNOT_SHARE_WARCRY_BUFFS = "CannotShareWarcryBuffs";
        COMBUSTION_FIRE_RESIST = "CombustionFireResist";
        CONDITION_CAN_WITHER = "Condition:CanWither";
        CONDITION_IGNITED = "Condition:Ignited";
        CONDITION_ON_CONSECRATED_GROUND = "Condition:OnConsecratedGround";
        CONSECRATED_GROUND_EFFECT = "ConsecratedGroundEffect";
        CURSE_LIMIT_IS_MAXIMUM_POWER_CHARGES = "CurseLimitIsMaximumPowerCharges";
        CURSES_IGNORE_CURSE_LIMIT = "CursesIgnoreCurseLimit";
        CURSES_IGNORE_HEXPROOF = "CursesIgnoreHexproof";
        DEBUFF_EFFECT = "DebuffEffect";
        ENEMY_CURSE_LIMIT = "EnemyCurseLimit";
        ENEMY_MARK_LIMIT = "EnemyMarkLimit";
        EXTRA_AURA_DEBUFF_EFFECT = "ExtraAuraDebuffEffect";
        EXTRA_AURA_EFFECT = "ExtraAuraEffect";
        EXTRA_CURSE = "ExtraCurse";
        EXTRA_EMPOWERED_ATTACKS = "ExtraEmpoweredAttacks";
        HEXPROOF = "Hexproof";
        IMPALE_ADDITIONAL_DURATION_CHANCE = "ImpaleAdditionalDurationChance";
        IMPALE_STACKS_MAX = "ImpaleStacksMax";
        IMPROVED_MANA_APPLIES_TO_SHOCK_EFFECT = "ImprovedManaAppliesToShockEffect";
        MANA_APPLIES_TO_SHOCK_EFFECT = "ManaAppliesToShockEffect";
        MANA_REGEN_APPLIES_TO_RAGE_REGEN = "ManaRegenAppliesToRageRegen";
        MINIMUM_WARCRY_POWER = "MinimumWarcryPower";
        MULTIPLIER_EMPOWERING_WARCRY_COUNT = "Multiplier:EmpoweringWarcryCount";
        MULTIPLIER_IMPALE_STACKS = "Multiplier:ImpaleStacks";
        MULTIPLIER_PURPLE_FLAMES_COUNT = "Multiplier:PurpleFlamesCount";
        SELF_AURA_SKILLS_CANNOT_AFFECT_ALLIES = "SelfAuraSkillsCannotAffectAllies";
        SELF_AURAS_CANNOT_AFFECT_ALLIES = "SelfAurasCannotAffectAllies";
        SELF_AURAS_ONLY_AFFECT_YOU = "SelfAurasOnlyAffectYou";
        SOCKETED_CURSES_ADDITIONAL_LIMIT = "SocketedCursesAdditionalLimit";
        SOCKETED_CURSES_HEX_LIMIT_VALUE = "SocketedCursesHexLimitValue";
        WARCRY_POWER = "WarcryPower";
        WARCRY_POWER_CAP = "WarcryPowerCap";
        WARCRY_POWER_PER = "WarcryPowerPer";
        WITHER_EFFECT = "WitherEffect";
        WITHER_EFFECT_STACK = "WitherEffectStack";
        WITHER_PLAYER_EFFECT_STACK = "WitherPlayerEffectStack";
        // Start of calcs.perform
        ALCHEMISTS_GENIUS = "AlchemistsGenius";
        FLASK_EFFECT = "FlaskEffect";
        FLASK_CHARGES_GAINED = "FlaskChargesGained";
        CONDITION_BANNER_PLANTED = "Condition:BannerPlanted";
        MAXIMUM_VALOUR = "MaximumValour";
        MULTIPLIER_VALOUR_STACKS = "Multiplier:ValourStacks";
        MULTIPLIER_BANNER_VALOUR = "Multiplier:BannerValour";
        CRY_WOLF_MINIMUM_POWER = "CryWolfMinimumPower";
        WARCRY_INFINITE_POWER = "WarcryInfinitePower";
        ENEMY_MODIFIER = "EnemyModifier";
        ABYSSAL_WASTED = "AbyssalWasted";
        ABYSSAL_WASTING_IMPLIES_CONDITION = "AbyssalWastingImpliesCondition";
        BRANDS_ATTACHED_LIMIT = "BrandsAttachedLimit";
        MULTIPLIER_CONFIG_BRANDS_ATTACHED_TO_ENEMY = "Multiplier:ConfigBrandsAttachedToEnemy";
        MULTIPLIER_CONFIG_ACTIVE_BRANDS = "Multiplier:ConfigActiveBrands";
        MULTIPLIER_HEX_DOOM_STACK = "Multiplier:HexDoomStack";
        MAX_DOOM = "MaxDoom";
        DOOM_EFFECT = "DoomEffect";
        SHOCKED_GROUND_EFFECT = "ShockedGroundEffect";
        SKITTERBOTS_CANNOT_SHOCK = "SkitterbotsCannotShock";
        SKITTERBOTS_CANNOT_CHILL = "SkitterbotsCannotChill";
        CONDITION_SHOCKED = "Condition:Shocked";
        CONDITION_CHILLED = "Condition:Chilled";
        CONDITION_HAVE_COMPANION = "Condition:HaveCompanion";
        EXTRA_MINION_SKILL = "ExtraMinionSkill";
        UMBRAL_WELL = "UmbralWell";
        INFERNAL_ACTIVE = "InfernalActive";
        INFERNAL_EXTRA_FIRE_DAMAGE_MULTIPLIER = "InfernalExtraFireDamageMultiplier";
        LOOT_RARITY = "LootRarity";
        LOOT_QUANTITY_NORMAL_ENEMIES = "LootQuantityNormalEnemies";
        LOOT_QUANTITY = "LootQuantity";
        LOOT_RARITY_MAGIC_ENEMIES = "LootRarityMagicEnemies";
        MAGEBLOOD_EQUIPPED = "MagebloodEquipped";
        MAGES_LEGACY_EFFECT = "MagesLegacyEffect";
        MAGIC_UTILITY_FLASK_EFFECT = "MagicUtilityFlaskEffect";
        FLASK_RECOVERY_RATE = "FlaskRecoveryRate";
        FLASK_DURATION = "FlaskDuration";
        FLASK_CHARGES_GENERATED = "FlaskChargesGenerated";
        UTILITY_FLASK_CHARGES_GENERATED = "UtilityFlaskChargesGenerated";
        LIFE_FLASK_CHARGES_GENERATED = "LifeFlaskChargesGenerated";
        MANA_FLASK_CHARGES_GENERATED = "ManaFlaskChargesGenerated";
        FLASK_LIFE_RECOVERY_LOW_LIFE = "FlaskLifeRecoveryLowLife";
        LIFE_FLASK_RECOVERY_APPLIES_TO_WARD = "LifeFlaskRecoveryAppliesToWard";
        FLASKS_DO_NOT_APPLY_TO_PLAYER = "FlasksDoNotApplyToPlayer";
        CHARM_EFFECT = "CharmEffect";
        MAGIC_CHARM_EFFECT = "MagicCharmEffect";
        CHARM_LIMIT = "CharmLimit";
        CANNOT_USE_CHARMS = "CannotUseCharms";
        GLOBAL_ATTRIBUTE_REQUIREMENTS = "GlobalAttributeRequirements";
        GLOBAL_ITEM_ATTRIBUTE_REQUIREMENTS = "GlobalItemAttributeRequirements";
        GLOBAL_GEM_ATTRIBUTE_REQUIREMENTS = "GlobalGemAttributeRequirements";
        GLOBAL_WEAPON_ATTRIBUTE_REQUIREMENTS = "GlobalWeaponAttributeRequirements";
        GEM_ATTRIBUTE_REQUIREMENTS_SATISFIED_BY_HIGHEST_ATTRIBUTE = "GemAttributeRequirementsSatisfiedByHighestAttribute";
        IGNORE_ATTRIBUTE_REQUIREMENTS = "IgnoreAttributeRequirements";
        IGNORE_MAIN_HAND_STR_REQUIREMENT = "IgnoreMainHandStrRequirement";
        STRENGTH_SATISFIES_MELEE_WEAPONS_AND_SKILLS = "StrengthSatisfiesMeleeWeaponsAndSkills";
        KEYSTONE = "Keystone";
        FLASK_EFFECT_NOT_REMOVED[Resource] = "{}FlaskEffectNotRemoved";
        FLASK_RECOVERY[Resource] = "Flask{}Recovery";
        FLASK_RECOVERY_RATE_OF[Resource] = "Flask{}RecoveryRate";
        FLASK_DOES_NOT_APPLY[Resource] = "{}FlaskDoesNotApply";
        FLASK_APPLIES_TO_ENERGY_SHIELD[Resource] = "{}FlaskAppliesToEnergyShield";
        FLASK_APPLIES_TO_LIFE[Resource] = "{}FlaskAppliesToLife";
        GUARD_FROM_FLASK_RECOVERY[Resource] = "GuardFrom{}FlaskRecovery";
        // The end of calcs.perform
        CHARGE_DURATION = "ChargeDuration";
        POWER_CHARGES_MIN = "PowerChargesMin";
        POWER_CHARGES_MAX = "PowerChargesMax";
        POWER_CHARGES_DURATION = "PowerChargesDuration";
        MAXIMUM_FRENZY_CHARGES_IS_MAXIMUM_POWER_CHARGES = "MaximumFrenzyChargesIsMaximumPowerCharges";
        FRENZY_CHARGES_MAX = "FrenzyChargesMax";
        FRENZY_CHARGES_MIN = "FrenzyChargesMin";
        FRENZY_CHARGES_DURATION = "FrenzyChargesDuration";
        MAXIMUM_ENDURANCE_CHARGES_IS_MAXIMUM_FRENZY_CHARGES = "MaximumEnduranceChargesIsMaximumFrenzyCharges";
        ENDURANCE_CHARGES_MAX = "EnduranceChargesMax";
        ENDURANCE_CHARGES_MIN = "EnduranceChargesMin";
        ENDURANCE_CHARGES_DURATION = "EnduranceChargesDuration";
        SIPHONING_CHARGES_MAX = "SiphoningChargesMax";
        CHALLENGER_CHARGES_MAX = "ChallengerChargesMax";
        BLITZ_CHARGES_MAX = "BlitzChargesMax";
        INSPIRATION_CHARGES_MAX = "InspirationChargesMax";
        CRAB_BARRIERS_MAX = "CrabBarriersMax";
        MINIMUM_ENDURANCE_CHARGES_EQUALS_MINIMUM_BRUTAL_CHARGES = "MinimumEnduranceChargesEqualsMinimumBrutalCharges";
        MINIMUM_ENDURANCE_CHARGES_IS_MAXIMUM_ENDURANCE_CHARGES = "MinimumEnduranceChargesIsMaximumEnduranceCharges";
        MAXIMUM_ENDURANCE_CHARGES_EQUALS_MAXIMUM_BRUTAL_CHARGES = "MaximumEnduranceChargesEqualsMaximumBrutalCharges";
        MINIMUM_POWER_CHARGES_EQUALS_MINIMUM_ABSORPTION_CHARGES = "MinimumPowerChargesEqualsMinimumAbsorptionCharges";
        MINIMUM_POWER_CHARGES_IS_MAXIMUM_POWER_CHARGES = "MinimumPowerChargesIsMaximumPowerCharges";
        MAXIMUM_POWER_CHARGES_EQUALS_MAXIMUM_ABSORPTION_CHARGES = "MaximumPowerChargesEqualsMaximumAbsorptionCharges";
        MINIMUM_FRENZY_CHARGES_EQUALS_MINIMUM_AFFLICTION_CHARGES = "MinimumFrenzyChargesEqualsMinimumAfflictionCharges";
        MINIMUM_FRENZY_CHARGES_IS_MAXIMUM_FRENZY_CHARGES = "MinimumFrenzyChargesIsMaximumFrenzyCharges";
        MAXIMUM_FRENZY_CHARGES_EQUALS_MAXIMUM_AFFLICTION_CHARGES = "MaximumFrenzyChargesEqualsMaximumAfflictionCharges";
        BLOOD_CHARGES_MAX = "BloodChargesMax";
        SPIRIT_CHARGES_MAX = "SpiritChargesMax";
        CONDITION_USE_POWER_CHARGES = "Condition:UsePowerCharges";
        POWER_CHARGES = "PowerCharges";
        POWER_CHARGES_CONVERT_TO_ABSORPTION_CHARGES = "PowerChargesConvertToAbsorptionCharges";
        MULTIPLIER_EXTRA_CONSUMABLE_POWER_CHARGES = "Multiplier:ExtraConsumablePowerCharges";
        CONDITION_USE_FRENZY_CHARGES = "Condition:UseFrenzyCharges";
        FRENZY_CHARGES = "FrenzyCharges";
        FRENZY_CHARGES_CONVERT_TO_AFFLICTION_CHARGES = "FrenzyChargesConvertToAfflictionCharges";
        CONDITION_USE_ENDURANCE_CHARGES = "Condition:UseEnduranceCharges";
        ENDURANCE_CHARGES = "EnduranceCharges";
        ENDURANCE_CHARGES_CONVERT_TO_BRUTAL_CHARGES = "EnduranceChargesConvertToBrutalCharges";
        USE_SIPHONING_CHARGES = "UseSiphoningCharges";
        SIPHONING_CHARGES = "SiphoningCharges";
        USE_CHALLENGER_CHARGES = "UseChallengerCharges";
        CHALLENGER_CHARGES = "ChallengerCharges";
        USE_BLITZ_CHARGES = "UseBlitzCharges";
        BLITZ_CHARGES = "BlitzCharges";
        INSPIRATION_CHARGES = "InspirationCharges";
        USE_GHOST_SHROUDS = "UseGhostShrouds";
        GHOST_SHROUDS = "GhostShrouds";
        BLOOD_CHARGES = "BloodCharges";
        SPIRIT_CHARGES = "SpiritCharges";
        CRAB_BARRIERS = "CrabBarriers";
        HAVE_MAXIMUM_POWER_CHARGES = "HaveMaximumPowerCharges";
        HAVE_MAXIMUM_FRENZY_CHARGES = "HaveMaximumFrenzyCharges";
        HAVE_MAXIMUM_ENDURANCE_CHARGES = "HaveMaximumEnduranceCharges";
        YOUR_FORTIFY_EQUAL_TO_PARENT = "YourFortifyEqualToParent";
        MINIMUM_FORTIFICATION = "MinimumFortification";
        FORTIFIED = "Fortified";
        MULTIPLIER_FORTIFICATION = "Multiplier:Fortification";
        MAXIMUM_FORTIFICATION = "MaximumFortification";
        FORTIFICATION_STACKS = "FortificationStacks";
        CONDITION_NO_FORTIFICATION_MITIGATION = "Condition:NoFortificationMitigation";
        CONDITION_HAVE_MAXIMUM_FORTIFICATION = "Condition:HaveMaximumFortification";
        MAXIMUM_SATIATED = "MaximumSatiated";
        MULTIPLIER_SATIATED_STACK = "Multiplier:SatiatedStack";
        CONDITION_HAVE_MAXIMUM_SATIATED = "Condition:HaveMaximumSatiated";
        ONSLAUGHT = "Onslaught";
        ONSLAUGHT_EFFECT = "OnslaughtEffect";
        FANATICISM = "Fanaticism";
        UNHOLY_MIGHT = "UnholyMight";
        MULTIPLIER_UNHOLY_MIGHT_MAGNITUDE = "Multiplier:UnholyMightMagnitude";
        MYSTICISM = "Mysticism";
        MYSTICISM_EFFECT = "MysticismEffect";
        CHAOTIC_MIGHT = "ChaoticMight";
        BLOODWELL = "Bloodwell";
        BLOODWELL_CHARGES_CONSUMED = "BloodwellChargesConsumed";
        ADRENALINE = "Adrenaline";
        CONVERGENCE = "Convergence";
        HER_EMBRACE = "HerEmbrace";
        CONDITION_PHANTASMAL_MIGHT = "Condition:PhantasmalMight";
        ELUSIVE_EFFECT = "ElusiveEffect";
        NIGHTBLADE_SUPPORTED_ELUSIVE_EFFECT = "NightbladeSupportedElusiveEffect";
        ELUSIVE_EFFECT_MIN_THRESHOLD = "ElusiveEffectMinThreshold";
        WITHERED_STACKS_FROM_YOU = "WitheredStacksFromYou";
        WITHERED_ADDS_CHAOS_HIT_DAMAGE_TAKEN = "WitheredAddsChaosHitDamageTaken";
        WITHERED_ADDS_FIRE_HIT_DAMAGE_TAKEN = "WitheredAddsFireHitDamageTaken";
        CONDITION_CAN_INFLICT_INCISION = "Condition:CanInflictIncision";
        INCISION_EFFECT = "IncisionEffect";
        CONDITION_CAN_BE_WITHERED = "Condition:CanBeWithered";
        CONDITION_ARMOUR_FULLY_BROKEN = "Condition:ArmourFullyBroken";
        FULLY_BROKEN_ARMOUR_EFFECT = "FullyBrokenArmourEffect";
        FULLY_BROKEN_ARMOUR_INCREASES_ALL_DAMAGE_FROM_HITS = "FullyBrokenArmourIncreasesAllDamageFromHits";
        ARMOUR_BREAK_COLD_DAMAGE_TAKEN = "ArmourBreakColdDamageTaken";
        ARMOUR_BREAK_FIRE_DAMAGE_TAKEN = "ArmourBreakFireDamageTaken";
        ARMOUR_BREAK_LIGHTNING_DAMAGE_TAKEN = "ArmourBreakLightningDamageTaken";
        CANNOT_BE_BLINDED = "CannotBeBlinded";
        IGNORE_BLIND_HIT_CHANCE = "IgnoreBlindHitChance";
        BLIND_EFFECT_REVERSED = "BlindEffectReversed";
        CHILL = "Chill";
        SELF_CHILL_EFFECT_IS_REVERSED = "SelfChillEffectIsReversed";
        SLOW_EFFECT_ON_SELF = "SlowEffectOnSelf";
        FREEZE = "Freeze";
        UNRAVELLING = "Unravelling";
        CAN_LEECH_LIFE_ON_FULL_LIFE = "CanLeechLifeOnFullLife";
        CAN_LEECH_ENERGY_SHIELD_ON_FULL_ENERGY_SHIELD = "CanLeechEnergyShieldOnFullEnergyShield";
        MAXIMUM_RAGE = "MaximumRage";
        MINIMUM_RAGE = "MinimumRage";
        MULTIPLIER_RAGE_STACK = "Multiplier:RageStack";
        RAGE_EFFECT = "RageEffect";
        MULTIPLIER_RAGE_EFFECT = "Multiplier:RageEffect";
        MULTIPLIER_RAGE = "Multiplier:Rage";
        CONDITION_RAGE_SPELL_DAMAGE = "Condition:RageSpellDamage";
        CONDITION_HAVE_MAXIMUM_RAGE = "Condition:HaveMaximumRage";
        INHERENT_RAGE_LOSS_DELAY = "InherentRageLossDelay";
        INHERENT_RAGE_LOSS_IS_PREVENTED = "InherentRageLossIsPrevented";
        INHERENT_RAGE_LOSS = "InherentRageLoss";
        MAX_MANA_BURN_STACKS = "MaxManaBurnStacks";
        MULTIPLIER_MANA_BURN_STACKS = "Multiplier:ManaBurnStacks";
        EFFECTIVE_MANA_BURN_STACKS = "EffectiveManaBurnStacks";
        CONDITION_WEEPING_WOUNDS_INSTEAD_OF_MANA_BURN = "Condition:WeepingWoundsInsteadOfManaBurn";
        MULTIPLIER_WEEPING_WOUNDS_STACKS = "Multiplier:WeepingWoundsStacks";
        MULTIPLIER_EFFECTIVE_MANA_BURN_STACKS = "Multiplier:EffectiveManaBurnStacks";
        COVERED_IN_FROST_EFFECT = "CoveredInFrostEffect";
        HAS_MALEDICTION = "HasMalediction";
        HAS_MADDENING_PRESENCE = "HasMaddeningPresence";
        HAS_SHAPERS_PRESENCE = "HasShapersPresence";
        CONDITION_CAN_HAVE_SOUL_EATER = "Condition:CanHaveSoulEater";
        SOUL_EATER_MAX = "SoulEaterMax";
        CRUELTY = "Cruelty";
        CONDITION_CAN_GAIN_SATIATED = "Condition:CanGainSatiated";
        CONDITION_SLOWED = "Condition:Slowed";
        DECAY_INFLICTED = "DecayInflicted";
        DECAY_INFLICTED_PER_SECOND = "DecayInflictedPerSecond";
        ENEMY_ALWAYS_DECAYED = "EnemyAlwaysDecayed";
        DECAY_INTERACTION = "DecayInteraction";
        LASTING_VAL[Lasting] = "{}Val";
        LASTING_BASE[Lasting] = "{}Base";
        LASTING_OVERRIDE[Lasting] = "{}Override";
        LASTING_MINIMUM[Lasting] = "{}Minimum";
        LASTING_MAX[Lasting] = "{}Max";
        CONDITION_ALREADY[Lasting] = "Condition:Already{}ed";
        CHILL_CAN_STACK = "ChillCanStack";
        MULTIPLIER_CHILL_STACKS = "Multiplier:ChillStacks";
        CHILL_STACKS_MAX = "ChillStacksMax";
        CHILL_EFFECT_INC_DAMAGE_TAKEN = "ChillEffectIncDamageTaken";
        SHOCK_CAN_STACK = "ShockCanStack";
        MULTIPLIER_SHOCK_STACKS = "Multiplier:ShockStacks";
        SHOCK_STACKS_MAX = "ShockStacksMax";
        ABYSSAL_WASTING_EFFECT = "AbyssalWastingEffect";
        ABYSSAL_WASTING_ALSO_GRANTS = "AbyssalWastingAlsoGrants";
        DISABLE_WEAPONS = "DisableWeapons";
        MULTIPLIER_CHILL_EFFECT = "Multiplier:ChillEffect";
        MULTIPLIER_SHOCK_EFFECT = "Multiplier:ShockEffect";
        DAMAGE_TAKEN_CONSECRATED_GROUND = "DamageTakenConsecratedGround";
    } alias {
        PHYSICAL_DAMAGE_REDUCTION = DAMAGE_REDUCTION[Damage::Physical];
        CHAOS_DOT_MULTIPLIER = DOT_MULTIPLIER_OF[Damage::Chaos];
        FIRE_DOT_MULTIPLIER = DOT_MULTIPLIER_OF[Damage::Fire];
        PIN_BUILDUP_INSTEAD_OF_HEAVY_STUN_BUILDUP = PIN_BUILDUP_INSTEAD_OF[Poise::HeavyStun];
        ENEMY_FREEZE_BUILDUP = ENEMY_BUILDUP[Poise::Freeze];
        ENEMY_HEAVY_STUN_BUILDUP = ENEMY_BUILDUP[Poise::HeavyStun];
        ENEMY_PIN_BUILDUP = ENEMY_BUILDUP[Poise::Pin];
        SELF_ELEMENTAL_AILMENT_DURATION = SELF_AILMENT_DURATION_OF[AilmentKind::Elemental];
        MANA_COST_BASE = COST_BASE[Cost::Mana];
        LIFE_COST_BASE = COST_BASE[Cost::Life];
        ARMOUR = RESOURCE[Resource::Armour];
        LIFE = RESOURCE[Resource::Life];
        MANA = RESOURCE[Resource::Mana];
        ENERGY_SHIELD = RESOURCE[Resource::EnergyShield];
        EVASION = RESOURCE[Resource::Evasion];
        WARD = RESOURCE[Resource::Ward];
    }
}

names! {
    /// A field of an output table
    field Field {
        // Attributes and pools
        LOWEST_ATTRIBUTE = "LowestAttribute";
        TOTAL_ATTR = "TotalAttr";
        DEVOTION = "Devotion";
        TRIBUTE = "Tribute";
        LOW_LIFE_PERCENTAGE = "LowLifePercentage";
        FULL_LIFE_PERCENTAGE = "FullLifePercentage";
        CHAOS_INOCULATION = "ChaosInoculation";
        LIFE_BEFORE_CHAOS_INOCULATION = "LifeBeforeChaosInoculation";
        LOWEST_OF_MAXIMUM_LIFE_AND_MAXIMUM_MANA = "LowestOfMaximumLifeAndMaximumMana";
        MAXIMUM_ENERGY_SHIELD = "MaximumEnergyShield";
        ATTRIBUTE[Attribute] = "{}";
        RESOURCE[Resource] = "{}";
        RADIUS[Aura] = "{}Radius";
        RADIUS_METRES[Aura] = "{}RadiusMetres";
        RADIUS_MOD[Aura] = "{}Mod";
        HAS_OVERRIDE[Resource] = "{}HasOverride";
        // D-a: resistances, reservation, block
        DAMAGE_REDUCTION_MAX = "DamageReductionMax";
        NIGHTGUARD = "Nightguard";
        RESERVED_NIGHTGUARD = "ReservedNightguard";
        UNRESERVED_NIGHTGUARD = "UnreservedNightguard";
        ACTION_SPEED_MOD = "ActionSpeedMod";
        WARD_ON_ALL_ARMOUR_ITEMS = "WardOnAllArmourItems";
        ENERGY_SHIELD_ON_ALL_ARMOUR_ITEMS = "EnergyShieldOnAllArmourItems";
        ARMOUR_ON_ALL_ARMOUR_ITEMS = "ArmourOnAllArmourItems";
        EVASION_ON_ALL_ARMOUR_ITEMS = "EvasionOnAllArmourItems";
        BLOCK_CHANCE_MAX = "BlockChanceMax";
        BLOCK_CHANCE_OVER_CAP = "BlockChanceOverCap";
        SPELL_BLOCK_CHANCE_OVER_CAP = "SpellBlockChanceOverCap";
        SHIELD_BLOCK_CHANCE = "ShieldBlockChance";
        SPELL_BLOCK_CHANCE_MAX = "SpellBlockChanceMax";
        DAMAGE_REDUCTION_MAX_OF[Damage] = "{}DamageReductionMax";
        BASE_DAMAGE_REDUCTION[Damage] = "Base{}DamageReduction";
        BASE_DAMAGE_REDUCTION_WHEN_HIT[Damage] = "Base{}DamageReductionWhenHit";
        RESIST[Damage] = "{}Resist";
        RESIST_TOTAL[Damage] = "{}ResistTotal";
        RESIST_OVER_CAP[Damage] = "{}ResistOverCap";
        RESIST_OVER_75[Damage] = "{}ResistOver75";
        RESIST_OVER_TIME[Damage] = "{}ResistOverTime";
        MISSING_RESIST[Damage] = "Missing{}Resist";
        TOTEM_RESIST[Damage] = "Totem{}Resist";
        TOTEM_RESIST_TOTAL[Damage] = "Totem{}ResistTotal";
        TOTEM_RESIST_OVER_CAP[Damage] = "Totem{}ResistOverCap";
        MISSING_TOTEM_RESIST[Damage] = "MissingTotem{}Resist";
        RESERVED[Resource] = "{}Reserved";
        UNRESERVED[Resource] = "{}Unreserved";
        UNCANCELLABLE_RESERVATION[Resource] = "{}UncancellableReservation";
        CANCELLABLE_RESERVATION[Resource] = "{}CancellableReservation";
        RESERVED_PERCENT[Resource] = "{}ReservedPercent";
        UNRESERVED_PERCENT[Resource] = "{}UnreservedPercent";
        WARD_ON[Slot] = "WardOn{}";
        ENERGY_SHIELD_ON[Slot] = "EnergyShieldOn{}";
        ARMOUR_ON[Slot] = "ArmourOn{}";
        EVASION_ON[Slot] = "EvasionOn{}";
        LOWEST_OF_ARMOUR_AND_EVASION_ON[Slot] = "LowestOfArmourAndEvasionOn{}";
        BLOCK[Block] = "{}";
        // D-b: resource conversion, evasion, suppression, dodge
        EFFECTIVE_AVERAGE_BLOCK_CHANCE = "EffectiveAverageBlockChance";
        BLOCK_EFFECT = "BlockEffect";
        SHOW_BLOCK_EFFECT = "ShowBlockEffect";
        DAMAGE_TAKEN_ON_BLOCK = "DamageTakenOnBlock";
        ARMOUR_DEFENSE = "ArmourDefense";
        RAW_ARMOUR_DEFENSE = "RawArmourDefense";
        MELEE_EVASION = "MeleeEvasion";
        PROJECTILE_EVASION = "ProjectileEvasion";
        SPELL_EVASION = "SpellEvasion";
        SPELL_PROJECTILE_EVASION = "SpellProjectileEvasion";
        LOWEST_OF_ARMOUR_AND_EVASION = "LowestOfArmourAndEvasion";
        CAPPING_ES = "CappingES";
        ENERGY_SHIELD_RECOVERY_CAP = "EnergyShieldRecoveryCap";
        EVADE_CHANCE = "EvadeChance";
        // MELEE_EVADE_CHANCE to SPELL_PROJECTILE_EVADE_CHANCE are members of EVADE_CHANCE_OF.
        SPLIT_EVADE = "splitEvade";
        NO_SPLIT_EVADE = "noSplitEvade";
        DEFLECTION_RATING = "DeflectionRating";
        DEFLECT_CHANCE = "DeflectChance";
        DEFLECT_EFFECT = "DeflectEffect";
        SPELL_SUPPRESSION_CHANCE = "SpellSuppressionChance";
        SPELL_SUPPRESSION_EFFECT = "SpellSuppressionEffect";
        EFFECTIVE_SPELL_SUPPRESSION_CHANCE = "EffectiveSpellSuppressionChance";
        SPELL_SUPPRESSION_CHANCE_OVER_CAP = "SpellSuppressionChanceOverCap";
        ATTACK_DODGE_CHANCE = "AttackDodgeChance";
        EFFECTIVE_ATTACK_DODGE_CHANCE = "EffectiveAttackDodgeChance";
        SPELL_DODGE_CHANCE = "SpellDodgeChance";
        EFFECTIVE_SPELL_DODGE_CHANCE = "EffectiveSpellDodgeChance";
        ATTACK_DODGE_CHANCE_OVER_CAP = "AttackDodgeChanceOverCap";
        SPELL_DODGE_CHANCE_OVER_CAP = "SpellDodgeChanceOverCap";
        ENEMY_SKILL_TIME = "enemySkillTime";
        EFFECTIVE_BLOCK[Block] = "Effective{}";
        GEAR[Resource] = "Gear:{}";
        // D-c: recovery, avoidance, ailments on self
        ANY_RECOUP = "anyRecoup";
        ENERGY_SHIELD_RECHARGE_APPLIES_TO_LIFE = "EnergyShieldRechargeAppliesToLife";
        ENERGY_SHIELD_RECHARGE_APPLIES_TO_ENERGY_SHIELD = "EnergyShieldRechargeAppliesToEnergyShield";
        LIFE_RECHARGE = "LifeRecharge";
        ENERGY_SHIELD_RECHARGE = "EnergyShieldRecharge";
        ENERGY_SHIELD_RECHARGE_DELAY = "EnergyShieldRechargeDelay";
        MOVEMENT_SPEED_MOD = "MovementSpeedMod";
        EFFECTIVE_MOVEMENT_SPEED_MOD = "EffectiveMovementSpeedMod";
        BLIND_EFFECT_MOD = "BlindEffectMod";
        WEAPON_SWAP_SPEED = "WeaponSwapSpeed";
        WEAPON_SWAP_SPEED_MOD = "WeaponSwapSpeedMod";
        LIFE_ON_BLOCK = "LifeOnBlock";
        LIFE_ON_SUPPRESS = "LifeOnSuppress";
        MANA_ON_BLOCK = "ManaOnBlock";
        WARD_ON_BLOCK = "WardOnBlock";
        ENERGY_SHIELD_ON_BLOCK = "EnergyShieldOnBlock";
        ENERGY_SHIELD_ON_SPELL_BLOCK = "EnergyShieldOnSpellBlock";
        ENERGY_SHIELD_ON_SUPPRESS = "EnergyShieldOnSuppress";
        SPECIFIC_TYPE_AVOIDANCE = "specificTypeAvoidance";
        AVOID_PROJECTILES_CHANCE = "AvoidProjectilesChance";
        AVOID_ALL_DAMAGE_FROM_HITS_CHANCE = "AvoidAllDamageFromHitsChance";
        BLIND_AVOID_CHANCE = "BlindAvoidChance";
        IMPALE_AVOID_CHANCE = "ImpaleAvoidChance";
        CORRUPTED_BLOOD_IMMUNITY = "CorruptedBloodImmunity";
        MAIM_IMMUNITY = "MaimImmunity";
        HINDER_IMMUNITY = "HinderImmunity";
        KNOCKBACK_IMMUNITY = "KnockbackImmunity";
        AILMENT_THRESHOLD = "AilmentThreshold";
        CURSE_AVOID_CHANCE = "CurseAvoidChance";
        SILENCE_AVOID_CHANCE = "SilenceAvoidChance";
        CRIT_EXTRA_DAMAGE_REDUCTION = "CritExtraDamageReduction";
        LIGHT_RADIUS_MOD = "LightRadiusMod";
        CURSE_EFFECT_ON_SELF = "CurseEffectOnSelf";
        EXPOSURE_EFFECT_ON_SELF = "ExposureEffectOnSelf";
        WITHER_EFFECT_ON_SELF = "WitherEffectOnSelf";
        DEBUFF_EXPIRATION_RATE = "DebuffExpirationRate";
        DEBUFF_EXPIRATION_MODIFIER = "DebuffExpirationModifier";
        SHOW_DEBUFF_EXPIRATION_MODIFIER = "showDebuffExpirationModifier";
        SELF_BLIND_DURATION = "SelfBlindDuration";
        RECOVERY_RATE_MOD[Resource] = "{}RecoveryRateMod";
        REGEN[Resource] = "{}Regen";
        REGEN_INC[Resource] = "{}RegenInc";
        DEGEN[Resource] = "{}Degen";
        RECOVERY[Resource] = "{}Recovery";
        REGEN_RECOVERY[Resource] = "{}RegenRecovery";
        REGEN_PERCENT[Resource] = "{}RegenPercent";
        RECOUP[Resource] = "{}Recoup";
        DAMAGE_RECOUP[Damage][Resource] = "{}{}Recoup";
        PSEUDO_RECOUP[Resource] = "PhysicalDamageMitigated{}PseudoRecoup";
        PSEUDO_RECOUP_DURATION[Resource] = "PhysicalDamageMitigated{}PseudoRecoupDuration";
        AVOID_DAMAGE_CHANCE[Damage] = "Avoid{}DamageChance";
        AILMENT_AVOID_CHANCE[Ailment] = "{}AvoidChance";
        SELF_DURATION[Ailment] = "Self{}Duration";
        SELF_EFFECT[Ailment] = "Self{}Effect";
        // E-a: enemy damage, damage taken as, damage taken multipliers, hit mitigation
        NOT_HIT_CHANCE[Category] = "{}NotHitChance";
        // E-a reads it by configInput.enemyDamageType, D-b writes four members.
        EVADE_CHANCE_OF[Category] = "{}EvadeChance";
        CONFIGURED_NOT_HIT_CHANCE = "ConfiguredNotHitChance";
        CONFIGURED_EVADE_CHANCE = "ConfiguredEvadeChance";
        TOTAL_ENEMY_DAMAGE = "totalEnemyDamage";
        TOTAL_ENEMY_DAMAGE_IN = "totalEnemyDamageIn";
        ENEMY_PEN[Damage] = "{}EnemyPen";
        ENEMY_DAMAGE_MULT[Damage] = "{}EnemyDamageMult";
        ENEMY_OVERWHELM[Damage] = "{}EnemyOverwhelm";
        ENEMY_DAMAGE[Damage] = "{}EnemyDamage";
        ENEMY_CRIT_CHANCE = "EnemyCritChance";
        ENEMY_CRIT_EFFECT = "EnemyCritEffect";
        TAKEN_DAMAGE[Damage] = "{}TakenDamage";
        TOTAL_TAKEN_DAMAGE = "totalTakenDamage";
        ANY_TAKEN_REFLECT = "AnyTakenReflect";
        TAKEN_HIT_MULT[Damage] = "{}TakenHitMult";
        HIT_TAKEN_HIT_MULT[HitSource] = "{}TakenHitMult";
        DAMAGE_HIT_TAKEN_HIT_MULT[Damage][HitSource] = "{}{}TakenHitMult";
        TAKEN_REFLECT[Damage] = "{}TakenReflect";
        TAKEN_DOT_MULT[Damage] = "{}TakenDotMult";
        TOTAL_TAKEN_HIT = "totalTakenHit";
        RESIST_WHEN_HIT[Damage] = "{}ResistWhenHit";
        TAKEN_FLAT[Damage] = "{}takenFlat";
        DAMAGE_REDUCTION[Damage] = "{}DamageReduction";
        EFFECTIVE_APPLIED_ARMOUR[Damage] = "{}EffectiveAppliedArmour";
        RESIST_TAKEN_HIT_MULTI[Damage] = "{}ResistTakenHitMulti";
        AFTER_REDUCTION_TAKEN_HIT_MULTI[Damage] = "{}AfterReductionTakenHitMulti";
        BASE_TAKEN_HIT_MULT[Damage] = "{}BaseTakenHitMult";
        TAKEN_HIT[Damage] = "{}TakenHit";
        TAKEN_REFLECT_MULT[Damage] = "{}TakenReflectMult";
        // E-b: stun, pools before a hit, hits to die
        STUN_THRESHOLD = "StunThreshold";
        STUN_AVOID_CHANCE = "StunAvoidChance";
        STUN_DURATION = "StunDuration";
        BLOCK_DURATION = "BlockDuration";
        INTERRUPT_STUN_AVOID_CHANCE = "InterruptStunAvoidChance";
        SELF_STUN_CHANCE = "SelfStunChance";
        LIFE_RECOVERABLE = "LifeRecoverable";
        CAPPING_LIFE = "CappingLife";
        PREVENTED_LIFE_LOSS = "preventedLifeLoss";
        PREVENTED_LIFE_LOSS_BELOW_HALF = "preventedLifeLossBelowHalf";
        PREVENTED_LIFE_LOSS_TOTAL = "preventedLifeLossTotal";
        LIFE_HIT_POOL = "LifeHitPool";
        ANY_BYPASS = "AnyBypass";
        MINIMUM_BYPASS = "MinimumBypass";
        ENERGY_SHIELD_BYPASS[Damage] = "{}EnergyShieldBypass";
        EHP_SECTION_ANY_SPECIFIC_TYPES = "ehpSectionAnySpecificTypes";
        ONLY_SHARED_MIND_OVER_MATTER = "OnlySharedMindOverMatter";
        ANY_SPECIFIC_MIND_OVER_MATTER = "AnySpecificMindOverMatter";
        SHARED_MIND_OVER_MATTER = "sharedMindOverMatter";
        SHARED_MANA_EFFECTIVE_LIFE = "sharedManaEffectiveLife";
        SHARED_MOM_HIT_POOL = "sharedMoMHitPool";
        MIND_OVER_MATTER[Damage] = "{}MindOverMatter";
        MANA_EFFECTIVE_LIFE[Damage] = "{}ManaEffectiveLife";
        MOM_HIT_POOL[Damage] = "{}MoMHitPool";
        ANY_GUARD = "AnyGuard";
        ONLY_SHARED_GUARD = "OnlySharedGuard";
        SHARED_GUARD_ABSORB_RATE = "sharedGuardAbsorbRate";
        SHARED_GUARD_ABSORB = "sharedGuardAbsorb";
        GUARD_ABSORB_RATE[Damage] = "{}GuardAbsorbRate";
        GUARD_ABSORB[Damage] = "{}GuardAbsorb";
        ANY_AEGIS = "AnyAegis";
        SHARED_AEGIS = "sharedAegis";
        SHARED_ELEMENTAL_AEGIS = "sharedElementalAegis";
        AEGIS[Damage] = "{}Aegis";
        AEGIS_DISPLAY[Damage] = "{}AegisDisplay";
        FROST_SHIELD_LIFE = "FrostShieldLife";
        FROST_SHIELD_DAMAGE_MITIGATION = "FrostShieldDamageMitigation";
        SPECTRE_ALLY_DAMAGE_MITIGATION = "SpectreAllyDamageMitigation";
        TOTAL_SPECTRE_LIFE = "TotalSpectreLife";
        TOTEM_ALLY_DAMAGE_MITIGATION = "TotemAllyDamageMitigation";
        TOTAL_TOTEM_LIFE = "TotalTotemLife";
        VAAL_REJUVENATION_TOTEM_ALLY_DAMAGE_MITIGATION = "VaalRejuvenationTotemAllyDamageMitigation";
        TOTAL_VAAL_REJUVENATION_TOTEM_LIFE = "TotalVaalRejuvenationTotemLife";
        RADIANCE_SENTINEL_ALLY_DAMAGE_MITIGATION = "RadianceSentinelAllyDamageMitigation";
        TOTAL_RADIANCE_SENTINEL_LIFE = "TotalRadianceSentinelLife";
        COMPANION_ALLY_DAMAGE_MITIGATION = "CompanionAllyDamageMitigation";
        TOTAL_COMPANION_LIFE = "TotalCompanionLife";
        SOUL_LINK_MITIGATION = "SoulLinkMitigation";
        ALLIED_ENERGY_SHIELD = "AlliedEnergyShield";
        VAAL_ARCTIC_ARMOUR_LIFE = "VaalArcticArmourLife";
        VAAL_ARCTIC_ARMOUR_MITIGATION = "VaalArcticArmourMitigation";
        TOTAL_POOL[Damage] = "{}TotalPool";
        TOTAL_HIT_POOL[Damage] = "{}TotalHitPool";
        NUMBER_OF_DAMAGING_HITS = "NumberOfDamagingHits";
        RECOUPABLE_DAMAGE_TAKEN[Damage] = "{}RecoupableDamageTaken";
        LIFE_LOSS_LOST_OVER_TIME = "LifeLossLostOverTime";
        LIFE_BELOW_HALF_LOSS_LOST_OVER_TIME = "LifeBelowHalfLossLostOverTime";
        CONFIGURED_DAMAGE_CHANCE = "ConfiguredDamageChance";
        NUMBER_OF_MITIGATED_DAMAGING_HITS = "NumberOfMitigatedDamagingHits";
        TOTAL_NUMBER_OF_HITS = "TotalNumberOfHits";
        TOTAL_EHP = "TotalEHP";
        EHP_SURVIVAL_TIME = "EHPSurvivalTime";
        // E-c: recoup, maximum hits, damage over time
        ELEMENTAL_RECOUP[Resource] = "Elemental{}Recoup";
        TOTAL_RECOUP_RECOVERY[Resource] = "Total{}RecoupRecovery";
        TOTAL_PSEUDO_RECOUP[Resource] = "Total{}PseudoRecoup";
        RECOUP_RECOVERY_MAX[Resource] = "{}RecoupRecoveryMax";
        RECOUP_RECOVERY_AVG[Resource] = "{}RecoupRecoveryAvg";
        LIFE_LOSS_LOST_MAX = "LifeLossLostMax";
        LIFE_LOSS_LOST_AVG = "LifeLossLostAvg";
        NET_LIFE_RECOUP_AND_LOSS_LOST_OVER_TIME_MAX = "netLifeRecoupAndLossLostOverTimeMax";
        NET_LIFE_RECOUP_AND_LOSS_LOST_OVER_TIME_AVG = "netLifeRecoupAndLossLostOverTimeAvg";
        SHOW_NET_RECOUP = "showNetRecoup";
        PVP_TOTAL_TAKEN_HIT = "PvPTotalTakenHit";
        MAXIMUM_HIT_TAKEN[Damage] = "{}MaximumHitTaken";
        SECOND_MINIMAL_MAXIMUM_HIT_TAKEN = "SecondMinimalMaximumHitTaken";
        DOT_EHP[Damage] = "{}DotEHP";
        BUILD_DEGEN[Damage] = "{}BuildDegen";
        TOTAL_BUILD_DEGEN = "TotalBuildDegen";
        NET_LIFE_REGEN = "NetLifeRegen";
        NET_MANA_REGEN = "NetManaRegen";
        NET_ENERGY_SHIELD_REGEN = "NetEnergyShieldRegen";
        NET_WARD_REGEN = "NetWardRegen";
        TOTAL_NET_REGEN = "TotalNetRegen";
        ENEMY_DEGEN[Damage] = "{}EnemyDegen";
        TOTAL_DEGEN = "TotalDegen";
        COMPREHENSIVE_NET_LIFE_REGEN = "ComprehensiveNetLifeRegen";
        COMPREHENSIVE_NET_MANA_REGEN = "ComprehensiveNetManaRegen";
        COMPREHENSIVE_NET_ENERGY_SHIELD_REGEN = "ComprehensiveNetEnergyShieldRegen";
        COMPREHENSIVE_NET_WARD_REGEN = "ComprehensiveNetWardRegen";
        COMPREHENSIVE_TOTAL_NET_REGEN = "ComprehensiveTotalNetRegen";
        // O-a to O-c: skill preparation, damage
        ACTIVE_BRAND_LIMIT = "ActiveBrandLimit";
        ACTIVE_EARTHQUAKE_LIMIT = "ActiveEarthquakeLimit";
        ACTIVE_MINE_LIMIT = "ActiveMineLimit";
        ACTIVE_MINION_LIMIT = "ActiveMinionLimit";
        ACTIVE_TOTEM_LIMIT = "ActiveTotemLimit";
        ACTIVE_TRAP_LIMIT = "ActiveTrapLimit";
        AREA_OF_EFFECT_MOD = "AreaOfEffectMod";
        AREA_OF_EFFECT_MOD_SECONDARY = "AreaOfEffectModSecondary";
        AREA_OF_EFFECT_MOD_TERTIARY = "AreaOfEffectModTertiary";
        AREA_OF_EFFECT_RADIUS = "AreaOfEffectRadius";
        AREA_OF_EFFECT_RADIUS_METRES = "AreaOfEffectRadiusMetres";
        AREA_OF_EFFECT_RADIUS_SECONDARY = "AreaOfEffectRadiusSecondary";
        AREA_OF_EFFECT_RADIUS_SECONDARY_METRES = "AreaOfEffectRadiusSecondaryMetres";
        AREA_OF_EFFECT_RADIUS_TERTIARY = "AreaOfEffectRadiusTertiary";
        AREA_OF_EFFECT_RADIUS_TERTIARY_METRES = "AreaOfEffectRadiusTertiaryMetres";
        AREA_OF_EFFECT_RADIUS_TERTIARY_OCCURRENCES = "AreaOfEffectRadiusTertiaryOccurrences";
        ARMOUR_BREAK_PER_HIT = "ArmourBreakPerHit";
        AURA_DURATION = "AuraDuration";
        AURA_EFFECT_MOD = "AuraEffectMod";
        AVERAGE_BURST_HITS = "AverageBurstHits";
        BASE_CORPSE_LIFE = "BaseCorpseLife";
        BOUNCE_COUNT = "BounceCount";
        BRAND_ATTACHMENT_RANGE = "BrandAttachmentRange";
        BRAND_ATTACHMENT_RANGE_METRE = "BrandAttachmentRangeMetre";
        BREACH_FLAME_LIFE_LEECH = "BreachFlameLifeLeech";
        BREACH_FLAME_MANA_LEECH = "BreachFlameManaLeech";
        CHAIN = "Chain";
        CHAIN_MAX = "ChainMax";
        CHAIN_MAX_STRING = "ChainMaxString";
        CHAIN_REMAINING = "ChainRemaining";
        CHAOS_GAIN_PER_FLAME = "ChaosGainPerFlame";
        COMBINED_DPS = "CombinedDPS";
        COOLDOWN = "Cooldown";
        CORPSE_LEVEL = "CorpseLevel";
        CORPSE_LIFE = "CorpseLife";
        CORPSE_LIFE_INC = "CorpseLifeInc";
        CORRUPTED_BLOOD = "CorruptedBlood";
        CRIT_MULTIPLIER = "CritMultiplier";
        CURSE_DELAY = "CurseDelay";
        CURSE_DELAY_BASE = "CurseDelayBase";
        CURSE_EFFECT_MOD = "CurseEffectMod";
        DETONATION_TIME = "DetonationTime";
        DURATION = "Duration";
        DURATION_MOD = "DurationMod";
        DURATION_SECONDARY = "DurationSecondary";
        DURATION_TERTIARY = "DurationTertiary";
        EFFECTIVE_COOLDOWN = "EffectiveCooldown";
        ELUSIVE_EFFECT_MOD = "ElusiveEffectMod";
        FORK_COUNT_MAX = "ForkCountMax";
        FORK_COUNT_STRING = "ForkCountString";
        FORK_REMAINING = "ForkRemaining";
        FORKED_COUNT = "ForkedCount";
        HAZARD_REARM_CHANCE = "HazardRearmChance";
        ICE_CRYSTAL_LIFE = "IceCrystalLife";
        LIFE_FLASK1_MAX_CHARGES = "LifeFlask1MaxCharges";
        LIFE_FLASK2_MAX_CHARGES = "LifeFlask2MaxCharges";
        LIFE_FLASK_RECOVERY = "LifeFlaskRecovery";
        LIFE_GAIN_PER_REMNANT = "LifeGainPerRemnant";
        LINK_EFFECT_MOD = "LinkEffectMod";
        MAIN_HAND = "MainHand";
        MANA_COST_PAYABLE_POOL = "ManaCostPayablePool";
        MANA_FLASK1_MAX_CHARGES = "ManaFlask1MaxCharges";
        MANA_FLASK2_MAX_CHARGES = "ManaFlask2MaxCharges";
        MANA_GAIN_PER_REMNANT = "ManaGainPerRemnant";
        MARK_EFFECT_MOD = "MarkEffectMod";
        MINE_AURA_RADIUS = "MineAuraRadius";
        MINE_AURA_RADIUS_METRE = "MineAuraRadiusMetre";
        MINE_DETONATION_RADIUS = "MineDetonationRadius";
        MINE_DETONATION_RADIUS_METRE = "MineDetonationRadiusMetre";
        MINE_LAYING_SPEED = "MineLayingSpeed";
        MINE_LAYING_TIME = "MineLayingTime";
        MINE_THROW_COUNT = "MineThrowCount";
        MINION_REVIVAL_SPEED = "MinionRevivalSpeed";
        OFF_HAND = "OffHand";
        PERFECT_TIMING = "PerfectTiming";
        PIERCE_COUNT = "PierceCount";
        PIERCE_COUNT_STRING = "PierceCountString";
        PIERCED_COUNT = "PiercedCount";
        PRECISE_TECHNIQUE = "PreciseTechnique";
        PROJECTILE_COUNT = "ProjectileCount";
        PROJECTILE_SPEED_MOD = "ProjectileSpeedMod";
        REMNANT_EFFECT_MOD = "RemnantEffectMod";
        REMNANTS_AFFECT_ALLIES = "RemnantsAffectAllies";
        REPEAT_COUNT = "RepeatCount";
        REPEATS = "Repeats";
        RESERVE_DURATION = "ReserveDuration";
        SCALED_DAMAGE_EFFECT = "ScaledDamageEffect";
        SEAL_COOLDOWN = "SealCooldown";
        SEAL_MAX = "SealMax";
        SOUL_GAIN_PREVENTION_DURATION = "SoulGainPreventionDuration";
        SPEED_MOD_TERTIARY = "SpeedModTertiary";
        SPLIT_COUNT = "SplitCount";
        SPLIT_COUNT_STRING = "SplitCountString";
        STORED_USES = "StoredUses";
        STRIKE_TARGETS = "StrikeTargets";
        SUMMONED_MINIONS_PER_CAST = "SummonedMinionsPerCast";
        TERRAIN_CHAIN = "TerrainChain";
        TIME_MAX_SEALS = "TimeMaxSeals";
        TOTEM_ARMOUR = "TotemArmour";
        TOTEM_BLOCK_CHANCE = "TotemBlockChance";
        TOTEM_DURATION = "TotemDuration";
        TOTEM_DURATION_MOD = "TotemDurationMod";
        TOTEM_ENERGY_SHIELD = "TotemEnergyShield";
        TOTEM_LIFE = "TotemLife";
        TOTEM_LIFE_MOD = "TotemLifeMod";
        TOTEM_PLACEMENT_SPEED = "TotemPlacementSpeed";
        TOTEM_PLACEMENT_TIME = "TotemPlacementTime";
        TOTEMS_SUMMONED = "TotemsSummoned";
        TRAP_COOLDOWN = "TrapCooldown";
        TRAP_THROW_COUNT = "TrapThrowCount";
        TRAP_THROWING_SPEED = "TrapThrowingSpeed";
        TRAP_THROWING_TIME = "TrapThrowingTime";
        TRAP_TRIGGER_RADIUS = "TrapTriggerRadius";
        TRAP_TRIGGER_RADIUS_METRE = "TrapTriggerRadiusMetre";
        TWO_ADDITIONAL_PROJECTILES = "TwoAdditionalProjectiles";
        WARCRY_CAST_TIME = "WarcryCastTime";
        WARCRY_EFFECT_MOD = "WarcryEffectMod";
        WEAPON_RANGE = "WeaponRange";
        WEAPON_RANGE_METRE = "WeaponRangeMetre";
        SKILL_UNSCALABLE_DAMAGE = "unscalableDamage";
        SKILL_COOLDOWN = "cooldown";
        SKILL_STORED_USES = "storedUses";
        VAAL_STORED_USES = "VaalStoredUses";
        SUPPORTED_BY_AUTOEXERTION = "SupportedByAutoexertion";
        SKILL_MINE_DURATION_APPLIES_TO_SKILL = "mineDurationAppliesToSkill";
        SKILL_DURATION = "duration";
        SKILL_DEBUFF = "debuff";
        SKILL_BASE_MULTIPLIER = "baseMultiplier";
        SKILL_TYPE = "type";
        SKILL_SHOW_AVERAGE = "showAverage";
        SKILL_NOT_AVERAGE = "notAverage";
        SKILL_DISABLE = "disable";
        SKILL_RADIUS_IS_WEAPON_RANGE = "radiusIsWeaponRange";
        SKILL_WEAPON1_ATTACK = "weapon1Attack";
        SKILL_WEAPON2_ATTACK = "weapon2Attack";
        SKILL_RADIUS = "radius";
        SKILL_AREA = "area";
        SKILL_RADIUS_EXTRA = "radiusExtra";
        SKILL_RADIUS_LABEL = "radiusLabel";
        SKILL_RADIUS_SECONDARY = "radiusSecondary";
        SKILL_PROJECTILE_SPEED_APPLIES_TO_MS_AREA_OF_EFFECT = "projectileSpeedAppliesToMSAreaOfEffect";
        SKILL_RADIUS_SECONDARY_LABEL = "radiusSecondaryLabel";
        SKILL_RADIUS_TERTIARY = "radiusTertiary";
        SKILL_RADIUS_TERTIARY_LABEL = "radiusTertiaryLabel";
        SKILL_RADIUS_TERTIARY_BASE_MARGIN = "radiusTertiaryBaseMargin";
        SKILL_TRIGGERED = "triggered";
        SKILL_CHANCE_TO_TRIGGER_ON_FOCUS = "chanceToTriggerOnFocus";
        SKILL_FOCUSED = "focused";
        SKILL_ARROW_SPEED_APPLIES_TO_AREA_OF_EFFECT = "arrowSpeedAppliesToAreaOfEffect";
        SKILL_TRAP = "trap";
        SKILL_MINE = "mine";
        SKILL_GAIN_PERCENT_BASE_WAND_DAMAGE_TO_SPELLS = "gainPercentBaseWandDamageToSpells";
        SKILL_GAIN_PERCENT_BASE_DAGGER_DAMAGE_TO_SPELLS = "gainPercentBaseDaggerDamageToSpells";
        SKILL_BOLT_COUNT = "boltCount";
        RELOAD_TIME = "ReloadTime";
        SKILL_RELOAD_TIME = "reloadTime";
        SKILL_BOTH_WEAPON_ATTACK = "bothWeaponAttack";
        SKILL_DOUBLE_HITS_WHEN_DUAL_WIELDING = "doubleHitsWhenDualWielding";
        SKILL_HIT_TIME_OVERRIDE = "hitTimeOverride";
        SKILL_RANDOM_PHYS = "randomPhys";
        SKILL_ATTACK = "attack";
        SKILL_MINION = "minion";
        SKILL_CHAINING = "chaining";
        SKILL_PROJECTILE = "projectile";
        SKILL_FIXED_PROJECTILE_COUNT = "fixedProjectileCount";
        SKILL_EXTRA_BASE_PROJECTILES = "extraBaseProjectiles";
        SKILL_FORKING = "forking";
        SKILL_PIERCING = "piercing";
        SKILL_MELEE = "melee";
        SKILL_RANGE = "range";
        SKILL_AURA_CANNOT_AFFECT_SELF = "auraCannotAffectSelf";
        SKILL_CURSE_DELAY = "curseDelay";
        SKILL_TRAP_COOLDOWN = "trapCooldown";
        SKILL_TIME_OVERRIDE = "timeOverride";
        SKILL_TOTEM = "totem";
        SKILL_BALLISTA = "ballista";
        SKILL_TOTEM_LEVEL = "totemLevel";
        SKILL_BRAND = "brand";
        SKILL_WARCRY = "warcry";
        SKILL_CORPSE = "corpse";
        SKILL_CORPSE_MONSTER_VARIETY = "corpseMonsterVariety";
        SKILL_DURATION_SECONDARY = "durationSecondary";
        SKILL_DEBUFF_SECONDARY = "debuffSecondary";
        SKILL_DURATION_TERTIARY = "durationTertiary";
        SKILL_DEBUFF_TERTIARY = "debuffTertiary";
        SKILL_AURA_DURATION = "auraDuration";
        SKILL_RESERVE_DURATION = "reserveDuration";
        SKILL_SOUL_PREVENTION_DURATION = "soulPreventionDuration";
        SKILL_SKILL_EFFECT_APPLIES_TO_SOUL_GAIN_PREVENTION = "skillEffectAppliesToSoulGainPrevention";
        SKILL_HIT_RATE_LIMITED_BY_DETONATION = "hitRateLimitedByDetonation";
        SKILL_CORPSE_LIFE = "corpseLife";
        SKILL_EXPLODE_CORPSE = "explodeCorpse";
        SKILL_CORPSE_EXPLOSION_DAMAGE_TYPE = "corpseExplosionDamageType";
        SKILL_CORPSE_EXPLOSION_LIFE_MULTIPLIER = "corpseExplosionLifeMultiplier";
        SKILL_SELF_FIRE_EXPLOSION_LIFE_MULTIPLIER = "selfFireExplosionLifeMultiplier";
        SKILL_MONSTER_EXPLODE = "monsterExplode";
        SKILL_UNARMED = "unarmed";
        SKILL_REPLACE_UNARMED = "replaceUnarmed";
        FACEBREAKER_ITEM_DAMAGE = "FacebreakerItemDamage";
        CRIT_CHANCE = "CritChance";
        SKILL_SET_OFF_HAND_PHYSICAL_MIN = "setOffHandPhysicalMin";
        SKILL_SET_OFF_HAND_PHYSICAL_MAX = "setOffHandPhysicalMax";
        SKILL_SET_OFF_HAND_FIRE_MIN = "setOffHandFireMin";
        SKILL_SET_OFF_HAND_FIRE_MAX = "setOffHandFireMax";
        SKILL_SET_OFF_HAND_COLD_MIN = "setOffHandColdMin";
        SKILL_SET_OFF_HAND_COLD_MAX = "setOffHandColdMax";
        SKILL_ATTACK_TIME = "attackTime";
        ATTACK_RATE = "AttackRate";
        SKILL_COMBINES_HITS_WHEN_DUAL_WIELDING = "combinesHitsWhenDualWielding";
        MIN_OF[Damage] = "{}Min";
        MAX_OF[Damage] = "{}Max";
        BONUS_MIN[Damage] = "{}BonusMin";
        BONUS_MAX[Damage] = "{}BonusMax";
        MIN_BASE[Damage] = "{}MinBase";
        MAX_BASE[Damage] = "{}MaxBase";
        SUMMED_MIN_BASE[Damage] = "{}SummedMinBase";
        SUMMED_MAX_BASE[Damage] = "{}SummedMaxBase";
        EFFECTIVE_EXPLODE_PERCENTAGE[Damage] = "{}EffectiveExplodePercentage";
        FACEBREAKER_MIN[Damage] = "Facebreaker{}Min";
        FACEBREAKER_MAX[Damage] = "Facebreaker{}Max";
        HAS_COST[CostOutput] = "{}HasCost";
        COST[CostOutput] = "{}Cost";
        COST_RAW[CostOutput] = "{}CostRaw";
        UPTIME[DurationType] = "{}Uptime";
        RESERVED_MOD[Resource] = "{}ReservedMod";
        SKILL_MANA_RESERVATION_FLAT = "manaReservationFlat";
        SKILL_MANA_RESERVATION_PERCENT = "manaReservationPercent";
        LEECH_DURATION[Resource] = "{}LeechDuration";
        LEECH_INSTANCES[Resource] = "{}LeechInstances";
        LEECH_AMOUNT_HIT_MIN[Resource] = "{}LeechAmountHitMin";
        LEECH_AMOUNT_HIT_MAX[Resource] = "{}LeechAmountHitMax";
        LEECH_AMOUNT_CRIT_MIN[Resource] = "{}LeechAmountCritMin";
        LEECH_AMOUNT_CRIT_MAX[Resource] = "{}LeechAmountCritMax";
        // O-d: speed, hit chance, exerts
        ACCURACY = "Accuracy";
        ACCURACY_HIT_CHANCE = "AccuracyHitChance";
        ACCURACY_HIT_CHANCE_UNCAPPED = "AccuracyHitChanceUncapped";
        AILMENT_WARCRY_EFFECT = "AilmentWarcryEffect";
        ANCESTRAL_CRY_CALCULATED = "AncestralCryCalculated";
        ANCESTRAL_CRY_CAST_TIME = "AncestralCryCastTime";
        ANCESTRAL_CRY_COOLDOWN = "AncestralCryCooldown";
        ANCESTRAL_CRY_DURATION = "AncestralCryDuration";
        ANCESTRAL_EXERTS_COUNT = "AncestralExertsCount";
        ANCESTRAL_UP_TIME_RATIO = "AncestralUpTimeRatio";
        BOLT_COUNT = "BoltCount";
        BOOSTED_ATTACK_AVG_DMG = "BoostedAttackAvgDmg";
        BOOSTED_ATTACK_HIT_EFFECT = "BoostedAttackHitEffect";
        BOOSTED_ATTACK_MAX_HIT_EFFECT = "BoostedAttackMaxHitEffect";
        BOOSTED_ATTACK_UPTIME_RATIO = "BoostedAttackUptimeRatio";
        BOOSTED_ATTACK_UPTIME_RATIO_CALCULATED = "BoostedAttackUptimeRatioCalculated";
        BRAND_TICKS = "BrandTicks";
        CAST_RATE = "CastRate";
        CHANCE_TO_NOT_CONSUME_AMMO = "ChanceToNotConsumeAmmo";
        CHANCE_TO_RELOAD_INSTANTLY = "ChanceToReloadInstantly";
        CHANNEL_SPEED = "ChannelSpeed";
        CHANNEL_TIME = "ChannelTime";
        CREATE_WARCRY_OFFENSIVE_CALC_SECTION = "CreateWarcryOffensiveCalcSection";
        EFFECTIVE_BOLT_COUNT = "EffectiveBoltCount";
        EFFECTIVE_RELOAD_TIME = "EffectiveReloadTime";
        EXERTED_ATTACK_AVG_DMG = "ExertedAttackAvgDmg";
        EXERTED_ATTACK_HIT_EFFECT = "ExertedAttackHitEffect";
        EXERTED_ATTACK_MAX_HIT_EFFECT = "ExertedAttackMaxHitEffect";
        EXERTED_ATTACK_UPTIME_RATIO = "ExertedAttackUptimeRatio";
        EXERTED_ATTACK_UPTIME_RATIO_CALCULATED = "ExertedAttackUptimeRatioCalculated";
        FIRING_RATE = "FiringRate";
        GLOBAL_WARCRY_UPTIME_RATIO = "GlobalWarcryUptimeRatio";
        HIT_CHANCE = "HitChance";
        HIT_SPEED = "HitSpeed";
        HIT_TIME = "HitTime";
        INFERNAL_CRY_CALCULATED = "InfernalCryCalculated";
        INFERNAL_CRY_CAST_TIME = "InfernalCryCastTime";
        INFERNAL_CRY_COOLDOWN = "InfernalCryCooldown";
        INFERNAL_CRY_DURATION = "InfernalCryDuration";
        INFERNAL_CRY_UPTIME_RATIO = "InfernalCryUptimeRatio";
        INFERNAL_EMPOWERED_COUNT = "InfernalEmpoweredCount";
        MAX_OFFENSIVE_WARCRY_EFFECT = "MaxOffensiveWarcryEffect";
        MOVEMENT_SPEED_WHILE_USING_SKILL = "MovementSpeedWhileUsingSkill";
        MOVEMENT_SPEED_WHILE_USING_SKILL_PERCENT = "MovementSpeedWhileUsingSkillPercent";
        OFFENSIVE_WARCRY_EFFECT = "OffensiveWarcryEffect";
        PLAGUE_BEARER_CHARGE_TIME = "PlagueBearerChargeTime";
        PLAGUE_BEARER_STORED = "PlagueBearerStored";
        QUANTITY_MULTIPLIER = "QuantityMultiplier";
        RALLYING_HIT_EFFECT = "RallyingHitEffect";
        RELOAD_RATE = "ReloadRate";
        SEISMIC_CRY_CALCULATED = "SeismicCryCalculated";
        SEISMIC_CRY_CAST_TIME = "SeismicCryCastTime";
        SEISMIC_CRY_COOLDOWN = "SeismicCryCooldown";
        SEISMIC_CRY_DURATION = "SeismicCryDuration";
        SEISMIC_EXERTS_COUNT = "SeismicExertsCount";
        SEISMIC_UP_TIME_RATIO = "SeismicUpTimeRatio";
        SPEED = "Speed";
        SUSTAINABLE_TRAUMA = "SustainableTrauma";
        THEORETICAL_MAX_OFFENSIVE_WARCRY_EFFECT = "TheoreticalMaxOffensiveWarcryEffect";
        THEORETICAL_OFFENSIVE_WARCRY_EFFECT = "TheoreticalOffensiveWarcryEffect";
        TIME = "Time";
        TOTAL_FIRING_TIME = "TotalFiringTime";
        TOTEM_ACTION_SPEED = "TotemActionSpeed";
        TRIGGER_TIME = "TriggerTime";
        ENEMY_BLOCK_CHANCE = "enemyBlockChance";
        ENEMY_HAS_SPELL_BLOCK = "enemyHasSpellBlock";
        ATTACK_SPEED_INC = "AttackSpeedInc";
        SKILL_ADDITIONAL_ATTACK_TIME = "additionalAttackTime";
        SKILL_ATTACK_SPEED_FINAL = "attackSpeedFinal";
        SKILL_ATTACK_SPEED_MULTIPLIER = "attackSpeedMultiplier";
        SKILL_CANNOT_BE_EVADED = "cannotBeEvaded";
        SKILL_CAST_TIME_OVERRIDE = "castTimeOverride";
        SKILL_CAST_TIME_OVERRIDES_ATTACK_TIME = "castTimeOverridesAttackTime";
        SKILL_CHANNEL_TIME_MULTIPLIER = "channelTimeMultiplier";
        SKILL_CHANNEL_TIME_OVERRIDE = "channelTimeOverride";
        SKILL_FIXED_CAST_TIME = "fixedCastTime";
        SKILL_HIT_TIME_MULTIPLIER = "hitTimeMultiplier";
        SKILL_MAX_HIT_RATE_PER_ENEMY = "maxHitRatePerEnemy";
        SKILL_MIN_CHANNEL_TIME = "minChannelTime";
        SKILL_MIRAGE_USES = "mirageUses";
        SKILL_TRIGGER_RATE = "triggerRate";
        SKILL_TRIGGER_TIME = "triggerTime";
        SKILL_TRIGGERED_ON_DEATH = "triggeredOnDeath";
        SKILL_CHANNEL_RELEASE = "channelRelease";
        SKILL_FAKE_HIT = "fakeHit";
        SKILL_SELF_CAST = "selfCast";
        DAMAGE_MULTIPLIER[Boost] = "{}DamageMultiplier";
        UPTIME_RATIO[Boost] = "{}UptimeRatio";
        BOOST_COOLDOWN[Boost] = "{}Cooldown";
        AVG_DAMAGE[Boost] = "Avg{}Damage";
        AVG_DAMAGE_EFFECT[Boost] = "Avg{}DamageEffect";
        MAX_DAMAGE_EFFECT[Boost] = "Max{}DamageEffect";
        ENERGY_PER_SECOND = "EnergyPerSecond";
        MAX_ENERGY = "MaxEnergy";
        TRIGGER_RATE_CAP = "TriggerRateCap";
        TRIGGER_RATE = "SkillTriggerRate";
        EFFECTIVE_SOURCE_RATE = "EffectiveSourceRate";
        PLAGUE_BEARER_STORAGE = "PlagueBearerStorage";
        SKILL_TRIGGERED_BY_UNIQUE = "triggeredByUnique";
        SKILL_ENERGY_PER_CAST_TIME_MS = "energyPerCastTimeMs";
        SKILL_MAX_ENERGY = "maxEnergy";
        SKILL_MAX_ENERGY_FROM_SOCKETED_SKILLS = "maxEnergyFromSocketedSkills";
        SKILL_ENERGY_PER_POWER_ON_CRIT = "energyPerPowerOnCrit";
        SKILL_ENERGY_PER_POWER_ON_MELEE_HIT = "energyPerPowerOnMeleeHit";
        SKILL_ENERGY_PER_POWER_ON_SHOCK = "energyPerPowerOnShock";
        SKILL_ENERGY_PER_POWER_ON_IGNITE = "energyPerPowerOnIgnite";
        SKILL_ENERGY_PER_POWER_ON_FREEZE = "energyPerPowerOnFreeze";
        SKILL_ENERGY_ON_BLOCK = "energyOnBlock";
        SKILL_ENERGY_PER_METRE_DODGE_ROLLING = "energyPerMetreDodgeRolling";
        SKILL_ENERGY_PER_CHARM_CHARGE = "energyPerCharmCharge";
        SKILL_TRIGGER_SOURCE_UUID = "triggerSourceUUID";
        SKILL_IGNORES_TICK_RATE = "ignoresTickRate";
        SKILL_TRIGGER_ON_CRIT = "triggerOnCrit";
        SKILL_CHANCE_TO_TRIGGER_ON_CRIT = "chanceToTriggerOnCrit";
        SKILL_CURSE_ZONE = "curseZone";
        SKILL_SPELL_CASCADES_PER_SIDE = "spellCascadesPerSide";
        SKILL_CURSE_ZONE_LIMIT = "curseZoneLimit";
        SKILL_AREA_PER_STORED_PERCENT = "areaPerStoredPercent";
        DAMAGE_EFFECT[Boost] = "{}DamageEffect";
        // O-e: critical strikes, hits, leech
        AFTERSHOCK_CHANCE = "AftershockChance";
        AFTERSHOCK_EFFECT = "AftershockEffect";
        AVERAGE_BURST_DAMAGE = "AverageBurstDamage";
        AVERAGE_DAMAGE = "AverageDamage";
        AVERAGE_HIT = "AverageHit";
        AVERAGE_HIT_TO_MONSTER_LIFE_PERCENTAGE = "AverageHitToMonsterLifePercentage";
        BONUS_CRIT_DOT_MULTIPLIER = "BonusCritDotMultiplier";
        CRIT_BIFURCATES = "CritBifurcates";
        CRIT_EFFECT = "CritEffect";
        CULL_MULTIPLIER = "CullMultiplier";
        CULL_PERCENT = "CullPercent";
        DOUBLE_DAMAGE_CHANCE = "DoubleDamageChance";
        DOUBLE_DAMAGE_CHANCE_ON_CRIT = "DoubleDamageChanceOnCrit";
        DOUBLE_DAMAGE_EFFECT = "DoubleDamageEffect";
        DPS_MULTIPLIER = "DpsMultiplier";
        EXPLODE_CHANCE = "ExplodeChance";
        INTIMIDATING_UP_TIME_RATIO = "IntimidatingUpTimeRatio";
        PRE_BIFURCATE_CRIT_CHANCE = "PreBifurcateCritChance";
        PRE_EFFECTIVE_CRIT_CHANCE = "PreEffectiveCritChance";
        PRE_EFFECTIVE_CRIT_MULTIPLIER = "PreEffectiveCritMultiplier";
        PVP_AVERAGE_DAMAGE = "PvpAverageDamage";
        PVP_TOTAL_DPS = "PvpTotalDPS";
        RESERVATION_DPS_MULTIPLIER = "ReservationDpsMultiplier";
        SHOW_BURST = "ShowBurst";
        TOTAL_DPS = "TotalDPS";
        TOTAL_MAX = "TotalMax";
        TOTAL_MIN = "TotalMin";
        TRIGGER_OVERLAPS = "TriggerOverlaps";
        TRIPLE_DAMAGE_CHANCE = "TripleDamageChance";
        TRIPLE_DAMAGE_CHANCE_ON_CRIT = "TripleDamageChanceOnCrit";
        TRIPLE_DAMAGE_EFFECT = "TripleDamageEffect";
        ALL_MULT = "allMult";
        SKILL_ATTACK_PVP = "attackPvP";
        SKILL_AVERAGE_BURST_HITS = "averageBurstHits";
        SKILL_CANNOT_CAUSE_AFTERSHOCK = "cannotCauseAftershock";
        SKILL_DPS_MULTIPLIER = "dpsMultiplier";
        SKILL_HIT = "hit";
        SKILL_HIT_CHANCE_IS_EXPLODE_CHANCE = "hitChanceIsExplodeChance";
        SKILL_IS_PVP = "isPvP";
        SKILL_LEECH_ES = "leechES";
        SKILL_LEECH_LIFE = "leechLife";
        SKILL_LEECH_MANA = "leechMana";
        SKILL_NOT_ATTACK_PVP = "notAttackPvP";
        SKILL_NOT_AVERAGE_PVP = "notAveragePvP";
        SKILL_SUMMON_SPEED = "summonSpeed";
        SKILL_TRIGGER_OVERLAPS_DURATION = "triggerOverlapsDuration";
        SKILL_WEAPON1_ATTACK_PVP = "weapon1AttackPvP";
        SKILL_WEAPON2_ATTACK_PVP = "weapon2AttackPvP";
        CRIT_AVERAGE[Damage] = "{}CritAverage";
        CRIT_MAX[Damage] = "{}CritMax";
        CRIT_MIN[Damage] = "{}CritMin";
        EFF_MULT[Damage] = "{}EffMult";
        HIT_AVERAGE[Damage] = "{}HitAverage";
        STORED_COMBINED_AVG[Damage] = "{}StoredCombinedAvg";
        STORED_CRIT_AVG[Damage] = "{}StoredCritAvg";
        STORED_CRIT_MAX[Damage] = "{}StoredCritMax";
        STORED_CRIT_MIN[Damage] = "{}StoredCritMin";
        STORED_HIT_AVG[Damage] = "{}StoredHitAvg";
        STORED_HIT_MAX[Damage] = "{}StoredHitMax";
        STORED_HIT_MIN[Damage] = "{}StoredHitMin";
        ENEMY_REGEN[Resource] = "Enemy{}Regen";
        ON_HIT[Resource] = "{}OnHit";
        ON_HIT_RATE[Resource] = "{}OnHitRate";
        ON_KILL[Resource] = "{}OnKill";
        LEECH_ACTIVE_INSTANCES[Resource] = "{}LeechActiveInstances";
        LEECH_AMOUNT_AVG[Resource] = "{}LeechAmountAvg";
        LEECH_AMOUNT_CRIT_AVG[Resource] = "{}LeechAmountCritAvg";
        LEECH_AMOUNT_HIT_AVG[Resource] = "{}LeechAmountHitAvg";
        LEECH_AMOUNT_INSTANT[Resource] = "{}LeechAmountInstant";
        LEECH_AMOUNT_PER_HIT[Resource] = "{}LeechAmountPerHit";
        LEECH_AMOUNT_TOTAL[Resource] = "{}LeechAmountTotal";
        LEECH_BASE_EFFECTIVE[Resource] = "{}LeechBaseEffective";
        LEECH_BASE_MAX[Resource] = "{}LeechBaseMax";
        LEECH_BASE_MIN[Resource] = "{}LeechBaseMin";
        LEECH_CRIT_ACTIVE_CHANCE[Resource] = "{}LeechCritActiveChance";
        LEECH_GAIN_PER_HIT[Resource] = "{}LeechGainPerHit";
        LEECH_GAIN_RATE[Resource] = "{}LeechGainRate";
        LEECH_INSTANT_PROPORTION[Resource] = "{}LeechInstantProportion";
        LEECH_RATE_INSTANT[Resource] = "{}LeechRateInstant";
        LEECH_RATE_OVER_TIME[Resource] = "{}LeechRateOverTime";
        LEECH_RATE_TOTAL[Resource] = "{}LeechRateTotal";
        LEECH_FROM[Resource][Damage] = "{}LeechFrom{}";
        // O-f: ailments
        BRITTLE_CHANCE = "BrittleChance";
        BURNING_GROUND_DPS = "BurningGroundDPS";
        BURNING_GROUND_FROM_IGNITE = "BurningGroundFromIgnite";
        CAUSTIC_GROUND_DPS = "CausticGroundDPS";
        CAUSTIC_GROUND_FROM_POISON = "CausticGroundFromPoison";
        CHILL_DURATION_MOD = "ChillDurationMod";
        CHILL_MINIMUM_THRESHOLD = "chillMinimumThreshold";
        CHILL_SOURCE_EFFECT = "ChillSourceEffect";
        DECAY_DPS = "DecayDPS";
        DECAY_DURATION = "DecayDuration";
        DECAY_EFF_MULT = "DecayEffMult";
        DECAY_INFLICTED = "DecayInflicted";
        DECAY_UPTIME_RATIO = "DecayUptimeRatio";
        ENEMY_AILMENT_THRESHOLD = "EnemyAilmentThreshold";
        ENEMY_STUN_DURATION = "EnemyStunDuration";
        ENEMY_STUN_THRESHOLD_MOD = "EnemyStunThresholdMod";
        FREEZE_DURATION_MOD = "FreezeDurationMod";
        GAS_CLOUD_POISON = "GasCloudPoison";
        IMPALE_CHANCE = "ImpaleChance";
        IMPALE_CHANCE_ON_CRIT = "ImpaleChanceOnCrit";
        IMPALE_MODIFIER = "ImpaleModifier";
        IMPALE_STORED_DAMAGE = "ImpaleStoredDamage";
        KNOCKBACK_CHANCE = "KnockbackChance";
        KNOCKBACK_CHANCE_ON_CRIT = "KnockbackChanceOnCrit";
        KNOCKBACK_CHANCE_ON_HIT = "KnockbackChanceOnHit";
        KNOCKBACK_DISTANCE = "KnockbackDistance";
        NECROTIC_POISON = "NecroticPoison";
        POISON_DPS_UNMITIGATED = "PoisonDPSUnmitigated";
        SAPPED_CHANCE = "SappedChance";
        SCORCH_CHANCE = "ScorchChance";
        SKILL_AGGRAVATE_BLEEDING_ON_HIT_CHANCE = "aggravateBleedingOnHitChance";
        SKILL_BASE_STUN_DURATION = "baseStunDuration";
        SKILL_DECAY = "decay";
        SKILL_DECAY_INTERACTION = "decayInteraction";
        SKILL_GAS_CLOUD_POISON = "gasCloudPoison";
        SKILL_IMPALE = "impale";
        SKILL_NECROTIC_POISON = "necroticPoison";
        SKILL_AILMENT[Lower] = "{}";
        SKILL_CAN_STACK[Lower] = "{}CanStack";
        SKILL_DURATION_IS_SKILL_DURATION[Lower] = "{}DurationIsSkillDuration";
        SKILL_INFLICT[Inflicted] = "inflict{}";
        SKILL_APPLY_EXPOSURE[Damage] = "apply{}Exposure";
        AILMENT_MIN[Inflicted][Damage] = "{}{}Min";
        AILMENT_MAX[Inflicted][Damage] = "{}{}Max";
        AILMENT_CHANCE[Ailment] = "{}Chance";
        AILMENT_CHANCE_WITH[Damage][Dotting] = "{}{}Chance";
        CHANCE_ON_HIT[Ailment] = "{}ChanceOnHit";
        CHANCE_ON_CRIT[Ailment] = "{}ChanceOnCrit";
        CHANCE_PER_HIT[Dotting] = "{}ChancePerHit";
        STACKS[Dotting] = "{}Stacks";
        STACKS_MAX[Dotting] = "{}StacksMax";
        STACK_POTENTIAL[Dotting] = "{}StackPotential";
        STACK_POTENTIAL_PERCENT[Dotting] = "{}StackPotentialPercent";
        ROLL_AVERAGE[Dotting] = "{}RollAverage";
        MAGNITUDE_EFFECT[Dotting] = "{}MagnitudeEffect";
        AILMENT_EFF_MULT[Dotting] = "{}EffMult";
        UNMITIGATED_DAMAGE[Dotting] = "{}UnmitigatedDamage";
        AILMENT_DAMAGE[Dotting] = "{}Damage";
        AILMENT_DPS[Dotting] = "{}DPS";
        TOTAL_AILMENT_DPS[Dotting] = "Total{}DPS";
        AILMENT_DURATION[Ailment] = "{}Duration";
        AILMENT_EFFECT_MOD[Ailment] = "{}EffectMod";
        BUILDUP_AVG[Poise] = "{}BuildupAvg";
        // O-g: damage over time of the skill, combined damage
        COMBINED_AVG = "CombinedAvg";
        COMBINED_AVG_TO_MONSTER_LIFE = "CombinedAvgToMonsterLife";
        CULLING_DPS = "CullingDPS";
        DECAY_BONUS_UPTIME = "DecayBonusUptime";
        PARRY_DEBUFF_DURATION = "ParryDebuffDuration";
        PARRY_DEBUFF_MAGNITUDE_MOD = "ParryDebuffMagnitudeMod";
        PARRY_RANGE_NON_PROJ = "ParryRangeNonProj";
        PARRY_RANGE_PROJ = "ParryRangeProj";
        RESERVATION_DPS = "ReservationDPS";
        SELF_HIT_DAMAGE = "SelfHitDamage";
        SHOW_TOTAL_DOT_DPS = "showTotalDotDPS";
        SKILL_DOT = "dot";
        SKILL_DOT_CAN_STACK = "DotCanStack";
        SKILL_DOT_IS_AREA = "dotIsArea";
        SKILL_DOT_IS_ATTACK = "dotIsAttack";
        SKILL_DOT_IS_HIT = "dotIsHit";
        SKILL_DOT_IS_PROJECTILE = "dotIsProjectile";
        SKILL_DOT_IS_SPELL = "dotIsSpell";
        SKILL_FIRE_DAMAGE_PER_FLAME = "fireDamagePerFlame";
        SKILL_PARRY_DEBUFF_BASE_MAGNITUDE = "parryDebuffBaseMagnitude";
        SKILL_PARRY_DEBUFF_DURATION = "parryDebuffDuration";
        SKILL_PARRY_RANGE_NON_PROJ = "parryRangeNonProj";
        SKILL_PARRY_RANGE_PROJ = "parryRangeProj";
        SKILL_REMOVES_DECAY = "removesDecay";
        TOTAL_DOT = "TotalDot";
        TOTAL_DOT_CALC_SECTION = "TotalDotCalcSection";
        TOTAL_DOT_DPS = "TotalDotDPS";
        TOTAL_DOT_INSTANCE = "TotalDotInstance";
        WITH_DOT_DPS = "WithDotDPS";
        DOT[Damage] = "{}Dot";
        DOT_IF_DECAY[Damage] = "{}DotIfDecay";
        DOT_EFF_MULT[Damage] = "{}DotEffMult";
        PER_SECOND_COST[SpentAtOnce] = "{}PerSecondCost";
        PER_SECOND_HAS_COST[SpentAtOnce] = "{}PerSecondHasCost";
        WITH_AILMENT_DPS[Dotting] = "With{}DPS";
        ENEMY_CURSE_LIMIT = "EnemyCurseLimit";
        ENEMY_MARK_LIMIT = "EnemyMarkLimit";
        POWER_CHARGES_MAX = "PowerChargesMax";
        SKILL_IGNORE_CURSE_LIMIT = "ignoreCurseLimit";
        SKILL_IGNORE_HEXPROOF = "ignoreHexproof";
        SKILL_STACK_COUNT = "stackCount";
        SKILL_THIS_IS_NOT_A_BUFF = "thisIsNotABuff";
        // Start of calcs.perform
        WARCRY_POWER = "WarcryPower";
        HEX_DOOM_LIMIT = "HexDoomLimit";
        HAS_BONECHILL = "HasBonechill";
        EFFECTIVE_LOOT_RARITY_MOD = "EffectiveLootRarityMod";
        LOOT_QUANTITY_NORMAL_ENEMIES = "LootQuantityNormalEnemies";
        LOOT_RARITY_MAGIC_ENEMIES = "LootRarityMagicEnemies";
        FLASK_EFFECT = "FlaskEffect";
        FLASK_CHARGE_GEN = "FlaskChargeGen";
        LIFE_FLASK_CHARGE_GEN = "LifeFlaskChargeGen";
        MANA_FLASK_CHARGE_GEN = "ManaFlaskChargeGen";
        UTILITY_FLASK_CHARGE_GEN = "UtilityFlaskChargeGen";
        CHARM_LIMIT = "CharmLimit";
        CHARM_EFFECT = "CharmEffect";
        EMPTY_CHARMS = "EmptyCharms";
        GLOBAL_ITEM_ATTRIBUTE_REQUIREMENTS = "GlobalItemAttributeRequirements";
        GLOBAL_GEM_ATTRIBUTE_REQUIREMENTS = "GlobalGemAttributeRequirements";
        GLOBAL_WEAPON_ATTRIBUTE_REQUIREMENTS = "GlobalWeaponAttributeRequirements";
        REQ[Attribute] = "Req{}";
        REQ_STRING[Attribute] = "Req{}String";
        MIN_ON_WEAPON[Damage][Hand] = "{}MinOnWeapon {}";
        MAX_ON_WEAPON[Damage][Hand] = "{}MaxOnWeapon {}";
        ACCURACY_ON_WEAPON[Hand] = "AccuracyOnWeapon {}";
        SKILL_SUPPORT_BONECHILL = "supportBonechill";
        SKILL_TRIGGERED_BY_SAVIOUR = "triggeredBySaviour";
        // The end of calcs.perform
        POWER_CHARGES_MIN = "PowerChargesMin";
        POWER_CHARGES_DURATION = "PowerChargesDuration";
        FRENZY_CHARGES_MIN = "FrenzyChargesMin";
        FRENZY_CHARGES_MAX = "FrenzyChargesMax";
        FRENZY_CHARGES_DURATION = "FrenzyChargesDuration";
        ENDURANCE_CHARGES_MIN = "EnduranceChargesMin";
        ENDURANCE_CHARGES_MAX = "EnduranceChargesMax";
        ENDURANCE_CHARGES_DURATION = "EnduranceChargesDuration";
        SIPHONING_CHARGES_MAX = "SiphoningChargesMax";
        CHALLENGER_CHARGES_MAX = "ChallengerChargesMax";
        BLITZ_CHARGES_MAX = "BlitzChargesMax";
        INSPIRATION_CHARGES_MAX = "InspirationChargesMax";
        CRAB_BARRIERS_MAX = "CrabBarriersMax";
        BRUTAL_CHARGES_MIN = "BrutalChargesMin";
        BRUTAL_CHARGES_MAX = "BrutalChargesMax";
        ABSORPTION_CHARGES_MIN = "AbsorptionChargesMin";
        ABSORPTION_CHARGES_MAX = "AbsorptionChargesMax";
        AFFLICTION_CHARGES_MIN = "AfflictionChargesMin";
        AFFLICTION_CHARGES_MAX = "AfflictionChargesMax";
        BLOOD_CHARGES_MAX = "BloodChargesMax";
        SPIRIT_CHARGES_MAX = "SpiritChargesMax";
        POWER_CHARGES = "PowerCharges";
        FRENZY_CHARGES = "FrenzyCharges";
        ENDURANCE_CHARGES = "EnduranceCharges";
        SIPHONING_CHARGES = "SiphoningCharges";
        CHALLENGER_CHARGES = "ChallengerCharges";
        BLITZ_CHARGES = "BlitzCharges";
        INSPIRATION_CHARGES = "InspirationCharges";
        GHOST_SHROUDS = "GhostShrouds";
        BRUTAL_CHARGES = "BrutalCharges";
        ABSORPTION_CHARGES = "AbsorptionCharges";
        AFFLICTION_CHARGES = "AfflictionCharges";
        BLOOD_CHARGES = "BloodCharges";
        SPIRIT_CHARGES = "SpiritCharges";
        REMOVABLE_POWER_CHARGES = "RemovablePowerCharges";
        REMOVABLE_FRENZY_CHARGES = "RemovableFrenzyCharges";
        REMOVABLE_ENDURANCE_CHARGES = "RemovableEnduranceCharges";
        CRAB_BARRIERS = "CrabBarriers";
        TOTAL_CHARGES = "TotalCharges";
        REMOVABLE_TOTAL_CHARGES = "RemovableTotalCharges";
        FORTIFICATION_STACKS = "FortificationStacks";
        ACTIVE_PHANTASM_LIMIT = "ActivePhantasmLimit";
        RAGE_EFFECT = "RageEffect";
        MAXIMUM_RAGE = "MaximumRage";
        INHERENT_RAGE_LOSS_DELAY = "InherentRageLossDelay";
        INHERENT_RAGE_LOSS = "InherentRageLoss";
        SKILL_DECAY_PER_SECOND = "decayPerSecond";
        SKILL_DECAY_REMOVED_PER_SECOND = "decayRemovedPerSecond";
        DECAY_INFLICTED_TOTAL = "DecayInflictedTotal";
        DECAY_REMOVED_TOTAL = "DecayRemovedTotal";
        MAXIMUM_LASTING[Lasting] = "Maximum{}";
        CURRENT_LASTING[Lasting] = "Current{}";
        SHOCK_STACK_COUNT = "ShockStackCount";
    } alias {
        FIST_OF_WAR_DAMAGE_EFFECT = DAMAGE_EFFECT[Boost::FistOfWar];
        ANCESTRAL_CALL_DAMAGE_EFFECT = DAMAGE_EFFECT[Boost::AncestralCall];
        ANCESTRAL_EMPOWERMENT_DAMAGE_EFFECT = DAMAGE_EFFECT[Boost::Empowerment];
        ANCESTRAL_EMPOWERMENT_COMBINED_DAMAGE_EFFECT = DAMAGE_EFFECT[Boost::Combined];
        STR = ATTRIBUTE[Attribute::Str];
        DEX = ATTRIBUTE[Attribute::Dex];
        INT = ATTRIBUTE[Attribute::Int];
        LIFE = RESOURCE[Resource::Life];
        MANA = RESOURCE[Resource::Mana];
        ENERGY_SHIELD = RESOURCE[Resource::EnergyShield];
        MANA_COST = COST[CostOutput::Mana];
        MANA_HAS_COST = HAS_COST[CostOutput::Mana];
        BLOCK_CHANCE = BLOCK[Block::Attack];
        PROJECTILE_BLOCK_CHANCE = BLOCK[Block::Projectile];
        SPELL_BLOCK_CHANCE = BLOCK[Block::Spell];
        SPELL_PROJECTILE_BLOCK_CHANCE = BLOCK[Block::SpellProjectile];
        ARMOUR = RESOURCE[Resource::Armour];
        EVASION = RESOURCE[Resource::Evasion];
        WARD = RESOURCE[Resource::Ward];
        LIFE_UNRESERVED = UNRESERVED[Resource::Life];
        MANA_UNRESERVED = UNRESERVED[Resource::Mana];
        LIFE_CANCELLABLE_RESERVATION = CANCELLABLE_RESERVATION[Resource::Life];
        MELEE_EVADE_CHANCE = EVADE_CHANCE_OF[Category::Melee];
        PROJECTILE_EVADE_CHANCE = EVADE_CHANCE_OF[Category::Projectile];
        SPELL_EVADE_CHANCE = EVADE_CHANCE_OF[Category::Spell];
        SPELL_PROJECTILE_EVADE_CHANCE = EVADE_CHANCE_OF[Category::SpellProjectile];
    }
}

names! {
    /// A key of a conditions table, without "Condition:"
    condition Condition {
        // Attributes and pools
        TWO_HIGHEST_ATTRIBUTES_EQUAL = "TwoHighestAttributesEqual";
        DEX_HIGHER_THAN_INT = "DexHigherThanInt";
        STR_HIGHER_THAN_INT = "StrHigherThanInt";
        INT_HIGHER_THAN_DEX = "IntHigherThanDex";
        STR_HIGHER_THAN_DEX = "StrHigherThanDex";
        INT_HIGHER_THAN_STR = "IntHigherThanStr";
        DEX_HIGHER_THAN_STR = "DexHigherThanStr";
        STR_HIGHEST_ATTRIBUTE = "StrHighestAttribute";
        INT_HIGHEST_ATTRIBUTE = "IntHighestAttribute";
        DEX_HIGHEST_ATTRIBUTE = "DexHighestAttribute";
        INT_SINGLE_HIGHEST_ATTRIBUTE = "IntSingleHighestAttribute";
        DEX_SINGLE_HIGHEST_ATTRIBUTE = "DexSingleHighestAttribute";
        USING_SHIELD = "UsingShield";
        USING_FOCUS = "UsingFocus";
        OFF_HAND_IS_EMPTY = "OffHandIsEmpty";
        UNARMED = "Unarmed";
        UNENCUMBERED = "Unencumbered";
        WIELDING_DIFFERENT_WEAPON_TYPES = "WieldingDifferentWeaponTypes";
        USING_MELEE_WEAPON = "UsingMeleeWeapon";
        USING_ONE_HANDED_WEAPON = "UsingOneHandedWeapon";
        USING_TWO_HANDED_WEAPON = "UsingTwoHandedWeapon";
        USING_MARTIAL_WEAPON = "UsingMartialWeapon";
        DUAL_WIELDING = "DualWielding";
        DUAL_WIELDING_CLAWS = "DualWieldingClaws";
        DUAL_WIELDING_DAGGERS = "DualWieldingDaggers";
        ATTACKED_RECENTLY = "AttackedRecently";
        CAST_SPELL_RECENTLY = "CastSpellRecently";
        USED_MOVEMENT_SKILL_RECENTLY = "UsedMovementSkillRecently";
        USED_MINION_SKILL_RECENTLY = "UsedMinionSkillRecently";
        USED_VAAL_SKILL_RECENTLY = "UsedVaalSkillRecently";
        USED_GLORY_SKILL_IN_PAST_20_SEC = "UsedGlorySkillInPast20Sec";
        CHANNELLING = "Channelling";
        SHAPESHIFTED = "Shapeshifted";
        BEAR_FORM = "BearForm";
        WOLF_FORM = "WolfForm";
        WYVERN_FORM = "WyvernForm";
        ONLY_MINION = "OnlyMinion";
        HIT_RECENTLY = "HitRecently";
        HIT_SPELL_RECENTLY = "HitSpellRecently";
        HAVE_TOTEM = "HaveTotem";
        SUMMONED_TOTEM_RECENTLY = "SummonedTotemRecently";
        TOTEMS_HIT_RECENTLY = "TotemsHitRecently";
        TOTEMS_SPELL_HIT_RECENTLY = "TotemsSpellHitRecently";
        DETONATED_MINES_RECENTLY = "DetonatedMinesRecently";
        TRIGGERED_TRAPS_RECENTLY = "TriggeredTrapsRecently";
        CAN_INFLICT_SCORCH = "CanInflictScorch";
        CAN_INFLICT_BRITTLE = "CanInflictBrittle";
        CAN_INFLICT_SAP = "CanInflictSap";
        ENEMY_IN_PRESENCE = "EnemyInPresence";
        SURROUNDED = "Surrounded";
        FULL_LIFE = "FullLife";
        USING_WEAPON[Weapon] = "Using{}";
        USING_SLOT[Slot] = "Using{}";
        CAN_APPLY_EXPOSURE[Damage] = "CanApply{}Exposure";
        // D-a: resistances, reservation, block
        LOW[Resource] = "Low{}";
        // D-b: resource conversion, evasion, suppression, dodge
        // D-c: recovery, avoidance, ailments on self
        AFFECTED_BY_ARCANE_SURGE = "AffectedByArcaneSurge";
        // O-a to O-c: skill preparation, damage
        AFFECTED_BY_ENERGY_BLADE = "AffectedByEnergyBlade";
        COMBAT = "Combat";
        SKILL_IS_TRIGGERED = "SkillIsTriggered";
        SKILL_IS_FOCUSED = "SkillIsFocused";
        NO_LEECH_FROM[Resource][Damage] = "No{}LeechFrom{}Damage";
        // O-d: speed, hit chance, exerts
        USED_BY_MIRAGE = "usedByMirage";
        ACC_RATING_HIGHER_THAN_MAX_LIFE[PassLabel] = "{}AccRatingHigherThanMaxLife";
        // O-e: critical strikes, hits, leech
        ARMOUR_BROKEN_BELOW_ZERO_MAX = "ArmourBrokenBelowZeroMax";
        CAN_ARMOUR_BREAK_BELOW_ZERO = "CanArmourBreakBelowZero";
        CRITICAL_STRIKE = "CriticalStrike";
        HIT_BY_COLD_DAMAGE = "HitByColdDamage";
        HIT_BY_FIRE_DAMAGE = "HitByFireDamage";
        HIT_BY_LIGHTNING_DAMAGE = "HitByLightningDamage";
        // O-f: ailments
        BLEED_AGGRAVATED = "BleedAggravated";
        AFFECTED_BY_AURA = "AffectedByAura";
        AFFECTED_BY_GUARD_SKILL = "AffectedByGuardSkill";
        AFFECTED_BY_HERALD = "AffectedByHerald";
        AFFECTED_BY_NON_VAAL_GUARD_SKILL = "AffectedByNonVaalGuardSkill";
        AFFECTED_BY_WARCRY = "AffectedByWarcry";
        AFFECTED_BY_LINK = "AffectedByLink";
        CURSED = "Cursed";
        MARKED = "Marked";
        // Start of calcs.perform
        USING_FLASK = "UsingFlask";
        USING_LIFE_FLASK = "UsingLifeFlask";
        USING_MANA_FLASK = "UsingManaFlask";
        USED_MANA_FLASK_IN_PAST8_SEC = "UsedManaFlaskInPast8Sec";
        USING_CHARM = "UsingCharm";
        // The end of calcs.perform
        FORTIFIED = "Fortified";
        HER_EMBRACE = "HerEmbrace";
        ELUSIVE = "Elusive";
        LEECHING = "Leeching";
        LEECHING_LIFE = "LeechingLife";
        LEECHING_ENERGY_SHIELD = "LeechingEnergyShield";
        DECAYED = "Decayed";
    } alias {
    }
}

names! {
    /// A key of a multipliers table, without "Multiplier:"
    multiplier Multiplier {
        // Attributes and pools
        LEVEL = "Level";
        // D-a: resistances, reservation, block
        // D-b: resource conversion, evasion, suppression, dodge
        // D-c: recovery, avoidance, ailments on self
        // O-a to O-c: skill preparation, damage
        LIFE_FLASK_RECOVERY = "LifeFlaskRecovery";
        LIFE_FLASK1_MAX_CHARGES = "LifeFlask1MaxCharges";
        LIFE_FLASK2_MAX_CHARGES = "LifeFlask2MaxCharges";
        MANA_FLASK1_MAX_CHARGES = "ManaFlask1MaxCharges";
        MANA_FLASK2_MAX_CHARGES = "ManaFlask2MaxCharges";
        // O-d: speed, hit chance, exerts
        BUFF_ON_SELF = "BuffOnSelf";
        AURA_AFFECTING_SELF = "AuraAffectingSelf";
        CURSE_ON_ENEMY = "CurseOnEnemy";
        HERALD = "Herald";
        // Start of calcs.perform
        WARCRY_POWER = "WarcryPower";
        ACTIVE_BRAND = "ActiveBrand";
        BRANDS_ATTACHED_TO_ENEMY = "BrandsAttachedToEnemy";
        BRANDS_ATTACHED = "BrandsAttached";
        TOTEMS_SUMMONED = "TotemsSummoned";
        HEX_DOOM = "HexDoom";
        PERSISTENT_MINION_TYPES = "PersistentMinionTypes";
        PERSISTENT_UNDEAD_MINION_TYPES = "PersistentUndeadMinionTypes";
        AMMO_TYPES = "AmmoTypes";
        GRENADE_TYPES = "GrenadeTypes";
        // The end of calcs.perform
        POWER_CHARGE = "PowerCharge";
        POWER_CHARGE_MAX = "PowerChargeMax";
        REMOVABLE_POWER_CHARGE = "RemovablePowerCharge";
        FRENZY_CHARGE = "FrenzyCharge";
        REMOVABLE_FRENZY_CHARGE = "RemovableFrenzyCharge";
        ENDURANCE_CHARGE = "EnduranceCharge";
        REMOVABLE_ENDURANCE_CHARGE = "RemovableEnduranceCharge";
        TOTAL_CHARGES = "TotalCharges";
        REMOVABLE_TOTAL_CHARGES = "RemovableTotalCharges";
        SIPHONING_CHARGE = "SiphoningCharge";
        CHALLENGER_CHARGE = "ChallengerCharge";
        BLITZ_CHARGE = "BlitzCharge";
        INSPIRATION_CHARGE = "InspirationCharge";
        GHOST_SHROUD = "GhostShroud";
        CRAB_BARRIER = "CrabBarrier";
        BRUTAL_CHARGE = "BrutalCharge";
        ABSORPTION_CHARGE = "AbsorptionCharge";
        AFFLICTION_CHARGE = "AfflictionCharge";
        BLOOD_CHARGE = "BloodCharge";
        SPIRIT_CHARGE = "SpiritCharge";
        CRUELTY = "Cruelty";
        RAGE = "Rage";
    } alias {
    }
}

names! {
    /// The source of a new modifier
    source Source {
        // Attributes and pools
        BEAR_FORM = "Bear Form";
        WOLF_FORM = "Wolf Form";
        WYVERN_FORM = "Wyvern Form";
        LESSER_MASSIVE_SHRINE = "Lesser Massive Shrine";
        LESSER_BRUTAL_SHRINE = "Lesser Brutal Shrine";
        DIAMOND_SHRINE = "Diamond Shrine";
        MASSIVE_SHRINE = "Massive Shrine";
        GIGANTIC = "Gigantic";
        EXPOSURE = "Exposure";
        STRENGTH = "Strength";
        DEXTERITY = "Dexterity";
        INTELLIGENCE = "Intelligence";
        CONVERSION = "Conversion";
        // D-a: resistances, reservation, block
        MAX_RESISTANCE_CONVERSION[Damage][Damage] = "{} To {} Max Resistance Conversion";
        RESISTANCE_CONVERSION[Damage][Damage] = "{} To {} Resistance Conversion";
        MELDING_OF_THE_FLESH[Damage] = "{} Melding of the Flesh";
        MELDING_WITHOUT_MAXIMUM = " Melding of the Flesh";
        // D-b: resource conversion, evasion, suppression, dodge
        ACROBATICS = "Acrobatics";
        // D-c: recovery, avoidance, ailments on self
        ARCANE_SURGE = "Arcane Surge";
        INSTEAD_APPLIES_TO[Regen][Regen] = "{} instead applies to {}";
        REGENERATION_RECOVERS[Regen][Regen] = "{} Regeneration Recovers {}";
        ZEALOTS_OATH = "Zealot's Oath";
        REGEN[Regen] = "{}Regen";
        ANCESTRAL_VISION = "Ancestral Vision";
        STORMSHROUD = "Stormshroud";
        FIRESONG = "Firesong";
        // O-a to O-c: skill preparation, damage
        BARRAGE_REPEATS = "Barrage Repeats";
        BATTLEMAGE = "Battlemage";
        BLADE_BLAST_OF_DAGGER_DETONATION = "Blade Blast of Dagger Detonation";
        CHANCE_TO_REARM = "Chance To Rearm";
        CONFIG = "Config";
        FAR_SHOT = "Far Shot";
        GRENADE_ACTIVATE_TWICE = "Grenade Activate Twice";
        HITS_WITH_BOTH_WEAPONS = "Hits with both weapons";
        NIGHTBLADE = "Nightblade";
        POINT_BLANK = "Point Blank";
        REPEAT_COUNT = "Repeat Count";
        SACRIFICIAL_ZEAL = "Sacrificial Zeal";
        SPELLBLADE_MAIN_HAND = "Spellblade Main Hand";
        SUPPORT = "Support";
        // Texts that outputs show
        CANNOT_CHAIN = "Cannot chain";
        CANNOT_FORK = "Cannot fork";
        CANNOT_PIERCE = "Cannot pierce";
        ALL_TARGETS = "All targets";
        ZERO = "0";
        SPELLBLADE_OFF_HAND = "Spellblade Off Hand";
        SPELLSLINGER = "Spellslinger";
        TRANSFIGURATION_OF_BODY = "Transfiguration of Body";
        TRANSFIGURATION_OF_MIND = "Transfiguration of Mind";
        TRANSFIGURATION_OF_SOUL = "Transfiguration of Soul";
        // O-d: speed, hit chance, exerts
        ANCESTRALLY_BOOSTED_ATTACKS = "Ancestrally Boosted Attacks";
        AVG_SEISMIC_EXERT_AOE = "Avg Seismic Exert AoE";
        EMPOWERED_ATTACKS = "Empowered Attacks";
        HIT_CHANCE_CAN_EXCEED100 = "HitChanceCanExceed100";
        MAX_SEISMIC_EXERT_AOE = "Max Seismic Exert AoE";
        MAXIMUM_SUSTAINABLE_TRAUMA_STACKS = "Maximum Sustainable Trauma Stacks";
        ONLY_FINAL_REPEAT = "Only Final Repeat";
        ONLY_RUTHLESS_BLOWS = "Only Ruthless Blows";
        RUTHLESS_BLOWS = "Ruthless Blows";
        UPTIME_SCALED_ANCESTRALLY_BOOSTED_AOE = "Uptime Scaled Ancestrally Boosted AoE";
        UPTIME_SCALED_ANCESTRALLY_BOOSTED_ATTACKS = "Uptime Scaled Ancestrally Boosted Attacks";
        UPTIME_SCALED_EMPOWERED_ATTACKS = "Uptime Scaled Empowered Attacks";
        UPTIME_SCALED_INFERNAL_CRY = "Uptime Scaled Infernal Cry";
        // O-e: critical strikes, hits, leech
        ARMOUR_BREAK = "ArmourBreak";
        BIFURCATED_CRIT_DAMAGE_BONUS = "Bifurcated Crit Damage Bonus";
        TREE_55135 = "Tree:55135";
        // O-f: ailments
        AILMENT[Lower] = "{}";
        // X: exposure. SKILL is a cfg's source.
        EMPTY = "";
        SKILL = "Skill";
        BASE = "Base";
        COMBUSTION = "Combustion";
        CONSECRATED_GROUND = "Consecrated Ground";
        // Start of calcs.perform
        ALCHEMISTS_GENIUS = "Alchemist's Genius";
        MINIMUM_WARCRY_POWER_FROM_CRY_WOLF = "Minimum Warcry Power from CryWolf";
        WARCRIES_HAVE_INFINITE_POWER = "Warcries have infinite power";
        ABYSSAL_WASTING = "Abyssal Wasting";
        DOOM = "Doom";
        ES_TO_LIFE_CONVERSION[Slot] = "{} ES to Life Conversion";
        BODY_ARMOUR_TO_WARD_CONVERSION = "Body Armour Armour And Evasion Rating to Ward Conversion";
        MAGEBLOOD = "Mageblood";
        // The end of calcs.perform
        FORTIFICATION = "Fortification";
        ONSLAUGHT = "Onslaught";
        UNHOLY_MIGHT = "Unholy Might";
        MYSTICISM = "Mysticism";
        CHAOTIC_MIGHT = "Chaotic Might";
        BLOODWELL = "Bloodwell";
        ADRENALINE = "Adrenaline";
        CONVERGENCE = "Convergence";
        HER_EMBRACE = "Her Embrace";
        MAX_SKILL_EFFECT = "Max Skill Effect";
        ELUSIVE = "Elusive";
        FULLY_BROKEN_ARMOUR = "Fully Broken Armour";
        BLIND = "Blind";
        CHILL = "Chill";
        FREEZE = "Freeze";
        RAGE = "Rage";
        COVERED_IN_FROST = "Covered in Frost";
        MALEDICTION = "Malediction";
        MADDENING_PRESENCE = "Maddening Presence";
        SHAPERS_PRESENCE = "Shapers Presence";
        DECAY = "Decay";
        SPECTRES = "Spectres";
        COMPANIONS = "Companions";
    } alias {
    }
}

type List = (&'static str, &'static [Pattern], fn() -> &'static Texts);
/// The lists by name, for native/audit/calc_names.py.
pub(crate) const LISTS: [List; 5] = [
    ("name", name::PATTERNS, name::texts),
    ("field", field::PATTERNS, field::texts),
    ("condition", condition::PATTERNS, condition::texts),
    ("multiplier", multiplier::PATTERNS, multiplier::texts),
    ("source", source::PATTERNS, source::texts),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Two output fields with one text would be two values of one Lua field.
    #[test]
    fn texts_are_unique() {
        for (list, _, texts) in LISTS {
            let texts = texts();
            for (i, text) in texts.all.iter().enumerate() {
                let first = texts.all.iter().position(|other| other == text);
                assert_eq!(first, Some(i), "{list} {text}");
            }
        }
    }

    #[test]
    fn families_index_like_their_texts() {
        let text = |name: Name| name::texts().all[name.index()].as_str();
        for from in Damage::ALL {
            for to in Damage::ALL {
                let expected = format!("{from:?}DamageConvertTo{to:?}");
                assert_eq!(text(name::CONVERT[from][to]), expected);
            }
        }
        assert_eq!(text(name::LIFE), "Life");
        assert_eq!(Name::find(7, b"LifeTotal"), name::TOTAL[Resource::Life]);
        assert_eq!(Name::find(7, b"SomethingElse"), Name::symbol(7));
        assert_ne!(Name::symbol(0), Name::find(0, b"CannotHaveES"));
    }
}
