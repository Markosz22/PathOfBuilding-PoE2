-- Build the synthetic fixtures for deviations.py in the working tree.
local name = ...
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
arg = {}
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
dofile("HeadlessWrapper.lua")
dofile(debug.getinfo(1, "S").source:match("^@(.*[\\/])") .. "link_order.lua")
main.disableDevAutoSave = true
newBuild()
if name == "TimeLost" then
	-- One jewel fills the cache. Report paths then cross the other, unallocated socket.
	local function jewel(id)
		local item = new("Item"):Item([[
Rarity: RARE
Test Jewel
Time-Lost Sapphire
Radius: Medium
Implicits: 0
Small Passive Skills in Radius also grant 5% increased Spell Damage
Notable Passive Skills in Radius also grant 5% increased Spell Damage]])
		build.itemsTab:AddItem(item, true)
		build.spec.jewels[id] = item.id
		build.itemsTab.sockets[id]:SetSelItemId(item.id)
		build.buildFlag = true
	end
	build.spec:SelectClass(3)
	build.skillsTab:PasteSocketGroup("Fireball 20/0  1")
	build.skillsTab.socketGroupList[1].includeInFullDPS = true
	runCallback("OnFrame")
	jewel(60735)
	build.spec:AllocNode(assert(build.spec.nodes[11753]))
	jewel(11753)
elseif name == "NodeOrder" then
	-- Paths beyond 7721 add 4665 and 61534 (0.2% Life Regeneration each) and 7721 (0.5%).
	-- 0.2+0.2+0.5 and 0.5+0.2+0.2 differ in the last bit, and 250 Life puts the rounded
	-- regeneration on the boundary between 2.2 and 2.3.
	build.spec:SelectClass(6)
	build.skillsTab:PasteSocketGroup("Fireball 20/0  1")
	build.skillsTab.socketGroupList[1].includeInFullDPS = true
	build.configTab.input.customMods = "+172 to maximum Life"
	build.configTab:BuildModList()
	build.buildFlag = true
else
	assert(name == "Chained")
	build.itemsTab:CreateDisplayItemFromRaw("Rarity: RARE\nTest Spear\nHardwood Spear\nAdds 50 to 90 Physical Damage")
	build.itemsTab:AddDisplayItem()
	runCallback("OnFrame")
	build.skillsTab:PasteSocketGroup("skillId:ShatteringSpitePlayer Shattering Spite 20/0  1")
	for i, group in ipairs(build.skillsTab.socketGroupList) do
		for _, gem in ipairs(group.gemList) do
			if gem.skillId == "ShatteringSpitePlayer" then
				build.mainSocketGroup = i
				group.includeInFullDPS = true
			end
		end
	end
	build.configTab.input.customMods = "40% of Lightning Damage Converted to Fire Damage\n"
		.. "50% of Fire Damage Converted to Cold Damage\n100% increased Cold Damage"
	build.configTab:BuildModList()
	build.buildFlag = true
end
runCallback("OnFrame")
runCallback("OnFrame")
assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
if name == "Chained" then
	assert(build.calcsTab.mainEnv.player.mainSkill.activeEffect.grantedEffect.name == "Shattering Spite")
end
if name == "NodeOrder" then
	local calcFunc = build.calcsTab:GetMiscCalculator()
	for _, id in ipairs({ 39517, 64327 }) do
		local added = { }
		for _, node in ipairs(build.spec.nodes[id].path) do added[node] = true end
		for _, other in ipairs({ 4665, 61534, 7721 }) do assert(added[build.spec.nodes[other]]) end
		assert(calcFunc({ addNodes = added }, true).Life == 250, "NodeOrder: Life is off the rounding boundary")
	end
end
return assert(build:SaveDB("code"))
