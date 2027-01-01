//! What empowers a hit (section O-d/exerts of calcs.offence), the first part of
//! each damage pass: warcries of the actor, ruthless blows and ancestral boosts.
//!
//! Lua writes most of it to the output of the skill (`globalOutput`), also from
//! the pass of a hand, and some of it to the output of the hand.
use super::names::{Boost, Damage, Field, Name, condition, field, name, source};
use super::offence::{Branch, Cry, CryKind, Offence, Type};
use super::offence_head::{Pass, skill_cooldown, skill_duration, warcry_cast_time};
use super::query::Db;
use super::tools::{max, min, round};
use super::{Refuse, Step};
use crate::store::{BASE, INC, MORE, Value};

/// The outputs of a warcry
struct CryFields {
    duration: Field,
    cooldown: Field,
    cast_time: Field,
    count: Field,
    uptime: Field,
    calculated: Field,
    count_name: Name,
    branch: Branch,
}
/// By `CryKind`
const CRIES: [CryFields; 3] = [
    CryFields {
        duration: field::ANCESTRAL_CRY_DURATION,
        cooldown: field::ANCESTRAL_CRY_COOLDOWN,
        cast_time: field::ANCESTRAL_CRY_CAST_TIME,
        count: field::ANCESTRAL_EXERTS_COUNT,
        uptime: field::ANCESTRAL_UP_TIME_RATIO,
        calculated: field::ANCESTRAL_CRY_CALCULATED,
        count_name: name::NUM_ANCESTRAL_EXERTS,
        branch: Branch::CryAncestral,
    },
    CryFields {
        duration: field::INFERNAL_CRY_DURATION,
        cooldown: field::INFERNAL_CRY_COOLDOWN,
        cast_time: field::INFERNAL_CRY_CAST_TIME,
        count: field::INFERNAL_EMPOWERED_COUNT,
        uptime: field::INFERNAL_CRY_UPTIME_RATIO,
        calculated: field::INFERNAL_CRY_CALCULATED,
        count_name: name::NUM_INFERNAL_EMPOWERS,
        branch: Branch::CryInfernal,
    },
    CryFields {
        duration: field::SEISMIC_CRY_DURATION,
        cooldown: field::SEISMIC_CRY_COOLDOWN,
        cast_time: field::SEISMIC_CRY_CAST_TIME,
        count: field::SEISMIC_EXERTS_COUNT,
        uptime: field::SEISMIC_UP_TIME_RATIO,
        calculated: field::SEISMIC_CRY_CALCULATED,
        count_name: name::NUM_SEISMIC_EXERTS,
        branch: Branch::CrySeismic,
    },
];

impl Offence<'_> {
    /// `(globalOutput[field] or 0)`
    fn out_or_zero(&self, field: Field) -> Step<f64> {
        let own = self.calc.out(self.place.output, field)?;
        own.or(Value::ZERO).num()
    }
    fn sum_plain(&self, db: Db, name: Name) -> Step<f64> {
        self.calc.sum(db, BASE, None, &[name])
    }
    /// The Configuration option for hits with every warcry
    fn max_hit(&self) -> Step<bool> {
        self.flag_any(name::CONDITION_WARCRY_MAX_HIT)
    }

    /// Section O-d/exerts for one pass. Lua also asks for the double damage of
    /// exerts, the number of warcries and their power, which nothing reads.
    pub(crate) fn exerts(&mut self, pass: Pass) -> Step {
        for field in [
            field::OFFENSIVE_WARCRY_EFFECT,
            field::MAX_OFFENSIVE_WARCRY_EFFECT,
            field::THEORETICAL_OFFENSIVE_WARCRY_EFFECT,
            field::THEORETICAL_MAX_OFFENSIVE_WARCRY_EFFECT,
            field::RALLYING_HIT_EFFECT,
            field::AILMENT_WARCRY_EFFECT,
        ] {
            self.set(field, 1.0)?;
        }
        self.set(field::GLOBAL_WARCRY_UPTIME_RATIO, 0.0)?;
        // SkillType lacks NeverExertable and OtherThingUsesSkill, which Lua asks for
        // here and in the boosts, so no skill has them.
        let never = self.has_type(Type::Triggered) || self.has_type(Type::Retaliation);
        if self.skill.mode_buffs.0.truthy() && !never {
            self.warcries()?;
        }
        for boost in [
            Boost::FistOfWar,
            Boost::AncestralCall,
            Boost::Empowerment,
            Boost::Combined,
        ] {
            let field = field::DAMAGE_EFFECT[boost];
            self.calc.set_out(pass.output, field, 1.0)?;
        }
        if self.skill.mode_combat.0.truthy() {
            self.ruthless(pass)?;
            self.ancestral_boosts(pass)?;
        }
        self.empowered_uptimes(pass)?;
        if self.skill.name.as_deref() == Some(b"Explosive Arrow") {
            return Err(Refuse::Unsupported("Explosive Arrow"));
        }
        Ok(())
    }

    fn warcries(&mut self) -> Step {
        let place = self.place;
        for &cry in &place.cries {
            let wanted = match cry.kind {
                CryKind::Ancestral => Type::MeleeSingleTarget,
                CryKind::Infernal => Type::Melee,
                CryKind::Seismic => Type::Slam,
                CryKind::Other => {
                    return Err(Refuse::Unsupported("warcry that the game lacks"));
                }
            };
            let fields = &CRIES[cry.kind as usize];
            let known = self.calc.out(self.place.output, fields.calculated)?;
            if self.has_type(wanted) && !known.truthy() {
                self.at(fields.branch);
                self.warcry(cry, fields)?;
            }
        }
        let most = self.max_hit()?;
        // The effects of Rallying Cry, the only other factor, are refused above.
        let effect = if most {
            self.at(Branch::EmpoweredMaxHit);
            self.set_data(field::SKILL_SHOW_AVERAGE, true)?;
            self.set_flag(field::SKILL_SHOW_AVERAGE, true)?;
            self.set_flag(field::SKILL_NOT_AVERAGE, false)?;
            field::MAX_OFFENSIVE_WARCRY_EFFECT
        } else {
            field::OFFENSIVE_WARCRY_EFFECT
        };
        let effect = self.out(effect)?;
        self.set(field::AILMENT_WARCRY_EFFECT, effect)
    }

    fn warcry(&mut self, cry: Cry, fields: &CryFields) -> Step {
        let (place, data) = (self.place, self.data);
        if cry.kind != CryKind::Ancestral {
            self.set(field::CREATE_WARCRY_OFFENSIVE_CALC_SECTION, true)?;
        }
        let effective = self.skill.mode_effective.0.truthy();
        let duration = skill_duration(&self.calc, data, cry.of, effective, place.enemy_db)?;
        self.set(fields.duration, duration)?;
        let cooldown = skill_cooldown(&self.calc, data, cry.of)?.value;
        self.set(fields.cooldown, cooldown)?;
        let cast = warcry_cast_time(&self.calc, data, cry.of, place.mod_db)?;
        self.set(fields.cast_time, cast)?;
        let count = self.sum_plain(place.env_db, fields.count_name)?;
        self.set(fields.count, count)?;
        let share = min(count / self.out(field::SPEED)? / (cooldown + cast), 1.0) * 100.0;
        // `storedUses or 0 + AdditionalCooldownUses`: only one of them counts.
        let stored = self.calc.out(cry.of.data, field::SKILL_STORED_USES)?;
        let stored = if stored.truthy() {
            stored.num()?
        } else {
            let names = [name::ADDITIONAL_COOLDOWN_USES];
            0.0 + self.calc.sum(cry.of.mods, BASE, Some(cry.of.cfg), &names)?
        };
        let uptime = min(100.0, share * stored);
        self.set(fields.uptime, uptime)?;
        let all = self.out(field::GLOBAL_WARCRY_UPTIME_RATIO)? + uptime;
        self.set(field::GLOBAL_WARCRY_UPTIME_RATIO, all)?;
        if cry.kind == CryKind::Infernal {
            let gain = self.sum_plain(place.mod_db, name::INFERNAL_EXTRA_FIRE_DAMAGE)?;
            if gain > 0.0 {
                self.at(Branch::CryInfernalFire);
                let uptime = if self.max_hit()? { 100.0 } else { uptime };
                let name = name::ANY_DAMAGE_GAIN_AS[Damage::Fire];
                let source = source::UPTIME_SCALED_INFERNAL_CRY;
                self.add(name, BASE, gain * uptime / 100.0, source, data.melee)?;
            }
        } else if cry.kind == CryKind::Seismic {
            let more = self.sum_plain(place.env_db, name::SEISMIC_MORE_AOE)?;
            let (more, source) = if self.max_hit()? {
                self.at(Branch::CrySeismicMaxHit);
                (more, source::MAX_SEISMIC_EXERT_AOE)
            } else {
                let more = (more / 100.0 * uptime).floor();
                (more, source::AVG_SEISMIC_EXERT_AOE)
            };
            self.add(name::AREA_OF_EFFECT, MORE, more, source, 0)?;
            self.area()?;
        }
        self.set(fields.calculated, true)
    }

    fn ruthless(&mut self, pass: Pass) -> Step {
        let count = self.pass_sum(pass, BASE, &[name::RUTHLESS_BLOW_MAX_COUNT])?;
        let mirage = self.calc.binding.condition(condition::USED_BY_MIRAGE).sym;
        let cfgs = &self.calc.over.cfgs;
        let chance = if count > 0.0
            && (!cfgs.condition(self.place.cond, mirage).truthy()
                || self.data_or_zero(field::SKILL_MIRAGE_USES)? > count)
        {
            self.at(Branch::Ruthless);
            match self.skill.ruthless_support_mode.as_deref() {
                None | Some(b"AVERAGE") => round(100.0 / count),
                Some(b"MAX") => {
                    self.at(Branch::RuthlessMax);
                    let less = -100.0 + 100.0 / count;
                    self.add(name::DPS, MORE, less, source::ONLY_RUTHLESS_BLOWS, 0)?;
                    100.0
                }
                Some(_) => return Err(Refuse::NilArithmetic),
            }
        } else {
            0.0
        };
        let stun = self.pass_sum(pass, BASE, &[name::RUTHLESS_BLOW_STUN_MULTIPLIER])? / 100.0;
        let stun = chance / 100.0 * stun * 100.0;
        let name = name::ENEMY_HEAVY_STUN_BUILDUP;
        self.add(name, MORE, stun, source::RUTHLESS_BLOWS, 0)
    }

    fn ancestral_boosts(&mut self, pass: Pass) -> Step {
        let more = self.pass_sum(pass, BASE, &[name::ANCESTRAL_BOOST_MORE_DAMAGE])? / 100.0;
        let fist = self.pass_sum(pass, BASE, &[name::FIST_OF_WAR_COOLDOWN])?;
        self.set(field::BOOST_COOLDOWN[Boost::FistOfWar], fist)?;
        let empowered = self.pass_flag(pass, name::ANCESTRAL_EMPOWERMENT)?;
        let owned = !self.has_type(Type::Vaal);
        let slam = self.has_type(Type::Slam) && owned;
        if empowered && slam {
            if fist != 0.0 {
                self.boost(Boost::FistOfWar, more, None)?;
                self.set(field::THEORETICAL_OFFENSIVE_WARCRY_EFFECT, 1.0)?;
                self.set(field::THEORETICAL_MAX_OFFENSIVE_WARCRY_EFFECT, 1.0)?;
                self.at(Branch::BoostCombined);
                // calcCombinedAncestralBoost
                self.set(field::DAMAGE_MULTIPLIER[Boost::Empowerment], more)?;
                let other = self.out_or_zero(field::UPTIME_RATIO[Boost::FistOfWar])?;
                let uptime = min(50.0 + other, 100.0);
                self.boost(Boost::Combined, more, Some(uptime))?;
                self.set(field::UPTIME_RATIO[Boost::FistOfWar], Value::Nil)?;
            } else {
                self.at(Branch::BoostEmpowerment);
                self.boost(Boost::Empowerment, more, Some(50.0))?;
            }
        }
        // Lua asks again, and the boosts may have changed the answer.
        let empowered = self.pass_flag(pass, name::ANCESTRAL_EMPOWERMENT)?;
        if !empowered && fist != 0.0 && slam {
            self.at(Branch::BoostFistOfWar);
            self.boost(Boost::FistOfWar, more, None)?;
        } else {
            let field = field::DAMAGE_EFFECT[Boost::FistOfWar];
            self.calc.set_out(pass.output, field, 1.0)?;
        }
        let call = self.pass_sum(pass, BASE, &[name::ANCESTRAL_CALL_COOLDOWN])?;
        self.set(field::BOOST_COOLDOWN[Boost::AncestralCall], call)?;
        if call != 0.0 && owned && !self.has_type(Type::Channel) {
            self.at(Branch::BoostAncestralCall);
            self.boost(Boost::AncestralCall, more, None)
        } else {
            let field = field::DAMAGE_EFFECT[Boost::AncestralCall];
            self.calc.set_out(pass.output, field, 1.0)
        }
    }

    /// calcAncestralBoost. The effect goes to the output of the skill, whose hands
    /// keep the 1 that they got before.
    fn boost(&mut self, kind: Boost, more: f64, uptime: Option<f64>) -> Step {
        self.set(field::CREATE_WARCRY_OFFENSIVE_CALC_SECTION, true)?;
        self.set(field::DAMAGE_MULTIPLIER[kind], more)?;
        let uptime = match uptime {
            Some(uptime) => uptime,
            None => {
                let cooldown = self.out(field::BOOST_COOLDOWN[kind])?;
                min(1.0 / self.out(field::SPEED)? / cooldown, 1.0) * 100.0
            }
        };
        self.set(field::UPTIME_RATIO[kind], uptime)?;
        self.set(field::AVG_DAMAGE[kind], more)?;
        let (average, most) = (1.0 + more * (uptime / 100.0), 1.0 + more);
        self.set(field::AVG_DAMAGE_EFFECT[kind], average)?;
        self.set(field::MAX_DAMAGE_EFFECT[kind], most)?;
        let effect = if self.max_hit()? {
            self.at(Branch::BoostMaxHit);
            most
        } else {
            average
        };
        self.set(field::DAMAGE_EFFECT[kind], effect)?;
        self.area()?;
        for (field, factor) in [
            (field::THEORETICAL_OFFENSIVE_WARCRY_EFFECT, average),
            (field::THEORETICAL_MAX_OFFENSIVE_WARCRY_EFFECT, most),
        ] {
            let effect = self.out(field)? * factor;
            self.set(field, effect)?;
        }
        Ok(())
    }

    /// The highest uptime of the attacks that are empowered or boosted, and the
    /// modifiers that count by it
    fn empowered_uptimes(&mut self, pass: Pass) -> Step {
        let boosted = [
            field::UPTIME_RATIO[Boost::Combined],
            field::UPTIME_RATIO[Boost::Empowerment],
            field::UPTIME_RATIO[Boost::FistOfWar],
            field::UPTIME_RATIO[Boost::AncestralCall],
        ];
        let always = self.pass_flag(pass, name::MAX_BOOSTED_UPTIME_RATIO)?;
        let fixed = always || self.pass_flag(pass, name::MAX_EMPOWERED_UPTIME_RATIO)?;
        let mut uptime = self.out_or_zero(field::EXERTED_ATTACK_UPTIME_RATIO)?;
        if fixed {
            self.at(Branch::EmpoweredUptimeMax);
            uptime = 100.0;
        } else {
            for field in [field::INFERNAL_CRY_UPTIME_RATIO].iter().chain(&boosted) {
                uptime = max(uptime, self.out_or_zero(*field)?);
            }
        }
        self.set(field::EXERTED_ATTACK_UPTIME_RATIO, uptime)?;
        let known = field::EXERTED_ATTACK_UPTIME_RATIO_CALCULATED;
        let known = self.calc.out(self.place.output, known)?.truthy();
        if uptime > 0.0 && !known {
            self.at(Branch::Empowered);
            let inc = self.pass_sum(pass, INC, &[name::EMPOWERED_INCREASE])?;
            let (inc, source) = if self.max_hit()? {
                (inc, source::EMPOWERED_ATTACKS)
            } else {
                let inc = inc * uptime / 100.0;
                (inc, source::UPTIME_SCALED_EMPOWERED_ATTACKS)
            };
            self.add(name::DAMAGE, INC, inc, source, self.data.attack)?;
            let damage = self.mod_with(&[name::EMPOWERED_INCREASE])?;
            self.set(field::EXERTED_ATTACK_AVG_DMG, damage)?;
            let effect = damage * uptime / 100.0;
            self.set(field::EXERTED_ATTACK_HIT_EFFECT, effect)?;
            self.set(field::EXERTED_ATTACK_MAX_HIT_EFFECT, damage)?;
            self.set(field::EXERTED_ATTACK_UPTIME_RATIO_CALCULATED, true)?;
        }

        let always = self.pass_flag(pass, name::MAX_BOOSTED_UPTIME_RATIO)?;
        let mut uptime = self.out_or_zero(field::BOOSTED_ATTACK_UPTIME_RATIO)?;
        if always {
            self.at(Branch::BoostedUptimeMax);
            uptime = 100.0;
        } else {
            for field in boosted {
                uptime = max(uptime, self.out_or_zero(field)?);
            }
        }
        self.set(field::BOOSTED_ATTACK_UPTIME_RATIO, uptime)?;
        let known = field::BOOSTED_ATTACK_UPTIME_RATIO_CALCULATED;
        let known = self.calc.out(self.place.output, known)?.truthy();
        if uptime > 0.0 && !known {
            self.at(Branch::Boosted);
            let damage = self.pass_sum(pass, INC, &[name::ANCESTRAL_BOOST_DAMAGE])?;
            let area = self.pass_sum(pass, INC, &[name::ANCESTRAL_BOOST_AREA_OF_EFFECT])?;
            let scale = |inc: f64| inc * uptime / 100.0;
            let (damage, area, sources) = if self.max_hit()? {
                let source = source::ANCESTRALLY_BOOSTED_ATTACKS;
                (damage, area, [source; 2])
            } else {
                let sources = [
                    source::UPTIME_SCALED_ANCESTRALLY_BOOSTED_ATTACKS,
                    source::UPTIME_SCALED_ANCESTRALLY_BOOSTED_AOE,
                ];
                (scale(damage), scale(area), sources)
            };
            self.add(name::DAMAGE, INC, damage, sources[0], self.data.attack)?;
            self.add(name::AREA_OF_EFFECT, INC, area, sources[1], 0)?;
            self.area()?;
            let damage = self.mod_with(&[name::ANCESTRAL_BOOST_DAMAGE])?;
            self.set(field::BOOSTED_ATTACK_AVG_DMG, damage)?;
            self.set(field::BOOSTED_ATTACK_HIT_EFFECT, damage * uptime / 100.0)?;
            self.set(field::BOOSTED_ATTACK_MAX_HIT_EFFECT, damage)?;
            self.set(field::BOOSTED_ATTACK_UPTIME_RATIO_CALCULATED, true)?;
        }
        Ok(())
    }
}
