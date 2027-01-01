//! Meta gems and invocations, CT 319-630.
use super::super::offence_head::skill_cooldown;
use super::super::tools::{mod_, round, val};
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Crit,
    Melee,
    Ailment,
    Block,
    Dodge,
    Charm,
}

fn config(id: &str) -> Option<Kind> {
    Some(match id {
        "SupportMetaCastOnCritPlayer" => Kind::Crit,
        "SupportMetaCastFireSpellOnHitPlayer" | "SupportMetaCastLightningSpellOnHitPlayer" => {
            Kind::Melee
        }
        "SupportMetaCastOnElementalAilmentPlayer" | "SupportElementalInvocationPlayer" => {
            Kind::Ailment
        }
        "SupportMetaCastOnBlockPlayer" | "SupportMetaCastCurseOnBlockPlayer" => Kind::Block,
        "SupportMetaCastOnDodgePlayer" => Kind::Dodge,
        "SupportMetaCastOnCharmUsePlayer" => Kind::Charm,
        _ => return None,
    })
}

struct Event {
    energy: f64,
    rate: f64,
    source: Option<usize>,
    mult: f64,
}

fn dodge(calc: &Calc, env: &Inputs) -> Step<f64> {
    let cfg = Some(env.dodge_cfg);
    let movement = number(calc, env.output, f::MOVEMENT_SPEED_MOD, 1.0)?;
    let speed = mod_(calc, env.global, cfg, &[n::DODGE_ROLL_SPEED])? * movement;
    if calc
        .flag(env.global, None, &[n::CONDITION_CANNOT_DODGE_ROLL])?
        .truthy()
        || speed <= 0.0
    {
        return Ok(0.0);
    }
    let distance = (val(calc, env.global, n::DODGE_ROLL_DISTANCE, cfg)? * movement.sqrt() * 10.0
        + 1e-9)
        .floor()
        / 10.0;
    let metres = (distance + 1e-9).floor();
    let action = number(calc, env.output, f::ACTION_SPEED_MOD, 1.0)?;
    let time = val(calc, env.global, n::DODGE_ROLL_TIME, cfg)? / speed.sqrt() / action;
    Ok(metres * (1.0 / time))
}

struct Meta<'a> {
    env: &'a Inputs,
    kind: Kind,
    of: Source,
    mult: f64,
    maximum: f64,
    capacity: Option<f64>,
}

impl Meta<'_> {
    fn event(&self, calc: &Calc, data: &Static, sources: &mut impl Sources) -> Step<Option<Event>> {
        let env = self.env;
        let key_rate = match self.kind {
            Kind::Block => Some((f::SKILL_ENERGY_ON_BLOCK, energy::block(calc, env)?)),
            Kind::Dodge => Some((f::SKILL_ENERGY_PER_METRE_DODGE_ROLLING, dodge(calc, env)?)),
            Kind::Charm => Some((
                f::SKILL_ENERGY_PER_CHARM_CHARGE,
                calc.sum(
                    env.global,
                    BASE,
                    None,
                    &[n::MULTIPLIER_CHARM_CHARGES_USED_PER_SECOND],
                )?,
            )),
            _ => None,
        };
        if let Some((key, rate)) = key_rate {
            let energy = calc.out(self.of.data, key)?;
            return if energy.truthy() {
                Ok(Some(Event {
                    energy: energy.num()?,
                    rate,
                    source: None,
                    mult: 1.0,
                }))
            } else {
                Ok(None)
            };
        }
        let mut best = None;
        let mut best_rate = 0.0;
        for (i, s) in env.skills[..env.active].iter().enumerate() {
            if !s.hits(self.kind == Kind::Ailment)
                || !s.usable(calc, env, false)?
                || (self.kind == Kind::Melee && !s.melee_attack())
            {
                continue;
            }
            let Some(c) = sources.get(i, s, env.player_main_uuid)? else {
                continue;
            };
            let mult = calc.more(
                c.active.mods,
                Some(c.active.cfg),
                &[n::ENERGY_GENERATED_FROM_SKILL],
            )?;
            let cap = self
                .capacity
                .filter(|_| mult * self.mult > 0.0)
                .map_or(f64::INFINITY, |x| x / (mult * self.mult));
            let (energy, rate) = if self.kind == Kind::Ailment {
                let Some(event) = energy::ailment(calc, data, env.global, c, self.of.data, cap)?
                else {
                    continue;
                };
                event
            } else {
                energy::hit(
                    calc,
                    env.global,
                    c,
                    self.of.data,
                    self.kind == Kind::Crit,
                    cap,
                )?
            };
            let per_hit = energy::rounded(energy, mult * self.mult);
            let trigger = if per_hit > 0.0 {
                rate / (self.maximum / per_hit - 1e-9).ceil()
            } else {
                0.0
            };
            if trigger > best_rate || best.is_none() {
                best = Some(Event {
                    energy,
                    rate,
                    source: Some(i),
                    mult,
                });
                best_rate = trigger;
            }
        }
        Ok(best)
    }
}

fn averages(calc: &Calc, meta: &Meta, skills: &[&Skill], energy: f64) -> Step<(f64, f64)> {
    let chance = |key| -> Step<f64> {
        Ok(min(
            calc.sum(meta.of.mods, BASE, Some(meta.of.cfg), &[key])?,
            100.0,
        ) / 100.0)
    };
    let refund = chance(n::ENERGY_REFUND_CHANCE)?;
    let half = chance(n::ENERGY_CONSUME_HALF_CHANCE)?;
    reduce(
        skills.iter().map(|skill| energy::socketed(calc, skill)),
        refund,
        half,
        meta.maximum,
        energy,
        meta.capacity.is_some(),
    )
}

// CT 492-521. Accumulate collisions as they occur, then traverse each
// finished table in LuaJIT next order, including for the final two sums.
pub(super) fn reduce(
    costs: impl Iterator<Item = Step<f64>>,
    refund: f64,
    half: f64,
    maximum: f64,
    energy: f64,
    keep: bool,
) -> Step<(f64, f64)> {
    let mut refunds = table::Refunds::initial();
    if refund > 0.0 || half > 0.0 {
        for cost in costs {
            let cost = cost?;
            let outcomes = [
                (0.0, (1.0 - half) * (1.0 - refund)),
                (cost / 2.0, half * (1.0 - refund) + (1.0 - half) * refund),
                (cost * 3.0 / 4.0, half * refund),
            ];
            let mut next = table::Refunds::default();
            for (amount, prob) in refunds.pairs() {
                for (saved, p) in outcomes {
                    if p > 0.0 {
                        next.add(amount + saved, prob * p)?;
                    }
                }
            }
            refunds = next;
        }
    }
    let (mut events, mut cost) = (0.0, 0.0);
    for (saved, p) in refunds.pairs() {
        let needed = (maximum - saved) / energy;
        events += p * if keep { needed } else { (needed - 1e-9).ceil() };
        cost += p * (maximum - saved);
    }
    Ok((events, cost))
}

pub(super) fn handle(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    sources: &mut impl Sources,
) -> Step<Decision> {
    let (id, instance) = env
        .support
        .as_ref()
        .ok_or(Refuse::Unsupported("unknown trigger id"))?;
    // Six gems have no entry in metaGemConfigs. CT 1213 assumes self-cast for them.
    let Some(kind) = config(id) else {
        return env.self_cast(calc);
    };
    let main = env.main();
    let Some(skill) = env.skills[..env.active]
        .iter()
        .find(|s| s.types.meta.truthy() && s.group.same(main.group) && s.instance.same(*instance))
    else {
        return env.self_cast(calc);
    };
    let of = skill.of;
    let (maximum, skills) = energy::maximum(calc, env, skill)?;
    if maximum <= 0.0 {
        return env.self_cast(calc);
    }
    let capacity = if skill.types.invocation.truthy() {
        let cap = round(
            number(calc, of.data, f::SKILL_MAX_ENERGY, 0.0)?
                * mod_(calc, of.mods, Some(of.cfg), &[n::MAXIMUM_ENERGY])?,
        );
        if maximum > cap {
            return env.self_cast(calc);
        }
        Some(cap)
    } else {
        None
    };
    let mult = mod_(calc, of.mods, Some(of.cfg), &[n::ENERGY_GENERATED])?;
    let meta = Meta {
        env,
        kind,
        of,
        mult,
        maximum,
        capacity,
    };
    let Some(event) = meta.event(calc, data, sources)? else {
        return env.self_cast(calc);
    };
    let energy = energy::rounded(event.energy, event.mult * mult);
    let rate = if energy * event.rate <= 0.0 {
        if event.source.is_none() {
            return env.self_cast(calc);
        }
        0.0
    } else {
        let (events, cost) = averages(calc, &meta, &skills, energy)?;
        calc.set_out(env.output, f::ENERGY_PER_SECOND, energy * event.rate)?;
        calc.set_out(env.output, f::MAX_ENERGY, maximum)?;
        let mut cap = f64::INFINITY;
        let cooldown = skill_cooldown(calc, data, main.of)?.value;
        if cooldown > 0.0 {
            cap = 1.0 / cooldown;
            calc.set_out(env.output, f::TRIGGER_RATE_CAP, cap)?;
        }
        if let Some(capacity) = capacity {
            let cd = skill_cooldown(calc, data, of)?.value;
            let uses = (capacity / cost + 1e-9).floor();
            if cd > 0.0 && uses / cd < cap {
                cap = uses / cd;
                calc.set_out(env.output, f::TRIGGER_RATE_CAP, cap)?;
            }
        }
        min(event.rate / events, cap)
    };
    calc.set_out(env.output, f::TRIGGER_RATE, rate)?;
    calc.set_out(main.of.data, f::SKILL_TRIGGERED, true)?;
    calc.set_out(main.of.data, f::SKILL_TRIGGER_RATE, rate)?;
    if let Some(i) = event.source {
        calc.set_out(
            main.of.data,
            f::SKILL_TRIGGER_SOURCE_UUID,
            Value::Str(env.skills[i].uuid),
        )?;
    }
    env.add_mods(calc, skill)?;
    Ok(Decision::Trigger(event.source))
}
