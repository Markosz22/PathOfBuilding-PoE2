//! Entry points for the comparisons with Lua in native/bench_store.lua and
//! native/audit/calc_names.py. Production does not call them.
use super::cfg::{Conds, Parent, Stats};
use super::names::{Condition, Field, LISTS, Multiplier, Name};
use super::query::{Binding, Calc, Db, From, Mod, Reads, Tags};
use super::{Refuse, tools};
use crate::store::{
    self, Cfg, CfgArg, Eval, Fail, KeyKind, NONE, Probed, Query, ROW, ROW_UNSUPPORTED, Rows,
    StoreHandle, StoreReply, Sym, Value, Var,
};
use std::ffi::c_char;

/// What a handle needs to answer packed queries through the typed calls.
pub(crate) struct Typed {
    binding: Binding,
    reads: Reads,
    /// Symbols of the packed condition and stat positions
    conditions: Vec<Sym>,
    stats: Vec<Field>,
    /// Rows whose tags the two lists above cover
    rows: u32,
}

impl Typed {
    fn new(handle: &StoreHandle) -> Typed {
        Typed {
            binding: Binding::find(&handle.base),
            reads: Reads::new(&handle.base),
            conditions: Vec::new(),
            stats: Vec::new(),
            rows: 0,
        }
    }
    fn learn(&mut self, tags: &[store::Tag]) {
        let set = |list: &mut Vec<u32>, at: u32, value| {
            if at != NONE {
                list.resize(list.len().max(at as usize + 1), NONE);
                list[at as usize] = value;
            }
        };
        let stats = &mut self.stats;
        for tag in tags {
            tag.probes(
                |var| set(&mut self.conditions, var.probe, var.sym),
                |stat| {
                    if stat.probe != NONE {
                        let len = stats.len().max(stat.probe as usize + 1);
                        stats.resize(len, Field::NIL);
                        stats[stat.probe as usize] = stat.field;
                    }
                },
            );
        }
    }
}

/// The packed values as a chain of two tables, so that lookups use both.
fn table(calc: &mut Calc, typed: &Typed, values: &Probed, var: &Var) -> Conds {
    let mut own = vec![];
    let mut parent = vec![];
    for (i, (&sym, &value)) in typed.conditions.iter().zip(&values.values).enumerate() {
        if sym != NONE && !matches!(value, Value::Nil) {
            let half = if i % 2 == 0 { &mut own } else { &mut parent };
            half.push((sym, value));
        }
    }
    if var.kind == KeyKind::Text && !matches!(values.root, Value::Nil) {
        own.push((var.sym, values.root));
    }
    let cfgs = &mut calc.over.cfgs;
    let parent = cfgs.add_conditions(&parent, Parent::None);
    Conds::Table(cfgs.add_conditions(&own, Parent::Table(parent)))
}

fn cfg(calc: &mut Calc, typed: &Typed, query: &Query, packed: &Cfg) -> Cfg {
    let mut cfg = packed.clone();
    for conds in [&mut cfg.skill_cond, &mut cfg.override_cond] {
        if let Some(Conds::Packed(values)) = conds {
            *conds = Some(table(calc, typed, values, &query.var));
        }
    }
    if let Some(Stats::Packed(values)) = &cfg.skill_stats {
        let frame = calc.add_frame();
        let mut set = |field, value| {
            let _ = calc.set_out(frame, field, value);
        };
        for (&field, &value) in typed.stats.iter().zip(&values.values) {
            if field != Field::NIL {
                set(field, value);
            }
        }
        if query.stat.kind == KeyKind::Text {
            set(query.stat.field, values.root);
        }
        cfg.skill_stats = Some(Stats::Frame(frame.0));
    }
    cfg
}

/// The constant for a symbol, or the symbol itself.
fn name(calc: &Calc, sym: Sym) -> Name {
    if sym == NONE {
        return Name::NIL;
    }
    let name = Name::find(sym, &calc.view().text(sym).bytes);
    if calc.binding.name(name) == sym {
        name
    } else {
        Name::symbol(sym)
    }
}

/// The engine's own error, which Refuse shortens.
fn fail(refuse: Refuse) -> Fail {
    match refuse {
        Refuse::NilArithmetic => Fail::Lua("attempt to perform arithmetic on a nil value"),
        Refuse::Raises(reason) => Fail::Lua(reason),
        Refuse::Source(row) => Fail::Source(row),
        Refuse::Unsupported(reason) => Fail::Unsupported(reason),
    }
}

/// Engine::run with the typed calls. Divisors that EvalMod would store in tags
/// are not compared, because the typed calls do not return them.
fn run(calc: &mut Calc, typed: &Typed, query: &Query, out: &mut Rows) -> Eval<()> {
    let id = match &query.cfg {
        CfgArg::Nil => None,
        CfgArg::False | CfgArg::Raises => {
            return Err(Fail::Unsupported("no typed cfg is not a table"));
        }
        CfgArg::Fields(packed) => {
            let cfg = cfg(calc, typed, query, packed);
            Some(calc.over.cfgs.add(cfg))
        }
    };
    let calc = &*calc;
    let db = Db(query.store);
    let count = query.names.count.min(query.names.list.len());
    let mut names: Vec<_> = query.names.list[..count]
        .iter()
        .map(|&sym| name(calc, sym))
        .collect();
    names.resize(query.names.count, Name::NIL);
    let first = names.first().copied().unwrap_or(Name::NIL);
    let kind = query.kind;
    let method = query.method();
    let value = match (method, kind) {
        (0, Some(kind)) => calc.sum(db, kind, id, &names).map(Value::Num),
        (1, _) => calc.more(db, id, &names).map(Value::Num),
        (2, _) => calc.flag(db, id, &names),
        (3, _) => calc.override_(db, id, &names),
        (4, _) => {
            *out = calc.list(db, id, &names).map_err(fail)?;
            return Ok(());
        }
        (5, _) => {
            *out = calc.tabulate(db, kind, id, &names).map_err(fail)?;
            return Ok(());
        }
        (6, _) => calc.max(db, id, &names),
        (7, Some(kind)) => calc.has_mod(db, kind, id, &names).map(Value::from),
        (8, Some(kind)) => calc.sum_positive(db, kind, id, first).map(Value::Num),
        (9, Some(kind)) => calc.sum_negative(db, kind, id, first).map(Value::Num),
        (10, _) => {
            let bytes = |var: &Var| calc.view().text(var.sym).bytes.clone();
            let var = &query.var;
            let known = (var.kind == KeyKind::Text)
                .then(|| Condition::find(var.sym, &bytes(var)))
                .filter(|known| known.index() < super::names::condition::COUNT)
                .filter(|&known| calc.binding.condition(known).name == var.name);
            match known {
                Some(known) => calc.get_condition(db, known, id, query.no_mod),
                None => Ok(calc.engine(id).get_condition(db.0, var, query.no_mod)?),
            }
        }
        (11, _) => {
            let bytes = |var: &Var| calc.view().text(var.sym).bytes.clone();
            let var = &query.var;
            let known = (var.kind == KeyKind::Text)
                .then(|| Multiplier::find(var.sym, &bytes(var)))
                .filter(|known| known.index() < super::names::multiplier::COUNT)
                .filter(|&known| calc.binding.multiplier(known).name == var.name);
            match known {
                Some(known) => calc.get_multiplier(db, known, id, query.no_mod),
                None => Ok(calc
                    .engine(id)
                    .get_multiplier(Some(db.0), var, query.no_mod)?),
            }
        }
        (12, _) if query.stat.kind == KeyKind::Text => calc.get_stat(db, query.stat.field, id),
        (12, _) => Ok(calc.engine(id).get_stat(Some(db.0), &query.stat)?),
        (13, _) => {
            let row = query.arena.rows.first();
            let row = row.ok_or(Fail::Unsupported("EvalMod without a modifier"))?;
            if row.bits & ROW_UNSUPPORTED != 0 {
                return Err(Fail::Unsupported(ROW));
            }
            let value = calc.engine(id).eval_row(db.0, row, None)?;
            out.extend(value.map(|value| (value, NONE)));
            return Ok(());
        }
        _ => return Err(Fail::Unsupported("no typed call without a type")),
    };
    let value = value.map_err(fail)?;
    if value.truthy() || !matches!(method, 2 | 3) {
        out.push((value, NONE));
    }
    Ok(())
}

/// Calls `body` with a query's texts and cfg in place, then takes them away.
fn with<T>(
    handle: &mut StoreHandle,
    query: &mut Query,
    body: impl FnOnce(&mut Calc, &Typed, &Query) -> T,
) -> T {
    let mut typed = handle
        .typed
        .take()
        .unwrap_or_else(|| Box::new(Typed::new(handle)));
    let StoreHandle { base, over, .. } = &mut *handle;
    // Rows of an earlier candidate may have used the same positions.
    let from = if typed.rows == 0 { 0 } else { base.counts.rows };
    for id in from..over.counts.rows {
        let view = store::View { base, over };
        typed.learn(&view.row(id).tags);
    }
    typed.rows = base.counts.rows;
    for row in &query.arena.rows {
        typed.learn(&row.tags);
    }
    let strings = over.arena.strings.len();
    let texts = std::mem::take(&mut query.arena.strings);
    over.counts.strings += texts.len() as u32;
    over.arena.strings.extend(texts);
    let (frames, cfgs) = (over.frames.point(), over.cfgs.len());
    let mut calc = Calc {
        base,
        over: &mut *over,
        binding: &typed.binding,
        reads: Some(&typed.reads),
    };
    let result = body(&mut calc, &typed, query);
    over.frames.rewind(frames);
    over.cfgs.truncate(cfgs);
    over.counts.strings -= (over.arena.strings.len() - strings) as u32;
    over.arena.strings.truncate(strings);
    handle.typed = Some(typed);
    result
}

/// pob_store_query through the typed calls.
///
/// # Safety
/// As for pob_store_query.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_calc_query(
    handle: &mut StoreHandle,
    data: *const u8,
    len: usize,
    reply: &mut StoreReply,
) -> i32 {
    // SAFETY: forwarded from the caller.
    let data = unsafe { store::bytes(data, len) };
    let (code, result) = store::guarded(|| {
        let mut query = match Query::load(data, &handle.base, &handle.over) {
            Ok(query) => query,
            Err(reason) => return (store::MALFORMED, StoreReply::new(reason)),
        };
        let mut out = Rows::new();
        let result = with(handle, &mut query, |calc, typed, query| {
            run(calc, typed, query, &mut out)
        });
        handle.reply(result, out, Rows::new())
    });
    *reply = result;
    code
}

/// Compares a cfg of the pack with that of a packed query, field by field and
/// for every condition of a packed tag. 0 if they are the same.
///
/// # Safety
/// As for pob_store_query.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_calc_compare_cfg(
    handle: &mut StoreHandle,
    data: *const u8,
    len: usize,
    at: usize,
) -> i32 {
    // SAFETY: forwarded from the caller.
    let data = unsafe { store::bytes(data, len) };
    let Ok(mut query) = Query::load(data, &handle.base, &handle.over) else {
        return store::MALFORMED;
    };
    with(handle, &mut query, |calc, typed, query| {
        let (CfgArg::Fields(live), Some(id)) = (&query.cfg, calc.over.cfgs.packed(at)) else {
            return store::MALFORMED;
        };
        let cfgs = &calc.over.cfgs;
        let held = cfgs.get(id);
        let same_conds = |held: &Option<Conds>, live: &Option<Conds>| match (held, live) {
            (Some(Conds::Table(table)), Some(Conds::Packed(live))) => {
                let mut values = typed.conditions.iter().zip(&live.values);
                values.all(|(&sym, &live)| sym == NONE || cfgs.condition(*table, sym).same(live))
            }
            (held, live) => held.is_none() && live.is_none(),
        };
        let rest = |cfg: &Cfg| {
            let mut cfg = cfg.clone();
            (cfg.skill_cond, cfg.override_cond) = (None, None);
            format!("{cfg:?}")
        };
        let same = same_conds(&held.skill_cond, &live.skill_cond)
            && same_conds(&held.override_cond, &live.override_cond)
            && rest(held) == rest(live);
        i32::from(!same)
    })
}

/// A condition of a cfg of the pack: 0 nil, 1 false, 2 true, 3 another value,
/// or -1 without such a table.
///
/// # Safety
/// `text` has `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_calc_cfg_condition(
    handle: &StoreHandle,
    at: usize,
    overrides: bool,
    text: *const u8,
    len: usize,
) -> i32 {
    // SAFETY: forwarded from the caller.
    let text = unsafe { store::bytes(text, len) };
    let cfgs = &handle.over.cfgs;
    let Some(id) = cfgs.packed(at) else { return -1 };
    let cfg = cfgs.get(id);
    let conds = if overrides {
        &cfg.override_cond
    } else {
        &cfg.skill_cond
    };
    let Some(Conds::Table(table)) = conds else {
        return -1;
    };
    let mut strings = handle.base.arena.strings.iter();
    let sym = strings.position(|known| *known.bytes == *text);
    match sym.map_or(Value::Nil, |sym| cfgs.condition(*table, sym as Sym)) {
        Value::Nil => 0,
        Value::False => 1,
        Value::True => 2,
        _ => 3,
    }
}

/// Writes a field that has a constant. Not 0 if the actor has no output.
///
/// # Safety
/// `text` has `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_calc_set_output(
    handle: &mut StoreHandle,
    actor: u32,
    text: *const u8,
    len: usize,
    kind: u32,
    number: f64,
) -> i32 {
    // SAFETY: forwarded from the caller.
    let field = Field::find(NONE, unsafe { store::bytes(text, len) });
    if field == Field::NIL || actor as usize >= handle.base.actors.len() {
        return store::MALFORMED;
    }
    let value = match kind {
        0 => Value::Nil,
        1 => Value::False,
        2 => Value::True,
        _ => Value::Num(number),
    };
    i32::from(!handle.over.frames.set(actor, field, value))
}

/// Writes skillData.ManaReservedBase. Not 0 if the actor has no such skill.
#[unsafe(no_mangle)]
pub extern "C" fn pob_calc_set_mana_reserved(
    handle: &mut StoreHandle,
    actor: u32,
    skill: u32,
    number: f64,
) -> i32 {
    if actor as usize >= handle.base.actors.len() {
        return store::MALFORMED;
    }
    let StoreHandle { base, over, .. } = handle;
    let value = Value::Num(number);
    i32::from(over.set_mana_reserved(base, actor, skill, value).is_err())
}

/// NewMod or ReplaceMod with the value, source, masks and tags of `row`, its
/// tags converted unless `multiplier` is 1. Returns the new row or NONE.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "C" fn pob_calc_copy_mod(
    handle: &mut StoreHandle,
    db: u32,
    row: u32,
    sym: u32,
    multiplier: f64,
    minion_mods: bool,
    replaces: bool,
    precision: u32,
) -> u32 {
    if handle.typed.is_none() {
        handle.typed = Some(Box::new(Typed::new(handle)));
    }
    let StoreHandle {
        base, over, typed, ..
    } = handle;
    let Some(typed) = typed else { return NONE };
    let precision = (precision != NONE).then_some((sym, precision));
    typed.binding.set_precision(precision.into_iter().collect());
    if row >= over.counts.rows || db as usize >= base.stores.len() || sym >= over.counts.strings {
        return NONE;
    }
    let mut calc = Calc {
        base,
        over,
        binding: &typed.binding,
        reads: None,
    };
    let old = calc.row(row);
    let tags = if multiplier == 1.0 {
        Tags::Of(row)
    } else {
        Tags::Converted {
            row,
            multiplier,
            minion_mods,
        }
    };
    let new = Mod {
        name: name(&calc, sym),
        kind: old.kind,
        value: old.value,
        source: From::Row(row),
        flags: old.flags,
        keywords: old.keywords,
        tags,
    };
    let result = if replaces {
        calc.replace_mod(Db(db), new)
    } else {
        calc.new_mod(Db(db), new)
    };
    result.unwrap_or(NONE)
}

/// A digest of everything a query can read.
#[unsafe(no_mangle)]
pub extern "C" fn pob_calc_state(handle: &StoreHandle) -> u64 {
    let state = handle.over.state(&handle.base);
    state.iter().fold(0xcbf2_9ce4_8422_2325, |hash, word| {
        (hash ^ word).wrapping_mul(0x0100_0000_01b3).rotate_left(5)
    })
}

/// round, round with decimals, floor with decimals, square, C pow, min, max, pow
/// with a fixed and a computed exponent, power of ten. NaN if refused.
#[unsafe(no_mangle)]
pub extern "C" fn pob_calc_math(code: u32, x: f64, y: f64) -> f64 {
    match code {
        0 => tools::round(x),
        1 => tools::round_to(x, y as u32),
        2 => tools::floor_to(x, y as u32),
        3 => x * x,
        4 => tools::c_pow(x, y),
        5 => tools::min(x, y),
        6 => tools::max(x, y),
        7 => tools::pow(x, tools::Exponent::Fixed(y)).unwrap_or(f64::NAN),
        8 => tools::pow(x, tools::Exponent::Computed(y)).unwrap_or(f64::NAN),
        9 => tools::power_of_ten(y as u32),
        _ => f64::NAN,
    }
}

/// A line of names.rs: list, constant and pattern, then the texts of each key,
/// or the text at `index` if it is not NONE. Returns the length, 0 past the end.
///
/// # Safety
/// `out` has room for `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_calc_name(
    line: usize,
    index: u32,
    out: *mut c_char,
    capacity: usize,
) -> usize {
    let mut lines = LISTS.iter().flat_map(|(list, patterns, texts)| {
        let mut at = 0;
        patterns.iter().map(move |pattern| {
            let start = at;
            at += pattern.len() as usize;
            (list, pattern, start..at, texts)
        })
    });
    let Some((list, pattern, range, texts)) = lines.nth(line) else {
        return 0;
    };
    let text = if index == NONE {
        let mut fields = vec![
            list.to_string(),
            pattern.constant.into(),
            pattern.text.into(),
        ];
        fields.extend(pattern.keys.iter().map(|texts| texts.join("\x1f")));
        fields.join("\x1e")
    } else {
        match texts().all[range].get(index as usize) {
            Some(text) => text.clone(),
            None => return 0,
        }
    };
    let len = text.len().min(capacity);
    // SAFETY: the caller provides `capacity` writable bytes.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), out.cast(), len) };
    len
}
