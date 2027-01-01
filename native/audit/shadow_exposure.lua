-- Compares calc/perform/exposure.rs and calc/triggers.rs with calcs.perform on the complete state from
-- the end of calcs.defence to the entry of calcs.offence: all candidates of a synthetic fixture. States
-- made from the first call add what no fixture has; for them the reference is the text of
-- CalcPerform.lua, because the exposure is no function of its own.
-- Arguments, separated by \30: fixture, library, candidates per set, stat of the ranking, repeats for the
-- timings, number of planted faults. With 0 faults, everything else runs. With more, only the made states
-- run, against every fault. With -1, one candidate gets a wrong number and has to be counted. With -2,
-- the candidates alone run.
local ffi = require("ffi")
local arguments = {}
for argument in (...):gmatch("[^\30]+") do arguments[#arguments + 1] = argument end
local file, library, limit, stat, repeats, faults = unpack(arguments)
limit, repeats, faults = tonumber(limit), tonumber(repeats), tonumber(faults)

local f = assert(io.open(file, "rb"))
local xml = f:read("*a")
f:close()
local lines = {}
for line in io.lines("src/Modules/CalcPerform.lua") do lines[#lines + 1] = line:gsub("\r$", "") end

ffi.cdef[[
typedef struct ExposureShadow ExposureShadow;
typedef struct { const uint32_t *data; size_t len; double nanoseconds; } ExposureReply;
typedef struct { uint32_t mod_db, enemy_db, count; const uint32_t *skills; } ExposureAttach;
int pob_exposure_shadow_load(const char *, size_t, const ExposureAttach *, const struct PobData *, ExposureShadow **, ExposureReply *);
int pob_exposure_shadow_run(ExposureShadow *, uint32_t, ExposureReply *);
int pob_exposure_shadow_gate(const struct PobData *, ExposureReply *);
void pob_exposure_shadow_done(ExposureReply *);
void pob_exposure_shadow_free(ExposureShadow *);
void pob_exposure_shadow_fault(uint32_t);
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

local function shallow(t)
	local copy = {}
	for key, value in pairs(t) do copy[key] = value end
	return copy
end
local out = {}
local function log(...) out[#out + 1] = string.format(...) end

---------------------------------------------------------------------------
-- Reference for the made states: the lines between two anchors, as a function

local function anchor(text)
	local found
	for i, line in ipairs(lines) do
		if line == text then
			assert(not found, "twice: " .. text)
			found = i
		end
	end
	return assert(found, "missing: " .. text)
end
local first = anchor("\tlocal function getSkillExposureEffect(source, element)")
local last = anchor("\tif not skipEHP then") - 1
assert(first < last and lines[last + 2] == "\t\tcalcs.buildDefenceEstimations(env, env.player)")
local covered = {}
local reference = assert(loadstring(("\n"):rep(first - 2) .. "return function(env, modDB, enemyDB)\n"
	.. table.concat(lines, "\n", first, last) .. "\nend", "@reference"))
-- The locals of CalcPerform.lua. Any other name that upstream starts to use is nil here and raises.
setfenv(reference, setmetatable({ m_max = math.max, m_floor = math.floor }, { __index = _G }))
-- Compiled code runs no line hook.
jit.off(reference, true)
reference = reference()

---------------------------------------------------------------------------
-- State

local ELEMENTS = { "Fire", "Cold", "Lightning" }
-- Every bucket that the exposure may append to. An addition to another one is a difference of the packs.
local BUCKETS = { player = { "Condition:AppliedExposureRecently" }, enemy = { "Condition:HasExposure" } }
for _, element in ipairs(ELEMENTS) do
	table.insert(BUCKETS.enemy, "Condition:Has" .. element .. "Exposure")
	table.insert(BUCKETS.enemy, element .. "Resist")
end
local function eachBucket(env, visit)
	for _, side in ipairs({ "player", "enemy" }) do
		local db = side == "player" and env.modDB or env.enemyDB
		for _, name in ipairs(BUCKETS[side]) do visit(db, name, side) end
	end
end
local function skillsOf(env)
	local stores, cfgs = {}, {}
	for i, skill in ipairs(env.player.activeSkillList) do stores[i], cfgs[i] = skill.skillModList, skill.skillCfg end
	return stores, cfgs
end
local function pack(env)
	local stores, cfgs = skillsOf(env)
	table.insert(stores, 1, env.enemyDB)
	if env.minion then stores[#stores + 1] = env.minion.modDB end
	local handle = store.pack(env.modDB, stores, cfgs)
	return { handle = handle, bytes = bytes }
end
-- A pack numbers modifiers and table values by first use, so the objects behind the numbers count too.
local function packDiff(a, b)
	for _, space in ipairs({ "rows", "refs", "stores", "actors", "strings" }) do
		local x, y = a.handle.arena[space], b.handle.arena[space]
		if x.n ~= y.n then return ("%d %s, then %d"):format(x.n, space, y.n) end
		for i = 0, x.n - 1 do
			if not rawequal(x.list[i], y.list[i]) then return ("%s %d is another one"):format(space, i) end
		end
	end
	if a.bytes ~= b.bytes then return "another content" end
end
local function outputsOf(env)
	local list = {}
	for _, who in ipairs({ "player", "enemy", "minion" }) do
		local actor = env[who]
		if actor and actor.output then list[#list + 1] = { who = who, actor = actor, table = actor.output, values = shallow(actor.output) } end
	end
	return list
end
-- Runs f while the actors have the outputs from the entry
local function withCopies(state, f)
	local kept = {}
	for i, entry in ipairs(state.outputs) do
		kept[i] = entry.actor.output
		entry.actor.output = entry.copy
	end
	f()
	for i, entry in ipairs(state.outputs) do entry.actor.output = kept[i] end
end
-- Before anything is compared: rows of the buckets, and a pack of everything
local function enter(env)
	-- New names may move the others in the table. The second time they find their places.
	local fresh = {}
	eachBucket(env, function(db, name)
		if db.mods[name] == nil then
			db.mods[name] = {}
			fresh[#fresh + 1] = { db.mods, name }
		end
	end)
	for _, entry in ipairs(fresh) do entry[1][entry[2]] = nil end
	local counts = {}
	eachBucket(env, function(db, name) counts[#counts + 1] = db.mods[name] and #db.mods[name] or false end)
	local state = { env = env, counts = counts, pack = pack(env), outputs = outputsOf(env) }
	-- A copy has another order in pairs(), so leave() needs a pack with the same copies.
	for _, entry in ipairs(state.outputs) do entry.copy = setmetatable(shallow(entry.values), getmetatable(entry.table)) end
	withCopies(state, function() state.copied = pack(env) end)
	return state
end
-- Takes the rows out of the buckets that are longer than on entry. back() puts them back.
local function takeAdded(state)
	local added, undo, i = {}, {}, 0
	eachBucket(state.env, function(db, name, side)
		i = i + 1
		local bucket, count = db.mods[name], state.counts[i]
		if bucket and #bucket > (count or 0) then
			local rows = {}
			for at = (count or 0) + 1, #bucket do
				rows[#rows + 1] = bucket[at]
				bucket[at] = nil
			end
			added[side .. " " .. name] = rows
			if not count then db.mods[name] = nil end
			undo[#undo + 1] = function()
				db.mods[name] = bucket
				for at, row in ipairs(rows) do bucket[(count or 0) + at] = row end
			end
		end
	end)
	return added, function() for _, f in ipairs(undo) do f() end end
end
-- What Lua added since enter(), and the first other change
local function leave(state, outputs)
	local added, back = takeAdded(state)
	local before, after = state.pack, nil
	if outputs then
		-- calcs.buildDefenceEstimations came between. Its outputs are compared with those of its end.
		before = state.copied
		withCopies(state, function() after = pack(state.env) end)
	else
		after = pack(state.env)
	end
	back()
	assert(not after.handle.broken, after.handle.broken)
	return added, packDiff(before, after)
end

---------------------------------------------------------------------------
-- Rust

local reply = ffi.new("ExposureReply")
local function text()
	local result = ffi.string(ffi.cast("const char *", reply.data), reply.len)
	lib.pob_exposure_shadow_done(reply)
	return result
end
local function decode(stores)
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
	local rows = {}
	for i = 1, word() do
		local row = { store = stores[word()], mod = { name = str(), type = str() } }
		local kind = word()
		if kind == 2 then row.mod.value = true
		elseif kind == 3 then row.mod.value = double()
		else error("unknown value") end
		row.mod.flags, row.mod.keywordFlags = double(), double()
		if word() == 1 then row.mod.source = str() end
		row.tags = word()
		rows[i] = row
	end
	assert(at * 4 == tonumber(reply.len), "the answer has another length")
	lib.pob_exposure_shadow_done(reply)
	return rows
end
-- Returns the shadow and the build, or nil and the reason.
local function load(state, build)
	local arena = state.pack.handle.arena
	local stores = skillsOf(state.env)
	local numbers = ffi.new("uint32_t[?]", math.max(#stores, 1))
	for i, list in ipairs(stores) do numbers[i - 1] = arena.stores.map[list] end
	local attach = ffi.new("ExposureAttach", arena.stores.map[state.env.modDB], arena.stores.map[state.env.enemyDB], #stores, numbers)
	local shadow = ffi.new("ExposureShadow *[1]")
	local code = lib.pob_exposure_shadow_load(state.pack.bytes, #state.pack.bytes, attach, build.pointer, shadow, reply)
	local why = text()
	assert(code == 0, why)
	return ffi.gc(shadow[0], lib.pob_exposure_shadow_free)
end
-- What Rust adds to the state, or nil and why not
local function run(state, build)
	local shadow = load(state, build)
	if lib.pob_exposure_shadow_run(shadow, 1, reply) ~= 0 then return nil, text() end
	return decode(state.pack.handle.arena.stores.list), nil, shadow
end

---------------------------------------------------------------------------
-- Comparison

local union = ffi.new("union { double number; uint32_t words[2]; }")
-- Bit by bit, with the type
local function same(a, b)
	if type(a) == "number" and type(b) == "number" then
		union.number = a
		local low, high = union.words[0], union.words[1]
		union.number = b
		return low == union.words[0] and high == union.words[1] or a ~= a and b ~= b
	end
	return rawequal(a, b)
end
local function show(value) return type(value) == "number" and ("%.17g"):format(value) or tostring(value) end
local function mapDiff(rust, lua, what)
	for key, value in pairs(lua) do
		if not same(rust[key], value) then return ("%s %s: Rust %s, Lua %s"):format(what, tostring(key), show(rust[key]), show(value)) end
	end
	for key, value in pairs(rust) do
		if lua[key] == nil then return ("%s %s: Rust %s, Lua nil"):format(what, tostring(key), show(value)) end
	end
end
-- rows: from Rust. added: from Lua, by bucket. Each bucket has the same rows in the same order.
local function rowsDiff(env, rows, added)
	local own = {}
	for _, row in ipairs(rows) do
		local side = rawequal(row.store, env.modDB) and "player" or rawequal(row.store, env.enemyDB) and "enemy" or "another store"
		local key = side .. " " .. row.mod.name
		own[key] = own[key] or {}
		table.insert(own[key], row)
	end
	for key, list in pairs(added) do
		if #(own[key] or {}) ~= #list then return ("%s: Rust adds %d rows, Lua %d"):format(key, #(own[key] or {}), #list) end
		for i, mod in ipairs(list) do
			local row = own[key][i]
			-- A tag of Lua is another key of the modifier.
			local diff = row.tags ~= 0 and "tags" or mapDiff(row.mod, mod, "row " .. i)
			if diff then return key .. " " .. diff end
		end
	end
	for key, list in pairs(own) do
		if not added[key] then return ("%s: Rust adds %d rows, Lua none"):format(key, #list) end
	end
end

---------------------------------------------------------------------------
-- Made states

local undo = {}
local function set(t, key, value)
	undo[#undo + 1] = { t, key, rawget(t, key) }
	t[key] = value
end
local function takeBack()
	for i = #undo, 1, -1 do
		undo[i][1][undo[i][2]] = undo[i][3]
		undo[i] = nil
	end
end
local function mod(kind, name, value, source, ...) return modLib.createMod(name, kind, value, source, ...) end
local function addTo(db, new)
	if db.mods then
		local bucket = shallow(db.mods[new.name] or {})
		bucket[#bucket + 1] = new
		set(db.mods, new.name, bucket)
	else
		set(db, #db + 1, new)
	end
end
local NAMES = { "ElementalEquilibrium", "ExtraExposure", "ExposureMin", "ExposureEffectOnSelf", "InflictExposure" }
for _, element in ipairs(ELEMENTS) do
	for _, name in ipairs({ element .. "Exposure", "Extra" .. element .. "Exposure", element .. "ExposureEffect", element .. "ExposureChance",
		"Condition:HitBy" .. element .. "Damage", "Condition:Has" .. element .. "Exposure" }) do NAMES[#NAMES + 1] = name end
end
NAMES[#NAMES + 1], NAMES[#NAMES + 2] = "Condition:HasExposure", "Condition:AppliedExposureRecently"
local FIRE, COLD, LIGHTNING = "FireExposure", "ColdExposure", "LightningExposure"
local SELF = { type = "ActorCondition", actor = "enemy", var = "HasExposure" }
-- What a tag asks for: a condition of the enemy, on the player or on the enemy, and one of the player
local function onEnemy(var) return { type = "ActorCondition", actor = "enemy", var = var } end
local function own(var) return { type = "Condition", var = var } end
local RECENTLY = own("AppliedExposureRecently")
-- Each case starts without any modifier that the exposure reads. enemy, player, first and last are the
-- modifiers of the enemy, the player and the first and last skill, { type, name, value, source, tags }.
-- A source S1 or SN is that of the first or last skill's last effect. rows is the number of added rows,
-- resist what the Resistances change by, in the order of ELEMENTS, and raises that Lua raises.
local CASES = {
	{ "nothing", rows = 0 },
	{ "one", enemy = { { "BASE", FIRE, 20, "Test" } }, rows = 4, resist = { -20 } },
	{ "all types", enemy = { { "BASE", FIRE, 20, "Test" }, { "BASE", COLD, 21, "Test" }, { "BASE", LIGHTNING, 22, "Test" } }, rows = 12, resist = { -20, -21, -22 } },
	-- Two exposures in both orders: the stronger one gives the source, and the first of two equal ones
	{ "weak and strong", enemy = { { "BASE", FIRE, 20, "Weak" }, { "BASE", FIRE, 30, "Strong" } }, rows = 4, resist = { -30 }, source = "Strong" },
	{ "strong and weak", enemy = { { "BASE", FIRE, 30, "Strong" }, { "BASE", FIRE, 20, "Weak" } }, rows = 4, resist = { -30 }, source = "Strong" },
	{ "equal, one first", enemy = { { "BASE", COLD, 20, "One" }, { "BASE", COLD, 20, "Two" } }, rows = 4, resist = { nil, -20 }, source = "One" },
	{ "equal, two first", enemy = { { "BASE", COLD, 20, "Two" }, { "BASE", COLD, 20, "One" } }, rows = 4, resist = { nil, -20 }, source = "Two" },
	{ "equal after rounding", enemy = { { "BASE", COLD, 20.2, "One" }, { "BASE", COLD, 20.9, "Two" } }, rows = 4, resist = { nil, -20 }, source = "One" },
	{ "weaker with a stronger effect", enemy = { { "BASE", FIRE, 30, "Plain" }, { "BASE", FIRE, 20, "S1" } }, first = { { "INC", "FireExposureEffect", 100, "Skill:Test" } },
		rows = 4, resist = { -40 }, source = "S1" },
	{ "stronger effect first", enemy = { { "BASE", FIRE, 20, "S1" }, { "BASE", FIRE, 30, "Plain" } }, first = { { "INC", "FireExposureEffect", 100, "Skill:Test" } },
		rows = 4, resist = { -40 }, source = "S1" },
	-- The effect of the skill that made the exposure
	{ "last skill", enemy = { { "BASE", LIGHTNING, 20, "SN" } }, last = { { "INC", "LightningExposureEffect", 50, "Skill:Test" } }, rows = 4, resist = { nil, nil, -30 }, source = "SN" },
	{ "effect of another skill", enemy = { { "BASE", LIGHTNING, 20, "S1" } }, last = { { "INC", "LightningExposureEffect", 50, "Skill:Test" } }, rows = 4, resist = { nil, nil, -20 } },
	{ "effect that is no skill's", enemy = { { "BASE", FIRE, 20, "S1" } }, first = { { "INC", "FireExposureEffect", 50, "Tree:1" } }, rows = 4, resist = { -20 } },
	{ "reduced effect of a skill", enemy = { { "BASE", FIRE, 20, "S1" } }, first = { { "INC", "FireExposureEffect", -50, "Skill:Test" } }, rows = 4, resist = { -20 } },
	{ "same effect of the player", enemy = { { "BASE", FIRE, 20, "S1" } }, player = { { "INC", "FireExposureEffect", 50, "Tree:1" }, { "INC", "FireExposureEffect", 10, "Skill:Test" } },
		rows = 4, resist = { -34 } },
	-- The configuration takes any skill that can apply the exposure.
	{ "configuration without a skill", enemy = { { "BASE", FIRE, 20, "Config" } }, first = { { "INC", "FireExposureEffect", 50, "Skill:Test" } }, rows = 4, resist = { -20 } },
	{ "configuration with a chance", enemy = { { "BASE", FIRE, 20, "Config" } }, first = { { "INC", "FireExposureEffect", 50, "Skill:Test" }, { "BASE", "FireExposureChance", 1, "Skill:Test" } },
		rows = 4, resist = { -30 } },
	{ "configuration with a flag", enemy = { { "BASE", COLD, 20, "Config" } }, last = { { "INC", "ColdExposureEffect", 50, "Skill:Test" }, { "FLAG", "InflictExposure", true, "Skill:Test" } },
		rows = 4, resist = { nil, -30 } },
	{ "configuration with a chance of a part", enemy = { { "BASE", FIRE, 20, "Config" } },
		first = { { "INC", "FireExposureEffect", 50, "Skill:Test" }, { "BASE", "FireExposureChance", 1, "Skill:Test", { type = "SkillName", skillName = "Test" } } }, rows = 4 },
	{ "configuration with other flags", enemy = { { "BASE", FIRE, 20, "Config" } },
		first = { { "INC", "FireExposureEffect", 50, "Skill:Test" }, { "BASE", "FireExposureChance", 1, "Skill:Test", assert(ModFlag.Thorns) } }, rows = 4, resist = { -20 } },
	-- OWN: the flags of the last skill
	{ "configuration with a chance for the skill's flags", enemy = { { "BASE", FIRE, 20, "Config" } },
		last = { { "INC", "FireExposureEffect", 50, "Skill:Test" }, { "BASE", "FireExposureChance", 1, "Skill:Test", "OWN" } }, rows = 4, resist = { -30 } },
	{ "configuration with a flag for the skill's flags", enemy = { { "BASE", FIRE, 20, "Config" } },
		last = { { "INC", "FireExposureEffect", 50, "Skill:Test" }, { "FLAG", "InflictExposure", true, "Skill:Test", "OWN" } }, rows = 4, resist = { -30 } },
	{ "configuration with the higher of two", enemy = { { "BASE", FIRE, 20, "Config" } }, player = { { "FLAG", "InflictExposure", true, "Tree:1" } },
		first = { { "INC", "FireExposureEffect", 50, "Skill:Test" } }, last = { { "INC", "FireExposureEffect", 30, "Skill:Test" } }, rows = 4, resist = { -30 } },
	{ "configuration with the higher one last", enemy = { { "BASE", FIRE, 20, "Config" } },
		first = { { "INC", "FireExposureEffect", 30, "Skill:Test" }, { "FLAG", "InflictExposure", true, "Skill:Test" } },
		last = { { "INC", "FireExposureEffect", 50, "Skill:Test" }, { "FLAG", "InflictExposure", true, "Skill:Test" } }, rows = 4, resist = { -30 } },
	{ "configuration of another type", enemy = { { "BASE", FIRE, 20, "Config" } }, first = { { "INC", "FireExposureEffect", 50, "Skill:Test" }, { "BASE", "ColdExposureChance", 1, "Skill:Test" } },
		rows = 4, resist = { -20 } },
	-- The formula
	{ "sum of the effects before the division", enemy = { { "BASE", FIRE, 10, "S1" } }, player = { { "INC", "FireExposureEffect", 15, "Tree:1" } }, first = { { "INC", "FireExposureEffect", 95, "Skill:Test" } }, rows = 4, resist = { -21 } },
	{ "effect before the effect on self", enemy = { { "BASE", FIRE, 10, "Test" }, { "MORE", "ExposureEffectOnSelf", 50, "Test" } }, player = { { "INC", "FireExposureEffect", 40, "Test" } }, rows = 4, resist = { -21 } },
	{ "exposure of another type", enemy = { { "BASE", FIRE, 20, "Test" }, { "INC", FIRE, 90, "Test" } }, rows = 4, resist = { -20 } },
	{ "more and extra", enemy = { { "BASE", FIRE, 20, "Test" }, { "MORE", "ExposureEffectOnSelf", -50, "Test" } },
		player = { { "BASE", "ExtraExposure", 5, "Test" }, { "BASE", "ExtraFireExposure", 3, "Test" }, { "BASE", "ExtraColdExposure", 90, "Test" }, { "INC", "FireExposureEffect", 25, "Test" } }, rows = 4, resist = { -17 } },
	{ "extra alone", player = { { "BASE", "ExtraExposure", 5, "Test" } }, rows = 0 },
	{ "rounded to nothing", enemy = { { "BASE", FIRE, 0.7, "Test" } }, rows = 0 },
	{ "negative", enemy = { { "BASE", FIRE, -20, "Test" } }, rows = 0 },
	{ "rounded down to the integer below", enemy = { { "BASE", FIRE, 1, "Test" } }, player = { { "INC", "FireExposureEffect", 15, "Test" } }, rows = 4, resist = { -1 } },
	{ "minimum above", enemy = { { "BASE", FIRE, 10, "Test" } }, player = { { "OVERRIDE", "ExposureMin", 18, "Test" } }, rows = 4, resist = { -18 } },
	{ "minimum below", enemy = { { "BASE", FIRE, 20, "Test" } }, player = { { "OVERRIDE", "ExposureMin", 18, "Test" } }, rows = 4, resist = { -20 } },
	{ "minimum without exposure", player = { { "OVERRIDE", "ExposureMin", 18, "Test" } }, rows = 0 },
	{ "minimum with a fraction", enemy = { { "BASE", FIRE, 10, "Test" } }, player = { { "OVERRIDE", "ExposureMin", 18.5, "Test" } }, rows = 4, resist = { -18.5 } },
	-- Elemental Equilibrium, for each element
	{ "equilibrium", enemy = { { "BASE", FIRE, 20, "Test" }, { "BASE", COLD, 20, "Test" }, { "BASE", LIGHTNING, 20, "Test" } }, player = { { "FLAG", "ElementalEquilibrium", true, "Test" } }, rows = 12 },
	{ "hits without equilibrium", enemy = { { "BASE", FIRE, 20, "Test" }, { "FLAG", "Condition:HitByFireDamage", true, "Test" } }, rows = 4 },
	{ "conditions", conditions = { "HasExposure" }, enemy = { { "BASE", FIRE, 20, "Test", own("HasExposure") }, { "BASE", COLD, 20, "Test" } }, rows = 8 },
	-- A modifier without a source, and one whose skill has the text of no other modifier
	{ "no source", enemy = { { "BASE", FIRE, 20 } }, rows = 4, resist = { -20 } },
	-- Errors
	{ "skill effect without a source", enemy = { { "BASE", FIRE, 20, "S1" } }, first = { { "INC", "FireExposureEffect", 50 } }, raises = true },
	{ "minimum that is no number", enemy = { { "BASE", FIRE, 20, "Test" } }, player = { { "OVERRIDE", "ExposureMin", true, "Test" } }, raises = true },
	-- The bucket of a Resistance that has no modifier yet
	{ "new bucket", clear = { "FireResist" }, enemy = { { "BASE", FIRE, 20, "Test" } }, rows = 4, resist = { -20 } },
}
for i, element in ipairs(ELEMENTS) do
	local resist = { -20, -20, -20 }
	resist[i] = false
	CASES[#CASES + 1] = { "equilibrium with hits of " .. element, player = { { "FLAG", "ElementalEquilibrium", true, "Test" } },
		enemy = { { "BASE", FIRE, 20, "Test" }, { "BASE", COLD, 20, "Test" }, { "BASE", LIGHTNING, 20, "Test" }, { "FLAG", "Condition:HitBy" .. element .. "Damage", true, "Test" } },
		rows = 8, resist = resist }
end
-- Order of writes. Every query of the next elements and the last one of the same element asks for a
-- condition that the exposure adds. first is the element with exposure, the other ones get it only
-- through the tag. QUERIES are in the order of the source. Without the condition, each result differs.
local QUERIES = {
	{ "equilibrium", side = "player", mod = { "FLAG", "ElementalEquilibrium", true }, hit = true },
	{ "hit", side = "enemy", hit = true, equilibrium = true },
	{ "extra", side = "player", mod = { "BASE", "ExtraExposure", 7 } },
	{ "global effect", side = "player", element = "%sExposureEffect", mod = { "INC", nil, 40 } },
	{ "effect on self", side = "enemy", mod = { "MORE", "ExposureEffectOnSelf", 60 } },
	{ "exposure", side = "enemy", element = "%sExposure", mod = { "BASE", nil, 35 } },
	{ "chance", side = "first", element = "%sExposureChance", mod = { "BASE", nil, 1 }, config = true },
	{ "flag", side = "first", mod = { "FLAG", "InflictExposure", true }, config = true },
	{ "skill effect", side = "first", element = "%sExposureEffect", mod = { "INC", nil, 45, "Skill:Test" }, skill = true },
	{ "minimum", side = "player", mod = { "OVERRIDE", "ExposureMin", 90 } },
}
for from = 1, 3 do
	for to = from, 3 do
		for _, query in ipairs(QUERIES) do
			for _, var in ipairs({ "Has" .. ELEMENTS[from] .. "Exposure", "HasExposure", "AppliedExposureRecently" }) do
				local a, b = ELEMENTS[from], ELEMENTS[to]
				local tag = var == "AppliedExposureRecently" and (query.side == "enemy" and { type = "ActorCondition", actor = "enemy", var = var } or own(var))
					or query.side == "enemy" and own(var) or onEnemy(var)
				local case = { ("late %s for %s, %s then %s"):format(var, query[1], a, b), late = true, player = {}, enemy = {}, first = {}, last = {} }
				local source = query.config and "Config" or query.skill and "S1" or "Test"
				case.enemy[1] = { "BASE", a .. "Exposure", 20, source }
				if a ~= b then case.enemy[2] = { "BASE", b .. "Exposure", 20, source } end
				if query.hit then table.insert(case.enemy, { "FLAG", "Condition:HitBy" .. b .. "Damage", true, "Test", query.equilibrium and tag or nil }) end
				if query.equilibrium then table.insert(case.player, { "FLAG", "ElementalEquilibrium", true, "Test" }) end
				if query.config then table.insert(case.first, { "INC", b .. "ExposureEffect", 45, "Skill:Test" }) end
				if query.mod then
					table.insert(case[query.side], { query.mod[1], query.mod[2] or query.element:format(b), query.mod[3], query.mod[4] or "Test", tag })
				end
				CASES[#CASES + 1] = case
			end
		end
	end
end

local function clear(db, wanted)
	if db.mods then
		if db.mods[wanted] then set(db.mods, wanted, nil) end
	else
		for i = #db, 1, -1 do
			if db[i].name == wanted then
				for at = i, #db do set(db, at, db[at + 1]) end
			end
		end
	end
end
local function sourceOf(skill)
	local list = skill.effectList
	return list[#list].grantedEffect.modSource
end
local function makeCase(case, env)
	local skills = env.player.activeSkillList
	local first, last = skills[1], skills[#skills]
	assert(#skills > 1 and sourceOf(first) ~= sourceOf(last), "too few skills")
	local stores = skillsOf(env)
	local all = { env.modDB, env.enemyDB }
	for _, list in ipairs(stores) do
		while list and list ~= env.modDB do
			all[#all + 1] = list
			list = list.parent
		end
	end
	for _, db in ipairs(all) do
		for _, name in ipairs(NAMES) do clear(db, name) end
		for _, name in ipairs(case.clear or {}) do clear(db, name) end
	end
	for _, db in ipairs({ env.modDB, env.enemyDB }) do
		for _, name in ipairs({ "HasExposure", "AppliedExposureRecently" }) do
			if db.conditions[name] ~= nil then set(db.conditions, name, nil) end
		end
	end
	for _, var in ipairs(case.conditions or {}) do set(env.enemyDB.conditions, var, true) end
	local sources = { S1 = sourceOf(first), SN = sourceOf(last) }
	for side, db in pairs({ player = env.modDB, enemy = env.enemyDB, first = first.skillModList, last = last.skillModList }) do
		for _, entry in ipairs(case[side] or {}) do
			local flags = entry[5]
			if flags == "OWN" then
				flags = last.skillCfg.flags
				assert(flags and flags ~= 0, "the last skill has no flags")
			end
			addTo(db, mod(entry[1], entry[2], entry[3], sources[entry[4]] or entry[4], flags, unpack(entry, 6, 7)))
		end
	end
	return sources
end
-- Runs the reference on a made state. Returns its state, what it added and the error.
local function refer(env)
	local state = enter(env)
	assert(not state.pack.handle.broken, state.pack.handle.broken)
	debug.sethook(function(_, number)
		if debug.getinfo(2, "S").source == "@reference" then covered[number] = true end
	end, "l")
	local ok, err = pcall(reference, env, env.modDB, env.enemyDB)
	debug.sethook()
	local added, other = leave(state)
	-- Back to the entry state, for the runs of Rust and the next case
	takeAdded(state)
	return state, added, other, not ok and tostring(err)
end
-- What a made state has to give by its own description, so that both sides cannot be wrong together
local function described(case, added, sources)
	local count = 0
	for _, rows in pairs(added) do count = count + #rows end
	if case.rows and count ~= case.rows then return ("Lua adds %d rows"):format(count) end
	for i, element in ipairs(ELEMENTS) do
		local wanted = case.resist and case.resist[i]
		local rows = added["enemy " .. element .. "Resist"]
		if wanted and (not rows or rows[1].value ~= wanted) then return ("Lua changes %s by %s"):format(element, show(rows and rows[1].value)) end
		if case.resist and not wanted and rows then return "Lua changes " .. element end
		if case.source and rows and rows[1].source ~= (sources[case.source] or case.source) then return "Lua takes the source " .. tostring(rows[1].source) end
	end
end
-- Returns nil if Rust does as Lua, else the difference. Rust refuses only where Lua raises.
local function judgeMade(state, added, raised, build)
	local rows, why = run(state, build)
	if raised then return rows and "Lua raises " .. raised or nil end
	if not rows then return why end
	return rowsDiff(state.env, rows, added)
end

---------------------------------------------------------------------------
-- The gate of calcs.triggers in made states: whether Lua gets past it

local function upvalues(f)
	local list = {}
	for i = 1, math.huge do
		local name, value = debug.getupvalue(f, i)
		if not name then return list end
		list[name] = { at = i, value = value }
	end
end
local GATES = {
	{ "plain" },
	{ "disabled", disable = true },
	{ "disabled with a config", disable = true, config = true },
	{ "disabled and triggered", disable = true, energy = 100, triggeredBy = true },
	{ "config", config = true, behind = true },
	{ "config with a handler", config = "handler", behind = true },
	{ "config and triggered", config = true, energy = 100, triggeredBy = true, behind = true },
	{ "triggered", energy = 100, triggeredBy = true, behind = true },
	{ "triggered with energy 0", energy = 0, triggeredBy = true, behind = true },
	{ "triggered without energy", triggeredBy = true },
	{ "energy without a trigger", energy = 100 },
	{ "disabled on the Calcs tab only", calcsTab = true },
	{ "disabled on the Calcs tab, in its mode", calcsTab = true, mode = "CALCS", config = true },
	{ "disabled in the build, in the mode of the Calcs tab", disable = true, mode = "CALCS", config = true, behind = true },
}
local triggers = calcs.triggers
local function gateCase(case, env)
	local ups = upvalues(triggers)
	local reached
	local function reach() reached = true end
	for _, name in ipairs({ "findMetaGemSkill", "metaGemTriggerHandler", "assumeSelfCast", "defaultTriggerHandler" }) do
		assert(ups[name], "calcs.triggers has no " .. name)
		debug.setupvalue(triggers, ups[name].at, reach)
	end
	local skill = env.player.mainSkill
	local effect = skill.activeEffect
	local id = effect.grantedEffect.id
	local function flags(disable) return { skillFlags = { disable = disable or nil } } end
	set(effect, "statSet", setmetatable(flags(case.disable), { __index = effect.statSet }))
	set(effect, "statSetCalcs", setmetatable(flags(case.calcsTab), { __index = effect.statSetCalcs }))
	set(env, "mode", case.mode or "CALCULATOR")
	set(ups.configTable.value, id, case.config and { triggerHandler = case.config == "handler" and reach or nil } or nil)
	set(skill, "triggeredBy", case.triggeredBy and { grantedEffect = { id = "Test", name = "Test" } } or nil)
	set(skill.skillData, "energyPerCastTimeMs", case.energy)
	local ok, err = pcall(triggers, env, env.player)
	for _, name in ipairs({ "findMetaGemSkill", "metaGemTriggerHandler", "assumeSelfCast", "defaultTriggerHandler" }) do
		debug.setupvalue(triggers, ups[name].at, ups[name].value)
	end
	assert(ok, err)
	assert((reached or false) == (case.behind or false), "Lua and the gate case differ: " .. case[1])
	local build, why = D.capture(env)
	assert(build, why)
	return build, reached
end
local function gate(build)
	if lib.pob_exposure_shadow_gate(build.pointer, reply) == 0 then
		text()
		return true
	end
	return false, text()
end

---------------------------------------------------------------------------
-- Candidates

local results = { sets = {}, refused = {} }
local set_, label = "base", nil
local tested, made = 0, { equal = 0, raised = 0, gates = 0 }
local times = { rust = {}, lua = {} }
local records = setmetatable({}, { __mode = "k" })
local plant
local baseRows
local function per()
	results.sets[set_] = results.sets[set_] or { calls = 0, equal = 0, rows = 0, changed = 0, offence = 0, gate = 0 }
	return results.sets[set_]
end
local function differs(what)
	results.differs = (results.differs or 0) + 1
	results.first = results.first or ("%s %s: %s"):format(set_, tostring(label), what)
end
-- The end of calcs.defence
local function entered(env)
	local state = enter(env)
	per().calls = per().calls + 1
	if state.pack.handle.broken then return differs("no pack: " .. state.pack.handle.broken) end
	local build, why = D.capture(env)
	if not build then return differs("no data: " .. why) end
	local rows, shadow
	rows, why, shadow = run(state, build)
	if not rows then return differs("refused: " .. why) end
	if plant then plant(rows) end
	state.rows, state.build = rows, build
	if repeats > 0 then
		lib.pob_exposure_shadow_run(shadow, repeats, reply)
		times.rust[#times.rust + 1] = reply.nanoseconds / 1000
		lib.pob_exposure_shadow_done(reply)
		local start = os.clock()
		for _ = 1, 100 do
			reference(env, env.modDB, env.enemyDB)
			takeAdded(state)
		end
		times.lua[#times.lua + 1] = (os.clock() - start) * 1e4
	end
	records[env] = state
end
local function print_(rows)
	local list = {}
	for _, row in ipairs(rows) do list[#list + 1] = row.mod.name .. "=" .. show(row.mod.value) .. "@" .. tostring(row.mod.source) end
	return table.concat(list, ",")
end
-- The entry of calcs.buildDefenceEstimations, or of calcs.triggers without it
local function exposed(env, state)
	state.exposed = true
	local added, other = leave(state)
	local diff = rowsDiff(env, state.rows, added) or other and "Lua changes more than it adds: " .. other
	if diff then
		records[env] = nil
		return differs(diff)
	end
	local text = print_(state.rows)
	baseRows = baseRows or text
	per().equal = per().equal + 1
	if #state.rows > 0 then per().rows = per().rows + 1 end
	if text ~= baseRows then per().changed = per().changed + 1 end
end
local original = shallow(calcs)
local firstCall
calcs.defence = function(env, actor, ...)
	local results = { original.defence(env, actor, ...) }
	if actor == env.player then
		if firstCall then firstCall(env) end
		entered(env)
	end
	return unpack(results)
end
calcs.buildDefenceEstimations = function(env, actor, ...)
	local state = actor == env.player and records[env]
	if state then exposed(env, state) end
	local results = { original.buildDefenceEstimations(env, actor, ...) }
	if records[env] == state and state then state.estimated = outputsOf(env) end
	return unpack(results)
end
calcs.triggers = function(env, actor)
	local state = actor == env.player and records[env]
	if state and not state.exposed then
		exposed(env, state)
		per().skipped = (per().skipped or 0) + 1
	end
	if records[env] == state and state then
		state.estimated = state.estimated or outputsOf(env)
		local through, why = gate(state.build)
		state.through = through
		if not through then results.refused[why] = (results.refused[why] or 0) + 1 end
	end
	return original.triggers(env, actor)
end
-- Line 948. The gate changed nothing, and what the exposure added is still there.
calcs.offence = function(env, actor, ...)
	local state = actor == env.player and records[env]
	if state then
		records[env] = nil
		if state.through then
			local added, other = leave(state, true)
			local diff = rowsDiff(env, state.rows, added) or other and "changes before calcs.offence: " .. other
			for i, entry in ipairs(outputsOf(env)) do
				local before = state.estimated[i]
				diff = diff or (not before or before.table ~= entry.table) and "another output table"
					or mapDiff(before.values, entry.values, "output of " .. entry.who)
			end
			if diff then differs(diff) else per().offence = per().offence + 1 end
		else
			per().gate = per().gate + 1
		end
	end
	return original.offence(env, actor, ...)
end

---------------------------------------------------------------------------
-- Every comparison above gets something that it has to find.

local function expect(ok, what)
	assert(ok, "self-test: " .. what)
	tested = tested + 1
end
-- Changes of what Rust returned
local WRONG = {
	function(rows) rows[1] = nil return "none" end,
	function(rows) table.remove(rows) end,
	function(rows) rows[#rows + 1] = rows[#rows] end,
	function(rows) for i = #rows, 1, -1 do if rows[i].mod.type == "BASE" then table.remove(rows, i) return end end end,
	function(rows) rows[1].store = {} end,
	function(rows, env) rows[1].store = env.modDB end,
	function(rows) rows[#rows].mod.name = "Condition:Other" end,
	function(rows) rows[1].mod.type = "BASE" end,
	function(rows) for _, row in ipairs(rows) do if row.mod.type == "BASE" then row.mod.value = row.mod.value * (1 + 2 ^ -52) end end end,
	function(rows) rows[1].mod.value = 1 end,
	function(rows) rows[1].mod.source = "Other" end,
	function(rows) rows[1].mod.source = nil end,
	function(rows) rows[1].mod.flags = 1 end,
	function(rows) rows[1].mod.keywordFlags = 1 end,
	function(rows) rows[#rows].tags = 1 end,
}
-- Changes of the state after the exposure, which the packs or the rows have to show
local function changes(env)
	local skills = skillsOf(env)
	local list = {}
	for side, db in pairs({ player = env.modDB, enemy = env.enemyDB }) do
		list[side .. " condition"] = function() set(db.conditions, "Planted", false) end
		list[side .. " multiplier"] = function() set(db.multipliers, "Planted", 0) end
		list[side .. " output"] = function() set(db.actor.output, "Planted", false) end
		list[side .. " bucket"] = function() addTo(db, mod("BASE", "Planted", 1, "Test")) end
		list[side .. " row in place"] = function()
			for _, bucket in pairs(db.mods) do
				if type(bucket[1]) == "table" and type(bucket[1].value) == "number" then return set(bucket[1], "value", bucket[1].value + 1) end
			end
		end
		list[side .. " tag in place"] = function()
			for _, bucket in pairs(db.mods) do
				for _, row in ipairs(bucket) do
					if row[1] and row[1].type == "Condition" and row[1].var then return set(row[1], "var", "Planted") end
				end
			end
			error("no tag")
		end
		list[side .. " row replaced by a copy"] = function()
			for name, bucket in pairs(db.mods) do
				if bucket[1] then
					local new = shallow(bucket)
					new[1] = shallow(new[1])
					return set(db.mods, name, new)
				end
			end
		end
		list[side .. " order of rows"] = function()
			for name, bucket in pairs(db.mods) do
				if bucket[2] and bucket[1] ~= bucket[2] then
					local new = shallow(bucket)
					new[1], new[2] = new[2], new[1]
					return set(db.mods, name, new)
				end
			end
		end
	end
	list["row of the last skill"] = function() addTo(skills[#skills], mod("BASE", "Planted", 1, "Test")) end
	list["row of a skill removed"] = function()
		-- Most of a skill's modifiers are in the parent of its list.
		local list = skills[1].parent
		set(list, #list, nil)
	end
	list["cfg of the last skill"] = function()
		local all = env.player.activeSkillList
		set(all[#all].skillCfg, "skillPart", 99)
	end
	return list
end
local function runSelfTests(env)
	-- All rows that the exposure can add
	makeCase({ enemy = { { "BASE", FIRE, 20, "Test" }, { "BASE", COLD, 21, "Test" } } }, env)
	local build = assert(D.capture(env))
	local state, added, other, raised = refer(env)
	assert(not other and not raised)
	local function fresh() return (run(state, build)) end
	assert(not rowsDiff(env, fresh(), added))
	for i, wrong in ipairs(WRONG) do
		local rows = fresh()
		if wrong(rows, env) == "none" then rows = {} end
		expect(rowsDiff(env, rows, added), "a wrong row passes: " .. i)
	end
	takeBack()
	for what, change in pairs(changes(env)) do
		local mark = #undo
		-- A new key may move the others. The second time it finds its place.
		change()
		takeBack()
		local state = enter(env)
		change()
		local _, other = leave(state)
		takeBack()
		expect(other, "a change passes: " .. what)
		local _, other = leave(state)
		expect(not other, "a change was not taken back: " .. what .. " " .. tostring(other))
	end
	local state = enter(env)
	local pack = shallow(state.pack.handle.arena)
	pack.rows = setmetatable({ n = pack.rows.n + 1 }, { __index = pack.rows })
	expect(packDiff(state.pack, { bytes = state.pack.bytes, handle = { arena = pack } }), "another number of rows passes")
	expect(packDiff(state.pack, { bytes = state.pack.bytes .. " ", handle = state.pack.handle }), "other bytes pass")
end
-- Every number and text that Rust returned for one candidate, changed on the way that a candidate takes
local function selfTestRoute(env)
	local kept, keptRows = results, baseRows
	local function count()
		results = { sets = {}, refused = {} }
		local before = records[env]
		local state = enter(env)
		reference(env, env.modDB, env.enemyDB)
		local added, back = takeAdded(state)
		entered(env)
		local own = records[env]
		if own then
			back()
			exposed(env, own)
			takeAdded(state)
		end
		records[env] = before
		return results
	end
	local r = count()
	assert(not r.differs and r.sets[set_].equal == 1, "self-test: the candidate is not equal: " .. tostring(r.first))
	local total = 0
	plant = function(rows) total = #rows end
	count()
	for i = 1, total do
		for _, field in ipairs({ "value", "source" }) do
			plant = function(rows)
				local row = rows[i].mod
				if field == "value" then row.value = type(row.value) == "number" and row.value * (1 + 2 ^ -52) or false
				else row.source = (row.source or "") .. "x" end
			end
			local r = count()
			expect(r.differs == 1 and r.sets[set_].equal == 0 and r.first, ("a wrong %s of row %d is not counted"):format(field, i))
		end
	end
	plant, results, baseRows = nil, kept, keptRows
end

local function runMade(env, visit)
	for _, case in ipairs(CASES) do
		local sources = makeCase(case, env)
		local build, why = D.capture(env)
		assert(build, why)
		local state, added, other, raised = refer(env)
		assert(not other, tostring(other))
		assert((raised and true or nil) == case.raises, case[1] .. ": " .. (raised or "does not raise"))
		local wrong = not raised and described(case, added, sources)
		assert(not wrong, case[1] .. ": " .. tostring(wrong))
		visit(case[1], function() return judgeMade(state, added, raised, build) end, raised)
		takeBack()
	end
	for _, case in ipairs(GATES) do
		local build, behind = gateCase(case, env)
		visit("gate " .. case[1], function()
			local through = gate(build)
			if through == (behind or false) then return through and "Rust gets past the gate" or "Rust refuses" end
		end)
		made.gates = made.gates + 1
		takeBack()
	end
end
local function uncovered()
	local list = {}
	-- By text, because getSkillExposureEffect is a function of its own. A line that only closes something
	-- or goes on with a condition is not one that LuaJIT reports.
	for number = first, last do
		local line = lines[number]:match("^%s*(.-)%s*$")
		local code = line ~= "" and line ~= "end" and line ~= "else" and not line:match("^%-%-") and not line:match("^or ") and not line:match("^local function")
		if code and not covered[number] then list[#list + 1] = number end
	end
	return list
end

firstCall = function(env)
	firstCall = nil
	if faults > 0 then
		local found = {}
		runMade(env, function(name, judge)
			local plain = judge()
			assert(not plain, ("without a fault, %s: %s"):format(name, tostring(plain)))
			for fault = 1, faults do
				if not found[fault] then
					lib.pob_exposure_shadow_fault(fault)
					local diff = judge()
					if diff then found[fault] = name .. ": " .. diff end
				end
			end
			lib.pob_exposure_shadow_fault(0)
		end)
		for fault = 1, faults do log("fault\t%d\t%s", fault, found[fault] or "") end
		error("the faults ran", 0)
	end
	if faults == 0 then
		runSelfTests(env)
		runMade(env, function(name, judge, raised)
			local diff = judge()
			assert(not diff, ("made state %s: %s"):format(name, tostring(diff)))
			made.equal = made.equal + (raised and 0 or 1)
			made.raised = made.raised + (raised and 1 or 0)
		end)
		selfTestRoute(env)
	elseif faults == -1 then
		plant = function(rows)
			if set_ == "base" then return end
			for _, row in ipairs(rows) do
				if type(row.mod.value) == "number" then
					row.mod.value = row.mod.value * (1 + 2 ^ -52)
					plant = nil
					return
				end
			end
		end
	end
end

local index
for i, entry in ipairs(data.powerStatList) do if entry.stat == stat then index = i end end
local ok, calculate = pcall(init, xml, -assert(index, stat))
if faults > 0 then
	assert(out[#out] and out[#out]:find("^fault\t" .. faults .. "\t"), calculate)
	return table.concat(out, "\n")
end
assert(ok, calculate)
local function candidate(name, id)
	set_, label = name, type(id) == "number" and id or "path"
	calculate(id)
end
-- As in shadow_overlay.lua
local add, remove, paths, named = {}, {}, {}, {}
for id, node in pairs(build.spec.nodes) do
	if id > 0 and node.modKey ~= "" then
		if node.alloc then remove[#remove + 1] = id
		elseif node.path and node.pathDist < 9 then
			add[#add + 1] = id
			if node.pathDist > 1 and not node.ascendancyName then paths[#paths + 1] = id end
		end
		-- Every other node with a modifier that the exposure reads, at any distance
		if not node.alloc then
			for _, mod in ipairs(node.modList or {}) do
				local inner = type(mod.value) == "table" and mod.value.mod
				if mod.name:find("Exposure") or inner and inner.name:find("Exposure") then
					named[#named + 1] = id
					break
				end
			end
		end
	end
end
for _, list in ipairs({ add, remove, paths, named }) do table.sort(list) end
for i = 1, math.min(limit, #add) do candidate("add", add[i]) end
for i = 1, math.min(limit, #remove) do candidate("remove", -remove[i]) end
for _, id in ipairs(named) do candidate("named", id) end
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
	candidate("path", ffi.string(packed, ffi.sizeof(packed)))
end

for key, counts in pairs(results.sets) do
	log("set\t%s\t%d\t%d\t%d\t%d\t%d\t%d\t%d", key, counts.calls, counts.equal, counts.rows, counts.changed, counts.offence, counts.gate, counts.skipped or 0)
end
for why, count in pairs(results.refused) do log("refused\t%s\t%d", why, count) end
log("differs\t%d\t%s", results.differs or 0, results.first or "")
log("made\t%d\t%d\t%d", made.equal, made.raised, made.gates)
log("candidates\t%d\t%d\t%d\t%d", math.min(limit, #add), math.min(limit, #remove), math.min(limit, #paths), #named)
log("tested\t%d", tested)
log("unreached\t%s", table.concat(faults == 0 and uncovered() or {}, ","))
log("base\t%s", tostring(baseRows))
if repeats > 0 then
	for _, name in ipairs({ "rust", "lua" }) do
		local list = times[name]
		table.sort(list)
		log("time\t%s\t%d\t%.3f\t%.3f\t%.3f", name, #list, list[math.ceil(#list / 2)], list[1], list[#list])
	end
end
return table.concat(out, "\n")
