-- Synthetic measurement only. Read pool scratch immediately after the selected
-- pass, so the captured rows include the exact modifier order seen by Rust.
local file, storeText, dbText, defence, tools, perform, expected = (...):match("^([^\30]+)\30([^\30]+)\30([^\30]+)\30([^\30]+)\30([^\30]+)\30([^\30]+)\30(.+)$")
-- "-", or the fallback reason, modifier name and tag type that every pool pass of this fixture must refuse
local expectReason, expectName, expectTag = expected:match("^([^\31]+)\31([^\31]+)\31([^\31]+)$")
assert(expected == "-" or expectReason, "Malformed expected fallback")
local f = assert(io.open(file, "rb"))
local xml = f:read("*a")
f:close()
local init = assert(loadfile("native/src/worker.lua"))("profile")
local ffi = require("ffi")
local calcs = require("Modules.CalcBase")
local index
for i, stat in ipairs(data.powerStatList) do
	if stat.stat == "CombinedDPS" then index = i end
end
local calc = init(xml, -assert(index))

-- ModStore defines matchMod, scaleMod and thresholds on CalcBase.
-- Keep these definitions private so loading the oracle cannot change the worker.
local oracleCalcs = {}
local function referenceClass(name, text)
	local methods = {}
	local chunk = assert(loadstring(text, "@upstream/"..name..".lua"))
	setfenv(chunk, setmetatable({ require = function(module)
		assert(module == "Modules.CalcBase")
		return oracleCalcs
	end, newClass = function(class)
		assert(name == class)
		return methods
	end }, { __index = _G }))()
	return methods
end
local store = referenceClass("ModStore", storeText)
local dbMethods = referenceClass("ModDB", dbText)
local oracle = { __index = function(_, k) return dbMethods[k] or store[k] end }
local block = assert(defence:match("(function calcs%.doActorLifeManaSpirit%(actor, skipBreakdown%).-\nend)"))
local upstream = assert(loadstring(table.concat({
	"local calcs = {}",
	"local m_min, m_max, s_format, t_insert = math.min, math.max, string.format, table.insert",
	block, "return calcs.doActorLifeManaSpirit",
}, "\n"), "@upstream/actorPools"))()

local native = calcs.doActorLifeManaSpirit
local function scratch(name)
	for i = 1, 100 do
		local key, value = debug.getupvalue(native, i)
		if key == name then return value end
		if not key then break end
	end
	error("Review pool scratch layout: "..name)
end

local lines, target, label, captured = {}
local function bit(value) return value and 1 or 0 end
local toolEnv = setmetatable({}, { __index = _G })
setfenv(assert(loadstring(tools, "@upstream/CalcTools.lua")), toolEnv)()
local oracleAttrs = setfenv(assert(loadstring(table.concat({
	"local m_max = math.max",
	assert(perform:match("(local function calculateAttributes%b().-\nend)")),
	"return function(modDB, output, breakdown, condList)",
	assert(perform:match("%-%- Calculate total attributes\n(.-)%-%- Calculate Presence")),
	"end",
}, "\n"), "@upstream/attributes")), toolEnv)()

local keys = {"Str","Dex","Int","NoAttributeBonuses","DoubledInherentAttributeBonuses",
	"NoStrengthAttributeBonuses","NoStrBonusToLife","HalvesLifeFromStrength","NoDexterityAttributeBonuses",
	"NoDexBonusToAccuracy","DexAccBonusOverride","NoIntelligenceAttributeBonuses","NoIntBonusToMana","Tribute","Devotion"}
local conditionKeys = {"TwoHighestAttributesEqual","DexHigherThanInt","StrHigherThanInt","IntHigherThanDex",
	"StrHigherThanDex","IntHigherThanStr","DexHigherThanStr","StrHighestAttribute","IntHighestAttribute",
	"DexHighestAttribute","IntSingleHighestAttribute","DexSingleHighestAttribute"}
local kinds = {BASE=0, INC=1, MORE=2, OVERRIDE=3, FLAG=4}
local fn = assert(calcs.nativeActorAttributes)
local attr
calcs.nativeActorAttributes = function(db, output, breakdown, condList)
	if not target or target.modDB ~= db or captured then return fn(db,output,breakdown,condList) end
	assert(not attr and not db.parent and not breakdown, label.." unsupported attributes")
	local expected, cond, bonuses, packed = {}, {}, {}, {}
	local copy = setmetatable({mods=db.mods, conditions=cond, multipliers=db.multipliers,
		NewMod = function(_, name, kind, value, src)
			assert(kind=="BASE" and not bonuses[name])
			bonuses[name] = {source=src, value=value}
		end}, oracle)
	for i, key in ipairs(keys) do
		for _, m in ipairs(db.mods[key] or {}) do
			local kind = assert(kinds[m.type], key)
			assert(not getmetatable(m) and not m[1] and m.name==key and
				type(m.flags)=="number" and type(m.keywordFlags)=="number", label.." unsupported "..key)
			local value = m.value
			if kind == 4 then value = bit(value) end
			assert(type(value)=="number" and not (kind==2 and data.highPrecisionMods[key]
				and data.highPrecisionMods[key].MORE), label.." unsupported value "..key)
			packed[#packed+1] = ("M\t%d\t%.17g\t%.0f\t%.0f\t0\t%d"):format(i+20,value,m.flags,m.keywordFlags,kind)
		end
	end
	oracleAttrs(copy,expected,nil,cond)
	assert(fn(db,output,breakdown,condList), label.." unexpected attribute fallback")
	local mask = 0
	for i,key in ipairs(conditionKeys) do
		assert(condList[key]==cond[key] and type(cond[key])=="boolean", label.." condition "..key)
		mask = mask + bit(cond[key])*2^(i-1)
	end
	local function bonus(name) return bonuses[name] and ("%.17g"):format(bonuses[name].value) or "-" end
	attr = {expected=expected, bonuses=bonuses, packed=packed, header=(
		"A\t%.17g\t%.17g\t%.17g\t%.17g\t%.17g\t%.17g\t%.17g\t%s\t%s\t%s\t%.17g\t%d"):format(
		expected.Str,expected.Dex,expected.Int,expected.LowestAttribute,expected.TotalAttr,expected.Devotion,
		expected.Tribute,bonus("Life"),bonus("Accuracy"),bonus("Mana"),data.misc.AccuracyPerDexBase,mask)}
	return true
end

local function verifyBonus(db, key, src)
	local expected, found = attr.bonuses[key], nil
	local index = 0
	for _, m in ipairs(db.mods[key] or {}) do
		if kinds[m.type] then index = index + 1 end
		if m.source==src then
			assert(not found and expected and expected.source==src and m.type=="BASE" and not m[1]
				and m.flags==0 and m.keywordFlags==0 and m.value==expected.value,label.." bonus "..key)
			found = index
		end
	end
	assert((found~=nil)==(expected~=nil), label.." bonus presence "..key)
	return found
end
-- The expected refusal: one fallback, for exactly this reason, and the same pass is served once the
-- expected modifiers are hidden. Records an F row instead of the pass.
local poolCounts = assert(package.loaded["Modules.NativeDefence"]).counts.doActorLifeManaSpirit
local function expectedFallback(actor, skip)
	local db = actor.modDB
	local before = {}
	for reason, count in pairs(poolCounts) do before[reason] = count end
	local result = native(actor, skip)
	local changed = {}
	for reason, count in pairs(poolCounts) do
		if count ~= before[reason] then changed[#changed+1] = reason.."+"..(count - before[reason]) end
	end
	assert(result ~= true and #changed == 1 and changed[1] == expectReason.."+1",
		label.." expected pool fallback "..expectReason..", got "..table.concat(changed, ","))
	local kept, causes = {}, 0
	for _, mod in ipairs(db.mods[expectName] or {}) do
		if mod[1] and mod[1].type == expectTag then causes = causes + 1 else kept[#kept+1] = mod end
	end
	assert(causes > 0, label.." no "..expectName.." modifier with a "..expectTag.." tag")
	-- A copy of the modifier database without them. If the pass falls back again, Lua runs on the copy.
	local probe = { output = {}, modDB = setmetatable({ multipliers = db.multipliers, conditions = {}, actor = db.actor,
		mods = setmetatable({ [expectName] = kept }, { __index = db.mods }) }, getmetatable(db)) }
	local served = poolCounts.native
	native(probe, skip)
	assert(poolCounts.native == served + 1, label.." pool fallback has another cause than "..expectName)
	lines[#lines+1] = ("F\t%s\t%s\t%s\t%s\t%d"):format(label, expectReason, expectName, expectTag, causes)
	return result
end
calcs.doActorLifeManaSpirit = function(actor, skip)
	if actor ~= target or captured then return native(actor, skip) end
	captured = true
	local db = actor.modDB
	assert(not db.parent and not db.mods["Multiplier:Level"] and skip, label.." unsupported pool pass")
	if expectReason then return expectedFallback(actor, skip) end
	local copy = setmetatable({
		mods = db.mods, multipliers = db.multipliers, actor = db.actor,
		conditions = { FullLife = db.conditions.FullLife },
	}, oracle)
	local firstLife, expected = nil, {}
	local output = setmetatable({}, { __index = expected, __newindex = function(_, k, v)
		if k == "Life" and firstLife == nil then firstLife = v end
		expected[k] = v
	end })
	upstream({ modDB = copy, output = output }, true)
	assert(native(actor, skip) == true, label.." unexpected pool fallback")
	local rows, batch = scratch("rows"), scratch("batch")
	for k, v in pairs(expected) do
		local got = actor.output[k]
		assert(got == v and (v ~= 0 or 1/v == 1/got), label.." mismatch "..k)
	end
	assert(actor.output.ChaosInoculation == expected.ChaosInoculation and
		db.conditions.FullLife == copy.conditions.FullLife and batch.pools[0] == firstLife, label.." CI mismatch")
	lines[#lines+1] = ("H\t%s\t%.17g\t%.0f\t%.17g\t%.17g\t%.17g\t%.17g\t%.17g\t%.17g\t%.17g\t%.17g\t%d\t%d\t%d\t%d"):format(
		label, db.multipliers.Level or 0, KeywordFlag.MatchAll, data.misc.LowPoolThreshold,
		expected.LowLifePercentage, expected.FullLifePercentage, firstLife, expected.Mana, expected.Spirit,
		expected.Life, expected.LowestOfMaximumLifeAndMaximumMana, bit(expected.LifeHasOverride),
		bit(expected.ManaHasOverride), bit(expected.SpiritHasOverride), bit(expected.ChaosInoculation))
	assert(attr, label.." missing attributes")
	for key,value in pairs(attr.expected) do assert(actor.output[key]==value,label.." attribute "..key) end
	lines[#lines+1] = attr.header
	local life = verifyBonus(db,"Life","Strength")
	local mana = verifyBonus(db,"Mana","Intelligence")
	verifyBonus(db,"Accuracy","Dexterity")
	local start = 0
	for bucket = 0, 20 do
		local finish = tonumber(batch.ends[bucket])
		assert(finish >= start and finish <= ffi.sizeof(rows) / ffi.sizeof("PobPoolMod"))
		for i = start, finish-1 do
			local m = rows[i]
			local value, kind = m.value, m.kind
			if (bucket==3 and i-start+1==life) or (bucket==9 and i-start+1==mana) then
				local bonus = attr.bonuses[bucket==3 and "Life" or "Mana"]
				assert(kind==0 and value==bonus.value and m.offset==0 and m.flags==0 and m.keywords==0)
				value,kind = 0,bucket==3 and 16 or 17
			end
			lines[#lines+1] = ("M\t%d\t%.17g\t%.0f\t%.0f\t%.17g\t%d"):format(
				bucket, value, tonumber(m.flags), tonumber(m.keywords), m.offset, kind)
		end
		start = finish
	end
	for _,row in ipairs(attr.packed) do lines[#lines+1] = row end
	return true
end

local function run(name, id)
	target, label, captured, attr = nil, name, false, nil
	local original = calcs.initEnv
	calcs.initEnv = function(b, mode, override, ...)
		calcs.initEnv = original
		assert(mode == "CALCULATOR" and (override.addNodes or override.removeNodes))
		if name == "base" then override = { addNodes = {} } end
		local function selectPlayer(env, ...)
			target = env.player
			return env, ...
		end
		return selectPlayer(original(b, mode, override, ...))
	end
	calc(id)
	assert(captured, "No first player pool calculation for "..name)
end

local add, remove, paths = {}, {}, {}
for id, node in pairs(build.spec.nodes) do
	if id > 0 and node.modKey ~= "" and not build.calcsTab.mainEnv.grantedPassives[id] then
		if node.alloc then
			remove[#remove+1] = id
		elseif node.path and node.pathDist < 9 then
			add[#add+1] = id
			if node.pathDist > 1 and not node.ascendancyName then paths[#paths+1] = id end
		end
	end
end
table.sort(add)
table.sort(remove)
table.sort(paths)
-- Discard code traced before installing the diagnostic hooks.
jit.flush()
run("base", assert(add[1]))
for i = 1, math.min(100, #add) do run("add-"..add[i], add[i]) end
for i = 1, math.min(100, #remove) do run("remove-"..remove[i], -remove[i]) end
for i = 1, math.min(100, #paths) do
	local id = paths[i]
	local ids, seen = {}, {}
	for _, node in pairs(build.spec.nodes[id].path) do
		if not seen[node] then
			seen[node] = true
			assert(node.id > 0)
			ids[#ids+1] = node.alloc and -node.id or node.id
		end
	end
	table.sort(ids)
	local packed = ffi.new("int[?]", #ids+2)
	packed[0], packed[1] = 0, 1
	for j, key in ipairs(ids) do packed[j+1] = key end
	run("path-"..id, ffi.string(packed, ffi.sizeof(packed)))
end
return table.concat(lines, "\n")
