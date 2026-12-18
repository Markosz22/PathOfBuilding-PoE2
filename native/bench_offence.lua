local lua, native, log = ...
local types = lua.damageQueries.types
local fields = { "convertedMin", "convertedMax", "gainedMin", "gainedMax", "summedMin", "summedMax" }
local seed = 113
local function nextInt(n)
	seed = seed * 16807 % 2147483647
	return seed % n
end

local function run(engine, mods, cfg, output)
	local active = { skillModList = mods, conversionTable = {}, gainTable = {} }
	engine.buildDamageConversion(active, mods, cfg)
	engine.buildDamageGain(active, mods, cfg)
	return active, engine.damageRanges(active, output, cfg)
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
		return { engine.rollHit(low, high, output, warcry, case % 4 < 2, lucky) }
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
