local ffi = require("ffi")
ffi.cdef[[
typedef struct { unsigned char selected, grant_item, weapon, conditional; } PobSlot;
void pob_plan_slots(const PobSlot *, size_t, unsigned char *);
]]

-- A worker owns one fixed XML until its next load. Keep the actual slots,
-- so dynamic flags, weapon set and jewel limits still use live state.
return function(lib, build)
	local tab, spec = build.itemsTab, build.spec
	local slots, grants, collect, apply = {}, {}, {}, {}
	for _, slot in pairs(tab.orderedSlots) do slots[#slots+1] = slot end
	local input = ffi.new("PobSlot[?]", #slots)
	local masks = ffi.new("unsigned char[?]", #slots)
	for i, slot in ipairs(slots) do
		local row = input[i-1]
		local id = slot.selItemId
		row.selected = tab.items[id] and 1 or 0
		if slot.nodeId then
			id = spec.jewels[slot.nodeId]
			if (not id or id == 0) and tab.sockets[slot.nodeId] then
				id = tab.sockets[slot.nodeId].selItemId
			end
		end
		row.grant_item = tab.items[id] and 1 or 0
		row.weapon = slot.weaponSet and 1 or 0
		row.conditional = (slot.slotName == "Ring 3" or slot.slotName:match("Prospero's Coin")) and 1 or 0
	end
	lib.pob_plan_slots(input, #slots, masks)
	for i, slot in ipairs(slots) do
		local mask = masks[i-1]
		if bit.band(mask, 1) ~= 0 then grants[#grants+1] = slot end
		if bit.band(mask, 2) ~= 0 then collect[#collect+1] = slot end
		if bit.band(mask, 4) ~= 0 then apply[#apply+1] = slot end
	end
	return { grants = grants, collect = collect, apply = apply }
end
