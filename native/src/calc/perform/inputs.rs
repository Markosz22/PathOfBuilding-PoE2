//! The buckets that one recomputed step queries with a nil cfg, and those
//! queries (ModDB.lua SumInternal, MoreInternal, FlagInternal and
//! OverrideInternal without a parent). A query with a nil cfg matches a row
//! the same way every time, so rows that never match are dropped at load.

use crate::calc::{Refuse, Step};
use crate::modifiers::pob_match_mod;

const NONE: u32 = u32::MAX;

/// Declares the names or values of a step with their Lua texts. A text that is
/// not the identifier is given after `=`.
macro_rules! texts {
    ($(#[$meta:meta])* $name:ident { $($id:ident $(= $text:literal)?,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        #[repr(u8)]
        pub(crate) enum $name { $($id),* }
        impl $name {
            pub(crate) const TEXTS: &'static [&'static str] =
                &[$($crate::calc::perform::inputs::text!($id $($text)?)),*];
        }
    };
}
macro_rules! text {
    ($id:ident $text:literal) => {
        $text
    };
    ($id:ident) => {
        stringify!($id)
    };
}
pub(crate) use {text, texts};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Base,
    Inc,
    More,
    Override,
    /// The value is 1 for true and 0 for false or nil.
    Flag,
}

impl Kind {
    pub(crate) fn new(code: u32) -> Option<Kind> {
        use Kind::*;
        [Base, Inc, More, Override, Flag]
            .get(code as usize)
            .copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mod {
    pub(crate) kind: Kind,
    pub(crate) value: f64,
    /// ALWAYS, or the index of the step's name `Condition:X` for a row with a
    /// tag for the condition X, which is not set in modDB.conditions: the row
    /// counts if a flag of that name does (ModStore GetCondition).
    pub(crate) when: u32,
}
pub(crate) const ALWAYS: u32 = NONE;

/// A row as the packer describes it
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Row {
    Mod(Mod),
    /// No query of the step can return it
    Skipped,
    Unsupported,
}

impl Row {
    pub(crate) fn new(row: Mod, flags: i64, keywords: i64, match_all: i64) -> Row {
        if pob_match_mod(0, 0, flags, keywords, match_all) == 0 {
            return Row::Skipped;
        }
        Row::Mod(row)
    }
}

/// The buckets of the names that a step reads, at the start of each of its
/// `CALLS` calls.
pub(crate) struct Inputs<const CALLS: usize> {
    /// Boundary string to index in the step's names, NONE for other names
    index: Box<[u32]>,
    names: Box<[u32]>,
    /// Arena row to index in `rows`, NONE for rows of other names
    slot: Box<[u32]>,
    rows: Vec<Row>,
    /// Append sequence at the start of each call
    starts: [u32; CALLS],
    base: [Vec<Vec<Mod>>; CALLS],
}

/// A candidate's buckets where they differ from the base. The vectors keep
/// their memory.
#[derive(Default)]
pub(crate) struct Changed {
    buckets: Vec<(u32, Vec<Mod>)>,
    used: usize,
    ids: Vec<u32>,
}

impl<const CALLS: usize> Inputs<CALLS> {
    /// `names` are the boundary strings in the order of the step's names,
    /// `rows` the arena rows of these names.
    pub(crate) fn new(
        strings: usize,
        arena: &[u32],
        names: Vec<u32>,
        rows: Vec<(u32, Row)>,
        starts: [u32; CALLS],
    ) -> Result<Self, &'static str> {
        let mut index = vec![NONE; strings].into_boxed_slice();
        for (i, &name) in names.iter().enumerate() {
            if index[name as usize] != NONE {
                return Err("duplicate step input");
            }
            index[name as usize] = i as u32;
        }
        let mut slot = vec![NONE; arena.len()].into_boxed_slice();
        for (i, &(id, _)) in rows.iter().enumerate() {
            if index[arena[id as usize] as usize] == NONE || slot[id as usize] != NONE {
                return Err("bad step input row");
            }
            slot[id as usize] = i as u32;
        }
        // A condition's own rows have no condition.
        let condition = |row: &Row| match *row {
            Row::Mod(row) if row.when != ALWAYS => Some(row.when),
            _ => None,
        };
        let mut nested = vec![false; names.len()];
        for (id, row) in &rows {
            nested[index[arena[*id as usize] as usize] as usize] |= condition(row).is_some();
        }
        let mut conditions = rows.iter().filter_map(|(_, row)| condition(row));
        if conditions.any(|when| nested.get(when as usize) != Some(&false)) {
            return Err("bad condition of a step input");
        }
        Ok(Inputs {
            index,
            names: names.into(),
            slot,
            rows: rows.into_iter().map(|(_, row)| row).collect(),
            starts,
            base: std::array::from_fn(|_| Vec::new()),
        })
    }

    pub(crate) fn reads(&self, name: u32) -> bool {
        self.index[name as usize] != NONE
    }

    pub(crate) fn start(&self, call: usize) -> u32 {
        self.starts[call]
    }

    fn collect(&self, ids: &[u32], out: &mut Vec<Mod>) -> Result<(), ()> {
        out.clear();
        for &id in ids {
            // Fresh rows of another step have no slot.
            let slot = self.slot.get(id as usize).copied().unwrap_or(NONE);
            match self.rows.get(slot as usize) {
                Some(Row::Mod(row)) => out.push(*row),
                Some(Row::Skipped) => {}
                Some(Row::Unsupported) | None => return Err(()),
            }
        }
        Ok(())
    }

    /// Reads the base buckets. `cut(name, call, out)` gives the rows of a
    /// bucket at the start of a call. Err is a name with a row that the step
    /// does not model.
    pub(crate) fn load_base(&mut self, cut: impl Fn(u32, u32, &mut Vec<u32>)) -> Result<(), u32> {
        let mut ids = Vec::new();
        for call in 0..CALLS {
            let mut base = Vec::with_capacity(self.names.len());
            for &name in &self.names {
                let mut bucket = Vec::new();
                cut(name, self.starts[call], &mut ids);
                self.collect(&ids, &mut bucket).map_err(|()| name)?;
                base.push(bucket);
            }
            self.base[call] = base;
        }
        Ok(())
    }

    /// The buckets of `call` for a candidate that changes the names `changed`
    pub(crate) fn candidate<'a>(
        &'a self,
        call: usize,
        changed: &[u32],
        cut: impl Fn(u32, u32, &mut Vec<u32>),
        scratch: &'a mut Changed,
    ) -> Result<Buckets<'a>, u32> {
        scratch.used = 0;
        for &name in changed {
            let index = self.index[name as usize];
            if index == NONE {
                continue;
            }
            if scratch.used == scratch.buckets.len() {
                scratch.buckets.push((NONE, Vec::new()));
            }
            cut(name, self.starts[call], &mut scratch.ids);
            let bucket = &mut scratch.buckets[scratch.used];
            bucket.0 = index;
            self.collect(&scratch.ids, &mut bucket.1)
                .map_err(|()| name)?;
            scratch.used += 1;
        }
        Ok(Buckets {
            base: &self.base[call],
            changed: &scratch.buckets[..scratch.used],
            path: 0,
            branches: 0,
        })
    }

    pub(crate) fn base(&self, call: usize) -> Buckets<'_> {
        Buckets {
            base: &self.base[call],
            changed: &[],
            path: 0,
            branches: 0,
        }
    }
}

/// The queries of one call. `path` collects the outcome of every query that
/// can decide a branch. Two runs with the same path make the same queries.
pub(crate) struct Buckets<'a> {
    base: &'a [Vec<Mod>],
    changed: &'a [(u32, Vec<Mod>)],
    path: u128,
    branches: u32,
}

impl Buckets<'_> {
    fn all(&self, name: usize) -> &[Mod] {
        let changed = self.changed.iter().find(|(at, _)| *at as usize == name);
        changed.map_or(&self.base[name], |(_, rows)| rows)
    }
    fn rows(&self, name: usize) -> impl Iterator<Item = &Mod> {
        let set = |row: &Mod| row.kind == Kind::Flag && row.value == 1.0;
        self.all(name)
            .iter()
            .filter(move |row| row.when == ALWAYS || self.all(row.when as usize).iter().any(set))
    }
    /// Notes the outcome of a branch and returns it.
    pub(crate) fn branch(&mut self, taken: bool) -> bool {
        debug_assert!(self.branches < 128);
        self.path = self.path << 1 | u128::from(taken);
        self.branches += 1;
        taken
    }
    /// Sum(kind, nil, names): one running sum over all names
    pub(crate) fn sum(&self, kind: Kind, names: &[usize]) -> f64 {
        let mut result = 0.0;
        for &name in names {
            for row in self.rows(name) {
                if row.kind == kind {
                    result += row.value;
                }
            }
        }
        result
    }
    /// More(nil, names): the product of each name is rounded to two decimals.
    /// The packer refuses rows with another precision.
    fn more(&self, names: &[usize]) -> f64 {
        let mut result = 1.0;
        for &name in names {
            let mut product = 1.0;
            for row in self.rows(name) {
                if row.kind == Kind::More {
                    product *= 1.0 + row.value / 100.0;
                }
            }
            result *= crate::calc::tools::round_to(product, 2);
        }
        result
    }
    /// calcLib.mod(modDB, nil, names)
    pub(crate) fn mod_(&self, names: &[usize]) -> f64 {
        (1.0 + self.sum(Kind::Inc, names) / 100.0) * self.more(names)
    }
    pub(crate) fn flag(&mut self, name: usize) -> bool {
        let set = |row: &Mod| row.kind == Kind::Flag && row.value == 1.0;
        let found = self.rows(name).any(set);
        self.branch(found)
    }
    pub(crate) fn override_(&mut self, name: usize) -> Option<f64> {
        let forces = |row: &&Mod| row.kind == Kind::Override;
        let found = self.rows(name).find(forces).map(|row| row.value);
        self.branch(found.is_some());
        found
    }
    /// The branches taken so far
    pub(crate) fn path(&self) -> (u128, u32) {
        (self.path, self.branches)
    }
    /// Refuses a bucket whose query needs more than a nil cfg.
    pub(crate) fn empty(&self, name: usize, why: &'static str) -> Step {
        if self.all(name).is_empty() {
            Ok(())
        } else {
            Err(Refuse::Unsupported(why))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: Kind, value: f64) -> Mod {
        let when = ALWAYS;
        Mod { kind, value, when }
    }

    #[test]
    fn queries_follow_mod_db() {
        use Kind::*;
        let base = [
            vec![
                row(More, 10.5),
                row(Base, 0.1),
                row(More, 10.5),
                row(Inc, 5.0),
            ],
            vec![row(More, 0.4), row(Base, 0.2), row(Inc, 7.0)],
            vec![row(Flag, 0.0), row(Override, 0.0), row(Override, 4.0)],
        ];
        let mut b = Buckets {
            base: &base,
            changed: &[],
            path: 0,
            branches: 0,
        };
        assert_eq!(b.sum(Base, &[0, 1]), 0.1 + 0.2);
        // 1.105 ^ 2 = 1.221025 rounds to 1.22, and 1.004 to 1
        assert_eq!(b.mod_(&[0, 1]), (1.0 + 12.0 / 100.0) * 1.22);
        assert!(!b.flag(2));
        assert_eq!(b.override_(2), Some(0.0));
        assert_eq!(b.override_(1), None);
        assert_eq!(b.path(), (0b010, 3));
        assert!(b.empty(2, "rows").is_err());
        let changed = [(2, vec![row(Flag, 1.0)])];
        b.changed = &changed;
        assert!(b.flag(2) && b.override_(2).is_none());
        // Rows that need the flag of bucket 2
        let when = Mod {
            when: 2,
            ..row(Override, 9.0)
        };
        let tagged = [(1, vec![when]), changed[0].clone()];
        b.changed = &tagged;
        assert_eq!(b.override_(1), Some(9.0));
        b.changed = &tagged[..1];
        assert_eq!(b.override_(1), None);
    }

    #[test]
    fn each_call_reads_the_rows_before_it() {
        let rows = [1.0, 2.0].map(|value| Row::Mod(row(Kind::Base, value)));
        let rows = vec![(0, rows[0]), (1, rows[1])];
        let mut inputs = Inputs::new(1, &[0, 0], vec![0], rows, [5, 9]).unwrap();
        // The second row is appended between the calls.
        let cut = |_, start, out: &mut Vec<u32>| {
            out.clear();
            out.extend(if start > 7 { 0..2 } else { 0..1 });
        };
        inputs.load_base(cut).unwrap();
        let mut scratch = Changed::default();
        for (call, sum) in [(0, 1.0), (1, 3.0)] {
            assert_eq!(inputs.base(call).sum(Kind::Base, &[0]), sum);
            let db = inputs.candidate(call, &[0], cut, &mut scratch).unwrap();
            assert_eq!(db.sum(Kind::Base, &[0]), sum);
        }
    }

    #[test]
    fn rows_of_other_flags_never_match() {
        let base = row(Kind::Base, 1.0);
        assert_eq!(Row::new(base, 1, 0, 1 << 30), Row::Skipped);
        assert_eq!(Row::new(base, 0, 0, 1 << 30), Row::Mod(base));
    }
}
