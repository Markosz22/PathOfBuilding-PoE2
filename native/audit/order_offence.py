"""Checks when the offence files of native/src/calc write. A modifier can read any output, so a query of Rust
has to find the same outputs and new modifiers as the same query of CalcOffence.lua. Runs shadow_offence.lua with a
copy of the crate in native/target/order that notes them at every query. Run from the root after a release build,
with names of fixtures, with --all for those with all made states, or for those of COUNTS as gate.py does. Exit 1 if a
query finds another state, if Lua never asks it, if the numbers are not those of COUNTS, or if a write that is planted
in the wrong place is not reported. With --late, one write after the other reaches its first reader too late, or the
first 4 or 40, and exit 1 if the state does not show it, unless nothing reads it, what is read is never a number, or
KEPT has the reason."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

import shadow_offence
import slots
from mutate_offence import C, D, H, O, Q, R, S, T, U, V, X, SAME, SELECT, with_tries

COPY = Path("native/target/order/native")
LIBRARY = COPY.parent / "target/release/pob_power.dll"
# The least number of queries compared in a fixture of FULL
QUERIED = 950000
# The queries and states of the fixtures that ask the most: both hands, both actors, warcries and boosts
COUNTS = {"DualWield": (1315201, 5485), "Minion": (1281248, 6394), "BoostedSlam": (1309264, 5419)}
END = "Order of offence validated"
# The programs that share the made states of a fixture
PARTS = 4
# (file, code, the code with a write in the wrong place where M is true, a fixture that has to report it, and
# the start of the names of the states where it is tried)
PLANTED = [
    # Too early
    ("offence_speed.rs", "let base = total(self, &enemy)?;", "if M { self.calc.set_out(out, field::ACCURACY, accuracy)?; } {0}", "DualWield", "add "),
    # Too late
    ("offence_speed.rs", "self.calc.set_out(out, field::SPEED, speed)?;\n        let reload = self.skill_data(field::SKILL_RELOAD_TIME)?;",
     "if !M { self.calc.set_out(out, field::SPEED, speed)?; } let reload = self.skill_data(field::SKILL_RELOAD_TIME)?;", "BoostedSlam", "made warcry speed"),
    ("offence_use.rs", "self.set(field::CORRUPTED_BLOOD, blood)?;",
     "if !M { self.set(field::CORRUPTED_BLOOD, blood)?; } let blood = blood; ", "BoostedSlam", "made corrupted blood"),
    # A modifier behind the query that finds it
    ("offence_exert.rs", "self.add(name::AREA_OF_EFFECT, INC, area, sources[1], 0)?;\n            self.area()?;",
     "if M { self.sum(name::AREA_OF_EFFECT)?; } self.add(name::AREA_OF_EFFECT, INC, area, sources[1], 0)?; self.area()?;", "BoostedSlam", "add "),
    # The three parts of O-e
    ("offence_crit.rs", "self.calc.set_out(out, field::CRIT_CHANCE, chance)?;\n        // The cap is asked for while the chance above is the output.\n        let cap = self.calc.override_(mods, None, &[name::CRIT_CHANCE_CAP])?;",
     "if !M { self.calc.set_out(out, field::CRIT_CHANCE, chance)?; } let cap = self.calc.override_(mods, None, &[name::CRIT_CHANCE_CAP])?; self.calc.set_out(out, field::CRIT_CHANCE, chance)?;", "Minion", "add "),
    ("offence_hit.rs", "let lucky = self.lucky(pass, kind, crit)?;", "if M { self.calc.set_out(out, field::ALL_MULT, 1.5)?; } {0}", "Minion", "made hits of the skill"),
    ("offence_hit.rs", "self.set(field::AVERAGE_BURST_HITS, hits)?;", "if !M { self.set(field::AVERAGE_BURST_HITS, hits)?; } else { self.flag_any(name::HAS_SEALS)?; self.set(field::AVERAGE_BURST_HITS, hits)?; }", "DualWield", "add "),
]
QUERIES = {"sum": ("Some(kind)", "names"), "more": ("None", "names"), "flag": ("None", "names"), "override_": ("None", "names"),
           "max": ("None", "names"), "list": ("None", "names"), "tabulate": ("kind", "names"), "has_mod": ("Some(kind)", "names"),
           "sum_signed": ("Some(kind)", "&[name]")}
RUST = """
/// What modifiers could read at each query
pub(crate) mod order {
    use super::{cfg::{CfgId, Stats}, names::{Field, Name, field, name}, query::{Calc, Db}};
    use crate::store::{Sym, Value};
    use std::{cell::RefCell, collections::{BTreeMap, HashMap}};
    /// The written fields of a table by name, with their first and last numbers, and the text of the changes
    #[derive(Default)]
    struct Table { seen: usize, fields: BTreeMap<String, (Field, Option<u64>, Option<u64>)>, text: usize }
    #[derive(Default)]
    struct Log { rows: Vec<(Sym, u32)>, names: Vec<String>, queries: Vec<String>, tables: HashMap<u32, Table>, texts: Vec<String>, ids: HashMap<String, usize> }
    impl Log {
        fn id(&mut self, text: String) -> usize {
            let next = self.texts.len();
            *self.ids.entry(text).or_insert_with_key(|text| { self.texts.push(text.clone()); next })
        }
    }
    thread_local! { static LOG: RefCell<Log> = RefCell::default(); }
    pub(crate) fn forget() { LOG.with_borrow_mut(|log| log.tables.clear()); }
    pub(crate) fn reset() { LOG.with_borrow_mut(|log| *log = Log::default()); }
    pub(crate) fn row(name: Sym, id: u32) { LOG.with_borrow_mut(|log| log.rows.push((name, id))); }
    // What the query finds
    fn seen(_: u32) -> bool { true }
    fn read(_: u32, _: usize, now: Value) -> Value { now }
    const KEEPS: bool = true;
    pub(crate) fn hash(mut own: i32, bytes: &[u8]) -> i32 {
        for byte in bytes { own = (own ^ i32::from(*byte)).wrapping_mul(403); }
        own
    }
    pub(crate) fn query(calc: &Calc, method: &str, kind: Option<Sym>, db: Db, cfg: Option<CfgId>, names: &[Name]) {
        let view = calc.view();
        let text = |sym: Sym| String::from_utf8_lossy(&view.text(sym).bytes).into_owned();
        let mut list: Vec<_> = names.iter().map(|name| if name.index() == u32::MAX as usize { "nil".into() } else { name::texts().all.get(name.index()).map_or_else(|| text(calc.binding.name(*name)), |text| text.as_str().to_owned()) }).collect();
        list.sort();
        let mut out = format!("{method} {} {}", kind.map_or(String::new(), text), list.join("+"));
        let stats = cfg.and_then(|cfg| match calc.over.cfgs.get(cfg).skill_stats { Some(Stats::Frame(id)) => Some(id), _ => None });
        LOG.with_borrow_mut(|log| {
            for frame in [stats, calc.base.stores[db.0 as usize].actor] {
                let id = match frame { Some(frame) => table(log, calc, frame, &text), None => log.id(String::new()) };
                out.push_str(&format!("\\t{id}"));
            }
            out.push('\\t');
            for at in log.names.len()..log.rows.len() { log.names.push(text(log.rows[at].0)); }
            let mut rows: Vec<_> = log.rows.iter().zip(&log.names).filter(|((_, id), _)| seen(*id)).map(|(_, name)| name.as_str())
                .filter(|row| list.iter().any(|own| own == row) || row.starts_with("Multiplier:") || row.starts_with("Condition:")).collect();
            rows.sort();
            out.push_str(&rows.join(" "));
            log.queries.push(out);
        });
    }
    /// The number of the text with the fields that differ from the entry
    fn table(log: &mut Log, calc: &Calc, frame: u32, text: &impl Fn(Sym) -> String) -> usize {
        let number = |value| match value { Value::Num(x) => Some(f64::to_bits(x)), _ => None };
        let mut own = log.tables.remove(&frame).unwrap_or_default();
        // A late write shows itself to some queries only.
        if !KEEPS { own = Table::default(); }
        let (seen, written) = calc.over.frames.written(frame, own.seen);
        let first = own.seen == 0;
        own.seen = seen;
        for (at, before) in &written {
            let name = field::texts().all.get(at.index()).map_or_else(|| text((at.index() - field::COUNT) as Sym), |text| text.as_str().to_owned());
            let now = calc.over.frames.get(frame).map_or(Value::Nil, |own| own.get(*at));
            let now = number(read(frame, at.index(), now));
            own.fields.entry(name).or_insert((*at, number(*before), None)).2 = now;
        }
        if first || !written.is_empty() {
            let mut out = String::new();
            for (name, (_, before, now)) in &own.fields {
                if now != before {
                    out.push_str(&match now { Some(bits) => format!("{name}={bits:016x} "), None => format!("{name}=nil ") });
                }
            }
            own.text = log.id(out);
        }
        let id = own.text;
        log.tables.insert(frame, own);
        id
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pob_offence_order(size: *mut usize) -> *const u8 {
        thread_local! { static TEXT: RefCell<String> = RefCell::default(); }
        TEXT.with_borrow_mut(|text| {
            *text = LOG.with_borrow(|log| format!("{}\n\n{}", log.texts.join("\n"), log.queries.join("\n")));
            unsafe { *size = text.len() };
            text.as_ptr()
        })
    }
}
"""
# (file, code, the code with the hook), each once
HOOKS = [
    ("output.rs", "self.rewind((self.actors, 0));", "crate::calc::order::reset(); {0}"),
    ("output.rs", "    pub(crate) fn reset(&mut self) {",
     "    /// The number of writes, and the fields written since the first `from` of them, with the values before\n"
     "    pub(crate) fn written(&self, frame: u32, from: usize) -> (usize, Vec<(Field, Value)>) {\n"
     "        let own = self.undo[from..].iter().filter(|(at, ..)| *at == frame);\n"
     "        (self.undo.len(), own.map(|&(_, field, value)| (field, value)).collect())\n"
     "    }\n{0}"),
    ("output.rs", "for (frame, field, value) in self.undo.drain(writes..).rev() {", "crate::calc::order::forget(); {0}"),
    ("query.rs", "Ok(self.over.write_row(self.base, db.0, row, replaces)?)",
     "let id = self.over.write_row(self.base, db.0, row, replaces)?; crate::calc::order::row(name, id); Ok(id)"),
]
# In shadow_offence.lua: behind the head, and behind the successful run of a probe
LUA_RUN = "\tif why then return refuse(ctx, why) end\n\tfor i, name in ipairs(BRANCHES) do"
LUA_ENTER = "\tlocal result = own.offence(env, actor, skill, ...)"
LUA = r"""
ffi.cdef("const char *pob_offence_order(size_t *);")
local order = { queries = {}, seen = 0 }
stats.orders = 0
do
	local depth = 0
	local bits = ffi.new("union { double x; uint32_t half[2]; }")
	local function show(value)
		if type(value) ~= "number" then return "nil" end
		bits.x = value
		return bit.tohex(bits.half[1]) .. bit.tohex(bits.half[0])
	end
	-- A number for each text, so that a state is short. The empty one has the first.
	local texts, ids = { "" }, { [""] = 1 }
	local function numberOf(own)
		if not ids[own] then texts[#texts + 1] = own ids[own] = #texts end
		return ids[own]
	end
	-- The numbers of an output table that differ from those at the entry, sorted
	local function changed(t)
		if not t then return 1 end
		local own = order.tables[t]
		if not own then
			local output = order.output
			own = { entry = (t == output.MainHand or t == output.OffHand) and not order.hands[t] and {} or shallow(t), last = {}, text = 1, keys = {} }
			if next(own.entry) then own.last = shallow(own.entry) end
			own.count = 0
			for _ in pairs(own.last) do own.count = own.count + 1 end
			order.tables[t] = own
		end
		local touched
		local count = 0
		for key, value in pairs(t) do
			count = count + 1
			if own.last[key] ~= value then
				if own.last[key] == nil then own.count = own.count + 1 end
				own.last[key], own.keys[key], touched = value, true, true
			end
		end
		if own.count ~= count then
			for key in pairs(own.last) do if t[key] == nil then own.last[key], own.keys[key], touched = nil, true, true end end
			own.count = count
		end
		if touched then
			local list = {}
			for key in pairs(own.keys) do
				local now = show(own.last[key])
				if type(key) == "string" and now ~= show(own.entry[key]) then list[#list + 1] = key .. "=" .. now .. " " end
			end
			table.sort(list)
			own.text = numberOf(table.concat(list))
		end
		return own.text
	end
	local function note(method, kind, store, cfg, ...)
		local names = { ... }
		for i = 1, select("#", ...) do names[i] = names[i] or "nil" end
		table.sort(names)
		local rows, own = {}, {}
		for _, name in ipairs(names) do own[name] = true end
		for _, name in ipairs(order.rows) do
			if own[name] or name:find("^Multiplier:") or name:find("^Condition:") then rows[#rows + 1] = name end
		end
		table.sort(rows)
		local key = method .. " " .. (kind or "") .. " " .. table.concat(names, "+")
		local state = changed(cfg and cfg.skillStats) .. "\t" .. changed(store.actor and store.actor.output) .. "\t" .. table.concat(rows, " ")
		order.queries[key] = order.queries[key] or {}
		order.queries[key][state] = true
	end
	local classes = common.classes
	local function wrap(name, method, kinded)
		for _, class in pairs({ classes.ModStore, classes.ModList, classes.ModDB }) do
			local real = rawget(class, name)
			if real then
				class[name] = function(self, a, b, ...)
					if not order.on or depth > 0 then return real(self, a, b, ...) end
					if kinded then note(method, a, self, b, ...) else note(method, nil, self, a, b, ...) end
					depth = depth + 1
					local function done(...) depth = depth - 1 return ... end
					return done(real(self, a, b, ...))
				end
			end
		end
	end
	wrap("Sum", "sum", true) wrap("Tabulate", "tabulate", true) wrap("HasMod", "has_mod", true)
	wrap("SumPositiveValues", "sum_signed", true) wrap("SumNegativeValues", "sum_signed", true)
	wrap("More", "more") wrap("Flag", "flag") wrap("Override", "override_") wrap("Max", "max") wrap("List", "list")
	-- NewMod and ReplaceMod end in these, and the leech of a converted type calls them itself. A list hands on
	-- what it cannot replace. Only the stores of the call count, not one that Lua fills for itself.
	local adding = false
	for _, name in ipairs({ "AddMod", "ReplaceModInternal" }) do
		for _, class in pairs({ classes.ModStore, classes.ModList, classes.ModDB }) do
			local real = rawget(class, name)
			if real then
				class[name] = function(self, own, ...)
					if adding or not order.on or depth > 0 or not order.stores[self] then return real(self, own, ...) end
					adding = true
					local replaced = real(self, own, ...)
					adding = false
					if name == "AddMod" or replaced then order.rows[#order.rows + 1] = own.name end
					return replaced
				end
			end
		end
	end
	function order.start(ctx, actor)
		order.stores = {}
		for _, store in ipairs({ ctx.skill.skillModList, actor.modDB, actor.enemy.modDB }) do
			while store do order.stores[store], store = true, store.parent end
		end
		order.queries, order.rows, order.tables, order.output, order.hands = {}, {}, {}, actor.output, {}
		for _, hand in ipairs({ actor.output.MainHand or false, actor.output.OffHand or false }) do if hand then order.hands[hand] = true end end
		order.on = true
		changed(actor.output)
	end
	local function without(a, b)
		local left = {}
		for word in a:gmatch("%S+") do if not (" " .. b):find(" " .. word .. " ", 1, true) then left[#left + 1] = word end end
		return table.concat(left, " ")
	end
	-- Each kind of difference counts once as a difference, with the first state that shows it
	local found = {}
	local function report(key, why)
		-- A planted write counts on its own.
		if trap then return differs("ORDER " .. key .. ": " .. why) end
		if found[key] then return end
		found[key] = true
		out[#out + 1] = "order\t" .. (label .. "\t" .. key .. "\t" .. why):gsub("\n", " ")
		differs("ORDER " .. key .. ": " .. why)
	end
	local function written(state)
		local a, b, rows = state:match("^(%d+)\t(%d+)\t(.*)$")
		return texts[tonumber(a)] .. " \t " .. texts[tonumber(b)] .. " \t " .. rows .. " "
	end
	function order.check()
		local all = text(lib.pob_offence_order(length))
		local theirs = {}
		-- The texts of Rust, up to two ends of a line, then the queries
		local last = assert(all:find("\n\n", 1, true) or all == "\n\n" and 1)
		for own in (all:sub(1, last)):gmatch("([^\n]*)\n") do theirs[tostring(#theirs)] = numberOf(own) theirs[#theirs + 1] = true end
		for key, a, b, rows in all:sub(last + 2):gmatch("([^\t\n]*)\t(%d+)\t(%d+)\t([^\n]*)") do
			local state = theirs[a] .. "\t" .. theirs[b] .. "\t" .. rows
			local own = order.queries[key]
			if not trap then stats.orders = stats.orders + 1 end
			if not own then
				report(key, "Lua does not ask")
			elseif not own[state] then
				local best
				local mine = written(state)
				for theirs in pairs(own) do
					theirs = written(theirs)
					local why = "Rust has " .. without(mine, theirs) .. ", Lua has " .. without(theirs, mine)
					if not best or #why < #best then best = why end
				end
				report(key .. " " .. best:gsub("=%w+", ""), best)
			end
		end
	end
end
"""


# Each write comes behind its first reader. For an output or a condition of skillCond, that is the next query
# whose store or cfg belongs to it: an output of the actor of the store, or the skillStats or skillCond of the
# cfg. For a modifier, it is the next query of its name on its store or on one below. No query can read skillData,
# skillFlags and the source of a pass, so there it is the next direct read. A modifier that reads a text or a
# boolean raises, so no state can show a late write of one ("never a number").
LATE = """
pub(crate) mod late {
    use super::names::{Name, name};
    use super::{cfg::{CfgId, Stats}, query::{Calc, Db}};
    use crate::store::Value;
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::sync::{Mutex, RwLock};
    #[derive(Clone, Copy)]
    enum Write {
        /// The table, the field and the value before
        Output(u32, usize, Value),
        Direct(u32, usize, Value),
        Condition(u32, u32, Value),
        /// A condition of a store
        Stored(u32, u32, Value),
        /// The store, the name, the row and the one that it replaced
        Row(u32, u32, u32, Option<u32>),
    }
    thread_local! {
        static WRITE: Cell<Option<Write>> = const { Cell::new(None) };
        /// How many queries could read it, with the one that runs, and whether that one can
        static READS: Cell<u32> = const { Cell::new(0) };
        static NOW: Cell<bool> = const { Cell::new(false) };
        /// Whether a reader got a late value since the last call of pob_offence_late_touched
        static TOUCHED: Cell<bool> = const { Cell::new(false) };
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pob_offence_late_touched() -> bool { TOUCHED.take() }
    fn touch<T>(late: T) -> T { TOUCHED.set(true); late }
    // The write that is late, by its file and line, and whether only direct reads can read it, or none
    static SITE: RwLock<Option<(String, u32, bool, u32)>> = RwLock::new(None);
    // Where the writes ran since the last call of pob_offence_late_sites
    static SITES: Mutex<BTreeSet<(usize, u32, &'static str)>> = Mutex::new(BTreeSet::new());
    #[unsafe(no_mangle)]
    pub extern "C" fn pob_offence_late_sites(size: *mut usize) -> *const u8 {
        let sites = std::mem::take(&mut *SITES.lock().unwrap());
        let file = |path: &str| path.rsplit(['/', '\\\\']).next().unwrap_or_default().to_owned();
        let text: Vec<_> = sites.into_iter().map(|(_, line, path)| format!("{}:{line}", file(path))).collect();
        let text = text.join(",");
        unsafe { *size = text.len() };
        text.leak().as_ptr()
    }
    // What the query behind the write asked for
    static NEXT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    fn set(write: Write) {
        clear();
        log("written".into());
        if !matches!(write, Write::Output(..)) { log("number".into()); }
        WRITE.set(Some(write));
    }
    /// # Safety
    /// `file` is a C string.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn pob_offence_late(file: *const std::ffi::c_char, line: u32, direct: bool, readers: u32) {
        let file = unsafe { std::ffi::CStr::from_ptr(file) }.to_string_lossy().into_owned();
        *SITE.write().unwrap() = (line > 0).then_some((file, line, direct, readers));
        clear();
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pob_offence_late_next(size: *mut usize) -> *const u8 {
        let next = std::mem::take(&mut *NEXT.lock().unwrap());
        let text = next.into_iter().collect::<Vec<_>>().join(",");
        unsafe { *size = text.len() };
        text.leak().as_ptr()
    }
    pub(crate) fn clear() {
        WRITE.set(None);
        READS.set(0);
        NOW.set(false);
    }
    fn log(text: String) { NEXT.lock().unwrap().insert(text); }
    pub(crate) fn query(calc: &Calc, db: Db, cfg: Option<CfgId>, names: &[Name]) {
        let Some(write) = WRITE.get() else { return };
        NOW.set(false);
        let readers = SITE.read().unwrap().as_ref().map_or(1, |site| site.3);
        if READS.get() == readers { return clear(); }
        let cfg = cfg.map(|cfg| calc.over.cfgs.get(cfg));
        let reads = match write {
            Write::Output(frame, ..) => {
                calc.base.stores[db.0 as usize].actor == Some(frame)
                    || cfg.is_some_and(|cfg| matches!(cfg.skill_stats, Some(Stats::Frame(stats)) if stats == frame))
            }
            Write::Condition(..) => cfg.is_some_and(|cfg| cfg.skill_cond.is_some()),
            Write::Direct(..) => false,
            Write::Stored(store, ..) => std::iter::successors(Some(db.0), |at| calc.base.stores[*at as usize].parent).any(|at| at == store),
            Write::Row(store, name, ..) => {
                let mut below = std::iter::successors(Some(db.0), |at| calc.base.stores[*at as usize].parent);
                below.any(|at| at == store) && (names.iter().any(|own| calc.binding.name(*own) == name)
                    // A tag of any modifier can read it.
                    || [&b"Multiplier:"[..], b"Condition:"].iter().any(|start| calc.view().text(name).bytes.starts_with(start)))
            }
        };
        if reads {
            READS.set(READS.get() + 1);
            NOW.set(true);
            let text = |name: &Name| name::texts().all.get(name.index()).map_or("nil", |text| text.as_str());
            log(names.iter().map(text).collect::<Vec<_>>().join("+"));
        }
    }
    pub(crate) fn is_site(at: &std::panic::Location<'static>) -> bool {
        SITES.lock().unwrap().insert((at.file().as_ptr() as usize, at.line(), at.file()));
        matches!(&*SITE.read().unwrap(), Some((file, line, ..)) if at.line() == *line && at.file().ends_with(file.as_str()))
    }
    pub(crate) fn write(at: &std::panic::Location<'static>, frame: u32, field: usize, before: Value, now: Value) {
        let own = is_site(at);
        let same = matches!(WRITE.get(), Some(Write::Output(a, b, _) | Write::Direct(a, b, _)) if (a, b) == (frame, field));
        if own || same { clear(); }
        if !own { return; }
        let direct = matches!(&*SITE.read().unwrap(), Some((.., true, _)));
        if matches!(now, Value::Num(_)) { log("number".into()); }
        set(if direct { Write::Direct(frame, field, before) } else { Write::Output(frame, field, before) });
    }
    pub(crate) fn read(frame: u32, field: usize, now: Value) -> Value {
        match WRITE.get() {
            Some(Write::Output(a, b, before)) if (a, b) == (frame, field) && NOW.get() => touch(before),
            _ => now,
        }
    }
    pub(crate) fn direct(frame: u32, field: usize, now: Value) -> Value {
        match WRITE.get() {
            Some(Write::Direct(a, b, before)) if (a, b) == (frame, field) => {
                clear();
                log("a direct read".into());
                touch(before)
            }
            _ => now,
        }
    }
    pub(crate) fn row(at: &std::panic::Location<'static>, store: u32, name: u32, row: u32, old: Option<u32>) {
        if is_site(at) { set(Write::Row(store, name, row, old)); }
    }
    /// The row that a query sees in this place, if any
    pub(crate) fn seen(row: u32) -> Option<u32> {
        match WRITE.get() {
            Some(Write::Row(_, _, own, old)) if own == row && NOW.get() => touch(old),
            _ => Some(row),
        }
    }
    pub(crate) fn set_condition(at: &std::panic::Location<'static>, table: u32, sym: u32, before: Value) {
        if is_site(at) { set(Write::Condition(table, sym, before)); }
    }
    pub(crate) fn store_condition(at: &std::panic::Location<'static>, store: u32, sym: u32, before: Value) {
        if is_site(at) { set(Write::Stored(store, sym, before)); }
    }
    pub(crate) fn stored(store: u32, sym: u32, now: Value) -> Value {
        match WRITE.get() {
            Some(Write::Stored(a, b, before)) if (a, b) == (store, sym) && NOW.get() => touch(before),
            _ => now,
        }
    }
    pub(crate) fn condition(table: u32, sym: u32, now: Value) -> Value {
        match WRITE.get() {
            Some(Write::Condition(a, b, before)) if (a, b) == (table, sym) && NOW.get() => touch(before),
            _ => now,
        }
    }
}
"""
# (file, code, the code with the hook), each once
LATE_HOOKS = [
    (Q, "pub(crate) fn set_out(", "#[track_caller] {0}"),
    (Q, "if self.over.frames.set(frame.0, field, value.into()) {",
     "let value: Value = value.into(); let before = self.over.frames.get(frame.0).map_or(Value::Nil, |f| f.get(field)); "
     "crate::calc::late::write(std::panic::Location::caller(), frame.0, field.index(), before, value); {0}"),
    (Q, "Ok(output.get(field))", "Ok(crate::calc::late::direct(frame.0, field.index(), output.get(field)))"),
    (Q, "pub(crate) fn new_mod(", "#[track_caller] {0}"),
    (Q, "pub(crate) fn replace_mod(", "#[track_caller] {0}"),
    (Q, "fn write(&mut self, db: Db, new: Mod, replaces: bool)", "#[track_caller] {0}"),
    # With the hook of HOOKS
    (Q, "let id = self.over.write_row(self.base, db.0, row, replaces)?;",
     "let own = crate::calc::late::is_site(std::panic::Location::caller()); "
     "let rows = |calc: &Self| { let mut rows = Vec::new(); let mut at = Some(db.0).filter(|_| own); while let Some(store) = at { "
     "rows.extend_from_slice(calc.view().rows(store, name)); at = calc.base.stores[store as usize].parent; } rows }; let old = rows(self); "
     "{0} let new = rows(self); let old = old.into_iter().find(|row| !new.contains(row)); "
     "crate::calc::late::row(std::panic::Location::caller(), db.0, name, id, old);"),
    (Q, "pub(crate) fn set_condition(", "#[track_caller] {0}"),
    (Q, "let sym = written(self.binding.condition(condition).sym)?;\n        Ok(self\n",
     "let sym = written(self.binding.condition(condition).sym)?; let before = self.view().condition(db.0, sym)?; "
     "crate::calc::late::store_condition(std::panic::Location::caller(), db.0, sym, before);\n        Ok(self\n"),
    (S, "let value = self.view.condition(store, var.sym)?;", "{0} let value = crate::calc::late::stored(store, var.sym, value);"),
    (O, "pub(crate) fn add(", "#[track_caller] {0}"),
    (O, "pub(crate) fn set_data(", "#[track_caller] {0}"),
    (O, "pub(crate) fn set_flag(", "#[track_caller] {0}"),
    (S, "fn accepts(&self, id: u32, kind: Option<Sym>, filter: Filter) -> Eval<Option<&'a Row>> {",
     "{0} let Some(id) = crate::calc::late::seen(id) else { return Ok(None) };"),
    (S, "fn value(&mut self, ctx: u32, store: u32, id: u32, limits: &mut Limits) -> Eval<Value> {",
     "{0} let id = crate::calc::late::seen(id).unwrap_or(id);"),
    ("cfg.rs", "pub(crate) fn set_condition(", "#[track_caller] {0}"),
    ("cfg.rs", "self.conds[id].own.set(sym, value);",
     "crate::calc::late::set_condition(std::panic::Location::caller(), table.0, sym, self.condition(table, sym)); {0}"),
    ("cfg.rs", "pub(crate) fn condition(&self, table: CondId, sym: Sym) -> Value {",
     "pub(crate) fn condition(&self, table: CondId, sym: Sym) -> Value { crate::calc::late::condition(table.0, sym, self.condition_now(table, sym)) } fn condition_now(&self, table: CondId, sym: Sym) -> Value {"),
    ("output.rs", "self.rewind((self.actors, 0));", "crate::calc::late::clear(); {0}"),
    (O, "pub(crate) fn set(&mut self, field: Field, value: impl Into<Value>) -> Step {", "#[track_caller] {0}"),
    (U, "fn set_text(&mut self,", "#[track_caller] {0}"),
    (S, "let value = output.map_or(Value::Nil, |output| output.get(stat.field));",
     "{0} let value = crate::calc::late::read(actor, stat.field.index(), value);"),
    ("cfg.rs", "Stats::Frame(id) => frames.get(*id).map_or(Value::Nil, |f| f.get(stat.field)),",
     "Stats::Frame(id) => crate::calc::late::read(*id, stat.field.index(), frames.get(*id).map_or(Value::Nil, |f| f.get(stat.field))),"),
]
# Every way of Calc to ask modifiers, with the names that it asks for
LATE_QUERIES = {"sum": "names", "more": "names", "flag": "names", "override_": "names", "max": "names", "list": "names",
                "tabulate": "names", "has_mod": "names", "sum_signed": "&[name]", "get_condition": "&[]", "get_multiplier": "&[]", "get_stat": "&[]"}
# What a line writes, by its start. The first one that fits counts.
WRITES = [("data", r"\.set_data\("), ("flag", r"\.set_flag\("), ("source", r"\.set_out\((?:source|pass\.source),"),
          ("mod", r"\.(?:add|new_mod|replace_mod)\("), ("cond", r"\.set_condition\("), ("output", r"\.set_out\(|\bself\.set(?:_text)?\(")]
# The bodies of the methods of Offence, whose callers count
BODIES = ("self.place.output, field, value)", "self.place.data, field, value)", "self.place.flags, field, value)",
          "self.set(field, text)", "self.calc.new_mod(self.place.mods, new).map(drop) } /// The modifiers of a")


# In order: what the queries of a late write find, and in shadow_offence.lua the write, before the first candidate, and its readers
FOUND = "    fn seen(_: u32) -> bool { true }\n    fn read(_: u32, _: usize, now: Value) -> Value { now }\n    const KEEPS: bool = true;\n"
LATE_FOUND = "    use super::late::read;\n    fn seen(row: u32) -> bool { super::late::seen(row).is_some() }\n    const KEEPS: bool = false;\n"
# In place of the functions of mutate_offence.py: a try is a write that is late for its first readers.
LATE_TRIES = r"""
ffi.cdef("void pob_offence_late(const char *, uint32_t, bool, uint32_t); const char *pob_offence_late_next(size_t *); const char *pob_offence_late_sites(size_t *); bool pob_offence_late_touched();")
do
	local size, sites, numbers, readers, count = ffi.new("size_t[1]"), {}, {}, {}, {}
	local now, other
	for number, file, line, direct in (os.getenv("POB_LATE") or ""):gmatch("(%d+)=([^:]+):(%d+):(%d)") do
		number = tonumber(number)
		sites[number], numbers[file .. ":" .. line], readers[number] = { file, tonumber(line), direct == "1" }, number, {}
	end
	local function list(call) return ffi.string(call(size), size[0]) end
	function tries.start()
		if not tries.any then return end
		list(lib.pob_offence_late_sites)
		tries.before, count = stats.differences, {}
	end
	function tries.reached()
		local found = {}
		for site in list(lib.pob_offence_late_sites):gmatch("[^,]+") do
			local number = numbers[site]
			if number and tries.left[number] then found[#found + 1] = number end
		end
		table.sort(found)
		return found
	end
	function tries.select(number)
		local file, line, direct = unpack(sites[number] or { "", 0, false })
		count[number] = count[number] or 1
		-- What a comparison read belongs to the write before.
		list(lib.pob_offence_late_next)
		lib.pob_offence_late_touched()
		lib.pob_offence_late(file, line, direct, count[number])
		now = number
		if number ~= 0 then other = nil end
	end
	-- A write that nothing read leaves the state as it was.
	function tries.shows()
		if now == 0 then return true end
		for reader in list(lib.pob_offence_late_next):gmatch("[^,]+") do
			readers[now][reader] = true
			other = other or reader ~= "written" and reader ~= "number"
		end
		return lib.pob_offence_late_touched()
	end
	-- Without a first reader there are no others.
	function tries.more(number)
		count[number] = other and ({ 4, 40, [4] = 40 })[count[number]] or nil
		return count[number]
	end
	function tries.done()
		for number, own in pairs(readers) do
			local names = {}
			for reader in pairs(own) do names[#names + 1] = reader end
			table.sort(names)
			io.stdout:write(("late\t%d\t%s\n"):format(number, table.concat(names, ",")))
		end
		io.stdout:flush()
	end
end
"""
# In place of a function of mutate_offence.py: a try is a planted write, which the queries have to show in the
# states that PLANTED names. The state itself does not count.
ORDER_TRIES = r"""
do
	local where = {}
	for number, name in (os.getenv("POB_ORDER_WHERE") or ""):gmatch("(%d+)=([^;]+)") do where[tonumber(number)] = name end
	local reached = tries.reached
	function tries.reached()
		local list = {}
		for _, number in ipairs(reached()) do
			if label:sub(1, #where[number]) == where[number] then list[#list + 1] = number end
		end
		return list
	end
	function tries.order() order.check() return true end
end
"""
# In shadow_offence.lua: the made states of one of several programs. The first one has the candidates, and all
# states with planted faults. The others need one candidate, which does not count.
PART = """
local orderPart, orderParts = (os.getenv("POB_ORDER_PART") or "1/1"):match("^(%d+)/(%d+)$")
orderPart, orderParts = tonumber(orderPart), tonumber(orderParts)
-- By the place among the sorted names, because pairs made some of the list
local function ownStates(cases)
	local names, own = {}, {}
	for i, case in ipairs(cases) do names[i] = case.name .. "\t" .. (case.part or 1) end
	table.sort(names)
	for i, name in ipairs(names) do
		assert(name ~= names[i - 1], "two states have one name")
		own[name] = i % orderParts == orderPart - 1
	end
	return function(case)
		if case.planted or case.misses then return orderPart == 1 end
		return own[case.name .. "\t" .. (case.part or 1)]
	end
end
"""
PART_EDITS = [
    ("for i = 1, math.min(limit, few or limit, #list) do", "for i = 1, math.min(limit, few or limit, #list, orderPart > 1 and 1 or limit) do"),
    ("\tlocal before = results()\n", "{0}\tlocal ownState = ownStates(cases)\n\tif orderPart > 1 then stats.orders, stats.compared = 0, 0 end\n"),
    ("\t\tif wanted and not cases[i].name:find(wanted, 1, true) or ", "\t\tif not ownState(cases[i]) or wanted and not cases[i].name:find(wanted, 1, true) or "),
    # The repeated run of a try
    ("\tstats.compared = stats.compared + 1\n", "\tif not trap then stats.compared = stats.compared + 1 end\n"),
    ("\tmaking = false\n\t-- Every fault was planted", "\tlocal orders, compared = stats.orders, stats.compared\n{0}"),
    ("if not caughtFaults[name] and not wanted", "if orderPart == 1 and not caughtFaults[name] and not wanted"),
    ("\tif results() ~= before then differs(\"a made state left something behind\") end\n", "{0}\tif orderPart > 1 then stats.orders, stats.compared = orders, compared end\n"),
]
LATE_CASE = """		local fine
		stats.tried, stats.cases = (stats.tried or 0) + 1, #cases
		if tries.any and not (case.refuses or case.raises or case.misses or case.planted) then
			for _, part in ipairs({ #SECTIONS, HEAD }) do
				local whole = { name = case.name .. (part == HEAD and " with the head" or " to the end"), part = part, change = case.change }
				fine = attemptLate(whole, "repeats") or fine
			end
		end
		local live, entry
		if not fine then live, entry = attempt(case) end
"""
# In this order until one of them shows the late write
LATE_FIXTURES = ["Fireball", "DualWield", "TotemTrap", "BoostedSlam"]

# Writes that no state can show late: the start of their text, which one write has, and the reason.
# They are redundant, so the state comparison does not notice either if one of them is missing.
KEPT = {
    ("offence_exert.rs", "self.set(field::AILMENT_WARCRY_EFFECT, effect)"):
        "writes the 1 that the start of the pass wrote, since the only other factor is of Rallying Cry, which is refused",
    ("offence_exert.rs", "self.calc.set_out(pass.output, field, 1.0) }"):
        "writes the 1 that the start of the pass wrote",
}


def late_sites(crate):
    """Every write in the ported sections, as file:line, with its kind and its text"""
    sites = []
    for file in (O, U, D, X, V, R, T, H):
        lines = (crate / "src/calc" / file).read_text(encoding="utf-8").split("\n")
        for number, line in enumerate(lines, 1):
            kind = next((kind for kind, start in WRITES if re.search(start, line)), None)
            text = " ".join(part.strip() for part in lines[number - 1:number + 5])
            if kind and not line.strip().startswith("//") and not any(body in text[:140] for body in BODIES):
                sites.append((f"{file}:{number}", kind, text[:80]))
    return sites


def build(late=False):
    shutil.rmtree(COPY, ignore_errors=True)
    shutil.copytree("native", COPY, ignore=lambda folder, names: [name for name in names if name in ("target", "fixtures", "shadow-fixtures")])

    def edit(path, changes):
        text = path.read_text(encoding="utf-8")
        for code, hook in changes:
            if text.count(code) != 1:
                raise SystemExit(f"{path.name}: the code occurs {text.count(code)} times: {code}")
            text = text.replace(code, hook.replace("{0}", code))
        path.write_text(text, encoding="utf-8")

    for file, code, hook in HOOKS:
        edit(COPY / "src/calc" / file, [(code, hook)])
    # The lines of the writes stay as they are.
    for number, (file, code, hook, *_) in enumerate(PLANTED[:0] if late else PLANTED, 1):
        edit(COPY / "src/calc" / file, [(code, re.sub(r"\bM\b", f"crate::calc::mutant({number})", hook))])
    path = COPY / "src/calc/query.rs"
    text = path.read_text(encoding="utf-8")
    for name, (kind, names) in QUERIES.items():
        text, count = re.subn(rf"(\n    (?:pub\(crate\) )?fn {name}\([^{{}}]*?\{{)", rf'\1 crate::calc::order::query(self, "{name}", {kind}, db, cfg, {names});', text)
        if count != 1:
            raise SystemExit(f"{count} queries {name}")
    path.write_text(text, encoding="utf-8")
    path = COPY / "src/calc/mod.rs"
    path.write_text(path.read_text(encoding="utf-8") + RUST + SELECT, encoding="utf-8")
    path = COPY / "src/calc" / C
    path.write_text(path.read_text(encoding="utf-8") + SAME, encoding="utf-8")
    path = COPY / "audit/shadow_offence.lua"
    path.write_text("local PLANTED = 0 " + with_tries(path.read_text(encoding="utf-8")), encoding="utf-8")
    if late:
        for file, code, hook in LATE_HOOKS:
            edit(COPY / "src/calc" / file, [(code, hook)])
        path = COPY / "src/calc/query.rs"
        text = path.read_text(encoding="utf-8")
        for name, names in LATE_QUERIES.items():
            text, count = re.subn(rf"(\n    (?:pub\(crate\) )?fn {name}\([^{{}}]*?\{{)", rf"\1 crate::calc::late::query(self, db, cfg, {names});", text)
            if count != 1:
                raise SystemExit(f"late write: {count} queries {name}")
        path.write_text(text, encoding="utf-8")
        edit(COPY / "src/calc/mod.rs", [(FOUND, LATE_FOUND), ("pub(crate) mod order {", LATE + "\n{0}")])
        edit(COPY / "audit/shadow_offence.lua", [
            ("function tries.probe(", LATE_TRIES + "{0}"),
            ("stats.part = tonumber(latePart) or 0", "if tries.any then tries.done() end\n{0}"),
            ("\t\tlocal live, entry = attempt(case)\n\t\tif gather and live", LATE_CASE + "\t\tif late and live"),
        ])
    else:
        edit(COPY / "audit/shadow_offence.lua", [
            ("\tif not tries.any or sink then return end\n\tlocal name = at.name", "\tif base or results then return end\n{0}"),
            ("\tif not next(tries.left) then os.exit(0) end\n", "\ttries.any = next(tries.left) ~= nil\n"),
            *PART_EDITS,
        ])
    # The checks of the state stay, so that a query is compared for equal states only.
    edit(COPY / "audit/shadow_offence.lua", [
        ("calcs.offence = function(env, actor, skill, ...)", LUA + ("" if late else ORDER_TRIES + PART) + "{0}"),
        (LUA_ENTER, "\torder.start(current, actor)\n{0}\n\torder.on = false"),
        (LUA_RUN, "\tif why then return refuse(ctx, why) end\n\torderCheck(part)\n\tfor i, name in ipairs(BRANCHES) do"),
        ("-- Compares the state at the end of a section. part is nil when calcs.offence returned.", "local orderCheck\n{0}"),
        ("local index\nfor i, stat in ipairs(data.powerStatList)", "{0}"),
    ])
    edit(COPY / "audit/shadow_offence.lua", [
        ("local add, remove, paths, granted = {}, {}, {}, {}", "function orderCheck(part, head)\n\torder.on = false\n\tif head == nil then order.check() end\n\torder.on = not head and not making and part and part < #SECTIONS\nend\n{0}"),
        # The queries of the head are not those of a section.
        ("\tlocal undo, passList = remember(ctx), ...", "\torderCheck(part, true)\n{0}"),
        ("\tundo()\n\tif stats[", "\tundo()\n\torderCheck(part, false)\n\tif stats["),
    ])
    if late:
        # Every late write counts, also one that the same query shows as another one.
        edit(COPY / "audit/shadow_offence.lua", [
            ("\t\tif found[key] then return end\n\t\tfound[key] = true\n", ""),
            ("\tfunction order.check()\n", "\tfunction tries.order() order.check() return trap[1] end\n{0}"),
        ])
    done = subprocess.run(["cargo", "build", "--locked", "--release", "--quiet", "--manifest-path", str(COPY / "Cargo.toml"),
                           "--target-dir", str(COPY.parent / "target")], capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(done.stderr[-6000:])


def run(name, part=1, late=()):
    path = next(path for folder in ("fixtures", "shadow-fixtures") for path in Path("native/audit", folder).glob(name + ".xml"))
    env = dict(os.environ, POB_SNAPSHOT_SHADOW="1", POB_SHADOW_LUA_CALCS="1", POB_OFFENCE_DLL=str(LIBRARY.resolve()),
               POB_TRY=",".join(str(number) for number, _ in late), POB_LATE=";".join(f"{number}={site}" for number, site in late))
    for key in ("POB_OFFENCE_CASE", "POB_OFFENCE_LATE", "POB_OFFENCE_CANDIDATES", "POB_OFFENCE_FEW", "POB_OFFENCE_FROM", "POB_MUTANT"):
        env.pop(key, None)
    if late:
        env["POB_OFFENCE_CANDIDATES"] = "2"
    else:
        own = [(number, where) for number, (*_, fixture, where) in enumerate(PLANTED, 1) if fixture == name]
        env.update(POB_ORDER_PART=f"{part}/{PARTS}", POB_TRY=",".join(str(number) for number, _ in own),
                   POB_ORDER_WHERE=";".join(f"{number}={where}" for number, where in own))
    if name not in shadow_offence.FULL:
        env["POB_OFFENCE_FEW"] = "1"
    return slots.run([sys.executable, "-B", str(COPY / "audit/shadow_offence.py"), "--child", path.as_posix()], env=env, capture_output=True, text=True)


def report(done):
    """The totals and the differences in the order, or None after a failure"""
    rows = [line.split("\t") for line in done.stdout.splitlines()]
    total = next((dict(field.split("=") for field in row[1:]) for row in rows if row[0] == "total"), None)
    if done.returncode or total is None:
        return None
    return {key: int(value) for key, value in total.items()}, [row[1:] for row in rows if row[0] == "order"]


def main_late(numbers):
    sites = late_sites(COPY)
    left, readers, failed = numbers or list(range(1, len(sites) + 1)), {}, 0

    def shown(number, how, why):
        site, _, text = sites[number - 1]
        print(f"{number} {how} {site} {text}: {why:.260}", flush=True)
        ways[how] = ways.get(how, 0) + 1

    ways, count, kept = {}, len(left), {}
    for (file, start), why in KEPT.items():
        found = [number for number, (site, _, text) in enumerate(sites, 1) if site.startswith(file + ":") and text.startswith(start)]
        if len(found) != 1:
            raise SystemExit(f"KEPT: {len(found)} writes in {file}: {start}")
        kept[found[0]] = why
    for fixture in LATE_FIXTURES:
        # The writes that a direct read can find late have no other readers.
        done = run(fixture, late=[(number, f"{site}:{int(kind in ('data', 'flag', 'source'))}") for number in left for site, kind, _ in [sites[number - 1]]])
        rows = [line.split("\t", 2) for line in done.stdout.splitlines()]
        for word, number, *rest in (row for row in rows if row[0] in ("try", "late")):
            if word == "try":
                left.remove(int(number))
                shown(int(number), "CAUGHT BUT IN KEPT" if int(number) in kept else "caught", f"{fixture} {rest[0]}")
            else:
                readers.setdefault(int(number), set()).update(reader for reader in rest[0].split(",") if reader)
        if done.returncode:
            failed = 1
            print(f"BROKEN {fixture}: exit {done.returncode:#x} {done.stderr[-900:]}", flush=True)
        if not left:
            break
        # A program that still has writes to try goes through every state. A state that differs by itself would end it.
        total = next((dict(field.split("=") for field in row[1].split("\t") + row[2].split("\t")) for row in rows if row[0] == "total"), None)
        tried, cases = (int(total.get(key, 0)) if total else 0 for key in ("tried", "cases"))
        if not total or int(total["differences"]) != shadow_offence.KNOWN or tried < cases or cases < shadow_offence.LESS_MADE[fixture]:
            failed = 1
            first = [row[1:] for row in rows if row[0] in ("order", "first")][:1]
            print(f"BROKEN {fixture}: {total and total['differences']} differences, {tried} of {cases} states, LESS_MADE has {shadow_offence.LESS_MADE[fixture]} {first}", flush=True)
    for number in left:
        found = readers.get(number, set())
        other = found - {"written", "number"}
        how = "NOT WRITTEN" if not found else "nothing reads it later" if not other else "never a number" if "number" not in found else "MISSED"
        if how == "MISSED" and number in kept:
            how = "listed in KEPT"
        shown(number, how, kept[number] if how == "listed in KEPT" else ",".join(sorted(other)))
    missed = sum(count for how, count in ways.items() if how.isupper())
    print(f"{count - missed} of {count} late writes accounted for: {ways}")
    return 1 if missed or failed else 0


def accepted(body):
    """Whether a log shows a whole run without names of fixtures"""
    expected = [re.escape(f"{name}: {queries} queries of {states} states") for name, (queries, states) in COUNTS.items()]
    expected += [rf"planted {number}, {re.escape(entry[0])}: (?!MISSED).+" for number, entry in enumerate(PLANTED, 1)] + [END]
    lines = body.splitlines()
    return len(lines) == len(expected) and all(map(re.fullmatch, expected, lines)) and body.endswith("\n")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("fixtures", nargs="*")
    parser.add_argument("--all", action="store_true", help="Every fixture with all made states")
    parser.add_argument("--jobs", type=int, default=slots.jobs(3))
    parser.add_argument("--late", action="store_true", help="Every write behind its first reader. The arguments are numbers of writes then")
    args = parser.parse_args()
    build(args.late)
    if args.late:
        return main_late([int(number) for number in args.fixtures])
    names, failures, shown = args.fixtures or (shadow_offence.FULL if args.all else list(COUNTS)), [], {}
    # A fixture that no name asks for runs for its planted writes, in the program that has their states.
    with ThreadPoolExecutor(args.jobs) as pool:
        runs = {name: [pool.submit(run, name, part) for part in range(1, PARTS + 1)] for name in dict.fromkeys(names + [entry[3] for entry in PLANTED])}
        for name, parts in runs.items():
            totals, wrongs = [], []
            for part, done in enumerate((job.result() for job in parts), 1):
                for word, number, *rest in (line.split("\t", 2) for line in done.stdout.splitlines() if line.startswith("try\t")):
                    shown.setdefault(int(number), rest[0].replace(": ORDER ", ": "))
                if not (found := report(done)):
                    failures.append(f"{name}, part {part}: exit {done.returncode:#x} {done.stderr[-1500:]}")
                    continue
                total, wrong = found
                totals.append(total)
                wrongs += wrong
                # A state that differs in other ways would hide what its queries find.
                if total["differences"] != shadow_offence.KNOWN + len(wrong):
                    failures.append(f"{name}, part {part}: {total['differences']} differences, run shadow_offence.py")
            failures += [f"{name}: {': '.join(row)}" for row in wrongs]
            if name not in names or len(totals) < PARTS:
                continue
            counts = tuple(sum(total[key] for total in totals) for key in ("orders", "compared"))
            print(f"{name}: {counts[0]} queries of {counts[1]} states", flush=True)
            if name in COUNTS and counts != COUNTS[name]:
                failures.append(f"{name}: {counts[0]} queries of {counts[1]} states, COUNTS has {COUNTS[name]}")
            if name in shadow_offence.FULL and counts[0] < QUERIED:
                failures.append(f"{name}: {counts[0]} queries, QUERIED has {QUERIED}")
        for number, entry in enumerate(PLANTED, 1):
            print(f"planted {number}, {entry[0]}: {shown.get(number, 'MISSED')}")
            if number not in shown:
                failures.append(f"planted write {number} in {entry[0]}: not reported")
    for failure in failures:
        print("FAILED", failure)
    if failures:
        return 1
    print(END)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
