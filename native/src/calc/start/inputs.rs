//! What P.startWords of src/Modules/NativePerform.lua writes, in its order
use super::attributes::{Actor, Held, Main, OffHand, Stats};
use super::closing::Granted;
use super::flasks::{Charm, Charms, Effect, Flask, Flasks, Flowing, Order, Rounding};
use super::gear::{ArmourData, Gear, Legacy, Worn};
use super::requirements::{Need, Of};
use super::skills::{Minion, Skill, Skills, Special};
use super::*;
use crate::calc::input::Input;
use crate::store::Snapshot;

impl Input<'_> {
    fn template(&mut self) -> Template {
        Template {
            row: self.word(),
            params: self.word(),
            target: match self.word() {
                0 => Target::Direct,
                1 => Target::Nested,
                2 => Target::Key { level: false },
                3 => Target::Key { level: true },
                _ => Target::Opaque,
            },
            value: self.value(),
            scales_inner: self.yes(),
            unscalable: self.yes(),
            list: self.yes(),
            power: self.maybe(Self::number),
            fractional: self.number(),
        }
    }
    fn skill(&mut self, calc: &Calc) -> Skill {
        Skill {
            mods: self.db(),
            base: self.db(),
            cfg: self.cfg(calc),
            data: FrameId(self.word()),
            name: self.word(),
            id: self.word(),
            special: match self.word() {
                1 => Special::ShockedGround,
                2 => Special::Skitterbots,
                3 => Special::InfernalCry,
                4 => Special::Reflection,
                _ => Special::No,
            },
            minion: self.maybe(|r| Minion {
                limit: r.maybe(|r| (r.name(calc), r.field(calc))),
                loyalty: r.yes(),
            }),
            is_minion: self.yes(),
            brand: self.yes(),
            totem: self.yes(),
            hex: self.yes(),
            warcry: self.yes(),
            casts_as_totem: self.yes(),
            chilling_area: self.yes(),
            non_hit_chill: self.yes(),
            minion_type: self.yes(),
            persistent: self.yes(),
            undead: self.yes(),
            ammo: self.yes(),
            grenade: self.yes(),
            companion: self.yes(),
        }
    }
    fn effect(&mut self) -> Effect {
        Effect {
            inc: self.number(),
            magic: self.yes(),
            lists: self.many(|r| (r.word(), r.many(Self::at))),
        }
    }
    fn flowing(&mut self) -> Flowing {
        Flowing {
            base: self.value(),
            total: self.value(),
            not_removed: self.yes(),
        }
    }
    fn gear(&mut self, calc: &Calc, rows: &[Template]) -> Gear {
        Gear {
            armour: std::array::from_fn(|_| {
                self.maybe(|r| ArmourData {
                    energy_shield: r.number(),
                    evasion: r.number(),
                    armour: r.number(),
                })
            }),
            worn: self.many(|r| Worn {
                text: r.word(),
                effect: r.name(calc),
                amulet: r.yes(),
                items: gear::group(rows, &r.many(|r| (r.at(), r.opt()))),
                known: r.maybe(|r| (r.number(), r.word())),
            }),
            prefix: self.word(),
            legacies: self.many(|r| {
                let key = r.word();
                Legacy {
                    name: Name::find(key, &calc.view().text(key).bytes),
                    key,
                    effects: r.many(|r| (r.name(calc), r.word(), r.number())),
                }
            }),
        }
    }
    fn held(&mut self) -> Held {
        Held {
            none: self.yes(),
            flag: Weapon::ALL[self.at()],
            melee: self.yes(),
            one_hand: self.yes(),
            label: self.word(),
            claw: self.yes(),
            dagger: self.yes(),
            all_one_hand: self.yes(),
            varunastra: self.yes(),
            added: std::array::from_fn(|_| self.value()),
        }
    }
    fn actor(&mut self) -> Actor {
        Actor {
            off_hand: match self.word() {
                0 => OffHand::Empty,
                1 => OffHand::Shield,
                2 => OffHand::Focus,
                _ => OffHand::Other,
            },
            armour: std::array::from_fn(|_| self.yes()),
            hands: std::array::from_fn(|_| self.maybe(Self::held)),
            stats: std::array::from_fn(|_| {
                self.maybe(|r| Stats {
                    min: std::array::from_fn(|_| r.value()),
                    max: std::array::from_fn(|_| r.value()),
                    accuracy: r.number(),
                })
            }),
            main: Main {
                trap: self.yes(),
                mine: self.yes(),
                totem: self.yes(),
                attack: self.yes(),
                spell: self.yes(),
                minion: self.yes(),
                duration: self.yes(),
                hit: self.yes(),
                fake_hit: self.yes(),
                movement: self.yes(),
                vaal: self.yes(),
                glory: self.yes(),
                channel: self.yes(),
                bear: self.yes(),
                wolf: self.yes(),
                wyvern: self.yes(),
            },
            exposing: Vec::new(),
        }
    }
    fn closing(&mut self) -> Closing {
        Closing {
            made: self.many(Self::word),
            weapon: self.many(Self::word),
            granted: self.many(|r| Granted {
                id: r.word(),
                row: r.word(),
                unscalable: r.yes(),
                enemy: r.yes(),
            }),
            decay: self.many(|r| r.maybe(|r| [r.value(), r.value()])),
            chill_first: self.yes(),
            silver: self.yes(),
            self_cast: self.yes(),
            mana_flask_charges: self.number(),
            mana_burn: self.number(),
            skip_ehp: self.yes(),
        }
    }
    pub(crate) fn start(&mut self, calc: &Calc) -> Inputs {
        let mut env = Inputs {
            global: self.db(),
            player: self.db(),
            enemy: self.db(),
            sides: std::array::from_fn(|_| std::array::from_fn(|_| self.db())),
            output: FrameId(self.word()),
            enemy_output: FrameId(0),
            skill_source: self.cfg(calc),
            player_cfg: self.cfg(calc),
            combat: self.yes(),
            effective: self.yes(),
            buffs: self.yes(),
            breakdown: self.yes(),
            minion: self.yes(),
            party_fortification: self.value(),
            party_endurance: self.value(),
            talisman: self.yes(),
            tied: self.yes(),
            tree: tree_texts(calc.base),
            keystones: self.many(|r| Keystone {
                name: r.word(),
                rows: r.many(Self::word),
            }),
            payloads: self.many(|r| Payload {
                id: r.word(),
                row: r.opt(),
            }),
            wasting: self.many(|r| Wasting {
                id: r.word(),
                name: r.name(calc),
                condition: r.name(calc),
                enemy: r.yes(),
            }),
            tagged: Tagged {
                shocked_ground: self.word(),
                summoned: [self.word(), self.word()],
                bear_armour: self.word(),
            },
            skills: {
                let list = self.many(|r| r.skill(calc));
                Skills::bind(list, self.at())
            },
            templates: self.many(Self::template),
            gear: Gear {
                armour: [None; 6],
                worn: Vec::new(),
                prefix: 0,
                legacies: Vec::new(),
            },
            flasks: Flasks {
                list: self.many(|r| Flask {
                    name: r.word(),
                    using: r.word(),
                    life: r.maybe(Self::flowing),
                    mana: r.maybe(Self::flowing),
                    active: r.yes(),
                    duration: r.value(),
                    instant: r.value(),
                    effect: r.effect(),
                }),
                rounding: std::array::from_fn(|_| Rounding {
                    power: self.maybe(Self::number),
                    fractional: self.number(),
                }),
                keys: [self.word(), self.word()],
            },
            charms: Charms {
                list: self.many(|r| Charm {
                    using: r.word(),
                    effect: r.effect(),
                }),
                equipped: self.number(),
            },
            actor: self.actor(),
            needs: self.many(|r| Need {
                of: match r.word() {
                    0 => Of::Armour,
                    1 => Of::Weapon,
                    2 => Of::Gem,
                    3 => Of::Supports,
                    _ => Of::Other,
                },
                values: std::array::from_fn(|_| r.number()),
                fields: std::array::from_fn(|_| r.field(calc)),
                main_hand: r.yes(),
                melee: r.yes(),
            }),
            closing: Closing::default(),
        };
        env.gear = self.gear(calc, &env.templates);
        env.enemy_output = FrameId(self.word());
        env.closing = self.closing();
        env.keystones.sort_by_key(|own| own.name);
        env.payloads.sort_by_key(|own| own.id);
        env.actor.exposing = attributes::exposing(calc, env.player, &env.skills.list);
        env
    }
    fn order(&mut self) -> Vec<Order> {
        let order = |r: &mut Self| Order::new(r.many(Self::word), &r.many(Self::word));
        self.many(|r| order(r).expect("order of other keys"))
    }
    pub(crate) fn start_orders(&mut self) -> Orders {
        Orders {
            flasks: self.order(),
            charms: self.order(),
            recovery: self.order(),
            legacies: self.order(),
        }
    }
}

fn tree_texts(base: &Snapshot) -> Vec<bool> {
    let texts = base.arena.strings.iter();
    texts.map(|text| has_tree(&text.bytes)).collect()
}
