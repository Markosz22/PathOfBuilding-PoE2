//! How often a skill hits (section O-d/speed of calcs.offence): accuracy, hit
//! chance, attack and cast speed of both hands, then their combination.
use super::names::{Field, Name, PassLabel, condition, field, multiplier, name, source};
use super::offence::{Branch, HANDS, Offence, Type};
use super::offence_head::Pass;
use super::query::{From, Mod, Tags};
use super::tools::{max, min, mod_, round, round_to, val};
use super::{Refuse, Step};
use crate::defence::pob_hit_chance;
use crate::store::{BASE, FLAG, INC, MORE, Sym, Value};

/// The modes of combineStat
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Combine {
    Or,
    Average,
    HarmonicMean,
    Crit,
    Dps,
}

/// Accuracy of the main hand, on its own and against the enemy
type MainAccuracy = Option<(f64, f64)>;

fn label(pass: Pass) -> PassLabel {
    match pass.hand {
        None => PassLabel::Skill,
        Some(0) => PassLabel::Main,
        Some(_) => PassLabel::Off,
    }
}
fn hit_chance(evasion: f64, accuracy: f64, uncapped: bool) -> f64 {
    pob_hit_chance(evasion, accuracy, uncapped.into())
}

impl Offence<'_> {
    // Queries on skillModList with pass.cfg

    pub(super) fn pass_sum(&self, pass: Pass, kind: Sym, names: &[Name]) -> Step<f64> {
        let cfg = Some(pass.cfg);
        self.calc.sum(self.place.mods, kind, cfg, names)
    }
    pub(super) fn pass_flag(&self, pass: Pass, name: Name) -> Step<bool> {
        let cfg = Some(pass.cfg);
        Ok(self.calc.flag(self.place.mods, cfg, &[name])?.truthy())
    }
    pub(super) fn pass_mod(&self, pass: Pass, name: Name) -> Step<f64> {
        mod_(&self.calc, self.place.mods, Some(pass.cfg), &[name])
    }

    /// Section O-d/speed
    pub(crate) fn speed(&mut self) -> Step {
        let mut main = None;
        for pass in self.state.passes.into_iter().flatten() {
            self.pass_speed(pass, &mut main)?;
        }
        let out = self.place.output;
        let last = self.skill.repeat_mode.as_deref() == Some(b"FINAL");
        if last || self.flag_any(name::ONLY_FINAL_REPEAT)? {
            self.at(Branch::FinalRepeat);
            let repeats = self.calc.out(out, field::REPEATS)?;
            let less = -100.0 / repeats.or(Value::Num(1.0)).num()?;
            self.add(name::DPS, MORE, less, source::ONLY_FINAL_REPEAT, 0)?;
        }
        if self.flag_any(name::TRIGGERED_BY_SNIPE)? {
            self.at(Branch::Snipe);
            self.set_flag(field::SKILL_CHANNEL_RELEASE, true)?;
        }
        let trauma = if self.flag_any(name::HAS_TRAUMA)? {
            self.at(Branch::SustainableTrauma);
            Value::Num(self.sum(name::MULTIPLIER_SUSTAINABLE_TRAUMA_STACKS)?)
        } else {
            Value::Nil
        };
        self.set(field::SUSTAINABLE_TRAUMA, trauma)?;
        // The `cfg` of these queries in Lua is a global without a value.
        let db = self.place.mod_db;
        for name in [
            name::MULTIPLIER_TRAUMA_STACKS,
            name::MULTIPLIER_VOLTAXIC_WAITING_STAGES,
        ] {
            let buffs = self.calc.multiplier(db, multiplier::BUFF_ON_SELF)?;
            let more = self.calc.sum(self.place.mods, BASE, None, &[name])?;
            let buffs = buffs.or(Value::ZERO).num()? + more;
            self.calc
                .set_multiplier(db, multiplier::BUFF_ON_SELF, buffs)?;
        }
        if self.skill_flag(field::SKILL_ATTACK)? {
            self.combine_speed()?;
        }
        let quantity = max(self.sum(name::QUANTITY_MULTIPLIER)?, 1.0);
        self.state.quantity_multiplier = quantity;
        if quantity > 1.0 {
            self.at(Branch::Quantity);
            self.set(field::QUANTITY_MULTIPLIER, quantity)?;
        }
        if self.has_type(Type::UsableWhileMoving) {
            self.moving_speed()?;
        }
        Ok(())
    }

    fn pass_speed(&mut self, pass: Pass, main: &mut MainAccuracy) -> Step {
        self.hit_chance(pass, main)?;
        self.use_speed(pass)?;
        if self
            .calc
            .out(pass.output, field::PLAGUE_BEARER_STORED)?
            .truthy()
        {
            self.at(Branch::PlagueBearer);
            let rate = self.calc.num(pass.output, field::SPEED)?;
            let charge = self
                .calc
                .out(pass.output, field::PLAGUE_BEARER_CHARGE_TIME)?;
            let charge = match charge.truthy() {
                true => 1.0 / charge.num()?,
                false => 0.0,
            };
            let speed = min(rate, charge);
            self.calc.set_out(pass.output, field::SPEED, speed)?;
            let time = if speed > 0.0 { 1.0 / speed } else { 0.0 };
            self.calc.set_out(pass.output, field::TIME, time)?;
        }
        self.hit_time(pass)
    }

    fn hit_chance(&mut self, pass: Pass, main: &mut MainAccuracy) -> Step {
        let (mods, cfg, out) = (self.place.mods, Some(pass.cfg), pass.output);
        let own = [name::ACCURACY];
        let enemy = [name::ACCURACY, name::ACCURACY_VS_ENEMY];
        let total = |offence: &Self, names: &[Name]| -> Step<f64> {
            let base = offence.pass_sum(pass, BASE, names)?;
            let inc = offence.pass_sum(pass, INC, names)?;
            let more = offence.calc.more(mods, cfg, names)?;
            Ok(max(0.0, (base * (1.0 + inc / 100.0) * more).floor()))
        };
        let data = self.data;
        let (near, far) = (data.accuracy_falloff_start, data.accuracy_falloff_end);
        let distance = [name::MULTIPLIERENEMY_DISTANCE];
        let distance = self.calc.sum(self.place.env_db, BASE, None, &distance)? / 10.0;
        let capped = max(min(distance * 10.0, far), near);
        let cut = data.max_accuracy_range_penalty * self.pass_mod(pass, name::ACCURACY_PENALTY)?;
        let cut = cut.floor();
        let penalty = |at: f64| 1.0 - (at - near) / (far - near) * cut / 100.0;

        let accuracy = total(self, &own)?;
        let base = total(self, &enemy)?;
        self.calc.set_out(out, field::ACCURACY, accuracy)?;
        let mut against = base;
        let no_penalty = [name::NO_ACCURACY_DISTANCE_PENALTY];
        if self
            .calc
            .flag(self.place.mod_db, cfg, &no_penalty)?
            .truthy()
        {
            self.at(Branch::NoAccuracyPenalty);
        } else {
            against = (base * penalty(capped)).floor();
        }
        if pass.hand.is_some()
            && self.flag_any(name::CONDITION_OFF_HAND_ACCURACY_IS_MAIN_HAND_ACCURACY)?
        {
            if pass.hand == Some(0) {
                self.at(Branch::AccuracyStored);
                *main = Some((accuracy, against));
            } else if let Some(stored) = *main {
                self.at(Branch::AccuracyFromMain);
                self.calc.set_out(out, field::ACCURACY, stored.0)?;
                against = stored.1;
            }
        }

        let attack = self.skill_flag(field::SKILL_ATTACK)?;
        let fake = self.skill_flag(field::SKILL_FAKE_HIT)?;
        if !attack || fake {
            self.at(Branch::NoAccuracyNeeded);
            self.calc.set_out(out, field::ACCURACY_HIT_CHANCE, 100.0)?;
        } else {
            self.attack_hit_chance(pass, against)?;
        }

        let enemy = self.place.enemy_db;
        let block = self.calc.sum(enemy, BASE, cfg, &[name::BLOCK_CHANCE])?;
        let less = self.pass_sum(pass, BASE, &[name::REDUCE_ENEMY_BLOCK])?;
        let mut block = max(min(block, 100.0) - less, 0.0);
        self.calc.set_out(out, field::ENEMY_BLOCK_CHANCE, block)?;
        let cannot = self.calc.flag(enemy, None, &[name::CANNOT_BLOCK_ATTACKS])?;
        if cannot.truthy() && attack || fake {
            self.at(Branch::CannotBlock);
            block = 0.0;
            self.calc.set_out(out, field::ENEMY_BLOCK_CHANCE, block)?;
        }
        let chance = self.calc.num(out, field::ACCURACY_HIT_CHANCE)?;
        self.calc
            .set_out(out, field::HIT_CHANCE, chance * (1.0 - block / 100.0))?;
        if block > 0.0 && !attack {
            self.at(Branch::SpellBlock);
            self.set(field::ENEMY_HAS_SPELL_BLOCK, true)?;
        }
        // Precise Technique, by hand
        let life = self.calc.num(self.place.player, field::LIFE)?;
        let higher = self.calc.num(out, field::ACCURACY)? > life;
        let condition = condition::ACC_RATING_HIGHER_THAN_MAX_LIFE[label(pass)];
        self.calc.set_condition(mods, condition, higher)
    }

    /// Lua also calculates the chance at the lowest distance, but only asks
    /// whether there is one, and every number is true.
    fn attack_hit_chance(&mut self, pass: Pass, against: f64) -> Step {
        let (enemy, out) = (self.place.enemy_db, pass.output);
        let evasion = max(round(val(&self.calc, enemy, name::EVASION, None)?), 0.0);
        let factor = self.pass_mod(pass, name::HIT_CHANCE)?;
        let cannot = self.pass_flag(pass, name::CANNOT_BE_EVADED)?
            || self.skill_data(field::SKILL_CANNOT_BE_EVADED)?.truthy()
            || self.skill.mode_effective.0.truthy()
                && self.calc.flag(enemy, None, &[name::CANNOT_EVADE])?.truthy();
        let chance = if cannot {
            self.at(Branch::CannotBeEvaded);
            100.0
        } else {
            hit_chance(evasion, against, false) * factor
        };
        self.calc.set_out(out, field::ACCURACY_HIT_CHANCE, chance)?;
        if !self.pass_flag(pass, name::CONDITION_HIT_CHANCE_CAN_EXCEED100)? {
            return self
                .calc
                .set_out(out, field::ACCURACY_HIT_CHANCE_UNCAPPED, Value::Nil);
        }
        self.at(Branch::HitChanceExceeds);
        // Lua asks again, and the chance is an output by now.
        let factor = self.pass_mod(pass, name::HIT_CHANCE)?;
        let uncapped = max(hit_chance(evasion, against, true) * factor, chance);
        self.calc
            .set_out(out, field::ACCURACY_HIT_CHANCE_UNCAPPED, uncapped)?;
        if uncapped - 100.0 > 0.0 {
            self.at(Branch::ExcessHitChance);
            let hand = pass.hand.unwrap_or(0);
            let new = Mod::new(
                name::MULTIPLIER_EXCESS_HIT_CHANCE,
                BASE,
                round_to(uncapped - 100.0, 2),
                From::Text(source::HIT_CHANCE_CAN_EXCEED100),
            );
            let tags = Tags::Of(self.place.hand_tags[hand]);
            self.calc.new_mod(self.place.mods, Mod { tags, ..new })?;
        }
        Ok(())
    }

    /// Attacks or casts per second
    fn use_speed(&mut self, pass: Pass) -> Step {
        let out = pass.output;
        let triggered = self.skill_data(field::SKILL_TRIGGERED)?.truthy();
        let fixed = self.skill_data(field::SKILL_TIME_OVERRIDE)?;
        let instant = self.skill.cast_time == Some(0.0)
            && !self.skill_data(field::SKILL_CAST_TIME_OVERRIDE)?.truthy();
        if instant && !triggered {
            self.at(Branch::SpeedInstant);
            self.calc.set_out(out, field::TIME, 0.0)?;
            return self.calc.set_out(out, field::SPEED, 0.0);
        }
        if fixed.truthy() {
            self.at(Branch::SpeedTimeOverride);
            self.calc.set_out(out, field::TIME, fixed)?;
            return self.calc.set_out(out, field::SPEED, 1.0 / fixed.num()?);
        }
        if self.skill_data(field::SKILL_FIXED_CAST_TIME)?.truthy() {
            self.at(Branch::SpeedFixed);
            let time = self.skill.cast_time.ok_or(Refuse::NilArithmetic)?;
            self.calc.set_out(out, field::TIME, time)?;
            return self.calc.set_out(out, field::SPEED, 1.0 / time);
        }
        let time = self.skill_data(field::SKILL_TRIGGER_TIME)?;
        if time.truthy() && triggered {
            self.at(Branch::SpeedTriggerTime);
            let linked = self.pass_sum(pass, BASE, &[name::ACTIVE_SKILLS_LINKED_TO_TRIGGER])?;
            let recovery = self.pass_sum(pass, INC, &[name::COOLDOWN_RECOVERY])?;
            let mut time = time.num()? / (1.0 + recovery / 100.0);
            if linked > 0.0 {
                self.at(Branch::SpeedLinkedTriggers);
                time *= linked;
            }
            self.calc.set_out(out, field::TIME, time)?;
            self.calc.set_out(out, field::TRIGGER_TIME, time)?;
            return self.calc.set_out(out, field::SPEED, 1.0 / time);
        }
        let rate = self.skill_data(field::SKILL_TRIGGER_RATE)?;
        if rate.truthy() && triggered {
            self.at(Branch::SpeedTriggerRate);
            let time = 1.0 / rate.num()?;
            self.calc.set_out(out, field::TIME, time)?;
            self.calc.set_out(out, field::TRIGGER_TIME, time)?;
            self.calc.set_out(out, field::SPEED, rate)?;
            return self.set_data(field::SKILL_SHOW_AVERAGE, false);
        }
        self.own_speed(pass)
    }

    /// `1 / rate` of the weapon with what the skill adds, or the cast time
    fn base_time(&mut self, pass: Pass) -> Step<f64> {
        let cast = self.skill.cast_time.map_or(Value::Nil, Value::Num);
        let fixed = self.skill_data(field::SKILL_CAST_TIME_OVERRIDE)?;
        if !self.skill_flag(field::SKILL_ATTACK)? {
            self.at(Branch::CastSpeed);
            let time = fixed.or(cast).or(Value::Num(1.0)).num()?;
            return Ok(time + self.pass_sum(pass, BASE, &[name::SPEED])?);
        }
        self.at(Branch::AttackSpeed);
        let multiplier = self.data_or_zero(field::SKILL_ATTACK_SPEED_MULTIPLIER)?
            + self.data_or_zero(field::SKILL_ATTACK_SPEED_FINAL)?;
        let mut rate = self.calc.out(pass.source, field::ATTACK_RATE)?;
        if multiplier != 0.0 && rate.truthy() {
            self.at(Branch::AttackRate);
            rate = (rate.num()? * (1.0 + multiplier / 100.0)).into();
            self.calc.set_out(pass.source, field::ATTACK_RATE, rate)?;
        }
        let added =
            self.data_or_zero(field::SKILL_ADDITIONAL_ATTACK_TIME)? / (1.0 + multiplier / 100.0);
        if self
            .skill_data(field::SKILL_CAST_TIME_OVERRIDES_ATTACK_TIME)?
            .truthy()
        {
            self.at(Branch::CastTimeOfAttack);
            if fixed.truthy() {
                return fixed.num();
            }
            let inc = self.calc.out(pass.source, field::ATTACK_SPEED_INC)?;
            let inc = inc.or(Value::ZERO).num()?;
            return Ok(cast.num()? / (1.0 + inc / 100.0));
        }
        let time = 1.0 / rate.or(Value::Num(1.0)).num()? + added;
        let time = time + self.pass_sum(pass, BASE, &[name::SPEED])?;
        let factor = self.mod_with(&[name::SKILL_ATTACK_TIME])?;
        Ok(if factor > 0.0 {
            self.at(Branch::SkillAttackTime);
            time * factor
        } else {
            time
        })
    }

    fn own_speed(&mut self, pass: Pass) -> Step {
        let (mods, out) = (self.place.mods, pass.output);
        let base = self.base_time(pass)?;
        let more = self.calc.more(mods, Some(pass.cfg), &[name::SPEED])?;
        let global = self.calc.out(self.place.output, field::REPEATS)?;
        let repeats = global.or(Value::Num(1.0));
        self.calc.set_out(out, field::REPEATS, repeats)?;
        let repeats = repeats.num()?;
        if self.flag_any(name::HAS_TRAUMA)? {
            self.trauma(pass, base, more, repeats)?;
        }
        if self.sum(name::MULTIPLIER_TRAUMA_STACKS)? == 0.0 {
            self.at(Branch::TraumaStacks);
            let stacks = self.sum(name::MULTIPLIER_SUSTAINABLE_TRAUMA_STACKS)?;
            let source = source::MAXIMUM_SUSTAINABLE_TRAUMA_STACKS;
            self.add(name::MULTIPLIER_TRAUMA_STACKS, BASE, stacks, source, 0)?;
        }
        let inc = self.pass_sum(pass, INC, &[name::SPEED])?;
        let mut speed = if self.skill_flag(field::SKILL_WARCRY)? {
            self.at(Branch::SpeedWarcry);
            1.0 / self.calc.num(out, field::WARCRY_CAST_TIME)?
        } else {
            let attack = self.pass_sum(pass, BASE, &[name::TOTAL_ATTACK_TIME])?;
            let cast = self.pass_sum(pass, BASE, &[name::TOTAL_CAST_TIME])?;
            1.0 / (base / round_to((1.0 + inc / 100.0) * more, 2) + attack + cast)
        };
        let self_cast = self.skill_flag(field::SKILL_SELF_CAST)?;
        if self_cast {
            self.at(Branch::SpeedSelfCast);
            speed *= self.out(field::ACTION_SPEED_MOD)?;
        }
        self.calc.set_out(out, field::SPEED, speed)?;
        self.calc.set_out(out, field::CAST_RATE, speed)?;
        self.channel_time(out)?;
        if self.skill_flag(field::SKILL_TOTEM)? {
            self.at(Branch::SpeedTotem);
            let names = [name::TOTEM_ACTION_SPEED];
            let inc = self.calc.sum(self.place.mod_db, INC, None, &names)?;
            let action = 1.0 + inc / 100.0;
            self.calc.set_out(out, field::TOTEM_ACTION_SPEED, action)?;
            speed *= action;
            self.calc.set_out(out, field::SPEED, speed)?;
            self.calc.set_out(out, field::CAST_RATE, speed)?;
        }
        let cooldown = self.calc.out(self.place.output, field::COOLDOWN)?;
        if cooldown.truthy() {
            self.at(Branch::SpeedCooldown);
            self.calc.set_out(out, field::COOLDOWN, cooldown)?;
            if self.flag_with(name::COOLDOWN_DOES_NOT_LIMIT_SKILL_SPEED)? {
                self.at(Branch::CooldownIgnored);
            } else {
                speed = min(speed, 1.0 / cooldown.num()? * repeats);
            }
        }
        // An attack without a global cooldown may still find one of its own.
        let cooldown = self.calc.out(out, field::COOLDOWN)?;
        if cooldown.truthy() && self_cast
            || self
                .skill_data(field::SKILL_MAX_HIT_RATE_PER_ENEMY)?
                .truthy()
            || self.skill_data(field::SKILL_HIT_TIME_OVERRIDE)?.truthy()
            || self
                .skill_data(field::SKILL_HIT_RATE_LIMITED_BY_DETONATION)?
                .truthy()
        {
            self.at(Branch::HitRateLimited);
            self.set_flag(field::SKILL_NOT_AVERAGE, true)?;
            self.set_flag(field::SKILL_SHOW_AVERAGE, false)?;
            self.set_data(field::SKILL_SHOW_AVERAGE, false)?;
        }
        if !self.has_type(Type::Channel) {
            self.at(Branch::SpeedServerTick);
            speed = min(speed, self.data.server_tick_rate * repeats);
        }
        self.calc.set_out(out, field::SPEED, speed)?;
        let reload = self.skill_data(field::SKILL_RELOAD_TIME)?;
        if reload.truthy() && reload.num()? > 0.0 {
            speed = self.reload(pass, speed, reload.num()?)?;
        }
        self.time_of(out, speed)
    }

    /// `if output.Speed == 0 then output.Time = 0 else output.Time = 1 / output.Speed end`
    fn time_of(&mut self, out: super::query::FrameId, speed: f64) -> Step {
        let time = if speed == 0.0 {
            self.at(Branch::SpeedZero);
            0.0
        } else {
            1.0 / speed
        };
        self.calc.set_out(out, field::TIME, time)
    }

    /// The most trauma that attacks sustain. Its speed is that before the
    /// increases, because each stack adds one.
    fn trauma(&mut self, pass: Pass, base: f64, more: f64, repeats: f64) -> Step {
        self.at(Branch::Trauma);
        let cap = self.data.server_tick_rate * repeats;
        let duration = self.pass_sum(pass, BASE, &[name::TRAUMA_DURATION])?
            * self.mod_with(&[name::DURATION])?;
        let extra = self.pass_sum(pass, BASE, &[name::EXTRA_TRAUMA])?;
        let per_attack = 1.0 + min(extra, 100.0) / 100.0;
        let cfg = Some(self.place.cfg);
        let per_trauma = [name::SPEED_PER_TRAUMA];
        let per_trauma = self.calc.sum(self.place.mods, INC, cfg, &per_trauma)?;
        let config = self.sum(name::MULTIPLIER_TRAUMA_STACKS)?;
        let inc = self.pass_sum(pass, INC, &[name::SPEED])? - per_trauma * config;
        let speed = 1.0 / base * self.out(field::ACTION_SPEED_MOD)? * more;
        let inc_cap = (cap - speed * (1.0 + inc / 100.0)) / speed * 100.0;
        let chance = self.calc.num(pass.output, field::HIT_CHANCE)? / 100.0;
        let rate = per_attack * chance * speed / repeats;
        let mut trauma = rate * (1.0 + inc / 100.0) / (1.0 / duration - rate * per_trauma / 100.0);
        if trauma < 0.0 || per_trauma * trauma > inc_cap {
            self.at(Branch::TraumaCapped);
            trauma = per_attack * chance * cap / repeats * duration;
        }
        if self.skill_flag(field::SKILL_BOTH_WEAPON_ATTACK)? {
            self.at(Branch::TraumaHalved);
            trauma /= 2.0;
        }
        let source = source::MAXIMUM_SUSTAINABLE_TRAUMA_STACKS;
        let name = name::MULTIPLIER_SUSTAINABLE_TRAUMA_STACKS;
        self.add(name, BASE, trauma, source, 0)
    }

    /// From `output.Speed`
    fn channel_time(&mut self, out: super::query::FrameId) -> Step {
        let factor = self.skill_data(field::SKILL_CHANNEL_TIME_MULTIPLIER)?;
        if !factor.truthy() {
            return Ok(());
        }
        self.at(Branch::ChannelTime);
        let least = self.data_or_zero(field::SKILL_MIN_CHANNEL_TIME)?;
        let speed = self.calc.out(out, field::SPEED)?;
        let fixed = self.skill_data(field::SKILL_CHANNEL_TIME_OVERRIDE)?;
        let time = if fixed.truthy() {
            self.at(Branch::ChannelTimeFixed);
            1.0 / fixed.num()?
        } else {
            speed.num()?
        };
        let time = max(factor.num()? / time, least);
        self.calc.set_out(out, field::CHANNEL_TIME, time)?;
        self.calc.set_out(out, field::CHANNEL_SPEED, speed)
    }

    /// Crossbows. Returns the speed with reloads.
    fn reload(&mut self, pass: Pass, speed: f64, reload: f64) -> Step<f64> {
        self.at(Branch::Reload);
        let out = pass.output;
        self.calc.set_out(out, field::FIRING_RATE, speed)?;
        let bolts = self.skill_data(field::SKILL_BOLT_COUNT)?;
        self.calc.set_out(out, field::BOLT_COUNT, bolts)?;
        self.calc.set_out(out, field::EFFECTIVE_BOLT_COUNT, bolts)?;
        let kept = self.sum(name::CHANCE_TO_NOT_CONSUME_AMMO)?;
        self.calc
            .set_out(out, field::CHANCE_TO_NOT_CONSUME_AMMO, kept)?;
        let instantly = min(self.sum(name::INSTANT_RELOAD_CHANCE)?, 100.0);
        self.calc
            .set_out(out, field::CHANCE_TO_RELOAD_INSTANTLY, instantly)?;
        let always = kept >= 100.0;
        let effective = if always {
            self.at(Branch::AmmoAlwaysKept);
            f64::INFINITY
        } else if kept > 0.0 {
            self.at(Branch::AmmoKept);
            bolts.num()? / (1.0 - kept / 100.0)
        } else {
            bolts.num()?
        };
        self.calc
            .set_out(out, field::EFFECTIVE_BOLT_COUNT, effective)?;
        let firing = 1.0 / speed * if always { 0.0 } else { effective };
        self.calc.set_out(out, field::TOTAL_FIRING_TIME, firing)?;
        self.calc.set_out(out, field::RELOAD_RATE, 1.0 / reload)?;
        self.calc.set_out(out, field::RELOAD_TIME, reload)?;
        let reload = reload * (1.0 - instantly / 100.0);
        self.calc
            .set_out(out, field::EFFECTIVE_RELOAD_TIME, reload)?;
        let speed = if always {
            speed
        } else {
            1.0 / ((firing + reload) / effective)
        };
        self.calc.set_out(out, field::SPEED, speed)?;
        // Within the last 4 and 8 seconds. Lua asks for both before it writes one.
        let names = [
            name::MULTIPLIER_BOLTS_RELOADED_PAST_FOUR_SECONDS,
            name::MULTIPLIER_BOLTS_RELOADED_PAST_EIGHT_SECONDS,
        ];
        let config = Some(self.place.literals.config);
        let mut reloaded = [0.0; 2];
        for ((reloaded, name), seconds) in reloaded.iter_mut().zip(names).zip([4.0, 8.0]) {
            let fixed = self.calc.override_(self.place.mods, config, &[name])?;
            *reloaded = if fixed.truthy() {
                fixed.num()?
            } else if always {
                0.0
            } else {
                bolts.num()? * seconds / (firing + reload)
            };
        }
        let branches = [Branch::ReloadedFour, Branch::ReloadedEight];
        for ((reloaded, name), branch) in reloaded.into_iter().zip(names).zip(branches) {
            if reloaded > 0.0 {
                self.at(branch);
                let own = self.place.name;
                let own = own.ok_or(Refuse::Unsupported("skill without a name"))?;
                let new = Mod::new(name, BASE, reloaded, From::Built(own));
                self.calc.replace_mod(self.place.mods, new)?;
            }
        }
        Ok(speed)
    }

    /// `output.HitTime = time output.HitSpeed = 1 / wait`
    fn set_hit_time(&mut self, out: super::query::FrameId, time: f64, speed: f64) -> Step {
        self.calc.set_out(out, field::HIT_TIME, time)?;
        self.calc.set_out(out, field::HIT_SPEED, speed)
    }
    /// output.DetonationTime and output.ActiveEarthquakeLimit if both are above 0
    fn detonations(&self) -> Step<Option<(f64, f64)>> {
        let own = |field| {
            self.calc
                .out(self.place.output, field)?
                .or(Value::ZERO)
                .num()
        };
        let time = own(field::DETONATION_TIME)?;
        if time > 0.0 {
            let limit = own(field::ACTIVE_EARTHQUAKE_LIMIT)?;
            return Ok((limit > 0.0).then_some((time, limit)));
        }
        Ok(None)
    }
    /// `output.Time * skillData.hitTimeMultiplier`, not shorter than the channel
    fn multiplied(&mut self, time: Value, factor: Value, release: Branch) -> Step<f64> {
        let mut time = time.num()? * factor.num()?;
        let least = self.skill_data(field::SKILL_MIN_CHANNEL_TIME)?;
        if self.skill_flag(field::SKILL_CHANNEL_RELEASE)? && least.truthy() {
            self.at(release);
            time = max(time, least.num()?);
        }
        Ok(time)
    }

    fn hit_time(&mut self, pass: Pass) -> Step {
        let out = pass.output;
        let on_death = self.skill_data(field::SKILL_TRIGGERED_ON_DEATH)?.truthy();
        let mut fixed = self.skill_data(field::SKILL_HIT_TIME_OVERRIDE)?;
        let rate = self.skill_data(field::SKILL_MAX_HIT_RATE_PER_ENEMY)?;
        let time = self.calc.out(out, field::TIME)?;
        let factor = self.skill_data(field::SKILL_HIT_TIME_MULTIPLIER)?;
        let limited = self.skill_data(field::SKILL_HIT_RATE_LIMITED_BY_DETONATION)?;
        if fixed.truthy() && !on_death || rate.truthy() {
            self.at(Branch::HitTimeFixed);
            if rate.truthy() && !fixed.truthy() {
                self.at(Branch::MaxHitRate);
                fixed = rate;
                self.set_data(field::SKILL_HIT_TIME_OVERRIDE, rate)?;
            } else if rate.truthy() && fixed.num()? < rate.num()? {
                self.at(Branch::MaxHitRateHigher);
                fixed = rate;
                self.set_data(field::SKILL_HIT_TIME_OVERRIDE, rate)?;
            }
            let time = fixed.num()?;
            let speed = 1.0 / time;
            self.set_hit_time(out, time, speed)?;
            if self.skill_flag(field::SKILL_BRAND)?
                && !self.flag_any(name::UNLIMITED_BRAND_DURATION)?
            {
                self.at(Branch::BrandTicks);
                let ticks = (self.calc.num(out, field::DURATION)? * speed).floor();
                self.calc.set_out(out, field::BRAND_TICKS, ticks)?;
            }
            return Ok(());
        }
        if limited.truthy()
            && time.truthy()
            && !on_death
            && let Some((detonation, limit)) = self.detonations()?
        {
            self.at(Branch::HitTimeDetonation);
            let time = max(time.num()?, detonation / limit);
            return self.set_hit_time(out, time, 1.0 / time);
        }
        if factor.truthy() && time.truthy() && !on_death {
            self.at(Branch::HitTimeMultiplied);
            let time = self.multiplied(time, factor, Branch::HitTimeRelease)?;
            let cooldown = self.calc.out(out, field::COOLDOWN)?;
            let speed = if cooldown.truthy() && self.skill_data(field::SKILL_TRIGGERED)?.truthy() {
                self.at(Branch::HitTimeTriggered);
                1.0 / max(time, cooldown.num()?)
            } else if cooldown.truthy() && !self.skill_flag(field::SKILL_CHANNEL_RELEASE)? {
                self.at(Branch::HitTimeCooldown);
                1.0 / (time + cooldown.num()?)
            } else {
                1.0 / time
            };
            self.set_hit_time(out, time, speed)?;
        }
        Ok(())
    }

    /// combineStat
    pub(super) fn combine(&mut self, stat: Field, mode: Combine) -> Step {
        let both = self.skill_flag(field::SKILL_BOTH_WEAPON_ATTACK)?;
        let of = |hand: usize| self.calc.out(self.place.hands[hand], stat);
        let (main, off) = (of(HANDS[0])?, of(HANDS[1])?);
        let value = if mode == Combine::Or || !both {
            main.or(off)
        } else if mode == Combine::Average {
            let sum = main.or(Value::ZERO).num()? + off.or(Value::ZERO).num()?;
            Value::Num(sum / 2.0)
        } else if mode == Combine::Crit || mode == Combine::Dps {
            let (main, off) = (main.or(Value::ZERO).num()?, off.or(Value::ZERO).num()?);
            let combines = field::SKILL_COMBINES_HITS_WHEN_DUAL_WIELDING;
            Value::Num(match (mode, self.skill_data(combines)?.truthy()) {
                (Combine::Crit, true) => main + off - main * off / 100.0,
                (_, true) => main + off,
                _ => (main + off) / 2.0,
            })
        } else if main.same(Value::ZERO) || off.same(Value::ZERO) {
            Value::ZERO
        } else {
            Value::Num(2.0 / (1.0 / main.num()? + 1.0 / off.num()?))
        };
        self.set(stat, value)
    }

    /// One speed and hit chance of both hands
    fn combine_speed(&mut self) -> Step {
        self.at(Branch::CombineHands);
        for (stat, mode) in [
            (field::ACCURACY_HIT_CHANCE, Combine::Average),
            (field::HIT_CHANCE, Combine::Average),
            (field::ACCURACY_HIT_CHANCE_UNCAPPED, Combine::Average),
            (field::SPEED, Combine::HarmonicMean),
            (field::HIT_SPEED, Combine::Or),
            (field::HIT_TIME, Combine::Or),
            (field::TRIGGER_TIME, Combine::Or),
        ] {
            self.combine(stat, mode)?;
        }
        let out = self.place.output;
        let speed = self.out(field::SPEED)?;
        self.time_of(out, speed)?;
        if self.out(field::TIME)? > 1.0 {
            self.at(Branch::OneSecondAttack);
            let name = name::CONDITION_ONE_SECOND_ATTACK_TIME;
            let new = Mod::new(name, FLAG, true, From::Nothing);
            self.calc.new_mod(self.place.mod_db, new)?;
        }
        if self.flag_any(name::USE_OFFHAND_ATTACK_SPEED)? {
            self.at(Branch::OffHandSpeed);
            for stat in [field::SPEED, field::TIME] {
                let value = self.calc.out(self.place.hands[HANDS[1]], stat)?;
                self.set(stat, value)?;
            }
        }
        self.channel_time(out)?;
        self.attack_hit_time()
    }

    /// The hit time of both hands
    fn attack_hit_time(&mut self) -> Step {
        let out = self.place.output;
        if self.skill_data(field::SKILL_TRIGGERED_ON_DEATH)?.truthy() {
            return Ok(());
        }
        let fixed = self.skill_data(field::SKILL_HIT_TIME_OVERRIDE)?;
        if fixed.truthy() {
            self.at(Branch::AttackHitTimeFixed);
            let time = fixed.num()?;
            return self.set_hit_time(out, time, 1.0 / time);
        }
        let time = self.calc.out(out, field::TIME)?;
        let limited = self.skill_data(field::SKILL_HIT_RATE_LIMITED_BY_DETONATION)?;
        if limited.truthy()
            && time.truthy()
            && let Some((detonation, limit)) = self.detonations()?
        {
            self.at(Branch::AttackHitTimeDetonation);
            let time = max(time.num()?, detonation / limit);
            return self.set_hit_time(out, time, 1.0 / time);
        }
        let own = self.skill_data(field::SKILL_TIME_OVERRIDE)?;
        if own.truthy() {
            self.at(Branch::AttackTimeFixed);
            return self.set(field::TIME, own);
        }
        let factor = self.skill_data(field::SKILL_HIT_TIME_MULTIPLIER)?;
        if factor.truthy() && time.truthy() {
            self.at(Branch::AttackHitTimeMultiplied);
            let time = self.multiplied(time, factor, Branch::AttackHitTimeRelease)?;
            let cooldown = self.calc.out(out, field::COOLDOWN)?;
            let speed = if cooldown.truthy() && self.skill_data(field::SKILL_TRIGGERED)?.truthy() {
                self.at(Branch::AttackHitTimeTriggered);
                1.0 / max(time, cooldown.num()?)
            } else if cooldown.truthy() {
                self.at(Branch::AttackHitTimeCooldown);
                1.0 / (time + cooldown.num()?)
            } else {
                min(1.0 / time, self.data.server_tick_rate)
            };
            self.set_hit_time(out, time, speed)?;
        }
        Ok(())
    }

    fn moving_speed(&mut self) -> Step {
        self.at(Branch::MovingSpeed);
        let names = [name::MOVEMENT_SPEED_PENALTY];
        let (inc, more) = {
            let cfg = Some(self.place.cfg);
            let inc = self.calc.sum(self.place.mods, INC, cfg, &names)?;
            (inc, self.calc.more(self.place.mods, cfg, &names)?)
        };
        let cfg = Some(self.place.cfg);
        let fixed = self.calc.override_(self.place.mods, cfg, &names)?;
        let penalty = max(0.0, fixed.or(Value::Num((1.0 + inc / 100.0) * more)).num()?);
        let base = self.mod_with(&[name::SKILL_MOVEMENT_SPEED])?;
        let total = (1.0 - base) * penalty;
        let speed = (1.0 - total) * self.out(field::MOVEMENT_SPEED_MOD)?;
        self.set(field::MOVEMENT_SPEED_WHILE_USING_SKILL, speed)?;
        let percent = (1.0 - total) * 100.0;
        self.set(field::MOVEMENT_SPEED_WHILE_USING_SKILL_PERCENT, percent)
    }
}
