local ffi = require("ffi")
ffi.cdef[[
typedef double PobMatrix[5][5];
typedef struct {
	PobMatrix skill, global;
	double remaining[5], globalTotal[5];
	unsigned char order[5][5];
} PobConversion;
typedef struct {
	PobMatrix conversion, gain;
	double remaining[5], min[5], max[5];
} PobDamage;
typedef struct {
	double convertedMin, convertedMax, gainedMin, gainedMax, summedMin, summedMax;
} PobRange;
void pob_normalize(PobConversion *);
void pob_convert(PobConversion *);
void pob_gain(const double *, double *, int);
void pob_ranges(const PobDamage *, PobRange *);
void pob_roll_hit(double, double, double, double, double, double, double, double, double, double, double *);
void pob_mitigate_hit(double, double, double, double, double, double, double, double, int, int, int, double, double *);
typedef struct {
	double low, high, lowShare, highShare;
	double amounts[3][3];
} PobLeech;
void pob_add_leech(double, double, double, double, double, double, double, double, PobLeech *);
]]

local queries = require("Modules.CalcBase").damageQueries
local types = queries.types
assert(table.concat(types, ",") == "Physical,Lightning,Cold,Fire,Chaos")
local index = {}
for i, name in ipairs(types) do index[name] = i end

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

return function(lib)
	local function buildDamageConversion(active, mods, cfg)
		local c = ffi.new("PobConversion")
		resolve(conversion, mods, cfg, c.skill, c.global)
		lib.pob_normalize(c)
		active.conversionTable = wipeTable(active.conversionTable)
		active.gainTable = wipeTable(active.gainTable)
		for i, from in ipairs(types) do
			local row = {}
			active.conversionTable[from] = row
			active.gainTable[from] = {}
			for j, to in ipairs(types) do row[to] = c.skill[i-1][j-1] end
			row.mult = c.remaining[i-1]
			local pending = {}
			if row.mult > 0 and c.globalTotal[i-1] > 0 then pending[from] = true end
			for to, amount in pairs(row) do
				if to ~= "mult" and amount > 0 and c.globalTotal[index[to]-1] > 0 then
					pending[to] = true
				end
			end
			local n = 0
			for name in pairs(pending) do
				c.order[i-1][n] = index[name]
				n = n + 1
			end
		end
		lib.pob_convert(c)
		for i, from in ipairs(types) do
			local row = active.conversionTable[from]
			row.mult = c.remaining[i-1]
			for j, to in ipairs(types) do row[to] = c.skill[i-1][j-1] end
		end
	end

	local function buildDamageGain(active, mods, cfg)
		local skill, global = ffi.new("PobMatrix"), ffi.new("PobMatrix")
		resolve(gain, mods, cfg, skill, global)
		local cold = mods:Flag(cfg, "DamageGainIsOnlyCold")
		lib.pob_gain(skill[0], global[0], cold and 1 or 0)
		for i, from in ipairs(types) do
			local row = {}
			active.gainTable[from] = row
			for j, to in ipairs(types) do
				if not cold or to == "Cold" then row[to] = global[i-1][j-1] end
			end
		end
	end

	local function damageRanges(active, output)
		local d = ffi.new("PobDamage")
		local ranges = ffi.new("PobRange[5]")
		for i, from in ipairs(types) do
			local row = active.conversionTable[from]
			d.remaining[i-1] = row.mult
			d.min[i-1], d.max[i-1] = output[from.."MinBase"], output[from.."MaxBase"]
			for j, to in ipairs(types) do
				d.conversion[i-1][j-1] = row[to]
				d.gain[i-1][j-1] = active.gainTable[from][to] or 0
			end
		end
		lib.pob_ranges(d, ranges)
		return ranges
	end

	-- Each state owns its scratch buffers. Calls are synchronous and only
	-- scalar results escape to the calculation and breakdown tables.
	local roll = ffi.new("double[4]")
	local function rollHit(low, high, output, warcry, crit, lucky)
		lib.pob_roll_hit(low, high, output.ScaledDamageEffect, output.FistOfWarDamageEffect,
			output.AncestralCallDamageEffect, output.AncestralEmpowermentDamageEffect,
			output.AncestralEmpowermentCombinedDamageEffect, warcry, crit and output.CritMultiplier or 1, lucky, roll)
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
		rollHit = rollHit,
		mitigateHit = mitigateHit,
		addLeech = addLeech,
		buildDamageConversion = buildDamageConversion,
		buildDamageGain = buildDamageGain,
		damageRanges = damageRanges,
	}
end
