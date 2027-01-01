//! What P.buffWords of src/Modules/NativePerform.lua writes, in its order
use super::party::{Ally, Given};
use super::*;
use crate::calc::input::Input;
use crate::store::{NONE, Snapshot};

impl Input<'_> {
    fn buff_template(&mut self, base: &Snapshot) -> Template {
        let row = self.word();
        let m = &base.arena.rows[row as usize];
        let target = match self.word() {
            0 => Target::Direct,
            1 => Target::Nested,
            2 => Target::Key { level: false },
            3 => Target::Key { level: true },
            4 => Target::Opaque,
            _ => panic!("invalid buff target"),
        };
        Template {
            row,
            name: m.name,
            kind: m.kind,
            flags: m.flags,
            keywords: m.keywords,
            masks: m.bits,
            source: m.source.as_ref().map(|s| s.full),
            params: self.word(),
            shape: self.word(),
            target,
            value: if target == Target::Direct {
                m.value
            } else {
                self.value()
            },
            scales_inner: self.yes(),
            unscalable: self.yes(),
            precision: self.yes().then(|| self.number()),
            fractional: self.number(),
            first: self.word() as usize,
            div: self.value(),
            limit: self.value(),
            totem: self.opt(),
            no_totem: self.yes(),
            defence: self.yes(),
            defence_name: self.opt(),
        }
    }
    fn buff_var(&mut self) -> Option<Var> {
        self.opt().map(|sym| Var {
            kind: crate::store::KeyKind::Text,
            sym,
            name: self.word(),
            added: NONE,
            probe: NONE,
        })
    }
    fn buff(&mut self) -> Buff {
        Buff {
            kind: match self.word() {
                1 => Kind::Buff,
                2 => Kind::Guard,
                3 => Kind::Warcry,
                4 => Kind::Aura,
                5 => Kind::AuraDebuff,
                6 => Kind::Debuff,
                7 => Kind::Curse,
                8 => Kind::CurseBuff,
                9 => Kind::Link,
                _ => panic!("unknown buff kind"),
            },
            name: self.word(),
            rows: (0..self.word()).map(|_| self.word() as usize).collect(),
            cond: self.buff_var(),
            enemy_cond: self.buff_var(),
            allow_totem: self.yes(),
            active: self.yes(),
            not_player: self.yes(),
            allies: self.yes(),
            stack: self.opt().map(Name::symbol),
            limit: self.value(),
            limit_var: self.opt().map(Name::symbol),
            stack_row: self.word() as usize,
            affected: self.word(),
            self_cast: self.word(),
            effect: Name::symbol(self.word()),
            magnitude: Name::symbol(self.word()),
            empowered: Name::symbol(self.word()),
            empowers: Name::symbol(self.word()),
            vaal: self.opt(),
            molten: self.yes(),
            totem_name: self.word(),
            priority: self.number(),
            slot: self.number(),
            socket: self.word() as usize,
            equipment: self.yes(),
        }
    }

    pub(super) fn buff_orders(&mut self, w: &Work) -> Step<apply::Orders> {
        let mut bind = |groups: &Groups| {
            let keys: Vec<_> = (0..self.word()).map(|_| self.word()).collect();
            apply::Order::bind(groups, &keys)
        };
        Ok(apply::Orders {
            buffs: bind(&w.buffs)?,
            debuffs: bind(&w.debuffs)?,
        })
    }
    fn ally(&mut self) -> Ally {
        Ally {
            kind: match self.word() {
                1 => Given::Other,
                2 => Given::Aura,
                3 => Given::VaalAura,
                4 => Given::Debuff,
                5 => Given::VaalDebuff,
                6 => Given::Warcry,
                7 => Given::Link,
                8 => Given::Curse,
                9 => Given::Mark,
                10 => Given::Extra,
                _ => panic!("unknown kind of the party"),
            },
            name: self.word(),
            rows: self.many(|r| r.word() as usize),
            effect: self.number(),
            affected: self.word(),
            vaal: self.opt(),
        }
    }
    pub(super) fn buff_rows(&mut self, base: &Snapshot) -> (Vec<Template>, Vec<Value>) {
        (self.many(|r| r.buff_template(base)), self.many(Self::value))
    }
    pub(crate) fn buffs(&mut self, calc: &Calc) -> Inputs {
        let (rows, tags) = self.buff_rows(calc.base);
        Inputs {
            global: Db(self.word()),
            player: Db(self.word()),
            enemy: Db(self.word()),
            output: FrameId(self.word()),
            buffs: self.yes(),
            skills: (0..self.word())
                .map(|_| Skill {
                    of: Source {
                        mods: Db(self.word()),
                        cfg: calc.over.cfgs.packed(self.word() as usize).unwrap(),
                        data: FrameId(self.word()),
                    },
                    name: self.word(),
                    cfg_name: self.opt(),
                    disabled: self.yes(),
                    herald: self.yes(),
                    aura: self.yes(),
                    affects_enemies: self.yes(),
                    remnants: self.yes(),
                    totem: self.yes(),
                    mark: self.value(),
                    triggered: self.yes(),
                    attack: self.yes(),
                    damage: self.yes(),
                    combustion: self.yes(),
                    minion: self.yes(),
                    minion_skills: self.yes(),
                    spectre: self.yes(),
                    cached: self.yes(),
                    stages: self
                        .yes()
                        .then(|| [Name::symbol(self.word()), Name::symbol(self.word())]),
                    flags: Flags {
                        buff: self.value(),
                        debuff: self.value(),
                        totem: self.value(),
                    },
                    list: (0..self.word()).map(|_| self.buff()).collect(),
                    flame: self.yes().then(|| self.buff()),
                })
                .collect(),
            main: self.word() as usize,
            effective: self.yes(),
            combat: self.yes(),
            minion: self.yes(),
            party: self.many(Self::ally),
            export: self.yes(),
            rows,
            tags,
            payloads: (0..self.word())
                .map(|_| Payload {
                    id: self.word(),
                    row: self.word() as usize,
                    only_allies: self.yes(),
                    not_buff: self.yes(),
                })
                .collect(),
            ring: std::array::from_fn(|_| self.number()),
            combustion: self.word() as usize,
            impale: self.word() as usize,
            affected: self
                .yes()
                .then(|| (0..self.word()).map(|_| Db(self.word())).collect()),
        }
    }
}
