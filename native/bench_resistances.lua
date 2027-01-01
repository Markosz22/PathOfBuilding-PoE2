local calcs, native, reference, upstreamDB, log = ...

-- Run the original loop after conversion and Melding, with the pinned INC/MORE helpers.
local block = assert(referenceCalcDefence:match("(for _, elem in ipairs%(resistTypeList%) do%s+local min, max, total, dotTotal.-)%s+if breakdown then%s+breakdown.Ward"),
	"Review the upstream resistance boundary")
local upstream = assert(loadstring(table.concat({
	assert(referenceCalcDefence:match("local resistTypeList = %b{}")),
	assert(referenceCalcDefence:match("local isElemental = %b{}")),
	"local m_min, m_max, m_modf = math.min, math.max, math.modf",
	"local calcLib = {}",
	assert(referenceCalcTools:match("(function calcLib%.mod%(.-function calcLib%.mods%(.-\nend)")),
	"return function(modDB, output, breakdown)", block, "end",
}, "\n"), "@reference/resistances"))()

local function oracleDB(db)
	local copy = { mods = db.mods, conditions = db.conditions, actor = db.actor, parent = db.parent and oracleDB(db.parent) }
	return setmetatable(copy, { __index = function(_, k) return upstreamDB[k] or reference[k] end })
end

local function capture(fn, db, dispatch)
	local order = {}
	local output = setmetatable({}, { __newindex = function(t, key, value)
		order[#order + 1] = key
		rawset(t, key, value)
	end })
	-- Upstream may read a modifier name the adapter never packs. Record both sides.
	local mods, reads = db.mods, {}
	db.mods = setmetatable({}, { __index = function(_, name)
		if name ~= nil then reads[name] = true end
		return mods[name]
	end, __newindex = mods })
	assert(fn(db, output, nil) == dispatch, "Unexpected resistance dispatch")
	db.mods = mods
	assert(#order == 40, "Review resistance output fields")
	return output, order, reads
end

local function checkResistance(i, db, useRust)
	local expected, order, reads = capture(upstream, oracleDB(db), nil)
	local function compare(source, result, keys)
		for pos, key in ipairs(order) do
			assert(keys[pos] == key, ("Resistance %d %s wrote %s before %s"):format(i, source, keys[pos], key))
			local a, b = expected[key], result[key]
			assert(a == b and (a ~= 0 or 1/a == 1/b),
				("Resistance %d %s %s: expected %.17g, got %.17g"):format(i, source, key, a, b))
		end
	end
	compare("Lua", capture(calcs.resistances, db, false))
	local result, keys, nativeReads = capture(native.resistances, db, useRust)
	compare("native", result, keys)
	if useRust then
		for name in pairs(reads) do
			assert(nativeReads[name], ("Resistance %d ignores %s, which the reference reads"):format(i, name))
		end
	end
end

local db = new("ModDB"):ModDB()
checkResistance(1, db, true)
db:NewMod("ElementalResistMax", "BASE", 76.75)
db:NewMod("ColdResistMax", "BASE", 31)
db:NewMod("ElementalResist", "BASE", 3.25)
db:NewMod("FireResist", "BASE", -3.75)
db:NewMod("ColdResist", "BASE", 98.5)
db:NewMod("LightningResist", "BASE", -241.5)
db:NewMod("ChaosResist", "BASE", -19.75)
db:NewMod("FireResist", "BASE", 13, "Tree:1", ModFlag.Dot)
db:NewMod("ColdResist", "BASE", -50, "Tree:2", 0, 1)
db:NewMod("TotemElementalResistMax", "BASE", 70)
db:NewMod("TotemFireResist", "BASE", 65.5)
db:NewMod("TotemElementalResist", "INC", 20)
checkResistance(2, db, true)
-- Each MORE bucket rounds separately before the two factors multiply.
db:NewMod("ColdResist", "MORE", 10.49)
db:NewMod("ElementalResist", "MORE", 10.49)
db:NewMod("ChaosResist", "INC", -125)
checkResistance(3, db, true)
db:NewMod("FireResist", "OVERRIDE", 0)
db:NewMod("ColdResistMax", "OVERRIDE", 0)
db:NewMod("TotemFireResist", "OVERRIDE", 0)
checkResistance(4, db, true)
db = new("ModDB"):ModDB()
for i = 1, 65 do db:NewMod("LightningResist", "BASE", 1) end
checkResistance(5, db, true)
db.conditions.Sample = true
db:NewMod("FireResist", "BASE", 17, { type = "Condition", var = "Sample" })
checkResistance(6, db, false)
local parent = new("ModDB"):ModDB()
parent:NewMod("ColdResist", "BASE", 42)
checkResistance(7, new("ModDB"):ModDB(parent), false)
db = new("ModDB"):ModDB()
db:NewMod("MaxBlockChanceModsApplyMaxResist", "FLAG", true)
db:NewMod("BlockChanceMax", "BASE", 7)
db:NewMod("FireResist", "BASE", 20)
checkResistance(8, db, false)
log("8 resistance scenarios matched Lua (5 native, 3 fallback)")
