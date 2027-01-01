//! CalcDefence resource conversions and actor pools.
use crate::modifiers::{pob_match_mod, pob_scale_mod};

// CalcDefence.convertResources. Transfers to later rows participate in
// their conversions, so both axes must follow the original Lua order.
const N: usize = 6;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Resource {
    pub(crate) slots: [f64; N],
    pub(crate) global: f64,
    pub(crate) total: f64,
    pub(crate) base: f64,
    pub(crate) conversion: [f64; N],
    pub(crate) gain: [f64; N],
    pub(crate) defence: i32,
    pub(crate) overridden: i32,
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_convert_resources(rows: &mut [Resource; N]) {
    for i in 0..N {
        let mut source = rows[i];
        let mut converted = 0.0;
        for rate in &mut source.conversion {
            *rate = rate.min(100.0);
            converted += *rate;
        }
        // Upstream clamps the total but iterates a string-keyed table
        // with ipairs, so individual rates stay unchanged above 100%.
        let remaining = 100.0 - if converted > 100.0 { 100.0 } else { converted };
        let base = if source.overridden != 0 {
            source.base
        } else {
            source.base + source.global
        };
        for (j, target) in rows.iter_mut().enumerate() {
            let rate = source.conversion[j] + source.gain[j];
            if i == j || rate <= 0.0 || rate.is_nan() {
                continue;
            }
            let global = base * rate / 100.0;
            let total = source.total * rate / 100.0;
            if source.defence != 0 {
                for (slot, dest) in source.slots.iter_mut().zip(&mut target.slots) {
                    if *slot > 0.0 {
                        let amount = *slot * rate / 100.0;
                        if target.defence != 0 {
                            *dest += amount;
                        } else {
                            target.global += amount;
                        }
                        // Lua reduces the slot after each positive transfer.
                        *slot = *slot * remaining / 100.0;
                    }
                }
                target.global += global;
                target.total += total;
            } else {
                target.global += (global + 0.5).floor();
                target.total += (total + 0.5).floor();
            }
        }
        if source.defence != 0 {
            source.global = base * remaining / 100.0;
            source.total = source.total * remaining / 100.0;
        }
        rows[i] = source;
    }
}

const BASE: u32 = 0;
const INC: u32 = 1;
const MORE: u32 = 2;
const OVERRIDE: u32 = 3;
const FLAG: u32 = 4;
const LEVEL: u32 = 8;
const STRENGTH_LIFE: u32 = 16;
const INTELLIGENCE_MANA: u32 = 17;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PoolMod {
    pub(crate) value: f64,
    flags: i64,
    keywords: i64,
    offset: f64,
    pub(crate) kind: u32,
}

impl PoolMod {
    /// Kind codes 0..=4 represent BASE, INC, MORE, OVERRIDE, FLAG.
    /// Bit 3 denotes a Level multiplier with the supplied base offset.
    /// There are zero-valued positions 16 (Life) and 17 (Mana) for
    /// attribute bonuses. A disabled bonus contributes zero.
    pub fn new(value: f64, flags: i64, keywords: i64, offset: f64, kind: u32) -> Option<Self> {
        if matches!(kind, STRENGTH_LIFE | INTELLIGENCE_MANA) {
            if value != 0.0 || offset != 0.0 || flags != 0 || keywords != 0 {
                return None;
            }
        } else if kind & !LEVEL > FLAG
            || (kind & LEVEL == 0 && offset != 0.0)
            || (kind & !LEVEL == FLAG && (kind != FLAG || (value != 0.0 && value != 1.0)))
        {
            return None;
        }
        Some(Self {
            value,
            flags,
            keywords,
            offset,
            kind,
        })
    }

    fn identical(&self, other: &Self) -> bool {
        self.value.to_bits() == other.value.to_bits()
            && self.flags == other.flags
            && self.keywords == other.keywords
            && self.offset.to_bits() == other.offset.to_bits()
            && self.kind == other.kind
    }

    pub(crate) fn matches(&self, match_all: i64) -> bool {
        pob_match_mod(0, 0, self.flags, self.keywords, match_all) != 0
    }

    pub(crate) fn amount(&self, level: f64) -> f64 {
        if self.kind & LEVEL != 0 {
            pob_scale_mod(self.value, level, 1.0, self.offset, 0.0, 0, 0, 0, 0)
        } else {
            self.value
        }
    }
}

/// In this order: two life thresholds, Chaos Inoculation, then six buckets
/// each for Life, Mana, Spirit (main, Extra, Total, ES, Armour, Evasion).
/// The last 15 buckets are attribute inputs from CalcPerform.
pub type ActorBuckets = [Vec<PoolMod>; 36];

#[derive(Clone, Copy, Debug, Default)]
pub struct ActorResult {
    pub stats: [f64; 3],
    pub lowest: f64,
    pub total: f64,
    pub conditions: u16,
    pub devotion: f64,
    pub tribute: f64,
    pub bonuses: [Option<f64>; 3],
    pub pools: PoolResult,
}

fn validate(rows: &ActorBuckets) {
    for (i, bucket) in rows.iter().enumerate() {
        for row in bucket {
            assert!(
                i < 21 || row.kind <= FLAG,
                "attribute tags need a second pass"
            );
            assert!(row.kind != STRENGTH_LIFE || i == 3);
            assert!(row.kind != INTELLIGENCE_MANA || i == 9);
        }
    }
}

/// The context and row order of one actor at one point in CalcPerform.
pub struct CompiledActor {
    base: ActorBuckets,
    match_all: i64,
    level: f64,
    low_default: f64,
    accuracy_per_dex: f64,
}

pub struct ActorCandidate<'a> {
    owner: &'a CompiledActor,
    replacements: Box<[(usize, Vec<PoolMod>)]>,
}

impl ActorCandidate<'_> {
    pub fn changed_buckets(&self) -> usize {
        self.replacements.len()
    }
}

impl CompiledActor {
    pub fn new(
        base: ActorBuckets,
        match_all: i64,
        level: f64,
        low_default: f64,
        accuracy_per_dex: f64,
    ) -> Self {
        validate(&base);
        Self {
            accuracy_per_dex,
            base,
            match_all,
            level,
            low_default,
        }
    }

    /// Consume complete, already resolved buckets. In particular a removal
    /// can replace a nonempty bucket by an empty one, or reorder surviving rows.
    pub fn compile(&self, rows: ActorBuckets) -> ActorCandidate<'_> {
        validate(&rows);
        let replacements = rows
            .into_iter()
            .enumerate()
            .filter(|(index, bucket)| {
                let base = &self.base[*index];
                base.len() != bucket.len() || !base.iter().zip(bucket).all(|(a, b)| a.identical(b))
            })
            .collect();
        ActorCandidate {
            owner: self,
            replacements,
        }
    }

    /// Each worker owns its output slice and stack-local view. Never
    /// apply an overlay to a different snapshot, even at the same level.
    pub fn evaluate_many(&self, candidates: &[ActorCandidate<'_>], out: &mut [ActorResult]) {
        assert_eq!(candidates.len(), out.len());
        let mut view = self.base.each_ref().map(Vec::as_slice);
        for (candidate, result) in candidates.iter().zip(out) {
            assert!(std::ptr::eq(candidate.owner, self));
            for (index, bucket) in &candidate.replacements {
                view[*index] = bucket;
            }
            result.attributes(|i| view[i], self.match_all, self.accuracy_per_dex);
            result.pools.calculate(
                |i| view[i],
                self.match_all,
                self.level,
                self.low_default,
                result.bonuses,
            );
            for (index, _) in &candidate.replacements {
                view[*index] = &self.base[*index];
            }
        }
    }
}

// The ordered scan is shared by calcLib.val and doActorLifeManaSpirit.
// Inherent bonuses enter at their original positions in the BASE sum.
fn components(
    rows: &[PoolMod],
    match_all: i64,
    level: f64,
    bonuses: [Option<f64>; 3],
) -> (f64, f64, f64, Option<f64>) {
    let mut base = 0.0;
    let mut inc = 0.0;
    let mut more = 1.0;
    let mut forced = None;
    for row in rows {
        if !row.matches(match_all) {
            continue;
        }
        match row.kind & !LEVEL {
            BASE => base += row.amount(level),
            INC => inc += row.amount(level),
            MORE => more *= 1.0 + row.amount(level) / 100.0,
            OVERRIDE if forced.is_none() => forced = Some(row.amount(level)),
            STRENGTH_LIFE => base += bonuses[0].unwrap_or(0.0),
            INTELLIGENCE_MANA => base += bonuses[2].unwrap_or(0.0),
            _ => {}
        }
    }
    (base, inc, (more * 100.0 + 0.5).floor() / 100.0, forced)
}

impl ActorResult {
    pub(crate) fn attributes<'a>(
        &mut self,
        bucket: impl Fn(usize) -> &'a [PoolMod],
        match_all: i64,
        accuracy_per_dex: f64,
    ) {
        // With no tags the second pass reads exactly the same rows.
        self.stats = [21, 22, 23].map(|i| {
            let (base, inc, more, _) = components(bucket(i), match_all, 0.0, [None; 3]);
            // calcLib.val multiplies the two factors before applying the base.
            let value = (base * ((1.0 + inc / 100.0) * more) + 0.5).floor();
            if base != 0.0 && value > 0.0 {
                value
            } else {
                0.0
            }
        });
        let [s, d, i] = self.stats;
        self.lowest = s.min(d).min(i);
        self.total = s + d + i;
        let sh = s >= d && s >= i;
        let ih = i >= s && i >= d;
        let dh = d >= s && d >= i;
        // Bits follow the condition assignment order in calculateAttributes.
        self.conditions = [
            (sh && dh) || (ih && (sh || dh)),
            d > i,
            s > i,
            i > d,
            s > d,
            i > s,
            d > s,
            sh,
            ih,
            dh,
            i > s && i > d,
            d > s && d > i,
        ]
        .into_iter()
        .enumerate()
        .fold(0, |mask, (bit, set)| mask | (u16::from(set) << bit));
        let base_sum = |index: usize| {
            bucket(index)
                .iter()
                .filter(|row| row.kind == BASE && row.matches(match_all))
                .fold(0.0, |sum, row| sum + row.value)
        };
        self.devotion = base_sum(35);
        self.tribute = base_sum(34);
        let flag = |index: usize| {
            bucket(index)
                .iter()
                .any(|row| row.kind == FLAG && row.value == 1.0 && row.matches(match_all))
        };
        self.bonuses = [None; 3];
        if flag(24) {
            return;
        }
        let mult = if flag(25) { 2.0 } else { 1.0 };
        if !flag(26) && !flag(27) {
            self.bonuses[0] = Some(s * (if flag(28) { 1.0 } else { 2.0 }) * mult);
        }
        if !flag(29) && !flag(30) {
            let amount = bucket(31)
                .iter()
                .find(|row| row.kind == OVERRIDE && row.matches(match_all))
                .map_or(accuracy_per_dex, |row| row.value);
            self.bonuses[1] = Some(d * amount * mult);
        }
        if !flag(32) && !flag(33) {
            self.bonuses[2] = Some(i * 2.0 * mult);
        }
    }
}

#[repr(C)]
pub struct AttributeBatch {
    ends: [usize; 15],
    stats: [f64; 3],
    lowest: f64,
    total: f64,
    devotion: f64,
    tribute: f64,
    bonuses: [f64; 3],
    conditions: u16,
    presence: u8,
}

/// # Safety
/// Supply an exclusive initialized batch with nondecreasing exclusive ends
/// and a disjoint non-null, aligned row array valid through its final end.
/// These are actor buckets 21..36, without tags. Neither pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_actor_attributes(
    rows: *const PoolMod,
    batch: &mut AttributeBatch,
    match_all: i64,
    accuracy_per_dex: f64,
) {
    let rows = unsafe { std::slice::from_raw_parts(rows, batch.ends[14]) };
    let mut result = ActorResult::default();
    result.attributes(
        |index| {
            let i = index - 21;
            let start = if i == 0 { 0 } else { batch.ends[i - 1] };
            &rows[start..batch.ends[i]]
        },
        match_all,
        accuracy_per_dex,
    );
    batch.stats = result.stats;
    batch.lowest = result.lowest;
    batch.total = result.total;
    batch.devotion = result.devotion;
    batch.tribute = result.tribute;
    batch.conditions = result.conditions;
    batch.presence = 0;
    for (i, bonus) in result.bonuses.into_iter().enumerate() {
        batch.bonuses[i] = bonus.unwrap_or(0.0);
        batch.presence |= u8::from(bonus.is_some()) << i;
    }
}

#[repr(C)]
pub struct PoolBatch {
    ends: [usize; 21],
    result: PoolResult,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PoolResult {
    pub low: f64,
    pub full: f64,
    pub pools: [f64; 3],
    pub final_life: f64,
    pub lowest: f64,
    pub overrides: [u8; 3],
    pub ci: u8,
}

impl PoolResult {
    pub(crate) fn calculate<'a>(
        &mut self,
        bucket: impl Fn(usize) -> &'a [PoolMod],
        match_all: i64,
        level: f64,
        low_default: f64,
        bonuses: [Option<f64>; 3],
    ) {
        let sum_base = |mut sum: f64, bucket: &[PoolMod]| {
            for row in bucket {
                if row.kind & !LEVEL == BASE && row.matches(match_all) {
                    sum += row.amount(level);
                }
            }
            sum
        };
        let low = sum_base(0.0, bucket(0));
        let full = sum_base(0.0, bucket(1));
        self.low = 100.0 * if low > 0.0 { low } else { low_default };
        self.full = 100.0 * if full > 0.0 { full } else { 1.0 };
        self.ci = u8::from(
            bucket(2)
                .iter()
                .any(|row| row.kind == FLAG && row.value == 1.0 && row.matches(match_all)),
        );

        for i in 0..3 {
            let k = 3 + 6 * i;
            let (base, inc, more, forced) = components(bucket(k), match_all, level, bonuses);
            self.overrides[i] = u8::from(forced.is_some());
            // Chaos Inoculation keeps the Life that an override would replace.
            if let Some(value) = forced
                && (i != 0 || self.ci == 0)
            {
                self.pools[i] = value;
                continue;
            }
            let extra = sum_base(0.0, bucket(k + 1));
            let total = sum_base(0.0, bucket(k + 2));
            // Sum across the three conversion names without intermediate subtotals.
            let conv = (k + 3..=k + 5).fold(0.0, |sum, j| sum_base(sum, bucket(j)));
            let conv = if conv < 100.0 { conv } else { 100.0 };
            let pool = (base * (1.0 - conv / 100.0) + extra) * (1.0 + inc / 100.0) * more + total;
            let rounded = (pool + 0.5).floor();
            let minimum = if i == 2 { 0.0 } else { 1.0 };
            self.pools[i] = if rounded > minimum { rounded } else { minimum };
        }
        // Life is still output.LifeBeforeChaosInoculation here. Chaos Inoculation
        // overwrites it after all three primary outputs.
        let [life, mana, _] = self.pools;
        self.final_life = if self.ci != 0 { 1.0 } else { life };
        self.lowest = if self.final_life < mana {
            self.final_life
        } else {
            mana
        };
    }
}

/// # Safety
/// Supply an exclusive initialized batch and disjoint, aligned, non-null rows
/// readable through the final exclusive end. Ends must be nondecreasing.
/// Neither pointer is retained. Lua publishes FullLife when ci is set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_actor_pools(
    rows: *const PoolMod,
    batch: &mut PoolBatch,
    match_all: i64,
    level: f64,
    low_default: f64,
) {
    let rows = unsafe { std::slice::from_raw_parts(rows, batch.ends[20]) };
    let ends = &batch.ends;
    batch.result.calculate(
        |i| {
            let start = if i == 0 { 0 } else { ends[i - 1] };
            &rows[start..ends[i]]
        },
        match_all,
        level,
        low_default,
        [None; 3],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Str from CalcPerform calculateAttributes,
    /// `m_max(round(calcLib.val(modDB, "Str")), 0)`: the BASE sum times
    /// (1 + INC / 100) times the MORE product rounded to two decimals
    /// (ModDB:More), rounded half up. Expected values are from LuaJIT with
    /// Common.lua `round`. Sums at x.5 fail floor and truncation, sums just
    /// below x.5 fail ceil, and case 7 fails an unrounded MORE product.
    #[test]
    fn attribute_rounding_matches_lua() {
        let cases: [(&[(u32, f64)], f64); 10] = [
            (&[(BASE, 10.0), (INC, 5.0)], 11.0),
            (&[(BASE, 10.0), (INC, 4.9)], 10.0),
            (&[(BASE, 33.0), (INC, -50.0)], 17.0),
            (&[(BASE, 7.0), (MORE, 50.0)], 11.0),
            (&[(BASE, 21.0), (INC, 2.5), (MORE, -25.0)], 16.0),
            (&[(BASE, 3.0), (INC, -150.0)], 0.0),
            (&[(BASE, 200.0), (MORE, 0.4)], 200.0),
            (&[(BASE, 100.0), (MORE, 12.5), (MORE, 12.5)], 127.0),
            (&[(BASE, 1.0), (INC, 1149.0)], 12.0),
            (&[(BASE, 5.0), (BASE, 0.5), (INC, 0.0)], 6.0),
        ];
        for (i, (rows, expected)) in cases.iter().enumerate() {
            let rows: Vec<PoolMod> = rows
                .iter()
                .map(|&(kind, value)| PoolMod::new(value, 0, 0, 0.0, kind).unwrap())
                .collect();
            let mut result = ActorResult::default();
            result.attributes(|b| if b == 21 { &rows } else { &[] }, 0, 6.0);
            assert_eq!(
                result.stats[0].to_bits(),
                expected.to_bits(),
                "case {}: {} against {expected}",
                i + 1,
                result.stats[0]
            );
        }
    }
}
