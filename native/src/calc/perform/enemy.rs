//! CalcPerform.lua#applyEnemyModifiers (CP 773-790) for the two calls that the
//! player's EnemyModifier rows go through before calcs.defence: CP 1501
//! `applyEnemyModifiers(env.player, true)` (step P2) and CP 1088 in
//! doActorMisc (step P8), which keeps the cache.
//!
//! Rows are rows of the boundary arena: the player's EnemyModifier rows and the
//! modifier tables nested in their values, which `enemyDB:AddMod` appends as
//! they are. `cache[mod]` is keyed by the nested table, so a table that two
//! rows hold is appended once, by the first call that tabulates it.

use crate::calc::{Refuse, Step};
use crate::modifiers::pob_match_mod;

const NONE: u32 = u32::MAX;
/// The calls: P2, then P8
pub(crate) const CALLS: usize = 2;

/// The value of one player EnemyModifier row
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Value {
    /// A table whose `mod` field is this arena row
    Nested(u32),
    /// Tabulate drops it, or its `.mod` is nil or false
    Nothing,
    /// Anything else. Lua may raise, or the source of the appended row would
    /// depend on which candidate ran first.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) flags: i64,
    pub(crate) keywords: i64,
    /// Tabulate evaluates the row's tags in the state of each call.
    pub(crate) tagged: bool,
    pub(crate) value: Value,
}

/// `value.value and value.value.mod` of the Tabulate entry of a row without
/// tags (ModDB TabulateInternal with a nil cfg: flags and keywordFlags 0, no
/// source).
fn tabulated(row: &Row, match_all: i64) -> Step<Option<u32>> {
    if row.tagged {
        return Err(Refuse::Unsupported("tags"));
    }
    if pob_match_mod(0, 0, row.flags, row.keywords, match_all) == 0 {
        return Ok(None);
    }
    match row.value {
        Value::Nested(nested) => Ok(Some(nested)),
        Value::Nothing => Ok(None),
        Value::Other => Err(Refuse::Unsupported("value")),
    }
}

/// One call. `mods` gives `value.value.mod` of each Tabulate entry in order,
/// `cache` is `actor.appliedEnemyModifiers`, and `added` receives the tables
/// that `enemyDB:AddMod` appends.
fn apply_enemy_modifiers(
    mods: impl IntoIterator<Item = Step<Option<u32>>>,
    clear_cache: bool,
    cache: &mut Vec<u32>,
    added: &mut Vec<u32>,
) -> Step {
    if clear_cache {
        cache.clear();
    }
    for nested in mods {
        if let Some(nested) = nested?
            && !cache.contains(&nested)
        {
            added.push(nested);
            cache.push(nested);
        }
    }
    Ok(())
}

/// Why a candidate that changes the player's EnemyModifier bucket is refused
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Refusal {
    /// A row the port does not model
    Row(&'static str),
    /// A changed enemy bucket is read before calcs.defence
    Reader(u32),
    /// The append sequence does not explain the order of the base bucket
    Order(u32),
}

#[derive(Clone, Copy)]
pub(crate) struct Call {
    /// Sequence of the last append to any store before the call
    pub(crate) start: u32,
    pub(crate) clear_cache: bool,
}

/// How anything reads a name in the enemy store, or raw, before calcs.defence
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Read {
    Never,
    /// The result of every read depends on the set of rows only.
    OrderFree,
    Ordered,
}

/// The base bucket of one name that a nested modifier has, in the enemy store
pub(crate) struct Bucket {
    pub(crate) name: u32,
    pub(crate) read: Read,
    /// Arena row and append sequence, 0 if not appended in the capture
    pub(crate) rows: Vec<(u32, u32)>,
    ordered: bool,
}

impl Bucket {
    pub(crate) fn new(name: u32, read: Read, rows: Vec<(u32, u32)>) -> Bucket {
        Bucket {
            name,
            read,
            rows,
            ordered: false,
        }
    }
}

/// Buffers that candidates reuse
#[derive(Default)]
pub(crate) struct Scratch {
    cut: Vec<u32>,
    cache: Vec<u32>,
    added: [Vec<u32>; CALLS],
    /// Indices of the buckets that may change
    touched: Vec<u32>,
    keyed: Vec<((u32, u32), u32)>,
}

/// The two calls and what they appended in the base.
pub(crate) struct EnemyMods {
    /// Boundary string of EnemyModifier
    pub(crate) name: u32,
    calls: [Call; CALLS],
    match_all: i64,
    /// Arena row to index in `rows`, NONE for rows of other names
    slot: Box<[u32]>,
    rows: Vec<Row>,
    /// Arena row to index in `buckets`, NONE unless it is a nested modifier
    bucket: Box<[u32]>,
    buckets: Vec<Bucket>,
    /// Per call: the nested modifiers appended in the base, with sequences
    recorded: [Vec<(u32, u32)>; CALLS],
    /// Rows with tags that each call tabulates in the base, in order, with the
    /// modifier that the call gets from them. A candidate must keep this list:
    /// then their tags see the same state and read the same names as in the
    /// base, and a global limit adds up in the same order.
    tagged: [Vec<(u32, Option<u32>)>; CALLS],
    /// Arena rows that hold a modifier of a row with tags
    tagged_nested: Box<[bool]>,
    /// Arena rows that the calls appended in the base
    applied: Box<[bool]>,
}

/// The parts of the capture, all with arena rows below `arena`
pub(crate) struct Capture {
    pub(crate) name: u32,
    pub(crate) calls: [Call; CALLS],
    pub(crate) match_all: i64,
    pub(crate) rows: Vec<(u32, Row)>,
    pub(crate) buckets: Vec<Bucket>,
    pub(crate) recorded: [Vec<(u32, u32)>; CALLS],
}

impl EnemyMods {
    /// `names` gives the boundary name of every arena row. Err for a capture
    /// that contradicts itself.
    pub(crate) fn new(capture: Capture, names: &[u32]) -> Result<EnemyMods, &'static str> {
        let Capture {
            name,
            calls,
            match_all,
            rows,
            buckets,
            recorded,
        } = capture;
        let mut slot = vec![NONE; names.len()].into_boxed_slice();
        let mut bucket = vec![NONE; names.len()].into_boxed_slice();
        for (i, &(row, data)) in rows.iter().enumerate() {
            if names[row as usize] != name || slot[row as usize] != NONE {
                return Err("bad EnemyModifier row");
            }
            slot[row as usize] = i as u32;
            if let Value::Nested(nested) = data.value {
                let at = buckets
                    .iter()
                    .position(|b| b.name == names[nested as usize]);
                bucket[nested as usize] = at.ok_or("nested modifier without a bucket")? as u32;
            }
        }
        for (i, b) in buckets.iter().enumerate() {
            if buckets[..i].iter().any(|other| other.name == b.name)
                || b.rows.iter().any(|&(row, _)| names[row as usize] != b.name)
            {
                return Err("bad enemy bucket");
            }
        }
        Ok(EnemyMods {
            name,
            calls,
            match_all,
            slot,
            rows: rows.into_iter().map(|(_, row)| row).collect(),
            tagged_nested: vec![false; names.len()].into(),
            applied: vec![false; names.len()].into(),
            bucket,
            buckets,
            recorded,
            tagged: Default::default(),
        })
    }

    pub(crate) fn start(&self, call: usize) -> u32 {
        self.calls[call].start
    }

    fn row(&self, row: u32) -> Option<&Row> {
        self.rows.get(self.slot[row as usize] as usize)
    }

    /// Recomputes the base at every attach. `cut(call, out)` gives the player
    /// rows that the call tabulates. The port must append what Lua appended,
    /// in both calls, and nothing else may be appended during a call. The
    /// returned reason switches the step off.
    pub(crate) fn check_base(
        &mut self,
        mut cut: impl FnMut(usize, &mut Vec<u32>),
    ) -> Result<(), String> {
        if !self.calls[0].clear_cache || self.calls[1].clear_cache {
            return Err("clearCache of the calls".into());
        }
        let holders = |nested: u32| {
            let holds = |row: &&Row| row.value == Value::Nested(nested);
            self.rows.iter().filter(holds).count()
        };
        // The base value of a row with tags is what the call appended.
        let mut rows = Vec::new();
        let mut tagged: [Vec<_>; CALLS] = Default::default();
        for (call, tagged) in tagged.iter_mut().enumerate() {
            cut(call, &mut rows);
            for &id in &rows {
                let row = self.row(id).ok_or("an EnemyModifier row is not packed")?;
                if !row.tagged {
                    continue;
                }
                let applied = match row.value {
                    Value::Nested(nested) => {
                        if holders(nested) > 1 {
                            return Err("a row with tags shares its modifier".into());
                        }
                        self.tagged_nested[nested as usize] = true;
                        let earlier = self.recorded[..=call].iter().flatten();
                        let found = earlier.clone().any(|&(row, _)| row == nested);
                        found.then_some(nested)
                    }
                    Value::Nothing => None,
                    Value::Other => return Err("value of a row with tags".into()),
                };
                tagged.push((id, applied));
            }
        }
        self.tagged = tagged;

        let mut s = Scratch::default();
        self.run(&mut cut, &mut s)
            .map_err(|why| format!("base {why:?}"))?;
        for (call, recorded) in self.recorded.iter().enumerate() {
            if !s.added[call].iter().eq(recorded.iter().map(|(row, _)| row)) {
                return Err(format!("call {} appends differ", call + 1));
            }
            let first = self.calls[call].start + 1;
            if !recorded
                .iter()
                .map(|&(_, seq)| seq)
                .eq((first..).take(recorded.len()))
            {
                return Err(format!("call {} is interrupted", call + 1));
            }
            for &(row, seq) in recorded {
                self.applied[row as usize] = true;
                let bucket = self.buckets.get(self.bucket[row as usize] as usize);
                if !bucket.is_some_and(|b| b.rows.contains(&(row, seq))) {
                    return Err("an appended row is not in its bucket".into());
                }
            }
        }
        for i in 0..self.buckets.len() {
            let mut out = Vec::new();
            self.rebuild(i as u32, &mut s, &mut out);
            let b = &mut self.buckets[i];
            b.ordered = out.iter().eq(b.rows.iter().map(|(row, _)| row));
        }
        Ok(())
    }

    /// Both calls on the player rows that `cut` gives, into `s.added`
    fn run(
        &self,
        cut: &mut impl FnMut(usize, &mut Vec<u32>),
        s: &mut Scratch,
    ) -> Result<(), Refusal> {
        for call in 0..CALLS {
            cut(call, &mut s.cut);
            let mut tagged = self.tagged[call].iter();
            let mods = s.cut.iter().map(|&id| {
                let row = self.row(id).ok_or(Refuse::Unsupported("unpacked"))?;
                if row.tagged {
                    return match tagged.next() {
                        Some(&(base, applied)) if base == id => Ok(applied),
                        _ => Err(Refuse::Unsupported("tags")),
                    };
                }
                let nested = tabulated(row, self.match_all)?;
                if nested.is_some_and(|nested| self.tagged_nested[nested as usize]) {
                    return Err(Refuse::Unsupported("shared with tags"));
                }
                Ok(nested)
            });
            s.added[call].clear();
            let clear_cache = self.calls[call].clear_cache;
            let result = apply_enemy_modifiers(mods, clear_cache, &mut s.cache, &mut s.added[call]);
            match result {
                Ok(()) if tagged.next().is_none() => {}
                Ok(()) => return Err(Refusal::Row("tags")),
                Err(Refuse::Unsupported(why)) => return Err(Refusal::Row(why)),
                Err(_) => return Err(Refusal::Row("error")),
            }
        }
        Ok(())
    }

    /// Appends bucket `at` at the calcs.defence entry to `out`. A row keeps its
    /// place by append sequence, and the rows of a call follow the last row
    /// appended before it, in call order.
    fn rebuild(&self, at: u32, s: &mut Scratch, out: &mut Vec<u32>) {
        s.keyed.clear();
        for &(row, seq) in &self.buckets[at as usize].rows {
            if !self.applied[row as usize] {
                s.keyed.push(((seq, 0), row));
            }
        }
        for (call, added) in self.calls.iter().zip(&s.added) {
            for (&row, k) in added.iter().zip(1..) {
                if self.bucket[row as usize] == at {
                    s.keyed.push(((call.start, k), row));
                }
            }
        }
        // Stable, so that rows without a sequence keep their order.
        s.keyed.sort_by_key(|&(key, _)| key);
        out.extend(s.keyed.iter().map(|&(_, row)| row));
    }

    /// Whether each call appends the base's set of rows to bucket `at`. Then a
    /// read at any time sees the same rows as in the base. A call appends a row
    /// once, so equal counts and no missing row are enough.
    fn same_sets(&self, at: u32, s: &Scratch) -> bool {
        let here = |row: &u32| self.bucket[*row as usize] == at;
        self.recorded.iter().zip(&s.added).all(|(recorded, added)| {
            let mut base = recorded.iter().map(|(row, _)| row).filter(|&row| here(row));
            base.clone().count() == added.iter().filter(|&row| here(row)).count()
                && base.all(|row| added.contains(row))
        })
    }

    /// A candidate that changes the player's EnemyModifier bucket. `cut` is as
    /// in check_base. Appends every enemy bucket that differs from the base to
    /// `buckets` as (name, offset, len), with its rows in `rows`.
    pub(crate) fn candidate(
        &self,
        mut cut: impl FnMut(usize, &mut Vec<u32>),
        s: &mut Scratch,
        buckets: &mut Vec<u32>,
        rows: &mut Vec<u32>,
    ) -> Result<(), Refusal> {
        self.run(&mut cut, s)?;
        let recorded = self.recorded.iter().flatten().map(|(row, _)| row);
        s.touched.clear();
        let touched = s.added.iter().flatten().chain(recorded);
        s.touched
            .extend(touched.map(|&row| self.bucket[row as usize]));
        s.touched.sort_unstable();
        s.touched.dedup();
        for i in 0..s.touched.len() {
            let at = s.touched[i];
            let start = rows.len();
            self.rebuild(at, s, rows);
            let base = &self.buckets[at as usize];
            if !base.ordered {
                return Err(Refusal::Order(base.name));
            }
            if rows[start..]
                .iter()
                .eq(base.rows.iter().map(|(row, _)| row))
            {
                rows.truncate(start);
                continue;
            }
            if base.read == Read::Ordered || base.read == Read::OrderFree && !self.same_sets(at, s)
            {
                return Err(Refusal::Reader(base.name));
            }
            buckets.extend([base.name, start as u32, (rows.len() - start) as u32]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENEMY_MODIFIER: u32 = 0;
    const MATCH_ALL: i64 = 1 << 30;

    /// Arena rows 0 to 9 are EnemyModifier, 10 to 19 have name 1, 20 to 29 name 2.
    fn names() -> Vec<u32> {
        (0..30).map(|row| row / 10).collect()
    }
    fn plain(nested: u32) -> Row {
        Row {
            flags: 0,
            keywords: 0,
            tagged: false,
            value: Value::Nested(nested),
        }
    }
    fn tagged(nested: u32) -> Row {
        Row {
            tagged: true,
            ..plain(nested)
        }
    }
    /// Player rows 0 to 3 hold 11, 21, 11 and 12. The base has rows 0 and 1.
    /// Bucket 1 holds 10 from before the calls, 11 from P2 and 13 from later.
    fn capture() -> Capture {
        Capture {
            name: ENEMY_MODIFIER,
            calls: [
                Call {
                    start: 4,
                    clear_cache: true,
                },
                Call {
                    start: 8,
                    clear_cache: false,
                },
            ],
            match_all: MATCH_ALL,
            rows: vec![
                (0, plain(11)),
                (1, plain(21)),
                (2, plain(11)),
                (3, plain(12)),
            ],
            buckets: vec![
                Bucket::new(1, Read::Never, vec![(10, 2), (11, 5), (13, 8)]),
                Bucket::new(2, Read::Never, vec![(21, 6)]),
            ],
            recorded: [vec![(11, 5), (21, 6)], vec![]],
        }
    }
    fn checked(capture: Capture, base: &[u32]) -> Result<EnemyMods, String> {
        let mut mods = EnemyMods::new(capture, &names()).unwrap();
        mods.check_base(|_, out| *out = base.to_vec())?;
        Ok(mods)
    }
    /// The changed buckets if P2 sees `first` and P8 sees `second`
    fn run(
        mods: &EnemyMods,
        first: &[u32],
        second: &[u32],
    ) -> Result<Vec<(u32, Vec<u32>)>, Refusal> {
        let (mut buckets, mut rows) = (vec![], vec![]);
        let cut = |call: usize, out: &mut Vec<u32>| *out = [first, second][call].to_vec();
        mods.candidate(cut, &mut Scratch::default(), &mut buckets, &mut rows)?;
        let list = |t: &[u32]| (t[0], rows[t[1] as usize..][..t[2] as usize].to_vec());
        Ok(buckets.chunks(3).map(list).collect())
    }

    #[test]
    fn changed_rows_go_where_the_call_appends() {
        let mods = checked(capture(), &[0, 1]).unwrap();
        let same = |rows: &[u32]| run(&mods, rows, rows);
        assert_eq!(same(&[0, 1]), Ok(vec![]));
        // Two rows with one table append it once, and either is enough.
        assert_eq!(same(&[0, 2, 1]), Ok(vec![]));
        assert_eq!(same(&[2, 1]), Ok(vec![]));
        assert_eq!(same(&[0, 3, 1]), Ok(vec![(1, vec![10, 11, 12, 13])]));
        assert_eq!(same(&[3, 0, 1]), Ok(vec![(1, vec![10, 12, 11, 13])]));
        assert_eq!(same(&[0]), Ok(vec![(2, vec![])]));
        // Only P8 sees row 3, after row 13 was appended.
        assert_eq!(
            run(&mods, &[0, 1], &[0, 3, 1]),
            Ok(vec![(1, vec![10, 11, 13, 12])])
        );
    }

    #[test]
    fn each_call_treats_the_cache_as_lua_does() {
        let (mut cache, mut added) = (vec![11], vec![]);
        let mut call = |mods: &[u32], clear| {
            added.clear();
            let mods = mods.iter().map(|&nested| Ok(Some(nested)));
            apply_enemy_modifiers(mods, clear, &mut cache, &mut added).unwrap();
            added.clone()
        };
        assert_eq!(call(&[11, 12, 11], true), [11, 12]);
        assert_eq!(call(&[12, 13], false), [13]);
        assert_eq!(call(&[12], true), [12]);
    }

    #[test]
    fn refuses_rows_it_does_not_model() {
        let mut c = capture();
        c.rows.push((4, tagged(14)));
        c.rows.push((
            5,
            Row {
                value: Value::Other,
                ..plain(0)
            },
        ));
        c.rows.push((
            6,
            Row {
                flags: 1,
                value: Value::Other,
                ..plain(0)
            },
        ));
        c.rows.push((
            7,
            Row {
                value: Value::Nothing,
                ..plain(0)
            },
        ));
        let mods = checked(c, &[0, 1]).unwrap();
        let refused = |row| run(&mods, &[0, 1, row], &[0, 1, row]);
        assert_eq!(refused(4), Err(Refusal::Row("tags")));
        assert_eq!(refused(5), Err(Refusal::Row("value")));
        // Tabulate drops a row with flags before its value matters.
        assert_eq!(refused(6), Ok(vec![]));
        assert_eq!(refused(7), Ok(vec![]));
        assert_eq!(refused(8), Err(Refusal::Row("unpacked")));
    }

    #[test]
    fn rows_with_tags_keep_their_base_result() {
        let mut c = capture();
        // Row 4 applied 14 in P8 only, row 5 never applied 15.
        c.rows.push((4, tagged(14)));
        c.rows.push((5, tagged(15)));
        c.rows.push((6, plain(14)));
        c.buckets[0].rows.push((14, 9));
        c.recorded[1].push((14, 9));
        // A row that shares the table of a row with tags has no known result.
        assert!(checked(c, &[0, 1, 4, 5]).is_err());
        let mut c = capture();
        c.rows.push((4, tagged(14)));
        c.rows.push((5, tagged(15)));
        c.buckets[0].rows.push((14, 9));
        c.recorded[1].push((14, 9));
        let mods = checked(c, &[0, 1, 4, 5]).unwrap();
        let same = |rows: &[u32]| run(&mods, rows, rows);
        assert_eq!(
            same(&[0, 3, 1, 4, 5]),
            Ok(vec![(1, vec![10, 11, 12, 13, 14])])
        );
        for changed in [&[0, 1, 4][..], &[0, 1, 5, 4], &[0, 1], &[0, 1, 4, 5, 4]] {
            assert_eq!(same(changed), Err(Refusal::Row("tags")));
        }
    }

    #[test]
    fn refuses_buckets_it_cannot_place_or_that_are_read() {
        let mut c = capture();
        c.buckets[1].read = Read::Ordered;
        c.buckets[0].rows.swap(0, 2);
        let mods = checked(c, &[0, 1]).unwrap();
        let same = |rows: &[u32]| run(&mods, rows, rows);
        assert_eq!(same(&[0, 3, 1]), Err(Refusal::Order(1)));
        let mut c = capture();
        c.buckets[1].read = Read::Ordered;
        let mods = checked(c, &[0, 1]).unwrap();
        assert_eq!(run(&mods, &[0], &[0]), Err(Refusal::Reader(2)));
        // Reading an unchanged bucket does no harm.
        assert_eq!(run(&mods, &[1], &[1]), Ok(vec![(1, vec![10, 13])]));
    }

    #[test]
    fn an_order_free_read_allows_only_the_same_rows_per_call() {
        let served = |read, first: &[u32], second: &[u32]| {
            let mut c = capture();
            c.buckets[0] = Bucket::new(1, read, vec![(10, 2), (11, 5), (12, 6), (13, 8)]);
            c.buckets[1].rows[0].1 = 7;
            c.recorded[0] = vec![(11, 5), (12, 6), (21, 7)];
            run(&checked(c, &[0, 3, 1]).unwrap(), first, second)
        };
        let reordered = Ok(vec![(1, vec![10, 12, 11, 13])]);
        let refused = Err(Refusal::Reader(1));
        let swapped = [3, 0, 1];
        assert_eq!(served(Read::Never, &swapped, &swapped), reordered);
        assert_eq!(served(Read::OrderFree, &swapped, &swapped), reordered);
        assert_eq!(served(Read::Ordered, &swapped, &swapped), refused);
        // One row fewer, and a row that moves from P2 to P8
        assert_eq!(served(Read::OrderFree, &[0, 1], &[0, 1]), refused);
        assert_eq!(served(Read::OrderFree, &[0, 1], &[0, 3, 1]), refused);
        // Only P8 differs
        let mut c = capture();
        c.buckets[0].read = Read::OrderFree;
        let mods = checked(c, &[0, 1]).unwrap();
        assert_eq!(run(&mods, &[0, 1], &[0, 3, 1]), refused);
    }

    #[test]
    fn a_base_that_lua_does_not_confirm_switches_the_step_off() {
        let off = |change: fn(&mut Capture)| {
            let mut c = capture();
            change(&mut c);
            checked(c, &[0, 1]).err()
        };
        let text = |s: &str| Some(s.to_string());
        assert_eq!(off(|_| ()), None);
        assert_eq!(
            off(|c| c.calls[1].clear_cache = true),
            text("clearCache of the calls")
        );
        assert_eq!(
            off(|c| c.recorded[0].reverse()),
            text("call 1 appends differ")
        );
        assert_eq!(
            off(|c| c.recorded[1].push((12, 9))),
            text("call 2 appends differ")
        );
        assert_eq!(
            off(|c| c.recorded[0][1].1 = 7),
            text("call 1 is interrupted")
        );
        assert_eq!(
            off(|c| c.buckets[1].rows.clear()),
            text("an appended row is not in its bucket")
        );
        assert_eq!(
            off(|c| c.rows[0].1.value = Value::Other),
            text("base Row(\"value\")")
        );
    }
}
