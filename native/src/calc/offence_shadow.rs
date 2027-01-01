//! Runs offence.rs on the state at the entry of calcs.offence and compares the
//! whole state with a second pack, made from Lua's own state at the end of the
//! same section (native/audit/shadow_offence.lua). Production does not call it.
//!
//! The second pack lists the rows, texts and references of the first one in the
//! same order, so equal numbers mean equal objects. Only what the section made
//! is compared by content.
use super::cfg::{CfgId, Stats};
use super::data::{OffenceSkill, answer, outcome, shared};
use super::names::{Damage, condition, field, multiplier, name, source};
use super::offence::{BRANCH_WORDS, Branch, Branches, Offence, Place, State};
use super::offence_head as head;
use super::offence_place::place;
use super::query::{Binding, Calc, Reads};
use super::{Refuse, Step};
use crate::store::{MORE, NONE, Overlay, Row, Snapshot, Sym, Value, View, bytes};
use std::collections::HashMap;
use std::fmt::Write;
use std::time::Instant;

mod ailment;

pub struct OffenceShadow {
    base: Snapshot,
    over: Overlay,
    binding: Binding,
    reads: Reads,
    place: Place,
    state: State,
    branches: Branches,
    /// Cfgs of the pack
    cfgs: usize,
}

/// The sections that a run goes through. The last one is a part of each damage
/// pass and gets the number of passes to do.
const PARTS: [fn(&mut Offence, usize) -> Step; 7] = [
    |offence, _| offence.prepare(),
    |offence, _| offence.use_skill(),
    |offence, _| offence.start_damage(),
    |offence, _| offence.speed(),
    |offence, count| {
        let mut passes = offence.state.passes.into_iter().flatten().take(count);
        passes.try_for_each(|pass| offence.exerts(pass))
    },
    |offence, _| offence.damage_passes(),
    |offence, _| offence.combine_damage(),
];
/// The part above that `damage_passes` does as well
const EXERTS: usize = 4;

impl OffenceShadow {
    /// `attach` is written by `attach` of shadow_offence.lua, in this order.
    fn load(pack: &[u8], attach: &[u32], skill: &OffenceSkill) -> Result<OffenceShadow, String> {
        let mut base = Snapshot::load(pack)?;
        let data = shared().ok_or("the static data is missing")?;
        let strings = base.counts.strings;
        let mut binding = Binding::install(&mut base);
        // The other pack has to give its new texts the same numbers.
        if base.counts.strings != strings {
            return Err("the pack lacks a constant".into());
        }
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
        let cfgs = over.cfgs.len().0;
        let symbol = |text: &[u8]| symbols.get(text).copied();
        let place = place((&base, &mut over), &binding, data, symbol, attach, skill)?;
        over.cfgs.keep();
        Ok(OffenceShadow {
            reads: Reads::new(&base),
            base,
            over,
            binding,
            place,
            state: State::default(),
            branches: Branches::default(),
            cfgs,
        })
    }

    fn run(&mut self, skill: &OffenceSkill, parts: usize, passes: usize) -> Result<(), String> {
        self.over.reset(&self.base);
        self.state = State {
            weapon_range: skill.weapon_range,
            precise_technique: skill.precise_technique.0.truthy(),
            decay_inflicted: skill.decay_inflicted,
            ..State::default()
        };
        self.branches.take();
        let mut offence = self.offence(skill)?;
        for (at, part) in PARTS[..parts].iter().enumerate() {
            if at == EXERTS && parts > EXERTS + 1 {
                continue;
            }
            part(&mut offence, passes).map_err(reason)?;
            if offence.state.done {
                break;
            }
        }
        Ok(())
    }
    fn offence<'a>(&'a mut self, skill: &'a OffenceSkill) -> Result<Offence<'a>, String> {
        Ok(Offence {
            calc: Calc {
                base: &self.base,
                over: &mut self.over,
                binding: &self.binding,
                reads: Some(&self.reads),
            },
            data: shared().ok_or("the static data is missing")?,
            skill,
            place: &self.place,
            state: &mut self.state,
            branches: &self.branches,
        })
    }

    /// The functions of offence_head.rs on the state after all parts, in the order
    /// of `head` in shadow_offence.lua, which calls their originals.
    fn head(&mut self, skill: &OffenceSkill, given: &[f64]) -> Result<Vec<f64>, String> {
        let mut out = Vec::new();
        check_head(&mut self.offence(skill)?, given, &mut out).map_err(reason)?;
        Ok(out)
    }

    fn view(&self) -> View<'_> {
        View {
            base: &self.base,
            over: &self.over,
        }
    }

    fn pass_code(&self, pass: &head::Pass) -> u32 {
        let place = &self.place;
        let own = (Some(pass.cfg), pass.output, pass.source, pass.hand);
        let hand = |hand: usize| {
            let (output, source) = (place.hands[hand], place.sources[hand]);
            (place.weapon_cfgs[hand], output, source, Some(hand))
        };
        let skill = (Some(place.cfg), place.output, place.data, None);
        let codes = [hand(0), hand(1), skill];
        codes
            .iter()
            .position(|code| *code == own)
            .map_or(4, |at| at as u32 + 1)
    }
    fn stats_code(&self, cfg: Option<CfgId>) -> u32 {
        let stats = cfg.and_then(|cfg| self.over.cfgs.get(cfg).skill_stats.as_ref());
        let frame = match stats {
            None => return 0,
            Some(Stats::Frame(frame)) => *frame,
            Some(Stats::Packed(_)) => return 3,
        };
        let hands = self.place.hands.iter();
        hands
            .zip(1..)
            .find(|(hand, _)| hand.0 == frame)
            .map_or(3, |found| found.1)
    }

    /// What differs from the state of the other pack. The pack cannot hold
    /// cfg.skillStats, the output of a hand: `stats_code` tells Lua about it.
    fn compare(&self, pack: &[u8]) -> Result<Vec<String>, String> {
        // Row 0 lists the texts and differs by design. Store 0 holds the listed rows.
        differences(self.view(), self.cfgs, 1, pack)
    }
}

/// What differs from the state of another pack. The rows and stores before `listed` are not
/// compared.
pub(super) fn differences(
    view: View,
    cfgs: usize,
    listed: u32,
    pack: &[u8],
) -> Result<Vec<String>, String> {
    let (base, own) = (view.base, view.over);
    let other = Snapshot::load(pack)?;
    let over = Overlay::new(&other);
    let mut diff = Differ {
        ours: view,
        theirs: View {
            base: &other,
            over: &over,
        },
        rows: base.counts.rows,
        pairs: [HashMap::new(), HashMap::new()],
        out: Vec::new(),
    };
    if other.counts.rows < diff.rows || other.counts.strings < base.counts.strings {
        return Err("the other pack lacks rows or texts of the first".into());
    }
    for id in listed..diff.rows {
        diff.row("changed", id, id);
    }
    if other.stores.len() != base.stores.len() || other.actors.len() != base.actors.len() {
        return Err("the packs have other stores or actors".into());
    }
    for store in listed..other.stores.len() as u32 {
        diff.store(store);
    }
    for actor in 0..other.actors.len() {
        let [ours, theirs] = [own, &over].map(|over| over.frames.get(actor as u32));
        let entries = |frame: Option<&super::output::Frame>| {
            frame.map(|frame| frame.entries().collect::<Vec<_>>())
        };
        let what = format!("frame {actor}");
        diff.entries(&what, entries(ours), entries(theirs), |index| {
            match index.checked_sub(field::COUNT) {
                Some(sym) => diff_text(view, sym as Sym),
                None => field::texts().all[index].clone(),
            }
        });
        let [ours, theirs] = [(base, own), (&other, &over)].map(|(base, over)| {
            let skills = over.skills(base, actor);
            format!("{:?} {skills:?}", base.actors[actor].store)
        });
        if ours != theirs {
            diff.out.push(format!("actor {actor}: {ours} / {theirs}"));
        }
    }
    for at in 0..cfgs {
        let [ours, theirs] = [own, &over].map(|over| {
            let id: Option<CfgId> = over.cfgs.packed(at);
            id.map(|id| {
                let mut cfg = over.cfgs.get(id).clone();
                (cfg.skill_cond, cfg.override_cond) = (None, None);
                // See `stats_code`.
                cfg.skill_stats = None;
                (format!("{cfg:?}"), over.cfgs.flattened(id))
            })
        });
        let (Some(ours), Some(theirs)) = (ours, theirs) else {
            return Err("the other pack lacks a cfg".into());
        };
        if ours.0 != theirs.0 {
            diff.out
                .push(format!("cfg {at}: {} / {}", ours.0, theirs.0));
        }
        for (what, ours, theirs) in [
            ("skillCond", &ours.1[0], &theirs.1[0]),
            ("overrideCond", &ours.1[1], &theirs.1[1]),
        ] {
            let entries = |map: &Option<crate::store::Map>| {
                let map = map.as_ref()?.entries().iter();
                Some(map.map(|&(sym, value)| (sym as usize, value)).collect())
            };
            let what = format!("cfg {at} {what}");
            diff.entries(&what, entries(ours), entries(theirs), |sym| {
                diff_text(view, sym as Sym)
            });
        }
    }
    Ok(diff.out)
}

fn diff_text(view: View, sym: Sym) -> String {
    if sym >= view.over.counts.strings {
        return format!("text {sym} of the other pack");
    }
    String::from_utf8_lossy(&view.text(sym).bytes).into()
}
/// Neither pack knows the tag that receives an evaluated divVar.
fn without_live(tags: String) -> String {
    let mut parts = tags.split("live: ");
    let mut out: String = parts.next().unwrap_or_default().into();
    for part in parts {
        out.push_str(part.trim_start_matches(|c: char| c.is_ascii_digit()));
    }
    out
}

fn reason(refuse: Refuse) -> String {
    match refuse {
        Refuse::Unsupported(why) => why.into(),
        Refuse::Raises(why) => format!("raises: {why}"),
        other => format!("raises: {other:?}"),
    }
}

/// `given` are the made numbers of `head` in shadow_offence.lua.
fn check_head(offence: &mut Offence, given: &[f64], out: &mut Vec<f64>) -> Step {
    let (place, data, skill) = (offence.place, offence.data, offence.skill);
    let conversion = offence.state.conversion.clone();
    let passes = offence.state.passes;
    let calc = &mut offence.calc;
    let effective = skill.mode_effective.0.truthy();
    let of = head::Source {
        mods: place.mods,
        cfg: place.cfg,
        data: place.data,
    };
    let cooldown = head::skill_cooldown(calc, data, of)?;
    out.extend([
        cooldown.value,
        cooldown.no_cooldown_chance,
        cooldown.unrounded,
    ]);
    let enemy = place.enemy_db;
    out.push(head::skill_duration(calc, data, of, effective, enemy)?);
    out.push(head::buff_expiration(calc, data, enemy, Some(place.cfg))?);
    out.push(head::warcry_cast_time(calc, data, of, place.mod_db)?);
    out.push(f64::from(head::has_leech_source(calc, place.mods)));
    out.push(f64::from(head::has_leech_source(calc, enemy)));
    for pass in passes.into_iter().flatten() {
        let mut hand = head::damage_gain(calc, place.mods, pass.cfg)?;
        hand.gain.iter().for_each(|row| out.extend(row));
        head::base_hit(calc, of, enemy, skill.base_multiplier, pass, &mut hand)?;
        let ranges = head::damage_ranges(&conversion, &hand);
        for (kind, range) in Damage::ALL.into_iter().zip(ranges) {
            out.extend([range.converted_min, range.converted_max]);
            out.extend([range.gained_min, range.gained_max]);
            calc.set_out(pass.output, field::SUMMED_MIN_BASE[kind], range.summed_min)?;
            calc.set_out(pass.output, field::SUMMED_MAX_BASE[kind], range.summed_max)?;
        }
        for (field, value) in [
            field::SCALED_DAMAGE_EFFECT,
            field::FIST_OF_WAR_DAMAGE_EFFECT,
            field::ANCESTRAL_CALL_DAMAGE_EFFECT,
            field::ANCESTRAL_EMPOWERMENT_DAMAGE_EFFECT,
            field::ANCESTRAL_EMPOWERMENT_COMBINED_DAMAGE_EFFECT,
            field::CRIT_MULTIPLIER,
            field::CRIT_CHANCE,
        ]
        .into_iter()
        .zip(given)
        {
            calc.set_out(pass.output, field, *value)?;
        }
        let given = &given[7..];
        for (kind, flags) in Damage::ALL.into_iter().zip([0, 0x1F, 0x01, 0x10, 0x06]) {
            let hit = head::damage(calc, of, pass.output, pass.cfg, kind, flags)?;
            out.extend([hit.0, hit.1]);
            for (crit, unscalable) in [(false, false), (true, false), (true, true)] {
                out.extend(head::roll_hit(
                    calc,
                    hit,
                    pass.output,
                    given[0],
                    crit,
                    given[1],
                    unscalable,
                )?);
            }
        }
        for res in head::LEECHED {
            for kind in Damage::ALL {
                let (mods, cfg) = (place.mods, pass.cfg);
                out.push(head::leech_percent(calc, res, kind, mods, cfg, enemy)?);
            }
            for (field, value) in [
                field::LEECH_DURATION[res],
                field::LEECH_INSTANCES[res],
                field::LEECH_AMOUNT_HIT_MIN[res],
                field::LEECH_AMOUNT_HIT_MAX[res],
                field::LEECH_AMOUNT_CRIT_MIN[res],
                field::LEECH_AMOUNT_CRIT_MAX[res],
            ]
            .into_iter()
            .zip(&given[2..])
            {
                calc.set_out(pass.output, field, *value)?;
            }
            out.extend(head::hand_leech(calc, Some(pass.output), res)?);
        }
    }
    for res in head::LEECHED {
        out.extend(head::hand_leech(calc, None, res)?);
        out.push(head::pooled_leech(
            calc,
            place.hands,
            res,
            [given[0], given[1]],
        )?);
    }
    Ok(())
}

struct Differ<'a> {
    ours: View<'a>,
    theirs: View<'a>,
    /// Rows of the entry state, which both sides number alike
    rows: u32,
    /// New rows of both sides that take each other's place
    pairs: [HashMap<u32, u32>; 2],
    out: Vec<String>,
}

impl Differ<'_> {
    /// Numbers by their bits, except that every NaN is the same
    fn same(&self, ours: Value, theirs: Value) -> bool {
        match (ours, theirs) {
            (Value::Num(a), Value::Num(b)) => {
                a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan()
            }
            (Value::Str(a), Value::Str(b)) => self.same_text(a, b),
            (Value::Scaled(..), _) | (_, Value::Scaled(..)) => false,
            _ => ours.same(theirs),
        }
    }
    fn same_text(&self, ours: Sym, theirs: Sym) -> bool {
        match (ours, theirs) {
            (NONE, NONE) => true,
            (NONE, _) | (_, NONE) => false,
            _ => self.ours.text(ours).bytes == self.theirs.text(theirs).bytes,
        }
    }
    fn show(view: View, value: Value) -> String {
        match value {
            Value::Str(sym) => format!("{:?}", diff_text(view, sym)),
            other => format!("{other:?}"),
        }
    }
    fn show_row(view: View, row: &Row) -> String {
        let mut out = diff_text(view, row.name);
        let source = row.source.as_ref();
        let source = source.map(|source| diff_text(view, source.full));
        let _ = write!(
            out,
            " {} {} bits {} flags {:x} keywords {:x} source {source:?} digits {:?} tags {}",
            diff_text(view, row.kind),
            Self::show(view, row.value),
            row.bits,
            row.flags,
            row.keywords,
            row.precision,
            without_live(format!("{:?}", row.tags)),
        );
        out
    }
    /// Compares the contents of two rows.
    fn row(&mut self, what: &str, ours: u32, theirs: u32) -> bool {
        let (a, b) = (self.ours.row(ours), self.theirs.row(theirs));
        let source = |row: &Row| row.source.as_ref().map_or(NONE, |source| source.full);
        let same = self.same_text(a.name, b.name)
            && self.same_text(a.kind, b.kind)
            && a.bits == b.bits
            && self.same(a.value, b.value)
            && self.same(a.inner, b.inner)
            && a.flags == b.flags
            && a.keywords == b.keywords
            && a.precision == b.precision
            && self.same_text(source(a), source(b))
            && a.tags.len() == b.tags.len()
            && (a.tags.is_empty()
                || a.tags == b.tags
                || without_live(format!("{:?}", a.tags)) == without_live(format!("{:?}", b.tags)));
        if !same {
            let ours = Self::show_row(self.ours, a);
            let theirs = Self::show_row(self.theirs, b);
            self.out.push(format!("row {what}: {ours} / {theirs}"));
        }
        same
    }
    /// Rows in order. A new row must take the place of the same new row everywhere.
    fn rows(&mut self, what: impl Fn() -> String, ours: &[u32], theirs: &[u32]) {
        if ours.len() != theirs.len() {
            let text = |view: View, rows: &[u32]| {
                let last = rows.last().map(|&id| Self::show_row(view, view.row(id)));
                format!("{} rows, last {last:?}", rows.len())
            };
            let (ours, theirs) = (text(self.ours, ours), text(self.theirs, theirs));
            return self.out.push(format!("{}: {ours} / {theirs}", what()));
        }
        for (&a, &b) in ours.iter().zip(theirs) {
            if b < self.rows && a >= self.rows {
                // start.rs and buffs.rs add a copy where Lua adds the row itself.
                self.row(&what(), a, b);
                continue;
            }
            if a < self.rows || b < self.rows {
                if a != b {
                    let a = Self::show_row(self.ours, self.ours.row(a));
                    let b = Self::show_row(self.theirs, self.theirs.row(b));
                    self.out.push(format!("{} order: {a} / {b}", what()));
                }
                continue;
            }
            let known = (self.pairs[0].insert(a, b), self.pairs[1].insert(b, a));
            match known {
                (None, None) => {
                    self.row(&what(), a, b);
                }
                (Some(x), Some(y)) if (x, y) == (b, a) => {}
                _ => self
                    .out
                    .push(format!("{}: a new row stands for two", what())),
            }
        }
    }
    fn store(&mut self, store: u32) {
        let (ours, theirs) = (self.ours, self.theirs);
        let tables = ours
            .found_tables(store)
            .into_iter()
            .zip(theirs.found_tables(store));
        for (what, (a, b)) in ["conditions", "multipliers"].into_iter().zip(tables) {
            let entries = |map: Option<&crate::store::Map>| {
                let map = map?.entries().iter();
                Some(map.map(|&(sym, value)| (sym as usize, value)).collect())
            };
            let what = format!("store {store} {what}");
            self.entries(&what, entries(a), entries(b), |sym| {
                diff_text(ours, sym as Sym)
            });
        }
        let known = ours.base.counts.strings;
        for name in 0..theirs.base.counts.strings {
            let own = if name < known {
                ours.rows(store, name)
            } else {
                &[]
            };
            let what = || format!("store {store} {}", diff_text(theirs, name));
            self.rows(what, own, theirs.rows(store, name));
        }
        for name in known..ours.over.counts.strings {
            if !ours.rows(store, name).is_empty() {
                self.out.push(format!("store {store}: a new modifier name"));
            }
        }
        match (ours.flat(store), theirs.flat(store)) {
            (Some(a), Some(b)) => self.rows(|| format!("store {store}"), a, b),
            (None, None) => {}
            _ => self.out.push(format!("store {store} has another class")),
        }
    }
    fn entries(
        &mut self,
        what: &str,
        ours: Option<Vec<(usize, Value)>>,
        theirs: Option<Vec<(usize, Value)>>,
        name: impl Fn(usize) -> String,
    ) {
        let (Some(ours), Some(theirs)) = (&ours, &theirs) else {
            if ours.is_some() != theirs.is_some() {
                self.out.push(format!("{what} exists on one side only"));
            }
            return;
        };
        let equal = |(a, b): (&(usize, Value), &(usize, Value))| a.0 == b.0 && self.same(a.1, b.1);
        if ours.len() == theirs.len() && ours.iter().zip(theirs).all(equal) {
            return;
        }
        let find = |entries: &[(usize, Value)], key| {
            let at = entries.binary_search_by_key(&key, |entry| entry.0);
            at.map_or(Value::Nil, |at| entries[at].1)
        };
        let new = theirs.iter().filter(|entry| {
            let known = ours.binary_search_by_key(&entry.0, |entry| entry.0);
            known.is_err()
        });
        for &(key, _) in ours.iter().chain(new) {
            let (a, b) = (find(ours, key), find(theirs, key));
            if !self.same(a, b) {
                let (a, b) = (Self::show(self.ours, a), Self::show(self.theirs, b));
                self.out.push(format!("{what} {}: {a} / {b}", name(key)));
            }
        }
    }
}

#[repr(C)]
pub struct OffenceReply {
    /// One bit per branch
    reached: [u64; BRANCH_WORDS],
    nanoseconds: f64,
    /// calcs.offence returned, and grantedEffectLevel.cost is that of the ammo skill
    done: u32,
    ammo_cost: u32,
    /// actor.weaponRange1 and 2, NaN for nil
    weapon_range: [f64; 2],
    monster_life: f64,
    /// canDeal by damage type, then canDealDamageOverTime
    can_deal: u32,
    /// passList: 1 main hand, 2 off hand, 3 skill, 4 a mixture
    passes: [u32; 2],
    /// skillStats of both weapon cfgs: 1 output.MainHand, 2 output.OffHand, 3 something else
    skill_stats: [u32; 2],
    /// activeSkill.conversionTable and its `mult`
    conversion: [[f64; 5]; 5],
    remaining: [f64; 5],
    quantity_multiplier: f64,
}

/// Loads the pack of the entry state. Null on success, otherwise the reason.
///
/// # Safety
/// `pack` has `size` readable bytes and `attach` has `words` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_offence_load(
    pack: *const u8,
    size: usize,
    attach: *const u32,
    words: usize,
    skill: &OffenceSkill,
    out: &mut *mut OffenceShadow,
    len: &mut usize,
) -> *const u8 {
    *out = std::ptr::null_mut();
    // SAFETY: forwarded from the caller.
    let (pack, attach) = unsafe { (bytes(pack, size), std::slice::from_raw_parts(attach, words)) };
    outcome(len, || {
        *out = Box::into_raw(Box::new(OffenceShadow::load(pack, attach, skill)?));
        Ok(())
    })
}

/// Runs the first `parts` sections `repeats` times from the entry state, and
/// checks that each run repeats the first one. The section inside the damage
/// passes does the first `passes` of them. Null, or why Rust refuses.
#[unsafe(no_mangle)]
pub extern "C" fn pob_offence_run(
    shadow: &mut OffenceShadow,
    skill: &OffenceSkill,
    parts: usize,
    passes: usize,
    repeats: u32,
    reply: &mut OffenceReply,
    len: &mut usize,
) -> *const u8 {
    outcome(len, || {
        shadow.run(skill, parts, passes)?;
        let first = shadow.over.state(&shadow.base);
        let state = shadow.state.clone();
        let start = Instant::now();
        for _ in 0..repeats {
            shadow.run(skill, parts, passes)?;
        }
        *reply = OffenceReply {
            nanoseconds: start.elapsed().as_nanos() as f64 / f64::from(repeats.max(1)),
            done: state.done.into(),
            ammo_cost: state.ammo_cost.into(),
            weapon_range: state.weapon_range.map(|range| range.unwrap_or(f64::NAN)),
            monster_life: state.monster_life,
            can_deal: state
                .can_deal
                .into_iter()
                .chain([state.can_deal_over_time])
                .zip(0..)
                .map(|(can, bit)| u32::from(can) << bit)
                .sum(),
            passes: state
                .passes
                .map(|pass| pass.map_or(0, |pass| shadow.pass_code(&pass))),
            skill_stats: shadow.place.weapon_cfgs.map(|cfg| shadow.stats_code(cfg)),
            conversion: state.conversion.skill,
            remaining: state.conversion.remaining,
            quantity_multiplier: state.quantity_multiplier,
            reached: shadow.branches.take(),
        };
        if shadow.over.state(&shadow.base) != first {
            return Err("SHADOW: a second run differs from the first".into());
        }
        Ok(())
    })
}

/// Runs the functions of offence_head.rs after `pob_offence_run` with all parts,
/// and writes their numbers. Null, or why Rust refuses.
///
/// # Safety
/// `given` has 15 numbers and `out` has room for `room`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_offence_head(
    shadow: &mut OffenceShadow,
    skill: &OffenceSkill,
    given: &[f64; 15],
    out: *mut f64,
    room: usize,
    count: &mut usize,
    len: &mut usize,
) -> *const u8 {
    *count = 0;
    outcome(len, || {
        let numbers = shadow.head(skill, given)?;
        if numbers.len() > room {
            return Err("SHADOW: too many numbers".into());
        }
        *count = numbers.len();
        // SAFETY: guaranteed by the caller.
        unsafe { std::ptr::copy_nonoverlapping(numbers.as_ptr(), out, numbers.len()) };
        Ok(())
    })
}

/// A function of offence_head.rs that only reads its arguments
#[unsafe(no_mangle)]
pub extern "C" fn pob_offence_pure(kind: u32, x: &[f64; 7], out: &mut [f64; 3]) {
    *out = match kind {
        0 => [head::area_mod(x[0], x[1]), 0.0, 0.0],
        1 => [
            head::radius(x[0], x[1], (x[2] != 0.0).then_some(x[2])),
            0.0,
            0.0,
        ],
        2 => [head::tertiary_radius(x[0], x[1], x[2], x[3]), 0.0, 0.0],
        3 => [head::effective_roll(x[0], x[1], x[2], x[3]), 0.0, 0.0],
        _ => head::instance_roll([x[0], x[1]], [x[2], x[3]], x[4], x[5], x[6])
            .unwrap_or([f64::INFINITY; 3]),
    };
}

/// Null if the state equals that of the other pack, otherwise the differences.
///
/// # Safety
/// `pack` has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_offence_compare(
    shadow: &OffenceShadow,
    pack: *const u8,
    size: usize,
    len: &mut usize,
) -> *const u8 {
    // SAFETY: forwarded from the caller.
    let pack = unsafe { bytes(pack, size) };
    outcome(len, || {
        let differences = shadow.compare(pack)?;
        if differences.is_empty() {
            return Ok(());
        }
        let count = differences.len();
        let shown = differences[..count.min(6)].join("; ");
        Err(format!("{count} differences: {shown}"))
    })
}

/// Nanoseconds of one typed query, `kind` 0 Sum, 1 Flag, 2 More of a name that
/// the skill has, 3 to 5 of one that it lacks. Queries modDB's child, skillModList.
#[unsafe(no_mangle)]
pub extern "C" fn pob_offence_query(
    shadow: &mut OffenceShadow,
    kind: u32,
    with_cfg: bool,
    repeats: u32,
) -> f64 {
    let place = &shadow.place;
    let calc = Calc {
        base: &shadow.base,
        over: &mut shadow.over,
        binding: &shadow.binding,
        reads: None,
    };
    let cfg = with_cfg.then_some(place.cfg);
    let (known, missing) = ([name::DAMAGE], [name::TRANSFIGURATION_OF_SOUL]);
    let names = if kind < 3 { &known } else { &missing };
    let start = Instant::now();
    for _ in 0..repeats {
        let names = std::hint::black_box(names);
        let failed = match kind % 3 {
            0 => calc.sum(place.mods, crate::store::INC, cfg, names).is_err(),
            1 => calc.flag(place.mods, cfg, names).is_err(),
            _ => calc.more(place.mods, cfg, names).is_err(),
        };
        std::hint::black_box(failed);
    }
    start.elapsed().as_nanos() as f64 / f64::from(repeats.max(1))
}

/// The names of the branches, or with `kind` 1 every text that a pack needs,
/// one per line.
#[unsafe(no_mangle)]
pub extern "C" fn pob_offence_texts(kind: u32, len: &mut usize) -> *const u8 {
    let mut out = String::new();
    if kind == 0 {
        out = Branch::ALL.join("\n");
    } else {
        for texts in [name::texts(), source::texts()] {
            texts
                .all
                .iter()
                .for_each(|text| out += &format!("{text}\n"));
        }
        for text in &condition::texts().all {
            out += &format!("{text}\nCondition:{text}\n");
        }
        for text in &multiplier::texts().all {
            out += &format!("{text}\nMultiplier:{text}\n");
        }
    }
    answer(len, out.into())
}

/// # Safety
/// `shadow` is null or comes from pob_offence_load and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_offence_free(shadow: *mut OffenceShadow) {
    if !shadow.is_null() {
        // SAFETY: guaranteed by the caller.
        drop(unsafe { Box::from_raw(shadow) });
    }
}
