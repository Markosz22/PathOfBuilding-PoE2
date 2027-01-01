//! Ranks passive nodes without Lua. calcs.initEnv ends with the modifiers of the player, and a
//! candidate changes nothing else there than the rows of its nodes. calc/chain.rs calculates
//! calcs.perform from that state. Every thread has its own scratch memory. A candidate that either of
//! them refuses gets a code and goes to Lua.
use super::boundary::{GRANTED_SKILL, READ_NAME, SPECIAL_NODE};
use super::delta::{Delta, Nodes};
use super::*;
use crate::calc::Refuse;
use crate::calc::chain::{Actors, Chain, Lane, Parts, Skill};
use crate::calc::data::{Build, OffenceSkill};
use crate::calc::names::Field;
use crate::store::Sym;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[path = "rank_shadow.rs"]
mod shadow;

/// Codes from here on are refusals of the chain, below are those of the nodes.
const CHAIN: u32 = 100;
/// Candidates that a thread takes at once
const TAKE: usize = 16;

/// The modifier with the number of allocated nodes of a kind, which calcs.initEnv adds between its
/// node passes if there are any
struct Count {
    /// String of the snapshot
    name: u32,
    /// In the pack
    row: u32,
    /// Whether the base has it, and where in the bucket it belongs
    present: bool,
    at: usize,
}

/// What calcs.initEnv makes of the nodes. Names are strings of the snapshot, rows those of the pack.
struct Entry {
    nodes: Nodes,
    /// Symbol of each string
    names: Vec<Sym>,
    /// By name: the rows in front of those of the second node pass, and behind them
    around: Vec<[Vec<u32>; 2]>,
    counts: [Count; 5],
    /// The values of the base
    base: Vec<Counter>,
    /// Names that calcs.initEnv reads, and whether every read gives the same in any order
    reads: Vec<Option<bool>>,
    /// IDs of nodes that CalcSetup.lua names
    special: Vec<u32>,
    /// By node, whether it grants a skill, and those of the base in order
    grants: Vec<bool>,
    granting: Vec<u32>,
}

impl Entry {
    /// `words` as entryWords of NativeChain.lua writes them. Or why the nodes of the base are refused,
    /// and with them every candidate
    fn new(
        snapshot: &Snapshot,
        chain: &mut Chain,
        words: &[u32],
    ) -> Result<Result<Entry, u32>, String> {
        let mut words = words.iter().copied();
        let mut word = || words.next().ok_or("the words end early");
        let strings = snapshot.texts.len();
        let mut counts = Vec::new();
        for _ in 0..5 {
            counts.push(Count {
                name: word()?,
                row: word()?,
                present: word()? != 0,
                at: word()? as usize,
            });
        }
        // By name: rows before the second pass, and rows from it
        let mut lens = vec![[0; 2]; strings];
        for _ in 0..word()? {
            let name = word()? as usize;
            *lens.get_mut(name).ok_or("unknown name")? = [word()? as usize, word()? as usize];
        }
        let mut reads = vec![None; strings];
        for _ in 0..word()? {
            let name = word()? as usize;
            *reads.get_mut(name).ok_or("unknown name")? = Some(word()? != 0);
        }
        let special = (0..word()?).map(|_| word()).collect::<Result<_, _>>()?;
        let mut grants = vec![false; snapshot.nodes.len()];
        for _ in 0..word()? {
            *grants.get_mut(word()? as usize).ok_or("unknown node")? = true;
        }
        if words.next().is_some() {
            return Err("words are left".into());
        }

        let mut s = Scratch::default();
        if let Some(reason) = snapshot.evaluate(&[], &mut s)? {
            return Ok(Err(reason));
        }
        let rows = snapshot.rows.iter().map(|row| (row.name, row.store_row));
        let rows: Vec<_> = rows.collect();
        let names: Vec<_> = snapshot
            .texts
            .iter()
            .map(|text| chain.symbol(text))
            .collect();
        for &(name, row) in &rows {
            if chain.row_name(row) != Some(names[name as usize]) {
                return Err("a row of the nodes is not in the pack".into());
            }
        }
        let mut second = vec![Vec::new(); strings];
        for &row in &s.rows[1] {
            let (name, row) = rows[row as usize];
            second[name as usize].push(row);
        }
        let mut around = Vec::new();
        for (name, rows) in chain.buckets(&names).into_iter().enumerate() {
            let [before, len] = lens[name];
            let behind = before + len;
            if rows.get(before..behind) == Some(&second[name][..]) {
                around.push([rows[..before].to_vec(), rows[behind..].to_vec()]);
                continue;
            }
            // Its order is refused as well then.
            if reads[name].is_none() {
                return Err("the modifiers of the nodes are not where Lua puts them".into());
            }
            reads[name] = Some(false);
            around.push(Default::default());
        }
        for count in &counts {
            let at = around.get(count.name as usize).map(|around| &around[0]);
            if at.is_none_or(|rows| count.at + usize::from(count.present) > rows.len()) {
                return Err("a count is not where Lua puts it".into());
            }
        }
        let by_id = |id: &&u32| grants[snapshot.by_id[**id as usize] as usize];
        Ok(Ok(Entry {
            nodes: Nodes::new(snapshot, &s, &rows)?,
            names,
            around,
            counts: counts.try_into().map_err(|_| "not five counts")?,
            reads,
            special,
            granting: s.order[1].iter().filter(by_id).copied().collect(),
            grants,
            base: s.counters,
        }))
    }

    /// The names whose modifiers a candidate changes, in `d`, or why it is refused
    fn changes(
        &self,
        snapshot: &Snapshot,
        ids: &[i32],
        s: &mut Scratch,
        d: &mut Delta,
    ) -> Result<Option<u32>, String> {
        if let Some(reason) = snapshot.evaluate_orders(ids, s, &self.nodes.known)? {
            return Ok(Some(reason));
        }
        for &(node, allocated) in &s.entries {
            if allocated != s.remove {
                continue;
            }
            if self.special.contains(&snapshot.nodes[node as usize].id) {
                return Ok(Some(SPECIAL_NODE));
            }
            if self.grants[node as usize] {
                return Ok(Some(GRANTED_SKILL));
            }
        }
        d.start(self.names.len(), snapshot.nodes.len());
        let mut read = false;
        self.nodes.changes(snapshot, s, d, |name, order| {
            let known = self.reads[name as usize];
            read |= known.is_some_and(|free| !(free && order));
        });
        for (count, code) in self.counts.iter().zip(0..) {
            let value = |list: &[Counter]| {
                let own = list.iter().find(|own| own.code == code);
                own.map(|own| own.value.to_bits())
            };
            if value(&self.base) != value(&s.counters) {
                d.change(count.name);
                read |= self.reads[count.name as usize].is_some();
            }
        }
        if read {
            return Ok(Some(READ_NAME));
        }
        // CalcSetup.lua collects their skills in the order of the nodes.
        let grants = |id: &&u32| self.grants[snapshot.by_id[**id as usize] as usize];
        if !self.granting.iter().eq(s.order[1].iter().filter(grants)) {
            return Ok(Some(GRANTED_SKILL));
        }
        self.nodes.collect(snapshot, s, d);
        Ok(None)
    }

    /// The candidate's modifiers in place of the base's
    fn put(&self, chain: &Chain, lane: &mut Lane, memory: &mut Memory) -> Result<(), Refuse> {
        let (s, d, rows) = (&memory.nodes, &memory.delta, &mut memory.rows);
        for (&name, own) in d.changed.iter().zip(&d.rows) {
            let [before, behind] = &self.around[name as usize];
            rows.clear();
            rows.extend(before.iter().map(|&row| (row, None)));
            if let Some(code) = self.counts.iter().position(|count| count.name == name) {
                let count = &self.counts[code];
                if count.present {
                    rows.remove(count.at);
                }
                if let Some(own) = s.counters.iter().find(|own| own.code as usize == code) {
                    rows.insert(count.at, (count.row, Some(own.value)));
                }
            }
            rows.extend(own.iter().chain(behind).map(|&row| (row, None)));
            chain.set_rows(lane, self.names[name as usize], rows)?;
        }
        Ok(())
    }
}

/// Shared by the threads
struct Core {
    chain: Chain,
    build: Box<Build>,
    entry: Result<Entry, u32>,
    stats: Vec<Field>,
    /// Distinct refusals of the chain. The code is CHAIN + position.
    refusals: Mutex<Vec<String>>,
}

#[derive(Default)]
struct Memory {
    nodes: Scratch,
    delta: Delta,
    rows: Vec<(u32, Option<f64>)>,
}

pub(super) struct Rank {
    core: Core,
    /// Never locked, only so that threads can share the snapshot
    threads: Mutex<Vec<(Memory, Lane)>>,
}

/// What Lua knows about the pack
#[repr(C)]
pub struct RankInput {
    pack: *const u8,
    pack_len: usize,
    player: u32,
    mod_db: u32,
    enemy_db: u32,
    env_db: u32,
    /// NONE without env.player.partyMembers
    party_members: u32,
    skills: *const u32,
    skills_len: usize,
    /// For Entry::new
    entry: *const u32,
    entry_len: usize,
    /// For Chain::load
    perform: *const u32,
    perform_len: usize,
    /// Names of the stats, one per line
    stats: *const u8,
    stats_len: usize,
    /// The main skill from pob_data_skill, or null without a stat of calcs.offence. Then what
    /// offence_place.rs reads
    skill: *mut OffenceSkill,
    attach: *const u32,
    attach_len: usize,
}

/// `parts` of pob_rank
fn parts(bits: u32) -> Parts {
    Parts {
        estimations: bits & 1 != 0,
        offence: bits & 2 != 0,
    }
}

impl Core {
    /// The code for a refusal of the chain
    fn refusal(&self, why: Refuse) -> u32 {
        let why = why.text();
        let mut list = self
            .refusals
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let at = list.iter().position(|text| *text == why);
        let at = at.unwrap_or_else(|| {
            list.push(why);
            list.len() - 1
        });
        CHAIN + at as u32
    }

    /// The stats from `first` on of a candidate, or of the base for None. Ok(0) if they are valid.
    fn candidate(
        &self,
        snapshot: &Snapshot,
        (memory, lane): &mut (Memory, Lane),
        ids: Option<&[i32]>,
        (first, parts): (usize, Parts),
        out: &mut [f64],
    ) -> Result<u32, String> {
        let mut entry = None;
        if let Some(ids) = ids {
            let own = match &self.entry {
                Ok(own) => own,
                Err(reason) => return Ok(*reason),
            };
            let (s, d) = (&mut memory.nodes, &mut memory.delta);
            if let Some(reason) = own.changes(snapshot, ids, s, d)? {
                return Ok(reason);
            }
            entry = Some(own);
        }
        self.chain.reset(lane, &self.build);
        let entered = entry.map_or(Ok(()), |own| own.put(&self.chain, lane, memory));
        let result = entered
            .and_then(|()| self.chain.run(lane, &self.build, parts))
            .and_then(|()| {
                for (value, &field) in out.iter_mut().zip(&self.stats[first..]) {
                    *value = self.chain.stat(lane, field)?;
                }
                Ok(())
            });
        Ok(match result {
            Ok(()) => 0,
            Err(why) => self.refusal(why),
        })
    }
}

impl Rank {
    /// Several threads take the candidates in turn. `ends` are the ends of their ids.
    #[allow(clippy::too_many_arguments)]
    fn batch(
        &mut self,
        snapshot: &Snapshot,
        ids: &[i32],
        ends: &[u32],
        what: (usize, Parts),
        threads: usize,
        values: &mut [f64],
        codes: &mut [u32],
    ) -> Result<(), String> {
        let width = values.len() / ends.len().max(1);
        let threads = threads.clamp(1, ends.len().div_ceil(TAKE).max(1));
        let kept = self.threads.get_mut().map_err(|_| "poisoned")?;
        let mut scratch = std::mem::take(kept);
        while scratch.len() < threads {
            let lane = self.core.chain.lane(&self.core.build)?;
            scratch.push((Memory::default(), lane));
        }
        let core = &self.core;
        let next = AtomicUsize::new(0);
        // Each part goes to the one thread that takes it.
        let parts: Vec<_> = values
            .chunks_mut(TAKE * width)
            .zip(codes.chunks_mut(TAKE))
            .map(|part| Mutex::new(Some(part)))
            .collect();
        let work = |scratch: &mut (Memory, Lane)| -> Result<(), String> {
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(part) = parts.get(at) else {
                    return Ok(());
                };
                let part = part.lock().map_err(|_| "a part is poisoned")?.take();
                let (values, codes) = part.ok_or("a part is taken twice")?;
                for (i, (out, code)) in values.chunks_mut(width).zip(codes).enumerate() {
                    let k = at * TAKE + i;
                    let start = k.checked_sub(1).map_or(0, |before| ends[before]) as usize;
                    let own = &ids[start..ends[k] as usize];
                    *code = core.candidate(snapshot, scratch, Some(own), what, out)?;
                }
            }
        };
        let results: Vec<_> = std::thread::scope(|scope| {
            let (own, others) = scratch[..threads].split_at_mut(1);
            let others: Vec<_> = others
                .iter_mut()
                .map(|scratch| scope.spawn(|| work(scratch)))
                .collect();
            let own = catch_unwind(AssertUnwindSafe(|| work(&mut own[0])));
            let others = others.into_iter().map(|thread| thread.join());
            std::iter::once(own).chain(others).collect()
        });
        // The scratch memory of a failed batch is dropped.
        for result in results {
            result.map_err(|_| "a ranking thread panicked")??;
        }
        *kept = scratch;
        Ok(())
    }
}

fn message(out: *mut u8, capacity: usize, text: &str) {
    if capacity == 0 {
        return;
    }
    let len = text.len().min(capacity - 1);
    // SAFETY: the callers pass room for `capacity` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), out, len);
        out.add(len).write(0);
    }
}

/// Prepares the ranking. Takes over `build` and `input.skill`, also when it fails.
/// Returns 0, or 1 with the reason in `why`.
///
/// # Safety
/// `build` comes from pob_data_build and `input.skill` from pob_data_skill. Neither is used again. The pointers of `input` have as many
/// elements as it says, and `why` has room for `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_rank_attach(
    snapshot: &mut Snapshot,
    build: *mut Build,
    input: &RankInput,
    why: *mut u8,
    capacity: usize,
) -> i32 {
    // SAFETY: guaranteed by the caller.
    let (build, pack, skills, entry, perform, stats) = unsafe {
        (
            Box::from_raw(build),
            crate::store::bytes(input.pack, input.pack_len),
            list(input.skills, input.skills_len),
            list(input.entry, input.entry_len),
            list(input.perform, input.perform_len),
            crate::store::bytes(input.stats, input.stats_len),
        )
    };
    let skill = (!input.skill.is_null()).then(|| {
        // SAFETY: guaranteed by the caller.
        let (data, attach) = unsafe {
            (
                Box::from_raw(input.skill),
                list(input.attach, input.attach_len),
            )
        };
        let attach = attach.to_vec();
        Skill { attach, data }
    });
    let actors = Actors {
        player: input.player,
        mod_db: input.mod_db,
        enemy_db: input.enemy_db,
        env_db: input.env_db,
        party_members: input.party_members,
        skills: skills.to_vec(),
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        snapshot.rank = None;
        let mut chain = Chain::load(pack, actors, skill, perform)?;
        let entry = Entry::new(snapshot, &mut chain, entry)?;
        let stats = stats.split(|&c| c == b'\n').filter(|line| !line.is_empty());
        let stats = stats.map(|name| chain.output(name)).collect();
        let core = Core {
            chain,
            build,
            entry,
            stats,
            refusals: Mutex::default(),
        };
        let threads = Mutex::default();
        snapshot.rank = Some(Box::new(Rank { core, threads }));
        Ok::<(), String>(())
    }));
    match result {
        Ok(Ok(())) => 0,
        Ok(Err(text)) => {
            message(why, capacity, &text);
            1
        }
        Err(_) => {
            message(why, capacity, "panicked");
            1
        }
    }
}

/// # Safety
/// `data` has `len` elements, or `len` is 0.
unsafe fn list<'a, T>(data: *const T, len: usize) -> &'a [T] {
    if len == 0 {
        return &[];
    }
    // SAFETY: guaranteed by the caller.
    unsafe { std::slice::from_raw_parts(data, len) }
}

/// `width` stats from the stat `first` on, of the base if `ends` is null, else of `count`
/// candidates. `needs` has 1 if they need calcs.buildDefenceEstimations and 2 if they need
/// calcs.offence. `codes` gets 0 for a candidate whose values are valid, otherwise why it is refused.
/// Returns 0, or 1 with the reason in `why`.
///
/// # Safety
/// `ends` has `count` ascending elements, `ids` as many as the last one says, `values`
/// `count * width`, `codes` `count`, and `why` room for `capacity` bytes.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_rank(
    snapshot: &mut Snapshot,
    ids: *const i32,
    ends: *const u32,
    count: usize,
    first: usize,
    width: usize,
    needs: u32,
    threads: usize,
    values: *mut f64,
    codes: *mut u32,
    why: *mut u8,
    capacity: usize,
) -> i32 {
    let result = match snapshot.rank.take() {
        None => Err("no ranking attached".to_string()),
        Some(mut rank) => {
            let what = (first, parts(needs));
            let result = catch_unwind(AssertUnwindSafe(|| {
                if width == 0 || count == 0 || first + width > rank.core.stats.len() {
                    return Err("nothing to rank".to_string());
                }
                // SAFETY: guaranteed by the caller.
                let (values, codes) = unsafe {
                    (
                        std::slice::from_raw_parts_mut(values, count * width),
                        std::slice::from_raw_parts_mut(codes, count),
                    )
                };
                if ends.is_null() {
                    let lane = rank.core.chain.lane(&rank.core.build)?;
                    let mut scratch = (Memory::default(), lane);
                    let base = &mut values[..width];
                    codes[0] = rank
                        .core
                        .candidate(snapshot, &mut scratch, None, what, base)?;
                    return Ok(());
                }
                // SAFETY: guaranteed by the caller.
                let ends = unsafe { list(ends, count) };
                if !ends.is_sorted() {
                    return Err("the ends are not ascending".into());
                }
                // SAFETY: guaranteed by the caller.
                let ids = unsafe { list(ids, ends[count - 1] as usize) };
                rank.batch(snapshot, ids, ends, what, threads, values, codes)
            }));
            snapshot.rank = Some(rank);
            result.unwrap_or_else(|_| Err("panicked".into()))
        }
    };
    match result {
        Ok(()) => 0,
        Err(text) => {
            message(why, capacity, &text);
            1
        }
    }
}

/// The text of a code of pob_rank that is at least 100, cut to `capacity`
///
/// # Safety
/// `out` has room for `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_rank_refusal(
    snapshot: &Snapshot,
    code: u32,
    out: *mut u8,
    capacity: usize,
) {
    let rank = snapshot.rank.as_ref();
    let list = rank.and_then(|rank| rank.core.refusals.lock().ok());
    let text = list.as_ref().and_then(|list| {
        let at = code.checked_sub(CHAIN)?;
        list.get(at as usize)
    });
    message(out, capacity, text.map_or("", |text| text));
}
