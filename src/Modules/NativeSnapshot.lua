-- Path of Building
--
-- Module: Native Snapshot
-- Packs the passive nodes of a build for native/src/snapshot.rs. The rankings use
-- it (NativeRanking.lua), and with POB_SNAPSHOT_SHADOW=1 a worker checks it:
--
-- Once per worker calculator, an extra empty addition captures the copyBase
-- state, the passive nodes and the nodes that items grant. Every later
-- candidate runs in Lua unchanged. Its passive-node results are then compared
-- with Rust: env.allocNodes order and the rows of both
-- buildModListForNodeList calls, the Multiplier:Allocated* rows, the plain
-- predicate and the shared base buckets. The calculation result is the Lua one.
--
local ffi = require("ffi")
local calcs = require("Modules.CalcBase")
local pairs, ipairs, type, rawequal = pairs, ipairs, type, rawequal

ffi.cdef[[
typedef struct PobSnapshot PobSnapshot;
typedef struct { uint32_t code, padding; double value; } PobSnapCounter;
typedef struct {
	uint32_t reason, padding;
	const uint32_t *order[2]; size_t orderLen[2];
	const uint32_t *rows[2]; size_t rowsLen[2];
	const PobSnapCounter *counters; size_t countersLen;
	const char *message; size_t messageLen;
} PobSnapResult;
typedef struct {
	uint32_t storeRow, name, kind, valueKind;
	uint64_t value;
	int64_t flags, keywords;
	uint32_t source, tags, bits, padding;
} PobSnapRow;
int pob_snapshot_load(const uint8_t *, size_t, PobSnapshot **, const char **, size_t *);
int pob_snapshot_candidate(PobSnapshot *, const int32_t *, size_t, PobSnapResult *);
size_t pob_snapshot_rows(const PobSnapshot *, PobSnapRow *, size_t);
size_t pob_snapshot_plain(const PobSnapshot *, uint8_t *, size_t);
void pob_snapshot_refusals(const PobSnapshot *, uint64_t *);
void pob_snapshot_free(PobSnapshot *);
typedef union { double number; uint32_t words[2]; } PobSnapNumber;
typedef union { int64_t mask; uint32_t words[2]; } PobSnapMask;
]]

local VERSION = 1
local NONE = 0xFFFFFFFF
local REASONS = { [0] = "accepted", "snapshot_radius", "store_unsupported", "radius_jewel", "jewel_socket",
	"retired_node_not_plain", "unsupported_row", "small_passive_effect", "base_unstable", "path_order", "item_interaction",
	"node_mastery", "node_granted_passive", "node_keystone", "node_alloc_mode", "node_parent", "node_special_name",
	"node_parsed_line", "node_weapon_set_tag" }
local COUNTERS = { [0] = "Multiplier:AllocatedNotable", "Multiplier:AllocatedConnectedNotable",
	"Multiplier:AllocatedMastery", "Multiplier:AllocatedMasteryType", "Multiplier:AllocatedLifeMastery" }
local NODE_TYPES = { Normal = 0, Notable = 1, Keystone = 2, Mastery = 3, Socket = 4 }
local ROW_UNSUPPORTED, ROW_PARSED_LINE, ROW_WEAPON_SET = 1, 2, 4
local number = ffi.new("PobSnapNumber")
local maskWords = ffi.new("PobSnapMask")
local wordArray = ffi.typeof("uint32_t[?]")

local M = { stats = nil, countOnly = false, label = "candidate" }

local function newStats()
	return { candidates = 0, compared = 0, mismatches = 0, refused = { }, sets = { }, snapshots = 0, baseChecks = 0, envs = 0, reevaluated = 0, details = { },
		tagged = { candidates = 0, accepted = 0, fractional = 0, multi = 0, removed = 0, nested = 0 } }
end
M.stats = newStats()

---------------------------------------------------------------------------
-- Words

local function newWriter()
	return { buf = wordArray(4096), cap = 4096, n = 0 }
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
	assert(type(word) == "number" and word % 1 == 0 and word >= 0 and word <= NONE, "NativeSnapshot: bad word")
	reserve(w, 1)
	w.buf[w.n] = word
	w.n = w.n + 1
end
local function putNumber(w, value)
	number.number = value
	reserve(w, 2)
	w.buf[w.n], w.buf[w.n + 1] = number.words[0], number.words[1]
	w.n = w.n + 2
end
local function putBytes(w, text)
	put(w, #text)
	local words = math.ceil(#text / 4)
	if words > 0 then
		reserve(w, words)
		w.buf[w.n + words - 1] = 0
		ffi.copy(w.buf + w.n, text, #text)
		w.n = w.n + words
	end
end
local function bits(value)
	number.number = value
	return bit.tohex(number.words[1]) .. bit.tohex(number.words[0])
end

---------------------------------------------------------------------------
-- Rows

local function tagCount(mod)
	local tags = 0
	for i in ipairs(mod) do tags = i end
	return tags
end
-- Nodes CalcSetup reads by ID while it equips items (CalcSetup.lua 1699)
local ITEM_READ = { [39935] = true }
-- Masks travel as i64 converted from the Lua number.
local function isMask(value)
	return type(value) == "number" and value % 1 == 0 and math.abs(value) < 2 ^ 53
end
local function maskHex(mask)
	maskWords.mask = mask
	return bit.tohex(maskWords.words[1]) .. bit.tohex(maskWords.words[0])
end
local function putMask(w, mask)
	maskWords.mask = mask
	put(w, maskWords.words[0])
	put(w, maskWords.words[1])
end
-- The checks NativeStore's row packer and the snapshot need, as row bits.
-- ROW_WEAPON_SET: a tag CalcSetup 361-371 edits in place (a Condition whose
-- var starts with WeaponSet). A var that is not a string makes that code
-- fail in Lua, so the row is unsupported.
local function rowBits(mod, tags)
	local unsupported = getmetatable(mod) ~= nil or #mod > tags or not isMask(mod.flags) or not isMask(mod.keywordFlags)
		or (mod.source ~= nil and type(mod.source) ~= "string")
	local kind = type(mod.value)
	unsupported = unsupported or not (kind == "nil" or kind == "boolean" or kind == "number" or kind == "string" or kind == "table")
	local weaponSet = false
	for j = 1, tags do
		local tag = mod[j]
		if type(tag) ~= "table" then
			unsupported = true
		elseif tag.type == "Condition" and tag.var then
			if type(tag.var) ~= "string" then unsupported = true
			elseif tag.var:match("^WeaponSet") then weaponSet = true end
		end
	end
	return (unsupported and ROW_UNSUPPORTED or 0) + (mod.parsedLine and ROW_PARSED_LINE or 0) + (weaponSet and ROW_WEAPON_SET or 0)
end
-- Structural text of a row's tags, in order, with nested tables (sorted
-- keys, numbers bitwise). Class instances and functions print as markers.
local function deepText(v, depth, seen)
	local t = type(v)
	if t == "number" then return "n" .. bits(v)
	elseif t == "string" then return "s" .. #v .. ":" .. v
	elseif t == "boolean" then return v and "T" or "F"
	elseif t == "nil" then return "-"
	elseif t ~= "table" then return t:sub(1, 1) end
	local class = getmetatable(v)
	if class and rawget(class, "_className") then return "<" .. class._className .. ">" end
	if depth <= 0 then return "{...}" end
	if seen[v] then return "{cycle}" end
	seen[v] = true
	local keys = { }
	for k in pairs(v) do keys[#keys + 1] = k end
	table.sort(keys, function(a, b)
		local ta, tb = type(a), type(b)
		if ta ~= tb then return ta < tb end
		if ta == "number" or ta == "string" then return a < b end
		return tostring(a) < tostring(b)
	end)
	local parts = { }
	for _, k in ipairs(keys) do parts[#parts + 1] = deepText(k, 1, seen) .. "=" .. deepText(v[k], depth - 1, seen) end
	seen[v] = nil
	return "{" .. table.concat(parts, ",") .. "}"
end
local function tagPrint(mod)
	local parts = { }
	for j = 1, tagCount(mod) do parts[j] = deepText(mod[j], 6, { }) end
	return table.concat(parts, ";")
end
M.tagPrint = tagPrint
local function maskText(value)
	return isMask(value) and maskHex(value) or "x" .. type(value)
end
-- Every field the snapshot holds for a row, as text. refs maps tables to ids.
local function fingerprint(mod, refs)
	local value, valueText = mod.value, nil
	if value == nil then valueText = "nil"
	elseif value == false then valueText = "false"
	elseif value == true then valueText = "true"
	elseif type(value) == "number" then valueText = "n" .. bits(value)
	elseif type(value) == "string" then valueText = "s" .. value
	else valueText = "t" .. tostring(refs[value]) end
	local tags = tagCount(mod)
	local source = mod.source
	return table.concat({ tostring(mod.name), tostring(mod.type), valueText, maskText(mod.flags), maskText(mod.keywordFlags),
		source == nil and "-" or type(source) == "string" and "s" .. source or "x", tags, rowBits(mod, tags) }, "|")
end

---------------------------------------------------------------------------
-- Snapshot packing

local function shallowCopy(t)
	local out = { }
	for k, v in pairs(t) do out[k] = v end
	return out
end

-- NativeStore packs the base stores and the context ModList that holds every
-- node row. Capture its buffer instead of loading a separate store handle.
local function packStores(ctx)
	local captured
	local proxy = {
		pob_store_load = function(data, size, out)
			captured = ffi.string(data, size)
			out[0] = nil
			return 0
		end,
		pob_store_free = function() end,
	}
	local handle = require("Modules.NativeStore")(proxy).pack(ctx)
	if handle.broken then return nil, nil, handle.broken end
	return captured, handle.arena
end

-- checks: also what only the shadow and the self-tests need. It costs more than the snapshot itself.
-- pack(rows): packs them with the build in place of packStores, and returns the arena, or nil and why not
local function buildSnapshot(lib, build, base, checks, pack)
	-- The final copyBase environment of the empty addition
	local env, rec
	for _, e in ipairs(base.list) do
		local r = base.envs[e]
		if r.shared and #r.calls == 2 then env, rec = e, r end
	end
	assert(env, "NativeSnapshot: no copyBase environment in the base pass")
	local spec = env.spec
	local snap = { lib = lib, spec = spec, checks = checks }

	-- Nodes in ID order. Allocated nodes use the allocNodes object, as CalcSetup does.
	local byId, ids = { }, { }
	local function addNode(id, node)
		if byId[id] then
			assert(rawequal(byId[id], node), "NativeSnapshot: two node objects with ID " .. id)
			return
		end
		byId[id] = node
		ids[#ids + 1] = id
	end
	for id, node in pairs(spec.allocNodes) do addNode(id, node) end
	for id, node in pairs(spec.nodes) do
		if not spec.allocNodes[id] then addNode(id, node) end
	end
	for _, g in ipairs(rec.granted) do addNode(g.id, g.node) end
	table.sort(ids)
	local nodeIndex, nodeList = { }, { }
	for i, id in ipairs(ids) do
		nodeIndex[byId[id]] = i - 1
		nodeList[i - 1] = byId[id]
	end

	local socketItem, radius = { }, { }
	for _, slot in pairs(build.itemsTab.slots) do
		local item = slot.nodeId and build.itemsTab.items[slot.selItemId]
		if item then
			socketItem[slot.nodeId] = true
			if item.jewelRadiusIndex then radius[slot.nodeId] = true end
		end
	end

	-- Row table, deduplicated by identity, and the ModList that holds it
	local rowIndex, rowList, rowCount, refs, refCount = { }, { }, 0, { }, 0
	local ctx = new("ModList"):ModList()
	local function row(mod)
		local id = rowIndex[mod]
		if id then return id end
		assert(type(mod) == "table", "NativeSnapshot: modifier is not a table")
		id, rowCount = rowCount, rowCount + 1
		rowIndex[mod], rowList[id] = id, mod
		ctx[rowCount] = mod
		if type(mod.value) == "table" and not refs[mod.value] then
			refs[mod.value], refCount = refCount, refCount + 1
		end
		return id
	end
	local nodeRows, nodeRowCount = { }, 0
	local function span(list)
		if not list then return NONE, NONE end
		local start = nodeRowCount
		for i = 1, #list do
			nodeRowCount = nodeRowCount + 1
			nodeRows[nodeRowCount] = row(list[i])
		end
		return start, nodeRowCount - start
	end
	local nodeWords = { }
	for i = 0, #ids - 1 do
		local node = nodeList[i]
		local rowsStart, rowsLen = span(node.modList)
		local captured = rec.nodeRows
		local first, firstLen = span(captured[1][node])
		local second, secondLen = span(captured[2][node])
		local keystone = node.keystoneMod and row(node.keystoneMod) or NONE
		local flags = (node.ascendancyName and 1 or 0) + (node.applyToArmour and 2 or 0) + (node.isGrantedPassive and 4 or 0)
			+ (node.isFreeAllocate and 8 or 0) + (node.modList.parent and 16 or 0) + (socketItem[node.id] and 32 or 0)
			+ (radius[node.id] and 64 or 0) + (rawequal(spec.allocNodes[node.id], node) and 128 or 0)
			+ (ITEM_READ[node.id] and 256 or 0)
		local mode = node.allocMode
		assert(mode == nil or type(mode) == "number", "NativeSnapshot: allocMode is not a number")
		nodeWords[i] = { node.id, NODE_TYPES[node.type] or 5, mode == nil and 0 or 1, mode or 0, flags,
			rowsStart, rowsLen, keystone, first, firstLen, second, secondLen }
	end

	local storeBytes, arena, broken
	if pack then
		arena, snap.chainOff = pack(ctx)
		if not arena then return snap end
	else
		-- Base player and enemy stores at the copyBase point
		local player = { level = env.player.level, itemList = { }, activeSkillList = { } }
		local enemy = { level = env.enemy.level }
		local function baseDB(shared, conditions, multipliers, actor)
			local db = new("ModDB"):ModDB()
			db:ShareBase({ mods = shared })
			db.conditions, db.multipliers, db.actor = shallowCopy(conditions), shallowCopy(multipliers), actor
			return db
		end
		player.modDB = baseDB(rec.playerShared, rec.conditions[1], rec.multipliers[1], player)
		enemy.modDB = baseDB(rec.enemyShared, rec.conditions[2], rec.multipliers[2], enemy)
		player.enemy, enemy.enemy, player.player, enemy.player = enemy, player, player, player
		ctx.actor = player
		storeBytes, arena, broken = packStores(ctx)
	end

	local w = newWriter()
	put(w, tonumber(ffi.cast("const uint32_t *", "PBSN")[0]))
	put(w, VERSION)
	put(w, 0)
	-- initEnv keeps the extra jewel functions in its own copy of the override, so look for their rows.
	local radiusBase, db = rec.radius > 0, env.modDB
	while db and not radiusBase do
		local rows = db.mods.ExtraJewelFunc
		radiusBase, db = rows ~= nil and #rows > 0, db.parent
	end
	put(w, (radiusBase and 1 or 0) + (arena and 0 or 2))
	putBytes(w, storeBytes or "")

	-- Strings: names, types, sources and string values
	local strings, stringList, stringCount = { }, { }, 0
	local function str(text)
		local id = strings[text]
		if not id then
			id, stringCount = stringCount, stringCount + 1
			strings[text], stringList[id] = id, text
		end
		return id
	end
	local rowWords = { }
	for id = 0, rowCount - 1 do
		local mod = rowList[id]
		assert(type(mod.name) == "string" and type(mod.type) == "string", "NativeSnapshot: modifier without a name or type")
		local tags = tagCount(mod)
		local value, kind, payload = mod.value, 0, 0
		if value == false then kind = 1
		elseif value == true then kind = 2
		elseif type(value) == "number" then kind = 3
		elseif type(value) == "string" then kind, payload = 4, str(value)
		elseif type(value) == "table" then kind, payload = 5, refs[value] end
		rowWords[id] = { arena and arena.rows.map[mod] or NONE, str(mod.name), str(mod.type), kind, value, payload,
			isMask(mod.flags) and mod.flags or 0, isMask(mod.keywordFlags) and mod.keywordFlags or 0,
			type(mod.source) == "string" and str(mod.source) or NONE, tags, rowBits(mod, tags) }
	end
	-- The ranking needs the names of the counters.
	for k = 0, 4 do str(COUNTERS[k]) end
	put(w, stringCount)
	for id = 0, stringCount - 1 do
		local text = stringList[id]
		putBytes(w, text)
	end
	put(w, rowCount)
	for id = 0, rowCount - 1 do
		local r = rowWords[id]
		put(w, r[1]) put(w, r[2]) put(w, r[3]) put(w, r[4])
		if r[4] == 3 then putNumber(w, r[5]) else put(w, r[6]) put(w, 0) end
		putMask(w, r[7])
		putMask(w, r[8])
		put(w, r[9]) put(w, r[10]) put(w, r[11])
	end
	put(w, #nodeRows)
	for _, r in ipairs(nodeRows) do put(w, r) end
	put(w, #ids)
	for i = 0, #ids - 1 do
		local n = nodeWords[i]
		put(w, n[1]) put(w, n[2]) put(w, n[3]) putNumber(w, n[4]) put(w, n[5])
		for k = 6, 12 do put(w, n[k]) end
	end
	local order = { }
	for id in pairs(spec.allocNodes) do order[#order + 1] = nodeIndex[byId[id]] end
	put(w, #order)
	for _, i in ipairs(order) do put(w, i) end
	put(w, #rec.granted)
	for _, g in ipairs(rec.granted) do put(w, nodeIndex[g.node]) end
	local types = spec.allocatedMasteryTypes or { }
	local counters = { spec.allocatedNotableCount, spec.allocatedSmithBodyArmourNodeCount, spec.allocatedMasteryCount,
		spec.allocatedMasteryTypeCount, types["Life Mastery"] }
	for k = 1, 5 do
		local value = counters[k]
		assert(value == nil or type(value) == "number", "NativeSnapshot: counter is not a number")
		put(w, value == nil and 0 or 1)
		putNumber(w, value or 0)
	end
	w.buf[2] = w.n * 4

	local out, reason, reasonLen = ffi.new("PobSnapshot *[1]"), ffi.new("const char *[1]"), ffi.new("size_t[1]")
	if lib.pob_snapshot_load(ffi.cast("const uint8_t *", w.buf), w.n * 4, out, reason, reasonLen) ~= 0 then
		error("NativeSnapshot: " .. ffi.string(reason[0], reasonLen[0]), 0)
	end
	snap.handle = ffi.gc(out[0], function(pointer) lib.pob_snapshot_free(pointer) end)
	snap.result = ffi.new("PobSnapResult")
	snap.broken = broken
	snap.rowList, snap.stringList, snap.refs, snap.nodeList, snap.nodeIndex = rowList, stringList, refs, nodeList, nodeIndex
	snap.strings = strings
	if not checks then return snap end
	-- Tags of every row as packed, compared in depth on every accepted row
	snap.tagPrints = { }
	local tagged
	for id = 0, rowCount - 1 do
		if rowList[id][1] ~= nil then
			snap.tagPrints[id] = tagPrint(rowList[id])
			tagged = tagged or id
		end
	end
	-- Self-test: one field of a nested tag table edited in place must differ.
	if tagged then
		local tag = rowList[tagged][1]
		local saved = rawget(tag, "nativeSnapshotSelfTest")
		tag.nativeSnapshotSelfTest = (saved or 0) + 1
		local differs = tagPrint(rowList[tagged]) ~= snap.tagPrints[tagged]
		tag.nativeSnapshotSelfTest = saved
		assert(differs and tagPrint(rowList[tagged]) == snap.tagPrints[tagged], "NativeSnapshot self-test: altered tag field not found")
		snap.tagSelfTest = true
	end

	-- Read back what Rust holds, once
	local n = tonumber(lib.pob_snapshot_rows(snap.handle, nil, 0))
	assert(n == rowCount, "NativeSnapshot: row count")
	local packed = ffi.new("PobSnapRow[?]", n)
	lib.pob_snapshot_rows(snap.handle, packed, n)
	snap.rustRows = { }
	for id = 0, n - 1 do
		local r = packed[id]
		local vk, valueText = r.valueKind, nil
		if vk == 0 then valueText = "nil"
		elseif vk == 1 then valueText = "false"
		elseif vk == 2 then valueText = "true"
		elseif vk == 3 then valueText = "n" .. bit.tohex(tonumber(bit.rshift(r.value, 32))) .. bit.tohex(tonumber(bit.band(r.value, 0xFFFFFFFFULL)))
		elseif vk == 4 then valueText = "s" .. stringList[tonumber(r.value)]
		else valueText = "t" .. tonumber(r.value) end
		local function maskOf(field, word) return isMask(rowList[id][field]) and maskHex(word) or "x" .. type(rowList[id][field]) end
		snap.rustRows[id] = table.concat({ stringList[r.name], stringList[r.kind], valueText, maskOf("flags", r.flags), maskOf("keywordFlags", r.keywords),
			r.source == NONE and (rowList[id].source == nil and "-" or "x") or "s" .. stringList[r.source], tonumber(r.tags), tonumber(r.bits) }, "|")
		assert(snap.rustRows[id] == fingerprint(rowList[id], refs), "NativeSnapshot: Rust row differs after load " .. id)
	end
	n = tonumber(lib.pob_snapshot_plain(snap.handle, nil, 0))
	local plain = ffi.new("uint8_t[?]", n)
	lib.pob_snapshot_plain(snap.handle, plain, n)
	snap.plain = { }
	for i = 0, n - 1 do snap.plain[nodeList[i]] = plain[i] == 1 end

	-- Base buckets as packed, for the per-candidate check
	snap.base = { }
	for k, shared in ipairs({ rec.playerShared, rec.enemyShared }) do
		local record = { shared = shared, rows = { }, prints = { }, conditions = rec.conditions[k], multipliers = rec.multipliers[k] }
		for name, bucket in pairs(shared) do
			record.rows[name] = shallowCopy(bucket)
			local prints = { }
			for i, mod in ipairs(bucket) do prints[i] = fingerprint(mod, refs) end
			record.prints[name] = prints
		end
		snap.base[k] = record
	end
	return snap
end

---------------------------------------------------------------------------
-- Capture

local origList, origNode = calcs.buildModListForNodeList, calcs.buildModListForNode
local capture

local function sameValues(a, b)
	for k, v in pairs(a) do
		local u = b[k]
		if type(v) == "number" and type(u) == "number" then
			if bits(v) ~= bits(u) then return false end
		elseif not rawequal(u, v) then
			return false
		end
	end
	for k in pairs(b) do
		if a[k] == nil then return false end
	end
	return true
end

-- The shared base must be unchanged at the first node pass of a candidate.
local function checkBase(snap, env)
	for k, db in ipairs({ env.modDB, env.enemyDB }) do
		local record = snap.base[k]
		if not rawequal(db.sharedMods, record.shared) then return "base store replaced" end
		for name, bucket in pairs(db.mods) do
			if not rawequal(bucket, record.shared[name]) then return "base bucket " .. name .. " written before the node pass" end
		end
		for name, rows in pairs(record.rows) do
			local bucket = db.mods[name]
			if #bucket ~= #rows then return "base bucket " .. name .. " changed length" end
			for i, mod in ipairs(rows) do
				if not rawequal(bucket[i], mod) or fingerprint(mod, snap.refs) ~= record.prints[name][i] then
					return "base row " .. name .. " " .. i .. " changed"
				end
			end
		end
		if not sameValues(db.conditions, record.conditions) or not sameValues(db.multipliers, record.multipliers) then
			return "base conditions or multipliers changed"
		end
	end
end

local function readCounters(env)
	local out = { }
	for code = 0, 4 do
		local bucket = env.modDB.mods[COUNTERS[code]] or { }
		local shared = env.modDB.sharedMods and env.modDB.sharedMods[COUNTERS[code]] or { }
		for i = #shared + 1, #bucket do out[#out + 1] = { code = code, mod = bucket[i] } end
	end
	return out
end

calcs.buildModListForNodeList = function(env, nodeList, finishJewels, includeKeystoneMods)
	local cap = capture
	if not cap or env.mode ~= "CALCULATOR" then
		return origList(env, nodeList, finishJewels, includeKeystoneMods)
	end
	local rec = cap.envs[env]
	if not rec then
		rec = { calls = { }, nodeRows = { { }, { } }, granted = { }, conditions = { }, multipliers = { } }
		cap.envs[env] = rec
		cap.list[#cap.list + 1] = env
	end
	local pass = #rec.calls + 1
	if pass == 1 then
		rec.shared = not not env.modDB.sharedMods
		if rec.shared then
			if cap.snap then
				rec.baseError = checkBase(cap.snap, env)
				M.stats.baseChecks = M.stats.baseChecks + 1
			else
				rec.playerShared, rec.enemyShared = env.modDB.sharedMods, env.enemyDB.sharedMods
				rec.conditions = { shallowCopy(env.modDB.conditions), shallowCopy(env.enemyDB.conditions) }
				rec.multipliers = { shallowCopy(env.modDB.multipliers), shallowCopy(env.enemyDB.multipliers) }
			end
		end
	elseif pass == 2 then
		rec.counters = readCounters(env)
		rec.radius = #env.radiusJewelList
		if not cap.snap then
			setmetatable(env.grantedPassives, nil)
			-- Every new key since the first pass must come from a recorded grant.
			local before, granted = { }, { }
			for _, id in ipairs(rec.calls[1].order) do before[id] = true end
			for _, g in ipairs(rec.granted) do
				granted[g.id] = true
				assert(rawequal(env.allocNodes[g.id], g.node), "NativeSnapshot: granted passive " .. g.id .. " changed before the second pass")
			end
			for id in pairs(env.allocNodes) do
				assert(before[id] or granted[id], "NativeSnapshot: unrecorded passive " .. id .. " before the second pass")
			end
		end
	end
	rec.pass = pass
	local result = origList(env, nodeList, finishJewels, includeKeystoneMods)
	rec.pass = nil
	local order = { }
	for id in pairs(nodeList) do order[#order + 1] = id end
	rec.calls[pass] = { keystone = includeKeystoneMods, list = result, order = order, nodes = nodeList }
	if pass == 1 and not cap.snap then
		-- Record every passive that items grant before the second pass, in
		-- order, including nodes that are already allocated. CalcSetup writes
		-- env.allocNodes[id] and then env.grantedPassives[id], which is a new
		-- table per environment.
		assert(next(env.grantedPassives) == nil, "NativeSnapshot: granted passives before the first pass")
		setmetatable(env.grantedPassives, { __newindex = function(t, k, v)
			rec.granted[#rec.granted + 1] = { id = k, node = env.allocNodes[k] }
			rawset(t, k, v)
		end })
	end
	return result
end

calcs.buildModListForNode = function(env, node, reuse, inc, includeKeystoneMods)
	local result = origNode(env, node, reuse, inc, includeKeystoneMods)
	local rec = capture and not capture.snap and capture.envs[env]
	if rec and rec.pass then
		local copy = { }
		for i = 1, #result do copy[i] = result[i] end
		rec.nodeRows[rec.pass][node] = copy
	end
	return result
end

---------------------------------------------------------------------------
-- Comparison

local function compare(snap, cap, r)
	local rowList, rustRows = snap.rowList, snap.rustRows
	local compared = 0
	for _, env in ipairs(cap.list) do
		local rec = cap.envs[env]
		if #rec.calls ~= 2 then return "environment made " .. #rec.calls .. " node passes" end
		if rec.baseError then return rec.baseError end
		for pass = 1, 2 do
			local call = rec.calls[pass]
			if (call.keystone == true) ~= (pass == 1) then return "node passes out of order" end
			local n = tonumber(r.orderLen[pass - 1])
			if n ~= #call.order then return ("pass %d order has %d nodes, Lua %d"):format(pass, n, #call.order) end
			for i = 1, n do
				if r.order[pass - 1][i - 1] ~= call.order[i] then return ("pass %d order differs at %d"):format(pass, i) end
			end
			local list = call.list
			n = tonumber(r.rowsLen[pass - 1])
			if n ~= #list then return ("pass %d has %d rows, Lua %d"):format(pass, n, #list) end
			for i = 1, n do
				local id = r.rows[pass - 1][i - 1]
				local mod = list[i]
				if not rawequal(rowList[id], mod) then return ("pass %d row %d is a different modifier (%s)"):format(pass, i, tostring(mod.name)) end
				if rustRows[id] ~= fingerprint(mod, snap.refs) then return ("pass %d row %d differs: %s vs %s"):format(pass, i, rustRows[id], fingerprint(mod, snap.refs)) end
				local tags = snap.tagPrints[id]
				if (tags or mod[1] ~= nil) and tags ~= tagPrint(mod) then return ("pass %d row %d tags differ (%s)"):format(pass, i, tostring(mod.name)) end
			end
		end
		local counters = rec.counters
		local n = tonumber(r.countersLen)
		if n ~= #counters then return ("%d counter rows, Lua %d"):format(n, #counters) end
		for i = 1, n do
			local c, got = r.counters[i - 1], counters[i]
			local mod = got.mod
			if c.code ~= got.code or mod.name ~= COUNTERS[got.code] or mod.type ~= "BASE" or type(mod.value) ~= "number"
				or bits(mod.value) ~= bits(c.value) or mod.flags ~= 0 or mod.keywordFlags ~= 0 or mod.source ~= nil
				or mod[1] ~= nil or getmetatable(mod) ~= nil then
				return "counter row " .. COUNTERS[got.code] .. " differs"
			end
		end
		if env.plainNodes then
			for pass = 1, 2 do
				for id, node in pairs(rec.calls[pass].nodes) do
					local lua = env.plainNodes[node]
					if lua ~= nil and lua ~= snap.plain[node] then return "plain predicate differs for node " .. id end
				end
			end
		end
		compared = compared + 1
		M.stats.envs = M.stats.envs + 1
	end
	if compared == 0 then return "no node passes observed" end
end

local function encode(override)
	local ids, remove = { }, override.removeNodes ~= nil
	for node in pairs(override.addNodes or override.removeNodes) do
		ids[#ids + 1] = node.alloc and -node.id or node.id
	end
	if #ids > 1 then
		table.insert(ids, 1, remove and -1 or 1)
		table.insert(ids, 1, 0)
	end
	return ids
end

local function readList(ptr, len)
	local out = { }
	for i = 0, tonumber(len) - 1 do out[i + 1] = ptr[i] end
	return out
end

local function evaluate(snap, ids)
	local buf = ffi.new("int32_t[?]", math.max(#ids, 1), ids)
	local code = snap.lib.pob_snapshot_candidate(snap.handle, buf, #ids, snap.result)
	if code ~= 0 then
		error("NativeSnapshot: " .. ffi.string(snap.result.message, snap.result.messageLen), 0)
	end
	return snap.result
end

local function count(set, field, key)
	local stats = M.stats
	local per = stats.sets[set] or { candidates = 0, compared = 0, mismatches = 0, refused = { } }
	stats.sets[set] = per
	if key then
		stats.refused[key] = (stats.refused[key] or 0) + 1
		per.refused[key] = (per.refused[key] or 0) + 1
	else
		stats[field] = stats[field] + 1
		per[field] = per[field] + 1
	end
end

-- Changed nodes with tagged rows: nil if none, else what their rows hold
local function tagInfo(snap, override)
	local info
	-- Condition: and Multiplier: rows of the changed nodes, which tags of
	-- other rows read through GetCondition and GetMultiplier
	local stateNames
	for node in pairs(override.addNodes or override.removeNodes) do
		if override.removeNodes == nil or node.alloc then
			for _, mod in ipairs(node.modList) do
				if type(mod.name) == "string" and (mod.name:match("^Condition:") or mod.name:match("^Multiplier:")) then
					stateNames = stateNames or { }
					stateNames[#stateNames + 1] = mod.name
				end
			end
		end
	end
	M.currentStateNames = stateNames
	for node in pairs(override.addNodes or override.removeNodes) do
		local removed = override.removeNodes ~= nil and node.alloc
		if override.removeNodes == nil or removed then
			for _, mod in ipairs(node.modList) do
				if mod[1] ~= nil then
					info = info or { }
					info.removed = info.removed or removed
					if type(mod.value) == "number" and mod.value % 1 ~= 0 then info.fractional = true end
					if mod[2] ~= nil then info.multi = true end
					for _, tag in ipairs(mod) do
						for _, v in pairs(tag) do
							if type(v) == "table" then info.nested = true end
						end
					end
				end
			end
		end
	end
	return info
end

local function shadow(snap, calc, override, ...)
	local ids = encode(override)
	local tag = tagInfo(snap, override)
	local boundary = M.boundary and snap.boundary and M.boundary.before(snap, ids)
	capture = { envs = { }, list = { }, snap = snap }
	local ok, out = pcall(calc, override, ...)
	local cap = capture
	capture = nil
	if not ok then
		if boundary then M.boundary.abort() end
		error(out, 0)
	end
	M.currentTag = tag
	if boundary then M.boundary.after(snap, boundary, M.label, ids) end
	M.currentTag, M.currentStateNames = nil, nil
	if M.encodings then
		M.encodings[M.label] = M.encodings[M.label] or { }
		table.insert(M.encodings[M.label], ids)
	end
	local r = evaluate(snap, ids)
	local set = M.label
	count(set, "candidates")
	if tag then
		local t = M.stats.tagged
		t.candidates = t.candidates + 1
		if r.reason == 0 then
			t.accepted = t.accepted + 1
			for _, k in ipairs({ "fractional", "multi", "removed", "nested" }) do
				if tag[k] then t[k] = t[k] + 1 end
			end
		end
	end
	-- The shared base is checked for every candidate, refused or not.
	for _, env in ipairs(cap.list) do
		local baseError = cap.envs[env].baseError
		if baseError then
			count(set, "mismatches")
			M.stats.first = M.stats.first or (set .. " " .. table.concat(ids, ",") .. ": " .. baseError)
			if not M.countOnly then error("NativeSnapshot mismatch: " .. M.stats.first, 0) end
			return out
		end
	end
	if r.reason ~= 0 then
		count(set, nil, REASONS[r.reason])
		if r.messageLen > 0 then
			local detail = M.stats.details
			local key = REASONS[r.reason] .. ":" .. ffi.string(r.message, r.messageLen)
			detail[key] = (detail[key] or 0) + 1
		end
		return out
	end
	local mismatch = compare(snap, cap, r)
	if not mismatch and #ids > 3 then
		-- An accepted path cannot depend on the order of its IDs.
		local saved = { }
		for pass = 0, 1 do
			saved[#saved + 1] = table.concat(readList(r.order[pass], r.orderLen[pass]), ",")
			saved[#saved + 1] = table.concat(readList(r.rows[pass], r.rowsLen[pass]), ",")
		end
		local reversed = { ids[1], ids[2] }
		for i = #ids, 3, -1 do reversed[#reversed + 1] = ids[i] end
		local again = evaluate(snap, reversed)
		M.stats.reevaluated = M.stats.reevaluated + 1
		local k = 0
		for pass = 0, 1 do
			if again.reason ~= 0 or saved[k + 1] ~= table.concat(readList(again.order[pass], again.orderLen[pass]), ",")
				or saved[k + 2] ~= table.concat(readList(again.rows[pass], again.rowsLen[pass]), ",") then
				mismatch = "reversed path order changed the result"
			end
			k = k + 2
		end
	end
	if mismatch then
		count(set, "mismatches")
		M.stats.first = M.stats.first or (set .. " " .. table.concat(ids, ",") .. ": " .. mismatch)
		if not M.countOnly then error("NativeSnapshot mismatch: " .. M.stats.first, 0) end
	else
		count(set, "compared")
	end
	return out
end

---------------------------------------------------------------------------

local lib, current
-- boundary: also pack and check the boundary (NativeBoundary.lua)
function M.attach(library, boundary)
	lib = library
	if boundary then M.boundary = require("Modules.NativeBoundary")(lib, M) end
	return M
end

-- Wraps a worker calculator. The first call per calculator builds the snapshot.
function M.wrap(calc, build)
	if not current or current.calc ~= calc then
		capture = { envs = { }, list = { } }
		local override = { addNodes = { } }
		local first
		local ok, err = pcall(function()
			if M.boundary then
				first = M.boundary.capture(function() return calc(override) end)
			else
				calc(override)
			end
		end)
		local base = capture
		capture = nil
		if not ok then error(err, 0) end
		local t0 = os.clock()
		current = { calc = calc, snap = buildSnapshot(lib, build, base, true) }
		current.snap.buildMs = (os.clock() - t0) * 1000
		M.stats.snapshots = M.stats.snapshots + 1
		if M.boundary then
			-- A second base pass for the read-set union and row persistence
			local second = M.boundary.capture(function() calc({ addNodes = { } }) end)
			t0 = os.clock()
			M.boundary.attach(current.snap, first, second)
			current.snap.attachMs = (os.clock() - t0) * 1000
			M.boundary.stats.snapshots = M.boundary.stats.snapshots + 1
		end
		-- The empty addition is a candidate too.
		local label = M.label
		M.label = "base"
		shadow(current.snap, calc, { addNodes = { } })
		M.label = label
	end
	local snap = current.snap
	return function(override, ...)
		return shadow(snap, calc, override, ...)
	end
end

-- For NativeRanking.lua: a new snapshot with its boundary from
-- two base passes of calc, captured like M.wrap does. Not cached here and
-- not shadowed. finished(step) runs after each step (times).
function M.build(calc, build, finished, checks)
	assert(M.boundary, "NativeSnapshot: M.build needs the boundary")
	capture = { envs = { }, list = { } }
	local override = { addNodes = { } }
	local first
	local ok, err = pcall(function()
		first = M.boundary.capture(function() return calc(override) end)
	end)
	local base = capture
	capture = nil
	if not ok then error(err, 0) end
	finished("first base pass")
	local snap = buildSnapshot(lib, build, base, checks)
	finished("snapshot")
	local second = M.boundary.capture(function() return calc(override) end)
	finished("second base pass")
	M.boundary.attach(snap, first, second)
	finished("attach")
	return snap
end

-- The same for the stats that chain (NativeChain.lua) prepares, from the entry
-- of calcs.perform in one base pass: those before calcs.triggers, and with
-- offence those of calcs.offence, for which calc(override, true) has to
-- calculate them. snap.chainOff says why it cannot.
function M.buildChain(calc, build, finished, checks, chain, offence)
	capture = { envs = { }, list = { } }
	local snap, packed
	local ok, output = pcall(M.boundary.capture, function() return calc({ addNodes = { } }, offence) end, function(env, reads)
		local base = capture
		capture = nil
		finished("initEnv")
		snap = buildSnapshot(lib, build, base, checks, function(rows)
			local why
			packed, why = chain.capture(env, reads, rows, offence)
			return packed and packed.ctx.a, why
		end)
		finished("snapshot")
	end)
	capture = nil
	if not ok then error(output, 0) end
	assert(snap, "NativeSnapshot: the base pass never reached the entry of calcs.perform")
	finished("perform")
	if packed then
		snap.chainOff = chain.attach(snap, packed, output)
		snap.chain = not snap.chainOff
		finished("chain")
	end
	return snap
end

function M.snapshot()
	return current and current.snap
end

-- The unwrapped worker calculator of the current snapshot
function M.calculator()
	return current and current.calc
end

function M.reset()
	M.stats = newStats()
end

-- Rust-only time per candidate over recorded encodings, FFI call included.
function M.time(encodings, repeats)
	pcall(ffi.cdef, "int QueryPerformanceCounter(int64_t *); int QueryPerformanceFrequency(int64_t *);")
	local snap = current.snap
	local buffers = { }
	for i, ids in ipairs(encodings) do buffers[i] = { ffi.new("int32_t[?]", math.max(#ids, 1), ids), #ids } end
	local t0, t1, freq = ffi.new("int64_t[1]"), ffi.new("int64_t[1]"), ffi.new("int64_t[1]")
	ffi.C.QueryPerformanceFrequency(freq)
	local samples = { }
	for _ = 1, repeats do
		ffi.C.QueryPerformanceCounter(t0)
		for _, b in ipairs(buffers) do
			lib.pob_snapshot_candidate(snap.handle, b[1], b[2], snap.result)
		end
		ffi.C.QueryPerformanceCounter(t1)
		samples[#samples + 1] = tonumber(t1[0] - t0[0]) / tonumber(freq[0]) * 1e9 / #buffers
	end
	table.sort(samples)
	return samples[math.ceil(#samples / 2)], samples[1], samples[#samples]
end

function M.refusals()
	local out = ffi.new("uint64_t[?]", #REASONS + 1)
	lib.pob_snapshot_refusals(current.snap.handle, out)
	local t = { }
	for i = 0, #REASONS do t[REASONS[i]] = tonumber(out[i]) end
	return t
end

M.REASONS = REASONS
return M
