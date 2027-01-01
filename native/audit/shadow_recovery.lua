-- Compares native/src/calc/defence_recovery.rs with the end of calcs.defence, from Arcane Surge on, on
-- the complete state at every call: all candidates of a synthetic fixture, player and minion. States made
-- from the first call add what no fixture has. The reference is the text of CalcDefence.lua, cut in two at
-- the first line of the slice. The part before the cut runs as in Lua and gives the entry state.
-- Arguments, separated by \30: fixture, library, candidates per set, random states, seed, repeats for
-- the timings, number of planted faults. With 0 faults, everything else runs. With more, only the named
-- made states run, against every fault. With -1, one candidate gets a wrong number and has to be counted.
local ffi = require("ffi")
local arguments = {}
for argument in (...):gmatch("[^\30]+") do arguments[#arguments + 1] = argument end
local file, library = arguments[1], arguments[2]
local limit, random, seed, repeats, faults = unpack(arguments, 3)
limit, random, seed, repeats, faults = tonumber(limit), tonumber(random), tonumber(seed), tonumber(repeats), tonumber(faults)

local f = assert(io.open(file, "rb"))
local xml = f:read("*a")
f:close()

ffi.cdef[[
typedef struct RecoveryShadow RecoveryShadow;
typedef struct { const uint32_t *data; size_t len; double nanoseconds; } RecoveryReply;
typedef struct { uint32_t actor, mod_db, enemy_db, party_members; double spell_suppression_chance; } RecoveryAttach;
int pob_recovery_shadow_load(const char *, size_t, const RecoveryAttach *, RecoveryShadow **, RecoveryReply *);
int pob_recovery_shadow_run(RecoveryShadow *, uint32_t, uint32_t, RecoveryReply *);
void pob_recovery_shadow_done(RecoveryReply *);
void pob_recovery_shadow_free(RecoveryShadow *);
void pob_recovery_shadow_fault(uint32_t);
int pob_recovery_shadow_late(const char *, size_t, uint32_t, uint32_t);
int QueryPerformanceCounter(int64_t *);
int QueryPerformanceFrequency(int64_t *);
]]
local function clock()
	local ticks, frequency = ffi.new("int64_t[1]"), ffi.new("int64_t[1]")
	ffi.C.QueryPerformanceFrequency(frequency)
	ffi.C.QueryPerformanceCounter(ticks)
	return tonumber(ticks[0]) / tonumber(frequency[0])
end

-- All calculations stay Lua.
package.loaded["Modules.NativeCalcs"] = function() return {} end
local init = assert(loadfile("native/src/worker.lua"))("profile")
dofile(debug.getinfo(1, "S").source:match("^@(.*[\\/])") .. "link_order.lua")
local calcs = require("Modules.CalcBase")
local lib = ffi.load(library)
assert(not require("Modules.NativeData")(lib).loadStatic())
local bytes
local store = require("Modules.NativeStore")(setmetatable({ pob_store_load = function(data, size)
	bytes = ffi.string(data, size)
	return 0
end }, { __index = lib }))

---------------------------------------------------------------------------
-- Reference

local lines, first, last = {}, nil, nil
for line in io.lines("src/Modules/CalcDefence.lua") do lines[#lines + 1] = line:gsub("\r$", "") end
for number, line in ipairs(lines) do
	if line:find("^\t%-%- Stormweaver's Force of Will") then
		assert(not first, "the slice starts twice")
		first = number
	elseif first and not last and line == "end" then last = number end
end
assert(first and last and lines[first - 1] == "" and lines[first - 2] == "\tcalcs.doActorNightguard(actor)", "the start of the slice moved")
-- What the slice uses of the lines before is a parameter or a field of the actor. Anything else would be a
-- global, which the environment below refuses.
lines[first - 1] = "return calcs.recovery(env, actor, spellSuppressionChance) end function calcs.recovery(env, actor, spellSuppressionChance) "
	.. "local modDB, enemyDB, output, breakdown = actor.modDB, actor.enemy.modDB, actor.output, actor.breakdown"
for number = first, last do
	-- Its result would depend on an order that changes per launch, and Rust would have to refuse.
	assert(not lines[number]:find("%f[%w]pairs%(") and not lines[number]:find("%f[%w]next%("), "the slice has a loop over pairs()")
end
local text = table.concat(lines, "\n")

-- Lines that the interpreted reference of the made states ran
local covered = {}
-- Those that still have to be reached. Asking where every line comes from would take most of the time.
local wanted = {}
local function loadReference(interpreted)
	local own = setmetatable({}, { __index = calcs })
	local chunk = setfenv(assert(loadstring(text, "@reference")), setmetatable({ require = function(name)
		return name == "Modules.CalcBase" and own or require(name)
	end }, { __index = function(_, name)
		local value = _G[name]
		if value == nil then error("the reference reads the global " .. name, 2) end
		return value
	end, __newindex = function(_, name) error("the reference writes the global " .. name, 2) end }))
	-- Compiled code runs no line hook.
	if interpreted then jit.off(chunk, true) end
	chunk()
	assert(rawget(own, "recovery") and rawget(own, "defence") and rawget(own, "damageReductions"))
	return own
end
local compiled, interpreted = loadReference(false), loadReference(true)
local original = compiled.recovery
local reference = compiled.recovery

local function shallow(t)
	local copy = {}
	for key, value in pairs(t) do copy[key] = value end
	return copy
end
local TABLES = { "mods", "conditions", "multipliers" }
-- Runs the reference on copies of the actor's output and of the modifiers, conditions and multipliers of its
-- store and that one's parents, in which ReplaceMod also looks. Returns them, or nil and the error. The
-- copies of a store are under the store. Everything is as before. wrap may put something around the output and the conditions.
local function runReference(env, actor, suppression, wrap)
	local before, originals = shallow(actor), {}
	local result = { output = shallow(actor.output) }
	actor.output = result.output
	local db = actor.modDB
	while db do
		local copy, original = {}, {}
		for _, key in ipairs(TABLES) do original[key], copy[key] = db[key], shallow(db[key]) end
		for name, bucket in pairs(copy.mods) do copy.mods[name] = shallow(bucket) end
		for _, key in ipairs(TABLES) do db[key] = copy[key] end
		result[db], originals[db] = copy, original
		db = db.parent
	end
	if wrap then actor.output, actor.modDB.conditions = wrap(result.output, result[actor.modDB].conditions) end
	if reference == interpreted.recovery and next(wanted) then
		debug.sethook(function(_, number)
			if wanted[number] and debug.getinfo(2, "S").source == "@reference" then covered[number], wanted[number] = true, nil end
		end, "l")
	end
	local start = clock()
	local ok, err = pcall(reference, env, actor, suppression)
	result.seconds = clock() - start
	debug.sethook()
	actor.output = before.output
	for db, original in pairs(originals) do
		for _, key in ipairs(TABLES) do db[key] = original[key] end
	end
	for key, value in pairs(actor) do
		if not rawequal(before[key], value) then error("Lua wrote actor." .. tostring(key), 0) end
	end
	for key in pairs(before) do
		if actor[key] == nil then error("Lua removed actor." .. tostring(key), 0) end
	end
	if not ok then return nil, tostring(err) end
	return result
end

---------------------------------------------------------------------------
-- Comparison

-- Bit by bit, except that every NaN is the same
local function same(a, b)
	if type(a) == "number" and type(b) == "number" then
		return a == b and (a ~= 0 or 1 / a == 1 / b) or a ~= a and b ~= b
	end
	return rawequal(a, b)
end
local function show(value)
	return type(value) == "number" and ("%.17g"):format(value) or tostring(value)
end
local function mapDiff(rust, lua, what)
	for key, value in pairs(lua) do
		if not same(rust[key], value) then return ("%s %s: Rust %s, Lua %s"):format(what, tostring(key), show(rust[key]), show(value)) end
	end
	for key, value in pairs(rust) do
		if lua[key] == nil then return ("%s %s: Rust %s, Lua nil"):format(what, tostring(key), show(value)) end
	end
end

local reply = ffi.new("RecoveryReply")
-- The state of defence_recovery/shadow.rs
local function decode(refs)
	local data, at = reply.data, 0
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
			at = at + 2
			return ffi.cast("const double *", data + at - 2)[0]
		elseif kind == 4 then return str()
		elseif kind == 5 then return refs[word()] end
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
	local state = { frames = {}, stores = {}, rows = {} }
	for actor = 0, word() - 1 do
		local present, frame = word() == 1, map()
		state.frames[actor] = present and frame
	end
	for id = 0, word() - 1 do
		local own = { conditions = map(), multipliers = map(), changed = {} }
		for _ = 1, word() do
			local name, rows = str(), {}
			for i = 1, word() do rows[i] = word() end
			own.changed[name] = rows
		end
		state.stores[id] = own
	end
	state.baseRows = word()
	for i = 1, word() do
		state.rows[state.baseRows + i - 1] = { name = str(), type = str(), value = value(), flags = value(), keywordFlags = value(), source = value(), precision = value() }
	end
	assert(at * 4 == tonumber(reply.len), "the state has another length")
	return state
end
local ROW_KEYS = { "name", "type", "value", "flags", "keywordFlags", "source" }
local isRowKey = {}
for _, key in ipairs(ROW_KEYS) do isRowKey[key] = true end
local function rowDiff(rust, mod)
	for _, key in ipairs(ROW_KEYS) do
		if not same(rust[key], mod[key]) then return ("%s: Rust %s, Lua %s"):format(key, show(rust[key]), show(mod[key])) end
	end
	for key in pairs(mod) do
		if not isRowKey[key] then return "only Lua has " .. tostring(key) end
	end
	local digits = mod.type == "MORE" and data.highPrecisionMods[mod.name]
	digits = digits and digits.MORE or nil
	if rust.precision ~= digits then return ("precision: Rust %s, Lua %s"):format(show(rust.precision), show(digits)) end
end
local function sameBucket(a, b)
	if #a ~= #b then return false end
	for i, mod in ipairs(a) do
		if not rawequal(mod, b[i]) then return false end
	end
	return true
end
-- arena holds the actors, stores and modifiers behind the numbers of the entry state.
local function stateDiff(state, arena, actor, lua)
	for id = 0, arena.actors.n - 1 do
		local own, frame = arena.actors.list[id], state.frames[id]
		own = own == actor and lua.output or own.output
		if not frame ~= not own then return "output of actor " .. id end
		local diff = frame and mapDiff(frame, own, "output")
		if diff then return diff end
	end
	for id = 0, arena.stores.n - 1 do
		local db, own = arena.stores.list[id], state.stores[id]
		local now = lua[db] or db
		if not own then return "no store " .. id end
		local diff = mapDiff(own.conditions, now.conditions, "condition") or mapDiff(own.multipliers, now.multipliers, "multiplier")
		if diff then return diff end
		if now == db then
			if next(own.changed) then return "another store has other modifiers: " .. next(own.changed) end
		else
			for name, bucket in pairs(now.mods) do
				if not own.changed[name] and not sameBucket(bucket, db.mods[name] or {}) then return "bucket " .. name .. ": only Lua changed it" end
			end
			for name, rows in pairs(own.changed) do
				local bucket = now.mods[name] or {}
				if #rows ~= #bucket then return ("bucket %s: Rust has %d rows, Lua %d"):format(name, #rows, #bucket) end
				for i, mod in ipairs(bucket) do
					local row, why = state.rows[rows[i]], nil
					if row then why = rowDiff(row, mod)
					elseif not rawequal(arena.rows.list[rows[i]], mod) then why = "another modifier" end
					if why then return ("bucket %s row %d %s"):format(name, i, why) end
				end
			end
		end
	end
end

-- Changes what Rust returned before it is compared, see selfTestRoute.
local plant
local function newRow(s) return s.rows[s.baseRows] end
-- One wrong value of each kind has to be found in a state that was equal. The state has Arcane Surge.
local WRONG = {
	function(s, own) s.frames[own].LifeRegen = s.frames[own].LifeRegen + 1e-9 end,
	function(s, own) s.frames[own].LifeRegen = nil end,
	function(s, own) s.frames[own].LifeRegen = 0 / 0 end,
	function(s, own) s.frames[own].LifeRegen = tostring(s.frames[own].LifeRegen) end,
	function(s, own) s.frames[own].specificTypeAvoidance = nil end,
	function(s, own) s.frames[own].specificTypeAvoidance = not s.frames[own].specificTypeAvoidance end,
	-- nil in Lua
	function(s, own) s.frames[own].MaimImmunity = false end,
	function(s, own) s.frames[own].Extra = false end,
	-- The sign of zero
	function(s, own) for key, value in pairs(s.frames[own]) do if value == 0 then s.frames[own][key] = -value return end end error("no 0") end,
	function(s, own) for id, frame in pairs(s.frames) do if id ~= own and frame then frame.Extra = 1 return end end error("one actor") end,
	function(s, own) s.frames[own] = false end,
	function(s, own) s.frames[own] = nil end,
	function(s, _, db) s.stores[db].conditions.AffectedByArcaneSurge = nil end,
	function(s, _, db) s.stores[db].conditions.Extra = false end,
	function(s, _, db) s.stores[db].multipliers.Extra = 0 end,
	function(s, _, db) s.stores[1 - db].conditions.Extra = true end,
	function(s, _, db) s.stores[1 - db].multipliers.Extra = 1 end,
	function(s, _, db) s.stores[1 - db].changed.Life = {} end,
	function(s, _, db) s.stores[db] = nil end,
	function(s, _, db) s.stores[db].changed.ManaRegen = nil end,
	function(s, _, db) s.stores[db].changed.Extra = { s.baseRows } end,
	function(s, _, db) table.remove(s.stores[db].changed.ManaRegen) end,
	function(s, _, db) table.insert(s.stores[db].changed.ManaRegen, s.baseRows) end,
	-- The order in a bucket, and an old modifier for a new one
	function(s, _, db) local rows = s.stores[db].changed.ManaRegen rows[#rows], rows[#rows - 1] = rows[#rows - 1], rows[#rows] end,
	function(s, _, db) local rows = s.stores[db].changed.ManaRegen rows[#rows] = rows[1] end,
	function(s, _, db) local rows = s.stores[db].changed.ManaRegen rows[1] = rows[1] == 0 and 1 or 0 end,
	function(s) newRow(s).name = "LifeRegen" end,
	function(s) newRow(s).type = "INC" end,
	function(s) newRow(s).value = newRow(s).value + 1e-9 end,
	function(s) newRow(s).flags = 1 end,
	function(s) newRow(s).keywordFlags = 1 end,
	function(s) newRow(s).source = "Arcane surge" end,
	function(s) newRow(s).source = nil end,
	function(s) newRow(s).precision = 7 end,
}
-- One change of each kind has to be found in the pack after the reference.
local CHANGED = {
	function(db) db.conditions.Extra = true return function() db.conditions.Extra = nil end end,
	function(db) db.conditions.Extra = false return function() db.conditions.Extra = nil end end,
	function(db) db.multipliers.Extra = 1 return function() db.multipliers.Extra = nil end end,
	function(db) db.mods.Extra = { { name = "Extra", type = "BASE", value = 1, flags = 0, keywordFlags = 0 } } return function() db.mods.Extra = nil end end,
	function(db)
		for _, bucket in pairs(db.mods) do
			if #bucket > 1 and bucket[1] ~= bucket[2] and bucket[1].value ~= bucket[2].value then
				bucket[1], bucket[2] = bucket[2], bucket[1]
				return function() bucket[1], bucket[2] = bucket[2], bucket[1] end
			end
		end
	end,
	function(db)
		for _, bucket in pairs(db.mods) do
			for _, mod in ipairs(bucket) do
				if mod[1] and mod[1].type == "Condition" and not mod[1].neg then
					mod[1].neg = true
					return function() mod[1].neg = nil end
				end
			end
		end
	end,
	function(db) db.actor.output.Extra = false return function() db.actor.output.Extra = nil end end,
	-- The same bytes, but another table
	function(db)
		for _, bucket in pairs(db.mods) do
			if bucket[1] then
				local mod = bucket[1]
				bucket[1] = shallow(mod)
				return function() bucket[1] = mod end
			end
		end
	end,
}
local tested, changed = 0, {}
-- A pack numbers modifiers and table values by first use, so the objects behind the numbers count too.
local function samePack(a, b)
	if a.bytes ~= b.bytes then return false end
	for _, space in ipairs({ "rows", "refs", "stores", "actors" }) do
		local x, y = a.handle.arena[space], b.handle.arena[space]
		if x.n ~= y.n then return false end
		for i = 0, x.n - 1 do
			if not rawequal(x.list[i], y.list[i]) then return false end
		end
	end
	return true
end
local function pack(env, actor)
	local handle = store.pack(actor.modDB, { actor.enemy.modDB, env.modDB, actor.partyMembers and actor.partyMembers.modDB })
	return { handle = handle, bytes = bytes }
end
local times = { entry = {}, slice = {}, lua = {} }

-- judge runs Rust on the entry state `before` and compares it with the result of the reference. Returns
-- "served", "refused" with the reason, "raised", or "differs" with the first difference, and the shadow.
local function judge(actor, suppression, before, lua, raised)
	local arena = before.handle.arena
	local party = actor.partyMembers
	if party and not arena.actors.map[party] then return "refused", "partyMembers is not in the snapshot" end
	local attach = ffi.new("RecoveryAttach", arena.actors.map[actor], arena.stores.map[actor.modDB], arena.stores.map[actor.enemy.modDB],
		party and arena.actors.map[party] or 0xFFFFFFFF, suppression)
	local out = ffi.new("RecoveryShadow *[1]")
	local code = lib.pob_recovery_shadow_load(before.bytes, #before.bytes, attach, out, reply)
	local reason = ffi.string(reply.data, reply.len)
	lib.pob_recovery_shadow_done(reply)
	assert(code == 0, reason)
	local shadow = ffi.gc(out[0], lib.pob_recovery_shadow_free)
	code = lib.pob_recovery_shadow_run(shadow, 1, 1, reply)
	local state = code == 0 and decode(arena.refs.list) or ffi.string(reply.data, reply.len)
	lib.pob_recovery_shadow_done(reply)
	if code ~= 0 then
		-- Neither a refusal nor a difference
		assert(state ~= "panicked", "Rust panicked")
		if state:find("^Rust changed") then return "differs", state end
		if not state:find("^raises") then return "refused", state .. (raised and " where Lua raises" or "") end
		return raised and "raised" or "differs", state
	end
	if raised then return "differs", "Lua raises " .. raised end
	if plant then plant(state, arena.actors.map[actor], arena.stores.map[actor.modDB]) end
	local diff = stateDiff(state, arena, actor, lua)
	if diff then return "differs", diff end
	return "served", nil, shadow
end
local function refer(env, actor, suppression)
	local before = pack(env, actor)
	if before.handle.broken then return nil, before.handle.broken end
	local lua, raised = runReference(env, actor, suppression)
	-- The enemy's modifiers, all outputs of others, and everything that the copies share
	assert(samePack(before, pack(env, actor)), "Lua changed more than the slice may")
	return before, lua, raised
end
local function compare(env, actor, suppression, timed)
	local before, lua, raised = refer(env, actor, suppression)
	if not before then return "refused", lua end
	local result, why, shadow = judge(actor, suppression, before, lua, raised)
	if result ~= "served" then return result, why end
	if timed and repeats > 0 then
		for part, name in ipairs({ "entry", "slice" }) do
			lib.pob_recovery_shadow_run(shadow, part - 1, repeats, reply)
			times[name][#times[name] + 1] = reply.nanoseconds / 1000
			lib.pob_recovery_shadow_done(reply)
		end
		local runs = {}
		for i = 1, 100 do runs[i] = runReference(env, actor, suppression).seconds end
		table.sort(runs)
		times.lua[#times.lua + 1] = runs[50] * 1e6
	end
	return "served"
end

local out = {}
local function log(...) out[#out + 1] = string.format(...) end

---------------------------------------------------------------------------
-- Made states

local state = seed
local function draw(n)
	state = (state * 16807) % 2147483647
	return state % n + 1
end
local function pick(list) return list[draw(#list)] end

-- What the reference asks for, so that no list here can miss a name: modifiers by store, type and
-- name, and the outputs it reads and writes
local METHODS = { Sum = 1, Tabulate = 1, More = "MORE", Flag = "FLAG", Override = "OVERRIDE", Max = "MAX" }
local asked, reads, writes, seen = {}, {}, {}, {}
-- events: gets every query and every write in their order. A query that a tag starts belongs to the first.
local function listen(env, actor, suppression, events)
	events = events or {}
	local function note(list, key, value)
		if not seen[key] then
			seen[key] = true
			list[#list + 1] = value
		end
	end
	local undo, depth = {}, 0
	local function replace(db, method, body)
		undo[#undo + 1] = { db, method, rawget(db, method) }
		db[method] = body(db[method])
	end
	for side, db in ipairs({ actor.modDB, actor.enemy.modDB }) do
		for method, kind in pairs(METHODS) do
			replace(db, method, function(original) return function(self, ...)
				if depth == 0 then
					local query = {}
					for i = kind == 1 and 3 or 2, select("#", ...) do
						local name = select(i, ...)
						if name then
							local modType = kind == 1 and (...) or kind
							query[#query + 1] = { side = side, type = modType, name = name }
							note(asked, side .. modType .. name, query[#query])
						end
					end
					events[#events + 1] = query
				end
				depth = depth + 1
				local function finish(...)
					depth = depth - 1
					return ...
				end
				return finish(original(self, ...))
			end end)
		end
	end
	for _, method in ipairs({ "NewMod", "ReplaceMod" }) do
		replace(actor.modDB, method, function(original) return function(self, name, modType, ...)
			events[#events + 1] = { row = name, type = modType, key = "row " .. name }
			return original(self, name, modType, ...)
		end end)
	end
	local function watch(prefix, kind, value)
		local written = {}
		return setmetatable({}, { __index = function(_, key)
			if not written[key] then note(kind == "output" and reads or {}, "read " .. prefix .. key, key) end
			return value[key]
		end, __newindex = function(_, key, new)
			events[#events + 1] = { [kind] = key, key = prefix .. key, before = value[key], first = not written[key], value = new }
			written[key], value[key] = true, new
			if kind == "output" then note(writes, "write " .. key, key) end
		end })
	end
	local _, raised = runReference(env, actor, suppression, function(output, conditions)
		return watch("output ", "output", output), watch("condition ", "condition", conditions)
	end)
	for _, entry in ipairs(undo) do entry[1][entry[2]] = entry[3] end
	return raised
end

local undo = {}
local function set(t, key, value)
	undo[#undo + 1] = { t, key, rawget(t, key) }
	t[key] = value
end
local function addMod(db, mod)
	local bucket = shallow(db.mods[mod.name] or {})
	bucket[#bucket + 1] = mod
	set(db.mods, mod.name, bucket)
end
-- Takes back what came after the entry `from`, or everything.
local function takeBack(from)
	for i = #undo, (from or 0) + 1, -1 do
		undo[i][1][undo[i][2]] = undo[i][3]
		undo[i] = nil
	end
end

-- Modifiers without flags from a list of names, a type and values
local function flags(...)
	local list = {}
	for i, name in ipairs({ ... }) do list[i] = { name, "FLAG", true } end
	return list
end
local ARCANE_SURGE = { "Condition:ArcaneSurge", "FLAG", true }
local RECHARGE = { "EnergyShieldRechargeAppliesToLife", "CannotRecoverLifeOutsideLeech", "NoEnergyShieldRecharge", "CannotGainEnergyShield" }
-- name: what the state adds. wanted: the outcome, "served" without it. mods: name, type, value, name of a
-- ModFlag, tag. clear: buckets of the actor and its parents that are empty. "nil" stands for nil. party: MovementSpeedMod of
-- the party's actor, or false if there is no party.
local CASES = {
	{ "Arcane Surge", mods = { ARCANE_SURGE, { "ManaRegen", "BASE", 41 } } },
	{ "Arcane Surge with everything", mods = { ARCANE_SURGE, { "ArcaneSurgeLifeRegen", "FLAG", true }, { "ArcaneSurgeEffect", "INC", 31 }, { "BuffEffectOnSelf", "INC", 7 }, { "ArcaneSurgeManaRegen", "MAX", 33.3 },
		{ "ArcaneSurgeCastSpeed", "MAX", 21 }, { "ArcaneSurgeDamage", "MAX", 13 }, { "LifeRegen", "BASE", 41 }, { "ManaRegen", "BASE", 41 } } },
	{ "Arcane Surge from a condition", conditions = { AffectedByArcaneSurge = true }, clear = { "Condition:ArcaneSurge" }, mods = { { "ManaRegen", "BASE", 41 } } },
	{ "a condition of Arcane Surge", mods = { ARCANE_SURGE, { "LifeRegen", "BASE", 40, nil, { type = "Condition", var = "AffectedByArcaneSurge" } } } },
	{ "no Arcane Surge", conditions = { AffectedByArcaneSurge = false }, clear = { "Condition:ArcaneSurge" }, mods = { { "ManaRegen", "BASE", 41 } } },
	-- Recovery rates and regeneration
	{ "recovery rates", mods = { { "LifeRecoveryRate", "INC", 17 }, { "ManaRecoveryRate", "INC", -9 }, { "EnergyShieldRecoveryRate", "MORE", 23 }, { "LifeRecovery", "BASE", 13 }, { "ManaRecovery", "BASE", 7 },
		{ "EnergyShieldRecovery", "BASE", 3.3 }, { "RageRecovery", "BASE", 1 }, { "WardRecovery", "BASE", 2 }, { "LifeRegenPercent", "BASE", 1.7 }, { "ManaRegenPercent", "BASE", 0.3 }, { "WardRegen", "BASE", 5.55 },
		{ "RageRegen", "BASE", 3 }, { "EnergyShieldRegen", "BASE", 11 }, { "EnergyShieldRegenPercent", "BASE", 2 } }, output = { EnergyShield = 301, Rage = 20, Ward = 77 } },
	-- 5.75 / 20 * 100 rounds to 28.7, but 5.75 * 100 / 20 to 28.8.
	{ "last bit of a percentage", mods = { { "RageRecovery", "BASE", 5.75 } }, clear = { "RageRecovery", "RageRegen", "RageRegenPercent", "RageDegen", "RageDegenPercent", "OverflowRageRecovery" }, output = { Rage = 20, RageRecoveryRateMod = 1 } },
	{ "a recovery rate from an output", mods = { { "RageRecovery", "BASE", 13 }, { "WardRecovery", "BASE", 13 } }, output = { RageRecoveryRateMod = 1.5, WardRecoveryRateMod = false } },
	{ "a rate that reads the rate before", mods = { { "LifeRecoveryRate", "INC", 10, nil, { type = "PerStat", stat = "LifeRecoveryRateMod" } }, { "LifeRecovery", "BASE", 13 } }, output = { LifeRecoveryRateMod = 3 } },
	{ "no recovery of life", mods = { { "CannotRecoverLifeOutsideLeech", "FLAG", true }, { "EnergyShieldRechargeAppliesToLife", "FLAG", true }, { "LifeRecoveryRate", "INC", 17 }, { "LifeOnBlock", "BASE", 9 }, { "LifeOnSuppress", "BASE", 8 } } },
	-- The increase that went to another resource is 0 for the later ones, and the next one may pass it on.
	{ "increases that apply to other resources", mods = { { "ManaRegenToLifeRegen", "FLAG", true }, { "ManaRegenToRageRegen", "FLAG", true }, { "LifeRegenToEnergyShieldRegen", "FLAG", true }, { "RageRegenToManaRegen", "FLAG", true },
		{ "ManaRegen", "INC", 23 }, { "RageRegen", "INC", 5 }, { "RageRegen", "BASE", 5 }, { "LifeRegen", "BASE", 10 }, { "ManaRegen", "BASE", 10 }, { "EnergyShieldRegen", "BASE", 10 } } },
	{ "no increase for other resources", mods = flags("RageRegenToWardRegen"), clear = { "RageRegen", "RageRecoveryRate" } },
	{ "an increase without regeneration", mods = { { "ManaRegenToEnergyShieldRegen", "FLAG", true }, { "NoManaRegen", "FLAG", true }, { "ManaRegen", "INC", 23 }, { "ManaRegen", "BASE", 23 }, { "ManaRecovery", "BASE", 5 } } },
	{ "regeneration that recovers other resources", mods = { { "LifeRegenerationRecoversEnergyShield", "FLAG", true }, { "LifeRegenerationRecoversWard", "FLAG", true }, { "ManaRegenerationRecoversLife", "FLAG", true }, { "LifeRegen", "BASE", 10.3 },
		{ "ManaRegen", "BASE", 10.3 }, { "LifeRegen", "MORE", 11 } } },
	-- Another order of the factors gives another last bit.
	{ "last bit of regeneration", mods = { { "LifeRegenerationRecoversWard", "FLAG", true }, { "LifeRegen", "BASE", 7.1 }, { "LifeRegen", "INC", 23 }, { "LifeRegen", "MORE", 11 } }, clear = { "LifeRegen", "LifeRegenPercent", "LifeRecoveryRate" } },
	{ "no regeneration that recovers", mods = flags("RageRegenerationRecoversWard"), clear = { "RageRegen", "RageRegenPercent" } },
	{ "negative regeneration that recovers", mods = { { "RageRegenerationRecoversWard", "FLAG", true }, { "RageRegen", "BASE", -7 } } },
	{ "no regeneration", mods = { { "NoLifeRegen", "FLAG", true }, { "CannotGainMana", "FLAG", true }, { "NoEnergyShieldRegen", "FLAG", true }, { "CannotGainRage", "FLAG", true }, { "LifeRegen", "BASE", 10 }, { "LifeRegen", "INC", 9 },
		{ "RageRegen", "BASE", 10 }, { "ManaRegen", "BASE", 10 }, { "PhysicalDamageMitigatedManaPseudoRecoup", "BASE", 5 }, { "PhysicalDamageMitigatedLifePseudoRecoup", "BASE", 5 } } },
	{ "degeneration", mods = { { "LifeDegen", "BASE", 50 }, { "LifeDegenPercent", "BASE", 2 }, { "LifeDegen", "INC", 13 }, { "LifeDegen", "MORE", 7 }, { "ManaDegen", "BASE", -5 }, { "EnergyShieldDegen", "BASE", 5 } } },
	{ "Zealot's Oath", mods = { { "ZealotsOath", "FLAG", true }, { "LifeRegen", "BASE", 77 }, { "LifeRecovery", "BASE", 11 }, { "OverflowLifeRecovery", "BASE", 5 }, { "OverflowWardRecovery", "BASE", 5 } }, output = { EnergyShield = 301 } },
	{ "Zealot's Oath with degeneration", mods = { { "ZealotsOath", "FLAG", true }, { "LifeDegen", "BASE", 5000 } } },
	{ "unaffected by regeneration", mods = { { "UnaffectedByLifeRegen", "FLAG", true }, { "UnaffectedByManaRegen", "FLAG", true }, { "LifeRegen", "BASE", 77 }, { "LifeRecovery", "BASE", 11 } } },
	{ "regeneration that depends on regeneration", mods = { { "LifeRegen", "INC", 9, nil, { type = "PerStat", stat = "ManaRegenRecovery" } }, { "ManaRegen", "BASE", 9 }, { "EnergyShieldRegen", "BASE", 9, nil, { type = "Condition", var = "CanGainLife" } },
		{ "LifeRegen", "BASE", 9 } } },
	{ "no pools", output = { Mana = "nil", Life = "nil", Rage = "nil", Ward = false, EnergyShield = 0 }, mods = { { "WardRegen", "BASE", 5 }, { "ManaRegenPercent", "BASE", 5 }, { "LifeRegen", "BASE", 5 } }, clear = RECHARGE },
	{ "no pools and no ward", output = { Mana = "nil", Life = "nil", Rage = "nil", Ward = "nil", EnergyShield = 0 }, mods = { { "WardRegen", "BASE", 5 }, { "ManaRegenPercent", "BASE", 5 }, { "LifeRegen", "BASE", 5 } }, clear = RECHARGE },
	{ "negative pool", output = { Rage = -20 }, mods = { { "RageRegen", "BASE", 5 } } },
	-- Recharge
	{ "recharge of life", mods = { { "EnergyShieldRechargeAppliesToLife", "FLAG", true }, { "NoEnergyShieldRecharge", "FLAG", true }, { "EnergyShieldRecharge", "INC", 31 }, { "EnergyShieldRecharge", "MORE", 11 }, { "LifeRecoveryRate", "INC", 7 } }, clear = RECHARGE },
	{ "recharge of both", mods = { { "EnergyShieldRechargeAppliesToLife", "FLAG", true }, { "EnergyShieldRecharge", "INC", 31 }, { "EnergyShieldRecoveryRate", "INC", 7 }, { "EnergyShieldRechargeFaster", "INC", 40 },
		{ "EnergyShieldRechargeFaster", "BASE", -1 } }, clear = RECHARGE, output = { EnergyShield = 777 } },
	{ "no recharge while energy shield cannot be gained", mods = flags("CannotGainEnergyShield"), clear = RECHARGE, output = { EnergyShield = 777, EnergyShieldRechargeDelay = 9 } },
	{ "no recharge", mods = flags("NoEnergyShieldRecharge"), clear = RECHARGE, output = { EnergyShield = 777 } },
	{ "recharge delay", mods = { { "EnergyShieldRechargeBase", "OVERRIDE", 1.5 }, { "EnergyShieldRechargeFaster", "BASE", -1 }, { "EnergyShieldRechargeFaster", "INC", 7 } }, clear = RECHARGE },
	{ "recharge without life", "raised", mods = flags("EnergyShieldRechargeAppliesToLife"), clear = RECHARGE, output = { Life = "nil" } },
	{ "recharge without energy shield", "raised", clear = RECHARGE, output = { EnergyShield = "nil" } },
	-- Recoup. A replaced modifier has the same source and type.
	{ "recoup", mods = { { "LifeRecoup", "BASE", 13 }, { "ManaRecoup", "BASE", 7.5 }, { "EnergyShieldRecoup", "BASE", 3 }, { "PhysicalLifeRecoup", "BASE", 5 }, { "LightningManaRecoup", "BASE", 6 }, { "ColdEnergyShieldRecoup", "BASE", 7 },
		{ "FireLifeRecoup", "BASE", 8 }, { "ChaosLifeRecoup", "BASE", 9 }, { "LifeRecoveryRate", "INC", 17 }, { "ManaRecoveryRate", "INC", -9 }, { "EnergyShieldRecoveryRate", "MORE", 23 } } },
	{ "Sacrosanctum from two sources", mods = { { "AddLifeRecoupToEnergyShieldRecoup", "FLAG", true, source = "One" }, { "AddLifeRecoupToEnergyShieldRecoup", "FLAG", true, source = "Two" }, { "EnergyShieldRecoup", "BASE", 99, source = "One" },
		{ "LifeRecoup", "BASE", 13 }, { "FireLifeRecoup", "BASE", 8 }, { "FireEnergyShieldRecoup", "BASE", 98, source = "One" }, { "FireEnergyShieldRecoup", "BASE", 97, source = "Two" } } },
	{ "Sacrosanctum for life and mana", mods = { { "AddManaRecoupToEnergyShieldRecoup", "FLAG", true, source = "One" }, { "AddLifeRecoupToEnergyShieldRecoup", "FLAG", true, source = "One" }, { "LifeRecoup", "BASE", 13 }, { "ManaRecoup", "BASE", 11 },
		{ "FireLifeRecoup", "BASE", 8 }, { "ColdManaRecoup", "BASE", 7 } } },
	-- ReplaceMod also replaces in the parent, which has the modifiers of the configuration.
	{ "Sacrosanctum of the configuration", mods = { { "AddLifeRecoupToEnergyShieldRecoup", "FLAG", true, source = "One" }, { "EnergyShieldRecoup", "BASE", 99, source = "One", parent = true }, { "LifeRecoup", "BASE", 13 } },
		clear = { "AddLifeRecoupToEnergyShieldRecoup", "EnergyShieldRecoup" } },
	-- Flag accepts the value 0, but Tabulate leaves it out.
	{ "Sacrosanctum with the value 0", "raised", clear = { "AddLifeRecoupToEnergyShieldRecoup" }, mods = { { "AddLifeRecoupToEnergyShieldRecoup", "FLAG", 0 } } },
	{ "mitigated damage regenerated", mods = { { "PhysicalDamageMitigatedLifePseudoRecoup", "BASE", 5 }, { "PhysicalDamageMitigatedManaPseudoRecoup", "BASE", 7 }, { "PhysicalDamageMitigatedManaPseudoRecoupDuration", "BASE", 3 },
		{ "PhysicalDamageMitigatedEnergyShieldPseudoRecoup", "BASE", -7 }, { "ManaRegen", "INC", 23 }, { "ManaRegen", "MORE", 9 }, { "ManaRecoveryRate", "INC", 9 } }, clear = { "NoManaRegen", "CannotGainMana", "NoLifeRegen", "CannotGainLife" } },
	-- Damage reduction and movement
	{ "damage reduction", mods = { { "DamageReductionMax", "MAX", 60 }, { "PhysicalDamageReduction", "BASE", 71 }, { "FireDamageReductionMax", "MAX", 20 }, { "ElementalDamageReduction", "BASE", 33 }, { "ColdDamageReductionWhenHit", "BASE", 12 },
		{ "LightningDamageReductionWhenHit", "BASE", 90 } } },
	{ "damage reduction limits", mods = { { "PhysicalDamageReduction", "BASE", 171 }, { "FireDamageReduction", "BASE", -171 }, { "ChaosDamageReductionMax", "MAX", 95 }, { "ChaosDamageReduction", "BASE", 93 } } },
	{ "movement speed of its own", mods = { { "MovementSpeed", "OVERRIDE", 0.7 }, { "MovementSpeedEqualHighestLinkedPlayers", "FLAG", true } }, output = { ActionSpeedMod = 1.13 }, party = 1.7 },
	{ "movement speed not below its base", mods = { { "MovementSpeed", "OVERRIDE", 0.7 }, { "MovementSpeedCannotBeBelowBase", "FLAG", true } }, output = { ActionSpeedMod = 1.13 } },
	{ "movement speed above its base", mods = { { "MovementSpeed", "OVERRIDE", 1.2 }, { "MovementSpeedCannotBeBelowBase", "FLAG", true } } },
	{ "movement speed", mods = { { "MovementSpeed", "BASE", 0.13 }, { "MovementSpeed", "INC", -50 }, { "MovementSpeed", "MORE", 9 } }, output = { ActionSpeedMod = 1.1357 } },
	{ "movement speed of a linked player", mods = flags("MovementSpeedEqualHighestLinkedPlayers"), clear = { "MovementSpeed" }, party = 1.7 },
	{ "no movement speed of a linked player", mods = { { "MovementSpeedEqualHighestLinkedPlayers", "FLAG", true }, { "MovementSpeed", "INC", 30 } }, party = "nil" },
	-- 0 is a value in Lua, so it is the speed of the linked player.
	{ "movement speed 0 of a linked player", mods = { { "MovementSpeedEqualHighestLinkedPlayers", "FLAG", true }, { "MovementSpeed", "INC", 30 } }, clear = { "MovementSpeed", "MovementSpeedCannotBeBelowBase" }, party = 0 },
	{ "movement speed without a party", "raised", mods = flags("MovementSpeedEqualHighestLinkedPlayers"), clear = { "MovementSpeed" }, party = false },
	{ "no action speed", "raised", output = { ActionSpeedMod = "nil" } },
	{ "blind enemy", mods = { { "Blind", "FLAG", true, enemy = true }, { "BlindEffect", "INC", 17, enemy = true }, { "BuffEffectOnSelf", "INC", 11, enemy = true }, { "BlindEffect", "INC", 99 } } },
	{ "weapon swap", mods = { { "WeaponSwapSpeed", "INC", 33 }, { "WeaponSwapSpeed", "BASE", 77 } } },
	{ "no weapon swap speed", mods = { { "WeaponSwapSpeed", "MORE", -100 } } },
	-- Avoidance
	{ "recovery on block", mods = { { "LifeOnBlock", "BASE", 9 }, { "LifeOnSuppress", "BASE", 8 }, { "ManaOnBlock", "BASE", 7 }, { "WardOnBlock", "BASE", 6 }, { "EnergyShieldOnBlock", "BASE", 5 }, { "EnergyShieldOnSpellBlock", "BASE", 4 },
		{ "EnergyShieldOnSuppress", "BASE", 3 } }, clear = { "CannotRecoverLifeOutsideLeech" } },
	{ "damage avoidance above the limit", mods = { { "AvoidFireDamageChance", "BASE", 9 }, { "AvoidColdDamageChance", "BASE", 99 }, { "AvoidChaosDamageChance", "BASE", -9 }, { "AvoidProjectilesChance", "BASE", 99 }, { "AvoidAllDamageFromHitsChance", "BASE", 98 } } },
	{ "avoidance", mods = { { "AvoidProjectilesChance", "BASE", 9 }, { "AvoidAllDamageFromHitsChance", "BASE", 8 }, { "AvoidBlind", "BASE", 31 }, { "AvoidImpale", "BASE", 131 }, { "AvoidCurse", "BASE", 41 }, { "ReduceCritExtraDamage", "BASE", 31 } } },
	{ "avoidance of physical damage", mods = { { "AvoidPhysicalDamageChance", "BASE", 9 } } },
	{ "no avoidance of a type", mods = { { "AvoidChaosDamageChance", "BASE", -9 } }, clear = { "AvoidPhysicalDamageChance", "AvoidLightningDamageChance", "AvoidColdDamageChance", "AvoidFireDamageChance" } },
	{ "immunities", mods = flags("BlindImmune", "ImpaleImmune", "CorruptedBloodImmune", "MaimImmune", "CurseImmune") },
	{ "other immunities", mods = flags("HinderImmune", "KnockbackImmune", "SilenceImmune") },
	{ "Ancestral Vision", mods = { { "SpellSuppressionAppliesToAilmentAvoidance", "FLAG", true }, { "SpellSuppressionAppliesToAilmentAvoidancePercent", "BASE", 55 }, { "AvoidIgnite", "BASE", 3.3 } }, suppression = 37 },
	{ "Ancestral Vision above the limit", mods = { { "SpellSuppressionAppliesToAilmentAvoidance", "FLAG", true }, { "SpellSuppressionAppliesToAilmentAvoidancePercent", "BASE", 11 } }, suppression = 301 },
	-- 29 / 100 * 100 is below 29, but 29 * 100 / 100 is not.
	{ "last bit of Ancestral Vision", mods = { { "SpellSuppressionAppliesToAilmentAvoidance", "FLAG", true }, { "SpellSuppressionAppliesToAilmentAvoidancePercent", "BASE", 29 } }, clear = { "SpellSuppressionAppliesToAilmentAvoidancePercent" }, suppression = 100 },
	{ "Stormshroud", mods = { { "ShockAvoidAppliesToElementalAilments", "FLAG", true }, { "AvoidShock", "BASE", 21.5 }, { "AvoidAilments", "BASE", 3 }, { "AvoidElementalAilments", "BASE", 4 }, { "AvoidBleed", "BASE", 7.7 }, { "AvoidChill", "BASE", 90 } } },
	{ "Stormshroud below 0", mods = { { "ShockAvoidAppliesToElementalAilments", "FLAG", true }, { "AvoidShock", "BASE", -30.5 }, { "AvoidFreeze", "BASE", 130 } }, clear = { "AvoidShock", "AvoidFreeze", "FreezeImmune", "ElementalAilmentImmune" } },
	{ "Stormshroud without avoidance", mods = flags("ShockAvoidAppliesToElementalAilments"), clear = { "AvoidShock" } },
	{ "immune to ailments", mods = flags("BleedImmune", "IgniteImmune") },
	{ "immune to elemental ailments", mods = flags("PoisonImmune", "ElementalAilmentImmune") },
	{ "ailment threshold", mods = { { "AilmentThreshold", "INC", 21 }, { "AilmentThreshold", "MORE", 5 }, { "AilmentThreshold", "BASE", 77 }, { "AvoidPoison", "BASE", 170 } } },
	{ "ailment threshold from energy shield", mods = { { "AilmentThresholdFromEnergyShield", "BASE", 41 }, { "AilmentThreshold", "INC", 21 }, { "AilmentThreshold", "MORE", 5 } }, clear = { "IndomitableWill" }, output = { EnergyShield = 3001, Mana = 707 } },
	{ "ailment threshold from mana", mods = { { "AilmentThresholdFromEnergyShield", "BASE", 41 }, { "IndomitableWill", "FLAG", true } }, output = { EnergyShield = 3001, Mana = 707 } },
	{ "ailment threshold from 0 mana", mods = { { "AilmentThresholdFromEnergyShield", "BASE", 41 }, { "IndomitableWill", "FLAG", true } }, output = { EnergyShield = 3001, Mana = 0 } },
	{ "last bit of the ailment threshold", mods = { { "AilmentThresholdFromEnergyShield", "BASE", 29 } }, clear = { "AilmentThresholdFromEnergyShield", "IndomitableWill" }, output = { EnergyShield = 100 } },
	{ "ailment threshold without mana", mods = { { "AilmentThresholdFromEnergyShield", "BASE", 41 }, { "IndomitableWill", "FLAG", true } }, output = { EnergyShield = 3001, Mana = "nil" } },
	{ "ailment threshold without any mana", mods = { { "AilmentThresholdFromEnergyShield", "BASE", 41 }, { "IndomitableWill", "FLAG", true } }, output = { EnergyShield = 3001, Mana = false } },
	{ "ailment threshold with mana nil", mods = { { "AilmentThresholdFromEnergyShield", "BASE", 41 }, { "IndomitableWill", "FLAG", true } }, output = { EnergyShield = 3001, Mana = "nil" } },
	-- The energy shield is a factor even without a modifier.
	{ "ailment threshold without energy shield", "raised", mods = flags("CannotGainEnergyShield"), clear = { "IndomitableWill", "EnergyShieldRechargeAppliesToLife" }, output = { EnergyShield = "nil" } },
	-- Refused in every fixture, not only where a random state happens to be
	{ "ailment threshold with energy shield false", "refused: arithmetic on a value that is not a number where Lua raises", mods = flags("CannotGainEnergyShield"), clear = { "IndomitableWill", "EnergyShieldRechargeAppliesToLife" }, output = { EnergyShield = false } },
	-- Effects on self
	{ "effects on self", mods = { { "LightRadius", "INC", 11 }, { "CurseEffectOnSelf", "INC", -30 }, { "CurseEffectOnSelf", "MORE", 9 }, { "ExposureEffectOnSelf", "INC", 13 }, { "WitherEffectOnSelf", "MORE", -7 }, { "ReduceCritExtraDamage", "BASE", 131 } } },
	{ "negative effects on self", mods = { { "CurseEffectOnSelf", "INC", -130 }, { "ExposureEffectOnSelf", "INC", -130 }, { "WitherEffectOnSelf", "INC", -130 } } },
	{ "durations on self", mods = { { "SelfDebuffExpirationRate", "BASE", 23 }, { "SelfBlindDuration", "INC", 11 }, { "SelfBlindDuration", "MORE", 9 }, { "SelfIgniteDebuffExpirationRate", "BASE", 7 }, { "SelfPoisonDebuffExpirationRate", "BASE", 7 },
		{ "SelfAilmentDuration", "INC", -17 }, { "SelfElementalAilmentDuration", "MORE", 13 }, { "SelfBleedDuration", "INC", 7 }, { "SelfFreezeDuration", "INC", -3 } } },
	{ "last bit of a duration", mods = { { "SelfDebuffExpirationRate", "BASE", 23 }, { "SelfBleedDuration", "INC", -20 }, { "SelfBleedDuration", "MORE", 9 } },
		clear = { "SelfDebuffExpirationRate", "SelfBleedDebuffExpirationRate", "SelfBleedDuration", "SelfAilmentDuration" } },
	{ "debuffs that do not expire", mods = { { "SelfDebuffExpirationRate", "BASE", -100 } }, clear = { "SelfDebuffExpirationRate" } },
	{ "Firesong", mods = { { "IgniteDurationAppliesToElementalAilments", "FLAG", true }, { "SelfIgniteDuration", "INC", -31 }, { "SelfIgniteDuration", "MORE", -7 }, { "SelfShockDuration", "INC", 3 }, { "SelfElementalAilmentDuration", "INC", 5 } } },
	{ "Firesong without a duration", mods = flags("IgniteDurationAppliesToElementalAilments"), clear = { "SelfIgniteDuration" } },
	{ "ailment magnitudes of the enemy", mods = { { "SelfIgniteEffect", "INC", 13 }, { "SelfBleedEffect", "MORE", -9 }, { "EnemyShockMagnitude", "INC", 31, enemy = true }, { "AilmentMagnitude", "INC", 7, enemy = true }, { "AilmentMagnitude", "INC", 77 },
		{ "EnemyChillMagnitude", "INC", 5 } } },
	{ "ailment magnitudes on self", mods = { { "Condition:ChilledSelf", "FLAG", true }, { "Condition:BleededSelf", "FLAG", true }, { "EnemyChillMagnitude", "INC", 5 }, { "EnemyShockMagnitude", "INC", 5 }, { "EnemyChillMagnitude", "INC", 6, enemy = true },
		{ "AilmentMagnitude", "MORE", 77 } } },
}
local SELF_TEST = { "self-test", mods = { ARCANE_SURGE, { "ManaRegen", "INC", 5 }, { "ManaRegen", "BASE", 3 } }, clear = { "MaimImmune" } }
-- States for writes that come too late. Together they reach every write of the slice.
local LATE = {
	{ "everything", mods = { ARCANE_SURGE, { "ArcaneSurgeDamage", "MAX", 13 }, { "LifeRecoveryRate", "INC", 17 }, { "ManaRecoveryRate", "INC", -9 }, { "EnergyShieldRecoveryRate", "MORE", 23 }, { "ManaRegen", "BASE", 41 }, { "LifeRegen", "BASE", 43 },
		{ "EnergyShieldRegen", "BASE", 17 }, { "RageRegen", "BASE", 3 }, { "WardRegen", "BASE", 5 }, { "ManaRegen", "INC", 23 }, { "ManaRegenToLifeRegen", "FLAG", true }, { "LifeRegenToEnergyShieldRegen", "FLAG", true }, { "EnergyShieldRegenToRageRegen", "FLAG", true },
		{ "RageRegenToWardRegen", "FLAG", true }, { "ManaRegenerationRecoversLife", "FLAG", true }, { "LifeRegenerationRecoversEnergyShield", "FLAG", true }, { "EnergyShieldRegenerationRecoversRage", "FLAG", true }, { "RageRegenerationRecoversWard", "FLAG", true },
		{ "ManaDegen", "BASE", 2 }, { "LifeDegen", "BASE", 2 }, { "EnergyShieldDegen", "BASE", 2 }, { "RageDegen", "BASE", 1 }, { "WardDegen", "BASE", 1 }, { "EnergyShieldRechargeAppliesToLife", "FLAG", true },
		{ "LifeRecoup", "BASE", 13 }, { "ManaRecoup", "BASE", 7.5 }, { "EnergyShieldRecoup", "BASE", 3 }, { "PhysicalManaRecoup", "BASE", 6 }, { "LightningManaRecoup", "BASE", 6 }, { "ColdManaRecoup", "BASE", 6 },
		{ "FireManaRecoup", "BASE", 6 }, { "ChaosManaRecoup", "BASE", 6 }, { "PhysicalLifeRecoup", "BASE", 5 }, { "LightningLifeRecoup", "BASE", 5 }, { "ColdLifeRecoup", "BASE", 5 }, { "FireLifeRecoup", "BASE", 5 }, { "ChaosLifeRecoup", "BASE", 5 }, { "AddLifeRecoupToEnergyShieldRecoup", "FLAG", true, source = "One" }, { "AddManaRecoupToEnergyShieldRecoup", "FLAG", true, source = "Two" },
		{ "PhysicalDamageMitigatedLifePseudoRecoup", "BASE", 5 }, { "PhysicalDamageMitigatedManaPseudoRecoup", "BASE", 7 }, { "PhysicalDamageMitigatedEnergyShieldPseudoRecoup", "BASE", 3 }, { "PhysicalDamageMitigatedManaPseudoRecoupDuration", "BASE", 3 },
		{ "PhysicalDamageReduction", "BASE", 21 }, { "ElementalDamageReduction", "BASE", 33 }, { "ChaosDamageReduction", "BASE", 11 }, { "MovementSpeed", "INC", -30 }, { "MovementSpeedCannotBeBelowBase", "FLAG", true }, { "WeaponSwapSpeed", "BASE", 77 },
		{ "WeaponSwapSpeed", "INC", 33 }, { "Blind", "FLAG", true, enemy = true }, { "LifeOnBlock", "BASE", 9 }, { "LifeOnSuppress", "BASE", 8 }, { "ManaOnBlock", "BASE", 7 }, { "WardOnBlock", "BASE", 6 }, { "EnergyShieldOnBlock", "BASE", 5 },
		{ "EnergyShieldOnSpellBlock", "BASE", 4 }, { "EnergyShieldOnSuppress", "BASE", 3 }, { "AvoidFireDamageChance", "BASE", 9 }, { "AvoidChaosDamageChance", "BASE", 8 }, { "MaimImmune", "FLAG", true }, { "KnockbackImmune", "FLAG", true },
		{ "SpellSuppressionAppliesToAilmentAvoidance", "FLAG", true }, { "SpellSuppressionAppliesToAilmentAvoidancePercent", "BASE", 55 }, { "ShockAvoidAppliesToElementalAilments", "FLAG", true }, { "AvoidShock", "BASE", 21.5 },
		{ "SelfDebuffExpirationRate", "BASE", 23 }, { "IgniteDurationAppliesToElementalAilments", "FLAG", true }, { "SelfIgniteDuration", "INC", 31 }, { "SelfIgniteDuration", "MORE", 7 } },
		clear = { "CannotRecoverLifeOutsideLeech", "NoEnergyShieldRecharge" }, output = { EnergyShield = 301, Rage = 20, Ward = 77 }, suppression = 40 },
	{ "Zealot's Oath", mods = { { "ZealotsOath", "FLAG", true }, { "LifeRegen", "BASE", 77 }, { "LifeRecovery", "BASE", 11 }, { "NoManaRegen", "FLAG", true }, { "NoEnergyShieldRecharge", "FLAG", true }, ARCANE_SURGE, { "ArcaneSurgeLifeRegen", "FLAG", true } },
		clear = { "EnergyShieldRechargeAppliesToLife" }, output = { EnergyShield = 301 } },
	{ "without recovery", mods = flags("CannotRecoverLifeOutsideLeech", "EnergyShieldRechargeAppliesToLife", "CannotGainEnergyShield", "NoLifeRegen", "HinderImmune", "CorruptedBloodImmune") },
}

local function makeCase(case, actor)
	local db = actor.modDB
	while db do
		for _, name in ipairs(case.clear or {}) do set(db.mods, name, nil) end
		db = db.parent
	end
	for _, mod in ipairs(case.mods or {}) do
		addMod(mod.enemy and actor.enemy.modDB or mod.parent and actor.modDB.parent or actor.modDB, { name = mod[1], type = mod[2], value = mod[3], flags = mod[4] and ModFlag[mod[4]] or 0, keywordFlags = 0,
			source = mod.source or "Test", mod[5] })
	end
	for key, value in pairs(case.output or {}) do
		if value == "nil" then value = nil end
		set(actor.output, key, value)
	end
	for key, value in pairs(case.conditions or {}) do set(actor.modDB.conditions, key, value) end
	if case.party == false then set(actor, "partyMembers", nil)
	elseif case.party ~= nil then set(actor.partyMembers.output, "MovementSpeedMod", case.party ~= "nil" and case.party or nil) end
end

-- Writes that come too late. A modifier can depend on any output, condition or modifier, so moving a write
-- behind a query is a mistake, even if no line in between reads it. For each write of a state, the fault
-- crate shows the next queries the value from before, and a modifier that depends on it makes the difference.
local VALUES = { BASE = { 40, -30, 3000 }, INC = { 40, 200 }, MORE = { 40, -60 }, FLAG = { true }, OVERRIDE = { 25 }, MAX = { 500, 5000 } }
local WINDOW = 40
-- Calls check(queries) with states for the write until it returns true: the value from before is visible for
-- that many queries. Returns their number, 0 if no state finds the write, or nil if no query comes before the
-- next write of the same, or none that could read it.
local function findLate(actor, events, at, check)
	local write, queries, readers = events[at], 0, 0
	-- What a tag sees of an output that is false or nil. true raises.
	local new = write.value or 0
	local old = write.before or 0
	if write.output and write.first then old = (new == true and 0 or new) - 1 - math.abs(new == true and 0 or new) end
	local var = write.condition or write.row and write.row:match("^Condition:(.*)")
	local size = write.output and type(old) == "number" and type(new) == "number" and math.abs(new - old) or 1
	for i = at + 1, #events do
		local query = events[i]
		-- A modifier of another source stays beside the first one.
		if query.key == write.key and not write.row then break end
		if not query.key then
			queries = queries + 1
			if queries > WINDOW then break end
			for _, ask in ipairs(query) do
				local tag
				if write.output then
					-- What the enemy's modifiers can read of this actor
					tag = ask.side == 2 and { type = "PerStat", stat = write.output, div = size, actor = "enemy" }
						or { type = "StatThreshold", stat = write.output, threshold = new == true and 0 or (old + new) / 2, upper = new ~= true and old > new or nil }
				elseif var then
					tag = ask.side == 2 and { type = "ActorCondition", actor = "enemy", var = var } or { type = "Condition", var = var }
				end
				-- Other modifiers are only read by a query for their name.
				if tag or ask.name == write.row and ask.type == write.type and ask.side == 1 then
					readers = readers + 1
					for _, value in ipairs(tag and VALUES[ask.type] or { 0, 40 }) do
						local mark = #undo
						if write.output and write.first then set(actor.output, write.output, old) end
						addMod(ask.side == 1 and actor.modDB or actor.enemy.modDB, { name = ask.name, type = tag and ask.type or "BASE", value = value, flags = 0, keywordFlags = 0,
							source = "Test", tag })
						local done = check(queries, ask.name)
						takeBack(mark)
						if done then return queries end
					end
				end
			end
		end
	end
	if readers > 0 then return 0 end
end
local function lateWrites(env, actor, suppression, check)
	for _, case in ipairs(LATE) do
		makeCase(case, actor)
		local kept = undo
		undo = {}
		local events = {}
		local suppression, count = case.suppression or suppression, {}
		assert(not listen(env, actor, suppression, events))
		for at, write in ipairs(events) do
			if write.key then count[write.key] = (count[write.key] or 0) + 1 end
			local new = write.value
			-- A number that nothing can tell from the old one, or the same value again, moves without effect.
			if write.key and (type(new) ~= "number" or new - new == 0) and (write.first or write.row or (write.before or 0) ~= (new or 0)) then
				local nth = count[write.key]
				local queries = findLate(actor, events, at, function(...) return check(suppression, case[1], write.key, nth, ...) end)
				log("late\t%s\t%s %d\t%s", case[1], write.key, nth, queries or "unread")
			end
		end
		undo = kept
		takeBack()
	end
end
local BASE = { -60, -7.3, 0.1, 5, 12.5, 30, 50, 100, 130 }
local function makeRandom(env, actor)
	for _, ask in ipairs(asked) do
		if draw(6) == 1 then
			for _ = 1, draw(2) do
				local value = ask.type == "FLAG" or pick(BASE)
				local mod = { name = ask.name, type = ask.type, value = value, flags = 0, keywordFlags = 0, source = pick({ "Test", "Other" }) }
				-- Tags that read what the slice writes find a write in another place.
				local tag = draw(10)
				if tag == 1 and ask.type ~= "FLAG" then mod[1] = { type = "PerStat", stat = pick(writes), div = 50, limit = 3, actor = ask.side == 2 and "enemy" or nil }
				elseif tag == 2 then mod[1] = { type = "StatThreshold", stat = pick(writes), threshold = pick(BASE) }
				elseif tag == 3 then mod.flags = pick({ ModFlag.Attack, ModFlag.Spell, ModFlag.Cast })
				elseif tag == 4 then mod[1] = { type = "Condition", var = pick({ "CanGainMana", "CanGainLife", "CanGainEnergyShield", "AffectedByArcaneSurge" }), neg = draw(2) == 1 or nil } end
				addMod(ask.side == 1 and actor.modDB or actor.enemy.modDB, mod)
			end
		end
	end
	for _, key in ipairs(reads) do
		if draw(8) == 1 then set(actor.output, key, pick({ 0, 100, 37.5, -20, 1234.5, 75 })) end
	end
	-- What an earlier calculation left, which a modifier sees until the slice writes it
	for _, key in ipairs(writes) do
		if draw(4) == 1 then set(actor.output, key, pick({ 0, 100, 37.5, -20, 1234.5, 75, false })) end
	end
	if draw(3) == 1 then set(actor.modDB.conditions, "AffectedByArcaneSurge", draw(2) == 1) end
	-- An output that is missing or no number: Lua raises or takes the next value.
	if draw(8) == 1 then
		local value
		if draw(2) == 1 then value = false end
		set(actor.output, pick(reads), value)
	end
	if draw(12) == 1 then set(actor.output, pick(writes), true) end
	return pick({ 0, 12.5, 40, 333, -7 })
end

-- Lines that only a breakdown reaches are not ported.
local unreached = {}
local function requiredLines()
	local skip, required = nil, {}
	for number = 1, #lines do
		local indent = lines[number]:match("^(\t*)if breakdown then")
		if not skip then skip = indent end
		if not skip then required[number] = true
		elseif lines[number]:find("^" .. skip .. "end") then skip = nil end
	end
	local active, visited = {}, {}
	local function visit(f)
		if visited[f] or debug.getinfo(f, "S").source ~= "@reference" then return end
		visited[f] = true
		for number in pairs(debug.getinfo(f, "L").activelines) do
			if required[number] then active[#active + 1] = number end
		end
		-- The local functions that it calls
		for i = 1, math.huge do
			local name, value = debug.getupvalue(f, i)
			if not name then break end
			if type(value) == "function" then visit(value) end
		end
	end
	visit(interpreted.recovery)
	visit(interpreted.damageReductions)
	return active
end
for _, number in ipairs(requiredLines()) do wanted[number] = true end
local function uncovered()
	local list = {}
	for _, number in ipairs(requiredLines()) do
		if not covered[number] then list[#list + 1] = number end
	end
	return list
end

local results = { sets = {}, refused = {}, made = {}, first = nil }
local function describe(what, label, why) return ("%s %s: %s"):format(what, label, why) end
-- The only refusal of the slice. Lua raises there too, unless a string could be a number.
local NO_NUMBER = "arithmetic on a value that is not a number where Lua raises"
-- Whether a made state gave something else than it should. wanted: the outcome, or "refused: reason"
local function unexpected(result, why, wanted)
	if wanted then
		local outcome, reason = wanted:match("^(%a+):? ?(.*)$")
		return result ~= outcome or not tostring(why):find(reason, 1, true)
	end
	return result == "differs" or result == "refused" and why ~= NO_NUMBER
end
-- Counts a call of the fixture. An error in both is no result to serve.
local function tally(per, result, why)
	if result == "raised" then result, why = "differs", "raised" end
	per[result] = per[result] + 1
	return result, why
end

-- Compares a made state and counts the result.
local function madeState(env, actor, suppression, name, wanted)
	local result, why = compare(env, actor, suppression)
	results.made[result] = (results.made[result] or 0) + 1
	if unexpected(result, why, wanted) then
		results.wrong = results.wrong + 1
		results.first = results.first or describe("made state", name, result .. " " .. tostring(why))
	end
end

-- Every comparison above gets something that it has to find.
local function selfTest(env, actor, suppression)
	local function expect(ok, what)
		assert(ok, "self-test: " .. what)
		tested = tested + 1
	end
	makeCase(SELF_TEST, actor)
	local before, lua, raised = refer(env, actor, suppression)
	local result, why, shadow = judge(actor, suppression, before, lua, raised)
	expect(result == "served", "the first state is " .. result .. " " .. tostring(why))
	local arena = before.handle.arena
	expect(arena.stores.map[actor.modDB] == 0 and arena.stores.n > 1, "the stores have other numbers")
	for i, wrong in ipairs(WRONG) do
		lib.pob_recovery_shadow_run(shadow, 1, 1, reply)
		local copy = decode(arena.refs.list)
		lib.pob_recovery_shadow_done(reply)
		wrong(copy, arena.actors.map[actor], arena.stores.map[actor.modDB])
		expect(stateDiff(copy, arena, actor, lua), "a wrong state passes: " .. i)
	end
	expect(rowDiff({ name = "Test", type = "BASE", value = 1 }, { name = "Test", type = "BASE", value = 1, { type = "Condition" } }), "a tag passes")
	expect(sameBucket({ WRONG }, { WRONG }) and not sameBucket({ WRONG }, { CHANGED }), "another modifier passes")

	for _, db in ipairs({ actor.modDB, actor.enemy.modDB }) do
		for i, change in ipairs(CHANGED) do
			local back = change(db)
			if back then
				-- A new key may move the others. The second time it finds its place.
				back()
				local without = pack(env, actor)
				back = change(db)
				local differs = not samePack(without, pack(env, actor))
				back()
				expect(differs, "a change passes: " .. i)
				expect(samePack(without, pack(env, actor)), "a change was not taken back: " .. i)
				changed[i] = true
			end
		end
	end
	local more = shallow(arena)
	more.rows = setmetatable({ n = arena.rows.n + 1 }, { __index = arena.rows })
	expect(not samePack(before, { bytes = before.bytes, handle = { arena = more } }), "another number of rows passes")

	-- A reference that changes what it must not, and a state that cannot be packed
	local kept, conditions = reference, actor.modDB.conditions
	local meta = getmetatable(conditions)
	setmetatable(conditions, { __index = function() end })
	local packed, broken = refer(env, actor, suppression)
	setmetatable(conditions, meta)
	expect(not packed and broken:find("__index function", 1, true), "a broken pack is not refused")
	actor.Planted = 1
	local enemy = actor.enemy.modDB.conditions
	for message, plant in pairs({ ["Lua changed more than the slice may"] = function() enemy.Planted = true end,
		["Lua wrote actor.Written"] = function() actor.Written = 1 end, ["Lua removed actor.Planted"] = function() actor.Planted = nil end }) do
		reference = function(...)
			plant()
			return kept(...)
		end
		local ok, err = pcall(refer, env, actor, suppression)
		enemy.Planted, actor.Written, actor.Planted = nil, nil, 1
		expect(not ok and tostring(err):find(message, 1, true), "passes, but " .. message)
	end
	reference, actor.Planted = kept, nil

	-- One side raises and the other does not
	expect(judge(actor, suppression, before, nil, "planted") == "differs", "Lua raises alone")
	set(actor.output, "ActionSpeedMod", nil)
	local without = pack(env, actor)
	expect(judge(actor, suppression, without, lua) == "differs", "Rust raises alone")
	set(actor, "partyMembers", {})
	expect(judge(actor, suppression, before, lua) == "refused", "partyMembers that are not in the snapshot")
	takeBack()

	for _, case in ipairs({ { false, "served" }, { true, "differs" }, { true, "refused", "another reason" }, { false, "refused", NO_NUMBER }, { true, "refused", "arithmetic on a value that is not a number" },
		{ false, "raised" }, { true, "served", nil, "refused" }, { true, "refused", NO_NUMBER, "served" }, { false, "refused", "this reason", "refused: this" },
		{ true, "refused", "another reason", "refused: this" }, { true, "served", "this", "refused: this" } }) do
		expect(unexpected(case[2], case[3] or "", case[4]) == case[1], "outcome " .. case[2] .. " for " .. tostring(case[4]))
	end
	for result, counts in pairs({ served = "served", refused = "refused", differs = "differs", raised = "differs" }) do
		local per = { served = 0, refused = 0, differs = 0 }
		expect(tally(per, result) == counts and per[counts] == 1 and per.served + per.refused + per.differs == 1, result .. " is counted as another result")
	end

	-- A made state with a wrong number has to be counted, and one without must not be.
	local kept = results
	for wrong, change in pairs({ [0] = 0, 1e-9 }) do
		results = { made = {}, wrong = 0 }
		plant = function(s, own) s.frames[own].LightRadiusMod = s.frames[own].LightRadiusMod + change end
		madeState(env, actor, suppression, "planted")
		expect(results.wrong == wrong and (results.first ~= nil) == (wrong == 1) and results.made[wrong == 1 and "differs" or "served"] == 1, "a made state is counted wrong: " .. wrong)
	end
	plant, results = nil, kept
end
-- Calls check with each made state, until it returns true.
local function runMade(env, actor, suppression, check)
	listen(env, actor, suppression)
	for _, case in ipairs(CASES) do
		makeCase(case, actor)
		listen(env, actor, case.suppression or suppression)
		takeBack()
	end
	-- The line hook is slow, the faults do not need it, and the reference has to agree compiled as well.
	reference = faults == 0 and interpreted.recovery or original
	local done
	for _, case in ipairs(CASES) do
		makeCase(case, actor)
		done = done or check(case.suppression or suppression, case[1], case[2] or "served")
		takeBack()
	end
	for i = 1, random do
		if i > 100 then reference = original end
		local suppression = makeRandom(env, actor)
		done = done or check(suppression, "random " .. i)
		takeBack()
	end
	reference = original
end

---------------------------------------------------------------------------
-- Candidates

local set_, label, made, breakdowns = "base", nil, false, 0
-- Compares a call of the fixture and counts the result.
local function candidate(env, actor, suppression)
	local key = set_ .. " " .. (actor == env.minion and "minion" or "player")
	local per = results.sets[key] or { calls = 0, served = 0, refused = 0, differs = 0 }
	results.sets[key] = per
	per.calls = per.calls + 1
	local result, why = compare(env, actor, suppression, per.calls <= 20 and not plant)
	result, why = tally(per, result, why)
	if result == "refused" then results.refused[why] = (results.refused[why] or 0) + 1 end
	if result == "differs" then results.first = results.first or describe(key, tostring(label), why) end
end
-- Every value that Rust returned, changed by one bit or to another type, has to arrive in the counted result
-- on the way that a candidate takes. planted: 0 before, 1 after. With -1, the next candidate is counted with a
-- wrong number, which shadow_recovery.py has to report.
local planted = faults < 0 and -1 or 0
local function selfTestRoute(env, actor, suppression)
	local kept = results
	local function each(state, visit)
		for _, frame in pairs(state.frames) do
			for key in pairs(frame or {}) do visit(frame, key) end
		end
		for _, own in pairs(state.stores) do
			for key in pairs(own.conditions) do visit(own.conditions, key) end
			for key in pairs(own.multipliers) do visit(own.multipliers, key) end
			for _, rows in pairs(own.changed) do for i in ipairs(rows) do visit(rows, i) end end
		end
		for _, row in pairs(state.rows) do for _, key in ipairs(ROW_KEYS) do visit(row, key) end end
	end
	local function count()
		results = { sets = {}, refused = {} }
		candidate(env, actor, suppression)
		return results.sets[set_ .. " " .. (actor == env.minion and "minion" or "player")], results.first
	end
	local total = 0
	plant = function(state) each(state, function() total = total + 1 end) end
	local per = count()
	assert(per.served == 1 and per.differs == 0 and total > 400, "self-test: the first candidate is not equal, or has few values: " .. total)
	local bits = ffi.new("union { double number; uint64_t bits; }")
	for wanted = 1, total do
		plant = function(state)
			local at = 0
			each(state, function(t, key)
				at = at + 1
				if at ~= wanted then return end
				if type(t[key]) == "number" then
					bits.number = t[key]
					bits.bits = bits.bits + 1
					t[key] = tonumber(bits.number)
				else t[key] = type(t[key]) ~= "boolean" and "wrong" or not t[key] end
			end)
		end
		local per, first = count()
		assert(per.calls == 1 and per.differs == 1 and per.served == 0 and first, "self-test: a wrong value is not counted: " .. wanted)
		tested = tested + 1
	end
	plant, results = nil, kept
end
compiled.recovery = function(env, actor, suppression)
	if not made and not actor.breakdown then
		made = true
		selfTest(env, actor, suppression)
		if faults <= 0 then
			results.made, results.wrong = {}, 0
			if faults == 0 then runMade(env, actor, suppression, function(...) madeState(env, actor, ...) end) end
			unreached = uncovered()
			-- Without any run, all of them are unreached.
			covered = {}
			local all = #uncovered()
			assert(all > 150, "self-test: only " .. all .. " lines have to be reached")
			tested = tested + 1
		else
			-- The last number only refuses, so no state may find it.
			local found = {}
			runMade(env, actor, suppression, function(suppression, name, wanted)
				local before, lua, raised = refer(env, actor, suppression)
				local done = true
				-- Without a fault, the state has to be right. Else it would find every fault.
				if before then
					local result, why = judge(actor, suppression, before, lua, raised)
					if unexpected(result, why, wanted) then error(describe("without a fault, made state", name, result .. " " .. tostring(why)), 0) end
				end
				for fault = 1, before and faults + 1 or 0 do
					if not found[fault] then
						lib.pob_recovery_shadow_fault(fault)
						local result, why = judge(actor, suppression, before, lua, raised)
						-- A refusal is no difference.
						if result ~= "refused" and unexpected(result, why, wanted) then found[fault] = describe("made state", name, result .. " " .. tostring(why)) end
						done = done and (found[fault] or fault > faults)
					end
				end
				lib.pob_recovery_shadow_fault(0)
				return before and done
			end)
			lateWrites(env, actor, suppression, function(suppression, name, key, nth, queries, asks)
				local before, lua, raised = refer(env, actor, suppression)
				local result, why = judge(actor, suppression, before, lua, raised)
				-- A modifier that depends on true raises in Lua. Rust refuses that.
				if unexpected(result, why) then error(describe("without a late write", name, key .. " before " .. asks .. ": " .. tostring(why)), 0) end
				lib.pob_recovery_shadow_late(key, #key, nth, queries)
				local result = judge(actor, suppression, before, lua, raised)
				-- The write has to happen in Rust, or nothing was late.
				assert(lib.pob_recovery_shadow_late("", 0, 0, 0) == 1, "no write " .. key)
				return result == "differs"
			end)
			for fault = 1, faults + 1 do log("fault\t%d\t%s", fault, found[fault] or "") end
			for _, key in ipairs(writes) do log("written\t%s", key) end
			error("the faults ran", 0)
		end
	end
	-- The calculation behind the Calcs tab, once per load. Lua keeps it.
	if actor.breakdown then
		assert(set_ == "base", "a candidate with a breakdown")
		breakdowns = breakdowns + 1
		return original(env, actor, suppression)
	end
	if planted == 0 and set_ ~= "base" then
		planted = 1
		selfTestRoute(env, actor, suppression)
	elseif planted == -1 and set_ ~= "base" then
		planted = 1
		plant = function(state, own) state.frames[own].LifeRegenPercent = state.frames[own].LifeRegenPercent + 1e-9 end
	end
	candidate(env, actor, suppression)
	plant = nil
	return original(env, actor, suppression)
end
calcs.defence = compiled.defence

-- Outputs of the player that nothing after calcs.defence, or after the defence estimations, changes. The
-- stats of the ranking and what its combined value of defence reads.
local stats, final = { "LifeUnreserved", "LifeRegenRecovery", "EnergyShieldRegenRecovery" }, { defence = {}, estimations = {} }
for _, entry in ipairs(data.powerStatList) do stats[#stats + 1] = entry.stat end
local states
local function keep(name, env, actor)
	if states and actor == env.player then states[name] = shallow(actor.output) end
end
local estimations, perform = calcs.buildDefenceEstimations, calcs.perform
calcs.buildDefenceEstimations = function(env, actor)
	keep("defence", env, actor)
	estimations(env, actor)
	keep("estimations", env, actor)
end
calcs.perform = function(env, skipEHP)
	-- Skills inside offence and Full DPS have an environment of their own.
	if skipEHP or states then return perform(env, skipEHP) end
	states = {}
	perform(env, skipEHP)
	for name, output in pairs(states) do
		for _, stat in ipairs(stats) do
			local value = output[stat]
			final[name][stat] = final[name][stat] ~= false and value ~= nil and same(value, env.player.output[stat])
		end
	end
	states = nil
end

local index
for i, stat in ipairs(data.powerStatList) do if stat.stat == "TotalEHP" then index = i end end
local ok, calculate = pcall(init, xml, -assert(index))
if faults > 0 then
	assert(tostring(calculate):find("the faults ran", 1, true), calculate)
	return table.concat(out, "\n")
end
assert(ok, calculate)
local function run(name, id)
	set_, label = name, type(id) == "number" and id or "path"
	calculate(id)
end
-- As in shadow_overlay.lua
local add, remove, paths = {}, {}, {}
for id, node in pairs(build.spec.nodes) do
	if id > 0 and node.modKey ~= "" then
		if node.alloc then remove[#remove + 1] = id
		elseif node.path and node.pathDist < 9 then
			add[#add + 1] = id
			if node.pathDist > 1 and not node.ascendancyName then paths[#paths + 1] = id end
		end
	end
end
for _, list in ipairs({ add, remove, paths }) do table.sort(list) end
for i = 1, math.min(limit, #add) do run("add", add[i]) end
for i = 1, math.min(limit, #remove) do run("remove", -remove[i]) end
for i = 1, math.min(limit, #paths) do
	local ids, known = {}, {}
	for _, node in pairs(build.spec.nodes[paths[i]].path) do
		if not known[node] then
			known[node] = true
			ids[#ids + 1] = node.alloc and -node.id or node.id
		end
	end
	table.sort(ids)
	local packed = ffi.new("int[?]", #ids + 2)
	packed[0], packed[1] = 0, 1
	for j, key in ipairs(ids) do packed[j + 1] = key end
	run("path", ffi.string(packed, ffi.sizeof(packed)))
end

for key, per in pairs(results.sets) do log("set\t%s\t%d\t%d\t%d\t%d", key, per.calls, per.served, per.refused, per.differs) end
for why, count in pairs(results.refused) do log("refused\t%s\t%d", why, count) end
local m = results.made
log("made\t%d\t%d\t%d\t%d\t%d", m.served or 0, m.refused or 0, m.raised or 0, results.wrong, #asked)
for i in ipairs(CHANGED) do assert(faults < 0 or changed[i], results.first or "nothing to change: " .. i) end
log("breakdowns\t%d", breakdowns)
for name, own in pairs(final) do
	for stat, unchanged in pairs(own) do
		if unchanged then log("final\t%s\t%s", name, stat) end
	end
end
log("candidates\t%d\t%d\t%d", math.min(limit, #add), math.min(limit, #remove), math.min(limit, #paths))
log("tested\t%d", tested)
log("unreached\t%s", table.concat(unreached, ","))
if results.first then log("first\t%s", results.first) end
if repeats > 0 then
	for _, name in ipairs({ "entry", "slice", "lua" }) do
		local list = times[name]
		table.sort(list)
		log("time\t%s\t%d\t%.2f\t%.2f\t%.2f", name, #list, list[math.ceil(#list / 2)], list[1], list[#list])
	end
end
return table.concat(out, "\n")
