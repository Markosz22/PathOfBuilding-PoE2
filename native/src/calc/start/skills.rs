//! The loop over the active skills, CalcPerform 1514-1683 at the pin.
use super::*;

/// Skills that Lua knows by name
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Special {
    No,
    /// Vaal Lightning Trap and Shock Ground
    ShockedGround,
    Skitterbots,
    InfernalCry,
    /// The Saviour's Reflection
    Reflection,
}

pub(super) struct Minion {
    /// minionData.limit, a modifier and a key of the output
    pub(super) limit: Option<(Name, Field)>,
    /// skillData.loyaltyRedirect
    pub(super) loyalty: bool,
}

/// An entry of env.player.activeSkillList. The flags are those of the stat set
/// that env.mode selects.
pub(super) struct Skill {
    pub(super) mods: Db,
    /// baseSkillModList
    pub(super) base: Db,
    pub(super) cfg: CfgId,
    pub(super) data: FrameId,
    /// grantedEffect.name and id
    pub(super) name: Sym,
    pub(super) id: Sym,
    pub(super) special: Special,
    pub(super) minion: Option<Minion>,
    pub(super) is_minion: bool,
    pub(super) brand: bool,
    pub(super) totem: bool,
    pub(super) hex: bool,
    pub(super) warcry: bool,
    /// SkillType
    pub(super) casts_as_totem: bool,
    pub(super) chilling_area: bool,
    pub(super) non_hit_chill: bool,
    pub(super) minion_type: bool,
    pub(super) persistent: bool,
    pub(super) undead: bool,
    pub(super) ammo: bool,
    pub(super) grenade: bool,
    pub(super) companion: bool,
}

/// The skills with the numbers of different minions, undead minions, ammo
/// types and grenades up to each of them
pub(super) struct Skills {
    pub(super) list: Vec<Skill>,
    counts: Vec<[f64; 4]>,
    main: usize,
}

impl Skills {
    pub(super) fn bind(list: Vec<Skill>, main: usize) -> Skills {
        let mut seen: [Vec<Sym>; 4] = Default::default();
        let count = |skill: &Skill| {
            let minion = skill.minion_type && skill.persistent;
            let kinds = [minion, minion && skill.undead, skill.ammo, skill.grenade];
            for (seen, _) in seen.iter_mut().zip(kinds).filter(|(_, kind)| *kind) {
                if !seen.contains(&skill.id) {
                    seen.push(skill.id);
                }
            }
            seen.each_ref().map(|seen| seen.len() as f64)
        };
        Skills {
            counts: list.iter().map(count).collect(),
            list,
            main,
        }
    }
    /// env.player.mainSkill
    pub(super) fn main(&self) -> &Skill {
        &self.list[self.main]
    }
    pub(super) fn main_at(&self) -> usize {
        self.main
    }
}

fn brand(calc: &mut Calc, env: &Inputs, skill: &Skill) -> Step {
    let (db, enemy) = (env.global, env.enemy);
    let limit = calc.sum(
        skill.mods,
        BASE,
        Some(skill.cfg),
        &[n::BRANDS_ATTACHED_LIMIT],
    )?;
    let names = [n::MULTIPLIER_CONFIG_BRANDS_ATTACHED_TO_ENEMY];
    let attached = calc.sum(db, BASE, None, &names)?;
    let active = calc.sum(db, BASE, None, &[n::MULTIPLIER_CONFIG_ACTIVE_BRANDS])?;
    let actual = min(limit, attached);
    let most = calc.sum(db, BASE, None, &[n::ACTIVE_BRAND_LIMIT])?;
    calc.set_multiplier(db, m::ACTIVE_BRAND, min(active, most))?;
    let before = or_zero(calc.multiplier(db, m::BRANDS_ATTACHED_TO_ENEMY)?)?;
    calc.set_multiplier(db, m::BRANDS_ATTACHED_TO_ENEMY, max(actual, before))?;
    let before = or_zero(calc.multiplier(enemy, m::BRANDS_ATTACHED)?)?;
    calc.set_multiplier(enemy, m::BRANDS_ATTACHED, max(actual, before))
}

fn totem(calc: &mut Calc, env: &Inputs) -> Step {
    let main = env.skills.main();
    let (mods, cfg) = (main.mods, Some(main.cfg));
    let names = [n::ACTIVE_TOTEM_LIMIT, n::ACTIVE_BALLISTA_LIMIT];
    let fixed = calc.override_(mods, cfg, &names)?;
    let limit = if fixed.truthy() {
        fixed.num()?
    } else {
        let base = calc.sum(mods, BASE, cfg, &names)?;
        base * mod_(calc, mods, cfg, &[n::ACTIVE_TOTEM_LIMIT])?
    };
    let before = or_zero(calc.out(env.output, f::ACTIVE_TOTEM_LIMIT)?)?;
    let limit = max(limit, before);
    calc.set_out(env.output, f::ACTIVE_TOTEM_LIMIT, limit)?;
    let fixed = calc.override_(env.global, None, &[n::TOTEMS_SUMMONED])?;
    let summoned = fixed.or(limit.into());
    calc.set_out(env.output, f::TOTEMS_SUMMONED, summoned)?;
    let before = or_zero(calc.multiplier(env.enemy, m::TOTEMS_SUMMONED)?)?;
    let most = max(summoned.num()?, before);
    calc.set_multiplier(env.enemy, m::TOTEMS_SUMMONED, most)
}

fn hex(calc: &mut Calc, env: &Inputs, skill: &Skill) -> Step {
    let db = env.global;
    let doom = calc.sum(db, BASE, None, &[n::MULTIPLIER_HEX_DOOM_STACK])?;
    let most = calc.sum(skill.mods, BASE, None, &[n::MAX_DOOM])?;
    let effect = calc.more(skill.mods, None, &[n::DOOM_EFFECT])?;
    let limit = max(most, or_zero(calc.out(env.output, f::HEX_DOOM_LIMIT)?)?);
    calc.set_out(env.output, f::HEX_DOOM_LIMIT, limit)?;
    let from = From::Text(source::DOOM);
    let value = min(doom, most) * effect;
    calc.new_mod(skill.mods, Mod::new(n::CURSE_EFFECT, INC, value, from))?;
    let before = or_zero(calc.multiplier(db, m::HEX_DOOM)?)?;
    calc.set_multiplier(db, m::HEX_DOOM, min(max(doom, before), limit))
}

/// CP 1586-1632. calcs.createMinionSkills asks for ExtraMinionSkill.
fn minion(
    calc: &mut Calc,
    env: &Inputs,
    skill: &Skill,
    own: &Minion,
    seen: &mut Vec<Name>,
) -> Step {
    let (db, mods, cfg) = (env.global, skill.mods, Some(skill.cfg));
    if own.loyalty || !calc.list(mods, cfg, &[n::EXTRA_MINION_SKILL])?.is_empty() {
        return Err(Refuse::Unsupported("skill with a special minion"));
    }
    let Some((name, field)) = own.limit else {
        return Ok(());
    };
    let limit = calc.sum(mods, BASE, None, &[name])?;
    let limit = max(limit, or_zero(calc.out(env.output, field)?)?);
    calc.set_out(env.output, field, limit)?;
    let fixed = calc.override_(db, None, &[name])?;
    let own = if fixed.truthy() {
        fixed.num()?
    } else {
        val(calc, mods, name, None)? * calc.more(mods, cfg, &[n::ACTIVE_MINION_LIMIT])?
    };
    let limit = max(own.floor(), limit);
    calc.set_out(env.output, field, limit)?;
    if !seen.contains(&name) {
        for row in env.tagged.summoned {
            let mut row = calc.row(row).clone();
            row.value = limit.into();
            add_row(calc, env.player, row)?;
        }
        seen.push(name);
    }
    if flag(calc, db, None, n::UMBRAL_WELL)? {
        return Err(Refuse::Unsupported("Umbral Well"));
    }
    Ok(())
}

/// Adds the override of a skill that always shocks or chills
fn always(calc: &mut Calc, env: &Inputs, skill: &Skill, name: Name, on: Name, effect: f64) -> Step {
    let from = From::Built(skill.name);
    calc.new_mod(env.global, Mod::new(name, BASE, effect, from))?;
    calc.new_mod(env.enemy, Mod::new(on, FLAG, true, from))?;
    Ok(())
}

pub(super) fn skills(calc: &mut Calc, data: &Static, env: &Inputs, work: &mut Work) -> Step {
    use super::super::names::{Ailment, Inflicted};
    let db = env.global;
    let shock = n::ENEMY_AILMENT_MAGNITUDE[Ailment::Shock];
    let chill = n::ENEMY_AILMENT_MAGNITUDE[Ailment::Chill];
    let cannot_chill = n::CANNOT_INFLICT[Inflicted::Chill];
    let (mut counted, mut limits) = (None, Vec::new());
    for (at, skill) in env.skills.list.iter().enumerate() {
        let mods = skill.mods;
        if skill.brand {
            brand(calc, env, skill)?;
        }
        if skill.totem {
            totem(calc, env)?;
        }
        // A sum is never nil, so MaxDoom does not decide.
        if skill.hex && !skill.casts_as_totem {
            hex(calc, env, skill)?;
        }
        if skill.special == Special::ShockedGround {
            let effect = calc.sum(mods, BASE, None, &[n::SHOCKED_GROUND_EFFECT])?
                * (1.0 + calc.sum(mods, INC, None, &[shock])? / 100.0);
            let mut row = calc.row(env.tagged.shocked_ground).clone();
            row.value = effect.into();
            add_row(calc, db, row)?;
        }
        let bonechill = calc.out(skill.data, f::SKILL_SUPPORT_BONECHILL)?.truthy();
        if bonechill
            && (skill.chilling_area
                || skill.non_hit_chill
                || !flag(calc, mods, None, cannot_chill)?)
        {
            calc.set_out(env.output, f::HAS_BONECHILL, true)?;
        }
        let own = Some(env.skill_source);
        if skill.special == Special::Skitterbots {
            if !flag(calc, mods, None, n::SKITTERBOTS_CANNOT_SHOCK)? {
                let inc = calc.sum(mods, INC, own, &[shock])?;
                let effect = data.default * (1.0 + inc / 100.0);
                let (name, on) = (n::LASTING_OVERRIDE[Lasting::Shock], n::CONDITION_SHOCKED);
                always(calc, env, skill, name, on, effect)?;
            }
            if !flag(calc, mods, None, n::SKITTERBOTS_CANNOT_CHILL)? {
                let inc = calc.sum(mods, INC, own, &[chill])?;
                let effect = data.chill_default * (1.0 + inc / 100.0);
                let (name, on) = (n::LASTING_OVERRIDE[Lasting::Chill], n::CONDITION_CHILLED);
                always(calc, env, skill, name, on, effect)?;
                work.guaranteed_bonechill |= bonechill;
            }
        } else if skill.chilling_area
            || skill.non_hit_chill && !flag(calc, mods, None, cannot_chill)?
        {
            let effect = data.chill_default * mod_(calc, mods, Some(skill.cfg), &[chill])?;
            let (name, on) = (n::LASTING_OVERRIDE[Lasting::Chill], n::CONDITION_CHILLED);
            always(calc, env, skill, name, on, effect)?;
            work.guaranteed_bonechill |= bonechill;
        }
        if let Some(own) = &skill.minion {
            minion(calc, env, skill, own, &mut limits)?;
        }
        // Lua writes all four for every skill. Between two skills nothing else
        // writes them, so equal numbers need no second write.
        let counts = &env.skills.counts[at];
        if counted != Some(counts) {
            let all = [
                m::PERSISTENT_MINION_TYPES,
                m::PERSISTENT_UNDEAD_MINION_TYPES,
                m::AMMO_TYPES,
                m::GRENADE_TYPES,
            ];
            for (multiplier, &count) in all.into_iter().zip(counts) {
                calc.set_multiplier(db, multiplier, count)?;
            }
            counted = Some(counts);
        }
        if skill.companion {
            let from = From::Built(skill.name);
            calc.new_mod(db, Mod::new(n::CONDITION_HAVE_COMPANION, FLAG, true, from))?;
        }
        if env.buffs
            && skill.warcry
            && skill.special == Special::InfernalCry
            && !flag(calc, db, None, n::INFERNAL_ACTIVE)?
        {
            let cfg = Some(env.skills.main().cfg);
            let names = [n::INFERNAL_EXTRA_FIRE_DAMAGE_MULTIPLIER];
            let value = calc.sum(mods, BASE, cfg, &names)?;
            let new = Mod::new(n::INFERNAL_EXTRA_FIRE_DAMAGE, BASE, value, From::Nothing);
            calc.new_mod(env.player, new)?;
            let new = Mod::new(n::INFERNAL_ACTIVE, FLAG, true, From::Nothing);
            calc.new_mod(db, new)?;
        }
        let on_death = calc.out(skill.data, f::SKILL_TRIGGERED_ON_DEATH)?;
        if on_death.truthy() && !skill.is_minion {
            calc.set_out(skill.data, f::SKILL_TRIGGERED, true)?;
            calc.set_out(skill.data, f::SKILL_TRIGGER_TIME, 60.0 * 1000.0)?;
        }
        if skill.special == Special::Reflection
            || calc
                .out(skill.data, f::SKILL_TRIGGERED_BY_SAVIOUR)?
                .truthy()
        {
            work.saviour.push(at);
        }
    }
    let rarity = mod_(calc, db, None, &[n::LOOT_RARITY])?;
    calc.set_out(env.output, f::EFFECTIVE_LOOT_RARITY_MOD, rarity)?;
    // calcLib.val gets "Spirit" as its cfg and nil as the name, so it finds
    // nothing. doActorLifeManaSpirit writes the real value later.
    calc.set_out(env.output, f::RESOURCE[Resource::Spirit], 0.0)?;
    if limits.len() == 1 {
        calc.set_condition(db, c::ONLY_MINION, true)?;
    }
    Ok(())
}
