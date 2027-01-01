//! Energy and event rates, CT 53-375.
use super::super::names::{Ailment, Dotting, Poise};
use super::*;

pub(super) fn socketed(calc: &Calc, skill: &Skill) -> Step<f64> {
    let of = skill.of;
    let per_second = 1000.0 / calc.num(of.data, f::SKILL_ENERGY_PER_CAST_TIME_MS)?;
    let base = skill.cast_time.or(Value::ZERO).num()?;
    let added = calc.sum(of.mods, BASE, Some(of.cfg), &[n::TOTAL_CAST_TIME])?;
    Ok(base * per_second + added * per_second * 2.0)
}

pub(super) fn maximum<'a>(
    calc: &Calc,
    env: &'a Inputs,
    meta: &Skill,
) -> Step<(f64, Vec<&'a Skill>)> {
    let invocation = meta.types.invocation.truthy();
    let mut total = if invocation {
        0.0
    } else {
        number(calc, meta.of.data, f::SKILL_MAX_ENERGY, 0.0)?
    };
    let mut triggered = Vec::new();
    for skill in &env.skills[..env.active] {
        if skill.group.same(meta.group)
            && calc
                .out(skill.of.data, f::SKILL_ENERGY_PER_CAST_TIME_MS)?
                .truthy()
            && !skill.flags.disable.truthy()
        {
            triggered.push(skill);
            if calc
                .out(meta.of.data, f::SKILL_MAX_ENERGY_FROM_SOCKETED_SKILLS)?
                .truthy()
                || invocation
            {
                total += socketed(calc, skill)?;
            }
        }
    }
    Ok((total, triggered))
}

pub(super) fn damage(calc: &Calc, source: Cached, crit: bool) -> Step<f64> {
    let sum = |output| -> Step<f64> {
        let mut total = 0.0;
        for kind in Damage::ALL {
            let key = if crit {
                f::STORED_CRIT_AVG[kind]
            } else {
                f::STORED_COMBINED_AVG[kind]
            };
            total += number(calc, output, key, 0.0)?;
        }
        Ok(total)
    };
    if source.hands == [None, None] {
        return sum(source.output);
    }
    let [main, off] = source.hands.map(|hand| hand.map_or(Ok(0.0), sum));
    let (main, off) = (main?, off?);
    if main > 0.0
        && off > 0.0
        && !calc
            .out(
                source.active.data,
                f::SKILL_COMBINES_HITS_WHEN_DUAL_WIELDING,
            )?
            .truthy()
    {
        return Ok((main + off) / 2.0);
    }
    Ok(main + off)
}

fn power(calc: &Calc, db: Db) -> Step<f64> {
    let fixed = calc.override_(db, None, &[n::MONSTER_POWER])?;
    if fixed.truthy() {
        fixed.num()
    } else {
        calc.sum(db, BASE, None, &[n::MONSTER_POWER])
    }
}

pub(super) fn hit(
    calc: &Calc,
    db: Db,
    source: Cached,
    meta: FrameId,
    crit: bool,
    cap: f64,
) -> Step<(f64, f64)> {
    let out = source.output;
    let mut rate =
        source.rate().or(Value::ZERO).num()? * number(calc, out, f::DPS_MULTIPLIER, 1.0)?;
    let stat = if crit {
        rate = rate * number(calc, out, f::CRIT_CHANCE, 0.0)? / 100.0;
        f::SKILL_ENERGY_PER_POWER_ON_CRIT
    } else {
        rate = rate * number(calc, out, f::HIT_CHANCE, 100.0)? / 100.0;
        f::SKILL_ENERGY_PER_POWER_ON_MELEE_HIT
    };
    let damage = damage(calc, source, crit)?;
    let power = power(calc, db)?;
    let base =
        calc.num(meta, stat)? * power * damage / calc.num(out, f::ENEMY_AILMENT_THRESHOLD)?;
    Ok((min(min(base, power), cap), rate))
}

pub(super) fn freeze(data: &Static, rate: f64, buildup: f64, frozen: f64) -> Step<f64> {
    let penalty = data.freeze_threshold_modifier / 100.0;
    let mut expiries = [0.0; 64];
    let (mut first, mut hit, mut start) = (0, 0.0, 0.0);
    for i in 0..64 {
        if i == 32 {
            start = hit;
        }
        expiries[i] = hit / rate + data.freeze_modifier_duration;
        hit += max((frozen * rate - 1e-9).ceil(), 1.0);
        let mut total = 0.0;
        loop {
            while first <= i && expiries[first] * rate <= hit + 1e-9 {
                first += 1;
            }
            let per_hit = buildup / (1.0 + penalty * (i + 1 - first) as f64);
            let needed = ((100.0 - total) / per_hit - 1e-9).ceil();
            let available = if first <= i {
                (expiries[first] * rate - hit - 1e-9).ceil()
            } else {
                f64::INFINITY
            };
            if needed <= available {
                hit = hit + needed - 1.0;
                break;
            }
            // A non-finite intermediate can otherwise leave Lua's while loop stuck.
            if !available.is_finite() || hit + available <= hit {
                return Err(Refuse::Unsupported("freeze buildup cannot advance"));
            }
            total += available * per_hit;
            hit += available;
        }
    }
    Ok(32.0 * rate / (hit - start))
}

pub(super) fn ailment(
    calc: &Calc,
    data: &Static,
    db: Db,
    source: Cached,
    meta: FrameId,
    cap: f64,
) -> Step<Option<(f64, f64)>> {
    let out = source.output;
    let get = |key| number(calc, out, key, 0.0);
    let hits = source.rate().or(Value::ZERO).num()?
        * number(calc, out, f::DPS_MULTIPLIER, 1.0)?
        * number(calc, out, f::HIT_CHANCE, 100.0)?
        / 100.0;
    if hits <= 0.0 {
        return Ok(None);
    }
    let power = power(calc, db)?;
    let shock = hits * get(f::AILMENT_CHANCE[Ailment::Shock])? / 100.0;
    let ignite = hits * get(f::CHANCE_PER_HIT[Dotting::Ignite])? / 100.0;
    let buildup = get(f::BUILDUP_AVG[Poise::Freeze])?;
    let freezes = if buildup > 0.0 {
        freeze(
            data,
            hits,
            buildup,
            data.freeze_duration * number(calc, out, f::FREEZE_DURATION_MOD, 1.0)?,
        )?
    } else {
        0.0
    };
    let rate = shock + ignite + freezes;
    if rate <= 0.0 {
        return Ok(None);
    }
    let shock_energy = calc.num(meta, f::SKILL_ENERGY_PER_POWER_ON_SHOCK)? * power;
    let ignite_energy = min(
        calc.num(meta, f::SKILL_ENERGY_PER_POWER_ON_IGNITE)?
            * power
            * get(f::UNMITIGATED_DAMAGE[Dotting::Ignite])?
            / calc.num(out, f::ENEMY_AILMENT_THRESHOLD)?,
        power,
    );
    let freeze_energy = calc.num(meta, f::SKILL_ENERGY_PER_POWER_ON_FREEZE)? * power;
    Ok(Some((
        (shock * min(shock_energy, cap)
            + ignite * min(ignite_energy, cap)
            + freezes * min(freeze_energy, cap))
            / rate,
        rate,
    )))
}

pub(super) fn rounded(energy: f64, mult: f64) -> f64 {
    (energy * mult * 100.0 + 1e-9).floor() / 100.0
}

pub(super) fn block(calc: &Calc, env: &Inputs) -> Step<f64> {
    let get = |field| number(calc, env.output, field, 0.0);
    let time = get(f::ENEMY_SKILL_TIME)?;
    let category = env.damage_category.as_deref().unwrap_or("Average");
    if time <= 0.0 {
        return Ok(0.0);
    }
    let (mut chance, mut count) = (0.0, 0.0);
    let attack = f::EFFECTIVE_ATTACK_DODGE_CHANCE;
    let spell = f::EFFECTIVE_SPELL_DODGE_CHANCE;
    for (name, avoid, block) in [
        (
            "Melee",
            Some((f::MELEE_EVADE_CHANCE, attack)),
            Block::Attack,
        ),
        (
            "Projectile",
            Some((f::PROJECTILE_EVADE_CHANCE, attack)),
            Block::Projectile,
        ),
        ("Spell", Some((f::SPELL_EVADE_CHANCE, spell)), Block::Spell),
        (
            "SpellProjectile",
            Some((f::SPELL_PROJECTILE_EVADE_CHANCE, spell)),
            Block::SpellProjectile,
        ),
        ("Untyped", None, Block::Attack),
    ] {
        if category == name || (category == "Average" && avoid.is_some()) {
            let hit = match avoid {
                Some((evade, dodge)) => (1.0 - get(evade)? / 100.0) * (1.0 - get(dodge)? / 100.0),
                None => 1.0,
            };
            chance += hit * get(f::EFFECTIVE_BLOCK[block])? / 100.0;
            count += 1.0;
        }
    }
    Ok(if count == 0.0 {
        0.0
    } else {
        chance / count / time
    })
}
