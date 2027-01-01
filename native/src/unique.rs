//! Keep the earliest upper-triangle pair for each distinct set of passive IDs.
//! Only input paths are indexed. Workers never share a set of visited unions.
use std::collections::{HashMap, HashSet};

pub(super) struct Unions {
    duplicate: Vec<bool>,
    containing: Option<HashMap<i32, Vec<usize>>>,
}

// Both slices are strictly increasing. Once a match is found, the next
// requested ID can only occur to its right.
fn first_missing(needed: &[i32], available: &[i32]) -> Option<i32> {
    let mut remaining = available.iter();
    needed
        .iter()
        .copied()
        .find(|id| !remaining.any(|x| x == id))
}

fn same_union(mut a: &[i32], mut b: &[i32], union: &[i32]) -> bool {
    for id in union {
        let in_a = a.first() == Some(id);
        let in_b = b.first() == Some(id);
        if !in_a && !in_b {
            return false;
        }
        a = &a[usize::from(in_a)..];
        b = &b[usize::from(in_b)..];
    }
    a.is_empty() && b.is_empty()
}

impl Unions {
    pub(super) fn new(ids: &[i32], offsets: &[u32]) -> Option<Self> {
        if offsets.len() < 2 || offsets[0] != 0 || *offsets.last()? as usize != ids.len() {
            return None;
        }
        let mut seen = HashSet::new();
        let mut duplicate = Vec::with_capacity(offsets.len() - 1);
        let mut containing: HashMap<i32, Vec<usize>> = HashMap::new();
        for (i, range) in offsets.windows(2).enumerate() {
            let path = ids.get(range[0] as usize..range[1] as usize)?;
            if *path.first()? <= 0 || path.windows(2).any(|p| p[0] >= p[1]) {
                return None;
            }
            let repeated = !seen.insert(path);
            duplicate.push(repeated);
            if !repeated {
                for &id in path {
                    containing.entry(id).or_default().push(i);
                }
            }
        }

        // A witness for P is an ID whose every containing path includes P.
        // If every path has a witness, every path inside a union is contained
        // in one of its constituents. Thus its maximal paths uniquely identify
        // the diagonal or incomparable pair. Check the actual paths because
        // later path improvements can leave older prefixes in their descendants.
        let path = |i: usize| &ids[offsets[i] as usize..offsets[i + 1] as usize];
        let mut certified = duplicate.clone();
        for group in containing.values() {
            let &shortest = group.iter().min_by_key(|&&i| path(i).len())?;
            if !certified[shortest]
                && group
                    .iter()
                    .all(|&i| first_missing(path(shortest), path(i)).is_none())
            {
                certified[shortest] = true;
            }
        }
        Some(Self {
            duplicate,
            containing: (!certified.iter().all(|&ok| ok)).then_some(containing),
        })
    }

    /// Called only for a diagonal or incomparable pair i <= j, with the
    /// sorted union and the same paths used at construction.
    pub(super) fn canonical(
        &self,
        ids: &[i32],
        offsets: &[u32],
        i: usize,
        j: usize,
        union: &[i32],
    ) -> bool {
        if self.duplicate[i] || self.duplicate[j] {
            return false;
        }
        let Some(containing) = &self.containing else {
            return true;
        };
        // Every representation has a path containing the rarest ID. The
        // other path must cover the first missing ID, unless it's a diagonal.
        let path = |k: usize| &ids[offsets[k] as usize..offsets[k + 1] as usize];
        let candidates = union
            .iter()
            .map(|id| &containing[id])
            .min_by_key(|rows| rows.len())
            .unwrap();
        for &x in candidates {
            let a = path(x);
            if a.len() > union.len() || first_missing(a, union).is_some() {
                continue;
            }
            let Some(missing) = first_missing(union, a) else {
                if (x, x) < (i, j) {
                    return false;
                }
                continue;
            };
            for &y in &containing[&missing] {
                if (x.min(y), x.max(y)) >= (i, j) {
                    continue;
                }
                let b = path(y);
                // A full-length path is eligible only on its own diagonal.
                if b.len() < union.len() && same_union(a, b, union) {
                    return false;
                }
            }
        }
        true
    }
}
