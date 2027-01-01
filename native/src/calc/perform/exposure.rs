//! Exposure, the part of calcs.perform between calcs.defence and
//! calcs.buildDefenceEstimations. It reads no outputs and only adds modifiers.
use crate::calc::Step;
use crate::calc::cfg::CfgId;
use crate::calc::names::{Damage, name, source};
use crate::calc::query::{Calc, Db, From, Mod};
use crate::calc::tools::{BASE, INC, max};
use crate::store::{FLAG, Sym};

/// What getSkillExposureEffect reads of a skill in env.player.activeSkillList
pub(crate) struct Skill {
    pub(crate) mods: Db,
    pub(crate) cfg: CfgId,
    /// grantedEffect.modSource of each entry of effectList
    pub(crate) sources: Box<[Sym]>,
}

#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) mod_db: Db,
    pub(crate) enemy_db: Db,
    pub(crate) skills: &'a [Skill],
    /// `{ source = "Skill" }`
    pub(crate) skill_source: CfgId,
}

/// Exposure that comes from a skill scales with that skill's own effect.
fn get_skill_exposure_effect(
    calc: &Calc,
    place: Place,
    source: Option<Sym>,
    element: Damage,
) -> Step<f64> {
    let mut effect = 0.0;
    let own = Some(place.skill_source);
    let names = [name::EXPOSURE_EFFECT[element]];
    let config = source == Some(calc.binding.source(source::CONFIG));
    for skill in place.skills {
        let (mods, cfg) = (skill.mods, Some(skill.cfg));
        let applies = if config {
            // Any skill that can apply this exposure
            calc.has_mod(mods, BASE, cfg, &[name::EXPOSURE_CHANCE[element]])?
                || calc.has_mod(mods, FLAG, cfg, &[name::INFLICT_EXPOSURE])?
        } else {
            source.is_some_and(|source| skill.sources.contains(&source))
        };
        if applies {
            effect = max(effect, calc.sum(mods, INC, own, &names)?);
        }
    }
    Ok(effect)
}

pub(crate) fn exposure(calc: &mut Calc, place: Place) -> Step {
    let (mod_db, enemy_db) = (place.mod_db, place.enemy_db);
    for element in [Damage::Fire, Damage::Cold, Damage::Lightning] {
        // Elemental Equilibrium keeps exposure off the elements that hit.
        if calc
            .flag(mod_db, None, &[name::ELEMENTAL_EQUILIBRIUM])?
            .truthy()
            && calc
                .flag(enemy_db, None, &[name::CONDITION_HIT_BY_DAMAGE[element]])?
                .truthy()
        {
            continue;
        }
        let mut magnitude = 0.0;
        let mut strongest = None;
        let extra = [name::EXTRA_EXPOSURE, name::EXTRA_EXPOSURE_OF[element]];
        let extra_exposure = calc.sum(mod_db, BASE, None, &extra)?;
        let global_effect = calc.sum(mod_db, INC, None, &[name::EXPOSURE_EFFECT[element]])?;
        let effect_on_self = calc.more(enemy_db, None, &[name::EXPOSURE_EFFECT_ON_SELF])?;
        for (value, row) in calc.tabulate(enemy_db, Some(BASE), None, &[name::EXPOSURE[element]])? {
            let source = calc.row(row).source.as_ref().map(|source| source.full);
            let skill_effect = get_skill_exposure_effect(calc, place, source, element)?;
            let value = ((value.num()? + extra_exposure)
                * ((global_effect + skill_effect) / 100.0 + 1.0)
                * effect_on_self)
                .floor();
            // The first of two equal ones gives the source.
            if value > magnitude {
                magnitude = value;
                strongest = Some(row);
            }
        }
        let Some(row) = strongest else {
            continue;
        };
        let exposure_min = calc.override_(mod_db, None, &[name::EXPOSURE_MIN])?;
        if exposure_min.truthy() {
            magnitude = max(magnitude, exposure_min.num()?);
        }
        let empty = From::Text(source::EMPTY);
        let has = name::CONDITION_HAS_EXPOSURE_OF[element];
        calc.new_mod(enemy_db, Mod::new(has, FLAG, true, empty))?;
        let has = name::CONDITION_HAS_EXPOSURE;
        calc.new_mod(enemy_db, Mod::new(has, FLAG, true, empty))?;
        let resist = name::RESIST[element];
        calc.new_mod(enemy_db, Mod::new(resist, BASE, -magnitude, From::Row(row)))?;
        let applied = name::CONDITION_APPLIED_EXPOSURE_RECENTLY;
        calc.new_mod(mod_db, Mod::new(applied, FLAG, true, empty))?;
    }
    Ok(())
}
