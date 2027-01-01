//! Source selection and non-Energy triggers, CT 632-714, 764-1182.
use super::super::names::source;
use super::super::offence_head::skill_cooldown;
use super::super::query::{From, Mod};
use super::*;
use crate::store::{FLAG, MORE};

#[derive(Clone, Copy)]
enum Filter {
    Any,
    Spell,
    Attack,
    Melee,
    Projectile,
}

#[derive(Clone, Copy, PartialEq)]
enum Rate {
    Hit,
    Use,
    Doom,
    Frog,
    Expression,
    Plague,
}

pub(super) struct Config {
    filter: Filter,
    compare: Comparer,
    rate: Rate,
    support: bool,
    triggered: bool,
    chance_mods: bool,
    overlaps: bool,
}

// assumingEveryHitKills only affects breakdown text.
pub(super) fn config(id: &str) -> Option<Config> {
    use Filter::*;
    use Rate::*;
    let mut c = Config {
        filter: Any,
        compare: Comparer::Fastest,
        rate: Hit,
        support: false,
        triggered: true,
        chance_mods: false,
        overlaps: false,
    };
    match id {
        "PlagueBearerNovaPlayer" => c.rate = Plague,
        "ElementalExpressionTriggeredPlayer" => {
            c.filter = Melee;
            c.compare = Comparer::Critical;
            c.rate = Expression;
        }
        "ElementalStormPlayer" => {
            c.filter = Spell;
            c.compare = Comparer::Elemental;
            c.overlaps = true;
        }
        "HollowResonancePlayer" | "UniqueBreachLightningBoltPlayer" => {
            c.compare = Comparer::Critical
        }
        "RainOfBladesTriggeredPlayer" => c.filter = Projectile,
        "UniqueDuskVigilTriggeredBlazingClusterPlayer" => {
            c.filter = Spell;
            c.rate = Use;
        }
        "UniqueEarthboundTriggeredSparkPlayer" => c.chance_mods = true,
        _ => {
            c.support = true;
            match id {
                "TriggeredManaFlarePlayer" | "TriggeredManaFlareAttackPlayer" => {
                    c.filter = if id == "TriggeredManaFlarePlayer" {
                        Spell
                    } else {
                        Attack
                    };
                    c.compare = Comparer::Critical;
                    c.triggered = false;
                }
                "TriggeredBloodNovaPlayer" => c.filter = Attack,
                "DoomBlastPlayer" | "DoomBlastPlayerTwo" | "ChaosFrogExplosionPlayer" => {
                    c.triggered = false;
                    c.rate = match id {
                        "DoomBlastPlayer" => Use,
                        "DoomBlastPlayerTwo" => Doom,
                        _ => Frog,
                    };
                }
                "TriggeredDecayingHexPlayer"
                | "TriggeredCorruptingCryPlayer"
                | "TriggeredCorruptingCryTwoPlayer"
                | "TriggeredCorruptingCryThreePlayer"
                | "TriggeredBrambleslamPlayer"
                | "TriggeredCraterPlayer" => c.rate = Use,
                "TriggeredFieryDeathPlayer"
                | "TriggeredLightningDetonateDeadPlayer"
                | "TriggeredSupportFrozenSpiteIceFragmentPlayer"
                | "TriggeredBoneShrapnelPlayer" => c.chance_mods = true,
                "TriggeredVolcanicEruptionPlayer" => {
                    c.chance_mods = true;
                    c.triggered = false;
                }
                "TriggeredFanTheFlamesPlayer" | "TriggeredFanTheFlamesPlayerTwo" => {
                    c.filter = Attack;
                    c.chance_mods = true;
                }
                "TriggeredFanTheFlamesSpellPlayer" | "TriggeredFanTheFlamesSpellPlayerTwo" => {
                    c.filter = Spell;
                    c.chance_mods = true;
                }
                _ => return None,
            }
        }
    }
    Some(c)
}

fn find(
    calc: &Calc,
    env: &Inputs,
    sources: &mut impl Sources,
    compare: Comparer,
    eligible: impl Fn(usize, &Skill) -> Step<bool>,
) -> Step<Option<(usize, Cached)>> {
    let mut best = None;
    for (i, s) in env.skills[..env.active].iter().enumerate() {
        if eligible(i, s)?
            && let Some(c) = sources.get(i, s, env.player_main_uuid)?
            && compare.better(calc, c, best.map(|(_, cached)| cached))?
        {
            best = Some((i, c));
        }
    }
    Ok(best)
}

impl Config {
    fn on_use(&self) -> bool {
        matches!(self.rate, Rate::Use | Rate::Doom | Rate::Frog)
    }

    fn chance(&self, calc: &Calc, env: &Inputs, s: &Skill, c: Cached) -> Step<f64> {
        let main = env.main();
        let of = main.of;
        let mut chance = 100.0;
        let mut extra = if self.chance_mods {
            Value::Num(calc.sum(of.mods, BASE, Some(of.cfg), &[n::TRIGGER_CHANCE])?)
        } else {
            main.trigger_chance
        };
        let crit = calc.out(of.data, f::SKILL_TRIGGER_ON_CRIT)?.truthy()
            || calc
                .flag(of.mods, Some(of.cfg), &[n::TRIGGER_ON_CRIT])?
                .truthy();
        if (s.types.melee.truthy() || s.types.attack.truthy() || crit) && !self.on_use() {
            if crit && !extra.truthy() {
                extra = calc.out(of.data, f::SKILL_CHANCE_TO_TRIGGER_ON_CRIT)?;
                if !extra.truthy() {
                    extra = calc.out(c.main_data, f::SKILL_CHANCE_TO_TRIGGER_ON_CRIT)?;
                }
            }
            let (key, stat) = if crit {
                (f::CRIT_CHANCE, c.crit_chance)
            } else {
                (f::HIT_CHANCE, c.hit_chance)
            };
            let mut pct = stat.or(Value::ZERO).num()?;
            if pct != 100.0 {
                if env.dual
                    && calc
                        .out(s.of.data, f::SKILL_DOUBLE_HITS_WHEN_DUAL_WIELDING)?
                        .truthy()
                {
                    let [Some(left), Some(right)] = c.hands else {
                        return Err(Refuse::Raises("missing hand for double hit"));
                    };
                    pct = 100.0
                        - (100.0 - calc.num(left, key)?) * (100.0 - calc.num(right, key)?) / 100.0;
                }
                chance = chance * pct / 100.0;
            }
        }
        if extra.truthy() && extra.num()? != 100.0 {
            chance = chance * extra.num()? / 100.0;
        }
        Ok(chance)
    }

    pub(super) fn handle(
        &self,
        calc: &mut Calc,
        data: &Static,
        env: &Inputs,
        sources: &mut impl Sources,
    ) -> Step<Decision> {
        if self.rate == Rate::Plague {
            return plague(calc, env, sources);
        }
        let main = env.main();
        let of = main.of;
        let best = find(calc, env, sources, self.compare, |i, s| {
            Ok((self.on_use() || s.hits(false))
                && s.usable(calc, env, self.triggered)?
                && match self.filter {
                    Filter::Any => true,
                    Filter::Spell => s.types.spell.truthy(),
                    Filter::Attack => s.types.attack.truthy(),
                    Filter::Melee => s.melee_attack(),
                    Filter::Projectile => s.types.projectile.truthy() && s.types.attack.truthy(),
                }
                && i != env.main
                && (!self.support || s.supported_by(main.instance)))
        })?;
        let Some((i, c)) = best else {
            return env.self_cast(calc);
        };
        let source = &env.skills[i];
        env.add_mods(calc, source)?;
        calc.set_out(of.data, f::SKILL_TRIGGERED, true)?;
        calc.set_out(
            of.data,
            f::SKILL_TRIGGER_OVERLAPS_DURATION,
            if self.overlaps {
                Value::True
            } else {
                Value::Nil
            },
        )?;
        let rate = match self.rate {
            Rate::Use => c.speed,
            Rate::Doom => doom(calc, env, sources, c)?.into(),
            Rate::Frog => frog(calc, of, c)?.into(),
            _ => c.rate(),
        };
        // CT 807-811 only supplies the breakdown.
        let cd = skill_cooldown(calc, data, of)?;
        let ignore = calc
            .out(of.data, f::SKILL_IGNORES_TICK_RATE)?
            .or(Value::from(!cd.rounded));
        calc.set_out(of.data, f::SKILL_IGNORES_TICK_RATE, ignore)?;
        let cooldown = if ignore.truthy() {
            cd.unrounded
        } else {
            cd.value
        };
        let free = if env.average_cooldown {
            cd.no_cooldown_chance
        } else {
            0.0
        };
        calc.set_out(env.output, f::TRIGGER_RATE_CAP, f64::INFINITY)?;
        if cooldown != 0.0 {
            calc.set_out(
                env.output,
                f::TRIGGER_RATE_CAP,
                1.0 / (cooldown * (1.0 - free)),
            )?;
        }
        calc.set_out(env.output, f::EFFECTIVE_SOURCE_RATE, rate)?;
        let mut result = 0.0;
        // CT compares with zero before using the rate in arithmetic. A nil
        // rate is harmless when the chance is zero and removes the old field.
        if !rate.same(Value::ZERO) {
            let chance = self.chance(calc, env, source, c)?;
            result = if chance <= 0.0 {
                0.0
            } else if ignore.truthy() {
                min(
                    calc.num(env.output, f::TRIGGER_RATE_CAP)?,
                    rate.num()? * chance / 100.0,
                )
            } else {
                alignment(rate.num()?, cooldown, chance, free)
            };
        }
        calc.set_out(env.output, f::TRIGGER_RATE, result)?;
        if !rate.same(Value::ZERO)
            && self.rate == Rate::Expression
            && let Some(mult) = expression(calc, env)?
            && mult != 1.0
        {
            result *= mult;
            calc.set_out(env.output, f::TRIGGER_RATE, result)?;
        }
        calc.set_out(of.data, f::SKILL_TRIGGER_RATE, result)?;
        calc.set_out(env.output, f::SPEED, result)?;
        calc.set_out(
            of.data,
            f::SKILL_TRIGGER_SOURCE_UUID,
            Value::Str(source.uuid),
        )?;
        Ok(Decision::Trigger(Some(i)))
    }
}

fn doom(calc: &mut Calc, env: &Inputs, sources: &mut impl Sources, c: Cached) -> Step<f64> {
    let cast = c.speed.num()?;
    if calc.out(c.active.data, f::SKILL_CURSE_ZONE)?.truthy() {
        return Ok(cast);
    }
    let mods = env.main().of.mods;
    let flag = |name| Mod::new(name, FLAG, true, From::Text(source::CONFIG));
    calc.new_mod(mods, flag(n::CHOOSES_DOOM_BLAST_SOURCE))?;
    let mut mode = env.doom.as_deref().unwrap_or("expiration");
    let mut rate = cast;
    if mode == "expiration" {
        let expiry = 1.0 / calc.num(c.output, f::DURATION)?;
        if expiry < cast {
            rate = expiry;
        } else {
            mode = "replacement";
        }
    } else if mode == "hexblast" {
        let hex = find(calc, env, sources, Comparer::Fastest, |_, s| {
            Ok(s.id == "HexblastPlayer" && s.usable(calc, env, false)?)
        })?;
        if let Some((_, h)) = hex {
            let wait = max(
                1.0 / h.speed.num()?,
                number(calc, c.output, f::CURSE_DELAY, 0.0)?,
            );
            rate = 1.0 / (1.0 / cast + wait);
        }
    }
    if mode == "replacement" {
        calc.new_mod(mods, flag(n::USES_CURSE_OVERLAPS))?;
        let overlaps = max(
            calc.sum(env.player, BASE, None, &[n::MULTIPLIER_CURSE_OVERLAPS])?,
            1.0,
        );
        if overlaps > 1.0 {
            rate *= overlaps;
        }
    }
    Ok(rate)
}

fn frog(calc: &Calc, of: Source, c: Cached) -> Step<f64> {
    let curse = c.active;
    let cast = c.speed.num()?;
    let areas = (1.0 + 2.0 * number(calc, curse.data, f::SKILL_SPELL_CASCADES_PER_SIDE, 0.0)?)
        * number(calc, c.output, f::REPEATS, 1.0)?;
    let limit = number(calc, curse.data, f::SKILL_CURSE_ZONE_LIMIT, 1.0)?
        + calc.sum(curse.mods, BASE, Some(curse.cfg), &[n::SKILL_LIMIT])?;
    let active = min(
        cast * areas * number(calc, c.output, f::DURATION, 0.0)?,
        limit,
    );
    let interval = calc.sum(of.mods, BASE, Some(of.cfg), &[n::TOAD_SPAWN_INTERVAL])? / 1000.0;
    Ok(if interval > 0.0 {
        active / interval
    } else {
        0.0
    })
}

fn expression(calc: &Calc, env: &Inputs) -> Step<Option<f64>> {
    let key = match env.main().label.as_deref() {
        Some("Fiery Explosion") => f::STR,
        Some("Icy Wave") => f::INT,
        Some("Arcing Bolt") => f::DEX,
        _ => return Ok(None),
    };
    let get = |key| number(calc, env.output, key, 0.0);
    let total = get(f::STR)? + get(f::DEX)? + get(f::INT)?;
    Ok(Some(if total > 0.0 {
        get(key)? / total
    } else {
        1.0 / 3.0
    }))
}

fn plague(calc: &mut Calc, env: &Inputs, sources: &mut impl Sources) -> Step<Decision> {
    let nova = env.main();
    let capacity = calc.sum(env.actor, BASE, None, &[n::PLAGUE_BEARER_MAX_DAMAGE])?;
    let percent = calc.sum(env.actor, BASE, None, &[n::PLAGUE_BEARER_STORAGE_RATE])?;
    let (mut best, mut source) = (0.0, None);
    if capacity > 0.0 && percent > 0.0 {
        for (i, s) in env.skills[..env.active].iter().enumerate() {
            if s.id != "PlagueBearerNovaPlayer"
                && s.hits(true)
                && s.usable(calc, env, false)?
                && let Some(c) = sources.get(i, s, env.player_main_uuid)?
            {
                let dps = number(calc, c.output, f::POISON_DPS_UNMITIGATED, 0.0)?;
                if dps > best {
                    best = dps;
                    source = Some(i);
                }
            }
        }
    }
    let stored = if source.is_some() { capacity } else { 0.0 };
    calc.set_out(env.output, f::PLAGUE_BEARER_STORED, stored)?;
    calc.set_out(env.output, f::PLAGUE_BEARER_STORAGE, best * percent / 100.0)?;
    calc.set_out(nova.of.data, f::SKILL_UNSCALABLE_DAMAGE, true)?;
    calc.set_out(nova.of.data, f::MIN_OF[Damage::Physical], stored)?;
    calc.set_out(nova.of.data, f::MAX_OF[Damage::Physical], stored)?;
    if source.is_some() {
        calc.set_out(
            env.output,
            f::PLAGUE_BEARER_CHARGE_TIME,
            capacity / calc.num(env.output, f::PLAGUE_BEARER_STORAGE)?,
        )?;
        let area = calc.num(nova.of.data, f::SKILL_AREA_PER_STORED_PERCENT)? * 100.0;
        let from = match nova.mod_source {
            Value::Str(sym) => From::Built(sym),
            Value::Nil => From::Nothing,
            _ => return Err(Refuse::Unsupported("invalid Plague Bearer source")),
        };
        calc.new_mod(nova.of.mods, Mod::new(n::AREA_OF_EFFECT, MORE, area, from))?;
    }
    Ok(Decision::Plague(source))
}
