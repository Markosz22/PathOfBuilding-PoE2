local lua, native, log = ...
local types = lua.damageQueries.types
local fields = { "convertedMin", "convertedMax", "gainedMin", "gainedMax", "summedMin", "summedMax" }
local seed = 113
local function nextInt(n)
	seed = seed * 16807 % 2147483647
	return seed % n
end

local function run(engine, mods, cfg, output, packedOnly)
	local active = { skillModList = mods, conversionTable = {}, gainTable = {} }
	local packedConversion = engine.buildDamageConversion(active, mods, cfg, packedOnly)
	local packedGain = engine.buildDamageGain(active, mods, cfg, packedOnly)
	if engine == native then
		assert(packedConversion and packedGain, "Native damage buffers missing")
	end
	return active, engine.damageRanges(active, output, cfg, packedConversion, packedGain)
end

for case = 1, 4096 do
	local db = new("ModDB"):ModDB()
	local base = new("ModList"):ModList(db)
	local mods = new("ModList"):ModList(base)
	local stores = { db, base, mods }
	local cfg = { flags = case % 2 == 0 and ModFlag.Attack or ModFlag.Spell }
	local output = {}
	for _, name in ipairs(types) do
		output[name.."MinBase"] = nextInt(10000) / 13
		output[name.."MaxBase"] = nextInt(20000) / 7
	end
	for i = 1, case % 37 do
		local store = stores[nextInt(3)+1]
		local from, to = types[nextInt(5)+1], types[nextInt(5)+1]
		local prefix = ({ "", from, "NonChaos", "Elemental" })[nextInt(4)+1]
		local kind = ({ "DamageConvertTo", "DamageGainAs", "DamageAs", "Skill"..from.."DamageConvertTo", "Skill"..from.."DamageGainAs" })[nextInt(5)+1]
		local name = (kind:match("^Skill") and "" or prefix) .. kind .. to
		store:NewMod(name, "BASE", (nextInt(400)-50)/3, "Test", i % 4 == 0 and ModFlag.Attack or 0)
	end
	if case % 3 == 0 then db:NewMod("DamageGainIsOnlyCold", "FLAG", true, "Test") end
	local a, ar = run(lua, mods, cfg, output)
	local b, br = run(native, mods, cfg, output)
	local worker, wr = run(native, mods, cfg, output, true)
	assert(not next(worker.conversionTable) and not next(worker.gainTable))
	local function check(label, actual, expected)
		if actual ~= expected then
			error(("Case %d %s Rust %s Lua %s"):format(case, label, tostring(actual), tostring(expected)))
		end
	end
	for i, from in ipairs(types) do
		check(from, b.conversionTable[from].mult, a.conversionTable[from].mult)
		for _, to in ipairs(types) do
			check(from.."Convert"..to, b.conversionTable[from][to], a.conversionTable[from][to])
			check(from.."Gain"..to, b.gainTable[from][to], a.gainTable[from][to])
		end
		for _, field in ipairs(fields) do
			check(from..field, br[i-1][field], ar[i-1][field])
			check("worker "..from..field, wr[i-1][field], ar[i-1][field])
		end
	end
end
log("4096 conversion, gain and damage range scenarios matched Lua")

local function compare(case, label, a, b)
	for key, value in pairs(a) do
		local other = b[key]
		if value ~= other or (value == 0 and 1/value ~= 1/other) then
			error(("Case %d %s[%s] Lua %.17g vs Rust %.17g"):format(case, label, key, value, other))
		end
	end
end

local function checkBaseHit()
	local block = assert(referenceCalcOffence:match("%-%- Calculate base hit damage(.-)if breakdown then"),
		"Review the upstream base hit boundary")
	local upstream = assert(loadstring(table.concat({
		assert(referenceCalcOffence:match("local dmgTypeList = %b{}")),
		"return function(skillModList, enemyDB, source, output, multiplier, cfg)",
		"local activeSkill = { activeEffect = { grantedEffectLevel = { baseMultiplier = multiplier } } }",
		"local skillData = {}", block, "end end",
	}, "\n"), "@reference/baseHit"))()

	local db = new("ModDB"):ModDB()
	local base = new("ModList"):ModList(db)
	local mods = new("ModList"):ModList(base)
	local enemy = new("ModDB"):ModDB()
	db:NewMod("PhysicalMin", "BASE", 3.25)
	base:NewMod("PhysicalMin", "BASE", 1.75)
	mods:NewMod("PhysicalMin", "BASE", 8, "Skill", ModFlag.Attack)
	mods:NewMod("PhysicalMax", "BASE", 31, "Skill", ModFlag.Spell)
	base:NewMod("ColdMin", "BASE", 4, "Skill", 0, 1)
	db:NewMod("ColdMax", "BASE", 16, "Skill", 0, 2)
	enemy:NewMod("SelfPhysicalMax", "BASE", 23.75)
	enemy:NewMod("SelfFireMin", "BASE", 7, "Test", ModFlag.Attack)
	db:NewMod("AddedDamage", "INC", 17)
	base:NewMod("AddedPhysicalDamage", "INC", -8.5)
	mods:NewMod("AddedPhysicalDamage", "MORE", 12.35)
	mods:NewMod("AddedDamage", "MORE", 6.7)
	db:NewMod("AddedDamage", "MORE", -3.4)
	base:NewMod("PhysicalDamageConvertToLightning", "BASE", 37)
	mods:NewMod("PhysicalDamageGainAsChaos", "BASE", 13)

	local actual = {}
	local function check(case, cfg, source, multiplier)
		local expected = {}
		upstream(mods, enemy, source, expected, multiplier, cfg)
		local _, ranges = run(lua, mods, cfg, expected)
		local level = { baseMultiplier = case == 1 and multiplier or nil }
		local active = { skillModList = mods, activeEffect = { grantedEffectLevel = level } }
		local skillData = { baseMultiplier = case == 2 and multiplier or nil }
		local c = assert(native.buildDamageConversion(active, mods, cfg, true))
		local d = assert(native.buildDamageGain(active, mods, cfg, true))
		local packed = assert(native.baseHit(mods, enemy, source, actual, active, skillData, cfg, c, d),
			"Unexpected base hit fallback "..case)
		for i, name in ipairs(types) do
			for _, suffix in ipairs({ "MinBase", "MaxBase" }) do
				local key = name..suffix
				local value = assert(expected[key], "Missing upstream base "..key)
				assert(actual[key] == value and (value ~= 0 or 1/value == 1/actual[key]), "Base mismatch "..case.." "..key)
			end
			compare(case, name, ranges[i-1], packed[i-1])
		end
	end
	local cfg = { flags = ModFlag.Attack, keywordFlags = 1 }
	local source = { PhysicalMin = 29, PhysicalMax = 73, PhysicalBonusMin = 2.5, FireBonusMax = 8 }
	check(1, cfg, source, 1.375)
	check(2, { flags = ModFlag.Spell, keywordFlags = 2 }, { ChaosMax = 57 }, 0.875)

	local active = { activeEffect = { grantedEffectLevel = {} } }
	local c = native.buildDamageConversion(active, mods, cfg, true)
	local d = native.buildDamageGain(active, mods, cfg, true)
	-- Numeric text is legal for Lua arithmetic but cannot be packed directly.
	local expected = {}
	local textSource = { PhysicalMin = "29", PhysicalBonusMin = "2.5" }
	upstream(mods, enemy, textSource, expected, 1, cfg)
	assert(native.baseHit(mods, enemy, textSource, actual, active, {}, cfg, c, d) == nil)
	compare(3, "numeric text", expected, actual)

	-- A tagged row must take the original interleaved path.
	enemy.conditions.Sample = true
	enemy:NewMod("SelfChaosMax", "BASE", 11, { type = "Condition", var = "Sample" })
	upstream(mods, enemy, source, expected, 1, cfg)
	assert(native.baseHit(mods, enemy, source, actual, active, {}, cfg, c, d) == nil)
	compare(4, "tagged base", expected, actual)
end
if referenceCalcOffence then
	checkBaseHit()
	log("Worker bases matched the pinned loop and packed ranges matched local Lua")
end

for case = 1, 8192 do
	local output = {
		ScaledDamageEffect = nextInt(300) / 100,
		FistOfWarDamageEffect = nextInt(200) / 100,
		AncestralCallDamageEffect = nextInt(300) / 100,
		AncestralEmpowermentDamageEffect = nextInt(200) / 100,
		AncestralEmpowermentCombinedDamageEffect = nextInt(200) / 100,
		CritMultiplier = nextInt(500) / 100,
	}
	local low, high = nextInt(10000), 10000 + nextInt(90000)
	local warcry = nextInt(400) / 100
	local lucky = case % 3 == 0 and nextInt(101) / 100 or case % 2
	local function roll(engine)
		return { engine.rollHit(low, high, output, warcry, case % 4 < 2, lucky, case % 11 == 0) }
	end
	local r = roll(lua)
	compare(case, "roll", r, roll(native))
	local resist = case % 5 == 0 and 0 or nextInt(301) - 150
	local floor, pen = -nextInt(50), nextInt(150)
	local inc, more = nextInt(401) - 100, nextInt(300) / 100
	local invert = case % 7 == 0 and 0 or nextInt(101) / 100
	local function mitigate(engine)
		return { engine.mitigateHit(r[1], r[2], r[3], inc, more, resist, floor, pen,
			case % 2 == 0, case % 4 < 2, case % 8 < 4, invert) }
	end
	compare(case, "mitigation", mitigate(lua), mitigate(native))

	local pass = case % 2 == 0 and "Hit" or "Crit"
	local a, b = {}, {}
	for _, res in ipairs({ "Life", "Mana", "EnergyShield" }) do
		for _, stat in ipairs({ "Min", "Max", "Avg" }) do
			local key = res.."LeechAmount"..pass..stat
			a[key] = nextInt(1000) / 3
			b[key] = a[key]
		end
	end
	local total = data.misc.LeechDmgCap * (1 + nextInt(1000)) / 500
	for _, name in ipairs(types) do
		for _, res in ipairs({ "Life", "Mana", "EnergyShield" }) do
			local key = res.."LeechFrom"..name
			a[key] = case % 5 == 0 and 0 or (nextInt(100) - 25) / 3
			b[key] = a[key]
		end
		local avg = case % 4 == 0 and total or total * nextInt(100) / 100
		local min, max = case % 3 == 0 and 0 or avg / 2, avg + high
		local x = { lua.addLeech(a, pass, name, total, avg, min, max) }
		local y = { native.addLeech(b, pass, name, total, avg, min, max) }
		compare(case, "leech breakdown", x, y)
		compare(case, "leech amounts", a, b)
	end
end
log("8192 hit, resistance and capped leech scenarios matched Lua")
