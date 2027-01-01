//! CalcPerform 3241-3535 (pin). The minion sources are empty.
use super::*;

fn priority_slot(curses: &[Curse], slots: &mut Vec<usize>, id: usize, limit: f64) {
    let c = curses[id];
    let mut chosen = None;
    for (i, &other) in slots.iter().enumerate() {
        let old = curses[other];
        if old.name == c.name {
            if old.priority < c.priority {
                slots[i] = id;
            }
            return;
        }
        // Lua keeps the last lower-priority slot, not the lowest.
        if old.priority < c.priority {
            chosen = Some(i);
        }
    }
    if slots.len() as f64 + 1.0 <= limit {
        slots.push(id);
    } else if let Some(i) = chosen {
        slots[i] = id;
    }
}

fn additional(curses: &[Curse], slots: &mut Vec<usize>, id: usize, limit: Option<f64>) {
    let mut skip = false;
    for (i, slot) in slots.iter_mut().enumerate() {
        let old = curses[*slot];
        if old.name == curses[id].name {
            if old.priority < curses[id].priority {
                *slot = id;
            }
            return;
        }
        if limit.is_some_and(|x| (i + 1) as f64 >= x) {
            skip = true;
        }
    }
    if !skip {
        slots.push(id);
    }
}

pub(super) fn select(calc: &mut Calc, env: &Inputs, w: &mut Work) -> Step {
    let db = env.global;
    if !calc.list(db, None, &[n::EXTRA_CURSE])?.is_empty() {
        return Err(Refuse::Unsupported(
            "ExtraCurse requires mergeSkillInstanceMods",
        ));
    }
    party::curses(calc, env, w)?;
    let power = if calc
        .flag(db, None, &[n::CURSE_LIMIT_IS_MAXIMUM_POWER_CHARGES])?
        .truthy()
    {
        calc.out(env.output, f::POWER_CHARGES_MAX)?
    } else {
        Value::Nil
    };
    let limit = if power.truthy() {
        power.num()?
    } else {
        calc.sum(db, BASE, None, &[n::ENEMY_CURSE_LIMIT])?
    };
    calc.set_out(env.output, f::ENEMY_CURSE_LIMIT, limit)?;
    let marks = calc.sum(db, BASE, None, &[n::ENEMY_MARK_LIMIT])?;
    calc.set_out(env.output, f::ENEMY_MARK_LIMIT, marks)?;
    w.slots.clear();
    w.marks.clear();
    for (id, c) in w.curses.iter().enumerate() {
        if c.ignore || c.socket.truthy() {
            continue;
        }
        if env
            .skills
            .iter()
            .any(|s| s.aura && s.list.first().is_some_and(|b| b.name == c.name))
            && calc
                .flag(db, None, &[n::SELF_AURAS_ONLY_AFFECT_YOU])?
                .truthy()
        {
            continue;
        }
        if c.mark.truthy() {
            priority_slot(&w.curses, &mut w.marks, id, marks);
        } else {
            priority_slot(&w.curses, &mut w.slots, id, limit);
        }
    }
    w.slots.extend_from_slice(&w.marks);
    for (id, c) in w.curses.iter().enumerate() {
        if c.ignore {
            additional(&w.curses, &mut w.slots, id, None);
        }
        if c.socket.truthy() {
            let limit = calc.sum(db, BASE, None, &[n::SOCKETED_CURSES_HEX_LIMIT_VALUE])?;
            additional(&w.curses, &mut w.slots, id, Some(limit));
        }
    }
    w.selected.clear();
    let mut normal = false;
    for (i, &(_, vaal, molten)) in w.guard_keys.iter().enumerate() {
        if molten {
            w.selected.clear();
            normal = false;
            w.selected.push(i);
            break;
        } else if vaal {
            w.selected.push(i);
        } else if !normal {
            w.selected.push(i);
            normal = true;
        }
    }
    if normal {
        calc.set_condition(db, c::AFFECTED_BY_NON_VAAL_GUARD_SKILL, true)?;
    }
    for &i in &w.selected {
        calc.set_condition(db, c::AFFECTED_BY_GUARD_SKILL, true)?;
        effects::condition(calc, db, w.guard_keys[i].0, true)?;
        let g = &w.guards.lists[i];
        merge(
            &g.items,
            &mut w.buffs.group(g.name).items,
            &env.rows,
            &w.tags,
        )?;
    }
    Ok(())
}

/// Bind Lua's pairs order once, on the unchanged snapshot only.
/// Candidates must reproduce both membership and insertion order.
pub(super) struct Order {
    inserted: Vec<Sym>,
    indices: Vec<usize>,
}
impl Order {
    pub fn bind(base: &Groups, keys: &[Sym]) -> Step<Self> {
        let inserted: Vec<_> = base.all().iter().map(|g| g.name).collect();
        let mut indices = Vec::new();
        for key in keys {
            let Some(i) = inserted.iter().position(|k| k == key) else {
                return Err(Refuse::Unsupported("unknown buff order key"));
            };
            if indices.contains(&i) {
                return Err(Refuse::Unsupported("duplicate buff order key"));
            }
            indices.push(i);
        }
        if indices.len() != inserted.len() {
            return Err(Refuse::Unsupported("incomplete buff order"));
        }
        Ok(Self { inserted, indices })
    }
    pub(super) fn check(&self, groups: &Groups) -> Step {
        if self
            .inserted
            .iter()
            .copied()
            .ne(groups.all().iter().map(|g| g.name))
        {
            return Err(Refuse::Unsupported("changed buff key insertion order"));
        }
        Ok(())
    }
}
pub(crate) struct Orders {
    pub(super) buffs: Order,
    pub(super) debuffs: Order,
}

// Keep the original payload and first-tag identities alongside the engine
// row. The engine reads the replaced number of a copied payload via Scaled.
pub(super) fn add(
    calc: &mut Calc,
    env: &Inputs,
    db: Db,
    item: Item,
    written: &mut Vec<(u32, Item)>,
) -> Step {
    let t = &env.rows[item.template];
    let mut row = calc.row(t.row).clone();
    row.name = item.name;
    if t.target == Target::Direct {
        row.value = item.value;
    } else if item.copied.is_some()
        && let (Value::Ref(id), Value::Num(x)) = (row.value, item.value)
    {
        row.value = Value::Scaled(id, x);
        if t.scales_inner && matches!(row.inner, Value::Num(_)) {
            row.inner = item.value;
        }
    }
    let index = calc.over.write_row(calc.base, db.0, row, false)?;
    written.push((index, item));
    Ok(())
}

pub(super) fn apply(calc: &mut Calc, env: &Inputs, w: &mut Work, orders: &Orders) -> Step {
    let (db, enemy) = (env.global, env.enemy);
    orders.buffs.check(&w.buffs)?;
    orders.debuffs.check(&w.debuffs)?;
    w.written.clear();
    for &i in &orders.buffs.indices {
        let group = &w.buffs.lists[i];
        for &item in &group.items {
            add(calc, env, db, item, &mut w.written)?;
        }
        if !group.not_buff {
            increment(calc, db, m::BUFF_ON_SELF)?;
        }
    }
    for &i in &orders.debuffs.indices {
        for &item in &w.debuffs.lists[i].items {
            add(calc, env, enemy, item, &mut w.written)?;
        }
    }
    let count = w
        .slots
        .iter()
        .filter(|&&id| !w.curses[id].mark.truthy())
        .count();
    calc.set_multiplier(db, m::CURSE_ON_ENEMY, count as f64)?;
    for &id in &w.slots {
        let curse = w.curses[id];
        calc.set_condition(
            enemy,
            if curse.mark.truthy() {
                c::MARKED
            } else {
                c::CURSED
            },
            true,
        )?;
        for &item in &w.curse_rows.lists[id].items {
            add(
                calc,
                env,
                if curse.buff { db } else { enemy },
                item,
                &mut w.written,
            )?;
        }
    }
    let cap = calc.sum(db, BASE, None, &[n::IMPALE_STACKS_MAX])?
        * (1.0 + calc.sum(db, BASE, None, &[n::IMPALE_ADDITIONAL_DURATION_CHANCE])? / 100.0);
    let key = &[n::MULTIPLIER_IMPALE_STACKS];
    let replace = calc.has_mod(enemy, BASE, None, key)?;
    if !replace || calc.sum(enemy, BASE, None, key)? > cap {
        let mut row = calc.row(env.rows[env.impale].row).clone();
        row.value = cap.into();
        calc.over.write_row(calc.base, enemy.0, row, replace)?;
    }
    for (value, _) in calc.list(db, None, &[n::EXTRA_AURA])? {
        let payload = env.payload(value)?;
        let mut item = Item::new(&env.rows, payload.row);
        if !payload.only_allies {
            let keys = &[n::BUFF_EFFECT_ON_SELF, n::AURA_EFFECT_ON_SELF];
            let inc = calc.sum(db, INC, None, keys)?;
            let more = calc.more(db, None, keys)?;
            add(
                calc,
                env,
                db,
                item.scaled(&env.rows, &w.tags, (1.0 + inc / 100.0) * more, false)?,
                &mut w.written,
            )?;
            if !payload.not_buff {
                increment(calc, db, m::BUFF_ON_SELF)?;
            }
        }
        if !calc
            .flag(db, None, &[n::SELF_AURAS_CANNOT_AFFECT_ALLIES])?
            .truthy()
            && env.skills[env.main].totem
            && !env.rows[payload.row].no_totem
        {
            let name = env.rows[payload.row]
                .totem
                .ok_or(Refuse::Unsupported("missing totem modifier name"))?;
            item.name = name;
            item.copied = Some(item.bonus(&env.rows, &w.tags));
            add(calc, env, db, item, &mut w.written)?;
        }
    }
    party::extra(calc, env, w)?;
    for (value, _) in calc.list(db, None, &[n::AFFECTED_BY_AURA_MOD])? {
        let actors = env
            .affected
            .as_ref()
            .ok_or(Refuse::Raises("affectedByAura is nil"))?;
        for &actor in actors {
            let item = Item::new(&env.rows, env.payload(value)?.row);
            add(calc, env, actor, item, &mut w.written)?;
        }
    }
    Ok(())
}
