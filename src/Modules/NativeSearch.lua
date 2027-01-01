-- Shared by the Power Report and the differential benchmark.
local ffi = require("ffi")
ffi.cdef[[
typedef struct { size_t completed, count; double score; } PobSearchRow;
void *pob_search_start(const char *, size_t, int, double, const int *, const unsigned int *, size_t,
	size_t, size_t, int);
int pob_search_poll(void *, PobSearchRow *, int *, char *);
void pob_search_rejections(void *, uint64_t *);
void pob_search_drop(void *);
]]
local lib = ffi.load("../native/target/release/pob_power.dll")

local Search = {}
Search.__index = Search

function Search.prepare(build, selection, budget)
	if not selection or not selection.stat or selection.ignoreForNodes then
		return nil, "Select a single Node Power stat."
	end
	local stat
	for index, entry in ipairs(data.powerStatList) do
		if entry == selection then stat = index break end
	end
	if not stat then return nil, "Unknown Node Power stat." end
	if not budget or budget < 1 or budget > 123 or budget ~= math.floor(budget) then
		return nil, "Enter a point budget from 1 to 123."
	end
	local ids, offsets = {}, { 0 }
	for _, node in pairsSortByKey(build.spec.nodes) do
		if not node.alloc and node.path and #node.path <= budget and build.treeTab:IsPowerReportNode(node) then
			local path = {}
			for _, part in ipairs(node.path) do
				if part.alloc or part.isFreeAllocate ~= nil or part.ascendancyName or part.isMultipleChoiceOption or part.isMultipleChoiceVariant or part.unlockConstraint then
					path = {}
					break
				end
				path[#path + 1] = part.id
			end
			if #path > 0 then
				table.sort(path)
				for _, id in ipairs(path) do ids[#ids + 1] = id end
				offsets[#offsets + 1] = #ids
			end
		end
	end
	if #ids == 0 then return nil, "No eligible paths within this budget." end
	local _, base = build.calcsTab:GetMiscCalculator()
	return setmetatable({
		build = build, stat = stat, budget = budget, ids = ids, offsets = offsets,
		baseline = data.powerStatList.GetFromOutput(base, selection),
		row = ffi.new("PobSearchRow"), result = ffi.new("int[?]", budget),
		message = ffi.new("char[1024]"),
	}, Search)
end

function Search:start(verify)
	local xml = assert(self.build:SaveDB("code", true))
	local request = lib.pob_search_start(xml, #xml, self.stat, self.baseline,
		ffi.new("int[?]", #self.ids, self.ids), ffi.new("unsigned int[?]", #self.offsets, self.offsets),
		#self.offsets - 1, self.budget, tonumber(os.getenv("POB_POWER_THREADS")), verify and 1 or 0)
	if request == nil then return nil, "Could not start search workers." end
	self.request = ffi.gc(request, lib.pob_search_drop)
	return true
end

function Search:close()
	if self.request then
		lib.pob_search_drop(ffi.gc(self.request, nil))
		self.request = nil
	end
end

function Search:poll()
	local status = lib.pob_search_poll(self.request, self.row, self.result, self.message)
	if status == 1 then
		self.rejections = ffi.new("uint64_t[3]")
		lib.pob_search_rejections(self.request, self.rejections)
	end
	if status == 1 or status < 0 then self:close() end
	if status < 0 then return nil, ffi.string(self.message) end
	return status
end

function Search:readPath()
	local list = {}
	for i = 0, tonumber(self.row.count) - 1 do list[#list + 1] = self.result[i] end
	return list
end

return Search
