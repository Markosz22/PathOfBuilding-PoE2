//! Runs a ported slice on the state at the entry of
//! calcs.buildDefenceEstimations and hands the state after it to
//! native/audit/shadow_ehp.lua, which compares it with Lua. Production does not
//! call it.
use super::{Actor, Cfgs, Companion, Estimations, Shifts};
use crate::calc::data::{Build, put_text, put_u32, shared};
use crate::calc::names::{Damage, field};
use crate::calc::query::{Binding, Calc, Db, FrameId};
use crate::calc::{Refuse, Step};
use crate::ehp::Pools;
use crate::store::{MORE, NONE, Overlay, Snapshot, Sym, Value, View, bytes};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

/// Raw damage for the functions that E-b only defines. shadow_ehp.lua has it too.
const RAW: [f64; 3] = [37.5, 1000.0, 250_000.0];

/// Numbers of the actor, its store, that of the enemy, env.modDB, and the actors
/// parent and partyMembers. The last two can be NONE.
#[repr(C)]
pub struct Attach {
    actor: u32,
    mod_db: u32,
    enemy_db: u32,
    env_db: u32,
    parent: u32,
    party_members: u32,
    is_minion: u32,
    /// Life and loyaltyRedirect of `count` companions, NaN for no redirect. Null
    /// without actor.companionLifeList.
    count: u32,
    companions: *const [f64; 2],
}

/// One call of calcs.buildDefenceEstimations
pub struct EhpShadow {
    base: Snapshot,
    over: Overlay,
    binding: Binding,
    cfgs: Cfgs,
    actor: Actor<'static>,
    companions: Option<Vec<Companion>>,
    shifts: Shifts,
}

impl EhpShadow {
    fn load(
        pack: &[u8],
        attach: &Attach,
        companions: Option<Vec<Companion>>,
    ) -> Result<EhpShadow, String> {
        let mut base = Snapshot::load(pack)?;
        let data = shared().ok_or("the static data is missing")?;
        let known = |id: u32, len: usize| (id as usize) < len;
        let (stores, actors) = (base.stores.len(), base.actors.len());
        let linked = [attach.parent, attach.party_members];
        if !known(attach.actor, actors)
            || linked.iter().any(|&id| id != NONE && !known(id, actors))
            || [attach.mod_db, attach.enemy_db, attach.env_db]
                .iter()
                .any(|&id| !known(id, stores))
        {
            return Err("unknown actor or store".into());
        }
        let [parent, party_members] = linked.map(|id| (id != NONE).then_some(FrameId(id)));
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
        let cfgs = Cfgs::add(&mut over.cfgs, data);
        over.cfgs.keep();
        Ok(EhpShadow {
            base,
            over,
            binding,
            cfgs,
            actor: Actor {
                mod_db: Db(attach.mod_db),
                enemy_db: Db(attach.enemy_db),
                env_db: Db(attach.env_db),
                output: FrameId(attach.actor),
                parent,
                party_members,
                is_minion: attach.is_minion != 0,
                companions: None,
            },
            companions,
            shifts: Shifts::default(),
        })
    }

    fn estimations<'a>(&'a mut self, build: &'a Build) -> Result<Estimations<'a>, String> {
        let mut estimations = Estimations::new(
            Calc {
                base: &self.base,
                over: &mut self.over,
                binding: &self.binding,
                reads: None,
            },
            shared().ok_or("the static data is missing")?,
            &build.env,
            Actor {
                companions: self.companions.as_deref(),
                ..self.actor
            },
            &self.cfgs,
        );
        estimations.shifts = self.shifts;
        Ok(estimations)
    }
    /// Part 0 only resets to the entry state. 1 to 3 run E-a up to E-a, E-b or E-c.
    fn run(&mut self, build: &Build, part: u32) -> Result<(), String> {
        self.over.reset(&self.base);
        self.shifts = Shifts::default();
        let mut slice = self.estimations(build)?;
        let result = match part {
            0 => Ok(()),
            1 => slice.damage(),
            2 => slice.damage().and_then(|()| slice.pools_and_hits()),
            _ => slice
                .damage()
                .and_then(|()| slice.pools_and_hits())
                .and_then(|()| slice.recovery_and_maximum_hits()),
        };
        self.shifts = slice.shifts;
        result.map_err(|refuse| match refuse {
            Refuse::Unsupported(why) => why.into(),
            Refuse::Raises(why) => format!("raises: {why}"),
            other => format!("raises: {other:?}"),
        })
    }

    /// The functions of taken.rs on the state after the part, for each damage type:
    /// 0 and the numbers or nil, 1 for a refusal or 2 for an error of Lua.
    fn taken(&mut self, build: &Build) -> Result<Vec<u8>, String> {
        fn put(out: &mut Vec<u8>, result: Step<impl AsRef<[Option<f64>]>>) {
            let values = match result {
                Ok(values) => values,
                Err(Refuse::Unsupported(_)) => return put_u32(out, 1),
                Err(_) => return put_u32(out, 2),
            };
            put_u32(out, 0);
            put_u32(out, values.as_ref().len());
            for value in values.as_ref() {
                put_u32(out, usize::from(value.is_some()));
                out.extend(value.unwrap_or(0.0).to_le_bytes());
            }
        }
        let slice = self.estimations(build)?;
        let mut out = Vec::new();
        for raw in RAW {
            for damage in Damage::ALL {
                let converted = slice.apply_dmg_taken_conversion(damage, raw);
                put(&mut out, converted.map(|total| [Some(total)]));
                let hit = slice.taken_hit_from_damage(raw, damage);
                // Lua has no entry for a damage type that is not hit.
                let hits = hit
                    .as_ref()
                    .map(|(_, parts)| parts.map(|part| part.is_some()));
                let hits = hits.unwrap_or_default();
                let numbers = |(sum, [a, b, c, d, e]): (f64, [_; 5])| [Some(sum), a, b, c, d, e];
                put(&mut out, hit.map(numbers));
                let left = hit.and_then(|(_, parts)| slice.reduce_pools(&parts));
                let numbers = |(pools, overkill, left): (Pools, f64, f64)| {
                    let mut all: Vec<_> = [
                        [overkill, left, pools.life, pools.mana, pools.es, pools.ward],
                        [
                            pools.deferred,
                            pools.low_deferred,
                            pools.shared,
                            pools.elemental,
                            pools.shared_guard,
                            // At most one ally has life.
                            pools.allies[0].remaining,
                        ],
                    ]
                    .concat()
                    .into_iter()
                    .map(Some)
                    .collect();
                    for of_type in [pools.aegis, pools.guard, pools.recoup] {
                        all.extend(of_type.iter().zip(hits).map(|(&x, hit)| hit.then_some(x)));
                    }
                    all
                };
                put(&mut out, left.map(numbers));
            }
        }
        Ok(out)
    }

    fn text(&self, out: &mut Vec<u8>, sym: Sym) {
        let view = View {
            base: &self.base,
            over: &self.over,
        };
        put_text(out, &view.text(sym).bytes);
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
            Value::Scaled(..) => return Err("an output holds a scaled copy".into()),
        }
        Ok(())
    }
    /// The output tables and the shift tables. Everything else has to be as it
    /// was: the slice adds no modifier, condition, multiplier, cfg or table.
    fn state(&mut self, build: &Build) -> Result<Vec<u8>, String> {
        let taken = self.taken(build)?;
        let mut out = Vec::new();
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
        for x in [self.shifts.hit, self.shifts.dot]
            .iter()
            .flatten()
            .flatten()
        {
            out.extend(x.to_le_bytes());
        }
        out.extend(taken);
        self.over.frames.reset();
        let after = self.over.state(&self.base);
        self.over.reset(&self.base);
        if after != self.over.state(&self.base) {
            return Err("Rust changed more than outputs".into());
        }
        Ok(out)
    }
}

#[repr(C)]
pub struct EhpReply {
    /// The state, or the reason of a refusal. pob_ehp_shadow_done frees it.
    data: *mut u8,
    len: usize,
    nanoseconds: f64,
}

fn reply(out: &mut EhpReply, result: std::thread::Result<Result<Vec<u8>, String>>) -> i32 {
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
/// `pack` has `size` readable bytes, and `attach.companions` is null or has
/// `attach.count` entries.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_ehp_shadow_load(
    pack: *const u8,
    size: usize,
    attach: &Attach,
    shadow: &mut *mut EhpShadow,
    out: &mut EhpReply,
) -> i32 {
    *shadow = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let pack = unsafe { bytes(pack, size) };
    let companions = (!attach.companions.is_null()).then(|| {
        // SAFETY: forwarded from the caller.
        unsafe { std::slice::from_raw_parts(attach.companions, attach.count as usize) }
            .iter()
            .map(|&[life, redirect]| Companion {
                life,
                loyalty_redirect: (!redirect.is_nan()).then_some(redirect),
            })
            .collect()
    });
    let loaded = catch_unwind(AssertUnwindSafe(|| {
        *shadow = Box::into_raw(Box::new(EhpShadow::load(pack, attach, companions)?));
        Ok(Vec::new())
    }));
    reply(out, loaded)
}

/// Runs a part `repeats` times. Returns 0 and the state, or 1 and the reason.
#[unsafe(no_mangle)]
pub extern "C" fn pob_ehp_shadow_run(
    shadow: &mut EhpShadow,
    build: &Build,
    part: u32,
    repeats: u32,
    out: &mut EhpReply,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let start = Instant::now();
        for _ in 0..repeats {
            shadow.run(build, part)?;
        }
        out.nanoseconds = start.elapsed().as_nanos() as f64 / f64::from(repeats);
        shadow.state(build)
    }));
    reply(out, result)
}

/// # Safety
/// `out` comes from the call before and was not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_ehp_shadow_done(out: &mut EhpReply) {
    let data = std::ptr::slice_from_raw_parts_mut(out.data, out.len);
    // SAFETY: reply() made it from a boxed slice of this length.
    drop(unsafe { Box::from_raw(data) });
}

/// # Safety
/// `shadow` is null or comes from pob_ehp_shadow_load and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_ehp_shadow_free(shadow: *mut EhpShadow) {
    if !shadow.is_null() {
        // SAFETY: guaranteed by the caller.
        drop(unsafe { Box::from_raw(shadow) });
    }
}
