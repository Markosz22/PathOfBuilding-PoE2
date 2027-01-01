local ffi = require("ffi")
ffi.cdef[[
typedef struct {
	double source[5][4], added[5][4], mult[5], baseMultiplier;
} PobBaseHit;
typedef double PobMatrix[5][5];
typedef struct {
	PobMatrix skill, global;
	double remaining[5], globalTotal[5];
} PobConversion;
typedef struct {
	PobMatrix skill, gain;
	double min[5], max[5];
} PobDamageHand;
typedef struct {
	double convertedMin, convertedMax, gainedMin, gainedMax, summedMin, summedMax;
} PobRange;
void pob_convert_v2(PobConversion *);
void pob_gain_v2(PobDamageHand *, int);
void pob_base_hit(const PobBaseHit *, const PobConversion *, PobDamageHand *, PobRange *);
void pob_ranges_v2(const PobConversion *, const PobDamageHand *, PobRange *);
void pob_roll_hit(double, double, double, double, double, double, double, double, double, double, int, double *);
void pob_mitigate_hit(double, double, double, double, double, double, double, double, int, int, int, double, double *);
typedef struct {
	double low, high, lowShare, highShare;
	double amounts[3][3];
} PobLeech;
void pob_add_leech(double, double, double, double, double, double, double, double, PobLeech *);
]]

-- Native calls and Lua fallbacks by reason, read by native/bench.lua and the
-- parity gate. One increment per call. They never change a dispatch decision.
-- Serial means the caller passed no packed conversion (only workers do).
local counts = {
	baseHit = { native = 0, serial = 0, breakdown = 0, inputs = 0 },
	buildDamageConversion = { native = 0 },
	buildDamageGain = { native = 0 },
	damageRanges = { native = 0 },
}

local queries = require("Modules.CalcBase").damageQueries
local types = queries.types
assert(table.concat(types, ",") == "Physical,Lightning,Cold,Fire,Chaos")

-- Index once per Lua state. Resolve only queries present in this skill or its
-- parents, keeping flag checks, conditional tags and limits in ModStore:Sum.
local function compile(skillNames, globalNames)
	local lookup = {}
	local function add(i, j, skill, ...)
		local query = { i = i-1, j = j-1, skill = skill, n = select("#", ...), ... }
		for k = 1, query.n do
			local name = query[k]
			if name then
				lookup[name] = lookup[name] or {}
				table.insert(lookup[name], query)
			end
		end
	end
	for i, from in ipairs(types) do
		for j, to in ipairs(types) do
			add(i, j, true, skillNames(from, to))
			add(i, j, false, globalNames(from, to))
		end
	end
	return lookup
end
local conversion = compile(queries.skillConversion, queries.conversion)
local gain = compile(queries.skillGain, queries.gain)

local function resolve(lookup, mods, cfg, skill, global)
	local seen = {}
	local function apply(list)
		if list then
			for _, q in ipairs(list) do
				if not seen[q] then
					seen[q] = true
					local matrix = q.skill and skill or global
					matrix[q.i][q.j] = mods:Sum("BASE", cfg, unpack(q, 1, q.n))
				end
			end
		end
	end
	local store = mods
	while store do
		if store.mods then
			for name in pairs(store.mods) do apply(lookup[name]) end
		else
			for _, mod in ipairs(store) do apply(lookup[mod.name]) end
		end
		store = store.parent
	end
end

local baseKeys, skillNames, enemyNames = {}, { "AddedDamage" }, {}
for i, name in ipairs(types) do
	local low, high, mult = name.."Min", name.."Max", "Added"..name.."Damage"
	table.insert(skillNames, low)
	table.insert(skillNames, high)
	table.insert(skillNames, mult)
	table.insert(enemyNames, "Self"..low)
	table.insert(enemyNames, "Self"..high)
	baseKeys[i] = {
		low = low, high = high, bonusLow = name.."BonusMin", bonusHigh = name.."BonusMax",
		selfLow = "Self"..low, selfHigh = "Self"..high, mult = mult,
		outLow = low.."Base", outHigh = high.."Base",
	}
end

for _, names in ipairs({ skillNames, enemyNames }) do
	for _, name in ipairs(names) do names[name] = true end
end

-- Scan both flat skill lists and indexed parent stores. A tagged row
-- can read bases published earlier in this pass, so decline the whole hand.
local function collect(store, names, found)
	while store do
		if store.mods then
			for _, name in ipairs(names) do
				local mods = store.mods[name]
				if mods then
					for i = 1, #mods do
						local m = mods[i]
						if getmetatable(m) ~= nil or m[1] or type(m.value) ~= "number" then return false end
					end
					found[name] = true
				end
			end
		else
			for i = 1, #store do
				local m = store[i]
				if getmetatable(m) ~= nil then return false end
				if names[m.name] then
					if m[1] or type(m.value) ~= "number" then return false end
					found[m.name] = true
				end
			end
		end
		store = store.parent
	end
	return true
end

-- Callable, so NativeCalcs can bind it, and its counters stay outside the
-- function table that NativePower installs into calcs.
return setmetatable({ counts = counts }, { __call = function(_, lib)
	-- Reject a stale DLL before installing any of these adapters.
	assert(lib.pob_convert_v2 and lib.pob_gain_v2 and lib.pob_ranges_v2 and lib.pob_base_hit)

	local luaBaseHit = require("Modules.CalcBase").baseHit
	local batch, seen = ffi.new("PobBaseHit"), {}
	local empty = ffi.new("PobBaseHit")
	for i = 0, 4 do empty.mult[i] = 1 end
	local function packBase(mods, enemy, source, multiplier, cfg)
		wipeTable(seen)
		if type(multiplier) ~= "number" or not collect(mods, skillNames, seen) or not collect(enemy, enemyNames, seen) then
			return false
		end
		local inputs = next(seen) and batch or empty
		inputs.baseMultiplier = multiplier
		for i, k in ipairs(baseKeys) do
			local low, high = source[k.low] or 0, source[k.high] or 0
			local bonusLow, bonusHigh = source[k.bonusLow] or 0, source[k.bonusHigh] or 0
			if type(low) ~= "number" or type(high) ~= "number" or type(bonusLow) ~= "number" or type(bonusHigh) ~= "number" then
				return false
			end
			local row = inputs.source[i-1]
			row[0], row[1], row[2], row[3] = low, bonusLow, high, bonusHigh
		end
		if inputs == empty then return inputs end
		for i, k in ipairs(baseKeys) do
			local a = batch.added[i-1]
			a[0] = seen[k.low] and mods:Sum("BASE", cfg, k.low) or 0
			a[1] = seen[k.selfLow] and enemy:Sum("BASE", cfg, k.selfLow) or 0
			a[2] = seen[k.high] and mods:Sum("BASE", cfg, k.high) or 0
			a[3] = seen[k.selfHigh] and enemy:Sum("BASE", cfg, k.selfHigh) or 0
			batch.mult[i-1] = (seen[k.mult] or seen.AddedDamage) and calcLib.mod(mods, cfg, k.mult, "AddedDamage") or 1
		end
		return inputs
	end

	local function baseHit(mods, enemy, source, output, active, skillData, cfg, c, d, breakdown)
		local inputs = c and not breakdown and packBase(mods, enemy, source, active.activeEffect.grantedEffectLevel.baseMultiplier or skillData.baseMultiplier or 1, cfg)
		local counter = counts.baseHit
		if not inputs then
			local reason = not c and "serial" or breakdown and "breakdown" or "inputs"
			counter[reason] = counter[reason] + 1
			return luaBaseHit(mods, enemy, source, output, active, skillData, cfg, c, d, breakdown)
		end
		counter.native = counter.native + 1
		-- The hand already owns the gain matrix. Write bases there and apply
		-- conversion and gain before crossing back to Lua.
		local ranges = ffi.new("PobRange[5]")
		lib.pob_base_hit(inputs, c, d, ranges)
		for i, k in ipairs(baseKeys) do
			output[k.outLow] = d.min[i-1]
			output[k.outHigh] = d.max[i-1]
		end
		return ranges
	end

	local function buildDamageConversion(active, mods, cfg, packedOnly)
		local c = ffi.new("PobConversion")
		resolve(conversion, mods, cfg, c.skill, c.global)
		lib.pob_convert_v2(c)
		counts.buildDamageConversion.native = counts.buildDamageConversion.native + 1
		if packedOnly then return c end
		active.conversionTable = wipeTable(active.conversionTable)
		active.gainTable = wipeTable(active.gainTable)
		for i, from in ipairs(types) do
			local row = { mult = c.remaining[i-1] }
			active.conversionTable[from] = row
			active.gainTable[from] = {}
			for j, to in ipairs(types) do row[to] = c.skill[i-1][j-1] end
		end
		return c
	end

	local function buildDamageGain(active, mods, cfg, packedOnly)
		-- resolve writes only matching queries. Each hand starts with zero gains.
		local d = ffi.new("PobDamageHand")
		resolve(gain, mods, cfg, d.skill, d.gain)
		local cold = mods:Flag(cfg, "DamageGainIsOnlyCold")
		lib.pob_gain_v2(d, cold and 1 or 0)
		counts.buildDamageGain.native = counts.buildDamageGain.native + 1
		if packedOnly then return d end
		for i, from in ipairs(types) do
			local row = {}
			active.gainTable[from] = row
			for j, to in ipairs(types) do
				if not cold or to == "Cold" then row[to] = d.gain[i-1][j-1] end
			end
		end
		return d
	end

	local function damageRanges(active, output, cfg, c, d)
		assert(c and d, "Missing native damage buffers")
		local ranges = ffi.new("PobRange[5]")
		for i, from in ipairs(types) do
			d.min[i-1], d.max[i-1] = output[from.."MinBase"], output[from.."MaxBase"]
		end
		lib.pob_ranges_v2(c, d, ranges)
		counts.damageRanges.native = counts.damageRanges.native + 1
		return ranges
	end

	-- Each state owns its scratch buffers. Calls are synchronous and only
	-- scalar results escape to the calculation and breakdown tables.
	local roll = ffi.new("double[4]")
	local function rollHit(low, high, output, warcry, crit, lucky, unscalable)
		lib.pob_roll_hit(low, high, output.ScaledDamageEffect, output.FistOfWarDamageEffect,
			output.AncestralCallDamageEffect, output.AncestralEmpowermentDamageEffect,
			output.AncestralEmpowermentCombinedDamageEffect, warcry, crit and output.CritMultiplier or 1, lucky, unscalable and 1 or 0, roll)
		return roll[0], roll[1], roll[2], roll[3]
	end

	local hit = ffi.new("double[7]")
	local function mitigateHit(low, high, avg, takenInc, takenMore, resist, minPen, pen, cannotIgnore, ignoreNonNegative, usesResistance, invert)
		lib.pob_mitigate_hit(low, high, avg, takenInc, takenMore, resist, minPen, pen,
			cannotIgnore and 1 or 0, ignoreNonNegative and 1 or 0, usesResistance and 1 or 0, invert, hit)
		return hit[0], hit[1], hit[2], hit[3], hit[4], hit[5], hit[6]
	end

	local leech = ffi.new("PobLeech")
	local resources = { "Life", "Mana", "EnergyShield" }
	local function addLeech(output, pass, name, total, avg, low, high)
		local life = output["LifeLeechFrom"..name] or 0
		local mana = output["ManaLeechFrom"..name] or 0
		local shield = output["EnergyShieldLeechFrom"..name] or 0
		local active = life > 0 or mana > 0 or shield > 0
		if active then
			for i, res in ipairs(resources) do
				local key = res.."LeechAmount"..pass
				local row = leech.amounts[i-1]
				row[0], row[1], row[2] = output[key.."Avg"], output[key.."Min"], output[key.."Max"]
			end
		end
		lib.pob_add_leech(total, avg, low, high, data.misc.LeechDmgCap, life, mana, shield, leech)
		if active then
			for i, res in ipairs(resources) do
				local key = res.."LeechAmount"..pass
				local row = leech.amounts[i-1]
				output[key.."Avg"], output[key.."Min"], output[key.."Max"] = row[0], row[1], row[2]
			end
		end
		return leech.low, leech.high, leech.lowShare, leech.highShare
	end

	return {
		baseHit = baseHit,
		rollHit = rollHit,
		mitigateHit = mitigateHit,
		addLeech = addLeech,
		buildDamageConversion = buildDamageConversion,
		buildDamageGain = buildDamageGain,
		damageRanges = damageRanges,
	}
end })
