-- Path of Building
--
-- Module: Native Boundary
-- Packs the state at calcs.defence entry for native/src/boundary.rs. The rankings
-- use it (NativeRanking.lua), and with POB_BOUNDARY_SHADOW=1 a worker checks it.
--
-- Two base passes per snapshot log every modifier name that calcs.initEnv and
-- calcs.perform read before calcs.defence, with the step that read it, and
-- capture the state at calcs.defence entry. Rust then serves a candidate only
-- if no name it changes is read before the boundary. In the check, for every
-- served candidate, the worker's own environment at calcs.defence entry is compared
-- with the base boundary plus the spliced buckets that Rust returned, and its
-- read sequence with the base pass's. Results stay Lua.
--
local ffi = require("ffi")
local calcs = require("Modules.CalcBase")
local pairs, ipairs, type, rawequal, tostring, select = pairs, ipairs, type, rawequal, tostring, select
local getinfo = debug.getinfo

ffi.cdef[[
typedef struct { uint32_t key, kind; double value; } PobBoundaryValue;
typedef struct {
	uint32_t reason, step, name, branched;
	const uint32_t *buckets; size_t bucketsLen;
	const uint32_t *rows; size_t rowsLen;
	const PobSnapCounter *counters; size_t countersLen;
	uint64_t unchanged;
	const char *message; size_t messageLen;
	const PobBoundaryValue *values; size_t valuesLen;
	const uint32_t *enemyBuckets; size_t enemyBucketsLen;
	const uint32_t *enemyRows; size_t enemyRowsLen;
} PobBoundaryResult;
typedef struct { uint32_t reason, step, name, sub; uint64_t count; } PobBoundaryRefusal;
int pob_snapshot_attach_boundary(PobSnapshot *, const uint8_t *, size_t, const char **, size_t *);
int pob_snapshot_boundary(PobSnapshot *, const int32_t *, size_t, PobBoundaryResult *);
size_t pob_boundary_histogram(const PobSnapshot *, PobBoundaryRefusal *, size_t);
int pob_boundary_cross_check(PobSnapshot *, int);
size_t pob_boundary_blockers(const PobSnapshot *, uint32_t *, size_t);
size_t pob_boundary_recompute(const PobSnapshot *, uint32_t *, uint8_t *, size_t);
uint32_t pob_boundary_final(PobSnapshot *, double *, uint32_t *);
size_t pob_boundary_final_off(const PobSnapshot *, uint8_t *, size_t);
typedef union { double number; uint32_t words[2]; } PobBoundNumber;
]]
-- PobPoolMod and PobAttributeBatch for the round self-test (cdefs only)
require("Modules.NativeDefence")

local VERSION = 8
local NONE = 0xFFFFFFFF
local NESTED, MINION, UNSTABLE, STORE_UNSUPPORTED, UNHOOKED = 1, 2, 4, 8, 16
local SUBS = { [1] = "reorder", [2] = "order", [3] = "step_off", [4] = "row", [5] = "reader", [6] = "presence", [7] = "ci",
	[8] = "enemy_row", [9] = "enemy_reader", [10] = "enemy_order", [11] = "branch" }
local COUNTERS = { [0] = "Multiplier:AllocatedNotable", "Multiplier:AllocatedConnectedNotable",
	"Multiplier:AllocatedMastery", "Multiplier:AllocatedMasteryType", "Multiplier:AllocatedLifeMastery" }
-- Special raw-read nodes (CalcSetup.lua 1699)
local SPECIAL = { 39935 }

-- Recomputed steps. Rust recomputes the attribute step (CP 696-730 with
-- calculateAttributes, or the native adapter) and the pool step (CP 3618,
-- doActorLifeManaSpirit) from the candidate's buckets. Their bucket inputs are
-- in the order of the buckets in resources.rs: the 21 pool names, then the 15
-- attribute names.
local POOL_NAMES = { "LowLifePercentage", "FullLifePercentage", "ChaosInoculation" }
for _, name in ipairs({ "Life", "Mana", "Spirit" }) do
	for _, key in ipairs({ name, "Extra"..name, name.."Total", name.."ConvertToEnergyShield", name.."ConvertToArmour", name.."ConvertToEvasion" }) do
		POOL_NAMES[#POOL_NAMES + 1] = key
	end
end
local ATTRIBUTE_NAMES = { "Str", "Dex", "Int", "NoAttributeBonuses", "DoubledInherentAttributeBonuses",
	"NoStrengthAttributeBonuses", "NoStrBonusToLife", "HalvesLifeFromStrength", "NoDexterityAttributeBonuses",
	"NoDexBonusToAccuracy", "DexAccBonusOverride", "NoIntelligenceAttributeBonuses", "NoIntBonusToMana", "Tribute", "Devotion" }
-- Values the two steps write, numbered as in boundary.rs KEYS: outputs, then
-- conditions. ChaosInoculation and FullLife change only with Chaos
-- Inoculation, which Rust refuses.
local ATTRIBUTE_OUTPUTS = { "Str", "Dex", "Int", "LowestAttribute", "TotalAttr", "Devotion", "Tribute" }
local ATTRIBUTE_CONDITIONS = { "TwoHighestAttributesEqual", "DexHigherThanInt", "StrHigherThanInt", "IntHigherThanDex",
	"StrHigherThanDex", "IntHigherThanStr", "DexHigherThanStr", "StrHighestAttribute", "IntHighestAttribute",
	"DexHighestAttribute", "IntSingleHighestAttribute", "DexSingleHighestAttribute" }
local POOL_OUTPUTS = { "LowLifePercentage", "FullLifePercentage", "LifeHasOverride", "Life", "ManaHasOverride", "Mana",
	"SpiritHasOverride", "Spirit", "LowestOfMaximumLifeAndMaximumMana", "ChaosInoculation", "LifeBeforeChaosInoculation" }
local POOL_CONDITIONS = { "FullLife" }
-- Final values (boundary.rs final_values): the names calcs.convertResources
-- reads at CD 1533, in boundary.rs FINAL_NAMES order, and the six outputs.
local FINAL_NAMES = { }
for _, source in ipairs(calcs.resourceTypes) do
	FINAL_NAMES[#FINAL_NAMES + 1] = source.name .. "CannotBeConverted"
	for _, target in ipairs(calcs.resourceTypes) do FINAL_NAMES[#FINAL_NAMES + 1] = source.name .. "ConvertTo" .. target.name end
	for _, target in ipairs(calcs.resourceTypes) do FINAL_NAMES[#FINAL_NAMES + 1] = source.name .. "GainAs" .. target.name end
end
for _, name in ipairs({ "Armour", "ArmourAndEvasion", "Defences", "Evasion", "EnergyShield", "Life", "Mana", "Ward",
	"ArmourTotal", "EvasionTotal", "EnergyShieldTotal", "LifeTotal", "ManaTotal", "WardTotal", "DoubleBodyArmourDefence" }) do
	FINAL_NAMES[#FINAL_NAMES + 1] = name
end
assert(#FINAL_NAMES == 93, "NativeBoundary: final names")
local FINAL_OUTPUTS = { "Life", "Mana", "Str", "Dex", "Int", "TotalAttr" }
-- Armour, Evasion, EnergyShield, Life, Mana and Ward as boundary.rs RESOURCE_MODS,
-- checked against CalcDefence resourceTypes
do
	local expected = { { "Armour", "ArmourAndEvasion", "Defences" }, { "Evasion", "ArmourAndEvasion", "Defences" },
		{ "EnergyShield", "Defences" }, { "Life" }, { "Mana" }, { "Ward", "Defences" } }
	for i, source in ipairs(calcs.resourceTypes) do
		assert(table.concat(source.mods, ",") == table.concat(expected[i], ",") and #source.modsTotal == 1
			and source.modsTotal[1] == source.name .. "Total" and (not source.defence) == (i == 4 or i == 5),
			"NativeBoundary: CalcDefence resourceTypes changed")
	end
	assert(#calcs.resourceTypes == 6 and #calcs.resourceSlots == 6, "NativeBoundary: CalcDefence resources changed")
end
-- P-a: doActorCharges (calc/perform/charges.rs): the names it queries, then the
-- outputs and multipliers it writes, in the order of charges.rs
local CHARGE = { }
CHARGE.names = { "PowerChargesMin", "PowerChargesMax", "ChargeDuration", "PowerChargesDuration", "MaximumFrenzyChargesIsMaximumPowerCharges",
	"FrenzyChargesMin", "FrenzyChargesMax", "FrenzyChargesDuration", "MaximumEnduranceChargesIsMaximumFrenzyCharges", "EnduranceChargesMin",
	"EnduranceChargesMax", "EnduranceChargesDuration", "SiphoningChargesMax", "ChallengerChargesMax", "BlitzChargesMax", "InspirationChargesMax",
	"CrabBarriersMax", "MinimumEnduranceChargesEqualsMinimumBrutalCharges", "MinimumEnduranceChargesIsMaximumEnduranceCharges",
	"MaximumEnduranceChargesEqualsMaximumBrutalCharges", "MinimumPowerChargesEqualsMinimumAbsorptionCharges", "MinimumPowerChargesIsMaximumPowerCharges",
	"MaximumPowerChargesEqualsMaximumAbsorptionCharges", "MinimumFrenzyChargesEqualsMinimumAfflictionCharges",
	"MinimumFrenzyChargesIsMaximumFrenzyCharges", "MaximumFrenzyChargesEqualsMaximumAfflictionCharges", "BloodChargesMax", "SpiritChargesMax",
	"Condition:UsePowerCharges", "PowerCharges", "PowerChargesConvertToAbsorptionCharges", "Multiplier:ExtraConsumablePowerCharges",
	"Condition:UseFrenzyCharges", "FrenzyCharges", "FrenzyChargesConvertToAfflictionCharges", "Condition:UseEnduranceCharges", "EnduranceCharges",
	"EnduranceChargesConvertToBrutalCharges", "UseSiphoningCharges", "SiphoningCharges", "UseChallengerCharges", "ChallengerCharges", "UseBlitzCharges",
	"BlitzCharges", "InspirationCharges", "UseGhostShrouds", "GhostShrouds", "BloodCharges", "SpiritCharges", "CrabBarriers", "HaveMaximumPowerCharges",
	"HaveMaximumFrenzyCharges", "HaveMaximumEnduranceCharges" }
CHARGE.outputs = { "PowerChargesMin", "PowerChargesMax", "PowerChargesDuration", "FrenzyChargesMin", "FrenzyChargesMax",
	"FrenzyChargesDuration", "EnduranceChargesMin", "EnduranceChargesMax", "EnduranceChargesDuration", "SiphoningChargesMax", "ChallengerChargesMax",
	"BlitzChargesMax", "InspirationChargesMax", "CrabBarriersMax", "BrutalChargesMin", "BrutalChargesMax", "AbsorptionChargesMin",
	"AbsorptionChargesMax", "AfflictionChargesMin", "AfflictionChargesMax", "BloodChargesMax", "SpiritChargesMax", "PowerCharges", "FrenzyCharges",
	"EnduranceCharges", "SiphoningCharges", "ChallengerCharges", "BlitzCharges", "InspirationCharges", "GhostShrouds", "BrutalCharges",
	"AbsorptionCharges", "AfflictionCharges", "BloodCharges", "SpiritCharges", "RemovablePowerCharges", "RemovableFrenzyCharges",
	"RemovableEnduranceCharges", "CrabBarriers", "TotalCharges", "RemovableTotalCharges" }
CHARGE.multipliers = { "PowerCharge", "PowerChargeMax", "RemovablePowerCharge", "FrenzyCharge", "RemovableFrenzyCharge", "EnduranceCharge",
	"RemovableEnduranceCharge", "TotalCharges", "RemovableTotalCharges", "SiphoningCharge", "ChallengerCharge", "BlitzCharge", "InspirationCharge",
	"GhostShroud", "CrabBarrier", "BrutalCharge", "AbsorptionCharge", "AfflictionCharge", "BloodCharge", "SpiritCharge" }
-- The Chill, Freeze and Rage blocks of doActorMisc (calc/perform/misc.rs): the
-- names they query, the outputs they write, and the rows they append with
-- the lines of the NewMod calls, in the order of misc.rs
local MISC = { }
MISC.names = { "Chill", "Condition:Chilled", "ChillVal", "Condition:ChilledSelf", "EnemyChillMagnitude", "SelfChillEffect", "ChillMax",
	"SelfChillEffectIsReversed", "SlowEffectOnSelf", "Freeze", "Condition:Frozen", "Condition:CanGainRage", "RageRegen", "MaximumRage", "MinimumRage",
	"Multiplier:RageStack", "RageEffect", "Condition:RageSpellDamage", "InherentRageLossDelay", "InherentRageLossIsPrevented", "InherentRageLoss" }
MISC.outputs = { "RageEffect", "Rage", "MaximumRage", "InherentRageLossDelay", "InherentRageLoss" }
MISC.rows = {
	{ name = "ActionSpeed", type = "INC", source = "Chill", flags = 0, lines = { [1009] = true, [1011] = true } },
	{ name = "ActionSpeed", type = "INC", source = "Freeze", flags = 0, lines = { [1016] = true } },
	{ name = "Multiplier:RageEffect", type = "BASE", source = "Base", flags = 0, lines = { [1037] = true } },
	{ name = "Multiplier:Rage", type = "BASE", source = "Base", flags = 0, lines = { [1040] = true } },
	{ name = "Damage", type = "MORE", source = "Rage", flags = ModFlag.Spell, lines = { [1042] = true } },
	{ name = "Damage", type = "MORE", source = "Rage", flags = ModFlag.Attack, lines = { [1044] = true } },
	{ name = "Condition:HaveMaximumRage", type = "FLAG", source = "", flags = 0, lines = { [1047] = true } },
}
function MISC.create(k, value)
	local row = MISC.rows[k]
	return modLib.createMod(row.name, row.type, value, row.source, row.flags)
end
for _, step in ipairs({ CHARGE, MISC }) do
	step.set = { }
	for i, name in ipairs(step.names) do step.set[name] = i end
end
local KEYS = { }
for _, list in ipairs({ { ATTRIBUTE_OUTPUTS, "output", "A" }, { ATTRIBUTE_CONDITIONS, "condition", "A" },
	{ POOL_OUTPUTS, "output", "P" }, { POOL_CONDITIONS, "condition", "P" },
	{ CHARGE.outputs, "output", "C" }, { CHARGE.multipliers, "multiplier", "C" },
	{ MISC.outputs, "output", "M" } }) do
	for _, name in ipairs(list[1]) do KEYS[#KEYS + 1] = { name = name, map = list[2], step = list[3] } end
end
CHARGE.keys = { }
for _, k in ipairs(KEYS) do
	if k.step == "C" then CHARGE.keys[#CHARGE.keys + 1] = k end
end
-- Read sites of the attribute step: the native adapter, calculateAttributes
-- and the attribute block of doActorAttribsConditions. shadow_boundary.py pins
-- the lines that bound these ranges.
local function attributeSite(step)
	local phase, file, line = step:match("^([^@]+)@(%a+)(%d+)$")
	line = tonumber(line)
	if phase ~= "P5" or not line then return false end
	return file == "ND" and line >= 103 and line <= 183
		or file == "CP" and (line >= 438 and line <= 465 or line >= 696 and line <= 730)
end
local function poolSite(step)
	return step:match("^P12@") ~= nil
end
-- P-a: the calls applyEnemyModifiers(env.player, ...) before calcs.defence, by
-- their Tabulate read of EnemyModifier (CP 781): CP 1501 clears the cache,
-- CP 1088 in doActorMisc (CP 3560) keeps it. The appends are at CP 785.
-- calc/perform/enemy.rs recomputes both.
local ENEMY_CALLS = { { read = "P2@CP781", append = "P2@CP785", clear = 1 }, { read = "P8@CP781", append = "P8@CP785", clear = 0 } }
local function enemySite(name, step)
	return name == "EnemyModifier" and (step == ENEMY_CALLS[1].read or step == ENEMY_CALLS[2].read)
end
-- P-a: the calls doActorCharges(env, env.player) at CP 3242 and CP 3559. Each
-- starts with the query of PowerChargesMin at CP 1111.
function CHARGE.site(step)
	local line = tonumber(step:match("^P8@CP(%d+)$"))
	return line ~= nil and line >= 1105 and line <= 1259
end
-- P-a: the blocks of doActorMisc(env, env.player) at CP 3560, which start with
-- the queries of Chill (CP 999), Freeze (CP 1014) and Condition:CanGainRage
-- (CP 1031)
function MISC.site(step)
	local line = tonumber(step:match("^P8@CP(%d+)$"))
	return line ~= nil and (line >= 999 and line <= 1017 or line >= 1031 and line <= 1051)
end
-- Reads of a written value outside its step that cannot change the result,
-- each with the condition it needs. CP 2247 reads the attribute only for the
-- requirement breakdown, which is nil in CALCULATOR mode.
local ALLOWED_READERS = { ["P6@CP2247"] = { keys = { Str = true, Dex = true, Int = true }, nilLocal = "breakdown" } }
-- Spec step IDs by line of the calcs.initEnv or calcs.perform frame
local STEPS = {
	CS = { { 1232, 1250, "S0" }, { 1252, 1272, "S1" }, { 1274, 1918, "S2" }, { 1920, 1950, "S3" }, { 1952, 1966, "S4" },
		{ 1968, 1986, "S5" }, { 1988, 2002, "S6" }, { 2004, 2817, "S7" }, { 2818, 2878, "S8" } },
	CP = { { 1442, 1496, "P1" }, { 1498, 1518, "P2" }, { 1520, 1837, "P3" }, { 1838, 2128, "P4" }, { 2130, 2150, "P5" },
		{ 2152, 2258, "P6" }, { 2259, 3234, "P7" }, { 3235, 3565, "P8" }, { 3566, 3617, "P11" }, { 3618, 3618, "P12" },
		{ 3619, 3763, "P13" } },
}

local number = ffi.new("PobBoundNumber")
local function bits(value)
	number.number = value
	return bit.tohex(number.words[1]) .. bit.tohex(number.words[0])
end
local function shallowCopy(t)
	local out = { }
	for k, v in pairs(t) do out[k] = v end
	return out
end

---------------------------------------------------------------------------
-- Deep fingerprints

local function sortedKeys(t)
	local keys = { }
	for k in pairs(t) do keys[#keys + 1] = k end
	table.sort(keys, function(a, b)
		local ta, tb = type(a), type(b)
		if ta ~= tb then return ta < tb end
		if ta == "number" or ta == "string" then return a < b end
		return tostring(a) < tostring(b)
	end)
	return keys
end
-- Structural text of a value. Class instances, functions and depth limits
-- print as markers, never as addresses.
local function deep(v, depth, seen)
	local t = type(v)
	if t == "number" then return "n" .. bits(v)
	elseif t == "string" then return "s" .. #v .. ":" .. v
	elseif t == "boolean" then return v and "T" or "F"
	elseif t == "nil" then return "-"
	elseif t ~= "table" then return t:sub(1, 1) end
	local class = getmetatable(v)
	if class and rawget(class, "_className") then return "<" .. class._className .. ">" end
	if depth <= 0 then return "{...}" end
	seen = seen or { }
	if seen[v] then return "{cycle}" end
	seen[v] = true
	local parts = { }
	for _, k in ipairs(sortedKeys(v)) do
		parts[#parts + 1] = deep(k, 1, seen) .. "=" .. deep(v[k], depth - 1, seen)
	end
	seen[v] = nil
	return "{" .. table.concat(parts, ",") .. "}"
end
local function deepRow(mod)
	return deep(mod, 5)
end
local function sameValue(a, b)
	if type(a) == "number" and type(b) == "number" then return bits(a) == bits(b) end
	if type(a) == "table" and type(b) == "table" and not rawequal(a, b) then return deep(a, 4) == deep(b, 4) end
	return rawequal(a, b)
end
-- Key sets with nil and false distinct, values bitwise
local function mapDiff(a, b, what)
	for k, v in pairs(a) do
		if not sameValue(v, b[k]) then return what .. " " .. tostring(k) .. " differs" end
	end
	for k in pairs(b) do
		if a[k] == nil then return what .. " " .. tostring(k) .. " appeared" end
	end
end

---------------------------------------------------------------------------
-- Session state of the running calculation

local session
local origInit, origPerform, origDefence = calcs.initEnv, calcs.perform, calcs.defence
local abbreviations = { ["CalcSetup.lua"] = "CS", ["CalcPerform.lua"] = "CP", ["CalcActiveSkill.lua"] = "CA",
	["CalcDefence.lua"] = "CD", ["PassiveSpec.lua"] = "PS", ["ItemsTab.lua"] = "IT", ["Calcs.lua"] = "CC",
	["NativeDefence.lua"] = "ND", ["NativeModifiers.lua"] = "NM", ["NativeOffence.lua"] = "NO" }
local skipped = { ["ModDB.lua"] = true, ["ModList.lua"] = true, ["ModStore.lua"] = true, ["CalcTools.lua"] = true,
	["NativeBoundary.lua"] = true }

local function specStep(abbr, line)
	for _, range in ipairs(STEPS[abbr] or { }) do
		if line >= range[1] and line <= range[2] then return range[3] end
	end
	return abbr .. "?"
end
-- The spec step of the calcs.initEnv or calcs.perform frame, and the
-- innermost frame outside the modifier classes.
local fileOf = setmetatable({ }, { __mode = "k" })
local function stepOf()
	local inner
	for level = 3, 60 do
		local info = getinfo(level, "f")
		if not info then break end
		local func = info.func
		if not inner then
			local file = fileOf[func]
			if not file then
				local source = getinfo(level, "S").short_src
				file = source:match("([^/\\]+)$") or source
				fileOf[func] = file
			end
			if not skipped[file] then
				inner = (abbreviations[file] or file) .. getinfo(level, "l").currentline
			end
		end
		if func == origInit then return specStep("CS", getinfo(level, "l").currentline) .. "@" .. (inner or "?") end
		if func == origPerform then return specStep("CP", getinfo(level, "l").currentline) .. "@" .. (inner or "?") end
	end
	return "?@" .. (inner or "?")
end

local function logging(s)
	return s and s.log and s.open and s.paused == 0
end
-- Stores whose reads leave the player read set, with the session's fields for
-- them.
-- enemy: the enemy DB of the environment. Node rows go to the player DB only,
-- and player rows reach the enemy DB only through code that reads the player
-- DB, which stays logged.
-- item: the baseModList of an equipped item, which addWeaponBaseStats
-- (CP 377) reads. The item's text makes it. Rust refuses every node that can
-- change which items are equipped, and stateDiff compares its rows.
local OTHER = {
	enemy = { reads = "enemyReads", first = "enemyFirst", looked = "enemyLooked", sensitive = "enemySensitive", what = "enemy " },
	item = { reads = "itemReads", first = "itemFirst", looked = "itemLooked", sensitive = "itemSensitive", what = "item " },
}
-- The entry of store, by identity. Any other store counts as the player's.
local function otherStore(s, store)
	if s.enemyDB ~= nil and rawequal(store, s.enemyDB) then return OTHER.enemy end
	for _, item in pairs(s.env and s.env.player.itemList or { }) do
		if rawequal(store, item.baseModList) then return OTHER.item end
	end
end
-- Capture: the query of the player DB that starts each step or block, by
-- name: its step and what to note there. Filled below trapKeys.
local STARTS = { }
local function record(s, method, name, other, store)
	-- Only the captures of the late boundary need the step.
	local step = s.atPerform and "initEnv" or stepOf()
	if other then
		local reads, first = s[other.reads], s[other.first]
		reads[#reads + 1] = method .. "|" .. tostring(name) .. "|" .. step
		if s.capture and name ~= nil and not first[name] then first[name] = step end
		return
	end
	local reads = s.reads
	reads[#reads + 1] = method .. "|" .. tostring(name) .. "|" .. step
	if name == "Keystone" then s.keystones = (s.keystones or 0) + 1 end
	local start = s.capture and STARTS[name]
	if start and step == start.step and rawequal(store, s.env.modDB) then start.note(s, name) end
	if s.capture and name ~= nil and not s.first[name] then
		s.first[name] = step
		s.nameOrder[#s.nameOrder + 1] = name
	end
end

---------------------------------------------------------------------------
-- Read log and append log

---------------------------------------------------------------------------
-- Reader kinds. A name whose second-pass rows only change order is served if
-- every read of it in both base passes gives the same result and the same
-- reads in any row order:
-- * Sum, when every row of every name it sums (parents included) is untagged
--   with an integer value and the absolute values add up to less than 2^53.
--   Every partial sum is then an exact integer, so the sum is the same in any
--   order. The accumulator starts at +0, so it never becomes -0.
-- * Flag, when every row of the name is untagged: the result is whether a
--   matching FLAG row has a true value.
-- * HasMod, when every row of the name is untagged: whether a matching row
--   exists.
-- * More, when every row of the name is untagged and it has at most one MORE
--   row, parents included. Only MORE rows pass the type test, which comes
--   first, so the product has at most one factor from this name. The
--   precision is a max, so it does not depend on the order.
-- * Override, when every row of the name is untagged and it has at most one
--   OVERRIDE row, parents included. Only OVERRIDE rows pass the type test,
--   which comes first, so at most one row of this name can return.
-- No kind is order-free over a tagged row: a tagged row's reorder is
-- refused wherever its name is read before the boundary.
-- * The native attribute adapter (NativeDefence.lua 131), when every row is
--   untagged, BASE, INC or FLAG, with integer values below 2^53 in sum. It adds
--   BASE and INC from zero and tests FLAG presence (resources.rs components).
-- Every other read (More, List, Tabulate, Replace, Convert, the pool
-- adapter, any other raw read) depends on the order.
-- Under a source filter a matching row without a source raises in
-- mod.source:match, and whether the query reaches that row before it returns
-- depends on the order, so such a read is order-sensitive whatever its kind.

local EXACT = 2 ^ 53
-- Calls fn(mod) for every row called name that a query on store reads.
local function eachRow(store, name, fn)
	while store do
		if store.mods then
			for _, mod in ipairs(store.mods[name] or { }) do
				if fn(mod) == false then return false end
			end
		else
			for i = 1, #store do
				if store[i].name == name and fn(store[i]) == false then return false end
			end
		end
		store = store.parent
	end
	return true
end
local function integer(value)
	return type(value) == "number" and value == value and value % 1 == 0 and math.abs(value) < EXACT
end
local function untagged(mod)
	return mod[1] == nil and getmetatable(mod) == nil
end
local KINDS = { }
-- Sum over names: true if the result is exact in any order.
function KINDS.sum(store, names)
	local total = 0
	for _, name in ipairs(names) do
		local ok = eachRow(store, name, function(mod)
			if not untagged(mod) or not integer(mod.value) then return false end
			total = total + math.abs(mod.value)
		end)
		if not ok or total >= EXACT then return false end
	end
	return true
end
function KINDS.flag(store, names, name)
	return eachRow(store, name, untagged)
end
function KINDS.has(store, names, name)
	return eachRow(store, name, untagged)
end
-- Untagged rows, at most one of them of this type
local function atMostOne(modType)
	return function(store, names, name)
		local count = 0
		local ok = eachRow(store, name, function(mod)
			if not untagged(mod) then return false end
			if mod.type == modType then count = count + 1 end
		end)
		return ok and count <= 1
	end
end
KINDS.more = atMostOne("MORE")
KINDS.override = atMostOne("OVERRIDE")
local ATTRIBUTE_TYPES = { BASE = true, INC = true, FLAG = true }
local function attributeRows(bucket)
	local total = 0
	for _, mod in ipairs(bucket or { }) do
		if not untagged(mod) or not ATTRIBUTE_TYPES[mod.type] then return false end
		if mod.type ~= "FLAG" then
			if not integer(mod.value) then return false end
			total = total + math.abs(mod.value)
		end
	end
	return total < EXACT
end
-- Whether a query with this source filter reaches only rows with a source
local function sourced(store, names, source)
	if source == nil then return true end
	for _, name in ipairs(names) do
		if not eachRow(store, name, function(mod) return mod.source ~= nil end) then return false end
	end
	return true
end
-- Marks name order-sensitive unless this read is order-free.
local function noteKind(s, name, free, other)
	if s.capture and name ~= nil and not free then s[other and other.sensitive or "sensitive"][name] = true end
end
-- Runs a classifier. Its bucket lookups are not reads (the adapter proxy
-- skips them while writing > 0).
local function classify(s, kind, store, names, name, source)
	if not kind then return false end
	s.writing = s.writing + 1
	local ok, free = pcall(function() return sourced(store, names, source) and KINDS[kind](store, names, name) end)
	s.writing = s.writing - 1
	if not ok then error(free, 0) end
	return free
end

local function wrapSingle(class, method, pos, kind)
	local orig = class[method]
	class[method] = function(self, ...)
		local s = session
		if logging(s) then
			local name = (select(pos, ...))
			local other = otherStore(s, self)
			record(s, method, name, other, self)
			if s.capture then noteKind(s, name, classify(s, kind, self, { name }, name, (select(pos - 1, ...))), other) end
		end
		return orig(self, ...)
	end
end
local function wrapMulti(class, method, pos, kind)
	local orig = class[method]
	class[method] = function(self, ...)
		local s = session
		if logging(s) then
			local count = select(pos, ...)
			local names = { }
			local other = otherStore(s, self)
			for i = 1, count do
				names[i] = (select(pos + i, ...))
				record(s, method, names[i], other)
			end
			if s.capture then
				local source = (select(pos - 1, ...))
				for i = 1, count do noteKind(s, names[i], classify(s, kind, self, names, names[i], source), other) end
			end
		end
		return orig(self, ...)
	end
end
local function noteAppend(s, db, mod, step)
	local t = s.appends[db]
	if not t then
		t = { }
		s.appends[db] = t
	end
	if not t[mod] then
		s.appendSeq = s.appendSeq + 1
		t[mod] = { s.appendSeq, step }
	end
end
local function appending(s)
	return s and s.capture and s.open
end

local function installClasses()
	for _, className in ipairs({ "ModDB", "ModList" }) do
		local class = common.classes[className]
		do
			wrapSingle(class, "SumInternal", 7, "sum")
			wrapMulti(class, "SumInternalMulti", 7, "sum")
			wrapSingle(class, "MoreInternal", 6, "more")
			wrapMulti(class, "MoreInternalMulti", 6, "more")
			wrapSingle(class, "FlagInternal", 6, "flag")
			wrapMulti(class, "FlagInternalMulti", 6, "flag")
			wrapSingle(class, "OverrideInternal", 6, "override")
			wrapMulti(class, "OverrideInternalMulti", 6, "override")
			wrapSingle(class, "ListInternal", 7)
			wrapMulti(class, "ListInternalMulti", 7)
			wrapSingle(class, "TabulateInternal", 8)
			wrapMulti(class, "TabulateInternalMulti", 8)
			wrapSingle(class, "HasModInternal", 5, "has")
			wrapMulti(class, "HasModInternalMulti", 5, "has")
		end
		local replace, convert = class.ReplaceModInternal, class.ConvertModInternal
		class.ReplaceModInternal = function(self, mod)
			local s = session
			if logging(s) then
				local other = otherStore(s, self)
				record(s, "ReplaceMod", mod.name, other)
				noteKind(s, mod.name, false, other)
			end
			if appending(s) and className == "ModDB" then noteAppend(s, self, mod, stepOf()) end
			return replace(self, mod)
		end
		class.ConvertModInternal = function(self, oldName, mod)
			local s = session
			if logging(s) then
				local other = otherStore(s, self)
				record(s, "ConvertMod", oldName, other)
				record(s, "ConvertMod", mod.name, other)
				noteKind(s, oldName, false, other)
				noteKind(s, mod.name, false, other)
			end
			if appending(s) and className == "ModDB" then noteAppend(s, self, mod, stepOf()) end
			return convert(self, oldName, mod)
		end
	end
	local ModDB = common.classes.ModDB
	-- Capture: where each player call of applyEnemyModifiers starts
	local tabulate = ModDB.TabulateInternal
	ModDB.TabulateInternal = function(self, ...)
		local s = session
		if logging(s) and s.capture and s.env and rawequal(self, s.env.modDB) and (select(8, ...)) == "EnemyModifier" then
			s.enemyCalls[#s.enemyCalls + 1] = { seq = s.appendSeq, step = stepOf() }
		end
		return tabulate(self, ...)
	end
	local addMod, addList, addDB = ModDB.AddMod, ModDB.AddList, ModDB.AddDB
	-- An append looks its bucket up raw. That lookup is not a read.
	local function write(s, f, self, arg)
		if not s then return f(self, arg) end
		s.writing = s.writing + 1
		local ok, err = pcall(f, self, arg)
		s.writing = s.writing - 1
		if not ok then error(err, 0) end
	end
	ModDB.AddMod = function(self, mod)
		local s = session
		if appending(s) then noteAppend(s, self, mod, stepOf()) end
		return write(s, addMod, self, mod)
	end
	ModDB.AddList = function(self, list)
		local s = session
		if appending(s) then
			local step = stepOf()
			for _, mod in ipairs(list) do noteAppend(s, self, mod, step) end
		end
		return write(s, addList, self, list)
	end
	ModDB.AddDB = function(self, db)
		local s = session
		if appending(s) then
			local step = stepOf()
			for _, bucket in pairs(db.mods) do
				for _, mod in ipairs(bucket) do noteAppend(s, self, mod, step) end
			end
		end
		return addDB(self, db)
	end
end

-- Native adapters read buckets raw. Log those reads through a proxy.
-- free(bucket) says whether the adapter's use of a bucket is order-free.
local function proxyCall(db, free, f, ...)
	local s = session
	if not logging(s) or type(db) ~= "table" or type(db.mods) ~= "table" then return f(...) end
	local real = db.mods
	-- Names this proxy saw, with counts. The hook's raw reads during the call
	-- count as proxied only up to these counts (see B.capture).
	s.proxyCount = s.proxyCount + 1
	local id, outer, hits = s.proxyCount, s.proxy, { }
	s.proxyHits[id] = hits
	db.mods = setmetatable({ }, { __index = function(_, k)
		if s.writing == 0 then
			record(s, "raw", k)
			noteKind(s, k, free(real[k]))
			if k ~= nil then hits[k] = (hits[k] or 0) + 1 end
		end
		return real[k]
	end, __newindex = real })
	s.proxy = id
	local results = { pcall(f, ...) }
	s.proxy = outer
	db.mods = real
	if not results[1] then error(results[2], 0) end
	return unpack(results, 2, table.maxn(results))
end

-- Value of the innermost active local, else upvalue, called name at level
local function variable(level, name)
	local value, found
	for i = 1, 250 do
		local n, v = debug.getlocal(level + 1, i)
		if not n then break end
		if n == name then value, found = v, true end
	end
	if found then return value end
	local func = getinfo(level + 1, "f").func
	for i = 1, 250 do
		local n, v = debug.getupvalue(func, i)
		if not n then break end
		if n == name then return v end
	end
	error("no variable " .. name, 0)
end

-- Capture only: reads of the values a recomputed step writes, from the start
-- of the step to the boundary. The keys live in a side table behind __index
-- and __newindex until calcs.defence, so every later read and write goes
-- through it. A read outside the step (own) is foreign unless ALLOWED_READERS
-- lists its site and the condition holds; the condition is checked here, at
-- every read. Nothing before the boundary iterates these tables (pairs).
local function trapKeys(s, t, keys, own, map)
	if type(t) ~= "table" then return end
	local state = s.trapState[t]
	if not state then
		assert(getmetatable(t) == nil, "NativeBoundary: written table already has a metatable")
		state = { moved = { }, owner = { } }
		s.trapState[t] = state
		setmetatable(t, {
			__index = function(_, k)
				local o = state.owner[k]
				if not o then return nil end
				local step = stepOf()
				if not o.own(step) then
					local allowed = ALLOWED_READERS[step]
					local id = o.map .. ":" .. k
					if not (allowed and allowed.keys[k]) then
						s.foreign[id] = (s.foreign[id] or "") .. step .. " "
					elseif variable(2, allowed.nilLocal) ~= nil then
						s.foreign[id] = (s.foreign[id] or "") .. step .. "(" .. allowed.nilLocal .. ") "
					end
				end
				return state.moved[k]
			end,
			__newindex = function(_, k, v)
				if state.owner[k] then state.moved[k] = v else rawset(t, k, v) end
			end,
		})
		s.traps[#s.traps + 1] = function()
			setmetatable(t, nil)
			for k in pairs(state.owner) do rawset(t, k, state.moved[k]) end
		end
	end
	for _, k in ipairs(keys) do
		assert(not state.owner[k], "NativeBoundary: value trapped twice")
		state.owner[k] = { own = own, map = map }
		state.moved[k] = rawget(t, k)
		rawset(t, k, nil)
	end
end
-- Each call of doActorCharges: the state it starts from, and what the first
-- one left when the second starts
STARTS.PowerChargesMin = { step = "P8@CP1111", note = function(s)
	local db = s.env.modDB
	local call = { seq = s.appendSeq, conditions = shallowCopy(db.conditions), values = { } }
	s.chargeCalls[#s.chargeCalls + 1] = call
	if #s.chargeCalls == 1 then
		trapKeys(s, db.actor.output, CHARGE.outputs, CHARGE.site, "output")
		trapKeys(s, db.multipliers, CHARGE.multipliers, CHARGE.site, "multiplier")
	end
	for i, k in ipairs(CHARGE.keys) do
		local t = k.map == "output" and db.actor.output or db.multipliers
		call.values[i] = { s.trapState[t].moved[k.name] }
	end
end }
-- The blocks of doActorMisc
local function noteBlock(s, name)
	local db = s.env.modDB
	if #s.miscBlocks == 0 then
		s.miscConditions = shallowCopy(db.conditions)
		trapKeys(s, db.actor.output, MISC.outputs, MISC.site, "output")
	end
	s.miscBlocks[#s.miscBlocks + 1] = { name = name, seq = s.appendSeq }
end
STARTS.Chill = { step = "P8@CP999", note = noteBlock }
STARTS.Freeze = { step = "P8@CP1014", note = noteBlock }
STARTS["Condition:CanGainRage"] = { step = "P8@CP1031", note = noteBlock }
local function untrap(s)
	for i = #s.traps, 1, -1 do s.traps[i]() end
	s.traps, s.trapState = { }, { }
end

-- Bucket row as resources.rs PoolMod, as the native adapters convert it:
-- kind, value, offset. UNSUPPORTED rows make the adapter fall back to Lua;
-- the pool adapter skips rows of other types.
local UNSUPPORTED, SKIPPED = 255, 254
local POOL_KINDS = { BASE = 0, INC = 1, MORE = 2, OVERRIDE = 3, FLAG = 4 }
local function poolMod(mod, pool)
	if getmetatable(mod) ~= nil then return UNSUPPORTED end
	local kind = POOL_KINDS[mod.type]
	if not kind then return pool and SKIPPED or UNSUPPORTED end
	local value, offset = mod.value, 0
	if kind == 4 then value = value and 1 or 0 end
	if type(value) ~= "number" or type(mod.flags) ~= "number" or type(mod.keywordFlags) ~= "number"
		or mod.flags % 1 ~= 0 or mod.keywordFlags % 1 ~= 0
		or (kind == 2 and data.highPrecisionMods[mod.name] and data.highPrecisionMods[mod.name].MORE) then
		return UNSUPPORTED
	end
	local tag = mod[1]
	if tag then
		if not pool or kind == 4 or mod[2] or getmetatable(tag) ~= nil or tag.type ~= "Multiplier" or tag.var ~= "Level" then
			return UNSUPPORTED
		end
		for key in pairs(tag) do
			if key ~= "type" and key ~= "var" and key ~= "base" then return UNSUPPORTED end
		end
		offset = tag.base or 0
		if type(offset) ~= "number" then return UNSUPPORTED end
		kind = kind + 8
	end
	return kind, value, offset
end

-- A row of a step for calc/perform/inputs.rs: kind, value, masks, and the
-- index of the step's name that its condition queries, if any. `conditions` has
-- the names that are true in modDB.conditions at every call: ModStore EvalMod
-- passes the value through a plain Condition tag of one of them, without
-- another read. For another condition it queries the flag Condition:X, which
-- must be one of the step's names. The main skill's cfg selects the rows of
-- ExtraConsumablePowerCharges, so only their presence counts.
function CHARGE.row(mod, conditions, set)
	local when
	if mod.name == "Multiplier:ExtraConsumablePowerCharges" then return 0, 0, 0, 0 end
	if getmetatable(mod) ~= nil then return UNSUPPORTED end
	if not POOL_KINDS[mod.type] then return SKIPPED end
	while mod[1] do
		local tag = mod[1]
		if getmetatable(tag) ~= nil then return UNSUPPORTED end
		for key in pairs(tag) do
			if key ~= "type" and key ~= "var" then return UNSUPPORTED end
		end
		if tag.type == "Condition" and tag.var ~= nil then
			if not conditions[tag.var] then
				if when or not set["Condition:" .. tag.var] then return UNSUPPORTED end
				when = set["Condition:" .. tag.var] - 1
			end
		elseif tag.type ~= "IgnoreCond" or tag.var ~= nil then
			return UNSUPPORTED
		end
		mod = shallowCopy(mod)
		table.remove(mod, 1)
	end
	local kind, value = poolMod(mod, false)
	return kind, value, mod.flags, mod.keywordFlags, when
end

---------------------------------------------------------------------------
-- Completeness check of the read log, during the two base captures only.
--
-- A debug hook, independent of the wrappers above, records every bucket name
-- that is looked up before the boundary:
-- * a call into any function of ModDB.lua or ModList.lua contributes the names
--   its parameters select (modName, n1 to n<argCount>, oldName, mod.name), and
--   a function there that is not known to be name-free fails the capture;
-- * an executed line of any other file that indexes `.mods` contributes the
--   name it indexes, a string literal or the value of the local or upvalue in
--   the brackets; any other use of `.mods` there fails the capture.
-- The hook's names must equal the logged read set of the pass. A `mods`
-- proxy cannot do this: this LuaJIT has no __pairs or __len, and pairs() over
-- a bucket table runs before the boundary (wipeTable in calcs.initEnv,
-- ModDB:AddDB and ModDB:ShareBase), so a proxy would change the calculation.

-- Functions of the modifier classes that look no bucket up by name, or only
-- to append (writableBucket)
local NAME_FREE = { ModDB = true, ModList = true, ShareBase = true, writableBucket = true, AddMod = true,
	AddList = true, AddDB = true, MergeNewMod = true, nameAt = true, sumBucket = true, Print = true }
-- Whole-table uses of `.mods` before the boundary that read no name
local WHOLESALE = {
	["wipeTable(env.modDB.mods)"] = "clears the reused player DB",
	["wipeTable(env.enemyDB.mods)"] = "clears the reused enemy DB",
	["wipeTable(env.minion.modDB.mods)"] = "clears the reused minion DB",
	["wipeTable(env.itemModDB.mods)"] = "clears the reused item DB",
	["for _, mod in ipairs(rune.mods) do"] = "a rune's modifier list, not a DB",
	["local base = db:Sum(\"BASE\", nil, unpack(source.mods))"] = "a list of names, queried",
	["local override = db:Override(nil, unpack(source.mods))"] = "a list of names, queried",
	["local globalBase = modDB:Sum(\"BASE\", nil, unpack(source.mods)) + source.globalBase"] = "a list of names, queried",
	["local globalOverride = modDB:Override(nil, unpack(source.mods))"] = "a list of names, queried",
}
local sources = { }
local function sourceLines(source)
	local lines = sources[source]
	if not lines then
		lines = { }
		local file = source:sub(1, 1) == "@" and io.open(source:sub(2), "r")
		if file then
			for line in file:lines() do lines[#lines + 1] = line end
			file:close()
		end
		sources[source] = lines
	end
	return lines
end
local functionNames = setmetatable({ }, { __mode = "k" })
local function functionName(info)
	local name = functionNames[info.func]
	if not name then
		local text = sourceLines(info.source)[info.linedefined] or ""
		name = text:match("function%s+[%w_.:]-([%w_]+)%s*%(") or ("?" .. info.linedefined)
		functionNames[info.func] = name
	end
	return name
end
local function looked(s, name, where, other)
	if type(name) ~= "string" then
		s.hookError = s.hookError or ("non-string bucket name at " .. where)
		return
	end
	local set = s[other and other.looked or "looked"]
	if not set[name] then set[name] = where end
end
-- Parameters are visible from the first line event of the call on.
local function hookCall(s, info, file)
	local name = functionName(info)
	local where = file .. ":" .. name
	if NAME_FREE[name] then return end
	if not name:match("Internal") and name ~= "MergeMod" then
		s.hookError = s.hookError or ("unclassified modifier class function " .. where)
		return
	end
	s.pending = info.func
	s.pendingWhere = where
end
local function hookParams(s)
	local where = s.pendingWhere
	s.pending = nil
	local params, has = { }, { }
	for i = 1, 20 do
		local n, v = debug.getlocal(3, i)
		if not n then break end
		params[n], has[n] = v, true
	end
	-- The store a function of the classes looks up is its self, decided by
	-- identity as the wrappers do.
	local other = otherStore(s, params.self)
	-- A nil name looks up nothing (CalcPerform.lua 1685 passes its name as cfg).
	if params.modName ~= nil then looked(s, params.modName, where, other) end
	if params.oldName ~= nil then looked(s, params.oldName, where, other) end
	if params.argCount ~= nil then
		for i = 1, params.argCount do
			if params["n" .. i] ~= nil then looked(s, params["n" .. i], where, other) end
		end
	end
	if type(params.mod) == "table" then looked(s, params.mod.name, where, other) end
	if not (has.modName or has.oldName or has.argCount or has.mod) then
		s.hookError = s.hookError or ("no bucket name parameter in " .. where)
	end
end
local function hookLine(s, info, file, line)
	local text = sourceLines(info.source)[line]
	if not text or not text:find(".mods", 1, true) then return end
	local where = (abbreviations[file] or file) .. line
	local trimmed = text:match("^%s*(.-)%s*$")
	if text:find("%f[%w]for%f[^%w].*%f[%w]end%f[^%w]") then
		s.hookError = s.hookError or ("one-line loop over `.mods` at " .. where .. ": " .. trimmed)
		return
	end
	local pos, wholesale = 1, false
	while true do
		local a, b = text:find("%.mods%f[^%w_]", pos)
		if not a then break end
		pos = b + 1
		local rest = text:sub(b + 1)
		local literal = rest:match('^%["([^"]*)"%]') or rest:match("^%['([^']*)'%]") or rest:match("^%.([%a_][%w_]*)")
		local ident = rest:match("^%[([%a_][%w_]*)%]")
		if rest:match("^%s*%(") then
			-- A function called mods (calcLib.mods, val.mods), not a bucket table
		elseif literal then
			looked(s, literal, where)
			s.rawNames[#s.rawNames + 1] = { literal, where, s.proxy }
		elseif ident then
			local ok, value = pcall(variable, 4, ident)
			if not ok then
				s.hookError = s.hookError or (value .. " at " .. where)
				return
			end
			looked(s, value, where)
			s.rawNames[#s.rawNames + 1] = { value, where, s.proxy }
		else
			wholesale = true
		end
	end
	if wholesale and not WHOLESALE[trimmed] then
		s.hookError = s.hookError or ("unclassified use of `.mods` at " .. where .. ": " .. trimmed)
	end
end
local function hook(event, line)
	local s = session
	if not (s and s.capture and s.open and s.paused == 0) then return end
	local info = getinfo(2, "Sf")
	if not info or info.what == "C" then return end
	local file = info.short_src:match("([^/\\]+)$") or info.short_src
	-- The shadow modules only observe (NativeSnapshot's pass wrapper reads
	-- the counter buckets when a nested environment runs unpaused).
	if file == "NativeBoundary.lua" or file == "NativeSnapshot.lua" then return end
	if event == "line" then
		if file ~= "ModDB.lua" and file ~= "ModList.lua" then
			hookLine(s, info, file, line)
		elseif s.pending and rawequal(info.func, s.pending) then
			hookParams(s)
		end
	elseif file == "ModDB.lua" or file == "ModList.lua" then
		if s.pending then s.hookError = s.hookError or ("no first line seen in " .. s.pendingWhere) end
		s.hookCalls = s.hookCalls + 1
		hookCall(s, info, file)
	end
end
-- Names the hook saw must be the names the pass logged, both ways round.
local function checkComplete(s)
	if s.pending then s.hookError = s.hookError or ("no first line seen in " .. s.pendingWhere) end
	if s.hookError then error("NativeBoundary capture: " .. s.hookError, 0) end
	assert(s.hookCalls > 0, "NativeBoundary capture: the hook saw no modifier class call")
	for name, where in pairs(s.looked) do
		if not s.first[name] then
			error("NativeBoundary capture: read log misses " .. name .. " (looked up at " .. where .. ")", 0)
		end
	end
	for name in pairs(s.first) do
		if s.looked[name] == nil then
			error("NativeBoundary capture: hook missed logged read " .. tostring(name), 0)
		end
	end
	for _, other in pairs(OTHER) do
		for name, where in pairs(s[other.looked]) do
			if not s[other.first][name] then
				error("NativeBoundary capture: " .. other.what .. "read log misses " .. name .. " (looked up at " .. where .. ")", 0)
			end
		end
		for name in pairs(s[other.first]) do
			if s[other.looked][name] == nil then
				error("NativeBoundary capture: hook missed logged " .. other.what .. "read " .. tostring(name), 0)
			end
		end
	end
end

-- Self-test: checkComplete finds a name of the other stores that only the
-- hook or only the log has. Returns the number of tests.
function MISC.completeTest(newSession)
	local tests = 0
	for _, other in pairs(OTHER) do
		for _, field in ipairs({ other.looked, other.first }) do
			local s = newSession({ hookCalls = 1 })
			checkComplete(s)
			s[field]["NativeBoundary:Missing"] = "test"
			local ok, err = pcall(checkComplete, s)
			assert(not ok and tostring(err):find(other.what .. "read", 1, true), "NativeBoundary self-test: " .. field .. " is not checked")
			tests = tests + 1
		end
	end
	return tests
end

---------------------------------------------------------------------------
-- State at calcs.defence entry

local function snapshotDB(db)
	local out = { buckets = { }, empty = { }, conditions = shallowCopy(db.conditions), multipliers = shallowCopy(db.multipliers),
		parent = db.parent }
	for name, bucket in pairs(db.mods) do
		if #bucket > 0 then out.buckets[name] = shallowCopy(bucket) else out.empty[name] = true end
	end
	return out
end
local function scalars(t)
	local out = { }
	for _, k in ipairs(sortedKeys(t or { })) do
		local v = t[k]
		if type(v) ~= "table" and type(v) ~= "function" then out[#out + 1] = tostring(k) .. "=" .. deep(v, 0) end
	end
	return table.concat(out, ",")
end
local function rowsPrint(list)
	local out = { }
	for i = 1, #(list or { }) do out[i] = deepRow(list[i]) end
	return table.concat(out, ";")
end
local function skillsPrint(env)
	local out = { }
	local list = env.player.activeSkillList or { }
	for i, skill in ipairs(list) do
		local effect = skill.activeEffect
		local id = effect and effect.grantedEffect and effect.grantedEffect.id
		out[#out + 1] = table.concat({ tostring(id), deep(skill.skillFlags, 2), deep(skill.skillTypes, 1), scalars(skill.skillCfg),
			deep(skill.skillData, 2), rowsPrint(skill.skillModList), deep(skill.buffList, 3) }, "#")
		if rawequal(skill, env.player.mainSkill) then out[#out + 1] = "main=" .. i end
	end
	return out
end
local function envPrint(env)
	local out = { }
	local function add(text) out[#out + 1] = text end
	add("keystones=" .. table.concat(sortedKeys(env.keystonesAdded or { }), ","))
	for _, g in ipairs(env.grantedSkills or { }) do add("granted=" .. scalars(g)) end
	for _, slot in ipairs(sortedKeys(env.player.itemList or { })) do
		local item = env.player.itemList[slot]
		add("item=" .. slot .. ":" .. tostring(item))
		add("itemMods=" .. slot .. ":" .. rowsPrint(item.baseModList))
	end
	for _, field in ipairs({ "flasks", "charms" }) do
		local keys = { }
		for k in pairs(env[field] or { }) do keys[#keys + 1] = tostring(k) end
		table.sort(keys)
		add(field .. "=" .. table.concat(keys, ","))
	end
	add("weaponSetEnvs=" .. tostring(env.weaponSetEnvs == nil) .. " minion=" .. tostring(env.minion == nil))
	add("requirements=" .. deep(env.requirementsTable, 2))
	local keys = { }
	for k, v in pairs(env) do keys[#keys + 1] = tostring(k) .. ":" .. type(v) end
	table.sort(keys)
	add("keys=" .. table.concat(keys, ","))
	return out
end
local function captureState(env)
	return {
		env = env,
		player = snapshotDB(env.modDB),
		enemy = snapshotDB(env.enemyDB),
		outputs = { player = shallowCopy(env.player.output or { }), enemy = shallowCopy(env.enemy.output or { }) },
		skills = skillsPrint(env),
		envPrint = envPrint(env),
		minion = env.minion ~= nil,
	}
end
local function listDiff(a, b, what)
	if #a ~= #b then return what .. " count " .. #a .. ", base " .. #b end
	for i = 1, #a do
		if a[i] ~= b[i] then return what .. " " .. i .. " differs" end
	end
end

---------------------------------------------------------------------------
-- Comparison

-- expected: { buckets = name -> array of { row = mod, persistent = bool, print = text } }
-- A bucket that exists empty differs from a missing one: code after the
-- boundary tests for presence. Empty buckets must be the base's, and a
-- spliced bucket without rows must be missing.
local function bucketDiff(db, expected, empty, what)
	for name, rows in pairs(expected) do
		local bucket = db.mods[name] or { }
		if #bucket ~= #rows then return ("%s bucket %s has %d rows, expected %d"):format(what, name, #bucket, #rows) end
		for i, e in ipairs(rows) do
			local mod = bucket[i]
			if e.persistent then
				if not rawequal(mod, e.row) then return ("%s bucket %s row %d is another modifier"):format(what, name, i) end
				-- The same table with tags: compare it in depth, tags in order
				if e.tagPrint and deepRow(mod) ~= e.tagPrint then return ("%s bucket %s row %d tags differ"):format(what, name, i) end
			elseif deepRow(mod) ~= e.print then
				return ("%s bucket %s row %d differs"):format(what, name, i)
			end
		end
	end
	for name, bucket in pairs(db.mods) do
		if #bucket > 0 and not expected[name] then return what .. " bucket " .. name .. " appeared" end
		if #bucket == 0 and not empty[name] then return what .. " empty bucket " .. name .. " appeared" end
	end
	for name in pairs(empty) do
		if db.mods[name] == nil and not expected[name] then return what .. " empty bucket " .. name .. " is missing" end
	end
end
-- The same reads in the same order. A candidate that takes other branches in
-- the blocks of doActorMisc may differ there, but it reads only names that Rust
-- recomputed the blocks from.
function MISC.readDiff(reads, baseReads, branched)
	if not branched then return listDiff(reads, baseReads, "read") end
	local function outside(list, own)
		local out = { }
		for _, entry in ipairs(list) do
			local name, step = entry:match("^.-|(.-)|(.*)$")
			if not MISC.site(step) then
				out[#out + 1] = entry
			elseif own and not MISC.set[name] then
				return nil, "read of " .. name .. " in a recomputed block"
			end
		end
		return out
	end
	local own, why = outside(reads, true)
	return why or listDiff(own, (outside(baseReads)), "read")
end
-- Everything of a calculation at the boundary against the base. `now` holds
-- its env and the lists that captureState and the read logs give.
local function stateDiff(now, bound, expectedPlayer, expectedEnemy, expect)
	local env, base = now.env, bound.state
	if (env.minion ~= nil) ~= base.minion then return "minion appeared" end
	if not rawequal(env.modDB.parent, base.player.parent) or not rawequal(env.enemyDB.parent, base.enemy.parent) then return "parent DB changed" end
	return bucketDiff(env.modDB, expectedPlayer, base.player.empty, "player")
		or bucketDiff(env.enemyDB, expectedEnemy, base.enemy.empty, "enemy")
		or mapDiff(env.modDB.conditions, expect.conditions or base.player.conditions, "player condition")
		or mapDiff(env.modDB.multipliers, expect.multipliers or base.player.multipliers, "player multiplier")
		or mapDiff(env.enemyDB.conditions, base.enemy.conditions, "enemy condition")
		or mapDiff(env.enemyDB.multipliers, base.enemy.multipliers, "enemy multiplier")
		or mapDiff(env.player.output or { }, expect.outputs or base.outputs.player, "player output")
		or mapDiff(env.enemy.output or { }, base.outputs.enemy, "enemy output")
		or listDiff(now.skills, base.skills, "skill")
		or listDiff(now.envPrint, base.envPrint, "env")
		or MISC.readDiff(now.reads, bound.reads, expect.branched)
		or listDiff(now.enemyReads, bound.enemyReads, "enemy read")
		or listDiff(now.itemReads, bound.itemReads, "item read")
end

-- What to compare of a calculation at the boundary, with the session's reads
local function currentState(env, s)
	return { env = env, skills = skillsPrint(env), envPrint = envPrint(env), reads = s.reads, enemyReads = s.enemyReads,
		itemReads = s.itemReads }
end

-- Modifiers in EnemyModifier rows. A table, because a Lua function can use at
-- most 60 locals of the file.
local NESTED_MOD = { }
-- A modifier as applyEnemyModifiers appends it to the enemy DB: the table of
-- the row's value, after modLib.setSource gave it the source
function NESTED_MOD.appliedPrint(nested, source)
	local applied = shallowCopy(nested)
	if type(applied.value) == "table" and applied.value.mod then
		applied.value = shallowCopy(applied.value)
		applied.value.mod = shallowCopy(applied.value.mod)
	end
	return deepRow(modLib.setSource(applied, source))
end
-- Rows that share a modifier but not its source: the first calculation that
-- applies one of them decides the source, so none of them is modelled.
function NESTED_MOD.markSourceConflicts(rows)
	local sources, conflict = { }, { }
	for _, row in ipairs(rows) do
		if row.nested then
			local source = tostring(row.source)
			conflict[row.nested] = conflict[row.nested] or sources[row.nested] ~= nil and sources[row.nested] ~= source
			sources[row.nested] = source
		end
	end
	for _, row in ipairs(rows) do
		if row.nested and conflict[row.nested] then row.other = true end
	end
end
-- The EnemyModifier rows of an arena of `count` rows from index 0
function NESTED_MOD.rows(arenaRows, count)
	local enemyRows = { }
	for id = 0, count - 1 do
		local mod = arenaRows[id]
		if mod.name == "EnemyModifier" then
			local value, row = mod.value, { id = id, mod = mod }
			enemyRows[#enemyRows + 1] = row
			local plain = type(value) == "table" and getmetatable(value) == nil
			local nested = plain and value.mod
			if type(nested) == "table" and getmetatable(nested) == nil and type(nested.name) == "string" then
				row.nested, row.source = nested, nested.source or mod.source
			else
				-- Tabulate drops nil, false and a 0 that is not an OVERRIDE
				row.other = not (not value or value == 0 and mod.type ~= "OVERRIDE" or plain and not nested)
			end
		end
	end
	NESTED_MOD.markSourceConflicts(enemyRows)
	return enemyRows
end

return function(lib, M)
	local B = { }
	local REASONS = { }
	for i = 0, #M.REASONS do REASONS[i] = M.REASONS[i] end
	for i, name in ipairs({ "nested_env", "minion", "capture_unstable", "special_node", "granted_skill", "read_name", "recompute", "unhooked" }) do
		REASONS[#M.REASONS + i] = name
	end
	B.REASONS, B.COUNTERS, B.SPECIAL = REASONS, COUNTERS, SPECIAL

	-- Whether a recomputed step of its own reads this name
	function B.stepName(name)
		return name == "EnemyModifier" or CHARGE.set[name] ~= nil or MISC.set[name] ~= nil
	end

	installClasses()
	local finishReads
	calcs.initEnv = function(build, mode, override, ...)
		local s = session
		if not s or s.done then return origInit(build, mode, override, ...) end
		if s.open then
			-- A second environment before the boundary: weapon-set contexts,
			-- the buff stage cache or a restart.
			s.nested = true
			return origInit(build, mode, override, ...)
		end
		s.open = true
		if s.clock then s.t0 = s.clock() end
		local env, a, b, c = origInit(build, mode, override, ...)
		s.env = env
		-- Enemy reads leave the player read set only for a parentless enemy
		-- DB: a parent would put other rows behind its queries.
		-- (ModStore stores a missing parent as false)
		if s.capture then
			assert(not env.enemyDB.parent, "NativeBoundary: the enemy DB of a captured environment has a parent")
		end
		if not env.enemyDB.parent then s.enemyDB = env.enemyDB end
		return env, a, b, c
	end
	local perform = calcs.perform
	calcs.perform = function(env, ...)
		local s = session
		if s and s.atPerform and s.open and rawequal(env, s.env) then
			s.open, s.done = false, true
			finishReads(s)
			s.atPerform(env, s)
		end
		return perform(env, ...)
	end
	calcs.defence = function(env, actor, ...)
		local s = session
		if s and s.open and not s.done and rawequal(env, s.env) and rawequal(actor, env.player) then
			if s.clock then s.t1 = s.clock() end
			s.open, s.done = false, true
			untrap(s)
			if s.capture then
				s.state = captureState(env)
				-- Item amounts calcs.convertResources reads (CD 952-958), before
				-- the Ward doubling, which depends on a flag
				s.slots = { }
				for i, source in ipairs(calcs.resourceTypes) do
					s.slots[i] = { }
					for j, slot in ipairs(calcs.resourceSlots) do
						local item = actor.itemList[slot]
						s.slots[i][j] = item and item.armourData and item:GetArmourDataValue(source.name, actor.level) or 0
					end
				end
			elseif s.check then
				local ok, err = pcall(s.check, env, s)
				s.mismatch = not ok and ("comparator error: " .. tostring(err)) or err
			end
			-- native/audit/shadow_defence.lua compares the port from this state on.
			if B.slice then B.slice(env, s) end
		end
		return origDefence(env, actor, ...)
	end
	local attributes, pools = calcs.nativeActorAttributes, calcs.doActorLifeManaSpirit
	-- Native mode when NativeCalcs installed the adapters
	local nativeAttributes = not getinfo(attributes, "S").short_src:match("CalcPerform%.lua$")
	local nativePools = not getinfo(pools, "S").short_src:match("CalcDefence%.lua$")
	local poolCounts = nativePools and assert(package.loaded["Modules.NativeDefence"], "NativeBoundary: no NativeDefence").counts.doActorLifeManaSpirit
	-- The player's step during a capture, else nil
	local function stepSession(actor)
		local s = session
		return s and s.capture and s.open and not s.done and s.env and rawequal(actor, s.env.player) and s or nil
	end
	calcs.nativeActorAttributes = function(modDB, output, breakdown, condList, ...)
		local s = stepSession(modDB and modDB.actor)
		if s then
			if s.attr then
				s.attr.ok, s.attr.why = false, "twice"
			else
				s.attr = { seq = s.appendSeq, ok = not breakdown and not modDB.parent,
					why = breakdown and "breakdown" or modDB.parent and "parent" or nil }
				trapKeys(s, output, ATTRIBUTE_OUTPUTS, attributeSite, "output")
				trapKeys(s, condList, ATTRIBUTE_CONDITIONS, attributeSite, "condition")
			end
		end
		local served = proxyCall(modDB, attributeRows, attributes, modDB, output, breakdown, condList, ...)
		-- A native decline runs the Lua attributes on rows Rust does not model.
		if s and nativeAttributes and not served then s.attr.ok, s.attr.why = false, "native decline" end
		return served
	end
	calcs.doActorLifeManaSpirit = function(actor, ...)
		local s = stepSession(actor)
		if not s then return proxyCall(actor and actor.modDB, function() return false end, pools, actor, ...) end
		local db = actor.modDB
		if s.pool then
			s.pool.ok, s.pool.why = false, "twice"
		else
			s.pool = { seq = s.appendSeq, level = db.multipliers.Level,
				ok = not db.parent and db.mods["Multiplier:Level"] == nil and type(db.multipliers.Level) == "number",
				why = db.parent and "parent" or db.mods["Multiplier:Level"] and "levelMod" or type(db.multipliers.Level) ~= "number" and "level" or nil }
			trapKeys(s, actor.output, POOL_OUTPUTS, poolSite, "output")
			trapKeys(s, db.conditions, POOL_CONDITIONS, poolSite, "condition")
		end
		local before = { }
		for reason, count in pairs(poolCounts or { }) do before[reason] = count end
		local results = { proxyCall(db, function() return false end, pools, actor, ...) }
		if poolCounts and poolCounts.native == before.native then
			-- The adapter's fallback reasons, for the harness
			local reasons = { }
			for reason, count in pairs(poolCounts) do
				if count ~= before[reason] then reasons[#reasons + 1] = reason end
			end
			table.sort(reasons)
			s.pool.ok, s.pool.why = false, "native fallback " .. table.concat(reasons, "+")
		end
		return unpack(results, 1, table.maxn(results))
	end
	-- Node passes belong to NativeSnapshot.lua. Pause the read log and record the segments.
	local passes = calcs.buildModListForNodeList
	calcs.buildModListForNodeList = function(env, nodeList, finishJewels, includeKeystoneMods)
		local s = session
		if not s or not s.open or env.mode ~= "CALCULATOR" then
			return passes(env, nodeList, finishJewels, includeKeystoneMods)
		end
		s.passEnv = s.passEnv or env
		if not rawequal(env, s.passEnv) then
			s.nested = true
			return passes(env, nodeList, finishJewels, includeKeystoneMods)
		end
		s.passes = s.passes + 1
		local pass = s.passes
		if pass == 2 and s.capture then
			s.pre = { }
			for name, bucket in pairs(env.modDB.mods) do s.pre[name] = #bucket end
			s.counterRows = { }
			for code = 0, 4 do
				local name = COUNTERS[code]
				local bucket = env.modDB.mods[name] or { }
				local at = s.counterAt[name]
				if #bucket > at then s.counterRows[code] = bucket[at + 1] end
				if #bucket > at + 1 then s.counterError = "rows after the counter row of " .. name end
			end
		end
		s.paused = s.paused + 1
		local ok, result = pcall(passes, env, nodeList, finishJewels, includeKeystoneMods)
		s.paused = s.paused - 1
		if not ok then error(result, 0) end
		if pass == 1 and s.capture then
			for code = 0, 4 do
				local name = COUNTERS[code]
				s.counterAt[name] = #(env.modDB.mods[name] or { })
			end
		elseif pass == 2 and s.capture then
			s.pass2 = result
		end
		return result
	end

	local function newSession(fields)
		local s = { log = true, open = false, done = false, nested = false, passes = 0, paused = 0, writing = 0, reads = { },
			first = { }, nameOrder = { }, appends = { }, appendSeq = 0, counterAt = { }, looked = { }, rawNames = { },
			enemyReads = { }, enemyFirst = { }, enemyLooked = { }, enemySensitive = { }, enemyCalls = { }, chargeCalls = { }, miscBlocks = { },
			itemReads = { }, itemFirst = { }, itemLooked = { }, itemSensitive = { },
			hookCalls = 0, sensitive = { }, proxyCount = 0, proxyHits = { }, traps = { }, trapState = { }, foreign = { } }
		for k, v in pairs(fields) do s[k] = v end
		return s
	end

	-- Self-test: a tag that reads a condition or a multiplier reads its bucket
	-- (GetCondition, GetMultiplier) through the logged queries. So a changed
	-- Condition:X or Multiplier:X that a tag of another row reads is in the
	-- read set wherever that row's name is queried, and is refused or
	-- recomputed like any other read name.
	function B.tagReadTest()
		local s = newSession({ open = true })
		local saved = session
		session = s
		local ok, err = pcall(function()
			local db = new("ModDB"):ModDB()
			db.actor = { }
			db:AddMod(modLib.createMod("NativeBoundary:Tagged", "BASE", 1, "Test", { type = "Condition", var = "NativeBoundaryTest" }))
			db:AddMod(modLib.createMod("NativeBoundary:Tagged", "BASE", 1, "Test", { type = "Multiplier", var = "NativeBoundaryTest" }))
			db:Sum("BASE", nil, "NativeBoundary:Tagged")
		end)
		session = saved
		assert(ok, err)
		local seen = { }
		for _, entry in ipairs(s.reads) do seen[entry:match("^.-|(.-)|")] = true end
		assert(seen["NativeBoundary:Tagged"] and seen["Condition:NativeBoundaryTest"] and seen["Multiplier:NativeBoundaryTest"],
			"NativeBoundary tag-read self-test: a tag's condition or multiplier read is not logged")
		return 2 + B.storeReadTest()
	end
	-- Self-test of store-aware reads: a query of the session's enemy DB is an
	-- enemy read, and one of an equipped item's list an item read; a tag of an
	-- enemy row that reads the player DB through actor.player, and a query of
	-- another enemy-like DB or of another list, are player reads.
	function B.storeReadTest()
		local s = newSession({ open = true })
		local player, enemy, other = new("ModDB"):ModDB(), new("ModDB"):ModDB(), new("ModDB"):ModDB()
		player.actor, enemy.actor = { modDB = player }, { modDB = enemy }
		player.actor.player, enemy.actor.player = player.actor, player.actor
		other.actor = { modDB = other, player = player.actor }
		s.enemyDB = enemy
		local worn, ring, spare = new("ModList"):ModList(), new("ModList"):ModList(), new("ModList"):ModList()
		s.env = { modDB = player, player = { itemList = { ["Weapon 1"] = { baseModList = worn }, ["Ring 1"] = { baseModList = ring } } } }
		local saved = session
		session = s
		local ok, err = pcall(function()
			local tag = { type = "Multiplier", var = "NativeBoundaryStore", actor = "player" }
			enemy:AddMod(modLib.createMod("NativeBoundary:EnemyRow", "BASE", 1, "Test", tag))
			other:AddMod(modLib.createMod("NativeBoundary:OtherRow", "BASE", 1, "Test"))
			enemy:Sum("BASE", nil, "NativeBoundary:EnemyRow")
			other:Sum("BASE", nil, "NativeBoundary:OtherRow")
			worn:Sum("BASE", nil, "NativeBoundary:Worn")
			ring:Sum("BASE", nil, "NativeBoundary:Ring")
			spare:Sum("BASE", nil, "NativeBoundary:Spare")
		end)
		session = saved
		assert(ok, err)
		local function names(list)
			local seen = { }
			for _, entry in ipairs(list) do seen[entry:match("^.-|(.-)|")] = true end
			return seen
		end
		local p, e, i = names(s.reads), names(s.enemyReads), names(s.itemReads)
		assert(e["NativeBoundary:EnemyRow"] and not p["NativeBoundary:EnemyRow"],
			"NativeBoundary store-read self-test: a query of the enemy DB is not an enemy read")
		assert(p["Multiplier:NativeBoundaryStore"] and not e["Multiplier:NativeBoundaryStore"],
			"NativeBoundary store-read self-test: a tag's read of the player DB is not a player read")
		assert(p["NativeBoundary:OtherRow"] and not e["NativeBoundary:OtherRow"],
			"NativeBoundary store-read self-test: another DB's query is not a player read")
		assert(i["NativeBoundary:Worn"] and i["NativeBoundary:Ring"] and not p["NativeBoundary:Worn"] and not e["NativeBoundary:Worn"],
			"NativeBoundary store-read self-test: a query of an equipped item's list is not an item read")
		assert(p["NativeBoundary:Spare"] and not i["NativeBoundary:Spare"],
			"NativeBoundary store-read self-test: a query of another list is not a player read")
		return 4 + MISC.completeTest(newSession)
	end

	-- Runs fn with a capture session and returns the session.
	-- Static list of the raw reads (native/audit/raw_reads.py). It replaces
	-- the hook in a capture without it: its "raw" names join the read set as
	-- the hook's would. It is used only if every listed line still reads as
	-- listed and no raw read has a name the source does not give.
	local rawList = require("Modules.NativeRawReads")
	local rawBySite, staticOk, staticWhy = { }, true, nil
	do
		local srcDir = (debug.getinfo(1, "S").source:match("^@(.*)Modules[/\\]NativeBoundary%.lua$"))
		local files = { }
		for _, entry in ipairs(rawList) do
			rawBySite[entry.site] = entry
			local names = { }
			for _, name in ipairs(entry.names) do names[name] = true end
			entry.nameSet = names
			local lines = files[entry.file]
			if not lines and srcDir then
				lines = { }
				local file = io.open(srcDir .. entry.file:gsub("^src/", ""), "r")
				if file then
					for line in file:lines() do lines[#lines + 1] = line end
					file:close()
				end
				files[entry.file] = lines
			end
			local text = lines and lines[entry.line] and lines[entry.line]:match("^%s*(.-)%s*$")
			if text ~= entry.text then
				staticOk, staticWhy = false, staticWhy or ("listed line changed: " .. entry.site)
			elseif entry.class == "raw" and #entry.dynamic > 0 then
				staticOk, staticWhy = false, staticWhy or ("raw read with a dynamic name: " .. entry.site)
			end
		end
	end
	B.rawList = { ok = staticOk, why = staticWhy, count = #rawList }

	-- Compiled traces call no hooks, so the capture runs interpreted.
	-- The read-log completeness hook runs only with POB_BOUNDARY_HOOK=1, which
	-- shadow_boundary.py sets in its hooked runs. Without it the raw read
	-- names come from the static list (all of its raw names, reached or not);
	-- if that list is stale, nothing is served.
	local hookOn = os.getenv("POB_BOUNDARY_HOOK") == "1"
	-- True while a capture or a shadow session is open (NativeRanking checks
	-- that it never yields then)
	function B.active()
		return session ~= nil
	end
	-- atPerform(env, session): gets the names that calcs.initEnv reads when
	-- calcs.perform starts. Such a capture ends there and returns the result of fn.
	function B.capture(fn, atPerform)
		session = newSession({ capture = true, hooked = hookOn, atPerform = atPerform })
		local t0 = os.clock()
		if hookOn then
			jit.flush()
			jit.off()
			debug.sethook(hook, "cl")
		end
		local ok, err = pcall(fn)
		if ok then session.output = err end
		if hookOn then
			debug.sethook()
			jit.on()
		end
		local s = session
		s.captureSeconds = os.clock() - t0
		session = nil
		if not ok then error(err, 0) end
		assert(s.done, "NativeBoundary: the base pass never reached calcs.defence")
		if atPerform then return err end
		finishReads(s)
		-- Enemy reads were decided against this capture's own enemy DB
		assert(rawequal(s.enemyDB, s.env.enemyDB), "NativeBoundary: enemy reads decided against another environment's enemy DB")
		return s
	end
	function finishReads(s)
		-- Raw reads join the logged read set with the step that made them.
		-- Raw reads outside an adapter proxy depend on the order. A raw read
		-- during a proxy call counts as the proxy's only if the proxy saw the
		-- name at least as often as the hook did in that call; any read the
		-- proxy did not see was on another DB.
		-- Without the hook the static list gives the raw reads.
		if not hookOn and staticOk then
			for _, entry in ipairs(rawList) do
				if entry.class == "raw" and not (s.atPerform and entry.file ~= "src/Modules/CalcSetup.lua") then
					for _, name in ipairs(entry.names) do s.rawNames[#s.rawNames + 1] = { name, entry.site } end
				end
			end
			s.static = true
			-- Raw site and name pairs this pass took from the list
			local pairsSeen, n = { }, 0
			for _, entry in ipairs(s.rawNames) do
				local key = entry[2] .. "|" .. entry[1]
				if not pairsSeen[key] then pairsSeen[key], n = true, n + 1 end
			end
			s.staticPairs = n
		end
		local hooked = { }
		for _, entry in ipairs(s.rawNames) do
			local name, id = entry[1], entry[3]
			if not s.first[name] then
				s.first[name] = "raw:" .. entry[2]
				s.nameOrder[#s.nameOrder + 1] = name
			end
			local proxied = false
			if id then
				local counts = hooked[id] or { }
				hooked[id] = counts
				counts[name] = (counts[name] or 0) + 1
				proxied = counts[name] <= (s.proxyHits[id][name] or 0)
			end
			if not proxied then s.sensitive[name] = true end
			-- With the hook, every raw read it sees must be in the static list:
			-- a raw site with that name, or a proxied site the proxy saw.
			if hookOn then
				local listed = rawBySite[entry[2]]
				local ok = listed and (listed.class == "raw" and listed.nameSet[name]
					or listed.class == "proxied" and id and proxied)
				if not ok then
					s.hookError = s.hookError or ("raw read " .. tostring(name) .. "@" .. entry[2] .. " is not in the static list (proxy " .. tostring(id) .. ", proxied " .. tostring(proxied) .. ")")
				end
			end
		end
		if hookOn then checkComplete(s) end
	end

	---------------------------------------------------------------------------
	-- PBBD

	local wordArray = ffi.typeof("uint32_t[?]")
	local function newWriter() return { buf = wordArray(4096), cap = 4096, n = 0 } end
	local function reserve(w, count)
		if w.n + count > w.cap then
			local cap = w.cap
			repeat cap = cap * 2 until w.n + count <= cap
			local buf = wordArray(cap)
			ffi.copy(buf, w.buf, w.n * 4)
			w.buf, w.cap = buf, cap
		end
	end
	local function put(w, word)
		assert(type(word) == "number" and word % 1 == 0 and word >= 0 and word <= NONE, "NativeBoundary: bad word")
		reserve(w, 1)
		w.buf[w.n] = word
		w.n = w.n + 1
	end
	local function putNumber(w, value)
		number.number = value
		put(w, number.words[0])
		put(w, number.words[1])
	end
	local function putBytes(w, text)
		put(w, #text)
		local words = math.ceil(#text / 4)
		if words > 0 then
			reserve(w, words)
			w.buf[w.n + words - 1] = 0
			ffi.copy(w.buf + w.n, text, #text)
			w.n = w.n + words
		end
	end

	-- Packs the boundary stores with NativeStore and keeps the bytes.
	local function packStores(ctx)
		local captured
		local proxy = {
			pob_store_load = function(data, size, out)
				captured = ffi.string(data, size)
				out[0] = nil
				return 0
			end,
			pob_store_free = function() end,
		}
		local handle = require("Modules.NativeStore")(proxy).pack(ctx)
		if handle.broken then return nil, nil, handle.broken end
		return captured, handle.arena
	end

	-- Why two base passes differ, or nil
	local function unstable(a, b)
		if a.nested or b.nested then return nil end
		local d = listDiff(a.reads, b.reads, "read") or listDiff(a.enemyReads, b.enemyReads, "enemy read")
			or listDiff(a.itemReads, b.itemReads, "item read")
		if d then return d end
		local sa, sb = a.state, b.state
		for k, db in ipairs({ "player", "enemy" }) do
			local x, y = sa[db], sb[db]
			for name, rows in pairs(x.buckets) do
				local other = y.buckets[name]
				if not other or #other ~= #rows then return db .. " bucket " .. name .. " changed length" end
				for i, mod in ipairs(rows) do
					if not rawequal(mod, other[i]) and deepRow(mod) ~= deepRow(other[i]) then return db .. " bucket " .. name .. " row " .. i .. " differs" end
				end
			end
			for name in pairs(y.buckets) do
				if not x.buckets[name] then return db .. " bucket " .. name .. " appeared" end
			end
			d = mapDiff(x.conditions, y.conditions, db .. " condition") or mapDiff(x.multipliers, y.multipliers, db .. " multiplier")
			if d then return d end
		end
		return mapDiff(sa.outputs.player, sb.outputs.player, "player output") or mapDiff(sa.outputs.enemy, sb.outputs.enemy, "enemy output")
			or listDiff(sa.skills, sb.skills, "skill") or listDiff(sa.envPrint, sb.envPrint, "env")
			or (a.counterError or b.counterError)
	end

	-- Builds and attaches the PBBD buffer. a and b are the two base passes.
	function B.attach(snap, a, b)
		local sa = a.state
		local env = sa.env
		local flags = 0
		local nested = a.nested or b.nested or a.passes ~= 2 or b.passes ~= 2
		if nested then flags = flags + NESTED end
		if sa.minion then flags = flags + MINION end
		local why = not nested and unstable(a, b) or nil
		if why then flags = flags + UNSTABLE end
		-- The static list of raw reads stands in for the hook if it is valid.
		local hooked = a.hooked and b.hooked or false
		local static = a.static and b.static or false
		if not hooked and not static and os.getenv("POB_BOUNDARY_TIMING_ONLY") ~= "1" then flags = flags + UNHOOKED end

		-- Strings
		local strings, stringList, stringCount = { }, { }, 0
		local function str(text)
			local id = strings[text]
			if not id then
				id, stringCount = stringCount, stringCount + 1
				strings[text], stringList[id] = id, text
			end
			return id
		end
		-- Arena: base boundary rows, then snapshot rows
		local arenaIndex, arenaRows, arenaCount = { }, { }, 0
		local persistent, prints, tagPrints = { }, { }, { }
		local function arena(mod)
			local id = arenaIndex[mod]
			if id then return id end
			id, arenaCount = arenaCount, arenaCount + 1
			arenaIndex[mod], arenaRows[id] = id, mod
			return id
		end
		local bucketNames = sortedKeys(sa.player.buckets)
		local other = b.state.player.buckets
		for _, name in ipairs(bucketNames) do
			for i, mod in ipairs(sa.player.buckets[name]) do
				local id = arena(mod)
				local same = other[name] and rawequal(other[name][i], mod)
				if persistent[id] == nil then persistent[id] = same and true or false
				elseif not same then persistent[id] = false end
			end
		end
		for name, rows in pairs(sa.enemy.buckets) do
			for i, mod in ipairs(rows) do
				local id = arena(mod)
				local same = b.state.enemy.buckets[name] and rawequal(b.state.enemy.buckets[name][i], mod)
				if persistent[id] == nil then persistent[id] = same and true or false
				elseif not same then persistent[id] = false end
			end
		end
		local rowList = snap.rowList
		local m1Count = 0
		while rowList[m1Count] do m1Count = m1Count + 1 end
		for i = 0, m1Count - 1 do
			local id = arena(rowList[i])
			-- NativeSnapshot.lua checks node rows by identity on every candidate.
			persistent[id] = persistent[id] ~= false
		end
		-- P-a: the modifiers in the values of the player's EnemyModifier rows.
		-- applyEnemyModifiers appends the tables themselves to the enemy DB,
		-- after modLib.setSource gave them a source.
		local enemyRows = NESTED_MOD.rows(arenaRows, arenaCount)
		for _, row in ipairs(enemyRows) do
			if row.nested then
				local new = arenaIndex[row.nested] == nil
				local id = arena(row.nested)
				if new then persistent[id] = persistent[row.id] end
				row.print = snap.checks and NESTED_MOD.appliedPrint(row.nested, row.source)
			end
		end
		if snap.checks then
			for id = 0, arenaCount - 1 do
				if not persistent[id] then prints[id] = deepRow(arenaRows[id]) end
				-- A persistent row with tags is also compared in depth: identity
				-- does not show a tag edited in place.
				if persistent[id] and arenaRows[id][1] ~= nil then tagPrints[id] = deepRow(arenaRows[id]) end
			end
			-- The modifiers that applyEnemyModifiers may append are always compared
			-- in depth, as it leaves them.
			for _, row in ipairs(enemyRows) do
				if row.nested then
					local id = arenaIndex[row.nested]
					if persistent[id] then tagPrints[id] = row.print else prints[id] = row.print end
				end
			end
		end

		-- Boundary stores for the recomputed steps: synthetic actors as in NativeSnapshot.lua
		local function copyDB(state, actor)
			local db = new("ModDB"):ModDB()
			for name, rows in pairs(state.buckets) do db.mods[name] = rows end
			db.conditions, db.multipliers, db.actor = shallowCopy(state.conditions), shallowCopy(state.multipliers), actor
			return db
		end
		local player = { level = env.player.level, itemList = { }, activeSkillList = { } }
		local enemy = { level = env.enemy.level }
		player.modDB = copyDB(sa.player, player)
		enemy.modDB = copyDB(sa.enemy, enemy)
		player.enemy, enemy.enemy, player.player, enemy.player = enemy, player, player, player
		local ctx = new("ModList"):ModList()
		for i = 0, m1Count - 1 do ctx:AddMod(rowList[i]) end
		ctx.actor = player
		local storeBytes, storeArena, broken = nil, nil, nil
		if not env.modDB.parent then
			storeBytes, storeArena, broken = packStores(ctx)
		else
			broken = "player DB has a parent"
		end
		if not storeBytes then flags = flags + STORE_UNSUPPORTED end

		-- Raw reads the hook found, as name@site
		local rawSites, rawSeen = { }, { }
		for _, s in ipairs({ a, b }) do
			for _, entry in ipairs(s.rawNames) do
				local text = entry[1] .. "@" .. entry[2]
				if not rawSeen[text] then
					rawSeen[text] = true
					rawSites[#rawSites + 1] = text
				end
			end
		end
		table.sort(rawSites)
		-- Read set: first reads of both passes
		local reads, readNames, firstSite = { }, { }, { }
		for _, s in ipairs({ a, b }) do
			for _, name in ipairs(s.nameOrder) do
				if not readNames[name] and type(name) == "string" then
					readNames[name] = true
					reads[#reads + 1] = { name, s.first[name] }
					firstSite[name] = s.first[name]
				end
			end
		end
		-- A capture from the static list: every name of every raw entry is in
		-- the read set of each pass and in the packed read set. The counts go
		-- to the harness, which requires all of the list's names.
		local staticRaw = "-"
		if static then
			for i, s in ipairs({ a, b }) do
				for _, entry in ipairs(rawList) do
					if entry.class == "raw" then
						for _, name in ipairs(entry.names) do
							assert(s.first[name] and readNames[name] and s.sensitive[name],
								"NativeBoundary: static raw name " .. name .. " missing from the read set of pass " .. i)
						end
					end
				end
			end
			-- Site and name pairs each pass took from the list (the harness
			-- requires all of the list's pairs)
			staticRaw = a.staticPairs .. "/" .. b.staticPairs
		end
		-- Packed read set with order sensitivity, for the harness
		local readList = { }
		for _, name in ipairs(sortedKeys(readNames)) do
			readList[#readList + 1] = (a.sensitive[name] or b.sensitive[name]) and name .. "!" or name
		end

		-- Second-pass rows per name
		local pass2 = { }
		for _, mod in ipairs(a.pass2 or { }) do
			pass2[mod.name] = (pass2[mod.name] or 0) + 1
		end
		local appends = a.appends[env.modDB] or { }

		local w = newWriter()
		put(w, tonumber(ffi.cast("const uint32_t *", "PBBD")[0]))
		put(w, VERSION)
		put(w, 0)
		put(w, flags)
		putBytes(w, storeBytes or "")
		put(w, storeBytes and storeArena.stores.map[player.modDB] or NONE)
		-- Strings are referenced below, so collect them first.
		for code = 0, 4 do str(COUNTERS[code]) end
		for id = 0, arenaCount - 1 do str(arenaRows[id].name) end
		for _, name in ipairs(bucketNames) do str(name) end
		for _, r in ipairs(reads) do str(r[1]) str(r[2]) end
		str("base")
		str("EnemyModifier")
		for _, t in pairs(appends) do str(t[2]) end
		for _, list in ipairs({ POOL_NAMES, ATTRIBUTE_NAMES, CHARGE.names, MISC.names }) do
			for _, name in ipairs(list) do str(name) end
		end
		for _, row in ipairs(MISC.rows) do str(row.name) end
		for _, k in ipairs(KEYS) do str(k.map .. ":" .. k.name) end
		for _, name in ipairs(FINAL_NAMES) do str(name) end
		put(w, stringCount)
		for id = 0, stringCount - 1 do putBytes(w, stringList[id]) end
		put(w, arenaCount)
		for id = 0, arenaCount - 1 do
			local mod = arenaRows[id]
			put(w, storeArena and storeArena.rows.map[mod] or NONE)
			put(w, str(mod.name))
		end
		put(w, m1Count)
		for i = 0, m1Count - 1 do put(w, arenaIndex[rowList[i]]) end
		put(w, #bucketNames)
		for _, name in ipairs(bucketNames) do
			local rows = sa.player.buckets[name]
			put(w, str(name))
			put(w, storeArena and storeArena.strings.map[name] or NONE)
			local pre = a.pre and a.pre[name] or 0
			put(w, pre)
			put(w, pass2[name] or 0)
			put(w, #rows)
			for _, mod in ipairs(rows) do
				local note = appends[mod]
				put(w, arenaIndex[mod])
				put(w, note and note[1] or 0)
				put(w, str(note and note[2] or "base"))
			end
		end
		for code = 0, 4 do
			local name = COUNTERS[code]
			local row = a.counterRows and a.counterRows[code]
			put(w, str(name))
			put(w, row and 1 or 0)
			put(w, a.counterAt[name] or 0)
			putNumber(w, row and row.value or 0)
		end
		-- Steps that read each name: bit 0 the attribute step, bit 1 the pool
		-- step, bit 2 any other read, raw reads outside the adapters included.
		local sites = { }
		local function site(name, flag)
			if type(name) == "string" then sites[name] = bit.bor(sites[name] or 0, flag) end
		end
		for _, s in ipairs({ a, b }) do
			for _, entry in ipairs(s.reads) do
				local _, name, step = entry:match("^(.-)|(.-)|(.*)$")
				site(name, attributeSite(step) and 1 or poolSite(step) and 2 or enemySite(name, step) and 8 or CHARGE.site(step) and 16
					or MISC.site(step) and 32 or 4)
			end
			for _, entry in ipairs(s.rawNames) do
				if not entry[3] then site(entry[1], 4) end
			end
		end
		put(w, #reads)
		local orderFree = 0
		for _, r in ipairs(reads) do
			if not (a.sensitive[r[1]] or b.sensitive[r[1]]) then orderFree = orderFree + 1 end
			put(w, str(r[1]))
			put(w, str(r[2]))
			-- Bit 0: every read of the name in both passes is order-free
			put(w, (a.sensitive[r[1]] or b.sensitive[r[1]]) and 0 or 1)
			put(w, sites[r[1]] or 4)
		end
		put(w, #SPECIAL)
		for _, id in ipairs(SPECIAL) do put(w, id) end
		-- Nodes that grant skills: CalcSetup collects their skills in
		-- pairs(env.allocNodes) order (CS 1985).
		local skillNodes = { }
		for i = 0, #snap.nodeList do
			local node = snap.nodeList[i]
			if node then
				local grants = node.grantedSkills and #node.grantedSkills > 0
				for _, mod in ipairs(node.modList or { }) do
					if mod.name == "ExtraSkill" then grants = true end
				end
				if grants then skillNodes[#skillNodes + 1] = node.id end
			end
		end
		put(w, #skillNodes)
		for _, id in ipairs(skillNodes) do put(w, id) end

		-- Recomputed steps. Bit 0: the attribute step can be recomputed,
		-- bit 1: the pool step. Both base passes must agree.
		local recompute, why2 = 0, { }
		local function stepWhy(x, y)
			return not x and "missing" or not y and "missing2" or not x.ok and ("declined " .. tostring(x.why))
				or not y.ok and ("declined2 " .. tostring(y.why)) or nil
		end
		local whyA, whyP = stepWhy(a.attr, b.attr), stepWhy(a.pool, b.pool) or (a.pool.level ~= b.pool.level and "level" or nil)
		if not whyA then recompute = recompute + 1 else why2[#why2 + 1] = "attributes:" .. whyA end
		if not whyP then recompute = recompute + 2 else why2[#why2 + 1] = "pools:" .. whyP end
		-- Bit 2: applyEnemyModifiers
		local whyE = sa.player.parent and "player parent" or nil
		for _, s in ipairs({ a, b }) do
			local calls = { }
			for i, call in ipairs(s.enemyCalls) do calls[i] = call.step end
			local text = table.concat(calls, "+")
			if text ~= ENEMY_CALLS[1].read .. "+" .. ENEMY_CALLS[2].read then whyE = whyE or "calls " .. text end
		end
		if not whyE then recompute = recompute + 4 else why2[#why2 + 1] = "enemy:" .. whyE end
		-- Bit 3: doActorCharges. CP 1130 also asks the party.
		local whyC = env.modDB.parent and "parent"
			or env.partyMembers.modDB.mods["PartyMemberMaximumEnduranceChargesEqualToYours"] and "party" or nil
		for _, s in ipairs({ a, b }) do
			if #s.chargeCalls ~= 2 then whyC = whyC or "calls " .. #s.chargeCalls end
		end
		if not whyC then recompute = recompute + 8 else why2[#why2 + 1] = "charges:" .. whyC end
		-- Bit 4: the blocks of doActorMisc. An appended row must be what misc.rs
		-- stands for.
		local whyM = env.modDB.parent and "parent" or nil
		for _, s in ipairs({ a, b }) do
			local blocks = { }
			for i, block in ipairs(s.miscBlocks) do blocks[i] = block.name end
			local text = table.concat(blocks, "+")
			if text ~= "Chill+Freeze+Condition:CanGainRage" then whyM = whyM or "blocks " .. text end
		end
		local miscRows = { }
		for k, row in ipairs(MISC.rows) do
			for _, mod in ipairs(sa.player.buckets[row.name] or { }) do
				local line = appends[mod] and tonumber(appends[mod][2]:match("^P8@CP(%d+)$"))
				if line and row.lines[line] then
					if miscRows[k] or deepRow(mod) ~= deepRow(MISC.create(k, mod.value)) then whyM = whyM or "row " .. row.name end
					miscRows[k] = mod
				end
			end
		end
		if not whyM then recompute = recompute + 16 else why2[#why2 + 1] = "misc:" .. whyM end
		put(w, recompute)
		putNumber(w, KeywordFlag.MatchAll)
		putNumber(w, data.misc.AccuracyPerDexBase)
		putNumber(w, a.pool and a.pool.level or 0)
		putNumber(w, data.misc.LowPoolThreshold)
		-- Append sequence at the start of each step: that of the last row
		-- appended before the step (noteAppend counts from 1). A row with this
		-- sequence or a smaller one is in the step's input.
		put(w, a.attr and a.attr.seq or 0)
		put(w, a.pool and a.pool.seq or 0)
		for _, list in ipairs({ POOL_NAMES, ATTRIBUTE_NAMES }) do
			for _, name in ipairs(list) do put(w, str(name)) end
		end
		-- The bonus row the attribute step appends to Life, Accuracy and Mana
		local writtenRows, rowFound = { }, { }
		for k, name in ipairs({ "Life", "Accuracy", "Mana" }) do
			local found = NONE
			for _, mod in ipairs(sa.player.buckets[name] or { }) do
				local note = appends[mod]
				if note and attributeSite(note[2]) then
					found = found == NONE and arenaIndex[mod] or NONE - 1
				end
			end
			writtenRows[k - 1] = found < NONE - 1 and arenaRows[found] or nil
			rowFound[k - 1] = found
			put(w, found)
		end
		-- Written values with a reader outside their step
		local foreign = { }
		put(w, #KEYS)
		for _, k in ipairs(KEYS) do
			local id = k.map .. ":" .. k.name
			local readers = (a.foreign[id] or "") .. (b.foreign[id] or "")
			if readers ~= "" then foreign[id] = readers end
			put(w, str(id))
			put(w, readers ~= "" and 1 or 0)
		end
		-- Captured base values of the keys and of the three bonus rows, which
		-- Rust compares with its base results at every attach
		local valueAt = { }
		local function putValue(id, value)
			local kind = type(value) == "number" and 0 or value == false and 1 or value == true and 2 or value == nil and 3 or 4
			valueAt[id] = w.n
			put(w, kind)
			putNumber(w, kind == 0 and value or 0)
		end
		for _, k in ipairs(KEYS) do
			putValue(k.map .. ":" .. k.name, (k.map == "output" and sa.outputs.player or sa.player[k.map .. "s"])[k.name])
		end
		for k, name in ipairs({ "Life", "Accuracy", "Mana" }) do
			local found = rowFound[k - 1]
			local value
			if found == NONE - 1 then value = { } elseif found ~= NONE then value = arenaRows[found].value end
			putValue("bonus " .. name, value)
		end
		-- Names and arena rows of a step for boundary.rs step_inputs
		local function putInputs(set, names, conditions)
			local ids = { }
			put(w, #names)
			for _, name in ipairs(names) do put(w, str(name)) end
			for id = 0, arenaCount - 1 do
				if set[arenaRows[id].name] then ids[#ids + 1] = id end
			end
			put(w, #ids)
			for _, id in ipairs(ids) do
				local kind, value, mask, keywords, when = CHARGE.row(arenaRows[id], conditions, set)
				put(w, id)
				put(w, kind)
				putNumber(w, kind < SKIPPED and value or 0)
				putNumber(w, kind < SKIPPED and mask or 0)
				putNumber(w, kind < SKIPPED and keywords or 0)
				put(w, kind < SKIPPED and when or NONE)
			end
		end
		-- Arena rows of the step inputs as resources.rs PoolMod
		local inputs = { }
		for _, name in ipairs(POOL_NAMES) do inputs[name] = true end
		for _, name in ipairs(ATTRIBUTE_NAMES) do inputs[name] = false end
		-- Names only calcs.convertResources reads at CD 1533: it sums BASE rows
		-- and reads OVERRIDE and FLAG rows, so INC and MORE rows are skipped.
		local finalOnly = { }
		for _, name in ipairs(FINAL_NAMES) do
			if inputs[name] == nil then inputs[name], finalOnly[name] = true, true end
		end
		local rowData = { }
		for id = 0, arenaCount - 1 do
			local pool = inputs[arenaRows[id].name]
			if pool ~= nil then rowData[#rowData + 1] = id end
		end
		put(w, #rowData)
		for _, id in ipairs(rowData) do
			local mod = arenaRows[id]
			local kind, value, offset
			if finalOnly[mod.name] and (mod.type == "INC" or mod.type == "MORE") then
				kind = SKIPPED
			else
				kind, value, offset = poolMod(mod, inputs[mod.name])
			end
			put(w, id)
			put(w, kind)
			putNumber(w, value or 0)
			putNumber(w, kind < SKIPPED and mod.flags or 0)
			putNumber(w, kind < SKIPPED and mod.keywordFlags or 0)
			putNumber(w, offset or 0)
		end
		-- Final values: names, item amounts and the captured Lua finals
		put(w, #FINAL_NAMES)
		for _, name in ipairs(FINAL_NAMES) do put(w, str(name)) end
		for i = 1, 6 do
			for j = 1, 6 do putNumber(w, a.slots[i][j]) end
		end
		for _, name in ipairs(FINAL_OUTPUTS) do
			local value = a.output and a.output[name]
			putNumber(w, type(value) == "number" and value or 0 / 0)
		end
		-- P-a: the calls of applyEnemyModifiers, the EnemyModifier rows, what each
		-- call appended to the enemy DB and the enemy buckets of the names that
		-- the rows can append
		local enemyAppends = a.appends[env.enemyDB] or { }
		put(w, str("EnemyModifier"))
		for i, call in ipairs(ENEMY_CALLS) do
			put(w, whyE and 0 or a.enemyCalls[i].seq)
			if i == 1 then valueAt["enemy clearCache"] = w.n end
			put(w, call.clear)
		end
		put(w, #enemyRows)
		for _, row in ipairs(enemyRows) do
			local kind = (row.other or getmetatable(row.mod) ~= nil) and 2 or row.nested and 0 or 1
			put(w, row.id)
			put(w, row.mod[1] ~= nil and 1 or 0)
			put(w, kind)
			put(w, kind == 0 and arenaIndex[row.nested] or NONE)
			putNumber(w, row.mod.flags)
			putNumber(w, row.mod.keywordFlags)
		end
		for i, call in ipairs(ENEMY_CALLS) do
			local list = { }
			for mod, note in pairs(enemyAppends) do
				if note[2] == call.append then list[#list + 1] = { mod, note[1] } end
			end
			table.sort(list, function(x, y) return x[2] < y[2] end)
			put(w, #list)
			for k, e in ipairs(list) do
				put(w, assert(arenaIndex[e[1]], "NativeBoundary: an applied modifier is not in the enemy DB"))
				if i == 1 and k == 1 then valueAt["enemy append"] = w.n end
				put(w, e[2])
			end
		end
		-- Reads of the enemy DB in either pass: 1 if every one is order-free,
		-- else 2. Every raw read counts as one that depends on the order.
		local enemyRead, appendable = { }, { }
		for _, s in ipairs({ a, b }) do
			for name in pairs(s.enemyFirst) do
				enemyRead[name] = (s.enemySensitive[name] or enemyRead[name] == 2) and 2 or 1
			end
			for _, entry in ipairs(s.rawNames) do enemyRead[entry[1]] = 2 end
		end
		for _, row in ipairs(enemyRows) do
			if row.nested then appendable[row.nested.name] = true end
		end
		appendable = sortedKeys(appendable)
		local enemyReadList = { }
		put(w, #appendable)
		for _, name in ipairs(appendable) do
			if enemyRead[name] then enemyReadList[#enemyReadList + 1] = name .. "=" .. enemyRead[name] end
			local rows = sa.enemy.buckets[name] or { }
			put(w, str(name))
			put(w, enemyRead[name] or 0)
			put(w, #rows)
			for _, mod in ipairs(rows) do
				put(w, arenaIndex[mod])
				put(w, enemyAppends[mod] and enemyAppends[mod][1] or 0)
			end
		end
		-- P-a: doActorCharges
		-- Conditions that are true at the start of every call of a step
		local function always(list)
			local out = shallowCopy(list[1] or { })
			for k in pairs(out) do
				for _, conditions in ipairs(list) do out[k] = out[k] and conditions[k] end
			end
			return out
		end
		local states = { }
		for _, s in ipairs({ a, b }) do
			for _, call in ipairs(s.chargeCalls) do states[#states + 1] = call.conditions end
		end
		for i = 1, 2 do put(w, whyC and 0 or a.chargeCalls[i].seq) end
		putInputs(CHARGE.set, CHARGE.names, always(states))
		for i, k in ipairs(CHARGE.keys) do
			local first = a.chargeCalls[2]
			putValue("first " .. k.map .. ":" .. k.name, first and first.values[i][1])
		end
		-- P-a: the blocks of doActorMisc
		put(w, whyM and 0 or a.miscBlocks[1].seq)
		putInputs(MISC.set, MISC.names, always({ a.miscConditions, b.miscConditions }))
		for i = 1, 3 do put(w, whyM and 0 or a.miscBlocks[i].seq) end
		putNumber(w, data.nonDamagingAilment.Chill.default)
		putNumber(w, data.nonDamagingAilment.Chill.max)
		putNumber(w, data.gameConstants.BaseRageLossDelayMs)
		putNumber(w, data.gameConstants.BaseRageLossPerMinute)
		for k, row in ipairs(MISC.rows) do
			put(w, str(row.name))
			put(w, miscRows[k] and arenaIndex[miscRows[k]] or NONE)
			putValue("row " .. k, miscRows[k] and miscRows[k].value)
		end
		w.buf[2] = w.n * 4
		assert(stringCount == #sortedKeys(strings), "NativeBoundary: strings added after the table")

		local reason, reasonLen = ffi.new("const char *[1]"), ffi.new("size_t[1]")
		local stepFlags, text = ffi.new("uint32_t[1]"), ffi.new("uint8_t[4096]")
		local function attachWords(buf)
			if lib.pob_snapshot_attach_boundary(snap.handle, ffi.cast("const uint8_t *", buf), w.n * 4, reason, reasonLen) ~= 0 then
				error("NativeBoundary: " .. ffi.string(reason[0], reasonLen[0]), 0)
			end
			local len = tonumber(lib.pob_boundary_recompute(snap.handle, stepFlags, text, 4096))
			return tonumber(stepFlags[0]), ffi.string(text, math.min(len, 4096))
		end
		-- Self-test of the base check: one wrong captured value per case must
		-- switch its step off with that value as the reason. Only steps the
		-- real buffer keeps on are tested (Rust can switch a step off for a
		-- row it does not model); the harness checks the count. The real
		-- buffer is attached last.
		local baseTests = 0
		local realSteps = attachWords(w.buf)
		for _, case in ipairs({ { "output:Str", 1, "attributes" }, { "condition:DexHigherThanInt", 1, "attributes" },
				{ "bonus Life", 1, "attributes" }, { "output:Life", 2, "pools" },
				{ "enemy clearCache", 4, "enemy", "clearCache" }, { "enemy append", 4, "enemy", "call 1 is interrupted" },
				{ "output:FrenzyChargesDuration", 8, "charges", "base output:FrenzyChargesDuration of call 2" },
				{ "multiplier:SpiritCharge", 8, "charges", "base multiplier:SpiritCharge of call 2" },
				{ "first output:PowerChargesMax", 8, "charges", "base output:PowerChargesMax of call 1" },
				{ "output:Rage", 16, "misc", "base output:Rage" }, { "row 1", 16, "misc", "base row 0 ActionSpeed" } }) do
			local at, step, label, expected = valueAt[case[1]], case[2], case[3], case[4]
			if snap.checks and at and bit.band(recompute, step) ~= 0 and bit.band(realSteps, step) ~= 0 then
				local copy = wordArray(w.n)
				ffi.copy(copy, w.buf, w.n * 4)
				if case[1] == "enemy clearCache" then
					copy[at] = 1 - copy[at]
				elseif case[1] == "enemy append" then
					copy[at] = copy[at] + 1
				elseif copy[at] == 0 then
					number.words[0], number.words[1] = copy[at + 1], copy[at + 2]
					number.number = number.number + 1
					copy[at + 1], copy[at + 2] = number.words[0], number.words[1]
				elseif copy[at] == 1 or copy[at] == 2 then
					copy[at] = 3 - copy[at]
				else
					copy[at] = 0
				end
				local got, off = attachWords(copy)
				assert(bit.band(got, step) == 0 and off:find(label .. ":" .. (expected or "base " .. case[1]), 1, true),
					"NativeBoundary base-check self-test: " .. case[1] .. " gave " .. off)
				baseTests = baseTests + 1
			end
		end
		if snap.checks then
			attachWords(w.buf)
			-- The shadow compares every incremental delta with the full regroup.
			assert(lib.pob_boundary_cross_check(snap.handle, 1) == 0)
		end
		-- Steps Rust switched off at load: a base input it does not model, or
		-- a base result that differs from the captured Lua value ("base")
		local len = tonumber(lib.pob_boundary_recompute(snap.handle, stepFlags, text, 4096))
		local rustOff = ffi.string(text, math.min(len, 4096))
		if rustOff ~= "" then why2[#why2 + 1] = rustOff end
		recompute = tonumber(stepFlags[0])
		local bound = {
			flags = flags, unstable = why, storeBroken = broken, state = sa, reads = a.reads, enemyReads = a.enemyReads, itemReads = a.itemReads, stringList = stringList,
			arenaRows = arenaRows, arenaCount = arenaCount, persistent = persistent, prints = prints, tagPrints = tagPrints, firstSite = firstSite,
			readCount = #reads, orderFree = orderFree, result = ffi.new("PobBoundaryResult"), skillNodes = #skillNodes, raw = rawSites,
			hookCalls = a.hookCalls + b.hookCalls, emptyBuckets = #sortedKeys(sa.player.empty) + #sortedKeys(sa.enemy.empty),
			enemyReadList = enemyReadList, recompute = recompute, recomputeOff = table.concat(why2, ","), writtenRows = writtenRows, foreign = foreign,
			hooked = hooked, static = static, staticRaw = staticRaw, readList = readList, captureMs = (a.captureSeconds + b.captureSeconds) * 1000,
		}
		snap.boundary = bound
		if not snap.checks then return bound end
		B.selfTest(bound)
		bound.kindTests = B.kindTest(attributes)
		bound.trapTests = B.trapTest()
		bound.roundTests = B.roundTest()
		bound.baseTests = baseTests
		bound.tagReadTests = B.tagReadTest()
		return bound
	end

	---------------------------------------------------------------------------
	-- Candidates

	local function expectedBuckets(bound, state, result)
		local expected = { }
		local function entry(id)
			return { row = bound.arenaRows[id], persistent = bound.persistent[id], print = bound.prints[id], tagPrint = bound.tagPrints[id] }
		end
		for name, rows in pairs(state.player.buckets) do
			local list = { }
			for i, mod in ipairs(rows) do
				local id = assert(bound.arenaIndexOf and bound.arenaIndexOf[mod])
				list[i] = entry(id)
			end
			expected[name] = list
		end
		local enemy = { }
		for name, rows in pairs(state.enemy.buckets) do
			local list = { }
			for i, mod in ipairs(rows) do
				local id = bound.arenaIndexOf[mod]
				list[i] = { row = mod, persistent = bound.persistent[id], print = deepRow(mod), tagPrint = bound.tagPrints[id] }
			end
			enemy[name] = list
		end
		if result then
			for _, bucket in ipairs(result.buckets) do
				local list = { }
				for i, id in ipairs(bucket.rows) do
					if id >= bound.arenaCount + 5 then
						local k = id - bound.arenaCount - 5
						local value = assert(result.fresh[k], "NativeBoundary: fresh row without a value")
						local row
						if k >= 3 then
							row = MISC.create(k - 2, value)
						else
							row = shallowCopy(assert(bound.writtenRows[k], "NativeBoundary: fresh bonus row without a base row"))
							row.value = value
						end
						list[i] = { persistent = false, print = deepRow(row) }
					elseif id >= bound.arenaCount then
						local code = id - bound.arenaCount
						local value = assert(result.counters[code], "NativeBoundary: fresh counter row without a value")
						list[i] = { persistent = false, print = deepRow(modLib.createMod(COUNTERS[code], "BASE", value)) }
					else
						list[i] = entry(id)
					end
				end
				expected[bucket.name] = #list > 0 and list or nil
			end
			for _, bucket in ipairs(result.enemyBuckets) do
				local list = { }
				for i, id in ipairs(bucket.rows) do list[i] = entry(id) end
				enemy[bucket.name] = #list > 0 and list or nil
			end
		end
		return expected, enemy
	end

	-- Self-test of the written-value trap: a read outside the step is foreign,
	-- a read in it is not, writes go through, and untrap restores the table.
	function B.trapTest()
		local tested = 0
		for _, own in ipairs({ false, true }) do
			local s = { traps = { }, trapState = { }, foreign = { } }
			local t = { Str = 1, Other = 2 }
			trapKeys(s, t, { "Str" }, function() return own end, "output")
			assert(rawget(t, "Str") == nil and t.Str == 1 and t.Other == 2, "NativeBoundary trap self-test: read")
			t.Str = 3
			assert(rawget(t, "Str") == nil and t.Str == 3, "NativeBoundary trap self-test: write")
			untrap(s)
			assert(getmetatable(t) == nil and rawget(t, "Str") == 3, "NativeBoundary trap self-test: restore")
			assert((s.foreign["output:Str"] ~= nil) == not own, "NativeBoundary trap self-test: foreign reader")
			tested = tested + 1
		end
		return tested
	end

	-- The attribute kernel against the Lua attribute code: Str of each case
	-- from resources.rs, as the native adapter calls it, must equal
	-- m_max(round(calcLib.val(modDB, "Str")), 0) bit for bit. The cases
	-- include sums at x.5, just below x.5, negative and fractional INC and
	-- MORE, and a MORE product that rounds to two decimals. Each of floor,
	-- ceil and truncation must differ from round on some case.
	local ROUND_CASES = {
		{ { "BASE", 10 }, { "INC", 5 } },
		{ { "BASE", 10 }, { "INC", 4.9 } },
		{ { "BASE", 33 }, { "INC", -50 } },
		{ { "BASE", 7 }, { "MORE", 50 } },
		{ { "BASE", 21 }, { "INC", 2.5 }, { "MORE", -25 } },
		{ { "BASE", 3 }, { "INC", -150 } },
		{ { "BASE", 200 }, { "MORE", 0.4 } },
		{ { "BASE", 100 }, { "MORE", 12.5 }, { "MORE", 12.5 } },
		{ { "BASE", 1 }, { "INC", 1149 } },
		{ { "BASE", 5 }, { "BASE", 0.5 }, { "INC", 0 } },
	}
	function B.roundTest()
		local KINDS = { BASE = 0, INC = 1, MORE = 2 }
		local rows = ffi.new("PobPoolMod[8]")
		local batch = ffi.new("PobAttributeBatch")
		local caught = { floor = false, ceil = false, trunc = false }
		local tested = 0
		for i, case in ipairs(ROUND_CASES) do
			local store = new("ModDB"):ModDB()
			store.actor = { }
			for j, r in ipairs(case) do
				store:AddMod(modLib.createMod("Str", r[1], r[2], "NativeBoundary:Round"))
				local row = rows[j - 1]
				row.value, row.flags, row.keywords, row.offset, row.kind = r[2], 0, 0, 0, KINDS[r[1]]
			end
			for k = 0, 14 do batch.ends[k] = #case end
			lib.pob_actor_attributes(rows, batch, KeywordFlag.MatchAll, data.misc.AccuracyPerDexBase)
			local x = calcLib.val(store, "Str")
			local lua = math.max(round(x), 0)
			assert(bits(batch.stats[0]) == bits(lua), "NativeBoundary round self-test: case " .. i .. " kernel " .. tostring(batch.stats[0]) .. " Lua " .. tostring(lua))
			caught.floor = caught.floor or math.max(math.floor(x), 0) ~= lua
			caught.ceil = caught.ceil or math.max(math.ceil(x), 0) ~= lua
			caught.trunc = caught.trunc or math.max(x < 0 and math.ceil(x) or math.floor(x), 0) ~= lua
			tested = tested + 1
		end
		assert(caught.floor and caught.ceil and caught.trunc, "NativeBoundary round self-test: the cases do not separate round from floor, ceil and truncation")
		return tested
	end

	-- Comparator self-test on the base boundary: each perturbation must be found.
	-- Reader-kind self-test. Each counterexample really depends on the order:
	-- running it on every order of its rows gives more than one result or
	-- read sequence. Its classifier must refuse it. Each accepted example
	-- gives the same result and reads in every order. Loosening any classifier
	-- therefore fails here.
	function B.kindTest(attributes)
		local NAME = "NativeBoundary:Kind"
		-- Single-name queries whose names the test logs, by argument position
		local LOGGED = { SumInternal = 7, MoreInternal = 6, FlagInternal = 6, OverrideInternal = 6, HasModInternal = 5 }
		local function db(rows, order, log)
			local store = new("ModDB"):ModDB()
			store.actor = { }
			for _, i in ipairs(order) do
				local row = rows[i]
				local mod = modLib.createMod(row.name or NAME, row.type, row.value, row.source)
				if row.source == nil then mod.source = nil end
				if row.tag then mod[1] = row.tag end
				store:AddMod(mod)
			end
			for method, pos in pairs(LOGGED) do
				local orig = common.classes.ModDB[method]
				store[method] = function(self, ...)
					log[#log + 1] = method .. ":" .. tostring((select(pos, ...)))
					return orig(self, ...)
				end
			end
			return store
		end
		local function permutations(n)
			local out, order = { }, { }
			local function walk(k)
				if k > n then out[#out + 1] = { unpack(order) } return end
				for i = 1, n do
					local used = false
					for j = 1, k - 1 do used = used or order[j] == i end
					if not used then order[k] = i walk(k + 1) end
				end
			end
			walk(1)
			return out
		end
		local function key(value)
			return type(value) == "number" and bits(value) or tostring(value)
		end
		-- The attribute step: the native adapter, or where it declines the Lua
		-- attributes from calcLib.val (CalcPerform calculateAttributes)
		local function attributeStep(store)
			local output, conditions = { }, { }
			local served = attributes(store, output, nil, conditions)
			if not served then
				for _ = 1, 2 do
					for _, stat in ipairs({ "Str", "Dex", "Int" }) do
						output[stat] = math.max(round(calcLib.val(store, stat)), 0)
					end
				end
			end
			local parts = { tostring(served) }
			for _, k in ipairs({ "Str", "Dex", "Int", "Devotion", "Tribute", "TotalAttr", "LowestAttribute" }) do
				parts[#parts + 1] = key(output[k])
			end
			for _, k in ipairs(sortedKeys(conditions)) do parts[#parts + 1] = k .. "=" .. tostring(conditions[k]) end
			for _, k in ipairs({ "Life", "Accuracy", "Mana" }) do
				for _, mod in ipairs(store.mods[k] or { }) do parts[#parts + 1] = k .. key(mod.value) end
			end
			return table.concat(parts, ",")
		end
		local nativeAttributes = attributes(db({ }, { }, { }), { }, nil, { }) and true
		local function classified(case, store)
			local names = { }
			for _, row in ipairs(case.rows) do names[row.name or NAME] = true end
			names = sortedKeys(names)
			if case.kind == "attribute" then
				for _, name in ipairs(names) do
					if not attributeRows(store.mods[name]) then return false end
				end
				return true
			end
			return sourced(store, { NAME }, case.source) and KINDS[case.kind](store, { NAME }, NAME)
		end
		local cfg = function(case) return case.source and { source = case.source } or nil end
		local QUERIES = {
			sum = function(store, case) return store:Sum("BASE", cfg(case), NAME) end,
			more = function(store, case) return store:More(cfg(case), NAME) end,
			override = function(store, case) return store:Override(cfg(case), NAME) end,
			flag = function(store, case) return store:Flag(cfg(case), NAME) end,
			has = function(store, case) return store:HasMod("BASE", cfg(case), NAME) end,
			attribute = attributeStep,
		}
		local condA, condB = { type = "Condition", var = "KindTestA" }, { type = "Condition", var = "KindTestB" }
		local B_ = function(value, extra)
			local row = { type = "BASE", value = value }
			for k, v in pairs(extra or { }) do row[k] = v end
			return row
		end
		local cases = {
			{ kind = "sum", free = false, rows = { B_(0.1), B_(0.2), B_(0.3) } },
			{ kind = "sum", free = false, rows = { B_(2 ^ 53 - 2), B_(3), B_(-3) } },
			{ kind = "sum", free = false, rows = { B_(1, { tag = condA }), B_(2, { tag = condB }) } },
			{ kind = "sum", free = true, rows = { B_(7), B_(-0.0), B_(-7), { type = "INC", value = 30 } } },
			{ kind = "more", free = false, rows = { { type = "MORE", value = 2 }, { type = "MORE", value = 25 }, { type = "MORE", value = 40 } } },
			{ kind = "more", free = true, rows = { { type = "MORE", value = 15 }, B_(3), { type = "INC", value = 0.5 } } },
			{ kind = "override", free = false, rows = { { type = "OVERRIDE", value = 2 }, { type = "OVERRIDE", value = 25 } } },
			{ kind = "override", free = false, rows = { { type = "OVERRIDE", value = 2 }, { type = "OVERRIDE", value = 2, tag = condA } } },
			{ kind = "override", free = true, rows = { { type = "OVERRIDE", value = 15 }, B_(3), { type = "INC", value = 0.5 } } },
			{ kind = "override", free = true, rows = { B_(3), { type = "INC", value = 0.5 } } },
			-- The untagged row returns first in one order; in the other the tag
			-- is evaluated first and reads Condition:KindTestA.
			{ kind = "flag", free = false, rows = { { type = "FLAG", value = true }, { type = "FLAG", value = true, tag = condA } } },
			{ kind = "flag", free = false, conservative = true, rows = { { type = "FLAG", value = false }, { type = "FLAG", value = true }, B_(0.1, { tag = condA }) } },
			{ kind = "flag", free = true, rows = { { type = "FLAG", value = false }, { type = "FLAG", value = true }, B_(0.1) } },
			-- A row without a source raises under a source filter, unless a
			-- matching row returns first.
			{ kind = "has", free = false, source = "Tree", rows = { B_(1, { source = "Tree:1" }), B_(2) } },
			{ kind = "flag", free = false, source = "Tree", rows = { { type = "FLAG", value = true, source = "Tree:1" }, { type = "FLAG", value = true } } },
			-- Order-free in fact, but refused: no kind is order-free over a
			-- tagged row (conservative).
			{ kind = "has", free = false, conservative = true, rows = { B_(0.1, { tag = condA }), B_(0.2, { tag = condB }), { type = "MORE", value = 5 } } },
			{ kind = "more", free = false, conservative = true, rows = { { type = "MORE", value = 15, tag = condA }, B_(3), { type = "INC", value = 0.5 } } },
			{ kind = "has", free = true, rows = { B_(0.1), B_(0.2), { type = "MORE", value = 5 } } },
			{ kind = "has", free = true, source = "Tree", rows = { B_(1, { source = "Tree:1" }), B_(2, { source = "Item:2" }) } },
			-- The attribute step
			{ kind = "attribute", free = false, rows = { B_(10, { name = "Str", tag = condA }), B_(5, { name = "Str", tag = condB }) } },
			{ kind = "attribute", free = false, native = true, rows = { B_(0.1, { name = "Devotion" }), B_(0.2, { name = "Devotion" }), B_(0.3, { name = "Devotion" }) } },
			{ kind = "attribute", free = false, native = true, rows = { B_(100, { name = "Str" }), { name = "Str", type = "MORE", value = 2 },
				{ name = "Str", type = "MORE", value = 25 }, { name = "Str", type = "MORE", value = 40 } } },
			{ kind = "attribute", free = false, native = true, rows = { B_(10, { name = "Dex" }), { name = "DexAccBonusOverride", type = "OVERRIDE", value = 3 },
				{ name = "DexAccBonusOverride", type = "OVERRIDE", value = 5 } } },
			{ kind = "attribute", free = true, rows = { B_(7, { name = "Str" }), B_(-3, { name = "Str" }), { name = "Str", type = "INC", value = 30 },
				{ name = "NoIntBonusToMana", type = "FLAG", value = true }, B_(1, { name = "Dex" }) } },
		}
		local tested = 0
		for _, case in ipairs(cases) do
			local label = "NativeBoundary kind self-test: " .. case.kind .. " case " .. tested + 1
			local orders = permutations(#case.rows)
			local results = { }
			for _, order in ipairs(orders) do
				local log = { }
				local store = db(case.rows, order, log)
				local ok, value = pcall(QUERIES[case.kind], store, case)
				results[(ok and key(value) or "error") .. "|" .. table.concat(log, ",")] = true
			end
			local distinct = #sortedKeys(results)
			assert(classified(case, db(case.rows, orders[1], { })) == case.free, label .. " classified wrongly")
			-- The adapter cases depend on the order only when the adapter serves
			if case.conservative then
				assert(distinct == 1, label .. " is not order-free")
			elseif not case.native or nativeAttributes then
				assert((distinct == 1) == case.free, label .. " does not show its order dependence")
			end
			tested = tested + 1
		end
		return tested
	end

	function B.selfTest(bound)
		local state = bound.state
		local env = state.env
		bound.arenaIndexOf = { }
		for id = 0, bound.arenaCount - 1 do bound.arenaIndexOf[bound.arenaRows[id]] = id end
		local player, enemy = expectedBuckets(bound, state, nil)
		-- A boundary built from itself matches.
		local function fake(mutate)
			local db = { mods = { }, conditions = shallowCopy(state.player.conditions), multipliers = shallowCopy(state.player.multipliers), parent = state.player.parent }
			for name, rows in pairs(state.player.buckets) do db.mods[name] = shallowCopy(rows) end
			for name in pairs(state.player.empty) do db.mods[name] = { } end
			local edb = { mods = { }, conditions = shallowCopy(state.enemy.conditions), multipliers = shallowCopy(state.enemy.multipliers), parent = state.enemy.parent }
			for name, rows in pairs(state.enemy.buckets) do edb.mods[name] = shallowCopy(rows) end
			for name in pairs(state.enemy.empty) do edb.mods[name] = { } end
			local view = setmetatable({ modDB = db, enemyDB = edb,
				player = setmetatable({ output = shallowCopy(state.outputs.player) }, { __index = env.player }),
				enemy = setmetatable({ output = shallowCopy(state.outputs.enemy) }, { __index = env.enemy }) }, { __index = env })
			local now = { env = view, skills = shallowCopy(state.skills), envPrint = shallowCopy(state.envPrint),
				reads = shallowCopy(bound.reads), enemyReads = shallowCopy(bound.enemyReads), itemReads = shallowCopy(bound.itemReads) }
			if mutate then mutate(view, now) end
			return now
		end
		local function diff(now)
			return stateDiff(now, bound, player, enemy, { })
		end
		assert(not diff(fake()), "NativeBoundary self-test: the base boundary does not match itself: " .. tostring(diff(fake())))
		-- One change for every comparison of stateDiff, found by that comparison
		local extra, compared = "NativeBoundary:SelfTest", 0
		for case, mutate in pairs({
			["minion appeared"] = function(view) view.minion = not state.minion and { } or nil end,
			["parent DB changed"] = function(view) view.modDB.parent = { } end,
			["parent DB changed (enemy)"] = function(view) view.enemyDB.parent = { } end,
			["player empty bucket"] = function(view) view.modDB.mods[extra] = { } end,
			["enemy empty bucket"] = function(view) view.enemyDB.mods[extra] = { } end,
			["player bucket"] = function(view) view.modDB.mods[extra] = { { name = extra } } end,
			["enemy bucket"] = function(view) view.enemyDB.mods[extra] = { { name = extra } } end,
			["player condition"] = function(view) view.modDB.conditions[extra] = false end,
			["player multiplier"] = function(view) view.modDB.multipliers[extra] = 0 end,
			["enemy condition"] = function(view) view.enemyDB.conditions[extra] = false end,
			["enemy multiplier"] = function(view) view.enemyDB.multipliers[extra] = 0 end,
			["player output"] = function(view) view.player.output[extra] = 0 end,
			["enemy output"] = function(view) view.enemy.output[extra] = 0 end,
			["skill"] = function(_, now) table.insert(now.skills, extra) end,
			["env"] = function(_, now) table.insert(now.envPrint, extra) end,
			["read"] = function(_, now) table.insert(now.reads, extra) end,
			["enemy read"] = function(_, now) table.insert(now.enemyReads, extra) end,
			["item read"] = function(_, now) table.insert(now.itemReads, extra) end,
		}) do
			local what = case:gsub(" %(enemy%)", "")
			if what ~= "minion appeared" or not state.minion then
				local found = diff(fake(mutate))
				assert(found and found:sub(1, #what) == what, "NativeBoundary self-test: change of " .. what .. " not found: " .. tostring(found))
			end
			compared = compared + 1
		end
		bound.compareTests = compared
		-- One entry of a list in a tag of a row, and of a row in a row's value
		local function tagged(var, inValue)
			local mod = { name = extra, { type = "Condition", varList = { "A", var } } }
			return deepRow(inValue and { name = extra, value = { mod = mod } } or mod)
		end
		assert(tagged("B") ~= tagged("C") and tagged("B", true) ~= tagged("C", true), "NativeBoundary self-test: changed list of a tag not found")
		local tested = 0
		-- One field of a nested tag table edited in place in a persistent row:
		-- the same modifier table, so only the depth comparison sees it.
		local tagged
		for name, rows in pairs(player) do
			for _, e in ipairs(rows) do
				if e.persistent and e.tagPrint and type(e.row[1]) == "table" then tagged = tagged or e.row end
			end
		end
		if tagged then
			local tag = tagged[#tagged]
			local saved = rawget(tag, "nativeBoundarySelfTest")
			tag.nativeBoundarySelfTest = (saved or 0) + 1
			local ok, found = pcall(diff, fake())
			tag.nativeBoundarySelfTest = saved
			assert(ok and found and found:find("tags differ", 1, true), "NativeBoundary self-test: altered tag field not found")
			assert(not diff(fake()), "NativeBoundary self-test: tag restore")
			tested = tested + 1
			bound.tagSelfTest = true
		end
		-- An empty bucket where the base has none
		assert(diff(fake(function(view) view.modDB.mods["NativeBoundary:SelfTest"] = { } end)),
			"NativeBoundary self-test: empty bucket not found")
		tested = tested + 1
		-- Flip the sign of a zero output
		for k, v in pairs(state.outputs.player) do
			if v == 0 then
				assert(diff(fake(function(view) view.player.output[k] = -v end)), "NativeBoundary self-test: -0 not found")
				tested = tested + 1
				break
			end
		end
		-- false into nil
		for k, v in pairs(state.player.conditions) do
			if v == false then
				assert(diff(fake(function(view) view.modDB.conditions[k] = nil end)), "NativeBoundary self-test: false into nil not found")
				tested = tested + 1
				break
			end
		end
		for k, v in pairs(state.outputs.player) do
			if v == false then
				assert(diff(fake(function(view) view.player.output[k] = nil end)), "NativeBoundary self-test: output false into nil not found")
				tested = tested + 1
				break
			end
		end
		-- Swap two different rows, once among persistent and once among fresh rows
		for _, wanted in ipairs({ true, false }) do
			-- Without tags, which a persistent row is also compared by
			for _, name in ipairs(sortedKeys(state.player.buckets)) do
				local rows, e = state.player.buckets[name], player[name]
				if #rows >= 2 and e[1].persistent == wanted and e[2].persistent == wanted
					and rows[1][1] == nil and rows[2][1] == nil and not rawequal(rows[1], rows[2]) and (wanted or deepRow(rows[1]) ~= deepRow(rows[2])) then
					assert(diff(fake(function(view)
						local b = view.modDB.mods[name]
						b[1], b[2] = b[2], b[1]
					end)), "NativeBoundary self-test: swapped rows not found")
					tested = tested + 1
					break
				end
			end
		end
		bound.selfTests = tested
		-- With other branches in the blocks of doActorMisc only a read there of
		-- one of their names may differ
		local inside, outside = "F|" .. MISC.names[1] .. "|P8@CP1031", "F|" .. MISC.names[1] .. "|P8@CP1088"
		assert(not MISC.readDiff({ inside, outside }, { outside }, true) and MISC.readDiff({ inside, outside }, { outside })
			and MISC.readDiff({ inside }, { outside }, true) and MISC.readDiff({ "F|NativeBoundary|P8@CP1031", outside }, { outside }, true),
			"NativeBoundary self-test: other read not found")
		-- A dropped, a swapped and a foreign row in the enemy DB
		local enemyTests = 0
		for name, rows in pairs(state.enemy.buckets) do
			if #rows >= 2 and deepRow(rows[1]) ~= deepRow(rows[2]) then
				for _, mutate in ipairs({
					function(b) table.remove(b) end,
					function(b) b[1], b[2] = b[2], b[1] end,
					function(b) b[#b + 1] = b[1] end,
				}) do
					assert(diff(fake(function(view) mutate(view.enemyDB.mods[name]) end)), "NativeBoundary self-test: changed enemy rows not found")
					enemyTests = enemyTests + 1
				end
				break
			end
		end
		-- An applied modifier takes the row's source, also in a modifier that it
		-- holds, and the tables of the rows stay as they are.
		local inner = { name = extra, source = "Inner" }
		local nested = { name = extra, value = { mod = inner } }
		local applied = { name = extra, value = { mod = { name = extra, source = "Row" } }, source = "Row" }
		assert(NESTED_MOD.appliedPrint(nested, "Row") == deepRow(applied) and nested.source == nil and inner.source == "Inner",
			"NativeBoundary self-test: source of an applied modifier")
		-- Every row of a modifier with two sources, and no other row
		local mods = { }
		for i, source in ipairs({ "X", "Y", "X", "X", "X", "X" }) do mods[i - 1] = { name = "EnemyModifier", source = source, value = { mod = i < 5 and nested or inner } } end
		local rows = NESTED_MOD.rows(mods, 6)
		assert(rows[1].other and rows[2].other and rows[3].other and rows[4].other and not rows[5].other and not rows[6].other,
			"NativeBoundary self-test: rows that share a modifier with two sources")
		bound.enemyTests = enemyTests + 2
	end

	local function decode(bound, r)
		local strings = bound.stringList
		local out = { reason = r.reason, step = r.step ~= NONE and strings[r.step] or "-", name = r.name ~= NONE and strings[r.name] or "-",
			message = r.messageLen > 0 and ffi.string(r.message, r.messageLen) or "" }
		if r.reason == 0 then
			out.buckets = { }
			for i = 0, tonumber(r.bucketsLen) - 1 do
				local name, offset, len = r.buckets[3 * i], r.buckets[3 * i + 1], r.buckets[3 * i + 2]
				local rows = { }
				for j = 0, len - 1 do rows[j + 1] = r.rows[offset + j] end
				out.buckets[#out.buckets + 1] = { name = strings[name], rows = rows }
			end
			out.enemyBuckets = { }
			for i = 0, tonumber(r.enemyBucketsLen) - 1 do
				local name, offset, len = r.enemyBuckets[3 * i], r.enemyBuckets[3 * i + 1], r.enemyBuckets[3 * i + 2]
				local rows = { }
				for j = 0, len - 1 do rows[j + 1] = r.enemyRows[offset + j] end
				out.enemyBuckets[i + 1] = { name = strings[name], rows = rows }
			end
			out.counters = { }
			for i = 0, tonumber(r.countersLen) - 1 do out.counters[r.counters[i].code] = r.counters[i].value end
			out.branched = r.branched ~= 0
			-- Written values of recomputed steps, and fresh rows
			out.values, out.fresh = { }, { }
			local unchanged = #out.enemyBuckets > 0 and 0x7E or 0x7F
			for i = 0, tonumber(r.valuesLen) - 1 do
				local v = r.values[i]
				local value = v.kind == 2
				if v.kind == 0 then value = v.value elseif v.kind == 3 then value = nil end
				assert(v.kind <= 3, "NativeBoundary: bad value kind")
				if v.key >= 100 then
					out.fresh[v.key - 100] = value
				else
					local k = assert(KEYS[v.key + 1], "NativeBoundary: unknown value key")
					out.values[#out.values + 1] = { key = k, value = value }
					unchanged = bit.band(unchanged, bit.bnot(k.map == "condition" and 2 or k.map == "multiplier" and 4 or 32))
				end
			end
			assert(tonumber(r.unchanged) == unchanged, "NativeBoundary: accepted candidate changes a fixed part")
		end
		return out
	end
	local function key(out)
		local reason = REASONS[out.reason] or tostring(out.reason)
		if out.message ~= "" and (reason == "granted_skill" or reason == "read_name" or reason == "recompute") then reason = reason .. "." .. out.message end
		return reason .. ":" .. out.step .. ":" .. out.name
	end

	local function fnv(text)
		local h = bit.tobit(2166136261)
		for i = 1, #text do h = bit.tobit(bit.bxor(h, text:byte(i)) * 16777619) end
		return h % 2 ^ 32
	end
	-- A candidate by content: its set and sorted node IDs
	local function candidateText(set, ids)
		local sortedIds = { }
		for i, id in ipairs(ids) do sortedIds[i] = tonumber(id) or id end
		table.sort(sortedIds, function(x, y) return tostring(x) < tostring(y) end)
		return set .. ":" .. table.concat(sortedIds, ",")
	end
	local stats
	-- One record per candidate. A candidate seen twice keeps both outcomes.
	local function recordCandidate(idText, value)
		stats.records = stats.records or { }
		local old = stats.records[idText]
		stats.records[idText] = (old and old ~= value) and (old .. "&" .. value) or value
	end
	local function newStats()
		return { candidates = 0, served = 0, compared = 0, mismatches = 0, spliced = 0, counterSplices = 0, enemyStep = 0, enemyChanged = 0, chargeStep = 0, chargeChanged = 0, miscStep = 0, miscChanged = 0, branched = 0, accuracy = 0, histogram = { }, sets = { }, snapshots = 0,
			blockSets = { }, blockPairs = { }, tagged = { }, initPairs = { }, stateNames = { } }
	end
	stats = newStats()
	B.stats = stats

	function B.evaluate(snap, ids)
		local bound = snap.boundary
		local buf = ffi.new("int32_t[?]", math.max(#ids, 1), ids)
		local code = lib.pob_snapshot_boundary(snap.handle, buf, #ids, bound.result)
		if code ~= 0 then
			error("NativeBoundary: " .. ffi.string(bound.result.message, bound.result.messageLen), 0)
		end
		return decode(bound, bound.result)
	end

	-- For NativeRanking.lua: the final Life, Mana, Str, Dex, Int and
	-- TotalAttr of the candidate in buf (n IDs, NativeSnapshot encoding) as a
	-- double[6] that the next call reuses, or nil and why Rust refuses it.
	local finalOut, finalName = ffi.new("double[6]"), ffi.new("uint32_t[1]")
	local FINAL_REFUSALS = { "final_off", "final_row", "final_steps" }
	function B.final(snap, buf, n)
		local bound = snap.boundary
		local result = bound.result
		if lib.pob_snapshot_boundary(snap.handle, buf, n, result) ~= 0 then
			error("NativeBoundary: " .. ffi.string(result.message, result.messageLen), 0)
		end
		if result.reason ~= 0 then return nil, REASONS[result.reason] or tostring(result.reason) end
		local code = lib.pob_boundary_final(snap.handle, finalOut, finalName)
		if code ~= 0 then
			local name = finalName[0] ~= NONE and bound.stringList[finalName[0]]
			return nil, (FINAL_REFUSALS[code] or tostring(code)) .. (name and (" " .. name) or "")
		end
		return finalOut
	end
	-- The text of a refusal, for NativeChain.lua
	function B.reason(code)
		return REASONS[code] or tostring(code)
	end
	-- Why Rust serves no final value for this snapshot, or nil
	function B.finalOff(snap)
		local text = ffi.new("uint8_t[512]")
		local len = tonumber(lib.pob_boundary_final_off(snap.handle, text, 512))
		return len > 0 and ffi.string(text, math.min(len, 512)) or nil
	end

	-- Called by NativeSnapshot around every shadowed candidate
	function B.before(snap, ids)
		local bound = snap.boundary
		local out = B.evaluate(snap, ids)
		local check
		if out.reason == 0 then
			local player, enemy = expectedBuckets(bound, bound.state, out)
			-- Recomputed written values replace the base ones.
			local expect = { branched = out.branched }
			for _, v in ipairs(out.values) do
				local map = v.key.map .. "s"
				expect[map] = expect[map] or shallowCopy(map == "outputs" and bound.state.outputs.player or bound.state.player[map])
				expect[map][v.key.name] = v.value
			end
			check = function(env, s)
				return stateDiff(currentState(env, s), bound, player, enemy, expect)
			end
		end
		session = newSession({ log = out.reason == 0, check = check })
		return out
	end
	function B.after(snap, out, set, ids)
		local s = session
		session = nil
		stats.candidates = stats.candidates + 1
		local per = stats.sets[set] or { candidates = 0, served = 0, compared = 0, mismatches = 0 }
		stats.sets[set] = per
		per.candidates = per.candidates + 1
		local k = key(out)
		stats.histogram[k] = (stats.histogram[k] or 0) + 1
		local idText = candidateText(set, ids)
		if out.reason ~= 0 then recordCandidate(idText, "r:" .. k) end
		local initRead = REASONS[out.reason] == "read_name" and B.noteBlockers(snap)
		-- Candidates that change a node with tagged rows (NativeSnapshot)
		local tag = M.currentTag
		if tag then
			local t = stats.tagged
			local why = out.reason == 0 and "served" or REASONS[out.reason] or tostring(out.reason)
			t[why] = (t[why] or 0) + 1
			if initRead then t.initEnvRead = (t.initEnvRead or 0) + 1 end
			if out.reason == 0 then
				for _, k in ipairs({ "fractional", "multi", "removed", "nested" }) do
					if tag[k] then t["served_" .. k] = (t["served_" .. k] or 0) + 1 end
				end
			end
		end
		for _, name in ipairs(M.currentStateNames or { }) do
			local k2 = name .. "=" .. k
			stats.stateNames[k2] = (stats.stateNames[k2] or 0) + 1
		end
		if out.reason ~= 0 then return end
		stats.served = stats.served + 1
		per.served = per.served + 1
		stats.spliced = stats.spliced + #out.buckets
		if #out.enemyBuckets > 0 then stats.enemyChanged = stats.enemyChanged + 1 end
		for _, bucket in ipairs(out.buckets) do
			if bucket.name:match("^Multiplier:Allocated") then stats.counterSplices = stats.counterSplices + 1 end
			if bucket.name == "EnemyModifier" then stats.enemyStep = stats.enemyStep + 1 end
			if bucket.name == "Accuracy" then stats.accuracy = stats.accuracy + 1 end
		end
		-- Served candidates that change an input of doActorCharges or of the
		-- blocks of doActorMisc, and those that change what the step writes
		for step, name in pairs({ C = "charge", M = "misc" }) do
			local input, changed = false, false
			for _, bucket in ipairs(out.buckets) do input = input or (step == "C" and CHARGE or MISC).set[bucket.name] ~= nil end
			for _, v in ipairs(out.values) do changed = changed or v.key.step == step end
			for k in pairs(out.fresh) do changed = changed or step == "M" and k >= 3 end
			if input then stats[name .. "Step"] = stats[name .. "Step"] + 1 end
			if changed then stats[name .. "Changed"] = stats[name .. "Changed"] + 1 end
		end
		if out.branched then stats.branched = stats.branched + 1 end
		local mismatch = not s or not s.done and "the candidate never reached calcs.defence" or s.mismatch
		if s and s.nested then mismatch = mismatch or "nested environment in a served candidate" end
		if mismatch then
			stats.mismatches = stats.mismatches + 1
			per.mismatches = per.mismatches + 1
			stats.first = stats.first or (set .. " " .. table.concat(ids, ",") .. ": " .. mismatch)
			if not M.countOnly then error("NativeBoundary mismatch: " .. stats.first, 0) end
		else
			stats.compared = stats.compared + 1
			per.compared = per.compared + 1
			-- Digest of the served candidates and their results
			-- Served candidate and result by content, for comparing runs in
			-- separate processes: arena indexes depend on the read set, and the
			-- order of a path's nodes and of their rows on table addresses. Each
			-- run checks its order against its own Lua.
			local arena = snap.boundary.arenaRows
			local parts = { }
			for _, bucket in ipairs(out.buckets) do
				local rows = { }
				for i, id in ipairs(bucket.rows) do rows[i] = arena[id] and deepRow(arena[id]) or "fresh" end
				table.sort(rows)
				parts[#parts + 1] = bucket.name .. "=" .. table.concat(rows, ",")
			end
			for _, bucket in ipairs(out.enemyBuckets) do
				local rows = { }
				for i, id in ipairs(bucket.rows) do rows[i] = deepRow(arena[id]) end
				table.sort(rows)
				parts[#parts + 1] = "enemy " .. bucket.name .. "=" .. table.concat(rows, ",")
			end
			table.sort(parts)
			for _, map in ipairs({ out.counters, out.values, out.fresh }) do
				for _, k in ipairs(sortedKeys(map)) do parts[#parts + 1] = tostring(k) .. ":" .. (type(map[k]) == "number" and ("%.17g"):format(map[k]) or deep(map[k], 3)) end
			end
			stats.servedText = stats.servedText or { }
			stats.servedText[#stats.servedText + 1] = { idText, idText .. "|" .. table.concat(parts, "|") }
			recordCandidate(idText, ("s:%08x"):format(fnv(table.concat(parts, "|"))))
			stats.servedIds = stats.servedIds or { }
			stats.servedIds[#stats.servedIds + 1] = ids
		end
	end
	-- Self-test of the whole way of a candidate: one served candidate runs
	-- through B.before, Lua and B.after while one value of the captured base is
	-- wrong. Each time the comparison that owns the value must report it.
	-- `calc` is the calculator without the comparison of NativeSnapshot.lua. Returns the number of
	-- wrong values tried, 0 if only the empty addition was served. Counts only
	-- in bound.routeRuns.
	function B.routeTest(calc, snap, nodes)
		local bound, ids = snap.boundary, nil
		for _, served in ipairs(stats.servedIds or { }) do
			if #served > 0 then ids = served break end
		end
		if not ids then return 0 end
		-- The reverse of encode in NativeSnapshot.lua
		local function override()
			local changed, many = { }, ids[1] == 0
			for i = many and 3 or 1, #ids do changed[assert(nodes[math.abs(ids[i])])] = true end
			local remove = (many and ids[2] or ids[1]) < 0
			return remove and { removeNodes = changed } or { addNodes = changed }
		end
		local state = bound.state
		local own, countOnly, spliced = stats, M.countOnly, { }
		bound.routeRuns = 0
		local function route()
			stats, M.countOnly = newStats(), true
			local ok, err = pcall(function()
				local out = B.before(snap, ids)
				bound.routeRuns = bound.routeRuns + 1
				calc(override())
				B.after(snap, out, "route", ids)
				for _, list in ipairs({ out.buckets or { }, out.enemyBuckets or { } }) do
					for _, bucket in ipairs(list) do spliced[bucket.name] = true end
				end
			end)
			local result = stats
			stats, M.countOnly, session = own, countOnly, nil
			if not ok then error(err, 0) end
			return result
		end
		local function clean()
			local r = route()
			assert(r.served == 1 and r.compared == 1 and r.mismatches == 0, "NativeBoundary route self-test: " .. tostring(r.first))
		end
		clean()
		local extra, wrong = "NativeBoundary:SelfTest", { }
		local function add(what, t, k, value)
			assert(t[k] ~= value, "NativeBoundary route self-test: no change of " .. what)
			wrong[#wrong + 1] = { what = what, t = t, k = k, value = value }
		end
		for what, list in pairs({ skill = state.skills, env = state.envPrint, read = bound.reads, ["enemy read"] = bound.enemyReads, ["item read"] = bound.itemReads }) do
			for _, i in ipairs(#list > 0 and { 1, #list } or { }) do add(what .. " " .. i .. " differs", list, i, extra) end
		end
		-- The modifier list of an equipped item changes after the capture: what
		-- addWeaponBaseStats reads from it, and a row that nothing reads
		local weapon = state.env.player.itemList["Weapon 1"]
		if weapon then
			local list, text = weapon.baseModList, "itemMods=Weapon 1:"
			if weapon.base.weapon then add("player output AccuracyOnWeapon 1", list, #list + 1, modLib.createMod("Accuracy", "BASE", 7, "Test")) end
			for i, line in ipairs(state.envPrint) do
				if line:sub(1, #text) == text then add("env " .. i .. " differs", list, #list + 1, modLib.createMod(extra, "BASE", 7, "Test")) end
			end
		end
		add("player multiplier", state.player.multipliers, extra, 0)
		add("enemy condition", state.enemy.conditions, extra, false)
		add("enemy empty bucket", state.enemy.empty, extra, true)
		-- The smallest change of a number, in an output that no step writes
		for _, name in ipairs(sortedKeys(state.outputs.enemy)) do
			local value = state.outputs.enemy[name]
			if type(value) == "number" and value ~= 0 and value * (1 + 2 ^ -52) ~= value then
				add("enemy output", state.outputs.enemy, name, value * (1 + 2 ^ -52))
				break
			end
		end
		-- The last row of the longest bucket that Rust leaves
		for _, side in ipairs({ "player", "enemy" }) do
			local buckets, longest = state[side].buckets, nil
			for _, name in ipairs(sortedKeys(buckets)) do
				local rows = buckets[name]
				if not spliced[name] and #rows > (longest and #buckets[longest] or 2) and deepRow(rows[#rows]) ~= deepRow(rows[1]) then
					longest = name
				end
			end
			local rows = longest and buckets[longest]
			if rows then add(side .. " bucket " .. longest .. " row " .. #rows, rows, #rows, rows[1]) end
		end
		-- The text of a row that every calculation makes anew
		local function fresh()
			for _, name in ipairs(sortedKeys(state.player.buckets)) do
				for i, mod in ipairs(state.player.buckets[name]) do
					local row = bound.arenaIndexOf[mod]
					if not spliced[name] and not bound.persistent[row] then
						return add("player bucket " .. name .. " row " .. i .. " differs", bound.prints, row, extra)
					end
				end
			end
		end
		fresh()
		local tested = 0
		for _, w in ipairs(wrong) do
			local saved = w.t[w.k]
			w.t[w.k] = w.value
			local ok, r = pcall(route)
			w.t[w.k] = saved
			assert(ok, r)
			local text = "route " .. table.concat(ids, ",") .. ": " .. w.what
			assert(r.mismatches == 1 and r.compared == 0 and r.first:sub(1, #text) == text,
				"NativeBoundary route self-test: wrong " .. w.what .. " not found: " .. tostring(r.first))
			tested = tested + 1
		end
		clean()
		return tested
	end
	-- Order-free digests of the served candidates and of their results
	function B.servedDigest()
		local idList, fullList = { }, { }
		for i, e in ipairs(stats.servedText or { }) do idList[i], fullList[i] = e[1], e[2] end
		table.sort(idList)
		table.sort(fullList)
		return fnv(table.concat(idList, "\n")), fnv(table.concat(fullList, "\n"))
	end
	-- Every candidate, sorted: "set:ids=s:<result digest>" or "=r:<reason>"
	function B.candidateRecords()
		local list = { }
		for idText, value in pairs(stats.records or { }) do list[#list + 1] = idText .. "=" .. value end
		table.sort(list)
		return list
	end
	function B.abort()
		session = nil
	end

	-- Blocker histogram: every read name in D of a refused candidate, with
	-- every step that reads it. A candidate is unlocked by recomputing all the
	-- steps in its set.
	function B.noteBlockers(snap)
		local bound = snap.boundary
		if not bound.nameSteps then
			local steps = { }
			for _, entry in ipairs(bound.reads) do
				local _, name, step = entry:match("^(.-)|(.-)|(.*)$")
				steps[name] = steps[name] or { }
				steps[name][step] = true
			end
			bound.nameSteps = steps
			bound.blockerBuf = ffi.new("uint32_t[256]")
		end
		local n = tonumber(lib.pob_boundary_blockers(snap.handle, bound.blockerBuf, 256))
		local phases = { }
		-- Whether a read name in D is first read inside calcs.initEnv
		local initRead = false
		for i = 0, math.min(n, 256) - 1 do
			local name = bound.stringList[bound.blockerBuf[i]]
			local first = bound.firstSite[name] or "?"
			if first:match("^S%d") or first:match("^raw:S%d") or first:match("CS%d") or first:match("PS%d") or first:match("IT%d") then
				initRead = true
				stats.initPairs[first .. ":" .. name] = (stats.initPairs[first .. ":" .. name] or 0) + 1
			end
			for step in pairs(bound.nameSteps[name] or { ["?"] = true }) do
				phases[step:match("^[^@]+")] = true
				local pair = step .. ":" .. name
				stats.blockPairs[pair] = (stats.blockPairs[pair] or 0) + 1
			end
		end
		local set = table.concat(sortedKeys(phases), "+")
		stats.blockSets[set] = (stats.blockSets[set] or 0) + 1
		return initRead
	end

	-- Rust histogram with the same keys as the Lua one
	function B.rustHistogram(snap)
		local bound = snap.boundary
		local n = tonumber(lib.pob_boundary_histogram(snap.handle, nil, 0))
		local entries = ffi.new("PobBoundaryRefusal[?]", math.max(n, 1))
		lib.pob_boundary_histogram(snap.handle, entries, n)
		local out = { }
		for i = 0, n - 1 do
			local e = entries[i]
			local k = key({ reason = e.reason, step = e.step ~= NONE and bound.stringList[e.step] or "-",
				name = e.name ~= NONE and bound.stringList[e.name] or "-", message = SUBS[e.sub] or "" })
			out[k] = (out[k] or 0) + tonumber(e.count)
		end
		-- routeTest is not in the Lua histogram
		if bound.routeRuns then out["accepted:-:-"] = out["accepted:-:-"] - bound.routeRuns end
		return out
	end

	local function clock()
		pcall(ffi.cdef, "int QueryPerformanceCounter(int64_t *); int QueryPerformanceFrequency(int64_t *);")
		local t, freq = ffi.new("int64_t[1]"), ffi.new("int64_t[1]")
		ffi.C.QueryPerformanceFrequency(freq)
		local f = tonumber(freq[0])
		return function()
			ffi.C.QueryPerformanceCounter(t)
			return tonumber(t[0]) / f
		end
	end
	-- Informational: Lua time from calcs.initEnv entry to calcs.defence entry,
	-- without logging, for served candidates. Returns median, min, max in µs.
	function B.timeLua(calc, overrides, repeats)
		local now = clock()
		local samples = { }
		for _ = 1, repeats do
			for _, override in ipairs(overrides) do
				session = newSession({ log = false, clock = now })
				local ok, err = pcall(calc, override)
				local s = session
				session = nil
				if not ok then error(err, 0) end
				if s.t1 then samples[#samples + 1] = (s.t1 - s.t0) * 1e6 end
			end
		end
		table.sort(samples)
		if #samples == 0 then return 0, 0, 0, 0 end
		return samples[math.ceil(#samples / 2)], samples[1], samples[#samples], #samples
	end
	-- Rust boundary time per candidate in ns, FFI call included. full times
	-- the full regroup instead of the incremental delta.
	function B.timeRust(snap, encodings, repeats, full)
		local now = clock()
		assert(lib.pob_boundary_cross_check(snap.handle, full and 2 or 0) == 0)
		local buffers = { }
		for i, ids in ipairs(encodings) do buffers[i] = { ffi.new("int32_t[?]", math.max(#ids, 1), ids), #ids } end
		local result = ffi.new("PobBoundaryResult")
		local samples = { }
		for _ = 1, repeats do
			local t0 = now()
			for _, buf in ipairs(buffers) do lib.pob_snapshot_boundary(snap.handle, buf[1], buf[2], result) end
			samples[#samples + 1] = (now() - t0) * 1e9 / #buffers
		end
		assert(lib.pob_boundary_cross_check(snap.handle, 1) == 0)
		table.sort(samples)
		return samples[math.ceil(#samples / 2)], samples[1], samples[#samples]
	end

	function B.reset()
		stats = newStats()
		B.stats = stats
	end
	return B
end
