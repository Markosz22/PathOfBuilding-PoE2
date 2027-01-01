//! What calcs.perform does between the buffs and calcs.defence, CalcPerform
//! 271-344 and 3539-3757 at the pin.
use super::charges::do_actor_charges;
use super::misc::do_actor_misc;
use super::*;
use crate::calc::names::Ailment;
use crate::calc::query::Tags;
use crate::store::Tag;

/// Modifiers with tags that this part makes. Only the value and the limit of
/// the Multiplier tag change. NativePerform.lua lists them in the same order.
#[derive(Clone, Copy)]
pub(super) enum Made {
    SatiatedLife,
    SatiatedPhysical,
    UnholyMight,
    Withered,
    WitheredChaos,
    WitheredFire,
    Incision,
    ColdUnravel,
    FireUnravel,
    LightningUnravel,
    SoulEater,
    Chill,
    Bonechill,
    ChillDamage,
    Shock,
    ShockStacks,
    AlreadyChilled,
    AlreadyShocked,
}

/// A value of AbyssalWastingAlsoGrants
pub(super) struct Granted {
    pub(super) id: u32,
    /// The arena row of its `mod`
    pub(super) row: u32,
    pub(super) unscalable: bool,
    pub(super) enemy: bool,
}

/// What only this part reads
#[derive(Default)]
pub(super) struct Closing {
    /// Arena rows by [`Made`]
    pub(super) made: Vec<u32>,
    /// Arena rows of env.weaponModList1
    pub(super) weapon: Vec<u32>,
    pub(super) granted: Vec<Granted>,
    /// decayPerSecond and decayRemovedPerSecond of a stat set that is not
    /// selected, for a skill whose skillData lacks both
    pub(super) decay: Vec<Option<[Value; 2]>>,
    /// Whether `pairs(ailments)` starts with Chill
    pub(super) chill_first: bool,
    /// Whether a Silver Flask is in env.flasks
    pub(super) silver: bool,
    /// Whether srcInstance of the main skill has selfCast or is missing
    pub(super) self_cast: bool,
    /// env.itemModDB.multipliers.ManaFlask2MaxCharges
    pub(super) mana_flask_charges: f64,
    /// env.configInput.multiplierManaBurnStacks
    pub(super) mana_burn: f64,
    /// skipEHP
    pub(super) skip_ehp: bool,
}

impl Inputs {
    fn own<'c, 'a>(
        &self,
        calc: &'c mut Calc<'a>,
        (data, branches): (&'c Static, &'c Branches),
        side: usize,
    ) -> Own<'c, 'a> {
        Own {
            calc,
            data,
            db: self.sides[side][0],
            output: [self.output, self.enemy_output][side],
            branches,
        }
    }
    pub(super) fn made(
        &self,
        calc: &mut Calc,
        db: Db,
        made: Made,
        value: impl Into<Value>,
        limit: Option<f64>,
    ) -> Step {
        let mut row = calc.row(self.closing.made[made as usize]).clone();
        row.value = value.into();
        if let Some(limit) = limit {
            let tags = row.tags.iter().map(|tag| Tag::limited(tag, limit));
            row.tags = tags.collect();
        }
        add_row(calc, db, row).map(drop)
    }
}

pub(super) fn calc_override(calc: &Calc, db: Db, name: Name) -> Step<Value> {
    calc.override_(db, None, &[name])
}

/// doDecay, CP 271-344
fn do_decay(calc: &mut Calc, env: &Inputs, work: &mut Work) -> Step {
    let db = env.global;
    let decays = &mut work.decays;
    decays.clear();
    work.main_decay = None;
    for (at, skill) in env.skills.list.iter().enumerate() {
        let own = [
            calc.out(skill.data, f::SKILL_DECAY_PER_SECOND)?,
            calc.out(skill.data, f::SKILL_DECAY_REMOVED_PER_SECOND)?,
        ];
        let own = if own.iter().any(|value| value.truthy()) {
            own
        } else if let Some(own) = env.closing.decay[at] {
            own
        } else {
            continue;
        };
        let factor = mod_(calc, skill.mods, Some(skill.cfg), &[n::DECAY_INFLICTED])?;
        let inflicted = or_zero(own[0])? * factor;
        let removed = or_zero(own[1])?;
        if at == env.skills.main_at() {
            work.main_decay = Some([inflicted, removed]);
        }
        if let Some(known) = decays.iter_mut().find(|known| known.0 == skill.id) {
            known.1 = max(known.1, inflicted);
            known.2 = max(known.2, removed);
        } else {
            decays.push((skill.id, max(0.0, inflicted), max(0.0, removed)));
        }
    }
    let mut inflicted = calc.sum(db, BASE, None, &[n::DECAY_INFLICTED_PER_SECOND])?;
    let mut removed = 0.0;
    for own in &work.decays {
        inflicted += own.1;
        removed += own.2;
    }
    let always = [n::ENEMY_ALWAYS_DECAYED];
    if inflicted == 0.0 && removed == 0.0 && !calc.flag(db, None, &always)?.truthy() {
        return Ok(());
    }
    calc.set_out(env.output, f::DECAY_INFLICTED_TOTAL, inflicted)?;
    calc.set_out(env.output, f::DECAY_REMOVED_TOTAL, removed)?;
    let uptime = if calc.flag(db, None, &always)?.truthy() {
        1.0
    } else if removed > 0.0 {
        min(inflicted / removed, 1.0)
    } else if inflicted > 0.0 {
        1.0
    } else {
        0.0
    };
    calc.set_out(env.output, f::DECAY_UPTIME_RATIO, uptime * 100.0)?;
    if uptime > 0.0 {
        calc.set_condition(env.enemy, c::DECAYED, true)?;
    }
    let from = From::Text(source::DECAY);
    calc.new_mod(db, Mod::new(n::DECAY_INTERACTION, FLAG, true, from))?;
    Ok(())
}

/// `m_min(enemyDB:Sum("BASE", nil, stacks), modDB:Override(nil, most) or modDB:Sum("BASE", nil, most))`
fn stacks(calc: &Calc, env: &Inputs, stacks: Name, most: Name) -> Step<f64> {
    let count = calc.sum(env.enemy, BASE, None, &[stacks])?;
    Ok(min(count, stack_limit(calc, env, most)?))
}
fn stack_limit(calc: &Calc, env: &Inputs, most: Name) -> Step<f64> {
    let limit = calc_override(calc, env.global, most)?;
    if limit.truthy() {
        limit.num()
    } else {
        calc.sum(env.global, BASE, None, &[most])
    }
}

/// `ailments.Chill.mods`
fn chill(calc: &mut Calc, env: &Inputs, work: &Work, num: f64) -> Step {
    let (db, enemy) = (env.global, env.enemy);
    let slow = num * mod_(calc, enemy, None, &[n::SLOW_EFFECT_ON_SELF])?;
    let stacked = flag(calc, db, None, n::CHILL_CAN_STACK)?;
    if stacked {
        if env.breakdown {
            return Err(Refuse::Unsupported("stacks of an ailment with a breakdown"));
        }
        let count = stacks(calc, env, n::MULTIPLIER_CHILL_STACKS, n::CHILL_STACKS_MAX)?;
        calc.set_out(env.output, f::CURRENT_LASTING[Lasting::Chill], num * count)?;
    }
    // Lua asks everything before it adds the first modifier.
    let bonechill = calc.out(env.output, f::HAS_BONECHILL)?.truthy()
        && (work.guaranteed_bonechill
            || calc.sum(enemy, BASE, None, &[n::LASTING_VAL[Lasting::Chill]])? > 0.0);
    let damage = flag(calc, db, None, n::CHILL_EFFECT_INC_DAMAGE_TAKEN)?;
    if !stacked {
        env.made(calc, enemy, Made::Chill, -slow, None)?;
    }
    if bonechill {
        env.made(calc, enemy, Made::Bonechill, num, None)?;
    }
    if damage {
        env.made(calc, enemy, Made::ChillDamage, num, None)?;
    }
    Ok(())
}

/// `ailments.Shock.mods`
fn shock(calc: &mut Calc, env: &Inputs, num: f64) -> Step {
    if !flag(calc, env.global, None, n::SHOCK_CAN_STACK)? {
        return env.made(calc, env.enemy, Made::Shock, num, None);
    }
    if env.breakdown {
        return Err(Refuse::Unsupported("stacks of an ailment with a breakdown"));
    }
    let names = [n::MULTIPLIER_SHOCK_STACKS, n::SHOCK_STACKS_MAX];
    let count = stacks(calc, env, names[0], names[1])?;
    calc.set_out(env.output, f::SHOCK_STACK_COUNT, count)?;
    let limit = stack_limit(calc, env, names[1])?;
    let count = stacks(calc, env, names[0], names[1])?;
    calc.set_out(env.output, f::CURRENT_LASTING[Lasting::Shock], num * count)?;
    env.made(calc, env.enemy, Made::ShockStacks, num, Some(limit))
}

/// One turn of the loop over `ailments`, CP 3619-3658
fn lasting(calc: &mut Calc, data: &Static, env: &Inputs, work: &mut Work, own: Lasting) -> Step {
    let (db, enemy) = (env.global, env.enemy);
    let at = own as usize;
    let names = [
        n::LASTING_BASE[own],
        n::LASTING_OVERRIDE[own],
        n::LASTING_MINIMUM[own],
    ];
    let (ailment, condition, already) = match own {
        Lasting::Chill => (Ailment::Chill, n::CONDITION_CHILLED, Made::AlreadyChilled),
        Lasting::Shock => (Ailment::Shock, n::CONDITION_SHOCKED, Made::AlreadyShocked),
    };
    // The first condition of Lua compares nothing with the second sum, so it holds always.
    if flag(calc, enemy, None, n::CONDITION_ALREADY[own])? {
        return Ok(());
    }
    let mut fixed = 0.0;
    let mut least = 0.0;
    let main = env.skills.main();
    let known = names.map(|name| calc.binding.name(name));
    for (_, id) in calc.tabulate(db, Some(BASE), None, &names)? {
        let row = calc.row(id);
        let (name, value) = (row.name, row.value);
        if name == known[1] {
            let new = Mod::new(condition, FLAG, true, From::Row(id));
            calc.new_mod(enemy, new)?;
        }
        let mut effect = value.num()?;
        if name == known[0] || name == known[2] {
            let (flags, keywords) = (calc.row(id).flags, calc.row(id).keywords);
            // Both branches of Lua have the same expression.
            let scales = [n::ENEMY_AILMENT_MAGNITUDE[ailment], n::AILMENT_MAGNITUDE];
            effect *= mod_(calc, main.mods, Some(main.cfg), &scales)?;
            let scales = [n::SELF_MAGNITUDE[ailment], n::AILMENT_MAGNITUDE];
            effect *= mod_(calc, enemy, None, &scales)?;
            let new = Mod {
                flags,
                keywords,
                tags: Tags::Of(id),
                ..Mod::new(names[1], BASE, effect, From::Row(id))
            };
            calc.new_mod(db, new)?;
            if name == known[2] {
                least += effect;
            }
        }
        fixed = max(max(fixed, effect), least);
    }
    let own_most = calc_override(calc, db, n::LASTING_MAX[own])?;
    let mut most = or_zero(own_most)?;
    if !own_most.truthy() {
        for skill in &env.skills.list {
            let extra = calc.sum(skill.base, BASE, None, &[n::LASTING_MAX[own]])?;
            let value = data.lasting_max[at] + extra;
            most = if value > most { value } else { most };
        }
    }
    calc.set_out(env.output, f::MAXIMUM_LASTING[own], most)?;
    let value = max(fixed, calc.sum(enemy, BASE, None, &[n::LASTING_VAL[own]])?);
    // NativePerform.lua checks that both have no digits.
    let current = min(value, most).floor();
    calc.set_out(env.output, f::CURRENT_LASTING[own], current)?;
    if own == Lasting::Chill {
        chill(calc, env, work, current)?;
    } else {
        shock(calc, env, current)?;
    }
    // Prevents ailment from applying doubly for minions
    env.made(calc, enemy, already, true, None)
}

/// CP 3717-3740. Without minions Lua's pools are empty.
fn allies(calc: &mut Calc, env: &Inputs) -> Step {
    let db = env.global;
    if env.closing.skip_ehp {
        return Ok(());
    }
    let companions = [
        n::TAKEN_FROM_COMPANION_BEFORE_YOU,
        n::TAKEN_FROM_COMPANION_BEFORE_YOU_FROM_DEFLECTED,
    ];
    for (names, total, from) in [
        (
            &[n::TAKEN_FROM_SPECTRES_BEFORE_YOU][..],
            n::TOTAL_SPECTRE_LIFE,
            source::SPECTRES,
        ),
        (&companions[..], n::TOTAL_COMPANION_LIFE, source::COMPANIONS),
    ] {
        if calc.has_mod(db, BASE, None, names)? && !calc_override(calc, db, total)?.truthy() {
            if env.skills.list.iter().any(|skill| skill.minion.is_some()) {
                return Err(Refuse::Unsupported("life of minions"));
            }
            calc.new_mod(db, Mod::new(total, BASE, 0.0, From::Text(from)))?;
        }
    }
    Ok(())
}

/// CP 3742-3756
fn abyssal_wasting(calc: &mut Calc, env: &Inputs) -> Step {
    let db = env.global;
    let cfg = Some(env.skills.main().cfg);
    if !flag(calc, env.enemy, cfg, n::ABYSSAL_WASTED)? {
        return Ok(());
    }
    let effect = 1.0 + calc.sum(db, INC, None, &[n::ABYSSAL_WASTING_EFFECT])? / 100.0;
    for (value, _) in calc.list(db, None, &[n::ABYSSAL_WASTING_ALSO_GRANTS])? {
        let mut granted = env.closing.granted.iter();
        let granted = granted.find(|own| matches!(value, Value::Ref(id) if id == own.id));
        let granted = granted.ok_or(Refuse::Unsupported("unbound Abyssal Wasting"))?;
        let mut row = calc.row(granted.row).clone();
        if !granted.unscalable {
            row.value = round_to(row.value.num()? * effect, 2).trunc().into();
        }
        let to = if granted.enemy { env.enemy } else { db };
        add_row(calc, to, row)?;
    }
    Ok(())
}

/// CP 3234-3242, between the buffs that are collected and those that apply
pub(crate) fn between(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    work: &mut Work,
    orders: &Orders,
    branches: &Branches,
) -> Step {
    recovery(calc, env, work, orders)?;
    do_actor_charges(&mut env.own(calc, (data, branches), 0), env, 0)
}

/// CP 3539-3757, up to calcs.defence. Only shadow_defence.py asks for the branches.
pub(crate) fn closing(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    work: &mut Work,
    branches: &Branches,
) -> Step {
    let shared = (data, branches);
    let (db, enemy) = (env.global, env.enemy);
    if flag(calc, db, None, n::DISABLE_WEAPONS)? {
        return Err(Refuse::Unsupported("DisableWeapons"));
    }
    for &row in &env.closing.weapon {
        let row = calc.row(row).clone();
        add_row(calc, db, row)?;
    }

    // Process misc buffs/modifiers
    let own = &mut env.own(calc, shared, 0);
    do_actor_charges(own, env, 0)?;
    do_actor_misc(own, env, work, 0)?;

    // Total the Decay inflicted on and removed from the enemy
    do_decay(calc, env, work)?;

    // Calculate maximum and apply the strongest non-damaging ailments
    env.own(calc, shared, 0).do_actor_life_mana_spirit()?;
    let mut ailments = Lasting::ALL;
    if !env.closing.chill_first {
        ailments.reverse();
    }
    for own in ailments {
        lasting(calc, data, env, work, own)?;
    }

    // Update chill and shock multipliers
    for (name, field) in [
        (
            n::MULTIPLIER_CHILL_EFFECT,
            f::CURRENT_LASTING[Lasting::Chill],
        ),
        (
            n::MULTIPLIER_SHOCK_EFFECT,
            f::CURRENT_LASTING[Lasting::Shock],
        ),
    ] {
        let before = calc.sum(enemy, BASE, None, &[name])?;
        let current = calc.num(env.output, field)?;
        if before < current {
            let from = From::Text(source::EMPTY);
            calc.new_mod(enemy, Mod::new(name, BASE, current - before, from))?;
        }
    }

    let own = &mut env.own(calc, shared, 1);
    do_actor_charges(own, env, 1)?;
    do_actor_misc(own, env, work, 1)?;

    // Handle consecrated ground effects on enemies
    if flag(calc, enemy, None, n::CONDITION_ON_CONSECRATED_GROUND)? {
        let effect = 1.0 + calc.sum(db, INC, None, &[n::CONSECRATED_GROUND_EFFECT])? / 100.0;
        let taken = calc.sum(enemy, INC, None, &[n::DAMAGE_TAKEN_CONSECRATED_GROUND])?;
        let from = From::Text(source::CONSECRATED_GROUND);
        calc.new_mod(enemy, Mod::new(n::DAMAGE_TAKEN, INC, taken * effect, from))?;
    }
    allies(calc, env)?;
    abyssal_wasting(calc, env)
}
