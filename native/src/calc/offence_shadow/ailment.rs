//! Runs section O-f or O-g on the state that Lua has at its start, for
//! native/audit/shadow_ailment.lua. Production does not call it.
use super::super::offence_ailment::by_order;
use super::super::offence_head::Pass;
use super::*;

pub struct AilmentShadow {
    of: OffenceShadow,
    entry: State,
    /// Section O-g instead of O-f
    dots: bool,
}

/// What the sections before hand on besides the pack
#[repr(C)]
pub struct AilmentEntry {
    /// canDeal by damage type, then canDealDamageOverTime
    can_deal: u32,
    /// passList: 1 main hand, 2 off hand, 3 skill
    passes: [u32; 2],
    /// 1 for section O-g
    section: u32,
    /// debuffDurationMult
    debuff_duration: f64,
    quantity_multiplier: f64,
    monster_life: f64,
}

impl AilmentShadow {
    fn load(
        pack: &[u8],
        attach: &[u32],
        skill: &OffenceSkill,
        entry: &AilmentEntry,
    ) -> Result<AilmentShadow, String> {
        let mut of = OffenceShadow::load(pack, attach, skill)?;
        let place = &of.place;
        let mut passes = [None; 2];
        for (pass, &code) in passes.iter_mut().zip(&entry.passes) {
            *pass = match code {
                0 => None,
                1 | 2 => {
                    let hand = code as usize - 1;
                    let cfg = place.weapon_cfgs[hand].ok_or("a pass without a weapon cfg")?;
                    // The pack cannot hold cfg.skillStats.
                    let output = place.hands[hand];
                    of.over.cfgs.edit(cfg).skill_stats = Some(Stats::Frame(output.0));
                    Some(Pass {
                        hand: Some(hand),
                        source: place.sources[hand],
                        cfg,
                        output,
                    })
                }
                3 => Some(Pass {
                    hand: None,
                    source: place.data,
                    cfg: place.cfg,
                    output: place.output,
                }),
                _ => return Err("unknown pass".into()),
            };
        }
        of.over.cfgs.keep();
        let dots = entry.section == 1;
        let entry = State {
            can_deal: std::array::from_fn(|at| entry.can_deal >> at & 1 != 0),
            can_deal_over_time: entry.can_deal >> 5 & 1 != 0,
            passes,
            debuff_duration: entry.debuff_duration,
            quantity_multiplier: entry.quantity_multiplier,
            monster_life: entry.monster_life,
            ..State::default()
        };
        Ok(AilmentShadow { of, entry, dots })
    }

    fn section(&mut self, skill: &OffenceSkill) -> Result<(), String> {
        let mut offence = self.of.offence(skill)?;
        let done = match self.dots {
            true => offence.skill_dots(),
            false => offence.ailments(),
        };
        done.map_err(reason)
    }

    fn run(&mut self, skill: &OffenceSkill) -> Result<(), String> {
        self.of.over.reset(&self.of.base);
        self.of.state.clone_from(&self.entry);
        self.of.state.decay_inflicted = skill.decay_inflicted;
        let result = self.section(skill);
        if self.dots || !self.of.place.dots.ordered {
            return result;
        }
        // The same as if a candidate had added the modifiers that depend on the order
        self.of.over.reset(&self.of.base);
        self.of.state.clone_from(&self.entry);
        let rows = &self.of.base.arena.rows;
        let own = rows.iter().filter(|row| by_order(row)).cloned();
        self.of.over.arena.rows.extend(own);
        self.of.over.counts.rows = self.of.base.counts.rows + self.of.over.arena.rows.len() as u32;
        self.of.place.dots.ordered = false;
        let again = self.section(skill);
        self.of.place.dots.ordered = true;
        if again.is_ok() != result.is_ok() {
            return Err(format!(
                "SHADOW: {result:?}, but {again:?} for rows of a candidate"
            ));
        }
        result
    }

    /// `dots` says for each position of the other pack's additional cfgs which cfg of the section it
    /// is: by pass and ailment, 9 for Decay, and from 10 on by the type of the skill's damage.
    fn compare(&self, pack: &[u8], dots: &[u32]) -> Result<Vec<String>, String> {
        let mut out = self.of.compare(pack)?;
        let other = Snapshot::load(pack)?;
        let theirs = Overlay::new(&other);
        let place = &self.of.place;
        for (at, &dot) in dots.iter().enumerate() {
            let dot = dot as usize;
            let ours = match dot {
                9 => Some(place.dots.decay),
                10.. => Some(place.skill_dots.by_type[dot - 10]),
                _ => place.dots.by_pass[dot / 3].map(|cfgs| cfgs[dot % 3]),
            };
            let ours = ours.ok_or("no cfgs for a pass")?;
            let other = theirs.cfgs.packed(self.of.cfgs + at);
            let other = other.ok_or("the other pack lacks a cfg")?;
            let show = |over: &Overlay, id: CfgId| {
                let mut cfg = over.cfgs.get(id).clone();
                (cfg.skill_cond, cfg.override_cond) = (None, None);
                let conds = over.cfgs.flattened(id).map(|conds| {
                    let mut all = conds?.entries().to_vec();
                    all.sort_by_key(|entry| entry.0);
                    Some(all)
                });
                format!("{cfg:?} {conds:?}")
            };
            let (ours, other) = (show(&self.of.over, ours), show(&theirs, other));
            if ours != other {
                out.push(format!("cfg {dot}: {ours} / {other}"));
            }
        }
        if theirs.cfgs.packed(self.of.cfgs + dots.len()).is_some() {
            return Err("the other pack has more cfgs".into());
        }
        Ok(out)
    }
}

/// Loads the pack of the entry state. Null on success, otherwise the reason.
///
/// # Safety
/// `pack` has `size` readable bytes and `attach` has `words` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_ailment_load(
    pack: *const u8,
    size: usize,
    attach: *const u32,
    words: usize,
    skill: &OffenceSkill,
    entry: &AilmentEntry,
    out: &mut *mut AilmentShadow,
    len: &mut usize,
) -> *const u8 {
    *out = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let (pack, attach) = unsafe { (bytes(pack, size), std::slice::from_raw_parts(attach, words)) };
    outcome(len, || {
        let shadow = AilmentShadow::load(pack, attach, skill, entry)?;
        *out = Box::into_raw(Box::new(shadow));
        Ok(())
    })
}

/// Runs the section `repeats` times more from the entry state and checks that each run repeats the
/// first one. Null, or why Rust refuses.
#[unsafe(no_mangle)]
pub extern "C" fn pob_ailment_run(
    shadow: &mut AilmentShadow,
    skill: &OffenceSkill,
    repeats: u32,
    nanoseconds: &mut f64,
    len: &mut usize,
) -> *const u8 {
    outcome(len, || {
        shadow.run(skill)?;
        if repeats == 0 {
            return Ok(());
        }
        let first = shadow.of.over.state(&shadow.of.base);
        let start = Instant::now();
        for _ in 0..repeats {
            shadow.run(skill)?;
        }
        *nanoseconds = start.elapsed().as_nanos() as f64 / f64::from(repeats);
        if shadow.of.over.state(&shadow.of.base) != first {
            return Err("SHADOW: a second run differs from the first".into());
        }
        Ok(())
    })
}

/// Null if the state equals that of the other pack, otherwise the differences.
///
/// # Safety
/// `pack` has `size` readable bytes and `dots` has `count` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_ailment_compare(
    shadow: &AilmentShadow,
    pack: *const u8,
    size: usize,
    dots: *const u32,
    count: usize,
    len: &mut usize,
) -> *const u8 {
    // SAFETY: forwarded from the caller.
    let (pack, dots) = unsafe { (bytes(pack, size), std::slice::from_raw_parts(dots, count)) };
    outcome(len, || {
        let differences = shadow.compare(pack, dots)?;
        if differences.is_empty() {
            return Ok(());
        }
        let count = differences.len();
        let shown = differences[..count.min(6)].join("; ");
        Err(format!("{count} differences: {shown}"))
    })
}

/// # Safety
/// `shadow` is null or comes from pob_ailment_load and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_ailment_free(shadow: *mut AilmentShadow) {
    if !shadow.is_null() {
        // SAFETY: guaranteed by the caller.
        drop(unsafe { Box::from_raw(shadow) });
    }
}
