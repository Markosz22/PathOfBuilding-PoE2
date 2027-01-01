"""Compares every text in native/src/calc/names.rs with Lua. Run from the root after a release build.

A family passes if the expression that the calculation modules contain gives its text for every
index. A single text must occur in the modules. Last, the ported ranges are searched for names,
fields and conditions that names.rs lacks. Exit 1 on any difference.
"""
import ctypes as c
from itertools import product
from pathlib import Path
import re

import runtime

SOURCES = {name: Path("src/Modules", name + ".lua").read_text(encoding="utf-8")
           for name in ("CalcPerform", "CalcDefence", "CalcOffence")}
SOURCES["CalcTriggers"] = Path("src/Modules/CalcTriggers.lua").read_text(encoding="utf-8")
SOURCES["createMinionSkills"] = Path("src/Modules/CalcActiveSkill.lua").read_text(encoding="utf-8").partition("function calcs.createMinionSkills(")[2]
# The ported ranges, each from one text up to another
RANGES = [
    ("CalcTriggers", "local calcs = ", "function calcs.triggers("),
    ("CalcPerform", 'function calcs.purpleFlameChaosGainPerFlame(',
     '-- Mageblood Legacies'),
    ("CalcPerform", '-- Calculate number of active heralds', '-- Combine buffs/debuffs'),
    ("CalcPerform", 'if (activeSkill.activeEffect.grantedEffect.name == "Scorching Ray"',
     'if (activeSkill.activeEffect.grantedEffect.name == "Earthquake of Amplification"'),
    ("CalcPerform", 'local appliedCombustion = false', 'if env.minion and not env.minion.hostile and ('),
    ("CalcPerform", 'elseif buff.type == "Guard" then',
     'mergeBuff(srcList, buffs, buff.name)\n\t\t\t\t\t\t\tend\n\t\t\t\t\t\tend'),
    ("CalcPerform", 'elseif buff.type == "Aura" then\n\t\t\t\tif env.mode_buffs then',
     'if not (modDB:Flag(nil, "SelfAurasCannotAffectAllies")'),
    ("CalcPerform", 'local totemFlag\n\t\t\t\t\tif env.mode == "CALCS" then',
     'mergeBuff(newModList, debuffs, buff.name)'),
    ("CalcPerform", 'local specificDebuffMult = calcLib.mod(skillModList, skillCfg, buff.name',
     'curse.minionBuffModList = new("ModList"):ModList()'),
    ("CalcPerform", 'if activeSkill.skillModList:Flag(nil, "Condition:CanWither")',
     'if activeSkill.minion and activeSkill.minion.activeSkillList then'),
    ("CalcPerform", 'for dest, modDB in pairs({[curses]',
     'local gemModList = new("ModList"):ModList()'),
    ("CalcPerform", 'output.EnemyCurseLimit = modDB:Flag',
     'if slot.minionBuffModList then'),
    ("CalcPerform", 'local maxImpaleStacks = modDB:Sum',
     'if not modDB:Flag(nil, "SelfAurasCannotAffectAllies") then\n\t\t\tif env.minion'),
    ("CalcPerform", 'local totemModBlacklist = value.mod.name',
     'if allyBuffs["extraAura"] then'),
    ("CalcPerform", 'for _, value in ipairs(modDB:List(nil, "AffectedByAuraMod")) do', '-- Merge keystones again to catch any that were added by buffs'),
    ("CalcPerform", "local function hasActiveSkillExposureSource(", "local function determineCursePriority("),
    ("CalcDefence", "local calcs = ", "---Inserts breakdown of resources drained by a hit"),
    ("CalcDefence", "local function calcRecoup(", "\n\t--region Add breakdown to enemy incoming damage\n"),
    ("CalcOffence", "local function processDamageConversion(", "local selfHitHandlers = {"),
    ("CalcOffence", "local function calcConvertedDamage(", "\t-- Leech (combined) end"),
    ("CalcOffence", "\tlocal ailmentData = data.nonDamagingAilment", "\t-- Calculate skill DOT components"),
    ("CalcOffence", "local selfHitHandlers = {", "local function calcConvertedDamage("),
    ("CalcOffence", "\t-- Calculate skill DOT components", "\n\toutput.CombinedDPS = output.CombinedDPS * bestCull * output.ReservationDpsMultiplier"),
    ("CalcPerform", "local function getSkillExposureEffect(", "calcs.buildDefenceEstimations(env, env.player)"),
    # The start of calcs.perform and what follows the buffs
    ("CalcPerform", "local function doDecay(", "local function mergeKeystones("),
    ("CalcPerform", "local function applyEnemyModifiers(", "function calcs.actionSpeedMod("),
    ("CalcPerform", "\t-- Process misc buffs/modifiers", "\tlocal function calcMinionLifePool("),
    ("CalcPerform", "\t-- Total life of spectres,", "\t-- Defence/offence calculations"),
    ("CalcPerform", "local function mergeKeystones(", "local function hasActiveSkillExposureSource("),
    ("CalcPerform", "function calcs.perform(", "\t-- Calculate number of active heralds and auras affecting self"),
]
SPACED = {"EnergyShield": "Energy Shield"}
LIST = None  # The source spells the members out instead of building them
ELEM, FROM, TO = "elem='{}'", "resFrom='{}'", "resTo='{}'"
RES, RESOURCE, RECOUP = "res='{}'", "resource='{}'", "recoupType='{}'"
NAME, POOL, SLOT, BLOCK = "name='{}'", "pool='{}'", "slot='{}'", "blockType='{}'"
SOURCE, TARGET = "source={{name='{}'}}", "target={{name='{}'}}"
DAMAGE, AILMENT, KEY = "damageType='{}'", "ailment='{}'", "key='{}'"
DEST, TYPE_TO, HIT = "destType='{}'", "damageTypeTo='{}'", "hitType='{}'"
CATEGORY = "damageCategoryConfig='{}'"
DMG_TYPE, FROM_TYPE, TO_TYPE = "dmgType='{}'", "fromType='{}'", "toType='{}'"
AILMENT_TYPE, AILMENT_DAMAGE, AILMENT_KIND = "ailmentType='{}'", "ailmentDamageType='{}'", "ailmentTypeMod='{}'"
BOOST = "skillNameVar='{}'"
ELEMENT = "element='{}'"
RADIUS = "radiusKey='{}Radius'"
REGEN, NEXT = "resourceName='{}'", "resources,j={{'{}'}},1"
FLASK, ATTR, HAND, SLOT_NAME = "type='{}'", "attr='{}'", "i={}", "slot='{}'"

# Constant: the expression, then the assignments for each index.
FAMILIES = {
    "name.ATTRIBUTE": ("stat", "stat='{}'"),
    "name.RESOURCE": ("res", RES),
    "name.EXTRA": ('"Extra" .. res', RES),
    "name.TOTAL": ('res .. "Total"', RES),
    "name.CONVERT_TO": ('source.name .. "ConvertTo" .. target.name', SOURCE, TARGET),
    "name.RADIUS": ('key .. "Radius"', KEY),
    "name.AREA": ('key .. "Area"', KEY),
    "name.EXPOSURE_CHANCE": ('element .. "ExposureChance"', ELEMENT),
    "name.CONDITION_CAN_APPLY_EXPOSURE": LIST,
    "name.ARMOUR_APPLIES_TO_DAMAGE_TAKEN": ('"ArmourAppliesTo"..damageType.."DamageTaken"', DAMAGE),
    "name.DAMAGE_REDUCTION": ('damageType.."DamageReduction"', DAMAGE),
    "name.DAMAGE_REDUCTION_MAX_OF": ('damageType.."DamageReductionMax"', DAMAGE),
    "name.DAMAGE_REDUCTION_WHEN_HIT": ('damageType.."DamageReductionWhenHit"', DAMAGE),
    "name.RESIST": ('elem.."Resist"', ELEM),
    "name.RESIST_MAX": ('elem.."ResistMax"', ELEM),
    "name.TOTEM_RESIST": ('"Totem"..elem.."Resist"', ELEM),
    "name.TOTEM_RESIST_MAX": ('"Totem"..elem.."ResistMax"', ELEM),
    "name.MAX_RES_CONVERT_TO": ('resFrom.."MaxResConvertTo"..resTo', FROM, TO),
    "name.RES_CONVERT_TO": ('resFrom.."ResConvertTo"..resTo', FROM, TO),
    "name.EXTRA_RESERVED": LIST,
    "name.RESERVED_OF": ('name.."Reserved"', NAME),
    "name.RESERVATION_EFFICIENCY_OF": ('name.."ReservationEfficiency"', NAME),
    "name.LOW_PERCENTAGE": ('"Low" .. pool .. "Percentage"', POOL),
    "name.GRANT_RESERVED_AS_AURA": ('"GrantReserved"..pool.."AsAura"', POOL),
    "name.CANNOT_BE_CONVERTED": ('source.name .. "CannotBeConverted"', SOURCE),
    "name.GAIN_AS": ('source.name .. "GainAs" .. target.name', SOURCE, TARGET),
    "name.REGEN": ('resource.."Regen"', RESOURCE),
    "name.IS_LUCKY": ('blockType.."IsLucky"', BLOCK),
    "name.IS_UNLUCKY": ('blockType.."IsUnlucky"', BLOCK),
    "name.RECOVERY_RATE": ('resource.."RecoveryRate"', RESOURCE),
    "name.NO_REGEN": ('"No"..resource.."Regen"', RESOURCE),
    "name.CANNOT_GAIN": ('"CannotGain"..resource', RESOURCE),
    "name.REGEN_TO_REGEN": ('resource.."RegenTo"..resources[j]:gsub(" ", "").."Regen"', RESOURCE, NEXT),
    "name.REGEN_PERCENT": ('resource.."RegenPercent"', RESOURCE),
    "name.REGENERATION_RECOVERS": ('resource.."RegenerationRecovers"..resources[j]:gsub(" ", "")', RESOURCE, NEXT),
    "name.RECOVERY": ('resource.."Recovery"', RESOURCE),
    "name.DEGEN": ('resource.."Degen"', RESOURCE),
    "name.DEGEN_PERCENT": ('resource.."DegenPercent"', RESOURCE),
    "name.OVERFLOW_RECOVERY": ('"Overflow"..resource.."Recovery"', RESOURCE),
    "name.UNAFFECTED_BY_REGEN": ('"UnaffectedBy"..resource.."Regen"', RESOURCE),
    "name.CONDITION_CAN_GAIN": ('"Condition:CanGain"..resource', RESOURCE),
    "name.RECOUP": ('recoupType.."Recoup"', RECOUP),
    "name.DAMAGE_RECOUP": ('damageType..recoupType.."Recoup"', DAMAGE, RECOUP),
    "name.ADD_RECOUP_TO_ENERGY_SHIELD": ('"Add"..recoupType.."RecoupToEnergyShieldRecoup"', RECOUP),
    "name.PSEUDO_RECOUP": ('"PhysicalDamageMitigated"..resource.."PseudoRecoup"', RESOURCE),
    "name.PSEUDO_RECOUP_DURATION": ('"PhysicalDamageMitigated"..resource.."PseudoRecoupDuration"', RESOURCE),
    "name.AVOID_DAMAGE_CHANCE": ('"Avoid"..damageType.."DamageChance"', DAMAGE),
    "name.AVOID_AILMENT": ('"Avoid"..ailment', AILMENT),
    "name.AILMENT_IMMUNE": ('ailment.."Immune"', AILMENT),
    "name.SELF_DURATION": ('"Self"..ailment.."Duration"', AILMENT),
    "name.SELF_EXPIRATION_RATE": ('"Self"..ailment.."DebuffExpirationRate"', AILMENT),
    "name.SELF_EFFECT": ('"Self"..ailment.."Effect"', AILMENT),
    "name.ENEMY_AILMENT_MAGNITUDE": ('"Enemy"..ailment.."Magnitude"', AILMENT),
    "name.CONDITION_AILMENT_ON_SELF": ('"Condition:"..ailment.."edSelf"', AILMENT),
    "name.LASTING_VAL": ('ailment.."Val"', AILMENT),
    "name.LASTING_BASE": ('ailment.."Base"', AILMENT),
    "name.LASTING_OVERRIDE": ('ailment.."Override"', AILMENT),
    "name.LASTING_MINIMUM": ('ailment.."Minimum"', AILMENT),
    "name.LASTING_MAX": ('ailment.."Max"', AILMENT),
    "name.CONDITION_ALREADY": ('"Condition:Already"..val.condition', "val={{condition='{}ed'}}"),
    "field.MAXIMUM_LASTING": ('"Maximum"..ailment', AILMENT),
    "field.CURRENT_LASTING": ('"Current"..ailment', AILMENT),
    "name.EXPOSURE": ('element .. "Exposure"', ELEMENT),
    "name.EXTRA_EXPOSURE_OF": ('"Extra"..element.."Exposure"', ELEMENT),
    "name.EXPOSURE_EFFECT": ('element.."ExposureEffect"', ELEMENT),
    "name.CONDITION_HIT_BY_DAMAGE": LIST,
    "name.CONDITION_HAS_EXPOSURE_OF": ('"Condition:Has"..element.."Exposure"', ELEMENT),
    "name.CONVERT": ('fromType.."DamageConvertTo"..toType', "fromType='{}'", "toType='{}'"),
    "name.DAMAGE_TAKEN_AS": ('damageType.."DamageTakenAs"..destType', DAMAGE, DEST),
    "name.ELEMENTAL_DAMAGE_TAKEN_AS": ('"ElementalDamageTakenAs"..destType', DEST),
    "name.DAMAGE_FROM_HITS_TAKEN_AS": ('damageType.."DamageFromHitsTakenAs"..destType', DAMAGE, DEST),
    "name.ELEMENTAL_DAMAGE_FROM_HITS_TAKEN_AS": ('"ElementalDamageFromHitsTakenAs"..destType', DEST),
    "name.DAMAGE_OF": ('damageType.."Damage"', DAMAGE),
    "name.DAMAGE_SKILL_CONVERT": ('damageType.."DamageSkillConvertTo"..damageTypeTo', DAMAGE, TYPE_TO),
    "name.DAMAGE_GAIN_AS": ('damageType.."DamageGainAs"..damageTypeTo', DAMAGE, TYPE_TO),
    "name.ANY_DAMAGE_GAIN_AS": ('"DamageGainAs"..damageTypeTo', TYPE_TO),
    "name.DAMAGE_TAKEN_OF": ('damageType.."DamageTaken"', DAMAGE),
    "name.DAMAGE_TAKEN_WHEN_HIT_OF": ('damageType.."DamageTakenWhenHit"', DAMAGE),
    "name.HIT_DAMAGE_TAKEN": ('hitType.."DamageTaken"', HIT),
    "name.REFLECTED_DAMAGE_TAKEN_OF": ('damageType.."ReflectedDamageTaken"', DAMAGE),
    "name.DAMAGE_TAKEN_OVER_TIME_OF": ('damageType.."DamageTakenOverTime"', DAMAGE),
    "name.SELF_IGNORE_RESISTANCE": ('"SelfIgnore"..damageType.."Resistance"', DAMAGE),
    "name.SELF_IGNORE_BASE_DAMAGE_REDUCTION": ('"SelfIgnore".."Base"..damageType.."DamageReduction"', DAMAGE),
    "name.ENEMY_CANNOT_PEN_RESISTANCE": ('"EnemyCannotPen"..damageType.."Resistance"', DAMAGE),
    "name.SELF_IGNORE_DAMAGE_REDUCTION": ('"SelfIgnore"..damageType.."DamageReduction"', DAMAGE),
    "name.ARMOUR_DOES_NOT_APPLY_TO_DAMAGE_TAKEN": ('"ArmourDoesNotApplyTo"..damageType.."DamageTaken"', DAMAGE),
    "name.EVASION_DOES_NOT_APPLY_TO_DAMAGE_TAKEN": ('"EvasionDoesNotApplyTo"..damageType.."DamageTaken"', DAMAGE),
    "name.EVASION_APPLIES_TO_DAMAGE_TAKEN": ('"EvasionAppliesTo"..damageType.."DamageTaken"', DAMAGE),
    "name.ENERGY_SHIELD_DOES_NOT_APPLY_TO_DAMAGE_TAKEN": ('"EnergyShieldDoesNotApplyTo"..damageType.."DamageTaken"', DAMAGE),
    "name.ENERGY_SHIELD_APPLIES_TO_DAMAGE_TAKEN": ('"EnergyShieldAppliesTo"..damageType.."DamageTaken"', DAMAGE),
    "name.DAMAGE_TAKEN_FROM_ATTACKS_OF": ('damageType.."DamageTakenFromAttacks"', DAMAGE),
    "name.DAMAGE_TAKEN_FROM_CATEGORY_ATTACKS": ('damageType.."DamageTakenFrom"..damageCategoryConfig.."Attacks"', DAMAGE, CATEGORY),
    "name.DAMAGE_TAKEN_FROM_SPELLS_OF": ('damageType.."DamageTakenFromSpells"', DAMAGE),
    "name.DAMAGE_TAKEN_FROM_SPELL_PROJECTILES_OF": ('damageType.."DamageTakenFromSpellProjectiles"', DAMAGE),
    "name.ENERGY_SHIELD_BYPASS": ('damageType.."EnergyShieldBypass"', DAMAGE),
    "name.DAMAGE_TAKEN_FROM_MANA_BEFORE_LIFE_OF": ('damageType.."DamageTakenFromManaBeforeLife"', DAMAGE),
    "name.GUARD_ABSORB_RATE_OF": ('damageType.."GuardAbsorbRate"', DAMAGE),
    "name.GUARD_ABSORB_LIMIT_OF": ('damageType.."GuardAbsorbLimit"', DAMAGE),
    "name.AEGIS_VALUE_OF": ('damageType.."AegisValue"', DAMAGE),
    "name.FOUR_SECOND_RECOUP_OF": ('"4Second"..recoupType.."Recoup"', RECOUP),
    "name.DEGEN_OF": ('damageType.."Degen"', DAMAGE),
    "name.BASE_COST_OVERRIDE": ('"Base"..resource.."CostOverride"', RESOURCE),
    "name.COST_NO_MULT": ('resource.."CostNoMult"', RESOURCE),
    "name.COST_BASE": ('resource.."CostBase"', RESOURCE),
    "name.COST_OF": ('resource.."Cost"', RESOURCE),
    "name.COST_EFFICIENCY_OF": ('val.type.."CostEfficiency"', "val={{type='{}'}}"),
    "name.MIN_OF": ('damageType.."Min"', DAMAGE),
    "name.MAX_OF": ('damageType.."Max"', DAMAGE),
    "name.SELF_MIN": ('"Self"..damageTypeMin', "damageTypeMin='{}Min'"),
    "name.SELF_MAX": ('"Self"..damageTypeMax', "damageTypeMax='{}Max'"),
    "name.ADDED_DAMAGE_OF": ('"Added"..damageType.."Damage"', DAMAGE),
    "name.MIN_DAMAGE": ('"Min"..damageType.."Damage"', DAMAGE),
    "name.MAX_DAMAGE": ('"Max"..damageType.."Damage"', DAMAGE),
    "name.DEAL_NO": ('"DealNo"..damageType', DAMAGE),
    "name.ENERGY_BLADE_MIN": ('"EnergyBladeMin"..damageType', DAMAGE),
    "name.ENERGY_BLADE_MAX": ('"EnergyBladeMax"..damageType', DAMAGE),
    "name.REPEAT_DAMAGE": ('"Repeat"..repeatCount[2].."Damage"', "repeatCount={{0,'{}'}}"),
    "name.SKILL_CONVERT_ANY": ('"SkillDamageConvertTo"..toType', TO_TYPE),
    "name.SKILL_CONVERT": ('"Skill"..fromType.."DamageConvertTo"..toType', FROM_TYPE, TO_TYPE),
    "name.CONVERT_ANY": ('"DamageConvertTo"..toType', TO_TYPE),
    "name.ELEMENTAL_CONVERT": ('"ElementalDamageConvertTo"..toType', TO_TYPE),
    "name.NON_CHAOS_CONVERT": ('"NonChaosDamageConvertTo"..toType', TO_TYPE),
    "name.AS_ANY": ('"DamageAs"..toType', TO_TYPE),
    "name.DAMAGE_AS": ('fromType.."DamageAs"..toType', FROM_TYPE, TO_TYPE),
    "name.ELEMENTAL_AS": ('"ElementalDamageAs"..toType', TO_TYPE),
    "name.ELEMENTAL_GAIN": ('"ElementalDamageGainAs"..toType', TO_TYPE),
    "name.NON_CHAOS_AS": ('"NonChaosDamageAs"..toType', TO_TYPE),
    "name.NON_CHAOS_GAIN": ('"NonChaosDamageGainAs"..toType', TO_TYPE),
    "name.SKILL_GAIN_ANY": ('"SkillDamageGainAs"..toType', TO_TYPE),
    "name.SKILL_GAIN": ('"Skill"..fromType.."DamageGainAs"..toType', FROM_TYPE, TO_TYPE),
    "name.SKILL_ELEMENTAL_GAIN": ('"SkillElementalDamageGainAs"..toType', TO_TYPE),
    "name.SKILL_NON_CHAOS_GAIN": ('"SkillNonChaosDamageGainAs"..toType', TO_TYPE),
    "name.DAMAGE_LEECH": ('"Damage" .. resource .. "Leech"', RESOURCE),
    "name.SELF_DAMAGE_LEECH": ('"SelfDamage" .. resource .. "Leech"', RESOURCE),
    "name.ELEMENTAL_DAMAGE_LEECH": ('"ElementalDamage" .. resource .. "Leech"', RESOURCE),
    "name.DAMAGE_LEECH_OF": ('dmgType .. "Damage" .. resource .. "Leech"', DMG_TYPE, RESOURCE),
    "name.CONDITION_NO_LEECH_FROM": ('"Condition:No" .. resource .. "LeechFrom" .. dmgType .. "Damage"', RESOURCE, DMG_TYPE),
    "name.NO_LEECH_FROM_ELEMENTAL": ('"No" .. resource .. "LeechFromElementalDamage"', RESOURCE),
    "name.LEECH_BASED_ON": ('resource .. "LeechBasedOn" .. dmgType .. "Damage"', RESOURCE, DMG_TYPE),
    "name.LEECH_BASED_ON_ELEMENTAL": ('resource .. "LeechBasedOnElementalDamage"', RESOURCE),
    "name.RESIST_EQUAL_TO_YOURS": ('"Enemy"..damageType.."ResistEqualToYours"', DAMAGE),
    "field.ATTRIBUTE": ("stat", "stat='{}'"),
    "field.RESOURCE": ("res", RES),
    "field.RADIUS": ("radiusKey", RADIUS),
    "field.RADIUS_METRES": ('radiusKey .. "Metres"', RADIUS),
    "field.RADIUS_MOD": ('key .. "Mod"', KEY),
    "field.HAS_OVERRIDE": ('res.."HasOverride"', RES),
    "field.DAMAGE_REDUCTION_MAX_OF": ('damageType.."DamageReductionMax"', DAMAGE),
    "field.BASE_DAMAGE_REDUCTION": ('"Base"..damageType.."DamageReduction"', DAMAGE),
    "field.BASE_DAMAGE_REDUCTION_WHEN_HIT": ('"Base"..damageType.."DamageReductionWhenHit"', DAMAGE),
    "field.RESIST": ('elem.."Resist"', ELEM),
    "field.RESIST_TOTAL": ('elem.."ResistTotal"', ELEM),
    "field.RESIST_OVER_CAP": ('elem.."ResistOverCap"', ELEM),
    "field.RESIST_OVER_75": ('elem.."ResistOver75"', ELEM),
    "field.RESIST_OVER_TIME": ('elem.."ResistOverTime"', ELEM),
    "field.MISSING_RESIST": ('"Missing"..elem.."Resist"', ELEM),
    "field.TOTEM_RESIST": ('"Totem"..elem.."Resist"', ELEM),
    "field.TOTEM_RESIST_TOTAL": ('"Totem"..elem.."ResistTotal"', ELEM),
    "field.TOTEM_RESIST_OVER_CAP": ('"Totem"..elem.."ResistOverCap"', ELEM),
    "field.MISSING_TOTEM_RESIST": ('"MissingTotem"..elem.."Resist"', ELEM),
    "field.RESERVED": ('pool.."Reserved"', POOL),
    "field.UNRESERVED": ('pool.."Unreserved"', POOL),
    "field.UNCANCELLABLE_RESERVATION": ('pool.."UncancellableReservation"', POOL),
    "field.CANCELLABLE_RESERVATION": ('pool.."CancellableReservation"', POOL),
    "field.RESERVED_PERCENT": ('pool.."ReservedPercent"', POOL),
    "field.UNRESERVED_PERCENT": ('pool.."UnreservedPercent"', POOL),
    "field.WARD_ON": ('"WardOn"..slot', SLOT),
    "field.ENERGY_SHIELD_ON": ('"EnergyShieldOn"..slot', SLOT),
    "field.ARMOUR_ON": ('"ArmourOn"..slot', SLOT),
    "field.EVASION_ON": ('"EvasionOn"..slot', SLOT),
    "field.LOWEST_OF_ARMOUR_AND_EVASION_ON": ('"LowestOfArmourAndEvasionOn"..slot', SLOT),
    "field.BLOCK": ("blockType", BLOCK),
    "field.EFFECTIVE_BLOCK": ('"Effective"..blockType', BLOCK),
    "field.GEAR": LIST,
    "field.RECOVERY_RATE_MOD": ('resource.."RecoveryRateMod"', RESOURCE),
    "field.REGEN": ('resource.."Regen"', RESOURCE),
    "field.REGEN_INC": ('resource.."RegenInc"', RESOURCE),
    "field.DEGEN": ('resource.."Degen"', RESOURCE),
    "field.RECOVERY": ('resource.."Recovery"', RESOURCE),
    "field.REGEN_RECOVERY": ('resource.."RegenRecovery"', RESOURCE),
    "field.REGEN_PERCENT": ('resource.."RegenPercent"', RESOURCE),
    "field.RECOUP": ('damageType .. recoupType .. "Recoup"', "damageType=''", RECOUP),
    "field.DAMAGE_RECOUP": ('damageType .. recoupType .. "Recoup"', DAMAGE, RECOUP),
    "field.PSEUDO_RECOUP": ('"PhysicalDamageMitigated"..resource.."PseudoRecoup"', RESOURCE),
    "field.PSEUDO_RECOUP_DURATION": ('"PhysicalDamageMitigated"..resource.."PseudoRecoupDuration"', RESOURCE),
    "field.AVOID_DAMAGE_CHANCE": ('"Avoid"..damageType.."DamageChance"', DAMAGE),
    "field.AILMENT_AVOID_CHANCE": ('ailment.."AvoidChance"', AILMENT),
    "field.SELF_DURATION": ('"Self"..ailment.."Duration"', AILMENT),
    "field.SELF_EFFECT": ('"Self"..ailment.."Effect"', AILMENT),
    "field.NOT_HIT_CHANCE": ('damageCategoryConfig.."NotHitChance"', CATEGORY),
    "field.EVADE_CHANCE_OF": ('damageCategoryConfig.."EvadeChance"', CATEGORY),
    "field.ENEMY_PEN": ('damageType.."EnemyPen"', DAMAGE),
    "field.ENEMY_DAMAGE_MULT": ('damageType.."EnemyDamageMult"', DAMAGE),
    "field.ENEMY_OVERWHELM": ('damageType.."EnemyOverwhelm"', DAMAGE),
    "field.ENEMY_DAMAGE": ('damageType.."EnemyDamage"', DAMAGE),
    "field.TAKEN_DAMAGE": ('damageType.."TakenDamage"', DAMAGE),
    "field.TAKEN_HIT_MULT": ('damageType.."TakenHitMult"', DAMAGE),
    "field.TAKEN_REFLECT": ('damageType.."TakenReflect"', DAMAGE),
    "field.TAKEN_DOT_MULT": ('damageType.."TakenDotMult"', DAMAGE),
    "field.RESIST_WHEN_HIT": ('damageType.."ResistWhenHit"', DAMAGE),
    "field.TAKEN_FLAT": ('damageType.."takenFlat"', DAMAGE),
    "field.DAMAGE_REDUCTION": ('damageType.."DamageReduction"', DAMAGE),
    "field.EFFECTIVE_APPLIED_ARMOUR": ('damageType.."EffectiveAppliedArmour"', DAMAGE),
    "field.RESIST_TAKEN_HIT_MULTI": ('damageType.."ResistTakenHitMulti"', DAMAGE),
    "field.AFTER_REDUCTION_TAKEN_HIT_MULTI": ('damageType.."AfterReductionTakenHitMulti"', DAMAGE),
    "field.BASE_TAKEN_HIT_MULT": ('damageType.."BaseTakenHitMult"', DAMAGE),
    "field.TAKEN_HIT": ('damageType.."TakenHit"', DAMAGE),
    "field.TAKEN_REFLECT_MULT": ('damageType.."TakenReflectMult"', DAMAGE),
    "field.HIT_TAKEN_HIT_MULT": ('hitType.."TakenHitMult"', HIT),
    "field.DAMAGE_HIT_TAKEN_HIT_MULT": ('damageType..hitType.."TakenHitMult"', DAMAGE, HIT),
    "field.ENERGY_SHIELD_BYPASS": ('damageType.."EnergyShieldBypass"', DAMAGE),
    "field.MIND_OVER_MATTER": ('damageType.."MindOverMatter"', DAMAGE),
    "field.MANA_EFFECTIVE_LIFE": ('damageType.."ManaEffectiveLife"', DAMAGE),
    "field.MOM_HIT_POOL": ('damageType.."MoMHitPool"', DAMAGE),
    "field.GUARD_ABSORB_RATE": ('damageType.."GuardAbsorbRate"', DAMAGE),
    "field.GUARD_ABSORB": ('damageType.."GuardAbsorb"', DAMAGE),
    "field.AEGIS": ('damageType.."Aegis"', DAMAGE),
    "field.AEGIS_DISPLAY": ('damageType.."AegisDisplay"', DAMAGE),
    "field.TOTAL_POOL": ('damageType.."TotalPool"', DAMAGE),
    "field.TOTAL_HIT_POOL": ('damageType.."TotalHitPool"', DAMAGE),
    "field.RECOUPABLE_DAMAGE_TAKEN": ('damageType.."RecoupableDamageTaken"', DAMAGE),
    "field.ELEMENTAL_RECOUP": ('"Elemental"..recoupType.."Recoup"', RECOUP),
    "field.TOTAL_RECOUP_RECOVERY": ('"Total"..recoupType.."RecoupRecovery"', RECOUP),
    "field.TOTAL_PSEUDO_RECOUP": ('"Total"..recoupType.."PseudoRecoup"', RECOUP),
    "field.RECOUP_RECOVERY_MAX": ('recoupType.."RecoupRecoveryMax"', RECOUP),
    "field.RECOUP_RECOVERY_AVG": ('recoupType.."RecoupRecoveryAvg"', RECOUP),
    "field.MAXIMUM_HIT_TAKEN": ('damageType.."MaximumHitTaken"', DAMAGE),
    "field.DOT_EHP": ('damageType.."DotEHP"', DAMAGE),
    "field.BUILD_DEGEN": ('damageType.."BuildDegen"', DAMAGE),
    "field.ENEMY_DEGEN": ('damageType.."EnemyDegen"', DAMAGE),
    "field.MIN_OF": ('damageType.."Min"', DAMAGE),
    "field.MAX_OF": ('damageType.."Max"', DAMAGE),
    "field.BONUS_MIN": ('damageType.."BonusMin"', DAMAGE),
    "field.BONUS_MAX": ('damageType.."BonusMax"', DAMAGE),
    "field.MIN_BASE": ('otherType.."MinBase"', "otherType='{}'"),
    "field.MAX_BASE": ('otherType.."MaxBase"', "otherType='{}'"),
    "field.SUMMED_MIN_BASE": ('damageType.."SummedMinBase"', DAMAGE),
    "field.SUMMED_MAX_BASE": ('damageType.."SummedMaxBase"', DAMAGE),
    "field.EFFECTIVE_EXPLODE_PERCENTAGE": ('damageType.."EffectiveExplodePercentage"', DAMAGE),
    "field.FACEBREAKER_MIN": ('"Facebreaker"..damageType.."Min"', DAMAGE),
    "field.FACEBREAKER_MAX": ('"Facebreaker"..damageType.."Max"', DAMAGE),
    "field.DAMAGE_MULTIPLIER": ('skillNameVar .. "DamageMultiplier"', BOOST),
    "field.UPTIME_RATIO": ('skillNameVar .. "UptimeRatio"', BOOST),
    "field.BOOST_COOLDOWN": ('skillNameVar .. "Cooldown"', BOOST),
    "field.DAMAGE_EFFECT": ('skillNameVar .. "DamageEffect"', BOOST),
    "field.AVG_DAMAGE": ('"Avg" .. skillNameVar .. "Damage"', BOOST),
    "field.AVG_DAMAGE_EFFECT": ('"Avg" .. skillNameVar .. "DamageEffect"', BOOST),
    "field.MAX_DAMAGE_EFFECT": ('"Max" .. skillNameVar .. "DamageEffect"', BOOST),
    "field.HAS_COST": ('resource.."HasCost"', RESOURCE),
    "field.COST": ('resource.."Cost"', RESOURCE),
    "field.COST_RAW": ('costName.."Raw"', "costName='{}Cost'"),
    "field.UPTIME": ('durationType.."Uptime"', "durationType='{}'"),
    "field.RESERVED_MOD": ('pool .. "ReservedMod"', POOL),
    "field.LEECH_DURATION": ('res .. "LeechDuration"', RES),
    "field.LEECH_INSTANCES": ('res .. "LeechInstances"', RES),
    "field.LEECH_AMOUNT_HIT_MIN": ('res .. "LeechAmountHitMin"', RES),
    "field.LEECH_AMOUNT_HIT_MAX": ('res .. "LeechAmountHitMax"', RES),
    "field.LEECH_AMOUNT_CRIT_MIN": ('res .. "LeechAmountCritMin"', RES),
    "field.LEECH_AMOUNT_CRIT_MAX": ('res .. "LeechAmountCritMax"', RES),
    "name.CANNOT_LEECH": LIST,
    "name.CANNOT_LEECH_FROM_SELF": LIST,
    "name.CONDITION_HAS_DAMAGE": ('"Condition:"..damageType.."HasDamage"', DAMAGE),
    "name.CONDITION_IS_HIGHEST_DAMAGE_TYPE": ('"Condition:"..highestType.."IsHighestDamageType"', "highestType='{}'"),
    "name.IGNORE_RESISTANCE": ('"Ignore"..damageType.."Resistance"', DAMAGE),
    "name.INSTANT_LEECH": ('"Instant" .. res .. "Leech"', RES),
    "name.LEECH_AMOUNT": ('res .. "LeechAmount"', RES),
    "name.LEECH_RATE": ('res .. "LeechRate"', RES),
    "name.LUCKY_HITS_CHANCE_OF": ('damageType.."LuckyHitsChance"', DAMAGE),
    "name.ON_HIT": LIST,
    "name.ON_KILL": LIST,
    "name.SELF_ON_HIT": LIST,
    "name.PENETRATION": ('damageType.."Penetration"', DAMAGE),
    "name.PENETRATION_MINIMUM": ('damageType.."PenetrationMinimum"', DAMAGE),
    "field.CRIT_AVERAGE": ('damageType.."CritAverage"', DAMAGE),
    "field.CRIT_MAX": ('damageType.."CritMax"', DAMAGE),
    "field.CRIT_MIN": ('damageType.."CritMin"', DAMAGE),
    "field.EFF_MULT": ('damageType.."EffMult"', DAMAGE),
    "field.HIT_AVERAGE": ('damageType.."HitAverage"', DAMAGE),
    "field.STORED_COMBINED_AVG": ('damageType.."StoredCombinedAvg"', DAMAGE),
    "field.STORED_CRIT_AVG": ('damageType.."StoredCritAvg"', DAMAGE),
    "field.STORED_CRIT_MAX": ('damageType.."StoredCritMax"', DAMAGE),
    "field.STORED_CRIT_MIN": ('damageType.."StoredCritMin"', DAMAGE),
    "field.STORED_HIT_AVG": ('damageType.."StoredHitAvg"', DAMAGE),
    "field.STORED_HIT_MAX": ('damageType.."StoredHitMax"', DAMAGE),
    "field.STORED_HIT_MIN": ('damageType.."StoredHitMin"', DAMAGE),
    "field.ENEMY_REGEN": LIST,
    "field.ON_HIT": LIST,
    "field.ON_HIT_RATE": LIST,
    "field.ON_KILL": LIST,
    "field.LEECH_GAIN_PER_HIT": LIST,
    "field.LEECH_GAIN_RATE": LIST,
    "field.LEECH_ACTIVE_INSTANCES": ('res .. "LeechActiveInstances"', RES),
    "field.LEECH_AMOUNT_INSTANT": ('res .. "LeechAmountInstant"', RES),
    "field.LEECH_AMOUNT_PER_HIT": ('res .. "LeechAmountPerHit"', RES),
    "field.LEECH_AMOUNT_TOTAL": ('res .. "LeechAmountTotal"', RES),
    "field.LEECH_BASE_EFFECTIVE": ('res .. "LeechBaseEffective"', RES),
    "field.LEECH_BASE_MAX": ('res .. "LeechBaseMax"', RES),
    "field.LEECH_BASE_MIN": ('res .. "LeechBaseMin"', RES),
    "field.LEECH_CRIT_ACTIVE_CHANCE": ('res .. "LeechCritActiveChance"', RES),
    "field.LEECH_INSTANT_PROPORTION": ('res .. "LeechInstantProportion"', RES),
    "field.LEECH_RATE_INSTANT": ('res .. "LeechRateInstant"', RES),
    "field.LEECH_RATE_OVER_TIME": ('res .. "LeechRateOverTime"', RES),
    "field.LEECH_RATE_TOTAL": ('res .. "LeechRateTotal"', RES),
    "field.LEECH_AMOUNT_AVG": ('res .. "LeechAmountAvg"', RES),
    "field.LEECH_AMOUNT_CRIT_AVG": ('res .. "LeechAmountCritAvg"', RES),
    "field.LEECH_AMOUNT_HIT_AVG": ('res .. "LeechAmountHitAvg"', RES),
    "field.LEECH_FROM": ('res .. "LeechFrom" .. dmgType', RES, DMG_TYPE),
    "condition.USING_WEAPON": ('"Using"..info.flag', "info={{flag='{}'}}"),
    "condition.USING_SLOT": ('"Using"..slotName', "slotName='{}'"),
    "condition.CAN_APPLY_EXPOSURE": LIST,
    "condition.ACC_RATING_HIGHER_THAN_MAX_LIFE": ('pass.label:gsub(" ", "") .. "AccRatingHigherThanMaxLife"', "pass={{label='{}'}}"),
    "condition.LOW": ('"Low"..pool', POOL),
    "condition.NO_LEECH_FROM": ('"No" .. resource .. "LeechFrom" .. dmgType .. "Damage"', RESOURCE, DMG_TYPE),
    "source.MAX_RESISTANCE_CONVERSION": ('resFrom.." To "..resTo.." Max Resistance Conversion"', FROM, TO),
    "source.RESISTANCE_CONVERSION": ('resFrom.." To "..resTo.." Resistance Conversion"', FROM, TO),
    "source.MELDING_OF_THE_FLESH": ('highestResistMaxType.." Melding of the Flesh"', "highestResistMaxType='{}'"),
    "source.INSTEAD_APPLIES_TO": ('resourceName.." instead applies to "..resources[j]', REGEN, NEXT),
    "source.REGENERATION_RECOVERS": ('resourceName.." Regeneration Recovers "..resources[j]', REGEN, NEXT),
    "source.REGEN": ('resourceName.."Regen"', REGEN),
    # O-f
    "name.AS_THOUGH_DEALING": ('ailment.."AsThoughDealing"', AILMENT),
    "name.CAN_INFLICT": ('"Can"..ailmentType', AILMENT_TYPE),
    "name.CAN_INFLICT_WITH": ('damageType.."Can"..ailmentType', DAMAGE, AILMENT_TYPE),
    "name.CANNOT_INFLICT": ('"Cannot"..ailmentType', AILMENT_TYPE),
    "name.CANNOT_INFLICT_WITH": ('damageType.."Cannot"..ailmentType', DAMAGE, AILMENT_TYPE),
    "name.AILMENT_HIT_DAMAGE": ('ailment .. damageType .. "HitDamage"', AILMENT, DAMAGE),
    "name.AILMENT_CRIT_DAMAGE": ('ailment .. damageType .. "CritDamage"', AILMENT, DAMAGE),
    "name.BUILDUP_WITH": ('damageType .. ailment .. "Buildup"', DAMAGE, AILMENT),
    "name.CAN_STACK": ('ailment .. "CanStack"', AILMENT),
    "name.STACKS": ('ailment .. "Stacks"', AILMENT),
    "name.MULTIPLIER_STACKS": ('"Multiplier:" .. ailment .. "Stacks"', AILMENT),
    "name.CONDITION_SINGLE": ('"Condition:Single" .. ailment', AILMENT),
    "name.FASTER": ('ailment .. "Faster"', AILMENT),
    "name.SLOWER": ('ailment .. "Slower"', AILMENT),
    "name.SELF_FASTER": ('"Self" .. ailment .. "Faster"', AILMENT),
    "name.DURATION_BASE": ('ailment .. "DurationBase"', AILMENT),
    "name.TO_CHAOS": ('ailment .. "ToChaos"', AILMENT),
    "name.TO_FIRE": ('ailment .. "ToFire"', AILMENT),
    "name.ENEMY_DURATION": ('"Enemy" .. ailment .. "Duration"', AILMENT),
    "name.ENEMY_AILMENT_DURATION_OF": ('"Enemy" .. ailmentTypeMod .. "AilmentDuration"', AILMENT_KIND),
    "name.SELF_AILMENT_DURATION_OF": ('"Self" .. ailmentTypeMod .. "AilmentDuration"', AILMENT_KIND),
    "name.ENEMY_CHANCE": ('"Enemy"..ailment.."Chance"', AILMENT),
    "name.SELF_CHANCE": ('"Self"..ailment.."Chance"', AILMENT),
    "name.SELF_MAGNITUDE": ('"Self"..ailment.."Magnitude"', AILMENT),
    "name.THRESHOLD": ('ailment.."Threshold"', AILMENT),
    "name.BUILDUP": ('ailment.."Buildup"', AILMENT),
    "name.ENEMY_BUILDUP": ('"Enemy"..ailment.."Buildup"', AILMENT),
    "name.PIN_BUILDUP_INSTEAD_OF": ('"PinBuildupInsteadOf"..ailment.."Buildup"', AILMENT),
    "field.SKILL_AILMENT": ('string.lower(ailment)', AILMENT),
    "field.SKILL_CAN_STACK": ('ailment:lower() .. "CanStack"', AILMENT),
    "field.SKILL_DURATION_IS_SKILL_DURATION": ('ailment:lower() .. "DurationIsSkillDuration"', AILMENT),
    "field.SKILL_INFLICT": ('"inflict"..ailment', AILMENT),
    "field.SKILL_APPLY_EXPOSURE": ('"apply"..element.."Exposure"', "element='{}'"),
    "field.AILMENT_MIN": ('ailment .. damageType .. "Min"', AILMENT, DAMAGE),
    "field.AILMENT_MAX": ('ailment .. damageType .. "Max"', AILMENT, DAMAGE),
    "field.AILMENT_CHANCE": ('ailment.."Chance"', AILMENT),
    "field.AILMENT_CHANCE_WITH": ('ailmentDamageType .. ailment .. "Chance"', AILMENT_DAMAGE, AILMENT),
    "field.CHANCE_ON_HIT": ('ailment.."ChanceOnHit"', AILMENT),
    "field.CHANCE_ON_CRIT": ('ailment.."ChanceOnCrit"', AILMENT),
    "field.CHANCE_PER_HIT": ('ailment .. "ChancePerHit"', AILMENT),
    "field.STACKS": ('ailment.."Stacks"', AILMENT),
    "field.STACKS_MAX": ('ailment .. "StacksMax"', AILMENT),
    "field.STACK_POTENTIAL": ('ailment .. "StackPotential"', AILMENT),
    "field.STACK_POTENTIAL_PERCENT": ('ailment .. "StackPotentialPercent"', AILMENT),
    "field.ROLL_AVERAGE": ('ailment .. "RollAverage"', AILMENT),
    "field.MAGNITUDE_EFFECT": ('ailment .. "MagnitudeEffect"', AILMENT),
    "field.AILMENT_EFF_MULT": ('ailment .. "EffMult"', AILMENT),
    "field.UNMITIGATED_DAMAGE": ('ailment .. "UnmitigatedDamage"', AILMENT),
    "field.AILMENT_DAMAGE": ('ailment .. "Damage"', AILMENT),
    "field.AILMENT_DPS": ('ailment .. "DPS"', AILMENT),
    "field.TOTAL_AILMENT_DPS": ('"Total" .. ailment .. "DPS"', AILMENT),
    "field.AILMENT_DURATION": ('ailment .. "Duration"', AILMENT),
    "field.AILMENT_EFFECT_MOD": ('ailment.."EffectMod"', AILMENT),
    "field.BUILDUP_AVG": ('ailment .. "BuildupAvg"', AILMENT),
    "field.CRIT_AVERAGE": ('damageType.."CritAverage"', DAMAGE),
    "field.EFF_MULT": ('damageType.."EffMult"', DAMAGE),
    "field.HIT_AVERAGE": ('damageType.."HitAverage"', DAMAGE),
    "field.STORED_CRIT_MAX": ('damageType.."StoredCritMax"', DAMAGE),
    "field.STORED_CRIT_MIN": ('damageType.."StoredCritMin"', DAMAGE),
    "field.STORED_HIT_MAX": ('damageType.."StoredHitMax"', DAMAGE),
    "field.STORED_HIT_MIN": ('damageType.."StoredHitMin"', DAMAGE),
    "source.AILMENT": ('ailment:lower()', AILMENT),
    # O-g
    "name.DOT_MULTIPLIER_OF": ('damageType.."DotMultiplier"', DAMAGE),
    "field.DOT": ('damageType.."Dot"', DAMAGE),
    "field.DOT_IF_DECAY": ('damageType.."DotIfDecay"', DAMAGE),
    "field.DOT_EFF_MULT": ('damageType.."DotEffMult"', DAMAGE),
    "field.PER_SECOND_COST": ('usedResource.."PerSecondCost"', "usedResource='{}'"),
    "field.PER_SECOND_HAS_COST": ('resource.."PerSecondHasCost"', RESOURCE),
    "field.WITH_AILMENT_DPS": ('"With" .. ailment .. "DPS"', AILMENT),
    # Start of calcs.perform
    "name.FLASK_EFFECT_NOT_REMOVED": ('type.."FlaskEffectNotRemoved"', FLASK),
    "name.FLASK_RECOVERY": ('"Flask"..type.."Recovery"', FLASK),
    "name.FLASK_RECOVERY_RATE_OF": ('"Flask"..type.."RecoveryRate"', FLASK),
    "name.FLASK_DOES_NOT_APPLY": ('type.."FlaskDoesNotApply"', FLASK),
    "name.FLASK_APPLIES_TO_ENERGY_SHIELD": ('type.."FlaskAppliesToEnergyShield"', FLASK),
    "name.FLASK_APPLIES_TO_LIFE": ('type.."FlaskAppliesToLife"', FLASK),
    "name.GUARD_FROM_FLASK_RECOVERY": ('"GuardFrom"..type.."FlaskRecovery"', FLASK),
    "field.REQ": ('"Req"..attr', ATTR),
    "field.REQ_STRING": ('"Req"..attr.."String"', ATTR),
    "field.MIN_ON_WEAPON": ('damageType .. "Min" .. "OnWeapon " .. i', DAMAGE, HAND),
    "field.MAX_ON_WEAPON": ('damageType .. "Max" .. "OnWeapon " .. i', DAMAGE, HAND),
    "field.ACCURACY_ON_WEAPON": ('"AccuracyOnWeapon " .. i', HAND),
    "source.ES_TO_LIFE_CONVERSION": ('slot.." ES to Life Conversion"', SLOT_NAME),
}
# The same family under another spelling in the ported ranges
OTHER = {
    'damageType .. kind',  # STORED_CRIT_AVG and STORED_COMBINED_AVG in CalcTriggers
    # Dynamic names bound per buff or skill at snapshot time.
    '"AffectedBy"..buff.name:gsub(" ","")',
    '"AffectedBy"..buff.name:sub(6):gsub(" ","")',
    '"AffectedBy"..guard.name:gsub(" ","")',
    '"AffectedBy"..warcryName',
    '"Multiplier:"..activeSkill.activeEffect.grantedEffect.name:gsub("%s+", "").."MaxStages"',
    '"Multiplier:"..activeSkill.activeEffect.grantedEffect.name:gsub("%s+", "").."StageAfterFirst"',
    '"Multiplier:"..buff.name.."Stack"',
    '"Multiplier:"..buff.stackLimitVar',
    '"Multiplier:"..buff.stackVar',
    '"Num"..warcryName.."Empowers"',
    '"SelfCast"..buff.name:gsub(" ","")',
    'buff.name:gsub(" ", "").."Effect"',
    'buff.name:gsub(" ", "").."Magnitude"',
    'warcryName.."EmpoweredAttacks"',
    'res .. "ConvertToEnergyShield"', 'res .. "ConvertToArmour"', 'res .. "ConvertToEvasion"',  # CONVERT_TO
    '"Extra"..res.name', 'res.name.."Total"', 'resFrom.."Resist"', 'resTo.."Resist"',
    'resFrom.."ResistMax"', 'resTo.."ResistMax"', 'recoupType .. "RecoveryRateMod"',
    'resources[j]:gsub(" ", "").."Regen"', 'resources[j]:gsub(" ", "").."Recovery"',
    'damageType.."EnergyShieldRecoup"', 'actor.output[radiusKey]',
    'damageTypeFrom.."Damage"', 'damageConvertedType.."TakenDamage"', 'damageType.."Resist"', 'damageType.."ResistOverTime"',
    'damageType.."AttackTakenHitMult"', 'damageType.."SpellTakenHitMult"',  # DAMAGE_HIT_TAKEN_HIT_MULT
    '"Effective"..damageCategoryConfig.."BlockChance"',  # EFFECTIVE_BLOCK and EFFECTIVE_AVERAGE_BLOCK_CHANCE
    # calcs.applyDmgTakenConversion, damageMitigationMultiplierForType and calcs.takenHitFromDamage
    'sourceType.."DamageTakenAs"..damageType', 'sourceType.."DamageFromHitsTakenAs"..damageType',
    '"Base" .. type .. "DamageReduction"', '"Base" .. type .. "DamageReductionWhenHit"',
    '"SelfIgnore" .. "Base" .. type .. "DamageReduction"', '"SelfIgnore" .. type .. "DamageReduction"',
    'type .. "EffectiveAppliedArmour"', 'type .. "EnemyOverwhelm"', 'type .. "ResistTakenHitMulti"',
    'damageConvertedType.."takenFlat"', 'damageConvertedType .. "AfterReductionTakenHitMulti"',
    # Slice E-c
    '"Base"..damageConvertedType.."DamageReduction"', '"Base"..damageConvertedType.."DamageReductionWhenHit"',
    '"SelfIgnore".."Base"..damageConvertedType.."DamageReduction"', '"SelfIgnore"..damageConvertedType.."DamageReduction"',
    'damageConvertedType.."DamageReduction"', 'damageConvertedType.."EffectiveAppliedArmour"', 'damageConvertedType.."EnemyOverwhelm"',
    'damageConvertedType.."ResistTakenHitMulti"', 'damageConvertedType.."TotalHitPool"', 'partType.."TotalHitPool"',
    'damageConvertedType.."BuildDegen"', 'damageConvertedType.."EnemyDegen"', 'damageConvertedType.."TakenDotMult"',
    '"PhysicalDamageMitigated"..recoupType.."PseudoRecoup"', '"PhysicalDamageMitigated"..recoupType.."PseudoRecoupDuration"',
    'recoupType.."RegenerationRecovers"..recoupTypeList[j]', '"UnaffectedBy"..recoupType.."Regen"', '"UnaffectedBy"..recoupTypeList[j].."Regen"',
    '"No"..recoupTypeList[j].."Regen"', '"CannotGain"..recoupTypeList[j]', '"Self"..source.."Effect"',
    'damageType.."DamageTakenFromProjectileAttacks"',  # DAMAGE_TAKEN_FROM_CATEGORY_ATTACKS
    'type.."Damage"', 'fromType.."DamageGainAs"..toType', '"DamageGainAs"..toType',  # DAMAGE_OF, DAMAGE_GAIN_AS, ANY_DAMAGE_GAIN_AS
    'manaType.."Cost"', 'val.type.."Cost"', 'pool .. "ReservationEfficiency"',  # COST_OF, RESERVATION_EFFICIENCY_OF
    'damageTypeMin.."Base"', 'damageTypeMax.."Base"', '"No" .. resource .. "LeechFromPhysicalDamage"',
    '"PhysicalDamage" .. resource .. "Leech"', 'name.."Damage"..res.."Leech"',  # DAMAGE_LEECH_OF
    '"Damage"..res.."Leech"', '"SelfDamage"..res.."Leech"', '"ElementalDamage"..res.."Leech"',
    'res .. "LeechAmount" .. passTag .. "Avg"', 'res .. "LeechAmount" .. passTag .. "Min"', 'res .. "LeechAmount" .. passTag .. "Max"',
    '"LifeLeechFrom" .. dmgType', '"ManaLeechFrom" .. dmgType', '"EnergyShieldLeechFrom" .. dmgType',  # LEECH_FROM
    'dmgType .. minMaxTag .. "Min"', 'dmgType .. minMaxTag .. "Max"', 'dmgType .. passTag .. "Average"',  # MIN_OF, CRIT_MIN and so on
    'elementUsed.."Penetration"', 'elementUsed.."PenetrationMinimum"', 'highestType.."HitAverage"',
    'res .. "OnHit"', 'res .. "OnHitRate"', 'res .. "RecoveryRateMod"',
    'skillNameVar .. "CombinedDamageMultiplier"', 'additionalSkillNameVar .. "UptimeRatio"',  # DAMAGE_MULTIPLIER and UPTIME_RATIO
    # O-f
    '"Cannot"..ailment', '"Cannot"..flatAilment', 'type.."Can"..damagingAilment', '"inflict"..flatAilment',
    '"Enemy" .. ailmentDamageType .."ResistEqualToYours"', 'ailmentDamageType .. "DamageTaken"', 'ailmentDamageType .. "DamageTakenOverTime"',
    '"Self"..flatAilment.."Chance"', 'flatAilment .. "Chance"', 'flatAilment.."Chance"',  # BLEED_CHANCE, POISON_CHANCE
    'flatAilment.."Chance" .. val', 'flatAilment.."ChanceOnHit"', 'flatAilment.."ChanceOnCrit"', 'dmg_type.."HitAverage"', 'dmg_type.."CritAverage"',
    'usedResource.."PerSecondHasCost"',  # O-g
    'element.."Resist"', 'element.."ExposureChance"',
    # Start of calcs.perform
    '"Using"..item.baseName:gsub("%s+", "")',  # Flask.using and Charm.using of start/flasks.rs
    '"EffectOfBonusesFrom" .. slot',  # Worn.effect of start/gear.rs
    'attr.."RequirementsOn"..reqSource.sourceSlot',  # Need.fields of start/requirements.rs
    'checkedAttributeStr.."String"',  # REQ_STRING
    '"Condition:"..val.condition',  # CONDITION_CHILLED and CONDITION_SHOCKED
}
# Built texts that are neither names nor fields: actor fields, skillData and skill names
NOT_NAMES = {
    'name.."Efficiency"', 'name.."ReservationFlatForced"', 'name.."ReservationPercentForced"',
    'name.."ReservedBase"', 'name.."ReservedPercent"', '"blasphemyReservationFlat" .. name',
    '"enduringLegacyReservationFlat" .. name',
    '"reserved_"..name.."Base"', '"reserved_"..name.."Percent"', '"uncancellable_"..name.."Reservation"',
    '"reserved_"..pool.."Base"', '"reserved_"..pool.."Percent"', '"uncancellable_"..pool.."Reservation"',
    'name.."Max"', 'name.."WhenHit"', '"Base"..name', '"Base"..name.."WhenHit"',  # damageReductionKeys
    '"4Second" .. recoupType .. "Recoup"', 'slot.."ESAndArmour"',  # Breakdown only
    '"enemy"..damageType.."Damage"', '"enemy"..damageType.."Pen"', '"enemy"..damageType.."Overwhelm"',  # data.rs reads these inputs
    'source.."PercentBase"', '"enemy"..damageType.."enemyOverwhelm"', 'damageTypeTo.."skill"',
    'activeSkill.minion.type.."PermanentDuration"',  # Place.minion_permanent of offence.rs
    'val.text.."ReservationFlat"', 'val.text.."ReservationPercent"',  # Only for Mana: SKILL_MANA_RESERVATION_FLAT
    'weightStat.."Max"',  # combineStat, not called in these sections
    '"enemy"..damageType.."Resist"', 'damageType.."Resist"',  # calcResistForType, the same
    '"CullingStrike"..enemyRarity.."Threshold"',  # Static.culling_strike_normal_threshold of data.rs
    '"Enemy"..sourceRes.."ResistEqualToYours"',  # For breakdowns only
    '"accuracyPenalty" .. distance .. "m"', '"accuracyPenalty" .. entry.distance .. "m"',  # A local table
    '"Ignore"..damageType.."Resistance"',  # A local function that O-e calls
    'ailment .. "ChanceMultiplier"', 'ailment .. "DamageScale"', 'ailment .. "PercentBase"', 'ailmentDamageType .. "Dot"',  # data.rs reads these
    'ailment:lower() .. "Cfg"', '"OH" .. ailment:lower() .. "Cfg"',  # The cfgs in DotCfgs of offence_ailment.rs
    'pass.label ~= "Off Hand" and (ailment:lower() .. "Cfg") or ("OH" .. ailment:lower() .. "Cfg")',
    '"Desired"..ailment.."Val"',  # Breakdown only
    '"dot"..damageType.."Cfg"',  # The cfgs in SkillDots of offence_dot.rs
    # Start of calcs.perform
    '"weaponData" .. i', '"Weapon " .. i', 'lType.."EffectNotRemoved"', 'lType.."Base"', 'type:lower().."Total"',  # Inputs of start.rs
    'checkedAttributeStr.."Item"',  # Work.required of start.rs
    'sourceName.." - ".. buffValue .."% per "..minionName',  # Umbral Well, for minions only
}
# Names in the ported ranges that Rust does not ask for: nothing reads the answers, only the code of the
# warcries that offence_exert.rs refuses, or that of Impale, whose chance is always 0
NOT_ASKED = {
    "name": {
        "Multiplier:EmpoweringWarcryCount", "MinimumWarcryPower", "WarcryPower",
        "ExertDoubleDamageChance",
        "Multiplier:NearbyAlly", "RallyingExertMoreDamagePerAlly",
        "ImpaleEffect", "ImpaleEffectOnBleed", "ImpaleStacksMax", "ImpaleAdditionalDurationChance", "Multiplier:ImpaleStacks",
        "EnemyImpalePhysicalDamageReduction", "IgnoreEnemyImpalePhysicalDamageReduction",
        "NumIntimidatingExerts", "NumRallyingExerts", "NumBattlemageExerts", "DebuffEffect",
        # Behind `Sum(...) or`, which is never false
        "SelfTripleDamageChance",
        # The breakdown of the Calcs tab, and damage to players, which offence_hit.rs refuses
        "PvpDamageMultiplier", "PvpTvalueMultiplier",
        # Only asked with a minion of the main skill, which start.rs refuses, or inputs
        "FlasksApplyToMinion", "ParentNonUniqueFlasksAppliedToYou", "QuickSilverAppliesToAllies", "UmbralWellBuffValue",
        "Multiplier:SummonedMinion", "Multiplier:MinionPresenceCount",
    },
    "field": {"NumIntimidatingExerts", "NumRallyingExerts", "NumBattlemageExerts", "PhysicalStoredCombinedAvg", "ImpaleDPS", "WithImpaleDPS",
              "DisplayDamage", "PvpAverageHit"},
    "condition": set(),
}
# Start of calcs.perform: only with a minion of the main skill, which start.rs refuses. The row of the shocked ground is an input.
NOT_ASKED["field"] |= {"Minion"}
NOT_ASKED["condition"] |= {"UsingQuicksilverFlask"}
NOT_ASKED["source"] = {"Umbral Well", "Shocked Ground"}
# After the buffs: two flags of the party that the loader asks, what closing.rs and misc.rs refuse, a flag whose branches do the same,
# and the modifiers with tags, which are inputs (`Made` of closing.rs)
NOT_ASKED["name"] |= {"PartyMemberFortifyEqualToYours", "PartyMemberMaximumEnduranceChargesEqualToYours", "ChecksHighestDamage",
                      "Multiplier:SoulEater"}
NOT_ASKED["source"] |= {"Supported Companions", "Fanaticism", "Satiated", "Withered", "Incision"}


def load():
    c.CDLL(str(Path("runtime/lua51.dll").resolve()))  # The other DLL links to it.
    dll = c.CDLL(str(Path("native/target/release/pob_power.dll").resolve()))
    dll.pob_calc_name.argtypes = [c.c_size_t, c.c_uint32, c.c_char_p, c.c_size_t]
    dll.pob_calc_name.restype = c.c_size_t
    buffer = c.create_string_buffer(4096)

    def text(line, index=0xFFFFFFFF):
        size = dll.pob_calc_name(line, index, buffer, 4096)
        return buffer.raw[:size].decode()

    line = 0
    while head := text(line):
        kind, constant, pattern, *keys = head.split("\x1e")
        texts = []
        while entry := text(line, len(texts)):
            texts.append(entry)
        if not keys:
            texts = [pattern]  # The empty source ends the loop above at once
        yield kind, constant, pattern, [key.split("\x1f") for key in keys], texts
        line += 1


def ported():
    for name, start, end in RANGES:
        body = SOURCES[name]
        assert body.count(start) == 1 and body.count(end) == 1, (name, start, end)
        body = body[body.index(start):body.index(end)]
        yield re.sub(r"--(?!\[).*", "", body)


def arguments(text, at):
    """The top-level arguments of a call whose bracket opens before `at`."""
    parts, depth, start = [], 1, at
    for match in re.finditer(r'"[^"]*"|[({\[]|[)}\]]|,', text[at:]):
        token = match.group()
        if token in "({[":
            depth += 1
        elif token in ")}]":
            depth -= 1
        if depth == 0 or token == "," and depth == 1:
            parts.append(text[start:at + match.start()].strip())
            start = at + match.end()
        if depth == 0:
            return parts


def missing(known):
    """Literal names, fields and built texts in the ported ranges that names.rs lacks."""
    literal = re.compile(r'"([^"]*)"')
    call = re.compile(r":(?:Sum|More|Flag|Override|List|Tabulate|Max|HasMod|Sum\w+Values|(New|Replace)Mod)\("
                      r"|calcLib\.(?:mod|mods|val)\(")
    built = re.compile(r'(?:[\w.\[\]]+(?::gsub\([^)]*\))?\s*\.\.\s*)*(?:"[^"]*"|[\w.\[\]]+(?::gsub\([^)]*\))?)'
                       r'(?:\s*\.\.\s*(?:"[^"]*"|[\w.\[\]]+(?::gsub\([^)]*\))?))+')
    expressions = {entry[0] for entry in FAMILIES.values() if entry} | OTHER | NOT_NAMES
    squeeze = {expression.replace(" ", "") for expression in expressions}
    for text in ported():
        for match in call.finditer(text):
            parts = arguments(text, match.end())
            for part in parts:
                part = part.rsplit(" and ", 1)[-1]  # isElemental[elem] and "ElementalResist"
                found = literal.fullmatch(part)
                if found and found[1] not in ("BASE", "INC", "MORE", "FLAG", "LIST", "OVERRIDE", "MAX", "CHANCE"):
                    if found[1] not in known["name"] | NOT_ASKED["name"]:
                        yield "name", found[1]
                if match[1]:
                    break
            if match[1] and len(parts) > 3 and (found := literal.fullmatch(parts[3])):
                if found[1] in NOT_ASKED["source"]:
                    continue
                if found[1] not in known["source"]:
                    yield "source", found[1]
        for pattern, kind in ((r'\boutput\.(\w+)|\boutput\["([^"]+)"\]', "field"),
                              (r'(?:condList|conditions)\["([^"]+)"\]|\bconditions\.(\w+)', "condition")):
            for match in re.finditer(pattern, text):
                found = match[1] or match[2]
                if found not in known[kind] | NOT_ASKED[kind]:
                    yield kind, found
        for line in text.splitlines():
            if "breakdown" in line or "s_format" in line or "Regeneration:" in line:
                continue
            for match in re.finditer(r'\[([^\[\]]*\.\.[^\[\]]*(?:\[j\][^\[\]]*)?)\]', line):
                if match[1].replace(" ", "") not in squeeze:
                    yield "expression", match[1]
            for match in call.finditer(line):
                for part in arguments(line + ")" * 9, match.end()) or ():
                    if ".." in part and not part.startswith("{") and built.fullmatch(part):
                        if part.replace(" ", "") not in squeeze:
                            yield "expression", part


def main():
    failures, records, expected = [], [], []
    known, families = {}, set()
    for kind, constant, pattern, keys, texts in load():
        known.setdefault(kind, set()).update(texts)
        label = f"{kind}.{constant}"
        if not keys:
            if not any(re.search(r'(?:["\'.:]|\{ (?=\w+ = ))' + re.escape(pattern) + r"\b", body) for body in SOURCES.values()):
                failures.append(f"{label}: {pattern} is not in the modules")
            continue
        families.add(label)
        if label not in FAMILIES:
            failures.append(f"{label}: no Lua expression")
            continue
        if FAMILIES[label] is LIST:
            if sum(bool(re.search(rf'"{text}"|\boutput\.{text}\b', body)) for text in texts for body in SOURCES.values()) < 2:
                failures.append(f"{label}: fewer than two members in the modules")
            continue
        expression, *setups = FAMILIES[label]
        if not any(expression in body for body in SOURCES.values()):
            failures.append(f"{label}: {expression} is not in the modules")
        fixed = [setup for setup in setups if "{" not in setup]
        setups = [setup for setup in setups if "{" in setup]
        assert len(setups) == len(keys), label
        assert len(texts) == len(list(product(*keys)))
        for index, text in zip(product(*keys), texts):
            values = [SPACED.get(key, key) if setup is NEXT else key for setup, key in zip(setups, index)]
            setup = [setup.format(value) for setup, value in zip(setups, values)]
            records.append(" ".join(fixed + setup) + "\x1f" + expression)
            expected.append((label, index, text))
    failures += [f"{label}: not in names.rs" for label in FAMILIES if label not in families]
    results = runtime.run("calc_names.lua", "\x1e".join(records)).split("\x1e")
    assert len(results) == len(expected)
    for (label, index, text), result in zip(expected, results):
        if text != result:
            failures.append(f"{label}{list(index)}: Rust has {text!r}, Lua gives {result!r}")
    failures += sorted({f"names.rs lacks the {kind} {text}" for kind, text in missing(known)})
    for failure in failures:
        print(failure)
    total = sum(map(len, known.values()))
    print(f"{total} texts, {len(families)} families, {len(records)} expressions evaluated, {len(failures)} differences")
    if failures:
        raise SystemExit("Native names differ from Lua")
    print("Native names validated")


if __name__ == "__main__":
    main()
