//! Critical strikes, double damage and culling, the start of section O-e of calcs.offence in each
//! damage pass.
use super::names::{Name, field, name, source};
use super::offence::{Branch, Offence, Type};
use super::offence_head::Pass;
use super::tools::{Exponent, floor_to, max, min, pow, round, round_to, square};
use super::{Refuse, Step};
use crate::store::{BASE, INC, MORE, Value};

impl Offence<'_> {
    fn pass_override(&self, pass: Pass, name: Name) -> Step<Value> {
        self.calc
            .override_(self.place.mods, Some(pass.cfg), &[name])
    }
    /// Section O-e, the passes. The rest of a pass follows its exerts.
    pub(crate) fn damage_passes(&mut self) -> Step {
        for pass in self.state.passes.into_iter().flatten() {
            self.exerts(pass)?;
            self.crit(pass)?;
            let hit_rate = self.damage_effects(pass)?;
            let totals = self.hits(pass)?;
            self.leech(pass, totals, hit_rate)?;
            self.gains(pass, hit_rate)?;
            self.pass_dps(pass, totals)?;
        }
        Ok(())
    }

    fn effective(&self) -> bool {
        self.skill.mode_effective.0.truthy()
    }
    /// Sets the same number for several outputs of the pass, in order.
    fn no_crit(&mut self, pass: Pass) -> Step {
        for field in [
            field::PRE_EFFECTIVE_CRIT_CHANCE,
            field::CRIT_CHANCE,
            field::CRIT_MULTIPLIER,
            field::BONUS_CRIT_DOT_MULTIPLIER,
        ] {
            self.calc.set_out(pass.output, field, 0.0)?;
        }
        self.calc.set_out(pass.output, field::CRIT_EFFECT, 1.0)
    }

    pub(super) fn crit(&mut self, pass: Pass) -> Step {
        let out = pass.output;
        let mut inevitable = false;
        if self.pass_flag(pass, name::NEVER_CRIT)? {
            self.at(Branch::NeverCrit);
            self.no_crit(pass)?;
        } else if self.pass_flag(
            pass,
            name::SPELL_SKILLS_CANNOT_DEAL_CRITICAL_STRIKES_EXCEPT_ON_FINAL_REPEAT,
        )? {
            let repeats = self
                .calc
                .out(out, field::REPEATS)?
                .or(Value::Num(1.0))
                .num()?;
            if repeats == 1.0 {
                self.at(Branch::FinalRepeatNeverCrits);
                self.no_crit(pass)?;
            } else if self.pass_flag(
                pass,
                name::SPELL_SKILLS_ALWAYS_DEAL_CRITICAL_STRIKES_ON_FINAL_REPEAT,
            )? {
                self.at(Branch::FinalRepeatCrits);
                // repeatMode "None" gives 0, "AVERAGE" 100 / repeats, anything else 100.
                let chance = match self.skill.repeat_mode.as_deref() {
                    Some(b"None") => 0.0,
                    Some(b"AVERAGE") => 100.0 / repeats,
                    _ => 100.0,
                };
                self.calc
                    .set_out(out, field::PRE_EFFECTIVE_CRIT_CHANCE, chance)?;
                self.calc.set_out(out, field::CRIT_CHANCE, chance)?;
            }
            // Else CritChance stays nil, and the arithmetic below raises.
        } else {
            inevitable = self.crit_chance(pass)?;
        }
        if self.calc.out(out, field::CRIT_EFFECT)?.truthy() {
            return Ok(());
        }
        self.crit_effect(pass, inevitable)
    }

    fn crit_chance(&mut self, pass: Pass) -> Step<bool> {
        let (out, mods, cfg, enemy) = (
            pass.output,
            self.place.mods,
            Some(pass.cfg),
            self.place.enemy_db,
        );
        let effective = self.effective();
        let fixed = self.pass_override(pass, name::CRIT_CHANCE)?;
        // Destructive link and co. need the parent or the party.
        if self.pass_flag(pass, name::MAIN_HAND_CRIT_IS_EQUAL_TO_PARENT)?
            || self.pass_flag(pass, name::MAIN_HAND_CRIT_IS_EQUAL_TO_PARTY_MEMBER)?
        {
            return Err(Refuse::Unsupported(
                "crit chance of the parent or the party",
            ));
        }
        let own = fixed
            .or(self.calc.out(pass.source, field::CRIT_CHANCE)?)
            .or(Value::ZERO); // number or raises later
        let from_main = self.pass_flag(pass, name::BASE_CRIT_FROM_MAIN_HAND)?;
        let from_parent = self.pass_flag(pass, name::ATTACK_CRIT_IS_EQUAL_TO_PARENT_MAIN_HAND)?;
        let base_fixed = self.pass_override(pass, name::CRIT_CHANCE_BASE)?;
        let base_crit = if base_fixed.truthy() {
            self.at(Branch::CritBaseFixed);
            base_fixed
        } else if from_main {
            self.at(Branch::CritBaseFromMain);
            self.calc.out(self.place.weapons[0], field::CRIT_CHANCE)?
        }
        // nil raises in the sum. Weapon frames
        else if from_parent {
            return Err(Refuse::Unsupported(
                "crit chance of the parent or the party",
            ));
        } else {
            own
        };
        if fixed.same(Value::Num(100.0)) {
            self.at(Branch::CritFixed100);
            for field in [
                field::PRE_EFFECTIVE_CRIT_CHANCE,
                field::PRE_BIFURCATE_CRIT_CHANCE,
                field::CRIT_CHANCE,
            ] {
                self.calc.set_out(out, field, 100.0)?;
            }
            return Ok(false);
        }
        let (mut base, mut inc, mut more, mut enemy_chance) = (0.0, 0.0, 1.0, 0.0);
        if !fixed.truthy() {
            base = self.pass_sum(pass, BASE, &[name::CRIT_CHANCE])?;
            if effective {
                enemy_chance = self
                    .calc
                    .sum(enemy, BASE, None, &[name::SELF_CRIT_CHANCE])?;
            }
            inc = self.pass_sum(pass, INC, &[name::CRIT_CHANCE])?;
            inc += if effective {
                self.calc.sum(enemy, INC, None, &[name::SELF_CRIT_CHANCE])?
            } else {
                0.0
            };
            more = self.calc.more(mods, cfg, &[name::CRIT_CHANCE])?;
        }
        let base = base_crit.num()? + base;
        let mut chance = round((base * (1.0 + inc / 100.0) * more + enemy_chance) * 100.0) / 100.0;
        self.calc.set_out(out, field::CRIT_CHANCE, chance)?;
        // The cap is asked for while the chance above is the output.
        let cap = self.calc.override_(mods, None, &[name::CRIT_CHANCE_CAP])?;
        let cap = if cap.truthy() {
            cap.num()?
        } else {
            self.pass_sum(pass, BASE, &[name::CRIT_CHANCE_CAP])?
        };
        chance = min(chance, cap);
        if base > 0.0 {
            chance = max(chance, 0.0);
        }
        self.calc.set_out(out, field::CRIT_CHANCE, chance)?;
        self.calc
            .set_out(out, field::PRE_EFFECTIVE_CRIT_CHANCE, chance)?;
        if effective {
            chance = chance * self.calc.num(out, field::ACCURACY_HIT_CHANCE)? / 100.0;
            self.calc.set_out(out, field::CRIT_CHANCE, chance)?;
            if self.pass_flag(pass, name::CRIT_CHANCE_LUCKY)? {
                self.at(Branch::CritLucky);
                chance = (1.0 - square(1.0 - chance / 100.0)?) * 100.0;
                self.calc.set_out(out, field::CRIT_CHANCE, chance)?;
            }
        }
        let before = chance;
        self.calc
            .set_out(out, field::PRE_BIFURCATE_CRIT_CHANCE, chance)?;
        if effective && self.pass_flag(pass, name::BIFURCATE_CRIT)? {
            self.at(Branch::Bifurcate);
            chance = (1.0 - square(1.0 - chance / 100.0)?) * 100.0;
            self.calc.set_out(out, field::CRIT_CHANCE, chance)?;
        }
        if !effective || !self.pass_flag(pass, name::INEVITABLE_CRITICAL_HITS)? || chance <= 0.0 {
            return Ok(false);
        }
        self.at(Branch::Inevitable);
        let (crit, not) = (chance / 100.0, 1.0 - chance / 100.0);
        let mut factor = 0.0;
        for rolls in 0..100 {
            let bonus =
                1.0 + self.data.inevitable_crit_damage_bonus_per_reroll / 100.0 * f64::from(rolls);
            if bonus <= 0.0 {
                break;
            }
            factor += bonus * pow(not, Exponent::Computed(f64::from(rolls)))? * crit;
        }
        if self.pass_flag(pass, name::BIFURCATE_CRIT)? {
            self.at(Branch::InevitableBifurcate);
            factor = factor * 2.0 * before / chance;
            self.calc
                .set_out(out, field::CRIT_BIFURCATES, square(before)? / chance)?;
        }
        let less = round_to((1.0 - factor) * -100.0, 0);
        self.add(name::CRIT_MULTIPLIER, MORE, less, source::TREE_55135, 0)?;
        self.calc.set_out(out, field::CRIT_CHANCE, 100.0)?;
        Ok(true)
    }

    fn crit_effect(&mut self, pass: Pass, inevitable: bool) -> Step {
        let (out, mods, cfg, enemy) = (
            pass.output,
            self.place.mods,
            Some(pass.cfg),
            self.place.enemy_db,
        );
        let effective = self.effective();
        let names = [name::CRIT_MULTIPLIER];
        if self.pass_flag(pass, name::NO_CRIT_MULTIPLIER)? {
            self.at(Branch::NoCritMultiplier);
            self.calc.set_out(out, field::CRIT_MULTIPLIER, 1.0)?;
        } else {
            let extra = self.pass_sum(pass, BASE, &names)? / 100.0;
            let inc = 1.0 + self.pass_sum(pass, INC, &names)? / 100.0;
            let mut extra = extra * inc * self.calc.more(mods, cfg, &names)?;
            // skillCfg, not the one of the pass
            let fixed = self.calc.override_(mods, Some(self.place.cfg), &names)?;
            if fixed.truthy() {
                self.at(Branch::CritMultiplierFixed);
                extra = fixed.num()? / 100.0;
            }
            self.calc
                .set_out(out, field::PRE_EFFECTIVE_CRIT_MULTIPLIER, 1.0 + extra)?;
            if effective && self.pass_flag(pass, name::BIFURCATE_CRIT)? && !inevitable {
                self.at(Branch::BifurcateMultiplier);
                let chance = self.calc.num(out, field::PRE_BIFURCATE_CRIT_CHANCE)?;
                let both = square(chance)? / 100.0;
                let all = self.calc.num(out, field::CRIT_CHANCE)?;
                let share = if all > 0.0 { both / all } else { 0.0 };
                self.calc
                    .set_out(out, field::CRIT_BIFURCATES, 1.0 + share)?;
                extra += share * extra;
                self.add(
                    name::CRIT_MULTIPLIER,
                    MORE,
                    floor_to(share * 100.0, 2),
                    source::BIFURCATED_CRIT_DAMAGE_BONUS,
                    0,
                )?;
            }
            if effective {
                let own = [name::SELF_CRIT_MULTIPLIER];
                let inc = 1.0 + self.calc.sum(enemy, INC, None, &own)? / 100.0;
                extra += self.calc.sum(enemy, BASE, None, &own)? / 100.0;
                extra = round_to(extra * inc, 2);
            }
            self.calc
                .set_out(out, field::CRIT_MULTIPLIER, 1.0 + max(0.0, extra))?;
        }
        let chance = self.calc.num(out, field::CRIT_CHANCE)? / 100.0;
        let effect = 1.0 - chance + chance * self.calc.num(out, field::CRIT_MULTIPLIER)?;
        self.calc.set_out(out, field::CRIT_EFFECT, effect)?;
        let dot = (self.pass_sum(pass, BASE, &names)? - 50.0)
            * self.pass_sum(pass, BASE, &[name::CRIT_MULTIPLIER_APPLIES_TO_DEGEN])?
            / 10000.0;
        self.calc
            .set_out(out, field::BONUS_CRIT_DOT_MULTIPLIER, dot)
    }

    /// Double and triple damage, aftershocks, DpsMultiplier and culling. Returns hitRate.
    pub(super) fn damage_effects(&mut self, pass: Pass) -> Step<f64> {
        let (out, cfg, enemy) = (pass.output, Some(pass.cfg), self.place.enemy_db);
        self.calc.set_out(out, field::SCALED_DAMAGE_EFFECT, 1.0)?;
        // TripleDamageChance: `Sum(...) or 0 + enemy + crit` is the first sum alone, but the others are asked for
        // only after `or`, so not at all.
        let on_crit = min(
            self.pass_sum(pass, BASE, &[name::TRIPLE_DAMAGE_CHANCE_ON_CRIT])?,
            100.0,
        );
        self.calc
            .set_out(out, field::TRIPLE_DAMAGE_CHANCE_ON_CRIT, on_crit)?;
        let triple = min(
            self.pass_sum(pass, BASE, &[name::TRIPLE_DAMAGE_CHANCE])?,
            100.0,
        );
        self.calc
            .set_out(out, field::TRIPLE_DAMAGE_CHANCE, triple)?;
        self.calc
            .set_out(out, field::TRIPLE_DAMAGE_EFFECT, 2.0 * triple / 100.0)?;
        let on_crit = min(
            self.pass_sum(pass, BASE, &[name::DOUBLE_DAMAGE_CHANCE_ON_CRIT])?,
            100.0,
        );
        self.calc
            .set_out(out, field::DOUBLE_DAMAGE_CHANCE_ON_CRIT, on_crit)?;
        let own = self.pass_sum(pass, BASE, &[name::DOUBLE_DAMAGE_CHANCE])?;
        let theirs = if self.effective() {
            self.calc
                .sum(enemy, BASE, cfg, &[name::SELF_DOUBLE_DAMAGE_CHANCE])?
        } else {
            0.0
        };
        let mut double = min(
            own + theirs + on_crit * self.calc.num(out, field::CRIT_CHANCE)? / 100.0,
            100.0,
        );
        self.calc
            .set_out(out, field::DOUBLE_DAMAGE_CHANCE, double)?;
        // IntimidatingUpTimeRatio is of a refused warcry, but an old output could hold it: read it anyway.
        let ratio = self
            .calc
            .out(self.place.output, field::INTIMIDATING_UP_TIME_RATIO)?;
        if ratio.truthy() {
            return Err(Refuse::Unsupported("warcry that the game lacks"));
        }
        if triple > 0.0 {
            self.at(Branch::TripleDamage);
            double = max(double - triple * double / 100.0, 0.0);
            self.calc
                .set_out(out, field::DOUBLE_DAMAGE_CHANCE, double)?;
        }
        self.calc
            .set_out(out, field::DOUBLE_DAMAGE_EFFECT, double / 100.0)?;
        let scaled = 1.0 * (1.0 + double / 100.0 + 2.0 * triple / 100.0);
        self.calc
            .set_out(out, field::SCALED_DAMAGE_EFFECT, scaled)?;

        let mut aftershock = 1.0;
        self.calc.set_out(out, field::AFTERSHOCK_EFFECT, 1.0)?;
        if self.has_type(Type::Slam)
            && !self
                .skill_data(field::SKILL_CANNOT_CAUSE_AFTERSHOCK)?
                .truthy()
        {
            self.at(Branch::Aftershock);
            let chance = self.pass_sum(pass, BASE, &[name::AFTERSHOCK_CHANCE])?;
            self.calc.set_out(out, field::AFTERSHOCK_CHANCE, chance)?;
            aftershock = 1.0 + chance / 100.0;
            self.calc
                .set_out(out, field::AFTERSHOCK_EFFECT, aftershock)?;
        }
        let dps = self
            .skill_data(field::SKILL_DPS_MULTIPLIER)?
            .or(Value::Num(1.0))
            .num()?;
        let mut dps = dps * self.mod_with(&[name::DPS])? * aftershock;
        self.calc.set_out(out, field::DPS_MULTIPLIER, dps)?;
        let rate = self.skill_data(field::SKILL_TRIGGER_RATE)?;
        let duration = self.calc.out(self.place.output, field::DURATION)?;
        if self
            .skill_data(field::SKILL_TRIGGER_OVERLAPS_DURATION)?
            .truthy()
            && rate.truthy()
            && duration.truthy()
        {
            self.at(Branch::TriggerOverlaps);
            let overlaps = rate.num()? * duration.num()?;
            self.set(field::TRIGGER_OVERLAPS, overlaps)?;
            dps *= overlaps;
            self.calc.set_out(out, field::DPS_MULTIPLIER, dps)?;
        }
        let hit_rate = self.calc.num(out, field::HIT_CHANCE)? / 100.0 * self.hit_speed()? * dps;

        // Culling: enemyRarity is Unique, Rare or Normal.
        let unique = self
            .calc
            .flag(enemy, None, &[name::CONDITION_UNIQUE])?
            .truthy();
        let rare = !unique
            && self
                .calc
                .flag(enemy, None, &[name::CONDITION_RARE_OR_UNIQUE])?
                .truthy();
        let threshold =
            self.data.culling_strike_normal_threshold[if unique { 2 } else { usize::from(rare) }]; // Normal, Rare, Unique
        let cull = |offence: &Self, fixed, can| -> Step<f64> {
            let fixed = offence.pass_override(pass, fixed)?;
            if fixed.truthy() {
                fixed.num()
            } else if offence.pass_flag(pass, can)? {
                Ok(threshold)
            } else {
                Ok(0.0)
            }
        };
        let mut critical = cull(self, name::CRITICAL_CULL_PERCENT, name::CRIT_CAN_CULL)?;
        if critical > 0.0 {
            self.at(Branch::CritCull);
            let not = 1.0 - self.calc.num(out, field::CRIT_CHANCE)? / 100.0;
            critical = min(
                critical,
                critical * (1.0 - pow(not, Exponent::Computed(hit_rate))?),
            );
        }
        let regular = cull(self, name::CULL_PERCENT, name::CAN_CULL)?;
        if regular > 0.0 {
            self.at(Branch::Cull);
        }
        let inc = 1.0 + self.pass_sum(pass, INC, &[name::CULL_PERCENT])? / 100.0;
        let most = if self.skill_flag(field::SKILL_FAKE_HIT)? {
            0.0
        } else {
            max(critical, regular) * inc
        };
        self.set(field::CULL_PERCENT, most)?;
        self.set(field::CULL_MULTIPLIER, 100.0 / (100.0 - most))?;
        let reserved = self
            .calc
            .sum(enemy, BASE, None, &[name::LIFE_RESERVATION_PERCENT])?;
        self.set(
            field::RESERVATION_DPS_MULTIPLIER,
            100.0 / (100.0 - reserved),
        )?;
        Ok(hit_rate)
    }
}
