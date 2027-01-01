"""Plant mistakes in a copy of native/src/calc/start. shadow_start.lua has to notice each on a made state."""
from pathlib import Path
import os
import re
import shutil
import subprocess

import shadow_start

# A run without a fault notes which places it reached. They run again, one fault at a time.
SWITCH = """
thread_local! {
    static FAULT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static HIT: std::cell::RefCell<[bool; 4096]> = const { std::cell::RefCell::new([false; 4096]) };
}
fn fault(id: u32) -> bool {
    if FAULT.get() == 0 {
        HIT.with_borrow_mut(|hits| hits[id as usize] = true);
    }
    FAULT.get() == id
}
fn turned<T>(on: bool, list: impl DoubleEndedIterator<Item = T>) -> Vec<T> {
    if on { list.rev().collect() } else { list.collect() }
}
#[unsafe(no_mangle)]
pub extern "C" fn pob_start_fault(id: u32) {
    FAULT.set(id);
}
#[unsafe(no_mangle)]
pub extern "C" fn pob_start_hits(out: &mut [u8; 4096]) {
    HIT.with_borrow_mut(|hits| {
        for (to, from) in out.iter_mut().zip(hits) {
            *to = u8::from(*from);
            *from = false;
        }
    });
}
"""

# Expressions with a wrong one, in addition to the general mistakes of `plant`. The marks
# show which part of a text is replaced.
SPECIAL = {
    "start.rs": """
        work.keystones.contains(&name) | false
        !env.is_tree(calc, source.full) | env.is_tree(calc, source.full)
        if «env.combat» { | !env.combat
        work.applied[side].contains(&nested) | false
        row.source.is_none() | false
        implied.enemy | !implied.enemy
        min(stacks, most) | stacks
        env.sides[side] | [env.sides[side][1], env.sides[side][0]]
        !power.truthy() | true
        (10.0 * effect).floor() | 10.0 * effect
        (20.0 * effect).floor() | 20.0 * effect""",
    "rows.rs": """
        if «whole» { | !whole
        scale != 1.0 | true
        && «!self.unscalable» | true
        «x.floor()» } else | x
        round_to(x, 2) | round_to(x, 1)
        if «self.scales_inner» { | !self.scales_inner
        after > before | after >= before
        «!list» | true
        rows[old.template].params == new.params | false
        rows[old.template].params == new.params | true
        scale == 1.0 | false""",
    "skills.rs": """
        minion && skill.undead | skill.undead
        skill.minion_type && skill.persistent | skill.minion_type
        !seen.contains(&skill.id) | true
        min(limit, attached) | attached
        min(active, most) | active
        max(actual, before) | actual
        max(limit, before) | limit
        max(summoned.num()?, before) | before
        max(most, or_zero(calc.out(env.output, f::HEX_DOOM_LIMIT)?)?) | most
        min(doom, most) | doom
        max(doom, before) | doom
        «!skill.casts_as_totem» | true
        if «bonechill» | !bonechill
        |= «bonechill» | true
        «counted != Some(counts)» | counted.is_none()
        if «env.buffs» | true
        && «skill.warcry» | true
        && «!skill.is_minion» | true
        INC, «own», | None
        Some(skill.cfg), &[chill] | None, &[chill]
        && «skill.special == Special::InfernalCry» | true""",
    "gear.rs": """
        group.0 == class | false
        own > 0.0 | own >= 0.0
        data.energy_shield > 0.0 | true
        effect > 0.0 | effect != 0.0
        worn.amulet | false
        known.to_bits() == percent.to_bits() | true
        data.evasion + data.armour | data.evasion
        ward > 0.0 | true
        «count > 0.0» { | count > 1.0
        «count > 1.0» { | count > 2.0
        (effect * value).floor() | effect * value
        = stacks[«flasks::Order::at(order, at)»] | at
        group.2 += «value» | 0.0
        effect * 100.0 | effect * 99.0""",
    "flasks.rs": """
        lists[«Order::at(order, at)»] | at
        if «env.breakdown» | !env.breakdown
        percent > 0.0 | true
        low > 1.0 | low >= 1.0
        *= if «is_life» { | true
        «!own.not_removed» | own.not_removed
        usize::from(!is_life) | 0
        if «flask.active» { | true
        if «life» && flask.life | true
        if «flask.effect.magic» | !flask.effect.magic
        «applies» && life | true
        applies && «life» | true
        «applies» && flask.mana | true
        value > own.1 | value >= own.1
        if «applies» { | true
        limit <= 0.0 | limit < 0.0
        min(limit, 6.0) | limit
        if «usable» { | true
        if «charm.effect.magic» | !charm.effect.magic
        max(0.0, own.charm_limit - env.charms.equipped) | own.charm_limit - env.charms.equipped
        if «env.combat» | true
        [start, 1 - start][«Order::at(order, at)»] | at
        [«life» && flask | true
        first.unwrap_or(0) | 0""",
    "attributes.rs": """
        if «env.combat» | true
        if «env.effective» | true
        if «held.all_one_hand» | false
        «weapon == Weapon::Sword» && held | false
        && «held.varunastra» | true
        if «held.melee» | !held.melee
        if «held.one_hand» | !held.one_hand
        && «!gloves» | true
        first.claw || first.all_one_hand | first.claw
        second.claw || second.all_one_hand | second.claw
        first.claw || first.all_one_hand | first.all_one_hand
        first.dagger || first.all_one_hand | first.dagger
        second.dagger || second.all_one_hand | second.dagger
        first.label != second.label | true
        && «first.one_hand» | true
        && «second.one_hand» | true
        !calc.out(data, f::SKILL_TRIGGERED)?.truthy() | true
        «!main.trap» | true
        «!main.mine» | true
        «!main.totem» | true
        !main.attack && main.spell | main.spell
        main.minion && main.duration | main.minion
        main.minion && main.duration | main.duration
        !main.fake_hit | true
        if «first.none» | !first.none
        if «!second.none» | true
        0..«2» | 1
        «turn == 1» && | true
        && «all.map(f64::to_bits) == before» | true
        least == 1.0 | true
        presence >= distance | presence > distance
        surrounded >= distance | surrounded > distance
        scaled / base | base / scaled
        dex > int), | dex >= int),
        str > int), | str >= int),
        int > dex), | int >= dex),
        str > dex), | str >= dex),
        int > str), | int >= str),
        dex > str), | dex >= str),
        str >= dex | str > dex
        str >= int | str > int
        int >= str | int > str
        int >= dex | int > dex
        dex >= str | dex > str
        dex >= int | dex > int
        «int > str» && int > dex | true
        int > str && «int > dex» | true
        «dex > str» && dex > int | true
        dex > str && «dex > int» | true
        if «worn» | !worn
        max(distance, 0.0) | distance
        && «!flag(calc, db, cfg, n::NEVER_CRIT)?» | true
        «ignite» && | true
        if «shared» | false
        if «value.truthy()» | true""",
    "requirements.rs": """
        value > highest | value < highest
        value > 0.0 | true
        «ignore_str» && | true
        && «attr == Attribute::Str» && | true
        && «need.main_hand» | true
        && «need.of == Of::Gem» | true
        && «need.melee» && | true
        && «attr != Attribute::Str» | true
        «by_strength» && | true
        max(own, strength) | strength
        req > enough | req >= enough
        if «ignore» { | false
        (value * weapon).floor() | value * weapon
        (value * item).floor() | value * item
        (value * gem).floor() | value * gem
        => «value.floor()» | value
        Some(index) | Some(0)""",
    "charges.rs": """
        most.or(env.party_endurance) | most
        .or(«self.calc.out(self.output, field)?») | Value::ZERO
        max(self.base(&[name])?, 0.0) | self.base(&[name])?
        (base * self.mod_(&[name, n::CHARGE_DURATION])?).floor() | base * self.mod_(&[name, n::CHARGE_DURATION])?
        «!self.calc.has_mod(self.db, OVERRIDE, Some(cfg), &[name])?» | true
        OVERRIDE, «Some(cfg)», | None
        max(self.out(from)?, 0.0) | self.out(from)?
        usize::from(self.flag(raised)?) | 0
        min(self.out(most)?, self.out(least)?) | self.out(least)?
        max(self.out(own[0])?, min(self.out(most)?, self.out(least)?)) | self.out(own[0])?
        if «field != own[0]» | false
        if «!most.truthy()» | true
        if «own.flag(power)?» | false
        if «own.flag(frenzy)?» | false
        max(most, 0.0) | most
        own.out(f::POWER_CHARGES)? - own.out(f::POWER_CHARGES_MIN)? | own.out(f::POWER_CHARGES)?
        removable + extra | removable
        max(removable, 0.0) | removable
        BASE, «cfg», &[name] | None
        if «side == 0» { | true
        min(value.num()?, own.out(f::BLOOD_CHARGES_MAX)?) | value.num()?
        min(value, own.out(f::SPIRIT_CHARGES_MAX)?) | value
        min(value.num()?, own.out(f::CRAB_BARRIERS_MAX)?) | value.num()?
        «view.rows(self.db.0, self.calc.binding.name(link)).first()»; | view.rows(self.db.0, self.calc.binding.name(link)).last()""",
    "misc.rs": """
        if «!most.truthy()» | true
        min(own.base(&[n::MINIMUM_FORTIFICATION])?, most) | own.base(&[n::MINIMUM_FORTIFICATION])?
        «allied > 0.0» { | true
        } else if «least > 0.0» { | true
        || «allied > 0.0» | false
        (scale * stacks.num()?).floor() | scale * stacks.num()?
        stacks.num()? >= most | stacks.num()? > most
        own.base(&[n::MULTIPLIER_FORTIFICATION])? <= 0.0 | own.base(&[n::MULTIPLIER_FORTIFICATION])? < 0.0
        «own.base(&[name])? * own.mod_(&[name])?» | own.base(&[name])?
        (10.0 * (1.0 + inc)).floor() | 10.0 * (1.0 + inc)
        (15.0 * (1.0 + inc / 100.0)).floor() | 15.0 * (1.0 + inc / 100.0)
        min(charges.or(most.into()).num()?, most) | charges.or(most.into()).num()?
        gain.floor() | gain
        (value * effect).floor() | value * effect
        .max(own.db, «cfg», &[n::ELUSIVE | None
        inc += «most» | 0.0
        (1.0 + inc / 100.0) * «more» * 100.0 | 1.0
        (effect + least) / 2.0 | effect
        min(fixed.num()?, effect) | fixed.num()?
        (15.0 * effect).floor() | 15.0 * effect
        (30.0 * effect).floor() | 30.0 * effect
        env.made(own.calc, «enemy», Made::Withered, | db
        env.made(own.calc, «db», Made::Withered, | enemy
        min(fixed.num()? / 100.0, effect) | fixed.num()? / 100.0
        && «!own.flag(n::CANNOT_BE_BLINDED)?» | true
        && «!own.flag(n::IGNORE_BLIND_HIT_CHANCE)?» | true
        if «reversed» | false
        if «own.flag(n::CHILL)? && side == 0» | own.flag(n::CHILL)?
        max((value.num()? * total).floor(), 0.0) | (value.num()? * total).floor()
        (value.num()? * total).floor() | value.num()? * total
        min(effect, most.num()?) | effect
        -effect * own.mod_(&[n::SLOW_EFFECT_ON_SELF])? | -effect
        && «!own.flag(n::GHOST_REAVER)?» | true
        min(own.base(&[n::MINIMUM_RAGE])?, most) | own.base(&[n::MINIMUM_RAGE])?
        max(min(stacks, most), if least > 0.0 { least } else { 0.0 }) | min(stacks, most)
        «min(stacks, most)», if | stacks
        if «!effect.truthy()» | true
        (stacks * own.mod_(&[n::RAGE_EFFECT])?).floor() | stacks * own.mod_(&[n::RAGE_EFFECT])?
        if «spells» | !spells
        stacks == most | true
        let stacks = «min(stacks, most)»; | stacks
        BASE, «cfg», &[n::EFFECTIVE | None
        stacks + extra | stacks
        min(own.base(&[n::COVERED_IN_FROST_EFFECT])?, 20.0) | own.base(&[n::COVERED_IN_FROST_EFFECT])?
        if «env.combat» | true
        if side != 0 && «!own.flag(n::UNAFFECTED_BY_SLOWS)?» | true
        «side != 0» && !own.flag(n::UNAFFECTED | true
        slow != 0.0 | true
        flag(own.calc, «env.skills.main().base», None, n::CRUELTY)? | env.skills.main().mods
        flag(own.calc, «mods», None, n::SUPPORTED_BY_NIGHTBLADE)? | env.skills.main().base
        && «side == 0» && env.closing.self_cast | true""",
    "closing.rs": """
        let Some(limit) = «limit» { | limit.map(|limit| limit + 1.0)
        own.iter().any(|value| value.truthy()) | own[0].truthy()
        at == env.skills.main_at() | at == 0
        known.0 == skill.id | false
        max(known.1, inflicted) | inflicted
        max(known.2, removed) | removed
        max(0.0, inflicted) | inflicted
        max(0.0, removed) | removed
        && «removed == 0.0» | true
        && «!calc.flag(db, None, &always)?.truthy()» | true
        if «calc.flag(db, None, &always)?.truthy()» | false
        min(inflicted / removed, 1.0) | inflicted / removed
        min(count, stack_limit(calc, env, most)?) | count
        if «limit.truthy()» | false
        («work.guaranteed_bonechill» | false
        if «!stacked» | true
        if «name == known[1]» | false
        if «name == known[0]» || | true
        || «name == known[2]» | false
        «name == known[2]» { | true
        ..«Mod::new(names[1], BASE, effect, From::Row(id))» | Mod::new(names[0], BASE, effect, From::Row(id))
        max(max(fixed, effect), least) | max(effect, least)
        max(«max(fixed, effect)», least) | fixed
        max(max(fixed, effect), «least») | fixed
        if «!own_most.truthy()» | true
        if «value > most» | value < most
        max(fixed, calc.sum(enemy, BASE, None, &[n::LASTING_VAL[own]])?) | fixed
        min(value, most) | value
        if «!env.closing.chill_first» | true
        before < current | true
        if «env.closing.skip_ehp» | !env.closing.skip_ehp
        && «!calc_override(calc, db, total)?.truthy()» | true
        if «!granted.unscalable» | granted.unscalable
        round_to(row.value.num()? * effect, 2) | round_to(row.value.num()? * effect, 1)
        if «granted.enemy» | !granted.enemy
        mod_(calc, «skill.mods», Some(skill.cfg), &[n::DECAY_INFLICTED])? | skill.base
        mod_(calc, skill.mods, «Some(skill.cfg)», &[n::DECAY_INFLICTED])? | None
        Made::Bonechill, «num», None | slow
        mod_(calc, «main.mods», Some(main.cfg), &scales)? | main.base
        mod_(calc, main.mods, «Some(main.cfg)», &scales)? | None
        calc.sum(«skill.base», BASE, None, &[n::LASTING_MAX[own]])? | skill.mods
        = «1.0 + calc.sum(db, INC, None, &[n::CONSECRATED_GROUND_EFFECT])? / 100.0» | mod_(calc, db, None, &[n::CONSECRATED_GROUND_EFFECT])?
        if «calc.has_mod(db, BASE, None, names)?» | calc.sum(db, BASE, None, names)? > 0.0
        flag(calc, env.enemy, «cfg», n::ABYSSAL_WASTED)? | None
        calc.list(db, «None», &[n::ABYSSAL_WASTING_ALSO_GRANTS])? | cfg
        «round_to(row.value.num()? * effect, 2)».trunc() | row.value.num()? * effect""",
}
# Mistakes that the code between ⟦ and ⟧ adds to the text around it. Each @ is one of them.
ADDED = {
    "start.rs": [
        "=> false⟦" + "".join(f" || matches!(&tag.body, Body::{kind}) && @" for kind in (
            "Multiplier(_)", "MultiplierThreshold(_)", "PerStat(_)", "PercentStat(_)", "StatThreshold(_)", "DistanceRamp(_)",
            "Limit(..)", "ActorCondition(..)")) + "⟧,\n",
        "at = ⟦if @ { None } else {⟧calc.base.stores[id as usize].parent⟦}⟧;",
        "for &(value, id) in ⟦&turned(@, (⟧&found⟦).iter().copied())⟧ {\n        match value {",
        "work.applied[⟦if @ { 0 } else {⟧side⟦}⟧].contains(&nested)",
        "self.sourced.iter().rev()⟦.filter(|_| !@)⟧.find(",
        "⟦if !@ {⟧self.applied.iter_mut().for_each(Vec::clear);⟦}⟧",
        "applied.contains(&row)⟦ && !@⟧)",
        "if ⟦!@ && ⟧full(⟦if @ { &calc.row(row).source } else {⟧self.source(calc, row)⟦}⟧) == full(source)",
        "if self.applied.iter()⟦.take(if @ { 1 } else { 2 })⟧.any(",
        "⟦if !@ {⟧work.set_source(calc, nested, &row.source)?;⟦}⟧",
        "⟦if !@ {⟧work.set_source(calc, inner, &row.source)?;⟦}⟧",
        "⟦if !@ {⟧work.set_source(calc, inner, &source)?;⟦}⟧",
        "for side in ⟦turned(@, ⟧0..2⟦)⟧ {",
        "orders, false)?;\n⟦if @ { merge_keystones(calc, env, work)?; }⟧",
    ],
    "skills.rs": [
        "mod_(calc, mods, cfg⟦.filter(|_| !@)⟧, &[n::ACTIVE_TOTEM_LIMIT])?",
        "⟦let late = @; if !late {⟧calc.set_out(env.output, f::ACTIVE_TOTEM_LIMIT, limit)?;⟦}⟧\n"
        "    let fixed = calc.override_(env.global, None, &[n::TOTEMS_SUMMONED])?;"
        "⟦if late { calc.set_out(env.output, f::ACTIVE_TOTEM_LIMIT, limit)?; }⟧",
        "calc.more(skill.mods, None⟦.or(Some(skill.cfg).filter(|_| @))⟧, &[n::DOOM_EFFECT])?",
        "calc.sum(mods, BASE, None⟦.or(Some(skill.cfg).filter(|_| @))⟧, &[n::SHOCKED_GROUND_EFFECT])?",
        "mod_(calc, db, None⟦.or(Some(env.skills.main().cfg).filter(|_| @))⟧, &[n::LOOT_RARITY])?",
        "⟦if @ { calc.set_multiplier(db, m::AMMO_TYPES, env.skills.counts[at][2])?; }⟧if skill.brand {",
    ],
    "gear.rs": [
        "⟦let mut early = Vec::new(); if @ { for worn in &env.gear.worn { early.push(calc.sum(db, INC, None, &[worn.effect])? / 100.0); } }"
        " let mut early = early.into_iter();⟧for worn in &env.gear.worn {\n        let effect = "
        "⟦if let Some(effect) = early.next() { effect } else {⟧calc.sum(db, INC, None, &[worn.effect])? / 100.0⟦}⟧;",
        "calc.sum(db, BASE, None, &names)? / 100.0⟦ * 1.0_f64.min(if @ { 100.0 / calc.sum(db, BASE, None, &names)? } else { 1.0 })⟧;",
    ],
    "flasks.rs": [
        *(f"calc.sum(db, INC, player⟦.filter(|_| !@)⟧, &[n::{name}])?" for name in (
            "FLASK_EFFECT", "MAGIC_UTILITY_FLASK_EFFECT", "CHARM_EFFECT", "MAGIC_CHARM_EFFECT")),
        "let scale = 1.0 + ⟦if @ { effects.inc } else {⟧inc⟦}⟧ / 100.0;\n        for (at, of)",
        "(1.0 + ⟦(⟧effects.inc⟦ + if @ { flask.effect.inc } else { 0.0 })⟧ / 100.0) + 1.0",
        "*own = (what, value, ⟦if @ { own.2 } else {⟧name⟦}⟧)",
        "(3, ⟦if @ { each * (percent / 100.0) } else {⟧each * percent / 100.0⟦}⟧, flask.name)",
        "if percent > 0.0 ⟦&& !(@ && flag(calc, db, None, n::FLASK_DOES_NOT_APPLY[of])?) ⟧{\n            out",
        "⟦if !(@ && only_recovery) {⟧conditions(calc, env, flask, life)?;⟦}⟧",
    ],
    "attributes.rs": [
        "⟦let late = @;⟧for (value, stat) in all.iter_mut().zip(Attribute::ALL) {\n"
        "            *value = max(round(val(calc, db, n::ATTRIBUTE[stat], None)?), 0.0);\n"
        "            ⟦if !late {⟧calc.set_out(env.output, f::ATTRIBUTE[stat], *value)?;⟦}⟧\n        }"
        "⟦if late { for stat in Attribute::ALL { calc.set_out(env.output, f::ATTRIBUTE[stat], all[stat as usize])?; } }⟧",
        "⟦let late = @; if !late {⟧bonuses(calc, data, env, all)?;⟦}\n"
        "let first = if @ { Some(buff_radius(calc, env, Aura::Surrounded)?) } else { None };⟧\n"
        "    let presence = buff_radius(calc, env, Aura::Presence)?;\n"
        "    let surrounded = ⟦if let Some(first) = first { first } else {⟧buff_radius(calc, env, Aura::Surrounded)?⟦}⟧;"
        "⟦if late { bonuses(calc, data, env, all)?; }⟧",
        "⟦let [ailments, shrine] = [@, @]; if ailments { alternate_ailments(calc, env)?; }⟧main_skill(calc, env)?;\n"
        "        ⟦if shrine { shrines(calc, env)?; } if !ailments {⟧alternate_ailments(calc, env)?;⟦}⟧\n"
        "        ⟦if !shrine {⟧shrines(calc, env)?;⟦}⟧",
        "⟦if @ { calculate(calc, env)?; }⟧if env.effective {",
        "⟦if @ { calc.set_condition(db, c::ENEMY_IN_PRESENCE, presence >= distance)?; }⟧let least = ",
        "calc.sum(db, BASE, None, &[name])? > 0.0 ⟦|| @ && calc.sum(db, BASE, None, &[name])? < 0.0 ⟧||",
        "let effect = ⟦if @ { mod_(calc, db, None, &names)? } else {⟧1.0 + calc.sum(db, INC, None, &names)? / 100.0⟦}⟧;",
        "⟦if @ { PI * scaled * scaled } else {⟧PI * (scaled * scaled)⟦}⟧;",
    ],
    "requirements.rs": [
        "let item = mod_(calc, db, None, &[all, items])?;⟦if @ { calc.set_out(env.output, f::GLOBAL_ITEM_ATTRIBUTE_REQUIREMENTS, item)?; }⟧",
        "Of::Supports => ⟦if @ { (value * gem).floor() } else {⟧value.floor()⟦}⟧,",
    ],
    "charges.rs": [
        "⟦let late = @; if !late {⟧own.linked(power, n::FRENZY_CHARGES_MAX, f::POWER_CHARGES_MAX)?;⟦}⟧\n"
        "    own.count(f::FRENZY_CHARGES_MIN, n::FRENZY_CHARGES_MIN)?;\n"
        "    let mut most = own.fixed(n::FRENZY_CHARGES_MAX)?;"
        "⟦if late { own.linked(power, n::FRENZY_CHARGES_MAX, f::POWER_CHARGES_MAX)?; }⟧",
    ],
    "misc.rs": [
        "⟦if @ { own.calc.set_condition(own.db, c::ELUSIVE, true)?; }⟧let mut inc = own.inc(&names)?;\n    if side != 0 {",
        "let inc = ⟦if @ { let rage = own.out(f::RESOURCE[Resource::Rage])?; own.set(f::RESOURCE[Resource::Rage], 0.0)?;"
        " let inc = own.inc(&[n::INHERENT_RAGE_LOSS])?; own.set(f::RESOURCE[Resource::Rage], rage)?; inc } else {⟧"
        "own.inc(&[n::INHERENT_RAGE_LOSS])?⟦}⟧;",
        "⟦let late = @; if !late {⟧own.add(Mod::new(n::MULTIPLIER_MANA_BURN_STACKS, BASE, stacks, from))?;⟦}⟧\n"
        "        let cfg = Some(env.player_cfg);\n        let extra = own\n            .calc\n"
        "            .sum(db, BASE, cfg, &[n::EFFECTIVE_MANA_BURN_STACKS])?;"
        "⟦if late { own.add(Mod::new(n::MULTIPLIER_MANA_BURN_STACKS, BASE, stacks, from))?; }⟧",
        "let data = own.data;\n    ⟦let early = @; if early { apply_enemy_modifiers(own.calc, env, work, side)?; }⟧if env.combat {",
        "⟦if !early && !@ {⟧apply_enemy_modifiers(own.calc, env, work, side)?;⟦}⟧",
    ],
    "closing.rs": [
        "for skill in ⟦[(⟧&env.skills.list⟦).as_slice(), std::slice::from_ref(env.skills.main())][usize::from(@)]⟧ {\n            let extra",
        "⟦let late = @; if !late {⟧do_decay(calc, env, work)?;⟦}⟧\n\n"
        "    // Calculate maximum and apply the strongest non-damaging ailments\n"
        "    env.own(calc, shared, 0).do_actor_life_mana_spirit()?;⟦if late { do_decay(calc, env, work)?; }⟧",
    ],
}
# Steps in the wrong order: the start of the first one, of the second one and of what follows
SWAPPED = {
    "start.rs": """
        if flag(calc, db, None, n::CRY_WOLF_MINIMUM_POWER)? | if flag(calc, db, None, n::WARCRY_INFINITE_POWER)? | let mut power =
        calc.set_out(env.output, f::WARCRY_POWER, power)?; | for side in 0..2 { | let cfg =""",
    "skills.rs": """
        if skill.brand { | if skill.totem { | // A sum is never nil""",
    "attributes.rs": """
        let devotion = | let tribute = | bonuses(calc, data, env, all)?;
        equipment(calc, env)?; | if env.combat { | if env.effective {""",
    "flasks.rs": """
        calc.set_out(env.output, f::EMPTY_CHARMS, empty)?; | own.charm = | if env.breakdown {""",
    "closing.rs": """
        for &row in &env.closing.weapon { | // Process misc buffs | // Total the Decay
        do_actor_charges(own, env, 0)?; | do_actor_misc(own, env, work, 0)?; | // Total the Decay
        env.own(calc, shared, 0).do_actor_life_mana_spirit()?; | let mut ailments = | // Update chill and shock
        // Update chill and shock | let own = &mut env.own(calc, shared, 1); | // Handle consecrated ground
        do_actor_charges(own, env, 1)?; | do_actor_misc(own, env, work, 1)?; | // Handle consecrated ground""",
}
KINDS = {"BASE": "INC", "INC": "BASE", "FLAG": "BASE", "OVERRIDE": "BASE", "MAX": "BASE", "MORE": "INC"}
STORES = {"env.global": "env.player", "env.player": "env.global", "env.enemy": "env.global"}
NAMES = {"c": ("CAN_INFLICT_SAP", "UNARMED"), "f": ("LOWEST_ATTRIBUTE", "TOTAL_ATTR"), "m": ("HEX_DOOM", "AMMO_TYPES"),
         "n": ("DEVOTION", "TRIBUTE"), "source": ("DOOM", "BASE")}
GENERAL = re.compile(r"\b(?:[cfmn]|source)::[A-Z_0-9]+(?:\[(?:[^\[\]]|\[[^\[\]]*\])*\])*|\b\d+\.\d+\b|\b(?:BASE|INC|FLAG|OVERRIDE|MAX|MORE)\b"
                     r"|\benv\.(?:global|player|enemy)\b")
# Declarations, where no code runs, and comments
FIXED = re.compile(r"^(?:pub(?:\(\w+\))? )?(?:const|struct|enum|use|type|mod) .*?(?:;|^\})$|//.*?$", re.M | re.S)
STATEMENT = re.compile(r"^ +(?:self|work)\.\w+(?:\.clear\(\)| = [^;]*);$|^ +(?:groups|self)\.used = 0;$|^ +calc\s*(?:\.over\s*)?\.(?:set_\w+|new_mod)\([^;]*?\)\?;$|^ +(?:add_row|work\.\w+(?:\[\w+\])?\.push)\([^;]*?;$",
                       re.M)
# Mistakes that cannot show, with the reason. The key is the file, the line and the text in it.
EQUIVALENT = {
    ("gear.rs", "let (_, count) = stacks[flasks::Order::at(order, at)];", "flasks::Order::at(order, at)"):
        "legacies are counted in whole numbers, whose sum is the same in every order",
    ("attributes.rs", "if shared {", "shared"): "asks every skill instead of those that can answer, which is only slower",
    ("attributes.rs", "if value.truthy() {", "value.truthy()"): "writes nil to a new output",
    ("attributes.rs", "let mut all = [0.0; 3];", "0.0"): "the first round replaces it",
    ("attributes.rs", "let distance = max(distance, 0.0);", "max(distance, 0.0)"): "no radius is below 0",
    ("start.rs", "work.found = found;", "work.found = found;"): "loses only memory that is used again",
    ("flasks.rs", "work.groups = groups;", "work.groups = groups;"): "loses only memory that is used again",
    ("closing.rs", "let mut fixed = 0.0;", "0.0"): "the effect is rounded down to a whole number",
    ("requirements.rs", "let mut highest = 0.0;", "0.0"): "attributes and requirements are whole numbers",
}


def general(right):
    if right in KINDS:
        return KINDS[right]
    if right in STORES:
        return STORES[right]
    if right[0].isdigit():
        return str(float(right) + 0.75)
    part = right.split("::")[0]
    other = [f"{part}::{name}" for name in NAMES[part]]
    return other[right == other[0]]


def plant(name, text, faults):
    end = text.find("#[cfg(test)]")
    end = len(text) if end < 0 else end
    fixed = [m.span() for m in FIXED.finditer(text)]
    places = []

    def add(first, last, wrong):
        if last > end or any(first < j and last > i for i, j in fixed):
            return
        places.append((first, last, wrong))

    for entry in SPECIAL[name].strip().split("\n"):
        right, wrong = entry.strip().rsplit(" | ", 1)
        before, inner, after = re.fullmatch("([^«]*)«(.*)»(.*)", right).groups() if "«" in right else ("", right, "")
        if right.endswith("),"):
            inner, after, wrong = right[:-2], "),", wrong[:-2]
        if ", &[chill]" in right:
            inner, after, wrong = "Some(skill.cfg)", ", &[chill]", "None"
        whole = before + inner + after
        assert whole in text, (name, whole)
        for m in re.finditer(re.escape(whole), text):
            add(m.start() + len(before), m.start() + len(before) + len(inner), wrong)
    for m in GENERAL.finditer(text):
        add(*m.span(), general(m[0]))
    for m in STATEMENT.finditer(text):
        add(*m.span(), None)
    # Each place starts and ends inside the places around it.
    places.sort(key=lambda own: (own[0], -own[1]))
    inserts = []
    for at, (first, last, wrong) in enumerate(places):
        assert not any(i < first < j < last for i, j, _ in places), (name, text[first:last])
        faults.append((name, text.count("\n", 0, first) + 1, " ".join(text[first:last].split()), wrong,
                       text[text.rfind("\n", 0, first) + 1:text.find("\n", first)].strip()))
        number = len(faults)
        opening = f"if !fault({number}) {{ " if wrong is None else f"(if fault({number}) {{ {wrong} }} else {{ "
        inserts.append((first, 2, at, opening))
        inserts.append((last, 0, -at, " }" if wrong is None else " })"))

    def insert(at, piece, about):
        """Around the places that start or end there. A statement starts with its line."""
        line = text.rfind("\n", 0, at) + 1
        at = at if text[line:at].strip() else line
        while "@" in piece:
            faults.append((name, text.count("\n", 0, at) + 1, about, piece, ""))
            piece = piece.replace("@", f"fault({len(faults)})", 1)
        inserts.append((at, 1, len(inserts), f" {piece} "))

    for entry in map(str.strip, SWAPPED.get(name, "").split("\n")[1:]):
        starts, at = [], 0
        for part in entry.split(" | "):
            at = text.index(part, at)
            starts.append(at)
        insert(starts[0], "for step in turned(@, 0..2) { if step == 0 {", entry)
        insert(starts[1], "} else {", entry)
        insert(starts[2], "} }", entry)
    for entry in ADDED.get(name, ()):
        parts = re.split("⟦(.*?)⟧", entry, flags=re.S)
        whole = "".join(parts[::2])
        assert text.count(whole) == 1, (name, whole)
        at = text.index(whole)
        for right, wrong in zip(parts[::2], parts[1::2]):
            at += len(right)
            insert(at, wrong, " ".join(whole.split()))
    out, position = [], 0
    for at, _, _, piece in sorted(inserts):
        out += [text[position:at], piece]
        position = at
    return "".join(out) + text[position:]


def run():
    base = Path("native/target/start-mutants")
    source = base / "src"
    shutil.copytree("native/src", source, dirs_exist_ok=True)
    for name in ("Cargo.lock", "Cargo.toml"):
        shutil.copyfile(Path("native", name), base / name)
    faults = []
    for name in SPECIAL:
        path = source / "calc" / ("" if name == "start.rs" else "start") / name
        text = plant(name, path.read_text(encoding="utf-8"), faults)
        if name == "start.rs":
            text += SWITCH
        path.write_text(text, encoding="utf-8")
    print(len(faults), "mistakes", flush=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "--jobs", "16", "--manifest-path", str(base / "Cargo.toml"),
                    "--target-dir", str(base / "target")], env=dict(os.environ, RUSTFLAGS="-Awarnings"), check=True,
                   creationflags=subprocess.IDLE_PRIORITY_CLASS)
    env = dict(os.environ, POB_START_DLL=str((base / "target/release/pob_power.dll").resolve()), POB_START_MUTATIONS=str(len(faults)))
    alive = shadow_start.survivors(env)
    wrong = []
    for number, reached in alive:
        file, line, right, mistake, whole = faults[number - 1]
        key = (file, whole, right)
        if not reached or key not in EQUIVALENT:
            wrong.append(f"{file}:{line} {right} -> {mistake}" + ("" if reached else " was never reached"))
    print(len(faults) - len(alive), "found,", len(alive) - len(wrong), "cannot show")
    if wrong:
        raise SystemExit("not found:\n" + "\n".join(wrong))


if __name__ == "__main__":
    run()
