//! Insert-only numeric tables for CT 492-521. As in snapshot::table, follow
//! LuaJIT 2.1's lj_tab_set, lj_tab_newkey, rehashtab and lj_tab_resize.
//! Both the insertion order of the next distribution and the bits of each
//! sum depend on the physical order of these slots.
use super::{Refuse, Step};

#[derive(Clone, Copy)]
struct Node {
    key: f64,
    value: f64,
    next: Option<usize>,
}

#[derive(Default)]
pub(super) struct Refunds {
    array: Vec<Option<f64>>,
    hash: Vec<Option<Node>>,
    free: usize,
}

fn index(key: f64) -> Option<usize> {
    let i = key as usize;
    (i < (1 << 27) + 1 && key == i as f64).then_some(i)
}

impl Refunds {
    /// CT's template { [0] = 1 } is only ever read.
    pub fn initial() -> Self {
        Self {
            array: vec![Some(1.0)],
            ..Self::default()
        }
    }

    pub fn pairs(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        let array = self
            .array
            .iter()
            .enumerate()
            .filter_map(|(i, v)| Some((i as f64, (*v)?)));
        array.chain(self.hash.iter().flatten().map(|n| (n.key, n.value)))
    }

    /// hashnum and the x86/x64 hashrot, including fractional keys.
    fn main(&self, key: f64) -> usize {
        let bits = key.to_bits();
        let mut hi = ((bits >> 32) as u32) << 1;
        let lo = (bits as u32 ^ hi).wrapping_sub(hi.rotate_left(14));
        hi = hi.rotate_left(19) ^ lo;
        hi.wrapping_sub(lo.rotate_left(13)) as usize & (self.hash.len() - 1)
    }

    pub fn add(&mut self, key: f64, value: f64) -> Step {
        if key.is_nan() {
            return Err(Refuse::Raises("NaN refund key"));
        }
        let key = if key == 0.0 { 0.0 } else { key };
        *self.entry(key) += value;
        Ok(())
    }

    fn entry(&mut self, key: f64) -> &mut f64 {
        loop {
            if let Some(i) = index(key).filter(|&i| i < self.array.len()) {
                return self.array[i].get_or_insert(0.0);
            }
            if !self.hash.is_empty() {
                let main = self.main(key);
                let mut at = Some(main);
                while let Some(i) = at {
                    let Some(node) = self.hash[i] else { break };
                    if node.key == key {
                        return &mut self.hash[i].as_mut().unwrap().value;
                    }
                    at = node.next;
                }
                if let Some(i) = self.insert(main, key) {
                    return &mut self.hash[i].as_mut().unwrap().value;
                }
            }
            self.rehash(key);
        }
    }

    fn insert(&mut self, main: usize, key: f64) -> Option<usize> {
        let new = Node {
            key,
            value: 0.0,
            next: None,
        };
        let Some(node) = self.hash[main] else {
            self.hash[main] = Some(new);
            return Some(main);
        };
        loop {
            self.free = self.free.checked_sub(1)?;
            if self.hash[self.free].is_none() {
                break;
            }
        }
        let mut parent = self.main(node.key);
        if parent == main {
            self.hash[self.free] = Some(Node {
                next: node.next,
                ..new
            });
            self.hash[main].as_mut().unwrap().next = Some(self.free);
            Some(self.free)
        } else {
            // The occupant belongs to a different chain. Move it and
            // redirect its predecessor so the new key owns its main slot.
            while self.hash[parent].unwrap().next != Some(main) {
                parent = self.hash[parent].unwrap().next.unwrap();
            }
            self.hash[parent].as_mut().unwrap().next = Some(self.free);
            self.hash[self.free] = Some(node);
            self.hash[main] = Some(new);
            Some(main)
        }
    }

    fn rehash(&mut self, extra: f64) {
        // Count integer keys in 0..=2, 3..=4, 5..=8, ... . The extra
        // key participates in sizing but is inserted after all old keys.
        let mut bins = [0usize; 28];
        let mut total = 0usize;
        for key in self.pairs().map(|(k, _)| k).chain([extra]) {
            total += 1;
            if let Some(i) = index(key) {
                bins[if i <= 2 { 0 } else { (i - 1).ilog2() as usize }] += 1;
            }
        }
        let (mut sum, mut array, mut hashed) = (0, 0, total);
        for (b, count) in bins.into_iter().enumerate() {
            sum += count;
            if count > 0 && 2 * sum > 1 << b {
                array = (2 << b) + 1;
                hashed = total - sum;
            }
        }
        let size = if hashed == 0 {
            0
        } else {
            hashed.next_power_of_two().max(2)
        };
        let old = std::mem::replace(&mut self.hash, vec![None; size]);
        self.free = size;
        // With no deletions, a previously dense array stays dense.
        debug_assert!(array >= self.array.len());
        self.array.resize(array, None);
        for node in old.into_iter().flatten() {
            *self.entry(node.key) = node.value;
        }
    }
}
