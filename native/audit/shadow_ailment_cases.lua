-- The made states of shadow_ailment.lua: first those with a name, then random ones, the same in every run.
-- Each changes the state of a skill at the start of section O-f.
local calcs, chain, shallow = ...
local M = {}
local TYPES = calcs.damageQueries.types
local AILMENTS = { "Bleed", "Poison", "Ignite", "Chill", "Shock", "Freeze", "Electrocute", "HeavyStun", "Pin" }

---------------------------------------------------------------------------
-- The state of the candidate, to go back to

function M.save(ctx, passList, canDeal)
	local actor, skill, output = ctx.actor, ctx.skill, ctx.actor.output
	local tables, buckets, seen = {}, {}, {}
	local function keep(t)
		if type(t) == "table" and not seen[t] then
			seen[t] = true
			tables[#tables + 1] = { t, shallow(t) }
		end
	end
	for _, t in ipairs({ ctx.env, ctx.env.configInput, ctx.env.partyMembers.output, ctx.env.player.output, output, output.MainHand or false, output.OffHand or false,
		skill, skill.skillData, ctx.flags, skill.skillTypes, skill.skillCfg, skill.skillCfg.skillCond, passList, canDeal }) do keep(t) end
	for _, name in ipairs({ "weapon1Cfg", "weapon2Cfg" }) do
		if skill[name] then
			keep(skill[name])
			keep(skill[name].skillCond)
		end
	end
	for _, pass in ipairs(passList) do
		keep(pass)
		keep(pass.source)
	end
	local stores = { ctx.env.partyMembers.modDB }
	for _, store in ipairs(ctx.stores) do for _, each in ipairs(chain(store)) do stores[#stores + 1] = each end end
	for _, store in ipairs(stores) do
		if not seen[store] then
			if store.mods then
				buckets[#buckets + 1] = { store, shallow(store.mods) }
				for _, bucket in pairs(store.mods) do keep(bucket) end
			end
			keep(store)
			keep(store.conditions)
			keep(store.multipliers)
		end
	end
	return function()
		for _, entry in ipairs(buckets) do
			local mods, before = entry[1].mods, entry[2]
			for name in pairs(mods) do if not before[name] then mods[name] = nil end end
			for name, bucket in pairs(before) do mods[name] = bucket end
		end
		for _, entry in ipairs(tables) do
			local t, before = entry[1], entry[2]
			for key in pairs(t) do if before[key] == nil then t[key] = nil end end
			for key, value in pairs(before) do if not rawequal(t[key], value) then t[key] = value end end
		end
	end
end

---------------------------------------------------------------------------
-- What the section asks for

-- { store, name, kinds }, in groups that the random states choose from alike
local G = {}
local function group(store, kinds, names) G[#G + 1] = { store, kinds, names } end
local function each(pattern, list, other)
	local names = {}
	for _, a in ipairs(list) do
		if other then
			for _, b in ipairs(other) do names[#names + 1] = pattern:gsub("A", "\1"):gsub("T", "\2"):gsub("[\1\2]", { ["\1"] = a, ["\2"] = b }) end
		else
			names[#names + 1] = (pattern:gsub("A", "\1"):gsub("\1", a))
		end
	end
	return names
end
local NUMBER, FLAGS, FIXED, BASE = { "INC", "MORE" }, { "FLAG" }, { "OVERRIDE" }, { "BASE" }
local ALL = { "BASE", "INC", "MORE", "INC" }
local DOT, POISE = { "Bleed", "Poison", "Ignite" }, { "Freeze", "Electrocute", "HeavyStun", "Pin" }
group("mods", FLAGS, each("TCannotA", AILMENTS, TYPES))
group("mods", FLAGS, each("CannotA", AILMENTS))
group("mods", FLAGS, each("TCanA", AILMENTS, TYPES))
group("mods", FLAGS, each("CanA", AILMENTS))
group("mods", FLAGS, each("TCanA", DOT, TYPES))
group("mods", FLAGS, { "AllDamageContributesToElementalAilments", "AilmentsAreNeverFromCrit", "NeverCrit", "InflictExposure", "Knockback" })
group("mods", FIXED, each("ATHitDamage", AILMENTS, TYPES))
group("mods", FIXED, each("ATCritDamage", AILMENTS, TYPES))
group("mods", { "MORE" }, each("TABuildup", AILMENTS, TYPES))
group("mods", { "MORE" }, { "ChillAsThoughDealing", "ShockAsThoughDealing" })
group("mods", FLAGS, each("ACanStack", DOT))
group("mods", { "BASE", "MORE", "BASE", "MORE", "OVERRIDE" }, each("AStacks", DOT))
group("mods", NUMBER, each("AFaster", DOT))
group("mods", NUMBER, each("ASlower", DOT))
group("enemy", { "INC" }, each("SelfAFaster", DOT))
group("env", FIXED, { "BleedDurationBase", "PoisonDurationBase", "IgniteDurationBase", "TotemsSummoned" })
group("mods", NUMBER, each("EnemyADuration", { "Bleed", "Poison", "Ignite", "Chill", "Shock", "Freeze" }))
group("mods", NUMBER, { "EnemyAilmentDuration", "EnemyPhysicalAilmentDuration", "EnemyChaosAilmentDuration", "EnemyElementalAilmentDuration", "DamagingAilmentDuration", "Duration" })
group("enemy", NUMBER, each("SelfADuration", { "Bleed", "Poison", "Ignite", "Chill", "Shock", "Freeze" }))
group("enemy", NUMBER, { "SelfAilmentDuration", "SelfPhysicalAilmentDuration", "SelfChaosAilmentDuration", "SelfElementalAilmentDuration", "HoarfrostFreezeDuration" })
group("mods", { "BASE", "INC", "MORE" }, { "ActiveTotemLimit", "ActiveBallistaLimit" })
group("enemy", BASE, each("Multiplier:AStacks", DOT))
group("mods", NUMBER, { "AilmentMagnitude", "AilmentEffect", "EnemyChillMagnitude", "EnemyShockMagnitude" })
group("enemy", NUMBER, { "AilmentMagnitude", "SelfChillMagnitude", "SelfShockMagnitude" })
group("mods", FLAGS, { "BleedToChaos", "PoisonToFire", "IgniteToChaos", "BleedToFire", "PoisonToChaos", "IgniteToFire" })
group("enemy", NUMBER, { "DamageTaken", "DamageTakenOverTime", "ElementalDamageTaken" })
group("enemy", NUMBER, { "ChaosDamageTaken", "ChaosDamageTakenOverTime", "FireDamageTaken", "FireDamageTakenOverTime", "PhysicalDamageTaken", "PhysicalDamageTakenOverTime", "ColdDamageTaken", "LightningDamageTakenOverTime" })
group("enemy", { "BASE", "INC", "MORE", "BASE", "BASE", "OVERRIDE" }, { "PhysicalResist", "LightningResist", "ColdResist", "FireResist", "ChaosResist", "ElementalResist" })
group("enemy", FLAGS, { "DoNotChangeMaxResFromConfig" })
group("env", FLAGS, { "EnemyFireResistEqualToYours", "EnemyChaosResistEqualToYours", "EnemyPhysicalResistEqualToYours" })
group("mods", { "MAX" }, { "IgniteDpsAsBurningGround", "PoisonDpsAsCausticGround" })
group("enemy", { "MAX" }, { "IgniteDpsAsBurningGround", "PoisonDpsAsCausticGround" })
group("mods", { "BASE", "INC", "MORE", "BASE", "OVERRIDE" }, { "BleedChance", "PoisonChance" })
group("mods", ALL, { "AilmentChance" })
group("enemy", BASE, { "SelfBleedChance", "SelfPoisonChance" })
group("enemy", NUMBER, { "EnemyAilmentThreshold", "PoiseThreshold", "FreezeThreshold", "ElectrocuteThreshold", "HeavyStunThreshold", "PinThreshold", "EnemyStunThreshold" })
group("mods", FLAGS, each("PinBuildupInsteadOfABuildup", POISE))
group("mods", NUMBER, each("EnemyABuildup", POISE))
group("mods", NUMBER, { "EnemyImmobilisationBuildup" })
group("enemy", NUMBER, { "FreezeBuildup", "ElectrocuteBuildup", "HeavyStunBuildup", "PinBuildup", "ImmobilisationBuildup", "StunBuildup" })
group("mods", ALL, { "EnemyIgniteChance", "EnemyShockChance" })
group("enemy", ALL, { "SelfIgniteChance", "SelfShockChance" })
group("mods", BASE, { "FireExposureChance", "ColdExposureChance", "LightningExposureChance" })
group("mods", FIXED, { "ChillMax" })
group("enemy", BASE, { "SelfKnockbackChance", "SelfDoubleStunDurationChance" })
group("mods", NUMBER, { "EnemyKnockbackDistance", "EnemyStunThreshold", "EnemyStunDuration" })
group("mods", { "INC", "INC", "BASE" }, { "EnemyStunDurationOnCrit", "DoubleEnemyStunDurationChance" })
group("mods", BASE, { "DoubleEnemyStunDurationChance" })
group("enemy", { "INC" }, { "StunRecovery" })
group("mods", NUMBER, { "Damage", "ChaosDamage" })
group("mods", { "BASE", "BASE", "OVERRIDE" }, { "DotMultiplier", "ChaosDotMultiplier" })
group("player", BASE, { "DropsBurningGround" })
group("player", NUMBER, { "Damage", "FireDamage", "ElementalDamage" })
group("player", { "BASE", "BASE", "OVERRIDE" }, { "DotMultiplier", "FireDotMultiplier" })

-- Outputs that the section writes and does not read again before the last query, so that a modifier which reads
-- one shows when it was written. ChillChance and the like are missing: they depend on the order of pairs().
local WRITTEN = { "EnemyAilmentThreshold", "ImpaleChance", "KnockbackChanceOnHit", "BleedChanceOnHit", "BleedChanceOnCrit", "PoisonChanceOnHit",
	"PoisonChanceOnCrit", "chillMinimumThreshold", "ChillChanceOnHit", "ChillChanceOnCrit", "FreezeChanceOnHit", 	"FreezeBuildupAvg", "ElectrocuteBuildupAvg", "HeavyStunBuildupAvg",
	"PinBuildupAvg", "IgniteChanceOnHit", "IgniteChanceOnCrit", "ShockChanceOnHit", "ShockChanceOnCrit",
	"BleedChancePerHit", "BleedStacksMax", "BleedDuration", "BleedStackPotential", "BleedStackPotentialPercent", "BleedRollAverage", 	"BleedMagnitudeEffect", "BleedChance", "BleedEffMult", "BleedUnmitigatedDamage", "BleedDPS", "BleedDamage", "TotalBleedDPS", "PoisonChancePerHit", "PoisonStacksMax",
	"PoisonDuration", "PoisonStackPotential", "PoisonRollAverage", "PoisonMagnitudeEffect", "PoisonChance", "PoisonEffMult", "PoisonDPSUnmitigated", "PoisonDPS",
	"CausticGroundDPS", "PoisonDamage", "TotalPoisonDPS", "IgniteChancePerHit", "IgniteStacksMax", "IgniteDuration", "IgniteStackPotential", "IgniteRollAverage", "IgniteMagnitudeEffect",
	"IgniteChance", "IgniteEffMult", "IgniteDPS", "BurningGroundDPS", "IgniteDamage", "ChillDurationMod", "ChillSourceEffect", "FreezeDurationMod", "KnockbackChance",
	"KnockbackDistance", "EnemyStunThresholdMod", "EnemyStunDuration", "DecayInflicted", "DecayEffMult", "DecayDPS", "DecayDuration",
	"PoisonStackPotentialPercent", "IgniteStackPotentialPercent", "PoisonUnmitigatedDamage", "IgniteUnmitigatedDamage", "TotalIgniteDPS", "ImpaleStoredDamage", "ImpaleChanceOnCrit", "ImpaleModifier",
	"FreezeChance", "FreezeChanceOnCrit", "ChaosPoisonChance", "ScorchChance", "BrittleChance", "SappedChance", "KnockbackChanceOnCrit" }
for _, ailment in ipairs({ "Bleed", "Poison", "Ignite", "Shock", "Freeze", "Electrocute", "HeavyStun", "Pin" }) do
	for _, kind in ipairs(TYPES) do
		WRITTEN[#WRITTEN + 1] = ailment .. kind .. "Min"
		WRITTEN[#WRITTEN + 1] = ailment .. kind .. "Max"
	end
end
M.written = WRITTEN

---------------------------------------------------------------------------
-- Changes

local function stores(ctx)
	return { mods = ctx.skill.skillModList, base = ctx.skill.baseSkillModList, enemy = ctx.actor.enemy.modDB, player = ctx.actor.modDB, env = ctx.env.modDB, party = ctx.env.partyMembers.modDB }
end
-- { store, name, kind, value, flags, keywords, tags... }
local function add(ctx, rows)
	local all = stores(ctx)
	for _, row in ipairs(rows) do
		all[row[1]]:NewMod(row[2], row[3], row[4], "Shadow", row[5] or 0, row[6] or 0, unpack(row, 7))
	end
end
M.add = add
local function put(t, values) for key, value in pairs(values or {}) do t[key] = value end end
-- The outputs of every pass and of the skill
local function outputs(ctx, passList, values)
	put(ctx.actor.output, values)
	for _, pass in ipairs(passList) do put(pass.output, values) end
end
local function erase(ctx, passList, names)
	for _, name in ipairs(names or {}) do
		ctx.actor.output[name] = nil
		for _, pass in ipairs(passList) do pass.output[name] = nil end
	end
end
-- Damage of every type, each number of its own, so that a wrong type or a wrong bound shows
local function damage(scale)
	local all = { CritChance = 37.5, HitChance = 91.3, DpsMultiplier = 1.07 }
	for i, kind in ipairs(TYPES) do
		all[kind .. "StoredHitMin"], all[kind .. "StoredHitMax"] = scale * (10.1 + i), scale * (31.7 + 3 * i)
		all[kind .. "StoredCritMin"], all[kind .. "StoredCritMax"] = scale * (23.3 + 5 * i), scale * (71.9 + 7 * i)
		all[kind .. "HitAverage"], all[kind .. "CritAverage"] = scale * (20.3 + 11 * i), scale * (50.7 + 13 * i)
		all[kind .. "EffMult"] = 0.61 + i / 9
	end
	return all
end

-- Fields: rows, output, hand (outputs of the first pass only), clear, flags, data, config, skill, types, deal,
-- overTime, debuff, quantity, life, change, effective, refused
local function apply(case, ctx, passList, canDeal, overTime, debuff, quantity, life)
	local skill = ctx.skill
	if case.scale then outputs(ctx, passList, damage(case.scale)) end
	outputs(ctx, passList, case.output)
	if passList[1] then put(passList[1].output, case.hand) end
	erase(ctx, passList, case.clear)
	put(ctx.flags, case.flags)
	put(skill.skillData, case.data)
	put(ctx.env.configInput, case.config)
	put(skill, case.skill)
	for _, name in ipairs(case.types or {}) do skill.skillTypes[SkillType[name]] = true end
	if case.deal then for _, kind in ipairs(TYPES) do canDeal[kind] = case.deal[kind] or false end end
	if case.effective ~= nil then ctx.env.mode_effective = case.effective end
	add(ctx, case.rows or {})
	if case.change then case.change(ctx, passList) end
	if case.overTime ~= nil then overTime = case.overTime end
	return overTime, case.debuff or debuff, case.quantity or quantity, case.life or life
end

M.apply = apply

local ALL_TYPES = { Physical = true, Lightning = true, Cold = true, Fire = true, Chaos = true }
local C = function(var, neg) return { type = "Condition", var = var, neg = neg } end
local HIT = { hit = true, fakeHit = false }
local CHANCES = { { "mods", "BleedChance", "BASE", 41.3 }, { "mods", "PoisonChance", "BASE", 57.9 }, { "mods", "EnemyIgniteChance", "BASE", 13.7 }, { "mods", "EnemyShockChance", "BASE", 21.1 } }
local function with(...)
	local rows = shallow(CHANCES)
	for _, row in ipairs({ ... }) do rows[#rows + 1] = row end
	return rows
end
-- What the cfgs differ in: the hand, the crit, the flags of the ailment and the aggravated bleeding
local function telling(name, kind, store)
	store = store or "mods"
	return { store, name, kind, 7.3, 0, 0, C("MainHandAttack") }, { store, name, kind, 11.9, 0, 0, C("OffHandAttack") }, { store, name, kind, 3.1, 0, 0, C("CriticalStrike") },
		{ store, name, kind, 5.7, ModFlag.Dot }, { store, name, kind, 9.1, ModFlag.Ailment }, { store, name, kind, 13.3, 0, KeywordFlag.Bleed }, { store, name, kind, 17.7, 0, KeywordFlag.PhysicalDot },
		{ store, name, kind, 19.9, 0, KeywordFlag.ChaosDot }, { store, name, kind, 23.9, ModFlag.Hit }, { store, name, kind, 29.3, 0, KeywordFlag.Hit }, { store, name, kind, 31.1, ModFlag.Weapon1H },
		{ store, name, kind, 37.7, ModFlag.MeleeHit }, { store, name, kind, 41.9, 0, 0, C("BleedAggravated") }, { store, name, kind, 43.1, ModFlag.Attack }
end
local function told(...)
	local rows = with()
	for _, entry in ipairs({ ... }) do for _, row in ipairs({ telling(unpack(entry)) }) do rows[#rows + 1] = row end end
	return rows
end
local BIG = { deal = ALL_TYPES, scale = 40, flags = HIT, overTime = true, effective = true }
local function case(name, fields)
	fields.name = name
	for key, value in pairs(BIG) do if fields[key] == nil then fields[key] = value end end
	return fields
end
local CASES = {
	case("everything", { rows = with({ "mods", "BleedCanStack", "FLAG", true }, { "mods", "PoisonCanStack", "FLAG", true }, { "mods", "IgniteCanStack", "FLAG", true }, { "mods", "BleedStacks", "BASE", 2 }, { "mods", "PoisonStacks", "BASE", 3.5 },
		{ "mods", "IgniteStacks", "OVERRIDE", 2 }, { "player", "DropsBurningGround", "BASE", 71.3 }), data = { decay = 133.7 } }),
	case("cfgs of the chances", { scale = 9, rows = told({ "BleedChance", "INC" }, { "AilmentChance", "MORE" }, { "EnemyShockChance", "INC" }, { "EnemyIgniteChance", "INC" }) }),
	case("cfgs of the durations", { rows = told({ "EnemyBleedDuration", "INC" }, { "EnemyAilmentDuration", "INC" }, { "BleedFaster", "INC" }, { "PoisonSlower", "INC" }, { "DamagingAilmentDuration", "MORE" }) }),
	case("cfgs of the damage", { rows = told({ "AilmentMagnitude", "INC" }, { "AilmentEffect", "INC" }, { "DamageTaken", "INC", "enemy" }, { "ChaosDamageTaken", "MORE", "enemy" }, { "PhysicalResist", "BASE", "enemy" }, { "ChaosResist", "BASE", "enemy" }) }),
	case("cfgs of the stacks", { rows = told({ "BleedStacks", "BASE" }, { "PoisonStacks", "BASE" }, { "IgniteStacks", "BASE" }, { "ActiveTotemLimit", "BASE" }), flags = { hit = true, fakeHit = false, totem = true },
		change = function(ctx) add(ctx, { { "mods", "BleedCanStack", "FLAG", true }, { "mods", "PoisonCanStack", "FLAG", true }, { "mods", "IgniteCanStack", "FLAG", true } }) end }),
	case("cfgs of the buildup", { rows = told({ "EnemyFreezeBuildup", "INC" }, { "EnemyImmobilisationBuildup", "MORE" }, { "ColdFreezeBuildup", "MORE" }, { "PhysicalBleedBuildup", "MORE" }, { "PhysicalHeavyStunBuildup", "MORE" }) }),
	case("cfgs of the stun", { rows = told({ "EnemyStunThreshold", "INC" }, { "EnemyStunDuration", "INC" }, { "EnemyStunDurationOnCrit", "INC" }, { "DoubleEnemyStunDurationChance", "BASE" }, { "SelfDoubleStunDurationChance", "BASE", "enemy" }, { "EnemyKnockbackDistance", "INC" }) }),
	case("cfgs of Decay and burning ground", { data = { decay = 77.7 }, rows = told({ "Damage", "INC" }, { "ChaosDamage", "MORE" }, { "DotMultiplier", "BASE" }, { "ChaosDotMultiplier", "BASE" }, { "DropsBurningGround", "BASE", "player" }, { "Damage", "INC", "player" },
		{ "FireDotMultiplier", "BASE", "player" }, { "FireDamageTaken", "INC", "enemy" }, { "FireResist", "BASE", "enemy" }) }),
	case("aggravated", { data = { aggravateBleedingOnHitChance = 100 }, rows = told({ "AilmentMagnitude", "INC" }, { "AilmentEffect", "MORE" }) }),
	case("almost aggravated", { data = { aggravateBleedingOnHitChance = 99.9 }, rows = told({ "AilmentMagnitude", "INC" }) }),
	case("gas cloud", { flags = { hit = true, fakeHit = false, gasCloudPoison = true, necroticPoison = true }, rows = with({ "enemy", "Multiplier:PoisonStacks", "BASE", 7 }) }),
	case("necrotic poison", { flags = { hit = true, fakeHit = false, necroticPoison = true }, rows = with({ "enemy", "Multiplier:PoisonStacks", "BASE", 7 }, { "enemy", "Multiplier:BleedStacks", "BASE", 3 }) }),
	case("on death", { data = { triggeredOnDeath = true } , rows = with({ "enemy", "Multiplier:BleedStacks", "BASE", 5 }) }),
	case("totems", { flags = { hit = true, fakeHit = false, totem = true }, rows = with({ "mods", "ActiveTotemLimit", "BASE", 2 }, { "mods", "ActiveBallistaLimit", "BASE", 1 }, { "mods", "ActiveTotemLimit", "INC", 50 }) }),
	case("fixed totems", { flags = { hit = true, fakeHit = false, totem = true }, rows = with({ "env", "TotemsSummoned", "OVERRIDE", 3 }) }),
	case("cooldown", { output = { Cooldown = 3.7, HitTime = 4.1, Time = 9 } }),
	case("cooldown of a use", { output = { Cooldown = 3.7, Time = 5.3 }, clear = { "HitTime" } }),
	case("no cooldown", { output = { Cooldown = false } }),
	case("cooldown of 0", { output = { Cooldown = 0, HitTime = 0.37 } }),
	case("without a speed", { output = { HitSpeed = 0, Speed = 3 } }),
	case("speed of a use", { output = { Speed = 1.37 }, clear = { "HitSpeed", "Cooldown" } }),
	case("duration of the skill", { data = { bleedDurationIsSkillDuration = true, poisonDurationIsSkillDuration = true, igniteDurationIsSkillDuration = true, duration = 6.3 }, rows = with({ "mods", "Duration", "INC", 37 }) }),
	case("duration without that of the skill", { change = function(ctx) ctx.skill.skillData.bleedDurationIsSkillDuration, ctx.skill.skillData.duration = true, nil end, rows = with({ "env", "BleedDurationBase", "OVERRIDE", 2.9 }, { "mods", "Duration", "INC", 37 }) }),
	case("base duration as a text", { rows = with({ "env", "BleedDurationBase", "OVERRIDE", "1" }) }),
	case("never from a crit", { rows = with({ "mods", "AilmentsAreNeverFromCrit", "FLAG", true }) }),
	case("without a crit", { output = { CritChance = 0 } }),
	case("always a crit", { output = { CritChance = 100 }, rows = with({ "mods", "EnemyStunDurationOnCrit", "INC", 33 }, { "mods", "EnemyStunDuration", "INC", 12 }) }),
	case("chance from crits only", { rows = { { "mods", "BleedChance", "BASE", 100, 0, 0, C("CriticalStrike") }, { "mods", "PoisonChance", "BASE", 100, 0, 0, C("CriticalStrike", true) } } }),
	case("no chance", { rows = { { "mods", "BleedChance", "OVERRIDE", 0 }, { "mods", "PoisonChance", "BASE", -5 } } }),
	case("only crits inflict", { config = { ailmentMode = "CRIT" } }),
	case("average mode", { config = { ailmentMode = "AVERAGE" } }),
	case("cannot", { rows = with({ "mods", "CannotBleed", "FLAG", true }, { "mods", "PhysicalCannotPoison", "FLAG", true }, { "mods", "CannotIgnite", "FLAG", true }, { "mods", "LightningCannotShock", "FLAG", true }, { "mods", "CannotFreeze", "FLAG", true }) }),
	case("can", { rows = with({ "mods", "FireCanBleed", "FLAG", true }, { "mods", "CanPoison", "FLAG", true }, { "mods", "ColdCanIgnite", "FLAG", true }, { "mods", "CanShock", "FLAG", true }, { "mods", "LightningCanFreeze", "FLAG", true }, { "mods", "CanPin", "FLAG", true }) }),
	case("unbound", { rows = with({ "mods", "AllDamageContributesToElementalAilments", "FLAG", true }) }),
	case("fire bleeds", { deal = { Fire = true, Lightning = true }, rows = with({ "mods", "FireCanBleed", "FLAG", true }, { "mods", "LightningCanPoison", "FLAG", true }, { "mods", "ChaosCanIgnite", "FLAG", true }) }),
	case("without damage over time", { overTime = false }),
	case("fake hit", { flags = { hit = true, fakeHit = true }, skill = { fakeHitAilment = "Ignite" }, rows = with({ "mods", "CanBleed", "FLAG", true }) }),
	case("fake hit that shocks", { flags = { hit = true, fakeHit = true }, skill = { fakeHitAilment = "Shock" } }),
	case("no hit", { flags = { hit = false } }),
	case("fixed sources", { rows = with({ "mods", "BleedPhysicalHitDamage", "OVERRIDE", 501.7 }, { "mods", "BleedPhysicalCritDamage", "OVERRIDE", 1003.1 }, { "mods", "FreezeColdHitDamage", "OVERRIDE", 0 }, { "mods", "FreezeColdCritDamage", "OVERRIDE", 77.1 },
		{ "mods", "ShockLightningHitDamage", "OVERRIDE", 301.3 }) }),
	case("without stored damage", { clear = { "PhysicalStoredHitMin", "PhysicalStoredHitMax", "PhysicalStoredCritMin", "PhysicalStoredCritMax", "FireEffMult", "LightningEffMult", "ColdStoredHitMin" } }),
	case("other types of damage", { rows = with({ "mods", "BleedToChaos", "FLAG", true }, { "mods", "PoisonToFire", "FLAG", true }, { "mods", "IgniteToChaos", "FLAG", true }, { "enemy", "ChaosDamageTaken", "INC", 13 }, { "enemy", "FireDamageTaken", "INC", 17 }, { "enemy", "ElementalDamageTaken", "MORE", 19 }) }),
	case("elemental damage taken", { rows = with({ "enemy", "ElementalDamageTaken", "INC", 19 }, { "enemy", "ElementalResist", "BASE", 23 }, { "enemy", "FireResist", "INC", -31 }) }),
	case("resistances of the player", { rows = with({ "env", "EnemyFireResistEqualToYours", "FLAG", true }, { "env", "EnemyChaosResistEqualToYours", "FLAG", true }, { "env", "EnemyPhysicalResistEqualToYours", "FLAG", true }),
		change = function(ctx) put(ctx.env.player.output, { FireResist = 31.7, ChaosResist = -12.3, PhysicalResist = 7.7 }) end }),
	case("resistances of the configuration", { config = { enemyFireResist = 83, enemyChaosResist = 12, enemyPhysicalResist = 79 }, rows = with({ "enemy", "FireResist", "OVERRIDE", 90 }, { "enemy", "ChaosResist", "OVERRIDE", 90 }, { "enemy", "PhysicalResist", "OVERRIDE", 90 }) }),
	case("resistances that stay", { config = { enemyFireResist = 83 }, rows = with({ "enemy", "DoNotChangeMaxResFromConfig", "FLAG", true }, { "enemy", "FireResist", "OVERRIDE", 90 }, { "enemy", "ChaosResist", "OVERRIDE", -300 }) }),
	case("resistance below 0", { rows = with({ "enemy", "PhysicalResist", "BASE", 40 }, { "enemy", "PhysicalResist", "INC", -170 }, { "enemy", "ChaosResist", "BASE", -57 }) }),
	case("not effective", { effective = false, data = { decay = 50 }, rows = with({ "player", "DropsBurningGround", "BASE", 71.3 }) }),
	case("ground", { rows = with({ "mods", "IgniteDpsAsBurningGround", "MAX", 31.7 }, { "enemy", "IgniteDpsAsBurningGround", "MAX", 37.1 }, { "mods", "PoisonDpsAsCausticGround", "MAX", 41.3 }, { "enemy", "PoisonDpsAsCausticGround", "MAX", 11.3 }, { "player", "DropsBurningGround", "BASE", 0.7 }) }),
	case("little ground from a bleed", { rows = with({ "player", "DropsBurningGround", "BASE", 0.7 }, { "mods", "BleedToFire", "FLAG", true }) }),
	case("capped", { scale = 1e8, rows = with({ "mods", "IgniteDpsAsBurningGround", "MAX", 100 }, { "mods", "PoisonDpsAsCausticGround", "MAX", 100 }) }),
	case("stacks of the configuration", { rows = with({ "enemy", "Multiplier:BleedStacks", "BASE", 3 }, { "enemy", "Multiplier:PoisonStacks", "BASE", 9 }, { "enemy", "Multiplier:IgniteStacks", "BASE", -1 }, { "mods", "PoisonCanStack", "FLAG", true }, { "mods", "PoisonStacks", "BASE", 3 }) }),
	case("single conditions", { output = { HitSpeed = 0.05 }, rows = with({ "mods", "AilmentMagnitude", "INC", 41, 0, 0, C("SingleBleed") }, { "mods", "AilmentMagnitude", "MORE", 43, 0, 0, C("SinglePoison") }, { "mods", "AilmentEffect", "INC", 47, 0, 0, C("SingleIgnite") }) }),
	case("chilling area", { types = { "ChillingArea" }, rows = with({ "mods", "EnemyChillMagnitude", "INC", 33 }, { "mods", "EnemyChillMagnitude", "MORE", 21 }, { "mods", "EnemyChillDuration", "INC", 13 }) }),
	case("chill without a hit", { types = { "NonHitChill" }, rows = with({ "mods", "ChillMax", "OVERRIDE", 47 }, { "mods", "EnemyChillMagnitude", "INC", 81 }) }),
	case("lasting ailments", { rows = with({ "mods", "EnemyChillDuration", "INC", 17 }, { "mods", "EnemyShockDuration", "MORE", 13 }, { "enemy", "SelfChillDuration", "INC", 7 }, { "enemy", "SelfElementalAilmentDuration", "MORE", 11 }, { "mods", "EnemyShockMagnitude", "INC", 23 },
		{ "enemy", "SelfShockMagnitude", "INC", 29 }, { "enemy", "AilmentMagnitude", "INC", 31 }, { "mods", "ShockAsThoughDealing", "MORE", 10 }) }),
	case("nothing as though dealing", { rows = with({ "mods", "ChillAsThoughDealing", "MORE", -100 }, { "mods", "ShockAsThoughDealing", "MORE", -100 }) }),
	case("too weak", { scale = 0.001 }),
	case("knockback", { rows = with({ "mods", "Knockback", "FLAG", true }, { "mods", "EnemyKnockbackDistance", "INC", 37 }) }),
	case("knockback by the enemy", { rows = with({ "enemy", "SelfKnockbackChance", "BASE", 12.5 }, { "mods", "EnemyKnockbackDistance", "MORE", 14 }) }),
	case("stun threshold", { rows = with({ "mods", "EnemyStunThreshold", "INC", -91.3 }, { "enemy", "EnemyStunThreshold", "INC", -31.3 }) }),
	case("stun threshold at the limit", { rows = with({ "mods", "EnemyStunThreshold", "INC", -75 }) }),
	case("stun duration", { data = { baseStunDuration = 0.77 }, rows = with({ "mods", "EnemyStunDurationOnCrit", "INC", 33.3 }, { "mods", "EnemyStunDuration", "INC", 12.1 }, { "mods", "EnemyStunDuration", "MORE", 7 }, { "mods", "DoubleEnemyStunDurationChance", "BASE", 31 }, { "enemy", "StunRecovery", "INC", 17 }) }),
	case("double stun", { rows = with({ "mods", "DoubleEnemyStunDurationChance", "BASE", 80 }, { "enemy", "SelfDoubleStunDurationChance", "BASE", 30 }) }),
	case("exposure", { rows = with({ "mods", "FireExposureChance", "BASE", 5 }, { "mods", "ColdExposureChance", "BASE", 5 }) }),
	case("every exposure", { rows = with({ "mods", "InflictExposure", "FLAG", true }) }),
	case("never a crit", { deal = { Fire = true }, scale = 0.001, rows = { { "mods", "NeverCrit", "FLAG", true }, { "mods", "EnemyIgniteChance", "BASE", 5, 0, 0, C("CriticalStrike") } } }),
	case("pin instead of buildup", { rows = with({ "mods", "PinBuildupInsteadOfHeavyStunBuildup", "FLAG", true }, { "mods", "EnemyHeavyStunBuildup", "INC", 41 }, { "mods", "EnemyHeavyStunBuildup", "MORE", 11 }, { "enemy", "StunBuildup", "INC", 13 }, { "enemy", "HeavyStunBuildup", "MORE", 9 }) }),
	case("poise", { rows = with({ "enemy", "PoiseThreshold", "INC", 13.7 }, { "enemy", "EnemyAilmentThreshold", "MORE", 21.3 }, { "enemy", "EnemyStunThreshold", "INC", 33.7 }, { "enemy", "PinThreshold", "INC", -11.7 }, { "enemy", "FreezeThreshold", "MORE", 9 }) }),
	case("debuff that expires", { debuff = 1.2345 }),
	case("both hands", { flags = { hit = true, fakeHit = false, bothWeaponAttack = true }, rows = with({ "mods", "BleedCanStack", "FLAG", true }, { "mods", "PoisonCanStack", "FLAG", true }, { "mods", "PoisonStacks", "BASE", 4 }, { "mods", "BleedStacks", "BASE", 1 }),
		hand = { PhysicalStoredHitMax = 1234.5, ChaosStoredHitMax = 777.7, CritChance = 11.3, HitChance = 71.7 } }),
	case("combined hits", { flags = { hit = true, fakeHit = false, bothWeaponAttack = true }, data = { combinesHitsWhenDualWielding = true }, rows = with({ "mods", "BleedCanStack", "FLAG", true }, { "mods", "IgniteCanStack", "FLAG", true }) }),
	case("one hand", { flags = { hit = true, fakeHit = false, bothWeaponAttack = false }, rows = with({ "mods", "BleedCanStack", "FLAG", true }) }),
	-- The first hand bleeds, the other one poisons. Its output stays without the other ailment.
	case("other hands", { flags = { hit = true, fakeHit = false, bothWeaponAttack = true }, rows = { { "mods", "BleedChance", "BASE", 33, 0, 0, C("MainHandAttack") }, { "mods", "PoisonChance", "BASE", 44, 0, 0, C("OffHandAttack") }, { "mods", "CannotIgnite", "FLAG", true, 0, 0, C("OffHandAttack") } } }),
	case("a stacks output", { output = { PoisonStacks = 3, BleedStacks = 0.5 }, flags = { hit = true, fakeHit = false, bothWeaponAttack = true }, hand = { PhysicalStoredHitMax = 1234.5, ChaosStoredHitMax = 777.7 },
		rows = with({ "mods", "PoisonCanStack", "FLAG", true }, { "mods", "PoisonStacks", "BASE", 4 }) }),
	case("old outputs", { output = { PhysicalBleedChance = 12.5, BurningGroundDPS = 1e9, BleedStoredDamage = 5 }, rows = { { "player", "DropsBurningGround", "BASE", 5 } } }),
	case("chance of a type", { output = { PhysicalBleedChance = 12.5 }, rows = { { "mods", "CannotBleed", "FLAG", true } } }),
	case("decay interaction", { output = { DecayUptimeRatio = 37.5 }, skill = { decayInflicted = 12.25 } }),
	case("decay without a value", { output = { DecayUptimeRatio = 0 }, change = function(ctx) ctx.skill.decayInflicted = nil end }),
	case("decay without chaos damage", { data = { decay = 100 }, deal = { Physical = true } }),
	case("fixed multipliers", { data = { decay = 100 }, rows = with({ "mods", "DotMultiplier", "OVERRIDE", 13 }, { "player", "DropsBurningGround", "BASE", 100 }, { "player", "DotMultiplier", "BASE", 17 }, { "player", "FireDotMultiplier", "BASE", 19 }) }),
	case("burning ground without fire", { deal = { Cold = true }, rows = { { "player", "DropsBurningGround", "BASE", 100 } } }),
	case("resistances above the cap", { config = { enemyFireResist = 120, enemyChaosResist = 91, enemyPhysicalResist = 97 }, rows = with({ "enemy", "FireResist", "OVERRIDE", 130 }, { "enemy", "ChaosResist", "OVERRIDE", 130 }, { "enemy", "PhysicalResist", "OVERRIDE", 130 }) }),
	case("crits without ailments", { output = { CritChance = 100 }, rows = with({ "mods", "AilmentsAreNeverFromCrit", "FLAG", true }) }),
	-- The cfg of the skill has the flag, those of the hands do not.
	case("crits of the hands that shock", { deal = { Lightning = true }, output = { LightningHitAverage = 0 }, rows = with({ "mods", "AilmentsAreNeverFromCrit", "FLAG", true, 0, 0, C("MainHandAttack", true), C("OffHandAttack", true) }) }),
	case("little chances", { deal = { Fire = true }, output = { CritChance = 12.5 }, rows = with({ "mods", "FireExposureChance", "BASE", 0.5 }, { "enemy", "SelfKnockbackChance", "BASE", 0.5 }, { "enemy", "Multiplier:BleedStacks", "BASE", 0.5 }, { "enemy", "Multiplier:IgniteStacks", "BASE", 0.5 },
		{ "mods", "IgniteDpsAsBurningGround", "MAX", 0.5 }, { "mods", "DoubleEnemyStunDurationChance", "BASE", 0.75 }, { "mods", "EnemyStunThreshold", "INC", -75.5 }) }),
	case("cannot but can", { rows = with({ "mods", "CannotFreeze", "FLAG", true }, { "mods", "LightningCanFreeze", "FLAG", true }, { "mods", "CannotPin", "FLAG", true }, { "mods", "FireCanPin", "FLAG", true }) }),
	case("only crits shock", { deal = { Lightning = true }, output = { LightningStoredHitMin = 0, LightningStoredHitMax = 0 }, rows = { { "mods", "NeverCrit", "FLAG", true } } }),
	case("short durations", { rows = with({ "mods", "EnemyAilmentDuration", "INC", -80 }) }),
	case("negative durations", { rows = with({ "mods", "EnemyAilmentDuration", "INC", -130 }) }),
	case("chilling area without cold", { deal = { Fire = true }, types = { "ChillingArea" }, rows = with({ "mods", "EnemyChillMagnitude", "INC", 33 }, { "mods", "AilmentMagnitude", "INC", 9 }, { "mods", "EnemyChillMagnitude", "MORE", 21 }, { "mods", "EnemyChillDuration", "INC", 13 }) }),
	case("surely knocked back", { rows = with({ "mods", "Knockback", "FLAG", true }, { "enemy", "SelfKnockbackChance", "BASE", 12.5 }) }),
	case("longer stuns", { rows = with({ "mods", "EnemyStunDuration", "INC", 37 }) }),
	case("longer stuns of crits", { output = { CritChance = 100 }, rows = with({ "mods", "EnemyStunDurationOnCrit", "INC", 2.581 }) }),
	case("another hand", { flags = { hit = true, fakeHit = false, bothWeaponAttack = false }, hand = { PhysicalStoredHitMax = 1234.5, CritChance = 11.3, HitChance = 71.7 }, rows = with({ "mods", "BleedCanStack", "FLAG", true }) }),
	case("results of the hands", { deal = {}, output = { BleedDPS = 7.3, PoisonDPS = 5.1, BleedStacks = 0.5, PoisonStacks = 3 }, hand = { BleedDPS = 12.1, PoisonDPS = 23.3 }, clear = { "BleedStacksMax", "PoisonStacksMax" }, flags = { hit = true, fakeHit = false, bothWeaponAttack = true } }),
	case("cfgs of the burning ground", { rows = told({ "Damage", "INC", "player" }, { "FireDotMultiplier", "BASE", "player" }, { "DotMultiplier", "BASE", "player" }, { "FireDamageTaken", "INC", "enemy" }, { "FireResist", "BASE", "enemy" }), change = function(ctx) add(ctx, { { "player", "DropsBurningGround", "BASE", 71.3 } }) end }),
	case("threshold of 0", { deal = { Fire = true }, rows = { { "enemy", "EnemyAilmentThreshold", "INC", -100 }, { "enemy", "PoiseThreshold", "INC", -100 } } }),
	case("threshold and damage of 0", { deal = {}, rows = with({ "enemy", "EnemyAilmentThreshold", "INC", -100 }, { "enemy", "PoiseThreshold", "INC", -100 }) }),
	case("negative threshold", { rows = with({ "enemy", "EnemyAilmentThreshold", "INC", -130 }, { "enemy", "PoiseThreshold", "INC", -130 }) }),
	-- Rust refuses these.
	case("resistance of a party member", { refused = "resistance of a party member", rows = with({ "party", "EnemyFireResistEqualToYours", "FLAG", true }, { "party", "EnemyPhysicalResistEqualToYours", "FLAG", true }),
		change = function(ctx) put(ctx.env.partyMembers.output, { FireResist = 31.7, PhysicalResist = 7.7 }) end }),
	case("order of pairs()", { refused = "a modifier depends on the order of Chill and Shock in pairs()", rows = with({ "mods", "EnemyShockMagnitude", "INC", 1, 0, 0, { type = "PerStat", stat = "ChillDuration" } }) }),
}
-- Numbers that show the order of the operations
for i = 1, 12 do
	local n = i / 7
	CASES[#CASES + 1] = case("rounding " .. i, { scale = 21.3 + n, debuff = 0.7 + n / 3, data = { decay = 31.7 + n }, output = { CritChance = 17.3 + n, HitChance = 83.9 + n, DpsMultiplier = 1.03 + n / 9 }, hand = { CritChance = 23.1 - n, PhysicalStoredHitMax = 1234.5 + n, HitChance = 71.7 + n },
		rows = with({ "mods", "EnemyAilmentDuration", "INC", 13.3 + n }, { "enemy", "SelfAilmentDuration", "MORE", 7.7 + n }, { "mods", "BleedFaster", "INC", 11.1 + n }, { "mods", "PoisonSlower", "INC", 17.9 + n }, { "mods", "AilmentEffect", "INC", 19.7 + n }, { "enemy", "DamageTaken", "INC", 23.3 + n },
			{ "mods", "IgniteDpsAsBurningGround", "MAX", 31.7 + n }, { "mods", "PoisonDpsAsCausticGround", "MAX", 41.3 + n }, { "mods", "BleedCanStack", "FLAG", true }, { "mods", "PoisonCanStack", "FLAG", true }, { "mods", "Damage", "INC", 27.7 + n }, { "mods", "ChaosDamage", "MORE", 12.9 + n },
			{ "mods", "ChaosDotMultiplier", "BASE", 14.3 + n }, { "player", "DropsBurningGround", "BASE", 5e4 + n }, { "player", "Damage", "INC", 33.1 + n }, { "player", "FireDamage", "MORE", 9.3 + n }, { "player", "FireDotMultiplier", "BASE", 7.7 + n }, { "enemy", "FireResist", "BASE", 13.7 + n }) })
end

-- Late states: every modifier that the section asks for depends on one output of the section, so a query on the
-- wrong side of its write gives another value.
local PAIRS = { "ChillChance", "ChillDuration", "ChillEffectMod", "ShockChance", "ShockDuration", "ShockEffectMod" }
M.pairs = PAIRS
local function late(stat, kinds, other)
	local rows = other and { { "mods", "Cannot" .. other, "FLAG", true } } or {}
	for _, entry in ipairs(G) do
		local store, own, names = unpack(entry)
		for _, name in ipairs(names) do
			for _, kind in ipairs(own) do
				if kinds[kind] and not name:find("Cannot") and not name:find("NeverCrit") and not name:find("NeverFromCrit") and not rows[store .. name .. kind] then
					rows[store .. name .. kind] = true
					local value = 1 + #rows % 29 / 7
					if kind == "FLAG" then
						rows[#rows + 1] = { store, name, kind, true, 0, 0, { type = "StatThreshold", stat = stat, threshold = 1e-9 } }
					else
						rows[#rows + 1] = { store, name, kind, value, 0, 0, { type = "PerStat", stat = stat, div = 1e-9, limit = value, limitTotal = true, actor = store == "enemy" and "player" or nil } }
					end
				end
			end
		end
	end
	for _, row in ipairs({ { "mods", "BleedChance", "BASE", 41 }, { "mods", "PoisonChance", "BASE", 43 }, { "mods", "IgniteCanStack", "FLAG", true }, { "mods", "BleedCanStack", "FLAG", true }, { "mods", "PoisonCanStack", "FLAG", true }, { "player", "DropsBurningGround", "BASE", 71 } }) do rows[#rows + 1] = row end
	return rows
end
local function lateCase(name, stat, kinds, other)
	CASES[#CASES + 1] = case(name .. " " .. stat, { scale = 21, data = { decay = 33 }, clear = { stat }, types = name == "late area" and { "ChillingArea" } or nil, rows = late(stat, kinds, other) })
end
local NUMBERS, REST = { INC = true, MORE = true, BASE = true }, { FLAG = true, OVERRIDE = true, MAX = true }
for _, stat in ipairs(WRITTEN) do
	lateCase("late", stat, NUMBERS)
	lateCase("late flags", stat, REST)
end
for _, stat in ipairs(PAIRS) do
	lateCase("late", stat, NUMBERS, stat:find("Chill") and "Shock" or "Chill")
	lateCase("late flags", stat, REST, stat:find("Chill") and "Shock" or "Chill")
end
lateCase("late area", "ChillSourceEffect", NUMBERS)
lateCase("late area", "ChillEffectMod", NUMBERS, "Shock")

-- Every query with the cfg of the skill, the pass, the ailment, Decay or none sees other modifiers. Numbers add up, so
-- one state has all of them. A flag that is set hides the others, so each state has one.
local PROBES = { { "main hand", 0, 0, C("MainHandAttack") }, { "off hand", 0, 0, C("OffHandAttack") }, { "crit", 0, 0, C("CriticalStrike") }, { "damage over time", ModFlag.Dot }, { "hit", ModFlag.Hit } }
local WITH = { hit = true, fakeHit = false, totem = true }
for at, entry in ipairs(G) do
	local store, kinds, names = unpack(entry)
	local seen = {}
	for _, kind in ipairs(kinds) do
		if not seen[kind] then
			seen[kind] = true
			local label = ("cfgs of %s %s, group %d"):format(kind, names[1], at)
			if NUMBERS[kind] then
				local rows = with({ "player", "DropsBurningGround", "BASE", 71.3 }, { "mods", "ActiveTotemLimit", "BASE", 2 }, { "mods", "BleedCanStack", "FLAG", true }, { "mods", "PoisonCanStack", "FLAG", true }, { "mods", "IgniteCanStack", "FLAG", true })
				for _, name in ipairs(names) do for _, row in ipairs({ telling(name, kind, store) }) do rows[#rows + 1] = row end end
				CASES[#CASES + 1] = case(label, { rows = rows, flags = WITH, data = { decay = 77.7 }, output = names[1] == "ActiveTotemLimit" and { HitSpeed = 0.01 } or nil })
			else
				for _, probe in ipairs(PROBES) do
					local rows = with({ "player", "DropsBurningGround", "BASE", 71.3 })
					for i, name in ipairs(names) do rows[#rows + 1] = { store, name, kind, kind == "FLAG" or 1 + i / 7, probe[2], probe[3] or 0, probe[4] } end
					CASES[#CASES + 1] = case(label .. ", " .. probe[1], { rows = rows, flags = WITH, data = { decay = 77.7 } })
					-- Alone, where one flag of a group hides another
					for _, name in ipairs(kind == "FLAG" and #names > 1 and #names < 10 and (probe[1] == "main hand" or probe[1] == "damage over time") and names or {}) do
						CASES[#CASES + 1] = case(("cfgs of %s, %s"):format(name, probe[1]), { rows = with({ store, name, kind, true, probe[2], 0, probe[4] }) })
					end
				end
			end
		end
	end
end
for _, probe in ipairs(PROBES) do
	local function row(store, name, kind, value) return { store, name, kind, value, probe[2], 0, probe[4] } end
	for _, entry in ipairs({
		{ "highest resistance", { config = { enemyFireResist = 83, enemyChaosResist = 84 }, rows = with(row("enemy", "DoNotChangeMaxResFromConfig", "FLAG", true), { "enemy", "FireResist", "OVERRIDE", 90 }, { "enemy", "ChaosResist", "OVERRIDE", 90 }) } },
		{ "bleeding of fire", { deal = { Fire = true, Lightning = true }, rows = with({ "mods", "FireCanBleed", "FLAG", true, 0, 0, C("CriticalStrike") }, row("mods", "FireCanBleed", "FLAG", true)) } },
		{ "poison of lightning", { deal = { Fire = true, Lightning = true }, rows = with({ "mods", "LightningCanPoison", "FLAG", true, 0, 0, C("CriticalStrike") }, row("mods", "LightningCanPoison", "FLAG", true)) } },
		{ "chance of a crit", { deal = { Lightning = true }, output = { LightningStoredHitMin = 0, LightningStoredHitMax = 0 }, rows = { row("mods", "NeverCrit", "FLAG", true) } } },
		{ "pin instead of buildup", { rows = with(row("mods", "PinBuildupInsteadOfHeavyStunBuildup", "FLAG", true), row("mods", "PinBuildupInsteadOfFreezeBuildup", "FLAG", true), { "mods", "EnemyHeavyStunBuildup", "INC", 41 }, { "mods", "EnemyFreezeBuildup", "INC", 47 }) } },
		{ "distance of the knockback", { rows = with({ "mods", "Knockback", "FLAG", true }, row("mods", "EnemyKnockbackDistance", "INC", 250)) } },
		{ "nothing as though dealing", { rows = with(row("mods", "ChillAsThoughDealing", "MORE", -100), row("mods", "ShockAsThoughDealing", "MORE", -100)) } },
		{ "crits that shock", { deal = { Lightning = true }, output = { LightningHitAverage = 0 }, rows = with(row("mods", "AilmentsAreNeverFromCrit", "FLAG", true)) } },
		{ "poise", { rows = with(row("mods", "CannotFreeze", "FLAG", true), { "mods", "LightningCanFreeze", "FLAG", true }, row("mods", "CannotPin", "FLAG", true), { "mods", "FireCanPin", "FLAG", true }) } },
		{ "highest magnitude of Chill", { deal = { Fire = true }, types = { "ChillingArea" }, rows = with(row("mods", "ChillMax", "OVERRIDE", 3)) } },
		{ "chilling area", { deal = { Fire = true }, types = { "ChillingArea" }, rows = with(row("mods", "EnemyChillMagnitude", "INC", 33), row("mods", "EnemyChillMagnitude", "MORE", 21)) } },
	}) do
		CASES[#CASES + 1] = case("cfgs of the " .. entry[1] .. ", " .. probe[1], entry[2])
	end
end
CASES[#CASES + 1] = case("duration of another type", { deal = { Fire = true, Lightning = true }, rows = with({ "mods", "FireCanBleed", "FLAG", true }, { "mods", "LightningCanPoison", "FLAG", true }, { "mods", "EnemyPhysicalAilmentDuration", "INC", 41 }, { "mods", "EnemyElementalAilmentDuration", "INC", 17 }) })
CASES[#CASES + 1] = case("results of the hands with a maximum", { deal = {}, output = { BleedDPS = 7.3, PoisonDPS = 5.1, BleedStacks = 0.5, PoisonStacks = 3, BleedStacksMax = 2.5, PoisonStacksMax = 7 }, hand = { BleedDPS = 12.1, PoisonDPS = 23.3 }, flags = { hit = true, fakeHit = false, bothWeaponAttack = true } })
M.named = #CASES

---------------------------------------------------------------------------
-- Random states

local seed
local function random(n)
	seed = (seed * 1103515245 + 12345) % 2147483648
	return math.floor(seed / 65536) % n + 1
end
local function pick(list) return list[random(#list)] end
local function chance(percent) return random(100) <= percent end
local FLAG_BITS = { 0, 0, 0, 0, 0, 0, ModFlag.Dot, ModFlag.Ailment, ModFlag.Attack, ModFlag.Hit, ModFlag.Melee, ModFlag.MeleeHit, ModFlag.Weapon1H, ModFlag.Weapon }
local WORDS = { 0, 0, 0, 0, 0, 0, 0, KeywordFlag.Bleed, KeywordFlag.Poison, KeywordFlag.Ignite, KeywordFlag.Ailment, KeywordFlag.PhysicalDot, KeywordFlag.ChaosDot, KeywordFlag.FireDot, KeywordFlag.Attack, KeywordFlag.Hit }
local function amount() return (random(19999) - 7000) / 137 end
local function randomTag()
	local kind = random(10)
	if kind <= 4 then return nil end
	if kind == 5 then return C("CriticalStrike", chance(50)) end
	if kind == 6 then return C(pick({ "MainHandAttack", "OffHandAttack", "BleedAggravated", "SingleBleed", "SinglePoison", "SingleIgnite" }), chance(30)) end
	if kind == 7 then return { type = "StatThreshold", stat = pick(WRITTEN), threshold = random(60), upper = chance(50) } end
	return { type = "PerStat", stat = pick(WRITTEN), div = random(40), limit = 40, limitTotal = true }
end
local function randomCase(at)
	seed = at * 7919 + 13
	for _ = 1, 5 do random(2) end
	local rows = {}
	for _ = 1, 25 + random(45) do
		local store, kinds, names = unpack(pick(G))
		local kind, value = pick(kinds), amount()
		-- Few flags forbid something, and most depend on something.
		local name = pick(names)
		if kind == "FLAG" then
			value = true
			if name:find("Cannot") and chance(60) then name = "Knockback" end
		elseif kind == "OVERRIDE" then
			value = chance(10) and 0 or math.abs(value)
		elseif kind == "MORE" then
			value = math.max(value, -60)
		elseif kind == "BASE" and name:find("Chance") then
			value = math.abs(value)
		end
		local tag = randomTag()
		-- A flag cannot be multiplied.
		if kind == "FLAG" and tag and tag.type == "PerStat" then tag = nil end
		rows[#rows + 1] = { store, name, kind, value, pick(FLAG_BITS), pick(WORDS), tag }
	end
	local hand = {}
	for name, value in pairs(damage(1)) do hand[#hand + 1] = name end
	table.sort(hand)
	local first = {}
	for _, name in ipairs(hand) do if chance(40) then first[name] = math.abs(amount()) end end
	local output = { CritChance = pick({ 0, 5, 37.5, 61.7, 100 }), HitChance = pick({ 100, 91.3, 50 }), DpsMultiplier = pick({ 1, 2, 0.93 }), Speed = pick({ 0, 0.7, 1.33, 7.1 }) }
	if chance(30) then output.HitSpeed = pick({ 0, 0.9, 3.7 }) end
	if chance(25) then output.Cooldown = pick({ 0, 2.5, 8, false }) end
	if chance(25) then output.HitTime = pick({ 0.5, 3.3 }) end
	if chance(20) then output.DecayUptimeRatio = 50 end
	local deal = {}
	for _, kind in ipairs(TYPES) do deal[kind] = chance(85) end
	return { name = "random " .. at, random = true, rows = rows, scale = pick({ 0.3, 11, 43, 211 }), output = output, hand = first, deal = deal, overTime = chance(90), effective = chance(85),
		clear = chance(20) and { pick(TYPES) .. pick({ "StoredHitMin", "StoredHitMax", "StoredCritMin", "StoredCritMax", "EffMult" }) } or nil,
		flags = { hit = chance(90), fakeHit = chance(10), totem = chance(15), bothWeaponAttack = chance(60), gasCloudPoison = chance(8), necroticPoison = chance(8) },
		data = { aggravateBleedingOnHitChance = pick({ 0, 60, 100, 130 }), bleedDurationIsSkillDuration = chance(15), igniteDurationIsSkillDuration = chance(15), duration = pick({ 0, 3.3, 11 }), triggeredOnDeath = chance(8),
			baseStunDuration = chance(20) and 0.5 or nil, combinesHitsWhenDualWielding = chance(20), decay = chance(40) and 77.3 or nil },
		skill = { fakeHitAilment = pick({ "Ignite", "Shock", "Bleed", "Poison" }), decayInflicted = 7.7 }, config = { ailmentMode = chance(15) and "CRIT" or nil, enemyFireResist = pick({ 0, 60, 80 }) },
		types = chance(15) and { "ChillingArea" } or nil, debuff = pick({ 1, 1, 1.25, 0.8137 }) }
end

function M.case(at)
	local made = CASES[at] or randomCase(at)
	return { name = made.name, refused = made.refused, random = made.random, apply = function(...) return apply(made, ...) end }
end
return M
