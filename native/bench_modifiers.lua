local calcs, native, reference, log, upstreamDB = ...
local masks = { 0, 1, 2^30, 2^31, -(2^31), 2^32, 2^52, 2^53 - 1 }
for _, value in pairs(ModFlag) do masks[#masks + 1] = value end
for _, value in pairs(KeywordFlag) do masks[#masks + 1] = value end
table.sort(masks)
local seed = 59
local function mask()
	seed = seed * 16807 % 2147483647
	return masks[seed % #masks + 1]
end
for i = 1, 65536 do
	local mod = {
		flags = i % 2 == 0 and 0 or mask(),
		keywordFlags = OR64(mask(), mask(), i % 3 == 0 and KeywordFlag.MatchAll or 0),
	}
	local flags = OR64(mask(), i % 5 == 0 and 0 or mod.flags)
	local keywords = OR64(mask(), i % 7 == 0 and mod.keywordFlags or mask())
	assert(calcs.matchMod(flags, keywords, mod) == native.matchMod(flags, keywords, mod),
		"Modifier flag mismatch in sample "..i)
end
log("65536 modifier flag combinations matched Lua")

local function checkBuckets()
	local base = new("ModDB"):ModDB()
	local function row(name, value)
		return { name = name, type = "BASE", flags = 0, keywordFlags = 0, value = value, source = "Tree:1" }
	end
	for _, name in ipairs({ "A", "B", "C", "D", "E", "F" }) do base:AddMod(row(name, 1)) end
	local left, right = new("ModDB"):ModDB(), new("ModDB"):ModDB()
	left:ShareBase(base)
	right:ShareBase(base)
	left:AddMod(row("A", 2))
	left:AddList({ row("B", 3) })
	local extra = new("ModDB"):ModDB()
	extra:AddMod(row("C", 4))
	left:AddDB(extra)
	assert(left:ReplaceModInternal(row("D", 5)))
	assert(left:ConvertModInternal("E", row("F", 6)))
	for i, name in ipairs({ "A", "B", "C", "D", "E", "F" }) do
		assert(left:Sum("BASE", nil, name) == ({ 3, 4, 5, 5, 0, 7 })[i])
		assert(right:Sum("BASE", nil, name) == 1 and base:Sum("BASE", nil, name) == 1)
	end
end
checkBuckets()

local function checkSums()
	local parent = new("ModDB"):ModDB()
	local mods = new("ModDB"):ModDB(parent)
	local luaSum, luaMatch = calcs.sumBucket, calcs.matchMod
	local oracle = upstreamDB or mods
	parent:NewMod("B", "BASE", 0.125)
	mods:NewMod("A", "BASE", 2^53)
	for i = 1, 4096 do
		local bucket = {}
		mods.mods.B = bucket
		for j = 1, 8 + i % 73 do
			bucket[j] = {
				name = "B", type = j % 7 == 0 and "INC" or "BASE",
				value = j == 1 and -2^53 or (j - 12) / 7,
				flags = j == 1 and 1 or mask(), keywordFlags = j == 1 and 0 or mask(),
				source = "Tree:"..j,
			}
			if i % 4 == 0 then bucket[j].flags, bucket[j].keywordFlags = 0, 0 end
		end
		if i % 11 == 0 then bucket[3][1] = { type = "Condition", var = "Sample" } end
		local source = i % 13 == 0 and "Tree" or i % 19 == 0 and "Tree:1" or nil
		local flags, keywords = OR64(mask(), 1), mask()
		local a = oracle.SumInternal(mods, mods, "BASE", nil, flags, keywords, source, "B")
		local b = oracle.SumInternalMulti(mods, mods, "BASE", nil, flags, keywords, source, 2, "A", "B")
		calcs.sumBucket, calcs.matchMod = native.sumBucket, native.matchMod
		local x = mods:SumInternal(mods, "BASE", nil, flags, keywords, source, "B")
		local y = mods:SumInternalMulti(mods, "BASE", nil, flags, keywords, source, 2, "A", "B")
		calcs.sumBucket, calcs.matchMod = luaSum, luaMatch
		assert(a == x and b == y and (a ~= 0 or 1/a == 1/x) and (b ~= 0 or 1/b == 1/y), "Sum mismatch "..i)
	end
end
checkSums()
log("8192 modifier sums matched Lua and shared buckets stayed isolated")

local function oracleDB(db)
	local copy = { mods = db.mods, conditions = db.conditions, multipliers = db.multipliers,
		actor = db.actor, parent = db.parent and oracleDB(db.parent) }
	return setmetatable(copy, { __index = function(_, k) return upstreamDB[k] or reference[k] end })
end

-- Upstream may read a modifier name that an adapter never packs. Record the
-- buckets each side reads and require the native path to read all of them.
local function recordReads(store)
	local mods, seen = store.mods, {}
	store.mods = setmetatable({}, { __index = function(_, name)
		if name ~= nil then seen[name] = true end
		return mods[name]
	end, __newindex = mods })
	return seen, function() store.mods = mods end
end

local function requireReads(label, expected, actual)
	for name in pairs(expected) do
		assert(actual[name], label.." ignores "..name..", which the reference reads")
	end
end

local function checkReductions()
	-- Compile the pinned loop and its type lists without loading the candidate's defence module.
	local block = assert(referenceCalcDefence:match('modDB:NewMod%("ArmourAppliesToPhysicalDamageTaken", "BASE", 100%)(.-)%-%- Miscellaneous:'),
		"Review the upstream damage reduction boundary")
	local upstream = assert(loadstring(table.concat({
		assert(referenceCalcDefence:match("local dmgTypeList = %b{}")),
		assert(referenceCalcDefence:match("local isElemental = %b{}")),
		"local m_min, m_max = math.min, math.max",
		"return function(modDB, output)", block, "end",
	}, "\n"), "@reference/damageReductions"))()

	local function checkReduction(i, cap, db, useRust)
		local expected, actual = { DamageReductionMax = cap }, { DamageReductionMax = cap }
		local oracle = oracleDB(db)
		local reads, restore = recordReads(oracle)
		upstream(oracle, expected)
		restore()
		local serial = { DamageReductionMax = cap }
		assert(calcs.damageReductions(db, serial) == false)
		local nativeReads
		nativeReads, restore = recordReads(db)
		assert(native.damageReductions(db, actual) == useRust, "Wrong reduction dispatch "..i)
		restore()
		if useRust then requireReads("Reduction "..i, reads, nativeReads) end
		local count = 0
		for key, value in pairs(expected) do
			assert(serial[key] == value and (value ~= 0 or 1/value == 1/serial[key]), "Lua reduction mismatch "..key)
			assert(actual[key] == value and (value ~= 0 or 1/value == 1/actual[key]),
				("Reduction %d %s: expected %.17g, got %s"):format(i, key, value, tostring(actual[key])))
			count = count + 1
		end
		assert(count == 16, "Review the upstream reduction outputs")
		for key in pairs(actual) do assert(expected[key], "Unexpected reduction field "..key) end
	end

	local db = new("ModDB"):ModDB()
	checkReduction(1, data.misc.DamageReductionCap, db, true)
	db:NewMod("PhysicalDamageReductionMax", "MAX", -4)
	db:NewMod("ColdDamageReductionMax", "MAX", 0)
	db:NewMod("PhysicalDamageReduction", "BASE", 120)
	db:NewMod("ColdDamageReduction", "BASE", 75)
	checkReduction(2, 100, db, true)
	db:NewMod("PhysicalDamageReductionMax", "MAX", 20)
	db:NewMod("PhysicalDamageReductionMax", "MAX", 40)
	db:NewMod("ColdDamageReductionMax", "MAX", 80)
	db:NewMod("PhysicalDamageReductionWhenHit", "BASE", -48.25)
	db:NewMod("ChaosDamageReduction", "BASE", -10)
	db:NewMod("ChaosDamageReductionWhenHit", "BASE", 81)
	checkReduction(3, 60, db, true)
	checkReduction(4, -1/math.huge, db, true)

	db = new("ModDB"):ModDB()
	-- Adding the elemental bucket as a subtotal loses the final 0.5.
	db:NewMod("FireDamageReduction", "BASE", 2^53)
	db:NewMod("ElementalDamageReduction", "BASE", -2^53)
	db:NewMod("ElementalDamageReduction", "BASE", 0.5)
	db:NewMod("LightningDamageReduction", "BASE", 2^53 + 2)
	checkReduction(5, 90, db, true)
	db:NewMod("ChaosDamageReduction", "BASE", 17)
	db:NewMod("ChaosDamageReduction", "BASE", 21, "Tree:1", 1, 0)
	db:NewMod("ChaosDamageReductionWhenHit", "BASE", 23, "Tree:2", 0, 1)
	db:NewMod("ChaosDamageReductionMax", "MAX", 8, "Tree:3", 2^32, 0)
	checkReduction(6, 90, db, true)
	db.conditions.Sample = true
	db:NewMod("ChaosDamageReduction", "BASE", 11, { type = "Condition", var = "Sample" })
	checkReduction(7, 90, db, false)
	local parent = new("ModDB"):ModDB()
	parent:NewMod("FireDamageReduction", "BASE", 12)
	checkReduction(8, 90, new("ModDB"):ModDB(parent), false)
end

local function checkShifts()
	local block = assert(referenceCalcDefence:match("%-%-Damage Taken as(.-)%-%- Damage taken multipliers"),
		"Review the upstream damage shift boundary")
	local upstream = assert(loadstring(table.concat({
		assert(referenceCalcDefence:match("local dmgTypeList = %b{}")),
		assert(referenceCalcDefence:match("local isElemental = %b{}")),
		"local m_max, t_insert, s_format = math.max, table.insert, string.format",
		"return function(modDB, actor, output, breakdown)", block, "end",
	}, "\n"), "@reference/damageShifts"))()

	local function compare(expected, actual, path)
		if type(expected) ~= "table" then
			assert(actual == expected and (expected ~= 0 or 1/actual == 1/expected),
				path.." expected "..tostring(expected)..", got "..tostring(actual))
			return
		end
		assert(type(actual) == "table", "Missing "..path)
		-- Later mitigation traverses the inner shift tables with pairs.
		local ordered = path:match("ShiftTable%.%w+$")
		local previous
		for key, value in pairs(expected) do
			if ordered then assert(next(actual, previous) == key, "Changed shift order "..path) end
			previous = key
			compare(value, actual[key], path.."."..key)
		end
		for key in pairs(actual) do assert(expected[key] ~= nil, "Unexpected "..path.."."..key) end
	end
	local function checkShift(i, db, useRust, withBreakdown)
		local function capture(fn, store, dispatch)
			local output = {
				PhysicalEnemyDamage = 313.75, LightningEnemyDamage = 0.125, ColdEnemyDamage = 97,
				FireEnemyDamage = 1001.1, ChaosEnemyDamage = 53.5, totalTakenDamage = -1,
			}
			local actor = { output = output, breakdown = withBreakdown and {} or nil }
			local hit, dot
			if i > 1 then
				hit, dot = { stale = true, Fire = { stale = true } }, { stale = true, Cold = { stale = true } }
				actor.damageShiftTable, actor.damageOverTimeShiftTable = hit, dot
			end
			local reads, restore = recordReads(store)
			assert(fn(store, actor, output, actor.breakdown) == dispatch, "Wrong shift dispatch "..i)
			restore()
			if hit then
				assert(actor.damageShiftTable == hit and actor.damageOverTimeShiftTable == dot, "Replaced shift tables "..i)
			end
			return actor, reads
		end
		local expected, reads = capture(upstream, oracleDB(db), nil)
		compare(expected, capture(calcs.damageShifts, db, false), "Lua shift "..i)
		local actual, nativeReads = capture(native.damageShifts, db, useRust)
		compare(expected, actual, "Native shift "..i)
		if useRust then requireReads("Shift "..i, reads, nativeReads) end
	end

	local db = new("ModDB"):ModDB()
	checkShift(1, db, true)
	db:NewMod("PhysicalDamageTakenAsCold", "BASE", 12.5)
	db:NewMod("PhysicalDamageFromHitsTakenAsFire", "BASE", 87.5)
	db:NewMod("ChaosDamageTakenAsPhysical", "BASE", -7.25)
	db:NewMod("ChaosDamageTakenAsChaos", "BASE", 80)
	checkShift(2, db, true)
	db:NewMod("ElementalDamageTakenAsCold", "BASE", 35)
	db:NewMod("ElementalDamageFromHitsTakenAsFire", "BASE", 80)
	db:NewMod("FireDamageTakenAsCold", "BASE", 75)
	db:NewMod("FireDamageFromHitsTakenAsCold", "BASE", -20)
	checkShift(3, db, true)
	db:NewMod("PhysicalDamageTakenAsCold", "INC", 15)
	db:NewMod("ColdDamageTakenAsChaos", "BASE", 7, "Tree:1", 2^32, 0)
	db:NewMod("ChaosDamageFromHitsTakenAsFire", "BASE", 11, "Tree:2", 0, 1)
	-- Exercise growth of the shared row buffer and its reuse by case 5.
	for i = 1, 70 do
		db:NewMod("PhysicalDamageTakenAsCold", "BASE", i / 1024, "Tree:"..i)
	end
	checkShift(4, db, true)

	db = new("ModDB"):ModDB()
	-- Summing the elemental bucket separately would lose the final fraction.
	db:NewMod("LightningDamageTakenAsChaos", "BASE", 2^53)
	db:NewMod("ElementalDamageTakenAsChaos", "BASE", -2^53)
	db:NewMod("ElementalDamageTakenAsChaos", "BASE", 0.5)
	checkShift(5, db, true)

	db = new("ModDB"):ModDB()
	db:NewMod("ColdDamageTakenAsPhysical", "BASE", 19)
	checkShift(6, new("ModDB"):ModDB(db), false)
	checkShift(7, db, false, true)
	db.conditions.Sample = true
	db:NewMod("FireDamageFromHitsTakenAsCold", "BASE", 23, { type = "Condition", var = "Sample" })
	checkShift(8, db, false)
end

local function checkActorPools()
	local block = assert(referenceCalcDefence:match("(function calcs%.doActorLifeManaSpirit%(actor, skipBreakdown%).-\nend)"),
		"Review the upstream actor pool boundary")
	local upstream = assert(loadstring(table.concat({
		"local calcs = {}",
		"local m_min, m_max, s_format, t_insert = math.min, math.max, string.format, table.insert",
		block, "return calcs.doActorLifeManaSpirit",
	}, "\n"), "@reference/actorPools"))()

	local function check(i, db, dispatch, skipBreakdown)
		local function capture(fn, store, expectedDispatch)
			-- A proxy records nil writes and both Life assignments with Chaos Inoculation.
			local writes, values = {}, {}
			local output = setmetatable({}, { __index = values, __newindex = function(_, key, value)
				writes[#writes+1] = { key, value }
				values[key] = value
			end })
			local breakdown = skipBreakdown ~= nil and { Life = {}, Mana = {}, Spirit = {} } or nil
			local actor = { modDB = store, output = output, breakdown = breakdown }
			local previous = store.conditions.FullLife
			local reads, restore = recordReads(store)
			assert(fn(actor, skipBreakdown) == expectedDispatch, "Wrong pool dispatch "..i)
			restore()
			local full = store.conditions.FullLife
			store.conditions.FullLife = previous
			return writes, full, breakdown, reads
		end
		local expected, full, breakdown, reads = capture(upstream, oracleDB(db), nil)
		local function compare(label, writes, actualFull, actualBreakdown)
			local where = "Pool "..i.." "..label
			assert(actualFull == full and #writes == #expected, where.." FullLife or output count")
			for j, entry in ipairs(expected) do
				local a, b = entry[2], writes[j][2]
				assert(entry[1] == writes[j][1] and a == b and (a ~= 0 or 1/a == 1/b),
					where.." write "..j.." expected "..entry[1].."="..tostring(a)..", got "..writes[j][1].."="..tostring(b))
			end
			for key, rows in pairs(breakdown or {}) do
				assert(#rows == #actualBreakdown[key], where.." breakdown "..key)
				for j, row in ipairs(rows) do assert(row == actualBreakdown[key][j], where.." breakdown "..key.." "..j) end
			end
		end
		compare("Lua", capture(calcs.doActorLifeManaSpirit, db, nil))
		local writes, actualFull, actualBreakdown, nativeReads = capture(native.doActorLifeManaSpirit, db, dispatch)
		compare("native", writes, actualFull, actualBreakdown)
		if dispatch then requireReads("Pool "..i, reads, nativeReads) end
	end

	local db = new("ModDB"):ModDB()
	check(1, db, true)
	db.multipliers.Level = 71
	db:NewMod("Life", "BASE", 12, { type = "Multiplier", var = "Level", base = 16 })
	db:NewMod("Life", "INC", 17.5)
	db:NewMod("Life", "MORE", 12.35)
	db:NewMod("Life", "MORE", -3.4)
	db:NewMod("LifeConvertToEnergyShield", "BASE", 25)
	db:NewMod("ExtraLife", "BASE", 37.25)
	db:NewMod("LifeTotal", "BASE", 9.5)
	db:NewMod("Mana", "BASE", 410)
	db:NewMod("ManaConvertToArmour", "BASE", 70)
	db:NewMod("ManaConvertToEvasion", "BASE", 45)
	db:NewMod("ExtraMana", "BASE", 86)
	db:NewMod("Spirit", "BASE", 41.5)
	db:NewMod("LowLifePercentage", "BASE", 0.35)
	db:NewMod("FullLifePercentage", "BASE", 0.92)
	db:NewMod("Life", "BASE", 300, "Tree:1", 2^32, 0)
	db:NewMod("Mana", "OVERRIDE", 120, "Tree:2", 0, 1)
	check(2, db, true, true)
	check(3, db, nil, false)
	db:NewMod("Mana", "OVERRIDE", 0)
	db:NewMod("Life", "OVERRIDE", 273)
	db.conditions.FullLife = false
	check(4, db, true)
	db:NewMod("ChaosInoculation", "FLAG", true)
	check(5, db, true)

	local parent = new("ModDB"):ModDB()
	parent:NewMod("Mana", "BASE", 61)
	check(6, new("ModDB"):ModDB(parent), nil)
	parent.conditions.Sample = true
	parent:NewMod("Spirit", "BASE", 45, { type = "Condition", var = "Sample" })
	check(7, parent, nil)
	-- Grow the packed buffer while the first override is still live.
	for n = 1, 128 do db:NewMod("Mana", "BASE", n) end
	db:NewMod("Mana", "OVERRIDE", 444)
	check(8, db, true)
	db:NewMod("Multiplier:Level", "BASE", 4)
	check(9, db, nil)
end

local function checkActorAttributes()
	-- Compile the two pinned sections together, independently of the hook in CalcPerform.
	local upstream = assert(loadstring(table.concat({
		"local m_max, calcLib = math.max, {}",
		assert(referenceCalcTools:match("(function calcLib%.mod%(.-function calcLib%.val%(.-\nend)")),
		assert(referenceCalcPerform:match("(local function calculateAttributes%(.-\nend)")),
		"return function(modDB, output, breakdown, condList)",
		assert(referenceCalcPerform:match("%-%- Calculate total attributes(.-)%-%- Calculate Presence")),
		"end",
	}, "\n"), "@reference/attributes"))()

	local function capture(fn, db, breakdown, dispatch)
		-- Keep the proxies empty so both passes and explicit false writes are visible.
		local writes = {}
		local function proxy(field)
			local values = {}
			return setmetatable({}, { __index = values, __newindex = function(_, k, v)
				values[k] = v
				writes[#writes+1] = { field..k, v }
			end })
		end
		db.conditions = proxy("condition.")
		local add = db.AddMod
		function db:AddMod(mod)
			assert(mod.type == "BASE" and mod.flags == 0 and mod.keywordFlags == 0 and not mod[1])
			writes[#writes+1] = { mod.source.."."..mod.name, mod.value }
			add(self, mod)
		end
		local reads, restore = recordReads(db)
		assert(fn(db, proxy("output."), breakdown, db.conditions) == dispatch, "Unexpected attribute dispatch")
		restore()
		return writes, reads
	end
	local function check(label, db)
		local copy = new("ModDB"):ModDB()
		copy:AddDB(db)
		local expected, reads = capture(upstream, oracleDB(copy))
		local actual, nativeReads = capture(native.nativeActorAttributes, db, nil, true)
		requireReads("Attribute "..label, reads, nativeReads)
		-- Two passes of four outputs and twelve conditions, then three totals and optional bonuses.
		assert(#expected >= 35 and #actual == #expected, label.." attribute write count")
		for i, entry in ipairs(expected) do
			local a, b = entry[2], actual[i][2]
			assert(entry[1] == actual[i][1] and a == b and (a ~= 0 or 1/a == 1/b),
				("Attribute %s write %d expected %s=%s, got %s=%s"):format(label, i, entry[1], tostring(a), actual[i][1], tostring(b)))
		end
	end
	local function stats(str, dex, int)
		local db = new("ModDB"):ModDB()
		db:NewMod("Str", "BASE", str)
		db:NewMod("Dex", "BASE", dex)
		db:NewMod("Int", "BASE", int)
		return db
	end
	check("empty", new("ModDB"):ModDB())
	local db = stats(125, 53.5, -12)
	db:NewMod("Str", "INC", 17.5)
	db:NewMod("Str", "MORE", 12.35)
	db:NewMod("Str", "MORE", -3.4)
	db:NewMod("Dex", "BASE", 700, "Tree:1", 2^32, 0)
	db:NewMod("NoAttributeBonuses", "FLAG", true, "Tree:2", 0, 1)
	db:NewMod("Devotion", "BASE", 8.25)
	db:NewMod("Tribute", "BASE", 12.5)
	db:NewMod("DoubledInherentAttributeBonuses", "FLAG", true)
	db:NewMod("HalvesLifeFromStrength", "FLAG", true)
	db:NewMod("DexAccBonusOverride", "OVERRIDE", 0)
	db:NewMod("DexAccBonusOverride", "OVERRIDE", 17)
	check("scaled", db)
	db = stats(21, 64, 64)
	db:NewMod("DexAccBonusOverride", "OVERRIDE", 3.75)
	check("tie", db)
	check("dexterity", stats(15, 41, 28))
	-- Every order of the three, also with equal ones
	for i = 0, 26 do
		check("order "..i, stats(i % 3 + 1, math.floor(i / 3) % 3 + 1, math.floor(i / 9) + 1))
	end
	-- High enough to show a percentage that is off by one
	db = stats(1000, 1000, 1000)
	db:NewMod("Str", "INC", 50)
	db:NewMod("Dex", "MORE", 50)
	check("high", db)
	for _, name in ipairs({ "NoAttributeBonuses", "NoStrengthAttributeBonuses", "NoStrBonusToLife",
		"NoDexterityAttributeBonuses", "NoDexBonusToAccuracy", "NoIntelligenceAttributeBonuses", "NoIntBonusToMana" }) do
		db = stats(32, 17, 93)
		db:NewMod(name, "FLAG", true)
		check(name, db)
	end
	local function reject(store, breakdown)
		assert(#capture(native.nativeActorAttributes, store, breakdown, false) == 0, "Partial attribute publication")
	end
	reject(stats(1, 2, 3), {})
	reject(new("ModDB"):ModDB(stats(1, 2, 3)))
	db = stats(1, 2, 3)
	db.multipliers.Level = 71
	db:NewMod("Int", "BASE", 3, { type = "Multiplier", var = "Level" })
	reject(db)
	-- AND64 never matches a fractional mask. FFI would truncate it to zero.
	db = stats(1, 2, 3)
	db:NewMod("Str", "BASE", 10, "Test", 0.5, 0)
	reject(db)
	db = stats(1, 2, 3)
	db:NewMod("Dex", "INC", 10, "Test", 0, 1.5)
	reject(db)
end
if referenceCalcDefence then
	checkReductions()
	log("8 damage reduction scenarios matched Lua (6 native, 2 fallback)")
	checkShifts()
	log("8 damage shift scenarios matched Lua (5 native, 3 fallback)")
	checkActorPools()
	log("Actor pools matched the pinned Lua calculation")
	checkActorAttributes()
	log("Actor attributes matched the pinned Lua calculation")
end

local db = new("ModDB"):ModDB()
local actor = { output = {} }
db.actor = actor
actor.modDB = db
local enemy = new("ModDB"):ModDB()
actor.enemy = { modDB = enemy, output = {} }
enemy.actor = actor.enemy
local originalScale, originalThreshold = calcs.scaleMod, calcs.modThreshold
local function eval(mod, useNative)
	if useNative then
		calcs.scaleMod, calcs.modThreshold = native.scaleMod, native.modThreshold
	else
		calcs.scaleMod, calcs.modThreshold = originalScale, originalThreshold
	end
	local fn = (not useNative and reference and reference.EvalMod) or db.EvalMod
	local result = fn(db, mod, {})
	if type(result) == "table" then return (result.mod or result).value end
	return result
end

local function check(mod, i)
	local a, b = eval(copyTable(mod), false), eval(copyTable(mod), true)
	if a ~= b or (a == 0 and 1/a ~= 1/b) then
		error(("Modifier %d (%s): Lua %s vs Rust %s"):format(i, mod[1].type, tostring(a), tostring(b)))
	end
end

for i = 1, 16384 do
	local value = (i % 151 - 76) / 7
	local input = (i * 43 % 397 - 99) / 3
	local limit = i % 23 - 5
	local factor = (i % 19 + 1) / 3
	db.multipliers.Sample = input
	db.multipliers.Divisor = factor
	db.multipliers.Cap = limit
	enemy.multipliers.Sample = input + 13
	enemy.multipliers.Cap = limit + 9
	actor.output.Sample = input
	actor.enemy.output.Sample = input + 13
	local tag = {
		type = ({ "Multiplier", "PerStat", "PercentStat" })[i % 3 + 1],
		actor = i % 5 == 0 and "enemy" or nil,
		limitActor = i % 7 == 0 and "enemy" or nil,
		var = "Sample", stat = "Sample",
		-- Some parsed modifiers hold these as text.
		divVar = i % 7 ~= 3 and "Divisor" or nil, percentVar = "Divisor",
		div = i % 7 == 3 and tostring(factor) or nil, percent = i % 7 == 3 and tostring(factor) or nil,
		base = i % 17 - 8,
		limitVar = i % 4 ~= 0 and "Cap" or nil,
		limitTotal = i % 4 == 2, limitNegTotal = i % 4 == 3,
		floor = i % 11 < 5, invert = i % 13 < 7,
	}
	local raw = i % 7 == 0 and { mod = { value = value } } or i % 7 == 1 and { value = value } or value
	check({ value = raw, tag }, i)
	check({ value = value, {
		type = i % 2 == 0 and "StatThreshold" or "MultiplierThreshold",
		stat = "Sample", var = "Sample", threshold = i % 5 == 0 and input or limit,
		thresholdPercent = i % 3 == 0 and factor or nil,
		upper = i % 4 < 2, equals = i % 7 == 0,
	} }, i)
end
calcs.scaleMod, calcs.modThreshold = originalScale, originalThreshold
log("32768 modifier scaling and threshold scenarios matched Lua")

local list = new("ModList"):ModList()
local originalEffect = calcs.scaleEffect
local function effect(mod, scale, nearest, useNative)
	local fn = not useNative and reference and reference.ScaleAddMod or list.ScaleAddMod
	calcs.scaleEffect = useNative and native.scaleEffect or originalEffect
	fn(list, mod, scale, nearest)
	local value = list[1].value
	list[1] = nil
	return type(value) == "table" and value.mod.value or value
end
for i = 1, 16384 do
	local mod = {
		name = i % 5 == 0 and "CritChance" or "Life", type = "BASE",
		value = (i % 201 - 100) / (i % 7 == 0 and 11 or 1),
	}
	if i % 3 == 0 then mod = { value = { mod = mod } } end
	local scale = i % 11 == 0 and 0.5 or (i * 13 % 451) / 100
	local nearest = i % 4 < 2
	local a = effect(mod, scale, nearest, false)
	local b = effect(mod, scale, nearest, true)
	assert(a == b and (a ~= 0 or 1/a == 1/b), ("Effect %d: %.17g vs %.17g"):format(i, a, b))
end
calcs.scaleEffect = originalEffect
log("16384 effect scaling scenarios matched Lua")
