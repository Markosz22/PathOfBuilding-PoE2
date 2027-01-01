//! Player and enemy effects between requirements and the second keystone pass.
mod apply;
mod effects;
mod inputs;
mod party;
mod rows;
mod shadow;

use super::data::Static;
use super::input::Input;
use super::names::{
    Ailment, Inflicted, Multiplier, Name, Resource, condition as c, field as f, multiplier as m,
    name as n, source,
};
use super::offence_head::Source;
use super::query::{Calc, Db, FrameId, From, Mod, Tags, written};
use super::tools::{max, min, mod_};
use super::{Refuse, Step};
use crate::store::{BASE, FLAG, INC, LIST, MAX, Sym, Value, Var};
pub(crate) use apply::Orders;
use rows::*;

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Buff,
    Guard,
    Warcry,
    Aura,
    AuraDebuff,
    Debuff,
    Curse,
    CurseBuff,
    Link,
}

struct Buff {
    kind: Kind,
    name: Sym,
    rows: Vec<usize>,
    cond: Option<Var>,
    enemy_cond: Option<Var>,
    allow_totem: bool,
    active: bool,
    not_player: bool,
    allies: bool,
    stack: Option<Name>,
    limit: Value,
    limit_var: Option<Name>,
    stack_row: usize,
    affected: Sym,
    self_cast: Sym,
    effect: Name,
    magnitude: Name,
    empowered: Name,
    empowers: Name,
    vaal: Option<Sym>,
    molten: bool,
    totem_name: Sym,
    priority: f64,
    slot: f64,
    socket: usize,
    equipment: bool,
}

#[derive(Clone, Copy, Debug)]
struct Flags {
    buff: Value,
    debuff: Value,
    totem: Value,
}

struct Skill {
    of: Source,
    name: Sym,
    cfg_name: Option<Sym>,
    disabled: bool,
    herald: bool,
    aura: bool,
    affects_enemies: bool,
    remnants: bool,
    totem: bool,
    mark: Value,
    triggered: bool,
    attack: bool,
    damage: bool,
    combustion: bool,
    minion: bool,
    minion_skills: bool,
    spectre: bool,
    cached: bool,
    stages: Option<[Name; 2]>,
    flags: Flags,
    list: Vec<Buff>,
    flame: Option<Buff>,
}

struct Payload {
    id: u32,
    row: usize,
    only_allies: bool,
    not_buff: bool,
}

/// Snapshot-local IDs, bound once. Work is never fed back into a new candidate.
pub(crate) struct Inputs {
    global: Db,
    player: Db,
    enemy: Db,
    output: FrameId,
    buffs: bool,
    skills: Vec<Skill>,
    main: usize,
    effective: bool,
    combat: bool,
    minion: bool,
    party: Vec<party::Ally>,
    export: bool,
    rows: Vec<Template>,
    tags: Vec<Value>,
    payloads: Vec<Payload>,
    // The slot table is indexed by names with spaces, like "Ring 2".
    ring: [f64; 3],
    combustion: usize,
    impale: usize,
    affected: Option<Vec<Db>>,
}

#[derive(Default)]
struct Group {
    name: Sym,
    items: Vec<Item>,
    not_buff: bool,
}
#[derive(Default)]
struct Groups {
    lists: Vec<Group>,
    used: usize,
}
impl Groups {
    fn new_group(&mut self, name: Sym) -> &mut Group {
        if self.used == self.lists.len() {
            self.lists.push(Group::default());
        }
        let g = &mut self.lists[self.used];
        self.used += 1;
        g.items.clear();
        g.name = name;
        g.not_buff = false;
        g
    }
    fn group(&mut self, name: Sym) -> &mut Group {
        if let Some(i) = self.all().iter().position(|g| g.name == name) {
            return &mut self.lists[i];
        }
        self.new_group(name)
    }
    fn all(&self) -> &[Group] {
        &self.lists[..self.used]
    }
}

#[derive(Clone, Copy)]
struct Curse {
    name: Sym,
    mark: Value,
    ignore: bool,
    socket: Value,
    priority: f64,
    buff: bool,
}

#[derive(Default)]
pub(crate) struct Work {
    heralds: Vec<Sym>,
    auras: Vec<Sym>,
    buffs: Groups,
    debuffs: Groups,
    guards: Groups,
    curse_rows: Groups,
    curses: Vec<Curse>,
    flags: Vec<Flags>,
    tags: Vec<Value>,
    warcries: Vec<Sym>,
    guard_keys: Vec<(Sym, bool, bool)>,
    temp: Vec<Item>,
    extra: Vec<Item>,
    slots: Vec<usize>,
    marks: Vec<usize>,
    selected: Vec<usize>,
    written: Vec<(u32, Item)>,
}

pub(super) fn increment(calc: &mut Calc, db: Db, key: Multiplier) -> Step {
    let count = calc.multiplier(db, key)?.or(Value::ZERO).num()?;
    calc.set_multiplier(db, key, count + 1.0)
}

// getSkillBuffs returns the original list followed by at most one extra
// buff. The generated modifier's fixed fields bind once with the skill.
fn purple(calc: &Calc, enabled: bool, skill: &Skill) -> Step<Option<(f64, Value)>> {
    if !enabled || !skill.remnants || skill.disabled {
        return Ok(None);
    }
    let db = skill.of.mods;
    let cfg = Some(skill.of.cfg);
    let base = calc.sum(db, BASE, cfg, &[n::BREACH_FLAME_CHAOS_GAIN])?;
    if base <= 0.0
        || calc
            .flag(
                db,
                cfg,
                &[n::BREACH_FLAME_ONLY_RED, n::BREACH_FLAME_ONLY_BLUE],
            )?
            .truthy()
    {
        return Ok(None);
    }
    let stacks = calc.sum(db, BASE, cfg, &[n::MULTIPLIER_PURPLE_FLAMES_COUNT])?;
    if stacks <= 0.0 {
        return Ok(None);
    }
    let allies = calc.flag(db, cfg, &[n::REMNANTS_AFFECT_ALLIES])?;
    let effect = mod_(calc, db, cfg, &[n::REMNANT_EFFECT])?;
    let double = !allies.truthy()
        && calc
            .flag(db, cfg, &[n::BREACH_FLAME_EFFECT_DOUBLED])?
            .truthy();
    let gain = (base * effect * if double { 2.0 } else { 1.0 }).floor() * stacks;
    Ok((gain > 0.0).then_some((gain, allies)))
}

// CP 2253-2290 in the pin.
fn prelude(calc: &mut Calc, env: &Inputs, work: &mut Work) -> Step {
    let db = env.global;
    work.heralds.clear();
    work.auras.clear();
    if env.buffs {
        for s in &env.skills {
            if s.herald && !s.cfg_name.is_some_and(|x| work.heralds.contains(&x)) {
                work.heralds
                    .push(s.cfg_name.ok_or(Refuse::Raises("nil Herald name"))?);
                increment(calc, db, m::HERALD)?;
                calc.set_condition(db, c::AFFECTED_BY_HERALD, true)?;
            } else if s.aura
                && !s.affects_enemies
                && !calc
                    .out(s.of.data, f::SKILL_AURA_CANNOT_AFFECT_SELF)?
                    .truthy()
                && !s.cfg_name.is_some_and(|x| work.auras.contains(&x))
            {
                work.auras
                    .push(s.cfg_name.ok_or(Refuse::Raises("nil Aura name"))?);
                increment(calc, db, m::AURA_AFFECTING_SELF)?;
            }
        }
    }
    if calc
        .flag(db, None, &[n::CONDITION_ON_CONSECRATED_GROUND])?
        .truthy()
    {
        let effect = 1.0 + calc.sum(db, INC, None, &[n::CONSECRATED_GROUND_EFFECT])? / 100.0;
        let from = From::Text(source::CONSECRATED_GROUND);
        calc.new_mod(
            db,
            Mod::new(n::REGEN_PERCENT[Resource::Life], BASE, 5.0 * effect, from),
        )?;
        calc.new_mod(
            db,
            Mod::new(n::CURSE_EFFECT_ON_SELF, INC, -50.0 * effect, from),
        )?;
    }
    if calc
        .flag(db, None, &[n::MANA_APPLIES_TO_SHOCK_EFFECT])?
        .truthy()
    {
        let mult = calc
            .max(db, None, &[n::IMPROVED_MANA_APPLIES_TO_SHOCK_EFFECT])?
            .or(100.0.into())
            .num()?
            / 100.0;
        for (_, id) in calc.tabulate(db, Some(INC), None, &[n::MANA])? {
            let row = calc.row(id);
            let mut new = Mod::new(
                n::ENEMY_AILMENT_MAGNITUDE[Ailment::Shock],
                INC,
                (row.value.num()? * mult).floor(),
                From::Row(id),
            );
            new.flags = row.flags;
            new.keywords = row.keywords;
            new.tags = Tags::Converted {
                row: id,
                multiplier: mult,
                minion_mods: false,
            };
            calc.new_mod(db, new)?;
        }
    }
    if calc
        .flag(db, None, &[n::MANA_REGEN_APPLIES_TO_RAGE_REGEN])?
        .truthy()
    {
        for (_, id) in calc.tabulate(db, Some(INC), None, &[n::REGEN[Resource::Mana]])? {
            let row = calc.row(id);
            let mut new = Mod::new(n::REGEN[Resource::Rage], INC, row.value, From::Row(id));
            new.flags = row.flags;
            new.keywords = row.keywords;
            new.tags = Tags::Of(id);
            calc.new_mod(db, new)?;
        }
    }
    Ok(())
}

// CP 2253-3535. Recovery and charges belong to the caller. Pass in the
// orders bound on the unchanged snapshot, and reuse Work across candidates.
fn before(calc: &mut Calc, data: &Static, env: &Inputs, w: &mut Work) -> Step {
    prelude(calc, env, w)?;
    effects::collect(calc, data, env, w)?;
    party::buffs(calc, env, w)
}
/// Until every buff has its key. `rest` is CP 3234-3242.
fn known(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    w: &mut Work,
    rest: impl FnOnce(&mut Calc) -> Step,
) -> Step {
    before(calc, data, env, w)?;
    rest(calc)?;
    apply::select(calc, env, w)
}
pub(crate) fn perform(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    w: &mut Work,
    orders: &Orders,
    rest: impl FnOnce(&mut Calc) -> Step,
) -> Step {
    known(calc, data, env, w, rest)?;
    apply::apply(calc, env, w, orders)
}
/// The orders of the unchanged snapshot from the keys in `words`
pub(crate) fn bind(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    words: &mut Input,
    rest: impl FnOnce(&mut Calc) -> Step,
) -> Step<Orders> {
    let w = &mut Work::default();
    known(calc, data, env, w, rest)?;
    words.buff_orders(w)
}
