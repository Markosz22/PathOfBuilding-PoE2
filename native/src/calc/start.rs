//! What calcs.perform does before the buffs, CalcPerform 1429-2251 at the pin:
//! keystones, item effects, flasks, charms, conditions, attributes and
//! requirements of the player, and in closing.rs what it does after them.
//! Minions are refused.
mod attributes;
mod charges;
mod closing;
mod flasks;
mod gear;
mod inputs;
mod misc;
mod requirements;
mod rows;
mod shadow;
mod skills;

use super::cfg::CfgId;
use super::data::Static;
use super::defence::{Branches, Own};
use super::names::{
    Attribute, Aura, Damage, Field, Hand, Lasting, Name, Resource, Slot, Weapon, condition as c,
    field as f, multiplier as m, name as n, source,
};
use super::query::{Calc, Db, FrameId, From, Mod};
use super::tools::{max, min, mod_, round, round_to, val};
use super::{Refuse, Step};
use crate::store::{
    self, BASE, Body, FLAG, INC, LIST, MAX, MAX_NAMES, MORE, NONE, OVERRIDE, Rows, Sym, Value,
};
use closing::{Closing, Made, calc_override};
pub(crate) use closing::{between, closing};
pub(crate) use flasks::{Orders, recovery};
use rows::*;

/// A table value of a LIST modifier
struct Payload {
    id: u32,
    /// The arena row of `value.mod`
    row: Option<u32>,
}

/// One entry of env.spec.tree.keystoneMap
struct Keystone {
    name: Sym,
    rows: Vec<u32>,
}

/// A value of AbyssalWastingImpliesCondition
struct Wasting {
    id: u32,
    name: Name,
    condition: Name,
    enemy: bool,
}

/// Rows with tags that NewMod gets here. Only their value changes.
struct Tagged {
    shocked_ground: u32,
    /// Multiplier:SummonedMinion and Multiplier:MinionPresenceCount
    summoned: [u32; 2],
    bear_armour: u32,
}

/// Everything that a passive node cannot change, bound once per snapshot.
/// Both outputs have to be packed empty and every skillModList empty with
/// baseSkillModList as its parent, because Lua makes them new (1441, 1450).
pub(crate) struct Inputs {
    /// env.modDB
    global: Db,
    /// env.player.modDB
    player: Db,
    /// env.enemyDB
    enemy: Db,
    /// The stores of an actor and of its enemy: env.player, then env.enemy
    sides: [[Db; 2]; 2],
    output: FrameId,
    enemy_output: FrameId,
    /// `{ source = "Skill" }` and `{ actor = "player" }`
    skill_source: CfgId,
    player_cfg: CfgId,
    combat: bool,
    effective: bool,
    buffs: bool,
    /// env.buildBreakdown
    breakdown: bool,
    minion: bool,
    /// What a party member has if it gives you as much, else nil
    party_fortification: Value,
    party_endurance: Value,
    /// Necromantic Talisman takes the amulet off.
    talisman: bool,
    /// Two flasks or charms without an order between them, which `pairs` decides
    tied: bool,
    /// By symbol, whether a text of the base has "tree" in it
    tree: Vec<bool>,
    keystones: Vec<Keystone>,
    payloads: Vec<Payload>,
    wasting: Vec<Wasting>,
    tagged: Tagged,
    skills: skills::Skills,
    templates: Vec<Template>,
    gear: gear::Gear,
    flasks: flasks::Flasks,
    charms: flasks::Charms,
    actor: attributes::Actor,
    needs: Vec<requirements::Need>,
    closing: Closing,
}

impl Inputs {
    /// The skillData of each skill
    pub(crate) fn skill_data(&self) -> impl Iterator<Item = FrameId> {
        self.skills.list.iter().map(|skill| skill.data)
    }
}

/// Memory that candidates reuse, and what later parts of calcs.perform read.
#[derive(Default)]
pub(crate) struct Work {
    /// The keys of env.keystonesAdded
    pub(crate) keystones: Vec<Sym>,
    /// Arena rows that got another source from modLib.setSource as the `mod` of a
    /// table. Tables can share it, so the row counts and not the table.
    pub(crate) sourced: Vec<(u32, Option<store::Source>)>,
    /// The keys of appliedEnemyModifiers of env.player and env.enemy, as arena rows
    pub(crate) applied: [Vec<u32>; 2],
    /// hasGuaranteedBonechill
    pub(crate) guaranteed_bonechill: bool,
    /// Skills with the infoTrigger "Saviour"
    pub(crate) saviour: Vec<usize>,
    /// Position in requirementsTable of output.ReqStrItem and so on
    pub(crate) required: [Option<usize>; 3],
    /// decayInflicted and decayRemoved of the main skill
    pub(crate) main_decay: Option<[f64; 2]>,
    /// Both by grantedEffect.id
    decays: Vec<(Sym, f64, f64)>,
    flask: flasks::Effects,
    groups: flasks::Groups,
    found: Rows,
}

impl Work {
    fn clear(&mut self) {
        self.keystones.clear();
        self.sourced.clear();
        self.applied.iter_mut().for_each(Vec::clear);
        self.guaranteed_bonechill = false;
        self.saviour.clear();
        self.required = [None; 3];
    }
    /// `mod.source` of an arena row that is the `mod` of a table
    fn source<'a>(&'a self, calc: &'a Calc, row: u32) -> &'a Option<store::Source> {
        let new = self.sourced.iter().rev().find(|(own, _)| *own == row);
        new.map_or_else(|| &calc.row(row).source, |(_, source)| source)
    }
    /// Lua changes the table itself, also where an enemy already has it.
    fn set_source(&mut self, calc: &Calc, row: u32, source: &Option<store::Source>) -> Step {
        let full = |source: &Option<store::Source>| source.as_ref().map(|source| source.full);
        if full(self.source(calc, row)) == full(source) {
            return Ok(());
        }
        if self.applied.iter().any(|applied| applied.contains(&row)) {
            return Err(Refuse::Unsupported("new source of an applied modifier"));
        }
        self.sourced.push((row, source.clone()));
        Ok(())
    }
}

impl Inputs {
    /// The arena row of `value.mod`. A candidate can bring a table of its own,
    /// which has to be in these inputs too.
    fn payload(&self, value: Value) -> Step<Option<u32>> {
        let Value::Ref(id) = value else {
            return Ok(None);
        };
        let at = self.payloads.binary_search_by_key(&id, |p| p.id);
        let at = at.map_err(|_| Refuse::Unsupported("table that the inputs lack"))?;
        Ok(self.payloads[at].row)
    }
    /// `source:lower():match("tree")`
    fn is_tree(&self, calc: &Calc, source: Sym) -> bool {
        match self.tree.get(source as usize) {
            Some(&tree) => tree,
            None => has_tree(&calc.view().text(source).bytes),
        }
    }
}

fn has_tree(text: &[u8]) -> bool {
    text.windows(4)
        .any(|part| part.eq_ignore_ascii_case(b"tree"))
}

/// Whether no query of these names and this type can find a row. It counts as
/// a read. `HasMod` and `Tabulate` have no such shortcut of their own.
fn lacks(calc: &Calc, db: Db, kind: Sym, name: Name) -> bool {
    let name = calc.binding.name(name);
    if let Some(reads) = calc.reads {
        reads.names.mark(name);
    }
    calc.view().lacks(db.0, name, kind)
}

/// `Tabulate(kind, nil, name)` into memory that is used again
fn tabulate(calc: &Calc, db: Db, kind: Option<Sym>, name: Name, out: &mut Rows) -> Step {
    out.clear();
    let mut list = [NONE; MAX_NAMES];
    list[0] = calc.binding.name(name);
    let names = store::Names { count: 1, list };
    Ok(calc.engine(None).tabulate(db.0, kind, &names, out)?)
}

fn add_row(calc: &mut Calc, db: Db, row: store::Row) -> Step<u32> {
    Ok(calc.over.write_row(calc.base, db.0, row, false)?)
}

fn flag(calc: &Calc, db: Db, cfg: Option<CfgId>, name: Name) -> Step<bool> {
    Ok(calc.flag(db, cfg, &[name])?.truthy())
}

/// `x or 0`
fn or_zero(value: Value) -> Step<f64> {
    value.or(Value::ZERO).num()
}

/// CP 347-358. Runs at 1437, 2120 and, by the caller, at 3538.
pub(crate) fn merge_keystones(calc: &mut Calc, env: &Inputs, work: &mut Work) -> Step {
    let db = env.global;
    let mut found = std::mem::take(&mut work.found);
    tabulate(calc, db, Some(LIST), n::KEYSTONE, &mut found)?;
    for &(value, id) in &found {
        let Value::Str(name) = value else {
            continue;
        };
        let known = env.keystones.binary_search_by_key(&name, |k| k.name);
        let Ok(at) = known else {
            continue;
        };
        if work.keystones.contains(&name) {
            continue;
        }
        work.keystones.push(name);
        let own = calc.row(id).source.clone();
        // Lua's fromTree is true for everything that is not from the tree.
        let source = own.filter(|source| !env.is_tree(calc, source.full));
        for &row in &env.keystones[at].rows {
            let mut row = calc.row(row).clone();
            if source.is_some() {
                row.source.clone_from(&source);
                if let Some(inner) = env.payload(row.value)? {
                    work.set_source(calc, inner, &source)?;
                }
            }
            add_row(calc, db, row)?;
        }
    }
    work.found = found;
    Ok(())
}

/// Whether the answer of a query for these rows is the same with any output
/// table. The first mergeKeystones still sees the outputs of the calculation
/// before, which no candidate can know.
fn ignores_outputs(calc: &Calc, db: Db, name: Sym, depth: usize) -> bool {
    let view = calc.view();
    let mut at = Some(db.0);
    while let Some(id) = at {
        for &row in view.rows(id, name) {
            for tag in view.row(row).tags.iter() {
                let known = match &tag.body {
                    Body::Condition(vars) => {
                        let mut vars = vars.all().iter();
                        depth < 8 && vars.all(|var| ignores_outputs(calc, db, var.name, depth + 1))
                    }
                    Body::Multiplier(_)
                    | Body::MultiplierThreshold(_)
                    | Body::PerStat(_)
                    | Body::PercentStat(_)
                    | Body::StatThreshold(_)
                    | Body::DistanceRamp(_)
                    | Body::Limit(..)
                    | Body::ActorCondition(..) => false,
                    _ => true,
                };
                if !known {
                    return false;
                }
            }
        }
        at = calc.base.stores[id as usize].parent;
    }
    true
}

/// CP 766-781 with an empty cache
fn apply_enemy_modifiers(calc: &mut Calc, env: &Inputs, work: &mut Work, side: usize) -> Step {
    let [db, enemy] = env.sides[side];
    let mut found = std::mem::take(&mut work.found);
    tabulate(calc, db, None, n::ENEMY_MODIFIER, &mut found)?;
    for &(value, id) in &found {
        match value {
            Value::Ref(_) => {}
            Value::Nil | Value::False => continue,
            Value::Scaled(..) => return Err(Refuse::Unsupported("scaled enemy modifier")),
            _ => return Err(Refuse::Raises("enemy modifier without a table")),
        }
        let Some(nested) = env.payload(value)? else {
            continue;
        };
        if work.applied[side].contains(&nested) {
            continue;
        }
        let mut row = calc.row(nested).clone();
        row.source.clone_from(work.source(calc, nested));
        if row.source.is_none() {
            row.source.clone_from(&calc.row(id).source);
            work.set_source(calc, nested, &row.source)?;
        }
        if let Some(inner) = env.payload(row.value)? {
            work.set_source(calc, inner, &row.source)?;
        }
        add_row(calc, enemy, row)?;
        work.applied[side].push(nested);
    }
    work.found = found;
    Ok(())
}

/// CP 1429-1512
fn opening(calc: &mut Calc, env: &Inputs, work: &mut Work) -> Step {
    let db = env.global;
    if env.minion {
        return Err(Refuse::Unsupported("start with env.minion"));
    }
    if env.talisman {
        return Err(Refuse::Unsupported("Necromantic Talisman"));
    }
    if env.tied {
        return Err(Refuse::Unsupported("flasks or charms in the same slot"));
    }
    if !ignores_outputs(calc, db, calc.binding.name(n::KEYSTONE), 0) {
        return Err(Refuse::Unsupported("keystone that reads earlier outputs"));
    }
    merge_keystones(calc, env, work)?;
    if flag(calc, db, None, n::ALCHEMISTS_GENIUS)? {
        let effect = 1.0 + calc.sum(db, INC, None, &[n::BUFF_EFFECT_ON_SELF])? / 100.0;
        let from = From::Text(source::ALCHEMISTS_GENIUS);
        let value = (10.0 * effect).floor();
        calc.new_mod(db, Mod::new(n::FLASK_EFFECT, INC, value, from))?;
        let value = (20.0 * effect).floor();
        calc.new_mod(db, Mod::new(n::FLASK_CHARGES_GAINED, INC, value, from))?;
    }
    if flag(calc, db, None, n::CONDITION_BANNER_PLANTED)? {
        let most = calc.sum(db, BASE, None, &[n::MAXIMUM_VALOUR])?;
        let stacks = calc.sum(db, BASE, None, &[n::MULTIPLIER_VALOUR_STACKS])?;
        let from = From::Text(source::BASE);
        let new = Mod::new(n::MULTIPLIER_BANNER_VALOUR, BASE, min(stacks, most), from);
        calc.new_mod(db, new)?;
    }
    if flag(calc, db, None, n::CRY_WOLF_MINIMUM_POWER)?
        && calc.sum(db, BASE, None, &[n::WARCRY_POWER])? < 10.0
    {
        let from = From::Text(source::MINIMUM_WARCRY_POWER_FROM_CRY_WOLF);
        calc.new_mod(db, Mod::new(n::WARCRY_POWER, OVERRIDE, 10.0, from))?;
    }
    if flag(calc, db, None, n::WARCRY_INFINITE_POWER)? {
        let from = From::Text(source::WARCRIES_HAVE_INFINITE_POWER);
        calc.new_mod(db, Mod::new(n::WARCRY_POWER, OVERRIDE, 999_999.0, from))?;
    }
    let mut power = calc.override_(db, None, &[n::WARCRY_POWER])?;
    if !power.truthy() {
        power = calc.sum(db, BASE, None, &[n::WARCRY_POWER])?.into();
    }
    calc.set_out(env.output, f::WARCRY_POWER, power)?;
    calc.set_multiplier(db, m::WARCRY_POWER, power)?;
    for side in 0..2 {
        apply_enemy_modifiers(calc, env, work, side)?;
    }
    let cfg = Some(env.skills.main().cfg);
    if flag(calc, env.enemy, cfg, n::ABYSSAL_WASTED)? {
        for (value, _) in calc.list(db, None, &[n::ABYSSAL_WASTING_IMPLIES_CONDITION])? {
            let Value::Ref(id) = value else {
                return Err(Refuse::Unsupported("Abyssal Wasting without a table"));
            };
            let implied = env.wasting.iter().find(|w| w.id == id);
            let implied = implied.ok_or(Refuse::Unsupported("unbound Abyssal Wasting"))?;
            let to = if implied.enemy { env.enemy } else { db };
            let from = From::Text(source::ABYSSAL_WASTING);
            calc.new_mod(to, Mod::new(implied.name, FLAG, true, from))?;
            calc.new_mod(to, Mod::new(implied.condition, FLAG, true, from))?;
        }
    }
    Ok(())
}

/// CP 1429-2251. The caller has reset the overlay. After a refusal it has to
/// reset it again and to discard Work.
pub(crate) fn perform(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    work: &mut Work,
    orders: &Orders,
) -> Step {
    work.clear();
    opening(calc, env, work)?;
    skills::skills(calc, data, env, work)?;
    gear::gear(calc, env, orders)?;
    flasks::prepare(calc, env, work)?;
    if env.combat {
        flasks::merge_flasks(calc, env, work, orders, false)?;
        flasks::merge_charms(calc, env, work, orders)?;
        merge_keystones(calc, env, work)?;
    }
    attributes::attributes(calc, data, env)?;
    requirements::requirements(calc, env, work)
}
