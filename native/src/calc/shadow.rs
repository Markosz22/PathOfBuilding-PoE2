//! Runs a ported slice on the state at the entry of calcs.defence and hands the
//! whole state to native/audit/shadow_defence.lua, which compares it with Lua.
//! Production does not call it.
use super::Refuse;
use super::data::{Build, put_text, put_u32, shared};
use super::defence::{self, Actor, Branch, Branches, Defence, Reserved};
use super::names::{Field, Key, Name, Slot, field, name};
use super::output::Frame;
use super::query::{Binding, Calc, Db, FrameId, Reads};
use crate::store::{Cfg, MORE, NONE, Overlay, Snapshot, Sym, Tag, Text, Value, View, bytes};
use std::collections::HashMap;
use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

/// One base build with the overlay of the current candidate
pub struct Shadow {
    base: Snapshot,
    over: Overlay,
    binding: Binding,
    reads: Reads,
    actor: Actor,
    reserved: Reserved,
    branches: Branches,
    /// The last refusal, or the last state
    out: Vec<u8>,
}

struct Words<'a>(std::slice::Iter<'a, u32>);

impl Words<'_> {
    fn word(&mut self) -> Result<u32, String> {
        self.0.next().copied().ok_or("truncated message".into())
    }
    fn number(&mut self) -> Result<f64, String> {
        let [low, high] = [self.word()?, self.word()?].map(u64::from);
        Ok(f64::from_bits(high << 32 | low))
    }
}

/// How far a run goes
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// The entry state alone
    Entry,
    /// calcs.defence up to the end of block
    Block,
    /// Then damageReductions and doActorNightguard, which run later
    Helpers,
    /// calcs.defence up to the last doActorNightguard
    Primary,
}

impl Shadow {
    /// `attach` has the numbers of the player and the enemy among the actors, their
    /// stores, and the store of each skill. The pack lists one cfg per skill.
    fn load(pack: &[u8], attach: &[u32]) -> Result<Shadow, String> {
        let mut base = Snapshot::load(pack)?;
        let data = shared().ok_or("the static data is missing")?;
        let known = |id: &u32, len: usize| (*id as usize) < len;
        let [player, _enemy, mod_db, enemy_db, skills @ ..] = attach else {
            return Err("truncated attach message".into());
        };
        let stores = [mod_db, enemy_db].into_iter().chain(skills);
        if !known(player, base.actors.len())
            || !stores.into_iter().all(|id| known(id, base.stores.len()))
        {
            return Err("unknown actor or store".into());
        }
        let mut binding = Binding::install(&mut base);
        let symbols = base.arena.strings.iter().zip(0..);
        let symbols: HashMap<&[u8], Sym> = symbols.map(|(text, sym)| (&*text.bytes, sym)).collect();
        let more = &base.arena.strings[MORE as usize].bytes;
        let digits = data.high_precision_mods.0.iter();
        // A name without a symbol has no modifier.
        let digits = digits
            .filter(|(_, kind, _)| kind == more)
            .filter_map(|(name, _, digits)| Some((*symbols.get(&**name)?, *digits as u32)));
        binding.set_precision(digits.collect());
        let slots = Slot::ALL.map(|slot| {
            let text = Slot::TEXTS[slot.at()].as_bytes();
            symbols.get(text).copied().ok_or(text)
        });
        let slots = slots.map(|known| {
            known.unwrap_or_else(|text| {
                base.arena.strings.push(Text {
                    bytes: text.into(),
                    number: None,
                });
                base.counts.strings += 1;
                base.counts.strings - 1
            })
        });
        let mut over = Overlay::new(&base);
        if skills
            .len()
            .checked_sub(1)
            .is_some_and(|last| over.cfgs.packed(last).is_none())
            || over.cfgs.packed(skills.len()).is_some()
        {
            return Err("not one cfg per skill".into());
        }
        let dot_cfg = over.cfgs.add(Cfg {
            flags: Some(data.dot),
            keywords: Some(0),
            ..Cfg::default()
        });
        let slot_cfgs = slots.map(|slot| {
            over.cfgs.add(Cfg {
                slot_name: Value::Str(slot),
                ..Cfg::default()
            })
        });
        let empty_cfg = over.cfgs.add(Cfg::default());
        over.cfgs.keep();
        let actor = Actor {
            mod_db: Db(*mod_db),
            enemy_db: Db(*enemy_db),
            output: FrameId(*player),
            id: *player,
            skill_mod_lists: skills.iter().map(|&id| Db(id)).collect(),
            dot_cfg,
            slot_cfgs,
            empty_cfg,
        };
        Ok(Shadow {
            reads: Reads::new(&base),
            base,
            over,
            binding,
            actor,
            reserved: Reserved::default(),
            branches: Branches::default(),
            out: Vec::new(),
        })
    }

    /// Resets to the base and applies what the boundary changes for a candidate.
    fn enter(&mut self, build: &Build, message: &[u32]) -> Result<(), String> {
        let Shadow { base, over, .. } = self;
        over.reset(base);
        self.reserved.reset(build);
        let (refused, failed) = (|why| format!("{why:?}"), |why| format!("{why:?}"));
        let mut r = Words(message.iter());
        let store = self.actor.mod_db.0;
        let mut rows = Vec::new();
        for _ in 0..r.word()? {
            let store = [store, self.actor.enemy_db.0][(r.word()? != 0) as usize];
            let name = r.word()?;
            rows.clear();
            for _ in 0..r.word()? {
                let (id, fresh, value) = (r.word()?, r.word()?, r.number()?);
                rows.push((id, (fresh != 0).then_some(value)));
            }
            over.set_rows(base, store, name, &rows).map_err(refused)?;
        }
        for _ in 0..r.word()? {
            let (table, sym, kind, x) = (r.word()?, r.word()?, r.word()?, r.number()?);
            let value = match kind {
                0 => Value::Num(x),
                1 => Value::False,
                2 => Value::True,
                3 => Value::Nil,
                _ => return Err("unknown value".into()),
            };
            let text = base.arena.strings.get(sym as usize).ok_or("unknown text")?;
            let frame = self.actor.output.0;
            match table {
                0 if over.frames.set(frame, Field::find(sym, &text.bytes), value) => {}
                0 => return Err("the player has no output".into()),
                1 => over
                    .set_condition(base, store, sym, value)
                    .map_err(failed)?,
                2 => over
                    .set_multiplier(base, store, sym, value)
                    .map_err(failed)?,
                _ => return Err("unknown table".into()),
            }
        }
        if r.0.next().is_some() {
            return Err("the message has extra words".into());
        }
        Ok(())
    }

    fn run(&mut self, build: &Build, message: &[u32], part: Part) -> Result<(), String> {
        self.enter(build, message)?;
        if build.skills.len() != self.actor.skill_mod_lists.len() {
            return Err("the data has another number of skills".into());
        }
        if part == Part::Entry {
            return Ok(());
        }
        self.branches.0.iter().for_each(|word| word.set(0));
        let mut slice = Defence {
            calc: Calc {
                base: &self.base,
                over: &mut self.over,
                binding: &self.binding,
                reads: Some(&self.reads),
            },
            data: shared().ok_or("the static data is missing")?,
            build,
            actor: &self.actor,
            reserved: &mut self.reserved,
            branches: &self.branches,
        };
        let mut result = slice.until_block();
        if part == Part::Helpers {
            result = result.and_then(|()| helpers(&mut slice));
        }
        if part == Part::Primary {
            result = result.and_then(|()| slice.primary_defences().map(drop));
        }
        result.map_err(|refuse| match refuse {
            Refuse::Unsupported(why) => why.into(),
            Refuse::Raises(why) => format!("raises: {why}"),
            other => format!("raises: {other:?}"),
        })
    }

    fn value(&self, out: &mut Vec<u8>, value: Value) {
        match value {
            Value::Nil => put_u32(out, 0),
            Value::False => put_u32(out, 1),
            Value::True => put_u32(out, 2),
            Value::Num(x) => {
                put_u32(out, 3);
                out.extend(x.to_le_bytes());
            }
            Value::Str(sym) => {
                put_u32(out, 4);
                self.text(out, sym);
            }
            Value::Ref(id) => {
                put_u32(out, 5);
                put_u32(out, id as usize);
            }
            // The state holds no scaled copies.
            Value::Scaled(..) => put_u32(out, 6),
        }
    }
    fn text(&self, out: &mut Vec<u8>, sym: Sym) {
        put_text(out, &self.view().text(sym).bytes);
    }
    fn view(&self) -> View<'_> {
        View {
            base: &self.base,
            over: &self.over,
        }
    }
    fn frame(&self, out: &mut Vec<u8>, frame: Option<&Frame>) {
        let Some(frame) = frame else {
            return put_u32(out, 0);
        };
        put_u32(out, 1);
        put_u32(out, frame.entries().count());
        for (index, value) in frame.entries() {
            match index.checked_sub(field::COUNT) {
                Some(sym) => self.text(out, sym as Sym),
                None => put_text(out, field::texts().all[index].as_bytes()),
            }
            self.value(out, value);
        }
    }
    /// Everything that the slice may write, and what it must leave alone.
    fn state(&self) -> Result<Vec<u8>, String> {
        let (view, out) = (self.view(), &mut Vec::new());
        let frames = self.over.frames.used();
        put_u32(out, frames.len());
        for frame in frames {
            self.frame(out, frame.as_ref());
        }
        let stores = [self.actor.mod_db.0, self.actor.enemy_db.0];
        let others = self.over.changed_stores().iter();
        put_u32(out, others.filter(|id| !stores.contains(id)).count());
        for store in stores {
            let tables = view.tables(store).map_err(|why| format!("{why:?}"))?;
            for table in tables {
                put_u32(out, table.entries().len());
                for &(key, value) in table.entries() {
                    self.text(out, key);
                    self.value(out, value);
                }
            }
            let names = 0..self.base.counts.strings;
            let names: Vec<_> = names.filter(|&n| !view.rows(store, n).is_empty()).collect();
            put_u32(out, names.len());
            for name in names {
                self.text(out, name);
                let rows = view.rows(store, name);
                put_u32(out, rows.len());
                rows.iter().for_each(|&id| put_u32(out, id as usize));
            }
        }
        let rows = &self.over.arena.rows;
        put_u32(out, self.base.counts.rows as usize);
        put_u32(out, rows.len());
        for row in rows {
            self.text(out, row.name);
            self.text(out, row.kind);
            self.value(out, row.value);
            for mask in [row.flags, row.keywords] {
                self.value(out, Value::Num(mask as f64));
            }
            let source = row.source.as_ref().map(|source| Value::Str(source.full));
            self.value(out, source.unwrap_or(Value::Nil));
            put_u32(out, row.bits as usize);
            put_u32(out, row.tags.len());
            row.tags.iter().for_each(|tag| put_tag(out, tag));
        }
        let number = |x: Option<f64>| x.map_or(Value::Nil, Value::Num);
        put_u32(out, self.reserved.skills.len());
        for (at, skill) in (0..).zip(&self.reserved.skills) {
            let own = [
                skill.spirit_reservation_flat,
                skill.spirit_reservation_percent,
            ];
            let pools = [
                skill.flat_forced,
                skill.percent_forced,
                skill.reserved_base,
                skill.reserved_percent,
            ];
            for &x in own.iter().chain(pools.iter().flatten()) {
                self.value(out, number(x));
            }
            // What ManaReservedPercent reads after a write
            let mut written = self.over.mana_reserved.iter().rev();
            let mana = written.find(|entry| (entry.0, entry.1) == (self.actor.id, at));
            self.value(out, mana.map_or(Value::Nil, |entry| entry.2));
        }
        let Reserved {
            base,
            percent,
            uncancellable,
            efficiency,
            ..
        } = &self.reserved;
        for &x in base.iter().chain(percent).chain(uncancellable) {
            self.value(out, Value::Num(x));
        }
        efficiency.iter().for_each(|&x| self.value(out, number(x)));
        Ok(std::mem::take(out))
    }
}

/// Every field of a tag, so that shadow_defence.lua can compare it with the tag
/// that the packer makes of the Lua table. `live` numbers those tables.
fn put_tag(out: &mut Vec<u8>, tag: &Tag) {
    put_text(out, format!("{:?}", tag.without_live()).as_bytes());
}

/// CalcDefence.lua 1996-1998 writes the cap before it calls damageReductions.
fn helpers(slice: &mut Defence) -> super::Step {
    let (db, output) = (slice.actor.mod_db, slice.actor.output);
    let own: Name = name::DAMAGE_REDUCTION_MAX;
    let own = slice.calc.max(db, None, &[own])?;
    let cap = own.or(slice.data.damage_reduction_cap.into());
    slice
        .calc
        .set_out(output, field::DAMAGE_REDUCTION_MAX, cap)?;
    slice.damage_reductions()?;
    slice.do_actor_nightguard()
}

#[repr(C)]
pub struct ShadowReply {
    /// The reason of a refusal, or the state
    data: *const u8,
    len: usize,
    /// One bit per branch
    reached: [u64; 6],
    nanoseconds: f64,
}

const OK: i32 = 0;
const REFUSED: i32 = 1;

/// Loads a pack of NativeStore.lua. Returns 0, or 1 and the reason.
///
/// # Safety
/// `pack` has `size` readable bytes and `attach` has `len` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_shadow_load(
    pack: *const u8,
    size: usize,
    attach: *const u32,
    len: usize,
    out: &mut *mut Shadow,
    reason: *mut c_char,
    capacity: usize,
) -> i32 {
    *out = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let (pack, attach) = unsafe { (bytes(pack, size), std::slice::from_raw_parts(attach, len)) };
    let loaded = catch_unwind(AssertUnwindSafe(|| Shadow::load(pack, attach)));
    match loaded.unwrap_or_else(|_| Err("the loader panicked".into())) {
        Ok(shadow) => {
            *out = Box::into_raw(Box::new(shadow));
            OK
        }
        Err(why) => {
            let why = std::ffi::CString::new(why).unwrap_or_default();
            let len = why.as_bytes_with_nul().len();
            if len <= capacity {
                // SAFETY: `reason` has room for `capacity` bytes.
                unsafe { std::ptr::copy_nonoverlapping(why.as_ptr(), reason, len) };
            }
            REFUSED
        }
    }
}

/// The symbol of a text of the pack or of a constant, or 0xFFFFFFFF
///
/// # Safety
/// `text` has `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_shadow_symbol(shadow: &Shadow, text: *const u8, len: usize) -> u32 {
    // SAFETY: forwarded from the caller.
    let text = unsafe { bytes(text, len) };
    let mut strings = shadow.base.arena.strings.iter();
    let at = strings.position(|known| *known.bytes == *text);
    at.map_or(NONE, |at| at as u32)
}

/// Reads the overlay message that NativeStore.lua makes for one modifier, and
/// returns its tags as the state has them, each as a text.
///
/// # Safety
/// `message` has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_shadow_tags(
    shadow: &mut Shadow,
    message: *const u8,
    size: usize,
    reply: &mut ShadowReply,
) -> i32 {
    // SAFETY: forwarded from the caller.
    let message = unsafe { bytes(message, size) };
    let result = catch_unwind(AssertUnwindSafe(|| shadow.base.packed_tags(message)));
    let (code, out) = match result.unwrap_or(Err("panicked")) {
        Ok(tags) => {
            let mut out = Vec::new();
            tags.iter().for_each(|tag| put_tag(&mut out, tag));
            (OK, out)
        }
        Err(why) => (REFUSED, why.into()),
    };
    shadow.out = out;
    *reply = ShadowReply {
        data: shadow.out.as_ptr(),
        len: shadow.out.len(),
        reached: [0; 6],
        nanoseconds: 0.0,
    };
    code
}

/// Runs a candidate `repeats` times: part 0 enters it, 1 also runs the slice, 2
/// also the helpers and 3 the slice with the primary defences. The reply stays valid until the next call.
///
/// # Safety
/// `message` has `len` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_shadow_run(
    shadow: &mut Shadow,
    build: &Build,
    message: *const u32,
    len: usize,
    part: u32,
    repeats: u32,
    reply: &mut ShadowReply,
) -> i32 {
    // SAFETY: forwarded from the caller.
    let message = unsafe { std::slice::from_raw_parts(message, len) };
    let part = match part {
        0 => Part::Entry,
        1 => Part::Block,
        2 => Part::Helpers,
        _ => Part::Primary,
    };
    shadow.branches.0.iter().for_each(|word| word.set(0));
    let start = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| {
        for _ in 1..repeats {
            shadow.run(build, message, part)?;
        }
        shadow.run(build, message, part)
    }));
    let nanoseconds = start.elapsed().as_nanos() as f64 / f64::from(repeats.max(1));
    let result = result.unwrap_or_else(|_| {
        shadow.over = Overlay::new(&shadow.base);
        Err("panicked".into())
    });
    let result = result.and_then(|()| shadow.state());
    let (code, out) = match result {
        Ok(state) => (OK, state),
        Err(why) => (REFUSED, why.into_bytes()),
    };
    shadow.out = out;
    *reply = ShadowReply {
        data: shadow.out.as_ptr(),
        len: shadow.out.len(),
        reached: shadow.branches.0.each_ref().map(std::cell::Cell::get),
        nanoseconds,
    };
    code
}

/// # Safety
/// `shadow` is null or comes from pob_shadow_load and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_shadow_free(shadow: *mut Shadow) {
    if !shadow.is_null() {
        // SAFETY: guaranteed by the caller.
        drop(unsafe { Box::from_raw(shadow) });
    }
}

/// The name of the branch at a position. Returns its length, 0 past the end.
///
/// # Safety
/// `out` has room for `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_shadow_branch(at: usize, out: *mut u8, capacity: usize) -> usize {
    let text = Branch::ALL.get(at).map_or("", |name| name);
    let len = text.len().min(capacity);
    // SAFETY: the caller provides `capacity` writable bytes.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), out, len) };
    len
}

/// hitChance, hitChance uncapped, monsterHitChance, deflectChance,
/// armourReductionF and armourReduction by code. NaN without the static data.
#[unsafe(no_mangle)]
pub extern "C" fn pob_shadow_helper(code: u32, x: f64, y: f64) -> f64 {
    let Some(data) = shared() else {
        return f64::NAN;
    };
    match code {
        0 => defence::hit_chance(x, y, false),
        1 => defence::hit_chance(x, y, true),
        2 => defence::monster_hit_chance(x, y),
        3 => defence::deflect_chance(data, x, y),
        4 => defence::armour_reduction_f(data, x, y),
        5 => defence::armour_reduction(data, x, y),
        _ => f64::NAN,
    }
}
