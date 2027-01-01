//! doActorMisc, CalcPerform 766-1095 at the pin, for env.player and env.enemy.
use super::*;
use crate::calc::buffs::increment;
use crate::calc::names::Ailment;

fn with(new: Mod, flags: i64) -> Mod {
    Mod { flags, ..new }
}

/// Fortification, CP 803-822
fn fortify(own: &mut Own, env: &Inputs) -> Step {
    let db = own.db;
    if own.flag(n::YOUR_FORTIFY_EQUAL_TO_PARENT)? {
        return Err(Refuse::Raises("actor.parent is nil"));
    }
    let allied = or_zero(env.party_fortification)?;
    if own.base(&[n::MINIMUM_FORTIFICATION])? > 0.0 || allied > 0.0 {
        own.calc.set_condition(db, c::FORTIFIED, true)?;
    }
    if !own.flag(n::FORTIFIED)? && own.base(&[n::MULTIPLIER_FORTIFICATION])? <= 0.0 {
        return Ok(());
    }
    let mut most = own.fixed(n::MAXIMUM_FORTIFICATION)?;
    if !most.truthy() {
        most = own.base(&[n::MAXIMUM_FORTIFICATION])?.into();
    }
    let most = most.num()?;
    let least = min(own.base(&[n::MINIMUM_FORTIFICATION])?, most);
    let stacks = own.fixed(n::FORTIFICATION_STACKS)?;
    let stacks = stacks.or(if allied > 0.0 {
        allied
    } else if least > 0.0 {
        least
    } else {
        most
    }
    .into());
    own.set(f::FORTIFICATION_STACKS, stacks)?;
    if !own.flag(n::CONDITION_NO_FORTIFICATION_MITIGATION)? {
        let scale = 1.0 + own.inc(&[n::BUFF_EFFECT_ON_SELF])? / 100.0;
        let effect = (scale * stacks.num()?).floor();
        let from = From::Text(source::FORTIFICATION);
        own.add(Mod::new(n::DAMAGE_TAKEN_WHEN_HIT, MORE, -effect, from))?;
    }
    if stacks.num()? >= most {
        let name = n::CONDITION_HAVE_MAXIMUM_FORTIFICATION;
        own.add(Mod::new(name, FLAG, true, From::Text(source::EMPTY)))?;
    }
    increment(own.calc, db, m::BUFF_ON_SELF)
}

fn satiated(own: &mut Own, data: &Static, env: &Inputs) -> Step {
    let name = n::MAXIMUM_SATIATED;
    let most = own.base(&[name])? * own.mod_(&[name])?;
    let life = data.satiation_base_maximum_life_plus_percent_per_stack;
    env.made(own.calc, own.db, Made::SatiatedLife, life, Some(most))?;
    let gain = data.satiation_base_percent_damage_gained_as_phys_per_stack;
    env.made(own.calc, own.db, Made::SatiatedPhysical, gain, Some(most))?;
    if own.base(&[n::MULTIPLIER_SATIATED_STACK])? >= most {
        let name = n::CONDITION_HAVE_MAXIMUM_SATIATED;
        own.add(Mod::new(name, FLAG, true, From::Text(source::EMPTY)))?;
    }
    Ok(())
}

/// Buffs that scale with BuffEffectOnSelf, CP 835-918
fn buffs(own: &mut Own, data: &Static, env: &Inputs, side: usize) -> Step {
    let db = own.db;
    if own.flag(n::ONSLAUGHT)? {
        if env.closing.silver {
            return Err(Refuse::Unsupported("Onslaught from a Silver Flask"));
        }
        let inc = own.inc(&[n::ONSLAUGHT_EFFECT, n::BUFF_EFFECT_ON_SELF])? / 100.0;
        let effect = (10.0 * (1.0 + inc)).floor();
        let from = From::Text(source::ONSLAUGHT);
        let speed = Mod::new(n::SPEED, INC, 2.0 * effect, from);
        own.add(with(speed, data.attack))?;
        own.add(with(speed, data.cast))?;
        own.add(Mod::new(n::WARCRY_SPEED, INC, 2.0 * effect, from))?;
        own.add(Mod::new(n::MOVEMENT_SPEED, INC, effect, from))?;
    }
    if own.flag(n::FANATICISM)? && side == 0 && env.closing.self_cast {
        return Err(Refuse::Unsupported("Fanaticism of a self-cast skill"));
    }
    if own.flag(n::UNHOLY_MIGHT)? {
        let effect = 1.0 + own.inc(&[n::BUFF_EFFECT_ON_SELF])? / 100.0;
        let from = From::Text(source::UNHOLY_MIGHT);
        own.add(Mod::new(
            n::MULTIPLIER_UNHOLY_MIGHT_MAGNITUDE,
            BASE,
            100.0,
            from,
        ))?;
        env.made(own.calc, db, Made::UnholyMight, 0.3 * effect, None)?;
    }
    if own.flag(n::MYSTICISM)? {
        let inc = own.inc(&[n::BUFF_EFFECT_ON_SELF, n::MYSTICISM_EFFECT])?;
        let effect = (15.0 * (1.0 + inc / 100.0)).floor();
        let from = From::Text(source::MYSTICISM);
        let damage = Mod::new(n::DAMAGE, MORE, effect, from);
        own.add(with(damage, data.spell))?;
        own.add(Mod::new(n::SPELL_COST_ES_INSTEAD_OF_MANA, FLAG, true, from))?;
    }
    if own.flag(n::CHAOTIC_MIGHT)? {
        let effect = (30.0 * (1.0 + own.inc(&[n::BUFF_EFFECT_ON_SELF])? / 100.0)).floor();
        let from = From::Text(source::CHAOTIC_MIGHT);
        own.add(Mod::new(
            n::DAMAGE_GAIN_AS[Damage::Physical][Damage::Chaos],
            BASE,
            effect,
            from,
        ))?;
    }
    if own.flag(n::BLOODWELL)? {
        let most = env.closing.mana_flask_charges;
        let charges = calc_override(own.calc, env.global, n::BLOODWELL_CHARGES_CONSUMED)?;
        let charges = min(charges.or(most.into()).num()?, most);
        let effect = 1.0 + own.inc(&[n::BUFF_EFFECT_ON_SELF])? / 100.0;
        let gain = charges * data.bloodwell_magnitude_per_charges_multiplier * effect;
        let from = From::Text(source::BLOODWELL);
        own.add(Mod::new(
            n::ANY_DAMAGE_GAIN_AS[Damage::Physical],
            BASE,
            gain.floor(),
            from,
        ))?;
    }
    if own.flag(n::ADRENALINE)? {
        let effect = 1.0 + own.inc(&[n::BUFF_EFFECT_ON_SELF])? / 100.0;
        let from = From::Text(source::ADRENALINE);
        let scaled = |value: f64| (value * effect).floor();
        own.add(Mod::new(n::DAMAGE, INC, scaled(100.0), from))?;
        let speed = Mod::new(n::SPEED, INC, scaled(25.0), from);
        own.add(with(speed, data.attack))?;
        own.add(with(speed, data.cast))?;
        own.add(Mod::new(n::MOVEMENT_SPEED, INC, scaled(25.0), from))?;
        own.add(Mod::new(
            n::PHYSICAL_DAMAGE_REDUCTION,
            BASE,
            scaled(10.0),
            from,
        ))?;
    }
    if own.flag(n::CONVERGENCE)? {
        let effect = (30.0 * (1.0 + own.inc(&[n::BUFF_EFFECT_ON_SELF])? / 100.0)).floor();
        let from = From::Text(source::CONVERGENCE);
        own.add(Mod::new(n::ELEMENTAL_DAMAGE, MORE, effect, from))?;
    }
    if own.flag(n::HER_EMBRACE)? {
        own.calc.set_condition(db, c::HER_EMBRACE, true)?;
        let from = From::Text(source::HER_EMBRACE);
        own.add(Mod::new(n::AVOID_STUN, BASE, 100.0, from))?;
        let fire = Mod::new(
            n::DAMAGE_GAIN_AS[Damage::Physical][Damage::Fire],
            BASE,
            123.0,
            from,
        );
        own.add(with(fire, data.sword))?;
        for name in [
            n::AVOID_AILMENT[Ailment::Freeze],
            n::AVOID_AILMENT[Ailment::Chill],
            n::AVOID_AILMENT[Ailment::Ignite],
        ] {
            own.add(Mod::new(name, BASE, 100.0, from))?;
        }
        let speed = Mod::new(n::SPEED, INC, 20.0, from);
        own.add(with(speed, data.attack))?;
        own.add(with(speed, data.cast))?;
        own.add(Mod::new(n::MOVEMENT_SPEED, INC, 20.0, from))?;
    }
    if own.flag(n::CONDITION_PHANTASMAL_MIGHT)? {
        let count = or_zero(own.calc.multiplier(db, m::BUFF_ON_SELF)?)?;
        let limit = own.calc.out(own.output, f::ACTIVE_PHANTASM_LIMIT)?;
        let count = count + limit.or(1.0.into()).num()? - 1.0;
        own.calc.set_multiplier(db, m::BUFF_ON_SELF, count)?;
    }
    Ok(())
}

fn elusive(own: &mut Own, env: &Inputs, side: usize) -> Step {
    let cfg = Some(env.skill_source);
    let most = or_zero(own.calc.max(own.db, cfg, &[n::ELUSIVE_EFFECT])?)?;
    let names = [n::ELUSIVE_EFFECT, n::BUFF_EFFECT_ON_SELF];
    let mut inc = own.inc(&names)?;
    if side != 0 {
        return Err(Refuse::Raises("actor.mainSkill is nil"));
    }
    let mods = env.skills.main().mods;
    if flag(own.calc, mods, None, n::SUPPORTED_BY_NIGHTBLADE)? {
        inc += own.inc(&[n::NIGHTBLADE_SUPPORTED_ELUSIVE_EFFECT])?;
    }
    inc += most;
    let more = own.calc.more(own.db, None, &names)?;
    let effect = (1.0 + inc / 100.0) * more * 100.0;
    let least = or_zero(own.fixed(n::ELUSIVE_EFFECT_MIN_THRESHOLD)?)?;
    own.set(f::ELUSIVE_EFFECT_MOD, (effect + least) / 2.0)?;
    let from = From::Text(source::MAX_SKILL_EFFECT);
    own.add(Mod::new(n::ELUSIVE_EFFECT, INC, most, from))?;
    let fixed = own.fixed(n::ELUSIVE_EFFECT)?;
    if fixed.truthy() {
        own.set(f::ELUSIVE_EFFECT_MOD, min(fixed.num()?, effect))?;
    }
    let effect = own.out(f::ELUSIVE_EFFECT_MOD)? / 100.0;
    own.calc.set_condition(own.db, c::ELUSIVE, true)?;
    let from = From::Text(source::ELUSIVE);
    let avoid = (15.0 * effect).floor();
    own.add(Mod::new(
        n::AVOID_ALL_DAMAGE_FROM_HITS_CHANCE,
        BASE,
        avoid,
        from,
    ))?;
    let speed = (30.0 * effect).floor();
    own.add(Mod::new(n::MOVEMENT_SPEED, INC, speed, from))
}

/// Wither, Incision and fully broken Armour, CP 939-977
fn debuffs(own: &mut Own, data: &Static, env: &Inputs, enemy: Db) -> Step {
    let db = own.db;
    let stack = [n::WITHER_EFFECT_STACK];
    if own.calc.max(db, None, &stack)?.truthy() {
        let from = From::Text(source::CONFIG);
        own.add(Mod::new(n::CONDITION_CAN_WITHER, FLAG, true, from))?;
        let effect = own.calc.max(db, None, &stack)?;
        env.made(own.calc, enemy, Made::Withered, effect, None)?;
        let effect = own.calc.max(db, None, &[n::WITHER_PLAYER_EFFECT_STACK])?;
        if effect.truthy() {
            let limit = calc_override(own.calc, enemy, n::WITHERED_STACKS_FROM_YOU)?;
            let limit = Some(limit.or(10.0.into()).num()?);
            if own.flag(n::WITHERED_ADDS_CHAOS_HIT_DAMAGE_TAKEN)? {
                env.made(own.calc, enemy, Made::WitheredChaos, effect, limit)?;
            }
            if own.flag(n::WITHERED_ADDS_FIRE_HIT_DAMAGE_TAKEN)? {
                env.made(own.calc, enemy, Made::WitheredFire, effect, limit)?;
            }
        }
    }
    if own.flag(n::CONDITION_CAN_INFLICT_INCISION)? {
        let effect = 10.0 * (1.0 + own.inc(&[n::INCISION_EFFECT])? / 100.0);
        env.made(own.calc, enemy, Made::Incision, effect, None)?;
    }
    if own.flag(n::CONDITION_CAN_BE_WITHERED)? {
        let names = [n::WITHER_EFFECT_ON_SELF];
        let effect = 5.0 * (100.0 + own.inc(&names)?) / 100.0;
        let effect = effect * own.calc.more(db, None, &names)?;
        env.made(own.calc, db, Made::Withered, effect, None)?;
    }
    if flag(own.calc, enemy, None, n::CONDITION_ARMOUR_FULLY_BROKEN)? {
        let effect = 25.0 * (1.0 + own.inc(&[n::FULLY_BROKEN_ARMOUR_EFFECT])? / 100.0);
        let from = From::Text(source::FULLY_BROKEN_ARMOUR);
        let taken = |name| with(Mod::new(name, INC, effect, from), data.hit);
        if own.flag(n::FULLY_BROKEN_ARMOUR_INCREASES_ALL_DAMAGE_FROM_HITS)? {
            own.calc.new_mod(enemy, taken(n::DAMAGE_TAKEN))?;
        } else {
            own.calc
                .new_mod(enemy, taken(n::DAMAGE_TAKEN_OF[Damage::Physical]))?;
            for (link, name) in [
                (
                    n::ARMOUR_BREAK_COLD_DAMAGE_TAKEN,
                    n::DAMAGE_TAKEN_OF[Damage::Cold],
                ),
                (
                    n::ARMOUR_BREAK_FIRE_DAMAGE_TAKEN,
                    n::DAMAGE_TAKEN_OF[Damage::Fire],
                ),
                (
                    n::ARMOUR_BREAK_LIGHTNING_DAMAGE_TAKEN,
                    n::DAMAGE_TAKEN_OF[Damage::Lightning],
                ),
            ] {
                if own.flag(link)? {
                    own.calc.new_mod(enemy, taken(name))?;
                }
            }
        }
    }
    Ok(())
}

/// Blind, Chill, Freeze, Unravelling and leech, CP 979-1023
fn ailments(own: &mut Own, data: &Static, env: &Inputs, side: usize) -> Step {
    let db = own.db;
    if own.flag(n::BLIND)?
        && !own.flag(n::CANNOT_BE_BLINDED)?
        && !own.flag(n::IGNORE_BLIND_HIT_CHANCE)?
    {
        let mut effect = 1.0 + own.inc(&[n::BLIND_EFFECT, n::BUFF_EFFECT_ON_SELF])? / 100.0;
        let fixed = own.fixed(n::BLIND_EFFECT)?;
        if fixed.truthy() {
            effect = min(fixed.num()? / 100.0, effect);
        }
        let reversed = own.flag(n::BLIND_EFFECT_REVERSED)?;
        let effect = (if reversed { 20.0 } else { -20.0 } * effect).floor();
        let from = From::Text(source::BLIND);
        own.add(Mod::new(n::ACCURACY, MORE, effect, from))?;
        own.add(Mod::new(n::EVASION, MORE, effect, from))?;
    }
    // The enemy's Chill is applied with the other non-damaging ailments
    if own.flag(n::CHILL)? && side == 0 {
        let value = own
            .fixed(n::LASTING_VAL[Lasting::Chill])?
            .or(data.chill_default.into());
        let chill_self = if own.flag(n::CONDITION_AILMENT_ON_SELF[Ailment::Chill])? {
            own.inc(&[n::ENEMY_AILMENT_MAGNITUDE[Ailment::Chill]])? / 100.0
        } else {
            0.0
        };
        let total = own.mod_(&[n::SELF_EFFECT[Ailment::Chill]])? + chill_self;
        let effect = max((value.num()? * total).floor(), 0.0);
        let most = own
            .fixed(n::LASTING_MAX[Lasting::Chill])?
            .or(data.lasting_max[0].into());
        let effect = min(effect, most.num()?);
        let speed = if own.flag(n::SELF_CHILL_EFFECT_IS_REVERSED)? {
            effect
        } else {
            -effect * own.mod_(&[n::SLOW_EFFECT_ON_SELF])?
        };
        own.add(Mod::new(
            n::ACTION_SPEED,
            INC,
            speed,
            From::Text(source::CHILL),
        ))?;
    }
    if own.flag(n::FREEZE)? {
        let effect = max(
            (70.0 * own.mod_(&[n::SELF_EFFECT[Ailment::Chill]])?).floor(),
            0.0,
        );
        let from = From::Text(source::FREEZE);
        own.add(Mod::new(n::ACTION_SPEED, INC, -effect, from))?;
    }
    if own.flag(n::UNRAVELLING)? {
        for made in [Made::ColdUnravel, Made::FireUnravel, Made::LightningUnravel] {
            env.made(own.calc, db, made, true, None)?;
        }
    }
    if own.flag(n::CAN_LEECH_LIFE_ON_FULL_LIFE)? && !own.flag(n::GHOST_REAVER)? {
        own.calc.set_condition(db, c::LEECHING, true)?;
        own.calc.set_condition(db, c::LEECHING_LIFE, true)?;
    }
    if own.flag(n::CAN_LEECH_ENERGY_SHIELD_ON_FULL_ENERGY_SHIELD)? {
        own.calc.set_condition(db, c::LEECHING, true)?;
        own.calc
            .set_condition(db, c::LEECHING_ENERGY_SHIELD, true)?;
    }
    Ok(())
}

/// CP 1024-1044
fn rage(own: &mut Own, data: &Static) -> Step {
    let most = own.base(&[n::MAXIMUM_RAGE])? * own.mod_(&[n::MAXIMUM_RAGE])?;
    let least = min(own.base(&[n::MINIMUM_RAGE])?, most);
    let stacks = own.base(&[n::MULTIPLIER_RAGE_STACK])?;
    let stacks = max(min(stacks, most), if least > 0.0 { least } else { 0.0 });
    let mut effect = own.fixed(n::RAGE_EFFECT)?;
    if !effect.truthy() {
        effect = (stacks * own.mod_(&[n::RAGE_EFFECT])?).floor().into();
    }
    own.set(f::RAGE_EFFECT, effect)?;
    let from = From::Text(source::BASE);
    own.add(Mod::new(n::MULTIPLIER_RAGE_EFFECT, BASE, effect, from))?;
    own.set(f::RESOURCE[Resource::Rage], stacks)?;
    own.set(f::MAXIMUM_RAGE, most)?;
    own.add(Mod::new(n::MULTIPLIER_RAGE, BASE, stacks, from))?;
    let spells = own.flag(n::CONDITION_RAGE_SPELL_DAMAGE)?;
    let damage = Mod::new(n::DAMAGE, MORE, effect, From::Text(source::RAGE));
    own.add(with(damage, if spells { data.spell } else { data.attack }))?;
    if stacks == most {
        let name = n::CONDITION_HAVE_MAXIMUM_RAGE;
        own.add(Mod::new(name, FLAG, true, From::Text(source::EMPTY)))?;
    }
    let delay = data.base_rage_loss_delay_ms / 1000.0 + own.base(&[n::INHERENT_RAGE_LOSS_DELAY])?;
    own.set(f::INHERENT_RAGE_LOSS_DELAY, delay)?;
    let loss = if own.flag(n::INHERENT_RAGE_LOSS_IS_PREVENTED)? {
        0.0
    } else {
        let inc = own.inc(&[n::INHERENT_RAGE_LOSS])?;
        data.base_rage_loss_per_minute / 60.0 * (1.0 + inc / 100.0)
    };
    own.set(f::INHERENT_RAGE_LOSS, loss)
}

/// CP 1045-1077
fn others(own: &mut Own, env: &Inputs, enemy: Db) -> Step {
    let db = own.db;
    let stacks = env.closing.mana_burn;
    if stacks > 0.0 {
        let mut most = own.base(&[n::MAX_MANA_BURN_STACKS])?;
        if most == 0.0 {
            most = 9999.0;
        }
        let stacks = min(stacks, most);
        let from = From::Text(source::CONFIG);
        own.add(Mod::new(n::MULTIPLIER_MANA_BURN_STACKS, BASE, stacks, from))?;
        let cfg = Some(env.player_cfg);
        let extra = own
            .calc
            .sum(db, BASE, cfg, &[n::EFFECTIVE_MANA_BURN_STACKS])?;
        let name = if own.flag(n::CONDITION_WEEPING_WOUNDS_INSTEAD_OF_MANA_BURN)? {
            n::MULTIPLIER_WEEPING_WOUNDS_STACKS
        } else {
            n::MULTIPLIER_EFFECTIVE_MANA_BURN_STACKS
        };
        own.add(Mod::new(name, BASE, stacks + extra, from))?;
    }
    if own.base(&[n::COVERED_IN_FROST_EFFECT])? > 0.0 {
        let effect = min(own.base(&[n::COVERED_IN_FROST_EFFECT])?, 20.0);
        let from = From::Text(source::COVERED_IN_FROST);
        let new = Mod::new(n::DAMAGE_TAKEN_OF[Damage::Cold], INC, effect, from);
        own.calc.new_mod(enemy, new)?;
    }
    if own.flag(n::HAS_MALEDICTION)? {
        let from = From::Text(source::MALEDICTION);
        own.add(Mod::new(n::DAMAGE_TAKEN, INC, 10.0, from))?;
        own.add(Mod::new(n::DAMAGE, INC, -10.0, from))?;
    }
    if own.flag(n::HAS_MADDENING_PRESENCE)? {
        let from = From::Text(source::MADDENING_PRESENCE);
        own.add(Mod::new(n::ACTION_SPEED, INC, -10.0, from))?;
        own.add(Mod::new(n::DAMAGE, INC, -10.0, from))?;
    }
    if own.flag(n::HAS_SHAPERS_PRESENCE)? {
        let from = From::Text(source::SHAPERS_PRESENCE);
        own.add(Mod::new(n::BUFF_EXPIRE_FASTER, MORE, -20.0, from))?;
    }
    if own.flag(n::CONDITION_CAN_HAVE_SOUL_EATER)? {
        let mut most = own.fixed(n::SOUL_EATER_MAX)?;
        if !most.truthy() {
            most = own.base(&[n::SOUL_EATER_MAX])?.into();
        }
        env.made(own.calc, db, Made::SoulEater, 1.0, Some(most.num()?))?;
    }
    Ok(())
}

pub(super) fn do_actor_misc(own: &mut Own, env: &Inputs, work: &mut Work, side: usize) -> Step {
    let [db, enemy] = env.sides[side];
    let data = own.data;
    if env.combat {
        if flag(own.calc, env.skills.main().base, None, n::CRUELTY)? {
            let value = own.fixed(n::CRUELTY)?.or(40.0.into());
            own.calc.set_multiplier(db, m::CRUELTY, value)?;
        }
        // Minimum Rage
        if own.base(&[n::MINIMUM_RAGE])? > or_zero(own.calc.multiplier(db, m::RAGE)?)? {
            let least = own.base(&[n::MINIMUM_RAGE])?;
            own.calc.set_multiplier(db, m::RAGE, least)?;
        }
        fortify(own, env)?;
        if own.flag(n::CONDITION_CAN_GAIN_SATIATED)? {
            satiated(own, data, env)?;
        }
        buffs(own, data, env, side)?;
        if own.flag(n::ELUSIVE)? {
            elusive(own, env, side)?;
        }
        debuffs(own, data, env, enemy)?;
        ailments(own, data, env, side)?;
        if own.flag(n::CONDITION_CAN_GAIN[Resource::Rage])?
            || own.base(&[n::REGEN[Resource::Rage]])? > 0.0
        {
            rage(own, data)?;
        }
        others(own, env, enemy)?;
    }

    // Process enemy modifiers
    apply_enemy_modifiers(own.calc, env, work, side)?;

    // Check enemy "Slowed" conditions
    if side != 0 && !own.flag(n::UNAFFECTED_BY_SLOWS)? {
        let mut slow = 0.0;
        for name in [
            n::ACTION_SPEED,
            n::MOVEMENT_SPEED,
            n::TEMPORAL_CHAINS_ACTION_SPEED,
        ] {
            slow += own.calc.sum_negative(db, INC, None, name)?;
        }
        if slow != 0.0 {
            own.add(Mod::new(n::CONDITION_SLOWED, FLAG, true, From::Nothing))?;
        }
    }
    Ok(())
}
