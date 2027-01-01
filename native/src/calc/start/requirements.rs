//! Attribute requirements, CalcPerform 2145-2249 at the pin. The breakdown
//! tables and the colour of `Req*String` are for display only. The String
//! outputs get the plain number here.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Of {
    Armour,
    /// An item whose base has a `weapon`
    Weapon,
    Gem,
    Supports,
    /// A source that Lua does not know, which requires nothing
    Other,
}

/// An entry of env.requirementsTable
pub(super) struct Need {
    pub(super) of: Of,
    /// By attribute. nil is as good as 0.
    pub(super) values: [f64; 3],
    /// `attr.."RequirementsOn"..sourceSlot` of an item
    pub(super) fields: [Field; 3],
    pub(super) main_hand: bool,
    /// A melee weapon type or a gem with the melee tag
    pub(super) melee: bool,
}

pub(super) fn requirements(calc: &mut Calc, env: &Inputs, work: &mut Work) -> Step {
    let db = env.global;
    let all = n::GLOBAL_ATTRIBUTE_REQUIREMENTS;
    let items = n::GLOBAL_ITEM_ATTRIBUTE_REQUIREMENTS;
    let item = mod_(calc, db, None, &[all, items])?;
    let gem = mod_(calc, db, None, &[all, n::GLOBAL_GEM_ATTRIBUTE_REQUIREMENTS])?;
    let names = [all, items, n::GLOBAL_WEAPON_ATTRIBUTE_REQUIREMENTS];
    let weapon = mod_(calc, db, None, &names)?;
    calc.set_out(env.output, f::GLOBAL_ITEM_ATTRIBUTE_REQUIREMENTS, item)?;
    calc.set_out(env.output, f::GLOBAL_GEM_ATTRIBUTE_REQUIREMENTS, gem)?;
    calc.set_out(env.output, f::GLOBAL_WEAPON_ATTRIBUTE_REQUIREMENTS, weapon)?;
    let name = n::GEM_ATTRIBUTE_REQUIREMENTS_SATISFIED_BY_HIGHEST_ATTRIBUTE;
    let by_highest = flag(calc, db, None, name)?;
    let mut highest = 0.0;
    if by_highest {
        for attr in Attribute::ALL {
            let value = or_zero(calc.out(env.output, f::ATTRIBUTE[attr])?)?;
            if value > highest {
                highest = value;
            }
        }
    }
    let ignore = flag(calc, db, None, n::IGNORE_ATTRIBUTE_REQUIREMENTS)?;
    let ignore_str = flag(calc, db, None, n::IGNORE_MAIN_HAND_STR_REQUIREMENT)?;
    let by_strength = flag(
        calc,
        db,
        None,
        n::STRENGTH_SATISFIES_MELEE_WEAPONS_AND_SKILLS,
    )?;
    let strength = calc.num(env.output, f::ATTRIBUTE[Attribute::Str])?;
    for (at, attr) in Attribute::ALL.into_iter().enumerate() {
        let (mut most, mut from) = (0.0, None);
        for (index, need) in env.needs.iter().enumerate() {
            let value = need.values[at];
            let needed = value > 0.0;
            if !needed {
                continue;
            }
            let ignored = ignore_str && attr == Attribute::Str && need.main_hand;
            let req = match need.of {
                Of::Weapon if ignored => 0.0,
                Of::Weapon => (value * weapon).floor(),
                Of::Armour => (value * item).floor(),
                Of::Gem => (value * gem).floor(),
                Of::Supports => value.floor(),
                Of::Other => 0.0,
            };
            if matches!(need.of, Of::Weapon | Of::Armour) {
                calc.set_out(env.output, need.fields[at], req)?;
            }
            let own = if by_highest && need.of == Of::Gem {
                highest
            } else {
                most
            };
            let enough = if by_strength && need.melee && attr != Attribute::Str {
                max(own, strength)
            } else {
                own
            };
            if req > enough {
                (most, from) = (req, Some(index));
            }
        }
        if ignore {
            most = 0.0;
        }
        calc.set_out(env.output, f::REQ_STRING[attr], 0.0)?;
        if most > or_zero(calc.out(env.output, f::REQ[attr])?)? {
            calc.set_out(env.output, f::REQ_STRING[attr], most)?;
            calc.set_out(env.output, f::REQ[attr], most)?;
            work.required[at] = from;
        }
    }
    Ok(())
}
