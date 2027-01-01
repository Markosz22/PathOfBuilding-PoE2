//! Runs the slice on the state in front of CalcDefence.lua 1775 and hands the
//! state after it to native/audit/shadow_recovery.lua, which compares it with
//! Lua. Production does not call it.
use super::{Actor, Recovery};
use crate::calc::Refuse;
use crate::calc::data::{put_text, put_u32, shared};
use crate::calc::names::field;
use crate::calc::query::{Binding, Calc, Db, FrameId};
use crate::store::{MORE, NONE, Overlay, Snapshot, Sym, Value, View, bytes};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

/// Numbers of the actor, its store, that of the enemy, and the actor
/// partyMembers, which can be NONE
#[repr(C)]
pub struct Attach {
    actor: u32,
    mod_db: u32,
    enemy_db: u32,
    party_members: u32,
    /// The local spellSuppressionChance
    spell_suppression_chance: f64,
}

pub struct RecoveryShadow {
    base: Snapshot,
    over: Overlay,
    binding: Binding,
    actor: Actor,
    spell_suppression_chance: f64,
}

impl RecoveryShadow {
    fn load(pack: &[u8], attach: &Attach) -> Result<RecoveryShadow, String> {
        let mut base = Snapshot::load(pack)?;
        let data = shared().ok_or("the static data is missing")?;
        let known = |id: u32, len: usize| (id as usize) < len;
        let (stores, actors) = (base.stores.len(), base.actors.len());
        let party = attach.party_members;
        if !known(attach.actor, actors)
            || party != NONE && !known(party, actors)
            || !known(attach.mod_db, stores)
            || !known(attach.enemy_db, stores)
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
        Ok(RecoveryShadow {
            over: Overlay::new(&base),
            base,
            binding,
            actor: Actor {
                mod_db: Db(attach.mod_db),
                enemy_db: Db(attach.enemy_db),
                output: FrameId(attach.actor),
                party_members: (party != NONE).then_some(FrameId(party)),
            },
            spell_suppression_chance: attach.spell_suppression_chance,
        })
    }

    /// Part 0 only resets to the entry state.
    fn run(&mut self, part: u32) -> Result<(), String> {
        self.over.reset(&self.base);
        if part == 0 {
            return Ok(());
        }
        let mut slice = Recovery {
            calc: Calc {
                base: &self.base,
                over: &mut self.over,
                binding: &self.binding,
                reads: None,
            },
            data: shared().ok_or("the static data is missing")?,
            actor: self.actor,
        };
        let result = slice.recovery_and_avoidance(self.spell_suppression_chance);
        result.map_err(|refuse| match refuse {
            Refuse::Unsupported(why) => why.into(),
            Refuse::Raises(why) => format!("raises: {why}"),
            other => format!("raises: {other:?}"),
        })
    }

    fn view(&self) -> View<'_> {
        View {
            base: &self.base,
            over: &self.over,
        }
    }
    fn text(&self, out: &mut Vec<u8>, sym: Sym) {
        put_text(out, &self.view().text(sym).bytes);
    }
    fn value(&self, out: &mut Vec<u8>, value: Value) -> Result<(), String> {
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
            Value::Scaled(..) => return Err("the state holds a scaled copy".into()),
        }
        Ok(())
    }
    /// All output tables. For each store its conditions, its multipliers and the
    /// buckets with other rows than at the entry. Last the new rows.
    fn state(&self) -> Result<Vec<u8>, String> {
        let (view, mut out) = (self.view(), Vec::new());
        let frames = self.over.frames.used();
        put_u32(&mut out, frames.len());
        for frame in frames {
            let entries: Vec<_> = frame.iter().flat_map(|frame| frame.entries()).collect();
            put_u32(&mut out, usize::from(frame.is_some()));
            put_u32(&mut out, entries.len());
            for (index, value) in entries {
                match index.checked_sub(field::COUNT) {
                    Some(sym) => self.text(&mut out, sym as Sym),
                    None => put_text(&mut out, field::texts().all[index].as_bytes()),
                }
                self.value(&mut out, value)?;
            }
        }
        // The entry state, to see which buckets are other ones now
        let entry = Overlay::new(&self.base);
        let before = View {
            base: &self.base,
            over: &entry,
        };
        put_u32(&mut out, self.base.stores.len());
        for store in (0..).take(self.base.stores.len()) {
            let tables = view.tables(store).map_err(|why| format!("{why:?}"))?;
            for table in tables {
                put_u32(&mut out, table.entries().len());
                for &(key, value) in table.entries() {
                    self.text(&mut out, key);
                    self.value(&mut out, value)?;
                }
            }
            let names = 0..self.base.counts.strings;
            let changed = names.filter(|&n| view.rows(store, n) != before.rows(store, n));
            let changed: Vec<_> = changed.collect();
            put_u32(&mut out, changed.len());
            for name in changed {
                self.text(&mut out, name);
                let rows = view.rows(store, name);
                put_u32(&mut out, rows.len());
                rows.iter().for_each(|&id| put_u32(&mut out, id as usize));
            }
        }
        put_u32(&mut out, self.base.counts.rows as usize);
        put_u32(&mut out, self.over.arena.rows.len());
        for row in &self.over.arena.rows {
            if row.bits != 0 || !row.tags.is_empty() {
                return Err("Rust changed more: a new modifier has tags".into());
            }
            self.text(&mut out, row.name);
            self.text(&mut out, row.kind);
            self.value(&mut out, row.value)?;
            for mask in [row.flags, row.keywords] {
                self.value(&mut out, Value::Num(mask as f64))?;
            }
            let source = row.source.as_ref().map(|source| Value::Str(source.full));
            self.value(&mut out, source.unwrap_or(Value::Nil))?;
            let precision = row.precision.map(|digits| Value::Num(digits.into()));
            self.value(&mut out, precision.unwrap_or(Value::Nil))?;
        }
        if !self.over.arena.strings.is_empty()
            || format!("{:?}", self.over.cfgs.contents()) != format!("{:?}", entry.cfgs.contents())
        {
            return Err("Rust changed more: a text or a cfg".into());
        }
        Ok(out)
    }
}

#[repr(C)]
pub struct RecoveryReply {
    /// The state, or the reason of a refusal. pob_recovery_shadow_done frees it.
    data: *mut u8,
    len: usize,
    nanoseconds: f64,
}

fn reply(out: &mut RecoveryReply, result: std::thread::Result<Result<Vec<u8>, String>>) -> i32 {
    let result = result.unwrap_or_else(|_| Err("panicked".into()));
    let (code, data) = match result {
        Ok(state) => (0, state),
        Err(why) => (1, why.into_bytes()),
    };
    out.len = data.len();
    out.data = Box::into_raw(data.into_boxed_slice()).cast();
    code
}

/// Loads a pack of NativeStore.lua. Returns 0, or 1 and the reason.
///
/// # Safety
/// `pack` has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_recovery_shadow_load(
    pack: *const u8,
    size: usize,
    attach: &Attach,
    shadow: &mut *mut RecoveryShadow,
    out: &mut RecoveryReply,
) -> i32 {
    *shadow = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let pack = unsafe { bytes(pack, size) };
    let loaded = catch_unwind(AssertUnwindSafe(|| {
        *shadow = Box::into_raw(Box::new(RecoveryShadow::load(pack, attach)?));
        Ok(Vec::new())
    }));
    reply(out, loaded)
}

/// Runs a part `repeats` times. Returns 0 and the state, or 1 and the reason.
#[unsafe(no_mangle)]
pub extern "C" fn pob_recovery_shadow_run(
    shadow: &mut RecoveryShadow,
    part: u32,
    repeats: u32,
    out: &mut RecoveryReply,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let start = Instant::now();
        for _ in 0..repeats {
            shadow.run(part)?;
        }
        out.nanoseconds = start.elapsed().as_nanos() as f64 / f64::from(repeats);
        shadow.state()
    }));
    reply(out, result)
}

/// # Safety
/// `out` comes from the call before and was not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_recovery_shadow_done(out: &mut RecoveryReply) {
    let data = std::ptr::slice_from_raw_parts_mut(out.data, out.len);
    // SAFETY: reply() made it from a boxed slice of this length.
    drop(unsafe { Box::from_raw(data) });
}

/// # Safety
/// `shadow` is null or comes from pob_recovery_shadow_load and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_recovery_shadow_free(shadow: *mut RecoveryShadow) {
    if !shadow.is_null() {
        // SAFETY: guaranteed by the caller.
        drop(unsafe { Box::from_raw(shadow) });
    }
}
