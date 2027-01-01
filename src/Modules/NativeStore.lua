-- Path of Building
--
-- Module: Native Store
-- Packs live ModDB and ModList tables for native/src/store.rs and returns its
-- query results as the original Lua objects.
--
-- A pack is a snapshot. Later writes to the Lua tables need a new pack or the
-- overlay methods. The cfg, and the modifier given to EvalMod, are read again
-- for every query.
--
-- The overlay covers append, replace, conditions and multipliers. These have no
-- overlay write, so a change to one of them needs a new pack:
--   actor.output, weaponData1 and weaponData2, itemList and the items in it,
--   activeSkillList, minionData, and the player, enemy, parent and minion links
--   ConvertMod, MergeMod, removing a modifier, editing a packed modifier
--   a store's parent or actor
--
local ffi = require("ffi")
local ipairs = ipairs
local pairs = pairs
local type = type
local select = select

ffi.cdef[[
typedef struct PobStore PobStore;
typedef struct { double number; uint32_t kind, id, row, padding; } PobStoreValue;
typedef struct {
	const PobStoreValue *values; size_t count;
	const PobStoreValue *divs; size_t divCount;
	const char *reason; size_t reasonLength;
	uint32_t row, padding;
} PobStoreReply;
int pob_store_load(const uint8_t *, size_t, PobStore **, PobStoreReply *);
int pob_store_apply(PobStore *, const uint8_t *, size_t, PobStoreReply *);
int pob_store_query(PobStore *, const uint8_t *, size_t, PobStoreReply *);
void pob_store_reset(PobStore *);
size_t pob_store_rows(const PobStore *, uint32_t, uint32_t, uint32_t *, size_t);
void pob_store_free(PobStore *);
typedef union { double number; uint32_t words[2]; } PobStoreNumber;
]]

local VERSION = 3
-- MAX_PARENTS in store.rs
local MAX_PARENTS = 8
local NONE = 0xFFFFFFFF
local wordArray = ffi.typeof("uint32_t[?]")
local scratchNumber = ffi.new("PobStoreNumber")
-- Result codes of store.rs
local OK, LUA_ERROR, SOURCE_ERROR, UNSUPPORTED = 0, 1, 2, 3

-- Raised for input that the native store cannot represent. Never a guess.
local Unsupported = { }
Unsupported.__index = Unsupported
local function unsupported(reason)
	error(setmetatable({ reason = reason }, Unsupported), 0)
end
local function isUnsupported(err)
	return getmetatable(err) == Unsupported
end

---------------------------------------------------------------------------
-- Little-endian word buffers

local function newWriter()
	return { buf = wordArray(256), cap = 256, n = 0 }
end

local function reserve(w, count)
	if w.n + count > w.cap then
		local cap = w.cap
		repeat cap = cap * 2 until w.n + count <= cap
		local buf = wordArray(cap)
		ffi.copy(buf, w.buf, w.n * 4)
		w.buf, w.cap = buf, cap
	end
end

local function put(w, word)
	if w.n == w.cap then reserve(w, 1) end
	w.buf[w.n] = word
	w.n = w.n + 1
end

local function putNumber(w, number)
	reserve(w, 2)
	scratchNumber.number = number
	w.buf[w.n], w.buf[w.n + 1] = scratchNumber.words[0], scratchNumber.words[1]
	w.n = w.n + 2
end

local function putWords(w, from)
	reserve(w, from.n)
	ffi.copy(w.buf + w.n, from.buf, from.n * 4)
	w.n = w.n + from.n
end

local function putFlag(w, flag)
	put(w, flag and 1 or 0)
end

-- Starts a message. finish() fills in the length.
local function begin(w, magic)
	w.n = 0
	ffi.copy(w.buf, magic, 4)
	w.n = 1
	put(w, VERSION)
	put(w, 0)
end
local function finish(w)
	w.buf[2] = w.n * 4
	return ffi.cast("const uint8_t *", w.buf), w.n * 4
end

---------------------------------------------------------------------------
-- Index spaces. list is zero-based, like the ids.

local function newSpace()
	return { map = { }, list = { }, n = 0, words = newWriter() }
end

local function add(space, key)
	local id = space.n
	space.map[key], space.list[id], space.n = id, key, id + 1
	return id
end

local function probe(space, key)
	return space.map[key] or add(space, key)
end

local function truncate(space, n)
	for id = n, space.n - 1 do
		space.map[space.list[id]], space.list[id] = nil, nil
	end
	space.n = n
end

-- Order of struct Counts
local countedSpaces = { "strings", "refs", "rows", "stores", "actors", "items", "links",
	"conditions", "stats", "skillTypes", "gemTags", "baseFlags", "searches" }

local function putCounts(a, w)
	for _, name in ipairs(countedSpaces) do
		put(w, a[name].n)
	end
end

local function sym(a, text)
	local id = a.strings.map[text]
	if id then return id end
	local w, len = a.strings.words, #text
	put(w, len)
	-- The same conversion that Lua arithmetic applies to a string operand
	local number = tonumber(text)
	putFlag(w, number)
	if number then putNumber(w, number) end
	local words = math.ceil(len / 4)
	if words > 0 then
		reserve(w, words)
		w.buf[w.n + words - 1] = 0
		ffi.copy(w.buf + w.n, text, len)
		w.n = w.n + words
	end
	return add(a.strings, text)
end

-- Any Lua object that is returned by identity
local function ref(a, object)
	return a.refs.map[object] or add(a.refs, object)
end

local function putValue(a, w, value)
	local kind = type(value)
	if value == nil then
		put(w, 0)
	elseif kind == "boolean" then
		put(w, value and 2 or 1)
	elseif kind == "number" then
		put(w, 3)
		putNumber(w, value)
	elseif kind == "string" then
		put(w, 4)
		put(w, sym(a, value))
	elseif kind == "cdata" then
		unsupported("cdata value")
	else
		put(w, 5)
		put(w, ref(a, value))
	end
end

local function putMask(w, mask)
	if type(mask) ~= "number" or mask % 1 ~= 0 or math.abs(mask) >= 2^53 then
		unsupported("mask is not a 53-bit integer")
	end
	putNumber(w, mask)
end
local function putMaybeMask(w, mask)
	putFlag(w, mask)
	if mask then putMask(w, mask) end
end

-- For a tag. Nil is absent, but false raises when it is read.
local function putTagMask(w, mask)
	if mask == false then return put(w, 2) end
	putMaybeMask(w, mask)
end

-- A falsy field reads as absent. Anything else has to be a table.
local function optionalTable(value, what)
	if value and type(value) ~= "table" then unsupported(what .. " is not a table") end
	return value or nil
end

-- Contents of a table as indexing sees them, through __index tables.
local function flatten(t, what)
	local meta = getmetatable(t)
	if not meta or meta.__index == nil then return t end
	local out, seen = { }, { }
	while t ~= nil do
		if type(t) ~= "table" then unsupported(what .. " has an __index function") end
		if seen[t] then unsupported(what .. " has a cyclic __index chain") end
		seen[t] = true
		for k, v in pairs(t) do
			if out[k] == nil then out[k] = v end
		end
		meta = getmetatable(t)
		t = meta and meta.__index
	end
	return out
end

-- String keys only. Every lookup the kernel makes uses a string key.
local function putMap(a, w, t, what, prefix)
	t = optionalTable(t, what)
	putFlag(w, t)
	if not t then return end
	local at, n = w.n, 0
	put(w, 0)
	for k, v in pairs(flatten(t, what)) do
		if type(k) == "string" and (not prefix or k:sub(1, #prefix) == prefix) then
			put(w, sym(a, k))
			putValue(a, w, v)
			n = n + 1
		end
	end
	w.buf[at] = n
end

---------------------------------------------------------------------------
-- Tags

local bits = { { "neg", 1 }, { "upper", 2 }, { "equals", 4 }, { "invert", 8 }, { "limitTotal", 16 }, { "limitNegTotal", 32 },
	{ "floor", 64 }, { "partialMatch", 128 }, { "summonSkill", 256 }, { "includeTransfigured", 512 }, { "allSlots", 1024 },
	{ "bothSlots", 2048 }, { "excludeSelf", 4096 }, { "slotType", 16384 } }
local GLOBAL = 8192

-- The list field wins over the single field. The iterator is upstream's, so a
-- list keeps the order in which EvalMod visits it. write gets a, w, a value and
-- extra: LuaJIT does not compile code that makes a function for each tag.
local function putOneOrMany(a, w, many, iterate, one, write, extra)
	if not many then
		put(w, NONE)
		write(a, w, one, extra)
		return
	end
	if type(many) ~= "table" then unsupported("tag list is not a table") end
	local at, n = w.n, 0
	put(w, 0)
	for _, value in iterate(many) do
		write(a, w, value, extra)
		n = n + 1
	end
	w.buf[at] = n
end

local function putVar(a, w, prefix, var, conditions)
	if not var then
		put(w, 0)
	elseif type(var) ~= "string" then
		put(w, 2)
	else
		put(w, 1)
		put(w, sym(a, var))
		put(w, sym(a, prefix .. var))
		put(w, conditions and sym(a, "Added" .. var) or NONE)
		put(w, conditions and probe(conditions, var) or NONE)
	end
end
local function putMultiplier(a, w, var)
	putVar(a, w, "Multiplier:", var)
end
local function putCondition(a, w, var)
	putVar(a, w, "Condition:", var, a.conditions)
end

local function putStat(a, w, stat, stats)
	if not stat then
		put(w, 0)
	elseif type(stat) ~= "string" then
		put(w, 2)
	else
		put(w, 1)
		put(w, sym(a, stat))
		put(w, stats and probe(stats, stat) or NONE)
	end
end

local function putTagStat(a, w, stat)
	putStat(a, w, stat, a.stats)
end
local function putNothing(a, w)
	put(w, 0)
end

local function putActor(a, w, name)
	putFlag(w, name)
	if not name then return end
	if type(name) ~= "string" then unsupported("actor name is not a string") end
	put(w, sym(a, name))
	-- Links are resolved while packing. The kernel reports one that is new.
	put(w, a.links.map[name] or (a.sealed and NONE) or add(a.links, name))
end

local function putScale(a, w, tag, factor, factorVar, isMultiplier)
	putActor(a, w, tag.actor)
	putActor(a, w, isMultiplier and tag.limitActor)
	if isMultiplier then
		putOneOrMany(a, w, tag.varList, pairs, tag.var, putMultiplier)
		putOneOrMany(a, w, nil, nil, nil, putNothing)
	else
		putOneOrMany(a, w, nil, nil, nil, putNothing)
		putOneOrMany(a, w, tag.statList, ipairs, tag.stat, putTagStat)
	end
	putValue(a, w, factor)
	putMultiplier(a, w, factorVar)
	putValue(a, w, tag.limit)
	putMultiplier(a, w, tag.limitVar)
	putValue(a, w, tag.base)
	put(w, probe(a.tags, tag))
end

local function upperFirst(first, rest)
	return first:upper() .. rest
end
-- The slot names EvalMod derives from tag.itemSlot
local function itemSlots(itemSlot)
	local slot = itemSlot:lower():gsub("(%l)(%w*)", upperFirst):gsub("^%s*(.-)%s*$", "%1")
	return slot, slot .. " 1", slot .. " 2", (slot:gsub("%d$", { ["1"] = "2", ["2"] = "1" }))
end

-- A name without lower() raises when it is compared.
local function lower(name)
	return type(name) == "string" and name:lower() or name
end

local function putSkillName(a, w, name, includeTransfigured)
	putValue(a, w, lower(name))
	putValue(a, w, includeTransfigured and calcLib.getGameIdFromGemName(name, true))
end
local function putSkillType(a, w, skillType)
	put(w, skillType ~= nil and probe(a.skillTypes, skillType) or NONE)
end
local function putGemTag(a, w, gemTag)
	put(w, type(gemTag) == "string" and probe(a.gemTags, gemTag:lower()) or NONE)
end

local gemTypeTags = { "fire", "cold", "lightning", "area", "trap", "mine", "grants_active_skill", "support", "vaal" }

local tagWriters = {
	Multiplier = { 1, function(a, w, tag) putScale(a, w, tag, tag.div, tag.divVar, true) end },
	MultiplierThreshold = { 2, function(a, w, tag)
		putActor(a, w, tag.actor)
		putActor(a, w, tag.thresholdActor)
		putOneOrMany(a, w, tag.varList, pairs, tag.var, putMultiplier)
		putValue(a, w, tag.threshold)
		putMultiplier(a, w, tag.thresholdVar)
	end },
	PerStat = { 3, function(a, w, tag) putScale(a, w, tag, tag.div, tag.divVar) end },
	PercentStat = { 4, function(a, w, tag) putScale(a, w, tag, tag.percent, tag.percentVar) end },
	StatThreshold = { 5, function(a, w, tag)
		putOneOrMany(a, w, tag.statList, ipairs, tag.stat, putTagStat)
		putValue(a, w, tag.threshold)
		putStat(a, w, tag.thresholdStat, a.stats)
		putValue(a, w, tag.thresholdPercent)
		putMultiplier(a, w, tag.thresholdPercentVar)
	end },
	DistanceRamp = { 6, function(a, w, tag)
		if type(tag.ramp) ~= "table" then unsupported("ramp is not a table") end
		put(w, #tag.ramp)
		for i = 1, #tag.ramp do
			if type(tag.ramp[i]) ~= "table" then unsupported("ramp point is not a table") end
			putValue(a, w, tag.ramp[i][1])
			putValue(a, w, tag.ramp[i][2])
		end
	end },
	Limit = { 7, function(a, w, tag)
		putValue(a, w, tag.limit)
		putMultiplier(a, w, tag.limitVar)
	end },
	Condition = { 8, function(a, w, tag)
		putOneOrMany(a, w, tag.varList, pairs, tag.var, putCondition)
	end },
	ActorCondition = { 9, function(a, w, tag)
		putActor(a, w, tag.actor)
		putOneOrMany(a, w, tag.varList, pairs, tag.var, putCondition)
	end },
	ItemCondition = { 10, function(a, w, tag)
		local search = tag.searchCond or nil
		if search and type(search) ~= "string" then unsupported("searchCond is not a string") end
		if tag.neg and tag.neg ~= true then unsupported("ItemCondition neg is not a boolean") end
		local named = type(tag.itemSlot) == "string"
		local slot, slot1, slot2, swapped
		putFlag(w, named)
		if named then
			slot, slot1, slot2, swapped = itemSlots(tag.itemSlot)
			put(w, sym(a, slot))
			put(w, sym(a, slot1))
			put(w, sym(a, slot2))
			put(w, sym(a, swapped))
			a.itemTags[#a.itemTags + 1] = { search = search, all = tag.allSlots, both = tag.bothSlots,
				slot = slot, slot1 = slot1, slot2 = slot2, swapped = swapped }
		end
		put(w, search and sym(a, search) or NONE)
		put(w, named and search and probe(a.searches, search .. "\0" .. slot) or NONE)
		putValue(a, w, tag.rarityCond)
		putValue(a, w, tag.corruptedCond)
	end },
	SocketedIn = { 11, function(a, w, tag)
		putValue(a, w, tag.slotName)
		putFlag(w, tag.keyword)
		if tag.keyword then
			if type(tag.keyword) ~= "string" then unsupported("keyword is not a string") end
			put(w, sym(a, tag.keyword))
			for _, name in ipairs(gemTypeTags) do
				put(w, probe(a.gemTags, name))
			end
			put(w, probe(a.gemTags, tag.keyword))
		end
		putValue(a, w, tag.socketColor)
		local sockets = tag.sockets
		if not sockets then
			put(w, 0)
		elseif sockets == "all" then
			put(w, 1)
		elseif type(sockets) == "table" then
			put(w, 2)
			putOneOrMany(a, w, sockets, ipairs, nil, putValue)
		elseif type(sockets) == "number" then
			put(w, 3)
			putNumber(w, sockets)
		else
			put(w, 4)
		end
	end },
	SkillName = { 12, function(a, w, tag)
		if tag.includeTransfigured then a.gameIds = true end
		putOneOrMany(a, w, tag.skillNameList, pairs, tag.skillName, putSkillName, tag.includeTransfigured)
	end },
	SkillId = { 13, function(a, w, tag) putValue(a, w, tag.skillId) end },
	SkillPart = { 14, function(a, w, tag)
		putOneOrMany(a, w, tag.skillPartList, ipairs, tag.skillPart, putValue)
	end },
	SkillType = { 15, function(a, w, tag)
		putOneOrMany(a, w, tag.skillTypeList, pairs, tag.skillType, putSkillType)
	end },
	GemTag = { 16, function(a, w, tag)
		putOneOrMany(a, w, tag.gemTagList, pairs, tag.gemTag, putGemTag)
	end },
	BaseFlag = { 17, function(a, w, tag)
		put(w, tag.baseFlag ~= nil and probe(a.baseFlags, tag.baseFlag) or NONE)
	end },
	SlotName = { 18, function(a, w, tag)
		putOneOrMany(a, w, tag.slotNameList, ipairs, tag.slotName, putValue)
	end },
	ModFlagOr = { 19, function(a, w, tag) putTagMask(w, tag.modFlags) end },
	KeywordFlagAnd = { 20, function(a, w, tag) putTagMask(w, tag.keywordFlags) end },
	MonsterTag = { 21, function(a, w, tag)
		putOneOrMany(a, w, tag.monsterTagList, pairs, tag.monsterTag, putValue)
	end },
}
local scalingTags = { Multiplier = true, PerStat = true, PercentStat = true }

local function putTag(a, w, tag)
	if type(tag) ~= "table" then unsupported("tag is not a table") end
	local writer = tagWriters[tag.type]
	put(w, writer and writer[1] or 0)
	local flags = 0
	for i = 1, #bits do
		if tag[bits[i][1]] then flags = flags + bits[i][2] end
	end
	local global = tag.globalLimit and tag.globalLimitKey
	put(w, flags + (global and GLOBAL or 0))
	if global then
		putValue(a, w, tag.globalLimit)
		putValue(a, w, tag.globalLimitKey)
	end
	if writer then writer[2](a, w, tag) end
end

---------------------------------------------------------------------------
-- Modifiers

local ROW_UNSUPPORTED, ROW_NO_FLAGS, ROW_NO_KEYWORDS, ROW_TAG_HOLE = 1, 2, 4, 8
local ROW_FALSE_FLAGS, ROW_FALSE_KEYWORDS = 16, 32

local function maskBits(mask, absent, isFalse)
	return mask == nil and absent or mask == false and isFalse or 0
end

-- A scaling tag on a table value replaces value.mod.value or value.value in a
-- raw copy. Arithmetic raises on every other type, just as it does on nil.
local function innerNumber(value)
	if type(value) ~= "table" then return end
	local mod, inner = rawget(value, "mod"), nil
	if type(mod) == "table" then
		inner = rawget(mod, "value")
	elseif not mod then
		inner = rawget(value, "value")
	end
	return (type(inner) == "number" or type(inner) == "string") and inner or nil
end

-- copyTable never returns from a cyclic payload.
local function checkCopyable(t, depth)
	if depth > 100 then unsupported("payload is cyclic or too deep") end
	for _, v in pairs(t) do
		if type(v) == "table" then checkCopyable(v, depth + 1) end
	end
end

-- Runs write and undoes its words if it meets unsupported input. Other errors
-- are bugs and propagate.
local function attempt(w, write, ...)
	local start = w.n
	local ok, err = pcall(write, ...)
	if ok then return true end
	if not isUnsupported(err) then error(err, 0) end
	w.n = start
	return false
end

local function putRowBody(a, w, mod)
	if getmetatable(mod) ~= nil then unsupported("modifier has a metatable") end
	local scaled, tags = false, 0
	for i, tag in ipairs(mod) do
		tags = i
		scaled = scaled or type(tag) == "table" and scalingTags[tag.type]
	end
	if scaled and type(mod.value) == "table" then checkCopyable(mod.value, 1) end
	put(w, maskBits(mod.flags, ROW_NO_FLAGS, ROW_FALSE_FLAGS) + maskBits(mod.keywordFlags, ROW_NO_KEYWORDS, ROW_FALSE_KEYWORDS)
		+ (#mod > tags and ROW_TAG_HOLE or 0))
	putValue(a, w, mod.value)
	putValue(a, w, innerNumber(mod.value))
	putMask(w, mod.flags or 0)
	putMask(w, mod.keywordFlags or 0)
	if mod.source ~= nil and type(mod.source) ~= "string" then unsupported("source is not a string") end
	put(w, mod.source and sym(a, mod.source) or NONE)
	local precision = mod.type == "MORE" and data.highPrecisionMods[mod.name]
	precision = precision and precision[mod.type]
	if precision and (precision % 1 ~= 0 or precision < 0 or precision > 22) then
		unsupported("precision is not a small integer")
	end
	put(w, precision or NONE)
	put(w, tags)
	for i = 1, tags do
		if not attempt(w, putTag, a, w, mod[i]) then
			put(w, 22)
			put(w, 0)
		end
	end
end

local function packRow(a, mod)
	if type(mod) ~= "table" or type(mod.name) ~= "string" or type(mod.type) ~= "string" then
		unsupported("modifier without a name or type")
	end
	-- Only the snapshot shares rows. A modifier given later may have been edited.
	local id = not a.sealed and a.rows.map[mod]
	if id then return id end
	local w = a.rows.words
	put(w, sym(a, mod.name))
	put(w, sym(a, mod.type))
	if not attempt(w, putRowBody, a, w, mod) then
		put(w, ROW_UNSUPPORTED)
		put(w, 0)
		put(w, 0)
		putNumber(w, 0)
		putNumber(w, 0)
		put(w, NONE)
		put(w, NONE)
		put(w, 0)
	end
	return add(a.rows, mod)
end

---------------------------------------------------------------------------
-- Stores and actors

local function packStore(a, store)
	local class = type(store) == "table" and getmetatable(store)
	local name = class and class._className
	if name ~= "ModDB" and name ~= "ModList" then unsupported("store is not a ModDB or ModList") end
	return probe(a.stores, store), name == "ModList"
end

local function putBucket(a, w, mods)
	put(w, #mods)
	for i = 1, #mods do
		put(w, packRow(a, mods[i]))
	end
end

local function putStore(a, w, store)
	local _, isList = packStore(a, store)
	putFlag(w, isList)
	local parent = store.parent
	for _ = 1, MAX_PARENTS do parent = parent and parent.parent end
	if parent then unsupported("parent chain is cyclic or too long") end
	put(w, store.parent and packStore(a, store.parent) or NONE)
	local actor = optionalTable(store.actor, "actor")
	put(w, actor and probe(a.actors, actor) or NONE)
	putMap(a, w, store.conditions, "conditions")
	putMap(a, w, store.multipliers, "multipliers")
	if isList then
		return putBucket(a, w, store)
	end
	local at, n = w.n, 0
	put(w, 0)
	if type(store.mods) ~= "table" then unsupported("ModDB without mods") end
	for name, mods in pairs(flatten(store.mods, "mods")) do
		if type(name) == "string" and #mods > 0 then
			put(w, sym(a, name))
			putBucket(a, w, mods)
			n = n + 1
		end
	end
	w.buf[at] = n
end

-- Adds every store and actor that a tag can reach. A new store can bring tags
-- with new actor names, so repeat until nothing changes.
local function packGraph(a, w)
	local nextStore, resolved = 0, { }
	repeat
		local done = true
		while nextStore < a.stores.n do
			putStore(a, w, a.stores.list[nextStore])
			nextStore = nextStore + 1
		end
		local i = 0
		while i < a.actors.n do
			local actor = a.actors.list[i]
			if actor.modDB then packStore(a, actor.modDB) end
			for j = resolved[i] or 0, a.links.n - 1 do
				local linked = optionalTable(actor[a.links.list[j]], "linked actor")
				if linked then probe(a.actors, linked) end
				done = false
			end
			resolved[i] = a.links.n
			i = i + 1
		end
	until done and nextStore == a.stores.n
end

local function readManaSkill(skill)
	if skill.skillTypes[SkillType.Aura] and not skill.activeEffect.statSet.skillFlags.disable and skill.buffList and skill.buffList[1] then
		return true, skill.buffList[1].name
	end
end
local function readLifeSkill(skill)
	return skill.skillTypes[SkillType.HasReservation] and not skill.skillFlags.disable and skill.buffList and skill.buffList[1]
end
local function putSkill(a, w, skill)
	local ok, found, name = pcall(readManaSkill, skill)
	put(w, not ok and 2 or found and 1 or 0)
	putValue(a, w, name)
	local skillData = ok and found and skill.skillData
	putFlag(w, skillData)
	if skillData then putValue(a, w, skillData.ManaReservedBase) end
	ok, found = pcall(readLifeSkill, skill)
	put(w, not ok and 2 or found and 1 or 0)
end

local function putActorData(a, w, actor)
	put(w, actor.modDB and a.stores.map[actor.modDB] or NONE)
	for i = 0, a.links.n - 1 do
		local linked = actor[a.links.list[i]]
		put(w, linked and a.actors.map[linked] or NONE)
	end
	putMap(a, w, actor.output, "output")
	local one, two = actor.weaponData1, actor.weaponData2
	local allOneHand = one and one.countsAsAll1H and one or two and two.countsAsAll1H and two
	putMap(a, w, allOneHand, "weaponData", "Added")
	if #a.itemTags == 0 then
		put(w, 0)
	elseif not optionalTable(actor.itemList, "itemList") then
		put(w, 1)
	else
		put(w, 2)
		local at, n = w.n, 0
		put(w, 0)
		for slot, item in pairs(actor.itemList) do
			if type(slot) ~= "string" or type(item) ~= "table" then unsupported("itemList entry") end
			put(w, sym(a, slot))
			put(w, probe(a.items, item))
			n = n + 1
		end
		w.buf[at] = n
	end
	local monsterTags = optionalTable(actor.minionData and actor.minionData.monsterTags, "monsterTags")
	putFlag(w, monsterTags)
	if monsterTags then
		putOneOrMany(a, w, monsterTags, pairs, nil, putValue)
	end
	local skills = optionalTable(actor.activeSkillList, "activeSkillList")
	putFlag(w, skills)
	if skills then
		putOneOrMany(a, w, skills, ipairs, nil, putSkill)
	end
end

local function putItem(a, w, item)
	putValue(a, w, item.name)
	putValue(a, w, item.type)
	putValue(a, w, item.rarity)
	putValue(a, w, item.corrupted)
end

-- Item lines are matched with Lua patterns, so the result is an input.
local function findInItem(item, search, slot)
	return item:FindModifierSubstring(search:lower(), slot:lower())
end
local function putSearch(w, item, search, slot)
	local ok, found = pcall(findInItem, item, search, slot)
	put(w, not ok and 2 or found and 1 or 0)
end

local function putSearches(a, w)
	local at, n, seen = w.n, 0, { }
	put(w, 0)
	local function search(text, item, slot)
		if not item then return end
		local id = a.items.map[item]
		local key = text .. "\0" .. id .. "\0" .. slot
		if seen[key] then return end
		seen[key] = true
		put(w, sym(a, text))
		put(w, id)
		put(w, sym(a, slot))
		putSearch(w, item, text, slot)
		n = n + 1
	end
	for i = 0, a.actors.n - 1 do
		local items = a.actors.list[i].itemList
		for _, tag in ipairs(items and a.itemTags or { }) do
			if not tag.search then
				-- Nothing to look up
			elseif tag.all then
				for slot, item in pairs(items) do search(tag.search, item, slot) end
			elseif tag.both then
				-- Kalandra's Touch reads as the item in the opposite slot.
				for _, item in pairs({ items[tag.slot1] or false, items[tag.slot2] or false }) do
					search(tag.search, item, tag.slot1)
					search(tag.search, item, tag.slot2)
				end
			else
				search(tag.search, items[tag.slot], tag.slot)
				search(tag.search, items[tag.swapped], tag.slot)
			end
		end
	end
	w.buf[at] = n
end

---------------------------------------------------------------------------
-- Queries

local methods = { Sum = 0, More = 1, Flag = 2, Override = 3, List = 4, Tabulate = 5, Max = 6, HasMod = 7,
	SumPositiveValues = 8, SumNegativeValues = 9, GetCondition = 10, GetMultiplier = 11, GetStat = 12,
	EvalMod = 13, Combine = 14 }
local typed = { Sum = true, Tabulate = true, HasMod = true, SumPositiveValues = true, SumNegativeValues = true, Combine = true }
local named = { GetCondition = true, GetMultiplier = true, GetStat = true, EvalMod = true }

-- One value per probe, read through normal indexing so __index chains work.
local function putProbes(a, w, t, space, what)
	t = optionalTable(t, what)
	putFlag(w, t)
	if t then
		for i = 0, space.n - 1 do putValue(a, w, t[space.list[i]]) end
	end
end
-- The same, plus the variable that the query itself names
local function putRooted(a, w, t, root, space, what)
	t = optionalTable(t, what)
	putFlag(w, t)
	if not t then return end
	local value
	if root then value = t[root] end
	putValue(a, w, value)
	for i = 0, space.n - 1 do putValue(a, w, t[space.list[i]]) end
end

local scalarFields = { "skillDist", "actor", "slotName", "skillPart", "socketColor", "socketNum",
	"strengthGems", "dexterityGems", "intelligenceGems" }

local CFG_NIL, CFG_FIELDS, CFG_FALSE, CFG_RAISES = 0, 1, 2, 3
-- Upstream accepts any cfg until it reads a field. A string has fields, those
-- of the string library.
local function cfgKind(cfg)
	local kind = type(cfg)
	if kind == "cdata" then unsupported("cfg is cdata") end
	if kind == "table" or kind == "string" then return CFG_FIELDS end
	if cfg == nil then return CFG_NIL end
	if cfg == false then return CFG_FALSE end
	return pcall(function() return cfg.flags end) and CFG_FIELDS or CFG_RAISES
end

-- base: a cfg of the pack itself, with every condition and not only those of packed tags
local function putCfg(a, w, cfg, condition, stat, base)
	local kind = cfgKind(cfg)
	put(w, kind)
	if kind ~= CFG_FIELDS then return end
	putMaybeMask(w, cfg.flags)
	putMaybeMask(w, cfg.keywordFlags)
	putValue(a, w, cfg.source)
	putFlag(w, cfg.ignoreSourceInCheckConditions)
	if base then
		if cfg.skillStats then unsupported("cfg.skillStats is set before the calculation") end
		putMap(a, w, cfg.overrideCond, "overrideCond")
		putMap(a, w, cfg.skillCond, "skillCond")
		putFlag(w)
	else
		putRooted(a, w, cfg.overrideCond, condition, a.conditions, "overrideCond")
		putRooted(a, w, cfg.skillCond, nil, a.conditions, "skillCond")
		putRooted(a, w, cfg.skillStats, stat, a.stats, "skillStats")
	end
	putValue(a, w, cfg.skillName)
	putValue(a, w, lower(cfg.skillName))
	putValue(a, w, lower(cfg.summonSkillName))
	putValue(a, w, a.gameIds and calcLib.getGameIdFromGemName(cfg.skillName, true))
	putValue(a, w, a.gameIds and calcLib.getGameIdFromGemName(cfg.summonSkillName, true))
	for _, field in ipairs(scalarFields) do
		putValue(a, w, cfg[field])
	end
	local effect = optionalTable(cfg.skillGrantedEffect, "skillGrantedEffect")
	putFlag(w, effect)
	if effect then putValue(a, w, effect.id) end
	putProbes(a, w, cfg.skillTypes, a.skillTypes, "skillTypes")

	local gem = optionalTable(cfg.skillGem, "skillGem")
	local gemEffect = gem and optionalTable(gem.grantedEffect, "grantedEffect")
	local statSets = gemEffect and optionalTable(gemEffect.statSets, "statSets")
	if statSets and statSets[1] then
		if not statSets[1].baseFlags then
			put(w, 2)
		else
			putProbes(a, w, statSets[1].baseFlags, a.baseFlags, "baseFlags")
		end
	else
		putProbes(a, w, cfg.baseFlags, a.baseFlags, "baseFlags")
	end

	putFlag(w, gem)
	if gem then
		local gemData = optionalTable(gem.gemData, "gemData") or gem
		putProbes(a, w, gem.tags, a.gemTags, "gem tags")
		putProbes(a, w, gemData.tags, a.gemTags, "gem tags")
		putValue(a, w, gemData.name)
		putValue(a, w, gem.corrupted)
	end

	local item
	if #a.itemTags > 0 then item = cfg.item end
	putFlag(w, item == false)
	item = optionalTable(item, "cfg.item")
	putFlag(w, item)
	if item then
		putItem(a, w, item)
		for i = 0, a.searches.n - 1 do
			local search, slot = a.searches.list[i]:match("^(.-)%z(.*)$")
			putSearch(w, item, search, slot)
		end
	end
end

-- Everything after the strings of a query message
local function putQuery(a, w, store, method, modType, cfg, count, ...)
	put(w, methods[method])
	put(w, a.stores.map[store])
	local kind = typed[method] and modType or nil
	if kind and type(kind) ~= "string" then unsupported("modType is not a string") end
	put(w, kind and sym(a, kind) or NONE)
	putFlag(w, modType == true)
	local first = ...
	if named[method] then count = 0 end
	put(w, count)
	for i = 1, math.min(count, 8) do
		local name = select(i, ...)
		if name and type(name) ~= "string" then unsupported("modifier name is not a string") end
		put(w, name and sym(a, name) or NONE)
	end
	local condition = method == "GetCondition" and first or nil
	local multiplier = method == "GetMultiplier" and first or nil
	local stat = method == "GetStat" and first or nil
	putVar(a, w, condition and "Condition:" or "Multiplier:", condition or multiplier)
	putStat(a, w, stat)
	-- Its tags can add cfg probes, so it goes before the cfg.
	if method == "EvalMod" and first then packRow(a, first) end
	putCfg(a, w, cfg, condition, stat)
end

---------------------------------------------------------------------------

return function(lib)
	local reply = ffi.new("PobStoreReply")
	local body, message = newWriter(), newWriter()
	local counts = { queries = 0, errors = 0, unsupported = 0 }
	local Handle = { }
	Handle.__index = Handle

	local function reason()
		return ffi.string(reply.reason, reply.reasonLength)
	end
	local function check(code)
		if code ~= OK then error("NativeStore: " .. reason(), 0) end
	end

	-- Spaces that a query or an overlay write can extend
	local growing = { "strings", "refs", "rows", "conditions", "stats", "skillTypes", "gemTags", "baseFlags", "searches", "tags" }
	local function mark(a)
		local marks = { itemTags = #a.itemTags, gameIds = a.gameIds }
		for _, name in ipairs(growing) do marks[name] = a[name].n end
		return marks
	end
	local function rollback(a, marks)
		for _, name in ipairs(growing) do truncate(a[name], marks[name]) end
		for i = #a.itemTags, marks.itemTags + 1, -1 do a.itemTags[i] = nil end
		a.gameIds = marks.gameIds
	end
	local function clearWords(a)
		a.strings.words.n, a.rows.words.n = 0, 0
	end

	local function packAll(a, store, stores, cfgs)
		-- Order of FIXED in store.rs, then of the actor links
		for _, text in ipairs({ "BASE", "INC", "MORE", "OVERRIDE", "FLAG", "LIST", "MAX", "CHANCE", "Mana", "Life" }) do sym(a, text) end
		for _, link in ipairs({ "player", "enemy", "parent", "minion" }) do add(a.links, link) end
		-- Upstream reads both as undefined globals.
		if rawget(_G, "isNameInBuffList") ~= nil or rawget(_G, "nullValue") ~= nil then
			unsupported("isNameInBuffList or nullValue is defined")
		end
		packStore(a, store)
		for _, other in ipairs(stores or { }) do packStore(a, other) end
		local w = newWriter()
		packGraph(a, w)
		for i = 0, a.actors.n - 1 do putActorData(a, w, a.actors.list[i]) end
		for i = 0, a.items.n - 1 do putItem(a, w, a.items.list[i]) end
		putSearches(a, w)
		put(w, cfgs and #cfgs or 0)
		for _, cfg in ipairs(cfgs or { }) do
			if type(cfg) ~= "table" then unsupported("base cfg is not a table") end
			putCfg(a, w, cfg, nil, nil, true)
		end
		begin(message, "PBMS")
		putCounts(a, message)
		putNumber(message, KeywordFlag.MatchAll)
		putWords(message, a.strings.words)
		putWords(message, a.rows.words)
		putWords(message, w)
		local out = ffi.new("PobStore *[1]")
		local data, size = finish(message)
		check(lib.pob_store_load(data, size, out, reply))
		-- The closure keeps lib loaded until this handle has been released.
		return ffi.gc(out[0], function(pointer) lib.pob_store_free(pointer) end)
	end

	local function decode(a, value)
		local kind = value.kind
		if kind == 0 then return nil
		elseif kind == 1 then return false
		elseif kind == 2 then return true
		elseif kind == 3 then return value.number
		elseif kind == 4 then return a.strings.list[value.id]
		elseif kind == 5 then return a.refs.list[value.id]
		end
		local copy = copyTable(a.refs.list[value.id])
		local target = copy.mod or copy
		target.value = value.number
		return copy
	end

	-- Reads the reply before rollback drops the names that only the query used.
	local function readReply(self, code, method, modType)
		local a = self.arena
		-- EvalMod stores an evaluated divVar in the tag, even if it raises later.
		for i = 0, tonumber(reply.divCount) - 1 do
			local div = reply.divs[i]
			a.tags.list[div.row].div = decode(a, div)
		end
		local isList = method == "List" or method == "Tabulate" or method == "Combine" and modType == "LIST"
		if code ~= OK or reply.count == 0 and not isList then return end
		if isList then
			local out = { }
			for i = 0, tonumber(reply.count) - 1 do
				local value = decode(a, reply.values[i])
				out[i + 1] = method == "Tabulate" and { value = value, mod = a.rows.list[reply.values[i].row] } or value
			end
			return out
		end
		return decode(a, reply.values[0])
	end

	local function fail(self, kind, why)
		self.failure = kind == "unsupported" and "unsupported: " .. why or why
		counts[kind] = counts[kind] + 1
		error(kind == "unsupported" and "NativeStore unsupported: " .. why or why, 3)
	end

	local function live(self)
		if not self.pointer and not self.broken then error("NativeStore handle was freed", 3) end
	end

	-- Sends one overlay write. write() appends it to the word buffer.
	local function apply(self, write)
		local a = self.arena
		local marks = mark(a)
		clearWords(a)
		begin(message, "PBMO")
		putCounts(a, message)
		body.n = 0
		put(body, 1)
		local ok, err = pcall(function()
			write(a, body)
			putCounts(a, message)
			putWords(message, a.strings.words)
			putWords(message, a.rows.words)
			putWords(message, body)
			local data, size = finish(message)
			local code = lib.pob_store_apply(self.pointer, data, size, reply)
			if code == UNSUPPORTED then unsupported(reason()) end
			check(code)
		end)
		if not ok then
			rollback(a, marks)
			error(err, 0)
		end
	end

	---@param method string One of the ModStore query names
	---@param modType string? Ignored by methods without a type. True is noMod for GetCondition and GetMultiplier.
	---@param cfg ModCfg?
	---@param ... any Modifier names, or the variable, stat or modifier
	function Handle:query(method, modType, cfg, ...)
		live(self)
		counts.queries = counts.queries + 1
		self.failure = nil
		if self.broken then fail(self, "unsupported", self.broken) end
		if not methods[method] then error("Unknown query method " .. tostring(method), 2) end
		local a, count = self.arena, select("#", ...)
		local marks
		local ok, result = pcall(function(...)
			if method == "EvalMod" and select(2, ...) ~= nil then unsupported("EvalMod with a caller's global limits") end
			marks = mark(a)
			clearWords(a)
			body.n = 0
			putQuery(a, body, self.store, method, modType, cfg, count, ...)
			begin(message, "PBMQ")
			putCounts(a, message)
			putWords(message, a.strings.words)
			putWords(message, a.rows.words)
			putWords(message, body)
			local data, size = finish(message)
			local code = lib.pob_store_query(self.pointer, data, size, reply)
			return { code = code, value = readReply(self, code, method, modType), none = reply.count == 0 }
		end, ...)
		if marks then rollback(a, marks) end
		if not ok then
			if isUnsupported(result) then fail(self, "unsupported", result.reason) end
			error(result, 0)
		end
		local code = result.code
		if code == OK then
			-- Flag, Override and a rejected EvalMod return nothing, not nil.
			if result.value == nil and result.none then return end
			return result.value
		end
		if code == UNSUPPORTED then fail(self, "unsupported", reason()) end
		if code ~= LUA_ERROR and code ~= SOURCE_ERROR then error("NativeStore: " .. reason(), 0) end
		local why = reason()
		if code == SOURCE_ERROR then
			-- Upstream's own message names the modifier.
			local raised, text = pcall(modLib.getSourceType, a.rows.list[reply.row], self.store.actor)
			if not raised then why = text end
		end
		fail(self, "errors", why)
	end

	-- Nil after a successful query or overlay write, otherwise why the last one failed
	function Handle:status()
		return self.failure or self.broken and "unsupported: " .. self.broken or nil
	end

	function Handle:free()
		if self.pointer then
			lib.pob_store_free(ffi.gc(self.pointer, nil))
			self.pointer, self.arena, self.broken = nil, nil, nil
		end
	end

	-- Candidate overlay. Each call changes only the native state, never the Lua
	-- tables. store is any packed store. reset() drops all changes. A write that
	-- the native store cannot represent changes nothing and fails like a query.
	local function overlayWrite(self, code, store, write)
		live(self)
		self.failure = nil
		if self.broken then fail(self, "unsupported", self.broken) end
		local id = self.arena.stores.map[store] or error("Store was not packed", 3)
		local ok, err = pcall(apply, self, function(a, w)
			put(w, code)
			put(w, id)
			write(a, w)
		end)
		if ok then return end
		if isUnsupported(err) then fail(self, "unsupported", err.reason) end
		error(err, 0)
	end
	local function putVariable(a, w, variables, var, value)
		-- Flattened maps cannot reveal an inherited value after deletion.
		if getmetatable(variables) ~= nil then unsupported("overlay requires a plain variable table") end
		if type(var) ~= "string" then unsupported("variable is not a string") end
		put(w, sym(a, var))
		putValue(a, w, value)
	end
	function Handle:append(store, mod)
		overlayWrite(self, 0, store, function(a, w) put(w, packRow(a, mod)) end)
	end
	-- ReplaceMod with an already created modifier
	function Handle:replace(store, mod)
		overlayWrite(self, 1, store, function(a, w) put(w, packRow(a, mod)) end)
	end
	function Handle:setCondition(store, var, value)
		overlayWrite(self, 2, store, function(a, w) putVariable(a, w, store.conditions, var, value) end)
	end
	function Handle:setMultiplier(store, var, value)
		overlayWrite(self, 3, store, function(a, w) putVariable(a, w, store.multipliers, var, value) end)
	end
	function Handle:reset()
		live(self)
		if self.broken then return end
		lib.pob_store_reset(self.pointer)
		rollback(self.arena, self.marks)
	end
	-- The modifiers of a ModList in order, or of one name in any store
	function Handle:rows(store, name)
		live(self)
		if self.broken then fail(self, "unsupported", self.broken) end
		local a, out = self.arena, { }
		local id = a.stores.map[store] or error("Store was not packed", 2)
		local key = name and a.strings.map[name]
		if name and not key then return out end
		local n = tonumber(lib.pob_store_rows(self.pointer, id, key or NONE, nil, 0))
		local ids = wordArray(n)
		lib.pob_store_rows(self.pointer, id, key or NONE, ids, n)
		for i = 1, n do out[i] = a.rows.list[ids[i - 1]] end
		return out
	end

	local api = { counts = counts }

	---@param contextStore ModStore
	---@param stores ModStore[]? Further stores to pack
	---@param cfgs ModCfg[]? For the typed calls, which know them by position
	function api.pack(contextStore, stores, cfgs)
		local a = { itemTags = { } }
		for _, name in ipairs(countedSpaces) do a[name] = newSpace() end
		-- Live tags that receive an evaluated divVar
		a.tags = newSpace()
		local self = setmetatable({ store = contextStore, arena = a }, Handle)
		local ok, result = pcall(packAll, a, contextStore, stores, cfgs)
		if ok then
			self.pointer = result
			a.sealed, self.marks = true, mark(a)
		elseif isUnsupported(result) then
			-- Every query reports this and counts it.
			self.broken = result.reason
		else
			error(result, 0)
		end
		return self
	end

	return api
end
