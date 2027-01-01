//! Audit boundary. NativeStore supplies the live row and actor arena.
//! The attachment adds fields the query engine never needs, e.g. the
//! GlobalEffect flags and compareModParams tag classes.
use super::*;
use crate::calc::data::outcome;
use crate::calc::input::Input;
use crate::calc::query::Binding;
use crate::store::Overlay;
use crate::store::{NONE, Snapshot, bytes};
use std::collections::HashMap;

thread_local! {
    /// One for all calls, as in a lane, so that a rest of an earlier call shows
    static WORK: std::cell::RefCell<Work> = std::cell::RefCell::default();
}

impl Input<'_> {
    fn items(&mut self, items: &[Item], rows: &[Template], tags: &[Value]) -> Result<(), String> {
        let count = self.word() as usize;
        if count != items.len() {
            return Err(format!("row count {} vs {count}", items.len()));
        }
        for (i, &item) in items.iter().enumerate() {
            let t = &rows[item.template];
            let identity = self.opt();
            let name = self.word();
            let kind = self.word();
            let flags = self.number();
            let keywords = self.number();
            let source = self.opt();
            let params = self.word();
            let shape = self.word();
            let value = self.value();
            let bonus = self.value();
            if identity != (item.copied.is_none() && !item.shallow).then_some(t.row)
                || item.name != name
                || kind != t.kind
                || flags != t.flags as f64
                || keywords != t.keywords as f64
                || source != t.source
                || params != t.params
                || shape != t.shape
                || !equal(item.value, value)
                || !equal(item.bonus(rows, tags), bonus)
            {
                return Err(format!(
                    "row {i} {item:?} vs name {name}, type {kind}, value {value:?}, bonus {bonus:?}, origin {identity:?}"
                ));
            }
        }
        Ok(())
    }
}

fn equal(x: Value, y: Value) -> bool {
    match (x, y) {
        (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
        _ => x.same(y),
    }
}

fn setup(base: &mut Snapshot) -> Binding {
    let mut binding = Binding::install(base);
    let data = crate::calc::data::shared().unwrap();
    let ids: HashMap<&[u8], u32> = base
        .arena
        .strings
        .iter()
        .zip(0..)
        .map(|(s, i)| (&*s.bytes, i))
        .collect();
    binding.set_precision(
        data.high_precision_mods
            .0
            .iter()
            .filter(|(_, kind, _)| &**kind == b"MORE")
            .filter_map(|(name, _, d)| Some((*ids.get(&**name)?, *d as u32)))
            .collect(),
    );
    binding
}

fn check(
    pack: &[u8],
    words: &[u32],
    end: &[u8],
    mid: &[u8],
    post: &[u8],
    timing: &mut f64,
    work: &mut Work,
) -> Result<(), String> {
    let mut base = Snapshot::load(pack)?;
    let mut r = Input::new(words);
    if !end.is_empty() {
        let binding = setup(&mut base);
        let mut over = Overlay::new(&base);
        let mut calc = Calc {
            base: &base,
            binding: &binding,
            over: &mut over,
            reads: None,
        };
        let env = r.buffs(&calc);
        let phase = r.word();
        let data = crate::calc::data::shared().unwrap();
        if phase == 0 {
            check_order_guards(&env)?;
            prelude(&mut calc, &env, work).map_err(refused)?;
            for skill in &env.skills {
                let got = purple(&calc, env.buffs, skill).map_err(refused)?;
                let want = r.yes().then(|| (r.number(), r.value()));
                match (got, want) {
                    (Some((a, b)), Some((x, y))) if a.to_bits() == x.to_bits() && equal(b, y) => {}
                    (None, None) => {}
                    _ => return Err(format!("purple {got:?} vs {want:?}")),
                }
            }
        } else {
            // Only base preparation binds traversal order. The second pass
            // gets no opportunity to learn the candidate's key order.
            before(&mut calc, data, &env, work).map_err(refused)?;
            if phase == 3 {
                compare(&calc, mid, &env, work, &HashMap::new())?;
                // This boundary belongs to recovery and charges. Resume
                // with the independent post-charge pack and the Rust groups.
                let mut resume = Snapshot::load(post)?;
                let bound = setup(&mut resume);
                let mut resumed = Overlay::new(&resume);
                let mut next = Calc {
                    base: &resume,
                    binding: &bound,
                    over: &mut resumed,
                    reads: None,
                };
                apply::select(&mut next, &env, work).map_err(refused)?;
                let order = r.buff_orders(work).map_err(refused)?;
                let n = if *timing > 0.0 { 10000 } else { 1 };
                let start = std::time::Instant::now();
                for _ in 0..n {
                    calc.over.reset(&base);
                    next.over.reset(&resume);
                    before(&mut calc, data, &env, work).map_err(refused)?;
                    apply::select(&mut next, &env, work).map_err(refused)?;
                    apply::apply(&mut next, &env, work, &order).map_err(refused)?;
                    std::hint::black_box(&*work);
                }
                *timing = start.elapsed().as_secs_f64() * 1e6 / n as f64;
                r.slots(&next, &env, work)?;
                r.result(&env, work)?;
                return r.finish(&next, end, &env, work);
            }
            apply::select(&mut calc, &env, work).map_err(refused)?;
            let order = r.buff_orders(work).map_err(refused)?;
            calc.over.reset(&base);
            if phase == 4 {
                // A candidate: one condition more than the state that bound the order
                effects::condition(&mut calc, env.global, r.word(), true).map_err(refused)?;
            }
            let mut called = false;
            let rest = |_: &mut Calc| {
                called = true;
                Ok(())
            };
            perform(&mut calc, data, &env, work, &order, rest).map_err(refused)?;
            if !called {
                return Err("skipped charges".into());
            }
            r.slots(&calc, &env, work)?;
            r.result(&env, work)?;
        }
        return r.finish(&calc, end, &env, work);
    }
    let (rows, tags) = r.buff_rows(&base);
    let mut dest = Vec::new();
    for _ in 0..r.word() {
        let scale = r.number();
        let nearest = r.yes();
        let mut src = Vec::new();
        for _ in 0..r.word() {
            let next = Item::new(&rows, r.word() as usize).scaled(&rows, &tags, scale, nearest);
            src.push(next.map_err(|why| format!("refused {why:?}"))?);
        }
        merge(&src, &mut dest, &rows, &tags).map_err(|why| format!("refused {why:?}"))?;
    }
    r.items(&dest, &rows, &tags)?;
    assert_eq!(r.words.len(), 0);
    Ok(())
}

/// # Safety
/// The caller owns a readable pack and aligned attachment for this call.
/// The returned error lives until the next data::answer on the same thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_buffs_check(
    pack: *const u8,
    size: usize,
    words: *const u32,
    count: usize,
    after: *const u8,
    after_len: usize,
    mid: *const u8,
    mid_len: usize,
    post: *const u8,
    post_len: usize,
    timing: &mut f64,
    len: &mut usize,
) -> *const u8 {
    // SAFETY: shadow_buffs.lua keeps both arrays alive through this call.
    let (pack, words) = unsafe { (bytes(pack, size), std::slice::from_raw_parts(words, count)) };
    // SAFETY: the same ownership applies to the second pack.
    let after = unsafe { bytes(after, after_len) };
    // SAFETY: the two callback boundary packs have the same lifetime.
    let (mid, post) = unsafe { (bytes(mid, mid_len), bytes(post, post_len)) };
    outcome(len, || {
        WORK.with_borrow_mut(|work| check(pack, words, after, mid, post, timing, work))
    })
}

fn refused(why: Refuse) -> String {
    format!("refused {why:?}")
}

impl Input<'_> {
    fn finish(
        &mut self,
        calc: &Calc,
        after: &[u8],
        env: &Inputs,
        work: &Work,
    ) -> Result<(), String> {
        let r = self;
        let mut descriptions = HashMap::new();
        for _ in 0..r.word() {
            let id = r.word();
            let size = r.word() as usize;
            descriptions.insert(id, &r.words.as_slice()[..size]);
            r.words = r.words.as_slice()[size..].iter();
        }
        assert_eq!(r.words.len(), 0);
        compare(calc, after, env, work, &descriptions)
    }
    fn slots(&mut self, calc: &Calc, env: &Inputs, w: &Work) -> Result<(), String> {
        for key in [f::ENEMY_CURSE_LIMIT, f::ENEMY_MARK_LIMIT] {
            if !equal(calc.out(env.output, key).map_err(refused)?, self.value()) {
                return Err("limit output".into());
            }
        }
        let slots: Vec<_> = (0..self.word()).map(|_| self.word() as usize).collect();
        if slots != w.slots {
            return Err(format!("slots {:?} vs {slots:?}", w.slots));
        }
        let selected: Vec<_> = (0..self.word()).map(|_| self.word()).collect();
        if selected
            .iter()
            .copied()
            .ne(w.selected.iter().map(|&i| w.guards.lists[i].name))
        {
            return Err("guard selection".into());
        }
        Ok(())
    }

    fn groups(&mut self, groups: &Groups, env: &Inputs, w: &Work) -> Result<(), String> {
        let n = self.word() as usize;
        if n != groups.used {
            return Err(format!("group count {} vs {n}", groups.used));
        }
        for _ in 0..n {
            let name = self.word();
            let g = groups
                .all()
                .iter()
                .find(|g| g.name == name)
                .ok_or("missing group")?;
            if self.yes() != g.not_buff {
                return Err("notBuff".into());
            }
            self.items(&g.items, &env.rows, &w.tags)?;
        }
        Ok(())
    }

    fn result(&mut self, env: &Inputs, w: &Work) -> Result<(), String> {
        for flags in &w.flags {
            for x in [flags.buff, flags.debuff, flags.totem] {
                let y = self.value();
                if !equal(x, y) {
                    return Err(format!("skill flags {x:?} vs {y:?}"));
                }
            }
        }
        for &tag in &w.tags {
            if !equal(tag, self.value()) {
                return Err("warcry tag".into());
            }
        }
        self.groups(&w.buffs, env, w)?;
        self.groups(&w.debuffs, env, w)?;
        self.groups(&w.guards, env, w)?;
        if self.word() as usize != w.guards.used {
            return Err("guard count".into());
        }
        for g in w.guards.all() {
            if self.word() != g.name {
                return Err("guard order".into());
            }
        }
        if self.word() as usize != w.curses.len() {
            return Err("curse count".into());
        }
        for (i, c) in w.curses.iter().enumerate() {
            if self.word() != c.name
                || self.number().to_bits() != c.priority.to_bits()
                || !equal(self.value(), c.mark)
                || self.yes() != c.ignore
                || !equal(self.value(), c.socket)
                || self.yes() != c.buff
            {
                return Err(format!("curse {i}"));
            }
            self.items(&w.curse_rows.lists[i].items, &env.rows, &w.tags)?;
        }
        Ok(())
    }
}

// Both packs reserve the original identities first. Newly written names
// may have different symbols. Compare every bucket by text and in order.
fn compare(
    calc: &Calc,
    after: &[u8],
    env: &Inputs,
    w: &Work,
    descriptions: &HashMap<u32, &[u32]>,
) -> Result<(), String> {
    let base = Snapshot::load(after)?;
    let over = Overlay::new(&base);
    let theirs = crate::store::View {
        base: &base,
        over: &over,
    };
    let ours = calc.view();
    if calc.base.stores.len() != base.stores.len() || calc.base.actors.len() != base.actors.len() {
        return Err("different stores or actors".into());
    }
    let ids: HashMap<&[u8], u32> = calc
        .base
        .arena
        .strings
        .iter()
        .zip(0..)
        .map(|(s, i)| (&*s.bytes, i))
        .collect();
    let map = |i: Sym| ids.get(&*theirs.text(i).bytes).copied().unwrap_or(NONE);
    let names: Vec<_> = base
        .arena
        .strings
        .iter()
        .zip(0..)
        .map(|(text, i)| (map(i), i, &*text.bytes))
        .collect();
    for row in &calc.over.arena.rows {
        if !names.iter().any(|&(n, _, _)| n == row.name) {
            return Err(format!(
                "unexpected modifier {:?}",
                ours.text(row.name).bytes
            ));
        }
    }
    for &(n, _, text) in &names {
        if n == NONE {
            return Err(format!(
                "unbound result text {:?}",
                String::from_utf8_lossy(text)
            ));
        }
    }
    for id in 1..base.stores.len() as u32 {
        if ours
            .flat(id)
            .map(|ids| ids.iter().map(|&i| ours.row(i).name).collect::<Vec<_>>())
            != theirs.flat(id).map(|ids| {
                ids.iter()
                    .map(|&i| map(theirs.row(i).name))
                    .collect::<Vec<_>>()
            })
        {
            return Err(format!("store {id} ModList order"));
        }
        {
            let a = ours
                .tables(id)
                .map_err(|why| format!("store {id} {why:?}"))?;
            let b = theirs
                .tables(id)
                .map_err(|why| format!("store {id} {why:?}"))?;
            for (a, b) in a.into_iter().zip(b) {
                if a.entries().len() != b.entries().len()
                    || b.entries().iter().any(|&(k, v)| !equal(a.get(map(k)), v))
                {
                    return Err(format!(
                        "store {id} conditions or multipliers {a:?} vs {b:?}"
                    ));
                }
            }
        }
        for &(name, other, text) in &names {
            let (left, right) = (ours.rows(id, name), theirs.rows(id, other));
            if left.len() != right.len() {
                return Err(format!(
                    "store {id} {:?} row count {} vs {}",
                    String::from_utf8_lossy(text),
                    left.len(),
                    right.len()
                ));
            }
            for (&i, &j) in left.iter().zip(right) {
                let (a, b) = (ours.row(i), theirs.row(j));
                if i == j && i < calc.base.counts.rows {
                    continue;
                }
                let mut same_value = equal(a.value, b.value);
                if let Some((_, item)) = w.written.iter().find(|&&(id, _)| id == i) {
                    let words = descriptions.get(&j).ok_or("missing applied row")?;
                    let mut r = Input::new(words);
                    r.items(std::slice::from_ref(item), &env.rows, &w.tags)?;
                    assert_eq!(r.words.len(), 0);
                    // A fresh table has a new Lua ref. Verify its complete
                    // shape and scaled value above, plus the engine payload.
                    if let (Value::Scaled(id, x), Value::Ref(_)) = (a.value, b.value) {
                        let original = calc.row(env.rows[item.template].row);
                        same_value =
                            original.value.same(Value::Ref(id)) && equal(Value::Num(x), item.value);
                    }
                }
                if a.name != map(b.name)
                    || a.kind != b.kind
                    || a.bits != b.bits
                    || a.flags != b.flags
                    || a.keywords != b.keywords
                    || a.precision != b.precision
                    || a.source.as_ref().map(|s| s.full) != b.source.as_ref().map(|s| map(s.full))
                    || !same_value
                    || !equal(a.inner, b.inner)
                    || format!("{:?}", a.tags) != format!("{:?}", b.tags)
                {
                    return Err(format!(
                        "store {id} {:?} {a:?} vs {b:?}",
                        String::from_utf8_lossy(text)
                    ));
                }
            }
        }
    }
    Ok(())
}

fn check_order_guards(env: &Inputs) -> Result<(), String> {
    let mut groups = Groups::default();
    groups.group(3);
    groups.group(5);
    for (keys, reason) in [
        (&[3][..], "incomplete buff order"),
        (&[5, 5][..], "duplicate buff order key"),
        (&[3, 7][..], "unknown buff order key"),
    ] {
        if !matches!(apply::Order::bind(&groups, keys), Err(Refuse::Unsupported(s)) if s == reason)
        {
            return Err(reason.into());
        }
    }
    let order = apply::Order::bind(&groups, &[5, 3]).map_err(refused)?;
    order.check(&groups).map_err(refused)?;
    groups.lists.swap(0, 1);
    for n in [2, 1] {
        groups.used = n;
        if !matches!(
            order.check(&groups),
            Err(Refuse::Unsupported("changed buff key insertion order"))
        ) {
            return Err("accepted changed buff order".into());
        }
    }
    if !matches!(
        env.payload(Value::Nil),
        Err(Refuse::Unsupported("unbound buff list payload"))
    ) || !matches!(
        env.payload(Value::Ref(NONE)),
        Err(Refuse::Unsupported("missing buff payload row"))
    ) {
        return Err("payload binding".into());
    }
    Ok(())
}
