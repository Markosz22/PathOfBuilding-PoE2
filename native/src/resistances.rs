//! Resistance queries after conversion and before block calculations.
//! Inputs are untagged numeric modifiers in ModDB insertion order.
use crate::modifiers::pob_match_mod;

const BASE: u32 = 0;
const INC: u32 = 1;
const MORE: u32 = 2;
const OVERRIDE: u32 = 3;

#[repr(C)]
pub struct ResistMod {
    value: f64,
    flags: i64,
    keywords: i64,
    kind: u32,
}

#[repr(C)]
pub struct ResistBatch {
    ends: [usize; 20],
    values: [[f64; 10]; 4],
}

// LuaJIT takes the second argument on ties, including signed zeros.
fn min(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

fn max(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

impl ResistMod {
    fn matches(&self, flags: i64, match_all: i64) -> bool {
        (self.flags == 0 && self.keywords == 0)
            || pob_match_mod(flags, 0, self.flags, self.keywords, match_all) != 0
    }
}

fn maximum(specific: &[ResistMod], elemental: &[ResistMod], match_all: i64, cap: f64) -> f64 {
    let mut base = 0.0;
    for (index, bucket) in [specific, elemental].into_iter().enumerate() {
        for row in bucket {
            if !row.matches(0, match_all) {
                continue;
            }
            match row.kind {
                OVERRIDE if index == 0 => return row.value.trunc(),
                BASE => base += row.value,
                _ => {}
            }
        }
    }
    min(cap, base).trunc()
}

fn totals(specific: &[ResistMod], elemental: &[ResistMod], match_all: i64, dot: i64) -> (f64, f64) {
    let mut base = 0.0;
    let mut dot_base = 0.0;
    let mut inc = 0.0;
    let mut more = 1.0;
    for (index, bucket) in [specific, elemental].into_iter().enumerate() {
        let mut product = 1.0;
        for row in bucket {
            // Only the BASE query changes its flags for damage over time.
            if row.kind == BASE && row.matches(dot, match_all) {
                dot_base += row.value;
            }
            if !row.matches(0, match_all) {
                continue;
            }
            match row.kind {
                OVERRIDE if index == 0 => return (row.value.trunc(), row.value.trunc()),
                BASE => base += row.value,
                INC => inc += row.value,
                MORE => product *= 1.0 + row.value / 100.0,
                _ => {}
            }
        }
        // MoreInternalMulti rounds once per stat name. BASE and INC continue
        // the same sum across both names, without an elemental subtotal.
        more *= (product * 100.0 + 0.5).floor() / 100.0;
    }
    let multiplier = max((1.0 + inc / 100.0) * more, 0.0);
    ((base * multiplier).trunc(), (dot_base * multiplier).trunc())
}

/// # Safety
/// The caller supplies an exclusive initialized batch and disjoint, aligned,
/// non-null rows readable through the final exclusive end. Ends must be
/// nondecreasing. All storage remains owned by the caller for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_resistances(
    rows: *const ResistMod,
    batch: &mut ResistBatch,
    match_all: i64,
    dot: i64,
    floor: f64,
    cap: f64,
) {
    let rows = unsafe { std::slice::from_raw_parts(rows, batch.ends[19]) };
    let bucket = |i: usize| {
        let start = if i == 0 { 0 } else { batch.ends[i - 1] };
        &rows[start..batch.ends[i]]
    };
    let floor = floor.trunc();
    // Fire, Cold, Lightning, Chaos, then the shared Elemental group.
    for (i, out) in batch.values.iter_mut().enumerate() {
        let specific = |offset: usize| bucket(i * 4 + offset);
        let elemental = |offset: usize| if i < 3 { bucket(16 + offset) } else { &[] };
        let (total, over_time) = totals(specific(0), elemental(0), match_all, dot);
        let limit = maximum(specific(1), elemental(1), match_all, cap);
        let (totem_total, _) = totals(specific(2), elemental(2), match_all, 0);
        let totem_limit = maximum(specific(3), elemental(3), match_all, cap);
        let resistance = max(min(total, limit), floor);
        let totem = max(min(totem_total, totem_limit), floor);
        *out = [
            total,
            resistance,
            max(0.0, total - limit),
            max(0.0, resistance - 75.0),
            max(0.0, limit - resistance),
            max(min(over_time, limit), floor),
            totem,
            totem_total,
            max(0.0, totem_total - totem_limit),
            max(0.0, totem_limit - totem),
        ];
    }
}
