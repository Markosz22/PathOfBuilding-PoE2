//! Player skill loop, CalcPerform 2399-2891 at the pin.
use super::super::{
    cfg::CfgId,
    offence_head::{skill_cooldown, skill_duration},
};
use super::party::Given;
use super::*;
use crate::calc::tools::round_to;

fn strength(calc: &Calc, db: Db, cfg: Option<CfgId>, names: &[Name]) -> Step<f64> {
    let inc = calc.sum(db, INC, cfg, names)?;
    let more = calc.more(db, cfg, names)? * mod_(calc, db, cfg, &[n::MAGNITUDE])?;
    Ok((1.0 + inc / 100.0) * more)
}

fn buff_effect(calc: &Calc, s: Source, db: Db, cfg: Option<CfgId>, b: &Buff) -> Step<f64> {
    let mut inc = calc.sum(
        db,
        INC,
        cfg,
        &[
            n::BUFF_EFFECT,
            n::BUFF_EFFECT_ON_SELF,
            n::BUFF_EFFECT_ON_PLAYER,
        ],
    )?;
    if b.kind == Kind::Buff {
        inc += calc.sum(s.mods, INC, cfg, &[b.effect])?;
    }
    let more = calc.more(db, cfg, &[n::BUFF_EFFECT, n::BUFF_EFFECT_ON_SELF])?
        * mod_(calc, db, cfg, &[n::MAGNITUDE])?;
    Ok((1.0 + inc / 100.0) * more)
}

impl Inputs {
    pub(super) fn payload(&self, value: Value) -> Step<&Payload> {
        let Value::Ref(id) = value else {
            return Err(Refuse::Unsupported("unbound buff list payload"));
        };
        self.payloads
            .iter()
            .find(|p| p.id == id)
            .ok_or(Refuse::Unsupported("missing buff payload row"))
    }
}

fn extras(calc: &Calc, env: &Inputs, db: Db, cfg: CfgId, key: Name, w: &mut Work) -> Step {
    w.extra.clear();
    for (v, _) in calc.list(db, Some(cfg), &[key])? {
        let mut item = Item::new(&env.rows, env.payload(v)?.row);
        if let Some(old) = w
            .extra
            .iter_mut()
            .find(|x| item.matches(**x, &env.rows, &w.tags))
        {
            if env.rows[old.template].target != Target::Direct
                || env.rows[item.template].target != Target::Direct
            {
                return Err(Refuse::Raises("adding table aura modifiers"));
            }
            old.value = (old.value.num()? + item.value.num()?).into();
        } else {
            // copyTable(value.mod,true) copies the mod, sharing its tags.
            item.shallow = true;
            w.extra.push(item);
        }
    }
    Ok(())
}

pub(super) fn condition(calc: &mut Calc, db: Db, key: Sym, yes: bool) -> Step {
    let key = written(key)?;
    Ok(calc.over.set_condition(calc.base, db.0, key, yes.into())?)
}

fn aura(calc: &mut Calc, env: &Inputs, s: &Skill, b: &Buff, w: &mut Work, i: usize) -> Step {
    let db = env.global;
    let of = s.of;
    extras(calc, env, of.mods, of.cfg, n::EXTRA_AURA_EFFECT, w)?;
    if !calc
        .out(of.data, f::SKILL_AURA_CANNOT_AFFECT_SELF)?
        .truthy()
    {
        let mult = strength(
            calc,
            of.mods,
            Some(of.cfg),
            &[
                n::AURA_EFFECT,
                n::BUFF_EFFECT,
                n::BUFF_EFFECT_ON_SELF,
                n::AURA_EFFECT_ON_SELF,
                n::AURA_BUFF_EFFECT,
                n::SKILL_AURA_EFFECT_ON_SELF,
            ],
        )?;
        let immune = calc.flag(db, None, &[n::ALLIES_AURAS_CANNOT_AFFECT_SELF])?;
        if immune.truthy() || env.ally(Given::Aura, b.name).is_none_or(|x| x <= mult) {
            w.flags[i].buff = Value::True;
            calc.set_condition(db, c::AFFECTED_BY_AURA, true)?;
            if let Some(key) = b.vaal {
                condition(calc, db, key, true)?;
            }
            condition(calc, db, b.affected, true)?;
            w.temp.clear();
            for item in b
                .rows
                .iter()
                .map(|&id| Item::new(&env.rows, id))
                .chain(w.extra.iter().copied())
            {
                w.temp.push(item.scaled(&env.rows, &w.tags, mult, false)?);
            }
            merge(
                &w.temp,
                &mut w.buffs.group(b.name).items,
                &env.rows,
                &w.tags,
            )?;
        }
    }
    let main = &env.skills[env.main];
    if main.totem
        && !calc
            .flag(db, None, &[n::SELF_AURAS_CANNOT_AFFECT_ALLIES])?
            .truthy()
        && !calc
            .flag(db, None, &[n::SELF_AURA_SKILLS_CANNOT_AFFECT_ALLIES])?
            .truthy()
    {
        w.flags[i].totem = Value::True;
        condition(calc, main.of.mods, b.affected, true)?;
        calc.set_condition(main.of.mods, c::AFFECTED_BY_AURA, true)?;
        let scale = max(
            strength(
                calc,
                of.mods,
                Some(of.cfg),
                &[n::AURA_EFFECT, n::BUFF_EFFECT, n::AURA_BUFF_EFFECT],
            )?,
            0.0,
        );
        w.temp.clear();
        for mut item in w
            .extra
            .iter()
            .copied()
            .chain(b.rows.iter().map(|&id| Item::new(&env.rows, id)))
        {
            let t = &env.rows[item.template];
            if !t.defence {
                continue;
            }
            item.name = t
                .defence_name
                .ok_or(Refuse::Unsupported("missing totem modifier name"))?;
            item.copied = Some(item.bonus(&env.rows, &w.tags));
            if scale != 1.0 {
                if t.target == Target::Nested && !matches!(item.value, Value::Num(_)) {
                    return Err(Refuse::Unsupported("non-numeric nested totem modifier"));
                }
                if matches!(t.target, Target::Direct | Target::Nested)
                    && let Value::Num(x) = item.value
                {
                    item.value = Value::Num(if x.floor() == x {
                        round_to(x * scale, 2).trunc()
                    } else {
                        x * scale
                    });
                }
            }
            w.temp.push(item);
        }
        merge(
            &w.temp,
            &mut w.buffs.group(b.totem_name).items,
            &env.rows,
            &w.tags,
        )?;
    }
    if env.effective
        && !calc
            .list(db, Some(of.cfg), &[n::EXTRA_AURA_DEBUFF_EFFECT])?
            .is_empty()
        && !calc
            .flag(db, None, &[n::SELF_AURAS_ONLY_AFFECT_YOU])?
            .truthy()
        && !s.list.iter().any(|b| b.kind == Kind::AuraDebuff)
    {
        w.flags[i].debuff = Value::True;
        extras(
            calc,
            env,
            env.global,
            of.cfg,
            n::EXTRA_AURA_DEBUFF_EFFECT,
            w,
        )?;
        // CP 2696 merges the unscaled extra list. mult is export-only.
        merge(
            &w.extra,
            &mut w.debuffs.group(b.name).items,
            &env.rows,
            &w.tags,
        )?;
    }
    Ok(())
}

fn debuff(calc: &mut Calc, env: &Inputs, s: &Skill, b: &Buff, w: &mut Work, i: usize) -> Step {
    let db = s.of.mods;
    let cfg = Some(s.of.cfg);
    let count = calc.out(s.of.data, f::SKILL_STACK_COUNT)?;
    let stacks = if let Some(key) = b.stack {
        let mut x = calc.sum(db, BASE, cfg, &[key])?;
        if b.limit.truthy() {
            x = min(x, b.limit.num()?);
        } else if let Some(k) = b.limit_var {
            x = min(x, calc.sum(db, BASE, cfg, &[k])?);
        }
        x
    } else {
        count.or(1.0.into()).num()?
    };
    if env.effective && stacks > 0.0 {
        w.flags[i].debuff = Value::True;
        condition(calc, env.enemy, b.affected, true)?;
        condition(calc, env.global, b.affected, true)?;
        w.extra.clear();
        let mult = if b.kind == Kind::AuraDebuff {
            extras(
                calc,
                env,
                env.global,
                s.of.cfg,
                n::EXTRA_AURA_DEBUFF_EFFECT,
                w,
            )?;
            if calc
                .flag(env.global, None, &[n::SELF_AURAS_ONLY_AFFECT_YOU])?
                .truthy()
            {
                0.0
            } else {
                let names = &[n::AURA_EFFECT, n::BUFF_EFFECT, n::DEBUFF_EFFECT];
                let own = strength(calc, db, cfg, names)?;
                let stronger = env.ally(Given::Debuff, b.name).is_some_and(|x| x > own);
                if stronger { 0.0 } else { own }
            }
        } else {
            let specific = mod_(calc, db, cfg, &[b.magnitude])?;
            let magnitude = mod_(calc, db, cfg, &[n::MAGNITUDE])?;
            let inc = calc.sum(db, INC, cfg, &[n::DEBUFF_EFFECT])?;
            let more = calc.more(db, cfg, &[n::DEBUFF_EFFECT])? * magnitude * specific;
            (1.0 + inc / 100.0) * more
        };
        w.temp.clear();
        for item in b
            .rows
            .iter()
            .map(|&id| Item::new(&env.rows, id))
            .chain(w.extra.iter().copied())
        {
            w.temp
                .push(item.scaled(&env.rows, &w.tags, mult * stacks, false)?);
        }
        if count.truthy() || b.stack.is_some() {
            let mut item = Item::new(&env.rows, b.stack_row);
            item.value = stacks.into();
            item.copied = Some(Value::Nil);
            w.temp.push(item);
        }
        merge(
            &w.temp,
            &mut w.debuffs.group(b.name).items,
            &env.rows,
            &w.tags,
        )?;
    }
    Ok(())
}

fn warcry(
    calc: &mut Calc,
    data: &Static,
    env: &Inputs,
    s: &Skill,
    b: &Buff,
    w: &mut Work,
    i: usize,
) -> Step {
    let db = env.global;
    let mods = s.of.mods;
    let fixed = calc.override_(db, None, &[n::WARCRY_POWER])?;
    let power = if fixed.truthy() {
        fixed.num()?
    } else {
        max(
            calc.sum(db, BASE, None, &[n::WARCRY_POWER])?
                * (1.0 + calc.sum(db, INC, None, &[n::WARCRY_POWER])? / 100.0),
            calc.sum(db, BASE, None, &[n::MINIMUM_WARCRY_POWER])?,
        )
    };
    let cap = calc.sum(mods, BASE, None, &[n::WARCRY_POWER_CAP])?;
    let per = calc.sum(mods, BASE, None, &[n::WARCRY_POWER_PER])?;
    let base = calc.sum(
        mods,
        BASE,
        Some(env.skills[env.main].of.cfg),
        &[b.empowered],
    )? + (min(power, cap) / per).floor();
    if base > 0.0 {
        let extra = calc.sum(mods, BASE, None, &[n::EXTRA_EMPOWERED_ATTACKS])?;
        let mult = calc.more(mods, None, &[n::EXTRA_EMPOWERED_ATTACKS])?;
        calc.new_mod(
            env.player,
            Mod::new(b.empowers, BASE, (base + extra) * mult, From::Nothing),
        )?;
        if !w.warcries.contains(&b.name) {
            calc.new_mod(
                env.player,
                Mod::new(
                    n::MULTIPLIER_EMPOWERING_WARCRY_COUNT,
                    BASE,
                    1.0,
                    From::Built(b.name),
                ),
            )?;
            w.warcries.push(b.name);
        }
    }
    if calc
        .flag(mods, None, &[n::CANNOT_SHARE_WARCRY_BUFFS])?
        .truthy()
    {
        return Ok(());
    }
    for &id in &b.rows {
        let t = &env.rows[id];
        if t.div.truthy() {
            let p = if t.limit.truthy() {
                min(power, t.limit.num()?)
            } else {
                power
            };
            w.tags[t.first] = Value::Num((p / t.div.num()?).floor());
        }
    }
    let duration = skill_duration(calc, data, s.of, env.effective, env.enemy)?;
    let cd = skill_cooldown(calc, data, s.of)?.value;
    let uptime = if calc
        .flag(db, None, &[n::CONDITION_WARCRY_MAX_HIT])?
        .truthy()
    {
        1.0
    } else {
        min(duration / cd, 1.0)
    };
    if !calc
        .flag(db, None, &[n::CANNOT_GAIN_WARCRY_BUFFS])?
        .truthy()
        && !b.not_player
    {
        w.flags[i].buff = Value::True;
        condition(calc, db, b.affected, true)?;
        let effect = buff_effect(calc, s.of, mods, Some(s.of.cfg), b)?;
        w.temp.clear();
        for &id in &b.rows {
            if env.rows[id].first == 0 {
                return Err(Refuse::Raises("warcry modifier without first tag"));
            }
            let item = Item::new(&env.rows, id);
            let scale = effect * item.bonus(&env.rows, &w.tags).or(1.0.into()).num()? * uptime;
            w.temp.push(item.scaled(&env.rows, &w.tags, scale, false)?);
        }
        merge(
            &w.temp,
            &mut w.buffs.group(b.name).items,
            &env.rows,
            &w.tags,
        )?;
    }
    Ok(())
}

fn priority(data: &Static, ring: [f64; 3], s: &Skill, b: &Buff) -> f64 {
    let socket = b.socket.min(8) as f64 * data.socket_priority_base;
    let source = if s.aura {
        data.curse_from_aura
    } else if b.equipment {
        data.curse_from_equipment
    } else {
        0.0
    };
    let slot = if b.equipment && (b.slot == ring[1] || b.slot == ring[2]) {
        ring[0]
    } else {
        b.slot
    };
    b.priority + socket + slot + source
}

fn curse(calc: &mut Calc, data: &Static, env: &Inputs, s: &Skill, b: &Buff, w: &mut Work) -> Step {
    let (db, enemy, mods, cfg) = (env.global, env.enemy, s.of.mods, Some(s.of.cfg));
    condition(calc, db, b.self_cast, !(s.triggered || s.aura))?;
    let mark = s.mark.truthy();
    let ignore = calc.out(s.of.data, f::SKILL_IGNORE_CURSE_LIMIT)?.truthy();
    if !(env.effective
        && (!calc.flag(enemy, None, &[n::HEXPROOF])?.truthy()
            || calc.flag(db, None, &[n::CURSES_IGNORE_HEXPROOF])?.truthy()
            || ignore
            || calc.out(s.of.data, f::SKILL_IGNORE_HEXPROOF)?.truthy())
        || mark)
    {
        return Ok(());
    }
    let ignore = (calc
        .flag(db, cfg, &[n::CURSES_IGNORE_CURSE_LIMIT])?
        .truthy()
        || ignore
        || calc
            .flag(mods, None, &[n::CURSES_IGNORE_CURSE_LIMIT])?
            .truthy())
        && !mark;
    let socket = calc.flag(db, cfg, &[n::SOCKETED_CURSES_ADDITIONAL_LIMIT])?;
    let mut inc = calc.sum(mods, INC, cfg, &[n::CURSE_EFFECT])?
        + calc.sum(enemy, INC, None, &[n::CURSE_EFFECT_ON_SELF])?;
    if s.aura {
        inc += calc.sum(mods, INC, cfg, &[n::AURA_EFFECT])?;
    }
    let mut more =
        calc.more(mods, cfg, &[n::CURSE_EFFECT])? * mod_(calc, mods, cfg, &[n::MAGNITUDE])?;
    if !mark {
        more *= calc.more(enemy, None, &[n::CURSE_EFFECT_ON_SELF])?;
    }
    let scale = if calc
        .flag(db, None, &[n::SELF_AURAS_ONLY_AFFECT_YOU])?
        .truthy()
        && s.aura
    {
        0.0
    } else {
        (1.0 + inc / 100.0) * more
    };
    let buff = b.kind == Kind::CurseBuff;
    let list = &mut w.curse_rows.new_group(b.name).items;
    for &id in &b.rows {
        list.push(Item::new(&env.rows, id).scaled(&env.rows, &w.tags, scale, true)?);
    }
    if buff {
        let scale = (1.0 + calc.sum(db, INC, cfg, &[n::BUFF_EFFECT_ON_SELF])? / 100.0)
            * calc.more(db, cfg, &[n::BUFF_EFFECT_ON_SELF])?;
        for item in list {
            *item = item.scaled(&env.rows, &w.tags, scale, true)?;
        }
    }
    w.curses.push(Curse {
        name: b.name,
        mark: s.mark,
        ignore,
        socket,
        priority: priority(data, env.ring, s, b),
        buff,
    });
    Ok(())
}

pub(super) fn collect(calc: &mut Calc, data: &Static, env: &Inputs, w: &mut Work) -> Step {
    if env.minion {
        return Err(Refuse::Unsupported("buffs with env.minion"));
    }
    if env.export {
        return Err(Refuse::Unsupported("party buff export"));
    }
    w.buffs.used = 0;
    w.guards.used = 0;
    w.debuffs.used = 0;
    w.curse_rows.used = 0;
    w.curses.clear();
    w.flags.clear();
    w.guard_keys.clear();
    w.warcries.clear();
    w.tags.clone_from(&env.tags);
    if env.skills.iter().any(|s| s.spectre && !s.disabled) {
        return Err(Refuse::Unsupported("active Spectre buffs"));
    }
    for s in &env.skills {
        if s.cached {
            return Err(Refuse::Unsupported("cached skill stages"));
        }
        if let Some(keys) = s.stages {
            for name in keys {
                calc.new_mod(
                    s.of.mods,
                    Mod::new(name, BASE, 7.0, From::Text(source::BASE)),
                )?;
            }
        }
    }
    let mut combustion = false;
    for (i, s) in env.skills.iter().enumerate() {
        w.flags.push(s.flags);
        let of = s.of;
        let flame = purple(calc, env.buffs, s)?;
        for b in s
            .list
            .iter()
            .chain(s.flame.iter().filter(|_| flame.is_some()))
        {
            if let Some(var) = &b.cond
                && !calc
                    .engine(Some(of.cfg))
                    .get_condition(of.mods.0, var, false)?
                    .truthy()
            {
                continue;
            }
            if let Some(var) = &b.enemy_cond
                && !calc
                    .engine(None)
                    .get_condition(env.enemy.0, var, false)?
                    .truthy()
            {
                continue;
            }
            match b.kind {
                Kind::Buff | Kind::Guard
                    if env.buffs && (!s.totem || b.allow_totem) && !b.not_player =>
                {
                    let guard = b.kind == Kind::Guard;
                    let generated = s.flame.as_ref().is_some_and(|x| std::ptr::eq(x, b));
                    if !guard && (b.allies || generated && flame.unwrap().1.truthy()) {
                        continue;
                    }
                    w.flags[i].buff = Value::True;
                    if !guard {
                        condition(calc, env.global, b.affected, true)?;
                    }
                    let db = if b.active { of.mods } else { env.global };
                    let scale = buff_effect(calc, of, db, b.active.then_some(of.cfg), b)?;
                    w.temp.clear();
                    for &id in &b.rows {
                        let mut item = Item::new(&env.rows, id);
                        if generated {
                            item.value = flame.unwrap().0.into();
                            item.copied = Some(Value::Nil);
                        }
                        w.temp.push(item.scaled(&env.rows, &w.tags, scale, false)?);
                    }
                    let g = if guard {
                        if !w.guards.all().iter().any(|g| g.name == b.name) {
                            w.guard_keys.push((b.affected, b.vaal.is_some(), b.molten));
                        }
                        w.guards.group(b.name)
                    } else {
                        w.buffs.group(b.name)
                    };
                    merge(&w.temp, &mut g.items, &env.rows, &w.tags)?;
                    if !guard && calc.out(of.data, f::SKILL_THIS_IS_NOT_A_BUFF)?.truthy() {
                        g.not_buff = true;
                    }
                }
                Kind::Warcry if env.buffs => warcry(calc, data, env, s, b, w, i)?,
                Kind::Aura if env.buffs => aura(calc, env, s, b, w, i)?,
                Kind::Debuff | Kind::AuraDebuff => debuff(calc, env, s, b, w, i)?,
                Kind::Curse | Kind::CurseBuff => curse(calc, data, env, s, b, w)?,
                // Links require minions or export. Both refuse above.
                _ => {}
            }
        }
        let db = env.global;
        if calc
            .flag(of.mods, None, &[n::CONDITION_CAN_WITHER])?
            .truthy()
        {
            let effect = if s.minion {
                5.0
            } else {
                (5.0 * (1.0 + calc.sum(db, INC, None, &[n::WITHER_EFFECT])? / 100.0)).floor()
            };
            calc.new_mod(
                db,
                Mod::new(n::WITHER_EFFECT_STACK, MAX, effect, From::Nothing),
            )?;
            if !s.minion {
                calc.new_mod(
                    db,
                    Mod::new(n::WITHER_PLAYER_EFFECT_STACK, MAX, effect, From::Nothing),
                )?;
            }
        }
        for key in [n::APPLY_CRITICAL_WEAKNESS, n::CAN_PARRY] {
            if calc.flag(of.mods, None, &[key])?.truthy() {
                calc.new_mod(db, Mod::new(key, FLAG, true, From::Nothing))?;
            }
        }
        if calc
            .flag(env.enemy, None, &[n::CONDITION_IGNITED])?
            .truthy()
            && (s.damage || s.attack)
            && !combustion
            && s.combustion
            && !calc
                .flag(
                    of.mods,
                    Some(of.cfg),
                    &[n::CANNOT_INFLICT[Inflicted::Ignite]],
                )?
                .truthy()
        {
            let value = calc.sum(of.mods, BASE, Some(of.cfg), &[n::COMBUSTION_FIRE_RESIST])?;
            let mut row = calc.row(env.rows[env.combustion].row).clone();
            row.value = value.into();
            calc.over.write_row(calc.base, env.enemy.0, row, false)?;
            combustion = true;
        }
        if s.minion_skills {
            return Err(Refuse::Unsupported("minion skill buffs"));
        }
    }
    Ok(())
}
