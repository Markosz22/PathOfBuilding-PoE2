//! Audit-only boundary for shadow_trigger.lua. No Lua calls or stored execution traces.
//! Each pack contains the stores, configs and output frames of a single state.
use super::super::data::{outcome, shared};
use super::super::offence_head::skill_cooldown;
use super::super::query::Binding;
use super::*;
use crate::store::{MORE, NONE, Overlay, Snapshot, bytes};
use std::collections::HashMap;

struct Input<'a> {
    words: std::slice::Iter<'a, u32>,
    base: &'a Snapshot,
    over: &'a Overlay,
}

impl Input<'_> {
    fn word(&mut self) -> u32 {
        *self.words.next().expect("truncated trigger state")
    }
    fn value(&mut self) -> Value {
        match self.word() {
            0 => Value::Nil,
            1 => Value::False,
            2 => Value::True,
            3 => Value::Num(f64::from_bits(
                u64::from(self.word()) | (u64::from(self.word()) << 32),
            )),
            4 => Value::Str(self.word()),
            5 => Value::Ref(self.word()),
            _ => panic!("bad trigger value"),
        }
    }
    fn text(&mut self) -> Option<String> {
        let id = self.word();
        (id != NONE).then(|| {
            String::from_utf8(self.base.arena.strings[id as usize].bytes.to_vec()).expect("UTF-8")
        })
    }
    fn source(&mut self) -> Source {
        Source {
            mods: Db(self.word()),
            cfg: self
                .over
                .cfgs
                .packed(self.word() as usize)
                .expect("skill cfg"),
            data: FrameId(self.word()),
        }
    }
    fn cached(&mut self) -> Cached {
        Cached {
            speed: self.value(),
            hit_speed: self.value(),
            hit_chance: self.value(),
            crit_chance: self.value(),
            active: self.source(),
            main_data: FrameId(self.word()),
            output: FrameId(self.word()),
            hands: [(); 2].map(|_| Some(self.word()).filter(|&id| id != NONE).map(FrameId)),
            martial: self.value(),
        }
    }
    fn skill(&mut self) -> Skill {
        Skill {
            of: self.source(),
            uuid: self.word(),
            id: self.text().expect("skill id"),
            gem_id: self.text(),
            mod_source: self.value(),
            group: self.value(),
            instance: self.value(),
            effects: (0..self.word()).map(|_| self.value()).collect(),
            weapon_set: self.value(),
            limited: self.value(),
            cast_time: self.value(),
            trigger_chance: self.value(),
            effect_triggered: self.value(),
            instance_triggered: self.value(),
            types: Types {
                attack: self.value(),
                spell: self.value(),
                melee: self.value(),
                projectile: self.value(),
                meta: self.value(),
                invocation: self.value(),
                proxy: self.value(),
                other: self.value(),
                inbuilt: self.value(),
                triggered: self.value(),
            },
            flags: Flags {
                hit: self.value(),
                fake: self.value(),
                disable: self.value(),
                totem: self.value(),
                trap: self.value(),
                mine: self.value(),
            },
            label: self.text(),
        }
    }
    fn env(&mut self) -> Inputs {
        Inputs {
            skills: (0..self.word()).map(|_| self.skill()).collect(),
            active: self.word() as usize,
            main: self.word() as usize,
            player_main_uuid: self.word(),
            weapon_set: self.value(),
            output: FrameId(self.word()),
            actor: Db(self.word()),
            player: Db(self.word()),
            global: Db(self.word()),
            dodge_cfg: self.over.cfgs.packed(0).expect("dodge cfg"),
            dual: self.word() != 0,
            average_cooldown: self.word() != 0,
            damage_category: self.text(),
            doom: self.text(),
            support: self.text().map(|id| (id, self.value())),
            inner: (0..self.word())
                .map(|_| (self.word(), self.word()))
                .collect(),
        }
    }
}

fn binding(base: &Snapshot, data: &Static) -> Binding {
    let mut binding = Binding::find(base);
    let symbols: HashMap<&[u8], Sym> = base
        .arena
        .strings
        .iter()
        .zip(0..)
        .map(|(s, i)| (&*s.bytes, i))
        .collect();
    let more = &base.arena.strings[MORE as usize].bytes;
    let digits = data
        .high_precision_mods
        .0
        .iter()
        .filter(|(_, kind, _)| kind == more)
        .filter_map(|(name, _, d)| Some((*symbols.get(&**name)?, *d as u32)));
    binding.set_precision(digits.collect());
    binding
}

fn equal(x: Value, y: Value) -> bool {
    match (x, y) {
        (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
        _ => x.same(y),
    }
}

// Direct calls to CT's local functions, even where an intermediate difference
// could be hidden by a later rounding, comparison or cap.
fn pure(
    calc: &Calc,
    data: &Static,
    env: &Inputs,
    c: Cached,
    other: Option<Cached>,
    args: [f64; 4],
) -> Step<Vec<Value>> {
    let meta = &env.skills[1];
    let (total, skills) = energy::maximum(calc, env, meta)?;
    let [rate, buildup, time, cap] = args;
    let mut out = vec![
        Value::from(skill_cooldown(calc, data, env.main().of)?.rounded),
        energy::socketed(calc, &env.skills[0])?.into(),
        total.into(),
        (skills.len() as f64).into(),
    ];
    for skill in skills {
        out.push(Value::Str(skill.uuid));
    }
    for crit in [true, false] {
        out.push(energy::damage(calc, c, crit)?.into());
        let (energy, hits) = energy::hit(calc, env.global, c, meta.of.data, crit, cap)?;
        out.extend([Value::Num(energy), Value::Num(hits)]);
    }
    out.push(energy::freeze(data, rate, buildup, time)?.into());
    match energy::ailment(calc, data, env.global, c, meta.of.data, cap)? {
        Some((energy, hits)) => out.extend([Value::Num(energy), Value::Num(hits)]),
        None => out.extend([Value::Nil; 2]),
    }
    out.push(energy::rounded(rate, buildup).into());
    out.push(energy::block(calc, env)?.into());
    out.push(alignment(rate, time, buildup, cap).into());
    for cmp in [Comparer::Fastest, Comparer::Critical, Comparer::Elemental] {
        out.push(cmp.better(calc, c, other)?.into());
    }
    Ok(out)
}

fn check(pack: &[u8], words: &[u32], after: &[u8]) -> Result<(), String> {
    let base = Snapshot::load(pack)?;
    let data = shared().ok_or("missing static data")?;
    let binding = binding(&base, data);
    let mut over = Overlay::new(&base);
    let mut r = Input {
        words: words.iter(),
        base: &base,
        over: &over,
    };
    let env = r.env();
    if !after.is_empty() {
        let mut local = (r.word() != 0).then(HashMap::new);
        let mut global = HashMap::new();
        let calculator = r.word() != 0;
        let mut inputs = HashMap::new();
        for _ in 0..r.word() {
            let uuid = r.word();
            let entry = if r.word() != 0 {
                Some(r.cached())
            } else {
                None
            };
            let location = r.word();
            if let Some(c) = entry {
                if location == 1 || location == 4 {
                    local.as_mut().expect("local cache").insert(uuid, c);
                }
                if location == 2 || location == 4 {
                    global.insert(uuid, c);
                }
            }
            if location != 3 {
                inputs.insert(uuid, entry);
            }
        }
        let nested = (r.word() != 0).then(|| (r.word(), r.word(), r.cached()));
        let expected: Vec<_> = (0..r.word()).map(|_| r.word() as usize).collect();
        let builds: Vec<_> = (0..r.word())
            .map(|_| (r.word() as usize, r.word()))
            .collect();
        let presence: Vec<_> = (0..r.word())
            .map(|_| (r.word(), r.word() != 0, r.word() != 0))
            .collect();
        let mut built = Vec::new();
        let cache = SourceCache {
            local,
            global,
            calculator,
            build: |index, skill: &Skill, limited, global: &mut HashMap<Sym, Cached>| {
                built.push((index, limited));
                if let Some((parent, child, cached)) = nested
                    && parent == skill.uuid
                {
                    global.insert(child, cached);
                }
                if let Some(c) = inputs
                    .get(&skill.uuid)
                    .copied()
                    .ok_or(Refuse::Unsupported("source input unavailable"))?
                {
                    global.insert(skill.uuid, c);
                } else {
                    global.remove(&skill.uuid);
                }
                Ok(())
            },
        };
        let mut sources = Available {
            cache,
            asked: Vec::new(),
        };
        let has = r.word() != 0;
        let living = r.word() != 0;
        let kind = r.word();
        let source = Some(r.word()).filter(|&x| x != NONE).map(|x| x as usize);
        let decision = match kind {
            0 => Decision::SelfCast,
            1 => Decision::Trigger(source),
            2 => Decision::Plague(source),
            3 | 4 => Decision::Trigger(None),
            _ => panic!("bad decision"),
        };
        assert_eq!(r.words.len(), 0);
        let mut calc = Calc {
            base: &base,
            over: &mut over,
            binding: &binding,
            reads: None,
        };
        if has_trigger_config(&env.main().id) != has
            || is_living_lightning_skill(env.main()) != living
        {
            return Err("trigger config or Living Lightning id".into());
        }
        let refused = |why| format!("refused {why:?}");
        let got = if kind >= 3 {
            let yes =
                can_trigger_living_bolt(&env, env.main(), &mut sources, &calc).map_err(refused)?;
            if yes != (kind == 4) {
                return Err(format!("living bolt {yes}"));
            }
            Decision::Trigger(None)
        } else {
            dispatch(&mut calc, data, &env, &mut sources).map_err(refused)?
        };
        if got != decision {
            return Err(format!("decision {got:?} vs {decision:?}"));
        }
        if sources.asked != expected {
            return Err(format!("sources {:?} vs {expected:?}", sources.asked));
        }
        for (uuid, local, global) in presence {
            if sources
                .cache
                .local
                .as_ref()
                .is_some_and(|t| t.contains_key(&uuid))
                != local
                || sources.cache.global.contains_key(&uuid) != global
            {
                return Err(format!("cache membership for {uuid}"));
            }
        }
        if built != builds {
            return Err(format!("source builds {built:?} vs {builds:?}"));
        }
        return compare(&calc, after);
    }
    let c = r.cached();
    let other = (r.word() != 0).then(|| r.cached());
    let args = [(); 4].map(|_| r.value().num().expect("numeric argument"));
    let expected: Vec<_> = (0..r.word()).map(|_| r.value()).collect();
    assert_eq!(r.words.len(), 0);
    let calc = Calc {
        base: &base,
        over: &mut over,
        binding: &binding,
        reads: None,
    };
    // CT 194-208 cannot progress for an infinite hit rate (0*infinity).
    // Only check the named refusal here. Running that loop in Lua would hang.
    if energy::freeze(data, f64::INFINITY, 1.0, 1.0)
        != Err(Refuse::Unsupported("freeze buildup cannot advance"))
    {
        return Err("unbounded freeze loop".into());
    }
    let got = pure(&calc, data, &env, c, other, args).map_err(|why| format!("refused {why:?}"))?;
    if got.len() != expected.len() {
        return Err("different pure result length".into());
    }
    for (i, (a, b)) in got.into_iter().zip(expected).enumerate() {
        if !equal(a, b) {
            return Err(format!("pure result {i} {a:?} vs {b:?}"));
        }
    }
    Ok(())
}

/// # Safety
/// Caller supplies the readable NativeStore pack and aligned u32 attachment
/// for this call only and a writable length. Error text lives until the next
/// data::answer on the same thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_trigger_check(
    pack: *const u8,
    size: usize,
    words: *const u32,
    count: usize,
    after: *const u8,
    after_size: usize,
    len: &mut usize,
) -> *const u8 {
    // SAFETY: the Lua shadow owns both buffers through this call.
    let (pack, words) = unsafe { (bytes(pack, size), std::slice::from_raw_parts(words, count)) };
    // SAFETY: same ownership as pack, empty for pure calls.
    let after = unsafe { bytes(after, after_size) };
    outcome(len, || check(pack, words, after))
}

struct Available<C> {
    cache: C,
    asked: Vec<usize>,
}

impl<C: Sources> Sources for Available<C> {
    fn get(&mut self, index: usize, skill: &Skill, limited: Sym) -> Step<Option<Cached>> {
        self.asked.push(index);
        self.cache.get(index, skill, limited)
    }
}

// packAfter retains every old row and symbol number. New rows must appear
// at identical positions in the live skill list, with all flags and tags.
fn compare(calc: &Calc, after: &[u8]) -> Result<(), String> {
    let other = Snapshot::load(after)?;
    let over = Overlay::new(&other);
    let ours = calc.view();
    let theirs = crate::store::View {
        base: &other,
        over: &over,
    };
    if calc.base.stores.len() != other.stores.len()
        || calc.base.actors.len() != other.actors.len()
        || calc.over.counts.rows != other.counts.rows
    {
        return Err("different stores, actors or row count".into());
    }
    for id in 1..other.counts.rows {
        let (a, b) = (ours.row(id), theirs.row(id));
        if !equal(a.value, b.value)
            || !equal(a.inner, b.inner)
            || format!("{a:?}") != format!("{b:?}")
        {
            return Err(format!("row {id} {a:?} vs {b:?}"));
        }
    }
    for id in 1..other.stores.len() as u32 {
        if ours.flat(id) != theirs.flat(id) {
            return Err(format!("modifier order for store {id}"));
        }
        for (a, b) in ours
            .found_tables(id)
            .into_iter()
            .zip(theirs.found_tables(id))
        {
            if format!("{a:?}") != format!("{b:?}") {
                return Err(format!("conditions or multipliers for store {id}"));
            }
        }
    }
    for id in 0..other.actors.len() as u32 {
        let a = calc.over.frames.get(id);
        let b = over.frames.get(id);
        let (Some(a), Some(b)) = (a, b) else {
            if a.is_some() != b.is_some() {
                return Err(format!("missing frame {id}"));
            }
            continue;
        };
        let mut left = a.entries();
        let mut right = b.entries();
        loop {
            match (left.next(), right.next()) {
                (None, None) => break,
                (Some((i, x)), Some((j, y))) if i == j && equal(x, y) => {}
                (x, y) => return Err(format!("frame {id} {x:?} vs {y:?}")),
            }
        }
    }
    if format!("{:?}", calc.over.cfgs.contents()) != format!("{:?}", over.cfgs.contents()) {
        return Err("skill configs".into());
    }
    Ok(())
}

/// Independent probes of LuaJIT numeric iteration and CT's two reductions.
/// # Safety
/// The Lua shadow owns the aligned double arrays for the duration of this
/// call. Error text and length follow the same contract as pob_trigger_check.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_trigger_refunds(
    keys: *const f64,
    count: usize,
    expected: *const f64,
    size: usize,
    sums: bool,
    len: &mut usize,
) -> *const u8 {
    // SAFETY: both arrays are kept alive by shadow_trigger.lua.
    let (input, want) = unsafe {
        (
            std::slice::from_raw_parts(keys, count),
            std::slice::from_raw_parts(expected, size),
        )
    };
    outcome(len, || {
        let mut got = Vec::new();
        if sums {
            let [refund, half, maximum, energy, keep, costs @ ..] = input else {
                return Err("missing refund inputs".into());
            };
            let (events, cost) = meta::reduce(
                costs.iter().copied().map(Ok),
                *refund,
                *half,
                *maximum,
                *energy,
                *keep != 0.0,
            )
            .map_err(|why| format!("refund sums refused {why:?}"))?;
            got.extend([events, cost]);
        } else {
            let mut table = table::Refunds::default();
            for (i, &key) in input.iter().enumerate() {
                table
                    .add(key, (i + 1) as f64)
                    .map_err(|why| format!("key refused {why:?}"))?;
            }
            for (key, value) in table.pairs() {
                got.extend([key, value]);
            }
        }
        if got.len() != want.len()
            || got
                .iter()
                .zip(want)
                .any(|(x, y)| x.to_bits() != y.to_bits())
        {
            return Err(format!("refund probe {input:?}: {got:?} vs {want:?}"));
        }
        Ok(())
    })
}
