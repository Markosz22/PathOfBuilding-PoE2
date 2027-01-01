//! calcs.perform for a candidate of a ranking: the state in front of calcs.defence (start.rs and
//! buffs.rs), calcs.defence, Exposure, then what the ranking needs of calcs.buildDefenceEstimations and
//! calcs.offence. Nothing comes from Lua between them. The life pools of companions and Spectres are
//! not ported, so estimations that depend on them are refused.
//!
//! The main skill is packed once, because a candidate that rank.rs accepts does not change it before
//! calcs.offence (native/audit/shadow_chain.py compares it).
use super::buffs;
use super::cfg::CfgId;
use super::data::{Build, OffenceSkill, Static, shared};
use super::defence::{self, Branches, Defence, Reserved, SkillData};
use super::defence_recovery::{self, Recovery};
use super::ehp::{self, Estimations};
use super::input::Input;
use super::names::{Field, Key, POOLS, Resource, Slot, source};
use super::offence::{self, Offence, Place, State};
use super::offence_place::place;
use super::perform::exposure::{self, exposure};
use super::query::{Binding, Calc, Db, FrameId, Reads};
use super::start;
use super::triggers::triggers;
use super::{Refuse, Step};
use crate::store::{Cfg, MORE, NONE, Overlay, Snapshot, Sym, Text, Value, View};
use std::collections::HashMap;

mod shadow;

/// With one of these the hit pools include the life of allies.
const ALLIES: [&[u8]; 3] = [
    b"TakenFromSpectresBeforeYou",
    b"TakenFromCompanionBeforeYou",
    b"TakenFromCompanionBeforeYouFromDeflected",
];

/// Numbers in the pack. party_members is NONE if the player has none.
pub(crate) struct Actors {
    pub(crate) player: u32,
    pub(crate) mod_db: u32,
    pub(crate) enemy_db: u32,
    pub(crate) env_db: u32,
    pub(crate) party_members: u32,
    /// skillModList of the active skills. The pack lists one cfg for each.
    pub(crate) skills: Vec<u32>,
}

/// The main skill, as NativeSkill.lua and NativeData.lua describe it
pub(crate) struct Skill {
    /// For offence_place.rs
    pub(crate) attach: Vec<u32>,
    pub(crate) data: Box<OffenceSkill>,
}

/// What a ranking needs besides calcs.defence
#[derive(Clone, Copy)]
pub(crate) struct Parts {
    /// calcs.buildDefenceEstimations
    pub(crate) estimations: bool,
    /// calcs.offence
    pub(crate) offence: bool,
}

/// calcs.offence. Each section ends early once the skill turns out to be disabled.
const SECTIONS: [fn(&mut Offence) -> Step; 8] = [
    |offence| offence.prepare(),
    |offence| offence.use_skill(),
    |offence| offence.start_damage(),
    |offence| offence.speed(),
    |offence| offence.damage_passes(),
    |offence| offence.combine_damage(),
    |offence| offence.ailments(),
    |offence| offence.skill_dots(),
];
/// The states that shadow.rs compares: the entry, one after each of these four parts, and one
/// after each of SECTIONS
const PERFORM: usize = 1;
const DEFENCE: usize = 2;
const EXPOSURE: usize = 3;
const ESTIMATIONS: usize = 4;
const END: usize = ESTIMATIONS + SECTIONS.len();

/// The base build at the entry of calcs.perform
pub(crate) struct Chain {
    base: Snapshot,
    binding: Binding,
    data: &'static Static,
    actors: Actors,
    symbols: HashMap<Box<[u8]>, Sym>,
    slots: [Sym; Slot::ALL.len()],
    allies: [Sym; ALLIES.len()],
    precise_technique: Sym,
    start: start::Inputs,
    orders: start::Orders,
    buffs: buffs::Inputs,
    buff_orders: buffs::Orders,
    /// None if no stat of the ranking needs calcs.offence
    skill: Option<Skill>,
    /// Outputs of skillData that the reservation writes, by `reservation`
    reserved: [Field; RESERVED],
}

/// What one thread changes for a candidate
pub(crate) struct Lane {
    over: Overlay,
    start: start::Work,
    buffs: buffs::Work,
    reserved: Reserved,
    branches: Branches,
    /// The reservation refuses if it does not know what its queries read.
    reads: Reads,
    actor: defence::Actor,
    cfgs: ehp::Cfgs,
    exposure: Box<[exposure::Skill]>,
    /// `{ source = "Skill" }`
    skill_source: CfgId,
    offence: Option<Place>,
    state: State,
    offence_branches: offence::Branches,
}

impl Chain {
    /// `words` has what P.startWords and P.buffWords of NativePerform.lua write, then the keys of the
    /// buffs of the base in the order of pairs.
    pub(crate) fn load(
        pack: &[u8],
        actors: Actors,
        skill: Option<Skill>,
        words: &[u32],
    ) -> Result<Chain, String> {
        let mut base = Snapshot::load(pack)?;
        let data = shared().ok_or("the static data is missing")?;
        let known = |id: u32, len: usize| (id as usize) < len;
        let (stores, count) = (base.stores.len(), base.actors.len());
        let party = actors.party_members;
        if !known(actors.player, count)
            || party != NONE && !known(party, count)
            || ![actors.mod_db, actors.enemy_db, actors.env_db]
                .iter()
                .chain(&actors.skills)
                .all(|&id| known(id, stores))
        {
            return Err("unknown actor or store".into());
        }
        let mut binding = Binding::install(&mut base);
        let strings = base.arena.strings.iter().zip(0..);
        let symbols: HashMap<Box<[u8]>, Sym> = strings
            .map(|(text, sym)| (text.bytes.clone(), sym))
            .collect();
        let more = &base.arena.strings[MORE as usize].bytes;
        // A name without a symbol has no modifier.
        let digits = data.high_precision_mods.0.iter();
        let digits = digits
            .filter(|(_, kind, _)| **kind == **more)
            .filter_map(|(name, _, digits)| Some((*symbols.get(&**name)?, *digits as u32)));
        binding.set_precision(digits.collect());

        let mut words = Input::new(words);
        let mut over = Overlay::new(&base);
        let mut calc = Calc {
            base: &base,
            over: &mut over,
            binding: &binding,
            reads: None,
        };
        let (start, orders) = (words.start(&calc), words.start_orders());
        let buffs = words.buffs(&calc);
        let (mut work, branches) = (start::Work::default(), Branches::default());
        let buff_orders =
            start::perform(&mut calc, data, &start, &mut work, &orders).and_then(|()| {
                buffs::bind(&mut calc, data, &buffs, &mut words, |calc| {
                    start::between(calc, data, &start, &mut work, &orders, &branches)
                })
            });
        let buff_orders = buff_orders.map_err(Refuse::text)?;
        if words.words.next().is_some() {
            return Err("words are left".into());
        }

        let mut chain = Chain {
            data,
            actors,
            symbols,
            slots: [NONE; Slot::ALL.len()],
            allies: [NONE; ALLIES.len()],
            precise_technique: NONE,
            start,
            orders,
            buffs,
            buff_orders,
            skill,
            reserved: [Field::find(NONE, b""); RESERVED],
            binding,
            base,
        };
        chain.slots = Slot::ALL.map(|slot| chain.symbol(Slot::TEXTS[slot.at()].as_bytes()));
        chain.allies = ALLIES.map(|text| chain.symbol(text));
        chain.precise_technique = chain.symbol(b"Precise Technique");
        chain.reserved = reservation_names().map(|text| chain.output(text.as_bytes()));
        Ok(chain)
    }

    /// The symbol of a text, a new one if no modifier of the pack has it
    pub(crate) fn symbol(&mut self, text: &[u8]) -> Sym {
        if let Some(&sym) = self.symbols.get(text) {
            return sym;
        }
        let sym = self.base.counts.strings;
        self.base.arena.strings.push(Text {
            bytes: text.into(),
            number: None,
        });
        self.base.counts.strings += 1;
        self.symbols.insert(text.into(), sym);
        sym
    }
    pub(crate) fn output(&mut self, text: &[u8]) -> Field {
        Field::find(self.symbol(text), text)
    }
    /// The name of a packed row
    pub(crate) fn row_name(&self, row: u32) -> Option<Sym> {
        Some(self.base.arena.rows.get(row as usize)?.name)
    }
    /// The modifiers of the player in the base with each of these names
    pub(crate) fn buckets(&self, names: &[Sym]) -> Vec<Vec<u32>> {
        let view = View {
            base: &self.base,
            over: &Overlay::new(&self.base),
        };
        let rows = |&name: &Sym| view.rows(self.actors.mod_db, name).to_vec();
        names.iter().map(rows).collect()
    }

    /// After the last `symbol`
    pub(crate) fn lane(&self, build: &Build) -> Result<Lane, String> {
        let mut over = Overlay::new(&self.base);
        let skills = &self.actors.skills;
        let last = skills.len().checked_sub(1);
        // The weapon cfgs of the main skill follow.
        if last.is_some_and(|last| over.cfgs.packed(last).is_none())
            || build.skills.len() != skills.len()
        {
            return Err("not one cfg per skill".into());
        }
        let exposure = skills.iter().zip(&build.skills).enumerate();
        let exposure = exposure.map(|(at, (&store, skill))| {
            // A source without a symbol has no modifier either.
            let sources = skill.effect_sources.iter();
            Some(exposure::Skill {
                mods: Db(store),
                cfg: over.cfgs.packed(at)?,
                sources: sources
                    .filter_map(|text| self.symbols.get(&**text).copied())
                    .collect(),
            })
        });
        let exposure = exposure.collect::<Option<_>>().ok_or("no cfg")?;
        let offence = self.skill.as_ref().map(|skill| {
            let symbol = |text: &[u8]| self.symbols.get(text).copied();
            let (attach, own) = (&skill.attach, &skill.data);
            let at = (&self.base, &mut over);
            place(at, &self.binding, self.data, symbol, attach, own)
        });
        let offence = offence.transpose()?;
        let skill_source = over.cfgs.add(Cfg {
            source: Value::Str(self.binding.source(source::SKILL)),
            ..Cfg::default()
        });
        let dot_cfg = over.cfgs.add(Cfg {
            flags: Some(self.data.dot),
            keywords: Some(0),
            ..Cfg::default()
        });
        let slot_cfgs: [CfgId; Slot::ALL.len()] = self.slots.map(|slot| {
            over.cfgs.add(Cfg {
                slot_name: Value::Str(slot),
                ..Cfg::default()
            })
        });
        let empty_cfg = over.cfgs.add(Cfg::default());
        let cfgs = ehp::Cfgs::add(&mut over.cfgs, self.data);
        over.cfgs.keep();
        Ok(Lane {
            over,
            start: start::Work::default(),
            buffs: buffs::Work::default(),
            reserved: Reserved::default(),
            branches: Branches::default(),
            reads: Reads::new(&self.base),
            actor: defence::Actor {
                mod_db: Db(self.actors.mod_db),
                enemy_db: Db(self.actors.enemy_db),
                output: FrameId(self.actors.player),
                id: self.actors.player,
                skill_mod_lists: skills.iter().map(|&id| Db(id)).collect(),
                dot_cfg,
                slot_cfgs,
                empty_cfg,
            },
            cfgs,
            exposure,
            skill_source,
            offence,
            state: State::default(),
            offence_branches: offence::Branches::default(),
        })
    }

    /// Back to the base
    pub(crate) fn reset(&self, lane: &mut Lane, build: &Build) {
        lane.over.reset(&self.base);
        lane.reserved.reset(build);
    }
    /// The modifiers of the player with a name, each with another value if one is given
    pub(crate) fn set_rows(&self, lane: &mut Lane, name: Sym, rows: &[(u32, Option<f64>)]) -> Step {
        let store = self.actors.mod_db;
        Ok(lane.over.set_rows(&self.base, store, name, rows)?)
    }

    /// calcs.perform
    pub(crate) fn run(&self, lane: &mut Lane, build: &Build, parts: Parts) -> Step {
        self.run_to(lane, build, parts, END)
    }
    /// Up to one of the states that shadow.rs compares
    fn run_to(&self, lane: &mut Lane, build: &Build, parts: Parts, last: usize) -> Step {
        if last < PERFORM {
            return Ok(());
        }
        self.perform(lane)?;
        if parts.estimations && self.takes_from_allies(lane) {
            return Err(Refuse::Unsupported("damage is taken from allies"));
        }
        if last < DEFENCE {
            return Ok(());
        }
        self.defence(lane, build)?;
        if parts.offence {
            self.reserve(lane, build);
        }
        if last < EXPOSURE || !(parts.estimations || parts.offence) {
            return Ok(());
        }
        let place = exposure::Place {
            mod_db: Db(self.actors.mod_db),
            enemy_db: Db(self.actors.enemy_db),
            skills: &lane.exposure,
            skill_source: lane.skill_source,
        };
        exposure(&mut self.calc(&mut lane.over), place)?;
        if last >= ESTIMATIONS && parts.estimations {
            self.estimations(lane, build)?;
        }
        if last <= ESTIMATIONS || !parts.offence {
            return Ok(());
        }
        triggers(&build.env)?;
        self.offence(lane, last - ESTIMATIONS)
    }

    /// calcs.perform up to calcs.defence
    fn perform(&self, lane: &mut Lane) -> Step {
        let (data, env, orders) = (self.data, &self.start, &self.orders);
        let (work, branches) = (&mut lane.start, &lane.branches);
        let calc = &mut self.calc(&mut lane.over);
        start::perform(calc, data, env, work, orders)?;
        let own = &self.buff_orders;
        buffs::perform(calc, data, &self.buffs, &mut lane.buffs, own, |calc| {
            start::between(calc, data, env, work, orders, branches)
        })?;
        start::merge_keystones(calc, env, work)?;
        start::closing(calc, data, env, work, branches)
    }
    fn takes_from_allies(&self, lane: &Lane) -> bool {
        let view = View {
            base: &self.base,
            over: &lane.over,
        };
        let mut names = self.allies.iter();
        names.any(|&name| !view.rows(self.actors.mod_db, name).is_empty())
    }

    fn calc<'a>(&'a self, over: &'a mut Overlay) -> Calc<'a> {
        Calc {
            base: &self.base,
            over,
            binding: &self.binding,
            reads: None,
        }
    }

    fn party_members(&self) -> Option<FrameId> {
        let party = self.actors.party_members;
        (party != NONE).then_some(FrameId(party))
    }

    /// calcs.defence
    fn defence(&self, lane: &mut Lane, build: &Build) -> Step {
        let output = FrameId(self.actors.player);
        let (mod_db, enemy_db) = (Db(self.actors.mod_db), Db(self.actors.enemy_db));
        let mut slice = Defence {
            calc: Calc {
                base: &self.base,
                over: &mut lane.over,
                binding: &self.binding,
                reads: Some(&lane.reads),
            },
            data: self.data,
            build,
            actor: &lane.actor,
            reserved: &mut lane.reserved,
            branches: &lane.branches,
        };
        slice.until_block()?;
        let spell_suppression_chance = slice.primary_defences()?;
        let mut slice = Recovery {
            calc: self.calc(&mut lane.over),
            data: self.data,
            actor: defence_recovery::Actor {
                mod_db,
                enemy_db,
                output,
                party_members: self.party_members(),
            },
        };
        slice.recovery_and_avoidance(spell_suppression_chance)
    }

    /// calcs.buildDefenceEstimations
    fn estimations(&self, lane: &mut Lane, build: &Build) -> Step {
        let actor = ehp::Actor {
            mod_db: Db(self.actors.mod_db),
            enemy_db: Db(self.actors.enemy_db),
            env_db: Db(self.actors.env_db),
            output: FrameId(self.actors.player),
            parent: None,
            party_members: self.party_members(),
            is_minion: false,
            companions: None,
        };
        let calc = self.calc(&mut lane.over);
        let mut slice = Estimations::new(calc, self.data, &build.env, actor, &lane.cfgs);
        slice.damage()?;
        slice.pools_and_hits()?;
        slice.recovery_and_maximum_hits()
    }

    /// What calcs.defence writes to the skillData of each skill
    fn reserve(&self, lane: &mut Lane, build: &Build) {
        let skills = lane.reserved.skills.iter().zip(&build.skills);
        for ((now, before), data) in skills.zip(self.start.skill_data()) {
            let values = reservation(now)
                .into_iter()
                .zip(reservation(&SkillData::new(before)));
            for (&field, (now, before)) in self.reserved.iter().zip(values) {
                if now.map(f64::to_bits) != before.map(f64::to_bits) {
                    let value = now.map_or(Value::Nil, Value::Num);
                    lane.over.frames.set(data.0, field, value);
                }
            }
        }
    }

    /// calcs.offence for the main skill, its first `sections` sections
    fn offence(&self, lane: &mut Lane, sections: usize) -> Step {
        let (Some(skill), Some(place)) = (&self.skill, &lane.offence) else {
            return Err(Refuse::Unsupported("the main skill is not packed"));
        };
        lane.state = State {
            weapon_range: skill.data.weapon_range,
            precise_technique: lane.start.keystones.contains(&self.precise_technique),
            decay_inflicted: lane.start.main_decay.map(|[inflicted, _]| inflicted),
            ..State::default()
        };
        let mut offence = Offence {
            calc: self.calc(&mut lane.over),
            data: self.data,
            skill: &skill.data,
            place,
            state: &mut lane.state,
            branches: &lane.offence_branches,
        };
        for section in &SECTIONS[..sections] {
            section(&mut offence)?;
            if offence.state.done {
                break;
            }
        }
        Ok(())
    }

    /// `output[stat] or 0`
    pub(crate) fn stat(&self, lane: &Lane, field: Field) -> Step<f64> {
        let frame = lane.over.frames.get(self.actors.player);
        let frame = frame.ok_or(Refuse::Unsupported("the player has no output"))?;
        frame.get(field).or(Value::ZERO).num()
    }
}

const RESERVED: usize = 14;

/// The values of a skill's skillData that the reservation writes
fn reservation(data: &SkillData) -> [Option<f64>; RESERVED] {
    let [a, b, c] = data.flat_forced;
    let [d, e, f] = data.percent_forced;
    let [g, h, i] = data.reserved_base;
    let [j, k, l] = data.reserved_percent;
    let (flat, percent) = (
        data.spirit_reservation_flat,
        data.spirit_reservation_percent,
    );
    [a, b, c, d, e, f, g, h, i, j, k, l, flat, percent]
}
/// Their names
fn reservation_names() -> [String; RESERVED] {
    let kinds = [
        "ReservationFlatForced",
        "ReservationPercentForced",
        "ReservedBase",
        "ReservedPercent",
    ];
    std::array::from_fn(|at| match at {
        12 => "spiritReservationFlat".into(),
        13 => "spiritReservationPercent".into(),
        _ => format!("{}{}", Resource::TEXTS[POOLS[at % 3].at()], kinds[at / 3]),
    })
}
