//! Runs the exposure on the state after calcs.defence, and the gate of
//! calcs.triggers, for native/audit/shadow_exposure.lua, which compares both
//! with Lua. Production does not call it.
use super::exposure::{Place, Skill, exposure};
use crate::calc::data::{Build, put_text, put_u32, shared};
use crate::calc::names::source;
use crate::calc::query::{Binding, Calc, Db};
use crate::calc::triggers::triggers;
use crate::calc::{Refuse, Step};
use crate::store::{Cfg, MORE, Overlay, Row, Snapshot, Sym, Value, View, bytes};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

/// Numbers of env.modDB, env.enemyDB and the skillModList of each skill in
/// env.player.activeSkillList. The pack lists the skills' cfgs in that order.
#[repr(C)]
pub struct Attach {
    mod_db: u32,
    enemy_db: u32,
    count: u32,
    skills: *const u32,
}

pub struct ExposureShadow {
    base: Snapshot,
    over: Overlay,
    binding: Binding,
    skills: Vec<Skill>,
    /// `{ source = "Skill" }`
    skill_source: crate::calc::cfg::CfgId,
    mod_db: Db,
    enemy_db: Db,
}

fn reason(refuse: Refuse) -> String {
    match refuse {
        Refuse::Unsupported(why) => why.into(),
        Refuse::Raises(why) => format!("raises: {why}"),
        other => format!("raises: {other:?}"),
    }
}

impl ExposureShadow {
    fn load(
        pack: &[u8],
        attach: &Attach,
        stores: &[u32],
        build: &Build,
    ) -> Result<ExposureShadow, String> {
        let mut base = Snapshot::load(pack)?;
        let data = shared().ok_or("the static data is missing")?;
        let known = |id: &u32| (*id as usize) < base.stores.len();
        if ![attach.mod_db, attach.enemy_db]
            .iter()
            .chain(stores)
            .all(known)
        {
            return Err("unknown store".into());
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
        let mut over = Overlay::new(&base);
        if stores.len() != build.skills.len() || over.cfgs.len().0 != stores.len() {
            return Err("not one store and one cfg per skill".into());
        }
        let skills = stores.iter().zip(&build.skills).enumerate();
        let skills = skills.map(|(at, (&store, skill))| {
            // A source without a symbol has no modifier either.
            let sources = skill.effect_sources.iter();
            Some(Skill {
                mods: Db(store),
                cfg: over.cfgs.packed(at)?,
                sources: sources
                    .filter_map(|text| symbols.get(&**text).copied())
                    .collect(),
            })
        });
        let skills = skills.collect::<Option<Vec<_>>>().ok_or("no cfg")?;
        let skill_source = over.cfgs.add(Cfg {
            source: Value::Str(binding.source(source::SKILL)),
            ..Cfg::default()
        });
        over.cfgs.keep();
        Ok(ExposureShadow {
            base,
            over,
            binding,
            skills,
            skill_source,
            mod_db: Db(attach.mod_db),
            enemy_db: Db(attach.enemy_db),
        })
    }

    fn run(&mut self) -> Step {
        self.over.reset(&self.base);
        let mut calc = Calc {
            base: &self.base,
            over: &mut self.over,
            binding: &self.binding,
            reads: None,
        };
        let place = Place {
            mod_db: self.mod_db,
            enemy_db: self.enemy_db,
            skills: &self.skills,
            skill_source: self.skill_source,
        };
        exposure(&mut calc, place)
    }

    /// The modifiers that the last run added, in the order of their creation.
    /// Everything else has to be as it was.
    fn added(&mut self) -> Result<Vec<u8>, String> {
        let view = View {
            base: &self.base,
            over: &self.over,
        };
        let mut rows = Vec::new();
        for id in self.base.counts.rows..self.over.counts.rows {
            let row = view.row(id).clone();
            let mut stores = 0..self.base.stores.len() as u32;
            let store = stores.find(|&store| view.rows(store, row.name).contains(&id));
            rows.push((store.ok_or("a modifier without a store")?, row));
        }
        let mut out = Vec::new();
        put_u32(&mut out, rows.len());
        for (store, row) in &rows {
            put_u32(&mut out, *store as usize);
            write_row(&mut out, view, row)?;
        }
        let after = self.over.state(&self.base);
        self.over.reset(&self.base);
        for (store, row) in rows {
            let written = self.over.write_row(&self.base, store, row, false);
            written.map_err(|_| "a modifier cannot be added again")?;
        }
        let expected = self.over.state(&self.base);
        self.over.reset(&self.base);
        if after != expected {
            return Err("Rust changed more than it added".into());
        }
        Ok(out)
    }
}

fn write_row(out: &mut Vec<u8>, view: View, row: &Row) -> Result<(), String> {
    put_text(out, &view.text(row.name).bytes);
    put_text(out, &view.text(row.kind).bytes);
    match row.value {
        Value::True => put_u32(out, 2),
        Value::Num(x) => {
            put_u32(out, 3);
            out.extend(x.to_le_bytes());
        }
        _ => return Err("a value of another type".into()),
    }
    out.extend((row.flags as f64).to_le_bytes());
    out.extend((row.keywords as f64).to_le_bytes());
    put_u32(out, usize::from(row.source.is_some()));
    if let Some(source) = &row.source {
        put_text(out, &view.text(source.full).bytes);
    }
    put_u32(out, row.tags.len());
    Ok(())
}

#[repr(C)]
pub struct Reply {
    /// The added modifiers, or the reason of a refusal. pob_exposure_shadow_done
    /// frees it.
    data: *mut u8,
    len: usize,
    nanoseconds: f64,
}

fn reply(out: &mut Reply, body: impl FnOnce() -> Result<Vec<u8>, String>) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(body));
    let (code, data) = match result.unwrap_or_else(|_| Err("panicked".into())) {
        Ok(data) => (0, data),
        Err(why) => (1, why.into_bytes()),
    };
    out.len = data.len();
    out.data = Box::into_raw(data.into_boxed_slice()).cast();
    code
}

/// Loads a pack of NativeStore.lua. Returns 0, or 1 and the reason.
///
/// # Safety
/// `pack` has `size` readable bytes, and `attach.skills` has `attach.count`
/// entries.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_exposure_shadow_load(
    pack: *const u8,
    size: usize,
    attach: &Attach,
    build: &Build,
    shadow: &mut *mut ExposureShadow,
    out: &mut Reply,
) -> i32 {
    *shadow = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let pack = unsafe { bytes(pack, size) };
    // SAFETY: forwarded from the caller.
    let stores = unsafe { std::slice::from_raw_parts(attach.skills, attach.count as usize) };
    reply(out, || {
        *shadow = Box::into_raw(Box::new(ExposureShadow::load(pack, attach, stores, build)?));
        Ok(Vec::new())
    })
}

/// Runs the exposure `repeats` times. Returns 0 and what it added, or 1 and the
/// reason.
#[unsafe(no_mangle)]
pub extern "C" fn pob_exposure_shadow_run(
    shadow: &mut ExposureShadow,
    repeats: u32,
    out: &mut Reply,
) -> i32 {
    let start = Instant::now();
    let mut nanoseconds = 0.0;
    let code = reply(out, || {
        for _ in 0..repeats {
            shadow.run().map_err(reason)?;
        }
        nanoseconds = start.elapsed().as_nanos() as f64 / f64::from(repeats);
        shadow.added()
    });
    out.nanoseconds = nanoseconds;
    code
}

/// Returns 0 if calcs.triggers does nothing for the main skill, or 1 and why
/// only Lua can answer.
#[unsafe(no_mangle)]
pub extern "C" fn pob_exposure_shadow_gate(build: &Build, out: &mut Reply) -> i32 {
    reply(out, || {
        triggers(&build.env).map(|()| Vec::new()).map_err(reason)
    })
}

/// # Safety
/// `out` comes from the call before and was not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_exposure_shadow_done(out: &mut Reply) {
    let data = std::ptr::slice_from_raw_parts_mut(out.data, out.len);
    // SAFETY: reply() made it from a boxed slice of this length.
    drop(unsafe { Box::from_raw(data) });
}

/// # Safety
/// `shadow` is null or comes from pob_exposure_shadow_load and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_exposure_shadow_free(shadow: *mut ExposureShadow) {
    if !shadow.is_null() {
        // SAFETY: guaranteed by the caller.
        drop(unsafe { Box::from_raw(shadow) });
    }
}
