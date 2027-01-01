-- Feed the same actor through the two hit loops, including the original
-- pool setup and recursive batching. Use the Lua entry point for both.
local calcs, simulate, log = ...
local function hitCalculator(module)
	for i = 1, math.huge do
		local name, fn = debug.getupvalue(module.buildDefenceEstimations, i)
		assert(name, "EHP entry point changed")
		if name == "numberOfHitsToDie" then return fn end
	end
end

local hits = hitCalculator(calcs)
local expectedHits = hits
if referenceCalcDefence then
	-- Give the original loop its own CalcBase so recursion and pool reduction
	-- cannot resolve to the candidate's simulateHits or reducePoolsByDamage.
	local upstream = {}
	local chunk = assert(loadstring(referenceCalcDefence, "@reference/CalcDefence.lua"))
	setfenv(chunk, setmetatable({
		require = function(name)
			assert(name == "Modules.CalcBase", "Review upstream EHP dependencies: "..name)
			return upstream
		end,
	}, { __index = _G }))
	assert(chunk() == upstream and upstream.reducePoolsByDamage, "Review upstream EHP module")
	expectedHits = hitCalculator(upstream)
end
local types = { "Physical", "Lightning", "Cold", "Fire", "Chaos" }
if os.getenv("POB_SWEEP_COUNT") then
	local ffi = require("ffi")
	ffi.cdef[[
	int QueryPerformanceFrequency(int64_t *);
	int QueryPerformanceCounter(int64_t *);
	]]
	local ticks = ffi.new("int64_t[1]")
	assert(ffi.C.QueryPerformanceFrequency(ticks) ~= 0)
	local frequency = tonumber(ticks[0])
	local function clock()
		ffi.C.QueryPerformanceCounter(ticks)
		return tonumber(ticks[0]) / frequency
	end
	local lib = ffi.load("../native/target/release/pob_power.dll")
	local ehp = require("Modules.NativeEhp")
	ehp.checkLayout(lib)
	local actor = build.calcsTab.calcsEnv.player
	local out = actor.output
	local limit = assert(out.preventedLifeLossTotal, "This build needs hit-based defence estimates") > 0
	local original = calcs.simulateHits
	calcs.simulateHits = ehp.prepare
	local cfg = hits(out, actor, { Physical = 1, Cold = 0, Lightning = 0, Fire = 0, Chaos = 0, LimitEHPSpeedup = limit })
	calcs.simulateHits = original
	local count = tonumber(os.getenv("POB_SWEEP_COUNT"))
	local threads = tonumber(os.getenv("POB_SWEEP_THREADS"))
	local capacity = math.min(count, 100000)
	local rows, results = ffi.new("double[?]", capacity * 5), ffi.new("double[?]", capacity)
	local start = clock()
	local luaTime, rustTime = 0, 0
	local lanes
	for offset = 0, count - 1, capacity do
		local size = math.min(capacity, count - offset)
		-- Vary all five post-mitigation damage amounts, from small repeated
		-- hits to lethal hits. The first row also exercises zero damage.
		for i = 0, size - 1 do
			local n = offset + i
			local scale = out.Life / 1000 / (1 + n % 17)
			for j = 0, 4 do
				rows[i*5+j] = (n * (71 + j*18) % (2003 + j*36)) * scale
			end
		end
		local before = clock()
		lanes = tonumber(lib.pob_hit_sweep(cfg, rows, results, size, threads))
		assert(lanes > 0, "Could not start hit sweep")
		rustTime = rustTime + (clock() - before)
		before = clock()
		for i = 0, size - 1 do
			local damage = { LimitEHPSpeedup = limit }
			for j, name in ipairs(types) do damage[name] = rows[i*5+j-1] end
			local reference = expectedHits(out, actor, damage)
			if reference ~= results[i] then
				error(string.format("Hit row %d Lua %.17g vs Rust %.17g", offset+i, reference, results[i]))
			end
		end
		luaTime = luaTime + (clock() - before)
	end
	log(string.format("%d hit simulations exact | %d lanes | Lua %.3fs | Rust %.3fs | verification run %.3fs",
		count, lanes, luaTime, rustTime, clock()-start))
	return
end
local tracked = { "LifeLossLostOverTime", "LifeBelowHalfLossLostOverTime" }
for _, name in ipairs(types) do table.insert(tracked, name.."RecoupableDamageTaken") end

local function scenario(n)
	local db = {
		WardBypass = n % 3 == 0 and 100 or 0,
		LifeLossBelowHalfPrevented = n % 4 == 0 and 40 or 0,
		EternalLife = n % 9 == 0,
		ChaosNotDoubleESDamage = n % 5 == 0,
		Sum = function(self, _, _, key) return assert(self[key]) end,
		Flag = function(self, _, key) return self[key] end,
	}
	local out = {
		Life = 3300, LifeRecoverable = 1 + n * 79 % 3300,
		ManaUnreserved = n * 31 % 2500, EnergyShieldRecoveryCap = n * 89 % 5000,
		Ward = n * 11 % 500, sharedMindOverMatter = n % 6 * 15,
		sharedAegis = n % 123, sharedElementalAegis = n % 87,
		sharedGuardAbsorb = n % 231, sharedGuardAbsorbRate = n % 101,
		VaalArcticArmourLife = n % 4, VaalArcticArmourMitigation = n % 3 / 2,
		preventedLifeLoss = n % 2 == 0 and 23 or 0,
		preventedLifeLossBelowHalf = db.LifeLossBelowHalfPrevented,
	}
	out.preventedLifeLossTotal = out.preventedLifeLoss + out.preventedLifeLossBelowHalf
	if n % 3 == 1 then
		out.FrostShieldLife, out.FrostShieldDamageMitigation = 300, 35
		out.TotalTotemLife, out.TotemAllyDamageMitigation = 270, 20
	end
	local damage = {
		GainWhenHit = n % 3 == 2, LifeWhenHit = n % 131, ManaWhenHit = 13,
		EnergyShieldWhenHit = 17, WardWhenHit = n % 15,
		TrackLifeLossOverTime = true, TrackRecoupable = true, LimitEHPSpeedup = n % 2 == 1,
	}
	for i, name in ipairs(types) do
		out[name.."GuardAbsorbRate"] = n * i % 101
		out[name.."GuardAbsorb"] = n * i % 137
		out[name.."Aegis"] = n * i % 59
		out[name.."EnergyShieldBypass"] = n * i % 5 * 25
		out[name.."MindOverMatter"] = n * i % 4 * 10
		damage[name] = (n * (i + 17) % 823) / (10 ^ (n % 5 - 1))
	end
	for _, key in ipairs(tracked) do out[key] = 0 end
	return { modDB = db, output = out }, damage
end

local lua = calcs.simulateHits
local function run(calculate, fn, n)
	local actor, damage = scenario(n)
	calcs.simulateHits = fn
	local count = calculate(actor.output, actor, damage)
	return count, actor.output
end
for n = 1, 4096 do
	local count, expected = run(expectedHits, lua, n)
	local result, actual = run(hits, simulate, n)
	assert(result == count, string.format("EHP %d: %.17g vs %.17g", n, count, result))
	for _, key in ipairs(tracked) do
		assert(expected[key] == actual[key], string.format("EHP %d %s: %.17g vs %.17g", n, key, expected[key], actual[key]))
	end
end
calcs.simulateHits = lua
log("4096 EHP scenarios matched Lua, including recoup and deferred loss")
