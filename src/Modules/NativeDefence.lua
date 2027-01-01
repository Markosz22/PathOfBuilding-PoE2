local ffi = require("ffi")
ffi.cdef[[
double pob_hit_chance(double, double, int);
double pob_monster_hit_chance(double, double);
double pob_deflect_chance(double, double, double);
double pob_armour_reduction(double, double, double);
typedef struct {
	double basePerSlot[6], globalBase, totalBase, base;
	double conversion[6], gain[6];
	int defence, overridden;
} PobResource;
void pob_convert_resources(PobResource *);
typedef struct {
	double value;
	int64_t flags, keywords;
	double offset;
	unsigned int kind;
} PobPoolMod;
typedef struct {
	size_t ends[21];
	double low, full, pools[3], finalLife, lowest;
	unsigned char overrides[3], ci;
} PobPoolBatch;
typedef struct {
	size_t ends[15];
	double stats[3], lowest, total, devotion, tribute, bonuses[3];
	unsigned short conditions;
	unsigned char presence;
} PobAttributeBatch;
void pob_actor_attributes(const PobPoolMod *, PobAttributeBatch *, int64_t, double);
void pob_actor_pools(const PobPoolMod *, PobPoolBatch *, int64_t, double, double);
]]

local calcs = require("Modules.CalcBase")
local types, slots = calcs.resourceTypes, calcs.resourceSlots
-- Native calls and Lua fallbacks by reason, read by native/bench.lua and the
-- parity gate. One increment per call. They never change a dispatch decision.
local counts = {
	convertResources = { native = 0, breakdown = 0 },
	nativeActorAttributes = { native = 0, breakdown = 0, parent = 0, data = 0, tagged = 0, value = 0 },
	doActorLifeManaSpirit = { native = 0, breakdown = 0, parent = 0, levelMod = 0, level = 0, tagged = 0, value = 0, tag = 0 },
}
local luaConvert = calcs.convertResources
assert(#types == 6 and #slots == 6, "Resource layout changed")
local queries = {}
for i, source in ipairs(types) do
	local q = { blocked = source.name .. "CannotBeConverted", conversion = {}, gain = {} }
	for j, target in ipairs(types) do
		q.conversion[j] = source.name .. "ConvertTo" .. target.name
		q.gain[j] = source.name .. "GainAs" .. target.name
	end
	queries[i] = q
end

local function convertResources(lib, actor)
	-- The breakdown emits one line per transfer, including intermediate bases.
	local counter = counts.convertResources
	if actor.breakdown then
		counter.breakdown = counter.breakdown + 1
		return luaConvert(actor)
	end
	local db, output = actor.modDB, actor.output
	local rows = ffi.new("PobResource[6]")
	-- A missing local bucket only rules out a query without a parent.
	local direct = not db.parent and db.mods
	for i, source in ipairs(types) do
		local row, q = rows[i - 1], queries[i]
		output[source.name] = output[source.name] or 0
		row.defence = source.defence and 1 or 0
		if not db:Flag(nil, q.blocked) then
			for j, key in ipairs(q.conversion) do
				if not direct or direct[key] then
					row.conversion[j - 1] = db:Sum("BASE", nil, key)
				end
			end
		end
		for j, slot in ipairs(slots) do
			local item = actor.itemList[slot]
			local amount = item and item.armourData and item:GetArmourDataValue(source.name, actor.level) or 0
			if source.name == "Ward" and slot == "Body Armour" and db:Flag(nil, "DoubleBodyArmourDefence") then
				amount = amount * 2
			end
			row.basePerSlot[j - 1] = amount
		end
		row.totalBase = db:Sum("BASE", nil, unpack(source.modsTotal))
	end
	for i, source in ipairs(types) do
		local row = rows[i - 1]
		local base = db:Sum("BASE", nil, unpack(source.mods))
		local override = db:Override(nil, unpack(source.mods))
		row.base, row.overridden = override or base, override and 1 or 0
		for j, key in ipairs(queries[i].gain) do
			if i ~= j and (not direct or direct[key]) then
				row.gain[j - 1] = db:Sum("BASE", nil, key)
			end
		end
	end
	lib.pob_convert_resources(rows)
	counter.native = counter.native + 1
	return rows
end

local function bindActorAttributes(lib)
	local names = {
		"Str", "Dex", "Int", "NoAttributeBonuses", "DoubledInherentAttributeBonuses",
		"NoStrengthAttributeBonuses", "NoStrBonusToLife", "HalvesLifeFromStrength",
		"NoDexterityAttributeBonuses", "NoDexBonusToAccuracy", "DexAccBonusOverride",
		"NoIntelligenceAttributeBonuses", "NoIntBonusToMana", "Tribute", "Devotion",
	}
	local conditions = {
		"TwoHighestAttributesEqual", "DexHigherThanInt", "StrHigherThanInt", "IntHigherThanDex",
		"StrHigherThanDex", "IntHigherThanStr", "DexHigherThanStr", "StrHighestAttribute",
		"IntHighestAttribute", "DexHighestAttribute", "IntSingleHighestAttribute", "DexSingleHighestAttribute",
	}
	local kinds = { BASE = 0, INC = 1, MORE = 2, OVERRIDE = 3, FLAG = 4 }
	assert(#names == 15 and #conditions == 12 and lib.pob_actor_attributes)
	local capacity = 64
	local rows = ffi.new("PobPoolMod[?]", capacity)
	local batch = ffi.new("PobAttributeBatch")
	local counter = counts.nativeActorAttributes
	local function decline(reason)
		counter[reason] = counter[reason] + 1
		return false
	end
	return function(db, output, breakdown, condList)
		if breakdown or db.parent or type(data.misc.AccuracyPerDexBase) ~= "number" then
			return decline(breakdown and "breakdown" or db.parent and "parent" or "data")
		end
		local count = 0
		for i, name in ipairs(names) do
			local mods = db.mods[name]
			if mods then
				for j = 1, #mods do
					local mod = mods[j]
					-- Tags can read conditions from the previous attribute pass.
					if getmetatable(mod) ~= nil or mod[1] then return decline("tagged") end
					local kind, value = kinds[mod.type], mod.value
					if kind == 4 then value = value and 1 or 0 end
					if not kind or type(value) ~= "number" or type(mod.flags) ~= "number" or type(mod.keywordFlags) ~= "number"
						-- FFI truncates fractional masks, but AND64 never matches them.
						or mod.flags % 1 ~= 0 or mod.keywordFlags % 1 ~= 0
						or (kind == 2 and data.highPrecisionMods[mod.name] and data.highPrecisionMods[mod.name].MORE) then
						return decline("value")
					end
					if count == capacity then
						capacity = capacity * 2
						local expanded = ffi.new("PobPoolMod[?]", capacity)
						ffi.copy(expanded, rows, ffi.sizeof(rows))
						rows = expanded
					end
					local row = rows[count]
					row.value, row.flags, row.keywords = value, mod.flags, mod.keywordFlags
					row.kind, row.offset = kind, 0
					count = count + 1
				end
			end
			batch.ends[i-1] = count
		end
		lib.pob_actor_attributes(rows, batch, KeywordFlag.MatchAll, data.misc.AccuracyPerDexBase)
		counter.native = counter.native + 1
		-- Read all shared scratch before publishing to a possibly reentrant setter.
		local str, dex, int = batch.stats[0], batch.stats[1], batch.stats[2]
		local lowest, total, devotion, tribute = batch.lowest, batch.total, batch.devotion, batch.tribute
		local life, accuracy, mana = batch.bonuses[0], batch.bonuses[1], batch.bonuses[2]
		local mask, presence = batch.conditions, batch.presence
		for _ = 1, 2 do
			output.Str = str
			output.Dex = dex
			output.Int = int
			output.LowestAttribute = lowest
			for i, name in ipairs(conditions) do
				condList[name] = bit.band(mask, bit.lshift(1, i-1)) ~= 0
			end
		end
		output.TotalAttr = total
		output.Devotion = devotion
		output.Tribute = tribute
		if bit.band(presence, 1) ~= 0 then db:NewMod("Life", "BASE", life, "Strength") end
		if bit.band(presence, 2) ~= 0 then db:NewMod("Accuracy", "BASE", accuracy, "Dexterity") end
		if bit.band(presence, 4) ~= 0 then db:NewMod("Mana", "BASE", mana, "Intelligence") end
		return true
	end
end

local function bindActorPools(lib)
	local luaPools = calcs.doActorLifeManaSpirit
	local names = { "LowLifePercentage", "FullLifePercentage", "ChaosInoculation" }
	local resources = { "Life", "Mana", "Spirit" }
	local kinds = { BASE = 0, INC = 1, MORE = 2, OVERRIDE = 3, FLAG = 4 }
	for _, name in ipairs(resources) do
		for _, key in ipairs({ name, "Extra"..name, name.."Total", name.."ConvertToEnergyShield", name.."ConvertToArmour", name.."ConvertToEvasion" }) do
			names[#names+1] = key
		end
	end
	assert(#names == 21 and lib.pob_actor_pools)
	local capacity = 64
	local rows = ffi.new("PobPoolMod[?]", capacity)
	local batch = ffi.new("PobPoolBatch")
	local counter = counts.doActorLifeManaSpirit
	local function fallback(reason, actor, skipBreakdown)
		counter[reason] = counter[reason] + 1
		return luaPools(actor, skipBreakdown)
	end
	return function(actor, skipBreakdown)
		local db = actor.modDB
		if (not skipBreakdown and actor.breakdown) or db.parent or db.mods["Multiplier:Level"] then
			return fallback((not skipBreakdown and actor.breakdown) and "breakdown" or db.parent and "parent" or "levelMod", actor, skipBreakdown)
		end
		local level = db.multipliers.Level or 0
		if type(level) ~= "number" then return fallback("level", actor, skipBreakdown) end
		local count = 0
		for i, name in ipairs(names) do
			local mods = db.mods[name]
			if mods then
				for j = 1, #mods do
					local mod = mods[j]
					if getmetatable(mod) ~= nil then return fallback("tagged", actor, skipBreakdown) end
					local kind = kinds[mod.type]
					if kind then
						local value, offset = mod.value, 0
						if kind == 4 then value = value and 1 or 0 end
						if type(value) ~= "number" or type(mod.flags) ~= "number" or type(mod.keywordFlags) ~= "number"
							or mod.flags % 1 ~= 0 or mod.keywordFlags % 1 ~= 0
							or (kind == 2 and data.highPrecisionMods[mod.name] and data.highPrecisionMods[mod.name].MORE) then
							return fallback("value", actor, skipBreakdown)
						end
						-- Only the simple Level multiplier is independent of every
						-- field this pass publishes. Preserve all other tag ordering.
						local tag = mod[1]
						if tag then
							if kind == 4 or mod[2] or getmetatable(tag) ~= nil or tag.type ~= "Multiplier" or tag.var ~= "Level" then
								return fallback("tag", actor, skipBreakdown)
							end
							for key in pairs(tag) do
								if key ~= "type" and key ~= "var" and key ~= "base" then return fallback("tag", actor, skipBreakdown) end
							end
							offset = tag.base or 0
							if type(offset) ~= "number" then return fallback("tag", actor, skipBreakdown) end
							kind = kind + 8
						end
						if count == capacity then
							capacity = capacity * 2
							local expanded = ffi.new("PobPoolMod[?]", capacity)
							ffi.copy(expanded, rows, ffi.sizeof(rows))
							rows = expanded
						end
						local row = rows[count]
						row.value, row.flags, row.keywords = value, mod.flags, mod.keywordFlags
						row.kind, row.offset = kind, offset
						count = count + 1
					end
				end
			end
			batch.ends[i-1] = count
		end
		lib.pob_actor_pools(rows, batch, KeywordFlag.MatchAll, level, data.misc.LowPoolThreshold)
		counter.native = counter.native + 1
		-- Read all shared scratch before an output setter can re-enter this binding.
		local low, full, ci = batch.low, batch.full, batch.ci ~= 0
		local life, mana, spirit = batch.pools[0], batch.pools[1], batch.pools[2]
		local lifeOverride, manaOverride, spiritOverride = batch.overrides[0], batch.overrides[1], batch.overrides[2]
		local finalLife, lowest = batch.finalLife, batch.lowest
		local output = actor.output
		output.LowLifePercentage = low
		output.FullLifePercentage = full
		output.ChaosInoculation = ci or nil
		output.LifeHasOverride = lifeOverride ~= 0
		output.Life = life
		output.ManaHasOverride = manaOverride ~= 0
		output.Mana = mana
		output.SpiritHasOverride = spiritOverride ~= 0
		output.Spirit = spirit
		output.LifeBeforeChaosInoculation = life
		if ci then
			output.Life = finalLife
			db.conditions.FullLife = true
		end
		output.LowestOfMaximumLifeAndMaximumMana = lowest
		-- Native dispatch marker for the differential harness. Callers use actor.output.
		return true
	end
end

-- Callable, so NativeCalcs can bind it, and its counters stay outside the
-- function table that NativePower installs into calcs.
return setmetatable({ counts = counts }, { __call = function(_, lib)
	return {
		nativeActorAttributes = bindActorAttributes(lib),
		doActorLifeManaSpirit = bindActorPools(lib),
		convertResources = function(actor)
			return convertResources(lib, actor)
		end,
		simulateHits = require("Modules.NativeEhp").bind(lib),
		hitChance = function(evasion, accuracy, uncapped)
			return lib.pob_hit_chance(evasion, accuracy, uncapped and 1 or 0)
		end,
		monsterHitChance = function(evasion, accuracy)
			return lib.pob_monster_hit_chance(evasion, accuracy)
		end,
		deflectChance = function(deflection, accuracy)
			return lib.pob_deflect_chance(deflection, accuracy, data.misc.DeflectionChanceCap)
		end,
		armourReductionF = function(armour, raw)
			return lib.pob_armour_reduction(armour, raw, data.misc.ArmourRatio)
		end,
	}
end })
