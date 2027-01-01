local ffi = require("ffi")
ffi.cdef[[
typedef struct { double value; int64_t flags, keywords; } PobNumericMod;
typedef struct { double value; int64_t flags, keywords; unsigned int kind; } PobResistMod;
typedef struct { size_t ends[20]; double values[40]; } PobResistBatch;
void pob_resistances(const PobResistMod *, PobResistBatch *, int64_t, int64_t, double, double);
typedef struct { size_t ends[16]; double values[15]; unsigned char elemental[5]; } PobReductions;
void pob_damage_reductions(const PobNumericMod *, PobReductions *, int64_t, double, double);
typedef struct {
	size_t ends[50];
	double enemy[5], hit[5][5], dot[5][5], taken[5], total;
} PobDamageShifts;
void pob_damage_shifts(const PobNumericMod *, PobDamageShifts *, int64_t);
double pob_sum_mods(const PobNumericMod *, size_t, int64_t, int64_t, int64_t, double);
double pob_scale_effect(double, double, double, int);
int pob_match_mod(int64_t, int64_t, int64_t, int64_t, int64_t);
double pob_scale_mod(double, double, double, double, double, int, int, int, int);
int pob_mod_threshold(double, double, int, int, double);
]]

-- Native calls and Lua fallbacks by reason, read by native/bench.lua and the
-- parity gate. One increment per call. They never change a dispatch decision.
-- Sums count buckets: small means a source filter or fewer than 8 rows.
local counts = {
	resistances = { native = 0, breakdown = 0, parent = 0, block = 0, tagged = 0, value = 0 },
	damageShifts = { native = 0, breakdown = 0, parent = 0, tagged = 0, value = 0 },
	damageReductions = { native = 0, parent = 0, tagged = 0, value = 0 },
	sumBucket = { native = 0, empty = 0, small = 0, tagged = 0, value = 0 },
}

local function bindResistances(lib, calcs)
	local luaResistances = calcs.resistances
	local inputs, outputs = {}, {}
	local kinds = { BASE = 0, INC = 1, MORE = 2, OVERRIDE = 3 }
	local capacity = 64
	local rows = ffi.new("PobResistMod[?]", capacity)
	local batch = ffi.new("PobResistBatch")
	local counter = counts.resistances
	local function fallback(reason, db, output, breakdown)
		counter[reason] = counter[reason] + 1
		return luaResistances(db, output, breakdown)
	end
	assert(table.concat(calcs.resistTypeList, ",") == "Fire,Cold,Lightning,Chaos", "Review native resistance layout")
	for i = 1, 5 do
		local name = (calcs.resistTypeList[i] or "Elemental") .. "Resist"
		local totem = "Totem" .. name
		for _, key in ipairs({ name, name.."Max", totem, totem.."Max" }) do
			inputs[#inputs+1] = key
		end
		if i <= 4 then
			for _, key in ipairs({ name.."Total", name, name.."OverCap", name.."Over75", "Missing"..name,
				name.."OverTime", totem, totem.."Total", totem.."OverCap", "Missing"..totem }) do
				outputs[#outputs+1] = key
			end
		end
	end
	return function(db, output, breakdown)
		-- The block flag and tagged rows can read previously published resistance
		-- fields. Keep the original interleaving whenever those queries are present.
		if breakdown or db.parent or db.mods.MaxBlockChanceModsApplyMaxResist then
			return fallback(breakdown and "breakdown" or db.parent and "parent" or "block", db, output, breakdown)
		end
		local count = 0
		for i, name in ipairs(inputs) do
			local mods = db.mods[name]
			if mods then
				for j = 1, #mods do
					local mod = mods[j]
					if getmetatable(mod) ~= nil then return fallback("tagged", db, output) end
					local kind = kinds[mod.type]
					if kind then
						if mod[1] or type(mod.value) ~= "number" or
							(kind == 2 and data.highPrecisionMods[mod.name] and data.highPrecisionMods[mod.name].MORE) then
							return fallback(mod[1] and "tagged" or "value", db, output)
						end
						if count == capacity then
							capacity = capacity * 2
							local expanded = ffi.new("PobResistMod[?]", capacity)
							ffi.copy(expanded, rows, ffi.sizeof(rows))
							rows = expanded
						end
						local row = rows[count]
						row.value, row.flags, row.keywords, row.kind = mod.value, mod.flags, mod.keywordFlags, kind
						count = count + 1
					end
				end
			end
			batch.ends[i-1] = count
		end
		lib.pob_resistances(rows, batch, KeywordFlag.MatchAll, ModFlag.Dot, data.misc.ResistFloor, data.misc.MaxResistCap)
		counter.native = counter.native + 1
		for i, key in ipairs(outputs) do output[key] = batch.values[i-1] end
		return true
	end
end

local function bindDamageShifts(lib, calcs)
	local luaShifts, types = calcs.damageShifts, calcs.damageShiftTypes
	assert(table.concat(types, ",") == "Physical,Lightning,Cold,Fire,Chaos", "Review native damage shift layout")
	local inputs, enemy, taken = {}, {}, {}
	for i = 1, 6 do
		local source = types[i] or "Elemental"
		if types[i] then
			enemy[i], taken[i] = source.."EnemyDamage", source.."TakenDamage"
		end
		for _, dest in ipairs(types) do
			if dest ~= source then
				inputs[#inputs+1] = source.."DamageTakenAs"..dest
				inputs[#inputs+1] = source.."DamageFromHitsTakenAs"..dest
			end
		end
	end
	assert(#inputs == 50)
	local batch = ffi.new("PobDamageShifts")
	local capacity = 64
	local rows = ffi.new("PobNumericMod[?]", capacity)
	local counter = counts.damageShifts
	local function fallback(reason, db, actor, output, breakdown)
		counter[reason] = counter[reason] + 1
		return luaShifts(db, actor, output, breakdown)
	end
	return function(db, actor, output, breakdown)
		if breakdown or db.parent then return fallback(breakdown and "breakdown" or "parent", db, actor, output, breakdown) end
		-- Tagged rows can read earlier outputs. Check the entire batch before
		-- clearing either table, so Lua can still evaluate in source order.
		local count = 0
		for i, name in ipairs(inputs) do
			local mods = db.mods[name]
			if mods then
				for j = 1, #mods do
					local mod = mods[j]
					if getmetatable(mod) ~= nil then return fallback("tagged", db, actor, output) end
					if mod.type == "BASE" then
						if mod[1] or type(mod.value) ~= "number" or type(mod.flags) ~= "number" or type(mod.keywordFlags) ~= "number" then
							return fallback(mod[1] and "tagged" or "value", db, actor, output)
						end
						if count == capacity then
							capacity = capacity * 2
							local expanded = ffi.new("PobNumericMod[?]", capacity)
							ffi.copy(expanded, rows, ffi.sizeof(rows))
							rows = expanded
						end
						local row = rows[count]
						row.value, row.flags, row.keywords = mod.value, mod.flags, mod.keywordFlags
						count = count + 1
					end
				end
			end
			batch.ends[i-1] = count
		end
		for i, name in ipairs(enemy) do batch.enemy[i-1] = output[name] end
		lib.pob_damage_shifts(rows, batch, KeywordFlag.MatchAll)
		counter.native = counter.native + 1
		actor.damageShiftTable = wipeTable(actor.damageShiftTable)
		actor.damageOverTimeShiftTable = wipeTable(actor.damageOverTimeShiftTable)
		for i, source in ipairs(types) do
			local hit, dot = {}, {}
			local h, d = batch.hit[i-1], batch.dot[i-1]
			for j, dest in ipairs(types) do
				if source ~= dest then
					dot[dest], hit[dest] = d[j-1], h[j-1]
				end
			end
			-- Keep the diagonal last to preserve Lua table iteration order.
			dot[source], hit[source] = d[i-1], h[i-1]
			actor.damageOverTimeShiftTable[source] = dot
			actor.damageShiftTable[source] = hit
			output[taken[i]] = batch.taken[i-1]
		end
		output.totalTakenDamage = batch.total
		return true
	end
end

-- Callable, so NativeCalcs can bind it, and its counters stay outside the
-- function table that NativePower installs into calcs.
return setmetatable({ counts = counts }, { __call = function(_, lib)
	local matchAll = KeywordFlag.MatchAll
	local calcs = require("Modules.CalcBase")
	local luaSum, luaReductions = calcs.sumBucket, calcs.damageReductions
	local capacity = 64
	local rows = ffi.new("PobNumericMod[?]", capacity)
	local keys = calcs.damageReductionKeys
	local batch = ffi.new("PobReductions")
	assert(#keys.inputs == 16 and #keys.outputs == 15 and #keys.elemental == 5)
	for i, elemental in ipairs(keys.elemental) do batch.elemental[i-1] = elemental and 1 or 0 end
	local reductions, sums = counts.damageReductions, counts.sumBucket

	local function damageReductions(modDB, output)
		-- Parent subtotals round separately. Tagged queries can inspect output
		-- from earlier damage types. Neither can be flattened into this batch.
		if modDB.parent then
			reductions.parent = reductions.parent + 1
			return luaReductions(modDB, output)
		end
		local count = 0
		for i, name in ipairs(keys.inputs) do
			local mods = modDB.mods[name]
			if mods then
				local kind = i <= 15 and i % 3 == 1 and "MAX" or "BASE"
				for j = 1, #mods do
					local mod = mods[j]
					if getmetatable(mod) ~= nil then
						reductions.tagged = reductions.tagged + 1
						return luaReductions(modDB, output)
					end
					if mod.type == kind then
						if mod[1] or type(mod.value) ~= "number" then
							local reason = mod[1] and "tagged" or "value"
							reductions[reason] = reductions[reason] + 1
							return luaReductions(modDB, output)
						end
						if count == capacity then
							capacity = capacity * 2
							local expanded = ffi.new("PobNumericMod[?]", capacity)
							ffi.copy(expanded, rows, ffi.sizeof(rows))
							rows = expanded
						end
						local row = rows[count]
						row.value, row.flags, row.keywords = mod.value, mod.flags, mod.keywordFlags
						count = count + 1
					end
				end
			end
			batch.ends[i-1] = count
		end
		lib.pob_damage_reductions(rows, batch, matchAll, data.misc.DamageReductionCap, output.DamageReductionMax)
		reductions.native = reductions.native + 1
		for i, name in ipairs(keys.outputs) do output[name] = batch.values[i-1] end
		return true
	end

	local function sumBucket(context, modType, cfg, flags, keywordFlags, source, mods, result, limits)
		-- One buffer per Lua state. Never evaluate tags while packing it, since
		-- EvalMod can issue nested queries and update shared global limits.
		if not source and #mods >= 8 then
			if #mods > capacity then
				capacity = #mods
				rows = ffi.new("PobNumericMod[?]", capacity)
			end
			local count = 0
			for i = 1, #mods do
				local mod = mods[i]
				if mod.type == modType then
					if mod[1] or type(mod.value) ~= "number" then
						local reason = mod[1] and "tagged" or "value"
						sums[reason] = sums[reason] + 1
						return luaSum(context, modType, cfg, flags, keywordFlags, source, mods, result, limits)
					end
					local row = rows[count]
					row.value, row.flags, row.keywords = mod.value, mod.flags, mod.keywordFlags
					count = count + 1
				end
			end
			if count == 0 then
				sums.empty = sums.empty + 1
				return result, limits
			end
			sums.native = sums.native + 1
			return lib.pob_sum_mods(rows, count, flags, keywordFlags, matchAll, result), limits
		end
		sums.small = sums.small + 1
		return luaSum(context, modType, cfg, flags, keywordFlags, source, mods, result, limits)
	end

	local function matchMod(flags, keywordFlags, mod)
		if mod.flags == 0 and mod.keywordFlags == 0 then return true end
		return lib.pob_match_mod(flags, keywordFlags, mod.flags, mod.keywordFlags, matchAll) ~= 0
	end

	local function scaleMod(value, tag, base, factor, limit)
		local multiplier = tag.type == "Multiplier"
		local percent = tag.type == "PercentStat"
		local kind = 0
		if limit then
			kind = tag.limitTotal and 2 or multiplier and tag.limitNegTotal and 3 or 1
		end
		-- Parsed modifiers can hold the divisor or percentage as text. Lua converts it, FFI does not.
		return lib.pob_scale_mod(value, base, factor and factor * 1 or (percent and 100 or 1), (tag.base or 0) * 1, (limit or 0) * 1,
			kind, percent and 1 or 0, tag.floor and 1 or 0, multiplier and tag.invert and 1 or 0)
	end

	local function modThreshold(value, threshold, upper, equals, percent)
		return lib.pob_mod_threshold(value, threshold, upper and 1 or 0, equals and 1 or 0, percent or 100) ~= 0
	end

	local function scaleEffect(value, scale, precision, nearest)
		return lib.pob_scale_effect(value, scale, precision and 10 ^ precision or 0, nearest and 1 or 0)
	end

	return { resistances = bindResistances(lib, calcs), damageShifts = bindDamageShifts(lib, calcs),
		damageReductions = damageReductions, sumBucket = sumBucket, matchMod = matchMod,
		scaleMod = scaleMod, modThreshold = modThreshold, scaleEffect = scaleEffect }
end })
