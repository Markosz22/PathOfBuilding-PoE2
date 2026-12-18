-- Keep this layout in sync with native/src/ehp.rs.
local ffi = require("ffi")
ffi.cdef[[
typedef struct {
	double life, mana, es, ward;
	double aegis[5], elemental, shared, guard[5], shared_guard;
	struct { double remaining, fraction; } allies[7];
	double deferred, low_deferred, recoup[5];
} PobPools;
typedef struct {
	PobPools initial;
	double damage[5], guard_rate[5], shared_rate, bypass[5], mom[5];
	double max_life, prevention, low_prevention, arctic_hits, arctic_mitigation;
	double gain[4], max_damage, speed;
	uint32_t max_iterations, ally_count;
	uint8_t double_chaos, eternal, ward_applies, prevent, below_half, gain_on_hit, record;
} PobSimulation;
size_t pob_simulation_size_v1(void);
double pob_simulate_hits(PobSimulation *);
size_t pob_hit_sweep(const PobSimulation *, const double *, double *, size_t, size_t);
]]
local types = { "Physical", "Lightning", "Cold", "Fire", "Chaos" }
local simulation = ffi.typeof("PobSimulation")

local function prepare(output, actor, damage, pools)
	local db = actor.modDB
	local sim = simulation()
	local initial = sim.initial
	initial.life, initial.mana = pools.Life, pools.Mana
	initial.es, initial.ward = pools.EnergyShield, pools.Ward
	initial.elemental, initial.shared = pools.Aegis.sharedElemental, pools.Aegis.shared
	initial.shared_guard = pools.Guard.shared
	initial.deferred = pools.LifeLossLostOverTime
	initial.low_deferred = pools.LifeBelowHalfLossLostOverTime
	-- Preserve Lua's iteration order when multiple allies absorb a hit.
	for _, ally in pairs(pools.AlliesTakenBeforeYou) do
		assert(sim.ally_count < 7, "Unexpected EHP ally count")
		local slot = initial.allies[sim.ally_count]
		slot.remaining, slot.fraction = ally.remaining, ally.percent
		sim.ally_count = sim.ally_count + 1
	end
	for i, name in ipairs(types) do
		local index = i - 1
		sim.damage[index] = damage[name]
		initial.aegis[index] = pools.Aegis[name]
		initial.guard[index] = pools.Guard[name]
		sim.guard_rate[index] = output[name.."GuardAbsorbRate"]
		sim.bypass[index] = output[name.."EnergyShieldBypass"] / 100
		sim.mom[index] = math.min(output.sharedMindOverMatter + output[name.."MindOverMatter"], 100) / 100
	end
	sim.shared_rate = output.sharedGuardAbsorbRate
	sim.max_life, sim.prevention = output.Life, output.preventedLifeLoss
	sim.low_prevention = db:Sum("BASE", nil, "LifeLossBelowHalfPrevented")
	sim.arctic_hits = output.VaalArcticArmourLife
	sim.arctic_mitigation = output.VaalArcticArmourMitigation
	if damage.GainWhenHit then
		sim.gain_on_hit = 1
		sim.gain[0], sim.gain[1] = damage.LifeWhenHit, damage.ManaWhenHit
		sim.gain[2], sim.gain[3] = damage.EnergyShieldWhenHit, damage.WardWhenHit or 0
	end
	sim.max_damage = data.misc.ehpCalcMaxDamage
	sim.max_iterations = data.misc.ehpCalcMaxIterationsToCalc
	sim.speed = damage.LimitEHPSpeedup and 4 or data.misc.ehpCalcSpeedUp
	sim.double_chaos = db:Flag(nil, "ChaosNotDoubleESDamage") and 0 or 1
	sim.eternal = db:Flag(nil, "EternalLife") and 1 or 0
	sim.ward_applies = db:Sum("BASE", nil, "WardBypass") == 0 and 1 or 0
	sim.prevent = output.preventedLifeLossTotal > 0 and 1 or 0
	sim.below_half = output.preventedLifeLossBelowHalf ~= 0 and 1 or 0
	return sim
end

local function checkLayout(lib)
	assert(lib.pob_simulation_size_v1() == ffi.sizeof(simulation), "EHP layout mismatch. Rebuild the native DLL.")
end

local function bind(lib)
	checkLayout(lib)
	return function(output, actor, damage, pools)
		local sim = prepare(output, actor, damage, pools)
		local hits = lib.pob_simulate_hits(sim)
		local initial = sim.initial
		assert(hits == hits, "Invalid native EHP simulation limits")
		if sim.record ~= 0 then
			if damage.TrackRecoupable then
				for i, name in ipairs(types) do
					local stat = name.."RecoupableDamageTaken"
					output[stat] = output[stat] + initial.recoup[i-1]
				end
			end
			if damage.TrackLifeLossOverTime then
				output.LifeLossLostOverTime = output.LifeLossLostOverTime + initial.deferred
				output.LifeBelowHalfLossLostOverTime = output.LifeBelowHalfLossLostOverTime + initial.low_deferred
			end
		end
		return hits
	end
end

return { prepare = prepare, bind = bind, checkLayout = checkLayout }
