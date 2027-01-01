-- Compares native/src/calc/chain.rs with calcs.perform to the end of calcs.offence, for the base
-- of a build. The build is prepared like a ranking in the app (NativeSnapshot.lua M.buildChain). While Lua calculates the
-- pass that is packed, its whole state is packed again after each part, and Rust compares its own state at the same
-- place: outputs, modifiers, conditions, cfgs and the tables of the skill. Nothing comes from Lua between the parts.
-- Arguments, separated by \30: fixture, 1 to calculate the estimations too.
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
local folder = debug.getinfo(1, "S").source:match("^@(.*[\\/])")
arg = {}
local ffi = require("ffi")
local file, estimations = (...):match("^([^\30]+)\30([01])$")
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
dofile("Modules/NativeItems.lua")
dofile("HeadlessWrapper.lua")
dofile(folder .. "link_order.lua")
local input = assert(io.open(file, "rb"))
loadBuildFromXML(input:read("*a"))
input:close()
build.buildFlag = true
runCallback("OnFrame")
assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)

local calcs = require("Modules.CalcBase")
local lib = ffi.load(os.getenv("POB_CHAIN_DLL") or "../native/target/release/pob_power.dll")
local R = require("Modules.NativeRanking")(lib)
local S, D = require("Modules.NativeSkill"), require("Modules.NativeData")(lib)
ffi.cdef[[
const char *pob_chain_texts(const PobSnapshot *, size_t *);
const char *pob_chain_compare(const PobSnapshot *, uint32_t, size_t, const char *, size_t, uint32_t, uint32_t, size_t *);
]]
local out, length = {}, ffi.new("size_t[1]")
local function log(...) out[#out + 1] = string.format(...) end
local function text(pointer) return pointer ~= nil and ffi.string(pointer, tonumber(length[0])) or nil end

---------------------------------------------------------------------------
-- A copy of CalcOffence.lua with probes. They go on the same lines, so line numbers stay.

-- The parts are numbered as in chain.rs: 0 the entry, 1 calcs.perform up to calcs.defence, then calcs.defence, Exposure, the estimations and the sections of
-- calcs.offence. { part, line, before the line, passList is known }
local BORDERS = {
	{ 5, '\trunSkillFunc("preSkillTypeFunc")' },
	{ 6, '\trunSkillFunc("preDamageFunc")' },
	{ 7, "\tlocal storedSustainedTraumaBreakdown = { }", false, true },
	{ 8, "\t--Calculate damage (exerts, crits, ruthless, DPS, etc)", true, true },
	-- The first line at this depth behind the passes
	{ 9, "\tend", false, true },
	{ 10, "\t-- Leech (combined) end", true, true },
	{ 11, "\t-- Calculate skill DOT components", true, true },
}
local LAST = 12
local source, at = {}, 1
for line in io.lines("Modules/CalcOffence.lua") do
	line = line:gsub("\r$", "")
	local border = BORDERS[at]
	if border and line == border[2] then
		local call = ("__probe(%d%s)"):format(border[1], border[4] and ", passList" or "")
		line = border[3] and call .. " " .. line or line .. " " .. call
		at = at + 1
	end
	source[#source + 1] = line
end
assert(at == #BORDERS + 1, "a border in CalcOffence.lua moved")
local own, probe = setmetatable({}, { __index = calcs }), nil
local chunk = assert(loadstring(table.concat(source, "\n"), "=CalcOffence.lua"))
setfenv(chunk, setmetatable({
	require = function(name) return name == "Modules.CalcBase" and own or require(name) end,
	__probe = function(...) probe(...) end,
}, { __index = _G }))
chunk()

---------------------------------------------------------------------------
-- Packs of the state after each part, which number everything like the pack of the ranking

local SPACES = { "strings", "refs", "rows", "stores", "actors", "items", "links", "conditions", "stats", "skillTypes", "gemTags", "baseFlags", "searches" }
local bytes, listed
local packAgain
do
	local input = assert(io.open("Modules/NativeStore.lua", "rb"))
	local all = input:read("*a"):gsub("\r\n", "\n")
	input:close()
	local count
	all, count = all:gsub("\n\t\tpackStore%(a, store%)\n", "\n\t\t__first(a, sym, add, packRow)\n%0")
	assert(count == 1, "packAll of NativeStore.lua moved")
	local store = assert(loadstring(all, "=NativeStore.lua"))
	setfenv(store, setmetatable({ __first = function(a, sym, add, packRow)
		for id = 0, listed.strings.n - 1 do sym(a, listed.strings.list[id]) end
		for _, name in ipairs(SPACES) do
			for id = 0, name ~= "rows" and listed[name].n - 1 or -1 do
				local key = listed[name].list[id]
				if not a[name].map[key] then add(a[name], key) end
			end
		end
		for id = 0, listed.rows.n - 1 do packRow(a, listed.rows.list[id]) end
	end }, { __index = _G }))
	packAgain = store()({
		pob_store_load = function(message, size)
			bytes = ffi.string(message, size)
			return 0
		end,
		pob_store_free = function() end,
	}).pack
end

-- The arguments and the result of the only pack of NativeChain.lua, and the skill
local first, ctx
local createStore = require("Modules.NativeStore")
package.loaded["Modules.NativeStore"] = function(library)
	local api = createStore(library)
	local pack = api.pack
	api.pack = function(store, stores, cfgs)
		first = { store = store, stores = stores, cfgs = cfgs, handle = pack(store, stores, cfgs) }
		return first.handle
	end
	return api
end
R.chain = require("Modules.NativeChain")(lib, R.snapshots.boundary)
package.loaded["Modules.NativeStore"] = createStore
local texts = {}
local list = S.list
S.list = function(of)
	ctx = of
	for _, text in ipairs(texts) do of.fake.output[text] = true end
	return list(of)
end

local function packState()
	local output, stats = ctx.actor.output, {}
	local main, off = output.MainHand, output.OffHand
	if ctx.flags.attack then ctx.hands[1].output, ctx.hands[2].output = main or ctx.hands[1].output, off or ctx.hands[2].output end
	-- The hands are actors of their own, and a pack cannot hold cfg.skillStats.
	output.MainHand, output.OffHand = nil, nil
	-- Nothing reads these tables of calcs.perform. shadow_start.py compares them.
	local needed = { }
	for _, attr in ipairs({ "Str", "Dex", "Int" }) do
		local name = "Req" .. attr .. "Item"
		needed[name], output[name] = output[name], nil
	end
	for i, cfg in ipairs(first.cfgs) do stats[i], cfg.skillStats = cfg.skillStats or false, nil end
	listed = first.handle.arena
	local handle = packAgain(first.store, first.stores, first.cfgs)
	output.MainHand, output.OffHand = main, off
	for name, need in pairs(needed) do output[name] = need end
	for i, cfg in ipairs(first.cfgs) do cfg.skillStats = stats[i] or nil end
	assert(not handle.broken, handle.broken)
	for _, name in ipairs(SPACES) do
		for id = 0, listed[name].n - 1 do
			assert(listed[name].list[id] == handle.arena[name].list[id], ("the packs number %s %d differently"):format(name, id))
		end
	end
	return bytes
end

-- A pack has no cfg.skillStats: which hand's output each weapon cfg has. The other cfgs have none.
local function skillStats()
	local output, codes, weapons = ctx.actor.output, {}, {}
	for i, name in ipairs({ "weapon1Cfg", "weapon2Cfg" }) do
		local cfg = ctx.skill[name]
		if cfg then weapons[cfg] = true end
		local stats = cfg and cfg.skillStats
		codes[i] = not stats and 0 or stats == output.MainHand and 1 or stats == output.OffHand and 2 or 4
	end
	for _, cfg in ipairs(first.cfgs) do assert(weapons[cfg] or not cfg.skillStats, "another cfg has skillStats") end
	return codes
end

---------------------------------------------------------------------------
-- Probes

local states, plants
-- Wrong states of Lua that the comparison has to report
local function plant(part)
	local env, skill = ctx.env, ctx.skill
	local function set(what, t, key, value)
		local old = rawget(t, key)
		t[key] = value
		plants[#plants + 1] = { part = part, what = what, bytes = packState(), stats = skillStats() }
		t[key] = old
	end
	local function row(what, db)
		local name = "Speed"
		local new = { unpack(db.mods and db.mods[name] or db) }
		new[#new + 1] = modLib.createMod(name, "INC", 1, "Shadow")
		if db.mods then return set(what, db.mods, name, new) end
		db[#db + 1] = new[#new]
		plants[#plants + 1] = { part = part, what = what, bytes = packState(), stats = skillStats() }
		db[#db] = nil
	end
	local life = ctx.actor.output.Life
	set("frame", ctx.actor.output, "Life", life * (1 + 2 ^ -52))
	set("frame", skill.skillData, "cooldown", (skill.skillData.cooldown or 0) + 1)
	set("frame", ctx.flags, "disable", true)
	set("cfg", skill.skillCfg, "flags", skill.skillCfg.flags + 1)
	set("skillCond", skill.skillCfg.skillCond, "Combat", 7)
	set("conditions", env.enemyDB.conditions, "Combat", 7)
	row("Speed", env.enemyDB)
	row("Speed", env.modDB)
	row("Speed", skill.skillModList)
	local codes = skillStats()
	codes[1] = codes[1] == 2 and 1 or 2
	plants[#plants + 1] = { part = part, what = "skillStats", bytes = packState(), stats = codes }
end
function probe(part, passList)
	for _, pass in ipairs(passList or {}) do
		local hand = pass.cfg == ctx.skill.weapon1Cfg and 3 or pass.cfg == ctx.skill.weapon2Cfg and 4
		if hand and pass.cfg ~= ctx.skill.skillCfg then ctx.hands[hand].output = pass.source end
	end
	states[#states + 1] = { part = part, bytes = packState(), stats = skillStats() }
	plant(part)
end

local captured, wrong
-- calcs.perform makes a new list for every skill. The packs need the first one with its contents.
local function keepLists(env)
	for i, skill in ipairs(env.player.activeSkillList) do
		local list, new = captured.ctx.lists[i], skill.skillModList
		for key in pairs(list) do list[key] = nil end
		for key, value in pairs(new) do list[key] = value end
		skill.skillModList = list
	end
end

-- Runs the pass that is packed with a probe after each part.
local function calculate(misc, override, offence)
	if not offence then return misc(override, false, nil, estimations == "0", true) end
	local saved = { defence = calcs.defence, offence = calcs.offence, buildDefenceEstimations = calcs.buildDefenceEstimations }
	local function player(actor) return ctx and actor == ctx.actor end
	states, plants, ctx = {}, {}, nil
	function calcs.defence(env, actor, ...)
		if player(actor) then
			keepLists(env)
			probe(1)
		end
		local result = saved.defence(env, actor, ...)
		if player(actor) then probe(2) end
		return result
	end
	function calcs.buildDefenceEstimations(env, actor, ...)
		if player(actor) then probe(3) end
		local result = saved.buildDefenceEstimations(env, actor, ...)
		if player(actor) then probe(4) end
		return result
	end
	function calcs.offence(env, actor, skill)
		if not player(actor) then return saved.offence(env, actor, skill) end
		assert(skill == ctx.skill, "calcs.offence got another skill")
		if estimations == "0" then probe(3) end
		-- calcs.perform sets these two behind the pack. The chain has its own.
		local decay, keystones = skill.decayInflicted, env.keystonesAdded
		skill.decayInflicted, env.keystonesAdded = nil, { }
		wrong = D.compare(captured.skill, env, skill)
		skill.decayInflicted, env.keystonesAdded = decay, keystones
		own.offence(env, actor, skill)
		probe(LAST)
	end
	local ok, result = pcall(misc, override, false, nil, estimations == "0", false)
	for name, f in pairs(saved) do calcs[name] = f end
	assert(ok, result)
	return result
end

local planSlots = require("Modules.NativeSlots")
local function prepare()
	local misc = calcs.getMiscCalculator(build, true, planSlots(lib, build), true)
	local capture = R.chain.capture
	R.chain.capture = function(...)
		local why
		captured, why = capture(...)
		return captured, why
	end
	local snap = R.snapshots.buildChain(function(...) return calculate(misc, ...) end, build, function() end, false, R.chain, true)
	R.chain.capture = capture
	return snap, snap.chainOff
end

local tab = build.calcsTab
R.chain.setStats(function(entry) return tab:PowerSkipsOffence(entry) end)
local snap, off = prepare()
if off then
	log("off | %s", off)
	return table.concat(out, "\n")
end
-- Again with every text that Rust knows, so that all packs give them the same numbers
local list = text(lib.pob_chain_texts(snap.handle, length))
local size = ffi.new("uint32_t[1]")
local from = 1
while from <= #list do
	ffi.copy(size, list:sub(from, from + 3), 4)
	texts[#texts + 1] = list:sub(from + 4, from + 3 + size[0])
	from = from + 4 + size[0]
end
snap, off = prepare()
assert(not off, off)
assert(not wrong, wrong)
do
	local known, again = first.handle.arena.strings, text(lib.pob_chain_texts(snap.handle, length))
	local at = 1
	for id = 0, known.n - 1 do at = at + 4 + #known.list[id] end
	assert(at == #again + 1, "Rust adds texts to a pack that has all: " .. again:sub(at, at + 300):gsub("[%z\1-\31]", "|"))
end

local needed = estimations == "1" and 3 or 2
local function compare(state)
	return text(lib.pob_chain_compare(snap.handle, needed, state.part, state.bytes, #state.bytes, state.stats[1], state.stats[2], length))
end
-- Rust refuses the estimations of some bases, whose offence it serves without them.
local refused = compare(states[1])
refused = refused and refused:match('^refused: Unsupported%("(.*)"%)$')
if refused then return "off | refused: " .. refused end
local done, differences = {}, 0
for _, state in ipairs(states) do
	local why = compare(state)
	done[#done + 1] = state.part
	if why then
		differences = differences + 1
		log("difference | after part %d: %s", state.part, why:gsub("[\r\n]", " "):sub(1, 1500))
	end
end
local missed = 0
for _, state in ipairs(plants) do
	local why = compare(state)
	if not why or not why:find(state.what, 1, true) then
		missed = missed + 1
		if missed < 4 then log("missed | a wrong %s after part %d: %s", state.what, state.part, tostring(why):sub(1, 300)) end
	end
end
log("compared | parts %s | %d differences | %d of %d planted ones reported", table.concat(done, " "), differences, #plants - missed, #plants)
return table.concat(out, "\n")
