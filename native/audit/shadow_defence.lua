-- Compares the parts of calcs.defence in native/src/calc with CalcDefence.lua, on the candidates of
-- shadow_overlay.lua. The entry state of a candidate is the base pack with what the boundary of
-- NativeBoundary.lua changes. The reference is the text of CalcDefence.lua up to the end of the part,
-- run on the candidate's own environment. It keeps its functions to itself, so no adapter reaches it.
-- Argument: that of shadow_overlay.lua, then the number of repeats for the timings.
local ffi = require("ffi")
local arguments, timing = (...):match("^(.*)\30(%d+)$")
timing = tonumber(timing)

-- Where a part ends: the line after it, and the last two lines that are not empty
local ENDS = {
	block = { '\t\tfor _, blockType in ipairs({"BlockChance"', "\t\toutput.SpellProjectileBlockChance = 0", "\tend", 1 },
	primary = { "\t-- Stormweaver's Force of Will", "\t-- Calculate nightguard and nightguard reservation", "\tcalcs.doActorNightguard(actor)", 0 },
}
local texts, lines = {}, {}
for line in io.lines("src/Modules/CalcDefence.lua") do lines[#lines + 1] = line:gsub("\r$", "") end
for name, stop in pairs(ENDS) do
	local last
	for i, line in ipairs(lines) do
		if line:sub(1, #stop[1]) == stop[1] and (stop[4] == 0 or lines[i - 1] == "\tdo") then
			assert(not last, "the end of a part is not unique: " .. name)
			last = i - 1 - stop[4]
		end
	end
	while last and lines[last] == "" do last = last - 1 end
	assert(last and lines[last - 1] == stop[2] and lines[last] == stop[3], "the end of a part moved: " .. name)
	texts[name] = table.concat(lines, "\n", 1, last) .. "\nend\n"
end
-- What a part runs in Rust, and which code does that. The helpers run later in calcs.defence.
local PARTS = { { name = "block", code = 1, helpers = 2, label = "" }, { name = "primary", code = 3, label = "primary: " } }

ffi.cdef[[
typedef struct PobShadow PobShadow;
typedef struct { const uint32_t *data; size_t len; uint32_t reached[12]; double nanoseconds; } PobShadowReply;
int pob_shadow_load(const char *, size_t, const uint32_t *, size_t, PobShadow **, char *, size_t);
uint32_t pob_shadow_symbol(const PobShadow *, const char *, size_t);
int pob_shadow_run(PobShadow *, const struct PobData *, const uint32_t *, size_t, uint32_t, uint32_t, PobShadowReply *);
int pob_shadow_tags(PobShadow *, const char *, size_t, PobShadowReply *);
void pob_shadow_free(PobShadow *);
size_t pob_shadow_branch(size_t, char *, size_t);
double pob_shadow_helper(uint32_t, double, double);
int QueryPerformanceCounter(int64_t *);
int QueryPerformanceFrequency(int64_t *);
]]
local NONE = 0xFFFFFFFF
local POOLS = { "Life", "Mana", "Spirit" }
local COUNTERS
local out = {}
local stats = { served = 0, compared = 0, mismatches = 0, base = "missing", refused = {}, reached = {}, repeated = 0, states = 0, finals = 0, made = {}, branch = {}, refusals = {}, tested = {}, open = {} }
local first
local function mismatch(label, why)
	stats.mismatches = stats.mismatches + 1
	first = first or label .. ": " .. why
end

local function clock()
	local t, f = ffi.new("int64_t[1]"), ffi.new("int64_t[1]")
	ffi.C.QueryPerformanceFrequency(f)
	ffi.C.QueryPerformanceCounter(t)
	return tonumber(t[0]) / tonumber(f[0])
end

---------------------------------------------------------------------------
-- Comparison

-- Numbers bit by bit, except that every NaN is the same
local function sameNumber(a, b)
	return a == b and (a ~= 0 or 1 / a == 1 / b) or a ~= a and b ~= b
end
local function same(a, b)
	if rawequal(a, b) then return a ~= 0 or sameNumber(a, b) end
	if type(a) ~= type(b) then return false end
	if type(a) == "number" then return sameNumber(a, b) end
	if type(a) ~= "table" then return false end
	for k, v in pairs(a) do
		if not same(v, b[k]) then return false end
	end
	for k in pairs(b) do
		if a[k] == nil then return false end
	end
	return true
end
local function show(value)
	return type(value) == "number" and ("%.17g"):format(value) or tostring(value)
end
-- Every key of both sides
local function mapDiff(rust, lua, what)
	for key, value in pairs(lua) do
		if not same(rust[key], value) then return ("%s %s: Rust %s, Lua %s"):format(what, tostring(key), show(rust[key]), show(value)) end
	end
	for key, value in pairs(rust) do
		if lua[key] == nil then return ("%s %s: Rust %s, Lua nil"):format(what, tostring(key), show(value)) end
	end
end

local number = ffi.new("union { double number; uint32_t words[2]; }")
-- The state of shadow.rs
local function decode(reply, refs)
	local data, at = reply.data, 0
	local state = { frames = {}, stores = {}, rows = {}, skills = {} }
	local function word()
		at = at + 1
		return data[at - 1]
	end
	local function str()
		local size = word()
		local value = ffi.string(data + at, size)
		at = at + math.ceil(size / 4)
		return value
	end
	local function value()
		local kind = word()
		if kind == 0 then return nil
		elseif kind == 1 then return false
		elseif kind == 2 then return true
		elseif kind == 3 then
			number.words[0], number.words[1] = word(), word()
			return number.number
		elseif kind == 4 then return str()
		elseif kind == 5 then return refs[word()]
		end
		error("unknown value in the state")
	end
	local function map()
		local result = {}
		for _ = 1, word() do
			local key = str()
			result[key] = value()
		end
		return result
	end
	for actor = 0, word() - 1 do state.frames[actor] = word() == 1 and map() or false end
	state.others = word()
	for i = 1, 2 do
		local store = { conditions = map(), multipliers = map(), buckets = {} }
		for _ = 1, word() do
			local name, rows = str(), {}
			for j = 1, word() do rows[j] = word() end
			store.buckets[name] = rows
		end
		state.stores[i] = store
	end
	state.baseRows = word()
	for i = 1, word() do
		state.rows[state.baseRows + i - 1] = { name = str(), type = str(), value = value(), flags = value(), keywordFlags = value(),
			source = value(), bits = word(), tags = {} }
		local tags = state.rows[state.baseRows + i - 1].tags
		for j = 1, word() do tags[j] = str() end
	end
	for i = 1, word() do
		local skill = {}
		local function set(key) skill[key] = value() end
		set("spiritReservationFlat")
		set("spiritReservationPercent")
		for _, suffix in ipairs({ "ReservationFlatForced", "ReservationPercentForced", "ReservedBase", "ReservedPercent" }) do
			for _, pool in ipairs(POOLS) do set(pool .. suffix) end
		end
		state.skills[i] = { data = skill, mana = value() }
	end
	state.actor = {}
	for _, key in ipairs({ "reserved_%sBase", "reserved_%sPercent", "uncancellable_%sReservation", "%sEfficiency" }) do
		for _, pool in ipairs(POOLS) do state.actor[key:format(pool)] = value() end
	end
	assert(at * 4 == tonumber(reply.len), "the state has another length")
	return state
end

local base, lib -- the attached base build
-- The tags of a modifier as Rust would have them, if the packer had met it
local tagReply = ffi.new("PobShadowReply")
local function packedTags(mod)
	-- The name brings no new text.
	base.handle:append(base.env.modDB, { name = "Life", type = "INC", value = 0, flags = 0, keywordFlags = 0, unpack(mod) })
	local message = base.message()
	base.handle:reset()
	local ok = lib.pob_shadow_tags(base.pointer, message, #message, tagReply) == 0
	local text = ffi.string(tagReply.data, tagReply.len)
	assert(ok, text)
	return text
end
local function rowDiff(rust, mod)
	for _, key in ipairs({ "name", "type", "value", "flags", "keywordFlags", "source" }) do
		if not same(rust[key], mod[key]) then return ("%s: Rust %s, Lua %s"):format(key, show(rust[key]), show(mod[key])) end
	end
	if rust.bits ~= 0 then return "bits" end
	if #rust.tags ~= #mod then return ("tags: Rust has %d, Lua %d"):format(#rust.tags, #mod) end
	if #mod > 0 then
		local padded = {}
		for i, text in ipairs(rust.tags) do
			number.words[0], number.words[1] = #text, 0
			padded[i] = ffi.string(number, 4) .. text .. ("\0"):rep(-#text % 4)
		end
		local lua = packedTags(mod)
		if table.concat(padded) ~= lua then return ("tags: Rust %s, Lua %s"):format(table.concat(rust.tags, " "), lua:gsub("[%c\128-\255]", " ")) end
	end
end
local SKILL_KEYS = { "spiritReservationFlat", "spiritReservationPercent" }
for _, suffix in ipairs({ "ReservationFlatForced", "ReservationPercentForced", "ReservedBase", "ReservedPercent" }) do
	for _, pool in ipairs(POOLS) do SKILL_KEYS[#SKILL_KEYS + 1] = pool .. suffix end
end
local isSkillKey = {}
for _, key in ipairs(SKILL_KEYS) do isSkillKey[key] = true end

-- Tables of a skill that the slice only reads
local function skillTables(skill)
	local effect = skill.activeEffect
	return { skill = skill, skillTypes = skill.skillTypes, skillFlags = effect.statSet.skillFlags,
		skillCfg = skill.skillCfg, skillCond = skill.skillCfg.skillCond, skillModList = skill.skillModList }
end
-- Whether the reference left a table as it was
local function changedKey(t, old)
	for key, value in pairs(t) do
		if not rawequal(value, old[key]) then return key end
	end
	for key in pairs(old) do
		if t[key] == nil then return key end
	end
end

-- The outputs of all actors and the stores of player and enemy
local function storeDiff(state, env)
	for actor, frame in pairs(state.frames) do
		local lua = base.actors[actor]
		-- Player and enemy are the candidate's. No other actor changes.
		lua = lua == base.env.player and env.player or lua == base.env.enemy and env.enemy or lua
		if not frame ~= not lua.output then return "output of actor " .. actor end
		local diff = frame and mapDiff(frame, lua.output, "output")
		if diff then return diff end
	end
	for actor in pairs(base.actors) do
		if state.frames[actor] == nil then return "no output table for actor " .. actor end
	end
	if state.others ~= 0 then return "another store changed" end
	for i, db in ipairs({ env.modDB, env.enemyDB }) do
		local store, what = state.stores[i], i == 1 and "player" or "enemy"
		local diff = mapDiff(store.conditions, db.conditions, what .. " condition") or mapDiff(store.multipliers, db.multipliers, what .. " multiplier")
		if diff then return diff end
		for name, bucket in pairs(db.mods) do
			local rows = store.buckets[name] or {}
			if #rows ~= #bucket then return ("%s bucket %s: Rust has %d rows, Lua %d"):format(what, name, #rows, #bucket) end
			for j, mod in ipairs(bucket) do
				local own = state.rows[rows[j]]
				local why = own and rowDiff(own, mod)
				if not own and not same(base.rows[rows[j]], mod) then why = "another modifier" end
				if why then return ("%s bucket %s row %d %s"):format(what, name, j, why) end
			end
		end
		for name in pairs(store.buckets) do
			if not db.mods[name] then return ("%s bucket %s: only in Rust"):format(what, name) end
		end
	end
end
-- before holds the tables as they were at the entry
local function stateDiff(state, env, before)
	local diff = storeDiff(state, env)
	if diff then return diff end
	for i, skill in ipairs(env.player.activeSkillList) do
		local rust, old = state.skills[i], before[skill.skillData]
		for _, key in ipairs(SKILL_KEYS) do
			if not same(rust.data[key], skill.skillData[key]) then
				return ("skill %d %s: Rust %s, Lua %s"):format(i, key, show(rust.data[key]), show(skill.skillData[key]))
			end
		end
		for key, value in pairs(skill.skillData) do
			if not isSkillKey[key] and not rawequal(value, old[key]) then return "skill data " .. key .. " is not in Rust" end
		end
		for key in pairs(old) do
			if not isSkillKey[key] and skill.skillData[key] == nil then return "skill data " .. key .. " is gone" end
		end
		if rust.mana ~= nil and not same(rust.mana, skill.skillData.ManaReservedBase)
			or rust.mana == nil and not same(old.ManaReservedBase, skill.skillData.ManaReservedBase) then
			return ("skill %d: ManaReservedPercent reads %s"):format(i, show(rust.mana))
		end
		for what, t in pairs(skillTables(skill)) do
			local key = changedKey(t, before[t])
			if key ~= nil then return ("skill %d %s %s is not in Rust"):format(i, what, tostring(key)) end
		end
	end
	if #state.skills ~= #env.player.activeSkillList then return "number of skills" end
	for key, value in pairs(env.player) do
		if state.actor[key] == nil and not rawequal(value, before[env.player][key]) then return "actor." .. key .. " is not in Rust" end
	end
	for key in pairs(before[env.player]) do
		if state.actor[key] == nil and env.player[key] == nil then return "actor." .. key .. " is gone" end
	end
	local key = changedKey(env.enemy, before[env.enemy])
	if key ~= nil then return "enemy." .. tostring(key) .. " is not in Rust" end
	for key, value in pairs(state.actor) do
		if not same(value, env.player[key]) then return ("actor.%s: Rust %s, Lua %s"):format(key, show(value), show(env.player[key])) end
	end
end

---------------------------------------------------------------------------
-- Reference

local references = {}
local function loadReference(calcs, name)
	local own = setmetatable({}, { __index = calcs })
	local chunk = assert(loadstring(texts[name], "@CalcDefence.lua"))
	setfenv(chunk, setmetatable({ require = function(name)
		return name == "Modules.CalcBase" and own or require(name)
	end }, { __index = _G }))()
	for _, name in ipairs({ "defence", "resistances", "doActorLifeManaSpirit", "doActorLifeManaSpiritReservation", "damageReductions", "doActorNightguard", "convertResources" }) do
		assert(rawget(own, name), "the reference lacks " .. name)
	end
	references[name] = own
end

-- CalcDefence.lua 1996-1998, and the call in CalcPerform.lua
local function referenceHelpers(reference, env)
	local output = env.player.output
	output.DamageReductionMax = env.modDB:Max(nil, "DamageReductionMax") or data.misc.DamageReductionCap
	reference.damageReductions(env.modDB, output)
	reference.doActorNightguard(env.player)
end

-- Shallow copies of what the reference may write
local function remember(env)
	local before, buckets = {}, {}
	local tables = { env.player, env.enemy, env.player.output, env.enemy.output, env.modDB.conditions, env.modDB.multipliers,
		env.enemyDB.conditions, env.enemyDB.multipliers }
	for _, skill in ipairs(env.player.activeSkillList) do
		tables[#tables + 1] = skill.skillData
		for _, t in pairs(skillTables(skill)) do tables[#tables + 1] = t end
	end
	for _, t in ipairs(tables) do
		local copy = {}
		for key, value in pairs(t) do copy[key] = value end
		before[t] = copy
	end
	for _, db in ipairs({ env.modDB, env.enemyDB }) do
		local list = {}
		for name, bucket in pairs(db.mods) do list[name] = { bucket, #bucket } end
		buckets[db] = list
	end
	return before, buckets
end
-- The calculation goes on as if the reference had not run.
local function restore(before, buckets)
	for t, copy in pairs(before) do
		for key in pairs(t) do
			if copy[key] == nil then t[key] = nil end
		end
		for key, value in pairs(copy) do
			if not rawequal(t[key], value) then t[key] = value end
		end
	end
	for db, list in pairs(buckets) do
		for name in pairs(db.mods) do
			if not list[name] then db.mods[name] = nil end
		end
		for name, entry in pairs(list) do
			db.mods[name] = entry[1]
			for i = #entry[1], entry[2] + 1, -1 do entry[1][i] = nil end
		end
	end
end

---------------------------------------------------------------------------
-- Candidates

local wrapStore, D
local reply = ffi.new("PobShadowReply")
local function run(message, part, repeats, build)
	local code = lib.pob_shadow_run(base.pointer, (build or base.build).pointer, message[1], message[2], part, repeats or 1, reply)
	return code == 0
end
local function branches()
	local list = {}
	for i = 0, 383 do
		if bit.band(reply.reached[math.floor(i / 32)], bit.lshift(1, i % 32)) ~= 0 then list[#list + 1] = i end
	end
	return list
end
-- A fault of selfTest, while it runs. rust changes the decoded state of that name, lua changes what the
-- reference of the part left, text spoils that call of stateText, refusal is what Rust says instead of a
-- result, and long makes the state longer than its contents.
local planted
local function stateText()
	local text = ffi.string(reply.data, reply.len)
	if planted and planted.text then
		planted.text = planted.text - 1
		-- As long as before, and different at the end
		if planted.text == 0 then return text:sub(1, -2) .. string.char((text:byte(-1) + 1) % 256) end
	end
	return text
end
local function decoded(name)
	if planted and planted.long then reply.len = reply.len + 4 end
	local state = decode(reply, base.refs)
	if planted and planted.state == name then planted.ready = planted.rust(state) ~= false end
	return state
end

-- The states at the entry and after every part, and the branches of the last one. After a refusal, those
-- before it, the reason and the part.
local function statesOf(message, build)
	local states, reached = {}, {}
	if not run(message, 0, 1, build) then return states, reached, ffi.string(reply.data, reply.len), PARTS[1] end
	states.entry = decoded("entry")
	for _, part in ipairs(PARTS) do
		if planted and planted.refusal then return states, reached, planted.refusal, part end
		if not run(message, part.code, 1, build) then return states, reached, ffi.string(reply.data, reply.len), part end
		states[part.name], reached = decoded(part.name), branches()
		if part.helpers then
			assert(run(message, part.helpers, 1, build), "the helpers refused")
			states.helpers = decoded("helpers")
		end
	end
	return states, reached
end

-- Runs the reference of every state on env and compares both. Leaves env as it was.
local function compare(env, states)
	-- A part may write over a wrong value of the entry.
	local diff = states.entry and storeDiff(states.entry, env)
	if diff then return "entry: " .. diff end
	for _, part in ipairs(PARTS) do
		if states[part.name] then
			local reference = references[part.name]
			local before, buckets = remember(env)
			local ok, err = pcall(function()
				reference.defence(env, env.player)
				if planted and planted.lua and planted.part == part.name then planted.ready = planted.lua(env, states[part.name]) ~= false end
				local diff = stateDiff(states[part.name], env, before)
				if diff then return part.label .. diff end
				if part.helpers then
					referenceHelpers(reference, env)
					diff = stateDiff(states.helpers, env, before)
					if diff then return "helpers: " .. diff end
				end
			end)
			restore(before, buckets)
			if planted and planted.undo then planted.undo() end
			if not ok then return tostring(err) end
			if err then return err end
		end
	end
end
-- Whether Lua raises too, if Rust says so
local function wrongRaise(refused, part, env)
	if not refused:match("^raises") then return false end
	local before, buckets = remember(env)
	local ok = pcall(references[part.name].defence, env, env.player)
	restore(before, buckets)
	return ok
end

-- Entries of data.powerStatList that nothing writes after the primary defences. Checked at the end of calcs.perform,
-- and again after calcs.buildDefenceEstimations, which a calculator without EHP leaves out.
local FINAL = { "Life", "Mana", "Spirit", "Armour", "Evasion", "EnergyShield", "EnergyShieldRecoveryCap", "Ward", "Str", "Dex", "Int", "TotalAttr",
	"BlockChance", "SpellBlockChance", "SpellSuppressionChance", "EffectiveLootRarityMod" }
-- The output of the last state that candidate compared
local compared
local function finalDiff(frame, output)
	for _, stat in ipairs(FINAL) do
		if not same(frame[stat], output[stat]) then return ("final %s: Rust %s, Lua %s"):format(stat, show(frame[stat]), show(output[stat])) end
	end
end

local previous
-- Runs message in Rust and the reference on env, and compares everything.
-- Returns why Rust refused the candidate, or nil.
local function candidate(label, env, message)
	local why = D.compare(base.build.pointer, env)
	if why then mismatch(label, "exported data: " .. why) return "mismatch" end
	local states, reached, refused, part = statesOf(message)
	if refused and wrongRaise(refused, part, env) then mismatch(label, "Rust would raise, Lua does not: " .. refused) end
	if not refused then
		local code = PARTS[#PARTS].code
		assert(run(message, code), "the second run refused")
		local bytes = stateText()
		-- The candidate before and this one again: nothing may stay behind.
		if previous then
			if not run(previous.message, code) or stateText() ~= previous.bytes then mismatch(label, "the candidate before has another result now") end
			if not run(message, code) or stateText() ~= bytes then mismatch(label, "the second run differs") end
			stats.repeated = stats.repeated + 1
		end
		previous = { message = message, bytes = bytes }
	end
	-- A refusal of a later part says nothing against the parts before it.
	local err = compare(env, states)
	if err then
		mismatch(label, err)
		return "mismatch"
	end
	for _, i in ipairs(reached) do stats.reached[i] = (stats.reached[i] or 0) + 1 end
	compared = states.primary and states.primary.frames[base.player]
	return refused
end

local function symbol(name)
	local id = base.symbols[name]
	if not id then
		id = lib.pob_shadow_symbol(base.pointer, name, #name)
		assert(id ~= NONE, "no symbol for " .. name)
		base.symbols[name] = id
	end
	return id
end
local function buffer()
	local words, n = {}, 0
	local self = {}
	function self.put(word)
		n = n + 1
		words[n] = assert(word, "the pack lacks a row")
	end
	function self.number(value)
		number.number = value
		self.put(number.words[0])
		self.put(number.words[1])
	end
	function self.finish() return { ffi.new("uint32_t[?]", n, words), n } end
	return self
end
local TABLES = { output = 0, condition = 1, multiplier = 2 }
-- A value of nil removes the key.
local function putValue(w, map, key, value)
	w.put(assert(TABLES[map], map))
	w.put(symbol(key))
	w.put(value == nil and 3 or value == false and 1 or value == true and 2 or 0)
	w.number(type(value) == "number" and value or 0)
end
-- A message with the whole live buckets of the changed names, and old values of what the parts write
local function encodeState(env, changed)
	local w, count = buffer(), 0
	for _, names in pairs(changed) do
		for _ in pairs(names) do count = count + 1 end
	end
	w.put(count)
	for db, names in pairs(changed) do
		for name in pairs(names) do
			w.put(db == env.modDB and 0 or 1)
			w.put(symbol(name))
			w.put(#db.mods[name])
			for _, mod in ipairs(db.mods[name]) do
				w.put(base.rowIds[mod])
				w.put(0)
				w.number(0)
			end
		end
	end
	w.put(#base.old)
	for _, entry in ipairs(base.old) do putValue(w, entry.map, entry.key, entry.value) end
	return w.finish()
end

-- States made from the base build, so that every branch is compared, also one that no fixture reaches.
-- Each case has modifiers as name, type, value, ModFlag and tag, and may change a skill that reserves,
-- the player or the environment.
-- `refused` is the only reason that Rust may give, if `when` holds for the build. With "raises" Lua has
-- to raise as well. `order` also tests the order of queries and writes in that state.
local function flags(...)
	local list = {}
	for i, name in ipairs({ ... }) do list[i] = { name, "FLAG", true } end
	return list
end
-- A skill that is active and reserves
-- Turns the reserving skill number at of the list, or the last one, into Enduring Legacy.
local function enduringLegacy(set, player, at)
	local reserving = { }
	for _, skill in ipairs(player.activeSkillList) do
		if skill.skillTypes[SkillType.HasReservation] then reserving[#reserving + 1] = skill end
	end
	local own = reserving[math.min(at, #reserving)]
	if not own then return end
	local supported = { }
	for i, skill in ipairs(reserving) do
		if skill ~= own then
			local instance = { }
			set(skill.activeEffect, "srcInstance", instance)
			set(skill.skillData, "spiritReservationFlat", 30 + i)
			supported[instance] = true
		end
	end
	set(own.activeEffect, "srcInstance", { nameSpec = "Enduring Legacy", supportEffect = { isSupporting = supported } })
	for i, pool in ipairs(POOLS) do set(own.skillData, "enduringLegacyReservationFlat" .. pool, 7 * i) end
end

local function anyReserving(env, test)
	for _, skill in ipairs(env.player.activeSkillList) do
		if skill.skillTypes[SkillType.HasReservation] and not skill.skillTypes[SkillType.ReservationBecomesCost]
			and (skill.actor == env.player or skill.skillData.reservesInAllWeaponSets) and (not test or test(skill)) then return true end
	end
	return false
end
-- GetStat finds the Mana that this skill reserves, unless the build has no Mana
local function readsOwnMana(skill)
	return skill.skillTypes[SkillType.Aura] and skill.buffList and skill.buffList[1] and skill.buffList[1].name == skill.skillCfg.skillName
end
-- The configuration: whether effects of the enemy count, and "Unlucky" of the hit pool
local function config(effective, worstOf, input)
	return function(set, env)
		set(env, "mode_effective", effective)
		set(env.configInput, "EHPUnluckyWorstOf", worstOf)
		for key, value in pairs(input or {}) do set(env.configInput, key, value or nil) end
	end
end
-- Items with these base values. A list is for Armour, Evasion, EnergyShield, Life, Mana and Ward.
local function wearing(items)
	return function(set, player)
		for _, slot in ipairs({ "Helmet", "Gloves", "Boots", "Body Armour", "Weapon 2", "Weapon 3" }) do
			local values = items[slot]
			set(player.itemList, slot, values and { armourData = {}, GetArmourDataValue = function(_, name)
				for i, known in ipairs({ "Armour", "Evasion", "EnergyShield", "Life", "Mana", "Ward" }) do
					if name == known then return values[i] end
				end
			end } or nil)
		end
	end
end
local ARMOURED = wearing({ Helmet = { 311, 0, 97, 0, 0, 41 }, Gloves = { 0, 203, 57, 0, 0, 0 }, Boots = { 123.5, 77.25, 0, 0, 0, 33 },
	["Body Armour"] = { 1201, 903, 407, 0, 0, 209 }, ["Weapon 2"] = { 0, 411, 0, 0, 0, 0 }, ["Weapon 3"] = { 217, 0, 61, 0, 0, 0 } })
-- An x for which the square of 1 - x / 100 depends on LuaJIT's compiler
local function splitSquare()
	for i = 1, 1e6 do
		local x = 40 + i / 1024
		local y = 1 - x / 100
		if y * y ~= math.pow(y, 2) then return x end
	end
end
jit.off(splitSquare)
local CASES = {
	-- The number of the modifiers from orderRows. The first state has something for conversions to work on, and a
	-- negative number shows where the slice takes the lower of two.
	{ { "FireResist", "BASE", 21, source = "Tree:1" }, { "ColdResist", "BASE", 22, source = "Tree:1" }, { "LightningResist", "BASE", 23, source = "Tree:1" }, { "ChaosResist", "BASE", 24, source = "Tree:1" },
		{ "FireResistMax", "BASE", 8, source = "Tree:1" }, { "ColdResistMax", "BASE", 9, source = "Tree:1" }, { "LightningResistMax", "BASE", 10, source = "Tree:1" }, { "ChaosResistMax", "BASE", 11, source = "Tree:1" },
		order = 37 },
	{ order = -37 },
	-- orderRows cannot test this write, as one name is queried on both sides of it.
	{ { "DoubleBodyArmourDefence", "FLAG", true, nil, { type = "StatThreshold", stat = "WardOnBody Armour", threshold = 250, upper = true } },
		player = wearing({ ["Body Armour"] = { 0, 0, 407, 0, 0, 209 } }) },
	-- Nor these, as the names of the next queries come before and after the writes. tests names the writes.
	{ { "Speed", "INC", 3, nil, { type = "PerStat", stat = "AttackDodgeChanceOverCap", actor = "enemy" }, enemy = true },
		{ "Speed", "INC", 5, nil, { type = "PerStat", stat = "SpellDodgeChanceOverCap", actor = "enemy" }, enemy = true },
		{ "LowLifePercentage", "BASE", 0.6, nil, { type = "StatThreshold", stat = "enemySkillTime", threshold = 10 } },
		{ "Nightguard", "BASE", 71, nil, { type = "StatThreshold", stat = "BaseChaosDamageReductionWhenHit", threshold = 10 } },
		tests = { "AttackDodgeChanceOverCap", "SpellDodgeChanceOverCap", "enemySkillTime", "BaseChaosDamageReductionWhenHit" } },
	-- The rows of orderRows make a chance lucky and unlucky at once.
	{ { "SpellSuppressionChance", "BASE", 30 }, { "SpellSuppressionChanceIsLucky", "FLAG", true, nil, { type = "StatThreshold", stat = "SpellSuppressionEffect", threshold = 90 } },
		{ "SpellSuppressionChanceIsUnlucky", "FLAG", true, nil, { type = "StatThreshold", stat = "EffectiveSpellSuppressionChance", threshold = 25, upper = true } }, env = config(true) },
	-- 0 times infinity is not a number.
	{ { "Nightguard", "INC", 1 / 0 } },
	{ { "MinimumActionSpeed", "MAX", 108 } },
	{ { "MaximumActionSpeedReduction", "MAX", 10 }, { "ActionSpeed", "INC", -37 } },
	{ { "MaximumActionSpeedReduction", "MAX", 0 }, { "MinimumActionSpeed", "MAX", 130 } },
	{ { "MaximumActionSpeedReduction", "MAX", 10 }, { "MinimumActionSpeed", "MAX", 130 } },
	{ { "UnaffectedBySlows", "FLAG", true }, { "ActionSpeed", "INC", -37 }, { "ActionSpeed", "INC", 9 }, { "TemporalChainsActionSpeed", "INC", -20 } },
	{ { "TemporalChainsActionSpeed", "INC", -20 }, { "ActionSpeed", "INC", 9 } },
	{ { "TemporalChainsActionSpeed", "INC", -99 } },
	flags("DoubleBodyArmourDefence"), flags("Unbreakable"), flags("Unbreakable", "IronReflexes"), flags("DoubleBodyArmourDefence", "Unbreakable", "IronReflexes"),
	{ { "FireMaxResConvertToCold", "BASE", 50 }, { "FireResistMax", "BASE", 7 }, { "ColdMaxResConvertToChaos", "BASE", 40 } },
	{ { "FireResConvertToCold", "BASE", 30 }, { "FireResConvertToChaos", "BASE", 45 }, { "FireResist", "BASE", 71 }, { "FireResist", "INC", 13 }, { "FireResist", "MORE", 11 } },
	-- The amount is taken once, before the first new modifier, and 0 adds none.
	{ { "FireMaxResConvertToFire", "BASE", 50 }, { "FireMaxResConvertToChaos", "BASE", 30 }, { "FireResistMax", "BASE", 7 }, { "ChaosMaxResConvertToFire", "BASE", 10 } },
	{ { "FireResConvertToFire", "BASE", 30 }, { "FireResConvertToChaos", "BASE", 45 }, { "FireResist", "BASE", 71 } },
	{ { "LightningMaxResConvertToFire", "BASE", 10 }, { "LightningResConvertToFire", "BASE", 10 } },
	{ { "ColdResConvertToCold", "BASE", 30 }, { "ColdResist", "INC", 13 }, { "ColdResist", "MORE", 11 }, { "ColdResist", "BASE", 40 } },
	{ { "ElementalResistMaxIsHighestResistMax", "FLAG", true }, { "ColdResistMax", "BASE", 4 }, { "ChaosResistMax", "BASE", 12 } },
	{ { "FireResist", "OVERRIDE", 33.7 }, { "ChaosResistMax", "OVERRIDE", 78.9 } },
	{ { "TotemFireResist", "OVERRIDE", 33.7 }, { "TotemColdResistMax", "OVERRIDE", 20.9 } },
	{ { "FireResist", "INC", 13 }, { "ElementalResist", "MORE", 7 }, { "ElementalResist", "BASE", 61 } },
	{ { "ColdResist", "INC", -130 }, { "ColdResist", "BASE", 61 }, { "TotemColdResist", "INC", -130 }, { "TotemColdResist", "BASE", 61 } },
	{ { "ElementalResist", "BASE", 200.6 }, { "ChaosResist", "BASE", 190.4 } },
	{ { "ElementalResist", "BASE", -500.6 }, { "ChaosResist", "BASE", -90.6 } },
	-- A maximum below the minimum
	{ { "ElementalResistMax", "BASE", -400 }, { "TotemElementalResistMax", "BASE", -400 } },
	{ { "FireResist", "BASE", 21.6, "Dot" }, { "ChaosResist", "BASE", -21.6, "Dot" } },
	{ { "TotemElementalResist", "INC", 10 }, { "TotemChaosResist", "MORE", 10 }, { "TotemElementalResistMax", "BASE", 3 }, { "TotemChaosResist", "BASE", 14 } },
	{ { "TotemElementalResist", "BASE", 100 }, { "TotemChaosResist", "BASE", -400 } },
	{ { "ElementalResistMax", "BASE", 40 }, { "ChaosResistMax", "BASE", 40 }, { "ElementalResist", "BASE", 200 }, { "TotemFireResistMax", "BASE", 70 } },
	{ { "MaxBlockChanceModsApplyMaxResist", "FLAG", true }, { "BlockChanceMax", "BASE", 6 }, { "ElementalResist", "BASE", 200 } },
	{ { "MaxBlockChanceModsApplyMaxResist", "FLAG", true }, { "BlockChanceMax", "OVERRIDE", 55 }, { "ElementalResist", "BASE", 200 } },
	-- A bonus that lifts the maximum over the cap
	{ { "MaxBlockChanceModsApplyMaxResist", "FLAG", true }, { "BlockChanceMax", "BASE", 40 }, { "ElementalResist", "BASE", 200 }, { "ElementalResistMax", "BASE", 5 } },
	{ { "LowLifePercentage", "BASE", 0.65 }, { "FullLifePercentage", "BASE", 0.9 } },
	-- Modifiers that read what was written a moment before
	{ { "ColdResistMax", "BASE", 1, nil, { type = "PerStat", stat = "ColdResistTotal", div = 5 } }, { "ColdResist", "BASE", 500 }, { "ColdResistMax", "BASE", -60 } },
	{ { "FullLifePercentage", "BASE", 0.1, nil, { type = "PerStat", stat = "LowLifePercentage", div = 5 } }, { "LowLifePercentage", "BASE", 0.45 } },
	-- Only the source Base stays behind.
	{ { "FireResConvertToCold", "BASE", 30 }, { "FireResist", "BASE", 71, source = "Basement" }, { "FireResist", "BASE", 37, source = "Base" }, { "FireResist", "BASE", 11, source = "Base:x" },
		{ "FireMaxResConvertToCold", "BASE", 30 }, { "FireResistMax", "BASE", 7, source = "Basement" }, { "FireResistMax", "BASE", 3, source = "Base" } },
	{ { "LowManaPercentage", "BASE", 0.99 }, { "LowLifePercentage", "BASE", 0.99 }, { "LowSpiritPercentage", "BASE", 0.01 } },
	{ { "LowLifePercentage", "BASE", 1 }, { "LowManaPercentage", "BASE", 1 } },
	{ { "ExtraLife", "BASE", 33 }, { "LifeTotal", "BASE", 40 }, { "ManaTotal", "BASE", 12 }, { "Life", "INC", 7 }, { "Life", "MORE", 9 }, { "LifeConvertToEnergyShield", "BASE", 20 } },
	{ { "ManaConvertToArmour", "BASE", 70 }, { "ManaConvertToEvasion", "BASE", 60 }, { "ManaTotal", "BASE", 500 }, { "LifeTotal", "BASE", -1e6 }, { "SpiritTotal", "BASE", -1e6 } },
	{ { "Life", "OVERRIDE", 1234 }, { "Spirit", "OVERRIDE", 77 } },
	{ { "Mana", "OVERRIDE", 0 }, { "Reserved", "INC", 1, nil, { type = "PerStat", stat = "ManaReservedPercent" } } },
	flags("ChaosInoculation"),
	{ { "ChaosInoculation", "FLAG", true }, { "ExtraLifeReserved", "BASE", 100 } },
	{ { "ExtraLifeReserved", "BASE", 13 }, { "ExtraManaReserved", "BASE", 7 }, { "ExtraSpiritReserved", "BASE", -5 }, { "Spirit", "BASE", 100 } },
	{ { "ExtraSpirit", "BASE", 10 }, { "Spirit", "BASE", 400 } },
	flags("ManaCostGainAsReservation"), flags("LifeCostGainAsReservation"),
	{ { "ManaCostGainAsReservation", "FLAG", true }, { "LifeCostGainAsReservation", "FLAG", true }, { "ManaCostBase", "BASE", 11 }, { "LifeCostBase", "BASE", 17 } },
	{ { "ManaCostGainAsReservation", "FLAG", true }, { "LifeCostGainAsReservation", "FLAG", true }, { "ManaCostBase", "BASE", 11 }, { "LifeCostBase", "BASE", 17 },
		skill = function(set, skill)
			set(skill.activeEffect.grantedEffectLevel, "cost", { Life = 5, Mana = 13 })
			set(skill.skillData, "spiritReservationFlat", 3)
			set(skill.skillData, "lifeReservationFlat", 3)
		end },
	{ { "Reserved", "MORE", -100 } }, { { "Reserved", "INC", -100 } },
	-- Two factors below 0 have a product above it.
	{ { "Reserved", "MORE", -150 }, { "Reserved", "INC", -200 } },
	{ { "Reserved", "INC", 23 }, { "SpiritReserved", "INC", 9 }, { "LifeReserved", "INC", 4 }, { "ManaReserved", "INC", 3 } },
	{ { "Reserved", "MORE", 23 }, { "SpiritReserved", "MORE", -9 }, { "LifeReserved", "MORE", 4 }, { "ManaReserved", "MORE", 3 } },
	{ { "ReservationEfficiency", "INC", 23 }, { "SpiritReservationEfficiency", "INC", 9 }, { "LifeReservationEfficiency", "INC", 4 } },
	{ { "ReservationEfficiency", "INC", -150 } },
	{ { "ReservationEfficiency", "MORE", 17 }, { "ManaReservationEfficiency", "MORE", 9 } },
	{ { "ReservationMultiplier", "MORE", 33.33 }, skill = function(set, skill) set(skill.skillData, "spiritReservationFlat", 400) end },
	-- The multiplier counts up to its fourth digit. More rounds to two for each store, so the difference is the
	-- last bit of a product of two stores. It shows only in an amount that ends in a half.
	{ { "ReservationMultiplier", "MORE", 26 }, skill = function(set, skill)
		local mods, cfg = skill.skillModList, skill.skillCfg
		local multiplier = mods:More(cfg, "ReservationMultiplier")
		local function reserved(flat, multiplier)
			return round(flat * multiplier * (100 + mods:Sum("INC", cfg, "SpiritReserved", "Reserved")) / 100 * mods:More(cfg, "SpiritReserved", "Reserved")
				/ (1 + mods:Sum("INC", cfg, "SpiritReservationEfficiency", "ReservationEfficiency") / 100) / mods:More(cfg, "SpiritReservationEfficiency", "ReservationEfficiency"))
		end
		for flat = 1, multiplier ~= floor(multiplier, 4) and 20000 or 0 do
			if reserved(flat, multiplier) ~= reserved(flat, floor(multiplier, 4)) then return set(skill.skillData, "spiritReservationFlat", flat) end
		end
	end },
	{ { "HasUncancellableReservation", "FLAG", true }, { "Spirit", "BASE", 100 } },
	{ { "LifeReservePercentPerSpirit", "BASE", -0.3 }, skill = function(set, skill) set(skill.skillData, "spiritReservationFlat", 30) end },
	{ skill = function(set, skill)
		set(skill.skillData, "spiritReservationFlat", -30)
		set(skill.skillData, "lifeReservationPercent", -7)
	end },
	-- 0 is a value of its own.
	{ skill = function(set, skill)
		set(skill.skillData, "spiritReservationPercent", 0)
		set(skill.activeEffect.grantedEffectLevel, "spiritReservationPercent", 12)
	end },
	{ { "LifeReservePercentPerSpirit", "BASE", 0.3 }, skill = function(set, skill) set(skill.skillData, "spiritReservationPercent", 10) end },
	{ skill = function(set, skill)
		for i, pool in ipairs({ "life", "mana", "spirit" }) do
			set(skill.activeEffect.grantedEffectLevel, pool .. "ReservationFlat", 7 * i)
			set(skill.activeEffect.grantedEffectLevel, pool .. "ReservationPercent", 3 * i)
		end
	end },
	{ { "BloodMagicReserved", "FLAG", true }, skill = function(set, skill)
		set(skill.skillData, "manaReservationFlat", 21)
		set(skill.skillData, "manaReservationPercent", 13)
	end },
	{ { "BloodMagicReserved", "FLAG", true }, skill = function(set, skill)
		set(skill.skillData, "ManaReservationFlatForced", 21)
		set(skill.skillData, "ManaReservationPercentForced", 13)
	end },
	{ { "BloodMagicReserved", "FLAG", true }, skill = function(set, skill)
		set(skill.skillData, "LifeReservationFlatForced", 21)
		set(skill.skillData, "LifeReservationPercentForced", 13)
	end },
	{ { "ReservationEfficiency", "INC", 23 }, skill = function(set, skill)
		for pool, value in pairs({ life = 31, mana = 47, spirit = 5 }) do
			set(skill.skillData, pool .. "ReservationFlat", value)
			set(skill.skillData, pool .. "ReservationPercent", value / 3)
		end
	end },
	{ { "HasUncancellableReservation", "FLAG", true }, skill = function(set, skill)
		for i, pool in ipairs(POOLS) do
			set(skill.skillData, pool .. "ReservationFlatForced", 10 + i)
			set(skill.skillData, pool .. "ReservationPercentForced", 3.5 + i)
		end
	end },
	{ skill = function(set, skill)
		set(skill, "activeMineCount", 3)
		set(skill.skillData, "manaReservationFlat", 21)
		set(skill.skillData, "lifeReservationPercent", 7)
	end },
	{ { "MinionFreeSpiritCount", "BASE", 1 }, skill = function(set, skill)
		set(skill.skillTypes, SkillType.MultipleReservation, true)
		if skill.socketGroup then set(skill.socketGroup, "groupCount", 4) end
	end },
	{ { "MinionFreeSpiritCount", "BASE", 9 }, skill = function(set, skill) set(skill.skillTypes, SkillType.MultipleReservation, true) end },
	{ skill = function(set, skill)
		set(skill.skillTypes, SkillType.MultipleReservation, true)
		if skill.socketGroup then set(skill.socketGroup, "groupCount", 3) end
	end },
	{ skill = function(set, skill)
		set(skill.skillCfg, "skillName", "Blood Sacrament")
		set(skill, "activeStageCount", 2)
		set(skill.skillData, "lifeReservationFlat", 21)
		set(skill.skillData, "lifeReservationPercent", 7)
	end },
	{ skill = function(set, skill)
		set(skill.skillTypes, SkillType.HasReservation, nil)
		set(skill.skillData, "SupportedByAutoexertion", true)
	end },
	{ skill = function(set, skill) set(skill.skillTypes, SkillType.ReservationBecomesCost, true) end },
	{ skill = function(set, skill)
		if not skill.activeEffect.srcInstance then return end
		set(skill.skillTypes, SkillType.IsBlasphemy, true)
		set(skill.activeEffect.srcInstance, "supportEffect", { isSupporting = { a = true, b = true } })
		for i, pool in ipairs(POOLS) do set(skill.skillData, "blasphemyReservationFlat" .. pool, 7 * i) end
	end },
	-- Enduring Legacy at either end of the list, supporting every other skill that reserves
	{ player = function(set, player) enduringLegacy(set, player, 1) end },
	{ player = function(set, player) enduringLegacy(set, player, math.huge) end },
	{ { "BloodMagicReserved", "FLAG", true }, { "LifeReservePercentPerSpirit", "BASE", 0.3 }, player = function(set, player) enduringLegacy(set, player, 1) end },
	-- Life overridden beside Chaos Inoculation
	{ { "Life", "OVERRIDE", 900 }, { "ChaosInoculation", "FLAG", true } },
	{ { "Life", "OVERRIDE", 900 }, { "Life", "BASE", 300 }, { "Life", "INC", 13 }, { "ChaosInoculation", "FLAG", true } },
	{ { "AncestralBond", "FLAG", true }, skill = function(set, skill)
		set(skill.skillTypes, SkillType.HasReservation, nil)
		set(skill.skillTypes, SkillType.SummonsTotem, true)
		if skill.socketGroup then set(skill.socketGroup, "groupCount", 2) end
	end },
	{ skill = function(set, skill)
		set(skill, "actor", {})
		set(skill.skillData, "reservesInAllWeaponSets", true)
	end },
	{ skill = function(set, skill) set(skill, "actor", {}) end },
	{ minion = "Companion: " }, { minion = "Spectre: " },
	{ { "BaseBlockChanceMax", "BASE", 5 }, { "BlockChanceMax", "BASE", 6 }, { "BlockChance", "BASE", 99 } },
	{ { "BaseBlockChanceMax", "BASE", 95 }, { "BaseSpellBlockChanceMax", "BASE", 95 }, { "BlockChance", "BASE", 99 }, { "SpellBlockChance", "BASE", 99 } },
	{ { "BlockChanceMax", "OVERRIDE", 55 }, { "BlockChance", "BASE", 99 }, { "SpellBlockChance", "BASE", 9 } },
	{ { "ReplaceShieldBlock", "OVERRIDE", 31 }, { "BlockChance", "INC", 17 }, { "BlockChance", "MORE", 21 } },
	{ { "MaxBlockIfNotBlockedRecently", "FLAG", true }, { "ProjectileBlockChance", "BASE", 8 } },
	{ { "BaseBlockChanceMax", "BASE", 40 }, { "BlockChanceMax", "BASE", 40 }, { "ProjectileBlockChance", "BASE", 8 }, { "BlockChance", "INC", 17 }, { "BlockChance", "BASE", 20 }, { "BlockChance", "MORE", 21 } },
	{ { "SpellBlockChanceMaxIsBlockChanceMax", "FLAG", true }, { "SpellBlockChance", "BASE", 99 }, { "BlockChanceMax", "BASE", -9 } },
	flags("MaxSpellBlockIfNotBlockedRecently"),
	{ { "SpellBlockChanceIsBlockChance", "FLAG", true }, { "BlockChance", "BASE", 99 }, { "ProjectileBlockChance", "BASE", 8 } },
	{ { "SpellBlockChanceMax", "BASE", -11 }, { "SpellBlockChance", "BASE", 99 }, { "ProjectileSpellBlockChance", "BASE", 5 } },
	{ { "SpellBlockChanceMax", "BASE", 70 }, { "SpellBlockChance", "BASE", 13 }, { "SpellBlockChance", "INC", 19 }, { "BlockChance", "INC", 17 }, { "BlockChance", "MORE", 21 }, { "ProjectileSpellBlockChance", "BASE", 5 } },
	{ { "BlockChance", "BASE", -30 } },
	{ player = function(set, player) set(player.itemList, "Weapon 3", player.itemList["Weapon 2"]) end },
	{ { "CannotBlockAttacks", "FLAG", true }, { "BlockChance", "BASE", 20 }, { "SpellBlockChance", "BASE", 13 } },
	{ { "CannotBlockSpells", "FLAG", true }, { "BlockChance", "BASE", 20 }, { "SpellBlockChance", "BASE", 13 } },
	{ { "CannotBeBlocked", "FLAG", true, enemy = true }, { "BlockChance", "BASE", 20 }, { "SpellBlockChance", "BASE", 13 } },
	{ { "Nightguard", "BASE", 90 }, { "Nightguard", "INC", 17 }, { "ReservedNightguard", "BASE", 30 } },
	{ { "Nightguard", "BASE", 10 }, { "ReservedNightguard", "BASE", 30 } },
	{ { "FireDamageReduction", "BASE", 12 }, { "ElementalDamageReduction", "BASE", 9 }, { "ChaosDamageReduction", "BASE", -9 }, { "FireDamageReductionWhenHit", "BASE", -4 }, { "PhysicalDamageReductionWhenHit", "BASE", 14 } },
	{ { "FireDamageReduction", "BASE", 90 }, { "FireDamageReductionMax", "MAX", 60 }, { "DamageReductionMax", "MAX", 70 }, { "ColdDamageReduction", "BASE", 95 },
		{ "FireDamageReductionWhenHit", "BASE", 14 }, { "ColdDamageReductionWhenHit", "BASE", -14 } },
	-- No maximum above 0
	{ { "ElementalResistMaxIsHighestResistMax", "FLAG", true }, { "ElementalResistMax", "BASE", -200 }, { "ChaosResistMax", "BASE", 12 } },
	{ { "ElementalResistMaxIsHighestResistMax", "FLAG", true }, { "FireResistMax", "OVERRIDE", 90 }, { "ColdResistMax", "OVERRIDE", 90 } },
	-- Refused for good
	{ { "GrantReservedLifeAsAura", "LIST", { mod = { name = "Life", type = "BASE", value = 1, flags = 0, keywordFlags = 0 } } }, refused = "reserved pool granted as an aura" },
	{ { "GrantReservedSpiritAsAura", "LIST", { mod = { name = "Life", type = "BASE", value = 1, flags = 0, keywordFlags = 0 } } }, refused = "reserved pool granted as an aura" },
	{ { "MaximumBlockAttackChanceIsEqualToParent", "FLAG", true }, refused = "maximum block of another actor" },
	{ { "MaximumBlockAttackChanceIsEqualToPartyMember", "FLAG", true }, refused = "maximum block of another actor" },
	{ { "BlockAttackChanceIsEqualToParent", "FLAG", true }, refused = "block chance of another actor" },
	{ { "BlockAttackChanceIsEqualToPartyMember", "FLAG", true }, refused = "block chance of another actor" },
	{ { "Reserved", "INC", 1, nil, { type = "PerStat", stat = "ManaReservedPercent" } }, refused = "reservation depends on the order of pools",
		when = function(env) return env.modDB:Override(nil, "Mana") ~= 0 and anyReserving(env, readsOwnMana) end },
	{ skill = function(set, skill) set(skill.skillCfg, "skillName", nil) end, refused = "raises: attempt to index field 'skillName'",
		when = anyReserving },
	{ skill = function(set, skill)
		set(skill.skillTypes, SkillType.IsBlasphemy, true)
		set(skill.activeEffect, "srcInstance", nil)
	end, refused = "raises: attempt to index field 'srcInstance'", when = anyReserving },
	{ skill = function(set, skill)
		set(skill.skillCfg, "skillName", "Spectre: Test")
		set(skill.activeEffect, "srcInstance", nil)
	end, refused = "raises: attempt to index field 'srcInstance'", when = anyReserving },
	-- The rest is for the primary defences.
	{ { "BlockChanceIsLucky", "FLAG", true }, { "SpellBlockChanceIsUnlucky", "FLAG", true }, { "BlockChance", "BASE", 30 }, { "SpellBlockChance", "BASE", 13 },
		{ "reduceEnemyBlock", "BASE", 7, enemy = true }, env = config(true) },
	{ { "ProjectileBlockChanceIsLucky", "FLAG", true }, { "SpellProjectileBlockChanceIsLucky", "FLAG", true }, { "ProjectileBlockChanceIsUnlucky", "FLAG", true },
		{ "BlockChance", "BASE", 50 }, { "SpellBlockChance", "BASE", 25 }, env = config(true, 2) },
	{ { "BlockChance", "BASE", 5 }, { "reduceEnemyBlock", "BASE", 70, enemy = true }, env = config(true, 4) },
	{ { "BlockChance", "BASE", 50 }, { "BlockChanceIsLucky", "FLAG", true }, { "reduceEnemyBlock", "BASE", 7, enemy = true },
		{ "SpellSuppressionChance", "BASE", 30 }, { "SpellSuppressionChanceIsLucky", "FLAG", true }, { "AttackDodgeChance", "BASE", 30 },
		{ "DodgeChanceIsUnlucky", "FLAG", true }, env = config(false) },
	{ { "BlockChance", "BASE", 30 }, { "SpellBlockChance", "BASE", 13 }, env = config(true, 0.25) },
	{ { "BlockEffect", "BASE", 35 } }, { { "BlockEffect", "BASE", 100 } },
	-- The pools before the defences are not those before the block chances.
	{ { "Life", "BASE", 1, nil, { type = "PerStat", stat = "BlockEffect" } }, { "Armour", "BASE", 3, nil, { type = "PerStat", stat = "Life" } } },
	-- Rows with copied tags. An empty cfg passes tags that no cfg does not.
	{ { "ArmourAppliesToEnergyShieldRecharge", "FLAG", true }, { "ImprovedArmourAppliesToEnergyShieldRecharge", "MAX", 55 },
		{ "Armour", "INC", 13, "Attack", { type = "Multiplier", var = "Extra", limit = 30, limitTotal = true } },
		{ "ArmourAndEvasion", "INC", 17.5, nil, { type = "PerStat", stat = "Life", div = 100, limit = 7, limitTotal = true } },
		{ "Armour", "INC", 11, nil, { type = "Multiplier", var = "Level", div = 7, limit = 5, limitTotal = true }, source = "Tree:1" },
		{ "Defences", "INC", 9, nil, { type = "PercentStat", stat = "Mana", percent = 3, limit = 40, limitTotal = true, globalLimit = 9, globalLimitKey = "Extra" } },
		{ "Defences", "INC", -21, nil, { type = "Condition", var = "Extra", neg = true } }, { "Defences", "INC", 9, nil, { type = "Multiplier", var = "Level", limit = 5 } } },
	{ { "ArmourAppliesToEnergyShieldRecharge", "FLAG", true }, { "Defences", "INC", 9, "Dot", { type = "Condition", varList = { "Extra", "Other" }, neg = true } },
		{ "Armour", "INC", 9, nil, { type = "Multiplier", var = "Level", limit = 5, limitTotal = true } } },
	{ { "MovementSpeedAppliesToEnergyShieldRecharge", "FLAG", true }, { "ManaRegenAppliesToEnergyShieldRecharge", "FLAG", true }, { "LifeRegenAppliesToManaRegen", "FLAG", true },
		{ "MovementSpeed", "INC", 10.5, "Attack", { type = "SlotName", slotName = "Boots", neg = true } }, { "MovementSpeed", "INC", 13, nil, { type = "SlotName", slotName = "Boots" } },
		{ "ManaRegen", "INC", 21, nil, { type = "Multiplier", var = "Level", div = 9, limit = 3, limitTotal = true } }, { "ManaRegen", "INC", 9, nil, { type = "SlotName", slotName = "Boots", neg = true } },
		{ "LifeRegen", "INC", 31, "Spell", { type = "PerStat", stat = "Life", div = 100 } }, { "LifeRegen", "INC", 7, nil, { type = "SlotName", slotName = "Boots", neg = true } } },
	{ { "LifeRegenAppliesToManaRegen", "FLAG", true }, { "LifeRegen", "INC", 31, nil, { type = "Condition", var = "Extra", neg = true }, { type = "Condition", var = "Other", neg = true } } },
	-- The only keyword flag that a query without keywords passes
	{ { "ArmourAppliesToEnergyShieldRecharge", "FLAG", true }, { "Defences", "INC", 9, keywords = "MatchAll" },
		{ "MovementSpeedAppliesToEnergyShieldRecharge", "FLAG", true }, { "MovementSpeed", "INC", 13, keywords = "MatchAll" } },
	-- The first of two flags gives the source.
	{ { "EnergyShieldIncreasedByOvercappedColdRes", "FLAG", true, source = "One" }, { "EnergyShieldIncreasedByOvercappedColdRes", "FLAG", true, source = "Two" },
		{ "ColdResist", "BASE", 133.7 }, { "EnergyShield", "BASE", 301 } },
	{ { "EnergyShieldIncreasedByUncappedColdRes", "FLAG", true, source = "One" }, { "ArmourIncreasedByUncappedFireRes", "FLAG", true, source = "Two" },
		{ "ArmourIncreasedByOvercappedFireRes", "FLAG", true }, { "EvasionRatingIncreasedByUncappedColdRes", "FLAG", true, source = "Three" },
		{ "EvasionRatingIncreasedByUncappedLightningRes", "FLAG", true }, { "EvasionRatingIncreasedByOvercappedColdRes", "FLAG", true },
		{ "EvasionRatingIncreasedByOvercappedLightningRes", "FLAG", true }, { "AilmentThresholdIncreasedByUncappedChaosRes", "FLAG", true },
		{ "ColdResist", "BASE", 133.7 }, { "FireResist", "BASE", 151 }, { "LightningResist", "BASE", 177 }, { "ChaosResist", "BASE", 111 },
		{ "EnergyShield", "BASE", 301 }, { "Armour", "BASE", 401 }, { "Evasion", "BASE", 501 } },
	-- Both raise Energy Shield, so the order of the new rows shows.
	{ { "EnergyShieldIncreasedByUncappedColdRes", "FLAG", true, source = "One" }, { "EnergyShieldIncreasedByOvercappedColdRes", "FLAG", true, source = "Two" },
		{ "ColdResist", "BASE", 133.7 }, { "EnergyShield", "BASE", 301 } },
	-- Items
	{ player = ARMOURED },
	-- Only what is above 0 counts for the sums of the items and is converted per slot.
	{ { "ArmourConvertToEvasion", "BASE", 50 }, { "EvasionConvertToWard", "BASE", 50 }, { "EnergyShieldConvertToArmour", "BASE", 50 }, { "WardConvertToEnergyShield", "BASE", 50 },
		player = wearing({ Helmet = { -311, -203, -97, 0, 0, -41 }, ["Body Armour"] = { 1201, 903, 407, 0, 0, 209 } }) },
	{ { "DoubleBodyArmourDefence", "FLAG", true }, player = ARMOURED },
	{ { "Unbreakable", "FLAG", true }, player = ARMOURED },
	{ { "Unbreakable", "FLAG", true }, { "IronReflexes", "FLAG", true }, { "DoubleBodyArmourDefence", "FLAG", true }, player = ARMOURED },
	{ { "IronReflexes", "FLAG", true }, player = ARMOURED },
	{ { "ConvertBodyArmourArmourEvasionToWard", "FLAG", true }, { "BodyArmourArmourEvasionToWardPercent", "BASE", 35 }, player = ARMOURED },
	{ { "ConvertBodyArmourArmourEvasionToWard", "FLAG", true }, { "BodyArmourArmourEvasionToWardPercent", "BASE", 30.7 }, player = ARMOURED },
	{ { "EnergyShieldToWard", "FLAG", true }, { "ConvertArmourESToLife", "FLAG", true }, { "EnergyShield", "INC", 31 }, { "Ward", "INC", 17 }, { "Ward", "BASE", 29 }, { "Defences", "MORE", 9 },
		{ "EnergyShield", "INC", 23, nil, { type = "SlotName", slotName = "Helmet" } }, player = ARMOURED },
	{ { "ConvertArmourESToLife", "FLAG", true }, { "EnergyShield", "BASE", 31 }, player = ARMOURED },
	{ { "Armour", "INC", 20, nil, { type = "SlotName", slotName = "Body Armour" } }, { "EnergyShield", "MORE", 21, nil, { type = "SlotName", slotNameList = { "Helmet", "Gloves" } } },
		{ "Evasion", "INC", 33, nil, { type = "SlotName", slotName = "Weapon 2" } }, { "ArmourAndEvasion", "INC", 7, nil, { type = "SlotName", slotName = "Boots" } },
		{ "Ward", "INC", 7, nil, { type = "SlotName", slotName = "Boots" } }, { "Defences", "INC", 5, nil, { type = "SlotName", slotName = "Weapon 3" } }, player = ARMOURED },
	{ { "EnergyShield", "MORE", 21, nil, { type = "SlotName", slotName = "Helmet" } }, player = ARMOURED },
	-- The order of two products shows at the limit of what a number holds, that of two sums at the end of the integers.
	{ { "Armour", "INC", 1e8 }, { "Armour", "MORE", -99 }, player = wearing({ Helmet = { 1e304, 0, 0, 0, 0, 0 } }) },
	{ { "Armour", "BASE", 1 }, { "ArmourTotal", "BASE", -2 }, player = wearing({ Helmet = { 2 ^ 53, 0, 0, 0, 0, 0 } }) },
	-- Conversion
	{ { "ArmourConvertToLife", "BASE", 11.3 }, { "EvasionConvertToMana", "BASE", 3.3 }, { "WardConvertToLife", "BASE", 7.7 }, player = ARMOURED },
	{ { "ArmourConvertToEvasion", "BASE", 50 }, { "Evasion", "INC", 33, nil, { type = "SlotName", slotName = "Body Armour" } }, { "Armour", "INC", 40 },
		{ "ArmourTotal", "BASE", 103 }, player = ARMOURED },
	{ { "ArmourGainAsEvasion", "BASE", -10 }, { "Armour", "BASE", 333 }, player = ARMOURED },
	{ { "ArmourConvertToLife", "BASE", 40 }, { "EvasionConvertToMana", "BASE", 30 }, { "EnergyShieldConvertToWard", "BASE", 50 }, { "WardConvertToArmour", "BASE", 25 },
		{ "ArmourTotal", "BASE", 103 }, { "EvasionTotal", "BASE", 57 }, { "EnergyShieldTotal", "BASE", 31 }, { "WardTotal", "BASE", 11 }, { "ArmourAndEvasion", "BASE", 211 }, player = ARMOURED },
	{ { "ArmourConvertToEvasion", "BASE", 20 }, { "ArmourConvertToEnergyShield", "BASE", 30 }, { "ArmourConvertToLife", "BASE", 10 }, { "ArmourGainAsWard", "BASE", 15 }, { "ArmourGainAsMana", "BASE", 5 },
		{ "Armour", "BASE", 333 }, { "Armour", "INC", 40 }, { "Evasion", "MORE", 13 }, player = ARMOURED },
	{ { "ArmourConvertToEvasion", "BASE", 70 }, { "ArmourConvertToEnergyShield", "BASE", 60 }, { "Armour", "BASE", 333 }, { "ArmourTotal", "BASE", 103 }, player = ARMOURED },
	{ { "EvasionConvertToArmour", "BASE", 130 }, { "Evasion", "BASE", 333 }, { "Evasion", "INC", 14 }, player = ARMOURED },
	-- The cap of a rate comes before the sum of all, which counts negative ones and that of the resource to itself.
	{ { "ArmourConvertToEvasion", "BASE", 130 }, { "ArmourConvertToLife", "BASE", -30 }, { "EvasionConvertToEvasion", "BASE", 40 }, { "EvasionConvertToMana", "BASE", 20 },
		{ "Armour", "BASE", 333 }, { "Evasion", "BASE", 211 }, player = ARMOURED },
	{ { "EvasionCannotBeConverted", "FLAG", true }, { "EvasionConvertToArmour", "BASE", 100 }, { "EvasionGainAsArmour", "BASE", 11 }, { "Evasion", "BASE", 333 }, player = ARMOURED },
	{ { "LifeConvertToEnergyShield", "BASE", 35 }, { "ManaConvertToEnergyShield", "BASE", 45 }, { "ManaGainAsArmour", "BASE", 150 }, { "LifeGainAsEvasion", "BASE", 11.3 }, { "LifeGainAsMana", "BASE", 7.7 },
		{ "ManaTotal", "BASE", 57 }, { "LifeTotal", "BASE", 31 } },
	{ { "ManaCannotBeConverted", "FLAG", true }, { "ManaConvertToEnergyShield", "BASE", 45 } },
	{ { "WardGainAsEnergyShield", "BASE", 50 }, { "WardGainAsLife", "BASE", 50 }, { "DoubleBodyArmourDefence", "FLAG", true }, { "Ward", "BASE", 90 }, player = ARMOURED },
	{ { "Armour", "OVERRIDE", 777 }, { "ArmourConvertToEvasion", "BASE", 50 }, { "Ward", "OVERRIDE", 55 }, player = ARMOURED },
	{ { "Defences", "OVERRIDE", 100 }, { "Defences", "BASE", 31 } },
	{ { "Mana", "OVERRIDE", 100 }, { "Life", "OVERRIDE", 300 }, { "ManaGainAsEnergyShield", "BASE", 50 }, { "LifeGainAsWard", "BASE", 50 } },
	-- Modifiers that read what is being calculated
	-- 0 from every slot times an infinite factor is no number.
	{ { "Ward", "INC", 1 / 0 }, { "ArmourAndEvasion", "INC", 1 / 0 } },
	{ { "Armour", "BASE", 333 }, { "Armour", "INC", 1, nil, { type = "PerStat", stat = "Armour", div = 100 } }, { "Evasion", "BASE", 333 },
		{ "Evasion", "INC", 1, nil, { type = "PerStat", stat = "Armour", div = 100 } }, { "EnergyShield", "BASE", 1, nil, { type = "PerStat", stat = "Evasion", div = 10 } },
		{ "MeleeEvasion", "INC", 1, nil, { type = "PerStat", stat = "Armour", div = 100 } }, { "Life", "BASE", 1, nil, { type = "PerStat", stat = "EnergyShield", div = 10 } },
		{ "Mana", "INC", 1, nil, { type = "PerStat", stat = "Evasion", div = 100 } }, { "Nightguard", "BASE", 1, nil, { type = "PerStat", stat = "Armour", div = 10 } }, player = ARMOURED },
	{ { "EvadeChance", "INC", 1, nil, { type = "PerStat", stat = "EvadeChance", div = 5 } }, { "ProjectileEvadeChance", "INC", 1, nil, { type = "PerStat", stat = "MeleeEvadeChance", div = 5 } },
		{ "SpellEvadeChance", "INC", 1, nil, { type = "PerStat", stat = "ProjectileEvadeChance", div = 5 } }, { "Evasion", "BASE", 2000 },
		{ "SpellSuppressionEffect", "BASE", 1, nil, { type = "PerStat", stat = "DeflectChance", div = 5 } }, { "DeflectionRating", "BASE", 900 } },
	-- Energy Shield and its cap
	{ { "EnergyShield", "OVERRIDE", 500.4 }, { "CannotHaveES", "FLAG", true }, { "EnergyShield", "BASE", 90 } },
	{ { "ArmourDefense", "MAX", 40 } }, { { "ArmourDefense", "MAX", -40 } }, { { "ArmourDefense", "MAX", 57.3 } },
	{ { "ArmourTotal", "BASE", -1e6 }, { "EvasionTotal", "BASE", -1e6 }, { "WardTotal", "BASE", -1e6 }, { "EnergyShieldTotal", "BASE", -1e6 }, { "SpellEvasion", "INC", -200 } },
	{ { "MeleeEvasion", "INC", 11 }, { "ProjectileEvasion", "INC", 23 }, { "SpellEvasion", "MORE", -31 }, { "SpellProjectileEvasion", "MORE", 47 }, { "Evasion", "BASE", 1777 } },
	{ { "ArmourESRecoveryCap", "FLAG", true }, { "EnergyShield", "BASE", 5000 }, { "Armour", "BASE", 100 } },
	{ { "EvasionESRecoveryCap", "FLAG", true }, { "EnergyShield", "BASE", 5000 }, { "Evasion", "BASE", 100 }, env = config(true, nil, { conditionLowEnergyShield = true }) },
	{ { "ArmourESRecoveryCap", "FLAG", true }, { "EvasionESRecoveryCap", "FLAG", true }, { "EnergyShield", "BASE", 5000 }, { "Evasion", "BASE", 100 }, { "Armour", "BASE", 200 }, { "ArmourAndEvasion", "INC", 50 } },
	{ { "ArmourESRecoveryCap", "FLAG", true }, { "EvasionESRecoveryCap", "FLAG", true }, { "EnergyShield", "BASE", 500 }, { "Evasion", "BASE", 100 }, { "Armour", "BASE", 20000 } },
	{ { "ArmourESRecoveryCap", "FLAG", true }, { "Armour", "BASE", 1e6 }, { "EnergyShield", "BASE", 500 }, env = function(set, env) set(env.configInput, "conditionLowEnergyShield", false) end },
	{ { "EnergyShield", "BASE", 5000 }, env = config(true, nil, { conditionLowEnergyShield = true }) },
	-- Evading. Mind that an accuracy of 0 hits always. A low one shows its fraction.
	{ { "SpellEvasion", "INC", -200 }, { "Evasion", "BASE", 1777 } },
	{ { "Accuracy", "INC", -99.95, enemy = true }, { "Evasion", "MORE", -90 } }, { { "Accuracy", "INC", -99.97, enemy = true }, { "DeflectionRating", "BASE", 17 } },
	{ { "EnemyAccuracyDistancePenalty", "FLAG", true }, { "Multiplier:enemyDistance", "BASE", 70 }, { "Accuracy", "INC", -99.9, enemy = true }, { "DeflectionRating", "BASE", 17 } },
	{ { "EvadeChanceMax", "MAX", 20 }, { "MeleeEvadeChance", "INC", -80 }, { "Evasion", "BASE", 20000 } },
	{ { "EnemyAccuracyDistancePenalty", "FLAG", true }, { "Multiplier:enemyDistance", "BASE", 70 }, { "Evasion", "BASE", 3000 }, { "Accuracy", "BASE", 777, enemy = true } },
	{ { "EnemyAccuracyDistancePenalty", "FLAG", true }, { "Multiplier:enemyDistance", "BASE", 700 }, { "Evasion", "BASE", 3000 }, { "Accuracy", "BASE", 777, enemy = true } },
	{ { "EnemyAccuracyDistancePenalty", "FLAG", true }, { "Multiplier:enemyDistance", "BASE", -700 }, { "Evasion", "BASE", 3000 }, { "Accuracy", "INC", 23, enemy = true } },
	{ { "CannotEvade", "FLAG", true }, { "AlwaysEvade", "FLAG", true } }, { { "CannotBeEvaded", "FLAG", true, enemy = true } }, flags("AlwaysEvade"),
	{ { "EvadeChance", "BASE", 9 }, { "HitChance", "INC", -20, enemy = true }, { "HitChance", "MORE", 5, enemy = true }, { "Evasion", "BASE", 1777 } },
	{ { "EvadeChance", "BASE", 300 }, { "EvadeChanceMax", "MAX", 60 } }, { { "EvadeChance", "BASE", 300 } }, { { "EvadeChance", "BASE", -300 } },
	{ { "MeleeEvadeChance", "INC", 40 }, { "ProjectileEvadeChance", "INC", -20 }, { "SpellEvadeChance", "MORE", -30 }, { "SpellProjectileEvadeChance", "MORE", 11 }, { "EvadeChance", "INC", 3 }, { "Evasion", "BASE", 1777 }, { "UnluckyEvade", "FLAG", true } },
	{ { "MeleeEvadeChance", "INC", 40 }, { "Evasion", "BASE", 1777 } }, { { "ProjectileEvadeChance", "INC", 40 }, { "Evasion", "BASE", 1777 } },
	{ { "SpellEvadeChance", "INC", 40 }, { "Evasion", "BASE", 1777 }, { "UnluckyEvade", "FLAG", true } },
	{ { "MeleeEvadeChance", "INC", 40 }, { "SpellEvadeChance", "INC", 40 }, { "Evasion", "BASE", 1777 } },
	{ { "MeleeEvadeChance", "INC", 40 }, { "ProjectileEvadeChance", "INC", 40 }, { "SpellProjectileEvadeChance", "INC", 7 }, { "Evasion", "BASE", 1777 } },
	-- Melee and spells with projectiles alone are equal.
	{ { "MeleeEvadeChance", "INC", 100 }, { "SpellProjectileEvadeChance", "INC", 100 }, { "Evasion", "BASE", 1777 } },
	-- Deflection
	{ { "DeflectionRating", "BASE", 400 }, { "DeflectionRating", "INC", 30 }, { "DeflectionRating", "MORE", 9 }, { "EvasionGainAsDeflection", "BASE", 31 }, { "ArmourGainAsDeflection", "BASE", 17 },
		{ "Evasion", "BASE", 1777 }, { "Armour", "BASE", 977 }, { "DeflectEffect", "BASE", 15 } },
	{ { "DeflectionRating", "BASE", 1400 }, { "DeflectIsLucky", "FLAG", true }, { "DeflectEffect", "BASE", 150 } }, { { "DeflectEffect", "BASE", -150 } },
	-- Suppression
	{ { "SpellSuppressionChance", "BASE", 120 }, { "ConvertSpellSuppressionToSpellDodge", "FLAG", true }, { "SpellSuppressionEffect", "BASE", 11 }, { "SpellDodgeChanceMax", "BASE", 41 } },
	{ { "SpellSuppressionChance", "BASE", 30 }, { "SpellSuppressionChance", "OVERRIDE", 25 }, { "ConvertSpellSuppressionToSpellDodge", "FLAG", true }, { "SpellDodgeChanceMax", "BASE", 41 }, { "SpellSuppressionEffect", "BASE", -200 } },
	{ { "SpellSuppressionChance", "BASE", 31 }, { "ConvertSpellSuppressionToSpellDodge", "FLAG", true }, { "SpellDodgeChanceMax", "BASE", 41 } },
	{ { "SpellSuppressionChance", "BASE", 120 }, { "SpellSuppressionChance", "OVERRIDE", 135 } },
	{ { "SpellSuppressionChance", "BASE", 50 }, { "CannotBeSuppressed", "FLAG", true, enemy = true } },
	{ { "SpellSuppressionChance", "BASE", 50 }, { "SpellSuppressionChanceIsLucky", "FLAG", true }, env = config(true) },
	{ { "SpellSuppressionChance", "BASE", 30 }, { "SpellSuppressionChanceIsUnlucky", "FLAG", true }, env = config(true, 2) },
	-- Dodge and the time of an enemy skill
	{ { "AttackDodgeChance", "BASE", 90 }, { "SpellDodgeChance", "BASE", 80 }, { "SpellDodgeChanceMax", "OVERRIDE", 35 }, { "SpellDodgeChanceMax", "BASE", 60 }, { "reduceEnemyDodge", "BASE", 70, enemy = true }, env = config(true) },
	{ { "AttackDodgeChance", "BASE", 30 }, { "SpellDodgeChance", "BASE", 20 }, { "SpellDodgeChanceMax", "BASE", 60 }, { "reduceEnemyDodge", "BASE", 7, enemy = true }, { "DodgeChanceIsUnlucky", "FLAG", true }, env = config(true) },
	{ { "AttackDodgeChance", "BASE", 30 }, { "SpellDodgeChance", "BASE", 20 }, { "SpellDodgeChanceMax", "BASE", 60 }, { "CannotBeDodged", "FLAG", true, enemy = true } },
	{ { "AttackDodgeChance", "BASE", 90 }, { "SpellDodgeChance", "BASE", 80 }, { "SpellDodgeChanceMax", "BASE", 60 }, env = config(true) },
	{ { "AttackDodgeChance", "BASE", 30 }, { "SpellDodgeChance", "BASE", 20 }, { "SpellDodgeChanceMax", "BASE", 60 }, { "reduceEnemyDodge", "BASE", 70, enemy = true }, env = config(true) },
	{ { "AttackDodgeChance", "BASE", 33.3 }, { "SpellDodgeChance", "BASE", 18.1 }, { "SpellDodgeChanceMax", "BASE", 60 }, { "DodgeChanceIsUnlucky", "FLAG", true }, env = config(true) },
	-- 0 is true in Lua.
	{ { "SpellDodgeChance", "BASE", 20 }, { "SpellDodgeChanceMax", "OVERRIDE", 0 }, { "SpellDodgeChanceMax", "BASE", 60 } },
	{ env = config(true, nil, { enemySpeed = 0 }) },
	{ { "Speed", "INC", 33, enemy = true }, env = config(true, nil, { enemySpeed = 1234 }) }, { { "Speed", "INC", 37, enemy = true }, env = config(true, nil, { enemySpeed = 1777 }) },
	{ { "Speed", "INC", 33, enemy = true }, { "ActionSpeed", "INC", -21, enemy = true }, env = config(true, nil, { enemySpeed = 1234 }) },
	{ env = function(set, env)
		set(env.configInput, "enemySpeed", nil)
		set(env.configPlaceholder, "enemySpeed", nil)
	end },
	{ env = function(set, env)
		set(env.configInput, "enemySpeed", nil)
		set(env.configPlaceholder, "enemySpeed", 811)
	end },
	-- Refused by the primary defences
	{ env = config(true, 3), refused = "luck is not a power of 2" },
	{ env = config(true, 0), refused = "luck is not a power of 2" },
	{ { "SpellSuppressionChance", "OVERRIDE", splitSquare() }, { "SpellSuppressionChanceIsLucky", "FLAG", true }, env = config(true), refused = "x ^ 2 depends on LuaJIT's compiler" },
	{ { "ArmourAppliesToEnergyShieldRecharge", "FLAG", true }, { "Defences", "INC", 9, nil, { type = "Multiplier", var = "Level", limitTotal = true } },
		refused = "raises: attempt to perform arithmetic on a nil value" },
	{ { "ArmourAppliesToEnergyShieldRecharge", "FLAG", true }, { "Defences", "INC", 9, nil, { type = "Condition", var = "Extra", neg = true, limit = 5, limitTotal = true } },
		refused = "converted tag has an unread limitTotal" },
	{ { "ArmourAppliesToEnergyShieldRecharge", "FLAG", true }, { "Defences", "INC", 9, nil, { type = "Multiplier", var = "Level", limit = "5", limitTotal = true } },
		refused = "converted limit is not a number" },
}

-- Changes env as the case says. set(t, key, value) changes a table, so that made can undo it.
local function arrange(env, case, set)
	local changed = {}
	for _, mod in ipairs(case.made) do
		local db = mod.enemy and env.enemyDB or env.modDB
		db:AddMod(mod.row)
		changed[db] = changed[db] or {}
		changed[db][mod.row.name] = true
	end
	for _, skill in ipairs(env.player.activeSkillList) do
		if skill.skillTypes[SkillType.HasReservation] then
			if case.skill then case.skill(set, skill) end
			local instance = skill.activeEffect.srcInstance
			if case.minion and instance then
				set(skill.skillCfg, "skillName", case.minion .. "Test")
				set(skill, "minion", { minionData = { name = "Test", companionReservation = 27, spectreReservation = 44 } })
				set(instance, "nameSpec", instance.nameSpec)
				set(instance, "displayEffect", { grantedEffect = {} })
			end
		end
	end
	if case.player then case.player(set, env.player) end
	if case.env then case.env(set, env) end
	return changed
end
-- Runs body(set) and undoes what it changed.
local function undone(env, body)
	local undo = {}
	local function set(t, key, value)
		undo[#undo + 1] = { t, key, rawget(t, key) }
		rawset(t, key, value)
	end
	local before, buckets = remember(env)
	local ok, result = pcall(body, set)
	for i = #undo, 1, -1 do rawset(undo[i][1], undo[i][2], undo[i][3]) end
	restore(before, buckets)
	return ok, result
end
local function mapOf(env, map) return map == "condition" and env.modDB.conditions or env.player.output end
local function setOld(env, set, old)
	for _, entry in ipairs(old) do set(mapOf(env, entry.map), entry.key, entry.value) end
end

local function made(env, case)
	return select(2, undone(env, function(set)
		local changed = arrange(env, case, set)
		setOld(env, set, base.old)
		local build, refused = D.capture(env)
		if not build then return "data: " .. refused end
		local message = encodeState(env, changed)
		local expected = case.refused
		if case.when and not case.when(env) then expected = nil end
		local states, reached, text, part = statesOf(message, build)
		if text then
			if text ~= expected then return "refused: " .. text end
			if wrongRaise(text, part, env) then return "Rust would raise, Lua does not" end
			stats.refusals[text] = (stats.refusals[text] or 0) + 1
		elseif expected then
			return "not refused"
		end
		for _, i in ipairs(reached) do stats.made[i] = (stats.made[i] or 0) + 1 end
		return compare(env, states)
	end))
end

---------------------------------------------------------------------------
-- Order

-- The queries that take a type first, and the type that the others look for
local TYPED = { Sum = true, Tabulate = true, HasMod = true, SumPositiveValues = true, SumNegativeValues = true }
local TYPE_OF = { More = "MORE", Flag = "FLAG", Override = "OVERRIDE", Max = "MAX", List = "LIST" }
-- What the reference of a part and its helpers write to the output and the conditions of the player, and what
-- they look for in his modifiers, in this order
local function trace(env, part)
	local events = {}
	undone(env, function(set)
		local function watch(owner, field, map)
			local real = owner[field]
			set(owner, field, setmetatable({}, { __index = real, __newindex = function(_, key, value)
				events[#events + 1] = { map = map, key = key, value = value }
				real[key] = value
			end }))
		end
		watch(env.player, "output", "output")
		watch(env.modDB, "conditions", "condition")
		local function listen(store, method, kind)
			local own = store[method]
			set(store, method, function(self, ...)
				local first = kind and 2 or 3
				for i = first, select("#", ...) do
					local name = select(i, ...)
					-- Not what tags look for
					if name and not name:find(":", 1, true) then events[#events + 1] = { query = name, type = kind or (...) } end
				end
				return own(self, ...)
			end)
		end
		local stores = { env.modDB }
		for _, skill in ipairs(env.player.activeSkillList) do stores[#stores + 1] = skill.skillModList end
		for _, store in ipairs(stores) do
			for method in pairs(TYPED) do listen(store, method) end
			for method, kind in pairs(TYPE_OF) do listen(store, method, kind) end
		end
		references[part.name].defence(env, env.player)
		if part.helpers then referenceHelpers(references[part.name], env) end
	end)
	return events
end
-- A value that the slice never writes there, so that both wrong flags show. A condition has to change with the
-- write, for the test of the order.
local function oldValue(map, value)
	if type(value) == "number" then return value * 2 + 21 end
	if map == "condition" then return not value or nil end
	return 21
end
-- How many queries on both sides of a write have a modifier that depends on it
local AROUND = 6
-- Modifiers that have an effect only if a query sees the output or condition of another moment: before the
-- write that comes first in Lua, or after the one that comes later. None has an effect if the order is right.
-- Returns them with the names of the writes that they test, and of those that no modifier can test.
local function orderRows(traces, start, number)
	local rows, seen, tested, open = {}, {}, {}, {}
	-- The value at every query of that name and type
	local function values(entry, query)
		local list = {}
		for _, events in ipairs(traces) do
			local value = start(entry)
			for _, event in ipairs(events) do
				if event.map == entry.map and event.key == entry.key then value = event.value
				elseif event.query == query.query and event.type == query.type then list[#list + 1] = value or false end
			end
		end
		return list
	end
	-- right is what the query has to see, and wrong what it would see
	local function add(entry, query, right, wrong)
		local tag
		if entry.map == "condition" then
			if not right == not wrong then return false end
			tag = { type = "Condition", var = entry.key, neg = not wrong or nil }
			for _, value in ipairs(values(entry, query)) do
				if not value == not wrong then return false end
			end
		else
			-- GetStat gives 0 for nil and false.
			right, wrong = right or 0, wrong or 0
			if right == true or wrong == true then return false end
			local threshold = (right + wrong) / 2
			if right == wrong or threshold ~= threshold or math.abs(threshold) == math.huge then return false end
			tag = { type = "StatThreshold", stat = entry.key, threshold = threshold, upper = wrong < right or nil }
			for _, value in ipairs(values(entry, query)) do
				value = value or 0
				if value == true or value == threshold or (value < threshold) == (wrong < right) then return false end
			end
		end
		local id = table.concat({ entry.key, query.type, query.query, tostring(tag.threshold), tostring(tag.upper), tostring(tag.neg) }, " ")
		if not seen[id] then
			seen[id] = true
			local value = query.type == "FLAG" or query.type == "LIST" or number
			rows[#rows + 1] = { row = modLib.createMod(query.query, query.type, value, "Order", 0, 0, tag) }
		end
		return true
	end
	for _, events in ipairs(traces) do
		for i, entry in ipairs(events) do
			-- No threshold shows a flag, and GetStat calculates two outputs itself. ORDER in shadow_defence.py names them.
			if entry.map == "condition" or type(entry.value) == "number" and entry.key ~= "ManaReservedPercent" and entry.key ~= "LifeReservedPercent" then
				local before = start(entry)
				for j = 1, i - 1 do
					if events[j].map == entry.map and events[j].key == entry.key then before = events[j].value end
				end
				for _, step in ipairs({ 1, -1 }) do
					local j, left, any = i + step, AROUND, nil
					while events[j] and left > 0 and not (events[j].map == entry.map and events[j].key == entry.key) do
						if events[j].query then
							left = left - 1
							local right, wrong = entry.value, before
							if step < 0 then right, wrong = before, entry.value end
							any = add(entry, events[j], right, wrong) or any or false
						end
						j = j + step
					end
					if step == 1 and any then tested[entry.key] = true
					elseif step == 1 and any == false then open[entry.key] = true end
				end
			end
		end
	end
	return rows, tested, open
end

-- Rows that the steps of the boundary append before calcs.defence, in the order of MISC.rows in
-- NativeBoundary.lua. The candidate has another value, except for a flag. The comparison with Lua also shows
-- a difference between the lists.
local APPENDED = {
	{ "ActionSpeed", "INC", 0, "Chill" },
	{ "ActionSpeed", "INC", 0, "Freeze" },
	{ "Multiplier:RageEffect", "BASE", 0, "Base" },
	{ "Multiplier:Rage", "BASE", 0, "Base" },
	{ "Damage", "MORE", 0, "Rage", "Spell" },
	{ "Damage", "MORE", 0, "Rage", "Attack" },
	{ "Condition:HaveMaximumRage", "FLAG", true, "" },
}
-- Every output and multiplier that CalcPerform.lua names
local written = {}
for line in io.lines("src/Modules/CalcPerform.lua") do
	for name in line:gmatch("output%.([%a_][%w_]*)") do written[name] = true end
	for name in line:gmatch('multipliers%["([^"]+)"%]') do written[name] = true end
end

-- Packs the second base pass. NativeBoundary compares it with the first one.
local function attach(env, snap)
	local skills, cfgs = {}, {}
	for i, skill in ipairs(env.player.activeSkillList) do skills[i], cfgs[i] = skill.skillModList, skill.skillCfg end
	-- Node modifiers that a candidate may add, and one row per counter
	local extra = new("ModList"):ModList()
	extra.actor = env.player
	for i = 0, #snap.rowList do extra:AddMod(snap.rowList[i]) end
	-- The modifiers that applyEnemyModifiers may add to the enemy for a candidate, with the source that it gives them
	local applied = {}
	local function apply(mod)
		local nested = mod.name == "EnemyModifier" and type(mod.value) == "table" and mod.value.mod
		if nested and not applied[nested] then
			applied[nested] = modLib.setSource(copyTable(nested), nested.source or mod.source)
			extra:AddMod(applied[nested])
		end
	end
	for i = 0, #snap.rowList do apply(snap.rowList[i]) end
	for _, mod in ipairs(env.modDB.mods.EnemyModifier or {}) do apply(mod) end
	local counters = {}
	for code = 0, 4 do
		counters[code] = modLib.createMod(COUNTERS[code], "BASE", 1)
		extra:AddMod(counters[code])
	end
	local appended = {}
	for k, row in ipairs(APPENDED) do
		appended[k] = modLib.createMod(row[1], row[2], row[3], row[4], row[5] and ModFlag[row[5]] or 0)
		extra:AddMod(appended[k])
	end
	-- Tags, so that the pack has the text of every name that the steps before calcs.defence may write
	for name in pairs(written) do extra:AddMod(modLib.createMod("Shadow", "BASE", 0, "Shadow", 0, 0, { type = "PerStat", stat = name })) end
	local old, known = {}, {}
	for _, part in ipairs(PARTS) do
		for _, event in ipairs(trace(env, part)) do
			if event.map then
				local id = event.map .. event.key
				if not known[id] then
					known[id] = { map = event.map, key = event.key }
					old[#old + 1] = known[id]
					-- A tag, so that the pack has the text
					extra:AddMod(modLib.createMod("Shadow", "BASE", 0, "Shadow", 0, 0, { type = "PerStat", stat = event.key }))
				end
				known[id].value = oldValue(event.map, event.value)
			end
		end
	end
	for _, case in ipairs(CASES) do
		for _, key in ipairs(case.tests or {}) do stats.tested[key] = true end
		case.made = {}
		for i, mod in ipairs(case) do
			case.made[i] = { row = modLib.createMod(mod[1], mod[2], mod[3], mod.source or "Shadow", mod[4] and ModFlag[mod[4]] or 0, mod.keywords and KeywordFlag[mod.keywords] or 0, unpack(mod, 5)), enemy = mod.enemy }
			extra:AddMod(case.made[i].row)
		end
	end
	local orders = {}
	for i, case in ipairs(CASES) do
		if case.order then
			local traces, own
			local ok, err = undone(env, function(set)
				arrange(env, case, set)
				setOld(env, set, old)
				local at = {}
				for _, map in ipairs({ "output", "condition" }) do
					for key, value in pairs(mapOf(env, map)) do at[map .. key] = value end
				end
				traces = {}
				for j, part in ipairs(PARTS) do traces[j] = trace(env, part) end
				local rows, tested, open = orderRows(traces, function(entry)
					return at[entry.map .. entry.key]
				end, case.order)
				for key in pairs(tested) do stats.tested[key] = true end
				for key in pairs(open) do stats.open[key] = true end
				own = rows
			end)
			assert(ok, err)
			for _, mod in ipairs(own) do extra:AddMod(mod.row) end
			for _, mod in ipairs(case.made) do own[#own + 1] = mod end
			orders[#orders + 1] = setmetatable({ made = own, name = "order " .. i }, { __index = case })
		end
	end
	local stores = { extra }
	for _, store in ipairs(skills) do stores[#stores + 1] = store end

	local bytes, overlay
	local proxy = wrapStore({
		pob_store_load = function(message, size, pointer)
			bytes = ffi.string(message, size)
			pointer[0] = nil
			return 0
		end,
		pob_store_apply = function(_, message, size)
			overlay = ffi.string(message, size)
			return 0
		end,
		pob_store_reset = function() end,
		pob_store_free = function() end,
	})
	local handle = proxy.pack(env.modDB, stores, cfgs)
	if handle.broken then return nil, "pack: " .. handle.broken end
	local build, why = D.capture(env)
	if not build then return nil, "data: " .. why end
	local a = handle.arena
	local words = { a.actors.map[env.player], a.actors.map[env.enemy], a.stores.map[env.modDB], a.stores.map[env.enemyDB] }
	for _, store in ipairs(skills) do words[#words + 1] = a.stores.map[store] end
	local pointer, reason = ffi.new("PobShadow *[1]"), ffi.new("char[512]")
	local list = ffi.new("uint32_t[?]", #words, words)
	if lib.pob_shadow_load(bytes, #bytes, list, #words, pointer, reason, 512) ~= 0 then return nil, "load: " .. ffi.string(reason) end
	if timing > 0 then
		local function median(name, body)
			local samples = {}
			for i = 1, timing do
				local t = clock()
				body()
				samples[i] = (clock() - t) * 1e6
			end
			table.sort(samples)
			out[#out + 1] = ("dcapture\t%s\t%.0f\t%.0f\t%.0f"):format(name, samples[math.ceil(timing / 2)], samples[1], samples[timing])
		end
		median("stores", function() proxy.pack(env.modDB) end)
		median("stores+skills", function() proxy.pack(env.modDB, skills) end)
		median("stores+skills+cfgs", function() proxy.pack(env.modDB, skills, cfgs) end)
		median("all with node rows", function() proxy.pack(env.modDB, stores, cfgs) end)
		median("data", function() D.capture(env) end)
		median("load", function()
			local other = ffi.new("PobShadow *[1]")
			lib.pob_shadow_load(bytes, #bytes, list, #words, other, reason, 512)
			lib.pob_shadow_free(other[0])
		end)
		out[#out + 1] = ("dsize\tskills=%d\tskillRows=%d\tbytes=%d"):format(#skills, (function()
			local n = 0
			for _, store in ipairs(skills) do
				while store and store ~= env.modDB do n, store = n + #store, store.parent end
			end
			return n
		end)(), #bytes)
	end
	for nested, copy in pairs(applied) do a.rows.map[nested] = a.rows.map[nested] or a.rows.map[copy] end
	local buckets = {}
	for side, db in pairs({ player = env.modDB, enemy = env.enemyDB }) do
		buckets[side] = {}
		for name, bucket in pairs(db.mods) do buckets[side][name] = { unpack(bucket) } end
	end
	return { env = env, player = a.actors.map[env.player], handle = handle, message = function() return overlay end, build = build, pointer = ffi.gc(pointer[0], lib.pob_shadow_free), actors = a.actors.list, rows = a.rows.list,
		rowIds = a.rows.map, refs = a.refs.list, counters = counters, appended = appended, buckets = buckets, symbols = {}, messages = {}, old = old, orders = orders }
end

-- Store rows by the ids of the boundary, which has the first base pass
local function mapRows(bound)
	local ids = {}
	for side, buckets in pairs(base.buckets) do
		for name, rows in pairs(bound.state[side].buckets) do
			for i, mod in ipairs(rows) do ids[bound.arenaIndexOf[mod]] = base.rowIds[buckets[name][i]] end
		end
	end
	for id = 0, bound.arenaCount - 1 do ids[id] = ids[id] or base.rowIds[bound.arenaRows[id]] end
	return ids
end
local function encode(result, bound)
	base.ids = base.ids or mapRows(bound)
	local w = buffer()
	local put, putNumber = w.put, w.number
	put(#result.buckets + #result.enemyBuckets)
	for i = 1, #result.buckets + #result.enemyBuckets do
		local bucket = result.buckets[i] or result.enemyBuckets[i - #result.buckets]
		put(result.buckets[i] and 0 or 1)
		put(symbol(bucket.name))
		put(#bucket.rows)
		for _, id in ipairs(bucket.rows) do
			local value
			if id >= bound.arenaCount + 5 then
				local k = id - bound.arenaCount - 5
				local appended = base.appended[k - 2]
				put(appended and base.rowIds[appended] or base.ids[bound.arenaIndexOf[bound.writtenRows[k]]])
				value = assert(result.fresh[k])
				if value == true then
					assert(appended and appended.value == true, "a flag for a row with a number")
					value = nil
				end
			elseif id >= bound.arenaCount then
				put(base.rowIds[base.counters[id - bound.arenaCount]])
				value = assert(result.counters[id - bound.arenaCount])
			else
				put(base.ids[id])
			end
			put(value and 1 or 0)
			putNumber(value or 0)
		end
	end
	put(#result.values)
	for _, entry in ipairs(result.values) do putValue(w, entry.key.map, entry.key.name, entry.value) end
	return w.finish()
end

-- A candidate with every row that the steps before calcs.defence append and with changed and removed values, as
-- the boundary returns it. No fixture has a served candidate that comes to its maximum Rage.
local function changedCandidate(env)
	local why = select(2, undone(env, function(set)
		local result = { buckets = {}, enemyBuckets = {}, counters = {}, fresh = {}, values = {} }
		local rows, count, known = {}, 0, {}
		for _, row in ipairs(APPENDED) do
			if not known[row[1]] then
				local bucket = { name = row[1], rows = {} }
				known[row[1]], result.buckets[#result.buckets + 1] = bucket, bucket
				for i, mod in ipairs(env.modDB.mods[row[1]] or {}) do
					rows[count], bucket.rows[i], count = mod, count, count + 1
				end
			end
		end
		for k, row in ipairs(APPENDED) do
			local value = row[2] == "FLAG" or 3 * k + 0.5
			local own = known[row[1]].rows
			own[#own + 1], result.fresh[k + 2] = count + 5 + k + 2, value
			env.modDB:AddMod(modLib.createMod(row[1], row[2], value, row[4], row[5] and ModFlag[row[5]] or 0))
		end
		local maps = { output = env.player.output, condition = env.modDB.conditions, multiplier = env.modDB.multipliers }
		for i, entry in ipairs({ { "output", "TotalCharges", 41.5 }, { "output", "PowerChargesMax" }, { "multiplier", "PowerCharge", 42.5 },
			{ "multiplier", "TotalCharges" }, { "condition", "FullLife", not env.modDB.conditions.FullLife }, { "condition", "DexHigherThanInt" } }) do
			local map, name, value = unpack(entry, 1, 3)
			if same(maps[map][name], value) then return "no change of " .. map .. " " .. name end
			result.values[i] = { key = { map = map, name = name }, value = value }
			set(maps[map], name, value)
		end
		base.ids = nil
		local message = encode(result, { arenaCount = count, arenaRows = rows, state = { player = { buckets = {} }, enemy = { buckets = {} } } })
		base.ids = nil
		local states, _, refused = statesOf(message)
		return refused and "refused: " .. refused or compare(env, states)
	end))
	if why then mismatch("candidate with every change", why) end
end

-- The number next to x
local function lastBit(x)
	number.number = x
	number.words[0] = bit.bxor(number.words[0], 1)
	return number.number
end
-- Pure functions on values that builds have and on the edges
local function helpers()
	local reference = references.block
	-- Deflection 25 against accuracy 9 gives a chance not to deflect of exactly 62.5.
	local values = { 9, 25, -1000, -1, -0.5, 0, 0.5, 0.999, 1, 1.5, 75, 100, 333.25, 1234, 5000, 20000.5, 1e6 }
	math.randomseed(1)
	for _ = 1, 60 do values[#values + 1] = math.floor(math.random() * 1e6) / 8 end
	local calls = {
		[0] = function(x, y) return reference.hitChance(x, y) end,
		function(x, y) return reference.hitChance(x, y, true) end,
		reference.monsterHitChance, reference.deflectChance, reference.armourReductionF, reference.armourReduction,
	}
	local count = 0
	for code = 0, #calls do
		for _, x in ipairs(values) do
			for _, y in ipairs(values) do
				local lua, rust = calls[code](x, y), lib.pob_shadow_helper(code, x, y)
				count = count + 1
				if planted and planted.call == count then rust = lastBit(rust) end
				if not sameNumber(lua, rust) then mismatch(("helper %d(%s, %s)"):format(code, show(x), show(y)), ("Rust %s, Lua %s"):format(show(rust), show(lua))) end
			end
		end
	end
	return count
end

local function listBranches()
	local name = ffi.new("char[128]")
	for i = 0, 383 do
		local size = tonumber(lib.pob_shadow_branch(i, name, 128))
		if size == 0 then break end
		stats.branch[i] = ffi.string(name, size)
	end
end

local function madeState(i, env)
	local case = CASES[i] or base.orders[i - #CASES]
	local why = made(env, case)
	if why then mismatch("made state " .. (case.name or i .. " " .. tostring(case[1] and case[1][1])), why) end
end

---------------------------------------------------------------------------
-- Self-test

-- One wrong value for every comparison: { what its message must match, the change }. The change returns
-- false if the build has nothing to change. These change the state of Rust.
local function frameOf(s, actor)
	for i, other in pairs(base.actors) do
		if other == actor then return s.frames[i], i end
	end
end
-- A row that is new in the state
local function newRow(s)
	for _, rows in pairs(s.stores[1].buckets) do
		for _, id in ipairs(rows) do
			if s.rows[id] then return s.rows[id] end
		end
	end
end
-- The last key that a loop over pairs(t) meets, of those that pass test
local function lastKey(t, test)
	local last
	for key, value in pairs(t) do
		if not test or test(value, key) then last = key end
	end
	return last
end
local function isNumber(value) return type(value) == "number" end
local FAULTS = {
	["wrong output"] = { "output BlockChanceMax:", function(s) frameOf(s, base.env.player).BlockChanceMax = -1 end },
	["missing output"] = { "output ShieldBlockChance:", function(s) frameOf(s, base.env.player).ShieldBlockChance = nil end },
	["extra output"] = { "output Extra:", function(s) frameOf(s, base.env.player).Extra = 1 end },
	["last bit of an output"] = { "output BlockChanceMax:", function(s)
		local frame = frameOf(s, base.env.player)
		frame.BlockChanceMax = lastBit(frame.BlockChanceMax)
	end },
	["last bit of skill data"] = { "skill %d+ .+ReservedBase:", function(s)
		for i = #s.skills, 1, -1 do
			for _, pool in ipairs(POOLS) do
				local data = s.skills[i].data
				if data[pool .. "ReservedBase"] then data[pool .. "ReservedBase"] = lastBit(data[pool .. "ReservedBase"]) return end
			end
		end
		return false
	end },
	["last skill data"] = { "skill %d+ SpiritReservedPercent:", function(s)
		if not s.skills[1] then return false end
		s.skills[#s.skills].data.SpiritReservedPercent = -12345
	end },
	["last skill Mana"] = { "skill %d+: ManaReservedPercent reads", function(s)
		if not s.skills[1] then return false end
		s.skills[#s.skills].mana = -1
	end },
	["last bit of an actor field"] = { "actor%..+: Rust", function(s)
		local key = lastKey(s.actor, isNumber)
		s.actor[key] = lastBit(s.actor[key])
	end },
	["last bit of a new row"] = { "player bucket .+ row %d+ value", function(s)
		local row = newRow(s)
		if not row or not isNumber(row.value) then return false end
		row.value = lastBit(row.value)
	end },
	["not a number"] = { "output BlockChanceMax:", function(s) frameOf(s, base.env.player).BlockChanceMax = 0 / 0 end },
	["negative zero"] = { "output PhysicalResist:", function(s) frameOf(s, base.env.player).PhysicalResist = -1 / math.huge end },
	["enemy output"] = { "output Extra:", function(s)
		local frame = frameOf(s, base.env.enemy)
		if not frame then return false end
		frame.Extra = 1
	end },
	["missing output table"] = { "no output table for actor", function(s) s.frames[#s.frames] = nil end },
	["no output"] = { "output of actor", function(s) s.frames[select(2, frameOf(s, base.env.player))] = false end },
	["condition"] = { "player condition Extra:", function(s) s.stores[1].conditions.Extra = true end },
	["multiplier"] = { "player multiplier Extra:", function(s) s.stores[1].multipliers.Extra = 1 end },
	["enemy condition"] = { "enemy condition Extra:", function(s) s.stores[2].conditions.Extra = true end },
	["enemy multiplier"] = { "enemy multiplier Extra:", function(s) s.stores[2].multipliers.Extra = 1 end },
	["missing row"] = { "player bucket Life: Rust has", function(s) table.remove(s.stores[1].buckets.Life) end },
	["other row"] = { "player bucket Life row 1 another", function(s) s.stores[1].buckets.Life[1] = s.stores[1].buckets.Mana[1] end },
	["row order"] = { "player bucket Life row 1 another", function(s)
		local rows = s.stores[1].buckets.Life
		if #rows < 2 or same(base.rows[rows[1]], base.rows[rows[2]]) then return false end
		rows[1], rows[2] = rows[2], rows[1]
	end },
	["missing enemy row"] = { "enemy bucket .+: Rust has", function(s)
		local _, rows = next(s.stores[2].buckets)
		if not rows then return false end
		table.remove(rows)
	end },
	["other enemy row"] = { "enemy bucket .+ row 1 another", function(s)
		local _, rows = next(s.stores[2].buckets)
		if not rows then return false end
		rows[1] = s.stores[1].buckets.Life[1]
	end },
	["player bucket"] = { "player bucket Extra: only in Rust", function(s) s.stores[1].buckets.Extra = { 0 } end },
	["enemy bucket"] = { "enemy bucket Extra: only in Rust", function(s) s.stores[2].buckets.Extra = { 0 } end },
	["other store"] = { "another store changed", function(s) s.others = 1 end },
	["reserved Mana"] = { "skill 1: ManaReservedPercent reads", function(s)
		if not s.skills[1] then return false end
		s.skills[1].mana = -1
	end },
	["reserved Mana unread"] = { "skill %d+: ManaReservedPercent reads nil", function(s)
		for i, skill in ipairs(s.skills) do
			if skill.mana ~= nil and not same(skill.mana, base.env.player.activeSkillList[i].skillData.ManaReservedBase) then
				skill.mana = nil
				return
			end
		end
		return false
	end },
	["number of skills"] = { "number of skills", function(s) s.skills[#s.skills + 1] = { data = {} } end },
	["actor field"] = { "actor%.reserved_LifeBase: Rust", function(s) s.actor.reserved_LifeBase = -1 end },
	["missing actor field"] = { "actor%.reserved_LifePercent is not in Rust", function(s) s.actor.reserved_LifePercent = nil end },
}
for _, key in ipairs(SKILL_KEYS) do
	FAULTS["skill data " .. key] = { "skill 1 " .. key .. ":", function(s)
		if not s.skills[1] then return false end
		s.skills[1].data[key] = -12345
	end }
end
for key, value in pairs({ name = "Extra", type = "Extra", value = -12345, flags = 1, keywordFlags = 1, source = "Extra", bits = 1, tags = { "Extra" } }) do
	FAULTS["new row " .. key] = { "player bucket .+ row %d+ " .. key, function(s)
		local row = newRow(s)
		if not row then return false end
		row[key] = value
	end }
end
-- These change what only the reference could.
local function extra(of)
	return function(env) rawset(of(env, env.player.activeSkillList[1]), "Extra", 1) end
end
local function gone(of, key)
	return function(env)
		local t = of(env, env.player.activeSkillList[1])
		key = key or next(t)
		if key == nil then return false end
		assert(t[key] ~= nil, "nothing to remove")
		rawset(t, key, nil)
	end
end
-- The largest bucket whose last row was packed, with more rows than least: a loop that ends early misses that row.
local function lastRow(db, least, change)
	local rows
	for _, bucket in pairs(db.mods) do
		if base.rowIds[bucket[#bucket]] and #bucket > (rows and #rows or least) then rows = bucket end
	end
	if not rows then return false end
	local old = rows[#rows]
	local copy = {}
	for key, value in pairs(old) do copy[key] = value end
	change(copy)
	rows[#rows] = copy
	planted.undo = function() rows[#rows] = old end
end
local function lastSkill(env)
	return env.player.activeSkillList[#env.player.activeSkillList]
end
local LUA_FAULTS = {
	["last output"] = { "output .+: Rust", function(env)
		local output = env.player.output
		local key = lastKey(output, isNumber)
		output[key] = lastBit(output[key])
	end },
	["last output of Rust"] = { "output .+ Lua nil", function(env, state)
		local key = lastKey((frameOf(state, base.env.player)))
		env.player.output[key] = nil
	end },
	["last condition"] = { "player condition .+: Rust", function(env)
		local key = lastKey(env.modDB.conditions)
		if key == nil then return false end
		env.modDB.conditions[key] = "Extra"
	end },
	["last multiplier"] = { "player multiplier .+: Rust", function(env)
		local key = lastKey(env.modDB.multipliers, isNumber)
		if key == nil then return false end
		env.modDB.multipliers[key] = lastBit(env.modDB.multipliers[key])
	end },
	["last bucket"] = { "player bucket .*: Rust has", function(env)
		local key = lastKey(env.modDB.mods, function(bucket) return #bucket > 0 end)
		env.modDB.mods[key] = {}
	end },
	["last enemy bucket"] = { "enemy bucket .+: Rust has", function(env)
		local key = lastKey(env.enemyDB.mods, function(bucket) return #bucket > 0 end)
		if key == nil then return false end
		env.enemyDB.mods[key] = {}
	end },
	["last bucket of Rust"] = { "player bucket .*: only in Rust", function(env, state)
		env.modDB.mods[lastKey(state.stores[1].buckets)] = nil
	end },
	["last row"] = { "player bucket .+ row %d+ another", function(env)
		return lastRow(env.modDB, 2, function(mod) mod.source = "Extra" end)
	end },
	["last enemy row"] = { "enemy bucket .+ row %d+ another", function(env)
		return lastRow(env.enemyDB, 0, function(mod) mod.source = "Extra" end)
	end },
	["last bit of the last row"] = { "player bucket .+ row %d+ another", function(env)
		return lastRow(env.modDB, 2, function(mod) mod.keywordFlags = lastBit(mod.keywordFlags or 0) end)
	end },
	["new key of the last row"] = { "player bucket .+ row %d+ another", function(env)
		return lastRow(env.modDB, 2, function(mod) mod.Extra = 1 end)
	end },
	["last player field"] = { "actor%..+ is not in Rust", function(env, state)
		local key = lastKey(env.player, function(value, key) return state.actor[key] == nil and type(value) ~= "table" end)
		env.player[key] = "Extra"
	end },
	["last enemy field"] = { "enemy%..+ is not in Rust", function(env)
		env.enemy[lastKey(env.enemy, function(value) return type(value) ~= "table" end)] = "Extra"
	end },
	["last field of the last skill"] = { "skill %d+ skillTypes ", function(env)
		local types = lastSkill(env).skillTypes
		types[lastKey(types)] = "Extra"
	end },
	["last skill flag"] = { "skill %d+ skillFlags Extra", function(env) lastSkill(env).activeEffect.statSet.skillFlags.Extra = 1 end },
	["last unknown skill data"] = { "skill data .+ is not in Rust", function(env)
		local data = lastSkill(env).skillData
		local key = lastKey(data, function(_, key) return not isSkillKey[key] end)
		if key == nil then return false end
		data[key] = "Extra"
	end },
	["player field"] = { "actor%.Extra is not in Rust", extra(function(env) return env.player end) },
	["player field gone"] = { "actor%.level is gone", gone(function(env) return env.player end, "level") },
	["enemy field"] = { "enemy%.Extra is not in Rust", extra(function(env) return env.enemy end) },
	["enemy field gone"] = { "enemy%.level is not in Rust", gone(function(env) return env.enemy end, "level") },
	["skill field"] = { "skill 1 skill Extra", extra(function(_, skill) return skill end) },
	["skill flag"] = { "skill 1 skillFlags Extra", extra(function(_, skill) return skill.activeEffect.statSet.skillFlags end) },
	["skill type"] = { "skill 1 skillTypes Extra", extra(function(_, skill) return skill.skillTypes end) },
	["skill type gone"] = { "skill 1 skillTypes ", gone(function(_, skill) return skill.skillTypes end) },
	["skill cfg"] = { "skill 1 skillCfg Extra", extra(function(_, skill) return skill.skillCfg end) },
	["skill condition"] = { "skill 1 skillCond Extra", extra(function(_, skill) return skill.skillCfg.skillCond end) },
	["skill modifier"] = { "skill 1 skillModList Extra", extra(function(_, skill) return skill.skillModList end) },
	["unknown skill data"] = { "skill data Extra is not in Rust", extra(function(_, skill) return skill.skillData end) },
	["skill data gone"] = { "skill data .+ is gone", function(env)
		local data = env.player.activeSkillList[1].skillData
		for key in pairs(data) do
			if not isSkillKey[key] then data[key] = nil return end
		end
		return false
	end },
	["tag of a new row"] = { "player bucket .+ row %d+ tags", function(env)
		for _, bucket in pairs(env.modDB.mods) do
			for _, mod in ipairs(bucket) do
				if not base.rowIds[mod] and #mod == 0 then mod[1] = { type = "Condition", var = "Extra" } return end
			end
		end
		return false
	end },
}
local function guarded(label, body)
	local ok, err = pcall(body)
	if not ok then mismatch(label, "error: " .. tostring(err)) end
end
local faults = {}
-- check compares a state that matched, in the way of a candidate or of a made state. With a fault it must
-- count a mismatch, and the comparison of that fault must have found it.
local function plant(check, name, expect, fault)
	local mismatches, before, repeated = stats.mismatches, first, stats.repeated
	first, planted, fault.ready = fault.earlier, fault, true
	local ok, err = pcall(check)
	planted = nil
	local counted, found = stats.mismatches - mismatches, first
	stats.mismatches, first, stats.repeated = mismatches, before, repeated
	faults[name] = faults[name] or 0
	if not ok then mismatch("self-test " .. name, tostring(err))
	elseif not fault.ready and counted == 0 then return
	elseif counted ~= 1 or not found or not found:find("^[^:]+: " .. expect) then
		mismatch("self-test " .. name, ("the check found %s, not %s"):format(tostring(found), expect))
	else faults[name] = faults[name] + 1 end
end
local function plantStates(way, check)
	for name, fault in pairs(FAULTS) do
		for state, label in pairs({ block = "", helpers = "helpers: ", primary = "primary: " }) do
			plant(check, way .. label .. name, label .. fault[1], { state = state, rust = fault[2] })
		end
	end
	for _, name in ipairs({ "extra output", "enemy output", "missing output table", "no output", "condition", "multiplier", "enemy condition",
		"enemy multiplier", "missing row", "other row", "row order", "missing enemy row", "other enemy row", "player bucket", "enemy bucket", "other store" }) do
		plant(check, way .. "entry: " .. name, "entry: " .. FAULTS[name][1], { state = "entry", rust = FAULTS[name][2] })
	end
	for name, fault in pairs(LUA_FAULTS) do
		for _, part in ipairs(PARTS) do plant(check, way .. part.label .. name, part.label .. fault[1], { part = part.name, lua = fault[2] }) end
	end
end
local function expect(name, found)
	faults[name] = found and 1 or 0
	if not found then mismatch("self-test " .. name, "not found") end
end
local function selfTest(env, message, slice)
	local function again() candidate("candidate", env, message) end
	plantStates("", again)
	plant(again, "the candidate before", "the candidate before has another result now", { text = 2 })
	plant(again, "second run", "the second run differs", { text = 3 })
	plant(function()
		local data = env.player.activeSkillList[1].skillData
		local old = data.manaReservationFlat
		data.manaReservationFlat = -12345
		again()
		data.manaReservationFlat = old
	end, "exported data", "exported data: ", {})

	plant(function() changedCandidate(env) end, "candidate with every change", "entry: output Extra:", { state = "entry", rust = FAULTS["extra output"][2] })

	-- Lua raises where Rust gave a result.
	plant(again, "error of the reference", ".+ planted", { part = "block", lua = function() error("planted") end })
	plant(again, "after another difference", "found before", { part = "block", lua = LUA_FAULTS["last output"][2], earlier = "candidate: found before" })

	plant(again, "only Rust raises", "Rust would raise, Lua does not", { refusal = "raises: planted" })
	planted = { refusal = "planted" }
	expect("refusal of a candidate", candidate("candidate", env, message) == "planted")
	planted = nil
	plant(function() guarded("candidate", again) end, "longer state", "error: .+ the state has another length", { long = true })
	plant(function() guarded("candidate", function() error("planted") end) end, "error of the slice", "error: .+ planted", {})
	local compared, mismatches = stats.compared, stats.mismatches
	slice(env, { check = true, mismatch = true })
	expect("boundary mismatch", stats.compared == compared and stats.mismatches == mismatches)

	-- plant has to reject a fault that nothing finds, that another comparison finds or that is found twice,
	-- and an error.
	for name, check in pairs({
		["nothing"] = function() end,
		["wrong comparison"] = function() mismatch("candidate", "another") end,
		["two"] = function() mismatch("candidate", "planted") mismatch("candidate", "planted") end,
		["error"] = function() mismatch("candidate", "planted") error("planted") end,
	}) do
		local before, counted = first, stats.mismatches
		plant(check, "rejected", "planted", {})
		local rejected = faults.rejected == 0 and stats.mismatches == counted + 1
		faults.rejected, stats.mismatches, first = nil, counted, before
		expect("rejects " .. name, rejected)
	end

	-- expect has to report what is not found.
	local earlier, counted = first, stats.mismatches
	expect("rejected", false)
	local reported = faults.rejected == 0 and stats.mismatches == counted + 1
	faults.rejected, stats.mismatches, first = nil, counted, earlier
	if not reported then mismatch("self-test", "expect reports nothing") end

	-- The last call of the helpers
	plant(function() helpers() end, "pure function", "Rust", { call = helpers() })

	-- Resistance conversion makes rows.
	local case = 1
	while not CASES[case][1] or CASES[case][1][1] ~= "FireMaxResConvertToCold" do case = case + 1 end
	plantStates("made: ", function() madeState(case, env) end)
	-- One more made state, whose rows have tags
	case = 1
	while not CASES[case][1] or CASES[case][1][1] ~= "LifeRegenAppliesToManaRegen" do case = case + 1 end
	for name, change in pairs({
		["other tag"] = function(tags) tags[1] = tags[1]:gsub("bits: %d+", "bits: 99") end,
		["last tag"] = function(tags) tags[#tags] = tags[#tags]:gsub("(.)$", " ") end,
		["missing tag"] = function(tags) tags[#tags] = nil end,
	}) do
		plant(function() madeState(case, env) end, "made: primary: " .. name, "primary: player bucket ManaRegen row %d+ tags: Rust ", { state = "primary", rust = function(s)
			for _, id in ipairs(s.stores[1].buckets.ManaRegen) do
				if s.rows[id] and #s.rows[id].tags > 0 then return change(s.rows[id].tags) end
			end
			return false
		end })
	end
	local function changedCase(i, refused)
		return function()
			local case = CASES[i]
			CASES[i] = setmetatable({ refused = refused, when = false }, { __index = case })
			madeState(i, env)
			CASES[i] = case
		end
	end
	plant(changedCase(case, "Extra"), "made: refusal expected", "not refused", {})
	plant(function()
		local own = CASES[case].env
		CASES[case].env = function() error("planted") end
		madeState(case, env)
		CASES[case].env = own
	end, "made: error", ".+ planted", {})
	faults["made: only Rust raises"] = 0 -- Only a skill that reserves can raise.
	for i, case in ipairs(CASES) do
		if case.refused and (not case.when or case.when(env)) then
			plant(changedCase(i, false), "made: refusal not expected", "refused: ", {})
			plant(changedCase(i, case.refused .. " Extra"), "made: another refusal", "refused: ", {})
			if case.refused:match("^raises") then
				plant(function()
					local old = {}
					for name, reference in pairs(references) do
						old[name], reference.defence = reference.defence, function() end
					end
					madeState(i, env)
					for name, defence in pairs(old) do references[name].defence = defence end
				end, "made: only Rust raises", "Rust would raise, Lua does not", {})
			end
		end
	end
end

-- frame: what Rust calculated for the output of env before calcs.defence ran
local function checkFinals(env, frame, skipEHP, selfTest)
	local output = env.player.output
	local diff = finalDiff(frame, output)
	if not diff and skipEHP then
		require("Modules.CalcBase").buildDefenceEstimations(env, env.player)
		diff = finalDiff(frame, output)
	end
	if diff then mismatch("candidate", diff) end
	stats.finals = stats.finals + 1
	if not selfTest or diff then return end
	for _, stat in ipairs(FINAL) do
		local value = output[stat]
		output[stat] = type(value) == "number" and lastBit(value) or 0
		local found = finalDiff(frame, output)
		output[stat] = value
		expect("final " .. stat, found and found:find("^final " .. stat .. ": "))
	end
end

local function start(shadow)
	local calcs, B = require("Modules.CalcBase"), shadow.boundary
	lib = ffi.load(os.getenv("POB_DEFENCE_DLL") or "../native/target/release/pob_power.dll")
	wrapStore, D = require("Modules.NativeStore"), require("Modules.NativeData")(lib)
	for name in pairs(texts) do loadReference(calcs, name) end
	listBranches()
	COUNTERS = { [0] = "Multiplier:AllocatedNotable", "Multiplier:AllocatedConnectedNotable", "Multiplier:AllocatedMastery",
		"Multiplier:AllocatedMasteryType", "Multiplier:AllocatedLifeMastery" }
	local result
	local before = B.before
	B.before = function(snap, ids)
		result = before(snap, ids)
		return result
	end
	-- Its runs have wrong base values and no place in the counts.
	local routeTest, routing = B.routeTest, false
	B.routeTest = function(...)
		routing = true
		local tested = routeTest(...)
		routing = false
		return tested
	end
	local pending
	local perform = calcs.perform
	calcs.perform = function(env, skipEHP, ...)
		local result = perform(env, skipEHP, ...)
		if pending and pending.env == env then
			local state = pending
			pending = nil
			guarded(shadow.label or "base", function() checkFinals(env, state.frame, skipEHP, state.selfTest) end)
		end
		return result
	end
	function B.slice(env, s)
		if routing then return end
		guarded(shadow.label or "base", function()
			if s.capture then
				local snap = shadow.snapshot()
				if not snap then return end
				local why = D.loadStatic()
				if not why then base, why = attach(env, snap) end
				if not base then
					stats.base = "refused: " .. why
					return
				end
				local empty = { ffi.new("uint32_t[2]"), 2 }
				why = candidate("base", env, empty)
				stats.base = why and "refused: " .. why or "served"
				if not why then pending = { env = env, frame = compared, selfTest = true } end
				for i = 1, #CASES + #base.orders do
					madeState(i, env)
					stats.states = i
				end
				changedCandidate(env)
				stats.states = stats.states + 1
				-- One difference is enough for mutate_defence.py. A state that Rust must refuse may keep Lua in a loop.
				if not why and not (first and os.getenv("POB_MUTANT")) then selfTest(env, empty, B.slice) end
				shadow.done = first and os.getenv("POB_MUTANT")
			elseif s.check and not s.mismatch then
				if not base then
					stats.refused[stats.base] = (stats.refused[stats.base] or 0) + 1
					return
				end
				local message = encode(result, shadow.snapshot().boundary)
				local why = candidate(shadow.label, env, message)
				if why then
					stats.refused[why] = (stats.refused[why] or 0) + 1
				else
					stats.served = stats.served + 1
					pending = { env = env, frame = compared }
					base.messages[#base.messages + 1] = message
				end
				stats.compared = stats.compared + 1
			end
		end)
	end
end

local folder = debug.getinfo(1, "S").source:match("^@(.*[\\/])")
local report = assert(loadfile(folder .. "shadow_overlay.lua"))(arguments, start)
local count = helpers()
if base and timing > 0 and #base.messages > 0 then
	for part, name in pairs({ [0] = "entry", "block", [3] = "primary" }) do
		local samples = {}
		for i, message in ipairs(base.messages) do
			assert(run(message, part, timing))
			samples[i] = reply.nanoseconds / 1000
		end
		table.sort(samples)
		out[#out + 1] = ("dtime\t%s\t%d\t%.1f\t%.1f\t%.1f"):format(name, #samples, samples[math.ceil(#samples / 2)], samples[1], samples[#samples])
	end
end
local refused = {}
for why, n in pairs(stats.refused) do refused[#refused + 1] = why .. "=" .. n end
table.sort(refused)
local refusals = {}
for why, n in pairs(stats.refusals) do refusals[#refusals + 1] = why .. "=" .. n end
table.sort(refusals)
local planted = {}
for name, n in pairs(faults) do planted[#planted + 1] = name .. "=" .. n end
table.sort(planted)
local function keys(set)
	local list = {}
	for key in pairs(set) do list[#list + 1] = key end
	table.sort(list)
	return table.concat(list, ",")
end
out[#out + 1] = "dorder\t" .. keys(stats.tested) .. "\t" .. keys(stats.open)
out[#out + 1] = "dfaults\t" .. table.concat(planted, "|")
out[#out + 1] = "drefusals\t" .. table.concat(refusals, "|")
local reached = {}
for i = 0, #stats.branch do reached[i + 1] = ("%s=%d=%d"):format(stats.branch[i], stats.reached[i] or 0, stats.made[i] or 0) end
out[#out + 1] = "dbase\t" .. stats.base
out[#out + 1] = ("dtotal\tcompared=%d\tserved=%d\tmismatches=%d\trepeated=%d\thelpers=%d\tmade=%d\tfinals=%d"):format(stats.compared, stats.served,
	stats.mismatches, stats.repeated, count, stats.states, stats.finals)
out[#out + 1] = "drefused\t" .. table.concat(refused, "|")
out[#out + 1] = "dbranches\t" .. table.concat(reached, ",")
if first then out[#out + 1] = "dfirst\t" .. first end
return report .. "\n" .. table.concat(out, "\n")
