//! CalcPerform 361-737 at the pin for the player: weapon base stats, exposure
//! sources, calcBuffRadius, calculateAttributes and doActorAttribsConditions.
use super::*;

/// An item in a weapon slot, by actor.weaponData1 or weaponData2 and
/// data.weaponTypeInfo of its type
pub(super) struct Held {
    /// `type == "None"`. Without an info only this is read.
    pub(super) none: bool,
    pub(super) flag: Weapon,
    pub(super) melee: bool,
    pub(super) one_hand: bool,
    /// The symbol of `info.label or type`
    pub(super) label: Sym,
    pub(super) claw: bool,
    pub(super) dagger: bool,
    pub(super) all_one_hand: bool,
    /// `name:match("Varunastra")`
    pub(super) varunastra: bool,
    /// weaponData.AddedUsingAxe and so on, in the order of [`ALL_ONE_HAND`]
    pub(super) added: [Value; 6],
}

/// What addWeaponBaseStats copies for a slot with a martial weapon
pub(super) struct Stats {
    pub(super) min: [Value; 5],
    pub(super) max: [Value; 5],
    pub(super) accuracy: f64,
}

/// What the off hand slot holds
#[derive(Clone, Copy, PartialEq)]
pub(super) enum OffHand {
    Empty,
    Shield,
    Focus,
    Other,
}

/// The main skill: skillFlags of its selected stat set and its skillTypes
pub(super) struct Main {
    pub(super) trap: bool,
    pub(super) mine: bool,
    pub(super) totem: bool,
    pub(super) attack: bool,
    pub(super) spell: bool,
    pub(super) minion: bool,
    pub(super) duration: bool,
    pub(super) hit: bool,
    pub(super) fake_hit: bool,
    pub(super) movement: bool,
    pub(super) vaal: bool,
    pub(super) glory: bool,
    pub(super) channel: bool,
    pub(super) bear: bool,
    pub(super) wolf: bool,
    pub(super) wyvern: bool,
}

pub(super) struct Actor {
    pub(super) off_hand: OffHand,
    /// Whether the slots of [`ARMOUR`] hold an item
    pub(super) armour: [bool; 4],
    pub(super) hands: [Option<Held>; 2],
    pub(super) stats: [Option<Stats>; 2],
    pub(super) main: Main,
    /// The skills whose own stores can have a source of exposure
    pub(super) exposing: Vec<usize>,
}

const ARMOUR: [Slot; 4] = [Slot::Helmet, Slot::BodyArmour, Slot::Gloves, Slot::Boots];
pub(super) const ALL_ONE_HAND: [Weapon; 6] = [
    Weapon::Axe,
    Weapon::Sword,
    Weapon::Dagger,
    Weapon::Mace,
    Weapon::Claw,
    Weapon::Spear,
];
/// The elements of hasExposureSource
const EXPOSED: [Damage; 3] = [Damage::Fire, Damage::Cold, Damage::Lightning];

/// The skills with a modifier that hasActiveSkillExposureSource looks for in a
/// store below that of the actor, which is asked first
pub(super) fn exposing(calc: &Calc, env_player: Db, skills: &[skills::Skill]) -> Vec<usize> {
    let names = EXPOSED.map(|element| calc.binding.name(n::EXPOSURE_CHANCE[element]));
    let inflict = calc.binding.name(n::INFLICT_EXPOSURE);
    let own = |db: Db| {
        let mut at = Some(db.0);
        while let Some(id) = at.filter(|&id| id != env_player.0) {
            let mut all = names.iter().chain([&inflict]);
            if all.any(|&name| !calc.view().rows(id, name).is_empty()) {
                return true;
            }
            at = calc.base.stores[id as usize].parent;
        }
        false
    };
    let all = skills.iter().enumerate();
    all.filter(|(_, skill)| own(skill.mods) || own(skill.base))
        .map(|(at, _)| at)
        .collect()
}

fn has(calc: &Calc, db: Db, kind: Sym, cfg: Option<CfgId>, name: Name) -> Step<bool> {
    Ok(!lacks(calc, db, kind, name) && calc.has_mod(db, kind, cfg, &[name])?)
}

/// hasExposureSource
fn exposure_source(calc: &Calc, env: &Inputs, element: Damage) -> Step<bool> {
    let (db, name) = (env.player, n::EXPOSURE_CHANCE[element]);
    if calc.sum(db, BASE, None, &[name])? > 0.0 || has(calc, db, FLAG, None, n::INFLICT_EXPOSURE)? {
        return Ok(true);
    }
    let source = |skill: &skills::Skill| -> Step<bool> {
        let cfg = Some(skill.cfg);
        Ok(has(calc, skill.mods, BASE, cfg, name)?
            || has(calc, skill.mods, FLAG, cfg, n::INFLICT_EXPOSURE)?
            || has(calc, skill.base, BASE, None, name)?
            || has(calc, skill.base, FLAG, None, n::INFLICT_EXPOSURE)?)
    };
    let shared = lacks(calc, db, BASE, name) && lacks(calc, db, FLAG, n::INFLICT_EXPOSURE);
    if shared {
        for &at in &env.actor.exposing {
            if source(&env.skills.list[at])? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    for skill in &env.skills.list {
        if source(skill)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// addWeaponBaseStats
fn base_stats(calc: &mut Calc, env: &Inputs) -> Step {
    for (hand, stats) in Hand::ALL.into_iter().zip(&env.actor.stats) {
        let Some(stats) = stats else {
            continue;
        };
        for damage in Damage::ALL {
            let at = damage as usize;
            for (value, field) in [
                (stats.min[at], f::MIN_ON_WEAPON[damage][hand]),
                (stats.max[at], f::MAX_ON_WEAPON[damage][hand]),
            ] {
                if value.truthy() {
                    calc.set_out(env.output, field, value)?;
                }
            }
        }
        calc.set_out(env.output, f::ACCURACY_ON_WEAPON[hand], stats.accuracy)?;
    }
    Ok(())
}

/// The conditions of a weapon that is not "None"
fn hold(calc: &mut Calc, db: Db, held: &Held) -> Step {
    calc.set_condition(db, c::USING_WEAPON[held.flag], true)?;
    if held.all_one_hand {
        for (weapon, &known) in ALL_ONE_HAND.into_iter().zip(&held.added) {
            let condition = c::USING_WEAPON[weapon];
            let named = weapon == Weapon::Sword && held.varunastra;
            let added = named || !calc.condition(db, condition)?.truthy();
            // Lua writes this to the item, where negated conditions read it.
            // The snapshot has what the calculation before this one wrote.
            if matches!(known, Value::Nil) || known.truthy() != added {
                return Err(Refuse::Unsupported("AddedUsing of the weapon changes"));
            }
            calc.set_condition(db, condition, true)?;
        }
        calc.set_condition(db, c::WIELDING_DIFFERENT_WEAPON_TYPES, true)?;
    }
    if held.melee {
        calc.set_condition(db, c::USING_MELEE_WEAPON, true)?;
    }
    let hands = if held.one_hand {
        c::USING_ONE_HANDED_WEAPON
    } else {
        c::USING_TWO_HANDED_WEAPON
    };
    calc.set_condition(db, hands, true)
}

fn equipment(calc: &mut Calc, env: &Inputs) -> Step {
    let (db, actor) = (env.player, &env.actor);
    match actor.off_hand {
        OffHand::Shield => calc.set_condition(db, c::USING_SHIELD, true)?,
        OffHand::Focus => calc.set_condition(db, c::USING_FOCUS, true)?,
        OffHand::Empty => calc.set_condition(db, c::OFF_HAND_IS_EMPTY, true)?,
        OffHand::Other => {}
    }
    let [first, second] = &actor.hands;
    let first = first.as_ref();
    let first = first.ok_or(Refuse::Raises("weaponData1 without a type"))?;
    if first.none {
        calc.set_condition(db, c::UNARMED, true)?;
        let [_, _, gloves, _] = actor.armour;
        if actor.off_hand == OffHand::Empty && !gloves {
            calc.set_condition(db, c::UNENCUMBERED, true)?;
        }
    } else {
        hold(calc, db, first)?;
        if actor.stats.iter().any(Option::is_some) {
            calc.set_condition(db, c::USING_MARTIAL_WEAPON, true)?;
        }
        base_stats(calc, env)?;
    }
    for (slot, worn) in ARMOUR.into_iter().zip(actor.armour) {
        if worn {
            calc.set_condition(db, c::USING_SLOT[slot], true)?;
        }
    }
    let Some(second) = second else {
        return Ok(());
    };
    if !second.none {
        hold(calc, db, second)?;
    }
    calc.set_condition(db, c::DUAL_WIELDING, true)?;
    if (first.claw || first.all_one_hand) && (second.claw || second.all_one_hand) {
        calc.set_condition(db, c::DUAL_WIELDING_CLAWS, true)?;
    }
    if (first.dagger || first.all_one_hand) && (second.dagger || second.all_one_hand) {
        calc.set_condition(db, c::DUAL_WIELDING_DAGGERS, true)?;
    }
    if first.label != second.label && first.one_hand && second.one_hand {
        calc.set_condition(db, c::WIELDING_DIFFERENT_WEAPON_TYPES, true)?;
    }
    Ok(())
}

fn main_skill(calc: &mut Calc, env: &Inputs) -> Step {
    let (db, main) = (env.player, &env.actor.main);
    let data = env.skills.main().data;
    let own = !main.trap && !main.mine && !main.totem;
    if own && !calc.out(data, f::SKILL_TRIGGERED)?.truthy() {
        for (is, condition) in [
            (main.attack, c::ATTACKED_RECENTLY),
            (!main.attack && main.spell, c::CAST_SPELL_RECENTLY),
            (main.movement, c::USED_MOVEMENT_SKILL_RECENTLY),
            (main.minion && main.duration, c::USED_MINION_SKILL_RECENTLY),
            (main.vaal, c::USED_VAAL_SKILL_RECENTLY),
            (main.glory, c::USED_GLORY_SKILL_IN_PAST_20_SEC),
            (main.channel, c::CHANNELLING),
        ] {
            if is {
                calc.set_condition(db, condition, true)?;
            }
        }
    }
    if main.bear {
        calc.set_condition(db, c::SHAPESHIFTED, true)?;
        calc.set_condition(db, c::BEAR_FORM, true)?;
        for damage in [Damage::Fire, Damage::Cold, Damage::Lightning] {
            let name = n::ARMOUR_APPLIES_TO_DAMAGE_TAKEN[damage];
            let from = From::Text(source::BEAR_FORM);
            calc.new_mod(db, Mod::new(name, BASE, 30.0, from))?;
        }
        let row = calc.row(env.tagged.bear_armour).clone();
        add_row(calc, db, row)?;
    }
    if main.wolf {
        calc.set_condition(db, c::SHAPESHIFTED, true)?;
        calc.set_condition(db, c::WOLF_FORM, true)?;
        let from = From::Text(source::WOLF_FORM);
        calc.new_mod(db, Mod::new(n::MOVEMENT_SPEED, INC, 30.0, from))?;
    }
    if main.wyvern {
        calc.set_condition(db, c::SHAPESHIFTED, true)?;
        calc.set_condition(db, c::WYVERN_FORM, true)?;
        for name in [
            n::ENERGY_SHIELD_RECHARGE_FASTER,
            n::STUN_THRESHOLD,
            n::AILMENT_THRESHOLD,
        ] {
            let from = From::Text(source::WYVERN_FORM);
            calc.new_mod(db, Mod::new(name, INC, 50.0, from))?;
        }
    }
    if main.hit && !main.fake_hit && own {
        calc.set_condition(db, c::HIT_RECENTLY, true)?;
        if main.spell {
            calc.set_condition(db, c::HIT_SPELL_RECENTLY, true)?;
        }
    }
    if main.totem {
        calc.set_condition(db, c::HAVE_TOTEM, true)?;
        calc.set_condition(db, c::SUMMONED_TOTEM_RECENTLY, true)?;
        if main.hit {
            calc.set_condition(db, c::TOTEMS_HIT_RECENTLY, true)?;
            if main.spell {
                calc.set_condition(db, c::TOTEMS_SPELL_HIT_RECENTLY, true)?;
            }
        }
    }
    if main.mine {
        calc.set_condition(db, c::DETONATED_MINES_RECENTLY, true)?;
    }
    if main.trap {
        calc.set_condition(db, c::TRIGGERED_TRAPS_RECENTLY, true)?;
    }
    Ok(())
}

fn alternate_ailments(calc: &mut Calc, env: &Inputs) -> Step {
    let db = env.player;
    let cfg = Some(env.skills.main().cfg);
    for (chance, condition, ignite) in [
        (n::ENEMY_SCORCH_CHANCE, c::CAN_INFLICT_SCORCH, true),
        (n::ENEMY_BRITTLE_CHANCE, c::CAN_INFLICT_BRITTLE, false),
        (n::ENEMY_SAP_CHANCE, c::CAN_INFLICT_SAP, false),
    ] {
        if calc.sum(db, BASE, None, &[chance])? > 0.0
            || flag(calc, db, None, n::CRIT_ALWAYS_ALT_AILMENTS)?
                && !flag(calc, db, cfg, n::NEVER_CRIT)?
            || ignite && flag(calc, db, None, n::IGNITE_CAN_SCORCH)?
        {
            calc.set_condition(db, condition, true)?;
        }
    }
    Ok(())
}

fn shrines(calc: &mut Calc, env: &Inputs) -> Step {
    let db = env.player;
    let names = [n::BUFF_EFFECT_ON_SELF, n::SHRINE_BUFF_EFFECT];
    let effect = 1.0 + calc.sum(db, INC, None, &names)? / 100.0;
    let life = n::RESOURCE[Resource::Life];
    let (lesser, full) = ((20.0 * effect).floor(), (40.0 * effect).floor());
    if flag(calc, db, None, n::LESSER_MASSIVE_SHRINE)? {
        let from = From::Text(source::LESSER_MASSIVE_SHRINE);
        calc.new_mod(db, Mod::new(life, INC, lesser, from))?;
        calc.new_mod(db, Mod::new(n::AREA_OF_EFFECT, INC, lesser, from))?;
    }
    if flag(calc, db, None, n::LESSER_BRUTAL_SHRINE)? {
        let from = From::Text(source::LESSER_BRUTAL_SHRINE);
        calc.new_mod(db, Mod::new(n::DAMAGE, INC, lesser, from))?;
        calc.new_mod(db, Mod::new(n::ENEMY_STUN_DURATION, INC, lesser, from))?;
        calc.new_mod(db, Mod::new(n::ENEMY_KNOCKBACK_CHANCE, INC, 100.0, from))?;
    }
    if flag(calc, db, None, n::DIAMOND_SHRINE)? {
        let from = From::Text(source::DIAMOND_SHRINE);
        calc.new_mod(db, Mod::new(n::CRIT_CHANCE, OVERRIDE, 100.0, from))?;
    }
    if flag(calc, db, None, n::MASSIVE_SHRINE)? {
        let from = From::Text(source::MASSIVE_SHRINE);
        calc.new_mod(db, Mod::new(life, INC, full, from))?;
        calc.new_mod(db, Mod::new(n::AREA_OF_EFFECT, INC, full, from))?;
    }
    if flag(calc, db, None, n::GIGANTIC)? {
        let from = From::Text(source::GIGANTIC);
        calc.new_mod(db, Mod::new(life, MORE, 20.0, from))?;
        calc.new_mod(db, Mod::new(n::DAMAGE, MORE, 20.0, from))?;
    }
    Ok(())
}

/// calculateAttributes. The three values are never NaN.
fn calculate(calc: &mut Calc, env: &Inputs) -> Step<[f64; 3]> {
    let db = env.player;
    let mut all = [0.0; 3];
    for turn in 0..2 {
        let before = all.map(f64::to_bits);
        for (value, stat) in all.iter_mut().zip(Attribute::ALL) {
            *value = max(round(val(calc, db, n::ATTRIBUTE[stat], None)?), 0.0);
            calc.set_out(env.output, f::ATTRIBUTE[stat], *value)?;
        }
        // The same attributes would write the same results again.
        if turn == 1 && all.map(f64::to_bits) == before {
            break;
        }
        let [str, dex, int] = all;
        let mut sorted = all;
        sorted.sort_by(f64::total_cmp);
        calc.set_out(env.output, f::LOWEST_ATTRIBUTE, sorted[0])?;
        for (condition, value) in [
            (c::TWO_HIGHEST_ATTRIBUTES_EQUAL, sorted[1] == sorted[2]),
            (c::DEX_HIGHER_THAN_INT, dex > int),
            (c::STR_HIGHER_THAN_INT, str > int),
            (c::INT_HIGHER_THAN_DEX, int > dex),
            (c::STR_HIGHER_THAN_DEX, str > dex),
            (c::INT_HIGHER_THAN_STR, int > str),
            (c::DEX_HIGHER_THAN_STR, dex > str),
            (c::STR_HIGHEST_ATTRIBUTE, str >= dex && str >= int),
            (c::INT_HIGHEST_ATTRIBUTE, int >= str && int >= dex),
            (c::DEX_HIGHEST_ATTRIBUTE, dex >= str && dex >= int),
            (c::INT_SINGLE_HIGHEST_ATTRIBUTE, int > str && int > dex),
            (c::DEX_SINGLE_HIGHEST_ATTRIBUTE, dex > str && dex > int),
        ] {
            calc.set_condition(db, condition, value)?;
        }
    }
    Ok(all)
}

fn bonuses(calc: &mut Calc, data: &Static, env: &Inputs, all: [f64; 3]) -> Step {
    let db = env.player;
    let [str, dex, int] = all;
    if flag(calc, db, None, n::NO_ATTRIBUTE_BONUSES)? {
        return Ok(());
    }
    let doubled = flag(calc, db, None, n::DOUBLED_INHERENT_ATTRIBUTE_BONUSES)?;
    let times = if doubled { 2.0 } else { 1.0 };
    if !flag(calc, db, None, n::NO_STRENGTH_ATTRIBUTE_BONUSES)?
        && !flag(calc, db, None, n::NO_STR_BONUS_TO_LIFE)?
    {
        let halved = flag(calc, db, None, n::HALVES_LIFE_FROM_STRENGTH)?;
        let each = if halved { 1.0 } else { 2.0 };
        let (name, from) = (n::RESOURCE[Resource::Life], From::Text(source::STRENGTH));
        calc.new_mod(db, Mod::new(name, BASE, str * each * times, from))?;
    }
    if !flag(calc, db, None, n::NO_DEXTERITY_ATTRIBUTE_BONUSES)?
        && !flag(calc, db, None, n::NO_DEX_BONUS_TO_ACCURACY)?
    {
        let each = calc.override_(db, None, &[n::DEX_ACC_BONUS_OVERRIDE])?;
        let each = each.or(data.accuracy_per_dex_base.into()).num()?;
        let from = From::Text(source::DEXTERITY);
        calc.new_mod(db, Mod::new(n::ACCURACY, BASE, dex * each * times, from))?;
    }
    if !flag(calc, db, None, n::NO_INTELLIGENCE_ATTRIBUTE_BONUSES)?
        && !flag(calc, db, None, n::NO_INT_BONUS_TO_MANA)?
    {
        let (name, from) = (
            n::RESOURCE[Resource::Mana],
            From::Text(source::INTELLIGENCE),
        );
        calc.new_mod(db, Mod::new(name, BASE, int * 2.0 * times, from))?;
    }
    Ok(())
}

/// calcBuffRadius
fn buff_radius(calc: &mut Calc, env: &Inputs, key: Aura) -> Step<f64> {
    use std::f64::consts::PI;
    let (db, radius, area) = (env.player, n::RADIUS[key], n::AREA[key]);
    let base = calc.sum(db, BASE, None, &[radius])?;
    let inc = calc.sum(db, INC, None, &[radius])?;
    let more = calc.more(db, None, &[radius])?;
    let fixed = calc.override_(db, None, &[radius])?;
    let scaled = fixed.or((base * (1.0 + inc / 100.0) * more).into()).num()?;
    let base_area = PI * (scaled * scaled);
    let inc = calc.sum(db, INC, None, &[area])?;
    let more = calc.more(db, None, &[area])?;
    let fixed = calc.override_(db, None, &[area])?;
    let scaled_area = base_area * (1.0 + inc / 100.0) * more;
    let scaled_area = fixed.or(scaled_area.into()).num()?;
    let last = (scaled_area / PI).sqrt().floor();
    calc.set_out(env.output, f::RADIUS[key], last)?;
    calc.set_out(env.output, f::RADIUS_METRES[key], last / 10.0)?;
    // Without a base this is NaN or infinite, so it is written then too.
    let ratio = scaled / base;
    if ratio != 1.0 {
        calc.set_out(env.output, f::RADIUS_MOD[key], ratio)?;
    }
    Ok(last)
}

/// doActorAttribsConditions(env, env.player)
pub(super) fn attributes(calc: &mut Calc, data: &Static, env: &Inputs) -> Step {
    let db = env.player;
    equipment(calc, env)?;
    if env.combat {
        main_skill(calc, env)?;
        alternate_ailments(calc, env)?;
        shrines(calc, env)?;
    }
    if env.effective {
        for element in EXPOSED {
            if exposure_source(calc, env, element)? {
                calc.set_condition(db, c::CAN_APPLY_EXPOSURE[element], true)?;
                let name = n::CONDITION_CAN_APPLY_EXPOSURE[element];
                let from = From::Text(source::EXPOSURE);
                calc.new_mod(db, Mod::new(name, FLAG, true, from))?;
            }
        }
    }
    let all = calculate(calc, env)?;
    let [str, dex, int] = all;
    calc.set_out(env.output, f::TOTAL_ATTR, str + dex + int)?;
    let devotion = calc.sum(db, BASE, None, &[n::DEVOTION])?;
    calc.set_out(env.output, f::DEVOTION, devotion)?;
    let tribute = calc.sum(db, BASE, None, &[n::TRIBUTE])?;
    calc.set_out(env.output, f::TRIBUTE, tribute)?;
    bonuses(calc, data, env, all)?;
    let presence = buff_radius(calc, env, Aura::Presence)?;
    let surrounded = buff_radius(calc, env, Aura::Surrounded)?;
    let distance = calc.sum(db, BASE, None, &[n::MULTIPLIERENEMY_DISTANCE])?;
    let distance = max(distance, 0.0);
    let least = max(calc.sum(db, BASE, None, &[n::SURROUNDED_MINIMUM])?, 1.0);
    calc.set_condition(db, c::ENEMY_IN_PRESENCE, presence >= distance)?;
    let surrounded = least == 1.0 && surrounded >= distance;
    calc.set_condition(db, c::SURROUNDED, surrounded)
}
