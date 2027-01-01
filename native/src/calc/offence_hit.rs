//! Hit damage, leech and gains of a damage pass, and the averages and DPS that follow from them
//! (section O-e of calcs.offence).
use super::cfg::CfgId;
use super::defence::armour_reduction_f;
use super::names::{Damage, Key, Name, Resource, condition, field, name, source};
use super::offence::{Branch, HANDS, Offence, Type};
use super::offence_head::{
    LEECHED, Pass, Source, base_hit, damage, damage_gain, damage_ranges, hand_leech,
    has_leech_source, leech_percent, pooled_leech, roll_hit, when,
};
use super::offence_speed::Combine;
use super::query::{From, Mod, Tags};
use super::tools::{max, min, val};
use super::{Refuse, Step};
use crate::hit::{Leech, pob_add_leech, pob_mitigate_hit};
use crate::store::{BASE, CHANCE, FLAG, INC, OVERRIDE, Value};

/// Minimum, maximum and average
type Roll = [f64; 3];
/// The resources in the order of the gains
const GAINED: [Resource; 3] = [Resource::Life, Resource::EnergyShield, Resource::Mana];

fn is_elemental(kind: Damage) -> bool {
    matches!(kind, Damage::Lightning | Damage::Cold | Damage::Fire)
}

/// What a resistance does to a hit
struct Resistance {
    value: f64,
    min_pen: f64,
    pen: f64,
}

impl Offence<'_> {
    fn enemy_sum(&self, cfg: Option<CfgId>, kind: crate::store::Sym, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.place.enemy_db, kind, cfg, names)
    }
    fn enemy_flag(&self, name: Name) -> Step<bool> {
        let enemy = self.place.enemy_db;
        Ok(self.calc.flag(enemy, None, &[name])?.truthy())
    }
    /// `(globalOutput.HitSpeed or globalOutput.Speed)`
    pub(super) fn hit_speed(&self) -> Step<f64> {
        let own = self.calc.out(self.place.output, field::HIT_SPEED)?;
        own.or(self.calc.out(self.place.output, field::SPEED)?)
            .num()
    }
    /// `cfg.skillCond["CriticalStrike"]` of the pass
    fn set_crit(&mut self, pass: Pass, crit: bool) -> Step {
        let sym = self.calc.binding.condition(condition::CRITICAL_STRIKE).sym;
        let cfgs = &mut self.calc.over.cfgs;
        let table = cfgs.table(pass.cfg);
        let table = table.ok_or(Refuse::Raises("attempt to index field 'skillCond'"))?;
        cfgs.set_condition(table, sym, crit.into());
        Ok(())
    }

    /// Damage of a hit and of a critical one, by type
    pub(super) fn hits(&mut self, pass: Pass) -> Step<[Roll; 2]> {
        let own = Source {
            mods: self.place.mods,
            cfg: self.place.cfg,
            data: self.place.data,
        };
        let enemy = self.place.enemy_db;
        let mut hand = damage_gain(&self.calc, own.mods, own.cfg)?;
        base_hit(
            &mut self.calc,
            own,
            enemy,
            self.skill.base_multiplier,
            pass,
            &mut hand,
        )?;
        let ranges = damage_ranges(&self.state.conversion, &hand);
        let out = pass.output;
        for (kind, range) in Damage::ALL.into_iter().zip(&ranges) {
            for (field, value) in [
                (field::SUMMED_MIN_BASE[kind], range.summed_min),
                (field::SUMMED_MAX_BASE[kind], range.summed_max),
                (field::STORED_COMBINED_AVG[kind], 0.0),
            ] {
                self.calc.set_out(out, field, value)?;
            }
        }
        let mut totals = [[0.0; 3]; 2];
        // The critical strike comes first.
        for (crit, total) in [true, false].into_iter().zip(&mut totals) {
            self.set_crit(pass, crit)?;
            let fields = |kind| {
                if crit {
                    [
                        field::CRIT_MIN[kind],
                        field::CRIT_MAX[kind],
                        field::CRIT_AVERAGE[kind],
                    ]
                } else {
                    [
                        field::MIN_OF[kind],
                        field::MAX_OF[kind],
                        field::HIT_AVERAGE[kind],
                    ]
                }
            };
            for kind in Damage::ALL {
                let hit = if self.skill_flag(field::SKILL_HIT)? && self.state.can_deal[kind.at()] {
                    self.hit(pass, own, kind, crit)?
                } else {
                    self.at(Branch::DealsNone);
                    [0.0; 3]
                };
                for ((field, value), total) in fields(kind).into_iter().zip(hit).zip(&mut *total) {
                    self.calc.set_out(out, field, value)?;
                    *total += value;
                }
            }
        }
        self.calc.set_out(out, field::TOTAL_MIN, totals[1][0])?;
        self.calc.set_out(out, field::TOTAL_MAX, totals[1][1])?;
        self.damage_types(pass)?;
        Ok(totals)
    }

    fn hit(&mut self, pass: Pass, own: Source, kind: Damage, crit: bool) -> Step<Roll> {
        let out = pass.output;
        let range = damage(&self.calc, own, out, pass.cfg, kind, 0)?;
        let warcry = if self.flag_any(name::CONDITION_WARCRY_MAX_HIT)? {
            self.at(Branch::HitWarcryMax);
            field::MAX_OFFENSIVE_WARCRY_EFFECT
        } else {
            field::OFFENSIVE_WARCRY_EFFECT
        };
        let warcry = self.out(warcry)?;
        let unscalable = self.skill_data(field::SKILL_UNSCALABLE_DAMAGE)?.truthy();
        // Upstream writes the multiplier before it asks for the chance to be lucky, CalcOffence.lua of this
        // repository behind it. No modifier reads it.
        let lucky = self.lucky(pass, kind, crit)?;
        let [low, high, average, factor] =
            roll_hit(&self.calc, range, out, warcry, crit, lucky, unscalable)?;
        self.calc.set_out(out, field::ALL_MULT, factor)?;

        let chance = self.calc.num(out, field::CRIT_CHANCE)? / 100.0;
        let share = if crit { chance } else { 1.0 - chance };
        let stored = field::STORED_COMBINED_AVG[kind];
        let sum = self.calc.num(out, stored)? + average * share;
        self.calc.set_out(out, stored, sum)?;
        let fields = if crit {
            [
                field::STORED_CRIT_AVG[kind],
                field::STORED_CRIT_MIN[kind],
                field::STORED_CRIT_MAX[kind],
            ]
        } else {
            [
                field::STORED_HIT_AVG[kind],
                field::STORED_HIT_MIN[kind],
                field::STORED_HIT_MAX[kind],
            ]
        };
        for (field, value) in fields.into_iter().zip([average, low, high]) {
            self.calc.set_out(out, field, value)?;
        }
        if (low != 0.0 || high != 0.0) && self.skill.mode_effective.0.truthy() {
            self.at(Branch::HitMitigated);
            return self.mitigate(pass, kind, [low, high, average]);
        }
        Ok([low, high, average])
    }

    /// The chance of the higher one of two rolls
    fn lucky(&self, pass: Pass, kind: Damage, crit: bool) -> Step<f64> {
        if self.pass_flag(pass, name::LUCKY_HITS)?
            || !crit
                && kind == Damage::Lightning
                && self.pass_flag(pass, name::LIGHTNING_NO_CRIT_LUCKY)?
            || crit && self.pass_flag(pass, name::CRIT_LUCKY)?
            || is_elemental(kind) && self.pass_flag(pass, name::ELEMENTAL_LUCK_HITS)?
        {
            self.at(Branch::HitLucky);
            return Ok(1.0);
        }
        let names = [name::LUCKY_HITS_CHANCE_OF[kind], name::LUCKY_HITS_CHANCE];
        let cfg = Some(pass.cfg);
        let chance = self.calc.sum(self.place.mods, BASE, cfg, &names)?;
        Ok(min(chance, 100.0) / 100.0)
    }

    /// Resistances and the damage that the enemy takes
    fn mitigate(&mut self, pass: Pass, kind: Damage, [low, high, average]: Roll) -> Step<Roll> {
        let cfg = Some(pass.cfg);
        let taken = [name::DAMAGE_TAKEN, name::DAMAGE_TAKEN_OF[kind]];
        let mut inc = self.enemy_sum(cfg, INC, &taken)?;
        let more = self.calc.more(self.place.enemy_db, cfg, &taken)?;
        let resistance = if kind == Damage::Physical {
            Resistance {
                value: self.physical_reduction(pass, average)?,
                min_pen: 0.0,
                pen: 0.0,
            }
        } else {
            self.hit_resistance(pass, kind, &mut inc)?
        };
        let elemental = is_elemental(kind);
        let invert = if elemental {
            let names = [name::HITS_INVERT_ELE_RES_CHANCE];
            max(min(self.pass_sum(pass, CHANCE, &names)?, 1.0), 0.0)
        } else {
            0.0
        };
        // Lua asks here whether the resistance is that of the player, for breakdowns only.
        let projectile = self.skill_flag(field::SKILL_PROJECTILE)?;
        if projectile {
            inc += self.enemy_sum(None, INC, &[name::PROJECTILE_DAMAGE_TAKEN])?;
        }
        if projectile && self.skill_flag(field::SKILL_ATTACK)? {
            inc += self.enemy_sum(None, INC, &[name::PROJECTILE_ATTACK_DAMAGE_TAKEN])?;
        }
        if self.skill_flag(field::SKILL_TRAP)? || self.skill_flag(field::SKILL_MINE)? {
            inc += self.enemy_sum(None, INC, &[name::TRAP_MINE_DAMAGE_TAKEN])?;
        }
        let uses = self.uses_resistance(pass, kind)?;
        let cannot_ignore = elemental && self.pass_flag(pass, name::CANNOT_ELE_PEN_IGNORE)?;
        let ignore = elemental && {
            let names = [name::IGNORE_NON_NEGATIVE_ELE_RES];
            self.calc.flag(self.place.mod_db, cfg, &names)?.truthy()
        };
        if invert > 0.0 {
            self.at(Branch::ResistanceInverted);
        }
        let mut result = [0.0; 7];
        pob_mitigate_hit(
            low,
            high,
            average,
            inc,
            more,
            resistance.value,
            resistance.min_pen,
            resistance.pen,
            cannot_ignore.into(),
            ignore.into(),
            (cannot_ignore || uses).into(),
            invert,
            &mut result,
        );
        let [low, high, average, factor, ..] = result;
        self.calc
            .set_out(pass.output, field::EFF_MULT[kind], factor)?;
        Ok([low, high, average])
    }

    /// Armour and physical damage reduction of the enemy
    fn physical_reduction(&mut self, pass: Pass, average: f64) -> Step<f64> {
        let (enemy, cfg) = (self.place.enemy_db, Some(pass.cfg));
        let armour = [name::ARMOUR];
        let mut lowest = 0.0;
        let below = condition::CAN_ARMOUR_BREAK_BELOW_ZERO;
        let below = self
            .calc
            .get_condition(self.place.mod_db, below, cfg, false)?;
        if below.truthy() {
            self.at(Branch::ArmourBelowZero);
            let config = Some(self.place.literals.config);
            lowest = -self.enemy_sum(config, BASE, &armour)?;
            let broken = condition::ARMOUR_BROKEN_BELOW_ZERO_MAX;
            if self
                .calc
                .get_condition(enemy, broken, None, false)?
                .truthy()
                && !self.calc.override_(enemy, None, &armour)?.truthy()
            {
                self.at(Branch::ArmourBrokenMax);
                let text = From::Text(source::ARMOUR_BREAK);
                let new = Mod::new(name::ARMOUR, OVERRIDE, lowest, text);
                let tags = Tags::Of(self.place.armour_break);
                self.calc.new_mod(enemy, Mod { tags, ..new })?;
            }
        }
        let fixed = self.calc.override_(enemy, None, &armour)?;
        let mut armour = if fixed.truthy() {
            fixed.num()?
        } else {
            max(val(&self.calc, enemy, name::ARMOUR, None)?, lowest)
        };
        let ignored = [name::CHANCE_TO_IGNORE_ENEMY_ARMOUR];
        let ignore_chance = min(self.pass_sum(pass, BASE, &ignored)? / 100.0, 1.0);
        let ignored = if self.pass_flag(pass, name::IGNORE_ENEMY_ARMOUR)? {
            armour
        } else {
            val(&self.calc, enemy, name::IGNORE_ARMOUR, None)?
        };
        if armour > 0.0 {
            armour = max(armour - ignored, 0.0);
        }
        let more = [name::CALC_ARMOUR_AS_THOUGH_DEALING];
        let more = self.calc.more(self.place.mods, cfg, &more)?;
        let reduction = armour_reduction_f(self.data, armour, average * more);
        let ignored = [name::CHANCE_TO_IGNORE_ENEMY_PHYSICAL_DAMAGE_REDUCTION];
        let mut ignored = min(self.pass_sum(pass, BASE, &ignored)?, 100.0);
        if ignored > 0.0 && ignored < 100.0 {
            self.at(Branch::ReductionIgnoredChance);
            match self.skill.ignore_reduction_mode.as_deref() {
                Some(b"MAX") => ignored = 100.0,
                Some(b"MIN") => ignored = 0.0,
                _ => {}
            }
        }
        if self.pass_flag(pass, name::IGNORE_ENEMY_PHYSICAL_DAMAGE_REDUCTION)? || ignored >= 100.0 {
            self.at(Branch::ReductionIgnored);
            return Ok(0.0);
        }
        let own = self.enemy_sum(None, BASE, &[name::PHYSICAL_DAMAGE_REDUCTION])?
            + self.pass_sum(pass, BASE, &[name::ENEMY_PHYSICAL_DAMAGE_REDUCTION])?;
        let total = own + reduction * (1.0 - ignore_chance);
        let reduction = min(
            max(-self.data.neg_armour_dmg_bonus_cap, total),
            self.data.enemy_physical_damage_reduction_cap,
        );
        if reduction > 0.0 {
            let part = [name::PARTIAL_IGNORE_ENEMY_PHYSICAL_DAMAGE_REDUCTION];
            let part = self.calc.sum(self.place.mods, BASE, None, &part)?;
            return Ok(reduction * (1.0 - (part / 100.0 + ignored / 100.0)));
        }
        Ok(reduction)
    }

    /// calcResistForType
    pub(super) fn enemy_resistance(&self, kind: Damage, cfg: CfgId) -> Step<f64> {
        let (enemy, cfg, data) = (self.place.enemy_db, Some(cfg), self.data);
        let own = [name::RESIST[kind]];
        let fixed = self.calc.override_(enemy, cfg, &own)?;
        let highest = if self.enemy_flag(name::DO_NOT_CHANGE_MAX_RES_FROM_CONFIG)? {
            data.enemy_max_resist
        } else {
            let set = self.skill.enemy_resist[kind.at()].unwrap_or(data.enemy_max_resist);
            min(max(set, data.enemy_max_resist), data.max_resist_cap)
        };
        let value = if fixed.truthy() {
            fixed.num()?
        } else if self
            .calc
            .flag(
                self.place.env_db,
                None,
                &[name::RESIST_EQUAL_TO_YOURS[kind]],
            )?
            .truthy()
        {
            self.at(Branch::ResistanceOfPlayer);
            self.calc.num(self.place.player, field::RESIST[kind])?
        } else if self.skill.party_resist[kind.at()].0.truthy() {
            return Err(Refuse::Unsupported("resistance of a party member"));
        } else {
            let names = [own[0], when(is_elemental(kind), name::ELEMENTAL_RESIST)];
            let base = self.calc.sum(enemy, BASE, cfg, &names)?;
            base * max(super::tools::mod_(&self.calc, enemy, cfg, &names)?, 0.0)
        };
        Ok(max(min(value, highest), data.resist_floor))
    }
    /// useThisResist
    fn uses_resistance(&self, pass: Pass, kind: Damage) -> Step<bool> {
        let names = [
            name::IGNORE_RESISTANCE[kind],
            when(is_elemental(kind), name::IGNORE_ELEMENTAL_RESISTANCES),
        ];
        let cfg = Some(pass.cfg);
        Ok(!self.calc.flag(self.place.mods, cfg, &names)?.truthy()
            && !self.enemy_flag(name::SELF_IGNORE_RESISTANCE[kind])?)
    }

    /// The resistance and penetration of an elemental or chaos hit
    fn hit_resistance(&mut self, pass: Pass, kind: Damage, inc: &mut f64) -> Step<Resistance> {
        let elemental = is_elemental(kind);
        let mut value = self.enemy_resistance(kind, pass.cfg)?;
        // Lua asks about chaos damage for every type, and only then whether this is chaos damage.
        let other = (self.pass_flag(pass, name::CHAOS_DAMAGE_USES_LOWEST_RESISTANCE)?
            || self.pass_flag(pass, name::CHAOS_DAMAGE_USES_HIGHEST_RESISTANCE)?)
            && kind == Damage::Chaos
            || self.pass_flag(pass, name::ELEMENTAL_DAMAGE_USES_LOWEST_RESISTANCE)? && elemental;
        let mut used = kind;
        if other {
            self.at(Branch::OtherResistance);
            if elemental {
                *inc += self.enemy_sum(Some(pass.cfg), INC, &[name::ELEMENTAL_DAMAGE_TAKEN])?;
            }
            for of in [Damage::Lightning, Damage::Cold, Damage::Fire] {
                if !self.uses_resistance(pass, of)? || of == kind {
                    continue;
                }
                let own = self.enemy_resistance(of, pass.cfg)?;
                let highest = self.pass_flag(pass, name::CHAOS_DAMAGE_USES_HIGHEST_RESISTANCE)?;
                if if highest { value < own } else { value > own } {
                    self.at(Branch::OtherResistanceUsed);
                    (value, used) = (own, of);
                }
            }
        }
        let (mut min_pen, mut pen) = (0.0, 0.0);
        if is_elemental(used) {
            let names = [name::PENETRATION[used], name::ELEMENTAL_PENETRATION];
            pen = self.pass_sum(pass, BASE, &names)?;
            let names = [
                name::PENETRATION_MINIMUM[used],
                name::ELEMENTAL_PENETRATION_MINIMUM,
            ];
            min_pen = self.pass_sum(pass, BASE, &names)?;
            if !other {
                *inc += self.enemy_sum(Some(pass.cfg), INC, &[name::ELEMENTAL_DAMAGE_TAKEN])?;
            }
        } else if used == Damage::Chaos {
            pen = self.pass_sum(pass, BASE, &[name::PENETRATION[Damage::Chaos]])?;
        }
        Ok(Resistance {
            value,
            min_pen,
            pen,
        })
    }

    /// Conditions of the damage types that the hit has
    fn damage_types(&mut self, pass: Pass) -> Step {
        let average =
            |offence: &Self, kind| offence.calc.num(pass.output, field::HIT_AVERAGE[kind]);
        if self.flag_with(name::ELEMENTAL_EQUILIBRIUM)?
            && !self.skill.ee_ignore_hit_damage.0.truthy()
        {
            let [fire, cold, lightning] = [
                average(self, Damage::Fire)?,
                average(self, Damage::Cold)?,
                average(self, Damage::Lightning)?,
            ];
            if fire + cold + lightning > 0.0 {
                self.at(Branch::ElementalEquilibrium);
                for (condition, value) in [
                    (condition::HIT_BY_FIRE_DAMAGE, fire),
                    (condition::HIT_BY_COLD_DAMAGE, cold),
                    (condition::HIT_BY_LIGHTNING_DAMAGE, lightning),
                ] {
                    let enemy = self.place.enemy_db;
                    self.calc.set_condition(enemy, condition, value > 0.0)?;
                }
            }
        }
        let mut highest = Damage::Physical;
        for kind in Damage::ALL {
            let own = average(self, kind)?;
            if own > 0.0 {
                self.add_condition(name::CONDITION_HAS_DAMAGE[kind])?;
                if own > average(self, highest)? {
                    highest = kind;
                }
            }
        }
        if self.flag_any(name::IS_HIGHEST_DAMAGE_TYPE_OVERRIDE)? {
            self.at(Branch::HighestTypeFixed);
            return Ok(());
        }
        self.add_condition(name::CONDITION_IS_HIGHEST_DAMAGE_TYPE[highest])
    }
    fn add_condition(&mut self, name: Name) -> Step {
        self.add(name, FLAG, true, source::CONFIG, 0)
    }

    /// Leech of one hand. `totals` are those of a critical strike and of another hit.
    pub(super) fn leech(&mut self, pass: Pass, totals: [Roll; 2], hit_rate: f64) -> Step {
        let ghost = self.flag_any(name::GHOST_REAVER)?;
        let stores = [self.place.mods, self.place.enemy_db];
        let sources = stores
            .into_iter()
            .any(|store| has_leech_source(&self.calc, store));
        for (at, total) in totals.into_iter().enumerate() {
            self.leech_of(pass, at == 0, total[2], ghost, sources)?;
        }
        let out = pass.output;
        let crit = self.calc.out(out, field::CRIT_CHANCE)?;
        let crit = crit.or(Value::ZERO).num()? / 100.0;
        // Hands that hit one by one share the rate.
        let combines = field::SKILL_COMBINES_HITS_WHEN_DUAL_WIELDING;
        let hand_rate = if self.skill_flag(field::SKILL_BOTH_WEAPON_ATTACK)?
            && !self.skill_data(combines)?.truthy()
        {
            hit_rate / 2.0
        } else {
            hit_rate
        };
        let cfg = Some(pass.cfg);
        for res in LEECHED {
            let instant = self.pass_sum(pass, BASE, &[name::INSTANT_LEECH[res]])?;
            let instant = max(min(instant, 100.0), 0.0) / 100.0;
            self.calc
                .set_out(out, field::LEECH_INSTANT_PROPORTION[res], instant)?;
            let names = [name::LEECH_RATE[res]];
            let rate = super::tools::mod_(&self.calc, self.place.mods, cfg, &names)?;
            let duration = self.data.leech_base_duration * (1.0 / max(rate, 0.01));
            self.calc
                .set_out(out, field::LEECH_DURATION[res], duration)?;
            let instances = if self.skill_data(field::SKILL_SHOW_AVERAGE)?.truthy() {
                1.0
            } else {
                duration * hand_rate
            };
            self.calc
                .set_out(out, field::LEECH_INSTANCES[res], instances)?;
            let [critical, other] = [
                field::LEECH_AMOUNT_CRIT_AVG[res],
                field::LEECH_AMOUNT_HIT_AVG[res],
            ]
            .map(|field| self.calc.num(out, field));
            let average = crit * critical? + (1.0 - crit) * other?;
            self.calc
                .set_out(out, field::LEECH_AMOUNT_AVG[res], average)?;
        }
        if self.pass_flag(pass, name::MANA_LEECH_RECOVERS_ENERGY_SHIELD)? {
            self.at(Branch::LeechManaToShield);
            let of = |res| self.calc.num(out, field::LEECH_INSTANT_PROPORTION[res]);
            let sum = min(of(Resource::EnergyShield)? + of(Resource::Mana)?, 1.0);
            let shield = field::LEECH_INSTANT_PROPORTION[Resource::EnergyShield];
            self.calc.set_out(out, shield, sum)?;
        }
        for res in LEECHED {
            let of = |offence: &Self, field| offence.calc.num(out, field);
            let instant = of(self, field::LEECH_INSTANT_PROPORTION[res])? >= 1.0;
            if instant {
                self.at(Branch::LeechInstant);
                self.calc.set_out(out, field::LEECH_DURATION[res], 0.0)?;
                self.calc.set_out(out, field::LEECH_INSTANCES[res], 0.0)?;
            }
            let [effective, active, share] = hand_leech(&self.calc, Some(out), res)?;
            self.calc
                .set_out(out, field::LEECH_ACTIVE_INSTANCES[res], active)?;
            self.calc
                .set_out(out, field::LEECH_CRIT_ACTIVE_CHANCE[res], share)?;
            let effective = if instant {
                of(self, field::LEECH_AMOUNT_AVG[res])?
            } else {
                effective
            };
            self.calc
                .set_out(out, field::LEECH_BASE_EFFECTIVE[res], effective)?;
            let hit = [
                of(self, field::LEECH_AMOUNT_HIT_MIN[res])?,
                of(self, field::LEECH_AMOUNT_HIT_MAX[res])?,
            ];
            let critical = [
                of(self, field::LEECH_AMOUNT_CRIT_MIN[res])?,
                of(self, field::LEECH_AMOUNT_CRIT_MAX[res])?,
            ];
            let [low, high] = if crit >= 1.0 || hit[1] <= 0.0 && critical[1] > 0.0 {
                critical
            } else if crit <= 0.0 {
                hit
            } else {
                [min(hit[0], critical[0]), max(hit[1], critical[1])]
            };
            self.calc.set_out(out, field::LEECH_BASE_MIN[res], low)?;
            self.calc.set_out(out, field::LEECH_BASE_MAX[res], high)?;
        }
        Ok(())
    }

    /// The leech of critical strikes or of other hits
    fn leech_of(&mut self, pass: Pass, crit: bool, total: f64, ghost: bool, sources: bool) -> Step {
        self.set_crit(pass, crit)?;
        let out = pass.output;
        let fake = self.skill_flag(field::SKILL_FAKE_HIT)?;
        let none = |offence: &Self, res| -> Step<bool> {
            Ok(fake
                || offence.pass_flag(pass, name::CANNOT_LEECH[res])?
                || offence.enemy_flag(name::CANNOT_LEECH_FROM_SELF[res])?
                || offence.pass_flag(pass, name::CANNOT_GAIN[res])?)
        };
        let no_life = none(self, Resource::Life)?;
        let no_shield = none(self, Resource::EnergyShield)?;
        let no_mana = none(self, Resource::Mana)?;
        let of = |res| {
            if crit {
                [
                    field::LEECH_AMOUNT_CRIT_AVG[res],
                    field::LEECH_AMOUNT_CRIT_MIN[res],
                    field::LEECH_AMOUNT_CRIT_MAX[res],
                ]
            } else {
                [
                    field::LEECH_AMOUNT_HIT_AVG[res],
                    field::LEECH_AMOUNT_HIT_MIN[res],
                    field::LEECH_AMOUNT_HIT_MAX[res],
                ]
            }
        };
        for res in LEECHED {
            for field in of(res) {
                self.calc.set_out(out, field, 0.0)?;
            }
        }
        let mut leech = Leech::default();
        let hits = self.skill_flag(field::SKILL_HIT)?;
        let totem = self.skill_flag(field::SKILL_TOTEM)?;
        for kind in Damage::ALL {
            if !hits || !self.state.can_deal[kind.at()] {
                continue;
            }
            for res in LEECHED {
                self.calc.set_out(out, field::LEECH_FROM[res][kind], 0.0)?;
            }
            // Life, Mana and EnergyShield
            let mut percents = [0.0; 3];
            if totem {
                self.at(Branch::LeechTotem);
                if !no_life {
                    let names = [name::DAMAGE_LIFE_LEECH_TO_PLAYER];
                    percents[0] = self.pass_sum(pass, BASE, &names)?;
                }
                let life = field::LEECH_FROM[Resource::Life][kind];
                self.calc.set_out(out, life, percents[0])?;
            } else if sources {
                for ((res, none), percent) in LEECHED
                    .into_iter()
                    .zip([no_life, no_mana, no_shield])
                    .zip(&mut percents)
                {
                    if !none {
                        let (mods, enemy) = (self.place.mods, self.place.enemy_db);
                        *percent = leech_percent(&mut self.calc, res, kind, mods, pass.cfg, enemy)?;
                    }
                    self.calc
                        .set_out(out, field::LEECH_FROM[res][kind], *percent)?;
                }
            }
            if ghost && !no_life {
                self.at(Branch::GhostReaver);
                percents[2] += percents[0];
                percents[0] = 0.0;
                let shield = field::LEECH_FROM[Resource::EnergyShield][kind];
                self.calc.set_out(out, shield, percents[2])?;
                let life = field::LEECH_FROM[Resource::Life][kind];
                self.calc.set_out(out, life, 0.0)?;
            }
            let [low, high, average] = if crit {
                [
                    field::CRIT_MIN[kind],
                    field::CRIT_MAX[kind],
                    field::CRIT_AVERAGE[kind],
                ]
            } else {
                [
                    field::MIN_OF[kind],
                    field::MAX_OF[kind],
                    field::HIT_AVERAGE[kind],
                ]
            }
            .map(|field| self.calc.num(out, field));
            let (low, high, average) = (low?, high?, average?);
            if high <= 0.0 {
                continue;
            }
            let [life, mana, shield] = percents;
            let cap = self.data.leech_dmg_cap;
            pob_add_leech(
                total, average, low, high, cap, life, mana, shield, &mut leech,
            );
            for ((res, percent), amounts) in LEECHED.into_iter().zip(percents).zip(leech.amounts())
            {
                if percent / 100.0 > 0.0 {
                    self.at(Branch::Leeches);
                    for (field, amount) in of(res).into_iter().zip(*amounts) {
                        self.calc.set_out(out, field, amount)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Gains by hits and kills, and the regeneration of the enemy
    pub(super) fn gains(&mut self, pass: Pass, hit_rate: f64) -> Step {
        let (out, cfg) = (pass.output, Some(pass.cfg));
        let can = |offence: &Self, res| -> Step<bool> {
            let outside = name::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH;
            Ok(!offence.pass_flag(pass, name::CANNOT_GAIN[res])?
                && (res != Resource::Life || !offence.pass_flag(pass, outside)?))
        };
        let totem = self.skill_flag(field::SKILL_TOTEM)?;
        let none = totem || self.skill_flag(field::SKILL_FAKE_HIT)?;
        for res in GAINED {
            let gain = if !none && can(self, res)? {
                self.pass_sum(pass, BASE, &[name::ON_HIT[res]])?
                    + self.enemy_sum(cfg, BASE, &[name::SELF_ON_HIT[res]])?
            } else {
                0.0
            };
            self.calc.set_out(out, field::ON_HIT[res], gain)?;
        }
        for res in GAINED {
            let gain = self.calc.num(out, field::ON_HIT[res])?;
            self.calc
                .set_out(out, field::ON_HIT_RATE[res], gain * hit_rate)?;
        }
        for res in GAINED {
            let gain = if !totem && can(self, res)? {
                self.pass_sum(pass, BASE, &[name::ON_KILL[res]])?.floor()
            } else {
                0.0
            };
            self.calc.set_out(out, field::ON_KILL[res], gain)?;
        }
        for res in LEECHED {
            let regen = self.enemy_sum(cfg, INC, &[name::REGEN[res]])?;
            self.calc.set_out(out, field::ENEMY_REGEN[res], regen)?;
        }
        Ok(())
    }

    /// AverageHit, AverageDamage and TotalDPS of a pass
    pub(super) fn pass_dps(&mut self, pass: Pass, [critical, hit]: [Roll; 2]) -> Step {
        let out = pass.output;
        let crit = self.calc.num(out, field::CRIT_CHANCE)?;
        let mut average = hit[2] * (1.0 - crit / 100.0) + critical[2] * crit / 100.0;
        if self.skill_flag(field::SKILL_FAKE_HIT)? {
            average = 0.0;
        }
        self.calc.set_out(out, field::AVERAGE_HIT, average)?;
        if self.skill_flag(field::SKILL_MONSTER_EXPLODE)? {
            self.at(Branch::ExplodeAverage);
            let percent = average / self.state.monster_life * 100.0;
            let to = field::AVERAGE_HIT_TO_MONSTER_LIFE_PERCENTAGE;
            self.calc.set_out(out, to, percent)?;
            if self
                .skill_data(field::SKILL_HIT_CHANCE_IS_EXPLODE_CHANCE)?
                .truthy()
            {
                self.at(Branch::ExplodeChance);
                let chance = self.calc.out(out, field::EXPLODE_CHANCE)?;
                self.calc.set_out(out, field::HIT_CHANCE, chance)?;
            }
        }
        let damage = average * self.calc.num(out, field::HIT_CHANCE)? / 100.0;
        self.calc.set_out(out, field::AVERAGE_DAMAGE, damage)?;
        let dps = damage * self.hit_speed()? * self.calc.num(out, field::DPS_MULTIPLIER)?;
        let dps = dps * self.state.quantity_multiplier;
        self.calc.set_out(out, field::TOTAL_DPS, dps)?;
        for flag in [
            field::SKILL_IS_PVP,
            field::SKILL_NOT_ATTACK_PVP,
            field::SKILL_ATTACK_PVP,
            field::SKILL_WEAPON1_ATTACK_PVP,
            field::SKILL_WEAPON2_ATTACK_PVP,
            field::SKILL_NOT_AVERAGE_PVP,
        ] {
            self.set_flag(flag, false)?;
        }
        if self.skill.pvp_scaling.0.truthy() {
            return Err(Refuse::Unsupported("PvP damage"));
        }
        Ok(())
    }

    /// Everything of section O-e behind the damage passes
    pub(crate) fn combine_damage(&mut self) -> Step {
        let attack = self.skill_flag(field::SKILL_ATTACK)?;
        if attack {
            self.combine_hands()?;
        }
        self.burst()?;
        if self.skill_flag(field::SKILL_MINION)? {
            self.at(Branch::SummonSpeed);
            let count = self.out(field::SUMMONED_MINIONS_PER_CAST)?;
            let speed = count * self.hit_speed()? * self.out(field::DPS_MULTIPLIER)?;
            self.set_data(field::SKILL_SUMMON_SPEED, speed)?;
        }
        self.combine_leech(attack)
    }

    fn combine_hands(&mut self) -> Step {
        self.at(Branch::CombineDamage);
        use Combine::{Average, Crit, Dps};
        for (stat, mode) in [
            (field::PRE_EFFECTIVE_CRIT_CHANCE, Average),
            (field::CRIT_CHANCE, Crit),
            (field::PRE_EFFECTIVE_CRIT_MULTIPLIER, Average),
            (field::CRIT_MULTIPLIER, Average),
            (field::CRIT_BIFURCATES, Average),
            (field::AVERAGE_DAMAGE, Dps),
            (field::PVP_AVERAGE_DAMAGE, Dps),
            (field::DPS_MULTIPLIER, Dps),
            (field::AFTERSHOCK_CHANCE, Average),
            (field::AFTERSHOCK_EFFECT, Average),
            (field::TOTAL_DPS, Dps),
            (field::PVP_TOTAL_DPS, Dps),
        ] {
            self.combine(stat, mode)?;
        }
        for res in GAINED {
            for stat in [
                field::ON_HIT[res],
                field::ON_HIT_RATE[res],
                field::ON_KILL[res],
            ] {
                self.combine(stat, Dps)?;
            }
        }
        for kind in Damage::ALL {
            self.combine(field::STORED_COMBINED_AVG[kind], Dps)?;
        }
        if self.has_type(Type::CrossbowSkill) && !self.has_type(Type::Grenade) {
            self.at(Branch::CombineReload);
            for stat in [
                field::FIRING_RATE,
                field::RELOAD_TIME,
                field::EFFECTIVE_RELOAD_TIME,
                field::RELOAD_RATE,
                field::BOLT_COUNT,
                field::EFFECTIVE_BOLT_COUNT,
                field::TOTAL_FIRING_TIME,
                field::CHANCE_TO_NOT_CONSUME_AMMO,
                field::CHANCE_TO_RELOAD_INSTANTLY,
            ] {
                self.combine(stat, Average)?;
            }
            self.set_data(field::SKILL_SHOW_AVERAGE, false)?;
            self.set_flag(field::SKILL_SHOW_AVERAGE, false)?;
            self.set_flag(field::SKILL_NOT_AVERAGE, true)?;
        }
        Ok(())
    }

    /// Damage of a use with several hits
    fn burst(&mut self) -> Step {
        let fixed = self.skill_data(field::SKILL_AVERAGE_BURST_HITS)?;
        let mut hits = if fixed.truthy() {
            fixed.num()?
        } else {
            let repeats = self.out(field::REPEATS)?;
            if repeats > 1.0 {
                repeats
            } else {
                let own = self
                    .calc
                    .out(self.place.output, field::AVERAGE_BURST_HITS)?;
                own.or(Value::Num(1.0)).num()?
            }
        };
        let double = field::SKILL_DOUBLE_HITS_WHEN_DUAL_WIELDING;
        if self.skill_flag(field::SKILL_BOTH_WEAPON_ATTACK)? && self.skill_data(double)?.truthy() {
            self.at(Branch::BurstOfBothHands);
            hits *= 2.0;
        }
        self.set(field::AVERAGE_BURST_HITS, hits)?;
        self.set(field::SHOW_BURST, hits > 1.0)?;
        let penalty = if self.flag_any(name::HAS_SEALS)?
            && self.flag_any(name::DAMAGE_SEAL)?
            && !self.flag_any(name::NO_REPEAT_BONUSES)?
        {
            self.at(Branch::BurstOfSeals);
            self.mod_with(&[name::SEAL_REPEAT_PENALTY])?
        } else {
            1.0
        };
        let damage = self.out(field::AVERAGE_DAMAGE)?;
        let repeated = damage * (hits - 1.0) * penalty;
        self.set(field::AVERAGE_BURST_DAMAGE, damage + repeated)
    }

    /// Leech of both hands with the modifiers that apply to the whole
    fn combine_leech(&mut self, attack: bool) -> Step {
        let dps = self.calc.out(self.place.output, field::DPS_MULTIPLIER)?;
        let hit_rate = self.out(field::HIT_CHANCE)? / 100.0
            * self.hit_speed()?
            * dps.or(Value::Num(1.0)).num()?;
        let resistance = self.skill.leech_resistance;
        let resistance =
            resistance.ok_or(Refuse::Raises("attempt to perform arithmetic on field '?'"))?;
        let resistance = max((100.0 - resistance / 100.0) / 100.0, 0.0);
        let average = self.skill_data(field::SKILL_SHOW_AVERAGE)?.truthy();
        for res in LEECHED {
            self.leech_total(res, attack, average, hit_rate, resistance)?;
        }
        if self.flag_any(name::UNAFFECTED_BY_NON_INSTANT_LIFE_LEECH)? {
            self.at(Branch::LeechInstantOnly);
            let life = Resource::Life;
            self.set(field::LEECH_RATE_OVER_TIME[life], 0.0)?;
            self.set(field::LEECH_INSTANCES[life], 0.0)?;
            let amount = self.out(field::LEECH_AMOUNT_INSTANT[life])?;
            let rate = self.out(field::LEECH_RATE_INSTANT[life])?;
            self.set(field::LEECH_AMOUNT_TOTAL[life], amount)?;
            self.set(field::LEECH_RATE_TOTAL[life], rate)?;
            self.set(field::LEECH_AMOUNT_PER_HIT[life], amount)?;
        }
        if self.flag_any(name::IMMORTAL_AMBITION)? {
            self.at(Branch::LeechLifeToShield);
            for of in [
                &field::LEECH_RATE_TOTAL,
                &field::LEECH_AMOUNT_TOTAL,
                &field::LEECH_AMOUNT_PER_HIT,
            ] {
                let life = self.out(of[Resource::Life])?;
                let sum = self.out(of[Resource::EnergyShield])? + life;
                self.set(of[Resource::EnergyShield], sum)?;
                self.set(of[Resource::Life], 0.0)?;
            }
        }
        for (res, flag) in [
            (Resource::Life, field::SKILL_LEECH_LIFE),
            (Resource::EnergyShield, field::SKILL_LEECH_ES),
            (Resource::Mana, field::SKILL_LEECH_MANA),
        ] {
            let rate = self.out(field::LEECH_RATE_TOTAL[res])?;
            let per_hit = self.out(field::LEECH_AMOUNT_PER_HIT[res])?;
            self.set_flag(flag, rate > 0.0 || per_hit > 0.0)?;
            if average {
                let gain = per_hit + self.out(field::ON_HIT[res])?;
                self.set(field::LEECH_GAIN_PER_HIT[res], gain)?;
            } else {
                let gain = rate + self.out(field::ON_HIT_RATE[res])?;
                self.set(field::LEECH_GAIN_RATE[res], gain)?;
            }
        }
        Ok(())
    }

    fn leech_total(
        &mut self,
        res: Resource,
        attack: bool,
        average: bool,
        hit_rate: f64,
        resistance: f64,
    ) -> Step {
        let amount = max(self.mod_with(&[name::LEECH_AMOUNT[res]])?, 0.0);
        let recovery = self
            .calc
            .out(self.place.output, field::RECOVERY_RATE_MOD[res])?;
        let recovery = recovery.or(Value::Num(1.0)).num()?;
        let (effective, active) = if attack {
            self.leech_of_hands(res, average)?
        } else {
            let [effective, active, _] = hand_leech(&self.calc, Some(self.place.output), res)?;
            (effective, active)
        };
        let of = |offence: &Self, field| -> Step<f64> {
            let value = offence.calc.out(offence.place.output, field)?;
            value.or(Value::ZERO).num()
        };
        let duration = of(self, field::LEECH_DURATION[res])?;
        let instant = of(self, field::LEECH_INSTANT_PROPORTION[res])?;
        self.set(field::LEECH_INSTANCES[res], active)?;
        let scaled = of(self, field::LEECH_AMOUNT_AVG[res])? * amount * resistance;
        let per_hit = scaled * instant;
        let instant_rate = if average { 0.0 } else { per_hit * hit_rate };
        let over_time = effective * amount * resistance * (1.0 - instant);
        let rate = if duration > 0.0 {
            over_time / duration * recovery * min(active, 1.0)
        } else {
            0.0
        };
        self.set(field::LEECH_AMOUNT_INSTANT[res], per_hit)?;
        self.set(field::LEECH_RATE_INSTANT[res], instant_rate)?;
        self.set(field::LEECH_RATE_OVER_TIME[res], rate)?;
        self.set(field::LEECH_AMOUNT_TOTAL[res], over_time + per_hit)?;
        self.set(field::LEECH_RATE_TOTAL[res], instant_rate + rate)?;
        let later = if average {
            over_time * min(active, 1.0)
        } else {
            scaled * (1.0 - instant)
        };
        self.set(field::LEECH_AMOUNT_PER_HIT[res], per_hit + later * recovery)
    }

    /// The effective amount and the active instances of an attack
    fn leech_of_hands(&mut self, res: Resource, average: bool) -> Step<(f64, f64)> {
        self.combine(field::LEECH_INSTANT_PROPORTION[res], Combine::Average)?;
        self.combine(field::LEECH_AMOUNT_AVG[res], Combine::Dps)?;
        self.combine(field::LEECH_DURATION[res], Combine::Or)?;
        let hands = HANDS.map(|hand| self.place.hands[hand]);
        let or_zero = |offence: &Self, frame, field| -> Step<f64> {
            offence.calc.out(frame, field)?.or(Value::ZERO).num()
        };
        let own = self.place.output;
        let both = self.skill_flag(field::SKILL_BOTH_WEAPON_ATTACK)?;
        if both
            && or_zero(self, own, field::LEECH_INSTANT_PROPORTION[res])? < 1.0
            && or_zero(self, own, field::LEECH_DURATION[res])? <= 0.0
        {
            self.at(Branch::LeechDurationOfHands);
            let longest = max(
                or_zero(self, hands[0], field::LEECH_DURATION[res])?,
                or_zero(self, hands[1], field::LEECH_DURATION[res])?,
            );
            self.set(field::LEECH_DURATION[res], longest)?;
        }
        let [main, mut main_active, _] = hand_leech(&self.calc, Some(hands[0]), res)?;
        let [off, mut off_active, _] = hand_leech(&self.calc, Some(hands[1]), res)?;
        if !both {
            return Ok(if main >= off {
                (main, main_active)
            } else {
                self.at(Branch::LeechOffHand);
                (off, off_active)
            });
        }
        let most = max(main_active, off_active);
        if self
            .skill_data(field::SKILL_COMBINES_HITS_WHEN_DUAL_WIELDING)?
            .truthy()
        {
            let hits = [
                or_zero(self, hands[0], field::AVERAGE_HIT)?,
                or_zero(self, hands[1], field::AVERAGE_HIT)?,
            ];
            let (total, cap) = (hits[0] + hits[1], self.data.leech_dmg_cap);
            if !(total > cap && hits[0] > 0.0 && hits[1] > 0.0) {
                self.at(Branch::LeechOneHit);
                return Ok((main + off, most));
            }
            self.at(Branch::LeechOneHitCapped);
            let scales = hits.map(|hit| hit / min(cap, hit));
            let share = cap / total;
            let amounts = [
                or_zero(self, hands[0], field::LEECH_AMOUNT_AVG[res])?,
                or_zero(self, hands[1], field::LEECH_AMOUNT_AVG[res])?,
            ];
            let amount = (amounts[0] * scales[0] + amounts[1] * scales[1]) * share;
            self.set(field::LEECH_AMOUNT_AVG[res], amount)?;
            return Ok(((main * scales[0] + off * scales[1]) * share, most));
        }
        if self
            .skill_data(field::SKILL_DOUBLE_HITS_WHEN_DUAL_WIELDING)?
            .truthy()
        {
            self.at(Branch::LeechTwoHits);
            let pooled = if main > 0.0 && off > 0.0 {
                pooled_leech(&self.calc, hands, res, [main_active, off_active])?
            } else {
                0.0
            };
            if average {
                let sum = or_zero(self, hands[0], field::LEECH_AMOUNT_AVG[res])?
                    + or_zero(self, hands[1], field::LEECH_AMOUNT_AVG[res])?;
                self.set(field::LEECH_AMOUNT_AVG[res], sum)?;
            }
            return Ok((max(max(main, off), pooled), most));
        }
        if average {
            main_active *= 0.5;
            off_active *= 0.5;
        }
        let active = main_active + off_active;
        if active > 0.0 && (active < 1.0 || average) {
            self.at(Branch::LeechAlternates);
            let effective = (main * main_active + off * off_active) / active;
            return Ok((effective, active));
        }
        self.at(Branch::LeechOverlaps);
        Ok((max(main, off), active))
    }
}
