-- States made by hand for shadow_start.lua: one or more for every branch, then
-- random ones. env.modDB, player, enemyDB, enemy and every skill have a store of
-- their own, so that a mistaken store shows.
local run,random,plant,legacies,asked=...
local mod=modLib.createMod
local seed=174839
local function rand(n)
	seed=seed*16807%2147483647
	return 1+seed%n
end
local function chance(n) return rand(n)==1 end

local function add(db,name,value,kind,...) db:NewMod(name,kind or "BASE",value,"Test",0,0,...) end
local function flag(db,...) for _,name in ipairs({...}) do add(db,name,true,"FLAG") end end
local function when(var) return {type="Condition",var=var} end
local function nested(inner,name) return mod(name or "EnemyModifier","LIST",{mod=inner},"Outer") end

local function state(set)
	local player={output={Old=1},modDB=new("ModDB"):ModDB(),activeSkillList={},itemList={},level=77,
		weaponData1={type="None"},weaponData2={}}
	player.modDB.actor=player
	local enemy={output={Old=2},modDB=new("ModDB"):ModDB()}
	enemy.modDB.actor=enemy
	player.enemy,enemy.enemy=enemy,player
	local e={mode="MAIN",mode_buffs=true,mode_combat=true,mode_effective=true,player=player,enemy=enemy,
		modDB=new("ModDB"):ModDB(),enemyDB=new("ModDB"):ModDB(),data=data,flasks={},charms={},equippedCharms={},
		itemSlotIndex={},requirementsTable={},configInput={},itemModDB={multipliers={}},
		build={partyTab={actor={output={},modDB=new("ModDB"):ModDB(),Aura={},Curse={}}},itemsTab={}},
		spec={tree={keystoneMap={Late={modList={mod("Life","BASE",1,"Tree:9")}}}}}}
	e.modDB.actor,e.enemyDB.actor=player,enemy
	for k,v in pairs(set or {}) do e[k]=v end
	return e
end
local function skill(e,name,flags,types)
	local base=new("ModList"):ModList()
	base.actor=e.player
	local set={}
	for flag in (flags or ""):gmatch("%a+") do set[flag]=true end
	local s={activeEffect={srcInstance={},grantedEffect={id=name.."Id",name=name},statSet={skillFlags=set},statSetCalcs={skillFlags=set}},
		skillData={},skillFlags=set,skillCfg={skillName=name,skillCond={}},skillTypes={},baseSkillModList=base}
	for key in (types or ""):gmatch("%a+") do s.skillTypes[assert(SkillType[key],key)]=true end
	table.insert(e.player.activeSkillList,s)
	e.player.mainSkill=e.player.mainSkill or s
	return s,base
end
-- A state with one skill. fn(env, env.modDB, player store, skill, its store)
local function make(fn,set,flags,types)
	local e=state(set)
	local s,base=skill(e,"Main",flags,types)
	if fn then fn(e,e.modDB,e.player.modDB,s,base) end
	return e
end
local function test(label,fn,set,flags,types,...) return run(label,make(fn,set,flags,types),...) end
local function refuse(label,why,fn,...) return run(label,make(fn,...),'refused Unsupported("'..why..'")') end

test("plain")
test("no modes",nil,{mode_buffs=false,mode_combat=false,mode_effective=false})

-- Keystones: known, unknown, repeated, from the tree, from an item, with payloads
local function keystone(e,name,...) e.spec.tree.keystoneMap[name]={modList={...}} end
test("keystones",function(e,db)
	keystone(e,"First",mod("Life","BASE",5,"Tree:1"),nested(mod("Speed","INC",3,"Tree:1")))
	keystone(e,"Second",mod("Mana","BASE",7,"Tree:2"),nested(mod("Speed","INC",4)))
	keystone(e,"Third",mod("Armour","BASE",9,"Tree:3"))
	keystone(e,"Fourth",mod("Keystone","LIST","Third","Tree:4"),mod("Str","BASE",31,"Tree:4"))
	keystone(e,"Fifth",mod("Dex","BASE",31,"Tree:5"))
	db:NewMod("Keystone","LIST","First","Tree:77")
	db:NewMod("Keystone","LIST","Second","Item:1:Belt")
	db:NewMod("Keystone","LIST","First","Item:2:Ring")
	db:NewMod("Keystone","LIST","Unknown","Item:2:Ring")
	db:NewMod("Keystone","LIST","Fourth","sTREEt")
	db:NewMod("Keystone","LIST","Fifth","Item:3",when("Combat"))
	add(db,"Keystone","Fifth","LIST",when("Off"))
	db.conditions.Combat=true
	flag(db,"Other")
	-- without a source
	db:AddMod({name="Keystone",type="LIST",value="Third",flags=0,keywordFlags=0})
end,nil,nil,nil)
test("keystone behind a condition",function(e,db)
	keystone(e,"First",mod("Life","BASE",5,"Tree:1"))
	db:NewMod("Keystone","LIST","First","Item:1",when("Ready"))
	flag(db,"Condition:Ready")
end)
local reads="keystone that reads earlier outputs"
refuse("keystone by attribute",reads,function(e,db)
	add(db,"Keystone","First","LIST",{type="StatThreshold",stat="Str",threshold=5})
end)
refuse("keystone behind a stat",reads,function(e,db)
	add(db,"Keystone","First","LIST",when("Ready"))
	add(db,"Condition:Ready",true,"FLAG",{type="StatThreshold",stat="Str",threshold=-1})
end)

-- setSource leaves its source in the modifiers of the tree for the next calculation.
do
	local kept={First={modList={mod("Life","BASE",5,"Tree:1"),nested(mod("Speed","INC",3,"Tree:1"))}},
		Late={modList={mod("Life","BASE",1,"Tree:9")}}}
	for i,source in ipairs({"Item:1:Belt","Item:2:Ring","Tree:77","Item:1:Belt"}) do
		test("keystone in calculation "..i,function(e,db)
			e.spec.tree.keystoneMap=kept
			db:NewMod("Keystone","LIST","First",source)
		end)
		local expected=({"Item:1:Belt","Item:2:Ring","Item:2:Ring","Item:1:Belt"})[i]
		assert(kept.First.modList[1].source==expected and kept.First.modList[2].value.mod.source==expected)
	end
end

-- Nothing of the calculation before may be left in the memory.
for _,source in ipairs({"Item:5:Belt","Tree:5"}) do
	run("keystone after another "..source,make(function(e,db)
		keystone(e,"First",mod("Life","BASE",5,"Tree:1"),nested(mod("Speed","INC",3,"Tree:1")))
		db:NewMod("Keystone","LIST","First",source)
	end,{after=true}),nil,nil,true)
end

test("genius",function(e,db) flag(db,"AlchemistsGenius") add(db,"BuffEffectOnSelf",40,"INC") end)
test("banner",function(e,db)
	flag(db,"Condition:BannerPlanted") add(db,"MaximumValour",50) add(db,"Multiplier:ValourStacks",61)
end)
test("banner below maximum",function(e,db)
	flag(db,"Condition:BannerPlanted") add(db,"MaximumValour",50) add(db,"Multiplier:ValourStacks",41)
end)
test("cry wolf",function(e,db) flag(db,"CryWolfMinimumPower") add(db,"WarcryPower",9) end)
test("cry wolf at 10",function(e,db) flag(db,"CryWolfMinimumPower") add(db,"WarcryPower",10) end)
test("infinite power",function(e,db) flag(db,"WarcryInfinitePower") add(db,"WarcryPower",9) end)
test("enemy modifiers",function(e,db,own)
	local shared=nested(mod("Armour","BASE",5,"Inner"))
	own:AddMod(shared) own:AddMod(shared)
	own:AddMod(nested(mod("Life","BASE",9)))
	own:AddMod(nested(nested(mod("Speed","INC",9),"Deep")))
	own:AddMod(mod("EnemyModifier","LIST",{other=1},"Outer"))
	e.enemy.modDB:AddMod(nested(mod("Mana","BASE",9)))
	e.enemy.modDB:AddMod(mod("EnemyModifier","FLAG",{mod=mod("Speed","MORE",12,"Inner")},"Outer",when("Never")))
	db:AddMod(nested(mod("Evasion","BASE",1)))
end)
local function wasted(e,db)
	add(db,"AbyssalWastingImpliesCondition",{condition="Maimed",applyToEnemy=true},"LIST")
	add(db,"AbyssalWastingImpliesCondition",{condition="Blinded"},"LIST")
end
test("abyssal wasting",function(e,db,own,s)
	wasted(e,db)
	e.enemyDB:NewMod("AbyssalWasted","FLAG",true,"Test",0,0,{type="SkillName",skillName="Main"})
end)
test("not wasted",wasted)

-- The skill loop
test("brands",function(e,db,own,s,base)
	add(base,"BrandsAttachedLimit",2) add(db,"Multiplier:ConfigBrandsAttachedToEnemy",3)
	add(db,"Multiplier:ConfigActiveBrands",5) add(db,"ActiveBrandLimit",4)
	local _,other=skill(e,"Second","brand")
	add(other,"BrandsAttachedLimit",1)
end,nil,"brand")
test("brand multipliers before",function(e,db)
	db.multipliers.BrandsAttachedToEnemy=7 e.enemyDB.multipliers.BrandsAttached=8
	add(db,"Multiplier:ConfigActiveBrands",3) add(db,"ActiveBrandLimit",4)
end,nil,"brand")
test("totems",function(e,db,own,s,base)
	add(base,"ActiveTotemLimit",2) add(base,"ActiveBallistaLimit",1) add(base,"ActiveTotemLimit",50,"INC")
	add(base,"ActiveTotemLimit",20,"MORE")
	skill(e,"Second","totem hit spell")
end,nil,"totem hit spell attack")
test("totem overrides",function(e,db,own,s,base)
	add(base,"ActiveTotemLimit",4,"OVERRIDE") add(db,"TotemsSummoned",2,"OVERRIDE") e.enemyDB.multipliers.TotemsSummoned=3
end,nil,"totem")
test("doom",function(e,db,own,s,base)
	add(db,"Multiplier:HexDoomStack",23) add(base,"MaxDoom",20) add(base,"DoomEffect",17,"MORE")
	local _,other=skill(e,"Second","hex")
	add(other,"MaxDoom",30)
	skill(e,"Third","hex")
end,nil,"hex")
test("doom before",function(e,db,own,s,base) db.multipliers.HexDoom=9 add(base,"MaxDoom",20) end,nil,"hex")
test("hex from totem",nil,nil,"hex","TotemCastsWhenNotDetached")
for _,name in ipairs({"Vaal Lightning Trap","Shock Ground"}) do
	test(name,function(e)
		local _,base=skill(e,name)
		add(base,"ShockedGroundEffect",15) add(base,"EnemyShockMagnitude",20,"INC")
	end)
end
for i=1,8 do
	test("skitterbots "..i,function(e)
		local s,base=skill(e,"Summon Skitterbots")
		s.skillData.supportBonechill=i%2==0
		if i>4 then flag(base,"SkitterbotsCannotShock") end
		if i==3 or i==4 or i>6 then flag(base,"SkitterbotsCannotChill") end
		base:NewMod("EnemyShockMagnitude","INC",20,"Skill:X") base:NewMod("EnemyShockMagnitude","INC",7,"Item:X")
		base:NewMod("EnemyChillMagnitude","INC",30,"Skill:X") base:NewMod("EnemyChillMagnitude","INC",7,"Item:X")
	end)
	test("chill "..i,function(e)
		local s,base=skill(e,"Second",nil,i>4 and "ChillingArea" or i>2 and "NonHitChill" or nil)
		s.skillData.supportBonechill=i%4<2
		if i%2==0 then flag(base,"CannotChill") end
		add(base,"EnemyChillMagnitude",23,"INC") add(base,"EnemyChillMagnitude",11,"MORE",{type="SkillName",skillName="Second"})
	end)
end
test("types",function(e)
	skill(e,"A",nil,"Minion Persistent") skill(e,"A",nil,"Minion Persistent CreatesUndeadMinion")
	skill(e,"A",nil,"Minion Persistent CreatesUndeadMinion")
	skill(e,"B",nil,"Minion Persistent CreatesUndeadMinion") skill(e,"C",nil,"Minion") skill(e,"D",nil,"Persistent CreatesUndeadMinion")
	skill(e,"E",nil,"CrossbowAmmoSkill Grenade") skill(e,"E",nil,"CrossbowAmmoSkill Grenade") skill(e,"F",nil,"Grenade")
	skill(e,"G",nil,"CreatesCompanion")
end)
test("infernal cry",function(e,db,own,s)
	for i=1,2 do
		local _,base=skill(e,"Infernal Cry","warcry")
		add(base,"InfernalExtraFireDamageMultiplier",13+i,nil,{type="SkillName",skillName="Main"})
	end
	skill(e,"Other Cry","warcry") skill(e,"Infernal Cry")
end)
test("infernal cry without buffs",function(e) skill(e,"Infernal Cry","warcry") end,{mode_buffs=false})
test("on death",function(e,db,own,s)
	s.skillData.triggeredOnDeath=true
	skill(e,"Second","minion").skillData.triggeredOnDeath=true
end,nil,"attack")
test("saviour",function(e) skill(e,"Reflection") skill(e,"Second").skillData.triggeredBySaviour=true end)
test("loot",function(e,db)
	add(db,"LootRarity",20,"INC") add(db,"LootRarity",30,"MORE") add(db,"LootQuantity",12,"INC")
	add(db,"LootQuantityNormalEnemies",5,"INC") add(db,"LootRarityMagicEnemies",6,"INC") add(db,"Spirit",60)
end)
test("no loot",function(e,db)
	add(db,"LootQuantityNormalEnemies",-5,"INC") add(db,"LootQuantity",12,"INC") add(db,"LootRarity",20,"INC")
end)

-- Items
local function item(e,slot,set)
	local own={name="Item in "..slot,rarity="RARE",baseName="Base",base={},modList={},baseModList=new("ModList"):ModList(),
		GetArmourDataValue=function(self,name,level) return (self.armourData[name] or 0)+(self.armourData.perLevel or 0)*level end}
	for k,v in pairs(set or {}) do own[k]=v end
	e.player.itemList[slot]=own
	return own
end
local function armour(e)
	item(e,"Helmet",{armourData={EnergyShield=31,perLevel=1}})
	item(e,"Gloves",{armourData={EnergyShield=0,Armour=5}})
	item(e,"Boots",{armourData={EnergyShield=9}})
	item(e,"Body Armour",{armourData={EnergyShield=70,Armour=101,Evasion=77}})
	item(e,"Weapon 2",{type="Buckler",armourData={EnergyShield=12}})
	item(e,"Weapon 3",{armourData={EnergyShield=14}})
	item(e,"Ring 1",{armourData={EnergyShield=99}})
end
test("armour to life and ward",function(e,db)
	armour(e) flag(db,"ConvertArmourESToLife","ConvertBodyArmourArmourEvasionToWard") add(db,"BodyArmourArmourEvasionToWardPercent",35)
end)
test("armour as it is",armour)
test("no body armour",function(e,db) flag(db,"ConvertArmourESToLife","ConvertBodyArmourArmourEvasionToWard") end)
test("empty body armour",function(e,db)
	flag(db,"ConvertBodyArmourArmourEvasionToWard") item(e,"Body Armour",{armourData={}})
end)
test("body armour without data",function(e,db) flag(db,"ConvertBodyArmourArmourEvasionToWard") item(e,"Body Armour") end)
local function mixed(name)
	return {mod("Life","BASE",25,"Item"),mod("Life","BASE",17,"Item"),mod("Life","INC",7.5,"Item"),
		mod("Life","BASE",3,"Item",1),mod("Damage","MORE",15,"Item"),mod("Life","BASE",4,"Item",0,0,when("Combat")),
		mod("Life","BASE",-9,"Item",0,0,when("Combat")),mod(name or "Speed","INC",3,"Item",0,0,{type="SocketedIn",slotName="X"}),
		mod("Speed","INC",9,"Item",0,0,{type="GlobalEffect",effectType="Buff",unscalable=true}),
		mod("CanFly","FLAG",true,"Item"),mod("CritChance","BASE",1.234,"Item"),nested(mod("Life","BASE",11,"Inner")),
		nested(mod("CanSwim","FLAG",true,"Inner")),mod("GemProperty","LIST",{key="level",keyOfScaledMod="value",value=3},"Item"),
		mod("Extra","LIST",{key="other",keyOfScaledMod="amount",amount=3.337},"Item"),mod("Extra","LIST",{text="x"},"Item"),
		mod("Extra","LIST","text","Item"),mod("Life","MAX",10,"Item")}
end
for i,effect in ipairs({25,33.3,100,-10,0.1,150}) do
	for _,unknown in ipairs({false,true}) do
		test("slot effect "..i..tostring(unknown),function(e,db)
			item(e,"Helmet",{modList=mixed()}) item(e,"Belt",{modList=mixed("Mana")})
			add(db,"EffectOfBonusesFromHelmet",effect,"INC") add(db,"EffectOfBonusesFromBelt",effect/2,"INC")
		end,{unknownSource=unknown})
	end
end
test("slot effect of rings",function(e,db)
	item(e,"Ring 1",{name="Kalandra's Touch"})
	item(e,"Ring 2",{modList=false,slotModList={{},mixed()}})
	item(e,"Amulet",{modList=mixed()})
	for _,slot in ipairs({"Ring 1","Ring 2","Amulet"}) do add(db,"EffectOfBonusesFrom"..slot,20,"INC") end
end)
test("slot effect of a mirrored ring",function(e,db)
	item(e,"Ring 2",{name="Kalandra's Touch"}) item(e,"Ring 1",{modList=mixed()}) item(e,"Belt",{name="Kalandra's Touch",modList=mixed()})
	for _,slot in ipairs({"Ring 1","Ring 2","Belt"}) do add(db,"EffectOfBonusesFrom"..slot,20,"INC") end
end)
test("ring that mirrors nothing",function(e,db)
	item(e,"Ring 2",{name="Kalandra's Touch"}) add(db,"EffectOfBonusesFromRing 2",20,"INC")
end)
local all={}
for name in pairs(legacies) do all[#all+1]=name end
for _,name in ipairs(all) do
	test(name,function(e,db) flag(db,"MagebloodEquipped") add(db,name,1) end)
end
local function mageblood(e,db)
	flag(db,"MagebloodEquipped") add(db,"MagesLegacyEffect",15,"INC")
	for i,name in ipairs(all) do add(db,name,i%4) end
end
test("mageblood",mageblood)
for _,own in ipairs({{"LegacyOfGranite","LegacyOfBasalt"},{"LegacyOfJade","LegacyOfStibnite"}}) do
	-- Both write the same name. The order of `pairs` differs between processes, so the reversed one has to show.
	run("reversed "..own[1],make(function(e,db)
		flag(db,"MagebloodEquipped") for _,name in ipairs(own) do add(db,name,1) end
	end,{reversedLegacies=true}),nil,nil,true)
end
test("mageblood repeated",function(e,db) flag(db,"MagebloodEquipped") add(db,"LegacyOfRuby",4) add(db,"MagesLegacyEffect",13,"INC") end)
test("mageblood without legacies",function(e,db) flag(db,"MagebloodEquipped") end)
test("legacies without mageblood",function(e,db) add(db,"LegacyOfRuby",4) end)
refuse("other legacies","other keys than the unchanged build",mageblood,{wrongLegacies=true})

-- Flasks and charms
local number=0
local function flask(e,name,set,stats)
	number=number+1
	local own={name="My "..name,title="My "..name,baseName=name,rarity="NORMAL",id=number,base={flask={}},buffModList={},modList={},
		flaskData={effectInc=0,duration=4,instantPerc=0}}
	for k,v in pairs(set or {}) do own[k]=v end
	for k,v in pairs(stats or {}) do own.flaskData[k]=v end
	e.flasks[own]=true
	e.itemSlotIndex[own]=100-number%7
	return own
end
local function life(e,set,stats)
	local own=flask(e,"Ultimate Life Flask",set,{lifeBase=920,lifeTotal=1100})
	own.base.flask.life=true
	for k,v in pairs(stats or {}) do own.flaskData[k]=v end
	return own
end
local function mana(e,set,stats)
	local own=flask(e,"Ultimate Mana Flask",set,{manaBase=310,manaTotal=400})
	own.base.flask.mana=true
	for k,v in pairs(stats or {}) do own.flaskData[k]=v end
	return own
end
local function charm(e,name,set,inc)
	number=number+1
	local own={name="My "..name,title="My "..name,baseName=name,rarity="NORMAL",id=number,buffModList={},modList={},charmData={effectInc=inc or 0}}
	for k,v in pairs(set or {}) do own[k]=v end
	e.charms[own],e.equippedCharms[own]=true,true
	return own
end
local function both(e,db)
	flag(db,"LifeFlaskEffectNotRemoved","ManaFlaskEffectNotRemoved")
	add(db,"FlaskEffect",11,"INC") add(db,"FlaskDuration",23,"INC") add(db,"FlaskRecoveryRate",31,"INC")
	for _,name in ipairs({"Life","Mana"}) do
		add(db,"Flask"..name.."Recovery",17,"INC") add(db,"Flask"..name.."Recovery",12,"MORE")
		add(db,"Flask"..name.."RecoveryRate",19,"INC")
	end
	life(e) mana(e)
end
test("both flasks",both)
test("mana flask first",function(e,db) both(e,db) for own in pairs(e.flasks) do e.itemSlotIndex[own]=own.base.flask.mana and 1 or 2 end end)
test("effect ends",function(e,db) both(e,db) for own in pairs(e.flasks) do own.flaskData.instantPerc=35 end
	db.mods.LifeFlaskEffectNotRemoved=nil end)
test("effect stays",function(e,db)
	life(e,nil,{lifeEffectNotRemoved=true}) mana(e,nil,{manaEffectNotRemoved=true})
end)
test("two life flasks",function(e,db)
	flag(db,"LifeFlaskEffectNotRemoved") life(e,nil,{lifeBase=100}) life(e,{name="Better"},{lifeBase=200}) life(e,{name="Worse"},{lifeBase=50})
	life(e,{name="Same"},{lifeBase=200})
end)
test("low life",function(e,db) both(e,db) add(db,"FlaskLifeRecoveryLowLife",45,"MORE") end)
test("applies elsewhere",function(e,db)
	both(e,db)
	flag(db,"LifeFlaskAppliesToEnergyShield","ManaFlaskAppliesToLife","ManaFlaskAppliesToEnergyShield","LifeFlaskAppliesToLife","ManaFlaskDoesNotApply")
	add(db,"LifeFlaskRecoveryAppliesToWard",35)
end)
test("life applies to nothing",function(e,db) both(e,db) flag(db,"LifeFlaskDoesNotApply") end)
test("only leech",function(e,db) both(e,db) flag(db,"CannotRecoverLifeOutsideLeech") add(db,"GuardFromLifeFlaskRecovery",30) end)
test("guards",function(e,db) both(e,db) add(db,"GuardFromLifeFlaskRecovery",30) add(db,"GuardFromManaFlaskRecovery",20) end)
test("not for the player",function(e,db) both(e,db) flag(db,"FlasksDoNotApplyToPlayer") add(db,"GuardFromLifeFlaskRecovery",30)
	add(db,"GuardFromManaFlaskRecovery",30) end)
test("mana flask without recovery",function(e) mana(e,nil,{manaTotal=0}) end)
test("flasks out of combat",both,{mode_combat=false})
local function utility(e,db)
	add(db,"FlaskEffect",10,"INC") add(db,"FlaskEffect",5,"INC",{type="ActorCondition",actor="enemy",var="Combat"})
	add(db,"MagicUtilityFlaskEffect",20,"INC")
	local buff={mod("Armour","BASE",1500,"F"),mod("CritChance","BASE",1.77,"F")}
	flask(e,"Granite Flask",{rarity="MAGIC",buffModList=buff,modList={mod("Armour","INC",13,"F")}},{effectInc=7})
	flask(e,"Granite Flask",{buffModList=buff,modList={mod("Armour","INC",19,"F")}})
	flask(e,"Granite Flask",{buffModList={mod("Armour","BASE",1200,"F"),mod("Extra","LIST",{mod=mod("Life","BASE",3,"F")},"F")},modList={mod("Armour","INC",19,"G")}})
	flask(e,"Jade Flask",{rarity="UNIQUE",title="Unique",buffModList={mod("Evasion","BASE",1500,"F")},modList={mod("Armour","INC",13,"F"),mod("Life","INC",3,"F",0,0,when("X"))}})
	flask(e,"Jade Flask",{rarity="RELIC",title="Unique",modList={mod("Armour","INC",31,"F"),mod("Extra","LIST",{mod=mod("Life","BASE",3,"F")},"F"),mod("CanFly","FLAG",true,"F")}})
	flask(e,"Jade Flask",{rarity="MAGIC",title="Not used",modList={mod("Mana","INC",31,"F"),mod("CanFly","FLAG",true,"F")}},{effectInc=-150})
	life(e,{rarity="MAGIC",modList={mod("Mana","BASE",31,"F"),mod("CanFly","FLAG",true,"F")}})
end
test("utility flasks",utility)
refuse("other flask keys","other keys than the unchanged build",utility,{wrongFlasks=true})
refuse("flasks in one slot","flasks or charms in the same slot",function(e) for _=1,2 do e.itemSlotIndex[flask(e,"X",{id=5})]=nil end end)
test("flasks by id",function(e) for _=1,3 do e.itemSlotIndex[flask(e,"Granite Flask",{buffModList={mod("Armour","BASE",15,"F"..number)}})]=nil end end)
test("flasks without slots",function(e) life(e) mana(e) e.itemSlotIndex=nil end)
local function pouch(e,db)
	add(db,"CharmLimit",2) add(db,"CharmEffect",12,"INC") add(db,"MagicCharmEffect",9,"INC")
	charm(e,"Ruby Charm",{rarity="MAGIC",buffModList={mod("FireResist","BASE",25,"C")},modList={mod("Life","BASE",9,"C")}},5)
	charm(e,"Ruby Charm",{rarity="UNIQUE",title="One",buffModList={mod("FireResist","BASE",28,"C")},modList={mod("Life","BASE",9,"C")}})
	charm(e,"Topaz Charm",{rarity="RELIC",title="Two",buffModList={mod("ColdResist","BASE",25,"C")},modList={mod("Life","BASE",9,"C")}})
end
test("charms",pouch)
for i=-1,8 do test("charm limit "..i,function(e,db) pouch(e,db) add(db,"CharmLimit",i,"OVERRIDE") end) end
test("charms by the empty slots",function(e,db)
	pouch(e,db) add(db,"CharmLimit",3)
	for i,name in ipairs({"CharmEffect","MagicCharmEffect"}) do add(db,name,6+i,"INC",{type="PerStat",stat="EmptyCharms"}) end
end)
test("charms that cannot be used",function(e,db) pouch(e,db) flag(db,"CannotUseCharms") end)
test("charms out of combat",pouch,{mode_combat=false})
test("charms by slot",function(e,db) pouch(e,db) add(db,"CharmLimit",3) for own in pairs(e.charms) do e.itemSlotIndex[own]=-own.id end e.equippedCharms=nil end)
test("charms without slots",function(e,db) pouch(e,db) e.itemSlotIndex=nil end)
test("keystone from a flask",function(e,db)
	keystone(e,"First",mod("Str","BASE",50,"Tree:1"))
	flask(e,"Jade Flask",{rarity="UNIQUE",modList={mod("Keystone","LIST","First","Item:F")}})
end)

-- Weapons
local function weapon(e,i,kind,set)
	local own=item(e,"Weapon "..i,{type=kind,base={weapon=true,type=kind}})
	add(own.baseModList,"Accuracy",100+i)
	local stats={type=kind,name="W"..i,PhysicalMin=5*i,PhysicalMax=11*i,FireMax=3,ChaosMin=2}
	for k,v in pairs(set or {}) do stats[k]=v end
	e.player["weaponData"..i]=stats
	return own
end
for kind in pairs(data.weaponTypeInfo) do
	if kind~="None" then
		test("weapon "..kind,function(e) weapon(e,1,kind) end)
		test("weapons "..kind,function(e) weapon(e,1,kind) weapon(e,2,kind) end)
	end
end
local pairsOfWeapons={{"Claw","Dagger"},{"One Hand Mace","One Hand Sword"},{"One Hand Axe","Two Hand Axe"},{"Dagger","Claw"},{"None","Claw"},{"Claw","None"}}
for _,own in ipairs(pairsOfWeapons) do
	if data.weaponTypeInfo[own[1]] and data.weaponTypeInfo[own[2]] then
		test(own[1].." and "..own[2],function(e)
			for i=1,2 do if own[i]=="None" then e.player["weaponData"..i]={type="None"} else weapon(e,i,own[i]) end end
		end)
	end
end
-- What an earlier calculation wrote to the weapon
local function added(name,first)
	local t={countsAsAll1H=true,name=name}
	for _,key in ipairs({"Axe","Sword","Dagger","Mace","Claw","Spear"}) do t["AddedUsing"..key]=not first[key] end
	if name:match("Varunastra") then t.AddedUsingSword="Varunastra" end
	return t
end
test("all one hand",function(e) weapon(e,1,"One Hand Sword",added("Varunastra",{Sword=true})) end)
test("all one hand without its name",function(e) weapon(e,1,"One Hand Sword",added("Other",{Sword=true})) end)
test("all one hand twice",function(e)
	local every={Axe=true,Sword=true,Dagger=true,Mace=true,Claw=true,Spear=true}
	weapon(e,1,"One Hand Sword",added("Varunastra",{Sword=true})) weapon(e,2,"One Hand Sword",added("Varunastra",every))
end)
for _,kind in ipairs({"Claw","Dagger"}) do
	for i=1,2 do
		test("all one hand and "..kind..i,function(e)
			weapon(e,3-i,kind)
			weapon(e,i,"One Hand Sword",added("X",i==2 and {Sword=true,[kind]=true} or {Sword=true}))
		end)
	end
end
refuse("all one hand for the first time","AddedUsing of the weapon changes",function(e) weapon(e,1,"One Hand Sword",{countsAsAll1H=true,name="Varunastra"}) end)
refuse("all one hand with other values","AddedUsing of the weapon changes",function(e) weapon(e,1,"One Hand Sword",added("X",{Axe=true,Sword=true})) end)
for _,kind in ipairs({"Targe","Buckler","Crest Shield","Tower Shield","Focus","Quiver"}) do
	test("off hand "..kind,function(e) item(e,"Weapon 2",{type=kind}) end)
end
test("gloves",function(e) item(e,"Gloves") end)
test("boots and helmet",function(e) item(e,"Boots") item(e,"Helmet") end)
test("weapon without a base weapon",function(e) weapon(e,1,"Claw").base.weapon=nil end)
test("only an off hand weapon",function(e) weapon(e,2,"Claw") e.player.weaponData1={type="Claw"} end)
run("weapon without a type",make(function(e) e.player.weaponData1={} end),'refused Raises("weaponData1 without a type")',"nil")

-- The main skill
for _,flags in ipairs({"attack hit","spell hit","attack spell","minion duration","minion","duration","trap attack hit","mine spell hit",
	"totem attack hit","totem spell","attack hit fakeHit","spell hit totem"}) do
	test("skill "..flags,nil,nil,flags,"Movement Vaal CanGainGlory Channel")
	test("triggered "..flags,function(e,db,own,s) s.skillData.triggered=true end,nil,flags,"Movement Vaal CanGainGlory Channel")
end
test("calcs mode",function(e,db,own,s) s.activeEffect.statSetCalcs={skillFlags={spell=true,hit=true,brand=true}} end,{mode="CALCS"},"attack")
for _,form in ipairs({"Bear","Wolf","Wyvern"}) do
	test(form,function(e,db,own) own.multipliers.Level=91 end,nil,"attack",form)
	test(form.." out of combat",nil,{mode_combat=false},"attack",form)
end
for _,name in ipairs({"EnemyScorchChance","EnemyBrittleChance","EnemySapChance"}) do test(name,function(e,db,own) add(own,name,1) end) end
test("alternate ailments",function(e,db,own) flag(own,"CritAlwaysAltAilments") end)
test("alternate ailments without crits",function(e,db,own)
	flag(own,"CritAlwaysAltAilments") add(own,"NeverCrit",true,"FLAG",{type="SkillName",skillName="Main"})
end)
test("ignite scorches",function(e,db,own) flag(own,"CritAlwaysAltAilments","NeverCrit","IgniteCanScorch") end)
for _,name in ipairs({"LesserMassiveShrine","LesserBrutalShrine","DiamondShrine","MassiveShrine","Gigantic"}) do
	test(name,function(e,db,own) flag(own,name) add(own,"BuffEffectOnSelf",13,"INC") add(own,"ShrineBuffEffect",24,"INC") end)
end
for _,element in ipairs({"Fire","Cold","Lightning"}) do
	local name=element.."ExposureChance"
	test("exposure "..element,function(e,db,own) add(own,name,1) end)
	test("exposure by skill "..element,function(e) local _,base=skill(e,"Second") add(base,name,1,nil,{type="SkillName",skillName="Second"}) end)
	test("exposure by base "..element,function(e) local s,base=skill(e,"Second") add(base,name,1,nil,{type="SkillName",skillName="Second",neg=true}) end)
	test("no exposure "..element,function(e,db,own) add(own,name,1,nil,when("Never")) skill(e,"Second") end)
	test("exposure not effective "..element,function(e,db,own) add(own,name,1) end,{mode_effective=false})
end
test("exposure by flag",function(e,db,own) flag(own,"InflictExposure") end)
test("exposure by a skill's flag",function(e) local _,base=skill(e,"Second") flag(base,"InflictExposure") end)
test("exposure behind an actor's row",function(e,db,own)
	add(own,"InflictExposure",true,"FLAG",when("Never")) local _,base=skill(e,"Second") flag(base,"InflictExposure")
end)
test("exposure of a parent",function(e,db,own)
	local _,base=skill(e,"Second") base.parent=own
	add(own,"InflictExposure",true,"FLAG",{type="SkillName",skillName="Second"})
end)

-- Attributes
local values={{10,10,10},{30,20,10},{10,20,30},{20,30,10},{30,30,10},{10,30,30},{30,10,30},{10,30,20},{20,10,30},{30,10,20}}
for _,own in ipairs(values) do
	test("attributes "..table.concat(own," "),function(e,db,player)
		for i,name in ipairs({"Str","Dex","Int"}) do add(player,name,own[i]) end
	end)
end
test("circular attributes",function(e,db,own)
	add(own,"Str",100) add(own,"Dex",90) add(own,"Int",-20) add(own,"Dex",20,"INC",when("StrHigherThanDex"))
	add(own,"Str",7,"MORE",when("DexHigherThanStr")) add(own,"Devotion",5) add(own,"Tribute",6)
end)
for _,name in ipairs({"NoAttributeBonuses","DoubledInherentAttributeBonuses","NoStrengthAttributeBonuses","NoStrBonusToLife",
	"HalvesLifeFromStrength","NoDexterityAttributeBonuses","NoDexBonusToAccuracy","NoIntelligenceAttributeBonuses","NoIntBonusToMana"}) do
	test(name,function(e,db,own) flag(own,name) add(own,"Str",30) add(own,"Dex",41) add(own,"Int",52) end)
end
test("accuracy per dexterity",function(e,db,own) add(own,"Dex",41) add(own,"DexAccBonusOverride",9,"OVERRIDE") end)
test("radius",function(e,db,own)
	add(own,"PresenceRadius",40) add(own,"PresenceRadius",20,"INC") add(own,"PresenceRadius",10,"MORE") add(own,"PresenceArea",30,"INC")
	add(own,"PresenceArea",5,"MORE") add(own,"SurroundedRadius",30) add(own,"Multiplier:enemyDistance",35)
end)
test("radius overrides",function(e,db,own)
	add(own,"PresenceRadius",40) add(own,"PresenceRadius",50,"OVERRIDE") add(own,"SurroundedRadius",30) add(own,"SurroundedArea",5000,"OVERRIDE")
	add(own,"SurroundedMinimum",1) add(own,"Multiplier:enemyDistance",-5)
end)
test("surrounded by more",function(e,db,own) add(own,"SurroundedRadius",30) add(own,"SurroundedMinimum",3) end)
test("radius without a base",function(e,db,own) add(own,"PresenceRadius",50,"OVERRIDE") end)

-- Requirements
local function needs(e)
	local axe=weapon(e,1,"One Hand Axe")
	local wand=item(e,"Weapon 2",{type="Wand",base={weapon=true,type="Wand"}})
	local hat=item(e,"Helmet")
	local function need(source,str,dex,int,set)
		local own={source=source,Str=str,Dex=dex,Int=int}
		for k,v in pairs(set or {}) do own[k]=v end
		table.insert(e.requirementsTable,own)
	end
	local function gem(melee) return {gemData={tags={melee=melee}},color="",nameSpec="Gem",level=1,quality=0} end
	need("Item",101,33,0,{sourceItem=axe,sourceSlot="Weapon 1"})
	need("Item",20,90,70,{sourceItem=wand,sourceSlot="Weapon 2"})
	need("Item",88,nil,77,{sourceItem=hat,sourceSlot="Helmet"})
	need("Gem",40,60,80,{sourceGem=gem(true)})
	need("Gem",41,95,99,{sourceGem=gem()})
	need("Support Gems",35.5,20,10)
	need("Other",500,500,500)
end
local ways={"IgnoreAttributeRequirements","IgnoreMainHandStrRequirement","StrengthSatisfiesMeleeWeaponsAndSkills","GemAttributeRequirementsSatisfiedByHighestAttribute"}
for i=0,15 do
	for _,breakdown in ipairs({false,true}) do
		test("requirements "..i..tostring(breakdown),function(e,db,own)
			needs(e)
			for bit=0,3 do if math.floor(i/2^bit)%2==1 then flag(db,ways[bit+1]) end end
			add(own,"Str",i%2==0 and 85 or 62) add(own,"Dex",50) add(own,"Int",i>7 and 91 or 30)
			add(db,"GlobalAttributeRequirements",-7,"INC") add(db,"GlobalItemAttributeRequirements",-11,"INC")
			add(db,"GlobalGemAttributeRequirements",9,"MORE") add(db,"GlobalWeaponAttributeRequirements",14,"INC")
		end,{buildBreakdown=breakdown})
	end
end
-- Small differences
local function plain(e,stats,kind,set)
	local own=(kind=="mana" and mana or life)(e,set,{duration=3.3,instantPerc=13})
	for k,v in pairs(stats or {}) do own.flaskData[k]=v end
end
test("recovery as it is",function(e,db)
	flag(db,"LifeFlaskEffectNotRemoved","ManaFlaskEffectNotRemoved") add(db,"FlaskDuration",17,"INC")
	plain(e) plain(e,{manaBase=317},"mana")
end)
test("recovery without effect",function(e,db)
	flag(db,"LifeFlaskEffectNotRemoved") add(db,"FlaskEffect",-100,"INC") plain(e)
end)
test("parts of one",function(e,db)
	flag(db,"LifeFlaskEffectNotRemoved","ConvertArmourESToLife","ConvertBodyArmourArmourEvasionToWard","MagebloodEquipped")
	add(db,"LifeFlaskRecoveryAppliesToWard",0.5) add(db,"GuardFromLifeFlaskRecovery",0.5) add(db,"CharmLimit",0.5,"OVERRIDE")
	add(db,"BodyArmourArmourEvasionToWardPercent",35) add(db,"LegacyOfRuby",0.5) add(db,"LootQuantityNormalEnemies",0.5,"INC")
	plain(e) charm(e,"Ruby Charm",{buffModList={mod("FireResist","BASE",25,"C")}})
	item(e,"Helmet",{armourData={EnergyShield=0.5}}) item(e,"Body Armour",{armourData={Armour=0.5,Evasion=0}})
end)
test("legacy and a half",function(e,db) flag(db,"MagebloodEquipped") add(db,"LegacyOfGranite",1.5) add(db,"MagesLegacyEffect",80,"INC") end)
test("source of another effect",function(e,db)
	item(e,"Helmet",{modList=mixed()}) add(db,"EffectOfBonusesFromHelmet",20,"INC")
end,{otherSource=true})
test("lists of flasks",function(e)
	for i=1,2 do
		flask(e,"Jade Flask",{rarity="UNIQUE",title="Unique",modList={mod("Extra","LIST",{mod=mod("Life","BASE",i,"F")},"F")}})
	end
end)
test("totem limit by itself",function(e,db,own,s,base)
	add(base,"ActiveTotemLimit",5) add(base,"ActiveTotemLimit",-1,nil,{type="PerStat",stat="ActiveTotemLimit"}) skill(e,"Second","totem")
end,nil,"totem")
test("ailments by half",function(e,db,own)
	for _,name in ipairs({"EnemyScorchChance","EnemyBrittleChance","EnemySapChance","FireExposureChance"}) do add(own,name,0.5) end
end)
test("shrines at 25",function(e,db,own) flag(own,"MassiveShrine","LesserMassiveShrine") add(own,"ShrineBuffEffect",25,"INC") end)
for i=1,16 do
	-- For the skill's list, or for its base list alone, with and without a row of the player's store
	test("exposure asked "..i,function(e,db,own)
		local s,base=skill(e,"Second")
		s.skillCfg.flags=ModFlag.Attack
		local values={{"FireExposureChance",0,"BASE"},{"InflictExposure",true,"FLAG"}}
		local row=values[1+i%2]
		if i%4<2 then s.skillCfg.source="Else" end
		base:NewMod(row[1],row[3],row[2],i%8<4 and "Else:1" or "Test",i>8 and ModFlag.Attack or 0)
		if i%3==0 then add(own,"InflictExposure",false,"FLAG",when("Never")) end
	end)
end
local function satisfied(label,fn,...)
	local flags={...}
	test(label,function(e,db,own)
		flag(db,unpack(flags)) add(own,"Str",85) add(own,"Dex",50) add(own,"Int",30) fn(e,db)
	end)
end
for _,name in ipairs({ways[3],"Other"}) do
	satisfied("melee weapon and "..name,function(e)
		table.insert(e.requirementsTable,{source="Item",Dex=60,sourceItem=weapon(e,1,"One Hand Axe"),sourceSlot="Weapon 1"})
	end,name)
end
satisfied("only a support",function(e) table.insert(e.requirementsTable,{source="Support Gems",Str=35.5}) end)
satisfied("only another source",function(e) table.insert(e.requirementsTable,{source="Other",Str=35.5}) end)
satisfied("half a point",function(e,db)
	table.insert(e.requirementsTable,{source="Item",Str=0.5,sourceItem=item(e,"Helmet"),sourceSlot="Helmet"})
	add(db,"GlobalAttributeRequirements",300,"INC")
end)
test("breakdown",function(e,db,own)
	both(e,db) pouch(e,db) add(own,"PresenceRadius",40) add(own,"PresenceRadius",40,"INC")
	for i,name in ipairs({"Flask","UtilityFlask","LifeFlask","ManaFlask"}) do add(db,name.."ChargesGenerated",i/10) end
end,{buildBreakdown=true,mode="CALCS"})

-- The order of the steps and what each of them asks with. A row that reads the
-- result of one step in the next one shows a step in the wrong place.
local function reading(db,name,value,kind,stat) add(db,name,value,kind,{type="PerStat",stat=stat}) end
local mine={type="SkillName",skillName="Main"}
for i,tag in ipairs({{type="Multiplier",var="WarcryPower"},{type="MultiplierThreshold",var="WarcryPower",threshold=1},{type="PerStat",stat="Str"},
	{type="PercentStat",stat="Str",percent=5},{type="ActorCondition",actor="enemy",var="Combat"},{type="Limit",limit=1},{type="DistanceRamp",ramp={{10,1},{20,0}}}}) do
	-- Lua cannot multiply or limit a name.
	refuse("keystone behind "..tag.type,reads,function(e,db)
		keystone(e,"First",mod("Life","BASE",5,"Tree:1"))
		add(db,"Keystone","First","LIST",tag)
		e.skipLua=true
	end)
end
refuse("keystone of a parent",reads,function(e,db,own)
	db.parent=own
	keystone(e,"First",mod("Life","BASE",5,"Tree:1"))
	add(own,"Keystone","First","LIST",{type="StatThreshold",stat="Str",threshold=5})
end)
test("cry wolf and infinite power",function(e,db) flag(db,"CryWolfMinimumPower","WarcryInfinitePower") add(db,"WarcryPower",9) end)
test("enemy modifier by power",function(e,db,own)
	add(db,"WarcryPower",7)
	add(own,"EnemyModifier",{mod=mod("Life","BASE",9)},"LIST",{type="StatThreshold",stat="WarcryPower",threshold=5})
end)
test("enemy modifiers in their order",function(e,db,own)
	for i=1,2 do own:AddMod(nested(mod("Life","BASE",i))) end
	own:AddMod(nested(nested(mod("Speed","INC",9))))
end)
-- setSource changes a table that both actors, or two modifiers, share.
local function shared(source,first,second)
	return function(e,db,own)
		local inner=mod("Life","BASE",9,source)
		own:NewMod("EnemyModifier","LIST",{mod=inner},first) e.enemy.modDB:NewMod("EnemyModifier","LIST",{mod=inner},second)
	end
end
test("shared by both actors",shared(nil,"Player's","Enemy's"))
test("shared by both actors with a source",shared("Own","Player's","Enemy's"))
test("shared by a keystone",function(e,db,own)
	local inner=mod("Life","BASE",9,"Tree:1")
	keystone(e,"First",nested(inner)) own:AddMod(nested(inner))
	db:NewMod("Keystone","LIST","First","Item:1")
end)
for i=1,2 do
	local late="new source of an applied modifier"
	run("source of an applied modifier "..i,make(i==1 and shared(nil,nil,"Enemy's") or function(e,db,own)
		local inner=mod("Life","BASE",9,"Own")
		own:AddMod(nested(inner)) own:AddMod(nested(nested(inner)))
	end),'refused Unsupported("'..late..'")')
end
test("equal source of an applied modifier",function(e,db,own)
	local inner=mod("Life","BASE",9,"Outer")
	own:AddMod(nested(inner)) own:AddMod(nested(nested(inner)))
end)
test("source back to its first one",function(e,db)
	local inner=mod("Life","BASE",9,"Item:2")
	keystone(e,"First",nested(inner)) keystone(e,"Second",nested(inner))
	db:NewMod("Keystone","LIST","First","Item:1") db:NewMod("Keystone","LIST","Second","Item:2")
end)
refuse("late keystone with a modifier of the player","new source of an applied modifier",function(e,db)
	local inner=mod("Life","BASE",9,"Own")
	keystone(e,"First",nested(inner)) e.enemy.modDB:AddMod(nested(inner))
	add(db,"CharmLimit",1) charm(e,"Ruby Charm",{rarity="UNIQUE",modList={mod("Keystone","LIST","First","Item:C")}})
end)
test("keystone from a charm",function(e,db)
	keystone(e,"First",mod("Str","BASE",50,"Tree:1"))
	add(db,"CharmLimit",1) charm(e,"Ruby Charm",{rarity="UNIQUE",modList={mod("Keystone","LIST","First","Item:C")}})
end)
test("keystone from a flask after the charms",function(e,db)
	keystone(e,"First",mod("Life","BASE",50,"Tree:1"))
	flask(e,"Jade Flask",{rarity="UNIQUE",modList={mod("Keystone","LIST","First","Item:F")}})
	add(db,"CharmLimit",1) charm(e,"Ruby Charm",{modList={mod("Life","BASE",9,"C")}})
end)
test("rows of the main skill",function(e,db,own,s,base)
	add(base,"ActiveTotemLimit",3) add(base,"ActiveTotemLimit",50,"INC",mine) reading(db,"TotemsSummoned",2,"OVERRIDE","ActiveTotemLimit")
	add(db,"Multiplier:HexDoomStack",9) add(base,"MaxDoom",20) add(base,"DoomEffect",30,"MORE",mine) add(base,"DoomEffect",10,"MORE")
	add(db,"LootRarity",15,"INC",mine) add(db,"LootRarity",5,"INC")
end,nil,"totem hex")
test("rows of the ground",function(e)
	local _,base=skill(e,"Shock Ground")
	add(base,"ShockedGroundEffect",15,nil,{type="SkillName",skillName="Shock Ground"}) add(base,"ShockedGroundEffect",4)
end)
test("brands by the steps before",function(e,db,own,s,base)
	add(base,"BrandsAttachedLimit",50) add(base,"ActiveTotemLimit",3)
	reading(db,"Multiplier:ConfigBrandsAttachedToEnemy",2,nil,"ActiveTotemLimit") add(db,"Multiplier:ConfigBrandsAttachedToEnemy",1)
	add(db,"Multiplier:ConfigBrandsAttachedToEnemy",7,nil,{type="Multiplier",var="AmmoTypes"})
end,nil,"brand totem","CrossbowAmmoSkill")
test("slot effect from another slot",function(e,db)
	for slot,other in pairs({Helmet="Belt",Belt="Helmet"}) do
		item(e,slot,{modList={mod("EffectOfBonusesFrom"..other,"INC",20,"Item"),mod("Life","BASE",30,"Item")}})
		add(db,"EffectOfBonusesFrom"..slot,50,"INC")
	end
end)
test("more than the whole armour",function(e,db)
	armour(e) flag(db,"ConvertBodyArmourArmourEvasionToWard") add(db,"BodyArmourArmourEvasionToWardPercent",135)
end)
for _,name in ipairs({"FlaskEffect","MagicUtilityFlaskEffect","CharmEffect","MagicCharmEffect"}) do
	test(name.." of the player",function(e,db,own)
		pouch(e,db) utility(e,db) own.conditions.Combat=true
		add(db,name,37,"INC",{type="ActorCondition",actor="player",var="Combat"}) add(db,name,41,"INC",{type="ActorCondition",actor="player"})
	end,{buildBreakdown=true})
end
test("recovery by the flask's own effect",function(e,db)
	both(e,db) add(db,"FlaskLifeRecoveryLowLife",45,"MORE")
	for own in pairs(e.flasks) do own.flaskData.effectInc=20 end
end)
test("better flasks",function(e,db)
	flag(db,"LifeFlaskEffectNotRemoved")
	for i=1,3 do e.itemSlotIndex[life(e,{name="Flask "..i},{lifeBase=1000*i})]=i end
end)
test("only ward",function(e,db) both(e,db) flag(db,"LifeFlaskDoesNotApply") add(db,"LifeFlaskRecoveryAppliesToWard",35) end)
for i=1,8 do
	test("part of the recovery "..i,function(e,db)
		flag(db,"LifeFlaskEffectNotRemoved") add(db,"LifeFlaskRecoveryAppliesToWard",7*i) plain(e,{lifeBase=901+i})
	end)
end
test("life flask in the second run",function(e,db)
	life(e) add(db,"CannotRecoverLifeOutsideLeech",true,"FLAG",{type="Condition",var="UsingFlask",neg=true})
end)
test("attributes by attributes",function(e,db,own)
	add(own,"Str",40) add(own,"Dex",10) reading(own,"Dex",0.5,nil,"Str") reading(own,"Int",0.5,nil,"Dex")
	for _,name in ipairs({"Devotion","Tribute"}) do add(own,name,3) reading(own,name,2,nil,name=="Tribute" and "Devotion" or "Tribute") end
	reading(own,"PresenceRadius",1,nil,"SurroundedRadius") reading(own,"SurroundedRadius",1,nil,"PresenceRadius")
	add(own,"PresenceRadius",10) add(own,"SurroundedRadius",20)
	reading(own,"DexAccBonusOverride",1,"OVERRIDE","PresenceRadius")
	add(own,"SurroundedMinimum",3,nil,when("EnemyInPresence"))
end)
test("ailments and shrines by the skill",function(e,db,own)
	add(own,"EnemyScorchChance",5,nil,when("AttackedRecently")) add(own,"ShrineBuffEffect",20,"INC",when("CanInflictScorch"))
	flag(own,"MassiveShrine") add(own,"ShrineBuffEffect",25,"INC") add(own,"ShrineBuffEffect",25,"MORE")
	add(own,"EnemyBrittleChance",5,nil,when("UsingMeleeWeapon"))
	weapon(e,1,"Claw")
end,nil,"attack hit")
for _,value in ipairs({5,-5}) do
	test("exposure below nothing "..value,function(e,db,own)
		add(own,"FireExposureChance",-5) add(own,"ColdExposureChance",value,nil,when("DexHigherThanInt")) add(own,"Dex",5)
	end)
end
for i=1,12 do
	test("area "..i,function(e,db,own) add(own,"PresenceRadius",13*i) add(own,"PresenceRadius",7*i,"INC") add(own,"SurroundedRadius",17*i) end)
end
test("requirements by requirements",function(e,db,own)
	needs(e) add(own,"Str",10) add(db,"GlobalGemAttributeRequirements",50,"INC") reading(db,"GlobalGemAttributeRequirements",100,"INC","GlobalItemAttributeRequirements")
	reading(db,"GlobalWeaponAttributeRequirements",100,"INC","GlobalItemAttributeRequirements")
end)
satisfied("supports by the factor of gems",function(e,db)
	table.insert(e.requirementsTable,{source="Support Gems",Str=35.5}) add(db,"GlobalGemAttributeRequirements",900,"INC")
end)

-- Inputs bound before the state changes
local function changed(label,why,fn,change) return run(label,make(fn,{skipLua=why~=nil,candidate=function(e) change(e,e.modDB,e.player.modDB) end}),
	why and 'refused Unsupported("'..why..'")') end
changed("another legacy","other keys than the unchanged build",mageblood,function(e,db) db.mods[all[4]]=nil add(db,all[4],2) end)
changed("other counts of legacies",nil,mageblood,function(e,db) for i,name in ipairs(all) do if i%4>0 then add(db,name,i%3) end end end)
changed("a table of its own","table that the inputs lack",nil,function(e,db,own) own:AddMod(nested(mod("Life","BASE",9))) end)
changed("another implied condition","unbound Abyssal Wasting",function(e,db)
	e.enemyDB:NewMod("AbyssalWasted","FLAG",true)
end,function(e,db) add(db,"AbyssalWastingImpliesCondition",{condition="Blinded"},"LIST") end)
run("implied condition that is a number",make(function(e,db)
	e.enemyDB:NewMod("AbyssalWasted","FLAG",true)
	e.skipLua=true add(db,"AbyssalWastingImpliesCondition",5,"LIST")
end),'refused Unsupported("Abyssal Wasting without a table")')
changed("a keystone",nil,function(e) keystone(e,"First",mod("Str","BASE",50,"Tree:1"),nested(mod("Speed","INC",3))) end,
	function(e,db) db:NewMod("Keystone","LIST","First","Item:1") end)
changed("other slot effects",nil,function(e,db)
	item(e,"Helmet",{modList=mixed()}) add(db,"EffectOfBonusesFromHelmet",20,"INC")
end,function(e,db) add(db,"EffectOfBonusesFromHelmet",13,"INC") end)
changed("more charms",nil,function(e,db) pouch(e,db) add(db,"CharmLimit",-1) end,function(e,db) add(db,"CharmLimit",2) end)
changed("other flasks",nil,utility,function(e,db) add(db,"FlaskEffect",17,"INC") flag(db,"FlasksDoNotApplyToPlayer") end)
changed("recovery to life",nil,both,function(e,db) flag(db,"ManaFlaskAppliesToLife") add(db,"FlaskDuration",9,"INC") end)
changed("exposure",nil,function(e) local _,base=skill(e,"Second") add(base,"FireExposureChance",5) end,
	function(e,db,own) add(own,"ColdExposureChance",5) end)
for _,flags in ipairs({0,ModFlag.Attack}) do
	changed("exposure of a parent "..flags,nil,function(e,db,own)
		local s,base=skill(e,"Second")
		base.parent,s.skillCfg.flags=own,ModFlag.Attack
	end,function(e,db,own)
		if flags==0 then add(own,"FireExposureChance",5,nil,when("Never"))
		else own:NewMod("InflictExposure","FLAG",true,"Test",flags) end
	end)
end
for i=1,12 do
	test("recovery for longer "..i,function(e,db)
		flag(db,"LifeFlaskEffectNotRemoved") add(db,"FlaskDuration",7*i,"INC") plain(e,{lifeBase=901+i})
	end)
end
test("recovery in the other order",function(e,db) both(e,db) flag(db,"ManaFlaskAppliesToLife") end,{reversed=true})

refuse("minion","start with env.minion",function(e,db,own,s)
	s.minion={modDB=new("ModDB"):ModDB(),output={},level=1,itemList={},weaponData1={type="None"},weaponData2={},minionData={},activeSkillList={}}
	e.skipLua=true
end)
-- Minions of other skills than the main skill
local function summon(e,name,limit,set,types)
	local s,base=skill(e,name,"minion",types)
	s.minion={minionData={limit=limit}}
	for i,own in ipairs(set or {}) do add(base,limit,own,i==2 and "INC" or i==3 and "MORE" or nil) end
	return s,base
end
test("minion without a limit",function(e) skill(e,"Second").minion={} summon(e,"Third") end)
test("limits of minions",function(e,db)
	add(db,"ActiveZombieLimit",1) add(db,"ActiveZombieLimit",7,"INC")
	local _,base=summon(e,"Zombies","ActiveZombieLimit",{3,50,20},"Minion Persistent CreatesUndeadMinion")
	add(base,"ActiveMinionLimit",30,"MORE",{type="SkillName",skillName="Zombies"}) add(base,"ActiveMinionLimit",90,"MORE",{type="SkillName",skillName="Other"})
	add(base,"ActiveZombieLimit",5,nil,{type="SkillName",skillName="Zombies"})
	summon(e,"Zombies","ActiveZombieLimit",{9})
	summon(e,"Zombies","ActiveZombieLimit",{2})
	summon(e,"Skeletons","ActiveSkeletonLimit",{4,-90})
	summon(e,"None","ActiveRagingSpiritLimit")
end)
test("one kind of minion",function(e,db)
	summon(e,"Zombies","ActiveZombieLimit",{2}) summon(e,"Zombies","ActiveZombieLimit",{3})
	add(db,"Spirit",5,nil,{type="Condition",var="OnlyMinion"}) add(db,"LootRarity",5,"INC",when("OnlyMinion"))
end)
test("fixed limit of a minion",function(e,db)
	summon(e,"Zombies","ActiveZombieLimit",{2}) add(db,"ActiveZombieLimit",6.5,"OVERRIDE") add(db,"ActiveZombieLimit",8.5,"OVERRIDE",when("Combat"))
	summon(e,"Skeletons","ActiveSkeletonLimit",{2.6})
end)
test("limit of a minion from itself",function(e)
	local _,base=summon(e,"Zombies","ActiveZombieLimit",{2}) add(base,"ActiveZombieLimit",1,"INC",{type="PerStat",stat="ActiveZombieLimit"})
	add(base,"ActiveMinionLimit",50,"MORE",{type="PerStat",stat="ActiveZombieLimit"})
end)
test("limit of a minion out of combat",function(e) summon(e,"Zombies","ActiveZombieLimit",{2}) end,{mode_combat=false})
local special="skill with a special minion"
refuse("loyalty",special,function(e) summon(e,"Second").skillData.loyaltyRedirect=20 end)
refuse("extra skill of a minion",special,function(e)
	local _,base=summon(e,"Second") add(base,"ExtraMinionSkill",{skillId="X"},"LIST",{type="SkillName",skillName="Second"})
end)
test("extra skill of another minion",function(e)
	local _,base=summon(e,"Second") add(base,"ExtraMinionSkill",{skillId="X"},"LIST",{type="SkillName",skillName="Other"})
end)
refuse("umbral well","Umbral Well",function(e,db)
	flag(db,"UmbralWell") summon(e,"Zombies","ActiveZombieLimit",{2}).activeEffect.gemData={variantId="RaiseZombie",name="Raise Zombie"}
end)
refuse("talisman","Necromantic Talisman",function(e) item(e,"Amulet") e.talismanModList={} end)
test("talisman without an amulet",function(e) e.talismanModList={} end)

-- The part after the buffs. Every state above went through it too.
local function scaled(db) add(db,"BuffEffectOnSelf",13,"INC") end
local function buff(name,fn,...) test(name,function(e,db,own,s,base) flag(own,name) scaled(own) if fn then fn(e,db,own,s,base) end end,...) end
for _,name in ipairs({"Onslaught","Fanaticism","UnholyMight","Mysticism","ChaoticMight","Adrenaline","Convergence","HerEmbrace","Freeze",
	"Unravelling","CanLeechLifeOnFullLife","CanLeechEnergyShieldOnFullEnergyShield","HasMalediction","HasMaddeningPresence","HasShapersPresence",
	"Condition:PhantasmalMight","Condition:CanGainSatiated","Condition:CanInflictIncision","Condition:CanBeWithered","Condition:CanHaveSoulEater",
	"Condition:CanGainRage","Fortified","Chill","Blind","Elusive","Bloodwell"}) do
	buff(name)
	buff(name,function(e,db,own)
		e.itemModDB.multipliers.ManaFlask2MaxCharges=75
		for _,inc in ipairs({"OnslaughtEffect","MysticismEffect","IncisionEffect","WitherEffectOnSelf","SelfChillEffect","SlowEffectOnSelf","BlindEffect",
			"MaximumSatiated","MaximumRage","RageEffect","InherentRageLoss","ElusiveEffect"}) do add(own,inc,17,"INC") add(own,inc,9,"MORE") end
		for _,base in ipairs({"SoulEaterMax","MaximumSatiated","Multiplier:SatiatedStack","MaximumRage","Multiplier:RageStack","MaximumFortification",
			"InherentRageLossDelay"}) do add(own,base,11) end
		flag(own,"GhostReaver")
	end,{mode_effective=false})
	buff(name,function(e,db,own)
		e.itemModDB.multipliers.ManaFlask2MaxCharges=75
		add(own,"BuffEffectOnSelf",1000,"INC") add(own,"EnemyChillMagnitude",1000,"INC") add(own,"ChillMax",900,"OVERRIDE") flag(own,"Condition:ChilledSelf")
	end)
end
test("cruelty",function(e,db,own,s,base) flag(base,"Cruelty") end)
test("cruelty of 25",function(e,db,own,s,base) flag(base,"Cruelty") add(own,"Cruelty",25,"OVERRIDE") end)
test("least Rage",function(e,db,own) add(own,"MinimumRage",7) own.multipliers.Rage=5 end)
test("least Rage below",function(e,db,own) add(own,"MinimumRage",7) own.multipliers.Rage=9 flag(own,"Condition:CanGainRage") add(own,"MaximumRage",5) end)
for i=1,6 do
	test("fortification "..i,function(e,db,own)
		add(own,"MaximumFortification",20) scaled(own) add(own,"Multiplier:Fortification",i>4 and 1 or 0) own.multipliers.BuffOnSelf=i%2==0 and 3 or nil
		if i>1 then add(own,"MinimumFortification",i*7) end
		if i==3 then add(own,"FortificationStacks",12,"OVERRIDE") flag(own,"Fortified") end
		if i==4 then add(own,"MaximumFortification",9,"OVERRIDE") flag(own,"Fortified") end
		if i==5 then flag(own,"Condition:NoFortificationMitigation") end
	end)
end
for i,own in ipairs({{0.5,0.5},{0.5,1},{7,1}}) do
	test("little fortification "..i,function(e,db,mods)
		add(mods,"MaximumFortification",20) add(mods,"MinimumFortification",own[1]) add(mods,"Multiplier:Fortification",own[2]) add(mods,"BuffEffectOnSelf",1000,"INC")
	end)
end
run("fortify of the parent",make(function(e,db,own) flag(own,"YourFortifyEqualToParent") e.closeRaises="parent"
	e.closes='refused Raises("actor.parent is nil")' end))
-- Fractions of what Lua compares with 0
test("a little of everything",function(e,db,own)
	flag(own,"Condition:CanGainRage") add(own,"MaximumRage",30) add(own,"MinimumRage",0.5) add(own,"CoveredInFrostEffect",0.5) e.configInput.multiplierManaBurnStacks=0.5
end)
-- The charges are counted before Rage is gained
test("charges by Rage",function(e,db,own) add(own,"MinimumRage",7) add(own,"PowerChargesMax",3,"BASE",{type="Multiplier",var="Rage"}) flag(own,"Condition:UsePowerCharges") end)
test("a little rage regeneration",function(e,db,own) add(own,"RageRegen",0.5) add(own,"MaximumRage",30) end)
test("too much mana burn",function(e,db,own)
	e.configInput.multiplierManaBurnStacks=20000 add(own,"EffectiveManaBurnStacks",3,nil,{type="ActorCondition",actor="player"})
end)
test("effects over their overrides",function(e,db,own)
	flag(own,"Elusive","Blind") add(own,"ElusiveEffect",900,"OVERRIDE") add(own,"BlindEffect",300,"OVERRIDE")
end)
test("misc without combat",function(e,db,own,s,base)
	flag(base,"Cruelty") add(own,"MinimumRage",7) flag(own,"Condition:CanGainRage","Onslaught","Elusive")
end,{mode_combat=false})
for i=1,3 do
	test("satiated "..i,function(e,db,own) flag(own,"Condition:CanGainSatiated") add(own,"MaximumSatiated",10) add(own,"Multiplier:SatiatedStack",8+i) end)
	test("Rage "..i,function(e,db,own)
		add(own,"RageRegen",1) add(own,"MaximumRage",30) add(own,"Multiplier:RageStack",i*14) add(own,"MinimumRage",i==1 and 22 or 0)
		if i==2 then add(own,"RageEffect",17,"OVERRIDE") flag(own,"Condition:RageSpellDamage","InherentRageLossIsPrevented") end
	end)
	test("elusive "..i,function(e,db,own,s,base)
		flag(own,"Elusive") own:NewMod("ElusiveEffect","MAX",21,"Skill:1") own:NewMod("ElusiveEffect","MAX",44,"Item:1") add(own,"ElusiveEffect",30,"INC")
		add(own,"BuffEffectOnSelf",20,"MORE") add(own,"NightbladeSupportedElusiveEffect",40,"INC") scaled(own)
		if i>1 then flag(base,"SupportedByNightblade") end
		if i==2 then add(own,"ElusiveEffectMinThreshold",25,"OVERRIDE") end
		if i==3 then add(own,"ElusiveEffect",60,"OVERRIDE") end
	end)
	test("wither "..i,function(e,db,own)
		add(own,"WitherEffectStack",6,"MAX") add(own,"WitherEffectStack",9,"MAX",when("CanWither"))
		if i>1 then add(own,"WitherPlayerEffectStack",3,"MAX") flag(own,"WitheredAddsChaosHitDamageTaken") end
		if i>2 then flag(own,"WitheredAddsFireHitDamageTaken") add(e.enemy.modDB,"WitheredStacksFromYou",7,"OVERRIDE") end
	end)
	test("mana burn "..i,function(e,db,own)
		e.configInput.multiplierManaBurnStacks=11 add(own,"EffectiveManaBurnStacks",3)
		if i>1 then add(own,"MaxManaBurnStacks",8) end
		if i>2 then flag(own,"Condition:WeepingWoundsInsteadOfManaBurn") end
	end)
	test("covered in frost "..i,function(e,db,own) add(own,"CoveredInFrostEffect",9*i) end)
	test("soul eater "..i,function(e,db,own)
		flag(own,"Condition:CanHaveSoulEater") add(own,"SoulEaterMax",45) if i>1 then add(own,"SoulEaterMax",33,"OVERRIDE") end
	end)
	test("blind "..i,function(e,db,own)
		flag(own,"Blind") add(own,"BlindEffect",40,"INC") add(own,"BlindEffect",60+i*30,"OVERRIDE")
		if i==2 then flag(own,"BlindEffectReversed") elseif i==3 then flag(own,"CannotBeBlinded") end
	end)
end
test("blind with full accuracy",function(e,db,own) flag(own,"Blind","IgnoreBlindHitChance") end)
test("bloodwell with a number",function(e,db,own)
	flag(own,"Bloodwell") e.itemModDB.multipliers.ManaFlask2MaxCharges=75 add(db,"BloodwellChargesConsumed",41,"OVERRIDE") add(own,"BloodwellChargesConsumed",9,"OVERRIDE")
end)
test("leech on full life",function(e,db,own) flag(own,"CanLeechLifeOnFullLife","GhostReaver") end)
test("many phantasms",function(e,db,own) flag(own,"Condition:PhantasmalMight") own.multipliers.BuffOnSelf=4 end)
for i=1,5 do
	test("armour broken "..i,function(e,db,own)
		flag(e.enemy.modDB,"Condition:ArmourFullyBroken") add(own,"FullyBrokenArmourEffect",30,"INC")
		flag(own,({"FullyBrokenArmourIncreasesAllDamageFromHits","ArmourBreakColdDamageTaken","ArmourBreakFireDamageTaken","ArmourBreakLightningDamageTaken"})[i])
	end)
	test("chilled player "..i,function(e,db,own)
		flag(own,"Chill") add(own,"EnemyChillMagnitude",25,"INC") add(own,"SelfChillEffect",-20,"INC") add(own,"SlowEffectOnSelf",-30,"INC")
		if i==1 then flag(own,"Condition:ChilledSelf") elseif i==2 then add(own,"ChillVal",37,"OVERRIDE") elseif i==3 then flag(own,"SelfChillEffectIsReversed")
		elseif i==4 then add(own,"ChillVal",37,"OVERRIDE") add(own,"ChillMax",23,"OVERRIDE") else add(own,"SelfChillEffect",-300,"INC") flag(own,"Freeze") end
	end)
end
-- The same for the enemy, who has a store of its own
for _,name in ipairs({"Onslaught","Fanaticism","Chill","Freeze","Blind","Fortified","Condition:CanGainRage","Adrenaline","Unravelling"}) do
	test(name.." of the enemy",function(e) flag(e.enemy.modDB,name) scaled(e.enemy.modDB) end)
end
for i,name in ipairs({"ActionSpeed","MovementSpeed","TemporalChainsActionSpeed"}) do
	test("slowed by "..name,function(e) add(e.enemy.modDB,name,-9,"INC") add(e.enemy.modDB,name,20,"INC") end)
	test("not slowed by "..name,function(e) add(e.enemy.modDB,name,-9,"INC") flag(e.enemy.modDB,"UnaffectedBySlows") end)
	test("faster by "..name,function(e) add(e.enemy.modDB,name,9,"INC") end)
end
run("elusive enemy",make(function(e) flag(e.enemy.modDB,"Elusive") e.closeRaises="mainSkill" e.closes='refused Raises("actor.mainSkill is nil")' end))
run("removable charges of the enemy",make(function(e)
	flag(e.enemy.modDB,"Condition:UsePowerCharges") add(e.enemy.modDB,"PowerChargesMax",3)
	e.closeRaises="mainSkill" e.closes='refused Raises("actor.mainSkill is nil")'
end))
test("charges of the enemy",function(e)
	local db=e.enemy.modDB
	for i,name in ipairs({"Power","Frenzy","Endurance"}) do add(db,name.."ChargesMax",2+i) add(db,name.."ChargesMin",2+i) flag(db,"Condition:Use"..name.."Charges") end
	add(db,"InspirationChargesMax",4)
end)

local kinds={"Power","Frenzy","Endurance"}
local others={Power="Absorption",Frenzy="Affliction",Endurance="Brutal"}
local function charges(e,own,s)
	for i,name in ipairs(kinds) do
		add(own,name.."ChargesMax",2+i) add(own,name.."ChargesMin",i) add(own,name.."ChargesDuration",10*i,"INC") flag(own,"Condition:Use"..name.."Charges")
	end
	add(own,"ChargeDuration",15) add(own,"ChargeDuration",5,"INC")
	for i,name in ipairs({"Siphoning","Challenger","Blitz","Inspiration","Blood","Spirit"}) do add(own,name.."ChargesMax",3+i) end
	add(own,"CrabBarriersMax",6)
	own:NewMod("Multiplier:ExtraConsumablePowerCharges","BASE",2,"Test",0,0,{type="SkillName",skillName="Main"})
	flag(own,"UseSiphoningCharges","UseChallengerCharges","UseBlitzCharges","UseGhostShrouds")
end
local function charged(label,fn) test(label,function(e,db,own,s) charges(e,own,s) if fn then fn(own,e) end end) end
charged("charges")
charged("charges below nothing",function(own) for _,name in ipairs(kinds) do add(own,name.."ChargesMax",-20) add(own,name.."ChargesMin",-20) end end)
for i,name in ipairs(kinds) do
	local other=others[name]
	charged(name.." overrides",function(own) add(own,name.."Charges",1,"OVERRIDE") add(own,name.."ChargesMax",9,"OVERRIDE") end)
	charged(name.." at least the maximum",function(own)
		flag(own,"Minimum"..name.."ChargesIsMaximum"..name.."Charges","Minimum"..name.."ChargesEqualsMinimum"..other.."Charges",
			"Maximum"..name.."ChargesEqualsMaximum"..other.."Charges")
	end)
	charged(name.." into "..other,function(own)
		flag(own,name.."ChargesConvertTo"..other.."Charges","Minimum"..name.."ChargesEqualsMinimum"..other.."Charges",
			"Maximum"..name.."ChargesEqualsMaximum"..other.."Charges")
		add(own,name.."Charges",i-1,"OVERRIDE")
	end)
	charged(name.." below nothing",function(own)
		add(own,name.."ChargesMax",-4,"OVERRIDE") flag(own,"Minimum"..name.."ChargesIsMaximum"..name.."Charges","Minimum"..name.."ChargesEqualsMinimum"..other.."Charges")
	end)
	charged(name.." at least more than the maximum",function(own) add(own,name.."ChargesMin",9) add(own,name.."Charges",1,"OVERRIDE") end)
	charged(name.." in parts",function(own) add(own,name.."Charges",i+0.5,"OVERRIDE") end)
	charged("all "..name,function(own) flag(own,"HaveMaximum"..name.."Charges") add(own,name.."Charges",1,"OVERRIDE") end)
end
for _,more in ipairs({0,50}) do
	charged("special overrides over "..more,function(own)
		for i,name in ipairs({"SiphoningCharges","ChallengerCharges","BlitzCharges","InspirationCharges","GhostShrouds","BloodCharges","SpiritCharges","CrabBarriers"}) do
			add(own,name,1+i%3+more,"OVERRIDE")
		end
	end)
end
for i,link in ipairs({"MaximumFrenzyChargesIsMaximumPowerCharges","MaximumEnduranceChargesIsMaximumFrenzyCharges"}) do
	for j,source in ipairs({"Tree:7","Tree:8","Item:1:Ring","Tree:7"}) do
		charged(link..j,function(own)
			own:NewMod(link,"FLAG",true,source)
			-- HasMod does not ask for the condition
			if j%2==0 then own:NewMod(i==1 and "FrenzyChargesMax" or "EnduranceChargesMax","OVERRIDE",8,"Tree:9",0,0,j==4 and when("Never") or nil) end
		end)
	end
end
run("linked charges without a source",make(function(e,db,own)
	own:AddMod({name="MaximumFrenzyChargesIsMaximumPowerCharges",type="FLAG",value=true,flags=0,keywordFlags=0})
	e.closeRaises="source" e.closes='refused Raises("flag without a source")'
end))

-- Decay
for i=1,7 do
	test("decay "..i,function(e,db,own,s,base)
		s.skillData.decayPerSecond=i~=4 and i~=6 and 10+i or nil
		s.skillData.decayRemovedPerSecond=i>1 and 30 or nil
		add(base,"DecayInflicted",20,"INC") add(base,"DecayInflicted",10,"MORE",{type="SkillName",skillName="Main"})
		if i>2 then local again=skill(e,"Main") again.skillData.decayPerSecond=25 again.skillData.decayRemovedPerSecond=9 end
		if i>4 then skill(e,"Second").skillData.decayPerSecond=40 end
		if i>5 then add(db,"DecayInflictedPerSecond",i) end
		if i==7 then flag(db,"EnemyAlwaysDecayed") end
	end)
end
test("no decay after some",nil,{after=true})
for i,own in ipairs({{0.5},{0.2,0.4},{-10,-20}}) do
	test("little decay "..i,function(e,db,mods,s) s.skillData.decayPerSecond,s.skillData.decayRemovedPerSecond=own[1],own[2] add(db,"DecayInflictedPerSecond",0.1) end)
end
test("decay of the second skill",function(e,db,own,s)
	s.skillData.decayPerSecond=10
	e.player.mainSkill=skill(e,"Second")
	e.player.mainSkill.skillData.decayPerSecond=40
end)
-- Decay of a stat set that is not selected, as Lua keeps it at the skill
for i,skillData in ipairs({{decayPerSecond=15,decayRemovedPerSecond=4},{decayRemovedPerSecond=50}}) do
	test("decay of another stat set "..i,function(e,db,own,s)
		s.activeEffect.grantedEffect.statSets={}
		s.activeEffect.level,s.activeEffect.quality=1,0
		s.decaySkillDataCache={level=1,quality=0,skillData=skillData}
		skill(e,"Second").skillData.decayPerSecond=40
	end)
end
test("always decayed",function(e,db) flag(db,"EnemyAlwaysDecayed") end)
test("removed decay",function(e,db,own,s) s.skillData.decayRemovedPerSecond=30 end)
test("decay of nothing",function(e,db) add(db,"DecayInflictedPerSecond",-5) end)

-- Chill and Shock
for _,name in ipairs({"Chill","Shock"}) do
	local magnitude="Enemy"..name.."Magnitude"
	for i=1,9 do
		test(name.." "..i,function(e,db,own,s,base)
			local enemy=e.enemyDB
			if i>1 then add(enemy,name.."Val",12+i) end
			if i==3 then db:NewMod(name.."Base","BASE",25,"Skill:4",ModFlag.Spell,0,when("Never",true)) add(db,name.."Base",25) end
			if i==4 then add(db,name.."Override",31) add(db,name.."Override",8) end
			if i==5 then add(db,name.."Minimum",11) add(db,name.."Minimum",12) add(db,name.."Base",19) end
			if i==6 then add(db,name.."Override",80) add(db,name.."Max",70,"OVERRIDE") end
			if i==7 then add(db,name.."Override",300) skill(e,"Second") add(base,name.."Max",25) end
			if i==8 then add(db,name.."Base",19) flag(db,name.."CanStack") add(enemy,"Multiplier:"..name.."Stacks",3) add(db,name.."StacksMax",2) end
			if i==9 then flag(db,name.."CanStack") add(enemy,"Multiplier:"..name.."Stacks",3) add(db,name.."StacksMax",5,"OVERRIDE") end
			add(base,magnitude,30,"INC") add(base,"AilmentMagnitude",15,"MORE") add(enemy,"Self"..name.."Magnitude",20,"INC") add(enemy,"AilmentMagnitude",10,"INC")
			add(enemy,"SlowEffectOnSelf",-25,"INC") add(enemy,"Multiplier:"..name.."Effect",i*4)
			if i%2==0 then flag(db,"ChecksHighestDamage","ChillEffectIncDamageTaken") end
			if i%3==0 then flag(base,"Cannot"..name) end
		end,nil,i%2==0 and "hit" or nil)
	end
	run(name.." for the second time",make(function(e)
		flag(e.enemyDB,"Condition:Already"..(name=="Chill" and "Chilled" or "Shocked"))
		e.closeRaises="compare" e.closes="refused NilArithmetic"
	end))
	run(name.." stacks with a breakdown",make(function(e,db)
		flag(db,name.."CanStack") e.buildBreakdown=true e.closes='refused Unsupported("stacks of an ailment with a breakdown")'
	end))
end
-- Both write damage taken. The order of `pairs` differs between processes here too.
for _,reversed in ipairs({false,true}) do
	test("order of chill and shock"..tostring(reversed),function(e,db)
		flag(db,"ChillEffectIncDamageTaken") add(e.enemyDB,"ChillVal",20) add(e.enemyDB,"ShockVal",20)
	end,{reversedAilments=reversed})
end
test("little chill",function(e,db)
	skill(e,"Second").skillData.supportBonechill=true
	add(e.enemyDB,"ChillVal",0.5)
end)
for i=1,3 do
	test("bonechill "..i,function(e,db)
		local s=skill(e,"Second",nil,i==2 and "ChillingArea" or nil)
		s.skillData.supportBonechill=i<3 or nil
		if i==1 then add(e.enemyDB,"ChillVal",9) end
	end)
end

test("consecrated ground of the enemy",function(e,db)
	flag(e.enemyDB,"Condition:OnConsecratedGround") add(e.enemyDB,"DamageTakenConsecratedGround",10,"INC") add(db,"ConsecratedGroundEffect",35,"INC")
end)
for i=1,3 do
	test("life of no ally "..i,function(e,db)
		add(db,"TakenFromSpectresBeforeYou",10) add(db,i>1 and "TakenFromCompanionBeforeYou" or "TakenFromCompanionBeforeYouFromDeflected",10)
		if i>2 then add(db,"TotalSpectreLife",50,"OVERRIDE") add(db,"TotalCompanionLife",50,"OVERRIDE") end
	end)
end
run("life of minions",make(function(e,db) add(db,"TakenFromSpectresBeforeYou",10) skill(e,"Second").minion={} end,{closes='refused Unsupported("life of minions")'}))
test("life of no ally without EHP",function(e,db) add(db,"TakenFromSpectresBeforeYou",10) end,{skipEHP=true})
for _,unscalable in ipairs({false,true}) do
	test("abyssal grants"..tostring(unscalable),function(e,db)
		flag(e.enemyDB,"AbyssalWasted") add(db,"AbyssalWastingEffect",37,"INC")
		for i,value in ipairs({12,-7.5,0.4}) do
			add(db,"AbyssalWastingAlsoGrants",{mod=mod("Damage","INC",value,"Abyss",0,0,when("Combat")),applyToEnemy=i>1,unscalable=unscalable},"LIST")
		end
	end)
end
for i,inc in ipairs({24,1000}) do
	test("rounded abyssal grant "..i,function(e,db)
		flag(e.enemyDB,"AbyssalWasted") add(db,"AbyssalWastingEffect",inc,"INC") add(db,"AbyssalWastingAlsoGrants",{mod=mod("Damage","INC",i==1 and 4 or 100,"Abyss")},"LIST")
	end)
end
test("grants without wasting",function(e,db) add(db,"AbyssalWastingAlsoGrants",{mod=mod("Damage","INC",5,"Abyss")},"LIST") end)
run("another abyssal grant",make(function(e) flag(e.enemyDB,"AbyssalWasted") end,{candidate=function(e)
	add(e.modDB,"AbyssalWastingAlsoGrants",{mod=mod("Damage","INC",5,"Abyss")},"LIST")
end,closes='refused Unsupported("unbound Abyssal Wasting")'}))
test("second weapon",function(e)
	e.weaponModList1=new("ModList"):ModList()
	for i,own in ipairs(mixed()) do e.weaponModList1:AddMod(own) end
end)
run("disabled weapons",make(function(e,db) flag(db,"DisableWeapons") e.classId=0 end,{closes='refused Unsupported("DisableWeapons")'}))
run("silver flask",make(function(e,db,own) flask(e,"Silver Flask") flag(own,"Onslaught") end,{closes='refused Unsupported("Onslaught from a Silver Flask")'}))
run("self-cast fanaticism",make(function(e,db,own,s) s.activeEffect.srcInstance.selfCast=true flag(own,"Fanaticism") end,
	{closes='refused Unsupported("Fanaticism of a self-cast skill")'}))
for i,own in ipairs({{},{7},{0},{7,"MinimumFortification"},{7,"FortificationStacks"},{7,"Fortified"},{30,"Fortified"},{0.5,"Fortified"}}) do
	for _,name in ipairs({"PartyMemberFortifyEqualToYours","PartyMemberMaximumEnduranceChargesEqualToYours"}) do
		test("party "..name..i,function(e,db,mods)
			local party=e.build.partyTab.actor
			flag(party.modDB,name) party.output.FortificationStacks,party.output.EnduranceChargesMax=own[1],own[1]
			add(mods,"MaximumFortification",20) add(mods,"EnduranceChargesMax",3)
			if i<6 then add(mods,"Multiplier:Fortification",i==3 and 0 or 1) end
			if own[2]=="Fortified" then flag(mods,own[2]) elseif own[2] then add(mods,own[2],4,i==5 and "OVERRIDE" or nil) end
			if i==4 then add(mods,"EnduranceChargesMax",5,"OVERRIDE") elseif i==5 then flag(mods,"MaximumEnduranceChargesIsMaximumFrenzyCharges") end
		end)
	end
end

-- What only one of the lists of a skill has. calcs.perform makes the full one before these rows.
local named={type="SkillName",skillName="Main"}
test("rows of the full list",function(e,db,own,s)
	s.skillData.decayPerSecond=10 flag(own,"Elusive") add(own,"NightbladeSupportedElusiveEffect",40,"INC") add(db,"ChillBase",17) add(db,"ShockMinimum",17)
end,{candidate=function(e)
	local list=e.player.mainSkill.skillModList
	flag(list,"Cruelty","SupportedByNightblade") add(list,"ChillMax",25) add(list,"ShockMax",25)
	for _,name in ipairs({"DecayInflicted","EnemyChillMagnitude","EnemyShockMagnitude"}) do add(list,name,30,"INC",named) end
end})
test("largest maximum of another skill",function(e,db)
	local _,base=skill(e,"Second")
	add(base,"ChillMax",25) add(base,"ShockMax",25) add(db,"ChillOverride",300) add(db,"ShockOverride",300)
end)
test("slow and bonechill",function(e,db,own,s)
	s.skillData.supportBonechill=true add(e.enemyDB,"ChillVal",20) add(e.enemyDB,"SlowEffectOnSelf",-25,"INC")
end)
test("self-cast fanaticism of the enemy",function(e,db,own,s) s.activeEffect.srcInstance.selfCast=true flag(e.enemy.modDB,"Fanaticism") end)
test("consecrated ground with more",function(e,db)
	flag(e.enemyDB,"Condition:OnConsecratedGround") add(e.enemyDB,"DamageTakenConsecratedGround",10,"INC") add(db,"ConsecratedGroundEffect",35,"MORE")
end)
test("life of no ally behind a condition",function(e,db) add(db,"TakenFromSpectresBeforeYou",10,nil,when("Never")) end)
test("abyssal wasting of a skill",function(e,db)
	-- 100 * 1.15 is a little less than 115
	add(e.enemyDB,"AbyssalWasted",true,"FLAG",named) add(db,"AbyssalWastingEffect",15,"INC")
	add(db,"AbyssalWastingAlsoGrants",{mod=mod("Damage","INC",100,"Abyss")},"LIST")
	add(db,"AbyssalWastingAlsoGrants",{mod=mod("Speed","INC",100,"Abyss")},"LIST",named)
end)
charged("linked by two flags",function(own)
	for _,source in ipairs({"Tree:7","Item:1:Ring"}) do own:NewMod("MaximumFrenzyChargesIsMaximumPowerCharges","FLAG",true,source) end
end)
charged("linked to less than nothing",function(own)
	flag(own,"MaximumFrenzyChargesIsMaximumPowerCharges") add(own,"PowerChargesMax",-4,"OVERRIDE")
end)

-- Every part reads what the one before it wrote. Actors have one store here, as in a build.
local function times(var) return {type="Multiplier",var=var} end
local function per(stat) return {type="PerStat",stat=stat} end
local function joined(label,fn)
	test(label,function(e,db,own,s)
		e.modDB,e.enemyDB=own,e.enemy.modDB
		fn(e,own,e.enemyDB,s)
	end)
end
joined("charges by the second weapon",function(e,db)
	e.weaponModList1=new("ModList"):ModList()
	add(e.weaponModList1,"PowerChargesMax",3)
end)
joined("misc by charges",function(e,db,enemy)
	for _,own in ipairs({db,enemy}) do
		add(own,"FrenzyChargesMax",3) flag(own,"Condition:UseFrenzyCharges") add(own,"CoveredInFrostEffect",1,nil,times("FrenzyCharge"))
	end
end)
joined("misc by its own results",function(e,db)
	flag(db,"Elusive","Condition:CanGainRage") add(db,"BuffEffectOnSelf",30,"INC",when("Elusive"))
	add(db,"EnemyModifier",{mod=mod("ColdDamageTaken","INC",12,"Late")},"LIST",when("Elusive"))
	add(db,"MaximumRage",30) add(db,"Multiplier:RageStack",14) add(db,"InherentRageLoss",2,"INC",per("Rage"))
	e.configInput.multiplierManaBurnStacks=11 add(db,"EffectiveManaBurnStacks",1,nil,times("ManaBurnStacks"))
end)
joined("life by decay and chill by life",function(e,db,enemy,s)
	s.skillData.decayPerSecond=10
	add(db,"Life",100) add(db,"Life",1,nil,per("DecayInflictedTotal")) add(db,"ChillBase",0.1,nil,per("Life"))
end)
joined("enemy by chill",function(e,db,enemy)
	add(db,"ChillBase",17) add(enemy,"FrenzyChargesMax",1,nil,times("ChillEffect"))
end)

plant("changed condition",make(),function(e) e.player.modDB.conditions.Unarmed=false end)
plant("changed output",make(),function(e) e.player.output.TotalAttr=1 end)
plant("missing output",make(),function(e) e.player.output.TotalAttr=nil end)
plant("new output",make(),function(e) e.player.output.Fresh=1 end)
plant("changed multiplier",make(),function(e) e.modDB.multipliers.AmmoTypes=1 end)
plant("changed bit",make(function(e,db,own) add(own,"Str",10) end),function(e) local m=e.player.modDB.mods.Life[1] m.value=m.value+2^-45 end)
plant("changed source",make(function(e,db,own) add(own,"Str",10) end),function(e) e.player.modDB.mods.Life[1].source="Other" end)
plant("new row",make(),function(e) add(e.enemyDB,"Life",1) end)
plant("changed order",make(function(e,db) flag(db,"MagebloodEquipped") add(db,"LegacyOfGranite",1) add(db,"LegacyOfBasalt",1) end),
	function(e) local m=e.modDB.mods.Armour m[1],m[2]=m[2],m[1] end)
plant("changed keystones",make(function(e,db) keystone(e,"First") add(db,"Keystone","First","LIST") end),function(e) e.keystonesAdded={} end)
plant("changed skill data",make(),function(e) e.player.mainSkill.skillData.triggered=true end)

-- Realistic mixtures
local slots={"Helmet","Gloves","Boots","Body Armour","Belt","Ring 1","Ring 2"}
local kinds={"One Hand Mace","Claw","Dagger","Bow","Spear","Wand","Two Hand Mace","Quarterstaff"}
local flagNames={"attack","spell","hit","totem","trap","mine","brand","hex","warcry","duration"}
local typeNames={"ChillingArea","NonHitChill","CrossbowAmmoSkill","Grenade","CreatesCompanion","Movement","Channel","Bear","Wolf","Wyvern"}
local skillNames={"Shock Ground","Infernal Cry","Reflection","Summon Skitterbots","Fireball","Slam","Curse","Totem"}
local dbFlags={"AlchemistsGenius","Condition:BannerPlanted","CryWolfMinimumPower","ConvertArmourESToLife","ConvertBodyArmourArmourEvasionToWard",
	"MagebloodEquipped","LifeFlaskEffectNotRemoved","ManaFlaskEffectNotRemoved","LifeFlaskAppliesToEnergyShield","CannotUseCharms",
	"StrengthSatisfiesMeleeWeaponsAndSkills","GemAttributeRequirementsSatisfiedByHighestAttribute","IgnoreMainHandStrRequirement"}
local ownFlags={"MassiveShrine","LesserBrutalShrine","Gigantic","CritAlwaysAltAilments","NeverCrit","InflictExposure","NoStrBonusToLife","DoubledInherentAttributeBonuses"}
local dbNumbers={"MaximumValour","Multiplier:ValourStacks","WarcryPower","CharmLimit","ActiveBrandLimit","Multiplier:ConfigActiveBrands",
	"Multiplier:HexDoomStack","LifeFlaskRecoveryAppliesToWard","GuardFromLifeFlaskRecovery","BodyArmourArmourEvasionToWardPercent",
	"LegacyOfGranite","LegacyOfBasalt","LegacyOfRuby","LegacyOfJade","LegacyOfStibnite"}
local dbIncs={"FlaskEffect","MagicUtilityFlaskEffect","FlaskDuration","FlaskRecoveryRate","FlaskLifeRecovery","FlaskManaRecoveryRate","CharmEffect",
	"MagicCharmEffect","LootRarity","LootRarityMagicEnemies","MagesLegacyEffect","GlobalItemAttributeRequirements","BuffEffectOnSelf"}
local conditions={"UsingFlask","UsingCharm","StrHigherThanInt","DexHigherThanStr","Unarmed","Surrounded","UsingMeleeWeapon"}
local function some(n,list,fn) for _,x in ipairs(list) do if chance(n) then fn(x) end end end
local function tags() if chance(3) then return {type="Condition",var=conditions[rand(#conditions)],neg=chance(4) or nil} end end
local function rows(n)
	local t={}
	for i=1,rand(n) do
		t[i]=mod(({"Life","Armour","Speed","CritChance","FireResist","Str","Dex"})[rand(7)],chance(3) and "INC" or "BASE",rand(300)/(chance(4) and 7 or 1),"Item:"..i,0,0,tags())
	end
	return t
end
seed=174839
for trial=1,300 do
	local e=state({mode_combat=not chance(6),mode_effective=not chance(5),mode_buffs=not chance(5),unknownSource=chance(3)})
	local db,own=e.modDB,e.player.modDB
	for i=1,rand(5) do
		local flags,types={},{}
		some(5,flagNames,function(x) flags[#flags+1]=x end) some(8,typeNames,function(x) types[#types+1]=x end)
		local s,base=skill(e,skillNames[rand(#skillNames)],table.concat(flags," "),table.concat(types," "))
		s.skillData.supportBonechill=chance(4) or nil
		s.skillData.triggeredOnDeath=chance(9) or nil
		for _,name in ipairs({"EnemyChillMagnitude","EnemyShockMagnitude"}) do base:NewMod(name,"INC",rand(40),"Skill:"..i) end
		add(base,"MaxDoom",rand(30)) add(base,"ActiveTotemLimit",rand(4)) add(base,"BrandsAttachedLimit",rand(3))
		add(base,"ShockedGroundEffect",rand(20)) add(base,"DoomEffect",rand(20),"MORE")
		if chance(6) then add(base,"FireExposureChance",rand(50)) end
	end
	some(4,dbFlags,function(x) flag(db,x) end) some(7,ownFlags,function(x) flag(own,x) end)
	some(2,dbNumbers,function(x) add(db,x,rand(5)) end) some(2,dbIncs,function(x) add(db,x,rand(60)-10,"INC",tags()) end)
	some(3,{"FlaskLifeRecovery","FlaskManaRecovery","FlaskLifeRecoveryLowLife"},function(x) add(db,x,rand(30),"MORE") end)
	for _,name in ipairs({"Str","Dex","Int","PresenceRadius","SurroundedRadius","Multiplier:enemyDistance"}) do
		add(own,name,rand(90)) add(own,name,rand(50)-10,"INC",tags())
	end
	if chance(3) then add(own,"PresenceArea",rand(80),"INC") end
	some(2,slots,function(slot)
		item(e,slot,{modList=rows(6),armourData=chance(2) and {EnergyShield=rand(80)-1,Armour=rand(90),Evasion=rand(90)} or nil})
		if chance(3) then add(db,"EffectOfBonusesFrom"..slot,rand(400)/8,"INC") end
	end)
	if chance(2) then weapon(e,1,kinds[rand(#kinds)]) if chance(3) then weapon(e,2,kinds[rand(3)]) end end
	if chance(2) then life(e,{rarity=chance(2) and "MAGIC" or "NORMAL",modList=chance(2) and rows(2) or {}},{instantPerc=rand(60),lifeBase=rand(900)}) end
	if chance(2) then mana(e,nil,{duration=rand(60)/10,manaBase=rand(500)}) end
	for i=1,rand(4)-1 do
		flask(e,({"Granite Flask","Jade Flask"})[rand(2)],{title="U"..rand(2),rarity=({"MAGIC","UNIQUE","NORMAL"})[rand(3)],
			buffModList=chance(4) and {} or rows(2),modList=rows(3)},{effectInc=rand(30)-1})
	end
	for i=1,rand(4)-1 do
		charm(e,({"Ruby Charm","Topaz Charm"})[rand(2)],{title="U"..rand(2),rarity=({"MAGIC","UNIQUE","NORMAL"})[rand(3)],
			buffModList=rows(2),modList=rows(2)},rand(30)-1)
	end
	if chance(3) then needs(e) end
	if chance(3) then keystone(e,"First",unpack(rows(4))) db:NewMod("Keystone","LIST","First",chance(2) and "Tree:5" or "Item:5") end
	if chance(4) then own:AddMod(nested(rows(1)[1])) end
	if chance(2) then
		e.candidate=function()
			some(8,dbFlags,function(x) if db.mods[x] then db.mods[x]=nil else flag(db,x) end end)
			some(8,ownFlags,function(x) if own.mods[x] then own.mods[x]=nil else flag(own,x) end end)
			some(9,dbNumbers,function(x) add(db,x,rand(4)) end)
			some(5,dbIncs,function(x) add(db,x,rand(50),"INC",tags()) end)
			some(5,slots,function(slot) add(db,"EffectOfBonusesFrom"..slot,rand(30),"INC") end)
			for _,name in ipairs({"Str","Dex","Int"}) do add(own,name,rand(40)) end
			if chance(5) and e.spec.tree.keystoneMap.First then db:NewMod("Keystone","LIST","First","Tree:6") end
		end
	end
	random("random "..trial,e)
end

-- Random rows for everything that the part after the buffs asks for, with tags that read what it
-- writes, so that a query in another place shows.
local reads={
	function(p) return {type="PerStat",stat=p({"PowerCharges","PowerChargesMax","FrenzyCharges","EnduranceChargesMin","TotalCharges","Rage","RageEffect","MaximumRage",
		"FortificationStacks","ElusiveEffectMod","DecayUptimeRatio","DecayInflictedTotal","Life","Mana","LowestOfMaximumLifeAndMaximumMana","MaximumChill","CurrentChill",
		"MaximumShock","CurrentShock","AbsorptionChargesMin","BrutalCharges","InherentRageLossDelay","CrabBarriers"}),div=p({1,3,10})} end,
	function(p) return {type="Multiplier",var=p({"BuffOnSelf","Rage","PowerCharge","RemovableTotalCharges","GhostShroud","Cruelty","RageEffect","SatiatedStack",
		"WitheredStack","ChillEffect","ShockEffect","ManaBurnStacks"}),limit=p({3,9,40})} end,
	function(p) return {type="Condition",var=p({"Fortified","Elusive","Leeching","LeechingLife","HerEmbrace","FullLife","CanWither","HaveMaximumRage","HaveMaximumFortification",
		"Combat","Chilled","Shocked"}),neg=p({true,false})} end,
	function(p) return {type="ActorCondition",actor="enemy",var=p({"Decayed","Chilled","Shocked","Slowed","AlreadyChilled","ArmourFullyBroken"})} end,
}
-- A flag takes conditions only: Lua cannot multiply true. Rows of conditions and multipliers
-- take no tag, because they could ask for themselves.
local function pick(list) return list[rand(#list)] end
local rare={DisableWeapons=true,YourFortifyEqualToParent=true,["Condition:AlreadyChilled"]=true,["Condition:AlreadyShocked"]=true,Keystone=true,
	AbyssalWastingAlsoGrants=true,ChillCanStack=true}
local only={Elusive=true,["Condition:UsePowerCharges"]=true,HaveMaximumPowerCharges=true,PowerChargesMin=true,Fortified=false}
seed=1757873317
for trial=1,300 do
	local e=state({mode_combat=not chance(9),skipEHP=chance(3) or nil})
	for i=1,rand(3) do
		local s,base=skill(e,skillNames[rand(3)+4],chance(2) and "hit" or "spell")
		if chance(3) then s.skillData.decayPerSecond=rand(40) end
		if chance(3) then s.skillData.decayRemovedPerSecond=rand(40) end
		if chance(4) then s.skillData.supportBonechill=true end
		some(9,asked,function(own) if own[2]~="FLAG" and own[2]~="MAX" then add(base,own[1],rand(60)-10,own[2]) end end)
		for _,name in ipairs({"Cruelty","SupportedByNightblade"}) do if chance(3) then flag(base,name) end end
	end
	if chance(4) then e.configInput.multiplierManaBurnStacks=rand(20) end
	if chance(3) then e.itemModDB.multipliers.ManaFlask2MaxCharges=rand(90) end
	for index,db in ipairs({e.modDB,e.player.modDB,e.enemyDB,e.enemy.modDB}) do
		some(index<3 and 4 or 9,asked,function(own)
			local name,kind=own[1],own[2]
			if rare[name] or index>2 and only[name] then return end
			local value=kind=="FLAG" and true or kind=="MORE" and rand(40)-15 or rand(50)-(chance(3) and 20 or 0)
			if chance(5) and kind~="FLAG" then value=value/7 end
			db:NewMod(name,kind,value,pick({"Tree:1","Item:2:Belt","Skill:3"}),0,0,chance(3) and not name:find(":") and reads[kind=="FLAG" and 2+rand(2) or rand(4)](pick) or nil)
		end)
	end
	random("closing "..trial,e)
end
refuse("charms in one slot","flasks or charms in the same slot",function(e) for _=1,2 do e.itemSlotIndex[charm(e,"Ruby Charm",{id=5})]=nil end end)
