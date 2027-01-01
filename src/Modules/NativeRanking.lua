-- Node Power ranking without Lua for the candidates Rust serves (an option,
-- NativePower.lua loads it at the first ranking). Rust gives the
-- final Life, Mana, Str, Dex, Int or TotalAttr of a candidate from the
-- passive node snapshot and its boundary (native/src/boundary.rs
-- final_values), and the other stats of the player, DPS included, by
-- calculating on from the boundary (NativeChain.lua, rank.rs) on several
-- threads. Every candidate Rust refuses gets its score from today's route: the
-- pob_start workers, or Lua if they fail.
--
-- The snapshot belongs to one build revision and one set of calculation
-- inputs: build.outputRevision, the misc calculator and the Node Power XML,
-- which holds the tree, items, skills, configuration, weapon set and level.
-- A ranking with any of them changed builds a new snapshot. A ranking that Rust
-- serves runs in one go, without a frame of the UI in between, so its inputs
-- cannot change on the way.
local ffi = require("ffi")

local FINALS = { Life = 0, Mana = 1, Str = 2, Dex = 3, Int = 4, TotalAttr = 5 }
local FLAG_NAMES = { [1] = "nested environment", [2] = "minion", [4] = "unstable capture", [8] = "unsupported store",
	[16] = "unhooked capture" }

local bits
do
	local cell = ffi.new("double[1]")
	bits = function(value)
		cell[0] = value
		return ffi.string(cell, 8)
	end
end

return function(lib, runWorkers, cancelWorkers, startWorkers)
	local planSlots = require("Modules.NativeSlots")
	local snapshots = require("Modules.NativeSnapshot").attach(lib, true)
	local B = snapshots.boundary
	local chain = require("Modules.NativeChain")(lib, B)
	local R = { stats = { rankings = 0, built = 0, served = 0, refused = 0, selfChecks = 0 } }
	-- The snapshots of the displayed build: kept.chain for the stats of
	-- NativeChain.lua, kept.final for FINALS. current is the one in use.
	local kept, current, disabled = { }

	local function flagText(flags)
		local list = { }
		for bit, name in pairs(FLAG_NAMES) do
			if flags % (2 * bit) >= bit then list[#list + 1] = name end
		end
		table.sort(list)
		return table.concat(list, ", ")
	end

	-- The override of an encoded candidate, as the worker builds it
	local function override(tab, cand)
		local nodes, remove = { }, false
		local first = 1
		if #cand > 1 or cand[1] == 0 then
			remove, first = cand[2] < 0, 3
		else
			remove = cand[1] < 0
		end
		for i = first, #cand do
			nodes[assert(tab.build.spec.nodes[math.abs(cand[i])])] = true
		end
		return remove and { removeNodes = nodes } or { addNodes = nodes }
	end

	-- Encoded candidates per key: a node ID, or 0, the operation and the
	-- path's signed IDs. A one-node path is the node itself.
	local function candidates(keys, ids, offsets)
		local list = { }
		for k = 1, #keys do
			if offsets then
				local from, to = k == 1 and 0 or offsets[k - 1], offsets[k]
				local cand = { }
				for i = from + 1, to do cand[#cand + 1] = ids[i] end
				if #cand == 3 then cand = { cand[3] } end
				list[k] = cand
			else
				list[k] = { ids[k] }
			end
		end
		return list
	end

	-- Refused keys are scored in the main state, as CalcsTab's Lua loop does,
	-- when there are at most this many, else by the workers. Measured with
	-- native/audit/ranking.py --measure on LargeTree, Equipped and Fireball: a
	-- refused key costs 0.8 to 1.8 ms in the main state, a cold worker start
	-- 690 to 840 ms before the first score. 256 keys at the slowest rate stay
	-- below the fastest start; above 25% of the jobs the workers' threads
	-- catch up with their start.
	-- Workers that have already loaded this build (they start with the
	-- snapshot) answer soon, which is worth about 16 keys.
	-- Without the limit loaded only the counts decide, so that the route of a
	-- ranking is reproducible (tests).
	R.limits = { fraction = 0.25, minimum = 256, loaded = 16 }
	local function mainLimit(jobs)
		if current.loaded and R.limits.loaded and R.limits.minimum >= 0 then return math.min(R.limits.loaded, R.limits.minimum) end
		return math.max(R.limits.minimum, math.floor(R.limits.fraction * jobs))
	end
	-- Run the self-tests with every snapshot (tests), else with the first of a session
	R.checks = false
	R.start = startWorkers

	local function oldRoute(tab, keys, ids, offsets, stat, values, threads, paths, xml, started)
		local last = R.last
		last.route = "workers"
		return runWorkers(tab, keys, ids, offsets, stat, values, 1, threads, paths, xml, started)
	end

	-- Drops the snapshot (tests and benchmarks)
	function R.reset()
		kept, current, disabled = { }, nil, nil
	end

	-- The snapshot models the worker's calculator (copyBase, planned slots),
	-- called as CalcsTab:GetPowerCalculator calls it for these stats
	local function build(tab, last, chained, offence)
		local clock = os.clock
		local t0 = clock()
		last.steps = { }
		local misc = tab.calcs.getMiscCalculator(tab.build, true, planSlots(lib, tab.build), true)
		return snapshots[chained and "buildChain" or "build"](function(override, full) return misc(override, false, nil, true, not full) end, tab.build, function(step)
			local now = clock()
			last.steps[#last.steps + 1] = { step, (now - t0) * 1000 }
			t0 = now
		end, R.checks or R.stats.built == 0, chain, offence)
	end

	-- Values of the candidates in list from the chain, transformed, and why it
	-- refuses the others. nil and why if it refuses the base.
	local function chainValues(tab, snap, selection, stat, list, threads)
		local first, needed = chain.position[stat], chain.needs[stat]
		local out = { }
		local function transformed(value)
			out[stat] = value
			return data.powerStatList.GetFromOutput(out, selection)
		end
		local values, codes = ffi.new("double[?]", #list + 1), ffi.new("uint32_t[?]", #list + 1)
		chain.run(snap, nil, nil, 1, first, 1, needed, 1, values, codes)
		if codes[0] ~= 0 then return nil, chain.why(snap, codes[0]) end
		local size = 0
		for _, cand in ipairs(list) do size = size + #cand end
		local ids, ends, n = ffi.new("int32_t[?]", size + 1), ffi.new("uint32_t[?]", #list + 1), 0
		for k, cand in ipairs(list) do
			for _, id in ipairs(cand) do
				ids[n] = id
				n = n + 1
			end
			ends[k - 1] = n
		end
		chain.run(snap, ids, ends, #list, first, 1, needed, threads, values, codes)
		local result, reasons = { }, { }
		for k = 1, #list do
			if codes[k - 1] == 0 then
				result[k] = transformed(values[k - 1])
			else
				reasons[k] = chain.why(snap, codes[k - 1])
			end
		end
		return result, reasons
	end

	-- Why the snapshot would refuse a DPS ranking, as far as the displayed build
	-- shows it. Making the snapshot takes about 100 ms.
	local function refusesOffence(tab)
		local env = tab.mainEnv
		local skill = env.player.mainSkill
		return env.minion and "minion"
			or tab.calcs.hasTriggerConfig(skill) and "chain: the main skill has a trigger config"
			or skill.activeEffect.grantedEffect.preDamageFunc and "chain: preDamageFunc of the skill"
	end

	local function rank(tab, selection, keys, ids, offsets, stat, values, threads, paths)
		local index = FINALS[selection.stat]
		local last = R.last
		if not chain.names[1] then chain.setStats(function(entry) return tab:PowerSkipsOffence(entry) end) end
		-- Without a skill in Full DPS, data.powerStatList.GetFromOutput takes the Combined DPS
		local chainStat = selection.stat == "FullDPS" and not tab.miscCalculator[2].FullDPS and "CombinedDPS" or selection.stat
		local chained = not index and chain.position[chainStat] ~= nil
		local offence = chained and chain.needs[chainStat] == chain.OFFENCE
		if not (index or chained) or disabled then
			return oldRoute(tab, keys, ids, offsets, stat, values, threads, paths)
		end
		local refusal = offence and refusesOffence(tab)
		if refusal then
			ConPrintf("Node Power: no Rust ranking for this build (%s). Using workers.", refusal)
			return oldRoute(tab, keys, ids, offsets, stat, values, threads, paths)
		end
		R.stats.rankings = R.stats.rankings + 1
		local clock = os.clock
		local t0 = clock()
		local xml = assert(tab.build:SaveDB("Node Power", true))
		local calc = tab:GetPowerCalculator()
		local revision, misc, kind = tab.build.outputRevision, tab.miscCalculator, chained and "chain" or "final"
		if not (kept.revision == revision and rawequal(kept.misc, misc) and kept.xml == xml) then
			kept = { revision = revision, misc = misc, xml = xml }
		end
		current = kept[kind]
		local started
		-- The chain may have refused the main skill only.
		if not current or offence and not current.offence or chained and not offence and current.offence and current.snap.chainOff then
			current, kept[kind] = nil, nil
			if not B.rawList.ok then
				ConPrintf("Node Power: no Rust ranking, the static raw read list is stale (%s). Using workers.", B.rawList.why)
				return oldRoute(tab, keys, ids, offsets, stat, values, threads, paths, xml)
			end
			-- The workers load the build meanwhile. They finish the ranking if Rust refuses the build.
			started = R.start(tab, keys, ids, offsets, stat, values, 1, threads, xml)
			local snap = build(tab, last, chained, offence)
			current = { snap = snap, offence = offence }
			kept[kind] = current
			R.stats.built = R.stats.built + 1
			last.built = true
		end
		last.captureMs = (clock() - t0) * 1000
		local snap = current.snap
		local off = snap.chainOff
		if not chained then
			local flags = snap.boundary.flags
			off = flags ~= 0 and flagText(flags) or B.finalOff(snap)
			if off and flags == 0 and snap.boundary.recomputeOff ~= "" then off = off .. " (" .. snap.boundary.recomputeOff .. ")" end
		end
		if off then
			ConPrintf("Node Power: no Rust ranking for this build (%s). Using workers.", off)
			return oldRoute(tab, keys, ids, offsets, stat, values, threads, paths, xml, started)
		end
		local list = candidates(keys, ids, offsets)
		local base = values[0]
		t0 = clock()
		local results, reasons
		if chained then
			results, reasons = chainValues(tab, snap, selection, chainStat, list, threads)
			if not results then
				ConPrintf("Node Power: no Rust ranking for this build (%s). Using workers.", reasons)
				return oldRoute(tab, keys, ids, offsets, stat, values, threads, paths, xml, started)
			end
		end
		if started then
			-- A score means that a worker has loaded the build
			current.loaded = started.running() and started.poll() > 0
			cancelWorkers(tab)
		end

		-- Rust: served values; the refused keys go to the main state or the workers
		local width = 1
		for _, cand in ipairs(list) do width = math.max(width, #cand) end
		local buf = ffi.new("int32_t[?]", width)
		local served, value, refused = { }, { }, { }
		for k, cand in ipairs(list) do
			local out, why
			if chained then
				out, why = results[k], reasons[k]
			else
				for i, id in ipairs(cand) do buf[i - 1] = id end
				out, why = B.final(snap, buf, #cand)
				out = out and out[index]
			end
			if out then
				served[#served + 1] = k
				value[k] = out
				last.servedKeys[keys[k]] = true
			else
				last.refusals[why] = (last.refusals[why] or 0) + 1
				refused[#refused + 1] = k
			end
		end
		last.served, last.refused = #served, #refused
		last.rustMs = (clock() - t0) * 1000

		-- Self-check: one served candidate in Lua, bitwise
		t0 = clock()
		if #served > 0 then
			local k = served[(R.stats.rankings - 1) % #served + 1]
			local lua = data.powerStatList.GetFromOutput(calc(override(tab, list[k])), selection)
			R.stats.selfChecks = R.stats.selfChecks + 1
			last.checked = keys[k]
			if bits(lua) ~= bits(value[k]) then
				disabled = string.format("self-check of %s: Rust %.17g, Lua %.17g", tostring(keys[k]), value[k], lua)
				kept, current = { }, nil
				ConPrintf("Node Power: Rust ranking disabled for this session, %s. Using workers.", disabled)
				last.disabled = disabled
				return oldRoute(tab, keys, ids, offsets, stat, values, threads, paths, xml)
			end
		end
		last.selfCheckMs = (clock() - t0) * 1000

		-- Every key gets exactly one score
		local scores, scored = { }, 0
		local function put(key, score)
			assert(scores[key] == nil, "NativeRanking: a key is scored twice")
			scores[key] = score
			scored = scored + 1
		end
		t0 = clock()
		last.refusedScores = { }
		if #refused > 0 and #refused <= mainLimit(#keys) then
			-- As CalcsTab:CalculatePowerStat, with the base value the workers get
			last.refusedRoute = "main"
			for _, k in ipairs(refused) do
				local score = data.powerStatList.GetFromOutput(calc(override(tab, list[k])), selection) - base
				put(keys[k], { score, 0 })
				last.refusedScores[keys[k]] = score
			end
		elseif #refused > 0 then
			last.refusedRoute = "workers"
			current.loaded = true
			local rKeys, rIds, ends = { }, { }, offsets and ffi.new("unsigned int[?]", #refused + 1) or nil
			for i, k in ipairs(refused) do
				rKeys[i] = keys[k]
				if offsets then
					for j = (k == 1 and 0 or offsets[k - 1]) + 1, offsets[k] do rIds[#rIds + 1] = ids[j] end
					ends[i] = #rIds
				else
					rIds[i] = ids[k]
				end
			end
			local result = runWorkers(tab, rKeys, rIds, ends, stat, values, 1, threads, paths, xml,
				R.start(tab, rKeys, rIds, ends, stat, values, 1, threads, xml), true)
			if not result then return end
			for _, k in ipairs(rKeys) do
				local score = assert(result[k], "NativeRanking: a refused key has no score")
				put(k, score)
				last.refusedScores[k] = score[1]
			end
		end
		last.refusedMs = (clock() - t0) * 1000
		for _, k in ipairs(served) do put(keys[k], { value[k] - base, 0 }) end
		assert(scored == #keys, "NativeRanking: a key has no score")
		for _, k in ipairs(keys) do assert(scores[k], "NativeRanking: a key has no score") end
		R.stats.served = R.stats.served + #served
		R.stats.refused = R.stats.refused + #refused
		last.route = "rust"
		return scores
	end

	-- Any error turns the route off for the session and recomputes the ranking the old way.
	function R.calculate(tab, selection, keys, ids, offsets, stat, values, threads, paths)
		R.last = { stat = selection.stat, keys = #keys, served = 0, refused = 0, refusals = { }, servedKeys = { } }
		local ok, scores = pcall(rank, tab, selection, keys, ids, offsets, stat, values, threads, paths)
		if ok then return scores end
		cancelWorkers(tab)
		disabled = "error: " .. tostring(scores)
		kept, current = { }, nil
		R.last.disabled = disabled
		ConPrintf("Node Power: Rust ranking disabled for this session, %s. Using workers.", disabled)
		return oldRoute(tab, keys, ids, offsets, stat, values, threads, paths)
	end

	-- The snapshot in use, or nil (tests)
	function R.current()
		return current and current.snap
	end

	R.snapshots, R.chain = snapshots, chain
	return R
end
