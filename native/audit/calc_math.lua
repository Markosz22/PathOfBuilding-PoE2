-- Compares tools.rs with Common.lua and LuaJIT, bit for bit. Argument: number of random values.
local ffi = require("ffi")
local count = tonumber((...))
local powerCount = math.ceil(count / 4)
ffi.cdef[[ double pob_calc_math(uint32_t, double, double); typedef union { double x; uint64_t bits; uint32_t word[2]; } CalcBits; ]]
local lib = ffi.load("native/target/release/pob_power.dll")
local out, failed = {}, false
local function log(...) out[#out + 1] = string.format(...) end

-- The functions as Common.lua defines them
local common = assert(io.open("src/Modules/Common.lua", "rb")):read("*a"):gsub("\r\n", "\n")
local text = {}
for _, name in ipairs({ "round", "floor" }) do
	text[#text + 1] = assert(common:match("\n(function " .. name .. "%(.-\nend)\n"), "Common.lua has no " .. name)
end
local lua = setmetatable({ m_floor = math.floor }, { __index = _G })
setfenv(assert(loadstring(table.concat(text, "\n"))), lua)()

local bits = ffi.new("CalcBits")
local function word(x)
	bits.x = x
	return x ~= x and "nan" or bit.tohex(bits.word[1]) .. bit.tohex(bits.word[0])
end
-- LuaJIT's own generator, so that a run repeats
math.randomseed(20240607)
local random = math.random
local edges = { 0, -0, 0.5, -0.5, 1.5, -1.5, 2.5, 0.49999999999999994, -0.49999999999999994, 1 / 0, -1 / 0, 0 / 0, 5e-324, -5e-324,
	2 ^ 31, -2 ^ 31, 2 ^ 32 + 0.5, 2 ^ 51 + 0.5, 2 ^ 52 - 0.5, 2 ^ 52 + 1, 2 ^ 53, -2 ^ 53, 2 ^ 63, 1e300, -1e300, 1.7976931348623157e308,
	0.005, 1.005, 2.675, -2.675, 1.4999, 1.49995, 0.99995, -0.0001, 0.1, 0.7, 0.9999 }
edges[2] = -edges[1]
local function value(i)
	if i <= #edges then return edges[i] end
	local kind = i % 6
	if kind == 0 then return (random(0, 2000001) - 1000000) / 2 -- Halves
	elseif kind == 1 then return (random(0, 2000001) - 1000000) / 100
	elseif kind == 2 then return (random() - 0.5) * 1000
	elseif kind == 3 then return (random() - 0.5) * 2 ^ random(-30, 60)
	elseif kind == 4 then return (random(0, 20001) - 10000) / 1000 + (random(0, 2) - 1) * 2 ^ -45 end
	bits.word[0], bits.word[1] = random(0, 2 ^ 32 - 1), random(0, 2 ^ 32 - 1)
	-- LuaJIT stores other types as NaN with a payload, so only its own NaN is safe.
	return bit.band(bits.word[1], 0x7ff00000) == 0x7ff00000 and 0 / 0 or bits.x
end

local function compare(label, code, decimals, own)
	local wrong, example = 0
	for i = 1, count do
		local x = value(i)
		local dec = decimals and i % 7 or 0
		local expected, actual = decimals and own(x, dec) or own(x), lib.pob_calc_math(code, x, dec)
		if word(expected) ~= word(actual) then
			wrong = wrong + 1
			example = example or ("x=%.17g dec=%d Lua %.17g Rust %.17g"):format(x, dec, expected, actual)
		end
	end
	failed = failed or wrong > 0
	log("%-22s %d values, %d differences %s", label, count, wrong, example or "")
end
for _, mode in ipairs({ "interpreter", "compiler" }) do
	jit[mode == "compiler" and "on" or "off"]()
	compare("round " .. mode, 0, false, function(x) return lua.round(x) end)
	compare("round decimals " .. mode, 1, true, function(x, dec) return lua.round(x, dec) end)
	compare("floor decimals " .. mode, 2, true, function(x, dec) return lua.floor(x, dec) end)
	local function pairwise(label, code, own)
		local wrong = 0
		for i = 1, count do
			local x, y = value(i), i % 3 == 0 and value(i % #edges + 1) or value(i + 1)
			if i % 5 == 0 then y = -x elseif i % 7 == 0 then y = x end
			if word(own(x, y)) ~= word(lib.pob_calc_math(code, x, y)) then wrong = wrong + 1 end
		end
		failed = failed or wrong > 0
		log("%-22s %d pairs, %d differences", label .. " " .. mode, count, wrong)
	end
	pairwise("min", 5, math.min)
	pairwise("max", 6, math.max)
end

-- x ^ y and math.pow, in every form that the Calc modules use. The compiler sees a constant where
-- the source has one or where it unrolls a loop counter. A power that Rust gives must be the one
-- that both the interpreter and the compiler give. Rust may refuse (NaN) only where they differ.
local powers = 0
local function power(label, body, code, base, exponent)
	local xs, ys = {}, {}
	for i = 1, powerCount do xs[i], ys[i] = base(i), exponent(i) end
	local source = "local pow, max, xs, ys, out = math.pow, math.max, ... for i = 1, #xs do local x, y = xs[i], ys[i] "..body.." end"
	local answers = {}
	for _, mode in ipairs({ "off", "on" }) do
		jit.flush()
		jit[mode]()
		local results = {}
		for i = 1, powerCount do results[i] = 0 end
		assert(loadstring(source))(xs, ys, results)
		answers[mode] = results
	end
	jit.off()
	local split, wrong, refused, example = 0, 0, 0, ""
	for i = 1, powerCount do
		local rust, interpreted, compiled = lib.pob_calc_math(code, xs[i], ys[i]), word(answers.off[i]), word(answers.on[i])
		if interpreted ~= compiled then split = split + 1 end
		if rust ~= rust then refused = refused + 1 end
		if interpreted ~= compiled and rust == rust or interpreted == compiled and word(rust) ~= interpreted and not (code ~= 9 and rust ~= rust and ys[i] == 2) then
			wrong = wrong + 1
			if wrong == 1 then example = (" e.g. %.17g ^ %.17g"):format(xs[i], ys[i]) end
		end
	end
	powers, failed = powers + 1, failed or wrong > 0
	log("pow %-34s %d values, interpreter and compiler differ in %d, refused %d, wrong %d%s", label, powerCount, split, refused, wrong, example)
	return split
end
local function chance(i) return i <= 201 and (i - 1) / 200 or random() end
local function size(i) return i <= 40 and i / 4 or random() * 10 ^ random(-3, 4) end
local function effectiveness() return 1 + random() / 20 end
local function always(x) return function() return x end end
local function whole(last) return function(i) return i % (last + 1) end end
for _, y in ipairs({ 0.4, 0.55, 0.57, 0.9, 2.5 }) do
	power("x ^ "..y, "out[i] = x ^ "..y, 7, size, always(y))
	power("x ^ y with y = "..y, "out[i] = x ^ y", 7, size, always(y))
end
power("actorLevel - 1", "out[i] = x ^ (y + 1 - 1)", 8, effectiveness, whole(99))
power("rerolls", "out[i] = pow(x, y)", 8, chance, whole(99))
-- Whether the compiler unrolls the inner loop depends on where the chunk is in memory. Every attempt is compared.
local split
for _ = 1, 20 do
	split = power("rerolls, unrolled loop", "for k = 1, 3 do local z = pow(x, k) if k == y then out[i] = z end end", 8, chance, function(i) return 1 + i % 3 end)
	if split > 0 then break end
end
power("whole instances", "out[i] = x ^ max(y, 1)", 8, chance, function(i) return 1 + i % 40 end)
power("instances", "out[i] = x ^ max(y, 1)", 8, chance, function() return 1 + random() * 999 end)
power("StackPotential", "out[i] = pow(x, max(y, 1))", 8, chance, function() return 1 + random() * 20 end)
power("hitRate", "out[i] = x ^ y", 8, chance, function() return random() * 40 end)
power("10 ^ dec", "out[i] = 10 ^ y", 9, always(10), whole(22))
power("10 ^ dec, loop counter", "out[i] = 10 ^ (i % 23)", 9, always(10), whole(22))
-- The compiler multiplies for 2, and square() refuses where that differs.
split = math.min(split, power("x ^ 2", "out[i] = x ^ 2", 8, chance, always(2)), power("pow(x, 2)", "out[i] = pow(x, 2)", 8, size, always(2)))
if split == 0 then
	failed = true
	log("the compiler no longer treats a known 2 differently, so these cases prove nothing")
end
for _, case in ipairs({ { 7, 0.5 }, { 7, 2 }, { 7, 3 }, { 8, -1 }, { 8, 1000.5 } }) do
	local result = lib.pob_calc_math(case[1], 4, case[2])
	if result == result then
		failed = true
		log("exponent %g was never compared but code %d accepts it", case[2], case[1])
	end
end
out[#out + 1] = failed and "failed" or ("round, floor, min, max and %d powers matched Lua"):format(powers)
return table.concat(out, "\n")
