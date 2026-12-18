local calcs, native, reference, log = ...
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
		divVar = "Divisor", percentVar = "Divisor",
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
