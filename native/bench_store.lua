-- Differential test of the native modifier store against the pinned Lua classes.
-- Expected results always come from the pinned ModStore, ModDB and ModList text.
local log, lib = ...
local ffi = require("ffi")
main.disableDevAutoSave = true

-- What comes before the names: type and cfg, or cfg. The others take a variable or a modifier first.
local shape = { Sum = "type", Tabulate = "type", HasMod = "type", Combine = "type",
	SumPositiveValues = "type", SumNegativeValues = "type",
	More = "cfg", Flag = "cfg", Override = "cfg", List = "cfg", Max = "cfg",
	GetCondition = "var", GetMultiplier = "var", GetStat = "var", EvalMod = "mod" }

-- Values
local function keyOrder(a, b)
	local ta, tb = type(a), type(b)
	if ta ~= tb then return ta < tb end
	if ta == "number" or ta == "string" then return a < b end
	return tostring(a) < tostring(b)
end
local function sortedKeys(t)
	local keys = {}
	for key in next, t do keys[#keys + 1] = key end
	if #keys > 1 then table.sort(keys, keyOrder) end
	return keys
end
local queryMethods = sortedKeys(shape)
local function scalar(value)
	if type(value) == "number" then
		return value ~= value and "nan" or ("%.17g"):format(value)
	elseif type(value) == "string" then
		return ("%q"):format(value)
	end
	return tostring(value)
end
-- Prints shared and cyclic tables once, as &n{...}, and later as *n. With a limit it abbreviates.
local function describe(value, limit)
	local uses, ids, out, size, nextId = {}, {}, {}, 0, 0
	local function count(v)
		if type(v) ~= "table" then return end
		uses[v] = (uses[v] or 0) + 1
		if uses[v] == 1 then for _, key in ipairs(sortedKeys(v)) do count(v[key]) end end
	end
	if not limit then count(value) end
	local function put(text) out[#out + 1] = text size = size + #text end
	local function write(v, depth)
		if type(v) ~= "table" then return put(scalar(v)) end
		if ids[v] then return put("*"..ids[v]) end
		if limit and (depth > 4 or size > limit) then return put("{..}") end
		if not limit and uses[v] > 1 then
			nextId = nextId + 1
			ids[v] = nextId
			put("&"..nextId)
		end
		put("{")
		local n = 0
		for _, key in ipairs(sortedKeys(v)) do
			if n > 0 then put(", ") end
			n = n + 1
			if key ~= n then put((type(key) == "string" and key or "["..scalar(key).."]").."=") end
			write(rawget(v, key), depth + 1)
		end
		put("}")
	end
	write(value, 0)
	return table.concat(out)
end
-- NaN payloads depend on operand order and compilation, so any NaN equals any other.
local function same(a, b)
	if a ~= a then return b ~= b end
	return rawequal(a, b) and (a ~= 0 or 1 / a == 1 / b)
end

-- Pinned classes. Two hooks in EvalMod record which tags were reached and passed. They do not
-- touch the mod, so the pinned semantics are unchanged.
local trace = { n = 0, tag = {}, pass = {}, div = {} }
local function enter(tag)
	local n = trace.n + 1
	trace.n, trace.tag[n], trace.pass[n], trace.div[n] = n, tag, false, tag.div or false
	return n
end
local function pass(n) trace.pass[n] = true end

local function replaceOnce(text, old, new)
	local from, to = text:find(old, 1, true)
	assert(from and not text:find(old, to + 1, true), "Pinned source no longer has exactly one: "..old)
	return text:sub(1, from - 1)..new..text:sub(to + 1)
end
local pinnedText, pinned = {}, {}
do
	local env = setmetatable({ __enter = enter, __pass = pass, newClass = function(name, parent)
		pinned[name] = {}
		for key, value in pairs(pinned[parent] or {}) do pinned[name][key] = value end
		return pinned[name]
	end }, { __index = _G })
	for _, name in ipairs({ "ModStore", "ModDB", "ModList" }) do
		local text = assert(_G["reference"..name], "Pass the pinned "..name.." source"):gsub("\r\n", "\n")
		pinnedText[name] = text
		if name == "ModStore" then
			text = replaceOnce(text, "\tfor _, tag in ipairs(mod) do", "\tfor _, tag in ipairs(mod) do local __n = __enter(tag)")
			text = replaceOnce(text, "\tend\n\n\t-- Apply global limits", "\t__pass(__n) end\n\n\t-- Apply global limits")
		end
		setfenv(assert(loadstring(text, "@reference/"..name..".lua")), env)()
	end
end
new("ModDB")
new("ModList")
new("Item")
-- Objects used by the calculations run the pinned methods from here on.
for name, class in pairs(pinned) do
	for key, value in pairs(class) do
		if not pinned[key] then common.classes[name][key] = value end
	end
end

-- Every tag type and tag field that the pinned EvalMod reads, and every cfg field.
local required = { type = {}, field = {}, canFail = {}, cfg = {} }
do
	local text = pinnedText.ModStore
	local body = text:sub(assert(text:find("function ModStoreClass:EvalMod", 1, true)), assert(text:find("-- Apply global limits", 1, true)))
	local at, name = body:match('()tag%.type == "(%w+)"')
	while at do
		local nextAt, nextName = body:match('()tag%.type == "(%w+)"', at + 10)
		local branch = body:sub(at + 10, (nextAt or 0) - 1)
		required.type[name] = true
		required.canFail[name] = branch:gsub("%-%-[^\n]*", ""):find("%f[%w]return%f[%W]") and true or nil
		for field in branch:gmatch("%f[%w]tag%.(%a+)") do
			if field ~= "type" then required.field[name.."."..field] = true end
		end
		at, name = nextAt, nextName
	end
	required.field["*.globalLimit"], required.field["*.globalLimitKey"] = true, true
	for _, source in pairs(pinnedText) do
		for field in source:gmatch("%f[%w]cfg%.(%a+)") do required.cfg[field] = true end
	end
	assert(required.type.Multiplier and required.type.MonsterTag and required.cfg.skillCond)
end

local wrap = require("Modules.NativeStore")
ffi.cdef[[
int pob_calc_query(PobStore *, const uint8_t *, size_t, PobStoreReply *);
int pob_calc_set_output(PobStore *, uint32_t, const char *, size_t, uint32_t, double);
int pob_calc_set_mana_reserved(PobStore *, uint32_t, uint32_t, double);
uint32_t pob_calc_copy_mod(PobStore *, uint32_t, uint32_t, uint32_t, double, bool, bool, uint32_t);
uint64_t pob_calc_state(const PobStore *);
]]
-- Every query also goes through the typed calls that the native calculation uses. Both answers
-- must be the same bit for bit. A reset must restore the state that was loaded.
local typed = { reply = ffi.new("PobStoreReply"), states = {}, compared = 0, skipped = 0 }
local noTypedCall = { ["no typed cfg is not a table"] = true, ["no typed call without a type"] = true }
local function replyText(code, reply)
	local out = { code, ffi.string(reply.reason, reply.reasonLength), reply.row }
	if reply.count > 0 then out[4] = ffi.string(reply.values, reply.count * ffi.sizeof("PobStoreValue")) end
	return table.concat(out, "|")
end
local api = wrap(setmetatable({
	pob_store_load = function(data, size, out, reply)
		local code = lib.pob_store_load(data, size, out, reply)
		if code == 0 then typed.states[tostring(out[0])] = lib.pob_calc_state(out[0]) end
		return code
	end,
	pob_store_reset = function(pointer)
		lib.pob_store_reset(pointer)
		assert(lib.pob_calc_state(pointer) == typed.states[tostring(pointer)], "Reset did not restore the state")
	end,
	pob_store_query = function(pointer, data, size, reply)
		local own = replyText(lib.pob_calc_query(pointer, data, size, typed.reply), typed.reply)
		local reason = ffi.string(typed.reply.reason, typed.reply.reasonLength)
		local code = lib.pob_store_query(pointer, data, size, reply)
		if noTypedCall[reason] then
			typed.skipped = typed.skipped + 1
		else
			typed.compared = typed.compared + 1
			local packed = replyText(code, reply)
			if own ~= packed then error("The typed call answered "..("%q"):format(own).." and the packed one "..("%q"):format(packed), 0) end
		end
		return code
	end,
}, { __index = lib }))

-- Snapshots for non-interference. Raw keys, values and metatables of every registered table.
local snap = { tables = {}, first = {}, meta = {}, keys = {}, values = {}, n = 0, m = 0, index = {} }
local function resetSnapshot() snap.n, snap.m, snap.index = 0, 0, {} end
local function register(t)
	if type(t) ~= "table" or snap.index[t] then return false end
	local n, m = snap.n + 1, snap.m
	snap.index[t], snap.tables[n], snap.first[n], snap.meta[n] = n, t, m + 1, getmetatable(t) or false
	for key, value in next, t do
		m = m + 1
		snap.keys[m], snap.values[m] = key, value
	end
	snap.n, snap.m = n, m
	return true
end
local function changes()
	local list = {}
	for n = 1, snap.n do
		local t, first, last = snap.tables[n], snap.first[n], n < snap.n and snap.first[n + 1] - 1 or snap.m
		local dirty, count = false, 0
		for m = first, last do
			local now = rawget(t, snap.keys[m])
			if not same(snap.values[m], now) then
				list[#list + 1] = { t = t, key = snap.keys[m], old = snap.values[m], new = now }
				dirty = true
			end
		end
		for _ in next, t do count = count + 1 end
		if dirty or count ~= last - first + 1 then
			local old = {}
			for m = first, last do old[snap.keys[m]] = true end
			for key, value in next, t do
				if not old[key] then list[#list + 1] = { t = t, key = key, new = value } end
			end
		end
		if (getmetatable(t) or false) ~= snap.meta[n] then list[#list + 1] = { t = t, key = "(metatable)", meta = true } end
	end
	return list
end
local function undo(list)
	for _, change in ipairs(list) do
		if not change.meta then rawset(change.t, change.key, change.old) end
	end
end
local classKeys = { Object = true, _parentInit = true, ModStore = true, ModDB = true, ModList = true }
-- Everything reachable. For generated stores.
local function registerAll(value)
	if type(value) ~= "table" or not register(value) then return end
	local object = rawget(value, "_parentInit")
	for key, child in next, value do
		if type(child) == "table" and not (object and classKeys[key]) then registerAll(child) end
	end
	local meta = getmetatable(value)
	if meta and not object and not rawget(meta, "_className") then registerAll(rawget(meta, "__index")) end
end
-- Live actors reach the whole build. Register all rows, tags and payloads of every store in the
-- actor graph, conditions, multipliers, outputs, weapon data and cfgs, and shallow actor lists.
local registerActor
local function registerMod(t, depth)
	if depth > 8 or not register(t) then return end
	for _, child in next, t do
		if type(child) == "table" then registerMod(child, depth + 1) end
	end
end
local function registerStore(store)
	if not store or not register(store) then return end
	register(store.conditions)
	register(store.multipliers)
	if rawget(store, "mods") then
		register(store.mods)
		for _, bucket in next, store.mods do
			register(bucket)
			for i = 1, #bucket do registerMod(bucket[i], 0) end
		end
	else
		for i = 1, #store do registerMod(store[i], 0) end
	end
	registerActor(store.actor)
	registerStore(store.parent)
end
function registerActor(actor)
	if type(actor) ~= "table" or not register(actor) then return end
	for _, key in ipairs({ "weaponData1", "weaponData2", "itemList", "activeSkillList", "minionData" }) do register(actor[key]) end
	if type(actor.output) == "table" then
		register(actor.output)
		register(actor.output.MainHand)
		register(actor.output.OffHand)
	end
	registerStore(actor.modDB)
	registerActor(actor.player)
	registerActor(actor.enemy)
	registerActor(actor.parent)
end
local function registerCfg(cfg)
	if not cfg or not register(cfg) then return end
	for _, child in next, cfg do
		if type(child) == "table" then
			register(child)
			local meta = getmetatable(child)
			if meta then register(rawget(meta, "__index")) end
		end
	end
end

-- Comparison. The pinned query runs twice: a table that comes back twice is a stored object and
-- must be returned itself. Any other table is fresh: the native one must equal it and must be
-- neither a stored table nor one that was returned before.
local returned = setmetatable({}, { __mode = "k" })
local function difference(path, expected, again, actual)
	if type(expected) ~= "table" then
		return not same(expected, actual) and path.." expected "..scalar(expected)..", got "..scalar(actual) or nil
	end
	if rawequal(expected, again) then
		return not rawequal(expected, actual) and path.." is not the stored object" or nil
	end
	if type(actual) ~= "table" then return path.." expected a table, got "..scalar(actual) end
	if snap.index[actual] then return path.." aliases a stored table" end
	if returned[actual] then return path.." was already returned by another query" end
	returned[actual] = true
	if getmetatable(actual) ~= getmetatable(expected) then return path.." has another metatable" end
	for _, key in ipairs(sortedKeys(expected)) do
		local message = difference(path.."."..tostring(key), expected[key], again[key], rawget(actual, key))
		if message then return message end
	end
	for key in next, actual do
		if expected[key] == nil then return path.." has extra key "..scalar(key) end
	end
end

local totals
local function resetTotals()
	totals = { compared = 0, errors = 0, divWrites = 0, mutations = 0, packs = 0, methods = {}, informative = {}, passed = {}, failed = {},
		fields = {}, cfg = {}, steps = {}, refused = {} }
end
local function bump(t, key) t[key] = (t[key] or 0) + 1 end
-- The actor names that the pinned EvalMod reads from a tag
local function eachActor(tag, visit)
	for _, key in ipairs({ "actor", "limitActor", "thresholdActor" }) do
		local name, kind = rawget(tag, key), rawget(tag, "type")
		if type(name) == "string" and type(kind) == "string" and required.field[kind.."."..key] then visit(name) end
	end
end
local function itemSearch(tag)
	return table.concat({ tag.searchCond, tostring(tag.itemSlot), tostring(tag.allSlots), tostring(tag.bothSlots) }, "|")
end

-- Registers what store reaches first, so that everything the pack can reach is known.
local function open(store, registerReachable)
	resetSnapshot()
	registerReachable(store)
	local handle = { native = api.pack(store), reach = snap.index, actors = { player = true, enemy = true, parent = true, minion = true }, searches = {}, excuse = {} }
	assert(#changes() == 0, "Packing changed a Lua table")
	for n = 1, snap.n do
		local mod = snap.tables[n]
		-- EvalMod stops at the first hole, and so does the pack.
		for _, tag in ipairs(type(rawget(mod, "name")) == "string" and mod or {}) do
			eachActor(tag, function(name) handle.actors[name] = true end)
			if tag.type == "ItemCondition" then
				handle.items = true
				if tag.searchCond then handle.searches[itemSearch(tag)] = true end
			end
		end
	end
	totals.packs = totals.packs + 1
	return handle
end

-- The only reasons to refuse a modifier that was not in the pack, or a query that can read it.
local function excuses(handle, mod, reasons)
	if (mod.flags or 0) % 1 ~= 0 or type(mod.source) == "number" then reasons["modifier the packer cannot represent"] = true end
	for _, tag in ipairs(mod) do
		if type(tag) ~= "table" then
			reasons["tag field the packer cannot represent"] = true
		else
			eachActor(tag, function(name) if not handle.actors[name] then reasons["actor link added after packing"] = true end end)
			if tag.type == "ItemCondition" then
				if not handle.items then reasons["items were not packed"] = true end
				if tag.searchCond and not handle.searches[itemSearch(tag)] then reasons["item search was not packed"] = true end
			end
		end
	end
	return reasons
end
-- Whether a call that raised was refused for one of these reasons, and was counted as such.
local function isRefusal(handle, reasons, countBefore)
	local reason = (handle.native:status() or ""):match("^unsupported: (.*)")
	if not reason or not reasons[reason] or api.counts.unsupported ~= countBefore + 1 then return false end
	bump(totals.refused, reason)
	return true
end

local function results(ok, ...) return { ok = ok, n = select("#", ...), value = (...) } end
local function callPinned(store, query)
	local method, kind = pinned[rawget(store, "mods") and "ModDB" or "ModList"][query.method], shape[query.method]
	trace.n = 0
	if kind == "type" then return results(pcall(method, store, query.modType, query.cfg, unpack(query.names, 1, query.n))) end
	if kind == "cfg" then return results(pcall(method, store, query.cfg, unpack(query.names, 1, query.n))) end
	return results(pcall(method, store, query.names[1], query.cfg, query.modType))
end
local function callNative(handle, query)
	return results(pcall(handle.native.query, handle.native, query.method, query.modType, query.cfg, unpack(query.names, 1, query.n)))
end

local function countTags(query)
	for i = 1, trace.n do
		local tag = trace.tag[i]
		if type(tag) == "table" then
			local kind = tostring(tag.type)
			bump(trace.pass[i] and totals.passed or totals.failed, kind)
			for field in next, tag do
				bump(totals.fields, (field == "globalLimit" or field == "globalLimitKey") and "*."..field or kind.."."..tostring(field))
			end
		end
	end
	if type(query.cfg) == "table" then
		for field in pairs(required.cfg) do
			if query.cfg[field] ~= nil then bump(totals.cfg, field) end
		end
	end
end

-- Compares one query. The snapshot must be registered, with the Lua tables in the state from
-- before the pinned query. Returns nil or { kind, message }. Leaves the state upstream leaves.
local function compare(handle, store, query)
	local function failure(kind, message) return { kind = kind.." "..query.method, message = message } end
	local errors, unsupported = api.counts.errors, api.counts.unsupported
	local actual = callNative(handle, query)
	local status, isRefused = handle.native:status(), false
	if not actual.ok then
		local reasons = query.method == "EvalMod" and excuses(handle, query.names[1], {}) or {}
		for reason in pairs(handle.excuse) do reasons[reason] = true end
		isRefused = isRefusal(handle, reasons, unsupported)
	end
	local repeated = actual.ok and callNative(handle, query)
	local writes = changes()
	undo(writes)
	if isRefused then
		-- It may have evaluated a divVar first. The next evaluation replaces that.
		for _, write in ipairs(writes) do
			if write.key ~= "div" or not write.t.divVar then return failure("write", "changed "..tostring(write.key).." before refusing") end
		end
		return
	end
	local expected = callPinned(store, query)
	local pinnedWrites = changes()
	local again = callPinned(store, query)
	assert(expected.ok == again.ok and (not expected.ok or expected.n == again.n), "Pinned query is not repeatable")
	if actual.ok ~= expected.ok then
		-- The text is part of the kind, so that shrinking keeps it.
		if expected.ok then return failure("raised "..tostring(actual.value).." in", "upstream returned "..describe(expected.value, 200)) end
		return failure("no error", "upstream raised: "..tostring(expected.value)..", native returned "..describe(actual.value, 200))
	end
	if expected.ok and status or not expected.ok and (not status or status:find("^unsupported")) then
		return failure("status", "status "..tostring(status).." after "..(expected.ok and "an answer" or "an error that upstream raises too"))
	end
	if api.counts.errors ~= errors + (expected.ok and 0 or 1) then return failure("status", "wrong error count") end

	local wanted = {}
	for _, write in ipairs(pinnedWrites) do
		assert(write.key == "div" and write.t.divVar, "Unexpected upstream write to "..tostring(write.key))
		wanted[write.t] = write
	end
	for _, write in ipairs(writes) do
		if write.key ~= "div" or not wanted[write.t] or not same(wanted[write.t].new, write.new) then
			return failure("write", ("changed %s from %s to %s"):format(tostring(write.key), scalar(write.old), scalar(write.new)))
		end
		wanted[write.t] = nil
	end
	if next(wanted) then return failure("write", "did not write tag.div") end
	totals.divWrites = totals.divWrites + #pinnedWrites

	if expected.ok then
		for call, result in ipairs({ actual, repeated }) do
			if not result.ok then return failure("repeat", "second call raised: "..tostring(result.value)) end
			if result.n ~= expected.n then return failure("value", ("returned %d values, not %d"):format(result.n, expected.n)) end
			local message = difference(call == 1 and "result" or "repeated result", expected.value, again.value, result.value)
			if message then return failure("value", message) end
		end
		bump(totals.methods, query.method)
		-- Answers that an empty store would not give.
		local value, default = expected.value, query.method == "More" and 1 or 0
		if type(value) == "table" and next(value) ~= nil or type(value) ~= "table" and value and value ~= default then
			bump(totals.informative, query.method)
		end
		countTags(query)
	else
		totals.errors = totals.errors + 1
	end
	totals.compared = totals.compared + 1
end

-- The rows of one name in a store and its parents, and the whole of each ModList, in order.
local function compareRows(handle, store, name)
	while store do
		local named, isList = {}, not store.mods
		for _, mod in ipairs(isList and store or store.mods[name] or {}) do
			if mod.name == name then named[#named + 1] = mod end
		end
		for _, rows in ipairs({ { named, handle.native:rows(store, name) }, isList and { store, handle.native:rows(store) } or nil }) do
			local expected, actual = rows[1], rows[2]
			for i = 1, math.max(#expected, #actual) do
				if not rawequal(expected[i], actual[i]) then
					return { kind = "rows", message = ("row %d of %d differs, native has %d"):format(i, #expected, #actual) }
				end
			end
		end
		store = store.parent
	end
end
-- Generated stores. A case is plain data that can be built, shrunk and printed.
local function prng(seed)
	local a, b = seed % 2147483562 + 1, seed * 31 % 2147483398 + 1
	local function step()
		a, b = a * 40014 % 2147483563, b * 40692 % 2147483399
		return (a - b) % 2147483562
	end
	for _ = 1, 12 do step() end
	return function(n)
		local value = step()
		return n and value % n + 1 or value / 2147483562
	end
end

-- Mods that define a variable only refer to later ones, so most cases are free of cycles.
local vars = { "Low", "A", "Full", "B", "Hit", "C", "Rare", "D" }
local stats = { "Life", "Mana", "Str", "ManaUnreserved", "ManaReservedPercent", "LifeReservedPercent" }
local precise = {}
for name, types in pairs(data.highPrecisionMods) do if types.MORE then precise[#precise + 1] = name end end
table.sort(precise)
assert(#precise > 0)
local modNames = { "Str", "Damage", "Speed", "Life" }
local sources = { "Item", "Item:1:Ring", "Item:2", "Tree", "Tree:5", "Skill", ":Item:2", "::Tree", "" }
local actorNames = { "player", "enemy", "parent", "minion", "ghost" }
local slots = { "Ring 1", "Ring 2", "Weapon 1", "Weapon 2", "Body Armour", "Helmet" }
local flagBits = { 1, 2, 4, 8, 2 ^ 31, 2 ^ 33, 2 ^ 45 }
local keywordBits = { 1, 2, 4, 0x40000000, 2 ^ 31, 2 ^ 40 }
assert(KeywordFlag.MatchAll == 0x40000000)
local negativeZero = -1 / math.huge
local skillNames = { "Nonexistent Skill" }
do
	local names = sortedKeys(data.gemForBaseName)
	for i = 1, 4 do skillNames[#skillNames + 1] = data.gems[data.gemForBaseName[names[i * 37]]].name end
end

local readers = {
	BASE = { "Sum", "Sum", "Combine", "Tabulate", "HasMod", "SumPositiveValues", "SumNegativeValues" },
	INC = { "Sum", "Sum", "Combine", "Tabulate", "HasMod", "SumPositiveValues", "SumNegativeValues" },
	MORE = { "More", "More", "More", "Combine", "Tabulate" }, FLAG = { "Flag", "Flag", "Combine", "Tabulate", "HasMod" },
	LIST = { "List", "List", "Combine", "Tabulate" }, OVERRIDE = { "Override", "Override", "Combine", "Tabulate" }, MAX = { "Max", "Max", "Combine", "Tabulate" },
}
local generators = {}
local function generate(seed)
	local r = prng(seed)
	local function chance(p) return r() < p end
	local function pick(list) return list[r(#list)] end
	local cyclic = chance(0.02)
	local variableRows = {} -- Rows that lookups inside a query can read
	local function number()
		local kind = r(20)
		if kind <= 8 then return r(41) - 21 end
		if kind <= 11 then return (r(400) - 200) / 10 end
		if kind <= 13 then return (r(600) - 300) / 7 end
		if kind == 14 then return 0 end
		if kind == 15 then return negativeZero end
		if kind == 16 then return pick({ 2 ^ 53, -2 ^ 53, 1e300, 1e-9 }) end
		if kind == 17 and chance(0.3) then return pick({ math.huge, -math.huge, 0 / 0 }) end
		return r(300)
	end
	local function positive() return pick({ 1, 2, 3, 5, 10, 0.5, 25, 100, 7.5, 0.1, 0.3 }) end
	local function mask(bitsList, p)
		local result = 0
		for _, bit in ipairs(bitsList) do if chance(p) then result = result + bit end end
		return result
	end
	local function set(list, p)
		local result = {}
		for _, key in ipairs(list) do if chance(p) then result[key] = chance(0.85) end end
		return result
	end
	local function some(list)
		local result = {}
		for i = 1, r(3) do result[i] = pick(list) end
		return result
	end
	local c = { r = r, chance = chance, pick = pick, number = number, positive = positive, some = some, mask = mask }
	function c.var(rank) return vars[rank + r(#vars - rank)] end
	function c.varList(rank)
		local list = {}
		for i = 1, r(3) do list[i] = c.var(rank) end
		return list
	end

	local tagPool, modPool = {}, {}
	local function tag(rank)
		if cyclic then rank = 0 end
		if #tagPool > 0 and chance(0.15) then
			local entry = pick(tagPool)
			if entry.rank >= rank then return entry.tag end
		end
		local generator
		repeat generator = pick(generators) until rank < #vars or not generator.vars
		local result = generator.make(c, rank)
		result.type = generator.type
		if chance(0.2) then
			result.globalLimit, result.globalLimitKey = pick({ 5, 10, 15, 100, 2.5 }), pick({ "one", "two" })
		end
		tagPool[#tagPool + 1] = { tag = result, rank = rank }
		return result
	end
	local function payload()
		local kind = r(7)
		if kind <= 2 then
			return { mod = { name = pick(modNames), type = "INC", value = number(), flags = 0, keywordFlags = 0, { type = "Condition", var = "A" } } }
		elseif kind <= 4 then return { key = "level", value = number(), list = { 1, { 2 } } }
		elseif kind == 5 then return { value = "12", mod = false }
		elseif kind == 6 then return { value = number(), func = tostring } end
		return { skillId = "Anything", value = number() }
	end
	local function value(kind)
		if kind == "FLAG" or kind == "Flag" then return pick({ true, true, true, true, 1, 0, 5, false, false, "yes" }) end
		if kind == "LIST" then
			if chance(0.65) then return payload() end
			return pick({ "Keystone", 3, false, 0, true, "12" })
		end
		if kind == "OVERRIDE" and chance(0.35) then return pick({ 0, 0, "1", false, true, "Text" }) end
		if chance(0.07) then return pick({ "80", "1.5", "0x10", " 5 ", "1e2" }) end
		if chance(0.01) then return pick({ false, "text" }) end
		return number()
	end
	-- A row may be shared, unless it is a fresh one. A fresh one can match like for ReplaceMod.
	local function mod(name, rank, isFresh, like)
		if not rank and not isFresh and #modPool > 0 and chance(0.15) then return pick(modPool) end
		local kind = like and like.type or pick({ "BASE", "BASE", "BASE", "INC", "INC", "MORE", "MORE", "OVERRIDE", "FLAG", "LIST", "LIST", "MAX", "MAX", "CHANCE", "Flag", "MIN" })
		if like then -- Keeps its type
		elseif name:find("^Condition:") then kind = chance(0.95) and "FLAG" or kind
		elseif name:find("^Multiplier:") then kind = chance(0.95) and pick({ "BASE", "BASE", "BASE", "OVERRIDE" }) or kind end
		local result = { name = name, type = kind, value = value(kind), flags = 0, keywordFlags = 0 }
		if chance(0.02) then result.value = nil end
		if chance(0.3) then result.flags = mask(flagBits, 0.2) end
		if chance(0.3) then result.keywordFlags = mask(keywordBits, 0.3) end
		if chance(0.005) then result.flags = pick({ -1, -2 ^ 31 }) end
		for _, key in ipairs({ "flags", "keywordFlags" }) do
			if chance(0.002) then result[key] = false elseif chance(0.002) then result[key] = nil end
		end
		if not chance(0.07) then result.source = pick(sources) end
		if like and chance(0.9) then result.flags, result.keywordFlags, result.source = like.flags, like.keywordFlags, like.source end
		local count = pick({ 0, 0, 0, 1, 1, 1, 2, 2, 3, 4 })
		for i = 1, count do result[i] = tag(rank or 0) end
		if count == 0 and chance(0.01) then result[2] = tag(rank or 0) end
		if rank then variableRows[#variableRows + 1] = result
		elseif not isFresh then modPool[#modPool + 1] = result end
		return result
	end
	local function variableMod(isFresh)
		local rank = r(#vars)
		return mod((chance(0.5) and "Condition:" or "Multiplier:")..vars[rank], rank, isFresh)
	end

	local function output()
		local result = {}
		for _, stat in ipairs(stats) do
			if not stat:find("Reserved") and chance(0.8) then result[stat] = pick({ number(), positive(), 100, 1000, 0, 0 / 0 }) end
		end
		if chance(0.05) then result.Str = false end
		return result
	end
	local function item()
		local lines = { "+20 to maximum Life", "12% increased Fire Damage", "Adds 1 to 2 Cold Damage", "Cannot Leech" }
		local result = { __item = true, name = pick({ "Plain Thing", "Plain Thing", "Kalandra's Touch" }), type = pick({ "Ring", "Jewel", "Helmet" }),
			rarity = pick({ "NORMAL", "RARE", "UNIQUE" }), corrupted = pick({ true, false }), explicitModLines = {}, enchantModLines = {}, implicitModLines = {} }
		for _, key in ipairs({ "explicitModLines", "explicitModLines", "enchantModLines", "implicitModLines" }) do
			if chance(0.5) then table.insert(result[key], { line = pick(lines), disabled = chance(0.1) or nil }) end
		end
		return result
	end
	local actors = {}
	for _, name in ipairs({ "player", "enemy", "minion" }) do
		local actor = { __actor = name, output = not chance(0.03) and output() or nil }
		if chance(0.8) then
			actor.itemList = {}
			for _, slot in ipairs(slots) do if chance(0.6) then actor.itemList[slot] = item() end end
		end
		for _, key in ipairs({ "weaponData1", "weaponData2" }) do
			if chance(0.4) then
				actor[key] = { countsAsAll1H = chance(0.5) or nil }
				for _, var in ipairs(vars) do if chance(0.3) then actor[key]["Added"..var] = chance(0.6) end end
			end
		end
		if chance(0.85) then
			actor.activeSkillList = {}
			for i = 1, r(3) - 1 do
				local disable = chance(0.2) or nil
				local skillTypes = {}
				if chance(0.8) then skillTypes[SkillType.Aura] = true end
				if chance(0.4) then skillTypes[SkillType.HasReservation] = true end
				actor.activeSkillList[i] = { skillTypes = skillTypes, skillFlags = { disable = disable }, activeEffect = { statSet = { skillFlags = { disable = disable } } },
					buffList = chance(0.9) and { { name = pick(skillNames) } } or nil, skillData = { ManaReservedBase = chance(0.9) and r(400) or nil, LifeReservedBase = r(50) } }
			end
		end
		if name == "minion" and chance(0.9) then
			actor.minionData = { name = "Thing", monsterTags = chance(0.9) and some({ "Beast", "undead", "Construct", "demon" }) or nil }
		end
		actors[name] = actor
	end
	local p, e, m = actors.player, actors.enemy, actors.minion
	if chance(0.85) then p.player = p end
	if chance(0.85) then p.enemy = e end
	if chance(0.85) then e.enemy = p end
	if chance(0.6) then e.player = p end
	if chance(0.85) then m.parent = p end
	if chance(0.85) then m.enemy = e end
	if chance(0.4) then m.player = p end
	if chance(0.5) then p.minion = m end

	local stores = {}
	local function chain(actor, length, rows)
		local parent
		for depth = 1, length do
			local store = { __store = chance(0.55) and "ModDB" or "ModList", parent = parent, actor = chance(0.95) and actor or pick({ p, e, m }),
				conditions = {}, multipliers = {}, rows = {} }
			for _, var in ipairs(vars) do
				if chance(0.2) then store.conditions[var] = pick({ true, true, true, false, false, "Text" }) end
				if chance(0.25) then store.multipliers[var] = pick({ number(), positive(), positive(), r(8), r(8), r(8) }) end
			end
			for i = 1, r(rows) + 2 do
				local kind = r(10)
				if kind <= 5 then store.rows[i] = mod(pick(modNames))
				elseif kind == 6 then store.rows[i] = mod(pick(precise))
				else store.rows[i] = variableMod() end
			end
			if depth == 1 and not actor.modDB and chance(0.97) then actor.modDB = store end
			parent = store
			stores[#stores + 1] = store
		end
		return parent
	end
	chain(e, r(2), 5)
	chain(m, r(2), 5)
	local top = chain(chance(0.75) and p or m, r(4), 14)
	local second = chain(p, r(3), 9)

	local cfgs = {}
	for i = 1, 3 do
		local cfg = {}
		if chance(0.85) then cfg.flags = mask(flagBits, 0.6) elseif chance(0.4) then cfg.flags = false end
		if chance(0.85) then cfg.keywordFlags = mask(keywordBits, 0.55) elseif chance(0.4) then cfg.keywordFlags = false end
		if chance(0.25) then cfg.source = pick(sources) end
		if chance(0.2) then cfg.ignoreSourceInCheckConditions = true end
		if chance(0.3) then cfg.overrideCond = set(vars, 0.25) end
		if chance(0.6) then
			cfg.skillCond = set(vars, 0.3)
			if chance(0.5) then cfg.skillCond.__base, cfg.skillCond.__func = set(vars, 0.4), chance(0.5) or nil end
		end
		if chance(0.5) then cfg.skillStats = output() end
		if chance(0.7) then cfg.skillName = pick(skillNames) end
		if chance(0.5) then cfg.summonSkillName = pick(skillNames) end
		if chance(0.6) then cfg.skillDist = pick({ 0, 10, 20, 35, 42.5, 60, 70, 100 }) end
		if chance(0.4) then cfg.actor = pick(actorNames) end
		if chance(0.6) then cfg.slotName = pick(slots) end
		if chance(0.7) then
			local tags = { "fire", "spell", "area", "support" }
			cfg.skillGem = { name = pick(skillNames), corrupted = chance(0.3) or nil, tags = set(tags, 0.5) }
			if chance(0.5) then cfg.skillGem.gemData = { name = pick(skillNames), tags = set(tags, 0.5) } end
			if chance(0.5) then cfg.skillGem.grantedEffect = { statSets = { chance(0.8) and { baseFlags = set({ "duration", "hit", "area" }, 0.5) } or nil } } end
		end
		if chance(0.6) then cfg.socketColor = pick({ "R", "G", "B" }) end
		if chance(0.6) then cfg.socketNum = r(4) end
		for _, key in ipairs({ "strengthGems", "dexterityGems", "intelligenceGems" }) do if chance(0.35) then cfg[key] = r(4) - 1 end end
		if chance(0.6) then cfg.skillGrantedEffect = { id = pick({ "One", "Two" }) } end
		if chance(0.6) then cfg.skillPart = r(3) end
		if chance(0.7) then
			cfg.skillTypes = {}
			for t = 1, 4 do if chance(0.5) then cfg.skillTypes[t] = chance(0.9) end end
		end
		if chance(0.5) then cfg.baseFlags = set({ "duration", "hit", "area" }, 0.5) end
		if chance(0.4) then cfg.item = item() elseif chance(0.2) then cfg.item = false end
		cfgs[i] = cfg
	end

	local all = { pick(modNames), "Str", "Damage", pick(modNames), precise[1], pick(precise), "Condition:"..pick(vars), "Multiplier:"..pick(vars), "Unknown" }
	local function ancestor(store)
		while store.parent and chance(0.4) do store = store.parent end
		return store
	end
	local function config()
		if chance(0.8) then return pick(cfgs) end
		if chance(0.2) then return pick({ false, false, "Text", 7, true }) end
	end
	-- Asks for target, a row or the name of one, or for anything.
	local function query(store, target)
		local method = pick(queryMethods)
		if method == "EvalMod" then method = "Sum" end
		local result = { store = store, method = method, cfg = config(), n = 1, names = {} }
		if method == "GetStat" then
			result.names[1] = pick(stats)
		elseif shape[method] == "var" then
			result.names[1] = chance(0.95) and pick(vars) or "Unknown"
			result.modType = chance(0.25) or nil
		else
			result.n = pick({ 1, 1, 1, 1, 2, 2, 3, 3, 4, 0, 8, 9 })
			if result.n == 9 and chance(0.6) then result.n = 2 end
			for i = 1, result.n do if not chance(0.02) then result.names[i] = pick(all) end end
			if method == "Tabulate" then
				result.modType = pick({ "BASE", "INC", "MORE", "OVERRIDE", "LIST", "FLAG", "MAX", false }) or nil
			elseif method == "SumPositiveValues" or method == "SumNegativeValues" then
				result.modType = pick({ "BASE", "BASE", "INC", "MORE" })
			elseif shape[method] == "type" then
				result.modType = pick({ "BASE", "BASE", "INC", "MORE", "MAX", "FLAG", "LIST", "OVERRIDE", "CHANCE", "Flag" })
			end
		end
		-- Most queries ask for a row that exists, with a method that reads its type.
		if target or chance(0.75) and method ~= "GetStat" then
			local row = target or pick(ancestor(store).rows)
			local variable = row.name:match("^Condition:(.*)") or row.name:match("^Multiplier:(.*)")
			if variable and (chance(0.7) or not row.type) then
				result.method = row.name:find("^Cond") and "GetCondition" or "GetMultiplier"
				result.names, result.n, result.modType = { variable }, 1, nil
			else
				result.method = pick(readers[row.type] or { "Sum", "Combine", "Tabulate", "HasMod" })
				result.modType = shape[result.method] == "type" and row.type or nil
				if shape[method] == "var" or method == "GetStat" then result.names, result.n = {}, 1 end
				result.names[r(math.max(result.n, 1))] = row.name
				result.n = math.max(result.n, 1)
			end
		end
		return result
	end
	-- A modifier from outside the packed stores. A few cannot be represented, and none of those
	-- may be packed by the next phase.
	local mustReset
	local function foreign()
		local result = chance(0.4) and variableMod(true) or mod(pick(chance(0.2) and precise or modNames), nil, true)
		if chance(0.05) then
			local kind = r(3)
			if kind == 1 then result.flags = 0.5 elseif kind == 2 then result.source = 5 elseif #result > 0 then
				table.insert(result, "Text")
				mustReset = true
			end
		end
		return result
	end
	local function evaluation(store)
		local result = { store = store, method = "EvalMod", cfg = config(), n = 1, kind = "EvalMod foreign" }
		local row = pick(ancestor(store).rows)
		if chance(0.4) then row = foreign() else result.kind = "EvalMod packed" end
		result.names = { row }
		-- Only this query sees the edit, so nothing else may read the row or its tags.
		if chance(0.5) and not row.name:find(":") then
			local at, key = row, pick({ "value", "tag", "field" })
			local edited = r(math.max(#row, 1))
			if key == "tag" then key = math.min(edited, #row + 1)
			elseif key == "field" then
				at, key = row[edited], pick({ "neg", "limit", "var", "threshold", "base" })
				for _, other in ipairs(variableRows) do for _, shared in ipairs(other) do if shared == at then at = nil end end end
			end
			if type(at) == "table" then
				local to = positive()
				if key == "value" then to = value(row.type) elseif key == "neg" then to = not at.neg
				elseif key == "var" then to = pick(vars) elseif type(key) == "number" then to = tag(0) end
				result.edit = { at = at, key = key, to = to }
				result.kind = result.kind:gsub("packed", "edited")
			end
		end
		return result
	end
	-- A change to the Lua stores that the native side gets as an overlay write
	local function write(store)
		store = ancestor(store)
		local kind = r(10)
		if kind <= 4 then
			return { write = "append", store = store, value = chance(0.15) and pick(store.rows) or foreign() }
		elseif kind <= 7 then
			local like = pick(ancestor(store).rows)
			local variable = like.name:match(":(.*)")
			local rank
			for i, var in ipairs(vars) do if var == variable then rank = i end end
			return { write = "replace", store = store, value = mod(like.name, rank, true, like) }
		elseif kind <= 8 then
			return { write = "setMultiplier", store = store, var = pick(chance(0.9) and vars or { "Fresh" }), value = pick({ number(), r(9), r(9), "5", false, "nil" }) }
		end
		return { write = "setCondition", store = store, var = pick(chance(0.9) and vars or { "Fresh" }), value = pick({ true, true, false, false, 0, "Text", "nil" }) }
	end
	-- A change that has no overlay write
	local function mutation()
		local kind, store = r(3), pick(stores)
		local row = pick(store.rows)
		if kind == 1 then return { set = row, key = "value", to = value(row.type) }
		elseif kind == 2 then return { set = store.actor.output or store.multipliers, key = pick({ "Life", "Mana", "Str" }), to = positive() * 10 } end
		return { reverse = row.name, store = store }
	end
	-- Each phase changes the Lua tables, packs its contexts, and then mixes queries and overlay
	-- writes on those packs. Without a reset at the end, the next phase packs the changed tables.
	local phases = {}
	for i = 1, 3 do
		local phase = { ops = {}, contexts = { top, second, pick(stores) }, steps = {} }
		if i > 1 then for j = 1, r(4) do phase.ops[j] = mutation() end end
		local target, targetStore
		while #phase.steps < 12 do
			local store, kind, step = pick(phase.contexts), r(20), nil
			if kind <= 5 then
				step = write(store)
				target, targetStore = step.var and { name = (step.write == "setCondition" and "Condition:" or "Multiplier:")..step.var } or step.value, store
			elseif kind <= 8 then step = evaluation(store)
			elseif kind == 9 then step = { reset = true }
			elseif target and chance(0.4) then step = query(targetStore, target)
			else step = query(store) end
			phase.steps[#phase.steps + 1] = step
		end
		if mustReset then phase.steps[#phase.steps + 1] = { reset = true } end
		phases[i] = phase
	end
	-- What only the native calculation writes: outputs, and modifiers with the tags of another one.
	-- Generated last, so that the steps above stay what they were.
	for _, phase in ipairs(phases) do
		for _ = 1, 2 do
			local store, step = ancestor(pick(phase.contexts)), nil
			if chance(0.5) then
				step = { write = "setOutput", store = store, stat = pick(stats), value = pick({ number(), positive() * 10, 0, false, "nil", 0 / 0 }) }
			else
				step = { write = "copyMod", store = store, row = pick(store.rows), name = chance(0.5) and pick(modNames) or nil,
					multiplier = pick({ 1, 1, 0.3, 2, -1.5 }), minionMods = chance(0.5), replaces = chance(0.3) }
			end
			table.insert(phase.steps, r(#phase.steps), step)
		end
	end
	for _, phase in ipairs(phases) do
		local store = ancestor(pick(phase.contexts))
		local skills = store.actor.activeSkillList
		if skills and #skills > 0 then
			local at, buffs = r(#skills), skills[r(#skills)].buffList
			local names = { at, r(#skills), at }
			for i, skill in ipairs(names) do names[i] = { skill = skill, value = r(400) } end
			table.insert(phase.steps, r(#phase.steps), { write = "setManaReserved", store = store, writes = names, query = {
				store = store, method = "GetStat", names = { "ManaReservedPercent" }, n = 1, cfg = { skillName = buffs and buffs[1].name or "One" } } })
		end
	end
	return { phases = phases }
end

local function define(kind, usesVars, make) generators[#generators + 1] = { type = kind, vars = usesVars, make = make } end
local function variable(c, rank, t)
	if c.chance(0.3) then t.varList = c.varList(rank) else t.var = c.var(rank) end
end
local function limited(c, rank, t)
	if c.chance(0.55) then
		if c.chance(0.5) then t.limit = c.positive() else t.limitVar = c.var(rank) end
		if c.chance(0.5) then t.limitTotal = true end
	end
	if c.chance(0.35) then t.base = c.number() end
end
local function divided(c, rank, t)
	if c.chance(0.4) then t.div = c.positive() end
	if c.chance(0.2) then t.divVar = c.var(rank) end
end
define("Multiplier", true, function(c, rank)
	local t = { actor = c.chance(0.25) and c.pick(actorNames) or nil, limitActor = c.chance(0.15) and c.pick(actorNames) or nil }
	variable(c, rank, t)
	limited(c, rank, t)
	divided(c, rank, t)
	if c.chance(0.3) then t.limitNegTotal = true end
	if c.chance(0.35) then t.invert = true end
	return t
end)
define("MultiplierThreshold", true, function(c, rank)
	local t = { actor = c.chance(0.25) and c.pick(actorNames) or nil, thresholdActor = c.chance(0.2) and c.pick(actorNames) or nil }
	variable(c, rank, t)
	if c.chance(0.6) then t.threshold = c.r(8) - 1 else t.thresholdVar = c.var(rank) end
	if c.chance(0.35) then t.upper = true end
	if c.chance(0.3) then t.equals = true end
	return t
end)
local function statTag(percent)
	return function(c, rank)
		local t = { actor = c.chance(0.35) and c.pick(actorNames) or nil }
		if c.chance(0.3) then t.statList = c.some(stats) else t.stat = c.pick(stats) end
		limited(c, rank, t)
		if percent then
			if c.chance(0.6) then t.percent = c.positive() elseif c.chance(0.8) then t.percentVar = c.var(rank) end
			if c.chance(0.4) then t.floor = true end
		else
			divided(c, rank, t)
		end
		return t
	end
end
define("PerStat", true, statTag(false))
define("PercentStat", true, statTag(true))
define("StatThreshold", true, function(c, rank)
	local t = { upper = c.chance(0.4) or nil, actor = c.chance(0.3) and c.pick(actorNames) or nil }
	if c.chance(0.3) then t.statList = c.some(stats) else t.stat = c.pick(stats) end
	if c.chance(0.6) then t.threshold = c.pick({ 0, 100, 1000, 5 }) else t.thresholdStat = c.pick(stats) end
	if c.chance(0.3) then t.thresholdPercent = c.pick({ 50, 100, 35 }) elseif c.chance(0.3) then t.thresholdPercentVar = c.var(rank) end
	return t
end)
define("DistanceRamp", false, function(c)
	return { ramp = c.pick({ { { 35, 0 }, { 70, 1 } }, { { 10, 0.2 }, { 35, 1 }, { 60, 0.5 } }, { { 20, 3 } } }) }
end)
define("Limit", true, function(c, rank)
	local t = { neg = c.chance(0.4) or nil }
	if c.chance(0.6) then t.limit = c.pick({ 0, 5, 10, 100, 2.5 }) else t.limitVar = c.var(rank) end
	return t
end)
for _ = 1, 3 do
	define("Condition", true, function(c, rank)
		local t = { neg = c.chance(0.4) or nil }
		variable(c, rank, t)
		return t
	end)
end
define("ActorCondition", true, function(c, rank)
	local t = { neg = c.chance(0.4) or nil, actor = c.chance(0.85) and c.pick(actorNames) or nil }
	if c.chance(0.85) then variable(c, rank, t) end
	return t
end)
define("ItemCondition", false, function(c)
	local t = { neg = c.chance(0.35) or nil, itemSlot = c.pick({ "ring", "ring 1", "Weapon 1", "weapon", "body armour", " Helmet " }) }
	if c.chance(0.25) then t.allSlots = true elseif c.chance(0.4) then t.bothSlots = true end
	if c.chance(0.5) then t.searchCond = c.pick({ "Life", "%d+%%", "fire", "explicit life", "cold" }) end
	if c.chance(0.4) then t.rarityCond = c.pick({ "NORMAL", "RARE", "UNIQUE" }) end
	if c.chance(0.4) then t.corruptedCond = c.chance(0.5) end
	if c.chance(0.4) then t.excludeSelf = true end
	return t
end)
define("SocketedIn", false, function(c)
	local t = { neg = c.chance(0.35) or nil }
	if c.chance(0.6) then t.slotName = c.pick(slots) end
	if c.chance(0.15) then t.slotType = "Ring" end
	if c.chance(0.4) then t.keyword = c.pick({ "fire", "all", "corrupted", "elemental", "aoe", "active skill", "non-vaal", skillNames[2]:lower(), "trap or mine" }) end
	if c.chance(0.4) then t.socketColor = c.pick({ "R", "G", "B" }) end
	if c.chance(0.4) then t.sockets = c.pick({ "all", 1, 2, 3, { 1, 2 }, { 3 }, "odd" }) end
	return t
end)
define("SkillName", false, function(c)
	local t = { neg = c.chance(0.35) or nil, summonSkill = c.chance(0.3) or nil, includeTransfigured = c.chance(0.3) or nil, partialMatch = c.chance(0.3) or nil }
	local function name()
		local result = c.pick(skillNames)
		if t.partialMatch and c.chance(0.7) then return result:sub(1, 3) end
		return c.chance(0.3) and result:upper() or result
	end
	if c.chance(0.4) then t.skillNameList = { name(), name() } else t.skillName = name() end
	return t
end)
define("SkillId", false, function(c) return { skillId = c.pick({ "One", "Two" }), neg = c.chance(0.3) or nil } end)
define("SkillPart", false, function(c)
	local t = { neg = c.chance(0.35) or nil }
	if c.chance(0.4) then t.skillPartList = c.some({ 1, 2, 3 }) else t.skillPart = c.r(3) end
	return t
end)
define("SkillType", false, function(c)
	local t = { neg = c.chance(0.35) or nil }
	if c.chance(0.4) then t.skillTypeList = c.some({ 1, 2, 3, 4 }) else t.skillType = c.r(4) end
	return t
end)
define("GemTag", false, function(c)
	local t, tags = { neg = c.chance(0.35) or nil }, { "Fire", "spell", "AREA", "support" }
	if c.chance(0.4) then t.gemTagList = c.some(tags) else t.gemTag = c.pick(tags) end
	return t
end)
define("BaseFlag", false, function(c) return { neg = c.chance(0.35) or nil, baseFlag = c.pick({ "duration", "hit", "area" }) } end)
define("SlotName", false, function(c)
	local t = { neg = c.chance(0.35) or nil }
	if c.chance(0.4) then t.slotNameList = c.some(slots) else t.slotName = c.pick(slots) end
	return t
end)
define("ModFlagOr", false, function(c) return { modFlags = not c.chance(0.06) and c.mask(flagBits, 0.3) } end)
define("KeywordFlagAnd", false, function(c) return { keywordFlags = not c.chance(0.06) and c.mask(keywordBits, 0.2) } end)
define("MonsterTag", false, function(c)
	local t, tags = { neg = c.chance(0.35) or nil }, { "beast", "Undead", "construct", "demon" }
	if c.chance(0.4) then t.monsterTagList = c.some(tags) elseif c.chance(0.9) then t.monsterTag = c.pick(tags) end
	return t
end)
for _, kind in ipairs({ "GlobalEffect", "IgnoreCond", "SlotNumber", "DisablesItem", "Global", "InSlot", "UnknownTag" }) do
	define(kind, false, function(c) return { num = c.r(2), effectType = "Buff" } end)
	required.type[kind] = true
end
for kind in pairs(required.type) do
	local found
	for _, generator in ipairs(generators) do found = found or generator.type == kind end
	assert(found, "The generator lacks tag type "..kind)
end

-- Build the Lua objects of a case. Shared tables stay shared.
local function build(memo, value)
	if type(value) ~= "table" then return value end
	if memo[value] then return memo[value] end
	if value.__store then
		local store = new(value.__store)
		store = store[value.__store](store, build(memo, value.parent))
		memo[value] = store
		store.actor = build(memo, value.actor)
		store.conditions, store.multipliers = build(memo, value.conditions), build(memo, value.multipliers)
		for _, row in ipairs(value.rows) do store:AddMod(build(memo, row)) end
		return store
	end
	local result = {}
	memo[value] = result
	for key, child in next, value do
		if key == "__item" then
			setmetatable(result, common.classes.Item)
		elseif key == "__base" then
			local base = build(memo, child)
			setmetatable(result, { __index = value.__func and function(_, name) return base[name] end or base })
		elseif key ~= "__func" and key ~= "__actor" then
			result[key] = build(memo, child)
		end
	end
	return result
end
local function mutate(memo, op)
	totals.mutations = totals.mutations + 1
	if op.set then
		if memo[op.set] then memo[op.set][op.key] = build(memo, op.to) end
		return
	end
	local store = build(memo, op.store)
	local rows = not store.mods and store or store.mods[op.reverse] or {}
	for i = 1, math.floor(#rows / 2) do rows[i], rows[#rows - i + 1] = rows[#rows - i + 1], rows[i] end
end

local function runQuery(handles, memo, step)
	local store = build(memo, step.store)
	local query = { method = step.method, modType = step.modType, n = step.n, names = build(memo, step.names), cfg = build(memo, step.cfg) }
	local edit = step.edit
	local edited, old = edit and memo[edit.at], nil
	if edited then
		old = edited[edit.key]
		edited[edit.key] = build(memo, edit.to)
	end
	resetSnapshot()
	registerAll(store)
	registerAll(query.cfg)
	if step.method == "EvalMod" then registerAll(query.names[1]) end
	local failure = compare(handles[store], store, query)
	if edited then edited[edit.key] = old end
	return failure
end
local function isOneOf(list, value)
	for _, entry in ipairs(list) do if entry == value then return true end end
end
local function compareJournal(handles, journal)
	for _, handle in ipairs(handles) do
		for _, entry in ipairs(journal) do
			local at = entry.store
			while at and not handle.reach[at] do at = at.parent end
			local failure = at and compareRows(handle, at, entry.name)
			if failure then return failure end
		end
	end
end
-- Makes the same change on every pack that holds the store and on the pinned store. journal keeps
-- what undoes it. A refused write must change nothing.
local function runWrite(handles, memo, step, journal)
	local store, value = build(memo, step.store), build(memo, step.value)
	if value == "nil" then value = nil end
	local targets, refused = {}, 0
	local function failure(message) return { kind = "write "..step.write, message = message } end
	local function send(handle, at)
		local native, unsupported = handle.native, api.counts.unsupported
		local reasons = step.var and {} or excuses(handle, value, {})
		local ok, message = pcall(native[step.write], native, at, step.var or value, value)
		targets[#targets + 1] = handle
		if not ok then
			refused = refused + 1
			return not isRefusal(handle, reasons, unsupported) and failure("native raised: "..tostring(message)) or nil
		end
		for reason in pairs(reasons) do handle.excuse[reason] = true end
		return native:status() and failure("status "..native:status().." after a write")
	end
	resetSnapshot()
	registerAll(store)
	registerAll(value)
	for _, handle in ipairs(handles) do
		local failed = handle.reach[store] and send(handle, store)
		if failed then return failed end
	end
	if #changes() > 0 then return failure("changed a Lua table") end
	if refused > 0 and refused < #targets then return failure("refused by only some packs") end
	if refused > 0 then bump(totals.steps, "refused write")
	elseif step.write == "setCondition" then store.conditions[step.var] = value
	elseif step.write == "setMultiplier" then store.multipliers[step.var] = value
	elseif step.write == "append" or not store:ReplaceModInternal(value) then store:AddMod(value)
	else
		-- It may have landed in a parent that another pack holds without this store.
		local owner = store
		while not isOneOf(owner.mods and owner.mods[value.name] or owner, value) do owner = owner.parent end
		for _, handle in ipairs(handles) do
			local failed = not handle.reach[store] and handle.reach[owner] and send(handle, owner)
			if failed or refused > 0 then return failed or failure("refused by only some packs") end
		end
	end
	local entry = { store = store, name = step.var or value.name, undo = changes() }
	journal[#journal + 1] = entry
	return compareJournal(targets, { entry })
end
-- The actor's number, or nil in a pack without it and in one that the store refused.
local function packedActor(handle, actor)
	return handle.native.pointer and handle.native.arena.actors.map[actor]
end
-- output[stat] = value on the Lua table and in every pack that holds the actor
local function runOutput(handles, memo, step, journal)
	local store, value = build(memo, step.store), step.value
	if value == "nil" then value = nil end
	local actor = store.actor
	if not actor.output then return end
	resetSnapshot()
	registerAll(store)
	local kind = value == nil and 0 or value == false and 1 or value == true and 2 or 3
	for _, handle in ipairs(handles) do
		local id = packedActor(handle, actor)
		if id and lib.pob_calc_set_output(handle.native.pointer, id, step.stat, #step.stat, kind, kind == 3 and value or 0) ~= 0 then
			return { kind = "write setOutput", message = "refused" }
		end
	end
	actor.output[step.stat] = value
	journal[#journal + 1] = { store = store, name = step.stat, undo = changes() }
	bump(totals.steps, "setOutput")
end
-- skillData.ManaReservedBase of skills, some twice, then what ManaReservedPercent makes of it.
-- runReset asks again.
local function runReserved(handles, memo, step, journal)
	local store = build(memo, step.store)
	local actor = store.actor
	resetSnapshot()
	registerAll(store)
	for _, write in ipairs(step.writes) do
		local skill = actor.activeSkillList[write.skill]
		for _, handle in ipairs(handles) do
			local id = packedActor(handle, actor)
			if id and lib.pob_calc_set_mana_reserved(handle.native.pointer, id, write.skill - 1, write.value) ~= 0 then
				return { kind = "write setManaReserved", message = "refused" }
			end
		end
		skill.skillData.ManaReservedBase = write.value
	end
	journal[#journal + 1] = { store = store, name = "Mana", undo = changes(), query = step.query }
	if not handles[store] then return end
	local ok, percent = pcall(store.GetStat, store, "ManaReservedPercent", step.query.cfg)
	if ok and percent > 0 then bump(totals.steps, "setManaReserved") end
	return runQuery(handles, memo, step.query)
end
-- NewMod or ReplaceMod with the value, source, masks and tags of a stored modifier. Skips what
-- the native calculation refuses.
local function runCopy(handles, memo, step, journal)
	local store, mod = build(memo, step.store), build(memo, step.row)
	local name, isConverted = step.name or mod.name, step.multiplier ~= 1
	if type(mod.value) == "table" or type(mod.flags) ~= "number" or type(mod.keywordFlags) ~= "number" then return end
	if mod[1] == nil and mod[2] ~= nil then return end
	for _, tag in ipairs(mod) do
		if type(tag) ~= "table" then return end
		-- The copied tag would receive the divisor that the native side stores in the old one.
		if isConverted and (tag.divVar or tag.actor == "parent" and tag.varList) then return end
	end
	local targets = {}
	for _, handle in ipairs(handles) do
		local a, at = handle.native.arena, store
		while at and not a.stores.map[at] do at = at.parent end
		if at then
			-- A pack without the store itself cannot tell where a replacement lands.
			if at ~= store and step.replaces then return end
			if at == store then
				if not handle.native.pointer or not a.rows.map[mod] or not a.strings.map[name] then return end
				targets[#targets + 1] = handle
			end
		end
	end
	local ok, new = pcall(function()
		return modLib.createMod(name, mod.type, mod.value, mod.source, mod.flags, mod.keywordFlags,
			unpack(isConverted and calcLib.getConvertedModTags(mod, step.multiplier, step.minionMods) or mod))
	end)
	local precision = data.highPrecisionMods[name] and data.highPrecisionMods[name].MORE or 0xFFFFFFFF
	resetSnapshot()
	registerAll(store)
	for _, handle in ipairs(targets) do
		local a = handle.native.arena
		local id = lib.pob_calc_copy_mod(handle.native.pointer, a.stores.map[store], a.rows.map[mod], a.strings.map[name],
			step.multiplier, step.minionMods, step.replaces, precision)
		if ok ~= (id ~= 0xFFFFFFFF) then return { kind = "write copyMod", message = ok and "refused" or "accepted what Lua cannot copy" } end
		if ok then
			assert(id == a.rows.n, "Row numbers are out of step")
			a.rows.list[id], a.rows.map[new], a.rows.n = new, id, id + 1
		end
	end
	if not ok then return bump(totals.steps, "copyMod that raises") end
	if not step.replaces or not store:ReplaceModInternal(new) then store:AddMod(new) end
	local entry = { store = store, name = name, undo = changes() }
	journal[#journal + 1] = entry
	bump(totals.steps, step.replaces and "copyMod replacing" or "copyMod")
	return compareJournal(targets, { entry })
end
local function runReset(handles, memo, journal)
	for i = #journal, 1, -1 do undo(journal[i].undo) end
	for _, handle in ipairs(handles) do
		handle.native:reset()
		handle.excuse = {}
	end
	local failure = compareJournal(handles, journal)
	for _, entry in ipairs(journal) do
		if entry.query and handles[entry.store] then failure = failure or runQuery(handles, memo, entry.query) end
	end
	for i = #journal, 1, -1 do journal[i] = nil end
	return failure
end

local function runCase(case)
	local memo = {}
	for phaseIndex, phase in ipairs(case.phases) do
		for _, op in ipairs(phase.ops) do mutate(memo, op) end
		-- Filled in order, and indexed by store
		local handles, journal = {}, {}
		for _, context in ipairs(phase.contexts) do
			local store = build(memo, context)
			if not handles[store] then
				local handle = open(store, registerAll)
				handles[#handles + 1], handles[store] = handle, handle
			end
		end
		for stepIndex, step in ipairs(phase.steps) do
			local failure
			if step.reset then failure = runReset(handles, memo, journal)
			elseif step.write == "setOutput" then failure = runOutput(handles, memo, step, journal)
			elseif step.write == "setManaReserved" then failure = runReserved(handles, memo, step, journal)
			elseif step.write == "copyMod" then failure = runCopy(handles, memo, step, journal)
			elseif step.write then failure = runWrite(handles, memo, step, journal)
			else failure = runQuery(handles, memo, step) end
			if failure then
				failure.at = ("phase %d step %d"):format(phaseIndex, stepIndex)
				return failure
			end
			local kind = step.reset and "reset" or step.write or step.kind
			if kind and kind ~= "setOutput" and kind ~= "copyMod" and kind ~= "setManaReserved" then bump(totals.steps, kind) end
		end
		for _, handle in ipairs(handles) do handle.native:free() end
	end
end
local function tryCase(case)
	local ok, failure = pcall(runCase, case)
	if ok then return failure end
	return { kind = tostring(failure):gsub("0x%x+", ""), message = "raised", at = "outside a comparison" }
end

-- Removes one table entry at a time while the same kind of failure remains.
local function shrink(case, kind)
	local trials, changed = 0, true
	while changed do
		changed = false
		local seen, order = {}, {}
		local function visit(t)
			if seen[t] then return end
			seen[t] = true
			order[#order + 1] = t
			for _, key in ipairs(sortedKeys(t)) do if type(t[key]) == "table" then visit(t[key]) end end
		end
		visit(case)
		for _, t in ipairs(order) do
			local keys = sortedKeys(t)
			for i = #keys, 1, -1 do
				local key, old = keys[i], t[keys[i]]
				if trials == 6000 then return end
				trials = trials + 1
				local array = type(key) == "number" and key >= 1 and key <= #t
				if array then table.remove(t, key) else t[key] = nil end
				local failure = tryCase(case)
				if failure and failure.kind == kind then changed = true
				elseif array then table.insert(t, key, old)
				else t[key] = old end
			end
		end
	end
end

local function coverage(label, isStrict)
	totals.steps["typed query"], totals.steps["query without a typed call"] = typed.compared, typed.skipped > 0 and typed.skipped or nil
	typed.compared, typed.skipped = 0, 0
	log(("%s | %d comparisons | %d where both raised | %d packs | %d tag.div writes | %d mutations before packing"):format(
		label, totals.compared, totals.errors, totals.packs, totals.divWrites, totals.mutations))
	for _, name in ipairs({ "methods", "informative", "passed", "failed", "steps", "refused" }) do
		local parts = {}
		for _, key in ipairs(sortedKeys(totals[name])) do parts[#parts + 1] = key.." "..totals[name][key] end
		log("  "..name..": "..(parts[1] and table.concat(parts, ", ") or "none"))
	end
	if not isStrict then return end
	for _, entry in ipairs({ { shape, "methods" }, { required.type, "passed" }, { required.canFail, "failed" }, { required.field, "fields" }, { required.cfg, "cfg" },
		{ { append = 1, replace = 1, setCondition = 1, setMultiplier = 1, reset = 1, ["refused write"] = 1,
			["EvalMod packed"] = 1, ["EvalMod edited"] = 1, ["EvalMod foreign"] = 1,
			setOutput = 1, setManaReserved = 1, copyMod = 1, ["copyMod replacing"] = 1, ["typed query"] = 1 }, "steps" } }) do
		for key in pairs(entry[1]) do assert(totals[entry[2]][key], label.." never covered "..entry[2].." "..key) end
	end
end

local function randomised(seed, count)
	resetTotals()
	for index = 0, count - 1 do
		local case = generate(seed + index)
		local failure = tryCase(case)
		if failure then
			shrink(case, failure.kind)
			local small = tryCase(case) or { message = "not reproducible", at = "" }
			error(("Store parity failure with seed %d at %s, %s: %s\n  shrunk to %s: %s\n  %s"):format(
				seed + index, failure.at, failure.kind, failure.message, small.at, small.message, describe(case)), 0)
		end
	end
	log(("Randomised | seeds %d to %d"):format(seed, seed + count - 1))
	coverage("Randomised", count >= 1000) -- A few cases cannot cover everything.
end

-- Replay. The live calculation runs pinned classes and calculation modules. Each outermost query
-- is compared at the point where it is made.
local originals = {}
local function signature(value, out, depth)
	if type(value) ~= "table" then out[#out + 1] = scalar(value) return end
	if depth > 6 then out[#out + 1] = tostring(value) return end
	out[#out + 1] = "{"
	for _, key in ipairs(sortedKeys(value)) do
		if not (key == "div" and value.divVar) then
			out[#out + 1] = scalar(key)
			signature(rawget(value, key), out, depth + 1)
		end
	end
	out[#out + 1] = "}"
end
local cfgFields = sortedKeys(required.cfg)
local byIdentity = { skillStats = true, skillGem = true, skillGrantedEffect = true, item = true }
-- Visits each store of the chain, then its rows with one of the queried names.
local function eachRow(store, query, visit)
	while store do
		visit(store.mods and "ModDB" or "ModList")
		for i = 1, query.n do
			local name = query.names[i]
			if shape[query.method] == "var" then name = (query.method == "GetCondition" and "Condition:" or "Multiplier:")..tostring(name) end
			local rows = not store.mods and store or name ~= nil and store.mods[name] or {}
			for j = 1, #rows do if rows[j].name == name then visit(rows[j]) end end
		end
		store = store.parent
	end
end
-- Two queries are the same when method, type, names, cfg contents, the rows of the requested
-- names in every chained store, every nested lookup with its answer, and the result agree.
local function identify(rec, store, query, ok, result)
	local out = { query.method, scalar(query.modType), query.cfg and "cfg" or tostring(query.cfg) }
	for i = 1, query.n do signature(query.names[i], out, 0) end
	if type(query.cfg) == "table" then
		for _, field in ipairs(cfgFields) do
			local value = query.cfg[field]
			if value ~= nil then
				out[#out + 1] = field
				if byIdentity[field] then
					rec.keep[value] = true
					out[#out + 1] = tostring(value)
				else
					signature(value, out, 5)
					local meta = type(value) == "table" and getmetatable(value)
					if meta then signature(meta.__index, out, 5) end
				end
			end
		end
	end
	eachRow(store, query, function(row) signature(row, out, 0) end)
	for i = 1, rec.nested do out[#out + 1] = rec.lookups[i] end
	signature(ok and result or "error", out, 3)
	return table.concat(out, "\1")
end

local function startRecorder(label)
	local rec = { depth = 0, seen = 0, nestedSeen = 0, distinct = 0, repeats = 0, limited = 0, counts = {}, lookups = {}, nested = 0, keep = {} }
	local function check(store, query)
		-- Return to the state before the query.
		for i = trace.n, 1, -1 do
			if trace.tag[i].divVar then trace.tag[i].div = trace.div[i] or nil end
		end
		local handle = open(store, registerStore)
		registerCfg(query.cfg)
		if query.method == "EvalMod" then registerMod(query.names[1], 0) end
		local failure = compare(handle, store, query)
		handle.native:free()
		if not failure then return end
		local rows = {}
		eachRow(store, query, function(row) rows[#rows + 1] = row end)
		rec.failure = ("Store parity failure in %s, %s%s: %s\n  cfg %s\n  rows %s"):format(label, failure.kind, describe({ query.modType or "-", query.names }, 400),
			failure.message, describe(query.cfg, 600), describe(rows, 2500))
	end
	for _, className in ipairs({ "ModDB", "ModList" }) do
		local class = common.classes[className]
		originals[className] = {}
		for _, method in ipairs(queryMethods) do
			local original, kind = assert(class[method]), shape[method]
			originals[className][method] = original
			class[method] = function(self, ...)
				if rec.depth > 0 then
					rec.nestedSeen = rec.nestedSeen + 1
					if kind ~= "var" then return original(self, ...) end
					local result = original(self, ...)
					rec.nested = rec.nested + 1
					rec.lookups[rec.nested] = method..scalar((...))..scalar(result)
					return result
				end
				-- The native store does not take the caller's global limits.
				if kind == "mod" and select(3, ...) ~= nil then rec.limited = rec.limited + 1 return original(self, ...) end
				rec.depth, rec.nested, trace.n = 1, 0, 0
				rec.seen = rec.seen + 1
				local result = results(pcall(original, self, ...))
				local query = { method = method }
				if kind == "type" then
					query.modType, query.cfg = ...
					query.n, query.names = math.max(select("#", ...) - 2, 0), { select(3, ...) }
				elseif kind == "cfg" then
					query.cfg, query.n, query.names = (...), math.max(select("#", ...) - 1, 0), { select(2, ...) }
				else
					local first, cfg, noMod = ...
					query.names, query.cfg, query.n, query.modType = { first }, cfg, 1, noMod and true or nil
				end
				local id = identify(rec, self, query, result.ok, result.value)
				local count = (rec.counts[id] or 0) + 1
				rec.counts[id] = count
				-- Repeats are compared again at 8, 64 and 512 in case the key misses an input.
				if not rec.failure and (count == 1 or count == 8 or count == 64 or count == 512) then
					rec[count == 1 and "distinct" or "repeats"] = rec[count == 1 and "distinct" or "repeats"] + 1
					local ok, message = pcall(check, self, query)
					if not ok then rec.failure = label..": "..tostring(message) end
				end
				rec.depth = 0
				if not result.ok then error(result.value, 0) end
				return unpack({ result.value }, 1, result.n)
			end
		end
	end
	return rec
end
local function stopRecorder()
	for className, methods in pairs(originals) do
		for name, method in pairs(methods) do common.classes[className][name] = method end
	end
end

local calcs = require("Modules.CalcBase")
local function installPinnedCalcs()
	for _, module in ipairs({ "CalcSetup", "CalcDefence", "CalcOffence", "Calcs" }) do
		assert(loadstring(assert(_G["reference"..module], "Pass the pinned "..module.." source"), "@reference/"..module..".lua"))()
	end
end

local function isCandidate(node)
	return node.modList and #node.modList > 0 and (node.type == "Normal" or node.type == "Notable" or node.type == "Keystone")
end
local function live() return __mainObject__.main.modes["BUILD"] end
local function refresh()
	live().buildFlag = true
	runCallback("OnFrame")
	runCallback("OnFrame")
	assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
end
local function includeAll()
	for _, group in ipairs(live().skillsTab.socketGroupList) do group.includeInFullDPS = true end
	refresh()
end
local function skills(...)
	for _, text in ipairs({ ... }) do live().skillsTab:PasteSocketGroup(text) end
	for _, group in ipairs(live().skillsTab.socketGroupList) do
		for _, gem in ipairs(group.gemList) do assert(not gem.errMsg, gem.errMsg) end
	end
	includeAll()
end
local function config(text, inputs)
	local tab = live().configTab
	tab.input.customMods = text
	for key, value in pairs(inputs) do
		assert(tab.varControls[key], "Unknown configuration option "..key)
		tab.input[key] = value
	end
	tab:BuildModList()
	refresh()
end
local function equip(slot, base, ...)
	local item = new("Item"):Item("Rarity: RARE\nTest "..slot.."\n"..base.."\n--------\nItem Level: 80\n--------\n"..table.concat({ ... }, "\n").."\n")
	assert(item.base, "Unknown item base "..base)
	live().itemsTab:AddItem(item, true)
	assert(live().itemsTab.slots[slot], "Unknown slot "..slot):SetSelItemId(item.id)
end
local function allocate()
	local target
	for id, node in pairs(live().spec.nodes) do
		if node.type == "Notable" and not node.alloc and node.pathDist and node.pathDist >= 3 and node.pathDist < 1000
			and (not target or node.pathDist < target.pathDist or node.pathDist == target.pathDist and id < target.id) then target = node end
	end
	live().spec:AllocNode(assert(target))
	refresh()
end
local function worn()
	equip("Helmet", "Rusted Greathelm", "+60 to maximum Life", "20% increased Evasion Rating while on Low Life")
	equip("Body Armour", "Rusted Cuirass", "+10% to all Elemental Resistances", "Evasion Rating is doubled if you have not been Hit Recently")
	equip("Gloves", "Stocky Mitts", "+20 to Strength", "Adds 3 to 5 Fire Damage to Attacks")
	equip("Boots", "Rough Greaves", "+30% to Fire Resistance", "10% increased Movement Speed while on Full Life")
	equip("Belt", "Rawhide Belt", "+15 to Strength", "Body Armour grants +75% to Fire Resistance")
	equip("Ring 1", "Sapphire Ring", "+25 to maximum Mana", "10% increased Poison Duration for each Poison you have inflicted Recently, up to a maximum of 100%")
	equip("Ring 2", "Topaz Ring", "20% increased Cast Speed", "3% chance to deal Double Damage")
	equip("Amulet", "Gold Amulet", "+10 to Spirit", "10% increased Spell Damage per 100 maximum Mana")
	refresh()
end
local conditional = table.concat({
	"Chaos Resistance is doubled", "Accuracy Rating is Doubled", "Presence Radius is doubled", "Flammability Magnitude is doubled",
	"Stun Threshold is Doubled while Blocking", "Evasion Rating is doubled while Sprinting",
	"Arrows gain Critical Damage Bonus as they travel farther, up to 50% increased Critical Damage Bonus after 7 metres",
	"Add 10% of maximum Energy Shield to your Ailment Threshold", "25% of Maximum Life taken as Chaos Damage per second",
	"+1 to Minimum Power Charges while you have at least 150 Devotion", "Temporary Minion Skills have +1 to Limit of Minions summoned",
	"Arrows deal 50% increased Damage with Hits to Targets they Pierce", "20% increased Damage with Hits against Enemies that are on Low Life",
	"10% increased Damage per Power Charge", "30% increased Damage if you've Killed Recently", "Minions deal 20% increased Damage",
}, "\n")
-- Mods that make the hazards bind in a live calculation: shared limits, fractions that round
-- differently per store, conditions that are stored as false, and every tag type on real cfgs.
local function inject()
	local list = live().configTab.modList
	local function add(name, kind, value, ...) list:NewMod(name, kind, value, "Custom", ...) end
	for _, value in ipairs({ 0.1, 0.2, 0.3, 0.7 }) do
		for _, name in ipairs({ "Damage", "Life", "Speed", "Mana" }) do add(name, "INC", value) end
		for _, name in ipairs({ "Damage", "Speed", "SupportManaMultiplier", "SupportManaMultiplier", "Life" }) do add(name, "MORE", value + 3.333) end
	end
	add("Multiplier:StoreStack", "BASE", 7)
	add("Multiplier:StoreDivisor", "BASE", 2)
	add("Multiplier:StoreZero", "OVERRIDE", 0)
	add("Multiplier:StoreTenths", "BASE", 0.3)
	add("Multiplier:StoreZero", "BASE", 4)
	local stack = { type = "Multiplier", var = "StoreStack" }
	local function tagged(extra)
		local tag = copyTable(stack)
		for key, value in pairs(extra) do tag[key] = value end
		return tag
	end
	for _, name in ipairs({ "Damage", "Life", "SpellDamage", "ProjectileDamage" }) do
		for _, row in ipairs({
			{ 10, tagged({ globalLimit = 100, globalLimitKey = "StoreLimit" }) }, { 6, tagged({ globalLimit = 100, globalLimitKey = "StoreLimit" }) },
			{ 3, tagged({ limit = 11, limitTotal = true }) }, { 3, tagged({ limit = 5 }) }, { 3, tagged({ divVar = "StoreDivisor" }) },
			{ -3, tagged({ limit = -4, limitNegTotal = true, base = 0.5 }) }, { 2, tagged({ div = 3, invert = true }) }, { 4, tagged({ limit = 5, invert = true }) },
			{ 9, { type = "Multiplier", var = "StoreZero" } }, { 8, { type = "Multiplier", var = "StoreTenths", div = 0.1 } },
			{ 13, tagged({ limitActor = "ghost", limitVar = "StoreStack" }) }, { 1, tagged({ actor = "enemy" }) }, { "0x10" },
			{ 1, { type = "PerStat", stat = "Life", div = 7, actor = "parent" } }, { 1, { type = "PercentStat", stat = "Mana", percent = 3, limit = 9, limitTotal = true } },
			{ 1, { type = "MultiplierThreshold", var = "StoreStack", threshold = 7 } }, { 1, { type = "MultiplierThreshold", var = "StoreStack", threshold = 7, upper = true } },
			{ 1, { type = "StatThreshold", stat = "Life", threshold = 1 } }, { 1, { type = "Limit", limit = 0.5 } },
			{ 1, { type = "KeywordFlagAnd", keywordFlags = KeywordFlag.Hit } }, { 1, { type = "SkillId", skillId = "FireballPlayer" } },
			{ 1, { type = "DistanceRamp", ramp = { { 0, 2 }, { 20, 1 } } } },
		}) do add(name, "INC", row[1], row[2]) end
		add(name, "INC", 17, 2 ^ 31, 0)
		add(name, "INC", 1, ModFlag.Hit, 0, { type = "ModFlagOr", modFlags = ModFlag.Spell + ModFlag.Attack })
		add(name, "INC", 1, 0, KeywordFlag.Spell + KeywordFlag.Fire + KeywordFlag.MatchAll)
		for _, neg in ipairs({ false, true }) do
			for index, tag in ipairs({
				{ type = "ActorCondition", actor = "enemy", var = "Unique" }, { type = "ActorCondition", actor = "parent", var = "Unique" }, { type = "ActorCondition", actor = "player", var = "CriticalStrike" },
				{ type = "ItemCondition", itemSlot = "Ring", bothSlots = true, rarityCond = "RARE" }, { type = "ItemCondition", itemSlot = "Helmet", searchCond = "Life" },
				{ type = "SkillName", skillName = "Fireball" }, { type = "SkillName", skillName = "arrow", partialMatch = true },
				{ type = "SkillName", skillName = "Fireball", includeTransfigured = true }, { type = "SkillPart", skillPart = 1 },
				{ type = "SkillType", skillType = SkillType.Spell }, { type = "SkillType", skillTypeList = { SkillType.Attack, SkillType.Projectile } },
				{ type = "GemTag", gemTag = "Fire" }, { type = "BaseFlag", baseFlag = "projectile" }, { type = "SlotName", slotName = "Weapon 1" },
				{ type = "SocketedIn", slotName = "Weapon 1", keyword = "fire" }, { type = "MonsterTag", monsterTag = "undead" },
			}) do
				tag.neg = neg or nil
				add(name, "INC", index * 1.37 + (neg and 0.41 or 0), tag)
			end
			for index, var in ipairs({ "LowLife", "FullLife", "LowMana", "CriticalStrike", "MainHandAttack", "Moving", "StoreScoped", "StoreZeroFlag" }) do
				add(name, "INC", index * 2.53 + (neg and 0.67 or 0), { type = "Condition", var = var, neg = neg or nil })
			end
		end
	end
	add("Condition:LowLife", "FLAG", true)
	add("Condition:LowMana", "FLAG", true)
	add("Condition:StoreZeroFlag", "FLAG", 0)
	add("Condition:StoreScoped", "FLAG", true, ModFlag.Spell)
	add("MinionModifier", "LIST", { mod = modLib.createMod("Damage", "INC", 4, "Custom", { type = "MonsterTag", monsterTag = "undead" }) })
	add("MinionModifier", "LIST", { mod = modLib.createMod("Damage", "INC", 4, "Custom") }, tagged({}))
end
-- Name, skill groups, weapon, configuration, and what else to add. With a configuration it wears items.
local wand = { "Withered Wand", "40% increased Spell Damage", "10% increased Critical Hit Chance for Spells" }
local builds = {}
for _, entry in ipairs({
	{ "Hazards", { "Fireball 20/0  1\nControlled Destruction 1/0  1\nMagnified Area I 1/0  1", "Skeletal Sniper 20/0  1" },
		wand, { usePowerCharges = true, conditionKilledRecently = true, enemyDistance = 10 }, inject },
	{ "Minion", { "Skeletal Sniper 20/0  1" } },
	{ "Items", { "Fireball 20/0  1\nControlled Destruction 1/0  1", "Contagion 20/0  1", "Essence Drain 20/0  1\nDecay 1/0  1", "Despair 20/0  1" },
		nil, { usePowerCharges = true, conditionKilledRecently = true, enemyDistance = 50 } },
	{ "Triggers", { "Cast on Critical 20/0  1\nArc 20/0  1\nComet 20/0  1", "Cast on Dodge 20/0  1\nSpark 20/0  1", "Arctic Armour 20/0  1\nClarity I 1/0  1" },
		wand, { conditionCritRecently = true } },
	{ "Army", { "Spectre: Lightless Abomination 20/0  1", "Skeletal Sniper 20/0  1", "Companion: Lightless Moray 20/0  1\nLoyalty 1/0  1", "Fireball 20/0  1" },
		nil, { conditionKilledRecently = true } },
	{ "Attack", { "Lightning Arrow 20/0  1\nPierce I 1/0  1\nRage I 1/0  1", "Barrage 20/0  1", "Escape Shot 20/0  1", "Herald of Blood 20/0  1" },
		{ "Crude Bow", "Adds 10 to 20 Physical Damage", "+20 to Intelligence" }, { enemyDistance = 40, conditionEnemyChilled = true } },
}) do
	builds[#builds + 1] = { entry[1], function()
		newBuild()
		if entry[3] then equip("Weapon 1", unpack(entry[3])) end
		skills(unpack(entry[2]))
		if entry[4] then
			worn()
			config(conditional, entry[4])
		end
		allocate()
		if entry[5] then entry[5]() end
	end }
end
for file in assert(io.popen("dir /b ..\\native\\audit\\fixtures\\*.xml")):lines() do
	local name = assert(file:match("^(.-)%.xml"))
	builds[#builds + 1] = { name, function()
		local input = assert(io.open("../native/audit/fixtures/"..name..".xml", "rb"))
		loadBuildFromXML(input:read("*a"), name)
		input:close()
		includeAll()
		-- Some fixtures have no damaging skill or no passive to remove. These stay in memory.
		local removable, skill
		for _, node in pairs(live().spec.allocNodes) do removable = removable or isCandidate(node) end
		for _, group in ipairs(live().skillsTab.socketGroupList) do skill = skill or #group.gemList > 0 end
		if not skill then skills("Fireball 20/0  1") end
		if not removable then allocate() end
	end }
end

local function replay(label, setup)
	wipeGlobalCache()
	setup()
	resetTotals()
	local spec = live().spec
	local nodes = { add = {}, remove = {} }
	for _, id in ipairs(sortedKeys(spec.nodes)) do
		local node = spec.nodes[id]
		if isCandidate(node) then table.insert(spec.allocNodes[id] and nodes.remove or nodes.add, node) end
	end
	local rec = startRecorder(label)
	local tried, withDps, withEhp = { add = 0, remove = 0 }, 0, 0
	local ok, message = xpcall(function()
		local calculate = calcs.getMiscCalculator(live())
		local function try(kind, count)
			for i = 1, #nodes[kind], math.max(1, math.floor(#nodes[kind] / count)) do
				if tried[kind] >= count then break end
				local result = calculate({ [kind.."Nodes"] = { [nodes[kind][i]] = true } }, true, nil, false)
				if (result.FullDPS or 0) > 0 then withDps = withDps + 1 end
				if (result.TotalEHP or 0) > 0 then withEhp = withEhp + 1 end
				tried[kind] = tried[kind] + 1
			end
		end
		try("remove", 8)
		try("add", 32 - tried.remove)
		-- The breakdown modes make queries that the calculator does not.
		live().calcsTab:BuildOutput()
	end, debug.traceback)
	stopRecorder()
	assert(ok, message)
	if rec.failure then error(rec.failure, 0) end
	log(("%s | %d adding + %d removing candidates, %d with EHP, %d with Full DPS | queries seen %d (and %d nested in them), distinct %d, compared again %d | EvalMod calls with the caller's limits, not compared: %d"):format(
		label, tried.add, tried.remove, withEhp, withDps, rec.seen, rec.nestedSeen, rec.distinct, rec.repeats, rec.limited))
	coverage(label)
	local refused = 0
	for _, count in pairs(totals.refused) do refused = refused + count end
	assert(totals.compared + refused == rec.distinct + rec.repeats, "Lost a comparison")
	assert(tried.add + tried.remove >= 30 and tried.remove > 0, label.." has too few candidates")
	assert(withEhp > 0 and withDps > 0, label.." has no EHP or Full DPS")
end

-- The success line needs the whole random run and these builds. Any smaller run says so.
local fullCount, core = 20000, { "Equipped", "Minion", "Triggers", "Hazards" }
local mode, count, only = os.getenv("POB_STORE_MODE"), tonumber(os.getenv("POB_STORE_CASES") or fullCount), os.getenv("POB_STORE_BUILDS")
assert(count and count >= 1, "POB_STORE_CASES must be positive")
local isFull, ran = mode == "all" and count >= fullCount, {}
if mode ~= "replay" then randomised(tonumber(os.getenv("POB_STORE_SEED") or 1), count) end
if mode ~= "random" then
	installPinnedCalcs()
	for _, entry in ipairs(builds) do
		if not only or (","..only..","):find(","..entry[1]..",", 1, true) then
			replay(entry[1], entry[2])
			ran[#ran + 1], ran[entry[1]] = entry[1], true
		end
	end
	assert(#ran > 0, "No build matches POB_STORE_BUILDS")
end
for _, name in ipairs(core) do isFull = isFull and ran[name] end
log(isFull and "Native store matched the pinned Lua classes"
	or ("Partial store run without differences | %d random cases | builds: %s"):format(mode == "replay" and 0 or count, ran[1] and table.concat(ran, ", ") or "none"))
