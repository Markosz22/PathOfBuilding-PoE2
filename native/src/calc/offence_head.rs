//! The functions in front of calcs.offence in CalcOffence.lua (section O-c/head):
//! areas, cooldowns, durations, damage conversion, hits and leech.
//!
//! The arithmetic of whole damage passes stays in crate::offence and crate::hit,
//! which the worker's Lua adapters call too.
use super::cfg::{CfgId, Conds, Parent};
use super::data::Static;
use super::names::{Damage, Field, Key, Name, Resource, field, name};
use super::query::{Calc, Db, FrameId, From, Mod, Tags};
use super::tools::{Exponent, floor_to, max, min, mod_, pow, round, round_symmetric};
use super::{Refuse, Step};
use crate::hit;
use crate::offence::{Conversion, Hand, Range, pob_convert_v2, pob_gain_v2, pob_ranges_v2};
use crate::store::{BASE, INC, Value, tag_is_condition};

/// What a skill's helpers read: skillModList, skillCfg and skillData
#[derive(Clone, Copy)]
pub(crate) struct Source {
    pub(crate) mods: Db,
    pub(crate) cfg: CfgId,
    pub(crate) data: FrameId,
}

fn is_elemental(kind: Damage) -> bool {
    matches!(kind, Damage::Fire | Damage::Cold | Damage::Lightning)
}
/// `test and name or nil`
pub(crate) fn when(test: bool, name: Name) -> Name {
    if test { name } else { Name::NIL }
}

// Areas

pub(crate) fn area_mod(inc: f64, more: f64) -> f64 {
    let base = round_symmetric(inc * 100.0);
    let last = round_symmetric(max(0.0, more) * 100.0);
    let area = base * last / 100.0;
    let area = if area >= 0.0 {
        area.floor()
    } else {
        area.ceil()
    };
    max(0.0, area) / 100.0
}

pub(crate) fn radius(base: f64, area: f64, last: Option<f64>) -> f64 {
    let percent = (100.0 * area.sqrt()).floor();
    let percent = (percent * last.unwrap_or(1.0)).floor();
    (base * percent / 100.0).floor()
}

/// calcMoltenStrikeTertiaryRadius
pub(crate) fn tertiary_radius(base: f64, dead: f64, area: f64, speed: f64) -> f64 {
    let distance = (base * base * area - dead * dead * (area - 1.0)).sqrt();
    ((distance - dead) * speed + dead).floor()
}

// Cooldowns and durations

pub(crate) struct Cooldown {
    pub(crate) value: f64,
    pub(crate) no_cooldown_chance: f64,
    pub(crate) unrounded: f64,
    /// The second result: the cooldown was rounded up to server ticks.
    pub(crate) rounded: bool,
}

pub(crate) fn ticks(data: &Static, time: f64) -> f64 {
    (time * data.server_tick_rate).ceil() / data.server_tick_rate
}

pub(crate) fn skill_cooldown(calc: &Calc, data: &Static, of: Source) -> Step<Cooldown> {
    let cfg = Some(of.cfg);
    let sum = |name| calc.sum(of.mods, BASE, cfg, &[name]);
    let fixed = calc.override_(of.mods, cfg, &[name::COOLDOWN_RECOVERY])?;
    let added = sum(name::COOLDOWN_RECOVERY)?;
    let temporalis = sum(name::COOLDOWN_RECOVERY_FROM_TEMPORALIS)?;
    let no_cooldown_chance = sum(name::COOLDOWN_CHANCE_NOT_CONSUME)?;
    let own = calc.out(of.data, field::SKILL_COOLDOWN)?;
    let mut base = own.or(Value::ZERO).num()? + added;
    if own.truthy() {
        base += temporalis;
    }
    let mut cooldown = if fixed.truthy() {
        fixed.num()?
    } else {
        base / max(0.0, mod_(calc, of.mods, cfg, &[name::COOLDOWN_RECOVERY])?)
    };
    if own.truthy() && temporalis != 0.0 {
        cooldown = max(cooldown, 0.1);
    }
    // Skills with more than one use do not round to server ticks.
    let more_than_one = |field| -> Step<bool> {
        let uses = calc.out(of.data, field)?;
        Ok(uses.truthy() && uses.num()? > 1.0)
    };
    let stored = more_than_one(field::SKILL_STORED_USES)?
        || more_than_one(field::VAAL_STORED_USES)?
        || sum(name::ADDITIONAL_COOLDOWN_USES)? > 0.0;
    Ok(Cooldown {
        value: if stored {
            cooldown
        } else {
            ticks(data, cooldown)
        },
        no_cooldown_chance,
        unrounded: cooldown,
        rounded: !stored,
    })
}

/// calcs.actionSpeedMod of CalcPerform.lua
pub(crate) fn action_speed_mod(calc: &Calc, data: &Static, db: Db) -> Step<f64> {
    let lowest = calc.max(db, None, &[name::MINIMUM_ACTION_SPEED])?;
    let lowest = lowest.or(Value::ZERO).num()?;
    let reduction = calc.max(db, None, &[name::MAXIMUM_ACTION_SPEED_REDUCTION])?;
    let names = [name::ACTION_SPEED, name::TEMPORAL_CHAINS_ACTION_SPEED];
    let [speed, chains] = if calc.flag(db, None, &[name::UNAFFECTED_BY_SLOWS])?.truthy() {
        let sum = |name| calc.sum_positive(db, INC, None, name);
        [sum(names[0])?, sum(names[1])?]
    } else {
        let sum = |name| calc.sum(db, INC, None, &[name]);
        [sum(names[0])?, sum(names[1])?]
    };
    let mut action = 1.0 + (max(-data.temporal_chains_effect_cap, chains) + speed) / 100.0;
    action = max(lowest / 100.0, action);
    if reduction.truthy() {
        action = min((100.0 - reduction.num()?) / 100.0, action);
    }
    Ok(action)
}

pub(crate) fn warcry_cast_time(calc: &Calc, data: &Static, of: Source, actor: Db) -> Step<f64> {
    let cfg = Some(of.cfg);
    let base = 1.0 / calc.sum(of.mods, BASE, cfg, &[name::WARCRY_CAST_TIME])?;
    let speed = mod_(calc, of.mods, cfg, &[name::WARCRY_SPEED])?;
    let mut time = base * speed * action_speed_mod(calc, data, actor)?;
    time = min(time, data.server_tick_rate);
    time = 1.0 / time;
    if calc.flag(of.mods, cfg, &[name::INSTANT_WARCRY])?.truthy()
        || calc
            .out(of.data, field::SUPPORTED_BY_AUTOEXERTION)?
            .truthy()
    {
        time = 0.0;
    }
    Ok(time)
}

/// calcBuffExpirationMult
pub(crate) fn buff_expiration(
    calc: &Calc,
    data: &Static,
    actor: Db,
    cfg: Option<CfgId>,
) -> Step<f64> {
    let faster = mod_(calc, actor, cfg, &[name::BUFF_EXPIRE_FASTER])?;
    Ok(1.0 / max(data.buff_expiration_slow_cap, faster))
}

/// `skillData.mineDurationAppliesToSkill and "MineDuration" or nil`
pub(crate) fn mine_duration(calc: &Calc, skill_data: FrameId) -> Step<Name> {
    let applies = calc.out(skill_data, field::SKILL_MINE_DURATION_APPLIES_TO_SKILL)?;
    Ok(when(applies.truthy(), name::MINE_DURATION))
}

/// calcSkillDuration, with the expiration rate if env.mode_effective
pub(crate) fn skill_duration(
    calc: &Calc,
    data: &Static,
    of: Source,
    effective: bool,
    enemy: Db,
) -> Step<f64> {
    let cfg = Some(of.cfg);
    let mine = mine_duration(calc, of.data)?;
    let names = [name::DURATION, name::PRIMARY_DURATION, mine];
    let factor = max(mod_(calc, of.mods, cfg, &names)?, 0.0);
    let base = calc
        .out(of.data, field::SKILL_DURATION)?
        .or(Value::ZERO)
        .num()?;
    let base = base
        + calc.sum(
            of.mods,
            BASE,
            cfg,
            &[name::DURATION, name::PRIMARY_DURATION],
        )?;
    let mut duration = base * factor;
    let mut debuff = 1.0;
    if effective {
        debuff = buff_expiration(calc, data, enemy, cfg)?;
    }
    if calc.out(of.data, field::SKILL_DEBUFF)?.truthy() {
        duration *= debuff;
    }
    Ok(duration)
}

// Damage

/// calcs.buildDamageConversion
pub(crate) fn damage_conversion(calc: &Calc, mods: Db, cfg: CfgId) -> Step<Conversion> {
    let mut all = Conversion::default();
    for from in Damage::ALL {
        for to in Damage::ALL {
            let skill = [name::SKILL_CONVERT_ANY[to], name::SKILL_CONVERT[from][to]];
            let global = [
                name::CONVERT_ANY[to],
                name::CONVERT[from][to],
                when(is_elemental(from), name::ELEMENTAL_CONVERT[to]),
                when(from != Damage::Chaos, name::NON_CHAOS_CONVERT[to]),
            ];
            let (i, j) = (from.at(), to.at());
            all.skill[i][j] = calc.sum(mods, BASE, Some(cfg), &skill)?;
            all.global[i][j] = calc.sum(mods, BASE, Some(cfg), &global)?;
        }
    }
    pob_convert_v2(&mut all);
    Ok(all)
}

/// calcs.buildDamageGain
pub(crate) fn damage_gain(calc: &Calc, mods: Db, cfg: CfgId) -> Step<Hand> {
    let mut hand = Hand::default();
    for from in Damage::ALL {
        let elemental = is_elemental(from);
        let not_chaos = from != Damage::Chaos;
        for to in Damage::ALL {
            let global = [
                name::AS_ANY[to],
                name::ANY_DAMAGE_GAIN_AS[to],
                name::DAMAGE_AS[from][to],
                name::DAMAGE_GAIN_AS[from][to],
                when(elemental, name::ELEMENTAL_AS[to]),
                when(elemental, name::ELEMENTAL_GAIN[to]),
                when(not_chaos, name::NON_CHAOS_AS[to]),
                when(not_chaos, name::NON_CHAOS_GAIN[to]),
            ];
            let skill = [
                name::SKILL_GAIN_ANY[to],
                name::SKILL_GAIN[from][to],
                when(elemental, name::SKILL_ELEMENTAL_GAIN[to]),
                when(not_chaos, name::SKILL_NON_CHAOS_GAIN[to]),
            ];
            let (i, j) = (from.at(), to.at());
            hand.gain[i][j] = calc.sum(mods, BASE, Some(cfg), &global)?;
            hand.skill[i][j] = calc.sum(mods, BASE, Some(cfg), &skill)?;
        }
    }
    let only_cold = calc.flag(mods, Some(cfg), &[name::DAMAGE_GAIN_IS_ONLY_COLD])?;
    pob_gain_v2(&mut hand, only_cold.truthy().into());
    Ok(hand)
}

/// One damage pass: `pass.source`, `pass.cfg` and `pass.output`
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pass {
    /// The hand, None for a skill without weapons
    pub(crate) hand: Option<usize>,
    pub(crate) source: FrameId,
    pub(crate) cfg: CfgId,
    pub(crate) output: FrameId,
}

/// calcs.baseHit. A modifier may read a base that this loop wrote just before.
pub(crate) fn base_hit(
    calc: &mut Calc,
    of: Source,
    enemy: Db,
    base_multiplier: Option<f64>,
    pass: Pass,
    hand: &mut Hand,
) -> Step {
    let cfg = Some(pass.cfg);
    for kind in Damage::ALL {
        let multiplier = match base_multiplier {
            Some(multiplier) => multiplier,
            None => {
                let own = calc.out(of.data, field::SKILL_BASE_MULTIPLIER)?;
                own.or(Value::Num(1.0)).num()?
            }
        };
        let added = |mods, enemies| -> Step<f64> {
            let own = calc.sum(of.mods, BASE, cfg, &[mods])?;
            Ok(own + calc.sum(enemy, BASE, cfg, &[enemies])?)
        };
        let added_min = added(name::MIN_OF[kind], name::SELF_MIN[kind])?;
        let added_max = added(name::MAX_OF[kind], name::SELF_MAX[kind])?;
        let names = [name::ADDED_DAMAGE_OF[kind], name::ADDED_DAMAGE];
        let factor = mod_(calc, of.mods, cfg, &names)?;
        let own = |field| calc.out(pass.source, field)?.or(Value::ZERO).num();
        let low = own(field::MIN_OF[kind])? + own(field::BONUS_MIN[kind])?;
        let low = (low + added_min * factor) * multiplier;
        let high = own(field::MAX_OF[kind])? + own(field::BONUS_MAX[kind])?;
        let high = (high + added_max * factor) * multiplier;
        calc.set_out(pass.output, field::MIN_BASE[kind], low)?;
        calc.set_out(pass.output, field::MAX_BASE[kind], high)?;
        hand.min[kind.at()] = low;
        hand.max[kind.at()] = high;
    }
    Ok(())
}

/// calcs.damageRanges with calcConvertedDamage and calcGainedDamage. `hand`
/// holds the bases of `base_hit`.
pub(crate) fn damage_ranges(conversion: &Conversion, hand: &Hand) -> [Range; 5] {
    let mut ranges = [Range::default(); 5];
    pob_ranges_v2(conversion, hand, &mut ranges);
    ranges
}

/// dmgTypeFlags
pub(crate) const TYPE_FLAGS: [u32; 5] = [0x01, 0x02, 0x04, 0x08, 0x10];
const ELEMENTAL_FLAGS: u32 = 0x0E;

/// calcDamage. `flags` are those of the types that the damage came from.
pub(crate) fn damage(
    calc: &Calc,
    of: Source,
    output: FrameId,
    cfg: CfgId,
    kind: Damage,
    flags: u32,
) -> Step<(f64, f64)> {
    if calc.out(of.data, field::SKILL_UNSCALABLE_DAMAGE)?.truthy() {
        let own = |field| calc.out(of.data, field)?.or(Value::ZERO).num();
        return Ok((own(field::MIN_OF[kind])?, own(field::MAX_OF[kind])?));
    }
    let flags = flags | TYPE_FLAGS[kind.at()];
    // Nil here raises in Lua only when it is multiplied.
    let summed_min = calc.out(output, field::SUMMED_MIN_BASE[kind])?;
    let summed_max = calc.out(output, field::SUMMED_MAX_BASE[kind])?;
    if summed_min.same(Value::Num(0.0)) && summed_max.same(Value::Num(0.0)) {
        return Ok((0.0, 0.0));
    }
    // damageStatsForTypes
    let mut names = [Name::NIL; 7];
    names[0] = name::DAMAGE;
    let mut count = 1;
    let mut add = |test, name| {
        if test {
            names[count] = name;
            count += 1;
        }
    };
    for listed in Damage::ALL {
        if listed == Damage::Chaos {
            add(flags & ELEMENTAL_FLAGS != 0, name::ELEMENTAL_DAMAGE);
        }
        add(
            flags & TYPE_FLAGS[listed.at()] != 0,
            name::DAMAGE_OF[listed],
        );
    }
    let names = &names[..count];
    let cfg = Some(cfg);
    let inc = 1.0 + calc.sum(of.mods, INC, cfg, names)? / 100.0;
    let more = calc.more(of.mods, cfg, names)?;
    let more_min = calc.more(of.mods, cfg, &[name::MIN_DAMAGE[kind]])?;
    let more_max = calc.more(of.mods, cfg, &[name::MAX_DAMAGE[kind]])?;
    Ok((
        round(summed_min.num()? * inc * more * more_min + 0.0),
        round(summed_max.num()? * inc * more * more_max + 0.0),
    ))
}

/// calcs.rollHit: low, high, average and the multiplier
pub(crate) fn roll_hit(
    calc: &Calc,
    (low, high): (f64, f64),
    output: FrameId,
    warcry: f64,
    crit: bool,
    lucky: f64,
    unscalable: bool,
) -> Step<[f64; 4]> {
    let of = |field| calc.num(output, field);
    let mut out = [0.0; 4];
    let crit = if crit && !unscalable {
        of(field::CRIT_MULTIPLIER)?
    } else {
        1.0
    };
    hit::pob_roll_hit(
        low,
        high,
        of(field::SCALED_DAMAGE_EFFECT)?,
        of(field::FIST_OF_WAR_DAMAGE_EFFECT)?,
        of(field::ANCESTRAL_CALL_DAMAGE_EFFECT)?,
        of(field::ANCESTRAL_EMPOWERMENT_DAMAGE_EFFECT)?,
        of(field::ANCESTRAL_EMPOWERMENT_COMBINED_DAMAGE_EFFECT)?,
        warcry,
        crit,
        lucky,
        unscalable.into(),
        &mut out,
    );
    Ok(out)
}

// Rolls of effects with a limited number of instances

/// getEffectiveRoll. The factor is for breakdowns only.
pub(crate) fn effective_roll(low: f64, high: f64, count: f64, cap: f64) -> f64 {
    if high <= 0.0 || count <= 0.0 || cap <= 0.0 {
        return 0.0;
    }
    if count <= cap {
        return (low + high) / 2.0;
    }
    let factor = (count - (cap - 1.0) / 2.0) / (count + 1.0);
    low + factor * (high - low)
}

/// The effective amount, the active instances and the share of crits
pub(crate) type Roll = [f64; 3];

/// calcEffectiveInstanceRoll
pub(crate) fn instance_roll(
    hit: [f64; 2],
    crit: [f64; 2],
    crit_chance: f64,
    total: f64,
    cap: f64,
) -> Step<Roll> {
    if total <= 0.0 || cap <= 0.0 {
        return Ok([0.0; 3]);
    }
    let crits = if crit[1] > 0.0 {
        total * crit_chance
    } else {
        0.0
    };
    let others = if hit[1] > 0.0 {
        total * (1.0 - crit_chance)
    } else {
        0.0
    };
    let active = crits + others;
    if active <= 0.0 {
        return Ok([0.0; 3]);
    }
    let (share, critical, normal);
    if cap == 1.0 {
        let none = pow(1.0 - crits / active, Exponent::Computed(max(active, 1.0)))?;
        share = 1.0 - none;
        critical = effective_roll(crit[0], crit[1], crits, 1.0);
        let rolls = if hit[1] > 0.0 { active } else { 0.0 };
        normal = effective_roll(hit[0], hit[1], rolls, 1.0);
    } else {
        let filled = min(active, cap);
        let slots = min(crits, filled);
        share = slots / filled;
        critical = effective_roll(crit[0], crit[1], crits, slots);
        normal = effective_roll(hit[0], hit[1], others, filled - slots);
    }
    Ok([share * critical + (1.0 - share) * normal, active, share])
}

// Leech

/// baseResourceList
pub(crate) const LEECHED: [Resource; 3] = [Resource::Life, Resource::Mana, Resource::EnergyShield];

/// getDmgTypeLeechPercent. Copies modifiers to other damage types on the way.
pub(crate) fn leech_percent(
    calc: &mut Calc,
    res: Resource,
    kind: Damage,
    mods: Db,
    cfg: CfgId,
    enemy: Db,
) -> Step<f64> {
    let elemental = is_elemental(kind);
    let own = Some(cfg);
    let flag = |calc: &Calc, name| -> Step<bool> { Ok(calc.flag(mods, own, &[name])?.truthy()) };
    let none = name::CONDITION_NO_LEECH_FROM[res][kind];
    let of_kind = name::DAMAGE_LEECH_OF[kind][res];
    if flag(calc, none)? {
        // Lua marks these modifiers in place, also when they belong to an item
        // or the tree. Only modifiers that already have the mark stay the same.
        let var = super::names::condition::NO_LEECH_FROM[res][kind];
        let var = calc.binding.condition(var).sym;
        for (_, row) in calc.tabulate(mods, Some(BASE), own, &[of_kind])? {
            if !calc
                .row(row)
                .tags
                .iter()
                .any(|tag| tag_is_condition(tag, var))
            {
                return Err(Refuse::Unsupported("modifier that leech changes in place"));
            }
        }
        return Ok(0.0);
    }
    if elemental && flag(calc, name::NO_LEECH_FROM_ELEMENTAL[res])? {
        // The branch that marks modifiers asks for the condition alone.
        return Ok(0.0);
    }
    let to = if elemental && flag(calc, name::LEECH_BASED_ON_ELEMENTAL[res])? {
        Some(name::ELEMENTAL_DAMAGE_LEECH[res])
    } else if flag(calc, name::LEECH_BASED_ON[res][kind])? {
        Some(of_kind)
    } else {
        None
    };
    if let Some(to) = to {
        let var = super::names::condition::NO_LEECH_FROM[res][Damage::Physical];
        let var = calc.binding.condition(var).sym;
        let point = calc.over.cfgs.len();
        let forced = calc
            .over
            .cfgs
            .add_conditions(&[(var, Value::False)], Parent::None);
        let copy = calc.over.cfgs.copy(cfg);
        calc.over.cfgs.edit(copy).override_cond = Some(Conds::Table(forced));
        let physical = name::DAMAGE_LEECH_OF[Damage::Physical][res];
        let found = calc.tabulate(mods, Some(BASE), Some(copy), &[physical]);
        calc.over.cfgs.truncate(point);
        for (_, of) in found? {
            let row = calc.row(of);
            let mark = row.tags.iter().position(|tag| tag_is_condition(tag, var));
            let new = Mod {
                name: to,
                kind: row.kind,
                value: row.value,
                source: From::Row(of),
                flags: row.flags,
                keywords: row.keywords,
                tags: mark.map_or(Tags::Of(of), |index| Tags::Without { row: of, index }),
            };
            calc.replace_mod(mods, new)?;
        }
    }
    let names = [
        name::DAMAGE_LEECH[res],
        of_kind,
        when(elemental, name::ELEMENTAL_DAMAGE_LEECH[res]),
    ];
    let leech = calc.sum(mods, BASE, own, &names)?;
    Ok(leech + calc.sum(enemy, BASE, own, &[name::SELF_DAMAGE_LEECH[res]])? / 100.0)
}

/// hasLeechSource. An emptied list of a name counts as a source in Lua, where
/// every query then finds nothing either.
pub(crate) fn has_leech_source(calc: &Calc, store: Db) -> bool {
    let any = |name| calc.has_rows(store, name);
    LEECHED.into_iter().any(|res| {
        any(name::DAMAGE_LEECH[res])
            || any(name::SELF_DAMAGE_LEECH[res])
            || any(name::ELEMENTAL_DAMAGE_LEECH[res])
            || Damage::ALL
                .into_iter()
                .any(|kind| any(name::DAMAGE_LEECH_OF[kind][res]))
    })
}

/// `(output[field] or 0)`
fn or_zero(calc: &Calc, output: FrameId, field: Field) -> Step<f64> {
    calc.out(output, field)?.or(Value::ZERO).num()
}
/// The rolls of a hit and of a crit, minimum and maximum
fn leech_rolls(calc: &Calc, output: FrameId, res: Resource) -> Step<[f64; 4]> {
    Ok([
        or_zero(calc, output, field::LEECH_AMOUNT_HIT_MIN[res])?,
        or_zero(calc, output, field::LEECH_AMOUNT_HIT_MAX[res])?,
        or_zero(calc, output, field::LEECH_AMOUNT_CRIT_MIN[res])?,
        or_zero(calc, output, field::LEECH_AMOUNT_CRIT_MAX[res])?,
    ])
}

/// calcHandEffectiveLeech
pub(crate) fn hand_leech(calc: &Calc, output: Option<FrameId>, res: Resource) -> Step<Roll> {
    let Some(output) = output else {
        return Ok([0.0; 3]);
    };
    let duration = or_zero(calc, output, field::LEECH_DURATION[res])?;
    let total = or_zero(calc, output, field::LEECH_INSTANCES[res])?;
    if duration <= 0.0 || total <= 0.0 {
        return Ok([0.0; 3]);
    }
    let [a, b, c, d] = leech_rolls(calc, output, res)?;
    let chance = or_zero(calc, output, field::CRIT_CHANCE)? / 100.0;
    instance_roll([a, b], [c, d], chance, total, 1.0)
}

/// calcPooledDualWieldLeech
pub(crate) fn pooled_leech(
    calc: &Calc,
    hands: [FrameId; 2],
    res: Resource,
    instances: [f64; 2],
) -> Step<f64> {
    let total = max(instances[0], 1.0) + max(instances[1], 1.0);
    let main = leech_rolls(calc, hands[0], res)?;
    let off = leech_rolls(calc, hands[1], res)?;
    let [a, b, c, d]: [f64; 4] = std::array::from_fn(|i| (main[i] + off[i]) / 2.0);
    let chance = or_zero(calc, hands[0], field::CRIT_CHANCE)?;
    let chance = (chance + or_zero(calc, hands[1], field::CRIT_CHANCE)?) / 200.0;
    Ok(instance_roll([a, b], [c, d], chance, total, 1.0)?[0])
}

/// `floor(x, 4)`, how support cost and reservation multipliers are cut
pub(crate) fn four_digits(x: f64) -> f64 {
    floor_to(x, 4)
}
