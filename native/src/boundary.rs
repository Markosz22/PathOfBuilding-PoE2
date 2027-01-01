//! The state in front of calcs.defence for a candidate of a ranking.
//!
//! Lua attaches one PBBD buffer per snapshot (snapshot.rs) with the state at
//! `calcs.defence` entry of the base pass: every player bucket with its rows
//! before, from and after the second node pass, the counter row positions,
//! the names that `calcs.initEnv` and `calcs.perform` read before the
//! boundary, and the nodes that need a refusal of their own. A candidate is
//! served only if no name it changes is read before the boundary. Its boundary
//! is then the base boundary with each changed player bucket spliced.
//!
//! The rows are indices into the boundary arena, a table of every row of the
//! base boundary and of the snapshot. Fresh counter rows are numbered from
//! the arena size up, one per counter code.

use std::collections::{HashMap, HashSet};

use super::delta::{Delta, Nodes};
use super::{
    Counter, Load, MALFORMED, NONE, OK, PANIC, Reader, Scratch, Snapshot, Store, StoreReply,
    pob_store_load, pob_store_rows,
};
use crate::calc::perform::charges::{self, ChargeStep, Charges};
use crate::calc::perform::enemy::{self, Call, Capture, EnemyMods, Refusal};
use crate::calc::perform::inputs::{Changed, Inputs, Kind, Mod, Row};
use crate::calc::perform::misc::{self, MiscStep};
use crate::resources::{ActorResult, PoolMod, PoolResult, Resource};

const MAGIC: u32 = u32::from_le_bytes(*b"PBBD");
const VERSION: u32 = 8;

// Boundary flags
/// `calcs.initEnv` ran again before the boundary (weapon-set contexts, the
/// buff stage cache, a restart).
const NESTED: u32 = 1;
/// The environment has a minion.
const MINION: u32 = 2;
/// Two base passes read different names or reached different boundaries.
const UNSTABLE: u32 = 4;
/// NativeStore could not pack the boundary stores.
const STORE_UNSUPPORTED: u32 = 8;
/// The capture ran without the read-log completeness hook and without the
/// timing-only switch: the read set lacks the hook's raw read names.
const UNHOOKED: u32 = 16;
const FLAGS: u32 = NESTED | MINION | UNSTABLE | STORE_UNSUPPORTED | UNHOOKED;

// Refusal reasons after those of snapshot.rs (0 is accepted)
const NESTED_ENV: u32 = super::REASONS as u32;
const MINION_ENV: u32 = super::REASONS as u32 + 1;
const CAPTURE_UNSTABLE: u32 = super::REASONS as u32 + 2;
pub(super) const SPECIAL_NODE: u32 = super::REASONS as u32 + 3;
pub(super) const GRANTED_SKILL: u32 = super::REASONS as u32 + 4;
pub(super) const READ_NAME: u32 = super::REASONS as u32 + 5;
/// A read name in D is read only by recomputed steps, but the recompute
/// cannot serve the candidate (sub-key says why).
const RECOMPUTE: u32 = super::REASONS as u32 + 6;
/// The read log is incomplete (UNHOOKED)
const READ_LOG: u32 = super::REASONS as u32 + 7;

/// Sub-keys of a refusal
const SUB_REORDER: u32 = 1;
const SUB_ORDER: u32 = 2;
/// The step cannot be recomputed for this build
const SUB_STEP_OFF: u32 = 3;
/// A step input row the native kernel does not model
const SUB_ROW: u32 = 4;
/// A changed written value has a reader outside the recomputed steps
const SUB_READER: u32 = 5;
/// An attribute bonus row appears or disappears
const SUB_PRESENCE: u32 = 6;
/// Chaos Inoculation changes
const SUB_CI: u32 = 7;
/// An EnemyModifier row whose value or tags the enemy step does not model
const SUB_ENEMY_ROW: u32 = 8;
/// A changed enemy bucket is read before calcs.defence
const SUB_ENEMY_READER: u32 = 9;
/// The place of a changed row in its enemy bucket is unknown
const SUB_ENEMY_ORDER: u32 = 10;
/// A branch that a step does not model, or another branch than in the base
const SUB_BRANCH: u32 = 11;

// Read sites per name (PBBD reads)
const SITE_ATTRIBUTES: u32 = 1;
const SITE_POOLS: u32 = 2;
const SITE_OTHER: u32 = 4;
/// applyEnemyModifiers of the player (CP 781 in P2 and P8)
const SITE_ENEMY: u32 = 8;
/// doActorCharges of the player (CP 1105-1259 in P8)
const SITE_CHARGES: u32 = 16;
/// The Chill, Freeze and Rage blocks of doActorMisc for the player (in P8)
const SITE_MISC: u32 = 32;
const SITES: u32 =
    SITE_ATTRIBUTES | SITE_POOLS | SITE_OTHER | SITE_ENEMY | SITE_CHARGES | SITE_MISC;
// Recompute flags
const STEP_ATTRIBUTES: u32 = 1;
const STEP_POOLS: u32 = 2;
const STEP_ENEMY: u32 = 4;
const STEP_CHARGES: u32 = 8;
const STEP_MISC: u32 = 16;
const STEPS: u32 = STEP_ATTRIBUTES | STEP_POOLS | STEP_ENEMY | STEP_CHARGES | STEP_MISC;
/// Row kinds of NativeBoundary.poolMod beyond resources.rs PoolMod kinds
const ROW_UNSUPPORTED: u32 = 255;
const ROW_SKIPPED: u32 = 254;
/// Written values, in NativeBoundary KEYS order: 7 attribute outputs, 12
/// attribute conditions, 11 pool outputs, FullLife, then the outputs and
/// multipliers of doActorCharges, then the outputs of doActorMisc.
const KEYS: usize = KEY_MISC + misc::OUTPUTS;
const KEY_CONDITIONS: usize = 7;
const KEY_POOLS: usize = 19;
const KEY_FULL_LIFE: usize = 30;
const KEY_CHARGES: usize = 31;
const KEY_MISC: usize = KEY_CHARGES + charges::VALUES;
/// Value keys of the fresh rows: the replaced attribute bonus rows (Life,
/// Accuracy, Mana), then the rows of doActorMisc
const KEY_FRESH: u32 = 100;
const FRESH_MISC: usize = 3;
const _: () = assert!(KEYS <= KEY_FRESH as usize);
/// Captured Lua values: number, false, true, nil, anything else
const LUA_NUMBER: u32 = 0;
const LUA_FALSE: u32 = 1;
const LUA_TRUE: u32 = 2;
const LUA_NIL: u32 = 3;
const LUA_OTHER: u32 = 4;
const BONUS_NAMES: [&str; 3] = ["Life", "Accuracy", "Mana"];
/// Bucket index of Life and Mana among the 21 pool names
const POOL_BONUS: [Option<usize>; 3] = [Some(3), None, Some(9)];

const COUNTER_NAMES: [&[u8]; 5] = [
    b"Multiplier:AllocatedNotable",
    b"Multiplier:AllocatedConnectedNotable",
    b"Multiplier:AllocatedMastery",
    b"Multiplier:AllocatedMasteryType",
    b"Multiplier:AllocatedLifeMastery",
];

/// Base second-pass groups, counters, granted-skill order and the order-free
/// read names whose segments do not line up.
type Base = (Groups, Vec<Counter>, Vec<u32>, Vec<u32>);

struct Bucket {
    name: u32,
    /// Rows before the second node pass
    pre: usize,
    /// Rows of the second node pass, after `pre`
    pass2: usize,
    rows: Vec<u32>,
    /// Append sequence (0 if not appended in the capture) and step of each row
    seq: Vec<u32>,
    _steps: Vec<u32>,
}

/// The rows of one bucket that a step reads: those of `spliced` (the
/// candidate's bucket) if given, else of `base`, without the rows appended
/// after the step began. `seq` is the append sequence of the last row
/// appended before the step; sequences count from 1, so a row is in the
/// step's input if its sequence is at most `seq`. Rows before and from the
/// second node pass, and rows not appended in the capture (sequence 0),
/// precede both steps. A spliced bucket ends with the base rows after the
/// second pass.
fn step_cut(base: Option<&Bucket>, spliced: Option<&[u32]>, seq: u32, out: &mut Vec<u32>) {
    out.clear();
    let Some(b) = base else {
        out.extend_from_slice(spliced.unwrap_or(&[]));
        return;
    };
    let fixed = b.pre + b.pass2;
    let before = |i: usize| b.seq[i] <= seq;
    match spliced {
        Some(rows) => {
            let post = b.rows.len() - fixed;
            let head = rows.len() - post;
            out.extend_from_slice(&rows[..head]);
            out.extend(
                (0..post)
                    .filter(|&i| before(fixed + i))
                    .map(|i| rows[head + i]),
            );
        }
        None => out.extend(
            (0..b.rows.len())
                .filter(|&i| i < fixed || before(i))
                .map(|i| b.rows[i]),
        ),
    }
}

#[derive(Clone, Copy)]
struct BoundaryCounter {
    name: u32,
    present: bool,
    /// Index in the bucket where CalcSetup appends the row
    position: usize,
    value: f64,
}

/// The attribute and pool steps: kernel context, step inputs and the
/// base results they are compared with.
struct Recompute {
    flags: u32,
    match_all: i64,
    accuracy_per_dex: f64,
    level: f64,
    low_default: f64,
    /// Append sequence at the start of the attribute and pool steps
    seq: [u32; 2],
    /// Boundary names of the 21 pool and 15 attribute inputs (NONE if absent)
    names: [u32; 36],
    /// Arena rows of the attribute bonuses in Life, Accuracy and Mana
    written: [u32; 3],
    /// Per key: boundary string and whether a reader outside its step exists
    keys: [(u32, bool); KEYS],
    /// Arena row -> (kind, value, flags, keywords, offset)
    rows: HashMap<u32, (u32, f64, i64, i64, f64)>,
    enemy: EnemyMods,
    charges: ChargeStep,
    misc: MiscStep,
    /// Captured values of the rows of doActorMisc
    lua_misc: [(u32, f64); misc::ROWS],
    /// What the first call of doActorCharges left, captured at the second
    lua_charges: Vec<(u32, f64)>,
    /// Captured Lua base values of the keys, then of the three bonus rows
    lua: [(u32, f64); KEYS + 3],
    /// Why a step was switched off at load
    off: Vec<String>,
    base_attributes: ActorResult,
    base_pools: PoolResult,
    /// Final values: CD 1533-1548 conversion inputs (FINAL_NAMES order),
    /// item amounts per resource and slot, and the captured Lua finals
    final_names: Vec<u32>,
    final_slots: [[f64; 6]; 6],
    lua_final: [f64; FINALS],
    /// Why the final values are switched off, if they are
    final_off: Option<String>,
}

/// Final values for a ranking: Life, Mana, Str, Dex, Int, TotalAttr
pub(super) const FINALS: usize = 6;
/// Per resource (Armour, Evasion, EnergyShield, Life, Mana, Ward, as in
/// CalcDefence resourceTypes): CannotBeConverted, ConvertTo x6, GainAs x6.
/// Then the base and total names and DoubleBodyArmourDefence.
const FINAL_PER_RESOURCE: usize = 13;
const FINAL_SHARED: usize = 6 * FINAL_PER_RESOURCE;
/// Indexes after FINAL_SHARED: Armour, ArmourAndEvasion, Defences, Evasion,
/// EnergyShield, Life, Mana, Ward, the six Total names, DoubleBodyArmourDefence
const FINAL_NAMES: usize = FINAL_SHARED + 15;
const RESOURCE_MODS: [&[usize]; 6] = [&[0, 1, 2], &[3, 1, 2], &[4, 2], &[5], &[6], &[7, 2]];
const RESOURCE_DEFENCE: [bool; 6] = [true, true, true, false, false, true];
/// Final refusals (pob_boundary_final)
pub(super) const FINAL_OK: u32 = 0;
const FINAL_OFF: u32 = 1;
const FINAL_ROW: u32 = 2;
const FINAL_STEPS: u32 = 3;

impl Recompute {
    /// `arena_names` gives the boundary name of every arena row.
    fn load(r: &mut Reader, texts: &[Box<[u8]>], arena_names: &[u32]) -> Load<Recompute> {
        let strings = texts.len();
        let arena = arena_names.len();
        let flags = r.u32()?;
        if flags & !STEPS != 0 {
            return Err("unknown recompute flags");
        }
        let number = |r: &mut Reader| r.u64().map(f64::from_bits);
        let match_all = number(r)?;
        let accuracy_per_dex = number(r)?;
        let level = number(r)?;
        let low_default = number(r)?;
        if match_all.fract() != 0.0 || match_all.abs() >= 9.0e15 {
            return Err("MatchAll is not an integer");
        }
        let seq = [r.u32()?, r.u32()?];
        let mut names = [NONE; 36];
        for name in &mut names {
            *name = r.index(strings)?;
        }
        let mut written = [NONE; 3];
        for w in &mut written {
            let row = r.u32()?;
            *w = if row == NONE {
                NONE
            } else if (row as usize) < arena {
                row
            } else {
                NONE - 1
            };
        }
        if r.u32()? as usize != KEYS {
            return Err("recompute key count");
        }
        let mut keys = [(NONE, false); KEYS];
        for key in &mut keys {
            let name = r.index(strings)?;
            let foreign = match r.u32()? {
                0 => false,
                1 => true,
                _ => return Err("bad reader flag"),
            };
            *key = (name, foreign);
        }
        let mut lua = [(LUA_NIL, 0.0); KEYS + 3];
        for value in &mut lua {
            let kind = r.u32()?;
            if kind > LUA_OTHER {
                return Err("bad captured value kind");
            }
            *value = (kind, number(r)?);
        }
        let n = r.count(9)?;
        let mut rows = HashMap::with_capacity(n);
        for _ in 0..n {
            let id = r.index(arena)?;
            let kind = r.u32()?;
            let value = number(r)?;
            let flags = number(r)?;
            let keywords = number(r)?;
            let offset = number(r)?;
            if flags.fract() != 0.0 || keywords.fract() != 0.0 {
                return Err("row flags are not integers");
            }
            if rows
                .insert(id, (kind, value, flags as i64, keywords as i64, offset))
                .is_some()
            {
                return Err("duplicate recompute row");
            }
        }
        let n = r.count(1)?;
        if n != FINAL_NAMES {
            return Err("final name count");
        }
        let mut final_names = Vec::with_capacity(n);
        for _ in 0..n {
            final_names.push(r.index(strings)?);
        }
        let mut final_slots = [[0.0; 6]; 6];
        for row in &mut final_slots {
            for slot in row.iter_mut() {
                *slot = number(r)?;
            }
        }
        let mut lua_final = [0.0; FINALS];
        for value in &mut lua_final {
            *value = number(r)?;
        }
        let enemy = Recompute::load_enemy(r, strings, arena_names, match_all as i64)?;
        let (charges, lua_charges) =
            Recompute::load_charges(r, texts, arena_names, match_all as i64, &keys)?;
        let (misc, lua_misc) =
            Recompute::load_misc(r, texts, arena_names, match_all as i64, &keys)?;
        Ok(Recompute {
            enemy,
            charges,
            lua_charges,
            misc,
            lua_misc,
            final_names,
            final_slots,
            lua_final,
            final_off: None,
            flags,
            match_all: match_all as i64,
            accuracy_per_dex,
            level,
            low_default,
            seq,
            names,
            written,
            keys,
            rows,
            lua,
            off: Vec::new(),
            base_attributes: ActorResult::default(),
            base_pools: PoolResult::default(),
        })
    }

    fn load_enemy(
        r: &mut Reader,
        strings: usize,
        arena: &[u32],
        match_all: i64,
    ) -> Load<EnemyMods> {
        let flag = |r: &mut Reader| match r.u32()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("bad enemy flag"),
        };
        let mask = |r: &mut Reader| -> Load<i64> {
            let mask = f64::from_bits(r.u64()?);
            if mask.fract() != 0.0 || mask.abs() >= 9.0e15 {
                return Err("enemy row flags are not integers");
            }
            Ok(mask as i64)
        };
        let sequenced = |r: &mut Reader| -> Load<Vec<(u32, u32)>> {
            let n = r.count(2)?;
            (0..n)
                .map(|_| Ok((r.index(arena.len())?, r.u32()?)))
                .collect()
        };
        let name = r.index(strings)?;
        let mut calls = [Call {
            start: 0,
            clear_cache: false,
        }; enemy::CALLS];
        for call in &mut calls {
            call.start = r.u32()?;
            call.clear_cache = flag(r)?;
        }
        let n = r.count(8)?;
        let mut rows = Vec::with_capacity(n);
        for _ in 0..n {
            let id = r.index(arena.len())?;
            let tagged = flag(r)?;
            let kind = r.u32()?;
            let nested = r.u32()?;
            let value = match kind {
                0 if (nested as usize) < arena.len() => enemy::Value::Nested(nested),
                1 if nested == NONE => enemy::Value::Nothing,
                2 if nested == NONE => enemy::Value::Other,
                _ => return Err("bad EnemyModifier value"),
            };
            let row = enemy::Row {
                flags: mask(r)?,
                keywords: mask(r)?,
                tagged,
                value,
            };
            rows.push((id, row));
        }
        let mut recorded: [Vec<_>; enemy::CALLS] = Default::default();
        for call in &mut recorded {
            *call = sequenced(r)?;
        }
        let n = r.count(3)?;
        let mut buckets = Vec::with_capacity(n);
        for _ in 0..n {
            let name = r.index(strings)?;
            let read = match r.u32()? {
                0 => enemy::Read::Never,
                1 => enemy::Read::OrderFree,
                2 => enemy::Read::Ordered,
                _ => return Err("bad enemy read"),
            };
            buckets.push(enemy::Bucket::new(name, read, sequenced(r)?));
        }
        let capture = Capture {
            name,
            calls,
            match_all,
            rows,
            buckets,
            recorded,
        };
        EnemyMods::new(capture, arena)
    }

    /// The inputs of doActorCharges and what its first call left. The names
    /// and keys must be in the order of charges.rs.
    #[allow(clippy::type_complexity)]
    fn load_misc(
        r: &mut Reader,
        texts: &[Box<[u8]>],
        arena: &[u32],
        match_all: i64,
        keys: &[(u32, bool); KEYS],
    ) -> Load<(MiscStep, [(u32, f64); misc::ROWS])> {
        for (&(key, _), text) in keys[KEY_MISC..].iter().zip(misc::Out::TEXTS) {
            if *texts[key as usize] != *format!("output:{text}").as_bytes() {
                return Err("misc keys are out of order");
            }
        }
        let start = r.u32()?;
        let inputs = step_inputs(r, texts, arena, match_all, [start], misc::Name::TEXTS)?;
        let mut starts = [0; misc::BLOCKS];
        for start in &mut starts {
            *start = r.u32()?;
        }
        let chill = misc::Chill {
            default: f64::from_bits(r.u64()?),
            max: f64::from_bits(r.u64()?),
        };
        let rage_loss = misc::RageLoss {
            delay_ms: f64::from_bits(r.u64()?),
            per_minute: f64::from_bits(r.u64()?),
        };
        let mut buckets = [NONE; misc::ROWS];
        let mut written = [NONE; misc::ROWS];
        let mut lua = [(LUA_NIL, 0.0); misc::ROWS];
        for (k, text) in misc::Row::TEXTS.iter().enumerate() {
            buckets[k] = r.index(texts.len())?;
            if *texts[buckets[k] as usize] != *text.as_bytes() {
                return Err("misc rows are out of order");
            }
            written[k] = r.u32()?;
            if written[k] != NONE && arena.get(written[k] as usize) != Some(&buckets[k]) {
                return Err("bad row of doActorMisc");
            }
            lua[k] = (r.u32()?, f64::from_bits(r.u64()?));
            if lua[k].0 > LUA_OTHER {
                return Err("bad captured value kind");
            }
        }
        Ok((
            MiscStep::new(inputs, starts, buckets, written, chill, rage_loss),
            lua,
        ))
    }

    #[allow(clippy::type_complexity)]
    fn load_charges(
        r: &mut Reader,
        texts: &[Box<[u8]>],
        arena: &[u32],
        match_all: i64,
        keys: &[(u32, bool); KEYS],
    ) -> Load<(ChargeStep, Vec<(u32, f64)>)> {
        let outputs = charges::Out::TEXTS.iter().map(|text| ("output:", *text));
        let multipliers = charges::MULTIPLIERS.map(|(text, _)| ("multiplier:", text));
        for (&(key, _), (map, text)) in keys[KEY_CHARGES..].iter().zip(outputs.chain(multipliers)) {
            if *texts[key as usize] != *format!("{map}{text}").as_bytes() {
                return Err("charge keys are out of order");
            }
        }
        let starts = [r.u32()?, r.u32()?];
        let inputs = step_inputs(r, texts, arena, match_all, starts, charges::Name::TEXTS)?;
        let mut first = Vec::with_capacity(charges::VALUES);
        for _ in 0..charges::VALUES {
            let kind = r.u32()?;
            if kind > LUA_OTHER {
                return Err("bad captured value kind");
            }
            first.push((kind, f64::from_bits(r.u64()?)));
        }
        Ok((ChargeStep::new(inputs), first))
    }

    /// The row as the native adapter passes it: None to skip it, Err if the
    /// adapter would fall back to Lua.
    fn pool_mod(&self, row: u32, value: Option<f64>) -> Result<Option<PoolMod>, ()> {
        let &(kind, v, flags, keywords, offset) = self.rows.get(&row).ok_or(())?;
        match kind {
            ROW_SKIPPED => Ok(None),
            ROW_UNSUPPORTED => Err(()),
            _ => PoolMod::new(value.unwrap_or(v), flags, keywords, offset, kind)
                .map(Some)
                .ok_or(()),
        }
    }
}

/// The names in the order of `expected` and their rows, as
/// NativeBoundary.putInputs writes them
fn step_inputs<const CALLS: usize>(
    r: &mut Reader,
    texts: &[Box<[u8]>],
    arena: &[u32],
    match_all: i64,
    starts: [u32; CALLS],
    expected: &[&str],
) -> Load<Inputs<CALLS>> {
    if r.u32()? as usize != expected.len() {
        return Err("step input count");
    }
    let mut names = Vec::with_capacity(expected.len());
    for text in expected {
        let name = r.index(texts.len())?;
        if *texts[name as usize] != *text.as_bytes() {
            return Err("step inputs are out of order");
        }
        names.push(name);
    }
    let n = r.count(9)?;
    let mut rows = Vec::with_capacity(n);
    for _ in 0..n {
        let id = r.index(arena.len())?;
        let code = r.u32()?;
        let [value, flags, keywords] = [
            f64::from_bits(r.u64()?),
            f64::from_bits(r.u64()?),
            f64::from_bits(r.u64()?),
        ];
        let when = r.u32()?;
        if flags.fract() != 0.0 || keywords.fract() != 0.0 {
            return Err("row flags are not integers");
        }
        let row = match (code, Kind::new(code)) {
            (ROW_SKIPPED, _) => Row::Skipped,
            (ROW_UNSUPPORTED, _) => Row::Unsupported,
            (_, Some(kind)) => {
                let row = Mod { kind, value, when };
                Row::new(row, flags as i64, keywords as i64, match_all)
            }
            _ => return Err("bad step input kind"),
        };
        rows.push((id, row));
    }
    Inputs::new(texts.len(), arena, names, rows, starts)
}

/// Rows of the empty addition grouped by boundary name, per node pass.
#[derive(Default)]
struct Groups {
    names: [Vec<u32>; 2],
    rows: [HashMap<u32, Vec<u32>>; 2],
}

impl Groups {
    fn clear(&mut self) {
        for p in 0..2 {
            self.names[p].clear();
            for rows in self.rows[p].values_mut() {
                rows.clear();
            }
        }
    }
    fn fill(&mut self, b: &Boundary, snapshot: &Snapshot, s: &Scratch) {
        self.clear();
        for p in 0..2 {
            for &row in &s.rows[p] {
                let name = b.m1_name[snapshot.rows[row as usize].name as usize];
                let rows = self.rows[p].entry(name).or_default();
                if rows.is_empty() {
                    self.names[p].push(name);
                }
                rows.push(row);
            }
        }
    }
    fn get(&self, pass: usize, name: u32) -> &[u32] {
        self.rows[pass].get(&name).map_or(&[], |r| r)
    }
}

#[derive(Default)]
struct BoundaryScratch {
    m1: Scratch,
    groups: Groups,
    changed: Vec<u32>,
    buckets: Vec<u32>,
    rows: Vec<u32>,
    message: String,
    delta: Delta,
    /// Every read name in D of the last candidate (the refusal names the first)
    blockers: Vec<u32>,
    /// Written values of recomputed steps that differ from the base
    values: Vec<BoundaryValue>,
    inputs: Vec<Vec<PoolMod>>,
    /// Enemy buckets that differ from the base, like `buckets` and `rows`
    enemy_buckets: Vec<u32>,
    enemy_rows: Vec<u32>,
    enemy: enemy::Scratch,
    /// Changed inputs of doActorCharges and doActorMisc
    step: Changed,
    /// A recomputed step takes other branches than in the base
    branched: bool,
}

impl BoundaryScratch {
    /// The candidate's bucket of a changed player name
    fn spliced(&self, name: u32) -> Option<&[u32]> {
        let find = |t: &&[u32]| t[0] == name;
        let t = self.buckets.chunks(3).find(find)?;
        Some(&self.rows[t[1] as usize..(t[1] + t[2]) as usize])
    }
    fn clear_steps(&mut self) {
        self.values.clear();
        self.enemy_buckets.clear();
        self.enemy_rows.clear();
        self.branched = false;
    }
}

/// A row that a step appends: in place of the base's row, new at the append
/// sequence `start`, or not at all
#[derive(Clone, Copy)]
struct Edit {
    start: u32,
    /// Arena row in the base, NONE if the base has none
    old: u32,
    /// Fresh row id, NONE to drop the row
    new: u32,
}

/// One written value of a recomputed step. kind 0 number, 1 false, 2 true,
/// 3 nil.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundaryValue {
    key: u32,
    kind: u32,
    value: f64,
}

pub(super) struct Boundary {
    flags: u32,
    _store: Option<Store>,
    strings: Vec<Box<[u8]>>,
    arena_len: u32,
    /// Boundary name of each arena row
    arena_names: Vec<u32>,
    /// Snapshot row to arena row
    m1_map: Vec<u32>,
    /// Snapshot string to boundary string, NONE if the boundary does not know it
    m1_name: Vec<u32>,
    buckets: Vec<Bucket>,
    by_name: HashMap<u32, usize>,
    counters: [BoundaryCounter; 5],
    /// Name to (first read, step, every read is order-free)
    reads: HashMap<u32, (u32, u32, bool)>,
    special: HashSet<u32>,
    skill: HashSet<u32>,
    /// The empty addition, if snapshot.rs accepts it
    base: Option<Base>,
    nodes: Nodes,
    /// Read sites per read name (SITE_*)
    sites: HashMap<u32, u32>,
    recompute: Recompute,
    /// Per node index: grants a skill
    skill_node: Vec<bool>,
    /// 0: incremental delta; 1: also the full regroup, compared for every
    /// candidate; 2: the full regroup alone (for timing)
    pub(super) cross_check: i32,
    full: BoundaryScratch,
    scratch: BoundaryScratch,
    histogram: HashMap<(u32, u32, u32, u32), u64>,
}

impl Boundary {
    fn load(snapshot: &Snapshot, data: &[u8]) -> Load<Boundary> {
        let mut r = Reader { data };
        if r.u32()? != MAGIC {
            return Err("boundary has the wrong magic");
        }
        if r.u32()? != VERSION {
            return Err("boundary has an unsupported version");
        }
        if r.u32()? as usize != data.len() {
            return Err("boundary length does not match");
        }
        let flags = r.u32()?;
        if flags & !FLAGS != 0 {
            return Err("unknown boundary flags");
        }
        let store_len = r.u32()? as usize;
        let store_bytes = r.bytes(store_len)?;
        if (store_len == 0) != (flags & STORE_UNSUPPORTED != 0) {
            return Err("boundary store presence does not match the flags");
        }
        let player_store = r.u32()?;

        let n = r.count(1)?;
        let mut strings: Vec<Box<[u8]>> = Vec::with_capacity(n);
        for _ in 0..n {
            let len = r.u32()? as usize;
            strings.push(r.bytes(len)?.into());
        }
        let n = r.count(2)?;
        let mut arena = Vec::with_capacity(n);
        for _ in 0..n {
            let store_row = r.u32()?;
            let name = r.index(strings.len())?;
            arena.push((store_row, name));
        }
        let n = r.count(1)?;
        if n != snapshot.rows.len() {
            return Err("boundary row map does not cover the snapshot rows");
        }
        let mut m1_map = Vec::with_capacity(n);
        for _ in 0..n {
            m1_map.push(r.index(arena.len())?);
        }
        let by_text: HashMap<&[u8], u32> = strings
            .iter()
            .enumerate()
            .map(|(i, s)| (&**s, i as u32))
            .collect();
        let m1_name: Vec<u32> = snapshot
            .texts
            .iter()
            .map(|t| by_text.get(&**t).copied().unwrap_or(NONE))
            .collect();
        for (row, &a) in snapshot.rows.iter().zip(&m1_map) {
            if m1_name[row.name as usize] != arena[a as usize].1 {
                return Err("boundary row map changes a row name");
            }
        }

        let n = r.count(5)?;
        let mut buckets = Vec::with_capacity(n);
        let mut by_name = HashMap::with_capacity(n);
        let mut store_syms = Vec::with_capacity(n);
        for _ in 0..n {
            let name = r.index(strings.len())?;
            let store_sym = r.u32()?;
            let pre = r.u32()? as usize;
            let pass2 = r.u32()? as usize;
            let len = r.count(3)?;
            if pre + pass2 > len {
                return Err("bucket segments exceed the bucket");
            }
            let mut rows = Vec::with_capacity(len);
            let mut seq = Vec::with_capacity(len);
            let mut steps = Vec::with_capacity(len);
            for _ in 0..len {
                let row = r.index(arena.len())?;
                if arena[row as usize].1 != name {
                    return Err("bucket row has another name");
                }
                rows.push(row);
                seq.push(r.u32()?);
                steps.push(r.index(strings.len())?);
            }
            if by_name.insert(name, buckets.len()).is_some() {
                return Err("duplicate bucket");
            }
            store_syms.push(store_sym);
            buckets.push(Bucket {
                name,
                pre,
                pass2,
                rows,
                seq,
                _steps: steps,
            });
        }

        let mut counters = [BoundaryCounter {
            name: 0,
            present: false,
            position: 0,
            value: 0.0,
        }; 5];
        for (code, c) in counters.iter_mut().enumerate() {
            let name = r.index(strings.len())?;
            if *strings[name as usize] != *COUNTER_NAMES[code] {
                return Err("counter name is out of order");
            }
            let present = match r.u32()? {
                0 => false,
                1 => true,
                _ => return Err("bad counter presence"),
            };
            let position = r.u32()? as usize;
            let value = f64::from_bits(r.u64()?);
            match by_name.get(&name).map(|&b| &buckets[b]) {
                Some(b) if present && position < b.pre => {}
                Some(b) if !present && position <= b.pre => {}
                None if !present && position == 0 => {}
                _ => return Err("counter position is outside the first segment"),
            }
            *c = BoundaryCounter {
                name,
                present,
                position,
                value,
            };
        }

        let n = r.count(4)?;
        let mut reads = HashMap::with_capacity(n);
        let mut sites = HashMap::with_capacity(n);
        for i in 0..n {
            let name = r.index(strings.len())?;
            let step = r.index(strings.len())?;
            let free = match r.u32()? {
                0 => false,
                1 => true,
                _ => return Err("bad read flags"),
            };
            let site = r.u32()?;
            if site == 0 || site & !SITES != 0 {
                return Err("bad read sites");
            }
            if reads.insert(name, (i as u32, step, free)).is_some() {
                return Err("duplicate read name");
            }
            sites.insert(name, site);
        }
        let list = |r: &mut Reader| -> Load<HashSet<u32>> {
            let n = r.count(1)?;
            (0..n).map(|_| r.u32()).collect()
        };
        let special = list(&mut r)?;
        let skill = list(&mut r)?;
        let arena_names: Vec<u32> = arena.iter().map(|&(_, name)| name).collect();
        let recompute = Recompute::load(&mut r, &strings, &arena_names)?;
        if !r.data.is_empty() {
            return Err("trailing boundary bytes");
        }

        // The store must hold every packed player bucket as listed.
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
                return Err("store.rs rejected the boundary stores");
            }
            let store = Store(handle);
            let mut ids = Vec::new();
            for (b, &sym) in buckets.iter().zip(&store_syms) {
                if sym == NONE {
                    if !b.rows.is_empty() {
                        return Err("packed bucket without a store symbol");
                    }
                    continue;
                }
                ids.resize(b.rows.len(), 0);
                // SAFETY: the handle is live and `ids` has room for the rows.
                let count = unsafe {
                    pob_store_rows(&*store.0, player_store, sym, ids.as_mut_ptr(), ids.len())
                };
                if count != b.rows.len()
                    || ids
                        .iter()
                        .zip(&b.rows)
                        .any(|(&id, &row)| id != arena[row as usize].0)
                {
                    return Err("store rows do not match the boundary buckets");
                }
            }
            Some(store)
        } else {
            None
        };

        let mut boundary = Boundary {
            flags,
            _store: store,
            strings,
            arena_len: arena.len() as u32,
            arena_names,
            m1_map,
            m1_name,
            buckets,
            by_name,
            counters,
            reads,
            special,
            skill,
            base: None,
            nodes: Nodes::default(),
            sites,
            recompute,
            skill_node: Vec::new(),
            cross_check: 0,
            full: BoundaryScratch::default(),
            scratch: BoundaryScratch::default(),
            histogram: HashMap::new(),
        };
        boundary.base = boundary.check_base(snapshot)?;
        boundary.skill_node = snapshot
            .nodes
            .iter()
            .map(|n| boundary.skill.contains(&n.id))
            .collect();
        if boundary.base.is_some() {
            let mut s = Scratch::default();
            let refused = snapshot.evaluate(&[], &mut s);
            debug_assert!(matches!(refused, Ok(None)));
            let rows = snapshot.rows.iter().zip(&boundary.m1_map);
            let rows: Vec<_> = rows
                .map(|(row, &own)| (boundary.m1_name[row.name as usize], own))
                .collect();
            boundary.nodes = Nodes::new(snapshot, &s, &rows)?;
        }
        boundary.base_results()?;
        if let Some(base) = &boundary.base {
            for name in &base.3 {
                if let Some(read) = boundary.reads.get_mut(name) {
                    read.2 = false;
                }
            }
        }
        Ok(boundary)
    }

    /// Evaluates the empty addition and checks that every bucket the boundary
    /// may splice holds its second-pass rows where the buffer says.
    fn check_base(&self, snapshot: &Snapshot) -> Load<Option<Base>> {
        let mut s = Scratch::default();
        match snapshot.evaluate(&[], &mut s) {
            Ok(None) => {}
            Ok(Some(_)) => return Ok(None),
            Err(_) => return Err("the empty addition is malformed"),
        }
        let mut groups = Groups::default();
        groups.fill(self, snapshot, &s);
        // An order-free read name whose segment does not line up is never
        // spliced: its reorders are refused like those of other read names.
        let mut demote = Vec::new();
        for &name in &groups.names[1] {
            let free = match self.reads.get(&name) {
                None => false,
                Some(&(_, _, true)) => true,
                Some(_) => continue,
            };
            let rows = groups.get(1, name);
            let lined_up = self.by_name.get(&name).is_some_and(|&b| {
                let b = &self.buckets[b];
                b.pass2 == rows.len()
                    && b.rows[b.pre..b.pre + b.pass2]
                        .iter()
                        .zip(rows)
                        .all(|(&a, &m)| a == self.m1_map[m as usize])
            });
            if lined_up {
                continue;
            }
            if !free {
                return Err("second-pass segment differs from the snapshot rows");
            }
            demote.push(name);
        }
        for b in &self.buckets {
            let spliced = self.reads.get(&b.name).is_none_or(|r| r.2);
            if b.pass2 > 0 && spliced && groups.get(1, b.name).is_empty() {
                if self.reads.contains_key(&b.name) {
                    demote.push(b.name);
                    continue;
                }
                return Err("bucket has second-pass rows the snapshot lacks");
            }
        }
        for (code, c) in self.counters.iter().enumerate() {
            let emitted = s.counters.iter().find(|x| x.code as usize == code);
            let same = match emitted {
                Some(x) => c.present && x.value.to_bits() == c.value.to_bits(),
                None => !c.present,
            };
            if !same {
                return Err("counter rows differ from the snapshot");
            }
            if let (true, Some(&b)) = (c.present, self.by_name.get(&c.name)) {
                let row = self.buckets[b].rows[c.position];
                if self.m1_map.contains(&row) {
                    return Err("counter position holds a node row");
                }
            }
        }
        let skill_order = self.skill_order(&s.order[1]);
        Ok(Some((groups, s.counters.clone(), skill_order, demote)))
    }

    /// The boundary of `evaluate_full` from the node permutation: a name
    /// changes if a node with a row of it enters or leaves a pass, and only
    /// its order changes if two nodes with rows of it swap places.
    fn evaluate_fast(
        &self,
        snapshot: &Snapshot,
        ids: &[i32],
        bs: &mut BoundaryScratch,
    ) -> Result<(u32, u32, u32, u32), String> {
        bs.buckets.clear();
        bs.rows.clear();
        bs.changed.clear();
        bs.message.clear();
        bs.blockers.clear();
        let refuse = |reason| Ok((reason, NONE, NONE, 0));
        // 1. The overlay of snapshot.rs, without the row lists
        if let Some(reason) = snapshot.evaluate_orders(ids, &mut bs.m1, &self.nodes.known)? {
            return refuse(reason);
        }
        let s = &bs.m1;
        // 2. Flags
        if self.flags & NESTED != 0 {
            return refuse(NESTED_ENV);
        }
        if self.flags & MINION != 0 {
            return refuse(MINION_ENV);
        }
        if self.flags & UNHOOKED != 0 {
            return refuse(READ_LOG);
        }
        let Some((_, base_counters, base_skills, _)) = &self.base else {
            return refuse(CAPTURE_UNSTABLE);
        };
        if self.flags & UNSTABLE != 0 {
            return refuse(CAPTURE_UNSTABLE);
        }
        // 3. Nodes whose presence changes
        for &(node, allocated) in &s.entries {
            if allocated != s.remove {
                continue;
            }
            let id = snapshot.nodes[node as usize].id;
            if self.special.contains(&id) {
                return refuse(SPECIAL_NODE);
            }
            if self.skill.contains(&id) {
                return refuse(GRANTED_SKILL);
            }
        }
        // 4. Delta names
        let d = &mut bs.delta;
        d.start(self.strings.len(), snapshot.nodes.len());
        let mut first: Option<(u32, u32, u32)> = None;
        let blockers = &mut bs.blockers;
        let mut consider = |name: u32, order: bool| {
            if let Some(&(at, _, free)) = self.reads.get(&name)
                && !(free && order)
            {
                if !blockers.contains(&name) {
                    blockers.push(name);
                }
                if first.is_none_or(|(o, _, _)| at < o) {
                    first = Some((at, name, if order { SUB_REORDER } else { 0 }));
                }
            }
        };
        self.nodes.changes(snapshot, s, d, &mut consider);
        for (code, c) in self.counters.iter().enumerate() {
            let find = |list: &[Counter]| {
                list.iter()
                    .find(|x| x.code as usize == code)
                    .map(|x| x.value.to_bits())
            };
            if find(base_counters) != find(&s.counters) {
                d.change(c.name);
                consider(c.name, false);
            }
        }
        // 5. Read names, unless only recomputed steps read them
        if let Some((_, name, sub)) = first
            && !self.recomputable(&bs.blockers)
        {
            let step = self.reads[&name].1;
            bs.message = match sub {
                SUB_REORDER => "reorder".into(),
                _ => String::new(),
            };
            return Ok((READ_NAME, step, name, sub));
        }
        // 6. Node-granted skills are collected in pairs order.
        let mut skills = s.order[1]
            .iter()
            .filter(|&&id| self.skill_node[snapshot.by_id[id as usize] as usize])
            .copied();
        if !base_skills.iter().copied().eq(skills.by_ref()) {
            bs.message = "order".into();
            return Ok((GRANTED_SKILL, NONE, NONE, SUB_ORDER));
        }
        // 7. Splice, with the candidate's second-pass rows of each changed
        // name, in name order like the full regroup
        self.nodes.collect(snapshot, s, d);
        bs.changed.clone_from(&d.changed);
        for (slot, &name) in bs.changed.iter().enumerate() {
            self.splice(
                name,
                &d.rows[slot],
                &s.counters,
                &mut bs.rows,
                &mut bs.buckets,
            );
        }
        Ok(self.finish(bs, first.is_some()))
    }

    /// 8. The recomputed steps, if a read name is in D
    fn finish(&self, bs: &mut BoundaryScratch, read: bool) -> (u32, u32, u32, u32) {
        bs.clear_steps();
        if !read {
            return (0, NONE, NONE, 0);
        }
        // In name order, so that both paths refuse for the same name
        let mut blockers = std::mem::take(&mut bs.blockers);
        blockers.sort_unstable();
        let refusal = self.recompute(bs, &blockers);
        bs.blockers = blockers;
        match refusal {
            Some(refusal) => {
                bs.buckets.clear();
                bs.rows.clear();
                bs.clear_steps();
                bs.message = match refusal.3 {
                    SUB_STEP_OFF => "step_off",
                    SUB_ROW => "row",
                    SUB_READER => "reader",
                    SUB_PRESENCE => "presence",
                    SUB_CI => "ci",
                    SUB_ENEMY_ROW => "enemy_row",
                    SUB_ENEMY_READER => "enemy_reader",
                    SUB_ENEMY_ORDER => "enemy_order",
                    SUB_BRANCH => "branch",
                    _ => "",
                }
                .into();
                refusal
            }
            None => (0, NONE, NONE, 0),
        }
    }

    /// Appends one changed bucket: rows before the second pass with the
    /// counter row substituted, the candidate's second-pass rows, the rest.
    fn splice(
        &self,
        name: u32,
        pass2: &[u32],
        counters: &[Counter],
        rows: &mut Vec<u32>,
        buckets: &mut Vec<u32>,
    ) {
        let (pre, post): (&[u32], &[u32]) = match self.by_name.get(&name) {
            Some(&b) => {
                let b = &self.buckets[b];
                (&b.rows[..b.pre], &b.rows[b.pre + b.pass2..])
            }
            None => (&[], &[]),
        };
        let start = rows.len();
        rows.extend_from_slice(pre);
        if let Some(code) = self.counters.iter().position(|c| c.name == name) {
            let c = &self.counters[code];
            if c.present {
                rows.remove(start + c.position);
            }
            if counters.iter().any(|x| x.code as usize == code) {
                rows.insert(start + c.position, self.arena_len + code as u32);
            }
        }
        rows.extend_from_slice(pass2);
        rows.extend_from_slice(post);
        buckets.extend([name, start as u32, (rows.len() - start) as u32]);
    }

    /// Arena rows of `name` that the step (0 attributes, 1 pools) reads for
    /// this candidate: the spliced bucket if the candidate changes it, else
    /// the base bucket.
    fn step_rows(&self, bs: &BoundaryScratch, name: u32, step: usize, out: &mut Vec<u32>) {
        let base = self.by_name.get(&name).map(|&b| &self.buckets[b]);
        step_cut(base, bs.spliced(name), self.recompute.seq[step], out);
    }

    /// Both calls of applyEnemyModifiers on the candidate's EnemyModifier rows
    fn enemy_step(&self, bs: &mut BoundaryScratch) -> Result<(), Refusal> {
        let em = &self.recompute.enemy;
        let mut scratch = std::mem::take(&mut bs.enemy);
        let mut buckets = std::mem::take(&mut bs.enemy_buckets);
        let mut rows = std::mem::take(&mut bs.enemy_rows);
        let base = self.by_name.get(&em.name).map(|&b| &self.buckets[b]);
        let spliced = bs.spliced(em.name);
        let cut = |call, out: &mut Vec<u32>| step_cut(base, spliced, em.start(call), out);
        let result = em.candidate(cut, &mut scratch, &mut buckets, &mut rows);
        (bs.enemy, bs.enemy_buckets, bs.enemy_rows) = (scratch, buckets, rows);
        result
    }

    /// The candidate's bucket of `name` at the start of a call, given by its
    /// append sequence
    fn call_rows(&self, bs: &BoundaryScratch, name: u32, start: u32, out: &mut Vec<u32>) {
        let base = self.by_name.get(&name).map(|&b| &self.buckets[b]);
        step_cut(base, bs.spliced(name), start, out);
    }

    /// Both calls of doActorCharges. Changed values of the second call go to
    /// `values`. Err is the refusal's name and sub-key.
    fn charge_step(
        &self,
        bs: &mut BoundaryScratch,
        first: u32,
        values: &mut Vec<BoundaryValue>,
    ) -> Result<(), (u32, u32)> {
        let rc = &self.recompute;
        if rc.flags & STEP_CHARGES == 0 {
            return Err((first, SUB_STEP_OFF));
        }
        let mut scratch = std::mem::take(&mut bs.step);
        let mut reader = None;
        let result = rc.charges.candidate(
            &bs.changed,
            |name, start, out| self.call_rows(bs, name, start, out),
            &mut scratch,
            |call, i, value| {
                let key = KEY_CHARGES + i;
                let (name, foreign) = rc.keys[key];
                if foreign {
                    reader = reader.or(Some(name));
                }
                if call == charges::CALLS - 1 {
                    values.push(BoundaryValue {
                        key: key as u32,
                        kind: 0,
                        value,
                    });
                }
            },
        );
        bs.step = scratch;
        match (result, reader) {
            (Err(charges::Refusal::Row(name)), _) => Err((name, SUB_ROW)),
            (Err(charges::Refusal::Branch), _) => Err((first, SUB_BRANCH)),
            (Ok(()), Some(name)) => Err((name, SUB_READER)),
            (Ok(()), None) => Ok(()),
        }
    }

    /// The Chill, Freeze and Rage blocks of doActorMisc. Changed outputs and
    /// rows go to `values`, and the rows into the splice.
    fn misc_step(
        &self,
        bs: &mut BoundaryScratch,
        first: u32,
        values: &mut Vec<BoundaryValue>,
    ) -> Result<(), (u32, u32)> {
        let rc = &self.recompute;
        let step = &rc.misc;
        if rc.flags & STEP_MISC == 0 {
            return Err((first, SUB_STEP_OFF));
        }
        let mut scratch = std::mem::take(&mut bs.step);
        let cut = |name, start, out: &mut Vec<u32>| self.call_rows(bs, name, start, out);
        let result = step.candidate(&bs.changed, cut, &mut scratch);
        bs.step = scratch;
        let Some((base, new, branched)) = result.map_err(|name| (name, SUB_ROW))? else {
            return Err((first, SUB_STEP_OFF));
        };
        bs.branched |= branched;
        let same = |a: Option<f64>, b: Option<f64>| a.map(f64::to_bits) == b.map(f64::to_bits);
        for (i, (new, old)) in new.out.into_iter().zip(base.out).enumerate() {
            if !same(new, old) {
                let (name, foreign) = rc.keys[KEY_MISC + i];
                if foreign {
                    return Err((name, SUB_READER));
                }
                values.push(BoundaryValue {
                    key: (KEY_MISC + i) as u32,
                    kind: if new.is_some() { LUA_NUMBER } else { LUA_NIL },
                    value: new.unwrap_or(0.0),
                });
            }
        }
        // Rows of one bucket are next to each other in misc::Row.
        let mut k = 0;
        while k < misc::ROWS {
            let bucket = step.buckets[k];
            let mut edits = [Edit {
                start: 0,
                old: NONE,
                new: NONE,
            }; misc::ROWS];
            let mut n = 0;
            while k < misc::ROWS && step.buckets[k] == bucket {
                if !same(new.rows[k], base.rows[k]) {
                    if self.sites.contains_key(&bucket) {
                        return Err((bucket, SUB_READER));
                    }
                    let fresh = FRESH_MISC + k;
                    if let Some(value) = new.rows[k] {
                        let flag = k == misc::Row::HaveMaximumRage as usize;
                        values.push(BoundaryValue {
                            key: KEY_FRESH + fresh as u32,
                            kind: if flag { LUA_TRUE } else { LUA_NUMBER },
                            value: if flag { 0.0 } else { value },
                        });
                    }
                    edits[n] = Edit {
                        start: step.starts[misc::BLOCK[k]],
                        old: step.written[k],
                        new: match new.rows[k] {
                            Some(_) => self.arena_len + (COUNTER_NAMES.len() + fresh) as u32,
                            None => NONE,
                        },
                    };
                    n += 1;
                }
                k += 1;
            }
            if n > 0 {
                self.edit_rows(bs, bucket, &edits[..n]);
            }
        }
        Ok(())
    }

    /// Applies the edits, by ascending start, to the candidate's bucket. Only
    /// rows after the second node pass were appended by a step.
    fn edit_rows(&self, bs: &mut BoundaryScratch, name: u32, edits: &[Edit]) {
        let base = self.by_name.get(&name).map(|&b| &self.buckets[b]);
        let (base_rows, post_seq): (&[u32], &[u32]) = match base {
            Some(b) => (&b.rows, &b.seq[b.pre + b.pass2..]),
            None => (&[], &[]),
        };
        let at = bs.buckets.chunks(3).position(|t| t[0] == name);
        let source = at.map(|t| {
            let (start, len) = (bs.buckets[3 * t + 1], bs.buckets[3 * t + 2]);
            (start as usize, len as usize)
        });
        let len = source.map_or(base_rows.len(), |(_, len)| len);
        let head = len - post_seq.len();
        let start = bs.rows.len();
        let mut added = edits.iter().filter(|e| e.old == NONE).peekable();
        for i in 0..len {
            let row = source.map_or_else(|| base_rows[i], |(from, _)| bs.rows[from + i]);
            if i >= head {
                while let Some(e) = added.next_if(|e| e.start < post_seq[i - head]) {
                    bs.rows.push(e.new);
                }
            }
            match edits.iter().find(|e| e.old == row) {
                None => bs.rows.push(row),
                Some(e) if e.new != NONE => bs.rows.push(e.new),
                Some(_) => {}
            }
        }
        bs.rows.extend(added.map(|e| e.new));
        let bucket = [name, start as u32, (bs.rows.len() - start) as u32];
        match at {
            Some(t) => bs.buckets[3 * t..3 * t + 3].copy_from_slice(&bucket),
            None => bs.buckets.extend(bucket),
        }
    }

    /// Fills bs.inputs[range] with the step's buckets as PoolMods. `fresh`
    /// replaces the value of the attribute bonus rows. Err names an input
    /// with a row the kernel does not model.
    fn step_inputs(
        &self,
        bs: &mut BoundaryScratch,
        step: usize,
        fresh: &[Option<f64>; 3],
    ) -> Result<(), u32> {
        let rc = &self.recompute;
        let range = if step == 0 { 21..36 } else { 0..21 };
        bs.inputs.resize_with(36, Vec::new);
        let mut rows = Vec::new();
        for i in range {
            let mut bucket = std::mem::take(&mut bs.inputs[i]);
            bucket.clear();
            let name = rc.names[i];
            self.step_rows(bs, name, step, &mut rows);
            for &row in &rows {
                let value = (0..3)
                    .find(|&k| rc.written[k] == row)
                    .and_then(|k| fresh[k]);
                match rc.pool_mod(row, value) {
                    Ok(Some(m)) => bucket.push(m),
                    Ok(None) => {}
                    Err(()) => {
                        bs.inputs[i] = bucket;
                        return Err(name);
                    }
                }
            }
            bs.inputs[i] = bucket;
        }
        Ok(())
    }

    fn attributes(&self, bs: &BoundaryScratch) -> ActorResult {
        let rc = &self.recompute;
        let mut result = ActorResult::default();
        result.attributes(|i| &bs.inputs[i], rc.match_all, rc.accuracy_per_dex);
        result
    }

    fn pools(&self, bs: &BoundaryScratch) -> PoolResult {
        let rc = &self.recompute;
        let mut result = PoolResult::default();
        result.calculate(
            |i| &bs.inputs[i],
            rc.match_all,
            rc.level,
            rc.low_default,
            [None; 3],
        );
        result
    }

    /// Base results of both steps. A step is switched off, with the reason in
    /// recompute.off, if the kernel does not model one of its base inputs or
    /// if any value it writes differs from the captured Lua value. This runs
    /// at every attach.
    fn base_results(&mut self) -> Load<()> {
        let mut bs = BoundaryScratch::default();
        for step in 0..2 {
            let (bit, label) = if step == 0 {
                (STEP_ATTRIBUTES, "attributes")
            } else {
                (STEP_POOLS, "pools")
            };
            if self.recompute.flags & bit == 0 {
                continue;
            }
            if let Err(name) = self.step_inputs(&mut bs, step, &[None; 3]) {
                self.recompute.flags &= !bit;
                let name = String::from_utf8_lossy(&self.strings[name as usize]);
                self.recompute.off.push(format!("{label}:row {name}"));
                continue;
            }
            let expected = if step == 0 {
                let a = self.attributes(&bs);
                self.recompute.base_attributes = a;
                Self::attribute_values(&a)
            } else {
                let p = self.pools(&bs);
                self.recompute.base_pools = p;
                Self::pool_values(&p)
            };
            let differs = expected.iter().find(|&&(index, (kind, value))| {
                let (lua_kind, lua_value) = self.recompute.lua[index];
                kind != lua_kind || value.to_bits() != lua_value.to_bits()
            });
            if let Some(&(index, _)) = differs {
                self.recompute.flags &= !bit;
                let name = if index < KEYS {
                    String::from_utf8_lossy(&self.strings[self.recompute.keys[index].0 as usize])
                        .into_owned()
                } else {
                    format!("bonus {}", BONUS_NAMES[index - KEYS])
                };
                self.recompute.off.push(format!("{label}:base {name}"));
            }
        }
        if self.recompute.flags & STEP_ENEMY != 0 {
            let em = &mut self.recompute.enemy;
            let base = self.by_name.get(&em.name).map(|&b| &self.buckets[b]);
            let starts = [em.start(0), em.start(1)];
            if let Err(why) = em.check_base(|call, out| step_cut(base, None, starts[call], out)) {
                self.recompute.flags &= !STEP_ENEMY;
                self.recompute.off.push(format!("enemy:{why}"));
            }
        }
        if self.recompute.flags & STEP_CHARGES != 0
            && let Err(why) = self.check_charges()
        {
            self.recompute.flags &= !STEP_CHARGES;
            self.recompute.off.push(format!("charges:{why}"));
        }
        if self.recompute.flags & STEP_MISC != 0
            && let Err(why) = self.check_misc()
        {
            self.recompute.flags &= !STEP_MISC;
            self.recompute.off.push(format!("misc:{why}"));
        }
        // The final values of the base must equal the captured Lua ones.
        let mut bs = BoundaryScratch::default();
        self.recompute.final_off = match self.final_values(&mut bs) {
            Err((FINAL_STEPS, _)) => Some("a recomputed step is off".into()),
            Err((_, name)) => Some(format!("the base refuses the row {}", self.string(name))),
            Ok(values) => (0..FINALS)
                .find(|&i| values[i].to_bits() != self.recompute.lua_final[i].to_bits())
                .map(|i| {
                    format!(
                        "base final {i} is {} in Rust and {} in Lua",
                        values[i], self.recompute.lua_final[i]
                    )
                }),
        };
        Ok(())
    }

    /// Recomputes the blocks of doActorMisc for the base and compares the
    /// outputs and the rows with Lua's.
    fn check_misc(&mut self) -> Result<(), String> {
        let (by_name, buckets) = (&self.by_name, &self.buckets);
        let cut = |name: u32, start: u32, out: &mut Vec<u32>| {
            step_cut(by_name.get(&name).map(|&b| &buckets[b]), None, start, out);
        };
        let base = self.recompute.misc.compute_base(cut);
        let base = base.map_err(|name| format!("row {}", self.string(name)))?;
        let rc = &self.recompute;
        let number = |value: Option<f64>| value.map_or((LUA_NIL, 0.0), |v| (LUA_NUMBER, v));
        let same = |a: (u32, f64), b: (u32, f64)| a.0 == b.0 && a.1.to_bits() == b.1.to_bits();
        for (i, value) in base.out.into_iter().enumerate() {
            if !same(number(value), rc.lua[KEY_MISC + i]) {
                return Err(format!("base {}", self.string(rc.keys[KEY_MISC + i].0)));
            }
        }
        for (k, value) in base.rows.into_iter().enumerate() {
            let expected = match value {
                Some(_) if k == misc::Row::HaveMaximumRage as usize => (LUA_TRUE, 0.0),
                value => number(value),
            };
            let present = rc.misc.written[k] != NONE;
            if !same(expected, rc.lua_misc[k]) || present != value.is_some() {
                return Err(format!("base row {k} {}", misc::Row::TEXTS[k]));
            }
        }
        Ok(())
    }

    /// Recomputes both calls of doActorCharges for the base and compares every
    /// value with what Lua left after each.
    fn check_charges(&mut self) -> Result<(), String> {
        let (by_name, buckets) = (&self.by_name, &self.buckets);
        let cut = |name: u32, start: u32, out: &mut Vec<u32>| {
            step_cut(by_name.get(&name).map(|&b| &buckets[b]), None, start, out);
        };
        let base = match self.recompute.charges.compute_base(cut) {
            Ok(base) => base,
            Err(charges::Refusal::Row(name)) => return Err(format!("row {}", self.string(name))),
            Err(charges::Refusal::Branch) => return Err("branch".into()),
        };
        let rc = &self.recompute;
        let captured = [&rc.lua_charges[..], &rc.lua[KEY_CHARGES..KEYS]];
        for (call, (lua, rust)) in captured.into_iter().zip(&base).enumerate() {
            let differs = |(&(kind, lua), rust): (&(u32, f64), f64)| {
                kind != LUA_NUMBER || lua.to_bits() != rust.to_bits()
            };
            if let Some(i) = lua.iter().zip(Charges::values(rust)).position(differs) {
                let name = self.string(rc.keys[KEY_CHARGES + i].0);
                return Err(format!("base {name} of call {}", call + 1));
            }
        }
        Ok(())
    }

    fn string(&self, name: u32) -> String {
        self.strings
            .get(name as usize)
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .unwrap_or_else(|| "-".into())
    }

    /// Every row of a bucket at the boundary, as a PoolMod. Fresh bonus rows
    /// take the value the attribute step wrote. Err for a row the kernels
    /// do not model.
    fn final_rows(
        &self,
        bs: &BoundaryScratch,
        name: u32,
        out: &mut Vec<PoolMod>,
    ) -> Result<(), u32> {
        let rc = &self.recompute;
        let mut rows = Vec::new();
        let base = self.by_name.get(&name).map(|&b| &self.buckets[b]);
        step_cut(base, bs.spliced(name), u32::MAX, &mut rows);
        out.clear();
        let fresh_start = self.arena_len + COUNTER_NAMES.len() as u32;
        for &row in &rows {
            let m = if (fresh_start..fresh_start + 3).contains(&row) {
                let k = (row - fresh_start) as usize;
                let value = bs
                    .values
                    .iter()
                    .find(|v| v.key == KEY_FRESH + k as u32)
                    .map(|v| v.value)
                    .ok_or(name)?;
                rc.pool_mod(rc.written[k], Some(value))
            } else {
                rc.pool_mod(row, None)
            };
            match m {
                Ok(Some(m)) => out.push(m),
                Ok(None) => {}
                Err(()) => return Err(name),
            }
        }
        Ok(())
    }

    /// Life, Mana, Str, Dex, Int and TotalAttr of the served candidate in
    /// `bs` (empty for the base). Str, Dex, Int and TotalAttr are the
    /// attribute step's (CP 696-698, nothing writes them later). Life and
    /// Mana are calcs.doActorLifeManaSpirit at CD 1767 on the boundary
    /// buckets plus the rows of CD 1547-1548, whose values come from
    /// calcs.convertResources at CD 1533 on the same buckets: the writes
    /// between the boundary and CD 1767 to names these read are those rows
    /// only (INC rows of CD 1316-1365 do not change a BASE sum, an override
    /// or a flag).
    fn final_values(&self, bs: &mut BoundaryScratch) -> Result<[f64; FINALS], (u32, u32)> {
        let rc = &self.recompute;
        let steps = STEP_ATTRIBUTES | STEP_POOLS;
        if rc.flags & steps != steps {
            return Err((FINAL_STEPS, NONE));
        }
        self.step_inputs(bs, 0, &[None; 3])
            .map_err(|name| (FINAL_ROW, name))?;
        let a = self.attributes(bs);
        let level = rc.level;
        let ma = rc.match_all;
        let mut rows = Vec::new();
        let mut sums = [0.0; FINAL_NAMES];
        let mut flags = [false; FINAL_NAMES];
        let mut overrides: [Option<f64>; FINAL_NAMES] = [None; FINAL_NAMES];
        let mut buckets: Vec<Vec<PoolMod>> = Vec::with_capacity(FINAL_NAMES);
        for (i, &name) in rc.final_names.iter().enumerate() {
            self.final_rows(bs, name, &mut rows)
                .map_err(|name| (FINAL_ROW, name))?;
            let mut sum = 0.0;
            for m in &rows {
                if m.matches(ma) {
                    match m.kind & !8 {
                        0 => sum += m.amount(level),
                        3 if overrides[i].is_none() => overrides[i] = Some(m.amount(level)),
                        4 if m.value == 1.0 => flags[i] = true,
                        _ => {}
                    }
                }
            }
            sums[i] = sum;
            buckets.push(rows.clone());
        }
        // BASE sums over several names add in one running sum, name by name.
        let sum_of = |names: &[usize]| {
            let mut sum = 0.0;
            for &n in names {
                for m in &buckets[FINAL_SHARED + n] {
                    if m.kind & !8 == 0 && m.matches(ma) {
                        sum += m.amount(level);
                    }
                }
            }
            sum
        };
        let mut res = [Resource::default(); 6];
        let double = flags[FINAL_SHARED + 14];
        for (i, row) in res.iter_mut().enumerate() {
            let at = i * FINAL_PER_RESOURCE;
            if !flags[at] {
                for j in 0..6 {
                    row.conversion[j] = sums[at + 1 + j];
                }
            }
            for j in 0..6 {
                if i != j {
                    row.gain[j] = sums[at + 7 + j];
                }
                let amount = rc.final_slots[i][j];
                row.slots[j] = if i == 5 && j == 3 && double {
                    amount * 2.0
                } else {
                    amount
                };
            }
            row.total = sum_of(&[8 + i]);
            let base = sum_of(RESOURCE_MODS[i]);
            let forced = RESOURCE_MODS[i]
                .iter()
                .find_map(|&n| overrides[FINAL_SHARED + n]);
            row.base = forced.unwrap_or(base);
            row.overridden = i32::from(forced.is_some());
            row.defence = i32::from(RESOURCE_DEFENCE[i]);
        }
        crate::resources::pob_convert_resources(&mut res);
        // Pools at CD 1767: the boundary buckets plus the conversion rows
        let mut pools: Vec<Vec<PoolMod>> = Vec::with_capacity(21);
        for i in 0..21 {
            self.final_rows(bs, rc.names[i], &mut rows)
                .map_err(|name| (FINAL_ROW, name))?;
            pools.push(rows.clone());
        }
        let conversion = |v: f64| PoolMod::new(v, 0, 0, 0.0, 0).ok_or((FINAL_ROW, NONE));
        pools[4].push(conversion(res[3].global)?);
        pools[5].push(conversion(res[3].total)?);
        pools[10].push(conversion(res[4].global)?);
        pools[11].push(conversion(res[4].total)?);
        let mut p = PoolResult::default();
        p.calculate(|i| &pools[i], ma, level, rc.low_default, [None; 3]);
        // CD 201 writes output.Life, CD 231 sets it to 1 under Chaos Inoculation
        let life = if p.ci != 0 { p.final_life } else { p.pools[0] };
        Ok([
            life, p.pools[1], a.stats[0], a.stats[1], a.stats[2], a.total,
        ])
    }

    /// The attribute step's written values as captured Lua values, by index
    /// in Recompute.lua: outputs, conditions, then the three bonus rows.
    fn attribute_values(a: &ActorResult) -> Vec<(usize, (u32, f64))> {
        let numbers = [
            a.stats[0], a.stats[1], a.stats[2], a.lowest, a.total, a.devotion, a.tribute,
        ];
        let mut out: Vec<_> = numbers
            .into_iter()
            .enumerate()
            .map(|(key, v)| (key, (LUA_NUMBER, v)))
            .collect();
        for bit in 0..12 {
            let set = a.conditions >> bit & 1 != 0;
            out.push((KEY_CONDITIONS + bit, (Self::lua_bool(set), 0.0)));
        }
        for (k, bonus) in a.bonuses.iter().enumerate() {
            out.push((KEYS + k, bonus.map_or((LUA_NIL, 0.0), |v| (LUA_NUMBER, v))));
        }
        out
    }

    /// The pool step's written values as captured Lua values. Without Chaos
    /// Inoculation ModDB:Flag and the native adapter leave ChaosInoculation
    /// nil; FullLife is written only with it.
    fn pool_values(p: &PoolResult) -> Vec<(usize, (u32, f64))> {
        let flag = |set: u8| (Self::lua_bool(set != 0), 0.0);
        let mut out = vec![
            (KEY_POOLS, (LUA_NUMBER, p.low)),
            (KEY_POOLS + 1, (LUA_NUMBER, p.full)),
            (KEY_POOLS + 2, flag(p.overrides[0])),
            (KEY_POOLS + 3, (LUA_NUMBER, p.final_life)),
            (KEY_POOLS + 4, flag(p.overrides[1])),
            (KEY_POOLS + 5, (LUA_NUMBER, p.pools[1])),
            (KEY_POOLS + 6, flag(p.overrides[2])),
            (KEY_POOLS + 7, (LUA_NUMBER, p.pools[2])),
            (KEY_POOLS + 8, (LUA_NUMBER, p.lowest)),
        ];
        let ci = if p.ci != 0 { LUA_TRUE } else { LUA_NIL };
        out.push((KEY_POOLS + 9, (ci, 0.0)));
        out.push((KEY_POOLS + 10, (LUA_NUMBER, p.pools[0])));
        if p.ci != 0 {
            out.push((KEY_FULL_LIFE, (LUA_TRUE, 0.0)));
        }
        out
    }

    fn lua_bool(set: bool) -> u32 {
        if set { LUA_TRUE } else { LUA_FALSE }
    }

    /// Whether every read of each blocker is in a recomputed step that
    /// models it. Otherwise the first read name stays the refusal.
    fn recomputable(&self, blockers: &[u32]) -> bool {
        let rc = &self.recompute;
        blockers.iter().all(|name| {
            let site = self.sites.get(name).copied().unwrap_or(SITE_OTHER);
            let attribute = rc.names[21..].contains(name);
            let pool = rc.names[..21].contains(name);
            site & SITE_OTHER == 0
                && (site & SITE_ENEMY == 0 || rc.enemy.name == *name)
                && (site & SITE_ATTRIBUTES == 0 || attribute)
                && (site & SITE_POOLS == 0 || pool)
                && (site & SITE_CHARGES == 0 || rc.charges.inputs.reads(*name))
                && (site & SITE_MISC == 0 || rc.misc.inputs.reads(*name))
        })
    }

    /// Recomputes the steps that read the blockers on the spliced buckets,
    /// then the pool step if an attribute bonus it reads changed. Changed
    /// written values go to bs.values and replaced bonus rows into the splice.
    /// Returns a refusal, or None to serve.
    fn recompute(
        &self,
        bs: &mut BoundaryScratch,
        blockers: &[u32],
    ) -> Option<(u32, u32, u32, u32)> {
        let rc = &self.recompute;
        bs.clear_steps();
        let site = |name: &u32| self.sites.get(name).copied().unwrap_or(SITE_OTHER);
        let mut need = [false; 2];
        for name in blockers {
            need[0] |= site(name) & SITE_ATTRIBUTES != 0;
            need[1] |= site(name) & SITE_POOLS != 0;
        }
        // The order of the blockers depends on the path that found them, so a
        // refusal names the lowest one.
        let first = blockers.iter().copied().min().unwrap_or(NONE);
        let refuse = |name: u32, sub: u32| Some((RECOMPUTE, NONE, name, sub));
        if blockers.contains(&rc.enemy.name) {
            if rc.flags & STEP_ENEMY == 0 {
                return refuse(rc.enemy.name, SUB_STEP_OFF);
            }
            match self.enemy_step(bs) {
                Ok(()) => {}
                Err(Refusal::Row(_)) => return refuse(rc.enemy.name, SUB_ENEMY_ROW),
                Err(Refusal::Reader(name)) => return refuse(name, SUB_ENEMY_READER),
                Err(Refusal::Order(name)) => return refuse(name, SUB_ENEMY_ORDER),
            }
        }
        let mut values = Vec::new();
        let read_by = |bit| blockers.iter().filter(|name| site(name) & bit != 0).min();
        if let Some(&name) = read_by(SITE_CHARGES)
            && let Err((name, sub)) = self.charge_step(bs, name, &mut values)
        {
            return refuse(name, sub);
        }
        if let Some(&name) = read_by(SITE_MISC)
            && let Err((name, sub)) = self.misc_step(bs, name, &mut values)
        {
            return refuse(name, sub);
        }
        let push = |values: &mut Vec<BoundaryValue>, key: usize, kind: u32, value: f64| {
            values.push(BoundaryValue {
                key: key as u32,
                kind,
                value,
            });
            rc.keys[key]
        };
        let mut fresh = [None; 3];
        if need[0] {
            if rc.flags & STEP_ATTRIBUTES == 0 {
                return refuse(first, SUB_STEP_OFF);
            }
            if let Err(name) = self.step_inputs(bs, 0, &[None; 3]) {
                return refuse(name, SUB_ROW);
            }
            let a = self.attributes(bs);
            let b = &rc.base_attributes;
            let numbers = [
                (a.stats[0], b.stats[0]),
                (a.stats[1], b.stats[1]),
                (a.stats[2], b.stats[2]),
                (a.lowest, b.lowest),
                (a.total, b.total),
                (a.devotion, b.devotion),
                (a.tribute, b.tribute),
            ];
            for (key, (new, old)) in numbers.into_iter().enumerate() {
                if new.to_bits() != old.to_bits() {
                    let (name, foreign) = push(&mut values, key, 0, new);
                    if foreign {
                        return refuse(name, SUB_READER);
                    }
                }
            }
            for bit in 0..12 {
                let new = a.conditions >> bit & 1;
                if new != b.conditions >> bit & 1 {
                    let (name, foreign) =
                        push(&mut values, KEY_CONDITIONS + bit, 1 + u32::from(new), 0.0);
                    if foreign {
                        return refuse(name, SUB_READER);
                    }
                }
            }
            for k in 0..3 {
                match (a.bonuses[k], b.bonuses[k]) {
                    (Some(new), Some(old)) if new.to_bits() != old.to_bits() => {
                        if rc.written[k] >= NONE - 1 {
                            return refuse(first, SUB_PRESENCE);
                        }
                        let name = self.arena_name(rc.written[k]);
                        let reads = self.sites.get(&name).copied().unwrap_or(0);
                        if reads & (SITE_OTHER | SITE_ATTRIBUTES) != 0
                            || reads & SITE_POOLS != 0 && POOL_BONUS[k].is_none()
                        {
                            return refuse(name, SUB_READER);
                        }
                        need[1] |= reads & SITE_POOLS != 0;
                        fresh[k] = Some(new);
                        values.push(BoundaryValue {
                            key: KEY_FRESH + k as u32,
                            kind: 0,
                            value: new,
                        });
                    }
                    (Some(_), Some(_)) | (None, None) => {}
                    _ => return refuse(first, SUB_PRESENCE),
                }
            }
        }
        if need[1] {
            if rc.flags & STEP_POOLS == 0 {
                return refuse(first, SUB_STEP_OFF);
            }
            if let Err(name) = self.step_inputs(bs, 1, &fresh) {
                return refuse(name, SUB_ROW);
            }
            let p = self.pools(bs);
            let b = &rc.base_pools;
            if p.ci != b.ci {
                return refuse(first, SUB_CI);
            }
            // ChaosInoculation (9) did not change.
            let outputs = [
                (0, 0, p.low, b.low),
                (1, 0, p.full, b.full),
                (2, 1, f64::from(p.overrides[0]), f64::from(b.overrides[0])),
                (3, 0, p.final_life, b.final_life),
                (4, 1, f64::from(p.overrides[1]), f64::from(b.overrides[1])),
                (5, 0, p.pools[1], b.pools[1]),
                (6, 1, f64::from(p.overrides[2]), f64::from(b.overrides[2])),
                (7, 0, p.pools[2], b.pools[2]),
                (8, 0, p.lowest, b.lowest),
                (10, 0, p.pools[0], b.pools[0]),
            ];
            for (i, kind, new, old) in outputs {
                if new.to_bits() != old.to_bits() {
                    let (kind, value) = if kind == 0 {
                        (0, new)
                    } else {
                        (1 + u32::from(new != 0.0), 0.0)
                    };
                    let (name, foreign) = push(&mut values, KEY_POOLS + i, kind, value);
                    if foreign {
                        return refuse(name, SUB_READER);
                    }
                }
            }
        }
        // Replaced bonus rows: fresh row ids after the counter rows
        for (k, value) in fresh.iter().enumerate() {
            if value.is_none() {
                continue;
            }
            let row = rc.written[k];
            let name = self.arena_name(row);
            let id = self.arena_len + COUNTER_NAMES.len() as u32 + k as u32;
            if let Some(t) = bs.buckets.chunks(3).position(|t| t[0] == name) {
                let (start, len) = (
                    bs.buckets[3 * t + 1] as usize,
                    bs.buckets[3 * t + 2] as usize,
                );
                for r in &mut bs.rows[start..start + len] {
                    if *r == row {
                        *r = id;
                    }
                }
            } else if let Some(&b) = self.by_name.get(&name) {
                let start = bs.rows.len();
                bs.rows.extend(
                    self.buckets[b]
                        .rows
                        .iter()
                        .map(|&r| if r == row { id } else { r }),
                );
                bs.buckets
                    .extend([name, start as u32, (bs.rows.len() - start) as u32]);
            }
        }
        bs.values = values;
        None
    }

    fn arena_name(&self, row: u32) -> u32 {
        self.arena_names[row as usize]
    }

    fn skill_order(&self, order: &[u32]) -> Vec<u32> {
        order
            .iter()
            .copied()
            .filter(|id| self.skill.contains(id))
            .collect()
    }

    /// Ok((reason, step, name, sub)); reason 0 is accepted.
    fn evaluate(
        &mut self,
        snapshot: &Snapshot,
        ids: &[i32],
    ) -> Result<(u32, u32, u32, u32), String> {
        let mut bs = std::mem::take(&mut self.scratch);
        if self.cross_check == 2 {
            let result = self.evaluate_full(snapshot, ids, &mut bs);
            self.scratch = bs;
            return result;
        }
        let mut result = self.evaluate_fast(snapshot, ids, &mut bs);
        if self.cross_check == 1 && result.is_ok() {
            let mut full = std::mem::take(&mut self.full);
            let expected = self.evaluate_full(snapshot, ids, &mut full);
            if let Err(message) = Self::same(&result, &bs, &expected, &full) {
                result = Err(format!(
                    "incremental delta differs from the full regroup: {message}"
                ));
            }
            self.full = full;
        }
        self.scratch = bs;
        result
    }

    /// Same refusal, or the same buckets, rows and counters in any bucket order.
    fn same(
        a: &Result<(u32, u32, u32, u32), String>,
        sa: &BoundaryScratch,
        b: &Result<(u32, u32, u32, u32), String>,
        sb: &BoundaryScratch,
    ) -> Result<(), String> {
        let (Ok(ra), Ok(rb)) = (a, b) else {
            return Err(format!("{a:?} against {b:?}"));
        };
        if ra != rb {
            return Err(format!("result {ra:?} against {rb:?}"));
        }
        if ra.0 != 0 {
            return Ok(());
        }
        let buckets = |buckets: &[u32], rows: &[u32]| {
            let mut out: Vec<(u32, Vec<u32>)> = buckets
                .chunks(3)
                .map(|t| (t[0], rows[t[1] as usize..(t[1] + t[2]) as usize].to_vec()))
                .collect();
            out.sort();
            out
        };
        if buckets(&sa.buckets, &sa.rows) != buckets(&sb.buckets, &sb.rows) {
            return Err("spliced buckets differ".into());
        }
        if buckets(&sa.enemy_buckets, &sa.enemy_rows) != buckets(&sb.enemy_buckets, &sb.enemy_rows)
        {
            return Err("enemy buckets differ".into());
        }
        let counters = |s: &BoundaryScratch| {
            s.m1.counters
                .iter()
                .map(|c| (c.code, c.value.to_bits()))
                .collect::<Vec<_>>()
        };
        if counters(sa) != counters(sb) {
            return Err("counters differ".into());
        }
        let values = |s: &BoundaryScratch| {
            let mut v: Vec<(u32, u32, u64)> = s
                .values
                .iter()
                .map(|v| (v.key, v.kind, v.value.to_bits()))
                .collect();
            v.sort_unstable();
            v
        };
        if sa.branched != sb.branched {
            return Err("branches differ".into());
        }
        if values(sa) != values(sb) {
            return Err("recomputed values differ".into());
        }
        Ok(())
    }

    /// The whole boundary: all snapshot rows, regrouped by name for both passes.
    fn evaluate_full(
        &self,
        snapshot: &Snapshot,
        ids: &[i32],
        bs: &mut BoundaryScratch,
    ) -> Result<(u32, u32, u32, u32), String> {
        bs.buckets.clear();
        bs.rows.clear();
        bs.changed.clear();
        bs.message.clear();
        let refuse = |reason| Ok((reason, NONE, NONE, 0));
        // 1. The overlay of snapshot.rs
        if let Some(reason) = snapshot.evaluate(ids, &mut bs.m1)? {
            return refuse(reason);
        }
        let s = &bs.m1;
        // 2. Flags
        if self.flags & NESTED != 0 {
            return refuse(NESTED_ENV);
        }
        if self.flags & MINION != 0 {
            return refuse(MINION_ENV);
        }
        if self.flags & UNHOOKED != 0 {
            return refuse(READ_LOG);
        }
        let Some((base, base_counters, base_skills, _)) = &self.base else {
            return refuse(CAPTURE_UNSTABLE);
        };
        if self.flags & UNSTABLE != 0 {
            return refuse(CAPTURE_UNSTABLE);
        }
        // 3. Nodes whose presence changes
        for &(node, allocated) in &s.entries {
            if allocated != s.remove {
                continue;
            }
            let id = snapshot.nodes[node as usize].id;
            if self.special.contains(&id) {
                return refuse(SPECIAL_NODE);
            }
            if self.skill.contains(&id) {
                return refuse(GRANTED_SKILL);
            }
        }
        // 4. Delta names
        bs.groups.fill(self, snapshot, s);
        let groups = &bs.groups;
        let mut first: Option<(u32, u32, u32)> = None; // (read order, name, sub)
        bs.blockers.clear();
        let blockers = &mut bs.blockers;
        let mut consider = |name: u32, sub: u32, changed: &mut Vec<u32>, splice: bool| {
            if splice && !changed.contains(&name) {
                changed.push(name);
            }
            // A reorder of a name whose every read is order-free is served;
            // the splice keeps the candidate's order for later steps.
            if let Some(&(_, _, free)) = self.reads.get(&name)
                && !(free && sub == SUB_REORDER)
                && !blockers.contains(&name)
            {
                blockers.push(name);
            }
            if let Some(&(order, _, free)) = self.reads.get(&name)
                && !(free && sub == SUB_REORDER)
                && first.is_none_or(|(o, _, _)| order < o)
            {
                first = Some((order, name, sub));
            }
        };
        for pass in 0..2 {
            for &name in base.names[pass].iter().chain(&groups.names[pass]) {
                let (a, b) = (base.get(pass, name), groups.get(pass, name));
                if a == b {
                    continue;
                }
                let mut sa = a.to_vec();
                let mut sb = b.to_vec();
                sa.sort_unstable();
                sb.sort_unstable();
                let sub = if sa == sb { SUB_REORDER } else { 0 };
                consider(name, sub, &mut bs.changed, pass == 1);
            }
        }
        for (code, c) in self.counters.iter().enumerate() {
            let find = |list: &[Counter]| {
                list.iter()
                    .find(|x| x.code as usize == code)
                    .map(|x| x.value.to_bits())
            };
            if find(base_counters) != find(&s.counters) {
                consider(c.name, 0, &mut bs.changed, true);
            }
        }
        // 5. Read names, unless only recomputed steps read them
        if let Some((_, name, sub)) = first
            && !self.recomputable(&bs.blockers)
        {
            let step = self.reads[&name].1;
            bs.message = match sub {
                SUB_REORDER => "reorder".into(),
                _ => String::new(),
            };
            return Ok((READ_NAME, step, name, sub));
        }
        // 6. Node-granted skills are collected in pairs order.
        if self.skill_order(&s.order[1]) != *base_skills {
            bs.message = "order".into();
            return Ok((GRANTED_SKILL, NONE, NONE, SUB_ORDER));
        }
        // 7. Splice, in name order as in evaluate_fast
        bs.changed.sort_unstable();
        let mut pass2 = Vec::new();
        for &name in &bs.changed {
            pass2.clear();
            pass2.extend(
                groups
                    .get(1, name)
                    .iter()
                    .map(|&row| self.m1_map[row as usize]),
            );
            self.splice(name, &pass2, &s.counters, &mut bs.rows, &mut bs.buckets);
        }
        Ok(self.finish(bs, first.is_some()))
    }
}

// ---------------------------------------------------------------------------
// FFI

/// One candidate's boundary. Arrays belong to the snapshot and stay valid
/// until its next boundary call or until it is freed.
#[repr(C)]
pub struct BoundaryResult {
    /// 0 accepted, otherwise the refusal reason (those of snapshot.rs, then 11 to 16)
    pub(super) reason: u32,
    /// Boundary strings, NONE if the reason has none
    pub(super) step: u32,
    pub(super) name: u32,
    /// 1 if a recomputed step takes other branches than in the base
    branched: u32,
    /// (name, offset, len) per player bucket that differs from the base;
    /// buckets_len counts triples
    pub(super) buckets: *const u32,
    pub(super) buckets_len: usize,
    /// Arena rows; fresh counter rows are arena size + counter code
    pub(super) rows: *const u32,
    pub(super) rows_len: usize,
    pub(super) counters: *const Counter,
    pub(super) counters_len: usize,
    /// bit 0 enemy store, 1-4 conditions and multipliers of both actors,
    /// 5 outputs, 6 skills
    unchanged: u64,
    message: *const u8,
    message_len: usize,
    /// Written values of recomputed steps that differ from the base, and the
    /// values of replaced bonus rows (key KEY_FRESH + k, row arena size + 5 + k)
    values: *const BoundaryValue,
    values_len: usize,
    /// Enemy buckets that differ from the base, like `buckets` and `rows`
    enemy_buckets: *const u32,
    enemy_buckets_len: usize,
    enemy_rows: *const u32,
    enemy_rows_len: usize,
}

#[repr(C)]
pub struct BoundaryRefusal {
    reason: u32,
    step: u32,
    name: u32,
    sub: u32,
    count: u64,
}

fn write(out: &mut BoundaryResult, message: &str) {
    out.message = message.as_ptr();
    out.message_len = message.len();
}

/// Attaches a PBBD buffer to a snapshot. On failure `*reason` points to
/// static text.
///
/// # Safety
/// `snapshot` is live and not used concurrently. `data` has `len` readable
/// bytes or is null. `reason` and `reason_len` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_snapshot_attach_boundary(
    snapshot: &mut Snapshot,
    data: *const u8,
    len: usize,
    reason: &mut *const u8,
    reason_len: &mut usize,
) -> i32 {
    let data = if data.is_null() {
        &[][..]
    } else {
        // SAFETY: the caller guarantees `len` readable bytes during this call.
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Boundary::load(snapshot, data)
    }));
    let text = match result {
        Ok(Ok(boundary)) => {
            snapshot.boundary = Some(Box::new(boundary));
            return OK;
        }
        Ok(Err(text)) => text,
        Err(_) => "boundary loader panicked",
    };
    (*reason, *reason_len) = (text.as_ptr(), text.len());
    if text == "boundary loader panicked" {
        PANIC
    } else {
        MALFORMED
    }
}

/// Evaluates one candidate up to the boundary.
///
/// # Safety
/// As for pob_snapshot_candidate.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_snapshot_boundary(
    snapshot: &mut Snapshot,
    ids: *const i32,
    count: usize,
    out: &mut BoundaryResult,
) -> i32 {
    let ids = if count == 0 {
        &[][..]
    } else {
        // SAFETY: the caller guarantees `count` readable IDs. They are not kept.
        unsafe { std::slice::from_raw_parts(ids, count) }
    };
    *out = BoundaryResult {
        reason: 0,
        step: NONE,
        name: NONE,
        branched: 0,
        buckets: std::ptr::null(),
        buckets_len: 0,
        rows: std::ptr::null(),
        rows_len: 0,
        counters: std::ptr::null(),
        counters_len: 0,
        unchanged: 0,
        message: std::ptr::null(),
        message_len: 0,
        values: std::ptr::null(),
        values_len: 0,
        enemy_buckets: std::ptr::null(),
        enemy_buckets_len: 0,
        enemy_rows: std::ptr::null(),
        enemy_rows_len: 0,
    };
    let Some(mut boundary) = snapshot.boundary.take() else {
        write(out, "no boundary attached");
        return MALFORMED;
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        boundary.evaluate(snapshot, ids)
    }));
    let code = match result {
        Err(_) => {
            boundary.scratch = BoundaryScratch::default();
            write(out, "boundary candidate panicked");
            PANIC
        }
        Ok(Err(message)) => {
            boundary.scratch.message = message;
            write(out, &boundary.scratch.message);
            MALFORMED
        }
        Ok(Ok((reason, step, name, sub))) => {
            *boundary
                .histogram
                .entry((reason, step, name, sub))
                .or_default() += 1;
            let bs = &boundary.scratch;
            (out.reason, out.step, out.name) = (reason, step, name);
            write(out, &bs.message);
            if reason == 0 {
                out.buckets = bs.buckets.as_ptr();
                out.buckets_len = bs.buckets.len() / 3;
                out.rows = bs.rows.as_ptr();
                out.rows_len = bs.rows.len();
                out.counters = bs.m1.counters.as_ptr();
                out.counters_len = bs.m1.counters.len();
                out.values = bs.values.as_ptr();
                out.values_len = bs.values.len();
                out.enemy_buckets = bs.enemy_buckets.as_ptr();
                out.enemy_buckets_len = bs.enemy_buckets.len() / 3;
                out.enemy_rows = bs.enemy_rows.as_ptr();
                out.enemy_rows_len = bs.enemy_rows.len();
                // Bit 0 enemy store, bit 1 player conditions, bit 2 player
                // multipliers, bit 5 outputs
                let mut unchanged = 0x7F;
                if !bs.enemy_buckets.is_empty() {
                    unchanged &= !1;
                }
                for v in &bs.values {
                    let bit = match v.key as usize {
                        KEY_CONDITIONS..KEY_POOLS | KEY_FULL_LIFE => 2,
                        key if key < KEY_CHARGES + charges::OUTPUTS => 32,
                        key if key < KEY_MISC => 4,
                        key if key < KEYS => 32,
                        _ => 0,
                    };
                    unchanged &= !bit;
                }
                out.unchanged = unchanged;
                out.branched = bs.branched.into();
            }
            OK
        }
    };
    snapshot.boundary = Some(boundary);
    code
}

/// The final values of the last candidate pob_snapshot_boundary served
/// (Life, Mana, Str, Dex, Int, TotalAttr) into `out`. Returns 0 to serve,
/// otherwise 1 final values off for this build, 2 a row the kernels do not
/// model (`*name` its boundary string), 3 a recomputed step off.
///
/// # Safety
/// `out` has room for six numbers. Call only right after a served candidate.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_boundary_final(
    snapshot: &mut Snapshot,
    out: *mut f64,
    name: &mut u32,
) -> u32 {
    *name = NONE;
    let Some(mut boundary) = snapshot.boundary.take() else {
        return FINAL_OFF;
    };
    let code = if boundary.recompute.final_off.is_some() {
        FINAL_OFF
    } else {
        let mut bs = std::mem::take(&mut boundary.scratch);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            boundary.final_values(&mut bs)
        }));
        boundary.scratch = bs;
        match result {
            Ok(Ok(values)) => {
                // SAFETY: the caller guarantees room for six numbers.
                unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), out, FINALS) };
                FINAL_OK
            }
            Ok(Err((code, n))) => {
                *name = n;
                code
            }
            Err(_) => FINAL_OFF,
        }
    };
    snapshot.boundary = Some(boundary);
    code
}

/// Why the final values are off for this build, or an empty string.
///
/// # Safety
/// `out` has room for `capacity` bytes or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_boundary_final_off(
    snapshot: &Snapshot,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let text = snapshot
        .boundary
        .as_ref()
        .map(|b| b.recompute.final_off.clone().unwrap_or_default())
        .unwrap_or_else(|| "no boundary attached".into());
    if !out.is_null() {
        // SAFETY: the caller guarantees `capacity` writable bytes.
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len().min(capacity)) };
    }
    text.len()
}

/// Copies up to `capacity` names of every read name in D of the last
/// candidate (shadow diagnostics). Returns the count.
///
/// # Safety
/// `out` is null or has room for `capacity` names.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_boundary_blockers(
    snapshot: &Snapshot,
    out: *mut u32,
    capacity: usize,
) -> usize {
    let Some(b) = snapshot.boundary.as_ref() else {
        return 0;
    };
    let names = &b.scratch.blockers;
    if !out.is_null() {
        for (i, &name) in names.iter().take(capacity).enumerate() {
            // SAFETY: the caller guarantees room for `capacity` names.
            unsafe { *out.add(i) = name };
        }
    }
    names.len()
}

/// Copies up to `capacity` bytes of the reasons, comma separated, why load
/// switched recomputed steps off, and stores the remaining step flags.
/// Returns the text length, or usize::MAX without a boundary.
///
/// # Safety
/// `out` is null or has room for `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_boundary_recompute(
    snapshot: &Snapshot,
    flags: &mut u32,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Some(b) = snapshot.boundary.as_ref() else {
        return usize::MAX;
    };
    *flags = b.recompute.flags;
    let text = b.recompute.off.join(",");
    if !out.is_null() {
        // SAFETY: the caller provides `capacity` writable bytes.
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len().min(capacity)) };
    }
    text.len()
}

/// Sets the full-regroup mode: 0 off, 1 cross-check every candidate, 2 the
/// full regroup alone. Returns MALFORMED without a boundary or for another mode.
#[unsafe(no_mangle)]
pub extern "C" fn pob_boundary_cross_check(snapshot: &mut Snapshot, mode: i32) -> i32 {
    match snapshot.boundary.as_mut() {
        Some(b) if (0..=2).contains(&mode) => {
            b.cross_check = mode;
            OK
        }
        _ => MALFORMED,
    }
}

/// Copies up to `capacity` refusal histogram entries, accepted included as
/// reason 0. Returns the entry count.
///
/// # Safety
/// `out` is null or has room for `capacity` entries.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_boundary_histogram(
    snapshot: &Snapshot,
    out: *mut BoundaryRefusal,
    capacity: usize,
) -> usize {
    let Some(boundary) = &snapshot.boundary else {
        return 0;
    };
    if !out.is_null() {
        for (i, (&(reason, step, name, sub), &count)) in
            boundary.histogram.iter().take(capacity).enumerate()
        {
            // SAFETY: the caller provides room for `capacity` entries.
            unsafe {
                out.add(i).write(BoundaryRefusal {
                    reason,
                    step,
                    name,
                    sub,
                    count,
                })
            };
        }
    }
    boundary.histogram.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows 10 (before the second pass), 11 (second pass), 12 (not appended
    /// in the capture), 13 (the last row appended before the step, sequence
    /// 5) and 14 (the first row appended after the step began, sequence 6).
    fn bucket() -> Bucket {
        Bucket {
            name: 0,
            pre: 1,
            pass2: 1,
            rows: vec![10, 11, 12, 13, 14],
            seq: vec![0, 0, 0, 5, 6],
            _steps: vec![0; 5],
        }
    }

    #[test]
    fn step_cut_keeps_rows_up_to_the_step() {
        let b = bucket();
        let mut out = Vec::new();
        step_cut(Some(&b), None, 5, &mut out);
        assert_eq!(out, [10, 11, 12, 13]);
        // The candidate replaces the second-pass row by two rows.
        step_cut(Some(&b), Some(&[10, 20, 21, 12, 13, 14]), 5, &mut out);
        assert_eq!(out, [10, 20, 21, 12, 13]);
        // A step that starts after row 14
        step_cut(Some(&b), None, 6, &mut out);
        assert_eq!(out, [10, 11, 12, 13, 14]);
        // No base bucket: only second-pass rows of the candidate
        step_cut(None, Some(&[20]), 5, &mut out);
        assert_eq!(out, [20]);
    }
}
