//! Typed access to the live calculation state. store.rs evaluates every tag;
//! this file only names, queries and writes.
//!
//! Reads that bypass modifiers (`modDB.conditions[x]`, `output.X`) have their
//! own functions, because section reuse must know everything a section read.
use super::cfg::{CfgId, Parent};
use super::names::{Condition, Field, Multiplier, Name, Source};
use super::names::{condition, multiplier, name, source};
use super::{Refuse, Step};
use crate::store::{
    self, CfgRef, Engine, INDEX_NIL, KeyKind, MAX_NAMES, MORE, NONE, Names, Overlay, ROW, Row,
    Rows, Snapshot, Stat, Sym, Tag, Text, Value, Var, View,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

/// A modifier store, by its position in the snapshot
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Db(pub(crate) u32);
/// An output table: that of an actor, or one from [`Calc::add_frame`]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameId(pub(crate) u32);

/// The symbol of a constant whose text the snapshot lacks. Unlike NONE, which
/// is nil, it is a read that has no bit, so it marks everything.
const UNBOUND: Sym = NONE - 1;

/// One bit per index. Marking takes `&self`, since reads do.
pub(crate) struct Marks {
    words: Box<[Cell<u64>]>,
    /// Something without a bit was marked. Treat everything as marked.
    all: Cell<bool>,
}

impl Marks {
    fn new(len: usize) -> Marks {
        Marks {
            words: (0..len.div_ceil(64)).map(|_| Cell::new(0)).collect(),
            all: Cell::new(false),
        }
    }
    #[inline]
    pub(crate) fn mark(&self, index: impl TryInto<usize>) {
        let index = index.try_into().unwrap_or(usize::MAX);
        match self.words.get(index / 64) {
            Some(word) => word.set(word.get() | 1 << (index % 64)),
            // nil reads nothing.
            None if index == NONE as usize => {}
            None => self.all.set(true),
        }
    }
    pub(crate) fn has(&self, index: usize) -> bool {
        let word = self.words.get(index / 64).map_or(0, Cell::get);
        self.all.get() || word >> (index % 64) & 1 != 0
    }
}

/// What a calculation read, also inside tags and where it found nothing. Names,
/// conditions and multipliers are symbols, outputs are [`Field::index`].
pub(crate) struct Reads {
    pub(crate) names: Marks,
    pub(crate) outputs: Marks,
    pub(crate) conditions: Marks,
    pub(crate) multipliers: Marks,
    /// skillData.ManaReservedBase of any skill
    pub(crate) mana_reserved: Cell<bool>,
}

impl Reads {
    pub(crate) fn new(base: &Snapshot) -> Reads {
        let strings = base.counts.strings as usize;
        Reads {
            names: Marks::new(strings),
            outputs: Marks::new(super::names::field::COUNT + strings),
            conditions: Marks::new(strings),
            multipliers: Marks::new(strings),
            mana_reserved: Cell::new(false),
        }
    }
}

/// The constants of names.rs in one snapshot.
pub(crate) struct Binding {
    names: Box<[Sym]>,
    conditions: Box<[Var]>,
    multipliers: Box<[Var]>,
    sources: Box<[Sym]>,
    /// data.highPrecisionMods[name].MORE, None until the export sets it
    precision: Option<HashMap<Sym, u32>>,
}

impl Binding {
    /// Adds the texts that the snapshot lacks, so that every constant can be
    /// written. Do this before anything counts the snapshot's strings.
    pub(crate) fn install(base: &mut Snapshot) -> Binding {
        let mut symbols = Binding::symbols(base);
        Binding::bind(|text| {
            *symbols.entry(text.as_bytes().into()).or_insert_with(|| {
                base.arena.strings.push(Text {
                    bytes: text.as_bytes().into(),
                    number: None,
                });
                base.counts.strings += 1;
                base.counts.strings - 1
            })
        })
    }
    /// Leaves the snapshot alone. A constant that it lacks is UNBOUND, matches
    /// no row and cannot be written.
    pub(crate) fn find(base: &Snapshot) -> Binding {
        let symbols = Binding::symbols(base);
        Binding::bind(|text| symbols.get(text.as_bytes()).copied().unwrap_or(UNBOUND))
    }
    fn symbols(base: &Snapshot) -> HashMap<Box<[u8]>, Sym> {
        let strings = base.arena.strings.iter().zip(0..);
        strings
            .map(|(text, sym)| (text.bytes.clone(), sym))
            .collect()
    }
    fn bind(mut sym: impl FnMut(&str) -> Sym) -> Binding {
        let names = name::texts().all.iter().map(|text| sym(text)).collect();
        let sources = source::texts().all.iter().map(|text| sym(text)).collect();
        let mut var = |prefix: &str, text: &String| Var {
            kind: KeyKind::Text,
            sym: sym(text),
            name: sym(&format!("{prefix}:{text}")),
            added: NONE,
            probe: NONE,
        };
        let conditions = condition::texts().all.iter();
        let multipliers = multiplier::texts().all.iter();
        Binding {
            names,
            sources,
            conditions: conditions.map(|text| var("Condition", text)).collect(),
            multipliers: multipliers.map(|text| var("Multiplier", text)).collect(),
            precision: None,
        }
    }
    pub(crate) fn set_precision(&mut self, more: HashMap<Sym, u32>) {
        self.precision = Some(more);
    }
    #[inline]
    pub(crate) fn name(&self, name: Name) -> Sym {
        match self.names.get(name.index()) {
            Some(&sym) => sym,
            None if name == Name::NIL => NONE,
            None => (name.index() - name::COUNT) as Sym,
        }
    }
    pub(crate) fn source(&self, source: Source) -> Sym {
        self.sources[source.index()]
    }
    pub(crate) fn condition(&self, condition: Condition) -> &Var {
        &self.conditions[condition.index()]
    }
    pub(crate) fn multiplier(&self, multiplier: Multiplier) -> &Var {
        &self.multipliers[multiplier.index()]
    }
}

/// The source argument of NewMod
#[derive(Clone, Copy)]
pub(crate) enum From {
    Nothing,
    Text(Source),
    /// `mod.source` of a row
    Row(u32),
    /// A text that the calculation built, from [`Calc::intern`]
    Built(Sym),
}

/// The tag arguments of NewMod
#[derive(Clone, Copy)]
pub(crate) enum Tags {
    None,
    /// `unpack(mod)`
    Of(u32),
    /// `unpack(calcLib.getConvertedModTags(mod, multiplier, minionMods))`
    Converted {
        row: u32,
        multiplier: f64,
        minion_mods: bool,
    },
    /// `{ type = "DistanceRamp", ramp = { { x, y }, ... } }`
    Ramp(&'static [(f64, f64)]),
    /// `t_remove(mod, index)`, then the rest
    Without {
        row: u32,
        index: usize,
    },
}

/// The arguments of NewMod and ReplaceMod
#[derive(Clone, Copy)]
pub(crate) struct Mod {
    pub(crate) name: Name,
    pub(crate) kind: Sym,
    pub(crate) value: Value,
    pub(crate) source: From,
    pub(crate) flags: i64,
    pub(crate) keywords: i64,
    pub(crate) tags: Tags,
}

impl Mod {
    /// A modifier without flags and tags
    pub(crate) fn new(name: Name, kind: Sym, value: impl Into<Value>, source: From) -> Mod {
        Mod {
            name,
            kind,
            value: value.into(),
            source,
            flags: 0,
            keywords: 0,
            tags: Tags::None,
        }
    }
}

/// The state of one candidate's calculation.
pub(crate) struct Calc<'a> {
    pub(crate) base: &'a Snapshot,
    pub(crate) over: &'a mut Overlay,
    pub(crate) binding: &'a Binding,
    pub(crate) reads: Option<&'a Reads>,
}

impl Calc<'_> {
    pub(crate) fn view(&self) -> View<'_> {
        View {
            base: self.base,
            over: self.over,
        }
    }
    #[inline]
    pub(crate) fn engine(&self, cfg: Option<CfgId>) -> Engine<'_> {
        let cfg = cfg.map_or(CfgRef::Nil, |cfg| CfgRef::Fields(self.over.cfgs.get(cfg)));
        Engine::new(self.view(), cfg, &[], self.reads)
    }
    #[inline]
    fn names(&self, names: &[Name]) -> Names {
        let mut list = [NONE; MAX_NAMES];
        for (sym, &name) in list.iter_mut().zip(names) {
            *sym = self.binding.name(name);
        }
        Names {
            count: names.len(),
            list,
        }
    }

    /// Whether a query finds nothing, which most do. This saves them the engine.
    #[inline]
    fn finds_nothing(&self, db: Db, kind: Sym, names: &[Name]) -> bool {
        // The engine raises on a ninth name.
        names.len() <= MAX_NAMES
            && names.iter().all(|&name| {
                let name = self.binding.name(name);
                if let Some(reads) = self.reads {
                    reads.names.mark(name);
                }
                self.view().lacks(db.0, name, kind)
            })
    }

    /// Whether no increase and no factor of these names has a tag
    pub(crate) fn untagged(&self, db: Db, names: &[Name]) -> bool {
        let view = self.view();
        names
            .iter()
            .all(|&name| view.untagged(db.0, self.binding.name(name)))
    }

    // Queries, with the arguments in Lua's order. `None` is a nil cfg.

    pub(crate) fn sum(&self, db: Db, kind: Sym, cfg: Option<CfgId>, names: &[Name]) -> Step<f64> {
        if self.finds_nothing(db, kind, names) {
            return Ok(0.0);
        }
        let names = self.names(names);
        Ok(self.engine(cfg).sum(db.0, db.0, Some(kind), &names)?)
    }
    pub(crate) fn more(&self, db: Db, cfg: Option<CfgId>, names: &[Name]) -> Step<f64> {
        if self.finds_nothing(db, MORE, names) {
            return Ok(1.0);
        }
        Ok(self.engine(cfg).more(db.0, db.0, &self.names(names))?)
    }
    /// True or nil. An output that stores the result must store nil, not false.
    pub(crate) fn flag(&self, db: Db, cfg: Option<CfgId>, names: &[Name]) -> Step<Value> {
        if self.finds_nothing(db, store::FLAG, names) {
            return Ok(Value::Nil);
        }
        Ok(self.engine(cfg).flag(db.0, &self.names(names))?)
    }
    /// The first truthy value or nil
    pub(crate) fn override_(&self, db: Db, cfg: Option<CfgId>, names: &[Name]) -> Step<Value> {
        if self.finds_nothing(db, store::OVERRIDE, names) {
            return Ok(Value::Nil);
        }
        let names = self.names(names);
        Ok(self.engine(cfg).first(db.0, store::OVERRIDE, &names)?)
    }
    /// The highest value or nil
    pub(crate) fn max(&self, db: Db, cfg: Option<CfgId>, names: &[Name]) -> Step<Value> {
        if self.finds_nothing(db, store::MAX, names) {
            return Ok(Value::Nil);
        }
        Ok(self.engine(cfg).max(db.0, &self.names(names))?)
    }
    pub(crate) fn list(&self, db: Db, cfg: Option<CfgId>, names: &[Name]) -> Step<Rows> {
        let mut out = Rows::new();
        self.engine(cfg).list(db.0, &self.names(names), &mut out)?;
        Ok(out)
    }
    /// Values with their rows. A nil type gives all types.
    pub(crate) fn tabulate(
        &self,
        db: Db,
        kind: Option<Sym>,
        cfg: Option<CfgId>,
        names: &[Name],
    ) -> Step<Rows> {
        let mut out = Rows::new();
        let names = self.names(names);
        self.engine(cfg).tabulate(db.0, kind, &names, &mut out)?;
        Ok(out)
    }
    pub(crate) fn has_mod(
        &self,
        db: Db,
        kind: Sym,
        cfg: Option<CfgId>,
        names: &[Name],
    ) -> Step<bool> {
        let names = self.names(names);
        let found = self.engine(cfg).has_mod(db.0, Some(kind), &names)?;
        Ok(found.truthy())
    }
    pub(crate) fn sum_positive(
        &self,
        db: Db,
        kind: Sym,
        cfg: Option<CfgId>,
        name: Name,
    ) -> Step<f64> {
        self.sum_signed(db, kind, cfg, name, true)
    }
    pub(crate) fn sum_negative(
        &self,
        db: Db,
        kind: Sym,
        cfg: Option<CfgId>,
        name: Name,
    ) -> Step<f64> {
        self.sum_signed(db, kind, cfg, name, false)
    }
    fn sum_signed(
        &self,
        db: Db,
        kind: Sym,
        cfg: Option<CfgId>,
        name: Name,
        positive: bool,
    ) -> Step<f64> {
        let name = self.binding.name(name);
        let mut engine = self.engine(cfg);
        engine.sum_signed(db.0, Some(kind), name, positive)?.num()
    }
    /// GetCondition, which also asks the parents, the cfg and the modifiers
    pub(crate) fn get_condition(
        &self,
        db: Db,
        condition: Condition,
        cfg: Option<CfgId>,
        no_mod: bool,
    ) -> Step<Value> {
        let var = self.binding.condition(condition);
        Ok(self.engine(cfg).get_condition(db.0, var, no_mod)?)
    }
    pub(crate) fn get_multiplier(
        &self,
        db: Db,
        multiplier: Multiplier,
        cfg: Option<CfgId>,
        no_mod: bool,
    ) -> Step<Value> {
        let var = self.binding.multiplier(multiplier);
        Ok(self.engine(cfg).get_multiplier(Some(db.0), var, no_mod)?)
    }
    /// GetStat with its special cases for reserved pools
    pub(crate) fn get_stat(&self, db: Db, field: Field, cfg: Option<CfgId>) -> Step<Value> {
        Ok(self.engine(cfg).get_stat(Some(db.0), &Stat::of(field))?)
    }
    /// The modifier of a Tabulate result
    pub(crate) fn row(&self, row: u32) -> &Row {
        self.view().row(row)
    }

    /// Whether the store or a parent has a modifier of this name
    pub(crate) fn has_rows(&self, db: Db, name: Name) -> bool {
        let (view, name) = (self.view(), self.binding.name(name));
        if name == UNBOUND {
            return false;
        }
        let mut store = Some(db.0);
        while let Some(id) = store {
            if !view.rows(id, name).is_empty() {
                return true;
            }
            store = self.base.stores[id as usize].parent;
        }
        false
    }
    /// `mod.source == source`
    pub(crate) fn has_source(&self, row: u32, source: Source) -> bool {
        let sym = self.binding.sources[source.index()];
        let own = self.view().row(row).source.as_ref();
        own.is_some_and(|own| own.full == sym)
    }
    /// The symbol of a text that the calculation built. It scans every text, so
    /// use it for rare sources only.
    pub(crate) fn intern(&mut self, text: &[u8]) -> Sym {
        let own = &self.over.arena.strings;
        let mut known = self.base.arena.strings.iter().chain(own);
        if let Some(at) = known.position(|known| *known.bytes == *text) {
            return at as Sym;
        }
        self.over.arena.strings.push(Text {
            bytes: text.into(),
            number: None,
        });
        self.over.counts.strings += 1;
        self.over.counts.strings - 1
    }

    /// An operand of arithmetic that can be a text with a number
    pub(crate) fn number(&self, value: Value) -> Step<f64> {
        Ok(self.engine(None).number(value)?)
    }
    /// A text of the calculation as a value
    pub(crate) fn text(&self, text: Source) -> Step<Value> {
        Ok(Value::Str(written(self.binding.sources[text.index()])?))
    }

    // Tables that Lua reads and writes directly

    /// `modDB.conditions[x]`
    pub(crate) fn condition(&self, db: Db, condition: Condition) -> Step<Value> {
        self.condition_named(db, self.binding.condition(condition).sym)
    }
    pub(crate) fn condition_named(&self, db: Db, sym: Sym) -> Step<Value> {
        if let Some(reads) = self.reads {
            reads.conditions.mark(sym);
        }
        Ok(self.view().condition(db.0, sym)?)
    }
    pub(crate) fn set_condition(
        &mut self,
        db: Db,
        condition: Condition,
        value: impl Into<Value>,
    ) -> Step {
        let sym = written(self.binding.condition(condition).sym)?;
        Ok(self
            .over
            .set_condition(self.base, db.0, sym, value.into())?)
    }
    /// `modDB.multipliers[x]`
    pub(crate) fn multiplier(&self, db: Db, multiplier: Multiplier) -> Step<Value> {
        let sym = self.binding.multiplier(multiplier).sym;
        if let Some(reads) = self.reads {
            reads.multipliers.mark(sym);
        }
        Ok(self.view().multiplier(db.0, sym)?)
    }
    pub(crate) fn set_multiplier(
        &mut self,
        db: Db,
        multiplier: Multiplier,
        value: impl Into<Value>,
    ) -> Step {
        let sym = written(self.binding.multiplier(multiplier).sym)?;
        Ok(self
            .over
            .set_multiplier(self.base, db.0, sym, value.into())?)
    }
    /// `output.X`, nil if it is not set
    #[inline]
    pub(crate) fn out(&self, frame: FrameId, field: Field) -> Step<Value> {
        if let Some(reads) = self.reads {
            reads.outputs.mark(field.index());
        }
        let output = self.over.frames.get(frame.0).ok_or(INDEX_NIL)?;
        Ok(output.get(field))
    }
    /// `output.X` as an operand of arithmetic
    #[inline]
    pub(crate) fn num(&self, frame: FrameId, field: Field) -> Step<f64> {
        self.out(frame, field)?.num()
    }
    /// `output.X = value`
    pub(crate) fn set_out(
        &mut self,
        frame: FrameId,
        field: Field,
        value: impl Into<Value>,
    ) -> Step {
        if self.over.frames.set(frame.0, field, value.into()) {
            Ok(())
        } else {
            Err(INDEX_NIL.into())
        }
    }
    /// `skillData.ManaReservedBase = value` of an active skill, by its position in
    /// activeSkillList. GetStat reads it for ManaReservedPercent.
    pub(crate) fn set_mana_reserved(
        &mut self,
        actor: u32,
        skill: u32,
        value: impl Into<Value>,
    ) -> Step {
        Ok(self
            .over
            .set_mana_reserved(self.base, actor, skill, value.into())?)
    }
    /// A new output table, such as output.MainHand
    pub(crate) fn add_frame(&mut self) -> FrameId {
        FrameId(self.over.frames.add())
    }

    // Modifiers

    /// `modDB:NewMod(...)`. Returns the row.
    pub(crate) fn new_mod(&mut self, db: Db, new: Mod) -> Step<u32> {
        self.write(db, new, false)
    }
    /// `modDB:ReplaceMod(...)`
    pub(crate) fn replace_mod(&mut self, db: Db, new: Mod) -> Step<u32> {
        self.write(db, new, true)
    }
    fn write(&mut self, db: Db, new: Mod, replaces: bool) -> Step<u32> {
        let name = written(self.binding.name(new.name))?;
        if matches!(new.value, Value::Ref(_) | Value::Scaled(..)) {
            return Err(Refuse::Unsupported("new modifier with a table value"));
        }
        let precision = match (new.kind, &self.binding.precision) {
            (MORE, None) => return Err(Refuse::Unsupported("precision table is missing")),
            (MORE, Some(more)) => more.get(&name).copied(),
            _ => None,
        };
        let source = match new.source {
            From::Nothing => None,
            From::Text(source) => {
                let sym = written(self.binding.sources[source.index()])?;
                Some(store::Source::new(sym, &self.view().text(sym).bytes))
            }
            From::Row(row) => self.view().row(row).source.clone(),
            From::Built(sym) => Some(store::Source::new(sym, &self.view().text(sym).bytes)),
        };
        let row = Row {
            name,
            kind: new.kind,
            bits: 0,
            value: new.value,
            inner: Value::Nil,
            flags: new.flags,
            keywords: new.keywords,
            source,
            precision,
            tags: self.tags(new.tags)?,
        };
        Ok(self.over.write_row(self.base, db.0, row, replaces)?)
    }
    fn tags(&self, tags: Tags) -> Step<Arc<[Tag]>> {
        let row = match tags {
            Tags::None => return Ok(Arc::default()),
            Tags::Ramp(ramp) => return Ok(Arc::new([Tag::distance_ramp(ramp)])),
            Tags::Of(row) | Tags::Converted { row, .. } | Tags::Without { row, .. } => {
                self.view().row(row)
            }
        };
        // Nil masks shift NewMod's arguments and a hole ends unpack early.
        if row.bits != 0 {
            return Err(Refuse::Unsupported(ROW));
        }
        if let Tags::Without { index, .. } = tags {
            let kept = row.tags.iter().enumerate().filter(|(i, _)| *i != index);
            return Ok(kept.map(|(_, tag)| tag.clone()).collect());
        }
        let Tags::Converted {
            multiplier,
            minion_mods,
            ..
        } = tags
        else {
            return Ok(row.tags.clone());
        };
        let tags = row.tags.iter();
        let tags = tags.map(|tag| tag.converted(multiplier, minion_mods));
        Ok(tags.collect::<Result<_, _>>()?)
    }
    /// `setmetatable({ [condition] = value, ... }, { __index = parent })`
    pub(crate) fn add_cfg_conditions(
        &mut self,
        own: &[(Condition, Value)],
        parent: Parent,
    ) -> Step<super::cfg::CondId> {
        let own = own.iter().map(|&(condition, value)| {
            let sym = written(self.binding.condition(condition).sym)?;
            Ok((sym, value))
        });
        let own = own.collect::<Step<Vec<_>>>()?;
        Ok(self.over.cfgs.add_conditions(&own, parent))
    }
}

/// A symbol that may be stored
pub(super) fn written(sym: Sym) -> Step<Sym> {
    if sym == NONE || sym == UNBOUND {
        return Err(Refuse::Unsupported("text without a symbol"));
    }
    Ok(sym)
}
