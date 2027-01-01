//! What party members give, CalcPerform 3105-3226, 3285-3306 and 3516-3520 at the pin.
use super::effects::condition;
use super::*;

#[derive(PartialEq, Clone, Copy)]
pub(super) enum Given {
    Other,
    Aura,
    VaalAura,
    Debuff,
    VaalDebuff,
    Warcry,
    Link,
    Curse,
    Mark,
    Extra,
}

/// One entry of the tables of the party, which are in the order of pairs
pub(super) struct Ally {
    pub(super) kind: Given,
    pub(super) name: Sym,
    pub(super) rows: Vec<usize>,
    pub(super) effect: f64,
    pub(super) affected: Sym,
    pub(super) vaal: Option<Sym>,
}

impl Inputs {
    /// `allyBuffs[kind][name].effectMult / 100`
    pub(super) fn ally(&self, kind: Given, name: Sym) -> Option<f64> {
        let ally = self.party.iter().find(|a| a.kind == kind && a.name == name);
        ally.map(|a| a.effect / 100.0)
    }
}

fn affected(calc: &Calc, db: Db, a: &Ally) -> Step<bool> {
    Ok(calc.condition_named(db, a.affected)?.truthy())
}

/// The effect of auras on the player: increased and more
fn on_self(calc: &Calc, db: Db) -> Step<(f64, f64)> {
    let names = &[n::BUFF_EFFECT_ON_SELF, n::AURA_EFFECT_ON_SELF];
    Ok((calc.sum(db, INC, None, names)?, calc.more(db, None, names)?))
}

pub(super) fn buffs(calc: &mut Calc, env: &Inputs, w: &mut Work) -> Step {
    let db = env.global;
    for a in &env.party {
        let mut scale = a.effect / 100.0;
        match a.kind {
            Given::Other => {
                condition(calc, db, a.affected, true)?;
                let (inc, more) = on_self(calc, db)?;
                scale = (a.effect + inc) / 100.0 * more;
            }
            Given::Aura | Given::VaalAura => {
                let immune = calc.flag(db, None, &[n::ALLIES_AURAS_CANNOT_AFFECT_SELF])?;
                if immune.truthy() || affected(calc, db, a)? {
                    continue;
                }
                calc.set_condition(db, c::AFFECTED_BY_AURA, true)?;
                if let Some(key) = a.vaal {
                    condition(calc, db, key, true)?;
                }
                condition(calc, db, a.affected, true)?;
            }
            Given::Debuff | Given::VaalDebuff => {
                if !env.effective || affected(calc, env.enemy, a)? {
                    continue;
                }
                condition(calc, env.enemy, a.affected, true)?;
                condition(calc, db, a.affected, true)?;
            }
            Given::Warcry | Given::Link => {
                if affected(calc, db, a)? {
                    continue;
                }
                let by = if a.kind == Given::Link {
                    c::AFFECTED_BY_LINK
                } else {
                    c::AFFECTED_BY_WARCRY
                };
                calc.set_condition(db, by, true)?;
                condition(calc, db, a.affected, true)?;
            }
            Given::Curse | Given::Mark | Given::Extra => continue,
        }
        w.temp.clear();
        for &id in &a.rows {
            let item = Item::new(&env.rows, id);
            let scale = if a.kind == Given::Warcry {
                scale * item.bonus(&env.rows, &w.tags).or(1.0.into()).num()?
            } else {
                scale
            };
            w.temp.push(item.scaled(&env.rows, &w.tags, scale, false)?);
        }
        let groups = if matches!(a.kind, Given::Debuff | Given::VaalDebuff) {
            &mut w.debuffs
        } else {
            &mut w.buffs
        };
        merge(&w.temp, &mut groups.group(a.name).items, &env.rows, &w.tags)?;
    }
    Ok(())
}

pub(super) fn curses(calc: &Calc, env: &Inputs, w: &mut Work) -> Step {
    for a in &env.party {
        let mut scale = a.effect / 100.0;
        let mark = match a.kind {
            Given::Mark => Value::True,
            Given::Curse => {
                scale *= calc.more(env.enemy, None, &[n::CURSE_EFFECT_ON_SELF])?;
                Value::Nil
            }
            _ => continue,
        };
        let list = &mut w.curse_rows.new_group(a.name).items;
        for &id in &a.rows {
            list.push(Item::new(&env.rows, id).scaled(&env.rows, &w.tags, scale, true)?);
        }
        w.curses.push(Curse {
            name: a.name,
            mark,
            ignore: false,
            socket: Value::Nil,
            priority: 0.0,
            buff: false,
        });
    }
    Ok(())
}

pub(super) fn extra(calc: &mut Calc, env: &Inputs, w: &mut Work) -> Step {
    for a in env.party.iter().filter(|a| a.kind == Given::Extra) {
        let (inc, more) = on_self(calc, env.global)?;
        for &id in &a.rows {
            let item = Item::new(&env.rows, id);
            let item = item.scaled(&env.rows, &w.tags, (1.0 + inc / 100.0) * more, false)?;
            apply::add(calc, env, env.global, item, &mut w.written)?;
        }
    }
    Ok(())
}
