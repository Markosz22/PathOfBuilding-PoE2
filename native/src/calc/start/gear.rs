//! CalcPerform 1684-1817 at the pin: loot, armour data, the effect of bonuses
//! from a slot and Mageblood.
use super::*;

/// item:GetArmourDataValue of a slot with armourData
#[derive(Clone, Copy)]
pub(super) struct ArmourData {
    pub(super) energy_shield: f64,
    pub(super) evasion: f64,
    pub(super) armour: f64,
}

/// A slot of env.player.itemList
pub(super) struct Worn {
    pub(super) text: Sym,
    /// `"EffectOfBonusesFrom"..slot`
    pub(super) effect: Name,
    pub(super) amulet: bool,
    /// Templates in Lua's order without the ones that have a SocketedIn tag:
    /// first those that are not a BASE or INC number, then the groups
    pub(super) items: Vec<(usize, Value)>,
    /// The percentage and the source of the unchanged build
    pub(super) known: Option<(f64, Sym)>,
}

/// An entry of `legacies`
pub(super) struct Legacy {
    pub(super) name: Name,
    pub(super) key: Sym,
    /// stat, type and value
    pub(super) effects: Vec<(Name, Sym, f64)>,
}

pub(super) struct Gear {
    /// In the order of [`ARMOUR_SLOTS`]
    pub(super) armour: [Option<ArmourData>; 6],
    /// In the order of `pairs(env.player.itemList)`
    pub(super) worn: Vec<Worn>,
    /// `"Many Sources:"..colorCodes.SOURCE`
    pub(super) prefix: Sym,
    /// In the order of `pairs(legacies)`
    pub(super) legacies: Vec<Legacy>,
}

const ARMOUR_SLOTS: [Slot; 6] = [
    Slot::Helmet,
    Slot::Gloves,
    Slot::Boots,
    Slot::BodyArmour,
    Slot::Weapon2,
    Slot::Weapon3,
];

/// The modifiers of a slot's item as slotEffect adds them. `mods` has the
/// template and, for a number of type BASE or INC, its formatModParams class.
pub(super) fn group(rows: &[Template], mods: &[(usize, Option<u32>)]) -> Vec<(usize, Value)> {
    let mut items = Vec::new();
    let mut groups: Vec<(u32, usize, f64)> = Vec::new();
    for &(at, class) in mods {
        let (Some(class), Value::Num(value)) = (class, rows[at].value) else {
            items.push((at, rows[at].value));
            continue;
        };
        match groups.iter_mut().find(|group| group.0 == class) {
            Some(group) => group.2 += value,
            None => groups.push((class, at, value)),
        }
    }
    items.extend(groups.iter().map(|&(_, at, sum)| (at, Value::Num(sum))));
    items
}

/// `tostring(x)`, which is `%.14g`
pub(super) fn number_text(x: f64) -> String {
    if !x.is_finite() {
        return if x.is_nan() { "nan" } else { "inf" }.into();
    }
    let text = format!("{x:.13e}");
    let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let short = |text: &str| match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => text.to_string(),
    };
    if (-4..14).contains(&power) {
        short(&format!("{x:.*}", (13 - power) as usize))
    } else {
        let sign = if power < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", short(digits), power.abs())
    }
}

fn slot_source(calc: &mut Calc, env: &Inputs, worn: &Worn, percent: f64) -> Sym {
    if let Some((known, source)) = worn.known
        && known.to_bits() == percent.to_bits()
    {
        return source;
    }
    let mut text = calc.view().text(env.gear.prefix).bytes.to_vec();
    text.extend(number_text(percent).bytes());
    text.extend(b"% ");
    text.extend(&calc.view().text(worn.text).bytes[..]);
    text.extend(b" Bonus Effect");
    calc.intern(&text)
}

fn slot_effects(calc: &mut Calc, env: &Inputs) -> Step {
    let db = env.global;
    for worn in &env.gear.worn {
        let effect = calc.sum(db, INC, None, &[worn.effect])? / 100.0;
        let improved = effect > 0.0;
        if !improved || worn.amulet || worn.items.is_empty() {
            continue;
        }
        let source = slot_source(calc, env, worn, effect * 100.0);
        let source = store::Source::new(source, &calc.view().text(source).bytes);
        for &(at, value) in &worn.items {
            let template = &env.templates[at];
            let item = template.scaled(at, value, effect)?;
            let mut row = template.row(calc, item);
            row.source = Some(source.clone());
            add_row(calc, db, row)?;
        }
    }
    Ok(())
}

fn mageblood(calc: &mut Calc, env: &Inputs, orders: &Orders) -> Step {
    let db = env.global;
    let mut stacks = Vec::new();
    for (at, legacy) in env.gear.legacies.iter().enumerate() {
        let count = calc.sum(db, BASE, None, &[legacy.name])?;
        if count > 0.0 {
            stacks.push((at, count));
        }
    }
    if stacks.is_empty() {
        return Ok(());
    }
    let keys = stacks.iter().map(|&(at, _)| env.gear.legacies[at].key);
    let order = flasks::Order::find(&orders.legacies, keys)?;
    let mut duplicates = 0.0;
    for at in 0..stacks.len() {
        let (_, count) = stacks[flasks::Order::at(order, at)];
        if count > 1.0 {
            duplicates += count - 1.0;
        }
    }
    let each = calc.sum(db, INC, None, &[n::MAGES_LEGACY_EFFECT])?;
    let effect = 1.0 + duplicates * (each / 100.0);
    for at in 0..stacks.len() {
        let (legacy, _) = stacks[flasks::Order::at(order, at)];
        for &(name, kind, value) in &env.gear.legacies[legacy].effects {
            let from = From::Text(source::MAGEBLOOD);
            calc.new_mod(db, Mod::new(name, kind, (effect * value).floor(), from))?;
        }
    }
    Ok(())
}

pub(super) fn gear(calc: &mut Calc, env: &Inputs, orders: &Orders) -> Step {
    let db = env.global;
    for (field, only, all) in [
        (
            f::LOOT_QUANTITY_NORMAL_ENEMIES,
            n::LOOT_QUANTITY_NORMAL_ENEMIES,
            n::LOOT_QUANTITY,
        ),
        (
            f::LOOT_RARITY_MAGIC_ENEMIES,
            n::LOOT_RARITY_MAGIC_ENEMIES,
            n::LOOT_RARITY,
        ),
    ] {
        let own = calc.sum(db, INC, None, &[only])?;
        let value = if own > 0.0 {
            own + calc.sum(db, INC, None, &[all])?
        } else {
            0.0
        };
        calc.set_out(env.output, field, value)?;
    }
    if flag(calc, db, None, n::CONVERT_ARMOUR_ES_TO_LIFE)? {
        for (slot, data) in ARMOUR_SLOTS.into_iter().zip(env.gear.armour) {
            if let Some(data) = data
                && data.energy_shield > 0.0
            {
                let from = From::Text(source::ES_TO_LIFE_CONVERSION[slot]);
                let name = n::RESOURCE[Resource::Life];
                calc.new_mod(db, Mod::new(name, BASE, data.energy_shield, from))?;
            }
        }
    }
    slot_effects(calc, env)?;
    if flag(
        calc,
        db,
        None,
        n::CONVERT_BODY_ARMOUR_ARMOUR_EVASION_TO_WARD,
    )? && let Some(data) = env.gear.armour[3]
    {
        let ward = data.evasion + data.armour;
        if ward > 0.0 {
            let names = [n::BODY_ARMOUR_ARMOUR_EVASION_TO_WARD_PERCENT];
            let times = calc.sum(db, BASE, None, &names)? / 100.0;
            let from = From::Text(source::BODY_ARMOUR_TO_WARD_CONVERSION);
            let name = n::RESOURCE[Resource::Ward];
            calc.new_mod(db, Mod::new(name, BASE, ward * times, from))?;
        }
    }
    if flag(calc, db, None, n::MAGEBLOOD_EQUIPPED)? {
        mageblood(calc, env, orders)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::number_text;

    #[test]
    fn writes_numbers_like_lua() {
        for (x, text) in [
            (0.0, "0"),
            (7.000_000_000_000_001, "7"),
            (12.5, "12.5"),
            (-0.1, "-0.1"),
            (1e14, "1e+14"),
            (123_456_789_012_345.0, "1.2345678901234e+14"),
            (99_999_999_999_999.9, "1e+14"),
            (0.000_012_5, "1.25e-05"),
            (0.000_125, "0.000125"),
        ] {
            assert_eq!(number_text(x), text);
        }
    }
}
