local calcs, native, log = ...
local types, slots = calcs.resourceTypes, calcs.resourceSlots

-- Run the original block before the final scaling loop, so an error in the
-- Lua extraction cannot silently become the expected result for Rust.
local upstream
if referenceCalcDefence then
	local block = assert(referenceCalcDefence:match("(local resourceList = {.-)for _, res in ipairs%(resourceList%) do"),
		"Review the upstream resource conversion boundary")
	upstream = assert(loadstring([[
		return function(actor)
			local modDB, output, breakdown = actor.modDB, actor.output, actor.breakdown
			local m_min = math.min
	]] .. block .. [[
			return resourceList
		end
	]], "@reference/convertResources"))()
end

local function check(n, name, field, expected, actual)
	assert(expected == actual and (expected ~= 0 or 1/expected == 1/actual),
		("Resource case %d %s %s: %.17g vs %.17g"):format(n, name, field, expected, actual))
end

local rates = { -25, 0, 0.125, 12.5, 33.333, 50, 75, 100, 125 }
for n = 1, 1024 do
	local parent = n % 3 == 0 and new("ModDB"):ModDB() or nil
	local db = new("ModDB"):ModDB(parent)
	local actor = { level = n % 100 + 1, modDB = db, itemList = {} }
	db.actor = actor
	local inputs = parent or db
	for j, slot in ipairs(slots) do
		if (n + j) % 4 ~= 0 then
			actor.itemList[slot] = {
				armourData = true,
				GetArmourDataValue = function(_, name, level) return (level * #name + j * 7) % 137 / 3 end,
			}
		end
	end
	if n % 2 == 0 then db:NewMod("DoubleBodyArmourDefence", "FLAG", true) end
	for i, res in ipairs(types) do
		local name = res.name
		db:NewMod(name, "BASE", (n * i % 177 - 12) / 7)
		inputs:NewMod(name.."Total", "BASE", (n + i) % 40 - 5)
		if (n + i) % 7 == 0 then db:NewMod(name, "OVERRIDE", n % 11) end
		if (n + i) % 11 == 0 then inputs:NewMod(name.."CannotBeConverted", "FLAG", true) end
		for j, target in ipairs(types) do
			local k = n * (i + 1) + j
			if k % 3 == 0 or n % 5 == 0 then
				inputs:NewMod(name.."ConvertTo"..target.name, "BASE", rates[k % #rates + 1])
			end
			if k % 4 == 0 then db:NewMod(name.."GainAs"..target.name, "BASE", rates[(k + i) % #rates + 1]) end
		end
	end
	actor.output = {}
	local original = upstream and upstream(actor)
	actor.output = {}
	local lua = calcs.convertResources(actor)
	actor.output = {}
	local rust = native.convertResources(actor)
	for i, res in ipairs(types) do
		local a, b = lua[i - 1], rust[i - 1]
		if original then assert(original[i].name == res.name) end
		for _, field in ipairs({ "globalBase", "totalBase" }) do
			if original then check(n, res.name, field, original[i][field], a[field]) end
			check(n, res.name, field, a[field], b[field])
		end
		for j, slot in ipairs(slots) do
			if original then check(n, res.name, slot, original[i].basePerSlot[slot], a.basePerSlot[j - 1]) end
			check(n, res.name, slot, a.basePerSlot[j - 1], b.basePerSlot[j - 1])
		end
	end
end
log("1024 resource conversion scenarios matched Lua across all slots and totals")
