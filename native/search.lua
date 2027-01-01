-- Search the same added-node overrides as the power report at a fixed level.
local log = ...
local ffi = require("ffi")
local Search = require("Modules.NativeSearch")
local tab = build.calcsTab
local budget = tonumber(os.getenv("POB_SEARCH_POINTS"))
assert(budget and budget >= 1 and budget <= 123 and budget == math.floor(budget), "Expected a point budget from 1 to 123")
local stat
for i, entry in ipairs(data.powerStatList) do
	if entry.stat == os.getenv("POB_SEARCH_STAT") and not entry.ignoreForNodes then
		stat, tab.powerStat = i, entry
		break
	end
end
assert(stat, "Unknown Node Power stat")
local calc, base = tab:GetPowerCalculator()
local search = assert(Search.prepare(build, tab.powerStat, budget))
local inventory = os.getenv("POB_SEARCH_INVENTORY")
if inventory then
	-- Restrict this audit to the connected, ordinary paths independently
	-- enumerated in the pinned app. Require every path in candidate order.
	local input = assert(io.open(inventory))
	assert(search.baseline == tonumber(input:read("*l"):match("^baseline\t(.+)$")), "Different search baseline")
	local count = tonumber(input:read("*l"):match("^inventory\t%d+\t(%d+)\t"))
	local ids, offsets, cursor = {}, {0}, 1
	for line in input:lines() do
		local endpoint, csv = line:match("^path\t(%d+)\t([%d,]+)$")
		assert(endpoint and build.spec.nodes[tonumber(endpoint)], "Invalid oracle endpoint")
		local found = false
		while cursor < #search.offsets do
			local first, last = search.offsets[cursor] + 1, search.offsets[cursor + 1]
			cursor = cursor + 1
			if table.concat(search.ids, ",", first, last) == csv then
				for i = first, last do ids[#ids+1] = search.ids[i] end
				offsets[#offsets+1] = #ids
				found = true
				break
			end
		end
		assert(found, "Missing or out-of-order path at "..endpoint)
	end
	input:close()
	assert(count == #offsets - 1 and count > 0)
	search.ids, search.offsets = ids, offsets
	log(("Matched %d pinned eligible paths"):format(count))
end
local ids, offsets = search.ids, search.offsets
local expected, expectedWinner
local expectedBest, expectedLength = 0, 0
if os.getenv("POB_VERIFY_SEARCH") then
	expected = {}
	for i = 1, #offsets - 1 do
		for j = i, #offsets - 1 do
			local set, list = {}, {}
			for _, k in ipairs({ i, j }) do
				for pos = offsets[k] + 1, offsets[k+1] do
					set[build.spec.nodes[ids[pos]]] = true
				end
			end
			for node in pairs(set) do list[#list + 1] = node.id end
			if #list <= budget then
				table.sort(list)
				local key = table.concat(list, ",")
				if not expected[key] then
					expected[key] = tab:CalculatePowerStat(tab.powerStat, calc({ addNodes = set }), base)
				end
				local delta = expected[key]
				local largest = math.max(offsets[i+1] - offsets[i], offsets[j+1] - offsets[j])
				if (i == j or #list > largest) and (delta > expectedBest or delta == expectedBest and #list < expectedLength) then
					expectedBest, expectedWinner, expectedLength = delta, key, #list
				end
			end
		end
	end
end
local start = os.clock()
assert(search:start(expected ~= nil))
local row = search.row
local lastReport = start
while true do
	local status = assert(search:poll())
	if status == 0 then
		local now = os.clock()
		if now - lastReport >= 1 then
			local done = tonumber(row.completed)
			log(string.format("%d candidates (%.0f/s) | best so far %+.9g | nodes %s",
				done, done / (now - start), row.score, table.concat(search:readPath(), ",")))
			io.flush()
			lastReport = now
		end
		ffi.C.Sleep(1)
	elseif status == 2 then
		local key = table.concat(search:readPath(), ",")
		assert(expected[key] == row.score, "Different score for " .. key)
		expected[key] = false
	else
		assert(status == 1)
		break
	end
end
local best, winner, total = row.score, search:readPath(), tonumber(row.completed)
if inventory then log(("Winner\t%.17g\t%s"):format(best, table.concat(winner, ","))) end
local generated = (#offsets - 1) * #offsets / 2
local over, subsets, duplicates = tonumber(search.rejections[0]), tonumber(search.rejections[1]), tonumber(search.rejections[2])
assert(total + over + subsets + duplicates == generated, "Unaccounted search candidates")
log(("Generated %d pairs | over budget %d | subsets %d | duplicates %d | distinct %d"):format(
	generated, over, subsets, duplicates, total))
if expected then
	assert(best == expectedBest and table.concat(winner, ",") == (expectedWinner or ""), "Different winning path")
	for key, score in pairs(expected) do assert(score == false, "Missing " .. key) end
	log("Every candidate matched serial Lua")
end
log(string.format("%d path combinations in %.3fs. %s score change %+.17g for %d nodes.",
	total, os.clock() - start, tab.powerStat.stat, best, #winner))
if #winner > 0 then
	local nodes = {}
	for _, id in ipairs(winner) do nodes[build.spec.nodes[id]] = true end
	local reference = tab:CalculatePowerStat(tab.powerStat, calc({ addNodes = nodes }), base)
	assert(reference == best, "Winning override differed from the serial Lua calculation")
	for _, id in ipairs(winner) do log(id, build.spec.nodes[id].dn) end
end
