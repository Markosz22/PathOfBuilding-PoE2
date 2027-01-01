//! CalcTriggers.lua. The caller handles the gate and provides source calculations.
//! The actor and main skill are live. Discard the overlay on refusal.
use super::cfg::CfgId;
use super::data::Static;
use super::names::{Block, Damage, Field, field as f, name as n};
use super::offence_head::Source;
use super::query::{Calc, Db, FrameId};
use super::tools::{max, min};
use super::{Refuse, Step};
use crate::store::{BASE, Sym, Value};

use std::collections::HashMap;

mod default;
mod energy;
mod meta;
mod shadow;
mod table;

pub(crate) struct Types {
    pub attack: Value,
    pub spell: Value,
    pub melee: Value,
    pub projectile: Value,
    pub meta: Value,
    pub invocation: Value,
    pub proxy: Value,
    pub other: Value,
    pub inbuilt: Value,
    pub triggered: Value,
}

pub(crate) struct Flags {
    pub hit: Value,
    pub fake: Value,
    pub disable: Value,
    pub totem: Value,
    pub trap: Value,
    pub mine: Value,
}

/// One entry of activeSkillList. Use a single identity space for the
/// socket group, srcInstance and each effect's srcInstance. flags and
/// label belong to the stat set selected by env.mode (CT 42, 1135).
pub(crate) struct Skill {
    pub of: Source,
    pub uuid: Sym,
    pub id: String,
    pub gem_id: Option<String>,
    pub mod_source: Value,
    pub group: Value,
    pub instance: Value,
    pub effects: Vec<Value>,
    pub weapon_set: Value,
    pub limited: Value,
    pub cast_time: Value,
    pub trigger_chance: Value,
    pub effect_triggered: Value,
    pub instance_triggered: Value,
    pub types: Types,
    pub flags: Flags,
    pub label: Option<String>,
}

pub(crate) struct Inputs {
    /// An actor's separate main skill may follow the active list.
    pub skills: Vec<Skill>,
    pub active: usize,
    pub main: usize,
    pub player_main_uuid: Sym,
    pub weapon_set: Value,
    pub output: FrameId,
    pub actor: Db,
    pub player: Db,
    pub global: Db,
    /// A fresh cfg with only skillCond.DodgeRolledRecently = true.
    pub dodge_cfg: CfgId,
    pub dual: bool,
    pub average_cooldown: bool,
    pub damage_category: Option<String>,
    pub doom: Option<String>,
    /// triggeredBy.grantedEffect.id and triggeredBy.srcInstance.
    pub support: Option<(String, Value)>,
    /// TriggeredSkillMod payload identity -> row of value.mod.
    pub inner: Vec<(u32, u32)>,
}

/// The four cached scalars are distinct from the output fields. active is
/// CachedSkillData.ActiveSkill, while main_data is Env.player.mainSkill.skillData.
/// All referenced stores and frames belong to the same Calc as the actor.
#[derive(Clone, Copy)]
pub(crate) struct Cached {
    pub speed: Value,
    pub hit_speed: Value,
    pub hit_chance: Value,
    pub crit_chance: Value,
    pub active: Source,
    pub main_data: FrameId,
    pub output: FrameId,
    pub hands: [Option<FrameId>; 2],
    pub martial: Value,
}

impl Cached {
    fn rate(self) -> Value {
        self.hit_speed.or(self.speed)
    }
    fn crit_rate(self) -> Step<f64> {
        Ok(self.rate().or(Value::ZERO).num()? * self.crit_chance.or(Value::ZERO).num()?)
    }
}

fn number(calc: &Calc, frame: FrameId, key: Field, default: f64) -> Step<f64> {
    calc.out(frame, key)?.or(Value::Num(default)).num()
}

#[derive(Clone, Copy)]
enum Comparer {
    Fastest,
    Critical,
    Elemental,
}

impl Comparer {
    fn better(self, calc: &Calc, current: Cached, best: Option<Cached>) -> Step<bool> {
        if let Self::Fastest = self {
            let speed = current.rate();
            return Ok(speed.truthy()
                && match best {
                    Some(other) => speed.num()? > other.rate().or(Value::ZERO).num()?,
                    None => true,
                });
        }
        if let Self::Elemental = self {
            let avg = |key| number(calc, current.output, key, 0.0);
            let sum = avg(f::HIT_AVERAGE[Damage::Fire])?
                + avg(f::HIT_AVERAGE[Damage::Cold])?
                + avg(f::HIT_AVERAGE[Damage::Lightning])?;
            if sum.is_nan() || sum <= 0.0 {
                return Ok(false);
            }
        }
        Ok(match best {
            None => true,
            Some(other) => current.crit_rate()? > other.crit_rate()?,
        })
    }
}

fn alignment(rate: f64, cooldown: f64, chance: f64, free: f64) -> f64 {
    let interval = 1.0 / rate;
    let events = max((cooldown / interval - 1e-9).ceil(), 1.0);
    1.0 / ((events - 1.0) * interval * (1.0 - free) + interval / chance * 100.0)
}

// CT 296-310. A cached nil after a build is different from an input that
// the caller couldn't obtain. The latter must return Err, never Ok(None).
pub(crate) trait Sources {
    fn get(&mut self, index: usize, skill: &Skill, limited: Sym) -> Step<Option<Cached>>;
}

/// The index, when present, is zero-based in Inputs::skills.
#[derive(Debug, PartialEq)]
pub(crate) enum Decision {
    SelfCast,
    Trigger(Option<usize>),
    Plague(Option<usize>),
}

impl Skill {
    fn melee_attack(&self) -> bool {
        self.types.melee.truthy() && self.types.attack.truthy()
    }

    fn triggered(&self, calc: &Calc) -> Step<bool> {
        Ok(calc
            .out(self.of.data, f::SKILL_TRIGGERED_BY_UNIQUE)?
            .truthy()
            || calc.out(self.of.data, f::SKILL_TRIGGERED)?.truthy()
            || self.types.inbuilt.truthy()
            || self.types.triggered.truthy()
            || self.effect_triggered.truthy()
            || self.instance_triggered.truthy())
    }

    fn usable(&self, calc: &Calc, env: &Inputs, allow_triggered: bool) -> Step<bool> {
        let flags = &self.flags;
        let proxy = self.types.other.truthy()
            || self.types.proxy.truthy()
            || flags.totem.truthy()
            || flags.trap.truthy()
            || flags.mine.truthy();
        Ok((allow_triggered || !self.triggered(calc)?)
            && !proxy
            && (!self.weapon_set.truthy() || self.weapon_set.same(env.weapon_set))
            && !flags.disable.truthy()
            && !self.limited.truthy())
    }

    fn hits(&self, fake: bool) -> bool {
        self.flags.hit.truthy() && (fake || !self.flags.fake.truthy())
    }

    fn supported_by(&self, instance: Value) -> bool {
        !self.instance.same(instance) && self.effects.iter().any(|e| e.same(instance))
    }
}

impl Inputs {
    fn main(&self) -> &Skill {
        &self.skills[self.main]
    }

    fn self_cast(&self, calc: &mut Calc) -> Step<Decision> {
        calc.set_out(self.main().of.data, f::SKILL_TRIGGERED, Value::Nil)?;
        Ok(Decision::SelfCast)
    }

    fn add_mods(&self, calc: &mut Calc, skill: &Skill) -> Step {
        use super::names::Name;
        use super::query::{From, Mod, Tags};
        for (payload, _) in
            calc.list(skill.of.mods, Some(skill.of.cfg), &[n::TRIGGERED_SKILL_MOD])?
        {
            let (id, scaled) = match payload {
                Value::Ref(id) => (id, None),
                Value::Scaled(id, x) => (id, Some(x)),
                _ => return Err(Refuse::Raises("invalid TriggeredSkillMod payload")),
            };
            let &(_, index) = self
                .inner
                .iter()
                .find(|(key, _)| *key == id)
                .ok_or(Refuse::Unsupported("missing TriggeredSkillMod row"))?;
            let source = if calc.row(index).source.is_some() {
                From::Row(index)
            } else {
                From::Built(calc.intern(format!("Skill:{}", skill.id).as_bytes()))
            };
            let row = calc.row(index);
            let new = Mod {
                name: Name::find(row.name, &calc.view().text(row.name).bytes),
                kind: row.kind,
                value: scaled.map_or(row.value, Value::Num),
                source,
                flags: row.flags,
                keywords: row.keywords,
                tags: Tags::Of(index),
            };
            calc.new_mod(self.main().of.mods, new)?;
        }
        Ok(())
    }
}

/// CT 296-310. A mode-specific global cache and the optional per-override
/// cache. The callback updates the shared global map in place, including
/// every nested build. Only get() fills the override cache. Add the limited
/// UUID to the inherited limits for this build. Missing inputs must return
/// Err, whereas a successful build can legitimately leave no global entry.
pub(crate) struct SourceCache<F> {
    pub local: Option<HashMap<Sym, Cached>>,
    pub global: HashMap<Sym, Cached>,
    pub calculator: bool,
    pub build: F,
}

impl<F: FnMut(usize, &Skill, Sym, &mut HashMap<Sym, Cached>) -> Step> Sources for SourceCache<F> {
    fn get(&mut self, index: usize, skill: &Skill, limited: Sym) -> Step<Option<Cached>> {
        let uuid = skill.uuid;
        if let Some(c) = self.local.as_ref().and_then(|t| t.get(&uuid)) {
            return Ok(Some(*c));
        }
        if !self.global.contains_key(&uuid) || self.calculator {
            (self.build)(index, skill, limited, &mut self.global)?;
        }
        let cached = self.global.get(&uuid).copied();
        if let (Some(t), Some(c)) = (&mut self.local, cached) {
            t.insert(uuid, c);
        }
        Ok(cached)
    }
}

pub(crate) fn has_trigger_config(id: &str) -> bool {
    default::config(id).is_some()
}

/// Behind the actor/disabled/triggeredBy gate. The main effect has priority
/// even if the skill also has a meta support.
pub(crate) fn dispatch(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    sources: &mut impl Sources,
) -> Step<Decision> {
    match default::config(&env.main().id) {
        Some(config) => config.handle(calc, data, env, sources),
        None => meta::handle(calc, data, env, sources),
    }
}

pub(crate) fn is_living_lightning_skill(skill: &Skill) -> bool {
    matches!(
        skill.gem_id.as_deref(),
        Some("SupportLivingLightningPlayer" | "SupportLivingLightningPlayerTwo")
    )
}

fn lightning(calc: &Calc, out: FrameId) -> Step<bool> {
    let get = |key| number(calc, out, key, 0.0);
    if get(f::HIT_CHANCE)? <= 0.0 {
        return Ok(false);
    }
    let crit = get(f::CRIT_CHANCE)?;
    Ok(
        (crit < 100.0 && get(f::HIT_AVERAGE[Damage::Lightning])? > 0.0)
            || (crit > 0.0 && get(f::CRIT_AVERAGE[Damage::Lightning])? > 0.0),
    )
}

pub(crate) fn can_trigger_living_bolt(
    env: &Inputs,
    skill: &Skill,
    sources: &mut impl Sources,
    calc: &Calc,
) -> Step<bool> {
    if !skill.types.proxy.truthy() {
        return Ok(false);
    }
    for (i, s) in env.skills[..env.active].iter().enumerate() {
        if !s.group.same(skill.group)
            || is_living_lightning_skill(s)
            || !s.supported_by(skill.instance)
            || !s.hits(false)
            || s.flags.disable.truthy()
        {
            continue;
        }
        let Some(c) = sources.get(i, s, env.player_main_uuid)? else {
            continue;
        };
        let attack = s.types.attack.truthy() || (!s.types.spell.truthy() && c.martial.truthy());
        let matches = if attack {
            skill.types.attack
        } else {
            skill.types.spell
        };
        if !calc.out(c.output, f::TRIGGER_RATE)?.same(Value::ZERO) && matches.truthy() {
            for out in [Some(c.output), c.hands[0], c.hands[1]]
                .into_iter()
                .flatten()
            {
                if lightning(calc, out)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
