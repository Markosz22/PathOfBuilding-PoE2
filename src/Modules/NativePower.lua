-- Experimental Windows development backend. Loaded only when explicitly enabled.
local ffi = require("ffi")
ffi.cdef[[
typedef struct { double primary, defence; } PobScore;
void pob_prepare_v1(size_t);
void *pob_start(const char *, size_t, int, const double *, size_t, const int *, const unsigned int *, size_t, size_t);
int pob_poll(void *, PobScore *, char *);
void pob_drop(void *);
]]
local lib = ffi.load("../native/target/release/pob_power.dll")
local native
local reference = {}
local ranking

local function install(calcs, threads)
	native = native or require("Modules.NativeCalcs")(lib)
	lib.pob_prepare_v1(threads)
	for name, func in pairs(native) do
		reference[name] = reference[name] or assert(calcs[name], "Unknown calculation " .. name)
		-- Once NativeRanking has wrapped the adapters, keep its wrappers.
		if not ranking or calcs[name] == reference[name] then calcs[name] = func end
	end
end

local function cancel(tab)
	if tab.nativePowerRequest then
		lib.pob_drop(ffi.gc(tab.nativePowerRequest, nil))
		tab.nativePowerRequest = nil
	end
end

local function collectNodes(tab, distances, cacheKey)
	local keys, ids, seen = {}, {}, {}
	for _, bucket in ipairs(distances) do
		local distance = bucket[1]
		if tab.nodePowerMaxDepth and distance > tab.nodePowerMaxDepth then break end
		for id, node in pairs(bucket[2]) do
			if node.alloc or not (distance == 1000 and node.ascendancyName) then
				if id <= 0 or id > 2147483647 then return end
				local key = cacheKey(tab.mainEnv, node) .. (node.alloc and "_remove" or "")
				if not seen[key] then
					seen[key] = true
					keys[#keys + 1] = key
					ids[#ids + 1] = node.alloc and -id or id
				end
			end
		end
	end
	return keys, ids
end

local function collectPaths(queue)
	local keys, ids = {}, {}
	local offsets = ffi.new("unsigned int[?]", #queue.list + 1)
	for index, entry in ipairs(queue.list) do
		local path = {}
		for node in pairs(entry.override.addNodes or entry.override.removeNodes) do
			if not node.id or node.id <= 0 or node.id > 2147483647 then return end
			path[#path + 1] = node.alloc and -node.id or node.id
		end
		table.sort(path)
		-- A removal can include unallocated dependencies. Prefix report
		-- paths with the operation and keep the sign for the XML check.
		ids[#ids + 1] = 0
		ids[#ids + 1] = entry.override.removeNodes and -1 or 1
		for _, id in ipairs(path) do ids[#ids + 1] = id end
		offsets[index] = #ids
		keys[index] = index
	end
	return keys, ids, offsets
end

-- Polls of worker requests, and resumes after cancel freed the request (tests)
local stats = { polls = 0, staleResumes = 0 }

-- Starts the workers, or nil if they cannot start. poll gives the number of scores so far, negative after an
-- error, with the scores and the message. After cancel(tab) the request is gone, see running.
local function startWorkers(tab, keys, ids, offsets, stat, values, width, threads, xml)
	local request = lib.pob_start(xml, #xml, stat, values, width,
		ffi.new("int[?]", #ids, ids), offsets, #keys, threads)
	if request == nil then return end
	tab.nativePowerRequest = ffi.gc(request, lib.pob_drop)
	local results, message = ffi.new("PobScore[?]", #keys), ffi.new("char[1024]")
	return {
		running = function() return rawequal(tab.nativePowerRequest, request) end,
		poll = function() return lib.pob_poll(request, results, message), results, message end,
	}
end

-- Scores of the keys from the pob_start workers, or nil to use Lua. started: workers that already calculate them.
-- wait: without a frame of the UI in between, for a few keys
local function runWorkers(tab, keys, ids, offsets, stat, values, width, threads, paths, xml, started, wait)
	xml = xml or assert(tab.build:SaveDB("Node Power", true))
	local workers = started or startWorkers(tab, keys, ids, offsets, stat, values, width, threads, xml)
	if not workers then
		ConPrintf("Unable to start Node Power workers. Using Lua.")
		return
	end
	local results, message
	while true do
		stats.polls = stats.polls + 1
		local done
		done, results, message = workers.poll()
		if done < 0 then
			cancel(tab)
			ConPrintf("Node Power worker failed. Using Lua. %s", ffi.string(message))
			return
		end
		if done == #keys then break end
		if not wait then
			if tab.build.powerBuilderProgressCallback then
				tab.build.powerBuilderProgressCallback(math.floor(done / #keys * 100), paths)
			end
			coroutine.yield()
			-- cancel(tab) may have dropped this request during the yield
			if not workers.running() then
				stats.staleResumes = stats.staleResumes + 1
				return
			end
		end
	end
	cancel(tab)
	local scores = {}
	for i, key in ipairs(keys) do
		scores[key] = { results[i-1].primary, results[i-1].defence }
	end
	return scores
end

-- POB_NATIVE_RANKING=1: Rust serves the candidates it can (NativeRanking.lua).
-- Loaded at the first ranking, after install, so that its capture wraps the
-- native adapters as the worker shadow does.
local rankingOn = os.getenv("POB_NATIVE_RANKING") == "1"

local function calculate(tab, distances, cacheKey, base, threads)
	local selection = tab.powerStat or data.powerStatList[1]
	local stat
	for index, entry in ipairs(data.powerStatList) do
		if entry == selection then
			stat = index
			break
		end
	end
	if not stat or selection.ignoreForNodes then return end
	local keys, ids, offsets
	if distances then
		keys, ids = collectNodes(tab, distances, cacheKey)
	else
		keys, ids, offsets = collectPaths(tab.pathPowerQueue)
	end
	if not ids or #ids == 0 then return end
	local values = ffi.new("double[8]")
	if selection.stat then
		values[0] = data.powerStatList.GetFromOutput(base, selection)
	else
		values[0] = base.CombinedDPS + (base.Minion and base.Minion.CombinedDPS or 0)
		values[1], values[2] = base.LifeUnreserved, base.Armour
		values[3] = base.EnergyShieldRecoveryCap or base.EnergyShield
		values[4], values[5] = base.Evasion, base.LifeRegenRecovery
		values[6], values[7] = base.EnergyShieldRegenRecovery, base.Life
	end
	local width = selection.stat and 1 or 8
	if rankingOn and selection.stat then
		ranking = ranking or require("Modules.NativeRanking")(lib, runWorkers, cancel, startWorkers)
		return ranking.calculate(tab, selection, keys, ids, offsets, stat, values, threads, not distances)
	end
	return runWorkers(tab, keys, ids, offsets, stat, values, width, threads, not distances)
end

return { calculate = calculate, cancel = cancel, install = install, reference = reference,
	ranking = function() return ranking end, stats = stats }
