local ffi = require("ffi")
ffi.cdef[[
double pob_scale_effect(double, double, double, int);
int pob_match_mod(int64_t, int64_t, int64_t, int64_t, int64_t);
double pob_scale_mod(double, double, double, double, double, int, int, int, int);
int pob_mod_threshold(double, double, int, int, double);
]]

return function(lib)
	local matchAll = KeywordFlag.MatchAll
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
		return lib.pob_scale_mod(value, base, factor or (percent and 100 or 1), tag.base or 0, limit or 0,
			kind, percent and 1 or 0, tag.floor and 1 or 0, multiplier and tag.invert and 1 or 0)
	end

	local function modThreshold(value, threshold, upper, equals, percent)
		return lib.pob_mod_threshold(value, threshold, upper and 1 or 0, equals and 1 or 0, percent or 100) ~= 0
	end

	local function scaleEffect(value, scale, precision, nearest)
		return lib.pob_scale_effect(value, scale, precision and 10 ^ precision or 0, nearest and 1 or 0)
	end

	return { matchMod = matchMod, scaleMod = scaleMod, modThreshold = modThreshold, scaleEffect = scaleEffect }
end
