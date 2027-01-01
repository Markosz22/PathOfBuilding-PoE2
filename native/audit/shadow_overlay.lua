-- Synthetic fixtures only. Runs the worker with the snapshot shadow enabled
-- (POB_SNAPSHOT_SHADOW=1, set by shadow_overlay.py) on the candidate sets of
-- capture_actor.lua plus single-node probes of nodes that the plain predicate
-- must reject. Every non-refused candidate is compared with Lua in-process.
local file, repeats = (...):match("^([^\30]+)\30(%d+)$")
local f = assert(io.open(file, "rb"))
local xml = f:read("*a")
f:close()
local init = assert(loadfile("native/src/worker.lua"))("profile")
dofile(debug.getinfo(1, "S").source:match("^@(.*[\\/])") .. "link_order.lua")
local shadow = assert(package.loaded["Modules.NativeSnapshot"], "POB_SNAPSHOT_SHADOW is not set")
shadow.countOnly = true
-- Set by shadow_defence.lua
local attach = select(2, ...)
if attach then attach(shadow) end
shadow.encodings = { }
local ffi = require("ffi")
local index
for i, stat in ipairs(data.powerStatList) do
	if stat.stat == "CombinedDPS" then index = i end
end
local calc = init(xml, -assert(index))

local add, remove, paths = {}, {}, {}
for id, node in pairs(build.spec.nodes) do
	if id > 0 and node.modKey ~= "" then
		if node.alloc then
			remove[#remove+1] = id
		elseif node.path and node.pathDist < 9 then
			add[#add+1] = id
			if node.pathDist > 1 and not node.ascendancyName then paths[#paths+1] = id end
		end
	end
end
table.sort(add)
table.sort(remove)
table.sort(paths)
local function run(label, id)
	if shadow.done then return end
	shadow.label = label
	calc(id)
end
for i = 1, math.min(100, #add) do run("add", add[i]) end
for i = 1, math.min(100, #remove) do run("remove", -remove[i]) end
-- Every node that items grant, allocated or not, so the second pass re-adds it
local granted = {}
for id in pairs(build.calcsTab.mainEnv.grantedPassives) do granted[#granted+1] = id end
table.sort(granted)
for _, id in ipairs(granted) do run("granted", build.spec.nodes[id] and build.spec.nodes[id].alloc and -id or id) end
for i = 1, math.min(100, #paths) do
	local ids, seen = {}, {}
	for _, node in pairs(build.spec.nodes[paths[i]].path) do
		if not seen[node] then
			seen[node] = true
			ids[#ids+1] = node.alloc and -node.id or node.id
		end
	end
	table.sort(ids)
	local packed = ffi.new("int[?]", #ids+2)
	packed[0], packed[1] = 0, 1
	for j, key in ipairs(ids) do packed[j+1] = key end
	run("path", ffi.string(packed, ffi.sizeof(packed)))
end
-- Probes: unallocated nodes whose modifiers the plain predicate rejects or
-- that scale other nodes, and every keystone, up to 40 in ID order.
-- Nodes that scale other nodes come first.
local probes = {}
local special = { SmallPassiveSkillEffect = 1, PassiveSkillEffect = 1, JewelSmallPassiveSkillEffect = 1,
	JewelNotablePassiveSkillEffect = 1, PassiveSkillHasNoEffect = 2, AllocatedPassiveSkillHasNoEffect = 2,
	PassiveSkillHasOtherEffect = 2, ExtraSkill = 3, CanExplode = 3 }
-- Rows CalcSetup reads while it equips items (item_interaction)
local items = {}
for _, name in ipairs({ "GemlingQuality", "CanUseBonded", "GiantsBlood", "InstrumentsOfPower", "LordOfTheWilds",
	"ArcaneArchery", "SocketRunesOnCharacter", "AdditionalWeaponSet", "AdditionalRingSlot", "EnableProsperosCoins",
	"NonUniqueTimeLostJewelRadius", "CannotGainSpiritFromEquipment", "EffectOfBonusesFromWand",
	"EffectOfBonusesFromFocus", "WildwoodEmpowermentsFromCharms", "ExtraJewelFunc" }) do
	special[name] = 1
	items[name] = true
end
local rank, itemProbes, itemName = {}, {}, {}
for id, node in pairs(build.spec.nodes) do
	if id > 0 and not node.alloc then
		local best = (node.type == "Keystone" and 4) or (id == 39935 and 1) or nil
		for _, mod in ipairs(node.modList or {}) do
			local r = special[mod.name]
			if r and (not best or r < best) then best = r end
			if items[mod.name] then itemName[id] = mod.name end
		end
		if best then probes[#probes+1] = id; rank[id] = best end
	end
end
table.sort(probes, function(a, b) return rank[a] < rank[b] or rank[a] == rank[b] and a < b end)
-- Every other unallocated node, at any distance, with a modifier that a
-- recomputed step of its own reads. Before the probes: the probe with
-- CanUseBonded makes Item:GetActiveModListForSlotNum rebuild the item
-- modifiers, and the comparator requires the captured tables.
if shadow.boundary then
	local done, steps = {}, {}
	for i = 1, math.min(100, #add) do done[add[i]] = true end
	for i = 1, math.min(40, #probes) do done[probes[i]] = true end
	for id, node in pairs(build.spec.nodes) do
		if id > 0 and not node.alloc and not done[id] then
			for _, mod in ipairs(node.modList or {}) do
				if shadow.boundary.stepName(mod.name) then
					steps[#steps+1] = id
					break
				end
			end
		end
	end
	table.sort(steps)
	for _, id in ipairs(steps) do run("step", id) end
	-- Also before the probes, for the same reason
	local snap = shadow.snapshot()
	snap.boundary.routeTests = shadow.boundary.routeTest(shadow.calculator(), snap, build.spec.nodes)
end
for i = 1, math.min(40, #probes) do
	run("probe", probes[i])
	if itemName[probes[i]] or probes[i] == 39935 then itemProbes[#itemProbes+1] = probes[i] .. ":" .. (itemName[probes[i]] or "id") end
end
local stats = shadow.stats
local lines = { ("total\t%d\t%d\t%d\t%d\t%d\t%d"):format(stats.candidates, stats.compared, stats.mismatches, stats.snapshots, stats.baseChecks, stats.envs) }
for set, per in pairs(stats.sets) do
	local refused = {}
	for reason, n in pairs(per.refused) do refused[#refused+1] = reason .. "=" .. n end
	table.sort(refused)
	lines[#lines+1] = ("set\t%s\t%d\t%d\t%d\t%s"):format(set, per.candidates, per.compared, per.mismatches, table.concat(refused, ","))
end
-- Rust counts every evaluation; the reversed-order checks are reported apart.
local rust = shadow.refusals()
rust.accepted = rust.accepted - stats.reevaluated
rust.reevaluated = stats.reevaluated
local counted = {}
for reason, n in pairs(rust) do counted[#counted+1] = reason .. "=" .. n end
table.sort(counted)
lines[#lines+1] = "rust\t" .. table.concat(counted, ",")
local details = {}
for key, n in pairs(stats.details) do details[#details+1] = key .. "=" .. n end
table.sort(details)
if #details > 0 then lines[#lines+1] = "detail\t" .. table.concat(details, ",") end
if stats.first then lines[#lines+1] = "first\t" .. stats.first end
lines[#lines+1] = "items\t" .. table.concat(itemProbes, ",")
local n = tonumber(repeats)
if n > 0 then
	for _, set in ipairs({ "add", "remove", "path", "probe" }) do
		local list = shadow.encodings[set]
		if list then
			local median, low, high = shadow.time(list, n)
			lines[#lines+1] = ("time\t%s\t%d\t%.1f\t%.1f\t%.1f"):format(set, #list, median, low, high)
		end
	end
end
-- The boundary (POB_BOUNDARY_SHADOW=1)
local boundary = shadow.boundary
if boundary then
	local bs, snap = boundary.stats, shadow.snapshot()
	local bound = snap.boundary
	lines[#lines+1] = ("btotal\t%d\t%d\t%d\t%d"):format(bs.candidates, bs.served, bs.compared, bs.mismatches)
	lines[#lines+1] = ("bsplice\tbuckets=%d\tcounters=%d"):format(bs.spliced, bs.counterSplices)
	lines[#lines+1] = ("bsnap\tflags=%d\treads=%d\tskillNodes=%d\tselfTests=%d\tcompareTests=%d\trouteTests=%d\tstore=%s\tunstable=%s\thooked=%d\tcaptureMs=%.0f\tstatic=%d\trawList=%s"):format(bound.flags,
		bound.readCount, bound.skillNodes, bound.selfTests or 0, bound.compareTests or 0, bound.routeTests or 0, bound.storeBroken or "packed", bound.unstable or "-",
		bound.hooked and 1 or 0, bound.captureMs or 0, bound.static and 1 or 0, tostring(boundary.rawList.ok))
	if os.getenv("POB_DEBUG_SERVED") then
		local all = { }
		for _, e in ipairs(bs.servedText or { }) do all[#all+1] = e[2] end
		table.sort(all)
		lines[#lines+1] = "bservedids\t" .. table.concat(all, ";")
	end
	-- Packed read set, sorted, for comparing the hooked and static captures
	for _, name in ipairs(bound.readList) do assert(not name:find("[,\t\n]"), "read name with a separator: " .. name) end
	lines[#lines+1] = ("breadset\tcount=%d\tstaticRaw=%s\tnames=%s"):format(#bound.readList, bound.staticRaw, table.concat(bound.readList, ","))
	lines[#lines+1] = ("bserved\tcount=%d\tids=%08x\tdigest=%08x"):format(bs.compared, boundary.servedDigest())
	local records = boundary.candidateRecords()
	for _, r in ipairs(records) do assert(not r:find("[;\t\n]"), "candidate record with a separator: " .. r) end
	lines[#lines+1] = "bcands\t" .. table.concat(records, ";")
	lines[#lines+1] = ("border\torderFree=%d\tkindTests=%d"):format(bound.orderFree or 0, bound.kindTests or 0)
	lines[#lines+1] = ("snaptime\tbuildMs=%.1f\tattachMs=%.1f"):format(snap.buildMs or 0, snap.attachMs or 0)
	local mt = shadow.stats.tagged
	lines[#lines+1] = ("mtag\tcandidates=%d\taccepted=%d\tfractional=%d\tmulti=%d\tremoved=%d\tnested=%d\tsnapSelfTest=%s\tbSelfTest=%s"):format(mt.candidates, mt.accepted,
		mt.fractional, mt.multi, mt.removed, mt.nested, tostring(snap.tagSelfTest or false), tostring(bound.tagSelfTest or false))
	local bt, parts = bs.tagged, { }
	for _, k in ipairs((function() local ks = { } for k in pairs(bs.tagged) do ks[#ks+1] = k end table.sort(ks) return ks end)()) do parts[#parts+1] = k .. "=" .. bt[k] end
	lines[#lines+1] = "btag\ttagReadTests=" .. (bound.tagReadTests or 0) .. "\t" .. table.concat(parts, "\t")
	local ip = { }
	for k, v in pairs(bs.initPairs) do ip[#ip+1] = k .. "=" .. v end
	table.sort(ip)
	lines[#lines+1] = "binit\t" .. table.concat(ip, ",")
	local sn = { }
	for k, v in pairs(bs.stateNames) do sn[#sn+1] = k .. "=" .. v end
	table.sort(sn)
	lines[#lines+1] = "bstate\t" .. table.concat(sn, ",")
	local foreign = { }
	for k, v in pairs(bound.foreign or { }) do foreign[#foreign+1] = k .. "@" .. v end
	table.sort(foreign)
	lines[#lines+1] = ("brecompute\tsteps=%d\ttrapTests=%d\troundTests=%d\tbaseTests=%d\toff=%s\tforeign=%s"):format(bound.recompute or 0, bound.trapTests or 0, bound.roundTests or 0, bound.baseTests or 0,
		bound.recomputeOff or "", table.concat(foreign, ";"))
	-- applyEnemyModifiers: served candidates that change EnemyModifier rows, and
	-- those of them that change an enemy bucket. Then the names that those rows
	-- can append and something reads: 1 order-free, 2 dependent on the order.
	lines[#lines+1] = ("benemy\tstep=%d\tchanged=%d\ttests=%d\treads=%s"):format(bs.enemyStep, bs.enemyChanged, bound.enemyTests or 0,
		table.concat(bound.enemyReadList, ","))
	-- doActorCharges and the blocks of doActorMisc: served candidates that change
	-- an input, and those that change what the step writes
	lines[#lines+1] = ("bsteps\tcharges=%d\tchargesChanged=%d\tmisc=%d\tmiscChanged=%d\tbranched=%d\taccuracy=%d"):format(bs.chargeStep, bs.chargeChanged,
		bs.miscStep, bs.miscChanged, bs.branched, bs.accuracy)
	lines[#lines+1] = ("braw\thookCalls=%d\temptyBuckets=%d\t%s"):format(bound.hookCalls or 0, bound.emptyBuckets or 0,
		table.concat(bound.raw or { }, ","))
	for set, per in pairs(bs.sets) do
		lines[#lines+1] = ("bset\t%s\t%d\t%d\t%d\t%d"):format(set, per.candidates, per.served, per.compared, per.mismatches)
	end
	local keys, rust = {}, boundary.rustHistogram(snap)
	for key in pairs(bs.histogram) do keys[#keys+1] = key end
	for key in pairs(rust) do if not bs.histogram[key] then keys[#keys+1] = key end end
	table.sort(keys, function(a, b) return (bs.histogram[a] or 0) > (bs.histogram[b] or 0) or (bs.histogram[a] or 0) == (bs.histogram[b] or 0) and a < b end)
	local hist, same = {}, true
	for _, key in ipairs(keys) do
		hist[#hist+1] = key .. "=" .. (bs.histogram[key] or 0)
		if (rust[key] or 0) ~= (bs.histogram[key] or 0) then same = false end
	end
	lines[#lines+1] = "bhist\t" .. table.concat(hist, ",")
	-- Blockers of read_name refusals: step sets, and step:name pairs
	for _, what in ipairs({ "blockSets", "blockPairs" }) do
		local list = { }
		for k, n in pairs(bs[what]) do list[#list+1] = { k, n } end
		table.sort(list, function(x, y) return x[2] > y[2] or x[2] == y[2] and x[1] < y[1] end)
		for i, e in ipairs(list) do list[i] = e[1] .. "=" .. e[2] end
		lines[#lines+1] = "b" .. what .. "\t" .. table.concat(list, ",")
	end
	lines[#lines+1] = "brust\t" .. (same and "same" or "differs")
	if bs.first then lines[#lines+1] = "bfirst\t" .. bs.first end
	if n > 0 then
		local all = {}
		for _, set in ipairs({ "add", "remove", "path", "probe", "granted" }) do
			for _, ids in ipairs(shadow.encodings[set] or {}) do all[#all+1] = ids end
		end
		local median, low, high = boundary.timeRust(snap, all, n)
		lines[#lines+1] = ("btime\trust\t%d\t%.1f\t%.1f\t%.1f"):format(#all, median, low, high)
		-- Per set, incremental delta and the full regroup
		for _, set in ipairs({ "add", "remove", "path", "probe", "granted" }) do
			local list = shadow.encodings[set]
			if list and #list > 0 then
				local fm, fl, fh = boundary.timeRust(snap, list, n)
				local gm, gl, gh = boundary.timeRust(snap, list, n, true)
				lines[#lines+1] = ("btime\t%s\t%d\tfast %.1f %.1f %.1f\tfull %.1f %.1f %.1f"):format(set, #list, fm, fl, fh, gm, gl, gh)
			end
		end
		local steps = shadow.encodings.step
		if steps then
			lines[#lines+1] = ("btime\tstep\t%d\tfast %.1f %.1f %.1f"):format(#steps, boundary.timeRust(snap, steps, n))
		end
		-- Informational Lua time from calcs.initEnv to calcs.defence entry
		local overrides = {}
		for _, ids in ipairs(bs.servedIds or {}) do
			local nodes, remove = {}, false
			local list = #ids > 1 and { unpack(ids, 3) } or ids
			for _, id in ipairs(list) do
				nodes[build.spec.nodes[math.abs(id)]] = true
				if id < 0 then remove = true end
			end
			if #ids > 1 then remove = ids[2] < 0 end
			overrides[#overrides+1] = remove and { removeNodes = nodes } or { addNodes = nodes }
		end
		local repeats = math.max(1, math.floor(n / 50))
		local lm, ll, lh, count = boundary.timeLua(shadow.calculator(), overrides, repeats)
		lines[#lines+1] = ("btime\tlua\t%d\t%.1f\t%.1f\t%.1f"):format(count, lm, ll, lh)
	end
end
return table.concat(lines, "\n")
