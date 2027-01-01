-- The made states of section O-g for shadow_ailment.lua: first those with a name, then random ones, the same in
-- every run. Saving a state and changing it is that of shadow_ailment_cases.lua.
local calcs, chain, shallow, folder = ...
local common = assert(loadfile(folder .. "shadow_ailment_cases.lua"))(calcs, chain, shallow)
local M = { save = common.save }
local TYPES = calcs.damageQueries.types
local AILMENTS = { "Bleed", "Poison", "Ignite" }
-- costs.order without the costs per minute
local COSTS = { "Mana", "Life", "ES", "Ward", "Soul", "Rage", "ManaPercent", "ESPercent", "LifePercent", "WardPercent" }

---------------------------------------------------------------------------
-- What the section asks for

-- { store, kinds, names }, in groups that the random states choose from alike
local G = {}
local function group(store, kinds, names) G[#G + 1] = { store, kinds, names } end
local function each(pattern, list, other)
	local names = {}
	for _, a in ipairs(list) do
		for _, b in ipairs(other or { "" }) do names[#names + 1] = (pattern:gsub("[<>]", { ["<"] = a, [">"] = b })) end
	end
	return names
end
local NUMBER, FLAGS, BASE = { "INC", "MORE" }, { "FLAG" }, { "BASE" }
local DEFENCES = { "Armour", "Evasion", "EnergyShield" }
group("enemy", NUMBER, { "DamageTaken", "DamageTakenOverTime", "ElementalDamageTaken" })
group("enemy", NUMBER, each("<DamageTaken", TYPES))
group("enemy", NUMBER, each("<DamageTakenOverTime", TYPES))
group("enemy", BASE, { "PhysicalDamageReduction" })
group("enemy", { "BASE", "INC", "MORE", "BASE", "OVERRIDE" }, { "LightningResist", "ColdResist", "FireResist", "ChaosResist", "ElementalResist" })
group("enemy", FLAGS, { "DoNotChangeMaxResFromConfig" })
group("env", FLAGS, each("Enemy<ResistEqualToYours", TYPES))
group("mods", NUMBER, { "Damage", "ElementalDamage" })
group("mods", NUMBER, each("<Damage", TYPES))
group("mods", { "BASE", "BASE", "OVERRIDE" }, { "DotMultiplier" })
group("mods", BASE, each("<DotMultiplier", TYPES))
group("mods", NUMBER, { "AuraEffect", "Magnitude" })
group("mods", FLAGS, { "dotIsHeraldOfAsh", "DotCanStack", "dotIsBurningGround", "dotIsCausticGround", "DotCanStackAsTotems" })
group("mods", FLAGS, { "HasSeals", "DamageSeal", "UseMaxUnleash" })
group("env", FLAGS, { "EnergyShieldProtectsMana" })
group("mods", BASE, { "TraumaSelfDamageTakenLife", "Multiplier:TraumaStacks", "Multiplier:SacrificialFlame" })
group("mods", BASE, each("<DamageTakenAs>", { "Physical", "Fire" }, TYPES))
group("mods", BASE, each("<DamageFromHitsTakenAs>", { "Physical", "Fire" }, TYPES))
group("mods", BASE, each("ElementalDamageTakenAs<", TYPES))
group("mods", BASE, each("ElementalDamageFromHitsTakenAs<", TYPES))
group("mods", NUMBER, { "DamageTaken", "DamageTakenWhenHit", "ElementalDamageTaken", "ElementalDamageTakenWhenHit" })
group("mods", NUMBER, each("<DamageTaken", TYPES))
group("mods", NUMBER, each("<DamageTakenWhenHit", TYPES))
group("mods", FLAGS, each("SelfIgnoreBase<DamageReduction", TYPES))
group("mods", FLAGS, each("SelfIgnore<Resistance", TYPES))
group("mods", FLAGS, each("<DoesNotApplyTo>DamageTaken", DEFENCES, TYPES))
group("mods", BASE, each("<AppliesTo>DamageTaken", DEFENCES, TYPES))
group("mods", NUMBER, { "ParryDebuffMagnitude", "ParryDebuffDuration", "ParryRangeNonProj", "ParryRangeProj" })
group("enemy", NUMBER, { "BuffExpireFaster" })

-- Outputs that the section writes, so that a modifier which reads one shows when it was written
local WRITTEN = { "TotalDotInstance", "DecayBonusUptime", "TotalDot", "TotalDotCalcSection", "BurningGroundDPS", "CausticGroundDPS", "SelfHitDamage", "CombinedDPS", "CombinedAvg",
	"WithDotDPS", "WithBleedDPS", "WithPoisonDPS", "WithIgniteDPS", "CombinedAvgToMonsterLife", "ParryDebuffMagnitudeMod", "ParryDebuffDuration", "ParryRangeNonProj", "ParryRangeProj",
	"TotalDotDPS", "CullingDPS", "ReservationDPS" }
for _, list in ipairs({ each("<DotEffMult", TYPES), each("<Dot", TYPES), each("<PerSecondCost", COSTS) }) do
	for _, name in ipairs(list) do WRITTEN[#WRITTEN + 1] = name end
end
M.written = WRITTEN

---------------------------------------------------------------------------
-- Cases, with the fields of shadow_ailment_cases.lua

local function merged(a, b)
	local all = shallow(a)
	for key, value in pairs(b or {}) do all[key] = value end
	return all
end
local ALL_TYPES = { Physical = true, Lightning = true, Cold = true, Fire = true, Chaos = true }
-- Every number is one of its own, so that a wrong one shows.
local OUTPUT = { TotalDPS = 1234.5, AverageDamage = 765.4, Speed = 1.37, Duration = 3.3, DpsMultiplier = 1.07, CullMultiplier = 1.13, ReservationDpsMultiplier = 1.21,
	BleedDPS = 17.3, PoisonDPS = 23.9, IgniteDPS = 31.1, BleedDamage = 117.3, PoisonDamage = 123.9, IgniteDamage = 131.1, DecayDPS = 41.7, Repeats = false, Cooldown = false,
	Armour = 1234, Evasion = 2345, EnergyShield = 345, ArmourDefense = 0.17 }
for i, kind in ipairs(TYPES) do
	OUTPUT["Base" .. kind .. "DamageReduction"], OUTPUT["Base" .. kind .. "DamageReductionWhenHit"] = 3.1 + i, 5.3 + 2 * i
	OUTPUT[kind .. "Resist"], OUTPUT[kind .. "ResistWhenHit"], OUTPUT[kind .. "DamageReductionMax"] = 11.7 + 3 * i, 13.1 + 5 * i, 90
end
for i, resource in ipairs(COSTS) do OUTPUT[resource .. "HasCost"], OUTPUT[resource .. "Cost"], OUTPUT[resource .. "PerSecondHasCost"] = false, 7.3 + i, false end
-- What only a part of the skills has is nil, unless a case has it.
local CLEAR = { "TotalPoisonDPS", "TotalIgniteDPS", "TotalBleedDPS", "BurningGroundDPS", "CausticGroundDPS", "DecayUptimeRatio", "TrapThrowingSpeed", "MineLayingSpeed", "TrapCooldown",
	"TotemPlacementSpeed", "EffectiveReloadTime", "EffectiveBoltCount", "TotalFiringTime", "BurningGroundFromIgnite", "CausticGroundFromPoison" }
for _, list in ipairs({ each("<Dot", TYPES), each("<PerSecondCost", COSTS) }) do for _, name in ipairs(list) do CLEAR[#CLEAR + 1] = name end end
local OFF = { trap = false, mine = false, totem = false, impale = false, bleed = false, poison = false, ignite = false, bleedCanStack = false, poisonCanStack = false, igniteCanStack = false, monsterExplode = false, dot = false }
local KEEP = { dotIsArea = true, dotIsProjectile = true, dotIsSpell = true, dotIsAttack = true, dotIsHit = true }
local DOTS = { PhysicalDot = 101.3, LightningDot = 103.7, ColdDot = 107.1, FireDot = 109.9, ChaosDot = 113.3 }
local PARRY = { parryDebuffBaseMagnitude = 50, parryDebuffDuration = 2.3, parryRangeNonProj = 1.7, parryRangeProj = 2.9 }
local OTHER = { showAverage = true, hitTimeOverride = true, PhysicalDotIfDecay = true, ChaosDotIfDecay = true, fireDamagePerFlame = true }

local function apply(case, ctx, passList, canDeal, ...)
	if ctx.actor ~= ctx.env.player then
		-- For the seals of a minion, Lua reads the main skill of the player, and Rust refuses.
		if case.minion then
			ctx.env.player.mainSkill.skillData.hitTimeOverride = 4.7
		else
			local rows = {}
			for _, row in ipairs(case.rows or {}) do if row[2] ~= "HasSeals" then rows[#rows + 1] = row end end
			case = merged(case, { rows = rows })
		end
	end
	for _, name in ipairs(CLEAR) do ctx.actor.output[name] = nil end
	for name, value in pairs(OUTPUT) do ctx.actor.output[name] = value end
	for name, value in pairs(OFF) do ctx.flags[name] = value end
	for _, keys in ipairs({ KEEP, DOTS, PARRY, OTHER }) do for key in pairs(keys) do ctx.skill.skillData[key] = nil end end
	ctx.skill.skillTypes[SkillType.Aura], ctx.skill.skillTypes[SkillType.RemoteMined] = nil, nil
	if case.masks then ctx.skill.skillCfg.flags = case.masks end
	if case.words then ctx.skill.skillCfg.keywordFlags = case.words end
	return common.apply(case, ctx, passList, canDeal, ...)
end
local function case(name, fields)
	fields.name = name
	for key, value in pairs({ deal = ALL_TYPES, overTime = true, effective = true, quantity = 1, life = 543.2 }) do if fields[key] == nil then fields[key] = value end end
	return fields
end
local function plus(rows, ...)
	local all = shallow(rows)
	for _, row in ipairs({ ... }) do all[#all + 1] = row end
	return all
end
-- What the cfgs differ in
local EVERY = ModFlag.Area + ModFlag.Projectile + ModFlag.Spell + ModFlag.Attack + ModFlag.Hit
local WORDS = KeywordFlag.Hit + KeywordFlag.Chaos
local function told(...)
	local rows = {}
	for _, entry in ipairs({ ... }) do
		local name, kind, store = unpack(entry)
		for i, flag in ipairs({ "Area", "Projectile", "Spell", "Attack", "Hit", "Dot", "Weapon1H" }) do rows[#rows + 1] = { store or "mods", name, kind, 7.3 + 2 * i, ModFlag[flag] } end
		for i, word in ipairs({ "Hit", "Chaos", "PhysicalDot", "LightningDot", "ColdDot", "FireDot", "ChaosDot" }) do rows[#rows + 1] = { store or "mods", name, kind, 23.9 + 3 * i, 0, KeywordFlag[word] } end
	end
	return rows
end
local ASKED = { { "Damage", "INC" }, { "FireDamage", "MORE" }, { "ElementalDamage", "INC" }, { "DotMultiplier", "BASE" }, { "FireDotMultiplier", "BASE" }, { "DamageTaken", "INC", "enemy" }, { "FireDamageTaken", "MORE", "enemy" },
	{ "ElementalDamageTaken", "INC", "enemy" }, { "FireResist", "BASE", "enemy" }, { "AuraEffect", "INC" }, { "Magnitude", "INC" } }
local ALL_COSTS, COSTLESS = {}, {}
for _, resource in ipairs(COSTS) do ALL_COSTS[resource .. "HasCost"], COSTLESS[resource .. "HasCost"], COSTLESS[resource .. "Cost"] = true, true, 0 end
local STACK, BURNING, CAUSTIC = { "mods", "DotCanStack", "FLAG", true }, { "mods", "dotIsBurningGround", "FLAG", true }, { "mods", "dotIsCausticGround", "FLAG", true }
local SHIELD = { "env", "EnergyShieldProtectsMana", "FLAG", true }
local SEALS = { { "mods", "HasSeals", "FLAG", true }, { "mods", "DamageSeal", "FLAG", true }, { "mods", "UseMaxUnleash", "FLAG", true } }
local FLAME = { { "mods", "Multiplier:SacrificialFlame", "BASE", 3 } }
local TRAUMA = { { "base", "HasTrauma", "FLAG", true }, { "mods", "TraumaSelfDamageTakenLife", "BASE", 37.7 }, { "mods", "Multiplier:TraumaStacks", "BASE", 5 } }
local TOTALS = { TotalBleedDPS = 217.3, TotalPoisonDPS = 223.9, TotalIgniteDPS = 231.1 }
local AILING = { bleed = true, poison = true, ignite = true }
local function stacks(...)
	local flags = shallow(AILING)
	for _, name in ipairs({ ... }) do flags[name .. "CanStack"] = true end
	return flags
end
local function armour(name, value) return { "mods", name .. "AppliesToFireDamageTaken", "BASE", value } end

local CASES = {
	-- The damage over time of one instance
	case("every type", { data = DOTS }),
	case("cfgs", { data = DOTS, masks = EVERY, words = WORDS, types = { "Aura" }, rows = told(unpack(ASKED)) }),
	case("cfgs that keep their flags", { data = merged(DOTS, KEEP), masks = EVERY, words = WORDS, types = { "Aura" }, rows = told(unpack(ASKED)) }),
	case("cfgs of Herald of Ash", { data = DOTS, masks = EVERY, words = WORDS, rows = plus(told(unpack(ASKED)), { "mods", "dotIsHeraldOfAsh", "FLAG", true }) }),
	case("cfgs with the part and the slot of the skill", { data = DOTS, change = function(ctx) ctx.skill.skillCfg.skillPart, ctx.skill.skillCfg.slotName = 2, "Weapon 1" end, rows = {
		{ "mods", "Damage", "INC", 17, 0, 0, { type = "SkillPart", skillPart = 2 } }, { "mods", "Damage", "INC", 31, 0, 0, { type = "SlotName", slotName = "Weapon 1" } } } }),
	case("cfgs of cold damage", { data = DOTS, masks = EVERY, words = WORDS, rows = told({ "ColdDamage", "INC" }, { "ColdDotMultiplier", "BASE" }, { "ColdDamageTakenOverTime", "INC", "enemy" }, { "ColdResist", "BASE", "enemy" }) }),
	case("nothing", {}),
	case("damage of 0", { data = { FireDot = 0, ColdDot = -5 } }),
	case("little damage", { data = { FireDot = 0.5 } }),
	case("types that cannot deal damage", { data = DOTS, deal = { Fire = true } }),
	case("types that cannot, with an output", { data = DOTS, deal = { Fire = true }, output = { ColdDot = 17.7 } }),
	case("a small output", { deal = { Fire = true }, output = { ColdDot = 0.5 } }),
	case("no damage over time", { data = DOTS, overTime = false }),
	case("old damage", { data = DOTS, output = { FireDot = 50.3, ColdDot = 0, ChaosDot = false, TotalDotInstance = 1e6 } }),
	case("old damage without a base", { output = { FireDot = 50.3, PhysicalDot = -3 } }),
	case("capped instance", { data = merged(DOTS, { FireDot = 1e9 }), output = { ChaosDot = 1e9 } }),
	case("extra damage with Decay", { data = merged(DOTS, { ChaosDotIfDecay = 71.7, PhysicalDotIfDecay = 7.7 }), output = { DecayUptimeRatio = 37.3 } }),
	case("extra damage without Decay", { data = { ChaosDotIfDecay = 71.7 } }),
	case("extra damage that the skill cannot deal", { data = { ChaosDotIfDecay = 71.7 }, output = { DecayUptimeRatio = 50 }, deal = { Fire = true } }),
	case("not effective", { data = DOTS, effective = false }),
	case("damage taken", { data = DOTS, rows = { { "enemy", "DamageTaken", "INC", 13.3 }, { "enemy", "DamageTakenOverTime", "MORE", 7.7 }, { "enemy", "ElementalDamageTaken", "INC", 11.1 }, { "enemy", "ElementalDamageTaken", "MORE", 9.9 },
		{ "enemy", "ChaosDamageTaken", "INC", 17.3 }, { "enemy", "LightningDamageTakenOverTime", "MORE", 19.1 }, { "enemy", "PhysicalDamageTaken", "INC", 21.7 } } }),
	case("reduction of physical damage", { data = DOTS, rows = { { "enemy", "PhysicalDamageReduction", "BASE", 31.7 }, { "enemy", "PhysicalResist", "BASE", 17 } } }),
	case("reduction above the cap", { data = DOTS, rows = { { "enemy", "PhysicalDamageReduction", "BASE", 131.7 } } }),
	case("negative reduction", { data = DOTS, rows = { { "enemy", "PhysicalDamageReduction", "BASE", -31.7 } } }),
	case("a little reduction", { data = DOTS, rows = { { "enemy", "PhysicalDamageReduction", "BASE", 0.3 } } }),
	case("resistances", { data = DOTS, config = { enemyFireResist = 83 }, rows = { { "enemy", "FireResist", "OVERRIDE", 90 }, { "enemy", "ColdResist", "BASE", 41 }, { "enemy", "ElementalResist", "BASE", 13 }, { "enemy", "ChaosResist", "BASE", -57 },
		{ "env", "EnemyLightningResistEqualToYours", "FLAG", true } } }),
	case("increased damage", { data = DOTS, rows = { { "mods", "Damage", "INC", 13.3 }, { "mods", "ElementalDamage", "MORE", 7.7 }, { "mods", "FireDamage", "INC", 11.1 }, { "mods", "ChaosDamage", "MORE", 9.9 }, { "mods", "PhysicalDamage", "INC", 21.3 } } }),
	case("Herald of Ash", { data = DOTS, rows = { { "mods", "dotIsHeraldOfAsh", "FLAG", true }, { "mods", "Damage", "INC", 13.3 }, { "mods", "FireDamage", "INC", 11.1, ModFlag.Dot }, { "mods", "ElementalDamage", "INC", 17.7 } } }),
	case("multipliers", { data = DOTS, rows = { { "mods", "DotMultiplier", "BASE", 13.3 }, { "mods", "FireDotMultiplier", "BASE", 11.1 }, { "mods", "ChaosDotMultiplier", "BASE", 17.7 } } }),
	case("fixed multiplier", { data = DOTS, rows = { { "mods", "DotMultiplier", "OVERRIDE", 0 }, { "mods", "FireDotMultiplier", "BASE", 11.1 } } }),
	case("aura", { data = DOTS, types = { "Aura" }, rows = { { "mods", "AuraEffect", "INC", 13.3 }, { "mods", "Magnitude", "MORE", 11.1 } } }),
	case("aura of a mine", { data = DOTS, types = { "Aura", "RemoteMined" }, rows = { { "mods", "AuraEffect", "INC", 13.3 } } }),
	case("no aura", { data = DOTS, types = { "RemoteMined" }, rows = { { "mods", "AuraEffect", "INC", 13.3 } } }),
	-- All instances
	case("stacks", { data = DOTS, rows = { STACK }, quantity = 3 }),
	case("stacks of a mine", { data = DOTS, rows = { STACK }, words = KeywordFlag.Mine + KeywordFlag.Trap, output = { MineLayingSpeed = 2.7, TrapThrowingSpeed = 3.9 } }),
	case("stacks of a trap", { data = DOTS, rows = { STACK }, words = KeywordFlag.Trap, output = { MineLayingSpeed = 2.7, TrapThrowingSpeed = 3.9 } }),
	case("capped stacks", { data = { FireDot = 1e6 }, rows = { STACK }, quantity = 1000 }),
	case("burning ground", { data = DOTS, rows = { BURNING }, flags = { totem = true } }),
	case("burning ground below that of Ignite", { data = DOTS, rows = { BURNING }, output = { BurningGroundDPS = 1e6, BurningGroundFromIgnite = true } }),
	case("burning ground above that of Ignite", { data = DOTS, rows = { BURNING }, output = { BurningGroundDPS = 5, BurningGroundFromIgnite = true } }),
	case("burning ground without damage", { rows = { BURNING } }),
	case("caustic ground", { data = DOTS, rows = { CAUSTIC } }),
	case("caustic ground below that of Poison", { data = DOTS, rows = { CAUSTIC }, output = { CausticGroundDPS = 1e6, CausticGroundFromPoison = true } }),
	case("both grounds", { data = DOTS, rows = { CAUSTIC, BURNING } }),
	case("every way to stack", { data = DOTS, rows = { STACK, BURNING } }),
	case("stacks as totems", { data = DOTS, rows = { { "mods", "DotCanStackAsTotems", "FLAG", true } }, flags = { totem = true }, output = { TotemPlacementSpeed = 1 } }),
	case("stacks as totems without a totem", { data = DOTS, rows = { { "mods", "DotCanStackAsTotems", "FLAG", true } } }),
	case("totem", { data = DOTS, flags = { totem = true }, output = { TotemPlacementSpeed = 1 } }),
	-- Cost per second
	case("costs", { output = ALL_COSTS }),
	case("costs of 0", { output = COSTLESS }),
	case("a little cost", { output = { ManaHasCost = true, ManaCost = 0.5 } }),
	case("costs with those of a channel", { output = merged(ALL_COSTS, { ManaPerSecondHasCost = true, ManaPerSecondCost = 3.3, LifePercentPerSecondHasCost = true, SoulPerSecondHasCost = true, SoulPerSecondCost = 1.1 }) }),
	case("old costs per second", { output = merged(ALL_COSTS, { ManaPerSecondCost = 3.3, RagePerSecondCost = 7.7 }) }),
	case("shield for mana", { output = merged(ALL_COSTS, { ESPerSecondHasCost = true, ESPerSecondCost = 5.7, LifePerSecondHasCost = true, LifePerSecondCost = 2.1 }), rows = { SHIELD } }),
	case("shield for mana, with a cost in it", { output = ALL_COSTS, rows = { SHIELD, { "mods", "ManaCostAsEnergyShieldCost", "BASE", 30 } } }),
	case("costs without a speed", { output = merged(ALL_COSTS, { Speed = 0 }) }),
	case("costs with a cooldown only", { output = merged(ALL_COSTS, { Speed = 0, Cooldown = 3.7 }) }),
	case("costs with a cooldown of 0", { output = merged(ALL_COSTS, { Speed = 0, Cooldown = 0 }) }),
	case("costs with a low speed", { output = merged(ALL_COSTS, { Speed = 0.5 }) }),
	case("costs with only a short cooldown", { output = merged(ALL_COSTS, { Speed = 0, Cooldown = 0.5 }) }),
	case("costs with a short cooldown", { output = merged(ALL_COSTS, { Speed = 0.5, Cooldown = 0.37 }) }),
	case("costs with repeats", { output = merged(ALL_COSTS, { Repeats = 3 }) }),
	case("costs with a cooldown and repeats", { output = merged(ALL_COSTS, { Speed = 0, Cooldown = 3.7, Repeats = 3 }) }),
	case("costs of a trap", { output = merged(ALL_COSTS, { TrapThrowingSpeed = 2.3, MineLayingSpeed = 1.9, Repeats = 3 }), flags = { trap = true } }),
	case("costs of a mine", { output = merged(ALL_COSTS, { MineLayingSpeed = 1.9 }), flags = { mine = true } }),
	case("costs of a trap with a cooldown", { output = merged(ALL_COSTS, { TrapThrowingSpeed = 2.3, TrapCooldown = 0.7, Cooldown = 5.3 }), flags = { trap = true } }),
	case("costs of a mine with a cooldown", { output = merged(ALL_COSTS, { MineLayingSpeed = 2.3, Cooldown = 5.3 }), flags = { mine = true } }),
	case("costs of a trap with a cooldown of 0", { output = merged(ALL_COSTS, { TrapThrowingSpeed = 2.3, TrapCooldown = 0, Cooldown = 5.3 }), flags = { trap = true, totem = true } }),
	case("costs of a totem", { output = merged(ALL_COSTS, { TotemPlacementSpeed = 1.7, Repeats = 3 }), flags = { totem = true } }),
	case("costs of a totem with a cooldown", { output = merged(ALL_COSTS, { TotemPlacementSpeed = 1.7, Cooldown = 2.9 }), flags = { totem = true } }),
	case("costs of a slow totem", { output = merged(ALL_COSTS, { TotemPlacementSpeed = 0, Cooldown = 2.9, Repeats = 2 }), flags = { totem = true } }),
	case("costs of an endless totem", { output = merged(ALL_COSTS, { TotemPlacementSpeed = 0 }), flags = { totem = true } }),
	case("costs of an unleash", { minion = "seals of a skill that is not the player's", output = merged(ALL_COSTS, { Repeats = 3, EffectiveReloadTime = 2.3 }), rows = SEALS, data = { hitTimeOverride = 4.7 } }),
	case("costs of some seals", { output = ALL_COSTS, rows = { SEALS[1], SEALS[2] }, data = { hitTimeOverride = 4.7 } }),
	case("costs of other seals", { output = ALL_COSTS, rows = { SEALS[1], SEALS[3] }, data = { hitTimeOverride = 4.7 } }),
	case("costs without seals", { output = ALL_COSTS, rows = { SEALS[2], SEALS[3] }, data = { hitTimeOverride = 4.7 } }),
	case("costs of a reload", { output = merged(ALL_COSTS, { EffectiveReloadTime = 2.3, EffectiveBoltCount = 7, TotalFiringTime = 3.1, Repeats = 3 }) }),
	case("costs of a reload at once", { output = merged(ALL_COSTS, { EffectiveReloadTime = 0, EffectiveBoltCount = 7, TotalFiringTime = 3.1 }) }),
	case("costs of a reload with 0 bolts", { output = merged(ALL_COSTS, { EffectiveReloadTime = 2.3, EffectiveBoltCount = 0, TotalFiringTime = 3.1 }) }),
	case("costs of a totem with seals", { flags = { totem = true }, output = merged(ALL_COSTS, { TotemPlacementSpeed = 1.7 }), rows = SEALS, data = { hitTimeOverride = 4.7 } }),
	case("burning ground equal to that of Ignite", { rows = { BURNING }, output = { BurningGroundDPS = 0, BurningGroundFromIgnite = true } }),
	case("costs of a reload without bolts", { output = merged(ALL_COSTS, { EffectiveReloadTime = 2.3, TotalFiringTime = 3.1 }) }),
	-- Damage to yourself
	case("flame", { data = { fireDamagePerFlame = 77.7 }, rows = FLAME }),
	-- The configuration has 3 of them by default.
	case("flame without a stack", { data = { fireDamagePerFlame = 77.7 }, rows = { { "mods", "Multiplier:SacrificialFlame", "BASE", -3 } } }),
	case("half a flame", { data = { fireDamagePerFlame = 77.7 }, rows = { { "mods", "Multiplier:SacrificialFlame", "BASE", -2.5 } } }),
	case("old damage to yourself", { data = { fireDamagePerFlame = 77.7 }, output = { SelfHitDamage = 11.3 } }),
	case("trauma", { rows = TRAUMA }),
	case("trauma without a stack", { rows = { TRAUMA[1], TRAUMA[2] } }),
	case("half a trauma", { rows = { TRAUMA[1], TRAUMA[2], { "mods", "Multiplier:TraumaStacks", "BASE", 0.5 } } }),
	case("trauma that is not in the base", { rows = { { "mods", "HasTrauma", "FLAG", true }, TRAUMA[2] } }),
	case("flame taken as other types", { data = { fireDamagePerFlame = 777.7 }, rows = plus(FLAME, { "mods", "FireDamageTakenAsCold", "BASE", 13 }, { "mods", "FireDamageFromHitsTakenAsLightning", "BASE", 17 }, { "mods", "ElementalDamageTakenAsChaos", "BASE", 11 },
		{ "mods", "ElementalDamageFromHitsTakenAsPhysical", "BASE", 7 }, { "mods", "DamageTaken", "INC", 13 }, { "mods", "ColdDamageTaken", "INC", 15 }, { "mods", "DamageTakenWhenHit", "MORE", 9 }, { "mods", "ChaosDamageTakenWhenHit", "INC", 21 },
		{ "mods", "ElementalDamageTaken", "INC", 23 }, { "mods", "ElementalDamageTakenWhenHit", "MORE", 5 }) }),
	case("trauma taken as other types", { rows = plus(TRAUMA, { "mods", "PhysicalDamageTakenAsFire", "BASE", 13 }, { "mods", "PhysicalDamageFromHitsTakenAsChaos", "BASE", 17 }, { "mods", "ElementalDamageTakenAsCold", "BASE", 11 }) }),
	case("flame taken as too much", { data = { fireDamagePerFlame = 777.7 }, rows = { { "mods", "FireDamageTakenAsCold", "BASE", 113 } } }),
	case("flame with every defence", { data = { fireDamagePerFlame = 777.7 }, rows = plus(FLAME, armour("Armour", 57), armour("Evasion", 31), armour("EnergyShield", 23)) }),
	case("flame with evasion", { data = { fireDamagePerFlame = 777.7 }, rows = { armour("Evasion", 31) } }),
	case("flame with Energy Shield", { data = { fireDamagePerFlame = 777.7 }, rows = { armour("EnergyShield", 90) } }),
	case("flame with defences that do not apply", { data = { fireDamagePerFlame = 777.7 }, rows = plus(FLAME, armour("Armour", 57), { "mods", "ArmourDoesNotApplyToFireDamageTaken", "FLAG", true },
		{ "mods", "EvasionDoesNotApplyToFireDamageTaken", "FLAG", true }, { "mods", "EnergyShieldDoesNotApplyToFireDamageTaken", "FLAG", true }) }),
	case("flame with much armour", { data = { fireDamagePerFlame = 7.7 }, output = { Armour = 1e7 }, rows = { armour("Armour", 57) } }),
	case("flame with armour of 0", { data = { fireDamagePerFlame = 7.7 }, output = { Armour = 0 }, rows = { armour("Armour", 57) } }),
	case("flame without defences", { data = { fireDamagePerFlame = 77.7 }, rows = { { "mods", "SelfIgnoreFireResistance", "FLAG", true }, { "mods", "SelfIgnoreBaseFireDamageReduction", "FLAG", true } } }),
	case("flame without the outputs of hits", { data = { fireDamagePerFlame = 77.7 }, clear = { "FireResistWhenHit", "BaseFireDamageReductionWhenHit" } }),
	case("flame of 0", { data = { fireDamagePerFlame = 0 } }),
	case("flame with less than no damage taken", { data = { fireDamagePerFlame = 77.7 }, rows = { { "mods", "DamageTaken", "INC", -130 } } }),
	case("flame with a negative reduction", { data = { fireDamagePerFlame = 77.7 }, output = { BaseFireDamageReductionWhenHit = -20 } }),
	-- The combined damage
	case("ailments", { flags = AILING, data = DOTS }),
	case("ailments that stack", { flags = stacks("bleed", "poison", "ignite"), output = TOTALS }),
	case("average", { data = merged(DOTS, { showAverage = true }) }),
	case("average with ailments", { flags = AILING, data = { showAverage = true } }),
	case("average with stacks", { flags = stacks("bleed", "poison", "ignite"), data = { showAverage = true }, output = TOTALS }),
	case("average with stacks of poison", { flags = stacks("poison"), data = { showAverage = true }, output = TOTALS }),
	case("average with stacks of bleeding", { flags = stacks("bleed"), data = { showAverage = true }, output = TOTALS }),
	case("explosion", { flags = { monsterExplode = true, ignite = true }, data = { showAverage = true } }),
	case("grounds and Decay", { output = { CausticGroundDPS = 51.3, BurningGroundDPS = 61.7 }, data = DOTS }),
	case("no other damage", { clear = { "DecayDPS", "BleedDPS", "PoisonDPS", "IgniteDPS" } }),
	case("some total damage", { output = { TotalIgniteDPS = 0, TotalPoisonDPS = false } }),
	case("capped damage", { output = { BurningGroundDPS = 1e9 } }),
	case("capped average", { output = { BurningGroundDPS = 1e9 }, data = { showAverage = true } }),
	case("no culling", { output = { CullMultiplier = 0.5, ReservationDpsMultiplier = 1 } }),
	case("a skill with damage over time and none", { flags = { dot = true } }),
	-- Parry
	case("parry", { data = PARRY }),
	case("parry with modifiers", { data = PARRY, rows = { { "mods", "ParryDebuffMagnitude", "INC", 13.3 }, { "mods", "ParryDebuffDuration", "INC", 17.7 }, { "mods", "ParryRangeNonProj", "MORE", 11.1 }, { "mods", "ParryRangeProj", "INC", 21.3 },
		{ "enemy", "BuffExpireFaster", "MORE", -23.3 } } }),
	case("parry without a magnitude", { rows = { { "mods", "ParryDebuffMagnitude", "INC", 13.3 } } }),
	case("parry with a duration of 0", { data = { parryDebuffDuration = 0 } }),
	case("parry with a short duration", { data = { parryDebuffDuration = 0.5 } }),
	case("parry of projectiles", { data = { parryRangeProj = 2.9 } }),
	case("parry without projectiles", { data = { parryRangeNonProj = 2.9 } }),
	case("parry that expires late", { data = PARRY, rows = { { "enemy", "BuffExpireFaster", "MORE", -90 } } }),
	case("cfgs of a parry", { data = PARRY, masks = EVERY, words = WORDS, rows = told({ "ParryDebuffMagnitude", "INC" }, { "ParryDebuffDuration", "INC" }, { "ParryRangeNonProj", "INC" }, { "ParryRangeProj", "INC" }, { "BuffExpireFaster", "INC", "enemy" }) }),
	-- Rust refuses these.
	case("resistance of a party member", { refused = "resistance of a party member", data = DOTS, rows = { { "party", "EnemyFireResistEqualToYours", "FLAG", true } }, change = function(ctx) ctx.env.partyMembers.output.FireResist = 31.7 end }),
	case("flame and trauma", { refused = "two kinds of damage to yourself", data = { fireDamagePerFlame = 77.7 }, rows = TRAUMA }),
}
-- Numbers that show the order of the operations
for i = 1, 12 do
	local n = i / 7
	CASES[#CASES + 1] = case("rounding " .. i, { types = { "Aura" }, quantity = 1.7 + n, life = 321.7 + n, flags = { bleed = true, poison = true, ignite = true, poisonCanStack = true, monsterExplode = true },
		data = { PhysicalDot = 101.3 + n, FireDot = 109.9 + n, ColdDot = 77.7 - n, ChaosDotIfDecay = 71.7 + n, fireDamagePerFlame = 377.7 + n, parryDebuffBaseMagnitude = 50, parryDebuffDuration = 2.3 + n, parryRangeProj = 1.1 + n },
		output = merged(ALL_COSTS, { DecayUptimeRatio = 31.7 + n, Speed = 1.37 + n / 9, Duration = 3.3 + n / 7, DpsMultiplier = 1.07 + n / 11, FireDot = i > 6 and 50.3 + n or nil, TotalPoisonDPS = 223.9 + n, CausticGroundDPS = 51.3 + n, BurningGroundDPS = 61.7 + n,
			IgniteDPS = 31.1 + n, BleedDPS = 17.3 + n, DecayDPS = 41.7 + n, CullMultiplier = 1.13 + n / 13, ReservationDpsMultiplier = 1.21 + n / 17, Repeats = 1 + i % 3, SelfHitDamage = 13.7 + n, TotalDPS = 1234.5 + n }),
		rows = { i % 2 == 0 and STACK or { "mods", "DotCanStackAsTotems", "FLAG", true }, { "mods", "Damage", "INC", 13.3 + n }, { "mods", "FireDamage", "MORE", 7.7 + n }, { "mods", "DotMultiplier", "BASE", 11.1 + n }, { "mods", "FireDotMultiplier", "BASE", 17.3 + n },
			{ "mods", "AuraEffect", "INC", 19.1 + n }, { "mods", "Magnitude", "MORE", 3.3 + n }, { "enemy", "DamageTaken", "INC", 21.7 + n }, { "enemy", "ElementalDamageTaken", "MORE", 5.9 + n }, { "enemy", "ElementalDamageTaken", "INC", 8.3 + n },
			{ "enemy", "FireResist", "BASE", 13.7 + n }, { "enemy", "PhysicalDamageReduction", "BASE", 9.1 + n }, { "mods", "Multiplier:SacrificialFlame", "BASE", 3 }, { "mods", "FireDamageTakenAsCold", "BASE", 13.3 + n }, { "mods", "FireDamageTakenAsChaos", "BASE", 17.9 + n },
			{ "mods", "DamageTaken", "INC", 7.1 + n }, { "mods", "ElementalDamageTaken", "INC", 9.7 + n }, armour("Armour", 57.3 + n), armour("Evasion", 31.1 + n), { "mods", "ParryDebuffDuration", "INC", 17.7 + n }, { "mods", "ParryDebuffDuration", "MORE", 5.3 + n },
			{ "enemy", "BuffExpireFaster", "MORE", -23.3 - n } } })
end

-- Late states: every modifier that the section asks for depends on one output of the section, so a query on the
-- wrong side of its write gives another value. `without` are the flags left out, because they would hide the ways
-- after them. Without the table there are numbers only.
local function late(stat, without)
	local rows = {}
	for _, entry in ipairs(G) do
		local store, kinds, names = unpack(entry)
		for _, name in ipairs(names) do
			local seen = {}
			for _, kind in ipairs(kinds) do
				if not seen[kind] and (kind == "FLAG" or kind == "OVERRIDE") == (without ~= nil) and not (without and without[name]) then
					seen[kind] = true
					local value, actor = 1 + #rows % 29 / 7, store == "enemy" and "player" or nil
					if kind == "FLAG" then rows[#rows + 1] = { store, name, kind, true, 0, 0, { type = "StatThreshold", stat = stat, threshold = 1e-9, actor = actor } }
					else rows[#rows + 1] = { store, name, kind, value, 0, 0, { type = "PerStat", stat = stat, div = 1e-9, limit = value, limitTotal = true, actor = actor } } end
				end
			end
		end
	end
	return rows
end
local function lateCase(name, stat, rows, trauma)
	local output = merged(ALL_COSTS, { DecayUptimeRatio = 40, TotalPoisonDPS = 11 })
	output[stat] = nil
	CASES[#CASES + 1] = case(name .. " " .. stat, { clear = { stat }, types = { "Aura" }, flags = { bleed = true, poison = true, poisonCanStack = true, monsterExplode = true }, output = output, rows = trauma and plus(rows, TRAUMA[1]) or rows,
		data = merged(merged(DOTS, PARRY), { ChaosDotIfDecay = 71.7, hitTimeOverride = 4.7, fireDamagePerFlame = not trauma and 77.7 or nil }) })
end
for _, stat in ipairs(WRITTEN) do
	lateCase("late", stat, late(stat))
	lateCase("late trauma", stat, late(stat), true)
	lateCase("late flags", stat, late(stat, {}))
	lateCase("late flags without stacks", stat, late(stat, { DotCanStack = true, HasSeals = true }))
	lateCase("late flags without burning ground", stat, late(stat, { DotCanStack = true, dotIsBurningGround = true }))
	lateCase("late flags without ground", stat, late(stat, { DotCanStack = true, dotIsBurningGround = true, dotIsCausticGround = true }))
end

-- Every query with the cfg of the skill, the damage type, the damage taken or none sees other modifiers. Numbers add up, so
-- one state has all of them. A flag that is set hides the others, so each state has one.
local PROBES = { { "attack", ModFlag.Attack }, { "damage over time", ModFlag.Dot }, { "chaos", 0, KeywordFlag.Chaos }, { "fire over time", 0, KeywordFlag.FireDot } }
local function probed(name, rows, more)
	CASES[#CASES + 1] = case(name, merged({ masks = EVERY, words = WORDS, types = { "Aura" }, data = merged(merged(DOTS, PARRY), { fireDamagePerFlame = 77.7, hitTimeOverride = 4.7 }), output = ALL_COSTS, rows = rows }, more))
end
for at, entry in ipairs(G) do
	local store, kinds, names = unpack(entry)
	local seen = {}
	for _, kind in ipairs(kinds) do
		if not seen[kind] then
			seen[kind] = true
			local label = ("cfgs of %s %s, group %d"):format(kind, names[1], at)
			if kind ~= "FLAG" and kind ~= "OVERRIDE" then
				local all = {}
				for _, name in ipairs(names) do all[#all + 1] = { name, kind, store } end
				probed(label, told(unpack(all)))
			else
				for _, probe in ipairs(PROBES) do
					for _, name in ipairs(names) do
						probed(("%s, %s, %s"):format(label, name, probe[1]), { { store, name, kind, kind == "FLAG" or 17.7, probe[2], probe[3] or 0 } })
					end
				end
			end
		end
	end
end
for _, probe in ipairs(PROBES) do
	local function row(store, name, value) return { store, name, "FLAG", value or true, probe[2], probe[3] or 0 } end
	probed("cfgs of the seals, " .. probe[1], { row("mods", "HasSeals"), row("mods", "DamageSeal"), row("mods", "UseMaxUnleash") })
	probed("cfgs of the totems, " .. probe[1], { row("mods", "DotCanStackAsTotems") }, { flags = { totem = true }, output = merged(ALL_COSTS, { TotemPlacementSpeed = 1.7 }) })
	probed("cfgs of the trauma, " .. probe[1], { row("base", "HasTrauma"), TRAUMA[2] }, { data = DOTS })
	probed("cfgs of the highest resistance, " .. probe[1], { row("enemy", "DoNotChangeMaxResFromConfig"), { "enemy", "FireResist", "OVERRIDE", 90 }, { "enemy", "ChaosResist", "OVERRIDE", 90 } }, { config = { enemyFireResist = 83, enemyChaosResist = 84 } })
	probed("cfgs of Herald of Ash, " .. probe[1], { row("mods", "dotIsHeraldOfAsh"), { "mods", "Damage", "INC", 31, ModFlag.Attack }, { "mods", "Damage", "INC", 17, ModFlag.Dot } })
end
M.named = #CASES

-- Wrong states of Lua, each of which the comparison has to report: { what, table, key, value }
function M.plants(ctx)
	local skill, output = ctx.skill, ctx.actor.output
	local first, last = skill.dotPhysicalCfg, skill.dotChaosCfg
	local function beyond(x) return x + math.abs(x) * 2.3e-16 end
	return {
		{ "cfg 10", first, "flags", first.flags + ModFlag.Weapon1H }, { "cfg 14", last, "flags", bit.bxor(last.flags, ModFlag.Area) }, { "cfg 14", last, "keywordFlags", first.keywordFlags }, { "cfg 10", first, "skillName", "Another skill" },
		{ "cfg 10", first, "skillPart", 7 }, { "cfg 14", last, "slotName", "Another slot" }, { "cfg 10", first, "skillTypes", nil }, { "cfg 14", last, "skillCond", {} }, { "no cfg", skill, "dotFireCfg", nil },
		{ "skill.shadowCfg was written", skill, "shadowCfg", {} }, { "CombinedDPS", output, "CombinedDPS", beyond(output.CombinedDPS) }, { "TotalDotInstance", output, "TotalDotInstance", beyond(output.TotalDotInstance) },
		{ "WithBleedDPS", output, "WithBleedDPS", nil }, { "dot", ctx.flags, "dot", false }, { "of the other pack: Nil / Num(0.0)", output, "NewShadowOutput", 0 }, { "showTotalDotDPS", output, "showTotalDotDPS", true },
	}
end

---------------------------------------------------------------------------
-- Random states

local seed
local function random(n)
	seed = (seed * 1103515245 + 12345) % 2147483648
	return math.floor(seed / 65536) % n + 1
end
local function pick(list) return list[random(#list)] end
local function chance(percent) return random(100) <= percent end
local FLAG_BITS = { 0, 0, 0, 0, 0, 0, ModFlag.Dot, ModFlag.Area, ModFlag.Projectile, ModFlag.Spell, ModFlag.Attack, ModFlag.Hit, ModFlag.Weapon1H }
local WORD_BITS = { 0, 0, 0, 0, 0, 0, KeywordFlag.Hit, KeywordFlag.PhysicalDot, KeywordFlag.LightningDot, KeywordFlag.ColdDot, KeywordFlag.FireDot, KeywordFlag.ChaosDot, KeywordFlag.Mine }
local WAYS = { DotCanStack = true, dotIsBurningGround = true, dotIsCausticGround = true }
-- Values of the outputs, in a fixed order
local VALUES = { { "Speed", { 0, 0.7, 1.33, 7.1 } }, { "Cooldown", { 0, 2.5, 0.8, false, false } }, { "Repeats", { 1, 2, 5, false } }, { "TrapThrowingSpeed", { 1.7, 0.3 } }, { "MineLayingSpeed", { 1.9, 0.4 } }, { "TotemPlacementSpeed", { 0, 1.1, 2.3 } },
	{ "TrapCooldown", { 0, 3.1, false } }, { "EffectiveReloadTime", { 1.3, false, false } }, { "EffectiveBoltCount", { 3, 9 } }, { "TotalFiringTime", { 2.1, 0.9 } }, { "DecayUptimeRatio", { 0, 33.3, 100, false } }, { "DpsMultiplier", { 1, 2, 0.93 } },
	{ "CullMultiplier", { 1, 1.11, 1.25 } }, { "ReservationDpsMultiplier", { 1, 1.4 } }, { "BurningGroundDPS", { 0, 77.7, false } }, { "CausticGroundDPS", { 0, 88.8, false } }, { "TotalBleedDPS", { 33.3, 0 } }, { "TotalPoisonDPS", { 44.4, 0 } },
	{ "TotalIgniteDPS", { 55.5, 0 } }, { "SelfHitDamage", { false, false, 3.3 } } }
local function amount() return (random(19999) - 7000) / 137 end
local function randomTag()
	local kind = random(10)
	if kind <= 5 then return nil end
	if kind == 6 then return { type = "StatThreshold", stat = pick(WRITTEN), threshold = random(60), upper = chance(50) } end
	return { type = "PerStat", stat = pick(WRITTEN), div = random(40), limit = 40, limitTotal = true }
end
local function randomCase(at)
	seed = at * 7919 + 13
	for _ = 1, 5 do random(2) end
	local rows = {}
	for _ = 1, 20 + random(40) do
		local store, kinds, names = unpack(pick(G))
		local kind, value, name = pick(kinds), amount(), pick(names)
		if kind == "FLAG" then
			value = true
			-- One of the ways hides the others, so each has its turn.
			if WAYS[name] and chance(40) then name = "dotIsHeraldOfAsh" end
		elseif kind == "OVERRIDE" then
			value = chance(10) and 0 or math.abs(value)
		elseif kind == "MORE" then
			value = math.max(value, -60)
		end
		local tag = randomTag()
		-- A flag cannot be multiplied.
		if kind == "FLAG" and tag and tag.type == "PerStat" then tag = nil end
		rows[#rows + 1] = { store, name, kind, value, pick(FLAG_BITS), pick(WORD_BITS), tag }
	end
	local output, data, deal, flags = {}, {}, {}, {}
	for _, entry in ipairs(VALUES) do output[entry[1]] = pick(entry[2]) end
	for _, resource in ipairs(COSTS) do
		output[resource .. "HasCost"], output[resource .. "Cost"], output[resource .. "PerSecondHasCost"] = chance(50), pick({ 0, 7.7, 21.3 }), chance(15)
		if chance(15) then output[resource .. "PerSecondCost"] = 4.3 end
	end
	for _, kind in ipairs(TYPES) do
		deal[kind] = chance(85)
		if chance(60) then data[kind .. "Dot"] = math.abs(amount()) end
		if chance(15) then output[kind .. "Dot"] = pick({ 0, 13.7, false }) end
	end
	for _, name in ipairs({ "trap", "mine", "totem" }) do flags[name] = chance(15) end
	for _, name in ipairs(AILMENTS) do flags[name:lower()], flags[name:lower() .. "CanStack"] = chance(50), chance(50) end
	flags.monsterExplode, flags.dot = chance(15), chance(10)
	for _, name in ipairs({ "dotIsArea", "dotIsProjectile", "dotIsSpell", "dotIsAttack", "dotIsHit", "showAverage" }) do data[name] = chance(30) end
	if chance(20) then data.ChaosDotIfDecay = 23.3 end
	if chance(40) then data.parryDebuffBaseMagnitude, data.parryDebuffDuration = 50, pick({ 0, 2.7 }) end
	if chance(30) then data.parryRangeProj = 2.1 end
	if chance(30) then data.parryRangeNonProj = 1.3 end
	data.hitTimeOverride = 3.9
	if chance(35) then data.fireDamagePerFlame = pick({ 0, 37.7, 913.3 }) elseif chance(50) then rows[#rows + 1] = TRAUMA[1] end
	local types = {}
	if chance(30) then types[1] = "Aura" end
	if chance(15) then types[#types + 1] = "RemoteMined" end
	local masks, words = 0, KeywordFlag.Hit
	for _, flag in ipairs({ "Area", "Projectile", "Spell", "Attack", "Hit", "Weapon1H" }) do if chance(50) then masks = masks + ModFlag[flag] end end
	for _, word in ipairs({ "Mine", "Trap", "Chaos" }) do if chance(20) then words = words + KeywordFlag[word] end end
	return { name = "random " .. at, random = true, rows = rows, output = output, data = data, deal = deal, flags = flags, types = types, masks = masks, words = words, overTime = chance(90), effective = chance(85),
		quantity = pick({ 1, 1, 3 }), life = pick({ 100, 54321.7 }), config = { enemyFireResist = pick({ 0, 60, 80 }) } }
end

function M.case(at)
	local made = CASES[at] or randomCase(at)
	local all = { name = made.name, refused = made.refused, random = made.random }
	function all.apply(ctx, ...)
		if ctx.actor ~= ctx.env.player then all.refused = made.minion or made.refused end
		return apply(made, ctx, ...)
	end
	return all
end
return M
