//! Output tables. The calculation writes them while modifiers read them, so a
//! `PerStat` tag sees what an earlier line of the same calculation wrote.
use super::names::{Field, field};
use crate::store::{Sym, Text, Value};

/// One Lua output table. Absent and nil are the same thing.
#[derive(Clone)]
pub(crate) struct Frame {
    slots: Box<[Value]>,
    /// Fields without a constant, sorted
    other: Vec<(Field, Value)>,
}

impl Frame {
    fn empty() -> Frame {
        Frame {
            slots: vec![Value::Nil; field::COUNT].into(),
            other: Vec::new(),
        }
    }
    pub(crate) fn new(entries: &[(Sym, Value)], strings: &[Text]) -> Frame {
        let mut frame = Frame::empty();
        for &(sym, value) in entries {
            frame.set(Field::find(sym, &strings[sym as usize].bytes), value);
        }
        frame
    }
    #[inline]
    pub(crate) fn get(&self, field: Field) -> Value {
        match self.slots.get(field.index()) {
            Some(&value) => value,
            None => self.find(field).map_or(Value::Nil, |i| self.other[i].1),
        }
    }
    fn find(&self, field: Field) -> Result<usize, usize> {
        let key = |entry: &(Field, Value)| entry.0.index();
        self.other.binary_search_by_key(&field.index(), key)
    }
    /// Returns the value before.
    pub(crate) fn set(&mut self, field: Field, value: Value) -> Value {
        if let Some(slot) = self.slots.get_mut(field.index()) {
            return std::mem::replace(slot, value);
        }
        match (self.find(field), value) {
            (Ok(i), Value::Nil) => self.other.remove(i).1,
            (Ok(i), _) => std::mem::replace(&mut self.other[i].1, value),
            (Err(_), Value::Nil) => Value::Nil,
            (Err(i), _) => {
                self.other.insert(i, (field, value));
                Value::Nil
            }
        }
    }
    /// The fields that are not nil
    fn fields(&self) -> impl Iterator<Item = Field> {
        let slots = self.slots.iter().zip(Field::constants());
        let slots = slots.map(|(&value, field)| (field, value));
        let all = slots.chain(self.other.iter().copied());
        all.filter(|(_, value)| !matches!(value, Value::Nil))
            .map(|(field, _)| field)
    }
    /// All fields that are not nil, in index order.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (usize, Value)> {
        let slots = self.slots.iter().copied().enumerate();
        let other = self
            .other
            .iter()
            .map(|&(field, value)| (field.index(), value));
        let set = |(_, value): &(usize, Value)| !matches!(value, Value::Nil);
        slots.chain(other).filter(set)
    }
}

/// The output tables of one candidate: those of the actors, by actor number,
/// then the ones it created, such as output.MainHand.
#[derive(Default)]
pub(crate) struct Frames {
    /// None for an actor without output
    all: Vec<Option<Frame>>,
    actors: usize,
    /// The frames after this one are empty and wait for reuse.
    used: usize,
    /// Values before each write, undone in reverse
    undo: Vec<(u32, Field, Value)>,
}

impl Frames {
    pub(crate) fn new(actors: impl Iterator<Item = Option<Frame>>) -> Frames {
        let all: Vec<_> = actors.collect();
        Frames {
            actors: all.len(),
            used: all.len(),
            all,
            undo: Vec::new(),
        }
    }
    pub(crate) fn reset(&mut self) {
        self.rewind((self.actors, 0));
    }
    /// The current point for `rewind`.
    pub(crate) fn point(&self) -> (usize, usize) {
        (self.used, self.undo.len())
    }
    /// Takes back every write and new table since `point`.
    pub(crate) fn rewind(&mut self, (used, writes): (usize, usize)) {
        for (frame, field, value) in self.undo.drain(writes..).rev() {
            if let Some(frame) = &mut self.all[frame as usize] {
                frame.set(field, value);
            }
        }
        self.used = used;
    }
    /// A new empty table, such as `output.MainHand = { }`.
    pub(crate) fn add(&mut self) -> u32 {
        if self.used == self.all.len() {
            self.all.push(Some(Frame::empty()));
        }
        self.used += 1;
        self.used as u32 - 1
    }
    #[inline]
    pub(crate) fn get(&self, frame: u32) -> Option<&Frame> {
        self.all[frame as usize].as_ref()
    }
    /// False if the actor has no output table.
    pub(crate) fn set(&mut self, frame: u32, field: Field, value: Value) -> bool {
        let Some(table) = &mut self.all[frame as usize] else {
            return false;
        };
        let before = table.set(field, value);
        self.undo.push((frame, field, before));
        true
    }
    /// Removes every field.
    pub(crate) fn clear(&mut self, frame: u32) {
        let fields = |frame: &Frame| frame.fields().collect::<Vec<_>>();
        for field in self.get(frame).map_or(Vec::new(), fields) {
            self.set(frame, field, Value::Nil);
        }
    }
    /// Writes every field of a table to another one.
    pub(crate) fn copy(&mut self, from: u32, to: u32) {
        let fields = |frame: &Frame| frame.fields().collect::<Vec<_>>();
        for field in self.get(from).map_or(Vec::new(), fields) {
            let value = self.get(from).map_or(Value::Nil, |frame| frame.get(field));
            self.set(to, field, value);
        }
    }
    pub(crate) fn used(&self) -> &[Option<Frame>] {
        &self.all[..self.used]
    }
}
