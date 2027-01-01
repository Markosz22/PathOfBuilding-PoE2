//! Finds what offence.rs works on in a pack. NativeSkill.lua hangs the tables of the skill on actors
//! that no modifier belongs to and lists the numbers of everything (`attach`), in the order of `place`.
use super::cfg::CfgId;
use super::data::{OffenceSkill, Static};
use super::names::{Field, Name};
use super::offence::{Cry, CryKind, Literals, Payload, Place};
use super::offence_ailment::DotCfgs;
use super::offence_dot::SkillDots;
use super::offence_head::Source;
use super::query::{Binding, Calc, Db, FrameId};
use crate::store::{Cfg, NONE, Overlay, Snapshot, Sym, Value};

struct Words<'a>(std::slice::Iter<'a, u32>);

impl Words<'_> {
    fn word(&mut self) -> Result<u32, String> {
        self.0.next().copied().ok_or("truncated message".into())
    }
    fn maybe(&mut self) -> Result<Option<u32>, String> {
        Ok(Some(self.word()?).filter(|&word| word != NONE))
    }
    /// The kind, then its number or symbol
    fn value(&mut self) -> Result<Value, String> {
        let [kind, low, high] = [self.word()?, self.word()?, self.word()?];
        Ok(match kind {
            0 => Value::Nil,
            1 => Value::False,
            2 => Value::True,
            3 => Value::Num(f64::from_bits(u64::from(high) << 32 | u64::from(low))),
            4 => Value::Str(low),
            _ => return Err("unknown value".into()),
        })
    }
}

/// Adds the cfgs that calcs.offence makes. The caller keeps them. `symbol` finds a text of the pack.
pub(crate) fn place(
    (base, over): (&Snapshot, &mut Overlay),
    binding: &Binding,
    data: &'static Static,
    symbol: impl Fn(&[u8]) -> Option<Sym>,
    attach: &[u32],
    skill: &OffenceSkill,
) -> Result<Place, String> {
    let mut r = Words(attach.iter());
    let store = |id: u32| {
        let known = (id as usize) < base.stores.len();
        known.then_some(Db(id)).ok_or("unknown store")
    };
    let frame = |id: u32| {
        let known = (id as usize) < base.actors.len();
        known.then_some(FrameId(id)).ok_or("unknown actor")
    };
    let mut stores = [Db(0); 5];
    for own in &mut stores {
        *own = store(r.word()?)?;
    }
    let ammo = r.maybe()?.map(store).transpose()?;
    let mut frames = [FrameId(0); 11];
    for own in &mut frames {
        *own = frame(r.word()?)?;
    }
    let [mod_db, enemy_db, item_db, env_db, mods] = stores;
    let [
        output,
        skill_data,
        flags,
        main,
        off,
        hands @ ..,
        unarmed,
        player,
    ] = frames;
    let [main_hand, off_hand, main_source, off_source] = hands;

    let name = |text: &[u8]| {
        let sym = symbol(text).ok_or("the pack lacks a name of the minion")?;
        Ok::<_, String>(Name::find(sym, text))
    };
    let minion_limit = skill.minion_limit.as_deref().map(name).transpose()?;
    let kind = skill.minion_type.as_deref();
    let permanent = kind.map(|kind| [kind, b"PermanentDuration"].concat());
    let minion_permanent = permanent.as_deref().map(name).transpose()?;

    let known = |over: &Overlay, at: u32| -> Result<CfgId, String> {
        over.cfgs.packed(at as usize).ok_or("unknown cfg".into())
    };
    let cfg = known(over, r.word()?)?;
    let cond = over.cfgs.table(cfg);
    let cond = cond.ok_or("the skill cfg has no skillCond")?;
    let mut weapon_cfgs = [None; 2];
    for weapon in &mut weapon_cfgs {
        let Some(at) = r.maybe()? else {
            continue;
        };
        let id = known(over, at)?;
        let mut own = Vec::new();
        for _ in 0..r.word()? {
            own.push((r.word()?, r.value()?));
        }
        over.cfgs.chain(id, &own, cond);
        *weapon = Some(id);
    }
    let mut cries = Vec::new();
    for _ in 0..r.word()? {
        let kind = match r.word()? {
            1 => CryKind::Ancestral,
            2 => CryKind::Infernal,
            3 => CryKind::Seismic,
            _ => CryKind::Other,
        };
        let (mods, data) = (store(r.word()?)?, frame(r.word()?)?);
        let cfg = known(over, r.word()?)?;
        let of = Source { mods, cfg, data };
        cries.push(Cry { kind, of });
    }
    let mut add = |flags: i64, keywords: i64| {
        over.cfgs.add(Cfg {
            flags: Some(flags).filter(|&flags| flags != 0),
            keywords: Some(keywords).filter(|&keywords| keywords != 0),
            ..Cfg::default()
        })
    };
    let claw = data.claw | data.hit;
    let literals = Literals {
        empty: add(0, 0),
        spell: add(data.spell, 0),
        thorns: add(data.thorns, 0),
        cast: add(data.cast, 0),
        bow: add(data.bow, 0),
        warcry: add(0, data.keyword_warcry),
        claw_damage: add(claw, data.keyword_hit),
        claw_speed: add(claw | data.attack, 0),
        claw_crit: add(claw, 0),
        config: add(0, 0),
    };
    let config = symbol(b"Config").ok_or("the pack lacks Config")?;
    over.cfgs.edit(literals.config).source = Value::Str(config);
    let weapons = weapon_cfgs;
    let dots = DotCfgs::new(base, &mut over.cfgs, binding, data, (cfg, cond), weapons);
    let mut calc = Calc {
        base,
        over,
        binding,
        reads: None,
    };
    let skill_dots = SkillDots::new(&mut calc, data, cfg, skill_data);
    let skill_dots = skill_dots.map_err(|why| format!("{why:?}"))?;

    let companion = r.maybe()?.map(|at| at as usize);
    let combat = r.word()?;
    let hand_tags = [r.word()?, r.word()?];
    let armour_break = r.word()?;
    let mut payloads = Vec::new();
    for _ in 0..r.word()? {
        payloads.push(match r.word()? {
            0 => Payload::Other,
            1 => {
                let sym = r.word()?;
                let text = base.arena.strings.get(sym as usize).ok_or("unknown text")?;
                Payload::Data {
                    key: Field::find(sym, &text.bytes),
                    value: r.value()?,
                    max: r.word()? != 0,
                }
            }
            2 => Payload::Mod(r.word()?),
            _ => return Err("unknown payload".into()),
        });
    }
    let mut seals = Vec::new();
    for _ in 0..r.word()? {
        seals.push((r.word()?, r.maybe()?));
    }
    if r.0.next().is_some() {
        return Err("the message has extra words".into());
    }
    Ok(Place {
        mod_db,
        enemy_db,
        item_db,
        env_db,
        mods,
        output,
        data: skill_data,
        flags,
        weapons: [main, off],
        hands: [main_hand, off_hand],
        sources: [main_source, off_source],
        unarmed,
        minion_limit,
        minion_permanent,
        cfg,
        weapon_cfgs,
        cond,
        literals,
        dots,
        skill_dots,
        ammo,
        companion,
        payloads,
        combat,
        armour_break,
        hand_tags,
        player,
        name: skill.name.as_deref().and_then(&symbol),
        cries,
        seals,
    })
}
