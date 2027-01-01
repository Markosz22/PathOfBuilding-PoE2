//! Modifier store queries with the semantics of ModStore, ModDB and ModList.
//!
//! Lua packs a snapshot once. Queries read only that snapshot, the candidate
//! overlay and the cfg packed with the query. Every outcome is an exact value,
//! the Lua error upstream would raise, or an explicit "unsupported".

use crate::calc::cfg::{Cfgs, Conds, Stats};
use crate::calc::check::Typed;
use crate::calc::names::{Field, Resource, field};
use crate::calc::output::{Frame, Frames};
use crate::calc::query::Reads;
use crate::modifiers::pob_match_mod;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

const SNAPSHOT_MAGIC: u32 = u32::from_le_bytes(*b"PBMS");
const OVERLAY_MAGIC: u32 = u32::from_le_bytes(*b"PBMO");
const QUERY_MAGIC: u32 = u32::from_le_bytes(*b"PBMQ");
const VERSION: u32 = 3;
/// Encodes an absent index or count.
pub(crate) const NONE: u32 = u32::MAX;
/// Nested EvalMod calls. Real builds nest to depth 2.
const MAX_NESTING: usize = 16;
/// Parent links above any store. Real chains have at most four.
const MAX_PARENTS: usize = 8;
pub(crate) const MAX_NAMES: usize = 8;

/// The packer interns these first, so common types compare as constants.
const FIXED: [&[u8]; 10] = [
    b"BASE",
    b"INC",
    b"MORE",
    b"OVERRIDE",
    b"FLAG",
    b"LIST",
    b"MAX",
    b"CHANCE",
    b"Mana",
    b"Life",
];
pub(crate) const BASE: Sym = 0;
pub(crate) const INC: Sym = 1;
pub(crate) const MORE: Sym = 2;
pub(crate) const OVERRIDE: Sym = 3;
pub(crate) const FLAG: Sym = 4;
pub(crate) const LIST: Sym = 5;
pub(crate) const MAX: Sym = 6;
pub(crate) const CHANCE: Sym = 7;

pub(crate) type Sym = u32;
pub(crate) type Load<T> = Result<T, &'static str>;
pub(crate) type Eval<T> = Result<T, Fail>;
type TextOf<'t> = &'t dyn Fn(Sym) -> &'t [u8];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fail {
    /// Upstream raises a Lua error here.
    Lua(&'static str),
    /// getSourceType's descriptive error for this row.
    Source(u32),
    /// Upstream has a result that this port declines to compute.
    Unsupported(&'static str),
}

const ARITH_NIL: Fail = Fail::Lua("attempt to perform arithmetic on a nil value");
const ARITH_BOOL: Fail = Fail::Lua("attempt to perform arithmetic on a boolean value");
pub(crate) const INDEX_NIL: Fail = Fail::Lua("attempt to index a nil value");
const INDEX_FALSE: Fail = Fail::Lua("attempt to index a boolean value");
const INDEX_CFG: Fail = Fail::Lua("attempt to index local 'cfg'");
const CONCAT_NIL: Fail = Fail::Lua("attempt to concatenate a nil value");
const NO_METHOD: Fail = Fail::Lua("attempt to call a string method on a non-string value");
pub(crate) const ROW: &str = "modifier the packer cannot represent";
const VARIABLE: Fail = Fail::Unsupported("tag or query variable is not a string");

#[derive(Clone, Copy, Debug)]
pub(crate) enum Value {
    Nil,
    False,
    True,
    Num(f64),
    Str(Sym),
    /// A Lua object returned by identity.
    Ref(u32),
    /// A fresh deep copy of a payload with its number replaced.
    Scaled(u32, f64),
}

/// The same bits, so 0 is not -0. For comparing tags. `same` is Lua's ==.
impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        match (*self, *other) {
            (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
            (Value::Scaled(a, x), Value::Scaled(b, y)) => a == b && x.to_bits() == y.to_bits(),
            (a, b) => a.same(b),
        }
    }
}

impl Value {
    pub(crate) const ZERO: Value = Value::Num(0.0);

    pub(crate) fn truthy(self) -> bool {
        !matches!(self, Value::Nil | Value::False)
    }
    pub(crate) fn or(self, other: Value) -> Value {
        if self.truthy() { self } else { other }
    }
    fn state(self, out: &mut Vec<u64>) {
        out.extend(match self {
            Value::Nil => [0, 0, 0],
            Value::False => [1, 0, 0],
            Value::True => [2, 0, 0],
            Value::Num(x) => [3, x.to_bits(), 0],
            Value::Str(sym) => [4, sym.into(), 0],
            Value::Ref(id) => [5, id.into(), 0],
            Value::Scaled(id, x) => [6, id.into(), x.to_bits()],
        });
    }
    /// Lua `==`. Strings are interned, so equal text has an equal symbol.
    pub(crate) fn same(self, other: Value) -> bool {
        match (self, other) {
            (Value::Nil, Value::Nil)
            | (Value::False, Value::False)
            | (Value::True, Value::True) => true,
            (Value::Num(a), Value::Num(b)) => a == b,
            (Value::Str(a), Value::Str(b)) | (Value::Ref(a), Value::Ref(b)) => a == b,
            _ => false,
        }
    }
}

// math.min and math.max in LuaJIT choose operand two on ties and NaN.
pub(crate) fn min(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}
pub(crate) fn max(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

// ---------------------------------------------------------------------------
// Snapshot data

/// Totals for every index space. Each reference is checked against them once,
/// while loading.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Counts {
    pub(crate) strings: u32,
    refs: u32,
    pub(crate) rows: u32,
    stores: u32,
    actors: u32,
    items: u32,
    links: u32,
    conditions: u32,
    stats: u32,
    skill_types: u32,
    gem_tags: u32,
    base_flags: u32,
    searches: u32,
}

impl Counts {
    /// Whether a later message may carry these totals. Stores, actors, items
    /// and links are fixed by the snapshot.
    fn extends(&self, before: &Counts) -> bool {
        let fixed = |c: &Counts| (c.stores, c.actors, c.items, c.links);
        let growing = |c: &Counts| {
            [
                c.strings,
                c.refs,
                c.rows,
                c.conditions,
                c.stats,
                c.skill_types,
                c.gem_tags,
                c.base_flags,
                c.searches,
            ]
        };
        let mut pairs = growing(self).into_iter().zip(growing(before));
        fixed(self) == fixed(before) && pairs.all(|(after, before)| after >= before)
    }
}

#[derive(Debug)]
pub(crate) struct Text {
    pub(crate) bytes: Box<[u8]>,
    /// Result of Lua's string to number coercion.
    pub(crate) number: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct Source {
    pub(crate) full: Sym,
    /// Byte range of the Lua match `[^:]+`.
    prefix: Option<(u32, u32)>,
}

impl Source {
    pub(crate) fn new(full: Sym, bytes: &[u8]) -> Source {
        let start = bytes.iter().position(|&c| c != b':');
        let prefix = start.map(|start| {
            let rest = &bytes[start..];
            let len = rest.iter().position(|&c| c == b':');
            let len = len.unwrap_or(rest.len());
            (start as u32, (start + len) as u32)
        });
        Source { full, prefix }
    }
    /// `source:match("[^:]+")` in the text of `full`
    pub(crate) fn prefix<'a>(&self, bytes: &'a [u8]) -> Option<&'a [u8]> {
        self.prefix
            .map(|(from, to)| &bytes[from as usize..to as usize])
    }
}

/// The packer cannot represent this modifier.
pub(crate) const ROW_UNSUPPORTED: u32 = 1;
const ROW_NO_FLAGS: u32 = 2;
const ROW_NO_KEYWORDS: u32 = 4;
/// `#mod` reaches past the first nil tag.
pub(crate) const ROW_TAG_HOLE: u32 = 8;
/// The mask is `false`: reading it raises, and it equals neither nil nor 0.
const ROW_FALSE_FLAGS: u32 = 16;
const ROW_FALSE_KEYWORDS: u32 = 32;
/// States that the masks themselves do not show
const ROW_MASK_BITS: u32 = ROW_NO_FLAGS | ROW_NO_KEYWORDS | ROW_FALSE_FLAGS | ROW_FALSE_KEYWORDS;

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) name: Sym,
    pub(crate) kind: Sym,
    pub(crate) bits: u32,
    pub(crate) value: Value,
    /// The number a scaling tag replaces inside a table value
    pub(crate) inner: Value,
    pub(crate) flags: i64,
    pub(crate) keywords: i64,
    pub(crate) source: Option<Source>,
    pub(crate) precision: Option<u32>,
    /// Shared by rows that the calculation copies, like the tags in `unpack(mod)`
    pub(crate) tags: Arc<[Tag]>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum OneOrMany<T> {
    One(T),
    Many(Box<[T]>),
}

impl<T> OneOrMany<T> {
    pub(crate) fn all(&self) -> &[T] {
        match self {
            OneOrMany::One(one) => std::slice::from_ref(one),
            OneOrMany::Many(many) => many,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum KeyKind {
    Nil,
    Text,
    Other,
}

/// The mask of a ModFlagOr or KeywordFlagAnd tag.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Mask {
    Nil,
    False,
    Bits(i64),
}

/// A condition or multiplier variable with its derived modifier name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Var {
    pub(crate) kind: KeyKind,
    pub(crate) sym: Sym,
    /// "Condition:var" or "Multiplier:var"
    pub(crate) name: Sym,
    /// "Added" + var, read from all-one-hand weapons
    pub(crate) added: Sym,
    /// Position in the cfg condition tables, NONE for the query's own variable
    pub(crate) probe: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Special {
    No,
    ManaReserved,
    LifeReserved,
    ManaUnreserved,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stat {
    pub(crate) kind: KeyKind,
    pub(crate) field: Field,
    special: Special,
    /// Position in cfg.skillStats, NONE for the query's own stat
    pub(crate) probe: u32,
}

impl Stat {
    pub(crate) fn of(field: Field) -> Stat {
        Stat {
            kind: KeyKind::Text,
            field,
            special: if field == field::RESERVED_PERCENT[Resource::Mana] {
                Special::ManaReserved
            } else if field == field::RESERVED_PERCENT[Resource::Life] {
                Special::LifeReserved
            } else if field == field::UNRESERVED[Resource::Mana] {
                Special::ManaUnreserved
            } else {
                Special::No
            },
            probe: NONE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ActorRef {
    sym: Sym,
    /// NONE if the packer did not resolve this link.
    link: u32,
}

const PLAYER: usize = 0;
const ENEMY: usize = 1;
const PARENT: usize = 2;

const NEG: u32 = 1;
const UPPER: u32 = 2;
const EQUALS: u32 = 4;
const INVERT: u32 = 8;
pub(crate) const LIMIT_TOTAL: u32 = 16;
const LIMIT_NEG_TOTAL: u32 = 32;
const FLOOR: u32 = 64;
const PARTIAL: u32 = 128;
const SUMMON: u32 = 256;
const TRANSFIGURED: u32 = 512;
const ALL_SLOTS: u32 = 1024;
const BOTH_SLOTS: u32 = 2048;
const EXCLUDE_SELF: u32 = 4096;
const GLOBAL: u32 = 8192;
const SLOT_TYPE: u32 = 16384;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tag {
    pub(crate) bits: u32,
    /// globalLimit and globalLimitKey, only when both are truthy
    global: Option<(Value, Value)>,
    pub(crate) body: Body,
}

impl Tag {
    pub(crate) fn distance_ramp(ramp: &[(f64, f64)]) -> Tag {
        let points = ramp.iter().map(|&(x, y)| (Value::Num(x), Value::Num(y)));
        Tag {
            bits: 0,
            global: None,
            body: Body::DistanceRamp(points.collect()),
        }
    }
    /// The copy that calcLib.getConvertedModTags makes.
    pub(crate) fn converted(&self, multiplier: f64, minion_mods: bool) -> Eval<Tag> {
        let mut copy = self.clone();
        if minion_mods
            && let Body::ActorCondition(Some(link), vars) = &self.body
            && link.link == PARENT as u32
        {
            // The new tag has only type and var.
            let OneOrMany::One(var) = vars else {
                return Err(Fail::Unsupported("converted tag has a list of variables"));
            };
            copy.bits = 0;
            copy.global = None;
            copy.body = Body::Condition(OneOrMany::One(*var));
        } else if self.bits & LIMIT_TOTAL != 0 {
            // Lua multiplies `limit` of any tag and raises without one.
            let (Body::Multiplier(t) | Body::PerStat(t) | Body::PercentStat(t)) = &mut copy.body
            else {
                return Err(Fail::Unsupported("converted tag has an unread limitTotal"));
            };
            t.limit = match t.limit {
                Value::Num(limit) => Value::Num(limit * multiplier),
                Value::Nil => return Err(ARITH_NIL),
                _ => return Err(Fail::Unsupported("converted limit is not a number")),
            };
        }
        Ok(copy)
    }
    /// A copy whose Multiplier has another limit
    pub(crate) fn limited(&self, limit: f64) -> Tag {
        let mut copy = self.clone();
        if let Body::Multiplier(t) = &mut copy.body {
            t.limit = limit.into();
        }
        copy
    }
    /// For comparing tags: the Lua table that a tag came from says nothing about it.
    pub(crate) fn without_live(&self) -> Tag {
        let mut copy = self.clone();
        if let Body::Multiplier(t) | Body::PerStat(t) | Body::PercentStat(t) = &mut copy.body {
            t.live = 0;
        }
        copy
    }
    /// Shows the variables and stats that a packed cfg answers by position.
    pub(crate) fn probes(&self, mut var: impl FnMut(&Var), mut stat: impl FnMut(&Stat)) {
        match &self.body {
            Body::Condition(vars) | Body::ActorCondition(_, vars) => {
                vars.all().iter().for_each(&mut var);
            }
            Body::Multiplier(t) | Body::PerStat(t) | Body::PercentStat(t) => {
                t.stats.all().iter().for_each(&mut stat);
            }
            Body::StatThreshold(t) => {
                t.stats.all().iter().for_each(&mut stat);
                stat(&t.threshold_stat);
            }
            _ => {}
        }
    }
}

/// Fields of Multiplier, PerStat and PercentStat.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scale {
    actor: Option<ActorRef>,
    limit_actor: Option<ActorRef>,
    vars: OneOrMany<Var>,
    pub(crate) stats: OneOrMany<Stat>,
    /// `div`, or `percent` for PercentStat
    factor: Value,
    factor_var: Var,
    pub(crate) limit: Value,
    limit_var: Var,
    base: Value,
    /// Live Lua tag that receives the evaluated divVar
    live: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Threshold {
    actor: Option<ActorRef>,
    threshold_actor: Option<ActorRef>,
    vars: OneOrMany<Var>,
    threshold: Value,
    threshold_var: Var,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StatThreshold {
    pub(crate) stats: OneOrMany<Stat>,
    threshold: Value,
    pub(crate) threshold_stat: Stat,
    percent: Value,
    percent_var: Var,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ItemTag {
    /// The title-cased slot, then with " 1", with " 2" and with a trailing
    /// 1 or 2 exchanged. Absent if itemSlot is not a string.
    slots: Option<[Sym; 4]>,
    search: Option<Sym>,
    /// Position in the results for cfg.item
    probe: u32,
    rarity: Value,
    corrupted: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Sockets {
    Absent,
    All,
    List(Box<[Value]>),
    Number(Value),
    Other,
}

// Tag names gemIsType reads, in wire order. The keyword itself comes last.
const GEM_FIRE: usize = 0;
const GEM_COLD: usize = 1;
const GEM_LIGHTNING: usize = 2;
const GEM_AREA: usize = 3;
const GEM_TRAP: usize = 4;
const GEM_MINE: usize = 5;
const GEM_ACTIVE: usize = 6;
const GEM_SUPPORT: usize = 7;
const GEM_VAAL: usize = 8;
const GEM_KEYWORD: usize = 9;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Keyword {
    text: Sym,
    probes: [u32; 10],
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SocketTag {
    slot_name: Value,
    keyword: Option<Keyword>,
    color: Value,
    sockets: Sockets,
}

/// `modLib.hasTag(mod, { type = "Condition", var = var, neg = true })` for one tag
pub(crate) fn tag_is_condition(tag: &Tag, var: Sym) -> bool {
    let own = matches!(&tag.body, Body::Condition(OneOrMany::One(own)) if own.sym == var);
    own && tag.bits & NEG != 0
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Body {
    /// Ignored by EvalMod, but still makes the modifier tagged
    Inert,
    Unsupported,
    Multiplier(Box<Scale>),
    MultiplierThreshold(Box<Threshold>),
    PerStat(Box<Scale>),
    PercentStat(Box<Scale>),
    StatThreshold(Box<StatThreshold>),
    DistanceRamp(Box<[(Value, Value)]>),
    Limit(Value, Var),
    Condition(OneOrMany<Var>),
    ActorCondition(Option<ActorRef>, OneOrMany<Var>),
    ItemCondition(Box<ItemTag>),
    SocketedIn(Box<SocketTag>),
    /// Lower-case names with their resolved game ids
    SkillName(OneOrMany<(Value, Value)>),
    SkillId(Value),
    SkillPart(OneOrMany<Value>),
    /// Positions in cfg.skillTypes, NONE for nil
    SkillType(OneOrMany<u32>),
    GemTag(OneOrMany<u32>),
    BaseFlag(u32),
    SlotName(OneOrMany<Value>),
    ModFlagOr(Mask),
    KeywordFlagAnd(Mask),
    MonsterTag(OneOrMany<Value>),
}

/// Sorted by symbol.
#[derive(Clone, Default, Debug)]
pub(crate) struct Map(Vec<(Sym, Value)>);

impl Map {
    pub(crate) fn get(&self, key: Sym) -> Value {
        match self.0.binary_search_by_key(&key, |entry| entry.0) {
            Ok(i) => self.0[i].1,
            Err(_) => Value::Nil,
        }
    }
    pub(crate) fn set(&mut self, key: Sym, value: Value) {
        match self.0.binary_search_by_key(&key, |entry| entry.0) {
            Ok(i) => self.0[i].1 = value,
            Err(i) => self.0.insert(i, (key, value)),
        }
    }
    pub(crate) fn entries(&self) -> &[(Sym, Value)] {
        &self.0
    }
}

#[derive(Default)]
struct Bucket {
    name: Sym,
    rows: Vec<u32>,
}

fn kind_bit(kind: Sym) -> u32 {
    1 << kind.min(8)
}

/// Where the rows of one name are and which types they have. One word answers
/// most queries, because nine of ten find no row or no row of their type.
/// Bits 0 to 14 are a bucket index, bit 15 selects the candidate's buckets and
/// the bits from 16 on hold a kind_bit per type. No type means no rows.
#[derive(Clone, Copy, Default)]
struct Entry(u32);

impl Entry {
    const CHANGED: u32 = 1 << 15;
    fn new(at: usize, changed: bool, kinds: u32) -> Entry {
        Entry(at as u32 | if changed { Entry::CHANGED } else { 0 } | kinds << 16)
    }
    fn kinds(self) -> u32 {
        self.0 >> 16
    }
    fn changed(self) -> Option<usize> {
        (self.0 & Entry::CHANGED != 0).then_some((self.0 & (Entry::CHANGED - 1)) as usize)
    }
    fn base(self) -> usize {
        (self.0 & (Entry::CHANGED - 1)) as usize
    }
}

pub(crate) struct Store {
    list: bool,
    pub(crate) parent: Option<u32>,
    pub(crate) actor: Option<u32>,
    conditions: Option<Map>,
    multipliers: Option<Map>,
    /// Per base symbol
    entries: Box<[Entry]>,
    buckets: Box<[Bucket]>,
    /// Insertion order across names, ModList only
    flat: Box<[u32]>,
}

#[derive(Clone, Debug)]
pub(crate) struct Skill {
    mana: SkillState,
    buff_name: Value,
    /// Absent if reading skillData raises
    mana_reserved: Option<Value>,
    life: SkillState,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum SkillState {
    No,
    Candidate,
    /// A field on the way is missing, so reading it raises
    Error,
}

pub(crate) enum Items {
    NotPacked,
    Nil,
    Slots(Box<[(Sym, u32)]>),
}

pub(crate) struct Actor {
    pub(crate) store: Option<u32>,
    links: Box<[Option<u32>]>,
    /// As packed. Queries read the overlay's live copy.
    output: Option<Frame>,
    /// "Added" conditions of the weapon that counts as all one-handed types
    all_one_hand: Option<Map>,
    items: Items,
    monster_tags: Option<Box<[Value]>>,
    pub(crate) skills: Option<Box<[Skill]>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Item {
    name: Value,
    kind: Value,
    rarity: Value,
    corrupted: Value,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Search {
    No,
    Yes,
    Error,
}

#[derive(Default)]
pub(crate) struct Arena {
    pub(crate) strings: Vec<Text>,
    pub(crate) rows: Vec<Row>,
}

pub(crate) struct Snapshot {
    pub(crate) counts: Counts,
    pub(crate) arena: Arena,
    pub(crate) stores: Vec<Store>,
    pub(crate) actors: Vec<Actor>,
    items: Vec<Item>,
    /// (searchCond, item, slot)
    searches: HashMap<(Sym, u32, Sym), Search>,
    /// The cfgs that the pack listed, for the typed calls
    cfgs: Cfgs,
    match_all: i64,
}

/// A condition or multiplier table, copied on first write.
#[derive(Default)]
struct Written {
    map: Map,
    used: bool,
}

impl Written {
    fn get<'a>(&'a self, base: &'a Option<Map>) -> Eval<&'a Map> {
        if self.used {
            return Ok(&self.map);
        }
        base.as_ref().ok_or(INDEX_NIL)
    }
    fn set(&mut self, base: &Option<Map>, key: Sym, value: Value) -> Eval<()> {
        if !self.used {
            self.map.0.clone_from(&base.as_ref().ok_or(INDEX_NIL)?.0);
            self.used = true;
        }
        self.map.set(key, value);
        Ok(())
    }
}

/// The live state of one store. A bucket is copied on first write.
#[derive(Default)]
struct Delta {
    entries: Vec<Entry>,
    /// The first `used` hold the changed buckets. The others keep their memory.
    buckets: Vec<Bucket>,
    used: usize,
    flat: Option<Vec<u32>>,
    conditions: Written,
    multipliers: Written,
}

impl Delta {
    fn new(base: &Store) -> Delta {
        Delta {
            entries: base.entries.to_vec(),
            ..Delta::default()
        }
    }
    fn reset(&mut self, base: &Store) {
        self.entries.truncate(base.entries.len());
        for bucket in &self.buckets[..self.used] {
            if let Some(entry) = self.entries.get_mut(bucket.name as usize) {
                *entry = base.entries[bucket.name as usize];
            }
        }
        self.used = 0;
        self.flat = None;
        self.conditions.used = false;
        self.multipliers.used = false;
    }
}

/// The base with the changes of one candidate. Everything that the
/// calculation writes lives here, and reset() drops all of it.
#[derive(Default)]
pub(crate) struct Overlay {
    pub(crate) counts: Counts,
    pub(crate) arena: Arena,
    stores: Vec<Delta>,
    dirty: Vec<u32>,
    /// Outputs of the actors, by actor, then those of the hands
    pub(crate) frames: Frames,
    pub(crate) cfgs: Cfgs,
    /// skillData.ManaReservedBase by actor and position in activeSkillList
    pub(crate) mana_reserved: Vec<(u32, u32, Value)>,
    /// The rows of the bucket that `set_rows` checks
    ids: Vec<u32>,
}

// ---------------------------------------------------------------------------
// Buffer reading

struct Reader<'a> {
    data: &'a [u8],
    counts: Counts,
}

impl<'a> Reader<'a> {
    fn open(data: &'a [u8], magic: u32) -> Load<Reader<'a>> {
        let mut r = Reader {
            data,
            counts: Counts::default(),
        };
        if r.u32()? != magic {
            return Err("buffer has the wrong magic");
        }
        if r.u32()? != VERSION {
            return Err("buffer has an unsupported version");
        }
        if r.u32()? as usize != data.len() {
            return Err("buffer length does not match its header");
        }
        Ok(r)
    }
    fn take(&mut self, len: usize) -> Load<&'a [u8]> {
        let (head, tail) = self.data.split_at_checked(len).ok_or("truncated buffer")?;
        self.data = tail;
        Ok(head)
    }
    fn u32(&mut self) -> Load<u32> {
        let (head, tail) = self.data.split_first_chunk().ok_or("truncated buffer")?;
        self.data = tail;
        Ok(u32::from_le_bytes(*head))
    }
    fn f64(&mut self) -> Load<f64> {
        let (head, tail) = self.data.split_first_chunk().ok_or("truncated buffer")?;
        self.data = tail;
        Ok(f64::from_le_bytes(*head))
    }
    fn flag(&mut self) -> Load<bool> {
        match self.u32()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid flag"),
        }
    }
    /// A mask stored as a double, exactly as Lua holds it.
    fn mask(&mut self) -> Load<i64> {
        let x = self.f64()?;
        if x.trunc() == x && x.abs() < 9_007_199_254_740_992.0 {
            Ok(x as i64)
        } else {
            Err("mask is not a 53-bit integer")
        }
    }
    fn tag_mask(&mut self) -> Load<Mask> {
        Ok(match self.u32()? {
            0 => Mask::Nil,
            1 => Mask::Bits(self.mask()?),
            2 => Mask::False,
            _ => return Err("unknown mask kind"),
        })
    }
    fn index(&mut self, limit: u32) -> Load<u32> {
        let i = self.u32()?;
        if i < limit {
            Ok(i)
        } else {
            Err("index out of range")
        }
    }
    fn maybe_index(&mut self, limit: u32) -> Load<Option<u32>> {
        let i = self.u32()?;
        if i == NONE {
            Ok(None)
        } else if i < limit {
            Ok(Some(i))
        } else {
            Err("index out of range")
        }
    }
    fn index_or_none(&mut self, limit: u32) -> Load<u32> {
        Ok(self.maybe_index(limit)?.unwrap_or(NONE))
    }
    fn sym(&mut self) -> Load<Sym> {
        self.index(self.counts.strings)
    }
    /// Every element takes at least one word, which bounds the allocation.
    fn list<T>(&mut self, n: u32, mut read: impl FnMut(&mut Self) -> Load<T>) -> Load<Vec<T>> {
        if n as usize > self.data.len() / 4 {
            return Err("truncated buffer");
        }
        let mut out = Vec::with_capacity(n as usize);
        for _ in 0..n {
            out.push(read(self)?);
        }
        Ok(out)
    }
    fn counted<T>(&mut self, read: impl FnMut(&mut Self) -> Load<T>) -> Load<Box<[T]>> {
        let n = self.u32()?;
        Ok(self.list(n, read)?.into())
    }
    fn maybe<T>(&mut self, read: impl FnOnce(&mut Self) -> Load<T>) -> Load<Option<T>> {
        Ok(if self.flag()? {
            Some(read(self)?)
        } else {
            None
        })
    }
    fn one_or_many<T>(&mut self, mut read: impl FnMut(&mut Self) -> Load<T>) -> Load<OneOrMany<T>> {
        let n = self.u32()?;
        Ok(if n == NONE {
            OneOrMany::One(read(self)?)
        } else {
            OneOrMany::Many(self.list(n, read)?.into())
        })
    }
    fn value(&mut self) -> Load<Value> {
        Ok(match self.u32()? {
            0 => Value::Nil,
            1 => Value::False,
            2 => Value::True,
            3 => Value::Num(self.f64()?),
            4 => Value::Str(self.sym()?),
            5 => Value::Ref(self.index(self.counts.refs)?),
            _ => return Err("unknown value kind"),
        })
    }
    fn map(&mut self) -> Load<Map> {
        let n = self.u32()?;
        let mut entries = self.list(n, |r| Ok((r.sym()?, r.value()?)))?;
        entries.sort_unstable_by_key(|entry| entry.0);
        if entries.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err("duplicate key");
        }
        Ok(Map(entries))
    }
    fn counts(&mut self) -> Load<Counts> {
        Ok(Counts {
            strings: self.u32()?,
            refs: self.u32()?,
            rows: self.u32()?,
            stores: self.u32()?,
            actors: self.u32()?,
            items: self.u32()?,
            links: self.u32()?,
            conditions: self.u32()?,
            stats: self.u32()?,
            skill_types: self.u32()?,
            gem_tags: self.u32()?,
            base_flags: self.u32()?,
            searches: self.u32()?,
        })
    }
    fn strings(&mut self, n: u32) -> Load<Vec<Text>> {
        self.list(n, |r| {
            let len = r.u32()? as usize;
            let number = r.maybe(Self::f64)?;
            let bytes = r.take(len)?.into();
            r.take(len.wrapping_neg() % 4)?;
            Ok(Text { bytes, number })
        })
    }
    /// Strings and rows beyond `before`. `known` reads older strings.
    fn arena(&mut self, before: &Counts, known: TextOf) -> Load<Arena> {
        let after = self.counts;
        let added = |a: u32, b: u32| a.checked_sub(b).ok_or("counts shrink");
        let strings = self.strings(added(after.strings, before.strings)?)?;
        let text = |sym: Sym| match sym.checked_sub(before.strings) {
            Some(i) => &*strings[i as usize].bytes,
            None => known(sym),
        };
        let rows = self.list(added(after.rows, before.rows)?, |r| r.row(&text))?;
        Ok(Arena { strings, rows })
    }
    fn row(&mut self, text: TextOf) -> Load<Row> {
        Ok(Row {
            name: self.sym()?,
            kind: self.sym()?,
            bits: self.u32()?,
            value: self.value()?,
            inner: self.value()?,
            flags: self.mask()?,
            keywords: self.mask()?,
            source: self
                .maybe_index(self.counts.strings)?
                .map(|full| Source::new(full, text(full))),
            // 10^p is exact in a double up to 22.
            precision: self.maybe_index(23)?,
            tags: self.tags(text)?,
        })
    }
    fn tags(&mut self, text: TextOf) -> Load<Arc<[Tag]>> {
        Ok(match self.u32()? {
            0 => Arc::default(),
            n => self.list(n, |r| r.tag(text))?.into(),
        })
    }
    fn key_kind(&mut self) -> Load<KeyKind> {
        Ok(match self.u32()? {
            0 => KeyKind::Nil,
            1 => KeyKind::Text,
            2 => KeyKind::Other,
            _ => return Err("unknown key kind"),
        })
    }
    fn var(&mut self) -> Load<Var> {
        let kind = self.key_kind()?;
        if kind != KeyKind::Text {
            return Ok(Var {
                kind,
                sym: NONE,
                name: NONE,
                added: NONE,
                probe: NONE,
            });
        }
        Ok(Var {
            kind,
            sym: self.sym()?,
            name: self.sym()?,
            added: self.index_or_none(self.counts.strings)?,
            probe: self.index_or_none(self.counts.conditions)?,
        })
    }
    /// Variable of a condition tag, which also reads the cfg condition tables.
    fn condition_var(&mut self) -> Load<Var> {
        let var = self.var()?;
        if var.kind == KeyKind::Text && (var.probe == NONE || var.added == NONE) {
            return Err("condition variable without a probe");
        }
        Ok(var)
    }
    fn stat(&mut self, text: TextOf) -> Load<Stat> {
        let kind = self.key_kind()?;
        if kind != KeyKind::Text {
            return Ok(Stat {
                kind,
                field: Field::NIL,
                special: Special::No,
                probe: NONE,
            });
        }
        let sym = self.sym()?;
        let probe = self.index_or_none(self.counts.stats)?;
        Ok(Stat {
            probe,
            ..Stat::of(Field::find(sym, text(sym)))
        })
    }
    fn tag_stat(&mut self, text: TextOf) -> Load<Stat> {
        let stat = self.stat(text)?;
        if stat.kind == KeyKind::Text && stat.probe == NONE {
            return Err("stat without a probe");
        }
        Ok(stat)
    }
    fn actor_ref(&mut self) -> Load<Option<ActorRef>> {
        self.maybe(|r| {
            Ok(ActorRef {
                sym: r.sym()?,
                link: r.index_or_none(r.counts.links)?,
            })
        })
    }
    fn scale(&mut self, text: TextOf) -> Load<Box<Scale>> {
        Ok(Box::new(Scale {
            actor: self.actor_ref()?,
            limit_actor: self.actor_ref()?,
            vars: self.one_or_many(Self::var)?,
            stats: self.one_or_many(|r| r.tag_stat(text))?,
            factor: self.value()?,
            factor_var: self.var()?,
            limit: self.value()?,
            limit_var: self.var()?,
            base: self.value()?,
            live: self.u32()?,
        }))
    }
    fn tag(&mut self, text: TextOf) -> Load<Tag> {
        let code = self.u32()?;
        let bits = self.u32()?;
        let global = if bits & GLOBAL != 0 {
            Some((self.value()?, self.value()?))
        } else {
            None
        };
        let body = match code {
            0 => Body::Inert,
            1 => Body::Multiplier(self.scale(text)?),
            2 => Body::MultiplierThreshold(Box::new(Threshold {
                actor: self.actor_ref()?,
                threshold_actor: self.actor_ref()?,
                vars: self.one_or_many(Self::var)?,
                threshold: self.value()?,
                threshold_var: self.var()?,
            })),
            3 => Body::PerStat(self.scale(text)?),
            4 => Body::PercentStat(self.scale(text)?),
            5 => Body::StatThreshold(Box::new(StatThreshold {
                stats: self.one_or_many(|r| r.tag_stat(text))?,
                threshold: self.value()?,
                threshold_stat: self.tag_stat(text)?,
                percent: self.value()?,
                percent_var: self.var()?,
            })),
            6 => Body::DistanceRamp(self.counted(|r| Ok((r.value()?, r.value()?)))?),
            7 => Body::Limit(self.value()?, self.var()?),
            8 => Body::Condition(self.one_or_many(Self::condition_var)?),
            9 => Body::ActorCondition(self.actor_ref()?, self.one_or_many(Self::condition_var)?),
            10 => Body::ItemCondition(Box::new(ItemTag {
                slots: self.maybe(|r| Ok([r.sym()?, r.sym()?, r.sym()?, r.sym()?]))?,
                search: self.maybe_index(self.counts.strings)?,
                probe: self.index_or_none(self.counts.searches)?,
                rarity: self.value()?,
                corrupted: self.value()?,
            })),
            11 => Body::SocketedIn(Box::new(SocketTag {
                slot_name: self.value()?,
                keyword: self.maybe(|r| {
                    let text = r.sym()?;
                    let mut probes = [0; 10];
                    for probe in &mut probes {
                        *probe = r.index(r.counts.gem_tags)?;
                    }
                    Ok(Keyword { text, probes })
                })?,
                color: self.value()?,
                sockets: match self.u32()? {
                    0 => Sockets::Absent,
                    1 => Sockets::All,
                    2 => Sockets::List(self.counted(Self::value)?),
                    3 => Sockets::Number(Value::Num(self.f64()?)),
                    4 => Sockets::Other,
                    _ => return Err("unknown socket selector"),
                },
            })),
            12 => Body::SkillName(self.one_or_many(|r| Ok((r.value()?, r.value()?)))?),
            13 => Body::SkillId(self.value()?),
            14 => Body::SkillPart(self.one_or_many(Self::value)?),
            15 => Body::SkillType(self.one_or_many(|r| r.index_or_none(r.counts.skill_types))?),
            16 => Body::GemTag(self.one_or_many(|r| r.index_or_none(r.counts.gem_tags))?),
            17 => Body::BaseFlag(self.index_or_none(self.counts.base_flags)?),
            18 => Body::SlotName(self.one_or_many(Self::value)?),
            19 => Body::ModFlagOr(self.tag_mask()?),
            20 => Body::KeywordFlagAnd(self.tag_mask()?),
            21 => Body::MonsterTag(self.one_or_many(Self::value)?),
            22 => Body::Unsupported,
            _ => return Err("unknown tag type"),
        };
        Ok(Tag { bits, global, body })
    }
    fn store(&mut self, rows: &[Row]) -> Load<Store> {
        let list = self.flag()?;
        let parent = self.maybe_index(self.counts.stores)?;
        let actor = self.maybe_index(self.counts.actors)?;
        let conditions = self.maybe(Self::map)?;
        let multipliers = self.maybe(Self::map)?;
        let mut flat = Box::default();
        let buckets: Vec<Bucket> = if list {
            flat = self.counted(|r| r.index(r.counts.rows))?;
            let mut sorted = flat.to_vec();
            sorted.sort_by_key(|&id| rows[id as usize].name);
            let same = |&a: &u32, &b: &u32| rows[a as usize].name == rows[b as usize].name;
            let groups = sorted.chunk_by(same);
            let bucket = |ids: &[u32]| Bucket {
                name: rows[ids[0] as usize].name,
                rows: ids.to_vec(),
            };
            groups.map(bucket).collect()
        } else {
            let n = self.u32()?;
            self.list(n, |r| {
                let name = r.sym()?;
                let rows = r.counted(|r| r.index(r.counts.rows))?.into();
                Ok(Bucket { name, rows })
            })?
        };
        if buckets.len() >= Entry::CHANGED as usize {
            return Err("too many buckets");
        }
        let mut entries = vec![Entry::default(); self.counts.strings as usize];
        let mut seen = vec![false; entries.len()];
        for (at, b) in buckets.iter().enumerate() {
            if std::mem::replace(&mut seen[b.name as usize], true) {
                return Err("duplicate bucket");
            }
            let kind = |&id: &u32| kind_bit(rows[id as usize].kind);
            let kinds = b.rows.iter().map(kind).fold(0, |all, bit| all | bit);
            entries[b.name as usize] = Entry::new(at, false, kinds);
        }
        Ok(Store {
            list,
            parent,
            actor,
            conditions,
            multipliers,
            entries: entries.into(),
            buckets: buckets.into(),
            flat,
        })
    }
    fn skill_state(&mut self) -> Load<SkillState> {
        Ok(match self.u32()? {
            0 => SkillState::No,
            1 => SkillState::Candidate,
            2 => SkillState::Error,
            _ => return Err("unknown skill state"),
        })
    }
    fn actor(&mut self, strings: &[Text]) -> Load<Actor> {
        Ok(Actor {
            store: self.maybe_index(self.counts.stores)?,
            links: self
                .list(self.counts.links, |r| r.maybe_index(r.counts.actors))?
                .into(),
            output: self
                .maybe(Self::map)?
                .map(|map| Frame::new(map.entries(), strings)),
            all_one_hand: self.maybe(Self::map)?,
            items: match self.u32()? {
                0 => Items::NotPacked,
                1 => Items::Nil,
                2 => Items::Slots(self.counted(|r| Ok((r.sym()?, r.index(r.counts.items)?)))?),
                _ => return Err("unknown item list state"),
            },
            monster_tags: self.maybe(|r| r.counted(Self::value))?,
            skills: self.maybe(|r| {
                r.counted(|r| {
                    Ok(Skill {
                        mana: r.skill_state()?,
                        buff_name: r.value()?,
                        mana_reserved: r.maybe(Self::value)?,
                        life: r.skill_state()?,
                    })
                })
            })?,
        })
    }
    fn item(&mut self) -> Load<Item> {
        Ok(Item {
            name: self.value()?,
            kind: self.value()?,
            rarity: self.value()?,
            corrupted: self.value()?,
        })
    }
    fn search(&mut self) -> Load<Search> {
        Ok(match self.u32()? {
            0 => Search::No,
            1 => Search::Yes,
            2 => Search::Error,
            _ => return Err("unknown search result"),
        })
    }
    fn finish(&self) -> Load<()> {
        if self.data.is_empty() {
            Ok(())
        } else {
            Err("trailing bytes")
        }
    }
}

impl Snapshot {
    /// The tags of the only modifier in an overlay message for this snapshot. Its
    /// texts must be known, because constants may have taken the next symbols.
    pub(crate) fn packed_tags(&self, data: &[u8]) -> Load<Arc<[Tag]>> {
        let mut r = Reader::open(data, OVERLAY_MAGIC)?;
        let before = r.counts()?;
        r.counts = r.counts()?;
        if r.counts.strings != before.strings || before.strings > self.counts.strings {
            return Err("tag with a new text");
        }
        let known = |sym: Sym| &*self.arena.strings[sym as usize].bytes;
        let mut arena = r.arena(&before, &known)?;
        match arena.rows.pop() {
            Some(row) if arena.rows.is_empty() => Ok(row.tags),
            _ => Err("not one modifier"),
        }
    }
    pub(crate) fn load(data: &[u8]) -> Load<Snapshot> {
        let mut r = Reader::open(data, SNAPSHOT_MAGIC)?;
        r.counts = r.counts()?;
        let counts = r.counts;
        let match_all = r.mask()?;
        let arena = r.arena(&Counts::default(), &|_| &[])?;
        let fixed = FIXED.iter().enumerate();
        for (i, text) in fixed {
            if arena.strings.get(i).is_none_or(|s| *s.bytes != **text) {
                return Err("fixed symbols are missing");
            }
        }
        if counts.links as usize <= PARENT {
            return Err("actor links are missing");
        }
        let stores = r.list(counts.stores, |r| r.store(&arena.rows))?;
        for store in &stores {
            let mut next = store.parent;
            for _ in 0..MAX_PARENTS {
                next = next.and_then(|p| stores[p as usize].parent);
            }
            if next.is_some() {
                return Err("parent chain is cyclic or too long");
            }
        }
        let actors = r.list(counts.actors, |r| r.actor(&arena.strings))?;
        let items = r.list(counts.items, Reader::item)?;
        let n = r.u32()?;
        let searches = r.list(n, |r| {
            let key = (r.sym()?, r.index(r.counts.items)?, r.sym()?);
            Ok((key, r.search()?))
        })?;
        let mut cfgs = Cfgs::default();
        for _ in 0..r.u32()? {
            if r.u32()? != 1 {
                return Err("a base cfg is not a table");
            }
            let cfg = r.base_cfg(&mut cfgs)?;
            cfgs.add(cfg);
        }
        cfgs.keep();
        r.finish()?;
        Ok(Snapshot {
            counts,
            arena,
            stores,
            actors,
            items,
            searches: searches.into_iter().collect(),
            cfgs,
            match_all,
        })
    }
}

// ---------------------------------------------------------------------------
// Candidate overlay

/// Why an overlay message changed nothing.
#[derive(Debug)]
pub(crate) enum Refused {
    Malformed(&'static str),
    Unsupported(&'static str),
}

impl From<&'static str> for Refused {
    fn from(reason: &'static str) -> Refused {
        Refused::Malformed(reason)
    }
}

enum Write {
    Append(u32, u32),
    Replace(u32, u32),
    Condition(u32, Sym, Value),
    Multiplier(u32, Sym, Value),
}

/// The base with one candidate's changes.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub(crate) base: &'a Snapshot,
    pub(crate) over: &'a Overlay,
}

impl<'a> View<'a> {
    pub(crate) fn row(self, id: u32) -> &'a Row {
        match id.checked_sub(self.base.counts.rows) {
            Some(i) => &self.over.arena.rows[i as usize],
            None => &self.base.arena.rows[id as usize],
        }
    }
    /// Rows of a name whose bucket has one of the types in `kinds`.
    #[inline]
    fn rows_of(self, store: u32, name: Sym, kinds: u32) -> &'a [u32] {
        let live = &self.over.stores[store as usize];
        match live.entries.get(name as usize) {
            Some(entry) if entry.kinds() & kinds != 0 => match entry.changed() {
                Some(at) => &live.buckets[at].rows,
                None => &self.base.stores[store as usize].buckets[entry.base()].rows,
            },
            _ => &[],
        }
    }
    /// The rows of a ModList in order. None for a ModDB.
    pub(crate) fn flat(self, store: u32) -> Option<&'a [u32]> {
        let base = &self.base.stores[store as usize];
        let live = self.over.stores[store as usize].flat.as_deref();
        base.list.then(|| live.unwrap_or(&base.flat))
    }
    /// Whether a query of one type and name has no row to look at, in the store and its parents
    #[inline]
    pub(crate) fn lacks(self, store: u32, name: Sym, kind: Sym) -> bool {
        let mut at = Some(store);
        while let Some(store) = at {
            if !self.rows_of(store, name, kind_bit(kind)).is_empty() {
                return false;
            }
            at = self.base.stores[store as usize].parent;
        }
        true
    }
    /// Whether no INC and no MORE row of a name has tags
    pub(crate) fn untagged(self, store: u32, name: Sym) -> bool {
        let rows = self.rows_of(store, name, kind_bit(INC) | kind_bit(MORE));
        self.base.stores[store as usize].parent.is_none()
            && rows.iter().all(|&id| self.row(id).tags.is_empty())
    }
    pub(crate) fn rows(self, store: u32, name: Sym) -> &'a [u32] {
        self.rows_of(store, name, u32::MAX)
    }
    pub(crate) fn condition(self, store: u32, key: Sym) -> Eval<Value> {
        let base = &self.base.stores[store as usize].conditions;
        let map = self.over.stores[store as usize].conditions.get(base)?;
        Ok(map.get(key))
    }
    pub(crate) fn multiplier(self, store: u32, key: Sym) -> Eval<Value> {
        let base = &self.base.stores[store as usize].multipliers;
        let map = self.over.stores[store as usize].multipliers.get(base)?;
        Ok(map.get(key))
    }
    /// All conditions, then all multipliers
    pub(crate) fn tables(self, store: u32) -> Eval<[&'a Map; 2]> {
        let base = &self.base.stores[store as usize];
        let live = &self.over.stores[store as usize];
        Ok([
            live.conditions.get(&base.conditions)?,
            live.multipliers.get(&base.multipliers)?,
        ])
    }
    pub(crate) fn text(self, sym: Sym) -> &'a Text {
        match sym.checked_sub(self.base.counts.strings) {
            Some(i) => &self.over.arena.strings[i as usize],
            None => &self.base.arena.strings[sym as usize],
        }
    }
    /// Store and position of the first row equal to `new` by name, type, masks
    /// and source, here or in the nearest parent that has one.
    fn equal_row(self, store: u32, new: &Row) -> Option<(u32, usize)> {
        let source = |row: &Row| row.source.as_ref().map(|s| s.full);
        let mut at = Some(store);
        while let Some(store) = at {
            let rows = self.rows(store, new.name);
            let found = rows.iter().position(|&id| {
                let old = self.row(id);
                old.name == new.name
                    && old.kind == new.kind
                    && old.flags == new.flags
                    && old.keywords == new.keywords
                    && source(old) == source(new)
                    && (old.bits ^ new.bits) & ROW_MASK_BITS == 0
            });
            if let Some(i) = found {
                return Some((store, i));
            }
            at = self.base.stores[store as usize].parent;
        }
        None
    }
}

impl<'a> View<'a> {
    /// All conditions, then all multipliers. None without the table.
    pub(crate) fn found_tables(self, store: u32) -> [Option<&'a Map>; 2] {
        let base = &self.base.stores[store as usize];
        let live = &self.over.stores[store as usize];
        [
            live.conditions.get(&base.conditions).ok(),
            live.multipliers.get(&base.multipliers).ok(),
        ]
    }
}

impl Overlay {
    pub(crate) fn new(base: &Snapshot) -> Overlay {
        Overlay {
            counts: base.counts,
            stores: base.stores.iter().map(Delta::new).collect(),
            frames: Frames::new(base.actors.iter().map(|actor| actor.output.clone())),
            cfgs: base.cfgs.clone(),
            ..Overlay::default()
        }
    }
    pub(crate) fn reset(&mut self, base: &Snapshot) {
        for store in self.dirty.drain(..) {
            self.stores[store as usize].reset(&base.stores[store as usize]);
        }
        self.frames.reset();
        self.cfgs.reset();
        self.mana_reserved.clear();
        self.arena.strings.clear();
        self.arena.rows.clear();
        self.counts = base.counts;
    }
    /// Parses and checks everything before changing anything.
    fn apply(&mut self, base: &Snapshot, data: &[u8]) -> Result<(), Refused> {
        let mut r = Reader::open(data, OVERLAY_MAGIC)?;
        let before = self.counts;
        if r.counts()? != before {
            return Err(Refused::Malformed(
                "overlay buffer was packed for another state",
            ));
        }
        let after = r.counts()?;
        if !after.extends(&before) {
            return Err(Refused::Malformed("overlay buffer changes a fixed table"));
        }
        r.counts = after;
        let arena = r.arena(&before, &|sym| match sym.checked_sub(base.counts.strings) {
            Some(i) => &self.arena.strings[i as usize].bytes,
            None => &base.arena.strings[sym as usize].bytes,
        })?;
        let writes = r.counted(|r| {
            let code = r.u32()?;
            let store = r.index(after.stores)?;
            let has = &base.stores[store as usize];
            Ok(match code {
                0 => Write::Append(store, r.index(after.rows)?),
                1 => Write::Replace(store, r.index(after.rows)?),
                2 if has.conditions.is_some() => Write::Condition(store, r.sym()?, r.value()?),
                3 if has.multipliers.is_some() => Write::Multiplier(store, r.sym()?, r.value()?),
                2 | 3 => return Err("store has no table to write"),
                _ => return Err("unknown overlay write"),
            })
        })?;
        r.finish()?;
        for write in &writes {
            self.check(base, write, &arena.rows)?;
        }
        self.counts = after;
        self.arena.strings.extend(arena.strings);
        self.arena.rows.extend(arena.rows);
        for write in writes {
            match write {
                Write::Append(store, row) => self.append(base, store, row),
                Write::Replace(store, row) => self.replace(base, store, row),
                // Both tables exist, or the message was refused above.
                Write::Condition(store, key, value) => {
                    let _ = self.set_condition(base, store, key, value);
                }
                Write::Multiplier(store, key, value) => {
                    let _ = self.set_multiplier(base, store, key, value);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn set_condition(
        &mut self,
        base: &Snapshot,
        store: u32,
        key: Sym,
        value: Value,
    ) -> Eval<()> {
        let table = &base.stores[store as usize].conditions;
        self.delta(store).conditions.set(table, key, value)
    }
    pub(crate) fn set_multiplier(
        &mut self,
        base: &Snapshot,
        store: u32,
        key: Sym,
        value: Value,
    ) -> Eval<()> {
        let table = &base.stores[store as usize].multipliers;
        self.delta(store).multipliers.set(table, key, value)
    }
    /// Sets skillData.ManaReservedBase, which ManaReservedPercent reads. The
    /// last write counts.
    pub(crate) fn set_mana_reserved(
        &mut self,
        base: &Snapshot,
        actor: u32,
        skill: u32,
        value: Value,
    ) -> Eval<()> {
        let skills = base.actors[actor as usize].skills.as_ref();
        let known = skills.and_then(|skills| skills.get(skill as usize));
        // The packer leaves skillData out for skills that GetStat passes over.
        if known.is_none_or(|s| s.mana == SkillState::Candidate && s.mana_reserved.is_none()) {
            return Err(INDEX_NIL);
        }
        self.mana_reserved.push((actor, skill, value));
        Ok(())
    }
    /// activeSkillList of an actor as GetStat sees it now
    pub(crate) fn skills(&self, base: &Snapshot, actor: usize) -> Option<Vec<Skill>> {
        let mut skills = base.actors[actor].skills.as_ref()?.to_vec();
        for &(of, skill, value) in &self.mana_reserved {
            if of as usize == actor {
                skills[skill as usize].mana_reserved = Some(value);
            }
        }
        Some(skills)
    }
    /// Replaces all rows of a name in a ModDB by packed rows, each with another
    /// value if one is given. The boundary moves a candidate's modifiers so.
    pub(crate) fn set_rows(
        &mut self,
        base: &Snapshot,
        store: u32,
        name: Sym,
        rows: &[(u32, Option<f64>)],
    ) -> Result<(), Refused> {
        if base.stores[store as usize].list {
            return Err(Refused::Malformed("a ModList has no buckets"));
        }
        self.ids.clear();
        for &(id, value) in rows {
            let row = base.arena.rows.get(id as usize);
            let row = row.filter(|row| row.name == name);
            let row = row.ok_or(Refused::Malformed("row of another name"))?;
            let id = match value {
                None => id,
                Some(value) => {
                    let value = Value::Num(value);
                    self.arena.rows.push(Row {
                        value,
                        ..row.clone()
                    });
                    self.counts.rows += 1;
                    self.counts.rows - 1
                }
            };
            self.ids.push(id);
        }
        let ids = std::mem::take(&mut self.ids);
        self.edit(base, store, name, None, |rows| {
            rows.clear();
            rows.extend_from_slice(&ids);
        });
        self.ids = ids;
        Ok(())
    }
    /// The stores that the candidate changed
    pub(crate) fn changed_stores(&self) -> &[u32] {
        &self.dirty
    }
    /// AddMod or ReplaceMod with a row that the calculation made.
    pub(crate) fn write_row(
        &mut self,
        base: &Snapshot,
        store: u32,
        row: Row,
        replaces: bool,
    ) -> Result<u32, Refused> {
        let id = self.counts.rows;
        let write = if replaces {
            Write::Replace(store, id)
        } else {
            Write::Append(store, id)
        };
        let rows = std::slice::from_ref(&row);
        self.check(base, &write, rows)?;
        self.arena.rows.push(row);
        self.counts.rows += 1;
        if replaces {
            self.replace(base, store, id);
        } else {
            self.append(base, store, id);
        }
        Ok(id)
    }
    /// Declines a write whose result would depend on fields that the packer
    /// could not represent. `new` holds the rows of this message.
    fn check(&self, base: &Snapshot, write: &Write, new: &[Row]) -> Result<(), Refused> {
        let view = View { base, over: self };
        let (id, mut at) = match *write {
            Write::Append(_, id) => (id, None),
            Write::Replace(store, id) => (id, Some(store)),
            Write::Condition(..) | Write::Multiplier(..) => return Ok(()),
        };
        let row = match id.checked_sub(self.counts.rows) {
            Some(i) => &new[i as usize],
            None => view.row(id),
        };
        let unsupported = |row: &Row| row.bits & ROW_UNSUPPORTED != 0;
        if unsupported(row) {
            return Err(Refused::Unsupported(ROW));
        }
        while let Some(store) = at {
            let rows = view.rows(store, row.name);
            if rows.iter().any(|&id| unsupported(view.row(id))) {
                let reason = "ReplaceMod would compare a modifier the packer cannot represent";
                return Err(Refused::Unsupported(reason));
            }
            at = base.stores[store as usize].parent;
        }
        Ok(())
    }
    /// Everything that a query can read, as numbers. Two states of one snapshot
    /// with the same numbers give the same answers. The rows and strings of the
    /// base cannot change, so only the candidate's are printed in full.
    pub(crate) fn state(&self, base: &Snapshot) -> Vec<u64> {
        let view = View { base, over: self };
        let mut out = vec![self.counts.strings.into(), self.counts.rows.into()];
        // The derived Debug shows every field, also ones that are added later.
        let Arena { strings, rows } = &self.arena;
        let cfgs = self.cfgs.contents();
        let text = format!("{:?}", (strings, rows, cfgs, &self.mana_reserved));
        out.extend([self.dirty.len() as u64, text.len() as u64]);
        out.extend(text.bytes().map(u64::from));
        for (store, live) in (0..).zip(&self.stores) {
            for name in 0..self.counts.strings {
                let entry = live.entries.get(name as usize);
                let kinds = entry.map_or(0, |entry| entry.kinds());
                let rows = view.rows(store, name);
                if kinds == 0 && rows.is_empty() {
                    continue;
                }
                out.extend([name.into(), kinds.into(), rows.len() as u64]);
                for &id in rows {
                    let row = view.row(id);
                    out.extend([id.into(), row.kind.into(), row.tags.len() as u64]);
                    row.value.state(&mut out);
                }
            }
            let origin = &base.stores[store as usize];
            let tables = [
                live.conditions.get(&origin.conditions),
                live.multipliers.get(&origin.multipliers),
            ];
            for table in tables {
                let entries = table.map_or(&[][..], |map| map.entries());
                out.push(entries.len() as u64);
                for &(key, value) in entries {
                    out.push(key.into());
                    value.state(&mut out);
                }
            }
            let flat = live.flat.as_deref().unwrap_or(&origin.flat);
            out.push(flat.len() as u64);
            out.extend(flat.iter().map(|&id| u64::from(id)));
        }
        for frame in self.frames.used() {
            out.push(frame.is_some().into());
            for (field, value) in frame.iter().flat_map(Frame::entries) {
                out.push(field as u64);
                value.state(&mut out);
            }
        }
        out
    }
    fn delta(&mut self, store: u32) -> &mut Delta {
        if !self.dirty.contains(&store) {
            self.dirty.push(store);
        }
        &mut self.stores[store as usize]
    }
    /// Changes the rows of a name, which are copied on first write. `added` is
    /// the type bit of a new row. Without it all types are collected again.
    fn edit(
        &mut self,
        base: &Snapshot,
        store: u32,
        name: Sym,
        added: Option<u32>,
        change: impl FnOnce(&mut Vec<u32>),
    ) {
        let delta = self.delta(store);
        let index = name as usize;
        if index >= delta.entries.len() {
            delta.entries.resize(index + 1, Entry::default());
        }
        let entry = delta.entries[index];
        let at = entry.changed().unwrap_or_else(|| {
            let at = delta.used;
            assert!(at < Entry::CHANGED as usize, "too many changed buckets");
            if at == delta.buckets.len() {
                delta.buckets.push(Bucket::default());
            }
            let bucket = &mut delta.buckets[at];
            bucket.name = name;
            bucket.rows.clear();
            if entry.kinds() != 0 {
                let origin = &base.stores[store as usize].buckets[entry.base()];
                bucket.rows.extend_from_slice(&origin.rows);
            }
            delta.used += 1;
            at
        });
        change(&mut delta.buckets[at].rows);
        let kinds = match added {
            Some(bit) => entry.kinds() | bit,
            None => {
                let view = View { base, over: self };
                let rows = self.stores[store as usize].buckets[at].rows.iter();
                rows.fold(0, |all, &id| all | kind_bit(view.row(id).kind))
            }
        };
        self.stores[store as usize].entries[index] = Entry::new(at, true, kinds);
    }
    /// The ModList order, copied on first write. None for a ModDB.
    fn flat(&mut self, base: &Snapshot, store: u32) -> Option<&mut Vec<u32>> {
        let origin = &base.stores[store as usize];
        if !origin.list {
            return None;
        }
        let flat = &mut self.delta(store).flat;
        Some(flat.get_or_insert_with(|| origin.flat.to_vec()))
    }
    fn append(&mut self, base: &Snapshot, store: u32, row: u32) {
        let new = View { base, over: self }.row(row);
        let (name, bit) = (new.name, kind_bit(new.kind));
        self.edit(base, store, name, Some(bit), |rows| rows.push(row));
        if let Some(flat) = self.flat(base, store) {
            flat.push(row);
        }
    }
    /// ReplaceMod: in place if an equal row exists, otherwise an append to the
    /// original store.
    fn replace(&mut self, base: &Snapshot, store: u32, row: u32) {
        let view = View { base, over: self };
        let new = view.row(row);
        let name = new.name;
        let Some((target, i)) = view.equal_row(store, new) else {
            return self.append(base, store, row);
        };
        // The bucket keeps the flat order, so equal ids pair up by occurrence.
        let rows = view.rows(target, name);
        let old = rows[i];
        let nth = rows[..i].iter().filter(|&&id| id == old).count();
        // An equal row has the same type.
        self.edit(base, target, name, None, |rows| rows[i] = row);
        if let Some(flat) = self.flat(base, target)
            && let Some(slot) = flat.iter_mut().filter(|id| **id == old).nth(nth)
        {
            *slot = row;
        }
    }
}

// ---------------------------------------------------------------------------
// Query input

#[derive(Clone, Debug)]
pub(crate) struct Gem {
    /// skillGem.tags
    tags: Option<Box<[Value]>>,
    /// (skillGem.gemData or skillGem).tags
    data_tags: Option<Box<[Value]>>,
    name: Value,
    corrupted: Value,
}

/// Where the BaseFlag tag reads.
#[derive(Clone, Default, Debug)]
pub(crate) enum BaseFlags {
    #[default]
    Absent,
    Values(Box<[Value]>),
    /// The gem's first stat set has no baseFlags table
    Error,
}

/// One value per probe, in packing order. `root` is the entry for the variable
/// that the query itself names.
#[derive(Clone, Debug)]
pub(crate) struct Probed {
    pub(crate) root: Value,
    pub(crate) values: Box<[Value]>,
}

impl Probed {
    pub(crate) fn get(&self, probe: u32) -> Value {
        if probe == NONE {
            self.root
        } else {
            self.values[probe as usize]
        }
    }
}

/// An entry of ItemCondition's item table.
#[derive(Clone, Copy)]
enum Held<'a> {
    Packed(u32),
    /// cfg.item with its search results
    Spare(&'a Item, &'a [Search]),
    False,
}

/// Upstream's cfg argument. Lua can index a table or a string. A number, true
/// or a function raises on the first field read.
pub(crate) enum CfgArg {
    Nil,
    False,
    Raises,
    Fields(Box<Cfg>),
}

impl CfgArg {
    pub(crate) fn as_ref(&self) -> CfgRef<'_> {
        match self {
            CfgArg::Nil => CfgRef::Nil,
            CfgArg::False => CfgRef::False,
            CfgArg::Raises => CfgRef::Raises,
            CfgArg::Fields(cfg) => CfgRef::Fields(cfg),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CfgRef<'a> {
    Nil,
    False,
    Raises,
    Fields(&'a Cfg),
}

/// A cfg packed with one query, or a persistent one from calc/cfg.rs. They
/// differ in how skillCond, overrideCond and skillStats are stored.
#[derive(Clone, Debug)]
pub(crate) struct Cfg {
    pub(crate) flags: Option<i64>,
    pub(crate) keywords: Option<i64>,
    pub(crate) source: Value,
    pub(crate) ignore_source: bool,
    pub(crate) override_cond: Option<Conds>,
    pub(crate) skill_cond: Option<Conds>,
    pub(crate) skill_stats: Option<Stats>,
    pub(crate) skill_name: Value,
    /// skillName and summonSkillName in lower case
    pub(crate) skill_lower: Value,
    pub(crate) summon_lower: Value,
    pub(crate) skill_game_id: Value,
    pub(crate) summon_game_id: Value,
    pub(crate) skill_dist: Value,
    pub(crate) actor: Value,
    pub(crate) slot_name: Value,
    pub(crate) skill_part: Value,
    pub(crate) socket_color: Value,
    pub(crate) socket_num: Value,
    pub(crate) strength_gems: Value,
    pub(crate) dexterity_gems: Value,
    pub(crate) intelligence_gems: Value,
    pub(crate) granted_effect: Option<Value>,
    pub(crate) skill_types: Option<Box<[Value]>>,
    pub(crate) base_flags: BaseFlags,
    pub(crate) gem: Option<Gem>,
    pub(crate) item_false: bool,
    pub(crate) item: Option<(Item, Box<[Search]>)>,
}

impl Default for Cfg {
    /// The Lua table `{ }`
    fn default() -> Cfg {
        Cfg {
            flags: None,
            keywords: None,
            source: Value::Nil,
            ignore_source: false,
            override_cond: None,
            skill_cond: None,
            skill_stats: None,
            skill_name: Value::Nil,
            skill_lower: Value::Nil,
            summon_lower: Value::Nil,
            skill_game_id: Value::Nil,
            summon_game_id: Value::Nil,
            skill_dist: Value::Nil,
            actor: Value::Nil,
            slot_name: Value::Nil,
            skill_part: Value::Nil,
            socket_color: Value::Nil,
            socket_num: Value::Nil,
            strength_gems: Value::Nil,
            dexterity_gems: Value::Nil,
            intelligence_gems: Value::Nil,
            granted_effect: None,
            skill_types: None,
            base_flags: BaseFlags::Absent,
            gem: None,
            item_false: false,
            item: None,
        }
    }
}

/// Names in Lua order, NONE for nil.
pub(crate) struct Names {
    pub(crate) count: usize,
    pub(crate) list: [Sym; MAX_NAMES],
}

impl Names {
    fn one(name: Sym) -> Names {
        let mut list = [NONE; MAX_NAMES];
        list[0] = name;
        Names { count: 1, list }
    }
    /// Upstream reads names one at a time and raises on reaching the ninth.
    #[inline]
    fn get(&self, i: usize) -> Eval<Sym> {
        let name = self.list.get(i).copied();
        name.ok_or(Fail::Lua("mod queries support at most 8 names"))
    }
}

pub(crate) struct Query {
    /// Text and at most one row, the subject of EvalMod
    pub(crate) arena: Arena,
    pub(crate) method: u32,
    pub(crate) store: u32,
    pub(crate) kind: Option<Sym>,
    pub(crate) no_mod: bool,
    pub(crate) names: Names,
    pub(crate) var: Var,
    pub(crate) stat: Stat,
    pub(crate) cfg: CfgArg,
}

impl Query {
    /// The method, where Combine selects one by type.
    pub(crate) fn method(&self) -> u32 {
        match (self.method, self.kind) {
            (14, Some(MORE)) => 1,
            (14, Some(FLAG)) => 2,
            (14, Some(OVERRIDE)) => 3,
            (14, Some(LIST)) => 4,
            (14, Some(MAX)) => 6,
            (14, _) => 0,
            (method, _) => method,
        }
    }
}

impl Reader<'_> {
    fn values(&mut self, n: u32) -> Load<Box<[Value]>> {
        Ok(self.list(n, Self::value)?.into())
    }
    fn probed(&mut self, n: u32) -> Load<Option<Probed>> {
        self.maybe(|r| {
            Ok(Probed {
                root: r.value()?,
                values: r.values(n)?,
            })
        })
    }
    fn names(&mut self) -> Load<Names> {
        let count = self.u32()? as usize;
        let mut list = [NONE; MAX_NAMES];
        for name in list.iter_mut().take(count) {
            *name = self.index_or_none(self.counts.strings)?;
        }
        Ok(Names { count, list })
    }
    /// A cfg for one query, with only the conditions and stats of packed tags
    fn cfg(&mut self) -> Load<Cfg> {
        let count = self.counts.conditions;
        self.cfg_with(|r| Ok(r.probed(count)?.map(Conds::Packed)))
    }
    /// A cfg of the base, with whole condition tables
    fn base_cfg(&mut self, cfgs: &mut Cfgs) -> Load<Cfg> {
        let cfg = self.cfg_with(|r| {
            let own = r.maybe(Self::map)?;
            Ok(own.map(|own| Conds::Table(cfgs.add_table(own))))
        })?;
        match cfg.skill_stats {
            None => Ok(cfg),
            Some(_) => Err("a base cfg has skillStats"),
        }
    }
    fn cfg_with(&mut self, mut conds: impl FnMut(&mut Self) -> Load<Option<Conds>>) -> Load<Cfg> {
        let counts = self.counts;
        Ok(Cfg {
            flags: self.maybe(Self::mask)?,
            keywords: self.maybe(Self::mask)?,
            source: self.value()?,
            ignore_source: self.flag()?,
            override_cond: conds(self)?,
            skill_cond: conds(self)?,
            skill_stats: self.probed(counts.stats)?.map(Stats::Packed),
            skill_name: self.value()?,
            skill_lower: self.value()?,
            summon_lower: self.value()?,
            skill_game_id: self.value()?,
            summon_game_id: self.value()?,
            skill_dist: self.value()?,
            actor: self.value()?,
            slot_name: self.value()?,
            skill_part: self.value()?,
            socket_color: self.value()?,
            socket_num: self.value()?,
            strength_gems: self.value()?,
            dexterity_gems: self.value()?,
            intelligence_gems: self.value()?,
            granted_effect: self.maybe(Self::value)?,
            skill_types: self.maybe(|r| r.values(counts.skill_types))?,
            base_flags: match self.u32()? {
                0 => BaseFlags::Absent,
                1 => BaseFlags::Values(self.values(counts.base_flags)?),
                2 => BaseFlags::Error,
                _ => return Err("unknown base flag state"),
            },
            gem: self.maybe(|r| {
                Ok(Gem {
                    tags: r.maybe(|r| r.values(counts.gem_tags))?,
                    data_tags: r.maybe(|r| r.values(counts.gem_tags))?,
                    name: r.value()?,
                    corrupted: r.value()?,
                })
            })?,
            item_false: self.flag()?,
            item: self.maybe(|r| {
                let item = r.item()?;
                Ok((item, r.list(counts.searches, Self::search)?.into()))
            })?,
        })
    }
}

impl Query {
    pub(crate) fn load(data: &[u8], base: &Snapshot, over: &Overlay) -> Load<Query> {
        let mut r = Reader::open(data, QUERY_MAGIC)?;
        r.counts = r.counts()?;
        let before = over.counts;
        if !r.counts.extends(&before) || r.counts.rows - before.rows > 1 {
            return Err("query was packed for another state");
        }
        let arena = r.arena(&before, &|sym| match sym.checked_sub(base.counts.strings) {
            Some(i) => &over.arena.strings[i as usize].bytes,
            None => &base.arena.strings[sym as usize].bytes,
        })?;
        let text = |sym: Sym| {
            let mut i = sym as usize;
            for part in [&base.arena.strings, &over.arena.strings, &arena.strings] {
                match part.get(i) {
                    Some(text) => return &*text.bytes,
                    None => i -= part.len(),
                }
            }
            &[]
        };
        let query = Query {
            arena: Arena::default(),
            method: r.u32()?,
            store: r.index(r.counts.stores)?,
            kind: r.maybe_index(r.counts.strings)?,
            no_mod: r.flag()?,
            names: r.names()?,
            var: r.var()?,
            stat: r.stat(&text)?,
            cfg: match r.u32()? {
                0 => CfgArg::Nil,
                1 => CfgArg::Fields(Box::new(r.cfg()?)),
                2 => CfgArg::False,
                3 => CfgArg::Raises,
                _ => return Err("unknown cfg kind"),
            },
        };
        r.finish()?;
        Ok(Query { arena, ..query })
    }
}

// ---------------------------------------------------------------------------
// Evaluation

/// Amount used per globalLimitKey, for one store and one query.
type Limits = Vec<(Value, f64)>;
/// Values with the row they came from, NONE outside Tabulate.
pub(crate) type Rows = Vec<(Value, u32)>;

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    Prefix,
    /// ModDB Sum: skips rows without a source and also accepts the full source
    Sum,
    /// ModDB Flag: cfg.ignoreSourceInCheckConditions disables the filter
    Flag,
    /// getSourceType's descriptive error
    Tabulate,
}

/// A modifier's value between two tags.
#[derive(Clone, Copy)]
struct Payload {
    value: Value,
    /// Row::inner, which the first scaling tag reads if `value` is a table
    inner: Value,
}

pub(crate) struct Engine<'a> {
    view: View<'a>,
    cfg: CfgRef<'a>,
    /// Text that only a packed query brought
    strings: &'a [Text],
    /// What the calculation read, if it asks for that
    reads: Option<&'a Reads>,
    /// Stores and rows under evaluation
    stack: [(u32, u32); MAX_NESTING],
    depth: usize,
    /// Evaluated divVar per live tag, in evaluation order
    pub(crate) divs: Rows,
}

// The aggregate methods start with `self.cfg()?` because upstream reads
// cfg.flags before it looks for rows.
impl<'a> Engine<'a> {
    #[inline]
    pub(crate) fn new(
        view: View<'a>,
        cfg: CfgRef<'a>,
        strings: &'a [Text],
        reads: Option<&'a Reads>,
    ) -> Engine<'a> {
        Engine {
            view,
            cfg,
            strings,
            reads,
            stack: [(0, 0); MAX_NESTING],
            depth: 0,
            divs: Rows::new(),
        }
    }
    fn text(&self, sym: Sym) -> &'a Text {
        match sym.checked_sub(self.view.over.counts.strings) {
            Some(i) => &self.strings[i as usize],
            None => self.view.text(sym),
        }
    }
    fn bytes(&self, value: Value) -> Eval<&'a [u8]> {
        match value {
            Value::Str(sym) => Ok(&self.text(sym).bytes),
            _ => Err(NO_METHOD),
        }
    }
    /// Operand of Lua arithmetic. Numeric strings coerce.
    pub(crate) fn number(&self, value: Value) -> Eval<f64> {
        let kind = match value {
            Value::Num(x) => return Ok(x),
            Value::Str(sym) => match self.text(sym).number {
                Some(x) => return Ok(x),
                None => "attempt to perform arithmetic on a string value",
            },
            Value::Nil => return Err(ARITH_NIL),
            Value::False | Value::True => return Err(ARITH_BOOL),
            Value::Ref(_) | Value::Scaled(..) => "attempt to perform arithmetic on a table value",
        };
        Err(Fail::Lua(kind))
    }
    /// Lua `<`. Strings compare with strings only, without coercion.
    fn less(&self, a: Value, b: Value) -> Eval<bool> {
        match (a, b) {
            (Value::Num(a), Value::Num(b)) => Ok(a < b),
            (Value::Str(a), Value::Str(b)) => Ok(self.text(a).bytes < self.text(b).bytes),
            _ => Err(Fail::Lua("attempt to compare incompatible values")),
        }
    }
    /// Lua `<=`, which is not the negation of `>` for NaN.
    fn at_most(&self, a: Value, b: Value) -> Eval<bool> {
        match (a, b) {
            (Value::Num(a), Value::Num(b)) => Ok(a <= b),
            _ => Ok(!self.less(b, a)?),
        }
    }
    /// The cfg if it is truthy. Call this only where upstream reads a field,
    /// because the read itself can raise.
    fn cfg(&self) -> Eval<Option<&'a Cfg>> {
        match self.cfg {
            CfgRef::Nil | CfgRef::False => Ok(None),
            CfgRef::Raises => Err(INDEX_CFG),
            CfgRef::Fields(cfg) => Ok(Some(cfg)),
        }
    }
    fn has_cfg(&self) -> bool {
        !matches!(self.cfg, CfgRef::Nil | CfgRef::False)
    }
    /// Whether an option equals a cfg field. None without a cfg. Without any
    /// options the field is not read.
    fn any_is(&self, options: &[Value], field: fn(&Cfg) -> Value) -> Eval<Option<bool>> {
        if !self.has_cfg() {
            return Ok(None);
        }
        if options.is_empty() {
            return Ok(Some(false));
        }
        let wanted = self.cfg()?.map_or(Value::Nil, field);
        Ok(Some(options.iter().any(|option| option.same(wanted))))
    }

    /// Type, mask and source checks in upstream's order.
    fn accepts(&self, id: u32, kind: Option<Sym>, filter: Filter) -> Eval<Option<&'a Row>> {
        let row = self.view.row(id);
        if kind.is_some_and(|kind| kind != row.kind) {
            return Ok(None);
        }
        if row.bits & ROW_UNSUPPORTED != 0 {
            return Err(Fail::Unsupported(ROW));
        }
        let all = self.view.base.match_all;
        let cfg = self.cfg()?;
        let flags = cfg.and_then(|c| c.flags).unwrap_or(0);
        let keywords = cfg.and_then(|c| c.keywords).unwrap_or(0);
        if row.bits & ROW_FALSE_FLAGS != 0 {
            return Err(ARITH_BOOL);
        }
        if row.bits & ROW_NO_FLAGS != 0 || pob_match_mod(flags, 0, row.flags, 0, all) == 0 {
            return Ok(None);
        }
        if row.bits & ROW_NO_KEYWORDS != 0 {
            return Err(ARITH_NIL);
        }
        if row.bits & ROW_FALSE_KEYWORDS != 0 {
            return Err(ARITH_BOOL);
        }
        if pob_match_mod(0, keywords, 0, row.keywords, all) == 0 {
            return Ok(None);
        }
        let Some(cfg) = cfg.filter(|c| c.source.truthy()) else {
            return Ok(Some(row));
        };
        if filter == Filter::Flag && cfg.ignore_source {
            return Ok(Some(row));
        }
        let Some(source) = &row.source else {
            return match filter {
                Filter::Sum => Ok(None),
                Filter::Tabulate => Err(Fail::Source(id)),
                Filter::Prefix | Filter::Flag => Err(INDEX_NIL),
            };
        };
        let Value::Str(wanted) = cfg.source else {
            return Ok(None);
        };
        let full = &self.text(source.full).bytes;
        let wanted = &self.text(wanted).bytes;
        let prefix = source.prefix.map(|(a, b)| &full[a as usize..b as usize]);
        let matched = prefix == Some(wanted) || filter == Filter::Sum && full == wanted;
        Ok(matched.then_some(row))
    }

    fn parent(&self, store: u32) -> Option<u32> {
        self.view.base.stores[store as usize].parent
    }
    fn is_list(&self, store: u32) -> bool {
        self.view.base.stores[store as usize].list
    }
    /// Rows of a name that may hold the type. A nil name matches nothing.
    #[inline]
    fn rows(&self, store: u32, name: Sym, kind: Option<Sym>) -> &'a [u32] {
        if let Some(reads) = self.reads {
            reads.names.mark(name);
        }
        let kinds = kind.map_or(u32::MAX, kind_bit);
        self.view.rows_of(store, name, kinds)
    }
    /// The row's value, evaluated if it is tagged. Only a ModDB passes limits.
    fn value(&mut self, ctx: u32, store: u32, id: u32, limits: &mut Limits) -> Eval<Value> {
        let row = self.view.row(id);
        if row.tags.is_empty() {
            Ok(row.value)
        } else {
            let limits = (!self.is_list(store)).then_some(limits);
            self.eval(ctx, id, limits)
        }
    }

    pub(crate) fn sum(
        &mut self,
        ctx: u32,
        store: u32,
        kind: Option<Sym>,
        names: &Names,
    ) -> Eval<f64> {
        self.cfg()?;
        let mut result = 0.0;
        let mut limits = Limits::new();
        let filter = if self.is_list(store) {
            Filter::Prefix
        } else {
            Filter::Sum
        };
        for i in 0..names.count {
            let name = names.get(i)?;
            // Every row has a type, so a query for type nil matches none.
            let rows = kind.map_or(&[][..], |kind| self.rows(store, name, Some(kind)));
            for &id in rows {
                let Some(row) = self.accepts(id, kind, filter)? else {
                    continue;
                };
                let mut value = self.value(ctx, store, id, &mut limits)?;
                if !row.tags.is_empty() {
                    value = value.or(Value::ZERO);
                }
                result += self.number(value)?;
            }
        }
        if let Some(parent) = self.parent(store) {
            // A separate subtotal. Flattening the chain changes the rounding.
            result += self.sum(ctx, parent, kind, names)?;
        }
        Ok(result)
    }

    pub(crate) fn more(&mut self, ctx: u32, store: u32, names: &Names) -> Eval<f64> {
        self.cfg()?;
        let mut result = 1.0;
        let mut precision: Option<u32> = None;
        let mut limits = Limits::new();
        for i in 0..names.count {
            let name = names.get(i)?;
            let mut product = 1.0;
            for &id in self.rows(store, name, Some(MORE)) {
                let Some(row) = self.accepts(id, Some(MORE), Filter::Prefix)? else {
                    continue;
                };
                let mut value = self.value(ctx, store, id, &mut limits)?;
                // ModList raises on an untagged row without a value.
                if !row.tags.is_empty() || !self.is_list(store) {
                    value = value.or(Value::ZERO);
                }
                product *= 1.0 + self.number(value)? / 100.0;
                precision = match (precision, row.precision) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
            }
            // The precision persists into later names.
            result = match precision {
                Some(p) => {
                    let power = (0..p).fold(1.0, |power, _| power * 10.0);
                    (result * product * power).floor() / power
                }
                None => result * ((product * 100.0 + 0.5).floor() / 100.0),
            };
        }
        if let Some(parent) = self.parent(store) {
            result *= self.more(ctx, parent, names)?;
        }
        Ok(result)
    }

    /// First truthy value, for Flag and Override.
    pub(crate) fn first(&mut self, ctx: u32, kind: Sym, names: &Names) -> Eval<Value> {
        self.cfg()?;
        let mut at = Some(ctx);
        while let Some(store) = at {
            let filter = if kind == FLAG && !self.is_list(store) {
                Filter::Flag
            } else {
                Filter::Prefix
            };
            for i in 0..names.count {
                let name = names.get(i)?;
                for &id in self.rows(store, name, Some(kind)) {
                    let Some(row) = self.accepts(id, Some(kind), filter)? else {
                        continue;
                    };
                    let value = if row.tags.is_empty() {
                        row.value
                    } else {
                        self.eval(ctx, id, None)?
                    };
                    if value.truthy() {
                        return Ok(value);
                    }
                }
            }
            at = self.parent(store);
        }
        Ok(Value::Nil)
    }
    /// True or nil, never false.
    pub(crate) fn flag(&mut self, ctx: u32, names: &Names) -> Eval<Value> {
        let found = self.first(ctx, FLAG, names)?.truthy();
        Ok(if found { Value::True } else { Value::Nil })
    }

    pub(crate) fn list(&mut self, ctx: u32, names: &Names, out: &mut Rows) -> Eval<()> {
        self.cfg()?;
        let mut at = Some(ctx);
        while let Some(store) = at {
            for i in 0..names.count {
                let name = names.get(i)?;
                for &id in self.rows(store, name, Some(LIST)) {
                    let Some(row) = self.accepts(id, Some(LIST), Filter::Prefix)? else {
                        continue;
                    };
                    let value = if row.tags.is_empty() {
                        row.value
                    } else {
                        self.eval(ctx, id, None)?
                    };
                    if value.truthy() {
                        out.push((value, NONE));
                    }
                }
            }
            at = self.parent(store);
        }
        Ok(())
    }

    /// A nil type tabulates every row.
    pub(crate) fn tabulate(
        &mut self,
        ctx: u32,
        kind: Option<Sym>,
        names: &Names,
        out: &mut Rows,
    ) -> Eval<()> {
        self.cfg()?;
        let mut at = Some(ctx);
        while let Some(store) = at {
            let mut limits = Limits::new();
            for i in 0..names.count {
                let name = names.get(i)?;
                for &id in self.rows(store, name, kind) {
                    let Some(row) = self.accepts(id, kind, Filter::Tabulate)? else {
                        continue;
                    };
                    let value = self.value(ctx, store, id, &mut limits)?;
                    if value.truthy() && (!value.same(Value::ZERO) || row.kind == OVERRIDE) {
                        out.push((value, id));
                    }
                }
            }
            at = self.parent(store);
        }
        Ok(())
    }

    pub(crate) fn max(&mut self, ctx: u32, names: &Names) -> Eval<Value> {
        let mut rows = Rows::new();
        self.tabulate(ctx, Some(MAX), names, &mut rows)?;
        let mut max = Value::Nil;
        for (_, id) in rows {
            // Upstream evaluates again, without global limits.
            let value = self.eval(ctx, id, None)?;
            if self.less(max.or(Value::ZERO), value)? {
                max = value;
            }
        }
        Ok(max)
    }

    pub(crate) fn has_mod(&self, ctx: u32, kind: Option<Sym>, names: &Names) -> Eval<Value> {
        self.cfg()?;
        let mut at = Some(ctx);
        while let Some(store) = at {
            for i in 0..names.count {
                let name = names.get(i)?;
                let rows = kind.map_or(&[][..], |kind| self.rows(store, name, Some(kind)));
                for &id in rows {
                    if self.accepts(id, kind, Filter::Prefix)?.is_some() {
                        return Ok(Value::True);
                    }
                }
            }
            at = self.parent(store);
        }
        Ok(Value::False)
    }

    /// SumPositiveValues and SumNegativeValues read only the first name.
    pub(crate) fn sum_signed(
        &mut self,
        ctx: u32,
        kind: Option<Sym>,
        name: Sym,
        positive: bool,
    ) -> Eval<Value> {
        let mut rows = Rows::new();
        self.tabulate(ctx, kind, &Names::one(name), &mut rows)?;
        let mut total = 0.0;
        for (value, _) in rows {
            let counts = if positive {
                self.less(Value::ZERO, value)?
            } else {
                self.less(value, Value::ZERO)?
            };
            if counts {
                total += self.number(value)?;
            }
        }
        Ok(Value::Num(total))
    }

    pub(crate) fn get_condition(&mut self, store: u32, var: &Var, no_mod: bool) -> Eval<Value> {
        if var.kind == KeyKind::Other {
            return Err(VARIABLE);
        }
        if let Some(reads) = self.reads {
            // Also covers cfg.overrideCond and cfg.skillCond.
            reads.conditions.mark(var.sym);
        }
        if let Some(table) = self.cfg()?.and_then(|c| c.override_cond.as_ref())
            && var.kind == KeyKind::Text
        {
            let forced = table.get(&self.view.over.cfgs, var);
            if !matches!(forced, Value::Nil) {
                return Ok(forced);
            }
        }
        let mut at = Some(store);
        while let Some(store) = at {
            // A store without conditions raises, even for a nil variable.
            let value = self.view.condition(store, var.sym)?;
            if value.truthy() {
                return Ok(value);
            }
            at = self.parent(store);
        }
        if no_mod {
            return Ok(Value::False);
        }
        if var.kind == KeyKind::Nil {
            return Err(CONCAT_NIL);
        }
        self.flag(store, &Names::one(var.name))
    }

    pub(crate) fn get_multiplier(
        &mut self,
        store: Option<u32>,
        var: &Var,
        no_mod: bool,
    ) -> Eval<Value> {
        let store = store.ok_or(INDEX_NIL)?;
        if var.kind == KeyKind::Other {
            return Err(VARIABLE);
        }
        if no_mod {
            return self.stored_multiplier(store, var).map(Value::Num);
        }
        if var.kind == KeyKind::Nil {
            return Err(CONCAT_NIL);
        }
        let names = Names::one(var.name);
        let forced = self.first(store, OVERRIDE, &names)?;
        if forced.truthy() {
            return Ok(forced);
        }
        let own = self.multiplier_table(store, var)?;
        Ok(Value::Num(
            own + self.sum(store, store, Some(BASE), &names)?,
        ))
    }
    /// GetMultiplier with noMod. The disabled sum still adds its zero.
    fn stored_multiplier(&self, store: u32, var: &Var) -> Eval<f64> {
        Ok(self.multiplier_table(store, var)? + 0.0)
    }
    fn multiplier_table(&self, store: u32, var: &Var) -> Eval<f64> {
        if let Some(reads) = self.reads {
            reads.multipliers.mark(var.sym);
        }
        let own = self.view.multiplier(store, var.sym)?;
        let parent = match self.parent(store) {
            Some(parent) => self.stored_multiplier(parent, var)?,
            None => 0.0,
        };
        Ok(self.number(own.or(Value::ZERO))? + parent)
    }

    pub(crate) fn get_stat(&self, store: Option<u32>, stat: &Stat) -> Eval<Value> {
        let actor = self.actor_id(store.ok_or(INDEX_NIL)?)?;
        let output = self.view.over.frames.get(actor);
        if let Some(reads) = self.reads {
            reads.outputs.mark(stat.field.index());
        }
        match (stat.kind, stat.special) {
            (KeyKind::Other, _) => return Err(VARIABLE),
            // output[nil] is nil, so upstream goes on to cfg.skillStats.
            (KeyKind::Nil, _) => return self.cfg().map(|_| Value::ZERO),
            (_, Special::ManaReserved) => return self.reserved_percent(actor, field::MANA),
            (_, Special::LifeReserved) => return self.reserved_percent(actor, field::LIFE),
            (_, Special::ManaUnreserved) => {
                let output = output.ok_or(INDEX_NIL)?;
                if matches!(output.get(stat.field), Value::Num(x) if x.is_nan()) {
                    return Ok(self.pool(output, field::MANA));
                }
            }
            (_, Special::No) => {}
        }
        let value = output.map_or(Value::Nil, |output| output.get(stat.field));
        if value.truthy() {
            return Ok(value);
        }
        let stats = self.cfg()?.and_then(|c| c.skill_stats.as_ref());
        let frames = &self.view.over.frames;
        let value = stats.map_or(Value::Nil, |stats| stats.get(frames, stat));
        Ok(value.or(Value::ZERO))
    }
    /// output.Life or output.Mana
    fn pool(&self, output: &Frame, pool: Field) -> Value {
        if let Some(reads) = self.reads {
            reads.outputs.mark(pool.index());
        }
        output.get(pool)
    }
    fn reserved_percent(&self, id: u32, pool: Field) -> Eval<Value> {
        let View { base, over } = self.view;
        let actor = &base.actors[id as usize];
        let total = self.pool(over.frames.get(id).ok_or(INDEX_NIL)?, pool);
        if total.same(Value::ZERO) {
            return Ok(Value::ZERO);
        }
        let skills = actor.skills.as_ref();
        let skills = skills.ok_or(Fail::Lua("bad argument #1 to 'ipairs'"))?;
        let mut percent = 0.0;
        for (at, skill) in skills.iter().enumerate() {
            let state = if pool == field::MANA {
                skill.mana
            } else {
                skill.life
            };
            match state {
                SkillState::No => continue,
                SkillState::Error => return Err(INDEX_NIL),
                SkillState::Candidate => {}
            }
            if pool == field::LIFE {
                if self.cfg()?.is_some() {
                    // Upstream calls this function but never defines it.
                    return Err(Fail::Lua(
                        "attempt to call global 'isNameInBuffList' (a nil value)",
                    ));
                }
                continue;
            }
            if skill
                .buff_name
                .same(self.cfg()?.ok_or(INDEX_NIL)?.skill_name)
            {
                if let Some(reads) = self.reads {
                    reads.mana_reserved.set(true);
                }
                let written = over.mana_reserved.iter().rev();
                let mut written = written.filter(|w| (w.0, w.1) == (id, at as u32));
                let base = match written.next() {
                    Some(&(_, _, value)) => value,
                    None => skill.mana_reserved.ok_or(INDEX_NIL)?,
                };
                let base = self.number(base.or(Value::ZERO))?;
                percent = (base / self.number(total)? * 100.0).floor();
                break;
            }
        }
        Ok(Value::Num(min(percent, 100.0)))
    }

    fn actor_id(&self, store: u32) -> Eval<u32> {
        let actor = self.view.base.stores[store as usize].actor;
        actor.ok_or(INDEX_NIL)
    }
    fn actor(&self, store: u32) -> Eval<&'a Actor> {
        Ok(&self.view.base.actors[self.actor_id(store)? as usize])
    }
    /// getActor: the linked actor, if any.
    fn linked(&self, store: u32, link: &ActorRef) -> Eval<Option<&'a Actor>> {
        let base = self.view.base;
        let actor = self.actor(store)?;
        let follow = |actor: &Actor, link: usize| {
            let id = actor.links[link]?;
            Some(&base.actors[id as usize])
        };
        if link.link == NONE {
            return Err(Fail::Unsupported("actor link added after packing"));
        }
        let link = link.link as usize;
        Ok(if link == PLAYER {
            follow(actor, PLAYER)
                .or_else(|| follow(follow(actor, PARENT)?, PLAYER))
                .or_else(|| follow(follow(actor, ENEMY)?, PLAYER))
        } else {
            follow(actor, link)
        })
    }
    /// Store that a Multiplier or threshold tag reads: None if the actor is
    /// missing, Some(None) if the actor has no store.
    fn target(&self, store: u32, link: &Option<ActorRef>) -> Eval<Option<Option<u32>>> {
        Ok(match link {
            None => Some(Some(store)),
            Some(link) => self.linked(store, link)?.map(|actor| actor.store),
        })
    }

    fn sum_vars(&mut self, store: Option<u32>, vars: &OneOrMany<Var>) -> Eval<Value> {
        match vars {
            OneOrMany::One(var) => self.get_multiplier(store, var, false),
            OneOrMany::Many(vars) => {
                let mut total = 0.0;
                for var in vars {
                    let value = self.get_multiplier(store, var, false)?;
                    total += self.number(value)?;
                }
                Ok(Value::Num(total))
            }
        }
    }
    fn sum_stats(&self, store: Option<u32>, stats: &OneOrMany<Stat>) -> Eval<Value> {
        match stats {
            OneOrMany::One(stat) => self.get_stat(store, stat),
            OneOrMany::Many(stats) => {
                let mut total = 0.0;
                for stat in stats {
                    total += self.number(self.get_stat(store, stat)?)?;
                }
                Ok(Value::Num(total))
            }
        }
    }

    /// EvalMod. Nil if a tag rejects the modifier.
    fn eval(&mut self, ctx: u32, id: u32, limits: Option<&mut Limits>) -> Eval<Value> {
        if self.depth == MAX_NESTING {
            // A row that waits for itself never finishes upstream either, since
            // nothing a tag reads changes during a query.
            let cyclic = (1..MAX_NESTING).any(|i| self.stack[..i].contains(&self.stack[i]));
            return Err(if cyclic {
                Fail::Lua("stack overflow")
            } else {
                Fail::Unsupported("tags nest deeper than the recursion limit")
            });
        }
        self.stack[self.depth] = (ctx, id);
        self.depth += 1;
        let result = self.eval_row(ctx, self.view.row(id), limits);
        self.depth -= 1;
        Ok(result?.unwrap_or(Value::Nil))
    }
    /// None if a tag rejects the modifier, which differs from a nil value only
    /// in the number of Lua results.
    pub(crate) fn eval_row(
        &mut self,
        ctx: u32,
        row: &'a Row,
        limits: Option<&mut Limits>,
    ) -> Eval<Option<Value>> {
        let mut value = row.value;
        for tag in row.tags.iter() {
            let inner = row.inner;
            match self.eval_tag(ctx, tag, Payload { value, inner })? {
                Some(next) => value = next,
                None => return Ok(None),
            }
        }
        let Some(limits) = limits else {
            return Ok(Some(value));
        };
        for (limit, key) in row.tags.iter().filter_map(|tag| tag.global) {
            value = value.or(Value::ZERO);
            let at = match limits.iter().position(|(k, _)| k.same(key)) {
                Some(at) => at,
                None => {
                    limits.push((key, 0.0));
                    limits.len() - 1
                }
            };
            let used = limits[at].1;
            if self.less(limit, Value::Num(used + self.number(value)?))? {
                value = Value::Num(self.number(limit)? - used);
            }
            limits[at].1 = used + self.number(value)?;
        }
        if row.bits & ROW_TAG_HOLE != 0 {
            return Err(INDEX_NIL);
        }
        Ok(Some(value))
    }

    /// The modifier's value after one tag, or None if the tag rejects it.
    fn eval_tag(&mut self, ctx: u32, tag: &Tag, payload: Payload) -> Eval<Option<Value>> {
        let value = payload.value;
        let has = |bit: u32| tag.bits & bit != 0;
        let keep = |passes: bool| Ok(passes.then_some(value));
        let matched = match &tag.body {
            Body::Inert => return Ok(Some(value)),
            Body::Unsupported => {
                return Err(Fail::Unsupported("tag field the packer cannot represent"));
            }
            Body::Multiplier(t) => return self.multiplier(ctx, tag.bits, t, payload),
            Body::PerStat(t) => return self.per_stat(ctx, tag.bits, t, payload).map(Some),
            Body::PercentStat(t) => return self.percent_stat(ctx, tag.bits, t, payload).map(Some),
            Body::DistanceRamp(ramp) => return self.distance_ramp(ramp, value),
            Body::Limit(limit, var) => {
                let limit = if limit.truthy() {
                    *limit
                } else {
                    self.get_multiplier(Some(ctx), var, false)?
                };
                let (value, limit) = (self.number(value)?, self.number(limit)?);
                return Ok(Some(Value::Num(if has(NEG) {
                    max(value, -limit)
                } else {
                    min(value, limit)
                })));
            }
            Body::MultiplierThreshold(t) => {
                return keep(self.multiplier_threshold(ctx, tag.bits, t)?);
            }
            Body::StatThreshold(t) => return keep(self.stat_threshold(ctx, tag.bits, t)?),
            Body::ItemCondition(t) => return keep(self.item_condition(ctx, tag.bits, t)?),
            Body::SocketedIn(t) => return keep(self.socketed_in(tag.bits, t)?),
            Body::SkillId(id) => {
                let effect = self.cfg()?.and_then(|c| c.granted_effect);
                return keep(effect.is_some_and(|effect| effect.same(*id)));
            }
            Body::ModFlagOr(mask) => {
                let Some(flags) = self.cfg()?.and_then(|c| c.flags) else {
                    return Ok(None);
                };
                let both = match mask {
                    // AND64 with a nil operand returns the other one.
                    Mask::Nil => flags,
                    Mask::False => return Err(ARITH_BOOL),
                    Mask::Bits(mask) => flags & mask,
                };
                return keep(both & 0x001f_ffff_ffff_ffff != 0);
            }
            Body::KeywordFlagAnd(mask) => {
                let Some(keywords) = self.cfg()?.and_then(|c| c.keywords) else {
                    return Ok(None);
                };
                let all = self.view.base.match_all;
                return keep(match mask {
                    Mask::Nil => false,
                    Mask::False => return Err(ARITH_BOOL),
                    Mask::Bits(mask) => pob_match_mod(keywords, 0, *mask, 0, all) != 0,
                });
            }
            Body::Condition(vars) => match self.condition(ctx, has(NEG), vars.all())? {
                Some(matched) => matched,
                None => return Ok(None),
            },
            Body::ActorCondition(link, vars) => {
                let target = match link {
                    None => Some(ctx),
                    Some(link) => self.linked(ctx, link)?.and_then(|actor| actor.store),
                };
                let named = !matches!(vars, OneOrMany::One(var) if var.kind == KeyKind::Nil);
                match (target, link) {
                    (Some(target), _) if named => {
                        let mut found = false;
                        for var in vars.all() {
                            found = self.get_condition(target, var, false)?.truthy();
                            if found {
                                break;
                            }
                        }
                        found
                    }
                    (_, Some(link)) => {
                        let cfg = self.cfg()?;
                        cfg.is_some_and(|cfg| Value::Str(link.sym).same(cfg.actor))
                    }
                    (_, None) => false,
                }
            }
            Body::SkillName(names) => self.skill_name(tag.bits, names)?,
            Body::SkillPart(parts) => match self.any_is(parts.all(), |c| c.skill_part)? {
                Some(matched) => matched,
                None => return Ok(None),
            },
            Body::SlotName(slots) => match self.any_is(slots.all(), |c| c.slot_name)? {
                Some(matched) => matched,
                None => return Ok(None),
            },
            Body::SkillType(types) if types.all().is_empty() => false,
            Body::SkillType(types) => {
                let table = self.cfg()?.and_then(|c| c.skill_types.as_ref());
                let known = |t: &u32| table?.get(*t as usize);
                types.all().iter().filter_map(known).any(|v| v.truthy())
            }
            Body::GemTag(tags) => {
                let gem = self.cfg()?.and_then(|c| c.gem.as_ref());
                let mut found = false;
                if let Some(table) = gem.and_then(|gem| gem.tags.as_ref()) {
                    for &probe in tags.all() {
                        found = table.get(probe as usize).ok_or(NO_METHOD)?.truthy();
                        if found {
                            break;
                        }
                    }
                }
                found
            }
            Body::BaseFlag(probe) => match self.cfg()?.map(|c| &c.base_flags) {
                None | Some(BaseFlags::Absent) => false,
                Some(BaseFlags::Error) => return Err(INDEX_NIL),
                Some(BaseFlags::Values(table)) => {
                    table.get(*probe as usize).is_some_and(|v| v.truthy())
                }
            },
            Body::MonsterTag(names) => {
                let base = self.view.base;
                let actor = base.stores[ctx as usize].actor;
                let actor = actor.map(|id| &base.actors[id as usize]);
                let Some(tags) = actor.and_then(|a| a.monster_tags.as_ref()) else {
                    return Ok(None);
                };
                self.monster_tag(tags, names)?
            }
        };
        keep(matched != has(NEG))
    }

    fn multiplier_threshold(&mut self, ctx: u32, bits: u32, t: &Threshold) -> Eval<bool> {
        let Some(threshold_target) = self.target(ctx, &t.threshold_actor)? else {
            return Ok(false);
        };
        let Some(target) = self.target(ctx, &t.actor)? else {
            return Ok(false);
        };
        let mult = self.sum_vars(target, &t.vars)?;
        let threshold = if t.threshold.truthy() {
            t.threshold
        } else {
            let from = match t.threshold_actor {
                // `thresholdActor and store or target`: without a store the
                // expression falls back to the target.
                Some(_) => threshold_target.or(target),
                None => target,
            };
            self.get_multiplier(from, &t.threshold_var, false)?
        };
        // Equality passes both directions.
        let upper = bits & UPPER != 0;
        let fails = upper && self.less(threshold, mult)?
            || bits & EQUALS != 0 && !mult.same(threshold)
            || !upper && self.less(mult, threshold)?;
        Ok(!fails)
    }
    fn stat_threshold(&mut self, ctx: u32, bits: u32, t: &StatThreshold) -> Eval<bool> {
        let stat = self.sum_stats(Some(ctx), &t.stats)?;
        let mut threshold = if t.threshold.truthy() {
            t.threshold
        } else {
            self.get_stat(Some(ctx), &t.threshold_stat)?
        };
        if t.percent.truthy() || t.percent_var.kind != KeyKind::Nil {
            let percent = if t.percent.truthy() {
                t.percent
            } else {
                self.get_multiplier(Some(ctx), &t.percent_var, false)?
            };
            let factor = self.number(percent)? / 100.0;
            threshold = Value::Num(self.number(threshold)? * factor);
        }
        Ok(!if bits & UPPER != 0 {
            self.less(threshold, stat)?
        } else {
            self.less(stat, threshold)?
        })
    }

    /// Whether the condition matches. None rejects the modifier outright.
    fn condition(&mut self, ctx: u32, neg: bool, vars: &[Var]) -> Eval<Option<bool>> {
        let weapon = self.actor(ctx)?.all_one_hand.as_ref().filter(|_| neg);
        for var in vars {
            if let Some(weapon) = weapon {
                match var.kind {
                    KeyKind::Nil => return Err(CONCAT_NIL),
                    KeyKind::Other => return Err(VARIABLE),
                    KeyKind::Text => {}
                }
                // A condition that only the all-one-hand weapon added does not
                // count against a negated tag.
                match weapon.get(var.added) {
                    Value::Nil => {}
                    Value::False => return Ok(None),
                    _ => continue,
                }
            }
            if self.get_condition(ctx, var, false)?.truthy() {
                return Ok(Some(true));
            }
            let table = self.cfg()?.and_then(|c| c.skill_cond.as_ref());
            let cfgs = &self.view.over.cfgs;
            if table.is_some_and(|table| table.get(cfgs, var).truthy()) {
                return Ok(Some(true));
            }
        }
        Ok(Some(false))
    }

    /// `value * mult + base`, the optional ceil and the total limit. A table
    /// value becomes a fresh copy that holds the result.
    fn rescale(
        &self,
        payload: Payload,
        mult: f64,
        base: Value,
        ceil: bool,
        bound: impl Fn(f64) -> f64,
    ) -> Eval<Value> {
        let base = self.number(base.or(Value::ZERO))?;
        let scale = |value: Value| -> Eval<f64> {
            let scaled = self.number(value)? * mult + base;
            Ok(bound(if ceil { scaled.ceil() } else { scaled }))
        };
        Ok(match payload.value {
            Value::Ref(id) => Value::Scaled(id, scale(payload.inner)?),
            Value::Scaled(id, x) => Value::Scaled(id, scale(Value::Num(x))?),
            value => Value::Num(scale(value)?),
        })
    }
    /// The tag's limit, or None without one.
    fn limit(&mut self, store: Option<u32>, t: &Scale) -> Eval<Option<f64>> {
        let limit = if t.limit.truthy() {
            t.limit
        } else if t.limit_var.kind != KeyKind::Nil {
            self.get_multiplier(store, &t.limit_var, false)?
        } else {
            return Ok(None);
        };
        self.number(limit).map(Some)
    }
    /// floor(base / div + 0.0001). Upstream stores divVar's value in the tag.
    fn divided(&mut self, ctx: u32, t: &Scale, base: Value) -> Eval<f64> {
        let mut div = t.factor;
        if t.factor_var.kind != KeyKind::Nil {
            div = self.get_multiplier(Some(ctx), &t.factor_var, false)?;
            self.divs.push((div, t.live));
        }
        let div = self.number(div.or(Value::Num(1.0)))?;
        Ok((self.number(base)? / div + 0.0001).floor())
    }
    fn multiplier(
        &mut self,
        ctx: u32,
        bits: u32,
        t: &Scale,
        value: Payload,
    ) -> Eval<Option<Value>> {
        let Some(limit_target) = self.target(ctx, &t.limit_actor)? else {
            return Ok(None);
        };
        let Some(target) = self.target(ctx, &t.actor)? else {
            return Ok(None);
        };
        let base = self.sum_vars(target, &t.vars)?;
        let mut mult = self.divided(ctx, t, base)?;
        let limit = self.limit(limit_target, t)?;
        let total = bits & LIMIT_TOTAL != 0;
        let neg_total = !total && bits & LIMIT_NEG_TOTAL != 0;
        if let Some(limit) = limit
            && !total
            && !neg_total
        {
            mult = min(mult, limit);
        }
        if bits & INVERT != 0 && mult != 0.0 {
            mult = 1.0 / mult;
        }
        self.rescale(value, mult, t.base, false, |x| match limit {
            Some(limit) if total => min(x, limit),
            Some(limit) if neg_total => max(x, limit),
            _ => x,
        })
        .map(Some)
    }
    /// PerStat and PercentStat keep the current actor if the link is missing.
    fn stat_base(&self, ctx: u32, t: &Scale) -> Eval<Value> {
        let target = match &t.actor {
            None => Some(ctx),
            Some(link) => match self.linked(ctx, link)? {
                Some(actor) => actor.store,
                None => Some(ctx),
            },
        };
        self.sum_stats(target, &t.stats)
    }
    fn per_stat(&mut self, ctx: u32, bits: u32, t: &Scale, value: Payload) -> Eval<Value> {
        // getActor reads the actor table even without a link.
        self.actor(ctx)?;
        let base = self.stat_base(ctx, t)?;
        let mult = self.divided(ctx, t, base)?;
        self.limited(ctx, bits, t, value, mult, false)
    }
    fn percent_stat(&mut self, ctx: u32, bits: u32, t: &Scale, value: Payload) -> Eval<Value> {
        self.actor(ctx)?;
        let base = self.stat_base(ctx, t)?;
        let percent = if t.factor.truthy() {
            t.factor
        } else {
            self.get_multiplier(Some(ctx), &t.factor_var, false)?
        };
        let mut mult = self.number(base)? * (self.number(percent)? / 100.0);
        if bits & FLOOR != 0 {
            mult = mult.floor();
        }
        self.limited(ctx, bits, t, value, mult, true)
    }
    fn limited(
        &mut self,
        ctx: u32,
        bits: u32,
        t: &Scale,
        value: Payload,
        mut mult: f64,
        ceil: bool,
    ) -> Eval<Value> {
        let limit = self.limit(Some(ctx), t)?;
        let total = bits & LIMIT_TOTAL != 0;
        if let Some(limit) = limit
            && !total
        {
            mult = min(mult, limit);
        }
        self.rescale(value, mult, t.base, ceil, |x| match limit {
            Some(limit) if total => min(x, limit),
            _ => x,
        })
    }

    fn distance_ramp(&self, ramp: &[(Value, Value)], value: Value) -> Eval<Option<Value>> {
        let dist = self.cfg()?.map_or(Value::Nil, |c| c.skill_dist);
        if !dist.truthy() {
            return Ok(None);
        }
        let first = ramp.first().ok_or(INDEX_NIL)?;
        let last = ramp.last().ok_or(INDEX_NIL)?;
        let factor = if self.at_most(dist, first.0)? {
            self.number(first.1)?
        } else if self.at_most(last.0, dist)? {
            self.number(last.1)?
        } else {
            let mut i = 0;
            // A NaN distance runs past the last point and raises.
            while !self.at_most(dist, ramp.get(i + 1).ok_or(INDEX_NIL)?.0)? {
                i += 1;
            }
            let (x0, y0) = (self.number(ramp[i].0)?, self.number(ramp[i].1)?);
            let (x1, y1) = (self.number(ramp[i + 1].0)?, self.number(ramp[i + 1].1)?);
            y0 + (y1 - y0) * (self.number(dist)? - x0) / (x1 - x0)
        };
        Ok(Some(Value::Num(self.number(value)? * factor)))
    }

    fn is_kalandra(&self, item: &Item) -> Eval<bool> {
        let wanted = b"Kalandra's Touch";
        let name = self.bytes(item.name)?;
        Ok(name.windows(wanted.len()).any(|part| part == wanted))
    }
    /// `item or (cfg and cfg.item)`. Upstream stores the result in a table,
    /// where false is an entry and nil is not.
    fn held(&self, item: Option<u32>) -> Eval<Option<Held<'a>>> {
        if let Some(id) = item {
            return Ok(Some(Held::Packed(id)));
        }
        if matches!(self.cfg, CfgRef::False) {
            return Ok(Some(Held::False));
        }
        Ok(self.cfg()?.and_then(|cfg| match &cfg.item {
            Some((item, searches)) => Some(Held::Spare(item, searches)),
            None => cfg.item_false.then_some(Held::False),
        }))
    }
    fn item_condition(&self, ctx: u32, bits: u32, t: &ItemTag) -> Eval<bool> {
        let [slot, slot1, slot2, swapped] = t.slots.ok_or(INDEX_NIL)?;
        let all = bits & ALL_SLOTS != 0;
        let neg = bits & NEG != 0;
        let base = self.view.base;
        let equipped = match &self.actor(ctx)?.items {
            Items::NotPacked => return Err(Fail::Unsupported("items were not packed")),
            Items::Nil if all => return Err(Fail::Lua("bad argument #1 to 'pairs'")),
            Items::Nil => None,
            Items::Slots(slots) => Some(slots),
        };
        let at = |wanted: Sym| {
            let mut slots = equipped?.iter();
            slots.find(|(slot, _)| *slot == wanted).map(|entry| entry.1)
        };
        let mirrored = |id: Option<u32>| match id {
            Some(id) => self.is_kalandra(&base.items[id as usize]),
            None => Ok(false),
        };
        let mut items: Vec<(Sym, Held)> = Vec::new();
        if all {
            let slots = equipped.into_iter().flatten();
            items.extend(slots.map(|&(slot, id)| (slot, Held::Packed(id))));
        } else if bits & BOTH_SLOTS != 0 {
            let (mut one, mut two) = (at(slot1), at(slot2));
            if mirrored(one)? {
                one = two;
            }
            if mirrored(two)? {
                two = one;
            }
            if let (Some(one), Some(two)) = (one, two) {
                items.extend([(slot1, Held::Packed(one)), (slot2, Held::Packed(two))]);
            }
        } else if equipped.is_some() {
            let mut held = self.held(at(slot))?;
            let item = match held {
                Some(Held::Packed(id)) => Some(&base.items[id as usize]),
                Some(Held::Spare(item, _)) => Some(item),
                Some(Held::False) | None => None,
            };
            if let Some(item) = item
                && item.name.truthy()
                && self.is_kalandra(item)?
            {
                held = self.held(at(swapped))?;
            }
            items.extend(held.map(|held| (slot, held)));
        }
        let mut rejected = false;
        for &(at, held) in &items {
            let item = match held {
                Held::Packed(id) => &base.items[id as usize],
                Held::Spare(item, _) => item,
                // False fills its slot, but has no field to read. Only a tag
                // for a single slot gets here.
                Held::False => {
                    let searched = t.search.is_some() && bits & EXCLUDE_SELF == 0;
                    if searched || t.rarity.truthy() || t.corrupted.truthy() {
                        return Err(INDEX_FALSE);
                    }
                    continue;
                }
            };
            let jewel = matches!(item.kind, Value::Str(s) if *self.text(s).bytes == *b"Jewel");
            let searched = (!all || !jewel) && at != slot || bits & EXCLUDE_SELF == 0;
            if let Some(search) = t.search
                && searched
            {
                let found = match held {
                    Held::Packed(id) => base.searches.get(&(search, id, at)),
                    Held::Spare(_, searches) => searches.get(t.probe as usize),
                    Held::False => None,
                };
                rejected |= match found {
                    None => return Err(Fail::Unsupported("item search was not packed")),
                    Some(Search::Error) => {
                        return Err(Fail::Lua("FindModifierSubstring raised an error"));
                    }
                    Some(found) => (*found == Search::Yes) == neg,
                };
            }
            if t.rarity.truthy() {
                rejected |= item.rarity.same(t.rarity) == neg;
            }
            if t.corrupted.truthy() {
                rejected |= item.corrupted.same(t.corrupted) == neg;
            }
        }
        Ok(!rejected && (neg || !items.is_empty()))
    }

    fn socketed_in(&self, bits: u32, t: &SocketTag) -> Eval<bool> {
        let slot_type = bits & SLOT_TYPE != 0;
        let neg = bits & NEG != 0;
        let gem = t.keyword.is_some() || t.color.truthy();
        if !self.has_cfg() || !t.slot_name.truthy() && !gem && !slot_type {
            return Ok(false);
        }
        if slot_type && !gem && matches!(t.sockets, Sockets::Absent) {
            // slotType alone reads no cfg field.
            return Ok(!neg);
        }
        let Some(cfg) = self.cfg()? else {
            return Ok(false);
        };
        // With neg, every selector has to fail.
        let mut passes = true;
        if slot_type {
            passes &= !neg;
        } else if t.slot_name.truthy() {
            passes &= t.slot_name.same(cfg.slot_name) != neg;
        }
        if let Some(keyword) = &t.keyword {
            let found = match &cfg.gem {
                Some(gem) => self.gem_is_type(gem, keyword)?,
                None => false,
            };
            passes &= found != neg;
        } else if t.color.truthy() && !matches!(t.sockets, Sockets::All) {
            passes &= t.color.same(cfg.socket_color) != neg;
        }
        let color = match t.color {
            Value::Str(color) => &*self.text(color).bytes,
            _ => &[],
        };
        let count = match color {
            b"R" => cfg.strength_gems,
            b"G" => cfg.dexterity_gems,
            b"B" => cfg.intelligence_gems,
            _ => Value::Nil,
        };
        let count = count.or(Value::ZERO);
        match &t.sockets {
            Sockets::Absent => {}
            Sockets::All => {
                let total = self.number(cfg.intelligence_gems.or(Value::ZERO))?
                    + self.number(cfg.dexterity_gems.or(Value::ZERO))?
                    + self.number(cfg.strength_gems.or(Value::ZERO))?;
                passes &= (Value::Num(total).same(count) && total > 0.0) != neg;
            }
            Sockets::List(list) if cfg.socket_num.truthy() => {
                passes &= list.iter().any(|v| v.same(cfg.socket_num)) != neg;
            }
            Sockets::Number(n) => passes &= self.less(count, *n)? != neg,
            Sockets::List(_) | Sockets::Other => return Ok(false),
        }
        Ok(passes)
    }
    /// calcLib.gemIsType without transfigured gems.
    fn gem_is_type(&self, gem: &Gem, keyword: &Keyword) -> Eval<bool> {
        let kind = &*self.text(keyword.text).bytes;
        let tag = |i: usize| -> Eval<bool> {
            let tags = gem.data_tags.as_ref().ok_or(INDEX_NIL)?;
            Ok(tags[keyword.probes[i] as usize].truthy())
        };
        let active = matches!(kind, b"active skill" | b"grants_active_skill" | b"skill");
        if kind == b"all"
            || kind == b"corrupted" && gem.corrupted.truthy()
            || kind == b"elemental" && (tag(GEM_FIRE)? || tag(GEM_COLD)? || tag(GEM_LIGHTNING)?)
            || kind == b"aoe" && tag(GEM_AREA)?
            || kind == b"trap or mine" && (tag(GEM_TRAP)? || tag(GEM_MINE)?)
            || active && tag(GEM_ACTIVE)? && !tag(GEM_SUPPORT)?
            || kind == b"non-vaal" && !tag(GEM_VAAL)?
        {
            return Ok(true);
        }
        let name = self.bytes(gem.name)?.to_ascii_lowercase();
        if kind == name || name.strip_prefix(b"vaal ") == Some(kind) {
            return Ok(true);
        }
        Ok(!active && tag(GEM_KEYWORD)?)
    }

    fn skill_name(&self, bits: u32, names: &OneOrMany<(Value, Value)>) -> Eval<bool> {
        let summon = bits & SUMMON != 0;
        let cfg = self.cfg()?;
        if bits & TRANSFIGURED != 0 {
            // An unknown skill compares as "", which is no gem's id.
            let wanted = cfg.map_or(Value::Nil, |c| {
                if summon {
                    c.summon_game_id
                } else {
                    c.skill_game_id
                }
            });
            let mut ids = names.all().iter().filter(|(name, _)| name.truthy());
            return Ok(wanted.truthy() && ids.any(|(_, id)| id.same(wanted)));
        }
        let wanted = cfg.map_or(Value::Nil, |c| {
            if summon {
                c.summon_lower
            } else {
                c.skill_lower
            }
        });
        let wanted = if wanted.truthy() {
            self.bytes(wanted)?
        } else {
            &[]
        };
        for &(name, _) in names.all() {
            let name = self.bytes(name)?;
            let found = if bits & PARTIAL != 0 {
                name.is_empty() || wanted.windows(name.len()).any(|part| part == name)
            } else {
                name == wanted
            };
            if found {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn monster_tag(&self, tags: &[Value], names: &OneOrMany<Value>) -> Eval<bool> {
        for &tag in tags {
            let tag = self.bytes(tag)?;
            for &name in names.all() {
                if matches!(names, OneOrMany::One(_)) && !name.truthy() {
                    continue;
                }
                if self.bytes(name)?.eq_ignore_ascii_case(tag) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn run(&mut self, query: &'a Query, out: &mut Rows) -> Eval<()> {
        let (ctx, kind, names) = (query.store, query.kind, &query.names);
        let method = query.method();
        let value = match method {
            0 => Value::Num(self.sum(ctx, ctx, kind, names)?),
            1 => Value::Num(self.more(ctx, ctx, names)?),
            2 => self.flag(ctx, names)?,
            3 => self.first(ctx, OVERRIDE, names)?,
            4 => return self.list(ctx, names, out),
            5 => return self.tabulate(ctx, kind, names, out),
            6 => self.max(ctx, names)?,
            7 => self.has_mod(ctx, kind, names)?,
            8 => self.sum_signed(ctx, kind, names.list[0], true)?,
            9 => self.sum_signed(ctx, kind, names.list[0], false)?,
            10 => self.get_condition(ctx, &query.var, query.no_mod)?,
            11 => self.get_multiplier(Some(ctx), &query.var, query.no_mod)?,
            12 => self.get_stat(Some(ctx), &query.stat)?,
            13 => {
                let row = query.arena.rows.first().ok_or(INDEX_NIL)?;
                if row.bits & ROW_UNSUPPORTED != 0 {
                    return Err(Fail::Unsupported(ROW));
                }
                out.extend(self.eval_row(ctx, row, None)?.map(|value| (value, NONE)));
                return Ok(());
            }
            _ => return Err(Fail::Unsupported("unknown query method")),
        };
        // Flag and Override return no value at all, not nil.
        if value.truthy() || !matches!(method, 2 | 3) {
            out.push((value, NONE));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// C interface

pub(crate) const OK: i32 = 0;
const LUA_ERROR: i32 = 1;
const SOURCE_ERROR: i32 = 2;
const UNSUPPORTED: i32 = 3;
pub(crate) const MALFORMED: i32 = 4;
const PANIC: i32 = 5;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StoreValue {
    number: f64,
    kind: u32,
    id: u32,
    /// Modifier of a Tabulate row, or the live tag of a divVar
    row: u32,
    padding: u32,
}

impl From<&(Value, u32)> for StoreValue {
    fn from(&(value, row): &(Value, u32)) -> StoreValue {
        let (kind, id, number) = match value {
            Value::Nil => (0, 0, 0.0),
            Value::False => (1, 0, 0.0),
            Value::True => (2, 0, 0.0),
            Value::Num(x) => (3, 0, x),
            Value::Str(sym) => (4, sym, 0.0),
            Value::Ref(id) => (5, id, 0.0),
            Value::Scaled(id, x) => (6, id, x),
        };
        StoreValue {
            number,
            kind,
            id,
            row,
            padding: 0,
        }
    }
}

/// Arrays belong to the handle and stay valid until its next call. `reason` is
/// static text.
#[repr(C)]
pub struct StoreReply {
    values: *const StoreValue,
    count: usize,
    divs: *const StoreValue,
    div_count: usize,
    reason: *const u8,
    reason_len: usize,
    /// Modifier that raised a source error
    row: u32,
    padding: u32,
}

impl StoreReply {
    pub(crate) fn new(reason: &'static str) -> StoreReply {
        StoreReply {
            values: std::ptr::null(),
            count: 0,
            divs: std::ptr::null(),
            div_count: 0,
            reason: reason.as_ptr(),
            reason_len: reason.len(),
            row: NONE,
            padding: 0,
        }
    }
}

pub struct StoreHandle {
    pub(crate) base: Snapshot,
    pub(crate) over: Overlay,
    values: Vec<StoreValue>,
    divs: Vec<StoreValue>,
    /// For the checks of the typed calls
    pub(crate) typed: Option<Box<Typed>>,
}

impl StoreHandle {
    fn load(data: &[u8]) -> Load<StoreHandle> {
        let base = Snapshot::load(data)?;
        Ok(StoreHandle {
            over: Overlay::new(&base),
            base,
            values: Vec::new(),
            divs: Vec::new(),
            typed: None,
        })
    }
    pub(crate) fn query(&mut self, data: &[u8]) -> (i32, StoreReply) {
        let query = match Query::load(data, &self.base, &self.over) {
            Ok(query) => query,
            Err(reason) => return (MALFORMED, StoreReply::new(reason)),
        };
        let view = View {
            base: &self.base,
            over: &self.over,
        };
        let mut engine = Engine::new(view, query.cfg.as_ref(), &query.arena.strings, None);
        let mut out = Rows::new();
        let result = engine.run(&query, &mut out);
        let divs = engine.divs;
        self.reply(result, out, divs)
    }
    pub(crate) fn reply(
        &mut self,
        result: Eval<()>,
        mut out: Rows,
        divs: Rows,
    ) -> (i32, StoreReply) {
        let (code, mut reply) = match result {
            Ok(()) => (OK, StoreReply::new("")),
            Err(Fail::Lua(reason)) => (LUA_ERROR, StoreReply::new(reason)),
            Err(Fail::Unsupported(reason)) => (UNSUPPORTED, StoreReply::new(reason)),
            Err(Fail::Source(row)) => {
                let reply = StoreReply::new("Modifier is missing its source.");
                (SOURCE_ERROR, StoreReply { row, ..reply })
            }
        };
        if code != OK {
            out.clear();
        }
        self.divs = divs.iter().map(StoreValue::from).collect();
        self.values = out.iter().map(StoreValue::from).collect();
        (reply.values, reply.count) = (self.values.as_ptr(), self.values.len());
        (reply.divs, reply.div_count) = (self.divs.as_ptr(), self.divs.len());
        (code, reply)
    }
}

/// Runs `body` without letting a panic unwind into Lua.
pub(crate) fn guarded(body: impl FnOnce() -> (i32, StoreReply)) -> (i32, StoreReply) {
    catch_unwind(AssertUnwindSafe(body))
        .unwrap_or_else(|_| (PANIC, StoreReply::new("native store panicked")))
}

/// # Safety
/// `data` points to `len` readable bytes, or is null.
pub(crate) unsafe fn bytes<'a>(data: *const u8, len: usize) -> &'a [u8] {
    if data.is_null() {
        return &[];
    }
    // SAFETY: the caller guarantees `len` readable bytes for this call, and
    // every user copies what it keeps.
    unsafe { std::slice::from_raw_parts(data, len) }
}

/// Loads a snapshot. On success `*out` owns it until pob_store_free.
///
/// # Safety
/// `data` is null or has `len` readable bytes. `out` and `reply` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_store_load(
    data: *const u8,
    len: usize,
    out: &mut *mut StoreHandle,
    reply: &mut StoreReply,
) -> i32 {
    *out = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let data = unsafe { bytes(data, len) };
    let (code, result) = guarded(|| match StoreHandle::load(data) {
        Ok(handle) => {
            *out = Box::into_raw(Box::new(handle));
            (OK, StoreReply::new(""))
        }
        Err(reason) => (MALFORMED, StoreReply::new(reason)),
    });
    *reply = result;
    code
}

/// Adds rows and writes of one candidate, or changes nothing if it fails.
///
/// # Safety
/// `handle` comes from pob_store_load and no other call uses it. `data` is null
/// or has `len` readable bytes. `reply` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_store_apply(
    handle: &mut StoreHandle,
    data: *const u8,
    len: usize,
    reply: &mut StoreReply,
) -> i32 {
    // SAFETY: forwarded from the caller.
    let data = unsafe { bytes(data, len) };
    let StoreHandle { base, over, .. } = handle;
    let (code, result) = guarded(|| match over.apply(base, data) {
        Ok(()) => (OK, StoreReply::new("")),
        Err(Refused::Malformed(reason)) => (MALFORMED, StoreReply::new(reason)),
        Err(Refused::Unsupported(reason)) => (UNSUPPORTED, StoreReply::new(reason)),
    });
    if code == PANIC {
        *over = Overlay::new(base);
    }
    *reply = result;
    code
}

/// Drops every change made by pob_store_apply.
#[unsafe(no_mangle)]
pub extern "C" fn pob_store_reset(handle: &mut StoreHandle) {
    handle.over.reset(&handle.base);
}

/// # Safety
/// As for pob_store_apply.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_store_query(
    handle: &mut StoreHandle,
    data: *const u8,
    len: usize,
    reply: &mut StoreReply,
) -> i32 {
    // SAFETY: forwarded from the caller.
    let data = unsafe { bytes(data, len) };
    let (code, result) = guarded(|| handle.query(data));
    *reply = result;
    code
}

/// Copies up to `capacity` modifier ids of a ModList in list order, or of one
/// name's bucket if `name` is not NONE. Returns the full count.
///
/// # Safety
/// `out` is null or has room for `capacity` ids.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_store_rows(
    handle: &StoreHandle,
    store: u32,
    name: u32,
    out: *mut u32,
    capacity: usize,
) -> usize {
    let StoreHandle { base, over, .. } = handle;
    let Some(origin) = base.stores.get(store as usize) else {
        return 0;
    };
    let rows = if name == NONE {
        let changed = over.stores[store as usize].flat.as_deref();
        changed.unwrap_or(&origin.flat)
    } else {
        View { base, over }.rows(store, name)
    };
    if !out.is_null() {
        // SAFETY: the caller provides `capacity` writable ids, and `rows` is
        // the handle's own memory, so the ranges cannot overlap.
        unsafe { std::ptr::copy_nonoverlapping(rows.as_ptr(), out, rows.len().min(capacity)) };
    }
    rows.len()
}

/// # Safety
/// `handle` is null or comes from pob_store_load and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_store_free(handle: *mut StoreHandle) {
    if !handle.is_null() {
        // SAFETY: the pointer came from Box::into_raw and is released once.
        drop(unsafe { Box::from_raw(handle) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::cfg::{CfgId, CondId, Parent};
    use crate::calc::names::{Attribute, Name, condition, multiplier, name, source};
    use crate::calc::query::{Binding, Calc, Db, FrameId, From, Mod, Tags};
    use crate::calc::{Refuse, Step};

    /// One ModDB holding Str BASE 5, with an actor that has no output.
    fn header(magic: u32, words: &[u32]) -> Vec<u8> {
        let len = 12 + words.len() as u32 * 4;
        let head = [magic, VERSION, len];
        let words = head.iter().chain(words);
        words.flat_map(|word| word.to_le_bytes()).collect()
    }
    fn text(out: &mut Vec<u32>, text: &[u8]) {
        out.extend([text.len() as u32, 0]);
        for part in text.chunks(4) {
            let mut word = [0; 4];
            word[..part.len()].copy_from_slice(part);
            out.push(u32::from_le_bytes(word));
        }
    }
    fn number(out: &mut Vec<u32>, x: f64) {
        let bits = x.to_bits();
        out.extend([bits as u32, (bits >> 32) as u32]);
    }
    fn row(out: &mut Vec<u32>, name: u32, value: f64) {
        out.extend([name, BASE, 0, 3]);
        number(out, value);
        out.push(0);
        number(out, 0.0);
        number(out, 0.0);
        out.extend([NONE, NONE, 0]);
    }
    const COUNTS: [u32; 13] = [11, 0, 1, 1, 1, 0, 4, 0, 0, 0, 0, 0, 0];
    const STR: u32 = 10;

    fn snapshot(bucket_row: u32) -> Vec<u8> {
        let mut out = COUNTS.to_vec();
        number(&mut out, 1073741824.0);
        for name in FIXED {
            text(&mut out, name);
        }
        text(&mut out, b"Str");
        row(&mut out, STR, 5.0);
        // ModDB, no parent, actor 0, empty tables, one bucket
        out.extend([0, NONE, 0, 1, 0, 1, 0, 1, STR, 1, bucket_row]);
        // Actor: store 0, four links, nothing else, then no searches and cfgs
        out.extend([0, NONE, NONE, NONE, NONE, 0, 0, 1, 0, 0, 0, 0]);
        header(SNAPSHOT_MAGIC, &out)
    }
    fn stat_total(handle: &mut StoreHandle) -> f64 {
        let counts = &handle.over.counts;
        let mut out = COUNTS.to_vec();
        out[2] = counts.rows;
        // Sum, store 0, BASE, no noMod, one name, no var, stat or cfg
        out.extend([0, 0, BASE, 0, 1, STR, 0, 0, 0]);
        let (code, _) = handle.query(&header(QUERY_MAGIC, &out));
        assert_eq!((code, handle.values.len()), (OK, 1));
        handle.values[0].number
    }
    fn reason(data: &[u8]) -> &'static str {
        StoreHandle::load(data).err().expect("buffer was accepted")
    }

    #[test]
    fn rejects_malformed_buffers() {
        let good = snapshot(0);
        assert!(StoreHandle::load(&good).is_ok());
        for len in 0..good.len() {
            let mut cut = good[..len].to_vec();
            assert!(StoreHandle::load(&cut).is_err(), "{len} bytes");
            // Also with a header that agrees with the shorter length.
            if len >= 12 {
                cut[8..12].copy_from_slice(&(len as u32).to_le_bytes());
                assert!(StoreHandle::load(&cut).is_err(), "{len} bytes, fixed");
            }
        }
        let mut version = good.clone();
        version[4] += 1;
        assert_eq!(reason(&version), "buffer has an unsupported version");
        assert_eq!(reason(&snapshot(1)), "index out of range");
        // No single damaged word may panic.
        for at in (12..good.len()).step_by(4) {
            for word in [0, 1, 2, 7, 1 << 31, NONE] {
                let mut bad = good.clone();
                bad[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
                if let Ok(mut handle) = StoreHandle::load(&bad) {
                    let mut query = COUNTS.to_vec();
                    query.extend([0, 0, BASE, 0, 1, STR, 0, 0, 0]);
                    handle.query(&header(QUERY_MAGIC, &query));
                }
            }
        }
    }

    #[test]
    fn reset_restores_the_base() {
        let mut handle = StoreHandle::load(&snapshot(0)).expect("valid buffer");
        assert_eq!(stat_total(&mut handle), 5.0);
        for _ in 0..2 {
            let mut out = COUNTS.to_vec();
            out.extend(COUNTS);
            out[13 + 2] = 3;
            row(&mut out, STR, 7.0);
            row(&mut out, STR, 1.0);
            // Append row 1, then replace the first equal row with row 2.
            out.extend([2, 0, 0, 1, 1, 0, 2]);
            let data = header(OVERLAY_MAGIC, &out);
            let StoreHandle { base, over, .. } = &mut handle;
            over.apply(base, &data).expect("valid overlay");
            assert_eq!(stat_total(&mut handle), 8.0);
            assert_eq!(*handle.base.stores[0].buckets[0].rows, [0]);
            pob_store_reset(&mut handle);
            assert_eq!(stat_total(&mut handle), 5.0);
        }
    }

    /// The small snapshot for the typed calls: output.Life is 50 and Str has
    /// 2 INC per 10 Life, 30 INC with FullLife and 4 INC per Level up to 12.
    fn typed_base() -> (Snapshot, Binding) {
        let mut base = Snapshot::load(&snapshot(0)).expect("valid buffer");
        let binding = Binding::install(&mut base);
        let scale = |vars, stats, factor| Scale {
            actor: None,
            limit_actor: None,
            vars,
            stats,
            factor: Value::Num(factor),
            factor_var: NIL_VAR,
            limit: Value::Num(12.0),
            limit_var: NIL_VAR,
            base: Value::Nil,
            live: 0,
        };
        let life = OneOrMany::One(Stat::of(field::LIFE));
        let level = OneOrMany::One(*binding.multiplier(multiplier::LEVEL));
        let full = OneOrMany::One(*binding.condition(condition::FULL_LIFE));
        let none = || OneOrMany::Many(Box::default());
        let bodies = [
            (2.0, Body::PerStat(Box::new(scale(none(), life, 10.0)))),
            (30.0, Body::Condition(full)),
            (
                4.0,
                Body::Multiplier(Box::new(scale(level, OneOrMany::Many(Box::default()), 1.0))),
            ),
        ];
        let mut ids = vec![];
        for (value, body) in bodies {
            ids.push(base.counts.rows);
            base.counts.rows += 1;
            base.arena.rows.push(Row {
                name: STR,
                kind: INC,
                bits: 0,
                value: Value::Num(value),
                inner: Value::Nil,
                flags: 0,
                keywords: 0,
                source: None,
                precision: None,
                tags: [Tag {
                    bits: LIMIT_TOTAL,
                    global: None,
                    body,
                }]
                .into(),
            });
        }
        base.stores[0].buckets[0].rows.extend(ids);
        base.stores[0].entries[STR as usize].0 |= kind_bit(INC) << 16;
        let mut output = Frame::new(&[], &[]);
        output.set(field::LIFE, Value::Num(50.0));
        base.actors[0].output = Some(output);
        let skill = |name, reserved| Skill {
            mana: SkillState::Candidate,
            buff_name: Value::Str(name),
            mana_reserved: reserved,
            life: SkillState::No,
        };
        let skills = [
            skill(STR, Some(Value::Num(10.0))),
            skill(BASE, Some(Value::Num(20.0))),
            skill(INC, None),
        ];
        base.actors[0].skills = Some(skills.into());
        (base, binding)
    }
    const NIL_VAR: Var = Var {
        kind: KeyKind::Nil,
        sym: NONE,
        name: NONE,
        added: NONE,
        probe: NONE,
    };
    const DB: Db = Db(0);
    const OUTPUT: FrameId = FrameId(0);

    fn calc<'a>(base: &'a Snapshot, binding: &'a Binding, over: &'a mut Overlay) -> Calc<'a> {
        Calc {
            base,
            over,
            binding,
            reads: None,
        }
    }
    fn strength(calc: &Calc, cfg: Option<CfgId>) -> f64 {
        calc.sum(DB, INC, cfg, &[name::ATTRIBUTE[Attribute::Str]])
            .expect("a number")
    }

    #[test]
    fn tags_see_what_the_calculation_wrote() {
        let (base, binding) = typed_base();
        let mut over = Overlay::new(&base);
        let mut calc = calc(&base, &binding, &mut over);
        assert_eq!(strength(&calc, None), 10.0);
        calc.set_out(OUTPUT, field::LIFE, 30.0)
            .expect("an output table");
        assert_eq!(strength(&calc, None), 6.0);
        calc.set_condition(DB, condition::FULL_LIFE, true)
            .expect("a table");
        calc.set_multiplier(DB, multiplier::LEVEL, 2.0)
            .expect("a table");
        assert_eq!(strength(&calc, None), 44.0);
        calc.set_out(OUTPUT, field::LIFE, Value::Nil)
            .expect("an output table");
        assert_eq!(strength(&calc, None), 38.0);
        calc.over.reset(&base);
        assert_eq!(strength(&calc, None), 10.0);
    }

    /// A cfg and its condition table that belong to the base
    fn base_cfg(calc: &mut Calc) -> (CfgId, CondId) {
        let own = [(condition::FULL_LIFE, Value::False)];
        let conds = calc.add_cfg_conditions(&own, Parent::None).expect("bound");
        let cfg = calc.over.cfgs.add(Cfg {
            skill_cond: Some(Conds::Table(conds)),
            skill_name: Value::Str(STR),
            ..Cfg::default()
        });
        calc.over.cfgs.keep();
        (cfg, conds)
    }

    /// Writes through every kind of table and returns all answers as bits.
    fn candidate(calc: &mut Calc, base: (CfgId, CondId), seed: f64) -> Step<Vec<u64>> {
        let life = name::RESOURCE[Resource::Life];
        let strength_name = name::ATTRIBUTE[Attribute::Str];
        calc.set_out(OUTPUT, field::LIFE, 40.0 * seed)?;
        calc.set_out(OUTPUT, field::ATTRIBUTE[Attribute::Dex], seed > 1.0)?;
        calc.set_out(OUTPUT, Field::symbol(BASE), seed)?;
        calc.set_condition(DB, condition::FULL_LIFE, seed < 2.0)?;
        calc.set_multiplier(DB, multiplier::LEVEL, seed)?;
        let mut out = vec![strength(calc, None).to_bits()];
        // What an earlier candidate left in the base cfg would show here.
        let (cfg, conds) = base;
        calc.set_out(OUTPUT, field::MANA, 1000.0)?;
        let reserved = field::RESERVED_PERCENT[Resource::Mana];
        out.push(calc.get_stat(DB, reserved, Some(cfg))?.num()?.to_bits());
        out.push(strength(calc, Some(cfg)).to_bits());
        let shared = calc.over.cfgs.copy(cfg);
        let full = calc.binding.condition(condition::FULL_LIFE).sym;
        calc.over.cfgs.set_condition(conds, full, Value::Num(seed));
        calc.over.cfgs.edit(cfg).skill_name = Value::Str(BASE);
        calc.over.cfgs.edit(shared).flags = Some(seed as i64);
        calc.set_mana_reserved(0, 1, 100.0 * seed)?;
        for cfg in [cfg, shared] {
            out.push(calc.get_stat(DB, reserved, Some(cfg))?.num()?.to_bits());
            out.push(strength(calc, Some(cfg)).to_bits());
        }
        let new = Mod {
            tags: Tags::Converted {
                row: 3,
                multiplier: seed / 3.0,
                minion_mods: false,
            },
            ..Mod::new(strength_name, INC, 7.0 * seed, From::Text(source::STRENGTH))
        };
        let row = calc.new_mod(DB, new)?;
        out.push(strength(calc, None).to_bits());
        calc.replace_mod(DB, Mod::new(strength_name, INC, seed, From::Row(row)))?;
        out.push(strength(calc, None).to_bits());
        calc.new_mod(DB, Mod::new(life, BASE, 0.1 * seed, From::Nothing))?;
        out.push(calc.sum(DB, BASE, None, &[life, strength_name])?.to_bits());
        let hand = calc.add_frame();
        calc.set_out(hand, field::ATTRIBUTE[Attribute::Int], seed)?;
        let full = calc.add_cfg_conditions(&[(condition::FULL_LIFE, true.into())], Parent::None)?;
        let cfg = calc.over.cfgs.add(Cfg {
            skill_cond: Some(Conds::Table(full)),
            skill_stats: Some(Stats::Frame(hand.0)),
            ..Cfg::default()
        });
        let copy = calc.over.cfgs.copy(cfg);
        calc.over.cfgs.edit(copy).source = Value::Str(STR);
        out.extend([strength(calc, Some(cfg)), strength(calc, Some(copy))].map(f64::to_bits));
        let stat = calc.get_stat(DB, field::ATTRIBUTE[Attribute::Int], Some(cfg))?;
        out.push(stat.num()?.to_bits());
        out.extend(calc.over.state(calc.base));
        Ok(out)
    }

    #[test]
    fn a_candidate_repeats_after_another_one() {
        let (base, binding) = typed_base();
        let mut over = Overlay::new(&base);
        let cfg = base_cfg(&mut calc(&base, &binding, &mut over));
        let loaded = over.state(&base);
        let mut run = |seed| {
            let result = candidate(&mut calc(&base, &binding, &mut over), cfg, seed);
            over.reset(&base);
            assert_eq!(over.state(&base), loaded, "reset after {seed}");
            result.expect("a candidate that Lua accepts")
        };
        let first = run(1.0);
        let other = run(2.5);
        assert_ne!(first, other);
        assert_eq!(first, run(1.0));
        assert_eq!(other, run(2.5));
    }

    /// Each change alone must show, or the test above could miss a leak.
    #[test]
    fn state_shows_every_kind_of_write() {
        let (base, binding) = typed_base();
        let mut over = Overlay::new(&base);
        let (cfg, conds) = base_cfg(&mut calc(&base, &binding, &mut over));
        let plain = Mod::new(name::LIFE, BASE, 1.0, From::Nothing);
        let tagged = |multiplier| Mod {
            tags: Tags::Converted {
                row: 3,
                multiplier,
                minion_mods: false,
            },
            ..plain
        };
        let mods = [
            plain,
            Mod { flags: 1, ..plain },
            Mod {
                keywords: 1,
                ..plain
            },
            Mod {
                source: From::Text(source::STRENGTH),
                ..plain
            },
            Mod {
                kind: MORE,
                ..plain
            },
            tagged(1.0),
            tagged(0.5),
        ];
        let mut binding = binding;
        binding.set_precision(HashMap::from([(binding.name(name::LIFE), 1)]));
        type Write<'a> = Box<dyn Fn(&mut Calc) + 'a>;
        let mut writes: Vec<Write> = vec![
            Box::new(|_| {}),
            Box::new(|c| c.over.cfgs.edit(cfg).flags = Some(1)),
            Box::new(|c| c.over.cfgs.edit(cfg).skill_dist = Value::ZERO),
            Box::new(|c| c.over.cfgs.set_condition(conds, STR, Value::True)),
            Box::new(|c| c.set_mana_reserved(0, 0, 1.0).expect("a skill")),
            Box::new(|c| c.set_mana_reserved(0, 1, 1.0).expect("a skill")),
            Box::new(|c| c.set_mana_reserved(0, 1, 2.0).expect("a skill")),
            Box::new(|c| c.set_out(OUTPUT, field::MANA, -0.0).expect("a table")),
            Box::new(|c| c.set_out(OUTPUT, field::MANA, 0.0).expect("a table")),
        ];
        for new in mods {
            writes.push(Box::new(move |c| {
                c.new_mod(DB, new).expect("a valid modifier");
            }));
        }
        let mut states: Vec<Vec<u64>> = vec![];
        for write in &writes {
            write(&mut calc(&base, &binding, &mut over));
            let state = over.state(&base);
            let same = states.iter().position(|other| *other == state);
            assert_eq!(same, None, "write {}", states.len());
            states.push(state);
            over.reset(&base);
            assert_eq!(over.state(&base), states[0]);
        }
    }

    #[test]
    fn the_last_reservation_counts() {
        let (base, binding) = typed_base();
        let mut over = Overlay::new(&base);
        let mut calc = calc(&base, &binding, &mut over);
        let (cfg, _) = base_cfg(&mut calc);
        let percent = |calc: &mut Calc| {
            calc.set_out(OUTPUT, field::MANA, 200.0).expect("a table");
            let stat = field::RESERVED_PERCENT[Resource::Mana];
            let value = calc.get_stat(DB, stat, Some(cfg));
            value.and_then(Value::num).expect("a number")
        };
        assert_eq!(percent(&mut calc), 5.0);
        for (skill, value) in [(0, 40.0), (1, 60.0), (0, 80.0), (1, 100.0)] {
            calc.set_mana_reserved(0, skill, value).expect("a skill");
        }
        assert_eq!(percent(&mut calc), 40.0);
        // No skillData, and no such skill
        assert!(calc.set_mana_reserved(0, 2, 1.0).is_err());
        assert!(calc.set_mana_reserved(0, 3, 1.0).is_err());
        calc.over.reset(&base);
        assert_eq!(percent(&mut calc), 5.0);
    }

    #[test]
    fn converts_only_limits_that_it_reads() {
        let (base, _) = typed_base();
        let tag = |body, bits| Tag {
            bits,
            global: None,
            body,
        };
        let limit = || Body::Limit(Value::Num(5.0), NIL_VAR);
        assert!(tag(limit(), 0).converted(0.5, false).is_ok());
        for body in [limit(), Body::Inert, Body::SkillId(Value::Nil)] {
            assert!(tag(body, LIMIT_TOTAL).converted(0.5, false).is_err());
        }
        let copy = base.arena.rows[1].tags[0].converted(0.5, false);
        let Ok(Tag {
            body: Body::PerStat(scale),
            ..
        }) = copy
        else {
            panic!("a PerStat tag");
        };
        assert!(scale.limit.same(Value::Num(6.0)));
    }

    #[test]
    fn conditions_of_a_cfg_chain() {
        let mut cfgs = Cfgs::default();
        let base = cfgs.add_conditions(&[(1, Value::True), (2, Value::True)], Parent::None);
        let other = cfgs.add_conditions(&[(3, Value::Num(0.0)), (4, Value::False)], Parent::None);
        let child = cfgs.add_conditions(&[(2, Value::False)], Parent::Table(base));
        let either = cfgs.add_conditions(&[], Parent::Either(child, other));
        cfgs.keep();
        let has = |cfgs: &Cfgs, table, sym| cfgs.condition(table, sym);
        assert!(has(&cfgs, child, 1).same(Value::True));
        // false in the table itself hides the parent, and `or` goes past it.
        assert!(has(&cfgs, child, 2).same(Value::False));
        assert!(has(&cfgs, either, 2).same(Value::Nil));
        assert!(has(&cfgs, either, 3).same(Value::ZERO));
        assert!(has(&cfgs, either, 4).same(Value::False));
        cfgs.set_condition(base, 5, Value::True);
        assert!(has(&cfgs, either, 5).same(Value::True));
        cfgs.reset();
        assert!(has(&cfgs, either, 5).same(Value::Nil));
    }

    #[test]
    fn marks_reads_in_tags_and_of_absent_names() {
        let (base, binding) = typed_base();
        let mut over = Overlay::new(&base);
        let reads = Reads::new(&base);
        let mut calc = calc(&base, &binding, &mut over);
        calc.reads = Some(&reads);
        strength(&calc, None);
        let empty = calc.flag(DB, None, &[name::CHAOS_INOCULATION, Name::NIL]);
        // Lua's Flag returns nothing, which an output stores as nil.
        assert!(matches!(empty, Ok(Value::Nil)));
        let level = binding.multiplier(multiplier::LEVEL);
        let full = binding.condition(condition::FULL_LIFE);
        for sym in [
            STR,
            level.name,
            full.name,
            binding.name(name::CHAOS_INOCULATION),
        ] {
            assert!(reads.names.has(sym as usize), "name {sym}");
        }
        assert!(reads.outputs.has(field::LIFE.index()));
        assert!(reads.conditions.has(full.sym as usize));
        assert!(reads.multipliers.has(level.sym as usize));
        assert!(!reads.outputs.has(field::MANA.index()));
        assert!(!reads.names.has(binding.name(name::DEVOTION) as usize));
        let _ = calc.out(OUTPUT, field::MANA);
        assert!(reads.outputs.has(field::MANA.index()));
    }

    /// Of a query that finds nothing, every name is marked, and a ninth is an error.
    #[test]
    fn queries_that_find_nothing() {
        let (base, binding) = typed_base();
        // Str has rows of another type only.
        let str_name = name::ATTRIBUTE[Attribute::Str];
        let names = [name::DEVOTION, str_name, name::CHAOS_INOCULATION];
        type Read = fn(&Calc, &[Name]) -> bool;
        let methods: [Read; 5] = [
            |c, names| c.sum(DB, MORE, None, names).is_ok_and(|sum| sum == 0.0),
            |c, names| c.more(DB, None, names).is_ok_and(|more| more == 1.0),
            |c, names| matches!(c.flag(DB, None, names), Ok(Value::Nil)),
            |c, names| matches!(c.override_(DB, None, names), Ok(Value::Nil)),
            |c, names| matches!(c.max(DB, None, names), Ok(Value::Nil)),
        ];
        for (at, method) in methods.into_iter().enumerate() {
            let mut over = Overlay::new(&base);
            let reads = Reads::new(&base);
            let mut calc = calc(&base, &binding, &mut over);
            calc.reads = Some(&reads);
            assert!(method(&calc, &names), "method {at}");
            for name in names {
                assert!(reads.names.has(binding.name(name) as usize), "{at}");
            }
            assert!(method(&calc, &[name::DEVOTION; MAX_NAMES]), "{at}");
            assert!(!method(&calc, &[name::DEVOTION; MAX_NAMES + 1]), "{at}");
        }
    }

    /// Without install(), a constant that the snapshot lacks has no bit.
    #[test]
    fn marks_everything_for_an_unbound_constant() {
        let base = Snapshot::load(&snapshot(0)).expect("valid buffer");
        let binding = Binding::find(&base);
        let mut over = Overlay::new(&base);
        let absent = |read: &dyn Fn(&Calc)| {
            let reads = Reads::new(&base);
            let mut calc = calc(&base, &binding, &mut over);
            calc.reads = Some(&reads);
            read(&calc);
            let marks = [&reads.names, &reads.conditions, &reads.multipliers];
            marks.map(|marks| marks.has(BASE as usize))
        };
        let mut absent = absent;
        let sum = |c: &Calc, name| {
            let _ = c.sum(DB, BASE, None, &[name]);
        };
        let str_name = name::ATTRIBUTE[Attribute::Str];
        assert_eq!(absent(&|c| sum(c, str_name)), [false; 3]);
        assert_eq!(absent(&|c| sum(c, Name::NIL)), [false; 3]);
        assert_eq!(absent(&|c| sum(c, name::DEVOTION)), [true, false, false]);
        let read = |c: &Calc| {
            let _ = c.condition(DB, condition::FULL_LIFE);
        };
        assert_eq!(absent(&read), [false, true, false]);
        let read = |c: &Calc| {
            let _ = c.multiplier(DB, multiplier::LEVEL);
        };
        assert_eq!(absent(&read), [false, false, true]);
        let read = |c: &Calc| {
            let _ = c.get_condition(DB, condition::FULL_LIFE, None, false);
        };
        assert_eq!(absent(&read), [true, true, false]);
    }

    #[test]
    fn refuses_what_it_cannot_write() {
        let (base, mut binding) = typed_base();
        let mut over = Overlay::new(&base);
        let more = Mod::new(name::LIFE, MORE, 5.0, From::Nothing);
        let mut first = calc(&base, &binding, &mut over);
        assert!(matches!(
            first.new_mod(DB, more),
            Err(Refuse::Unsupported(_))
        ));
        assert!(matches!(
            first.num(OUTPUT, field::MANA),
            Err(Refuse::NilArithmetic)
        ));
        // Without install() a constant may have no symbol.
        let life = binding.name(name::LIFE);
        let found = Binding::find(&Snapshot::load(&snapshot(0)).expect("valid buffer"));
        let mut other = calc(&base, &found, &mut over);
        let dex = name::ATTRIBUTE[Attribute::Dex];
        assert!(
            other
                .new_mod(DB, Mod::new(dex, BASE, 1.0, From::Nothing))
                .is_err()
        );
        binding.set_precision(HashMap::from([(life, 1)]));
        let mut third = calc(&base, &binding, &mut over);
        third.new_mod(DB, more).expect("a precision table");
        assert_eq!(third.more(DB, None, &[name::LIFE]), Ok(1.0));
    }
}
