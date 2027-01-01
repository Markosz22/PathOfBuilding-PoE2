//! Audit boundary for native/audit/shadow_start.py. NativeStore packs the live
//! rows and actors. The attachment has what the query engine never needs, then
//! the results that no store or output table holds.
use super::*;
use crate::calc::data::{outcome, shared};
use crate::calc::input::Input;
use crate::calc::names::field;
use crate::calc::output::Frame;
use crate::calc::query::Binding;
use crate::store::{Overlay, Snapshot, View, bytes};
use std::collections::HashMap;

fn setup(base: &mut Snapshot) -> Result<Binding, String> {
    let mut binding = Binding::install(base);
    let texts = base.arena.strings.iter().zip(0..);
    let ids: HashMap<&[u8], u32> = texts.map(|(text, id)| (&*text.bytes, id)).collect();
    let data = shared().ok_or("no static data")?;
    let all = data.high_precision_mods.0.iter();
    let more = all.filter(|(_, kind, _)| &**kind == b"MORE");
    let more = more.filter_map(|(name, _, digits)| Some((*ids.get(&**name)?, *digits as u32)));
    let more = more.collect();
    binding.set_precision(more);
    Ok(binding)
}

fn refused(why: Refuse) -> String {
    format!("refused {why:?}")
}

/// # Safety
/// The caller owns readable packs and an aligned attachment for this call. The
/// returned error lives until the next data::answer on the same thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_start_check(
    packs: *const *const u8,
    sizes: *const usize,
    words: *const u32,
    count: usize,
    timing: &mut f64,
    len: &mut usize,
) -> *const u8 {
    // SAFETY: shadow_start.lua keeps four packs and the words alive. A pack that
    // it does not have is empty.
    let (packs, words) = unsafe {
        let pack = |i| bytes(*packs.add(i), *sizes.add(i));
        let words = std::slice::from_raw_parts(words, count);
        ([pack(0), pack(1), pack(2), pack(3)], words)
    };
    outcome(len, || check(packs, words, timing))
}

thread_local! {
    static WORK: std::cell::RefCell<Work> = std::cell::RefCell::default();
}

/// What a later pair of packs holds, besides what CP 3234-3242 does
const KEYSTONES: u32 = 1;
const CLOSING: u32 = 2;

/// Turns a number of calls into the time of one in microseconds.
fn timed(timing: &mut f64, mut call: impl FnMut() -> Result<(), String>) -> Result<(), String> {
    let runs = std::mem::take(timing);
    let start = std::time::Instant::now();
    for _ in 0..runs as u32 {
        call()?;
    }
    if runs > 0.0 {
        *timing = start.elapsed().as_secs_f64() * 1e6 / runs;
    }
    Ok(())
}

/// Compares perform with the first two packs. With the other two, which have
/// the same rows and symbols, it compares what runs after the buffs instead.
fn check(packs: [&[u8]; 4], words: &[u32], timing: &mut f64) -> Result<(), String> {
    let [before, after, later, last] = packs;
    let mut base = Snapshot::load(before)?;
    let binding = setup(&mut base)?;
    let mut over = Overlay::new(&base);
    let mut calc = Calc {
        base: &base,
        over: &mut over,
        binding: &binding,
        reads: None,
    };
    let mut r = Input::new(words);
    let env = r.start(&calc);
    let orders = r.start_orders();
    let part = r.word();
    let data = shared().ok_or("no static data")?;
    // One memory for all calls, as a ranking has it, so that a leftover shows
    WORK.with_borrow_mut(|work| {
        perform(&mut calc, data, &env, work, &orders).map_err(refused)?;
        if later.is_empty() {
            timed(timing, || {
                calc.over.reset(&base);
                perform(&mut calc, data, &env, work, &orders).map_err(refused)
            })?;
        }
        if !later.is_empty() {
            let mut base = Snapshot::load(later)?;
            let binding = setup(&mut base)?;
            let mut over = Overlay::new(&base);
            let mut calc = Calc {
                base: &base,
                over: &mut over,
                binding: &binding,
                reads: None,
            };
            match part {
                KEYSTONES => {
                    merge_keystones(&mut calc, &env, work).map_err(refused)?;
                    r.keystones(work)?;
                }
                CLOSING => {
                    let branches = Branches::default();
                    closing(&mut calc, data, &env, work, &branches).map_err(refused)?;
                    let applied = work.applied.clone();
                    timed(timing, || {
                        calc.over.reset(&base);
                        work.applied.iter_mut().for_each(Vec::clear);
                        closing(&mut calc, data, &env, work, &branches).map_err(refused)
                    })?;
                    work.applied = applied;
                    r.applied(&calc, &env, work)?;
                    r.decay(work)?;
                }
                _ => {
                    let branches = Branches::default();
                    between(&mut calc, data, &env, work, &orders, &branches).map_err(refused)?;
                }
            }
            return compare(&calc, last, &env, &mut r);
        }
        r.keystones(work)?;
        r.work(&calc, &env, work)?;
        compare(&calc, after, &env, &mut r)
    })
}

impl Input<'_> {
    fn same_set(&mut self, what: &str, ours: &[u32]) -> Result<(), String> {
        let mut theirs = self.many(Self::word);
        let mut ours = ours.to_vec();
        theirs.sort_unstable();
        ours.sort_unstable();
        if ours != theirs {
            return Err(format!("{what} {ours:?} vs {theirs:?}"));
        }
        Ok(())
    }
    fn keystones(&mut self, work: &Work) -> Result<(), String> {
        self.same_set("keystones", &work.keystones)
    }
    fn decay(&mut self, work: &Work) -> Result<(), String> {
        let theirs = [self.value(), self.value()];
        let ours = work
            .main_decay
            .map_or([Value::Nil; 2], |own| own.map(Value::Num));
        if ours.iter().zip(&theirs).any(|(a, b)| !a.same(*b)) {
            return Err(format!("Decay of the main skill {ours:?} vs {theirs:?}"));
        }
        Ok(())
    }
    fn applied(&mut self, calc: &Calc, env: &Inputs, work: &Work) -> Result<(), String> {
        for applied in &work.applied {
            self.same_set("applied enemy modifiers", applied)?;
        }
        for payload in &env.payloads {
            let Some(row) = payload.row else {
                continue;
            };
            let theirs = self.opt();
            let ours = work.source(calc, row).as_ref();
            if ours.map(|source| source.full) != theirs {
                return Err(format!("source of {payload_id}", payload_id = payload.id));
            }
        }
        Ok(())
    }
    fn work(&mut self, calc: &Calc, env: &Inputs, work: &Work) -> Result<(), String> {
        self.applied(calc, env, work)?;
        if work.guaranteed_bonechill != self.yes() {
            return Err("hasGuaranteedBonechill".into());
        }
        let saviour: Vec<_> = work.saviour.iter().map(|&at| at as u32).collect();
        self.same_set("Saviour", &saviour)?;
        for (ours, attr) in work.required.iter().zip(Attribute::ALL) {
            let theirs = self.opt().map(|at| at as usize);
            if *ours != theirs {
                return Err(format!("Req{attr:?}Item {ours:?} vs {theirs:?}"));
            }
        }
        Ok(())
    }
}

/// The texts of a second pack in the symbols of the first
struct Map<'a> {
    theirs: View<'a>,
    ids: HashMap<&'a [u8], Sym>,
    /// The shape without its number, and the number, of each payload table
    shapes: HashMap<u32, (u32, Value)>,
}

impl Map<'_> {
    fn sym(&self, sym: Sym) -> Sym {
        let own = self.ids.get(&*self.theirs.text(sym).bytes);
        own.copied().unwrap_or(NONE)
    }
    fn equal(&self, ours: Value, theirs: Value) -> bool {
        let shape = |id: u32| self.shapes.get(&id);
        match (ours, theirs) {
            (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
            (Value::Str(a), Value::Str(b)) => a == self.sym(b),
            (Value::Ref(a), Value::Ref(b)) if a != b => match (shape(a), shape(b)) {
                (Some(a), Some(b)) => a.0 == b.0 && self.equal(a.1, b.1),
                _ => false,
            },
            (Value::Scaled(a, x), Value::Ref(b)) => match (shape(a), shape(b)) {
                (Some(a), Some(b)) => a.0 == b.0 && self.equal(Value::Num(x), b.1),
                _ => false,
            },
            _ => ours.same(theirs),
        }
    }
}

/// Every store with its rows in order, conditions, multipliers and outputs
fn compare(calc: &Calc, after: &[u8], env: &Inputs, r: &mut Input) -> Result<(), String> {
    let base = Snapshot::load(after)?;
    let over = Overlay::new(&base);
    let theirs = View {
        base: &base,
        over: &over,
    };
    let ours = calc.view();
    let own = calc.base.arena.strings.iter();
    let own = own.chain(&calc.over.arena.strings).zip(0..);
    let mut map = Map {
        theirs,
        ids: own.map(|(text, sym)| (&*text.bytes, sym)).collect(),
        shapes: HashMap::new(),
    };
    for _ in 0..r.word() {
        let id = r.word();
        map.shapes.insert(id, (r.word(), r.value()));
    }
    if r.words.len() != 0 {
        return Err("words are left".into());
    }
    let counts = (calc.base.stores.len(), calc.base.actors.len());
    if counts != (base.stores.len(), base.actors.len()) {
        return Err("different stores or actors".into());
    }
    let texts = || base.arena.strings.iter().zip(0..);
    let names: Vec<_> = texts()
        .map(|(text, sym)| (map.sym(sym), sym, String::from_utf8_lossy(&text.bytes)))
        .collect();
    for row in &calc.over.arena.rows {
        if !names.iter().any(|name| name.0 == row.name) {
            return Err(format!("unexpected modifier {:?}", ours.text(row.name)));
        }
    }
    for id in 1..base.stores.len() as u32 {
        let flat = |view: View, name: &dyn Fn(Sym) -> Sym| {
            let ids = view.flat(id)?;
            let names = ids.iter().map(|&row| name(view.row(row).name));
            Some(names.collect::<Vec<_>>())
        };
        if flat(ours, &|name| name) != flat(theirs, &|name| map.sym(name)) {
            return Err(format!("store {id} ModList order"));
        }
        let tables = |view: View| {
            view.tables(id)
                .map(|own| own.map(|own| own.entries().to_vec()))
        };
        let ours_tables = tables(ours).map_err(|why| refused(why.into()))?;
        let theirs_tables = tables(theirs).map_err(|why| refused(why.into()))?;
        for (a, b) in ours_tables.iter().zip(&theirs_tables) {
            let known = |&(key, value): &(Sym, Value)| {
                let own = a.iter().find(|own| own.0 == map.sym(key));
                own.is_some_and(|own| map.equal(own.1, value))
            };
            if let Some(wrong) = b.iter().find(|entry| !known(entry)) {
                let own = a.iter().find(|own| own.0 == map.sym(wrong.0));
                let name = String::from_utf8_lossy(&theirs.text(wrong.0).bytes);
                return Err(format!("store {id} [{name}] {own:?} vs {:?}", wrong.1));
            }
            if a.len() != b.len() {
                let new = a.iter().find(|a| !b.iter().any(|b| map.sym(b.0) == a.0));
                let new = new.map(|new| String::from_utf8_lossy(&ours.text(new.0).bytes));
                return Err(format!("store {id} unexpected {new:?}"));
            }
        }
        for (name, other, text) in &names {
            let left = if *name == NONE {
                &[][..]
            } else {
                ours.rows(id, *name)
            };
            let right = theirs.rows(id, *other);
            if left.len() != right.len() {
                let (left, right) = (left.len(), right.len());
                return Err(format!("store {id} {text:?} rows {left} vs {right}"));
            }
            for (&i, &j) in left.iter().zip(right) {
                let (a, b) = (ours.row(i), theirs.row(j));
                let source = b.source.as_ref().map(|source| map.sym(source.full));
                if a.name != map.sym(b.name)
                    || a.kind != b.kind
                    || a.bits != b.bits
                    || a.flags != b.flags
                    || a.keywords != b.keywords
                    || a.precision != b.precision
                    || a.source.as_ref().map(|source| source.full) != source
                    || !map.equal(a.value, b.value)
                    || !map.equal(a.inner, b.inner)
                    || tags(a) != tags(b)
                {
                    return Err(format!("store {id} {text:?} {a:?} vs {b:?}"));
                }
            }
        }
    }
    for id in 0..base.actors.len() as u32 {
        let frames = [&*calc.over, &over].map(|over| over.frames.get(id));
        let (Some(ours), Some(theirs)) = (frames[0], frames[1]) else {
            if frames.map(|own| own.is_some()) != [false; 2] {
                return Err(format!("output of actor {id}"));
            }
            continue;
        };
        outputs(calc, &map, env, id, [ours, theirs])?;
    }
    Ok(())
}

fn outputs(
    calc: &Calc,
    map: &Map,
    env: &Inputs,
    id: u32,
    [ours, theirs]: [&Frame; 2],
) -> Result<(), String> {
    let text = |view: View, index: usize| match index.checked_sub(field::COUNT) {
        Some(sym) => String::from_utf8_lossy(&view.text(sym as Sym).bytes).into_owned(),
        None => field::texts().all[index].clone(),
    };
    // compared as Work.required
    let item = |name: &str| name.starts_with("Req") && name.ends_with("Item");
    let mut count = 0;
    for (index, value) in theirs.entries() {
        let name = text(map.theirs, index);
        if item(&name) {
            continue;
        }
        count += 1;
        let own = match index.checked_sub(field::COUNT) {
            Some(sym) => {
                let sym = map.sym(sym as Sym);
                let entry = ours
                    .entries()
                    .find(|own| own.0 == field::COUNT + sym as usize);
                entry.map_or(Value::Nil, |own| own.1)
            }
            None => ours.get(Field::constants().nth(index).expect("a constant")),
        };
        // The breakdown colours a requirement that is not met.
        let coloured = env.breakdown
            && id == env.output.0
            && name.starts_with("Req")
            && name.ends_with("String")
            && matches!(value, Value::Str(_));
        if !coloured && !map.equal(own, value) {
            return Err(format!("output of actor {id} {name} {own:?} vs {value:?}"));
        }
    }
    let own = ours.entries().map(|own| text(calc.view(), own.0));
    let own: Vec<_> = own.filter(|name| !item(name)).collect();
    if own.len() != count {
        let theirs = theirs.entries().map(|entry| text(map.theirs, entry.0));
        let theirs: Vec<_> = theirs.collect();
        let new: Vec<_> = own.iter().filter(|name| !theirs.contains(name)).collect();
        return Err(format!("output of actor {id} has also {new:?}"));
    }
    Ok(())
}

/// The tags without the number that a pack gives them
fn tags(row: &store::Row) -> String {
    let tags = row.tags.iter().map(store::Tag::without_live);
    format!("{:?}", tags.collect::<Vec<_>>())
}
