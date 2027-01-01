//! Skill cfgs that live as long as the calculation, with the `skillCond` chains
//! that `setmetatable({ ... }, { __index = ... })` builds.
use super::output::Frames;
use crate::store::{Cfg, Map, Probed, Stat, Sym, Value, Var};

/// A cfg. A copy (`copyTable(cfg, true)`) is a new cfg that shares its tables.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CfgId(u32);
/// A condition table of a cfg. Several cfgs may share one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CondId(u32);

/// Where a missing condition is looked up.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Parent {
    None,
    /// `{ __index = table }`
    Table(CondId),
    /// `{ __index = |_, key| -> a[key] or b[key] }`
    Either(CondId, CondId),
}

#[derive(Clone, Debug)]
struct CondTable {
    own: Map,
    parent: Parent,
}

/// cfg.skillCond or cfg.overrideCond
#[derive(Clone, Debug)]
pub(crate) enum Conds {
    /// Values for the variables of the query that brought them
    Packed(Probed),
    Table(CondId),
}

impl Conds {
    pub(crate) fn get(&self, cfgs: &Cfgs, var: &Var) -> Value {
        match self {
            Conds::Packed(values) => values.get(var.probe),
            Conds::Table(table) => cfgs.condition(*table, var.sym),
        }
    }
}

/// cfg.skillStats
#[derive(Clone, Debug)]
pub(crate) enum Stats {
    Packed(Probed),
    /// An output table, such as output.MainHand
    Frame(u32),
}

impl Stats {
    pub(crate) fn get(&self, frames: &Frames, stat: &Stat) -> Value {
        match self {
            Stats::Packed(values) => values.get(stat.probe),
            Stats::Frame(id) => frames.get(*id).map_or(Value::Nil, |f| f.get(stat.field)),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Cfgs {
    cfgs: Vec<Cfg>,
    conds: Vec<CondTable>,
    /// Cfgs and condition tables of the base. Later ones belong to the candidate.
    base: (usize, usize),
    /// Base entries before the candidate's first change
    undo_cfgs: Vec<(u32, Cfg)>,
    undo_conds: Vec<(u32, CondTable)>,
}

impl Cfgs {
    /// Everything added so far belongs to the base.
    pub(crate) fn keep(&mut self) {
        self.base = (self.cfgs.len(), self.conds.len());
        self.undo_cfgs.clear();
        self.undo_conds.clear();
    }
    pub(crate) fn reset(&mut self) {
        self.truncate(self.base);
        for (id, cfg) in self.undo_cfgs.drain(..) {
            self.cfgs[id as usize] = cfg;
        }
        for (id, table) in self.undo_conds.drain(..) {
            self.conds[id as usize] = table;
        }
    }
    /// Drops what was added after `len()` returned this.
    pub(crate) fn truncate(&mut self, (cfgs, conds): (usize, usize)) {
        self.cfgs.truncate(cfgs);
        self.conds.truncate(conds);
    }
    pub(crate) fn add(&mut self, cfg: Cfg) -> CfgId {
        self.cfgs.push(cfg);
        CfgId(self.cfgs.len() as u32 - 1)
    }
    /// `copyTable(cfg, true)`
    pub(crate) fn copy(&mut self, cfg: CfgId) -> CfgId {
        self.add(self.get(cfg).clone())
    }
    /// The cfg at a position of the packed list
    pub(crate) fn packed(&self, at: usize) -> Option<CfgId> {
        (at < self.base.0).then_some(CfgId(at as u32))
    }
    #[inline]
    pub(crate) fn get(&self, cfg: CfgId) -> &Cfg {
        &self.cfgs[cfg.0 as usize]
    }
    /// The condition table of cfg.skillCond
    pub(crate) fn table(&self, cfg: CfgId) -> Option<CondId> {
        match self.get(cfg).skill_cond {
            Some(Conds::Table(table)) => Some(table),
            _ => None,
        }
    }
    /// Gives a base cfg `setmetatable({ ... }, { __index = parent })` as skillCond.
    pub(crate) fn chain(&mut self, cfg: CfgId, own: &[(Sym, Value)], parent: CondId) {
        let table = self.add_conditions(own, Parent::Table(parent));
        self.cfgs[cfg.0 as usize].skill_cond = Some(Conds::Table(table));
    }
    /// skillCond and overrideCond as a query sees them, None without the table
    pub(crate) fn flattened(&self, cfg: CfgId) -> [Option<Map>; 2] {
        let cfg = self.get(cfg);
        [&cfg.skill_cond, &cfg.override_cond].map(|conds| match conds {
            Some(Conds::Table(table)) => {
                let mut syms = Vec::new();
                self.collect(*table, &mut syms);
                let mut all = Map::default();
                for sym in syms {
                    all.set(sym, self.condition(*table, sym));
                }
                Some(all)
            }
            _ => None,
        })
    }
    fn collect(&self, table: CondId, syms: &mut Vec<Sym>) {
        let table = &self.conds[table.0 as usize];
        let own = table.own.entries().iter();
        syms.extend(
            own.filter(|(_, value)| !matches!(value, Value::Nil))
                .map(|entry| entry.0),
        );
        match table.parent {
            Parent::None => {}
            Parent::Table(parent) => self.collect(parent, syms),
            Parent::Either(a, b) => {
                self.collect(a, syms);
                self.collect(b, syms);
            }
        }
    }
    /// The cfg for writing fields.
    pub(crate) fn edit(&mut self, cfg: CfgId) -> &mut Cfg {
        let id = cfg.0 as usize;
        if id < self.base.0 && self.undo_cfgs.iter().all(|(undo, _)| *undo != cfg.0) {
            self.undo_cfgs.push((cfg.0, self.cfgs[id].clone()));
        }
        &mut self.cfgs[id]
    }
    pub(crate) fn add_conditions(&mut self, own: &[(Sym, Value)], parent: Parent) -> CondId {
        let mut table = CondTable {
            own: Map::default(),
            parent,
        };
        for &(sym, value) in own {
            table.own.set(sym, value);
        }
        self.conds.push(table);
        CondId(self.conds.len() as u32 - 1)
    }
    /// The whole table that a base cfg brings
    pub(crate) fn add_table(&mut self, own: Map) -> CondId {
        let parent = Parent::None;
        self.conds.push(CondTable { own, parent });
        CondId(self.conds.len() as u32 - 1)
    }
    pub(crate) fn set_condition(&mut self, table: CondId, sym: Sym, value: Value) {
        let id = table.0 as usize;
        if id < self.base.1 && self.undo_conds.iter().all(|(undo, _)| *undo != table.0) {
            self.undo_conds.push((table.0, self.conds[id].clone()));
        }
        self.conds[id].own.set(sym, value);
    }
    /// A `false` in the table itself hides the parent, a nil does not.
    pub(crate) fn condition(&self, table: CondId, sym: Sym) -> Value {
        let table = &self.conds[table.0 as usize];
        let own = table.own.get(sym);
        if !matches!(own, Value::Nil) {
            return own;
        }
        match table.parent {
            Parent::None => Value::Nil,
            Parent::Table(parent) => self.condition(parent, sym),
            Parent::Either(a, b) => self.condition(a, sym).or(self.condition(b, sym)),
        }
    }
    /// Every cfg and condition table, for comparing two states.
    pub(crate) fn contents(&self) -> impl std::fmt::Debug {
        (&self.cfgs, &self.conds)
    }
    /// The current end for `truncate`.
    pub(crate) fn len(&self) -> (usize, usize) {
        (self.cfgs.len(), self.conds.len())
    }
}
