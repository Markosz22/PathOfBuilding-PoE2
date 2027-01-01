//! Flasks and charms, CalcPerform 1818-2116 at the pin, without minions.
//!
//! mergeFlasks collects modifiers per key and adds them in the order of
//! `pairs`. The unchanged build tells this order for the keys that it has, in
//! the order that they were added. Other keys are refused.
use super::*;

pub(super) struct Flask {
    /// item.name
    pub(super) name: Sym,
    /// `"Using"..baseName:gsub("%s+", "")`
    pub(super) using: Sym,
    pub(super) life: Option<Flowing>,
    pub(super) mana: Option<Flowing>,
    /// `flaskData.manaTotal ~= 0`
    pub(super) active: bool,
    pub(super) duration: Value,
    /// flaskData.instantPerc
    pub(super) instant: Value,
    pub(super) effect: Effect,
}

/// What lifeBase, lifeTotal and lifeEffectNotRemoved are, or those of mana
#[derive(Clone, Copy)]
pub(super) struct Flowing {
    pub(super) base: Value,
    pub(super) total: Value,
    pub(super) not_removed: bool,
}

/// calcFlaskMods and calcCharmMods for one item
pub(super) struct Effect {
    /// flaskData.effectInc or charmData.effectInc
    pub(super) inc: f64,
    /// Whether the effect of magic items counts
    pub(super) magic: bool,
    /// The keys with templates: item.baseName with buffModList, then the title
    /// or the joined parameters with modList. An empty list is left out.
    pub(super) lists: Vec<(Sym, Vec<usize>)>,
}

/// How the numbers of a created recovery modifier are rounded
#[derive(Clone, Copy)]
pub(super) struct Rounding {
    /// `10 ^ highPrecisionMods[name].BASE`
    pub(super) power: Option<f64>,
    /// `10 ^ defaultHighPrecision`
    pub(super) fractional: f64,
}

pub(super) struct Flasks {
    /// In orderedFlasks' order, which must not depend on `pairs`
    pub(super) list: Vec<Flask>,
    /// By [`RECOVERED`]
    pub(super) rounding: [Rounding; 4],
    /// The keys of the two recovery groups
    pub(super) keys: [Sym; 2],
}

pub(super) struct Charm {
    pub(super) using: Sym,
    pub(super) effect: Effect,
}

pub(super) struct Charms {
    pub(super) list: Vec<Charm>,
    /// The number of keys of env.equippedCharms
    pub(super) equipped: f64,
}

/// The resources that a flask can recover
const RECOVERED: [Resource; 4] = [
    Resource::Life,
    Resource::Mana,
    Resource::EnergyShield,
    Resource::Ward,
];

/// The locals that both runs of mergeFlasks see
#[derive(Default)]
pub(super) struct Effects {
    inc: f64,
    magic: f64,
    duration: f64,
    rate: f64,
    charm: f64,
    magic_charm: f64,
    charm_limit: f64,
}

/// Keys in the order that they were added and the order of `pairs` over them
pub(crate) struct Order {
    keys: Vec<Sym>,
    order: Vec<usize>,
}

impl Order {
    pub(super) fn new(keys: Vec<Sym>, pairs: &[Sym]) -> Step<Order> {
        let at = |key: &Sym| keys.iter().position(|own| own == key);
        let order: Vec<usize> = pairs.iter().filter_map(at).collect();
        let mut once = order.clone();
        once.sort_unstable();
        once.dedup();
        if once.len() != keys.len() || order.len() != pairs.len() {
            return Err(Refuse::Unsupported("order of other keys"));
        }
        Ok(Order { keys, order })
    }
    /// None for a single key
    pub(super) fn find(
        orders: &[Order],
        keys: impl ExactSizeIterator<Item = Sym> + Clone,
    ) -> Step<Option<&Order>> {
        if keys.len() < 2 {
            return Ok(None);
        }
        let own = |order: &&Order| keys.clone().eq(order.keys.iter().copied());
        let found = orders.iter().find(own);
        let found = found.ok_or(Refuse::Unsupported("other keys than the unchanged build"))?;
        Ok(Some(found))
    }
    pub(super) fn at(order: Option<&Order>, at: usize) -> usize {
        order.map_or(at, |order| order.order[at])
    }
}

/// The orders of `pairs` in the unchanged build. Each list can have an order
/// for several sets of keys, such as one for every number of charms.
pub(crate) struct Orders {
    pub(super) flasks: Vec<Order>,
    pub(super) charms: Vec<Order>,
    pub(super) recovery: Vec<Order>,
    /// legacyCountByName
    pub(super) legacies: Vec<Order>,
}

#[derive(Default)]
pub(super) struct Groups {
    used: usize,
    lists: Vec<(Sym, Vec<Item>)>,
}

impl Groups {
    fn of(&mut self, key: Sym) -> &mut Vec<Item> {
        let known = self.lists[..self.used].iter().position(|own| own.0 == key);
        let at = known.unwrap_or_else(|| {
            if self.used == self.lists.len() {
                self.lists.push((key, Vec::new()));
            }
            self.lists[self.used].0 = key;
            self.lists[self.used].1.clear();
            self.used += 1;
            self.used - 1
        });
        &mut self.lists[at].1
    }
    fn add(&mut self, env: &Inputs, effect: &Effect, inc: f64) -> Step {
        let scale = 1.0 + inc / 100.0;
        for (key, list) in &effect.lists {
            let dest = self.of(*key);
            for &at in list {
                let template = &env.templates[at];
                let item = template.scaled(at, template.value, scale)?;
                merge(&env.templates, dest, item, template.list)?;
            }
        }
        Ok(())
    }
    /// AddList for every key, in the order of `pairs`
    fn write(&self, calc: &mut Calc, env: &Inputs, orders: &[Order]) -> Step {
        let lists = &self.lists[..self.used];
        let order = Order::find(orders, lists.iter().map(|own| own.0))?;
        for at in 0..lists.len() {
            for &item in &lists[Order::at(order, at)].1 {
                let row = env.templates[item.template].row(calc, item);
                add_row(calc, env.global, row)?;
            }
        }
        Ok(())
    }
}

/// CP 1818-1841 and 2011-2022
pub(super) fn prepare(calc: &mut Calc, env: &Inputs, work: &mut Work) -> Step {
    let db = env.global;
    let player = Some(env.player_cfg);
    let own = &mut work.flask;
    own.inc = calc.sum(db, INC, player, &[n::FLASK_EFFECT])?;
    own.magic = calc.sum(db, INC, player, &[n::MAGIC_UTILITY_FLASK_EFFECT])?;
    own.rate = calc.sum(db, INC, None, &[n::FLASK_RECOVERY_RATE])?;
    own.duration = calc.sum(db, INC, None, &[n::FLASK_DURATION])?;
    if env.breakdown {
        let all = calc.sum(db, BASE, None, &[n::FLASK_CHARGES_GENERATED])?;
        let utility = calc.sum(db, BASE, None, &[n::UTILITY_FLASK_CHARGES_GENERATED])?;
        let life = calc.sum(db, BASE, None, &[n::LIFE_FLASK_CHARGES_GENERATED])?;
        let mana = calc.sum(db, BASE, None, &[n::MANA_FLASK_CHARGES_GENERATED])?;
        calc.set_out(env.output, f::FLASK_EFFECT, own.inc)?;
        calc.set_out(env.output, f::FLASK_CHARGE_GEN, all)?;
        calc.set_out(env.output, f::LIFE_FLASK_CHARGE_GEN, all + life)?;
        calc.set_out(env.output, f::MANA_FLASK_CHARGE_GEN, all + mana)?;
        calc.set_out(env.output, f::UTILITY_FLASK_CHARGE_GEN, all + utility)?;
    }
    let fixed = calc.override_(db, None, &[n::CHARM_LIMIT])?;
    let limit = if fixed.truthy() {
        fixed.num()?
    } else {
        calc.sum(db, BASE, None, &[n::CHARM_LIMIT])?
    };
    own.charm_limit = min(limit, 6.0);
    calc.set_out(env.output, f::CHARM_LIMIT, own.charm_limit)?;
    let empty = max(0.0, own.charm_limit - env.charms.equipped);
    calc.set_out(env.output, f::EMPTY_CHARMS, empty)?;
    own.charm = calc.sum(db, INC, player, &[n::CHARM_EFFECT])?;
    own.magic_charm = calc.sum(db, INC, player, &[n::MAGIC_CHARM_EFFECT])?;
    if env.breakdown {
        calc.set_out(env.output, f::CHARM_EFFECT, own.charm)?;
    }
    Ok(())
}

/// addFlaskGuard
fn guard(calc: &mut Calc, env: &Inputs, work: &Work, flask: &Flask, of: Resource) -> Step {
    let db = env.global;
    let percent = calc.sum(db, BASE, None, &[n::GUARD_FROM_FLASK_RECOVERY[of]])?;
    if percent > 0.0 {
        let flowing = if of == Resource::Life {
            flask.life
        } else {
            flask.mana
        };
        let total = flowing.map_or(Value::Nil, |own| own.total).num()?;
        let name = n::FLASK_RECOVERY[of];
        let recovery = total
            * (1.0 + calc.sum(db, INC, None, &[name])? / 100.0)
            * calc.more(db, None, &[name])?
            * (1.0 + work.flask.duration / 100.0);
        let from = From::Built(flask.name);
        calc.new_mod(db, Mod::new(n::GUARD_ABSORB_RATE, BASE, 100.0, from))?;
        let limit = recovery * percent / 100.0;
        calc.new_mod(db, Mod::new(n::GUARD_ABSORB_LIMIT, MAX, limit, from))?;
    }
    Ok(())
}

/// A modifier of calcFlaskRecovery: an index of [`RECOVERED`], value and source
type Recovered = (usize, f64, Sym);

/// calcFlaskRecovery
fn recovered(
    calc: &Calc,
    env: &Inputs,
    effects: &Effects,
    flask: &Flask,
    of: Resource,
    out: &mut Vec<Recovered>,
) -> Step {
    let db = env.global;
    out.clear();
    let is_life = of == Resource::Life;
    let own = if is_life { flask.life } else { flask.mana };
    let own = own.ok_or(Refuse::Unsupported("flask without this resource"))?;
    if !own.not_removed && !flag(calc, db, None, n::FLASK_EFFECT_NOT_REMOVED[of])? {
        return Ok(());
    }
    let inc = calc.sum(db, INC, None, &[n::FLASK_RECOVERY[of]])?;
    let more = calc.more(db, None, &[n::FLASK_RECOVERY[of]])?;
    let rate = calc.sum(db, INC, None, &[n::FLASK_RECOVERY_RATE_OF[of]])?;
    let longer = 1.0 + effects.duration / 100.0;
    let mut total = own.base.num()?
        * (1.0 - flask.instant.num()? / 100.0)
        * (1.0 + inc / 100.0)
        * more
        * longer;
    let duration =
        flask.duration.num()? * longer / (1.0 + effects.rate / 100.0) / (1.0 + rate / 100.0);
    let low = calc.more(db, None, &[n::FLASK_LIFE_RECOVERY_LOW_LIFE])?;
    if low > 1.0 {
        // `a and b + 1 or 1`, as Lua groups it
        total *= if is_life {
            (low - 1.0) / (1.0 + effects.inc / 100.0) + 1.0
        } else {
            1.0
        };
    }
    let each = total / duration;
    if !flag(calc, db, None, n::FLASK_DOES_NOT_APPLY[of])? {
        out.push((usize::from(!is_life), each, flask.name));
    }
    if flag(calc, db, None, n::FLASK_APPLIES_TO_ENERGY_SHIELD[of])? {
        out.push((2, each, flask.name));
    }
    if flag(calc, db, None, n::FLASK_APPLIES_TO_LIFE[of])? {
        out.push((0, each, flask.name));
    }
    if is_life {
        let names = [n::LIFE_FLASK_RECOVERY_APPLIES_TO_WARD];
        let percent = calc.sum(db, BASE, None, &names)?;
        if percent > 0.0 {
            out.push((3, each * percent / 100.0, flask.name));
        }
    }
    Ok(())
}

/// flaskConditions of one flask
fn conditions(calc: &mut Calc, env: &Inputs, flask: &Flask, life: bool) -> Step {
    let db = env.global;
    if flask.active {
        calc.set_condition(db, c::USING_FLASK, true)?;
        calc.over
            .set_condition(calc.base, db.0, flask.using, Value::True)?;
    }
    if life && flask.life.is_some() {
        calc.set_condition(db, c::USING_LIFE_FLASK, true)?;
    }
    if flask.mana.is_some() {
        let condition = if flask.active {
            c::USING_MANA_FLASK
        } else {
            c::USED_MANA_FLASK_IN_PAST8_SEC
        };
        calc.set_condition(db, condition, true)?;
    }
    Ok(())
}

/// `mergeFlasks(env.flasks, only_recovery, ...)`
pub(super) fn merge_flasks(
    calc: &mut Calc,
    env: &Inputs,
    work: &mut Work,
    orders: &Orders,
    only_recovery: bool,
) -> Step {
    let db = env.global;
    let flasks = &env.flasks.list;
    if flasks.is_empty() {
        return Ok(());
    }
    let life = !flag(calc, db, None, n::CANNOT_RECOVER_LIFE_OUTSIDE_LEECH)?;
    let applies = !flag(calc, db, None, n::FLASKS_DO_NOT_APPLY_TO_PLAYER)?;
    let mut groups = std::mem::take(&mut work.groups);
    groups.used = 0;
    let mut recovery: [Vec<Recovered>; 2] = Default::default();
    let mut first = None;
    let mut new = Vec::new();
    for flask in flasks {
        let effects = &work.flask;
        let mut inc = effects.inc + flask.effect.inc;
        if flask.effect.magic {
            inc += effects.magic;
        }
        if !only_recovery {
            if applies && life && flask.life.is_some() {
                guard(calc, env, work, flask, Resource::Life)?;
            }
            if applies && flask.mana.is_some() {
                guard(calc, env, work, flask, Resource::Mana)?;
            }
            groups.add(env, &flask.effect, inc)?;
            continue;
        }
        let scale = 1.0 + inc / 100.0;
        for (at, of) in [Resource::Life, Resource::Mana].into_iter().enumerate() {
            let has = [life && flask.life.is_some(), flask.mana.is_some()][at];
            if !has {
                continue;
            }
            recovered(calc, env, effects, flask, of, &mut new)?;
            if !new.is_empty() {
                first.get_or_insert(at);
            }
            for &(what, value, name) in &new {
                let Rounding { power, fractional } = env.flasks.rounding[what];
                let value = scaled_number(value, scale, power, fractional);
                match recovery[at].iter_mut().find(|own| own.0 == what) {
                    Some(own) if value > own.1 => *own = (what, value, name),
                    Some(_) => {}
                    None => recovery[at].push((what, value, name)),
                }
            }
        }
    }
    if applies {
        for flask in flasks {
            conditions(calc, env, flask, life)?;
        }
        if only_recovery {
            let both = recovery.iter().all(|own| !own.is_empty());
            let start = first.unwrap_or(0);
            let keys = [start, 1 - start].map(|at| env.flasks.keys[at]);
            let used = if both { 2 } else { 1 };
            let order = Order::find(&orders.recovery, keys[..used].iter().copied())?;
            for at in 0..used {
                let at = [start, 1 - start][Order::at(order, at)];
                for &(what, value, name) in &recovery[at] {
                    let to = n::RECOVERY[RECOVERED[what]];
                    calc.new_mod(db, Mod::new(to, BASE, value, From::Built(name)))?;
                }
            }
        } else {
            groups.write(calc, env, &orders.flasks)?;
        }
    }
    work.groups = groups;
    Ok(())
}

/// The second run of mergeFlasks at 3231, after the buffs
pub(crate) fn recovery(calc: &mut Calc, env: &Inputs, work: &mut Work, orders: &Orders) -> Step {
    if env.combat {
        merge_flasks(calc, env, work, orders, true)?;
    }
    Ok(())
}

/// mergeCharms
pub(super) fn merge_charms(
    calc: &mut Calc,
    env: &Inputs,
    work: &mut Work,
    orders: &Orders,
) -> Step {
    let db = env.global;
    let usable = !flag(calc, db, None, n::CANNOT_USE_CHARMS)?;
    let mut limit = work.flask.charm_limit;
    let mut groups = std::mem::take(&mut work.groups);
    groups.used = 0;
    let mut used = 0;
    for charm in &env.charms.list {
        if limit <= 0.0 {
            break;
        }
        limit -= 1.0;
        if usable {
            used += 1;
            let mut inc = work.flask.charm + charm.effect.inc;
            if charm.effect.magic {
                inc += work.flask.magic_charm;
            }
            groups.add(env, &charm.effect, inc)?;
        }
    }
    for charm in &env.charms.list[..used] {
        calc.set_condition(db, c::USING_CHARM, true)?;
        calc.over
            .set_condition(calc.base, db.0, charm.using, Value::True)?;
    }
    groups.write(calc, env, &orders.charms)?;
    work.groups = groups;
    Ok(())
}
