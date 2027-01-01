//! Reads the numbers that src/Modules/NativePerform.lua writes. A list that ends early is a mistake
//! there and panics.
use super::cfg::CfgId;
use super::names::{Field, Name};
use super::query::{Calc, Db};
use crate::store::{NONE, Value};

pub(crate) struct Input<'a> {
    pub(crate) words: std::slice::Iter<'a, u32>,
}
impl<'a> Input<'a> {
    pub(crate) fn new(words: &'a [u32]) -> Self {
        Input {
            words: words.iter(),
        }
    }
    pub(crate) fn word(&mut self) -> u32 {
        *self.words.next().expect("the inputs end early")
    }
    pub(crate) fn at(&mut self) -> usize {
        self.word() as usize
    }
    pub(crate) fn yes(&mut self) -> bool {
        self.word() != 0
    }
    pub(crate) fn opt(&mut self) -> Option<u32> {
        Some(self.word()).filter(|&id| id != NONE)
    }
    pub(crate) fn number(&mut self) -> f64 {
        f64::from_bits(u64::from(self.word()) | u64::from(self.word()) << 32)
    }
    pub(crate) fn value(&mut self) -> Value {
        match self.word() {
            0 => Value::Nil,
            1 => Value::False,
            2 => Value::True,
            3 => Value::Num(self.number()),
            4 => Value::Str(self.word()),
            5 => Value::Ref(self.word()),
            _ => panic!("invalid value"),
        }
    }
    pub(crate) fn many<T>(&mut self, mut read: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.word()).map(|_| read(self)).collect()
    }
    pub(crate) fn maybe<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> Option<T> {
        self.yes().then(|| read(self))
    }
    pub(crate) fn db(&mut self) -> Db {
        Db(self.word())
    }
    pub(crate) fn cfg(&mut self, calc: &Calc) -> CfgId {
        calc.over.cfgs.packed(self.at()).expect("missing cfg")
    }
    pub(crate) fn field(&mut self, calc: &Calc) -> Field {
        let sym = self.word();
        if sym == NONE {
            return Field::NIL;
        }
        Field::find(sym, &calc.view().text(sym).bytes)
    }
    pub(crate) fn name(&mut self, calc: &Calc) -> Name {
        let sym = self.word();
        Name::find(sym, &calc.view().text(sym).bytes)
    }
}
