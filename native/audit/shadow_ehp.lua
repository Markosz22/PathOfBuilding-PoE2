-- Compares native/src/calc/ehp with calcs.buildDefenceEstimations on the complete state at every call:
-- all candidates of a synthetic fixture, player and minion. States made from the first call add what no
-- fixture has. On the resulting state, the taken damage of a few hits is compared as well
-- (calc/ehp/taken.rs). The reference is the text of CalcDefence.lua. It keeps its functions to itself,
-- so no adapter reaches it.
-- Arguments, separated by \30: fixture, library, candidates per set, random states, seed, repeats for
-- the timings, number of planted faults. With 0 faults, everything else runs. With more, only the named
-- made states run, against every fault. Last, "part/parts" shares the faults between programs, and 0 makes the
-- late writes. With -1, one candidate gets a wrong number and has to be counted.
local ffi = require("ffi")
local arguments = {}
for argument in (...):gmatch("[^\30]+") do arguments[#arguments + 1] = argument end
local file, library = arguments[1], arguments[2]
local limit, random, seed, repeats, faults, share = unpack(arguments, 3)
limit, random, seed, repeats, faults = tonumber(limit), tonumber(random), tonumber(seed), tonumber(repeats), tonumber(faults)
local part, parts = share:match("(%d+)/(%d+)")
part, parts = tonumber(part), tonumber(parts)

local f = assert(io.open(file, "rb"))
local xml = f:read("*a")
f:close()

local lines = {}
for line in io.lines("src/Modules/CalcDefence.lua") do lines[#lines + 1] = line:gsub("\r$", "") end
local text = table.concat(lines, "\n")

ffi.cdef[[
typedef struct EhpShadow EhpShadow;
typedef struct { const uint32_t *data; size_t len; double nanoseconds; } EhpReply;
typedef struct {
	uint32_t actor, mod_db, enemy_db, env_db, parent, party_members, is_minion, count;
	const double *companions;
} EhpAttach;
int pob_ehp_shadow_load(const char *, size_t, const EhpAttach *, EhpShadow **, EhpReply *);
int pob_ehp_shadow_run(EhpShadow *, const struct PobData *, uint32_t, uint32_t, EhpReply *);
void pob_ehp_shadow_done(EhpReply *);
void pob_ehp_shadow_free(EhpShadow *);
void pob_ehp_shadow_fault(uint32_t);
int pob_ehp_shadow_late(const char *, size_t, uint32_t);
]]

-- All calculations stay Lua.
package.loaded["Modules.NativeCalcs"] = function() return {} end
local init = assert(loadfile("native/src/worker.lua"))("profile")
dofile(debug.getinfo(1, "S").source:match("^@(.*[\\/])") .. "link_order.lua")
local calcs = require("Modules.CalcBase")
local lib = ffi.load(library)
local D = require("Modules.NativeData")(lib)
assert(not D.loadStatic())
local bytes
local store = require("Modules.NativeStore")(setmetatable({ pob_store_load = function(data, size)
	bytes = ffi.string(data, size)
	return 0
end }, { __index = lib }))

---------------------------------------------------------------------------
-- Reference

-- Lines that the interpreted reference of the made states ran
local covered = {}
-- Those that still have to be reached. Asking where every line comes from would take most of the time.
local wanted = {}
-- The order of pairs() changes per launch. With `reversed`, the reference goes the other way, so a result
-- that depends on the order differs from the first one.
local reversed = false
local function anyPairs(t)
	if not reversed then return pairs(t) end
	local keys = {}
	for key in pairs(t) do keys[#keys + 1] = key end
	local i = #keys + 1
	return function()
		i = i - 1
		if i > 0 then return keys[i], t[keys[i]] end
	end
end
local function loadReference(interpreted)
	local own = setmetatable({}, { __index = calcs })
	local chunk = setfenv(assert(loadstring(text, "@reference")), setmetatable({ require = function(name)
		return name == "Modules.CalcBase" and own or require(name)
	end, pairs = anyPairs }, { __index = _G }))
	-- Compiled code runs no line hook.
	if interpreted then jit.off(chunk, true) end
	chunk()
	assert(rawget(own, "buildDefenceEstimations") and rawget(own, "damageShifts") and rawget(own, "armourReduction"))
	return own
end
local compiled, interpreted = loadReference(false), loadReference(true)
local reference = compiled

local function shallow(t)
	local copy = {}
	for key, value in pairs(t) do copy[key] = value end
	return copy
end
local TYPES = { "Physical", "Lightning", "Cold", "Fire", "Chaos" }
-- As in calc/ehp/shadow.rs
local RAW = { 37.5, 1000, 250000 }
-- Whether the parts give another sum in another order. The order of pairs() changes per launch, so the
-- sum of the reference alone does not show it.
local function dependsOnOrder(parts)
	local first
	for start = 0, 4 do
		for step = -1, 1, 2 do
			local sum = 0
			for i = 0, 4 do sum = sum + (parts[TYPES[(start + step * i) % 5 + 1]] or 0) end
			first = first or sum
			if sum ~= first then return true end
		end
	end
	return false
end
local ALLY_LIFE = { frostShield = "FrostShieldLife", spectres = "TotalSpectreLife", totems = "TotalTotemLife", vaalRejuvenationTotems = "TotalVaalRejuvenationTotemLife",
	radianceSentinel = "TotalRadianceSentinelLife", companion = "TotalCompanionLife", soulLink = "AlliedEnergyShield" }
-- calcs.applyDmgTakenConversion, calcs.takenHitFromDamage and all pools of calcs.reducePoolsByDamage on
-- the resulting state. resourcesLostToTypeDamage is for breakdowns, which stay in Lua. Each entry has
-- the numbers and their count, or says that Lua raises.
local function runTaken(actor)
	local out = {}
	local function try(count, body)
		local function keep(ok, ...)
			out[#out + 1] = ok and { count = count, ... } or { raises = true }
		end
		keep(pcall(body))
	end
	for _, raw in ipairs(RAW) do
		for _, damageType in ipairs(TYPES) do
			try(1, function()
				local _, total = reference.applyDmgTakenConversion({ skillModList = actor.modDB }, actor.output, nil, damageType, raw)
				return total
			end)
			local damages
			try(6, function()
				local sum
				sum, damages = reference.takenHitFromDamage(raw, damageType, actor)
				return sum, damages.Physical, damages.Lightning, damages.Cold, damages.Fire, damages.Chaos
			end)
			out[#out].order = damages and dependsOnOrder(damages)
			-- Without damages, this raises as well.
			try(27, function()
				local pools = reference.reducePoolsByDamage(nil, damages, actor)
				-- Rust refuses a second ally with life.
				local ally = 0
				for name, field in pairs(ALLY_LIFE) do
					if (actor.output[field] or 0) > 0 then ally = pools.AlliesTakenBeforeYou[name].remaining end
				end
				local values = { pools.OverkillDamage, pools.hitPoolRemaining, pools.Life, pools.Mana, pools.EnergyShield, pools.Ward, pools.LifeLossLostOverTime,
					pools.LifeBelowHalfLossLostOverTime, pools.Aegis.shared, pools.Aegis.sharedElemental, pools.Guard.shared, ally }
				for i, of in ipairs({ pools.Aegis, pools.Guard, pools.damageTakenThatCanBeRecouped }) do
					for j, name in ipairs(TYPES) do values[7 + 5 * i + j] = of[name] end
				end
				return unpack(values, 1, 27)
			end)
		end
	end
	return out
end
local SHIFTS = { "damageShiftTable", "damageOverTimeShiftTable" }
-- Runs the reference on a copy of the actor's output. Returns the copy, the shift tables and the results
-- of runTaken, or nil and the error. The actor is as before.
local function runReference(env, actor, output)
	local before = shallow(actor)
	actor.output = output or shallow(before.output)
	for _, key in ipairs(SHIFTS) do actor[key] = nil end
	if reference == interpreted and next(wanted) then
		debug.sethook(function(_, number)
			if wanted[number] and debug.getinfo(2, "S").source == "@reference" then covered[number], wanted[number] = true, nil end
		end, "l")
	end
	local ok, err = pcall(reference.buildDefenceEstimations, env, actor)
	local taken = ok and not output and runTaken(actor)
	debug.sethook()
	local result = { taken = taken, output = actor.output, shifts = { actor[SHIFTS[1]], actor[SHIFTS[2]] } }
	for _, key in ipairs({ "output", SHIFTS[1], SHIFTS[2] }) do actor[key] = before[key] end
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

local reply = ffi.new("EhpReply")
local function decode(refs)
	local data, at = reply.data, 0
	local function word()
		at = at + 1
		return data[at - 1]
	end
	local function double()
		at = at + 2
		return ffi.cast("const double *", data + at - 2)[0]
	end
	local function str()
		local size = word()
		local value = ffi.string(data + at, size)
		at = at + math.ceil(size / 4)
		return value
	end
	local state = { frames = {}, shifts = { {}, {} }, taken = {} }
	for actor = 0, word() - 1 do
		local present, frame = word() == 1, {}
		for _ = 1, word() do
			local key, kind = str(), word()
			if kind == 1 then frame[key] = false
			elseif kind == 2 then frame[key] = true
			elseif kind == 3 then frame[key] = double()
			elseif kind == 4 then frame[key] = str()
			elseif kind == 5 then frame[key] = refs[word()]
			else error("unknown value in the state") end
		end
		state.frames[actor] = present and frame
	end
	for i = 1, 2 do
		for _, from in ipairs(TYPES) do
			state.shifts[i][from] = {}
			for _, to in ipairs(TYPES) do state.shifts[i][from][to] = double() end
		end
	end
	while at * 4 < tonumber(reply.len) do
		local status, values = word(), {}
		if status == 0 then
			values.count = word()
			for i = 1, values.count do
				local present, value = word() == 1, double()
				values[i] = present and value or nil
			end
		else values[status == 1 and "refused" or "raises"] = true end
		state.taken[#state.taken + 1] = values
	end
	assert(at * 4 == tonumber(reply.len), "the state has another length")
	return state
end
-- Results of taken.rs in the calls of the fixture and in the made states
local takenCalls, takenMade = { equal = 0, refused = 0 }, { equal = 0, refused = 0 }
local taken = takenCalls
local function stateDiff(state, actors, actor, lua)
	for id, frame in pairs(state.frames) do
		local own = actors[id] == actor and lua.output or actors[id].output
		if not frame ~= not own then return "output of actor " .. id end
		local diff = frame and mapDiff(frame, own, "output")
		if diff then return diff end
	end
	for i, key in ipairs(SHIFTS) do
		for _, from in ipairs(TYPES) do
			local diff = mapDiff(state.shifts[i][from], lua.shifts[i][from], key .. " " .. from)
			if diff then return diff end
		end
	end
	if #state.taken ~= #lua.taken then return "another number of taken hits" end
	for i, own in ipairs(lua.taken) do
		local rust = state.taken[i]
		if rust.refused then
			taken.refused = taken.refused + 1
		elseif own.order then
			return ("taken hit %d: the sum depends on order"):format(i)
		elseif rust.raises ~= own.raises then
			return ("taken hit %d: Rust %s, Lua %s"):format(i, rust.raises and "raises" or "does not raise", own.raises and "raises" or "does not")
		elseif not own.raises then
			if rust.count ~= own.count then return ("taken hit %d: Rust has %d numbers, Lua %d"):format(i, rust.count, own.count) end
			for j = 1, own.count do
				if not same(rust[j], own[j]) then return ("taken hit %d number %d: Rust %s, Lua %s"):format(i, j, show(rust[j]), show(own[j])) end
			end
			taken.equal = taken.equal + 1
		end
	end
end

-- Changes what Rust returned before it is compared, see selfTestRoute.
local plant
-- One wrong value of each kind has to be found in a state that was equal.
local WRONG = {
	function(s, own) s[own].totalTakenHit = s[own].totalTakenHit + 1 end,
	function(s, own) s[own].totalTakenHit = nil end,
	function(s, own) s[own].AnyTakenReflect = nil end,
	function(s, own) s[own].AnyTakenReflect = 0 end,
	function(s, own) s[own].Extra = false end,
	-- The sign of zero
	function(s, own) for key, value in pairs(s[own]) do if value == 0 then s[own][key] = -value return end end return false end,
	function(s, own) for id, frame in pairs(s) do if id ~= own and frame then frame.Extra = 1 return end end return false end,
	function(_, _, shifts) shifts[1].Fire.Cold = shifts[1].Fire.Cold + 1 end,
	function(_, _, shifts) shifts[2].Chaos.Chaos = shifts[2].Chaos.Chaos + 1 end,
	function(s, own) s[own].totalTakenHit = 0 / 0 end,
	function(s, own) s[own].totalTakenHit = tostring(s[own].totalTakenHit) end,
	function(s, own) s[own] = false end,
	function(_, _, _, taken) taken[1][1] = taken[1][1] + 1 end,
	function(_, _, _, taken) taken[1].count = 2 end,
	function(_, _, _, taken) taken[2] = { raises = true } end,
	function(_, _, _, taken) taken[#taken] = nil end,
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
local PARTS = { "entry", "E-a", "E-a and E-b", "E-a to E-c" }
local times = { lua = {} }
for _, name in ipairs(PARTS) do times[name] = {} end

-- Compares one call. Returns "served", "refused" with the reason, "raised", or "differs" with the
-- first difference.
-- A refusal does not hide that Lua raises: it only counts for a case that names it, or if the reason is
-- an order, like every other refusal.
-- judge runs Rust on the entry state `before` and compares it with the result of the reference. It also
-- returns the shadow and the build. compare does all of it.
local function judge(env, actor, before, lua, raised)
	local entry, arena = before.bytes, before.handle.arena
	local build, why = D.capture(env)
	if not build then return "refused", why end
	local function number(other) return other and arena.actors.map[other] or 0xFFFFFFFF end
	for _, name in ipairs({ "parent", "partyMembers" }) do
		if actor[name] and not arena.actors.map[actor[name]] then return "refused", name .. " is not in the snapshot" end
	end
	local list = actor.companionLifeList
	local companions = list and ffi.new("double[?]", 2 * #list + 1)
	for i, companion in ipairs(list or {}) do
		if companion.loyaltyRedirect ~= companion.loyaltyRedirect then return "refused", "a companion redirects NaN" end
		companions[2 * i - 2], companions[2 * i - 1] = companion.life, companion.loyaltyRedirect or 0 / 0
	end
	local attach = ffi.new("EhpAttach", arena.actors.map[actor], arena.stores.map[actor.modDB], arena.stores.map[actor.enemy.modDB],
		arena.stores.map[env.modDB], number(actor.parent), number(actor.partyMembers), actor == env.minion and 1 or 0, list and #list or 0, companions)
	local out = ffi.new("EhpShadow *[1]")
	local code = lib.pob_ehp_shadow_load(entry, #entry, attach, out, reply)
	local reason = ffi.string(reply.data, reply.len)
	lib.pob_ehp_shadow_done(reply)
	assert(code == 0, reason)
	local shadow = ffi.gc(out[0], lib.pob_ehp_shadow_free)
	code = lib.pob_ehp_shadow_run(shadow, build.pointer, 3, 1, reply)
	local state = code == 0 and decode(arena.refs.list) or ffi.string(reply.data, reply.len)
	lib.pob_ehp_shadow_done(reply)
	if code ~= 0 then
		-- Neither a refusal nor a difference
		assert(state ~= "panicked", "Rust panicked")
		if state:find("^Rust changed") then return "differs", state end
		if not state:find("^raises") then return "refused", state end
		return raised and "raised" or "differs", state
	end
	if raised then return "differs", "Lua raises " .. raised end
	if plant then plant(state, arena.actors.map[actor]) end
	if lua.order then return "differs", "served, but depends on order: " .. lua.order end
	local diff = stateDiff(state, arena.actors.list, actor, lua)
	if diff then return "differs", diff end
	return "served", nil, shadow, build
end
local function refer(env, actor)
	local before = pack(env, actor)
	if before.handle.broken then return nil, before.handle.broken end
	local lua, raised = runReference(env, actor)
	-- Rows with their order and tags, conditions, multipliers and all other outputs
	assert(samePack(before, pack(env, actor)), "Lua changed more than outputs")
	if lua then
		reversed = true
		local other = runReference(env, actor, shallow(actor.output))
		reversed = false
		lua.order = not other and "raises" or mapDiff(other.output, lua.output, "output")
	end
	return before, lua, raised
end
local function compare(env, actor, timed)
	local before, lua, raised = refer(env, actor)
	if not before then return "refused", lua end
	local result, why, shadow, build = judge(env, actor, before, lua, raised)
	if result ~= "served" then return result, why end
	if timed and repeats > 0 then
		for part, name in ipairs(PARTS) do
			lib.pob_ehp_shadow_run(shadow, build.pointer, part - 1, repeats, reply)
			times[name][#times[name] + 1] = reply.nanoseconds / 1000
			lib.pob_ehp_shadow_done(reply)
		end
		-- With the copy of the output, which adds little
		local start = os.clock()
		for _ = 1, 100 do runReference(env, actor, shallow(actor.output)) end
		times.lua[#times.lua + 1] = (os.clock() - start) * 1e4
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
local METHODS = { Sum = 1, More = "MORE", Flag = "FLAG", Override = "OVERRIDE", Max = "MAX" }
local asked, reads, writes, seen = {}, {}, {}, {}
-- events: gets every query and every write in their order
local function listen(env, actor, events)
	local function note(list, key, value)
		if not seen[key] then
			seen[key] = true
			list[#list + 1] = value
		end
	end
	local undo = {}
	for side, db in ipairs({ actor.modDB, actor.enemy.modDB }) do
		for method, kind in pairs(METHODS) do
			local original = db[method]
			undo[#undo + 1] = { db, method, rawget(db, method) }
			db[method] = function(self, ...)
				local from = kind == 1 and 3 or 2
				local query = {}
				for i = from, select("#", ...) do
					local name = select(i, ...)
					if name then
						local modType = kind == 1 and (...) or kind
						query[#query + 1] = { side = side, type = modType, name = name }
						note(asked, side .. modType .. name, query[#query])
					end
				end
				if events then events[#events + 1] = query end
				return original(self, ...)
			end
		end
	end
	local origin, written = shallow(actor.output), {}
	runReference(env, actor, setmetatable({}, {
		__index = function(_, key)
			if written[key] ~= nil then return written[key] end
			note(reads, "read " .. key, key)
			return origin[key]
		end,
		__newindex = function(_, key, value)
			if events then events[#events + 1] = { key = key, before = rawget(written, key), value = value } end
			written[key] = value
			note(writes, "write " .. key, key)
		end,
	}))
	for _, entry in ipairs(undo) do entry[1][entry[2]] = entry[3] end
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
local CATEGORIES = { "Average", "Untyped", "DamageOverTime", "Melee", "Projectile", "Spell", "SpellProjectile" }
local BASE = { -60, -7.3, 0.1, 5, 12.5, 30, 50, 100, 130 }

-- Each case checks its own outcome. actor, enemy: { type, name, value, flag or false, tag, keyword = keyword flag }. pick them by what a branch needs.
local both = { { "BASE", "EvasionAppliesToFireDamageTaken", 100 }, { "BASE", "EnergyShieldAppliesToFireDamageTaken", 100 } }
local CASES = {
	{ "armour that depends on order", "refused: armour from evasion and energy shield", actor = both, output = { Armour = 0.1, ArmourDefense = 0, Evasion = 0.2, EnergyShield = 0.4 },
		more = { { "BASE", "ArmourAppliesToFireDamageTaken", 100 } }, clear = { "ArmourAppliesToElementalDamageTaken", "ArmourAppliesToFireDamageTaken" } },
	{ "armour in any order", "served", actor = both, output = { Armour = 512, ArmourDefense = 0, Evasion = 1024, EnergyShield = 2048 } },
	-- Without reduction from armour, but not without the other reduction
	{ "negative armour", "served", input = { enemyPhysicalDamage = 1234 }, output = { Armour = -5000, ArmourDefense = 0, BasePhysicalDamageReduction = 60,
		BasePhysicalDamageReductionWhenHit = 60, PhysicalDamageReductionMax = 90 } },
	{ "negative evasion", "served", actor = both, output = { Armour = 512, ArmourDefense = 0, Evasion = -1024, EnergyShield = 2048 } },
	{ "armour not for elements", "served", output = { Armour = 512, ArmourDefense = 0 },
		actor = { { "FLAG", "ArmourDoesNotApplyToElementalDamageTaken", true }, { "BASE", "ArmourAppliesToElementalDamageTaken", 100 } } },
	{ "unknown damage type", "refused: env.configInput.enemyDamageType", input = { enemyDamageType = "Other", EHPUnluckyWorstOf = 1 }, output = { EffectiveOtherBlockChance = 10, OtherNotHitChance = 10 } },
	{ "missing output", "raised", output = { MeleeEvadeChance = "nil" } },
	{ "missing Armour", "raised", output = { Armour = "nil" } },
}
for _, category in ipairs(CATEGORIES) do
	for _, worstOf in ipairs({ 1, 2, 4 }) do
		CASES[#CASES + 1] = { category .. " worst of " .. worstOf, "served", input = { enemyDamageType = category, EHPUnluckyWorstOf = worstOf, enemyCritChance = 60, enemyCritDamage = 50 },
			output = { MeleeEvadeChance = 30, ProjectileEvadeChance = 22, SpellEvadeChance = 13, SpellProjectileEvadeChance = 17, CritExtraDamageReduction = 0 } }
	end
	-- Impale needs the enemy's chance and Physical damage that is taken.
	CASES[#CASES + 1] = { category .. " impale", "served", input = { enemyDamageType = category, enemyPhysicalDamage = 1234 },
		enemy = { { "BASE", "ImpaleChance", 40 }, { "BASE", "ImpaleChance", 11, "Attack" } }, output = { Armour = 5000 },
		actor = { { "INC", "ReflectedDamageTaken", 10 } } }
end
for skill, plain in pairs({ [130] = 20, [60] = 70, [100] = 0, [30] = 30 }) do
	CASES[#CASES + 1] = { "conversion " .. skill .. " " .. plain, "served", input = { enemyPhysicalDamage = 777 },
		enemy = { { "BASE", "PhysicalDamageSkillConvertToFire", skill }, { "BASE", "PhysicalDamageConvertToCold", plain },
			{ "BASE", "PhysicalDamageConvertToChaos", plain / 3 }, { "BASE", "PhysicalDamageGainAsPhysical", 7 }, { "INC", "ElementalDamage", 13 } } }
end

-- E-b. A hit of 4000 Fire against pools that one hit leaves alive, if a case says nothing else
local FIRE = { enemyDamageType = "Average", enemyPhysicalDamage = 0, enemyLightningDamage = 0, enemyColdDamage = 0, enemyFireDamage = 4000, enemyChaosDamage = 0 }
local BYPASS = { "PhysicalEnergyShieldBypass", "LightningEnergyShieldBypass", "ColdEnergyShieldBypass", "FireEnergyShieldBypass", "ChaosEnergyShieldBypass" }
local ALLIES = {
	{ "FrostGlobeHealth", "FrostGlobeDamageMitigation" }, { "TotalSpectreLife", "TakenFromSpectresBeforeYou" }, { "TotalTotemLife", "TakenFromTotemsBeforeYou" },
	{ "TotalVaalRejuvenationTotemLife", "takenFromVaalRejuvenationTotemsBeforeYou" }, { "TotalRadianceSentinelLife", "takenFromRadianceSentinelBeforeYou" },
	{ "TotalCompanionLife", "TakenFromCompanionBeforeYou" },
}
-- Modifiers of a fixture that would change what a case is about
local OWN = { "DamageTakenFromManaBeforeLife", "FireDamageTakenFromManaBeforeLife", "PhysicalDamageFromHitsTakenAsFire", unpack(BYPASS) }
for _, ally in ipairs(ALLIES) do
	OWN[#OWN + 1], OWN[#OWN + 2] = ally[1], ally[2]
end
local function hits(name, case)
	local input, output = shallow(FIRE), { Life = 5000, LifeUnreserved = 5000, ManaUnreserved = 3000, EnergyShieldRecoveryCap = 2500, Ward = 0 }
	for key, value in pairs(case.input or {}) do input[key] = value end
	for key, value in pairs(case.output or {}) do output[key] = value end
	local clear = shallow(OWN)
	for _, key in ipairs(case.clear or {}) do clear[#clear + 1] = key end
	case[1], case[2], case.input, case.output, case.clear = name, case[2] or "served", input, output, clear
	CASES[#CASES + 1] = case
end
local function flags(...)
	local list = {}
	for i, name in ipairs({ ... }) do list[i] = { "FLAG", name, true } end
	return list
end
-- Has to come last in a list
local function base(name, value, ...)
	if name then return { "BASE", name, value }, base(...) end
end
hits("plain", {})
hits("no damage", { input = { enemyFireDamage = 0 } })
hits("harmless damage", { input = { enemyFireDamage = 1e-3 }, clear = { "FireDamageTaken", "DamageTaken" } })
hits("one hit is enough", { input = { enemyFireDamage = 1e7 } })
hits("the maximum damage in many hits", { output = { Life = 1.1e8, LifeUnreserved = 1.1e8 }, input = { enemyFireDamage = 4e6 } })
hits("infinite damage", { input = { enemyFireDamage = 1e308 }, enemy = { { "INC", "Damage", 9900 } }, clear = { "ArmourAppliesToFireDamageTaken", "ArmourAppliesToElementalDamageTaken" } })
hits("more than the maximum damage", { input = { enemyFireDamage = 4e6 }, output = { Life = 1e9, LifeUnreserved = 1e9 } })
for _, source in ipairs({ "EnergyShield", "Mana" }) do
	hits("stun threshold from " .. source, { output = { EnergyShield = 3000, Mana = 700 },
		actor = { { "FLAG", "StunThresholdBasedOn" .. source .. "InsteadOfLife", true }, { "BASE", "StunThreshold" .. source .. "Percent", 70 } } })
end
-- InoculationReservation always has Chaos Inoculation
hits("stun threshold without Chaos Inoculation", { output = { ChaosInoculation = false } })
hits("stun threshold before Chaos Inoculation", { output = { ChaosInoculation = true, LifeBeforeChaosInoculation = 321 } })
for _, will in ipairs({ false, true }) do
	hits("stun threshold with " .. (will and "mana" or "energy shield"), { output = { EnergyShield = 3001, Mana = 707 },
		actor = { { "FLAG", "IndomitableWill", will }, { "BASE", "StunThresholdFromEnergyShield", 41 }, { "INC", "StunThreshold", 17 }, { "BASE", "StunThreshold", 55 } } })
end
hits("stun immune", { actor = flags("StunImmune") })
hits("stun with energy shield left", { output = { EnergyShield = 1e6 }, actor = { base("AvoidStun", 30) } })
hits("stun with energy shield that protects mana", { output = { EnergyShield = 1e6 }, actor = flags("EnergyShieldProtectsMana") })
hits("stun recovery", { actor = { { "INC", "StunDuration", 33 }, { "INC", "StunRecovery", 21 }, { "INC", "BlockRecovery", 44 }, base("AvoidInterruptStun", 140) } })
hits("minion", { minion = true, actor = { { "INC", "StunDuration", 33 } } })
hits("minion with its own stun duration", { minion = true, actor = { { "OVERRIDE", "StunDuration", 0.77 } } })
for _, category in ipairs({ "Average", "Melee", "Spell" }) do hits("stun by " .. category, { input = { enemyDamageType = category, enemyPhysicalDamage = 900 } }) end
hits("low life", { input = { conditionLowLife = true }, output = { LowLifePercentage = 35 } })
hits("low life without a percentage", { input = { conditionLowLife = true }, output = { LowLifePercentage = "nil" } })
hits("low life with little unreserved", { input = { conditionLowLife = true }, output = { LifeUnreserved = 100 } })
hits("damage reserves life", { actor = flags("DamageInsteadReservesLife"), output = { LifeCancellableReservation = 60 } })
hits("nothing unreserved", { output = { LifeUnreserved = 0 } })
for _, low in ipairs({ false, true }) do
	for name, list in pairs({ all = { base("LifeLossPrevented", 30) }, below = { base("LifeLossBelowHalfPrevented", 40) },
		both = { base("LifeLossPrevented", 20, "LifeLossBelowHalfPrevented", 50) }, everything = { base("LifeLossPrevented", 120) } }) do
		hits("life loss prevented " .. name .. (low and " on low life" or ""), { input = { conditionLowLife = low, enemyFireDamage = 1500 }, actor = list })
	end
end
hits("bypass", { actor = { base("ChaosEnergyShieldBypass", 35, "FireEnergyShieldBypass", 60) } })
hits("bypass out of range", { actor = { base("ChaosEnergyShieldBypass", 135, "FireEnergyShieldBypass", -60) } })
hits("bypass by an override", { actor = { { "OVERRIDE", "FireEnergyShieldBypass", 25 }, base("FireEnergyShieldBypass", 60) } })
hits("bypass of unblocked damage", { actor = flags("UnblockedDamageDoesBypassES") })
for _, bypass in ipairs({ 0, 30, 100 }) do
	for _, mana in ipairs({ 40, 100, 160 }) do
		for _, protects in ipairs({ false, true }) do
			for _, name in ipairs({ "DamageTakenFromManaBeforeLife", "FireDamageTakenFromManaBeforeLife" }) do
				local list = { base(name, mana) }
				for i, key in ipairs(BYPASS) do list[i + 1] = { "BASE", key, bypass } end
				if protects then list[#list + 1] = { "FLAG", "EnergyShieldProtectsMana", true } end
				hits(("%s %d with bypass %d %s"):format(name, mana, bypass, tostring(protects)), { actor = list, output = { EnergyShieldRecoveryCap = 900 } })
			end
		end
	end
end
hits("Mind over Matter with one bypass", { actor = { { "FLAG", "EnergyShieldProtectsMana", true }, base("DamageTakenFromManaBeforeLife", 30, "FireEnergyShieldBypass", 40) } })
for _, name in ipairs({ "DamageTakenFromManaBeforeLife", "FireDamageTakenFromManaBeforeLife" }) do
	-- More energy shield than mana and life can use, and life that lasts longer against hits
	for _, mana in ipairs({ 100, 3000 }) do
		local list = { { "FLAG", "EnergyShieldProtectsMana", true }, { "BASE", name, 30 }, { "BASE", "LifeLossPrevented", 30 } }
		for i, key in ipairs(BYPASS) do list[i + 3] = { "BASE", key, 80 } end
		hits(("%s with %d mana behind much energy shield"):format(name, mana), { actor = list, output = { ManaUnreserved = mana, EnergyShieldRecoveryCap = 9000 } })
	end
end
hits("Mind over Matter without mana", { actor = { base("DamageTakenFromManaBeforeLife", 30) }, output = { ManaUnreserved = "nil" } })
for _, rate in ipairs({ 40, 130 }) do
	hits("guard " .. rate, { actor = { base("GuardAbsorbRate", rate), { "MAX", "GuardAbsorbLimit", 1500 } } })
	hits("guard above the maximum " .. rate, { actor = { base("GuardAbsorbRate", rate), { "MAX", "GuardAbsorbLimit", 1e6 } } })
	hits("guard of energy shield " .. rate, { output = { EnergyShield = 400 },
		actor = { base("GuardAbsorbRate", rate), { "MAX", "GuardAbsorbLimit", 1e6 }, { "FLAG", "GuardMaximumBasedOnEnergyShield", true } } })
	hits("guard against fire " .. rate, { actor = { { "MAX", "GuardAbsorbLimit", 800 }, base("FireGuardAbsorbRate", rate, "FireGuardAbsorbLimit", 1300, "GuardAbsorbRate", 20) } })
end
hits("guard without energy shield", { "", "raised", output = { EnergyShield = "nil" }, actor = { base("GuardAbsorbRate", 40), { "FLAG", "GuardMaximumBasedOnEnergyShield", true } } })
hits("aegis", { actor = { { "MAX", "AegisValue", 700 }, { "MAX", "ElementalAegisValue", 600 }, { "MAX", "FireAegisValue", 500 }, { "MAX", "ChaosAegisValue", 400 } } })
hits("shared aegis", { actor = { { "MAX", "AegisValue", 700 } } })
hits("elemental aegis", { input = { enemyChaosDamage = 800 }, actor = { { "MAX", "ElementalAegisValue", 600 } } })
for i, ally in ipairs(ALLIES) do
	hits("ally " .. ally[1], { actor = { base(ally[1], 1700, ally[2], 25) } })
	hits("ally without life " .. ally[1], { actor = { base(ally[2], 25) } })
	local other = ALLIES[i % #ALLIES + 1]
	hits("two allies " .. ally[1], { "", "refused: damage taken by allies", actor = { base(ally[1], 1700, ally[2], 25, other[1], 1100, other[2], 15) } })
end
hits("two allies and no damage", { input = { enemyFireDamage = 0 }, clear = { "DamageTaken" }, actor = { base("TotalTotemLife", 1700, "TakenFromTotemsBeforeYou", 25, "TotalSpectreLife", 1100, "TakenFromSpectresBeforeYou", 15) } })
hits("spectre life from the configuration", { actor = { { "OVERRIDE", "TotalSpectreLife", 2222 }, base("TakenFromSpectresBeforeYou", 25, "TotalSpectreLife", 100) } })
hits("companion life from the configuration", { companions = { { life = 900, loyaltyRedirect = 10 } },
	actor = { { "OVERRIDE", "TotalCompanionLife", 2222 }, base("TakenFromCompanionBeforeYou", 25, "TotalCompanionLife", 100) } })
hits("companions with their own redirect", { companions = { { life = 900, loyaltyRedirect = 10 }, { life = 650 }, { life = 333, loyaltyRedirect = 10 } },
	actor = { base("TakenFromCompanionBeforeYou", 25, "TotalCompanionLife", 1883) } })
hits("a companion that redirects NaN", { "", "refused: a companion redirects NaN", companions = { { life = 900, loyaltyRedirect = 0 / 0 }, { life = 100 } }, actor = { base("TakenFromCompanionBeforeYou", 20, "TotalCompanionLife", 1000) } })
hits("a modifier with a tag that Rust cannot read", { "", "refused: tag field the packer cannot represent", actor = { { "BASE", "DamageTaken", 10, false, { type = "DistanceRamp", ramp = 5 } } } })
hits("a parent outside of env", { parent = { output = { EnergyShieldRecoveryCap = 5 } }, actor = { base("TakenFromParentESBeforeYou", 20) } })
hits("companions and deflected hits", { output = { DeflectChance = 45, DeflectEffect = 40 }, companions = {},
	actor = { base("TakenFromCompanionBeforeYouFromDeflected", 25, "TotalCompanionLife", 1883) } })
hits("energy shield of the party", { party = 1444, actor = { base("TakenFromPartyMemberESBeforeYou", 20) } })
hits("no energy shield of the party", { actor = { base("TakenFromPartyMemberESBeforeYou", 20) } })
hits("energy shield of the parent", { parent = 1333, actor = { base("TakenFromParentESBeforeYou", 20, "TakenFromPartyMemberESBeforeYou", 10) } })
hits("energy shield without a parent", { "", "raised", parent = false, actor = { base("TakenFromParentESBeforeYou", 20) } })
for _, count in ipairs({ 1, 2.5, 7 }) do
	hits("arctic armour " .. count, { input = { enemyFireDamage = 700 }, actor = { base("VaalArcticArmourMaxHits", count), { "MORE", "VaalArcticArmourMitigation", -60 } } })
end
hits("ward", { output = { Ward = 800 } })
hits("ward that is bypassed", { output = { Ward = 800 }, actor = { base("WardBypass", 1) } })
hits("no ward", { "", "raised", output = { Ward = "nil" }, input = { DisableEHPGainOnBlock = true } })
hits("no ward, which is bypassed", { output = { Ward = "nil" }, input = { DisableEHPGainOnBlock = true }, actor = { base("WardBypass", 100) } })
for _, bypass in ipairs({ 0, 50, 100 }) do
	hits("Eternal Life with bypass " .. bypass, { actor = { base("FireEnergyShieldBypass", bypass), { "FLAG", "EternalLife", true } } })
	hits("chaos with bypass " .. bypass, { input = { enemyFireDamage = 900, enemyChaosDamage = 1500 }, actor = { base("ChaosEnergyShieldBypass", bypass) } })
end
hits("chaos that energy shield takes once", { input = { enemyChaosDamage = 1500 }, actor = flags("ChaosNotDoubleESDamage") })
hits("blocked damage does not bypass", { actor = { base("FireEnergyShieldBypass", 50), { "FLAG", "BlockedDamageDoesntBypassES", true } } })
local GAINS = { LifeOnBlock = 60, ManaOnBlock = 40, EnergyShieldOnBlock = 30, WardOnBlock = 20, EnergyShieldOnSpellBlock = 50, EnergyShieldOnSuppress = 45, LifeOnSuppress = 35,
	EffectiveBlockChance = 30, EffectiveProjectileBlockChance = 35, EffectiveSpellBlockChance = 40, EffectiveSpellProjectileBlockChance = 45, EffectiveAverageBlockChance = 37, BlockEffect = 80,
	SpellSuppressionEffect = 45, DeflectChance = 30, DeflectEffect = 40, AvoidProjectilesChance = 20, Ward = 300, WardUnreserved = 300 }
for _, category in ipairs(CATEGORIES) do
	for _, suppress in ipairs({ 0, 60, 100 }) do
		for _, disabled in ipairs({ false, true }) do
			local output = shallow(GAINS)
			output.EffectiveSpellSuppressionChance, output.anyRecoup = suppress, suppress
			hits(("%s with suppression %d %s"):format(category, suppress, tostring(disabled)), { input = { enemyDamageType = category, enemyFireDamage = 900, DisableEHPGainOnBlock = disabled },
				output = output, actor = { base("DamageTakenFromManaBeforeLife", 20) } })
		end
	end
	for _, worstOf in ipairs({ 1, 2, 4 }) do
		hits(category .. " with avoidance, worst of " .. worstOf, { input = { enemyDamageType = category, EHPUnluckyWorstOf = worstOf },
			output = { specificTypeAvoidance = true, AvoidFireDamageChance = 40, AvoidColdDamageChance = 90, AvoidProjectilesChance = 20, DeflectChance = 100, DeflectEffect = 40 } })
	end
end
hits("each gain alone, mana", { output = { ManaOnBlock = 50, LifeOnBlock = 0, EnergyShieldOnBlock = 0, WardOnBlock = 0, EffectiveAverageBlockChance = 40, BlockEffect = 100 }, actor = { base("DamageTakenFromManaBeforeLife", 20) } })
hits("each gain alone, ward", { output = { ManaOnBlock = 0, LifeOnBlock = 0, EnergyShieldOnBlock = 0, WardOnBlock = 50, Ward = 400, EffectiveAverageBlockChance = 40, BlockEffect = 100 } })
hits("no attack block chance", { "", "raised", output = { EffectiveBlockChance = "nil" } })
hits("critical damage of hits", { input = { enemyCritChance = 40, enemyCritDamage = 50 }, output = { CritExtraDamageReduction = 0 },
	enemy = { { "INC", "CritMultiplier", 35, "Hit" } } })
hits("deflection that hurts", { clear = { "LifeLossPrevented", "LifeLossBelowHalfPrevented" }, output = { DeflectChance = 50, DeflectEffect = -40, anyRecoup = 0, EffectiveAverageBlockChance = 0,
	EnergyShieldOnSuppress = 0, LifeOnSuppress = 0 } })
hits("deflection that heals", { output = { DeflectChance = 100, DeflectEffect = 150 } })
-- Fractions of a damage type taken as others: their sum depends on the order of pairs(), which changes
-- with the entries of the table.
for i, without in ipairs({ "Physical", "Lightning", "Cold", "Fire", "Chaos", "None" }) do
	local list = { { "MORE", "VaalArcticArmourMitigation", -11.3 * i } }
	for j, source in ipairs(TYPES) do
		for k, taken in ipairs(TYPES) do
			if taken ~= without and taken ~= source then list[#list + 1] = { "BASE", source .. "DamageFromHitsTakenAs" .. taken, 7 + 2 * j + 3 * k } end
		end
	end
	hits("damage taken as with arctic armour without " .. without, { input = { enemyFireDamage = 1700 }, actor = list })
end
hits("damage taken as with armour", { input = { enemyFireDamage = 1700 }, output = { Armour = 900, Evasion = 800, EnergyShield = 700 },
	actor = { { "INC", "ElementalDamageTakenWhenHit", 15 }, base("FireDamageTakenAsCold", 21, "ArmourAppliesToColdDamageTaken", 60, "EvasionAppliesToFireDamageTaken", 50,
		"EnergyShieldAppliesToPhysicalDamageTaken", 40) } })
hits("recoup and life loss", { input = { enemyColdDamage = 300 }, output = { anyRecoup = 5 }, actor = { base("LifeLossPrevented", 20, "LifeLossBelowHalfPrevented", 50) } })
hits("everything", { input = { enemyPhysicalDamage = 700, enemyLightningDamage = 600, enemyColdDamage = 500, enemyFireDamage = 400, enemyChaosDamage = 300 },
	output = { anyRecoup = 5, Ward = 200 }, actor = {
		{ "MAX", "GuardAbsorbLimit", 700 }, { "MAX", "AegisValue", 200 }, { "MAX", "ElementalAegisValue", 250 }, { "MAX", "FireAegisValue", 100 },
		base("LifeLossPrevented", 20, "LifeLossBelowHalfPrevented", 50, "DamageTakenFromManaBeforeLife", 20, "GuardAbsorbRate", 30,
			"ColdGuardAbsorbRate", 20, "ColdGuardAbsorbLimit", 300, "FrostGlobeHealth", 900, "FrostGlobeDamageMitigation", 15, "FireEnergyShieldBypass", 30) } })

-- E-c. What recovers after hits
local RECOUP = { anyRecoup = 5, LifeRecoup = 12, ManaRecoup = 7, EnergyShieldRecoup = 3, ColdLifeRecoup = 11, FireManaRecoup = 4, ChaosEnergyShieldRecoup = 9,
	PhysicalDamageMitigatedLifePseudoRecoup = 20, PhysicalDamageMitigatedManaPseudoRecoup = 6, PhysicalDamageMitigatedManaPseudoRecoupDuration = 3,
	PhysicalDamageMitigatedLifePseudoRecoupDuration = "nil", PhysicalDamageMitigatedEnergyShieldPseudoRecoup = "nil",
	LifeRecoveryRateMod = 1.3, ManaRecoveryRateMod = 0.7, EnergyShieldRecoveryRateMod = 1.1,
	-- Pseudo recoup is a share of the Physical damage that was mitigated.
	BasePhysicalDamageReduction = 30, BasePhysicalDamageReductionWhenHit = 30, PhysicalDamageReductionMax = 90 }
local FIVE = { enemyPhysicalDamage = 700, enemyLightningDamage = 300, enemyColdDamage = 450, enemyFireDamage = 900, enemyChaosDamage = 210 }
local function with(t, changes)
	t = shallow(t)
	for key, value in pairs(changes) do t[key] = value end
	return t
end
for name, change in pairs({ all = {}, ["with elemental recoup"] = { ElementalLifeRecoup = 15, ElementalManaRecoup = 5 }, ["without a type"] = { ColdLifeRecoup = 0, FireManaRecoup = "nil" } }) do
	hits("recoup " .. name, { input = FIVE, output = with(RECOUP, change) })
end
hits("recoup in four seconds", { input = FIVE, output = RECOUP, actor = flags("4SecondRecoup") })
hits("recoup of life in four seconds", { input = FIVE, output = RECOUP, actor = flags("4SecondLifeRecoup") })
hits("recoup of mana in four seconds", { input = FIVE, output = RECOUP, actor = flags("4SecondManaRecoup") })
hits("recoup of hits over time", { input = with(FIVE, { enemyDamageType = "DamageOverTime" }), output = RECOUP })
local NO_GAIN = {}
for _, resource in ipairs({ "Life", "Mana", "EnergyShield" }) do
	for _, name in ipairs({ "UnaffectedBy%sRegen", "No%sRegen", "CannotGain%s" }) do NO_GAIN[#NO_GAIN + 1] = name:format(resource) end
end
for _, without in ipairs({ "none", "UnaffectedByManaRegen", "NoManaRegen", "CannotGainMana", "UnaffectedByLifeRegen", "UnaffectedByEnergyShieldRegen", "NoEnergyShieldRegen", "CannotGainEnergyShield" }) do
	hits("recoup of life for others, " .. without, { input = FIVE, output = RECOUP, clear = NO_GAIN,
		actor = flags("LifeRegenerationRecoversMana", "LifeRegenerationRecoversEnergyShield", "ManaRegenerationRecoversEnergyShield", without) })
end
hits("life loss over time", { input = FIVE, actor = { base("LifeLossPrevented", 25, "LifeLossBelowHalfPrevented", 40, "LifeLossLost", 60, "LifeLossBelowHalfLost", 70) } })
hits("life loss over time and recoup", { input = FIVE, output = RECOUP,
	actor = { base("LifeLossPrevented", 25, "LifeLossBelowHalfPrevented", 40, "LifeLossLost", 60, "LifeLossBelowHalfLost", 70) } })
for _, category in ipairs({ "Average", "Spell", "DamageOverTime" }) do
	hits("player against player " .. category, { input = with(FIVE, { enemyDamageType = category, PvpScaling = true }), output = { enemySkillTime = 0.7 } })
end
hits("player against player, multiplied", { input = with(FIVE, { PvpScaling = true, enemyMultiplierPvpDamage = 37 }), output = { enemySkillTime = 0.7 } })
hits("player against player without damage", { input = { enemyFireDamage = 0, PvpScaling = true } })

-- Pools before a hit
for _, percent in ipairs({ 40, 100, 130 }) do
	hits("companions take " .. percent, { actor = { base("TotalCompanionLife", 1700, "TakenFromCompanionBeforeYou", percent) } })
end
hits("guard of one type only", { actor = { base("FireGuardAbsorbRate", 45, "FireGuardAbsorbLimit", 1300) } })
hits("guard of everything", { actor = { base("GuardAbsorbRate", 100), { "MAX", "GuardAbsorbLimit", 900 } } })
hits("two aegis", { actor = { { "MAX", "AegisValue", 500 }, { "MAX", "ElementalAegisValue", 300 }, { "MAX", "FireAegisValue", 350 } } })
hits("pools below zero", { output = { Ward = -40000, Armour = 500 }, actor = { base("FireDamageTakenAsCold", 40) } })
hits("two allies and hits over time", { "", "refused: damage taken by allies", input = { enemyDamageType = "DamageOverTime" }, output = { Armour = 500 },
	actor = { base("TotalTotemLife", 1700, "TakenFromTotemsBeforeYou", 25, "TotalSpectreLife", 1100, "TakenFromSpectresBeforeYou", 15, "FireDamageTakenAsCold", 40) } })

-- Maximum hits. Hits that are partly taken as another type take several passes.
for _, armour in ipairs({ 0, 900, 40000 }) do
	for _, taken in ipairs({ 0, 20, 60, 100 }) do
		for name, more in pairs({ plain = {}, bypass = { base("DamageTakenFromManaBeforeLife", 40, "FireEnergyShieldBypass", 25, "ColdEnergyShieldBypass", 60) },
			["taken flat"] = { base("FireDamageTaken", 120, "ColdDamageTaken", -90) }, ["taken much"] = { base("ColdDamageTaken", 1e5) },
			ignored = flags("SelfIgnoreBaseColdDamageReduction", "SelfIgnoreFireDamageReduction"),
			mitigated = { base("VaalArcticArmourMaxHits", 5), { "MORE", "VaalArcticArmourMitigation", -31 } } }) do
			local list = shallow(more)
			list[#list + 1] = { "BASE", "FireDamageTakenAsCold", taken }
			hits(("maximum hit with %d armour, %d taken as, %s"):format(armour, taken, name), { actor = list,
				input = { enemyFireOverwhelm = 12, enemyColdOverwhelm = 8 },
				output = { Armour = armour, Evasion = 0, ArmourDefense = 0, FireResist = 60, ColdResist = 35, BaseColdDamageReduction = 15, BaseColdDamageReductionWhenHit = 15,
					BaseFireDamageReduction = 10, BaseFireDamageReductionWhenHit = 10 },
				more = { { "BASE", "ArmourAppliesToElementalDamageTaken", 100 } } })
		end
	end
end

-- Damage over time
local REGEN = { LifeRegenRecovery = 310, ManaRegenRecovery = 95, EnergyShieldRegenRecovery = 40, WardRegenRecovery = 13 }
local NO_AILMENT = { SelfIgniteEffect = 0, SelfPoisonEffect = 0 }
for _, shield in ipairs({ 0, 40 }) do
	for _, protects in ipairs({ false, true }) do
		for name, input in pairs({ hit = {}, dot = with(FIVE, { enemyDamageType = "DamageOverTime" }) }) do
			local list = { base("FireDegen", 120, "ChaosDegen", 33.3, "DamageTakenFromManaBeforeLife", 30, "FireDamageTakenFromManaBeforeLife", 10, "FireEnergyShieldBypass", 25, "ChaosEnergyShieldBypass", 60) }
			if protects then list[#list + 1] = { "FLAG", "EnergyShieldProtectsMana", true } end
			hits(("degens %s with regeneration %d %s"):format(name, shield, tostring(protects)),
				{ input = input, actor = list, output = with(with(REGEN, NO_AILMENT), { EnergyShieldRegenRecovery = shield }) })
		end
	end
end
hits("degens taken as another type", { actor = { base("FireDegen", 100, "FireDamageTakenAsCold", 100) }, output = with(REGEN, NO_AILMENT) })
hits("degens taken as others", { "", "refused: the sum of damage over time", output = with(REGEN, NO_AILMENT),
	actor = { base("FireDegen", 33.3, "FireDamageTakenAsCold", 17, "FireDamageTakenAsLightning", 23, "FireDamageTakenAsChaos", 29) } })
hits("an error of Lua after a refusal", { "", "refused: damage taken by allies", output = with(REGEN, with(NO_AILMENT, { EnergyShieldRegenRecovery = "nil" })),
	actor = { base("TotalTotemLife", 1700, "TakenFromTotemsBeforeYou", 25, "TotalSpectreLife", 1100, "TakenFromSpectresBeforeYou", 15, "FireDegen", 120) } })
hits("degens without energy shield regeneration", { "", "raised", actor = { base("FireDegen", 120) }, output = with(REGEN, with(NO_AILMENT, { EnergyShieldRegenRecovery = "nil" })) })
hits("placeholders as damage over time", { input = { enemyDamageType = "DamageOverTime", enemyFireDamage = "" }, placeholder = { enemyFireDamage = "250" }, output = REGEN })
hits("no damage over time", { input = { enemyDamageType = "DamageOverTime", enemyFireDamage = 0 }, output = REGEN })
local AILMENT = with(REGEN, { SelfIgniteEffect = 90, SelfPoisonEffect = 80, SelfIgniteDuration = 70, SelfPoisonDuration = 60, IgniteAvoidChance = 20, PoisonAvoidChance = 35, CritExtraDamageReduction = 30 })
local IGNITE, POISON = { "BASE", "IgniteChance", 20 }, { "BASE", "PoisonChance", 30 }
for name, case in pairs({ ignite = { enemy = { IGNITE } }, poison = { enemy = { POISON } }, both = { enemy = { IGNITE, POISON } }, none = {},
	["ignite from all damage"] = { enemy = { IGNITE, { "FLAG", "AllDamageIgnites", true } } },
	["ignite by any ailment chance"] = { enemy = { { "BASE", "ElementalAilmentChance", 7 }, { "BASE", "AilmentChance", 6 } } },
	["crits that need not ignite"] = { actor = flags("CritsOnYouDontAlwaysApplyElementalAilments"), enemy = { IGNITE } },
	["ignite avoided"] = { enemy = { IGNITE }, output = { IgniteAvoidChance = 100 } }, ["poison avoided"] = { enemy = { POISON }, output = { PoisonAvoidChance = 100 } },
	["ignite without duration"] = { enemy = { IGNITE }, output = { SelfIgniteDuration = 0 } }, ["poison without duration"] = { enemy = { POISON }, output = { SelfPoisonDuration = 0 } },
	["ignite without effect"] = { enemy = { IGNITE }, output = { SelfIgniteEffect = 0 } }, ["poison without effect"] = { enemy = { POISON }, output = { SelfPoisonEffect = 0 } },
	["and a degen"] = { enemy = { IGNITE }, actor = { base("ChaosDegen", 50) } }, ["and recoup"] = { enemy = { IGNITE }, output = RECOUP },
	["and life loss"] = { enemy = { POISON }, actor = { base("LifeLossPrevented", 25, "LifeLossLost", 60) } },
	["taken as others"] = { result = "refused: the sum of damage over time", enemy = { IGNITE, POISON }, actor = { base("FireDamageTakenAsCold", 17, "ChaosDamageTakenAsCold", 23) } } }) do
	for _, crit in ipairs({ 0, 10, 10.05, 11, 60 }) do
		hits(("enemy ailments, %s, %s crit chance"):format(name, crit), { "", case.result, input = with(FIVE, { enemyCritChance = crit }), actor = case.actor,
			enemy = case.enemy, output = with(AILMENT, case.output or {}) })
	end
end

-- One case for each expression that no case above needs
for name, case in pairs({ never = { enemy = flags("NeverCrit") }, always = { enemy = flags("AlwaysCrit") }, unlucky = { actor = flags("EnemyUnluckyCrit") },
	["of the configuration"] = { actor = { { "OVERRIDE", "enemyCritChance", 35 } } }, ["more than always"] = { chance = 200 }, ["for less damage"] = { enemy = { base("CritMultiplier", -1000) } } }) do
	hits("critical hits, " .. name, { input = with(FIVE, { enemyCritChance = case.chance or 60, enemyCritDamage = 50 }), output = { CritExtraDamageReduction = 0 }, actor = case.actor, enemy = case.enemy })
end
hits("enemy damage with a keyword", { input = FIVE, enemy = { { "BASE", "FireMin", 100, keyword = "Fire" }, { "BASE", "FireMax", 300, keyword = "Fire" } } })
-- Fractions whose sum depends on the order
hits("converted enemy damage", { input = { enemyPhysicalDamage = 700, enemyFireDamage = 0 }, enemy = { { "INC", "PhysicalDamage", 40 },
	base("PhysicalDamageGainAsCold", 13.9, "PhysicalDamageSkillConvertToCold", 22.3, "PhysicalDamageConvertToCold", 20.7,
		"PhysicalDamageGainAsLightning", 31.7, "PhysicalDamageSkillConvertToLightning", 5.1, "PhysicalDamageConvertToLightning", 20.6) } })
for _, percent in ipairs({ 20, 130 }) do
	for _, name in ipairs({ "ElementalDamageTakenAsChaos", "ElementalDamageFromHitsTakenAsChaos", "FireDamageTakenAsCold", "FireDamageFromHitsTakenAsCold" }) do
		hits(name .. " " .. percent, { input = FIVE, actor = { base(name, percent) } })
	end
end
hits("less damage from attacks", { input = FIVE, actor = { { "MORE", "AttackDamageTaken", -25 }, { "MORE", "ElementalDamageTakenWhenHit", -20 } } })
hits("less than no damage over time", { input = FIVE, actor = { { "INC", "FireDamageTakenOverTime", -300 } } })
for _, name in ipairs({ "SelfIgnoreFireResistance", "EnemyCannotPenFireResistance", "SelfIgnoreFireDamageReduction" }) do
	hits(name, { input = with(FIVE, { enemyFirePen = 30, enemyFireOverwhelm = 20 }), actor = flags(name),
		output = { FireResist = 60, FireResistWhenHit = 60, FireResistOverTime = 45, BaseFireDamageReduction = 40, BaseFireDamageReductionWhenHit = 40, FireDamageReductionMax = 90 } })
end
hits("flat damage from projectile attacks", { input = FIVE, actor = { base("FireDamageTakenFromProjectileAttacks", 50) } })
hits("impale that is avoided", { input = FIVE, enemy = { base("ImpaleChance", 40) }, output = { ImpaleAvoidChance = 0.6 } })
hits("more than all damage from mana", { input = FIVE, actor = { base("DamageTakenFromManaBeforeLife", 70, "FireDamageTakenFromManaBeforeLife", 60) } })
hits("less than no mana", { input = FIVE, output = { ManaUnreserved = -300 }, actor = { base("DamageTakenFromManaBeforeLife", 30) } })
hits("mana on block between hits", { input = { enemyFireDamage = 900 }, output = { ManaUnreserved = 300, ManaOnBlock = 500, EffectiveAverageBlockChance = 40, BlockEffect = 50 },
	actor = { base("DamageTakenFromManaBeforeLife", 60) } })
hits("low life above the half", { input = with(FIVE, { conditionLowLife = true }), output = { LowLifePercentage = 75 }, actor = { base("LifeLossBelowHalfPrevented", 40) } })
hits("arctic armour that takes everything", { actor = { base("VaalArcticArmourMaxHits", 3), { "MORE", "VaalArcticArmourMitigation", -250 } } })
hits("much armour and more damage taken", { input = FIVE, output = { Armour = 1e9, ArmourDefense = 0, BasePhysicalDamageReduction = -50, BasePhysicalDamageReductionWhenHit = -50, PhysicalDamageReductionMax = 90 },
	actor = { base("ArmourAppliesToPhysicalDamageTaken", 100) } })
for _, reduction in ipairs({ 0, 100 }) do
	hits("different maximum reductions with reduction " .. reduction, { output = { Armour = 40000, ArmourDefense = 0, FireDamageReductionMax = 90, ColdDamageReductionMax = 50, BaseColdDamageReductionWhenHit = reduction },
		actor = { base("FireDamageTakenAsCold", 60, "ArmourAppliesToElementalDamageTaken", 100) } })
end
hits("an infinite pool", { "", "refused: the ratio of a maximum hit", actor = { { "MAX", "FireAegisValue", 1 / 0 }, base("FireDamageTakenAsCold", 40) } })
hits("recoup of life for itself", { input = FIVE, output = RECOUP, clear = NO_GAIN, actor = flags("LifeRegenerationRecoversLife") })
hits("life loss below half without the other", { input = with(FIVE, { enemyDamageType = "DamageOverTime" }), output = with(REGEN, { LifeLossLostOverTime = "nil", LifeBelowHalfLossLostOverTime = 5 }), actor = { base("LifeLossPrevented", 25) } })
hits("degens and hits taken as another type", { actor = { base("FireDegen", 100, "FireDamageFromHitsTakenAsCold", 40) }, output = with(REGEN, NO_AILMENT) })
hits("an old sum of damage over time", { input = FIVE, enemy = { IGNITE }, output = with(AILMENT, { SelfIgniteEffect = 0, TotalDegen = 5 }) })
hits("ignite that is more than avoided", { input = FIVE, enemy = { { "BASE", "IgniteChance", 60 }, { "BASE", "PoisonChance", 5 } }, output = with(AILMENT, { IgniteAvoidChance = 200, PoisonAvoidChance = 0 }) })
hits("critical hits alone that need not ignite", { input = with(FIVE, { enemyCritChance = 60 }), actor = flags("CritsOnYouDontAlwaysApplyElementalAilments"), output = AILMENT })
hits("critical hits and less than no chance to ignite", { input = with(FIVE, { enemyCritChance = 60 }), enemy = { { "BASE", "IgniteChance", -100 } }, output = AILMENT })
hits("a degen and ignite without damage", { input = { enemyPhysicalDamage = 500, enemyFireDamage = 0 }, enemy = { IGNITE }, actor = { base("ChaosDegen", 50) }, output = AILMENT })

-- Modifiers that depend on an output that Lua writes several times before the end
local function per(stat, div) return false, { type = "PerStat", stat = stat, div = div } end
local function from(stat, threshold) return false, { type = "StatThreshold", stat = stat, threshold = threshold } end
hits("ward behind the first pool", { output = { Ward = 300 }, clear = { "WardBypass" }, actor = { { "BASE", "WardBypass", 5, from("PhysicalTotalHitPool", 1) } } })
hits("pools that depend on the first maximum hit", { input = FIVE, clear = { "LifeLossPrevented", "LifeLossBelowHalfPrevented" },
	actor = { base("FireDamageTakenAsCold", 40, "ColdDamageTakenAsFire", 30, "LifeLossPrevented", 10), { "BASE", "LifeLossBelowHalfPrevented", 0.5, per("PhysicalMaximumHitTaken", 100) } } })
hits("damage over time per damage over time", { output = with(REGEN, NO_AILMENT), clear = { "LightningDegen", "ChaosDegen" },
	actor = { base("LightningDegen", 100), { "BASE", "ChaosDegen", 1, per("TotalBuildDegen", 3) } } })
for _, stat in ipairs({ "NetLifeRegen", "NetManaRegen", "NetEnergyShieldRegen", "NetWardRegen", "ComprehensiveNetLifeRegen", "ComprehensiveNetManaRegen", "ComprehensiveNetEnergyShieldRegen", "ComprehensiveNetWardRegen" }) do
	hits("mana behind energy shield from " .. stat, { input = with(FIVE, { enemyCritChance = 60 }), enemy = { IGNITE }, output = AILMENT,
		actor = { base("FireDegen", 120, "FireDamageTakenFromManaBeforeLife", 30, "FireEnergyShieldBypass", 25), { "FLAG", "EnergyShieldProtectsMana", true, from(stat, 1) } } })
end
for _, resource in ipairs({ "Life", "Mana" }) do
	hits("pseudo recoup that ends itself, " .. resource, { input = FIVE, clear = NO_GAIN, output = RECOUP, actor = { { "FLAG", "UnaffectedBy" .. resource .. "Regen", true, from("Total" .. resource .. "PseudoRecoup", 0.01) } } })
	hits("pseudo recoup that passes itself on, " .. resource, { input = FIVE, clear = NO_GAIN, output = RECOUP, actor = { { "FLAG", resource .. "RegenerationRecoversEnergyShield", true, from("Total" .. resource .. "PseudoRecoup", 0.01) } } })
end

local function makeCase(case, env, actor)
	if case.minion then set(env, "minion", actor) end
	if case.companions then set(actor, "companionLifeList", case.companions) end
	if case.party then set(actor.partyMembers.output, "EnergyShieldRecoveryCap", case.party) end
	if case.parent ~= nil then
		local parent = case.parent
		set(actor, "parent", parent and (type(parent) == "table" and parent or env.enemy) or nil)
		if type(parent) == "number" then set(env.enemy.output, "EnergyShieldRecoveryCap", case.parent) end
	end
	for _, name in ipairs(case.clear or {}) do set(actor.modDB.mods, name, nil) end
	for side, list in pairs({ actor = case.actor, more = case.more, enemy = case.enemy }) do
		for _, mod in ipairs(list) do
			addMod(side == "enemy" and actor.enemy.modDB or actor.modDB, { name = mod[2], type = mod[1], value = mod[3],
				flags = mod[4] and ModFlag[mod[4]] or 0, keywordFlags = mod.keyword and KeywordFlag[mod.keyword] or 0, source = "Test", mod[5] })
		end
	end
	for key, value in pairs(case.output or {}) do
		if value == "nil" then value = nil end
		set(actor.output, key, value)
	end
	for key, value in pairs(case.input or {}) do set(env.configInput, key, value) end
	for key, value in pairs(case.placeholder or {}) do set(env.configPlaceholder, key, value) end
end
-- Writes that come too late. A modifier can depend on any output, so moving a write behind a query is a
-- mistake, even if no line in between reads the output. For each write of a state, the fault crate shows
-- the next queries the value from before, and a modifier that depends on it makes the difference.
local LATE = {}
do
	local shared = { base("LifeLossPrevented", 20, "LifeLossBelowHalfPrevented", 50, "LifeLossLost", 60, "LifeLossBelowHalfLost", 70, "DamageTakenFromManaBeforeLife", 20,
		"PhysicalEnergyShieldBypass", 10, "LightningEnergyShieldBypass", 15, "ColdEnergyShieldBypass", 20, "FireEnergyShieldBypass", 30, "ChaosEnergyShieldBypass", 25, "ColdDamageTaken", 50, "TotalTotemLife", 500, "TakenFromTotemsBeforeYou", 15) }
	local function plus(...)
		local list = shallow(shared)
		for _, mod in ipairs({ ... }) do list[#list + 1] = mod end
		return list
	end
	-- Values with which every flag changes something
	local input, output = with(FIVE, { enemyCritChance = 20, enemyCritDamage = 50 }), { CritExtraDamageReduction = 0, LifeCancellableReservation = 60, PhysicalDamageMitigatedEnergyShieldPseudoRecoup = 4 }
	for i, name in ipairs(TYPES) do
		input["enemy" .. name .. "Pen"], input["enemy" .. name .. "Overwhelm"] = 5 + i, 3 + i
		output[name .. "Resist"], output[name .. "ResistWhenHit"], output[name .. "ResistOverTime"] = 30 + i, 31 + i, 32 + i
		output["Base" .. name .. "DamageReduction"], output["Base" .. name .. "DamageReductionWhenHit"], output[name .. "DamageReductionMax"] = 12 + i, 14 + i, 90
	end
	local first = #CASES
	hits("hits", { input = with(input, { PvpScaling = true, conditionLowLife = true }), enemy = { base("ImpaleChance", 40) },
		output = with(with(with(RECOUP, REGEN), output), with(NO_AILMENT, { Ward = 200, Armour = 900, enemySkillTime = 0.7 })),
		actor = plus({ "MAX", "AegisValue", 200 }, { "MAX", "GuardAbsorbLimit", 700 }, base("FireDamageTakenAsCold", 40, "ArmourAppliesToElementalDamageTaken", 100, "GuardAbsorbRate", 30)) })
	hits("ailments", { input = input, enemy = { IGNITE }, output = with(AILMENT, with(with(RECOUP, output), { Ward = 0 })), actor = plus(base("FireDegen", 120, "ChaosDegen", 33)) })
	hits("damage over time", { input = with(input, { enemyDamageType = "DamageOverTime" }), output = with(REGEN, output), actor = plus(base("FireDegen", 120, "ChaosDegen", 33)) })
	for i = first + 1, #CASES do LATE[#LATE + 1], CASES[i] = CASES[i], nil end
end
local VALUES = { BASE = { 40, -30, 3000 }, INC = { 40, 200 }, MORE = { 40, -60 }, FLAG = { true }, OVERRIDE = { 25 }, MAX = { 500, 5000 } }
local WINDOW = 40
-- Calls check(queries, name) with states for the write until it returns true: the value from before is
-- visible for that many queries, of which the last one asks for the name. Returns their number, 0 if no
-- state finds the write, or nil if nothing is asked before the next write of the output.
local function findLate(env, actor, events, at, check)
	local write, queries = events[at], 0
	local old, new = write.before, write.value
	if old == nil then old = new - 1 - math.abs(new) end
	for i = at + 1, #events do
		local query = events[i]
		if query.key == write.key then break end
		if not query.key then
			queries = queries + 1
			if queries > WINDOW then break end
			for _, ask in ipairs(query) do
				for _, value in ipairs(ask.side == 2 and ask.type == "FLAG" and {} or VALUES[ask.type]) do
					local mark = #undo
					if write.before == nil then set(actor.output, write.key, old) end
					addMod(ask.side == 1 and actor.modDB or actor.enemy.modDB, { name = ask.name, type = ask.type, value = value, flags = 0, keywordFlags = 0, source = "Test",
						-- What the enemy's modifiers can read of this actor
						ask.side == 2 and { type = "PerStat", stat = write.key, div = math.abs(new - old), actor = "enemy" }
							or { type = "StatThreshold", stat = write.key, threshold = (old + new) / 2, upper = old > new or nil } })
					local done = check(queries, ask.name)
					takeBack(mark)
					if done then return queries end
				end
			end
		end
	end
	if queries > 0 then return 0 end
end
local function lateWrites(env, actor, check)
	for _, case in ipairs(LATE) do
		makeCase(case, env, actor)
		local kept = undo
		undo = {}
		local events = {}
		listen(env, actor, events)
		for at, write in ipairs(events) do
			local old, new = write.before, write.value
			if write.key and type(new) == "number" and new - new == 0 and (old == nil or type(old) == "number" and old - old == 0 and old ~= new) then
				local queries = findLate(env, actor, events, at, function(...) return check(case[1], write.key, ...) end)
				if queries then log("late\t%s\t%s\t%d", case[1], write.key, queries) end
			end
		end
		undo = kept
		takeBack()
	end
end
local function makeRandom(env, actor)
	for _, ask in ipairs(asked) do
		if draw(6) == 1 then
			for _ = 1, draw(2) do
				local value = ask.type == "FLAG" or pick(BASE)
				local mod = { name = ask.name, type = ask.type, value = value, flags = 0, keywordFlags = 0, source = "Test" }
				-- Tags that read what the slice writes find a write in another place.
				local tag = draw(8)
				if tag == 1 and ask.type ~= "FLAG" then mod[1] = { type = "PerStat", stat = pick(writes), div = 50, limit = 3, actor = ask.side == 2 and "enemy" or nil }
				elseif tag == 2 then mod[1] = { type = "StatThreshold", stat = pick(writes), threshold = pick(BASE) }
				elseif tag == 3 then mod.flags = pick({ ModFlag.Attack, ModFlag.Spell, ModFlag.Hit })
				elseif tag == 4 then mod.keywordFlags = pick({ KeywordFlag.Fire, KeywordFlag.Cold }) end
				addMod(ask.side == 1 and actor.modDB or actor.enemy.modDB, mod)
			end
		end
	end
	for _, key in ipairs(reads) do
		if draw(8) == 1 then set(actor.output, key, pick({ 0, 100, 37.5, -20, 1234.5, 75 })) end
	end
	-- An output that is missing or no number: Lua raises or takes the next value.
	if draw(8) == 1 then set(actor.output, pick(reads), draw(2) == 1 and false or nil) end
	local input = env.configInput
	set(input, "enemyDamageType", CATEGORIES[draw(8)])
	set(input, "EHPUnluckyWorstOf", pick({ 1, 2, 4 }))
	set(input, "enemyCritChance", pick({ 0, 5, 60, 200 }))
	for _, damageType in ipairs(TYPES) do
		for _, kind in ipairs({ "Damage", "Pen", "Overwhelm" }) do
			local where = draw(3)
			if where < 3 then
				set(where == 1 and input or env.configPlaceholder, "enemy" .. damageType .. kind, pick({ 0, 10, "25", "", 640.5, 4000 }))
			end
		end
		if draw(4) == 1 then set(env.configPlaceholder, "enemy" .. damageType .. "enemyOverwhelm", 15) end
	end
end

-- Lines that only a breakdown, AnyTakenReflect or enemyBleedChance reaches. Upstream sets the second to
-- false and the third to 0.
local unreached = {}
local function requiredLines()
	local skip, required = nil, {}
	for number = 1, #lines do
		local line = lines[number]
		local indent = line:match("^(\t*)if breakdown") or line:match("^(\t*)if output%.AnyTakenReflect")
			or line:match("^(\t*)if enemyBleedChance > 0")
		if not skip then skip = indent end
		if not skip then required[number] = true
		elseif line:find("^" .. skip .. "end") then skip = nil end
	end
	local active = {}
	local seen = {}
	local function visit(f)
		if seen[f] or debug.getinfo(f, "S").source ~= "@reference" then return end
		seen[f] = true
		for number in pairs(debug.getinfo(f, "L").activelines) do
			if required[number] then active[#active + 1] = number end
		end
		-- The local functions that it calls
		for i = 1, math.huge do
			local name, value = debug.getupvalue(f, i)
			if not name then break end
			if type(value) == "function" and name ~= "incomingDamageBreakdown" then visit(value) end
		end
	end
	for _, name in ipairs({ "damageShifts", "buildDefenceEstimations", "simulateHits", "reducePoolsByDamage", "takenHitFromDamage", "applyDmgTakenConversion" }) do
		visit(interpreted[name])
	end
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
-- Whether a made state gave something else than it should. wanted: the outcome, or "refused: reason"
local function unexpected(result, why, wanted)
	if wanted then
		local outcome, reason = wanted:match("^(%a+):? ?(.*)$")
		return result ~= outcome or not tostring(why):find(reason, 1, true)
	end
	return result == "differs" or result == "refused" and not why:find("depends on order$")
end
-- Counts a call of the fixture. An error in both is no result to serve.
local function tally(per, result, why)
	if result == "raised" then result, why = "differs", "raised" end
	per[result] = per[result] + 1
	return result, why
end

-- Compares a made state and counts the result.
local function madeState(env, actor, name, wanted)
	local result, why = compare(env, actor)
	results.made[result] = (results.made[result] or 0) + 1
	if unexpected(result, why, wanted) then
		results.wrong = results.wrong + 1
		results.first = results.first or describe("made state", name, result .. " " .. tostring(why))
	end
end

-- Every comparison above gets something that it has to find.
local function selfTest(env, actor)
	local function expect(ok, what)
		assert(ok, "self-test: " .. what)
		tested = tested + 1
	end
	local before, lua, raised = refer(env, actor)
	local result, why, shadow, build = judge(env, actor, before, lua, raised)
	expect(result == "served", "the first call is " .. result .. " " .. tostring(why))
	local arena = before.handle.arena
	local function run()
		lib.pob_ehp_shadow_run(shadow, build.pointer, 3, 1, reply)
		local copy = decode(arena.refs.list)
		lib.pob_ehp_shadow_done(reply)
		return copy
	end
	for i, wrong in ipairs(WRONG) do
		local copy = run()
		if wrong(copy.frames, arena.actors.map[actor], copy.shifts, copy.taken) ~= false then
			expect(stateDiff(copy, arena.actors.list, actor, lua), "a wrong state passes: " .. i)
		end
	end
	-- One needs a linked actor and one an output that is 0.
	expect(tested >= #WRONG - 1, "only " .. tested .. " wrong states")
	local copy, refused = run(), taken.refused
	copy.taken[1] = { refused = true }
	expect(not stateDiff(copy, arena.actors.list, actor, lua) and taken.refused == refused + 1, "a refused hit is not counted")
	lua.taken[2].order = true
	expect(stateDiff(run(), arena.actors.list, actor, lua), "a sum that depends on order passes")
	lua.taken[2].order = nil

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
	local packed, broken = refer(env, actor)
	setmetatable(conditions, meta)
	expect(not packed and broken:find("__index function", 1, true), "a broken pack is not refused")
	actor.Planted = 1
	for message, plant in pairs({ ["Lua changed more than outputs"] = function() conditions.Planted = true end,
		["Lua wrote actor.Written"] = function() actor.Written = 1 end, ["Lua removed actor.Planted"] = function() actor.Planted = nil end }) do
		reference = setmetatable({ buildDefenceEstimations = function(...)
			plant()
			return kept.buildDefenceEstimations(...)
		end }, { __index = kept })
		local ok, err = pcall(refer, env, actor)
		conditions.Planted, actor.Written, actor.Planted = nil, nil, 1
		expect(not ok and tostring(err):find(message, 1, true), "passes, but " .. message)
	end
	reference, actor.Planted = kept, nil

	-- A reference whose result depends on pairs(), or that raises in one order only
	for wanted, planted in pairs({ ["output Planted"] = function(output) output.Planted = reversed end, raises = function() assert(not reversed) end }) do
		reference = setmetatable({ buildDefenceEstimations = function(...)
			kept.buildDefenceEstimations(...)
			planted(actor.output)
		end }, { __index = kept })
		local _, other = refer(env, actor)
		expect(other.order and other.order:find(wanted, 1, true), "an order is not noticed: " .. wanted)
		expect(judge(env, actor, before, setmetatable({ order = other.order }, { __index = lua })) == "differs", "a result that depends on order passes")
	end
	reference = kept
	local forwards, backwards, keys = {}, {}, { a = 1, b = 2, c = 3 }
	for key in anyPairs(keys) do forwards[#forwards + 1] = key end
	reversed = true
	for key in anyPairs(keys) do table.insert(backwards, 1, key) end
	reversed = false
	local first
	for key in anyPairs(keys) do first = first or key end
	expect(table.concat(forwards) == table.concat(backwards) and #forwards == 3 and first == forwards[1], "the other order of pairs() is not the other one")

	-- One side raises and the other does not
	expect(judge(env, actor, before, nil, "planted") == "differs", "Lua raises alone")
	set(actor.output, "Armour", nil)
	local without = pack(env, actor)
	takeBack()
	expect(judge(env, actor, without, lua) == "differs", "Rust raises alone")
	set(actor, "parent", {})
	expect(judge(env, actor, before, lua) == "refused", "a parent that is not in the snapshot")
	takeBack()

	for _, case in ipairs({ { false, "served" }, { true, "differs" }, { true, "refused", "another reason" }, { false, "refused", "it depends on order" },
		{ false, "raised" }, { true, "served", nil, "refused" }, { true, "refused", "it depends on order", "served" }, { false, "refused", "this reason", "refused: this" },
		{ true, "refused", "another reason", "refused: this" }, { true, "served", "this", "refused: this" } }) do
		expect(unexpected(case[2], case[3] or "", case[4]) == case[1], "outcome " .. case[2] .. " for " .. tostring(case[4]))
	end
	for result, counts in pairs({ served = "served", refused = "refused", differs = "differs", raised = "differs" }) do
		local per = { served = 0, refused = 0, differs = 0 }
		expect(tally(per, result) == counts and per[counts] == 1 and per.served + per.refused + per.differs == 1, result .. " is counted as another result")
	end

	-- A made state with a wrong number has to be counted, and one without must not be.
	local kept = results
	for wrong, change in pairs({ [0] = 1, 1 + 1e-15 }) do
		results = { made = {}, wrong = 0 }
		plant = function(s, own) s.frames[own].TotalEHP = s.frames[own].TotalEHP * change end
		madeState(env, actor, "planted")
		expect(results.wrong == wrong and (results.first ~= nil) == (wrong == 1) and results.made[wrong == 1 and "differs" or "served"] == 1, "a made state is counted wrong: " .. wrong)
	end
	plant, results = nil, kept
end
-- Calls check with each made state, until it returns true.
local function runMade(env, actor, check)
	listen(env, actor)
	for _, category in ipairs(CATEGORIES) do
		makeCase({ input = { enemyDamageType = category }, enemy = { { "BASE", "ImpaleChance", 10 } } }, env, actor)
		listen(env, actor)
		takeBack()
	end
	-- The line hook is slow, the faults do not need it, and the reference has to agree compiled as well.
	reference = faults == 0 and interpreted or compiled
	local done
	for _, case in ipairs(CASES) do
		makeCase(case, env, actor)
		done = done or check(case[1], case[2])
		takeBack()
	end
	for i = 1, random do
		if i > 100 then reference = compiled end
		makeRandom(env, actor)
		done = done or check("random " .. i)
		takeBack()
	end
	reference = compiled
end

---------------------------------------------------------------------------
-- Candidates

local set_, label, made, breakdowns = "base", nil, false, 0
local original = calcs.buildDefenceEstimations
-- A ranking by Total EHP stops before offence, and so before the minion. Here every calculation goes to its end.
local perform = calcs.perform
calcs.perform = function(env, skipEHP) return perform(env, skipEHP) end
-- Compares a call of the fixture and counts the result.
local function candidate(env, actor)
	local key = set_ .. " " .. (actor == env.minion and "minion" or "player")
	local per = results.sets[key] or { calls = 0, served = 0, refused = 0, differs = 0 }
	results.sets[key] = per
	per.calls = per.calls + 1
	local result, why = compare(env, actor, per.calls <= 20 and not plant)
	result, why = tally(per, result, why)
	if result == "refused" then results.refused[why] = (results.refused[why] or 0) + 1 end
	if result == "differs" then results.first = results.first or describe(key, tostring(label), why) end
end
-- Every number that Rust returned, changed by one bit, has to arrive in the counted result on the way
-- that a candidate takes. planted: 0 before, 1 after. With -1, the next candidate is counted with a wrong
-- number, which shadow_ehp.py has to report.
local planted = faults < 0 and -1 or 0
local function selfTestRoute(env, actor)
	local kept, keptTaken, cells = results, taken, {}
	local function each(state, own, visit)
		for key, value in pairs(state.frames[own]) do if type(value) == "number" then visit(state.frames[own], key) end end
		for i = 1, 2 do for _, from in ipairs(TYPES) do for _, to in ipairs(TYPES) do visit(state.shifts[i][from], to) end end end
		for _, values in ipairs(state.taken) do for i = 1, values.count or 0 do if values[i] then visit(values, i) end end end
	end
	local function count()
		results, taken = { sets = {}, refused = {} }, { equal = 0, refused = 0 }
		candidate(env, actor)
		local per = results.sets[set_ .. " " .. (actor == env.minion and "minion" or "player")]
		return per, results.first
	end
	local total = 0
	plant = function(state, own) each(state, own, function() total = total + 1 end) end
	local per = count()
	assert(per.served == 1 and per.differs == 0 and total > 500, "self-test: the first candidate is not equal")
	local bits = ffi.new("union { double number; uint64_t bits; }")
	for wanted = 1, total do
		plant = function(state, own)
			local at = 0
			each(state, own, function(t, key)
				at = at + 1
				if at == wanted then
					bits.number = t[key]
					bits.bits = bits.bits + 1
					t[key] = tonumber(bits.number)
				end
			end)
		end
		local per, first = count()
		assert(per.calls == 1 and per.differs == 1 and per.served == 0 and first, "self-test: a wrong number is not counted: " .. wanted)
		tested = tested + 1
	end
	plant, results, taken = nil, kept, keptTaken
end
calcs.buildDefenceEstimations = function(env, actor)
	if not made and not actor.breakdown then
		made = true
		selfTest(env, actor)
		takenCalls.equal, takenCalls.refused = 0, 0
		if faults <= 0 then
			results.made, results.wrong = {}, 0
			taken = takenMade
			if faults == 0 then runMade(env, actor, function(name, wanted) madeState(env, actor, name, wanted) end) end
			taken = takenCalls
			unreached = uncovered()
			-- Without any run, all of them are unreached.
			covered = {}
			local all = #uncovered()
			assert(all > 1100, "self-test: only " .. all .. " lines have to be reached")
			tested = tested + 1
		else
			-- The last number only refuses, so no state may find it.
			local found = {}
			if part > 0 then runMade(env, actor, function(name, wanted)
				local before, lua, raised = refer(env, actor)
				local done = true
				-- Without a fault, the state has to be right. Else it would find every fault.
				if before then
					local result, why = judge(env, actor, before, lua, raised)
					if unexpected(result, why, wanted) then error(describe("without a fault, made state", name, result .. " " .. tostring(why)), 0) end
				end
				for fault = 1, before and faults + 1 or 0 do
					if not found[fault] and (fault % parts == part - 1 or fault > faults) then
						lib.pob_ehp_shadow_fault(fault)
						local result, why = judge(env, actor, before, lua, raised)
						-- A refusal is no difference.
						if result ~= "refused" and unexpected(result, why, wanted) then found[fault] = describe("made state", name, result .. " " .. tostring(why)) end
						done = done and (found[fault] or fault > faults)
					end
				end
				lib.pob_ehp_shadow_fault(0)
				return before and done
			end) end
			if part == 0 then lateWrites(env, actor, function(name, key, queries, asks)
				local before, lua, raised = refer(env, actor)
				local result, why = judge(env, actor, before, lua, raised)
				if result == "differs" then error(describe("without a late write", name, key .. " before " .. asks .. ": " .. tostring(why)), 0) end
				if result ~= "served" then return end
				assert(lib.pob_ehp_shadow_late(key, #key, queries) == 1, "no field for " .. key)
				local result = judge(env, actor, before, lua, raised)
				lib.pob_ehp_shadow_late("", 0, 0)
				return result == "differs"
			end) end
			for fault = 1, faults + 1 do log("fault\t%d\t%s", fault, found[fault] or "") end
			error("the faults ran", 0)
		end
	end
	-- The calculation behind the Calcs tab, once per load. Lua keeps it, see calc/ehp/mod.rs.
	if actor.breakdown then
		assert(set_ == "base", "a candidate with a breakdown")
		breakdowns = breakdowns + 1
		return original(env, actor)
	end
	if planted == 0 and set_ ~= "base" then
		planted = 1
		selfTestRoute(env, actor)
	elseif planted == -1 and set_ ~= "base" then
		planted = 1
		plant = function(state, own) state.frames[own].TotalEHP = state.frames[own].TotalEHP * (1 + 1e-15) end
	end
	candidate(env, actor)
	plant = nil
	return original(env, actor)
end

local index
for i, stat in ipairs(data.powerStatList) do if stat.stat == "TotalEHP" then index = i end end
local ok, calculate = pcall(init, xml, -assert(index))
if faults > 0 then
	assert(out[#out]:find("^fault\t" .. faults + 1), calculate)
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
log("taken\t%d\t%d\t%d\t%d", takenCalls.equal, takenCalls.refused, takenMade.equal, takenMade.refused)
log("breakdowns\t%d", breakdowns)
log("candidates\t%d\t%d\t%d", math.min(limit, #add), math.min(limit, #remove), math.min(limit, #paths))
log("tested\t%d", tested)
log("unreached\t%s", table.concat(unreached, ","))
if results.first then log("first\t%s", results.first) end
if repeats > 0 then
	for _, name in ipairs({ PARTS[1], PARTS[2], PARTS[3], PARTS[4], "lua" }) do
		local list = times[name]
		table.sort(list)
		log("time\t%s\t%d\t%.2f\t%.2f\t%.2f", name, #list, list[math.ceil(#list / 2)], list[1], list[#list])
	end
end
return table.concat(out, "\n")
