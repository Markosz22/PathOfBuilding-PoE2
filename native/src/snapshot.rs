//! The overlay: the passive nodes of a candidate on one fixed build.
//!
//! Lua packs one snapshot per worker calculator: the base player and enemy
//! stores at CalcSetup's copyBase point as a store.rs buffer, every passive
//! node with its ordered modifier rows, the `pairs(spec.allocNodes)` order and
//! the passives that items grant between the two node passes. A candidate
//! reproduces the passive-node part of `calcs.initEnv`:
//!
//! - the iteration order of `env.allocNodes` after the merge and at the second
//!   node pass, by emulating LuaJIT's table layout for integer keys,
//! - the ordered rows that both `buildModListForNodeList` calls return,
//! - the `Multiplier:Allocated*` counter rows added after the first pass.
//!
//! A candidate whose result could differ from Lua is refused as a whole with
//! a counted reason. Nothing in this module reads Lua types.

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::store::{StoreHandle, StoreReply, pob_store_free, pob_store_load, pob_store_rows};

// The boundary reads this module's private state.
#[path = "boundary.rs"]
mod boundary;
#[path = "delta.rs"]
mod delta;
#[path = "rank.rs"]
mod rank;

const MAGIC: u32 = u32::from_le_bytes(*b"PBSN");
const VERSION: u32 = 1;
const NONE: u32 = u32::MAX;

type Load<T> = Result<T, &'static str>;

/// Largest node ID `Snapshot::by_id` indexes. A snapshot with a larger ID
/// fails to load with a reason, so the caller keeps the Lua calculation.
const MAX_NODE_ID: u32 = 1 << 20;

// Snapshot flags
/// The base pass met a radius jewel or an ExtraJewelFunc.
const SNAP_RADIUS: u32 = 1;
/// NativeStore could not pack the base stores.
const SNAP_STORE_UNSUPPORTED: u32 = 2;

// Node flags
const NODE_ASCENDANCY: u32 = 1;
const NODE_ARMOUR: u32 = 2;
const NODE_GRANTED: u32 = 4;
const NODE_FREE: u32 = 8;
const NODE_PARENT: u32 = 16;
/// A jewel socket that holds an item
const NODE_SOCKET_ITEM: u32 = 32;
/// The item in this socket has a radius
const NODE_RADIUS: u32 = 64;
const NODE_ALLOCATED: u32 = 128;
/// CalcSetup reads this node by ID while it equips items (39935, Necromantic
/// Talisman). Ascendancy nodes need no refusal of their own: they count and
/// contribute rows like other nodes, and their item rows are refused by name.
const NODE_ITEM_READ: u32 = 256;
const NODE_KNOWN: u32 = NODE_ITEM_READ
    | NODE_ASCENDANCY
    | NODE_ARMOUR
    | NODE_GRANTED
    | NODE_FREE
    | NODE_PARENT
    | NODE_SOCKET_ITEM
    | NODE_RADIUS
    | NODE_ALLOCATED;

// Node types
const NOTABLE: u32 = 1;
const KEYSTONE: u32 = 2;
const MASTERY: u32 = 3;
const NODE_TYPES: u32 = 6;

// Row bits
/// NativeStore's packer could not represent the row, or a mask, source or tag
/// list is malformed.
const ROW_UNSUPPORTED: u32 = 1;
const ROW_PARSED_LINE: u32 = 2;
/// A Condition tag whose var starts with WeaponSet. CalcSetup 361-371 edits
/// or removes it in place whenever buildModListForNode runs on the node.
const ROW_WEAPON_SET: u32 = 4;

// String traits, derived at load
/// One of the names in CalcSetup's prefilter
const NAME_PREFILTER: u8 = 1;
/// SmallPassiveSkillEffect and the two jewel variants
const NAME_SMALL: u8 = 2;
/// Read from the first pass's list while items and granted passives are
/// processed, or from the modDB after the second pass to restart initEnv
const NAME_ITEMS: u8 = 4;

const PREFILTER: [&[u8]; 6] = [
    b"PassiveSkillHasNoEffect",
    b"AllocatedPassiveSkillHasNoEffect",
    b"PassiveSkillEffect",
    b"PassiveSkillHasOtherEffect",
    b"ExtraSkill",
    b"CanExplode",
];
/// CalcSetup.lua 1228-1859 and PassiveSpec.lua 1399-1402 read these from
/// nodesModsList (GetWeaponSetCount reads AdditionalWeaponSet). An
/// ExtraJewelFunc row restarts initEnv with extra radius functions.
const ITEMS: [&[u8]; 16] = [
    b"GemlingQuality",
    b"CanUseBonded",
    b"GiantsBlood",
    b"InstrumentsOfPower",
    b"LordOfTheWilds",
    b"ArcaneArchery",
    b"SocketRunesOnCharacter",
    b"AdditionalWeaponSet",
    b"AdditionalRingSlot",
    b"EnableProsperosCoins",
    b"NonUniqueTimeLostJewelRadius",
    b"CannotGainSpiritFromEquipment",
    b"EffectOfBonusesFromWand",
    b"EffectOfBonusesFromFocus",
    b"WildwoodEmpowermentsFromCharms",
    b"ExtraJewelFunc",
];
const SMALL: [&[u8]; 3] = [
    b"SmallPassiveSkillEffect",
    b"JewelSmallPassiveSkillEffect",
    b"JewelNotablePassiveSkillEffect",
];

/// Refusal reasons. Index 0 is unused so that a reply of 0 means accepted.
/// The boundary's reasons follow these.
pub const REASONS: usize = 19;
const SNAPSHOT_RADIUS: u32 = 1;
const STORE_UNSUPPORTED: u32 = 2;
const RADIUS_JEWEL: u32 = 3;
const JEWEL_SOCKET: u32 = 4;
/// Retired: split into the node reasons from 11 on. The code stays so later
/// reasons keep their numbers.
const _NODE_NOT_PLAIN: u32 = 5;
const UNSUPPORTED_ROW: u32 = 6;
const SMALL_PASSIVE_EFFECT: u32 = 7;
const BASE_UNSTABLE: u32 = 8;
/// Retired: CalcSetup adds nodes in ID order, so no path is refused for its
/// insertion order. The code stays so later reasons keep their numbers.
const _PATH_ORDER: u32 = 9;
const ITEM_INTERACTION: u32 = 10;
// A changed node that CalcSetup does not return as its own rows, in order:
/// Mastery (CS 1175-1187 counts it, its rows depend on the chosen effect)
const NODE_MASTERY: u32 = 11;
/// A passive that items grant (CS 19-20, 1227-1230, 1279)
const NODE_GRANTED_PASSIVE: u32 = 12;
/// Retired: `Node::passes` has what a keystone gives (CS 203-209).
const _NODE_KEYSTONE: u32 = 13;
/// allocMode other than 0 (CS 263; CS 365-374 adds a WeaponSet tag in place)
const NODE_ALLOC_MODE: u32 = 14;
/// node.modList.parent (CS 263)
const NODE_PARENT_LIST: u32 = 15;
/// A row named in CalcSetup's prefilter (CS 242-259, used at CS 276-359)
const NODE_SPECIAL_NAME: u32 = 16;
/// A row with parsedLine, a jewel modifier (CS 267, 375-379)
const NODE_PARSED_LINE: u32 = 17;
/// A row with a WeaponSet condition tag (CS 361-371)
const NODE_WEAPON_SET_TAG: u32 = 18;

// ---------------------------------------------------------------------------
// LuaJIT table layout for non-negative integer keys

/// The parts of a LuaJIT 2.1 GCtab that decide `next` order for integer
/// keys: the array part, the hash part with its chains and the free pointer.
/// Inserts follow lj_tab_set, lj_tab_newkey, rehashtab and lj_tab_resize.
/// Deleting stores nil and keeps the dead key, as Lua does.
mod table {
    const NIL: u32 = u32::MAX;
    /// LJ_MAX_ASIZE
    const MAX_ASIZE: u32 = (1 << 27) + 1;
    const MAX_ABITS: usize = 28;

    #[derive(Clone, Copy)]
    struct Slot {
        key: u32,
        live: bool,
        next: u32,
    }
    const EMPTY: Slot = Slot {
        key: NIL,
        live: false,
        next: NIL,
    };

    #[derive(Default)]
    pub struct Table {
        array: Vec<bool>,
        /// Empty when the table uses the shared nil node (hmask 0).
        hash: Vec<Slot>,
        free: usize,
    }

    fn hash(key: u32) -> u32 {
        // hashnum: lo and hi words of the double, hi shifted left by one,
        // then hashrot's x86/x64 variant.
        let bits = f64::from(key).to_bits();
        let mut lo = bits as u32;
        let mut hi = ((bits >> 32) as u32) << 1;
        lo ^= hi;
        hi = hi.rotate_left(14);
        lo = lo.wrapping_sub(hi);
        hi = hi.rotate_left(5);
        hi ^= lo;
        hi.wrapping_sub(lo.rotate_left(13))
    }

    fn fls(x: u32) -> u32 {
        31 - x.leading_zeros()
    }

    fn count_int(key: u32, bins: &mut [u32; MAX_ABITS]) -> u32 {
        if key < MAX_ASIZE {
            bins[if key > 2 { fls(key - 1) as usize } else { 0 }] += 1;
            1
        } else {
            0
        }
    }

    impl Table {
        fn main(&self, key: u32) -> usize {
            (hash(key) & (self.hash.len() as u32 - 1)) as usize
        }

        fn find(&self, key: u32) -> Option<usize> {
            if self.hash.is_empty() {
                return None;
            }
            let mut n = self.main(key) as u32;
            while n != NIL {
                let slot = &self.hash[n as usize];
                if slot.key == key {
                    return Some(n as usize);
                }
                n = slot.next;
            }
            None
        }

        /// `t[key] = true`
        pub fn set(&mut self, key: u32) {
            if (key as usize) < self.array.len() {
                self.array[key as usize] = true;
            } else if let Some(n) = self.find(key) {
                self.hash[n].live = true;
            } else {
                self.new_key(key);
            }
        }

        /// `t[key] = nil`
        pub fn delete(&mut self, key: u32) {
            if (key as usize) < self.array.len() {
                self.array[key as usize] = false;
            } else if let Some(n) = self.find(key) {
                self.hash[n].live = false;
            }
        }

        fn new_key(&mut self, key: u32) {
            if self.hash.is_empty() {
                self.rehash(key);
                return self.set(key);
            }
            let mut n = self.main(key);
            if self.hash[n].live {
                let mut free = self.free;
                loop {
                    if free == 0 {
                        self.rehash(key);
                        return self.set(key);
                    }
                    free -= 1;
                    if self.hash[free].key == NIL {
                        break;
                    }
                }
                self.free = free;
                let mut collide = self.main(self.hash[n].key);
                if collide != n {
                    while self.hash[collide].next != n as u32 {
                        collide = self.hash[collide].next as usize;
                    }
                    self.hash[collide].next = free as u32;
                    self.hash[free] = self.hash[n];
                    self.hash[n].next = NIL;
                    self.hash[n].live = false;
                    // LuaJIT then rechains dead string keys only.
                } else {
                    self.hash[free].next = self.hash[n].next;
                    self.hash[n].next = free as u32;
                    n = free;
                }
            }
            self.hash[n].key = key;
            self.hash[n].live = true;
        }

        fn rehash(&mut self, extra: u32) {
            let mut bins = [0u32; MAX_ABITS];
            let mut asize = 0;
            let mut i = 0usize;
            if !self.array.is_empty() {
                // countarray
                let len = self.array.len();
                for (b, bin) in bins.iter_mut().enumerate() {
                    let mut top = 2usize << b;
                    if top >= len {
                        top = len - 1;
                        if i > top {
                            break;
                        }
                    }
                    let mut n = 0;
                    while i <= top {
                        if self.array[i] {
                            n += 1;
                        }
                        i += 1;
                    }
                    *bin += n;
                    asize += n;
                }
            }
            let mut total = 1 + asize;
            for slot in &self.hash {
                if slot.live {
                    asize += count_int(slot.key, &mut bins);
                    total += 1;
                }
            }
            asize += count_int(extra, &mut bins);
            // bestasize
            let (mut sum, mut na, mut size) = (0u32, 0u32, 0u32);
            let mut b = 0;
            while 2 * asize > (1u32 << b) && sum != asize {
                if bins[b] > 0 {
                    sum += bins[b];
                    if 2 * sum > (1u32 << b) {
                        size = (2u32 << b) + 1;
                        na = sum;
                    }
                }
                b += 1;
            }
            total -= na;
            let bits = match total {
                0 => 0,
                1 => 1,
                t => 1 + fls(t - 1),
            };
            self.resize(size as usize, bits);
        }

        fn resize(&mut self, asize: usize, bits: u32) {
            let old_hash = std::mem::take(&mut self.hash);
            if asize > self.array.len() {
                self.array.resize(asize, false);
            }
            if bits > 0 {
                self.hash = vec![EMPTY; 1 << bits];
                self.free = self.hash.len();
            } else {
                self.free = 0;
            }
            if asize < self.array.len() {
                let tail = self.array.split_off(asize);
                for (i, live) in tail.into_iter().enumerate() {
                    if live {
                        // lj_tab_setinth always uses the hash part.
                        let key = (asize + i) as u32;
                        match self.find(key) {
                            Some(n) => self.hash[n].live = true,
                            None => self.new_key(key),
                        }
                    }
                }
            }
            for slot in old_hash {
                if slot.live {
                    self.set(slot.key);
                }
            }
        }

        /// Keys in `next` order: the array part, then the hash part.
        pub fn order(&self, out: &mut Vec<u32>) {
            out.clear();
            out.extend((0..self.array.len() as u32).filter(|&k| self.array[k as usize]));
            out.extend(self.hash.iter().filter(|s| s.live).map(|s| s.key));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::Table;

        /// Generated by the bundled LuaJIT: keys inserted in order, every
        /// third key deleted, `pairs` order, three more insertions (the first
        /// revives a dead key), `pairs` order.
        type Case = (
            &'static [u32],
            &'static [u32],
            &'static [u32],
            &'static [u32],
            &'static [u32],
        );
        const CASES: &[Case] = &include!("snapshot_cases.in");

        #[test]
        fn matches_luajit() {
            let mut out = Vec::new();
            for (i, &(keys, dels, first, extra, second)) in CASES.iter().enumerate() {
                let mut t = Table::default();
                keys.iter().for_each(|&k| t.set(k));
                dels.iter().for_each(|&k| t.delete(k));
                t.order(&mut out);
                assert_eq!(out, first, "case {i} after deletion");
                extra.iter().for_each(|&k| t.set(k));
                t.order(&mut out);
                assert_eq!(out, second, "case {i} after insertion");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Snapshot

#[derive(Clone, Copy, PartialEq, Debug)]
enum Value {
    Nil,
    False,
    True,
    Num(f64),
    Str(u32),
    Table(u32),
}

struct Row {
    store_row: u32,
    name: u32,
    kind: u32,
    value: Value,
    /// Masks as i64 converted from the Lua number
    flags: i64,
    keywords: i64,
    source: u32,
    tags: u32,
    bits: u32,
}

#[derive(Clone, Copy)]
struct Span {
    start: u32,
    len: u32,
}

impl Span {
    fn range(self) -> std::ops::Range<usize> {
        self.start as usize..(self.start + self.len) as usize
    }
}

struct Node {
    id: u32,
    kind: u32,
    alloc_mode: Option<f64>,
    flags: u32,
    rows: Span,
    keystone: u32,
    /// What `direct` stands for: the node's own rows, except that a keystone adds `keystone` in the
    /// first pass and has nothing else in the second
    passes: [Span; 2],
    /// Rows Lua returned for this node in the base pass: [first, second]
    captured: [Option<Span>; 2],
}

/// Owns a store handle from pob_store_load.
struct Store(*mut StoreHandle);

// SAFETY: only drop uses the pointer, and it needs the owner.
unsafe impl Sync for Store {}

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: the handle came from pob_store_load and is released once.
        unsafe { pob_store_free(self.0) }
    }
}

/// Reply buffers. The FFI result points into these until the next candidate.
#[derive(Default)]
struct Scratch {
    order: [Vec<u32>; 2],
    rows: [Vec<u32>; 2],
    owners: Vec<u32>,
    counters: Vec<Counter>,
    entries: Vec<(u32, bool)>,
    /// Added nodes in ID order
    added: Vec<u32>,
    /// The candidate removes nodes
    remove: bool,
    message: String,
}

pub struct Snapshot {
    flags: u32,
    /// The base stores. This module only checks that store.rs accepts them.
    _store: Option<Store>,
    names: Vec<u8>,
    /// String table text, for the boundary's name map
    texts: Vec<Box<[u8]>>,
    rows: Vec<Row>,
    nodes: Vec<Node>,
    /// Node index by node ID, NONE where no node has the ID
    by_id: Vec<u32>,
    node_rows: Vec<u32>,
    alloc_order: Vec<u32>,
    granted: Vec<u32>,
    counters: [Option<f64>; 5],
    plain: Vec<bool>,
    refusals: [u64; REASONS],
    scratch: Scratch,
    boundary: Option<Box<boundary::Boundary>>,
    rank: Option<Box<rank::Rank>>,
}

struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    fn u32(&mut self) -> Load<u32> {
        let (head, rest) = self
            .data
            .split_first_chunk::<4>()
            .ok_or("truncated buffer")?;
        self.data = rest;
        Ok(u32::from_le_bytes(*head))
    }
    fn u64(&mut self) -> Load<u64> {
        let lo = self.u32()? as u64;
        Ok(lo | (self.u32()? as u64) << 32)
    }
    fn bytes(&mut self, len: usize) -> Load<&'a [u8]> {
        let padded = len.checked_next_multiple_of(4).ok_or("length overflow")?;
        if padded > self.data.len() {
            return Err("truncated buffer");
        }
        let (bytes, rest) = self.data.split_at(padded);
        self.data = rest;
        Ok(&bytes[..len])
    }
    fn index(&mut self, bound: usize) -> Load<u32> {
        let i = self.u32()?;
        if i as usize >= bound {
            return Err("index out of range");
        }
        Ok(i)
    }
    fn optional(&mut self, bound: usize) -> Load<u32> {
        let i = self.u32()?;
        if i != NONE && i as usize >= bound {
            return Err("index out of range");
        }
        Ok(i)
    }
    /// A count whose entries take at least `words` words each.
    fn count(&mut self, words: usize) -> Load<usize> {
        let n = self.u32()? as usize;
        if n.saturating_mul(words * 4) > self.data.len() {
            return Err("count exceeds the buffer");
        }
        Ok(n)
    }
    fn span(&mut self, bound: usize) -> Load<Span> {
        let (start, len) = (self.u32()?, self.u32()?);
        if start as usize > bound || len as usize > bound - start as usize {
            return Err("span out of range");
        }
        Ok(Span { start, len })
    }
    fn optional_span(&mut self, bound: usize) -> Load<Option<Span>> {
        let (start, len) = (self.u32()?, self.u32()?);
        if start == NONE && len == NONE {
            return Ok(None);
        }
        if start as usize > bound || len as usize > bound - start as usize {
            return Err("span out of range");
        }
        Ok(Some(Span { start, len }))
    }
}

impl Snapshot {
    fn load(data: &[u8]) -> Load<Snapshot> {
        let mut r = Reader { data };
        if r.u32()? != MAGIC {
            return Err("snapshot has the wrong magic");
        }
        if r.u32()? != VERSION {
            return Err("snapshot has an unsupported version");
        }
        if r.u32()? as usize != data.len() {
            return Err("snapshot length does not match");
        }
        let flags = r.u32()?;
        if flags & !(SNAP_RADIUS | SNAP_STORE_UNSUPPORTED) != 0 {
            return Err("unknown snapshot flags");
        }
        let store_len = r.u32()? as usize;
        let store_bytes = r.bytes(store_len)?;
        if store_len != 0 && flags & SNAP_STORE_UNSUPPORTED != 0 {
            return Err("store presence does not match the flags");
        }

        let n = r.count(1)?;
        let mut names = Vec::with_capacity(n);
        let mut texts = Vec::with_capacity(n);
        for _ in 0..n {
            let len = r.u32()? as usize;
            let text = r.bytes(len)?;
            texts.push(text.into());
            let mut traits = 0;
            if PREFILTER.contains(&text) {
                traits |= NAME_PREFILTER;
            }
            if SMALL.contains(&text) {
                traits |= NAME_SMALL;
            }
            if ITEMS.contains(&text) {
                traits |= NAME_ITEMS;
            }
            names.push(traits);
        }

        let n = r.count(13)?;
        let mut rows = Vec::with_capacity(n);
        for _ in 0..n {
            let store_row = r.u32()?;
            let name = r.index(names.len())?;
            let kind = r.index(names.len())?;
            let tag = r.u32()?;
            let bits = r.u64()?;
            let value = match tag {
                0 => Value::Nil,
                1 => Value::False,
                2 => Value::True,
                3 => Value::Num(f64::from_bits(bits)),
                4 if bits < names.len() as u64 => Value::Str(bits as u32),
                5 if bits <= u32::MAX as u64 => Value::Table(bits as u32),
                _ => return Err("bad value"),
            };
            let (flags, keywords) = (r.u64()? as i64, r.u64()? as i64);
            let source = r.optional(names.len())?;
            let tags = r.u32()?;
            let bits = r.u32()?;
            if bits & !(ROW_UNSUPPORTED | ROW_PARSED_LINE | ROW_WEAPON_SET) != 0 {
                return Err("unknown row bits");
            }
            rows.push(Row {
                store_row,
                name,
                kind,
                value,
                flags,
                keywords,
                source,
                tags,
                bits,
            });
        }

        let n = r.count(1)?;
        let mut node_rows = Vec::with_capacity(n);
        for _ in 0..n {
            node_rows.push(r.index(rows.len())?);
        }
        let n = r.count(13)?;
        let mut nodes = Vec::with_capacity(n);
        let mut by_id = Vec::new();
        let pool = node_rows.len();
        for _ in 0..n {
            let id = r.u32()?;
            let kind = r.u32()?;
            if kind >= NODE_TYPES {
                return Err("unknown node type");
            }
            let has_mode = r.u32()?;
            let mode = f64::from_bits(r.u64()?);
            let alloc_mode = match has_mode {
                0 => None,
                1 => Some(mode),
                _ => return Err("bad allocMode"),
            };
            let flags = r.u32()?;
            if flags & !NODE_KNOWN != 0 {
                return Err("unknown node flags");
            }
            let rows_span = r.span(pool)?;
            let keystone = r.optional(rows.len())?;
            let captured = [r.optional_span(pool)?, r.optional_span(pool)?];
            if id > MAX_NODE_ID {
                return Err("node id above 2^20, the limit of the dense node index");
            }
            if by_id.len() <= id as usize {
                by_id.resize(id as usize + 1, NONE);
            }
            if by_id[id as usize] != NONE {
                return Err("duplicate node id");
            }
            by_id[id as usize] = nodes.len() as u32;
            let mut passes = [rows_span; 2];
            if kind == KEYSTONE {
                let start = node_rows.len() as u32;
                node_rows.extend_from_within(rows_span.range());
                node_rows.extend((keystone != NONE).then_some(keystone));
                let own = u32::from(keystone != NONE);
                let len = rows_span.len + own;
                passes = [(start, len), (start + rows_span.len, own)]
                    .map(|(start, len)| Span { start, len });
            }
            nodes.push(Node {
                id,
                kind,
                alloc_mode,
                flags,
                rows: rows_span,
                keystone,
                passes,
                captured,
            });
        }
        let list = |r: &mut Reader| -> Load<Vec<u32>> {
            let n = r.count(1)?;
            (0..n).map(|_| r.index(nodes.len())).collect()
        };
        let alloc_order = list(&mut r)?;
        let granted = list(&mut r)?;
        let mut counters = [None; 5];
        for counter in &mut counters {
            let present = r.u32()?;
            let value = f64::from_bits(r.u64()?);
            *counter = match present {
                0 => None,
                1 => Some(value),
                _ => return Err("bad counter"),
            };
        }
        if !r.data.is_empty() {
            return Err("trailing bytes");
        }
        let mut seen = vec![false; nodes.len()];
        for &i in &alloc_order {
            if std::mem::replace(&mut seen[i as usize], true) {
                return Err("duplicate allocated node");
            }
            if nodes[i as usize].flags & NODE_ALLOCATED == 0 {
                return Err("allocated order names an unallocated node");
            }
        }
        if nodes
            .iter()
            .filter(|n| n.flags & NODE_ALLOCATED != 0)
            .count()
            != alloc_order.len()
        {
            return Err("allocated flags do not match the order");
        }

        // The context ModList of the store snapshot holds every row in order.
        let store = if store_len > 0 {
            let mut handle = std::ptr::null_mut();
            // SAFETY: every field of StoreReply is a pointer or an integer, so
            // zero is a valid value. It is only written by the call below.
            let mut reply: StoreReply = unsafe { std::mem::zeroed() };
            // SAFETY: store_bytes is a live slice and both outputs are writable.
            let code = unsafe {
                pob_store_load(
                    store_bytes.as_ptr(),
                    store_bytes.len(),
                    &mut handle,
                    &mut reply,
                )
            };
            if code != 0 || handle.is_null() {
                return Err("store.rs rejected the base stores");
            }
            let store = Store(handle);
            let mut ids = vec![0u32; rows.len()];
            // SAFETY: the handle is live and `ids` has room for rows.len() ids.
            let count = unsafe { pob_store_rows(&*store.0, 0, NONE, ids.as_mut_ptr(), ids.len()) };
            if count != rows.len() || ids.iter().zip(&rows).any(|(&id, row)| id != row.store_row) {
                return Err("store rows do not match the node rows");
            }
            Some(store)
        } else {
            // Without a store the rows are numbered as in the pack of the ranking.
            let unsupported = flags & SNAP_STORE_UNSUPPORTED != 0;
            if rows
                .iter()
                .any(|row| (row.store_row == NONE) != unsupported)
            {
                return Err("store rows do not match the flags");
            }
            None
        };

        let mut snapshot = Snapshot {
            flags,
            _store: store,
            names,
            texts,
            rows,
            nodes,
            by_id,
            node_rows,
            alloc_order,
            granted,
            counters,
            plain: Vec::new(),
            refusals: [0; REASONS],
            scratch: Scratch::default(),
            boundary: None,
            rank: None,
        };
        snapshot.plain = (0..snapshot.nodes.len())
            .map(|i| snapshot.is_plain(&snapshot.nodes[i], false))
            .collect();
        Ok(snapshot)
    }

    fn node_rows(&self, node: &Node) -> &[u32] {
        &self.node_rows[node.rows.range()]
    }

    /// CalcSetup's plainNodes predicate with no radius jewels. An added node
    /// has allocMode set to 0 before the predicate runs.
    fn is_plain(&self, node: &Node, added: bool) -> bool {
        let mode_zero = match node.alloc_mode {
            Some(mode) => mode == 0.0,
            None => added,
        };
        node.kind != KEYSTONE
            && mode_zero
            && node.flags & NODE_PARENT == 0
            && self.node_rows(node).iter().all(|&i| {
                let row = &self.rows[i as usize];
                self.names[row.name as usize] & (NAME_PREFILTER | NAME_SMALL) == 0
                    && row.tags == 0
                    && row.bits & ROW_PARSED_LINE == 0
            })
    }

    /// Why buildModListForNode would not return the node's own rows in
    /// order, or None. With no radius jewel and no SmallPassiveSkillEffect
    /// in the pass (both refused elsewhere), a node passes CS 199-429 with
    /// its own rows unchanged unless it is a keystone, has an allocMode other
    /// than 0, a parent list, or a row with a prefilter name, a small passive
    /// name, parsedLine or a WeaponSet condition tag. Other tags do not
    /// change the rows: AddList appends them as they are.
    fn direct(&self, node: &Node, added: bool) -> Option<u32> {
        let mode_zero = match node.alloc_mode {
            Some(mode) => mode == 0.0,
            None => added,
        };
        if !mode_zero {
            return Some(NODE_ALLOC_MODE);
        }
        if node.flags & NODE_PARENT != 0 {
            return Some(NODE_PARENT_LIST);
        }
        for &i in self.node_rows(node) {
            let row = &self.rows[i as usize];
            let traits = self.names[row.name as usize];
            if traits & NAME_PREFILTER != 0 {
                return Some(NODE_SPECIAL_NAME);
            }
            if traits & NAME_SMALL != 0 {
                return Some(SMALL_PASSIVE_EFFECT);
            }
            if row.bits & ROW_PARSED_LINE != 0 {
                return Some(NODE_PARSED_LINE);
            }
            if row.bits & ROW_WEAPON_SET != 0 {
                return Some(NODE_WEAPON_SET_TAG);
            }
        }
        None
    }

    /// Rows of one node in pass 0 (keystone modifiers included) or pass 1.
    fn rows_for(&self, node: u32, added: bool, pass: usize) -> Result<&[u32], u32> {
        Ok(&self.node_rows[self.span_for(node, added, pass)?.range()])
    }
    fn span_for(&self, node: u32, added: bool, pass: usize) -> Result<Span, u32> {
        let n = &self.nodes[node as usize];
        if self.direct(n, added).is_none() {
            return Ok(n.passes[pass]);
        }
        if self
            .node_rows(n)
            .iter()
            .any(|&i| self.names[self.rows[i as usize].name as usize] & NAME_SMALL != 0)
        {
            return Err(SMALL_PASSIVE_EFFECT);
        }
        let span = n.captured[pass].ok_or(BASE_UNSTABLE)?;
        let rows = &self.node_rows[span.range()];
        // A copy made by scaling has a new identity on every pass.
        let own = self.node_rows(n);
        if rows.iter().any(|r| !own.contains(r) && *r != n.keystone) {
            return Err(BASE_UNSTABLE);
        }
        Ok(span)
    }

    /// Inserts the allocated nodes that are not removed, clears free granted
    /// passives (first pass order) and replays every granted assignment
    /// (second). CalcSetup guards those with `override.removeNodes[node.id]`,
    /// which never matches because removeNodes is keyed by node tables, so a
    /// removed node that items grant returns in the second pass.
    fn merge(
        &self,
        mut t: table::Table,
        remove: bool,
        entries: &[(u32, bool)],
        first: &mut Vec<u32>,
        second: &mut Vec<u32>,
    ) {
        for &node in &self.alloc_order {
            if !(remove && entries.iter().any(|&(n, _)| n == node)) {
                t.set(self.nodes[node as usize].id);
            }
        }
        t.order(first);
        for &id in first.iter() {
            let n = &self.nodes[self.by_id[id as usize] as usize];
            if n.flags & (NODE_GRANTED | NODE_FREE) == NODE_GRANTED | NODE_FREE {
                t.delete(id);
            }
        }
        t.order(first);
        for &node in &self.granted {
            t.set(self.nodes[node as usize].id);
        }
        t.order(second);
    }

    fn candidate(&mut self, ids: &[i32]) -> Result<Option<u32>, String> {
        let mut scratch = std::mem::take(&mut self.scratch);
        let result = self.evaluate(ids, &mut scratch);
        self.scratch = scratch;
        if let Ok(Some(reason)) = result {
            self.refusals[reason as usize] += 1;
        } else if result.is_ok() {
            self.refusals[0] += 1;
        }
        result
    }

    /// Ok(None) when accepted, Ok(Some(reason)) when refused.
    fn evaluate(&self, ids: &[i32], s: &mut Scratch) -> Result<Option<u32>, String> {
        if let Some(reason) = self.prepare(ids, s)? {
            return Ok(Some(reason));
        }
        for pass in 0..2 {
            s.owners.clear();
            for k in 0..s.order[pass].len() {
                let node = self.by_id[s.order[pass][k] as usize];
                let n = &self.nodes[node as usize];
                if n.flags & NODE_RADIUS != 0 {
                    return Ok(Some(RADIUS_JEWEL));
                }
                let rows = match self.rows_for(node, s.added.contains(&node), pass) {
                    Ok(rows) => rows,
                    Err(reason) => return Ok(Some(reason)),
                };
                s.rows[pass].extend_from_slice(rows);
                s.owners.extend(std::iter::repeat_n(node, rows.len()));
            }
            if s.rows[pass]
                .iter()
                .any(|&i| self.rows[i as usize].bits & ROW_UNSUPPORTED != 0)
            {
                return Ok(Some(UNSUPPORTED_ROW));
            }
        }
        self.count(s);
        Ok(None)
    }

    /// The node orders, refusals and counters of `evaluate` without the row
    /// lists. `known[pass][node]` marks nodes that the accepted empty addition
    /// visits in that pass: their rows were checked there and do not change.
    fn evaluate_orders(
        &self,
        ids: &[i32],
        s: &mut Scratch,
        known: &[Vec<bool>; 2],
    ) -> Result<Option<u32>, String> {
        if let Some(reason) = self.prepare(ids, s)? {
            return Ok(Some(reason));
        }
        for (pass, known) in known.iter().enumerate() {
            let mut unsupported = false;
            for &id in &s.order[pass] {
                let node = self.by_id[id as usize];
                if known[node as usize] {
                    continue;
                }
                if self.nodes[node as usize].flags & NODE_RADIUS != 0 {
                    return Ok(Some(RADIUS_JEWEL));
                }
                match self.rows_for(node, s.added.contains(&node), pass) {
                    Ok(rows) => {
                        unsupported |= rows
                            .iter()
                            .any(|&i| self.rows[i as usize].bits & ROW_UNSUPPORTED != 0)
                    }
                    Err(reason) => return Ok(Some(reason)),
                }
            }
            if unsupported {
                return Ok(Some(UNSUPPORTED_ROW));
            }
        }
        self.count(s);
        Ok(None)
    }

    /// Parses the candidate, applies the node refusals and builds both
    /// `allocNodes` orders.
    fn prepare(&self, ids: &[i32], s: &mut Scratch) -> Result<Option<u32>, String> {
        for v in s.order.iter_mut().chain(s.rows.iter_mut()) {
            v.clear();
        }
        s.counters.clear();
        s.message.clear();
        // Worker encoding: one signed ID, a report path [0, op, signed IDs]
        // or a search path of positive IDs. No IDs is the empty addition.
        // CalcSetup adds the nodes in ID order, whatever the encoding order.
        let (remove, list) = match ids {
            [] => (false, ids),
            [id] => (*id < 0, ids),
            [0, op, rest @ ..] if *op == 1 || *op == -1 => (*op < 0, rest),
            _ if ids.iter().all(|&id| id > 0) => (false, ids),
            _ => return Err("malformed candidate encoding".into()),
        };
        s.entries.clear();
        s.remove = remove;
        for &id in list {
            let node = self
                .by_id
                .get(id.unsigned_abs() as usize)
                .copied()
                .filter(|&n| n != NONE)
                .ok_or_else(|| format!("unknown node {id}"))?;
            let allocated = self.nodes[node as usize].flags & NODE_ALLOCATED != 0;
            if allocated != (id < 0) {
                return Err(format!("allocation of node {id} changed"));
            }
            if s.entries.iter().any(|&(n, _)| n == node) {
                return Err(format!("duplicate node {id}"));
            }
            s.entries.push((node, allocated));
        }

        if self.flags & SNAP_RADIUS != 0 {
            return Ok(Some(SNAPSHOT_RADIUS));
        }
        if self.flags & SNAP_STORE_UNSUPPORTED != 0 {
            return Ok(Some(STORE_UNSUPPORTED));
        }
        // Nodes whose presence changes. A removal of an unallocated node
        // changes nothing in Lua.
        for &(node, allocated) in &s.entries {
            if remove && !allocated {
                continue;
            }
            let n = &self.nodes[node as usize];
            if n.flags & NODE_RADIUS != 0 {
                return Ok(Some(RADIUS_JEWEL));
            }
            if n.flags & NODE_SOCKET_ITEM != 0 {
                return Ok(Some(JEWEL_SOCKET));
            }
            // Rows or identities that CalcSetup reads while it equips items
            // and collects granted passives, so the item set could change.
            if n.flags & NODE_ITEM_READ != 0
                || self
                    .node_rows(n)
                    .iter()
                    .any(|&i| self.names[self.rows[i as usize].name as usize] & NAME_ITEMS != 0)
            {
                return Ok(Some(ITEM_INTERACTION));
            }
            if n.kind == MASTERY {
                return Ok(Some(NODE_MASTERY));
            }
            if n.flags & NODE_GRANTED != 0 {
                return Ok(Some(NODE_GRANTED_PASSIVE));
            }
            if let Some(reason) = self.direct(n, !remove) {
                return Ok(Some(reason));
            }
            if self
                .node_rows(n)
                .iter()
                .any(|&i| self.rows[i as usize].bits & ROW_UNSUPPORTED != 0)
            {
                return Ok(Some(UNSUPPORTED_ROW));
            }
        }

        // CalcSetup: added nodes in ascending node ID order, then the rest of
        // the merge.
        let mut t = table::Table::default();
        s.added.clear();
        if !remove {
            s.added.extend(s.entries.iter().map(|&(node, _)| node));
            s.added
                .sort_unstable_by_key(|&node| self.nodes[node as usize].id);
            for &node in &s.added {
                t.set(self.nodes[node as usize].id);
            }
        }
        let [first, second] = &mut s.order;
        self.merge(t, remove, &s.entries, first, second);
        Ok(None)
    }

    /// Counter rows after the first pass. Masteries were refused before.
    fn count(&self, s: &mut Scratch) {
        let [mut notable, mut armour, mastery, types, life] = self.counters;
        let mut adjust = |node: u32, delta: f64| {
            let n = &self.nodes[node as usize];
            if n.kind == NOTABLE {
                notable = notable.map(|x| x + delta);
                if n.flags & NODE_ARMOUR != 0 {
                    armour = armour.map(|x| x + delta);
                }
            }
        };
        if s.remove {
            for &node in &self.alloc_order {
                if s.entries.iter().any(|&(n, _)| n == node) {
                    adjust(node, -1.0);
                }
            }
        } else {
            for &node in &s.added {
                adjust(node, 1.0);
            }
        }
        for (code, value) in [notable, armour, mastery, types, life]
            .into_iter()
            .enumerate()
        {
            if let Some(value) = value.filter(|&x| x > 0.0) {
                s.counters.push(Counter {
                    code: code as u32,
                    padding: 0,
                    value,
                });
            }
        }
    }
}

// ---------------------------------------------------------------------------
// FFI

const OK: i32 = 0;
const MALFORMED: i32 = 1;
const PANIC: i32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Counter {
    /// 0 AllocatedNotable, 1 AllocatedConnectedNotable, 2 AllocatedMastery,
    /// 3 AllocatedMasteryType, 4 AllocatedLifeMastery
    code: u32,
    padding: u32,
    value: f64,
}

/// One candidate. Arrays belong to the snapshot and stay valid until its next
/// candidate or until it is freed. Orders hold node IDs, rows hold indexes
/// into the packed row table.
#[repr(C)]
pub struct SnapResult {
    /// 0 accepted, otherwise the refusal reason. Arrays are empty if refused.
    reason: u32,
    padding: u32,
    order: [*const u32; 2],
    order_len: [usize; 2],
    rows: [*const u32; 2],
    rows_len: [usize; 2],
    counters: *const Counter,
    counters_len: usize,
    message: *const u8,
    message_len: usize,
}

/// A packed row as Rust holds it, for comparison with the live modifier.
#[repr(C)]
pub struct SnapRow {
    store_row: u32,
    name: u32,
    kind: u32,
    value_kind: u32,
    value: u64,
    /// Masks as i64 converted from the Lua number
    flags: i64,
    keywords: i64,
    source: u32,
    tags: u32,
    bits: u32,
    padding: u32,
}

fn guarded<T>(fail: T, body: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(fail)
}

fn write_message(out: &mut SnapResult, message: &str) {
    // `message` is static text or the snapshot's scratch string.
    out.message = message.as_ptr();
    out.message_len = message.len();
}

/// Loads a snapshot. On success `*out` owns it until pob_snapshot_free. On
/// failure `*reason` points to static text.
///
/// # Safety
/// `data` has `len` readable bytes for the duration of the call. `out`,
/// `reason` and `reason_len` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_snapshot_load(
    data: *const u8,
    len: usize,
    out: &mut *mut Snapshot,
    reason: &mut *const u8,
    reason_len: &mut usize,
) -> i32 {
    *out = std::ptr::null_mut();
    let data = if data.is_null() {
        &[][..]
    } else {
        // SAFETY: the caller guarantees `len` readable bytes during this call.
        // Everything kept is copied.
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    let result = guarded(Err("snapshot loader panicked"), || Snapshot::load(data));
    match result {
        Ok(snapshot) => {
            *out = Box::into_raw(Box::new(snapshot));
            OK
        }
        Err(text) => {
            (*reason, *reason_len) = (text.as_ptr(), text.len());
            MALFORMED
        }
    }
}

/// Evaluates one candidate in the worker's signed ID encoding.
///
/// # Safety
/// `snapshot` is live and not used concurrently. `ids` has `count` readable
/// IDs or is null with a count of 0. `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_snapshot_candidate(
    snapshot: &mut Snapshot,
    ids: *const i32,
    count: usize,
    out: &mut SnapResult,
) -> i32 {
    let ids = if count == 0 {
        &[][..]
    } else {
        // SAFETY: the caller guarantees `count` readable IDs. They are not kept.
        unsafe { std::slice::from_raw_parts(ids, count) }
    };
    *out = SnapResult {
        reason: 0,
        padding: 0,
        order: [std::ptr::null(); 2],
        order_len: [0; 2],
        rows: [std::ptr::null(); 2],
        rows_len: [0; 2],
        counters: std::ptr::null(),
        counters_len: 0,
        message: std::ptr::null(),
        message_len: 0,
    };
    let result = catch_unwind(AssertUnwindSafe(|| snapshot.candidate(ids)));
    let s = &mut snapshot.scratch;
    match result {
        Err(_) => {
            write_message(out, "snapshot candidate panicked");
            PANIC
        }
        Ok(Ok(Some(reason))) => {
            out.reason = reason;
            write_message(out, &s.message);
            OK
        }
        Ok(Ok(None)) => {
            for pass in 0..2 {
                out.order[pass] = s.order[pass].as_ptr();
                out.order_len[pass] = s.order[pass].len();
                out.rows[pass] = s.rows[pass].as_ptr();
                out.rows_len[pass] = s.rows[pass].len();
            }
            out.counters = s.counters.as_ptr();
            out.counters_len = s.counters.len();
            OK
        }
        Ok(Err(message)) => {
            s.message = message;
            write_message(out, &s.message);
            MALFORMED
        }
    }
}

/// Copies up to `capacity` packed rows. Returns the full count.
///
/// # Safety
/// `out` is null or has room for `capacity` rows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_snapshot_rows(
    snapshot: &Snapshot,
    out: *mut SnapRow,
    capacity: usize,
) -> usize {
    if !out.is_null() {
        for (i, row) in snapshot.rows.iter().take(capacity).enumerate() {
            let (value_kind, value) = match row.value {
                Value::Nil => (0, 0),
                Value::False => (1, 0),
                Value::True => (2, 0),
                Value::Num(x) => (3, x.to_bits()),
                Value::Str(i) => (4, i as u64),
                Value::Table(i) => (5, i as u64),
            };
            let packed = SnapRow {
                store_row: row.store_row,
                name: row.name,
                kind: row.kind,
                value_kind,
                value,
                flags: row.flags,
                keywords: row.keywords,
                source: row.source,
                tags: row.tags,
                bits: row.bits,
                padding: 0,
            };
            // SAFETY: i < capacity, within the caller's buffer.
            unsafe { out.add(i).write(packed) };
        }
    }
    snapshot.rows.len()
}

/// Copies up to `capacity` plain predicates, one byte per packed node, for a
/// node that is already allocated. Returns the full count.
///
/// # Safety
/// `out` is null or has room for `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_snapshot_plain(
    snapshot: &Snapshot,
    out: *mut u8,
    capacity: usize,
) -> usize {
    if !out.is_null() {
        for (i, &plain) in snapshot.plain.iter().take(capacity).enumerate() {
            // SAFETY: i < capacity, within the caller's buffer.
            unsafe { out.add(i).write(plain as u8) };
        }
    }
    snapshot.plain.len()
}

/// Candidates per outcome since load: index 0 accepted, then each reason.
///
/// # Safety
/// `out` has room for REASONS counts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_snapshot_refusals(snapshot: &Snapshot, out: *mut u64) {
    // SAFETY: the caller provides REASONS writable counts.
    unsafe { std::ptr::copy_nonoverlapping(snapshot.refusals.as_ptr(), out, REASONS) };
}

/// # Safety
/// `snapshot` is null or comes from pob_snapshot_load and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_snapshot_free(snapshot: *mut Snapshot) {
    if !snapshot.is_null() {
        // SAFETY: the pointer came from Box::into_raw and is released once.
        drop(unsafe { Box::from_raw(snapshot) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::perform::{charges, misc};

    struct Writer(Vec<u32>);
    impl Writer {
        fn u64(&mut self, x: u64) {
            self.0.extend([x as u32, (x >> 32) as u32]);
        }
        fn text(&mut self, text: &str) {
            self.0.push(text.len() as u32);
            let mut bytes = text.as_bytes().to_vec();
            bytes.resize(text.len().next_multiple_of(4), 0);
            self.0.extend(
                bytes
                    .chunks(4)
                    .map(|c| u32::from_le_bytes(c.try_into().unwrap())),
            );
        }
        fn finish(mut self) -> Vec<u8> {
            self.0[2] = self.0.len() as u32 * 4;
            self.0.iter().flat_map(|w| w.to_le_bytes()).collect()
        }
    }

    /// Two allocated nodes and two unallocated notables, one row each. No
    /// store, so every candidate is refused for that reason unless the flag is
    /// cleared by the test.
    fn snapshot(flags: u32) -> Vec<u8> {
        snapshot_with(flags, &[], 2)
    }

    /// `granted` lists node indices that items grant before the second pass;
    /// `name` is the string index of node 300's row (3 is an item row).
    fn snapshot_with(flags: u32, granted: &[u32], name: u32) -> Vec<u8> {
        snapshot_rows(flags, granted, name, &Variant::default())
    }

    /// Changes to the default test snapshot: the names of the rows, per-row tag
    /// counts and row bits, and node 300's type, allocMode and flags.
    struct Variant {
        first: &'static str,
        second: &'static str,
        tags: [u32; 4],
        bits: [u32; 4],
        kind300: u32,
        mode300: f64,
        flags300: u32,
    }
    impl Default for Variant {
        fn default() -> Self {
            Variant {
                first: "Str",
                second: "Dex",
                tags: [0; 4],
                bits: [0; 4],
                kind300: NOTABLE,
                mode300: 0.0,
                flags300: 0,
            }
        }
    }

    fn snapshot_rows(flags: u32, granted: &[u32], name: u32, v: &Variant) -> Vec<u8> {
        let mut w = Writer(vec![MAGIC, VERSION, 0, flags, 0]);
        w.0.push(4);
        w.text(v.first);
        w.text("BASE");
        w.text(v.second);
        w.text("AdditionalRingSlot");
        w.0.push(4);
        for (i, (name, value)) in [(0, 5.0), (0, 7.0), (name, 0.5), (2, 1.5f64)]
            .into_iter()
            .enumerate()
        {
            w.0.extend([NONE, name, 1, 3]);
            w.u64(value.to_bits());
            w.u64(0);
            w.u64(0);
            w.0.extend([NONE, v.tags[i], v.bits[i]]);
        }
        w.0.extend([4, 0, 1, 2, 3]);
        w.0.push(4);
        for (i, (id, kind, flags)) in [
            (100, 0, NODE_ALLOCATED),
            (200, 0, NODE_ALLOCATED),
            (300, v.kind300, v.flags300),
            (400, NOTABLE, NODE_ARMOUR),
        ]
        .into_iter()
        .enumerate()
        {
            w.0.extend([id, kind, 1]);
            w.u64(if id == 300 { v.mode300 } else { 0.0 }.to_bits());
            w.0.extend([flags, i as u32, 1, NONE, NONE, NONE, NONE, NONE]);
        }
        w.0.extend([2, 0, 1, granted.len() as u32]);
        w.0.extend(granted);
        for value in [Some(2.0), Some(0.0), None, None, None] {
            w.0.push(value.is_some() as u32);
            w.u64(value.unwrap_or(0.0f64).to_bits());
        }
        w.finish()
    }

    fn run(snapshot: &mut Snapshot, ids: &[i32]) -> (SnapResult, i32) {
        let mut out = std::mem::MaybeUninit::<SnapResult>::uninit();
        // SAFETY: test buffers are live, and the result is fully written.
        unsafe {
            let code =
                pob_snapshot_candidate(snapshot, ids.as_ptr(), ids.len(), &mut *out.as_mut_ptr());
            (out.assume_init(), code)
        }
    }

    fn slice<T>(ptr: *const T, len: usize) -> &'static [T] {
        if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(ptr, len) }
        }
    }

    #[test]
    fn rejects_malformed_buffers() {
        let good = snapshot(SNAP_STORE_UNSUPPORTED);
        assert!(Snapshot::load(&good).is_ok());
        assert!(Snapshot::load(&good[..good.len() - 4]).is_err());
        let mut bad = good.clone();
        bad[4] = 9;
        assert_eq!(
            Snapshot::load(&bad).err(),
            Some("snapshot has an unsupported version")
        );
        // A store must be present unless the flag says it is unsupported.
        assert!(Snapshot::load(&snapshot(0)).is_err());
        // Node IDs above the dense index limit fail the load with a reason
        // through the FFI, without a panic.
        let pattern: Vec<u8> = [400, NOTABLE, 1]
            .iter()
            .flat_map(|v: &u32| v.to_le_bytes())
            .collect();
        let at = good
            .windows(12)
            .position(|w| w == pattern.as_slice())
            .unwrap();
        for (id, ok) in [(MAX_NODE_ID, true), (MAX_NODE_ID + 1, false)] {
            let mut big = good.clone();
            big[at..at + 4].copy_from_slice(&id.to_le_bytes());
            let mut out = std::ptr::null_mut();
            let (mut reason, mut len) = (std::ptr::null(), 0);
            // SAFETY: the buffer is live during the call.
            let code = unsafe {
                pob_snapshot_load(big.as_ptr(), big.len(), &mut out, &mut reason, &mut len)
            };
            assert_eq!(code == OK, ok);
            if ok {
                // SAFETY: `out` came from pob_snapshot_load and is not used again.
                unsafe { pob_snapshot_free(out) };
            } else {
                assert!(out.is_null());
                assert_eq!(
                    slice(reason, len),
                    b"node id above 2^20, the limit of the dense node index"
                );
            }
        }
    }

    #[test]
    fn counters_order_and_refusals() {
        let mut s = Snapshot::load(&snapshot(SNAP_STORE_UNSUPPORTED)).unwrap();
        assert_eq!(run(&mut s, &[300]).0.reason, STORE_UNSUPPORTED);
        s.flags = 0;
        let (out, code) = run(&mut s, &[400]);
        assert_eq!((code, out.reason), (OK, 0));
        assert_eq!(slice(out.rows_len.as_ptr(), 1), &[3]);
        let counters = slice(out.counters, out.counters_len);
        assert_eq!(
            counters
                .iter()
                .map(|c| (c.code, c.value))
                .collect::<Vec<_>>(),
            [(0, 3.0), (1, 1.0)]
        );
        let (out, _) = run(&mut s, &[-100]);
        assert_eq!(slice(out.order[0], out.order_len[0]), &[200]);
        assert_eq!(slice(out.rows[1], out.rows_len[1]), &[1]);
        // Nodes are added in ID order, whatever the encoding order.
        let (a, _) = run(&mut s, &[0, 1, 300, 400]);
        let first = (a.reason, slice(a.order[1], a.order_len[1]).to_vec());
        let (b, _) = run(&mut s, &[0, 1, 400, 300]);
        assert_eq!(
            first,
            (b.reason, slice(b.order[1], b.order_len[1]).to_vec())
        );
        assert_eq!(first.0, 0);
        // Allocation state is part of the encoding.
        assert_eq!(run(&mut s, &[100]).1, MALFORMED);
        assert_eq!(run(&mut s, &[7]).1, MALFORMED);
    }

    /// PBBD for the synthetic snapshot: buckets Str (both allocated rows from
    /// the second pass) and Multiplier:AllocatedNotable (the counter row).
    /// `read_str`: None if Str is not read, else whether its reads are order-free.
    fn boundary_buffer(read_str: Option<bool>) -> Vec<u8> {
        boundary_buffer_named("Str", "P5@CP441", read_str)
    }

    fn boundary_buffer_named(first: &str, step: &str, read: Option<bool>) -> Vec<u8> {
        boundary_buffer_steps(
            [first, "Dex"],
            step,
            read.map(|free| [0, free as u32, 4]),
            0,
            NONE,
        )
    }

    /// `rows` names the rows of nodes 100 and 200, and of 300 and 400. `step`
    /// makes the read `read`: one of `rows`, order-free, the sites. `steps`
    /// are on. `reader` is a written key that is also read elsewhere.
    fn boundary_buffer_steps(
        rows: [&str; 2],
        step: &str,
        read: Option<[u32; 3]>,
        steps: u32,
        reader: u32,
    ) -> Vec<u8> {
        let mut names = rows.to_vec();
        let counters = [
            "Multiplier:AllocatedNotable",
            "Multiplier:AllocatedConnectedNotable",
            "Multiplier:AllocatedMastery",
            "Multiplier:AllocatedMasteryType",
            "Multiplier:AllocatedLifeMastery",
        ];
        names.extend(counters);
        names.extend(["base", step]);
        // The keys, inputs and rows of the charge and doActorMisc steps
        let multipliers = charges::MULTIPLIERS.map(|(text, _)| ("multiplier:", text));
        let keys: Vec<String> = (charges::Out::TEXTS.iter().map(|&text| ("output:", text)))
            .chain(multipliers)
            .chain(misc::Out::TEXTS.iter().map(|&text| ("output:", text)))
            .map(|(map, text)| format!("{map}{text}"))
            .collect();
        let inputs = [charges::Name::TEXTS, misc::Name::TEXTS];
        let texts = keys.iter().map(String::as_str);
        for text in texts.chain([inputs[0], inputs[1], misc::Row::TEXTS].concat()) {
            if !names.contains(&text) {
                names.push(text);
            }
        }
        let index = |text: &str| names.iter().position(|&n| n == text).unwrap() as u32;
        let mut w = Writer(vec![u32::from_le_bytes(*b"PBBD"), 8, 0, 8, 0, NONE]);
        w.0.push(names.len() as u32);
        for name in &names {
            w.text(name);
        }
        // Arena: the four snapshot rows, then the counter row
        w.0.push(5);
        for name in [0, 0, 1, 1, 2] {
            w.0.extend([NONE, name]);
        }
        w.0.extend([4, 0, 1, 2, 3]);
        let (base, step) = (index("base"), index(step));
        w.0.push(2);
        w.0.extend([0, NONE, 0, 2, 2, 0, 1, base, 1, 2, base]);
        w.0.extend([2, NONE, 1, 0, 1, 4, 0, base]);
        for (code, name) in counters.iter().enumerate() {
            w.0.extend([index(name), (code == 0) as u32, 0]);
            w.u64(if code == 0 { 2.0f64 } else { 0.0 }.to_bits());
        }
        w.0.push(read.is_some() as u32);
        if let Some([name, free, sites]) = read {
            w.0.extend([name, step, free, sites]);
        }
        w.0.extend([0, 0]);
        // Recompute section
        w.0.push(steps);
        for value in [0.0f64, 6.0, 1.0, 35.0] {
            w.u64(value.to_bits());
        }
        w.0.extend([0, 0]);
        w.0.extend([base; 36]);
        w.0.extend([NONE; 3]);
        w.0.push(31 + keys.len() as u32);
        for _ in 0..31 {
            w.0.extend([base, 0]);
        }
        for (i, key) in keys.iter().enumerate() {
            w.0.extend([index(key), (i as u32 == reader) as u32]);
        }
        // Captured values of the keys and of three rows (nil)
        for _ in 0..34 + keys.len() {
            w.0.push(3);
            w.u64(0);
        }
        w.0.push(0);
        // Final values: 93 names, item amounts, captured finals
        w.0.push(93);
        w.0.extend([base; 93]);
        for _ in 0..42 {
            w.u64(0);
        }
        // Enemy step, off: its name, two calls, no rows, appends and buckets
        w.0.push(base);
        w.0.extend([0; 8]);
        // doActorCharges: two calls, inputs without rows, captured values (nil)
        w.0.extend([0; 2]);
        w.0.push(inputs[0].len() as u32);
        w.0.extend(inputs[0].iter().map(|text| index(text)));
        w.0.push(0);
        for _ in 0..charges::VALUES {
            w.0.push(3);
            w.u64(0);
        }
        // doActorMisc: start, inputs, block starts, four numbers and no rows
        w.0.push(0);
        w.0.push(inputs[1].len() as u32);
        w.0.extend(inputs[1].iter().map(|text| index(text)));
        // The rows of nodes 300 and 400 are flags if the step is on.
        let flags: &[u32] = if steps == 0 { &[] } else { &[2, 3] };
        w.0.push(flags.len() as u32);
        for &row in flags {
            w.0.extend([row, 4]);
            for value in [1.0f64, 0.0, 0.0] {
                w.u64(value.to_bits());
            }
            w.0.push(NONE);
        }
        w.0.extend([0; misc::BLOCKS]);
        for _ in 0..4 {
            w.u64(0);
        }
        for text in misc::Row::TEXTS {
            w.0.extend([index(text), NONE, 3]);
            w.u64(0);
        }
        w.finish()
    }

    fn attach(snapshot: &mut Snapshot, data: &[u8]) -> i32 {
        let (mut reason, mut len) = (std::ptr::null(), 0);
        // SAFETY: the buffer is live for the call and the outputs are writable.
        unsafe {
            boundary::pob_snapshot_attach_boundary(
                snapshot,
                data.as_ptr(),
                data.len(),
                &mut reason,
                &mut len,
            )
        }
    }

    fn bound(snapshot: &mut Snapshot, ids: &[i32]) -> boundary::BoundaryResult {
        let mut out = std::mem::MaybeUninit::<boundary::BoundaryResult>::uninit();
        // SAFETY: test buffers are live, and the result is fully written.
        unsafe {
            let code = boundary::pob_snapshot_boundary(
                snapshot,
                ids.as_ptr(),
                ids.len(),
                &mut *out.as_mut_ptr(),
            );
            assert_eq!(code, OK);
            out.assume_init()
        }
    }

    #[test]
    fn boundary_splices_unread_names_and_refuses_read_ones() {
        let mut s = Snapshot::load(&snapshot(SNAP_STORE_UNSUPPORTED)).unwrap();
        s.flags = 0;
        let buffer = boundary_buffer(None);
        assert_eq!(attach(&mut s, &buffer[..buffer.len() - 4]), MALFORMED);
        assert_eq!(attach(&mut s, &buffer), OK);
        // The steps are off here, so are the final values.
        let (mut values, mut name) = ([0.0; 6], 0);
        // SAFETY: room for six numbers.
        let code = unsafe { boundary::pob_boundary_final(&mut s, values.as_mut_ptr(), &mut name) };
        assert_eq!(code, 1);
        // Every candidate below is also checked against the full regroup.
        assert_eq!(boundary::pob_boundary_cross_check(&mut s, 1), OK);
        assert_eq!(boundary::pob_boundary_cross_check(&mut s, 3), MALFORMED);
        // Removing node 100 drops its Str row from the second pass.
        let out = bound(&mut s, &[-100]);
        assert_eq!(out.reason, 0);
        assert_eq!(slice(out.buckets, 3 * out.buckets_len), &[0, 0, 1]);
        assert_eq!(slice(out.rows, out.rows_len), &[1]);
        // A new notable adds a Dex bucket and a fresh counter row (arena size 5);
        // the inserted node also moves the allocated nodes in the LuaJIT table,
        // so the Str rows come back in the other order.
        let out = bound(&mut s, &[300]);
        assert_eq!(out.reason, 0);
        assert_eq!(
            slice(out.buckets, 3 * out.buckets_len),
            &[0, 0, 2, 1, 2, 1, 2, 3, 1]
        );
        assert_eq!(slice(out.rows, out.rows_len), &[1, 0, 2, 5]);
        let counters = slice(out.counters, out.counters_len);
        assert_eq!((counters[0].code, counters[0].value), (0, 3.0));
        // Once Str is read before the boundary, both a removal and a reorder of
        // its rows are refused there.
        let mut s = Snapshot::load(&snapshot(SNAP_STORE_UNSUPPORTED)).unwrap();
        s.flags = 0;
        assert_eq!(attach(&mut s, &boundary_buffer(Some(false))), OK);
        let out = bound(&mut s, &[-100]);
        assert_eq!((out.reason, out.name), (READ_NAME, 0));
        let out = bound(&mut s, &[300]);
        assert_eq!((out.reason, out.name), (READ_NAME, 0));
        assert_eq!(bound(&mut s, &[]).reason, 0);
        // If every read of Str is order-free, only its reorder is served, and
        // the splice keeps the candidate's order.
        let mut s = Snapshot::load(&snapshot(SNAP_STORE_UNSUPPORTED)).unwrap();
        s.flags = 0;
        assert_eq!(attach(&mut s, &boundary_buffer(Some(true))), OK);
        assert_eq!(bound(&mut s, &[-100]).reason, READ_NAME);
        let out = bound(&mut s, &[300]);
        assert_eq!(out.reason, 0);
        assert_eq!(slice(out.rows, out.rows_len), &[1, 0, 2, 5]);
    }

    /// The boundary's read_name reason, after the reasons of this module
    const READ_NAME: u32 = REASONS as u32 + 5;

    /// What no build reaches yet: doActorCharges or doActorMisc reads a name
    /// that the port does not have, and another reader of a Rage output.
    #[test]
    fn later_steps_refuse_unknown_and_foreign_reads() {
        let at = |second: &'static str, sites, steps, reader| {
            let v = Variant {
                second,
                ..Variant::default()
            };
            let mut s = Snapshot::load(&snapshot_rows(SNAP_STORE_UNSUPPORTED, &[], 2, &v)).unwrap();
            s.flags = 0;
            let (rows, read) = (["Str", second], Some([1, 0, sites]));
            let buffer = boundary_buffer_steps(rows, "P8@CP1031", read, steps, reader);
            assert_eq!(attach(&mut s, &buffer), OK);
            let out = bound(&mut s, &[300]);
            (out.reason, out.name)
        };
        // The site bits of the charge and doActorMisc steps
        for site in [16, 32] {
            assert_eq!(at("Dex", site, 0, NONE), (READ_NAME, 1));
        }
        // Node 300 starts the Rage block, which writes output.RageEffect. The
        // keys follow nine names, and the Rage outputs the charge values.
        let gain = "Condition:CanGainRage";
        assert_eq!(at(gain, 32, 16, NONE), (0, NONE));
        let effect = charges::VALUES as u32;
        assert_eq!(at(gain, 32, 16, effect), (READ_NAME + 1, 9 + effect));
    }

    #[test]
    fn tagged_nodes_are_accepted_unless_calcsetup_edits_them() {
        let load = |v: Variant| {
            let mut s = Snapshot::load(&snapshot_rows(SNAP_STORE_UNSUPPORTED, &[], 2, &v)).unwrap();
            s.flags = 0;
            s
        };
        // Node 300's row has a tag: its own row, as for a plain node.
        let tagged = |bits: u32| Variant {
            tags: [1, 0, 1, 0],
            bits: [0, 0, bits, 0],
            ..Variant::default()
        };
        let mut s = load(tagged(0));
        assert!(!s.plain[2], "a tagged node is not plain in CalcSetup");
        let (out, code) = run(&mut s, &[300]);
        assert_eq!((code, out.reason), (OK, 0));
        assert_eq!(slice(out.rows[0], out.rows_len[0]).len(), 3);
        // Removing tagged node 100 drops its row.
        let (out, _) = run(&mut s, &[-100]);
        assert_eq!(out.reason, 0);
        assert_eq!(slice(out.rows[0], out.rows_len[0]), &[1]);
        // A keystone gives its rows in the first pass only.
        let v = Variant {
            kind300: KEYSTONE,
            ..tagged(0)
        };
        let (out, _) = run(&mut load(v), &[300]);
        assert_eq!((out.reason, out.rows_len), (0, [3, 2]));
        // Refused, each with its reason
        let (out, _) = run(&mut load(tagged(ROW_WEAPON_SET)), &[300]);
        assert_eq!(out.reason, NODE_WEAPON_SET_TAG);
        let (out, _) = run(&mut load(tagged(ROW_PARSED_LINE)), &[300]);
        assert_eq!(out.reason, NODE_PARSED_LINE);
        for (v, reason) in [
            (
                Variant {
                    kind300: MASTERY,
                    ..tagged(0)
                },
                NODE_MASTERY,
            ),
            (
                Variant {
                    mode300: 1.0,
                    ..tagged(0)
                },
                NODE_ALLOC_MODE,
            ),
            (
                Variant {
                    flags300: NODE_PARENT,
                    ..tagged(0)
                },
                NODE_PARENT_LIST,
            ),
            (
                Variant {
                    flags300: NODE_GRANTED,
                    ..tagged(0)
                },
                NODE_GRANTED_PASSIVE,
            ),
        ] {
            let (out, _) = run(&mut load(v), &[300]);
            assert_eq!(out.reason, reason);
        }
        // A WeaponSet tag on an unchanged node that is visited has its
        // captured rows, which this snapshot lacks.
        let (out, _) = run(
            &mut load(Variant {
                tags: [1, 0, 0, 0],
                bits: [ROW_WEAPON_SET, 0, 0, 0],
                ..Variant::default()
            }),
            &[300],
        );
        assert_eq!(out.reason, BASE_UNSTABLE);
    }

    #[test]
    fn condition_names_are_read_names_like_any_other() {
        // A changed Condition:X bucket that a tag reads before the boundary
        // (the read log has it) is refused with its name; unread, it is
        // spliced like any other name.
        let v = || Variant {
            first: "Condition:X",
            ..Variant::default()
        };
        let mut s = Snapshot::load(&snapshot_rows(SNAP_STORE_UNSUPPORTED, &[], 2, &v())).unwrap();
        s.flags = 0;
        assert_eq!(
            attach(
                &mut s,
                &boundary_buffer_named("Condition:X", "P5@CP441", Some(false))
            ),
            OK
        );
        let out = bound(&mut s, &[-100]);
        assert_eq!((out.reason, out.name), (READ_NAME, 0));
        let mut s = Snapshot::load(&snapshot_rows(SNAP_STORE_UNSUPPORTED, &[], 2, &v())).unwrap();
        s.flags = 0;
        assert_eq!(
            attach(
                &mut s,
                &boundary_buffer_named("Condition:X", "P5@CP441", None)
            ),
            OK
        );
        let out = bound(&mut s, &[-100]);
        assert_eq!(out.reason, 0);
        assert_eq!(slice(out.buckets, 3 * out.buckets_len), &[0, 0, 1]);
    }

    #[test]
    fn static_raw_names_refuse_candidates_that_change_them() {
        // A capture from the static raw read list packs every raw name as
        // read by its raw site, order-sensitive and outside the recomputed
        // steps. A candidate that changes such a name is refused there.
        for name in ["Keystone", "PhysicalMin"] {
            let v = || Variant {
                first: name,
                ..Variant::default()
            };
            let mut s =
                Snapshot::load(&snapshot_rows(SNAP_STORE_UNSUPPORTED, &[], 2, &v())).unwrap();
            s.flags = 0;
            assert_eq!(
                attach(
                    &mut s,
                    &boundary_buffer_named(name, "raw:CS2326", Some(false))
                ),
                OK
            );
            let out = bound(&mut s, &[-100]);
            assert_eq!((out.reason, out.name, out.step), (READ_NAME, 0, 8));
            // Its reorder is refused too: the raw read depends on the order.
            assert_eq!(bound(&mut s, &[300]).reason, READ_NAME);
            assert_eq!(bound(&mut s, &[]).reason, 0);
            // Without the raw name in the read set the same candidate is spliced.
            let mut s =
                Snapshot::load(&snapshot_rows(SNAP_STORE_UNSUPPORTED, &[], 2, &v())).unwrap();
            s.flags = 0;
            assert_eq!(
                attach(&mut s, &boundary_buffer_named(name, "raw:CS2326", None)),
                OK
            );
            assert_eq!(bound(&mut s, &[-100]).reason, 0);
        }
    }

    #[test]
    fn granted_nodes_return_and_item_rows_refuse() {
        // Lua's removeNodes guard never matches, so a removed node that items
        // grant is back for the second pass and its rows count again.
        let mut s = Snapshot::load(&snapshot_with(SNAP_STORE_UNSUPPORTED, &[0], 2)).unwrap();
        s.flags = 0;
        let (out, code) = run(&mut s, &[-100]);
        assert_eq!((code, out.reason), (OK, 0));
        assert_eq!(slice(out.order[0], out.order_len[0]), &[200]);
        let mut second = slice(out.order[1], out.order_len[1]).to_vec();
        second.sort();
        assert_eq!(second, [100, 200]);
        assert_eq!(slice(out.rows_len.as_ptr(), 2), &[1, 2]);
        // Rows read while items are equipped refuse the candidate.
        let mut s = Snapshot::load(&snapshot_with(SNAP_STORE_UNSUPPORTED, &[], 3)).unwrap();
        s.flags = 0;
        assert_eq!(run(&mut s, &[300]).0.reason, ITEM_INTERACTION);
        assert_eq!(run(&mut s, &[400]).0.reason, 0);
    }
}
