local ffi = require("ffi")
ffi.cdef[[
double pob_hit_chance(double, double, int);
double pob_monster_hit_chance(double, double);
double pob_deflect_chance(double, double, double);
double pob_armour_reduction(double, double, double);
]]

return function(lib)
	return {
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
end
