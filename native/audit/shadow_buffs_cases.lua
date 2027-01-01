local rows=...
local mod=modLib.createMod
local function flat(x,source,flags,keywords,...)
	return mod("Damage","BASE",x,source or "Test",flags or 0,keywords or 0,...)
end
local function condition(var) return {type="Condition",var=var} end
local function list(v) return mod("Nested","LIST",v,"Test") end
rows("merge",{
	{1,false,{flat(5),flat(2,"First",1),flat(7,"Second",0,2),flat(6,"Tagged",0,0,condition("Combat"))}},
	{1,false,{flat(5,"Tie"),flat(8,"Winner",1),flat(3,"Down",0,2),flat(9,"Tag",0,0,condition("Other"))}},
	{1,false,{flat(1,"Again",0,0,condition("Combat")),flat(1,"Other",0,0,{type="SlotName",slotName="Boots"})}},
})
rows("list",{{1,false,{list({value=2}),list({value=3}),mod("Test","FLAG",true),mod("Test","FLAG",false)}}})
for i,scale in ipairs({1.57,-1.5,0,1.005,0.5}) do
	for _,nearest in ipairs({true,false}) do
		rows("scale "..i.." "..tostring(nearest),{{scale,nearest,{
			flat(-5),flat(5,"F",1),flat(5.77,"F",2),mod("CritChance","BASE",3),
			flat(7,"U",0,0,condition("Combat"),{type="GlobalEffect",unscalable=true}),
			list({mod=mod("Damage","BASE",-7)}),list({mod=mod("CritChance","BASE",9)}),
			list({keyOfScaledMod="amount",amount=3.331}),list({key="level",keyOfScaledMod="value",value=3.7}),
			list({other=5}),mod("Test","FLAG",true),
		}}})
	end
end
rows("non-numeric source",{{1,false,{flat(2),flat(true)}}},'refused Raises("non-numeric buff compared to number")')

rows("different kinds",{{1,false,{flat(5),mod("Damage","INC",8)}}})
rows("table source",{{1,false,{flat(5),flat({mod=flat(7)})}}},'refused Raises("non-numeric buff compared to number")')
rows("table target",{{1,false,{flat({mod=flat(7)}),flat(9)}}})
local pre=select(2,...)
local function state()
	local player={output={},modDB=new("ModDB"):ModDB(),activeSkillList={}}
	player.modDB.actor=player
	local enemy={output={},modDB=new("ModDB"):ModDB()}
	enemy.modDB.actor=enemy
	player.enemy=enemy
	local env={mode="MAIN",mode_buffs=true,mode_effective=true,player=player,enemy=enemy,enemyDB=enemy.modDB,
		modDB=new("ModDB"):ModDB(),partyMembers={Aura={},Curse={}},data={skills={}}}
	env.modDB.actor=player
	return env
end
local function skill(e,name,...)
	local flags={}
	local s={activeEffect={grantedEffect={id=name,name=name,modSource="Skill:"..name},statSet={skillFlags=flags},statSetCalcs={skillFlags={}}},
		skillData={},skillFlags=flags,skillCfg={skillName=name,skillCond={}},skillTypes={},skillModList=new("ModList"):ModList(e.modDB),
		buffList={},supportList={},socketGroup={gemList={}}}
	for _,k in ipairs({...}) do s.skillTypes[SkillType[k]]=true end
	table.insert(e.player.activeSkillList,s)
	e.player.mainSkill=e.player.mainSkill or s
	return s
end
local function add(db,name,value,kind,...)
	db:NewMod(name,kind or "BASE",value,"Test",0,0,...)
end
do
	local e=state()
	for i=1,3 do skill(e,"Mixed","Herald","Aura") end
	skill(e,"Aura","Aura")
	skill(e,"Enemy","Aura","AuraAffectsEnemies")
	skill(e,"Other","Aura").skillData.auraCannotAffectSelf=true
	local db=e.modDB
	db.multipliers.Herald=2
	add(db,"Condition:OnConsecratedGround",true,"FLAG")
	add(db,"ConsecratedGroundEffect",21,"INC")
	add(db,"ManaAppliesToShockEffect",true,"FLAG")
	add(db,"ImprovedManaAppliesToShockEffect",65,"MAX")
	add(db,"Mana",11,"INC",{type="Condition",var="Combat"})
	db.conditions.Combat=true
	add(db,"Mana",-12,"INC")
	add(db,"ManaRegenAppliesToRageRegen",true,"FLAG")
	add(db,"ManaRegen",7,"INC",{type="Condition",var="Combat"})
	pre("prelude",e)
end
for _,kind in ipairs({"Aura","Herald"}) do
	local e=state()
	skill(e,"Unnamed",kind).skillCfg.skillName=nil
	pre("missing "..kind,e,'refused Raises("nil '..kind..' name")')
end
for i=1,13 do
	local e=state()
	local s=skill(e,"Flames","GeneratesRemnants","Aura")
	s.buffList={{name="Existing"}}
	local db=s.skillModList
	add(db,"BreachFlameChaosGain",i==1 and 0 or 4.7)
	add(db,"Multiplier:PurpleFlamesCount",i==2 and 0 or 3)
	add(db,"RemnantEffect",i==3 and -100 or 17,"INC")
	if i==4 then add(db,"BreachFlameOnlyRed",true,"FLAG") end
	if i==5 then add(db,"BreachFlameOnlyBlue",true,"FLAG") end
	if i==6 then s.skillFlags.disable=true end
	if i==7 then e.mode_buffs=false end
	if i==8 then s.activeEffect.statSetCalcs.skillFlags.disable=true e.mode="CALCS" end
	if i>=9 then add(db,"BreachFlameEffectDoubled",true,"FLAG") end
	if i==10 then add(db,"RemnantsAffectAllies",true,"FLAG") end
	if i==11 then s.skillTypes[SkillType.GeneratesRemnants]=nil end
	if i==12 then e.mode="CALCS" end
	if i==13 then add(e.modDB,"ManaAppliesToShockEffect",true,"FLAG") add(e.modDB,"Mana",19,"INC") end
	pre("purple "..i,e)
end

local run=select(3,...)
local function effect(s,kind,name,mods)
	local b={type=kind,name=name or "Test Name",modList=mods or {flat(11),mod("Speed","INC",-5,"Test")}}
	table.insert(s.buffList,b)
	return b
end
local function flag(db,name) add(db,name,true,"FLAG") end
local function make(kind,fn)
	local e=state()
	local s=skill(e,"Active")
	local b=effect(s,kind)
	if fn then fn(e,s,b,s.skillModList,e.modDB,e.enemyDB) end
	return e
end
local function test(label,kind,fn,expected) run(label,make(kind,fn),expected) end
test("plain","Buff",function(e,s,b,mods,db)
	add(db,"BuffEffectOnPlayer",15,"INC") add(mods,"TestNameEffect",8,"INC")
	add(db,"Magnitude",30,"MORE")
	s.skillData.thisIsNotABuff=true
	effect(s,"Buff","Test Name",{flat(17)})
	effect(s,"Link")
end)
test("two conditions","Buff",function(e,s,b,mods,db,enemy)
	b.cond="Moving"
	effect(s,"Buff","Sleep").enemyCond="Sleeping"
	effect(s,"Buff","Other").applyNotPlayer=true
	b.activeSkillBuff=true
end)
test("later condition","Buff",function(e,s,b,mods,db,enemy)
	local other=skill(e,"Later")
	other.skillModList.parent=db
	local later=effect(other,"Buff","Later")
	later.cond="AffectedByTestName" later.activeSkillBuff=true
	add(other.skillModList,"BuffEffect",17,"INC",{type="Condition",var="AffectedByTestName"})
	effect(other,"Buff","Skipped").remnantsAffectAllies=true
end)
test("totem allowed","Buff",function(e,s,b)
	s.skillFlags.totem=true
	b.allowTotemBuff=true
	effect(s,"Buff","Failed")
end)
test("purple appended","Buff",function(e,s,b,mods)
	s.skillTypes[SkillType.GeneratesRemnants]=true
	add(mods,"BreachFlameChaosGain",5) add(mods,"Multiplier:PurpleFlamesCount",4)
end)
test("guard","Guard",function(e,s,b,mods,db)
	b.activeSkillBuff=true
	add(mods,"BuffEffectOnSelf",12,"INC") add(db,"BuffEffect",65,"INC")
	effect(s,"Guard") effect(s,"Guard","Vaal Guard") effect(s,"Guard","Last")
end)
local function cry(e,s,b,mods,db)
	b.name="General's Cry"
	b.modList={flat(11,"Cry",0,0,{type="GlobalEffect",effectType="Warcry",div=4,limit=15})}
	s.skillData.duration,s.skillData.cooldown=1.6,4
	add(db,"WarcryPower",15) add(db,"WarcryPower",40,"INC") add(db,"MinimumWarcryPower",7)
	add(mods,"WarcryPowerCap",13) add(mods,"WarcryPowerPer",6)
	add(mods,"GeneralEmpoweredAttacks",1) add(mods,"ExtraEmpoweredAttacks",3)
	add(mods,"ExtraEmpoweredAttacks",50,"MORE")
end
test("warcry","Warcry",function(e,s,b,mods,db)
	cry(e,s,b,mods,db)
	effect(s,"Warcry",b.name,b.modList)
	effect(s,"Warcry","Rallying Cry",{flat(5,"Y",0,0,{type="GlobalEffect",effectType="Warcry",div=2})})
end)
test("shared warcry","Warcry",function(e,s,b,mods,db)
	cry(e,s,b,mods,db)
	flag(db,"Condition:WarcryMaxHit")
	add(db,"WarcryPower",5,"OVERRIDE")
	local shared=b.modList[1]
	local other=skill(e,"Other")
	effect(other,"Buff","Sharing",{shared})
end)
test("no share","Warcry",function(e,s,b,mods,db) cry(e,s,b,mods,db) flag(mods,"CannotShareWarcryBuffs") end)
test("no gain","Warcry",function(e,s,b,mods,db) cry(e,s,b,mods,db) flag(db,"CannotGainWarcryBuffs") end)
test("missing warcry tag","Warcry",nil,'refused Raises("warcry modifier without first tag")')
local function aura(e,s,b,mods,db)
	b.name="Vaal Test Aura"
	s.skillTypes[SkillType.Aura]=true
	add(mods,"AuraEffect",28,"INC") add(mods,"BuffEffect",31,"MORE")
	add(mods,"SkillAuraEffectOnSelf",9,"INC") add(mods,"DebuffEffect",42,"INC")
	for _,v in ipairs({7,14}) do
		add(db,"ExtraAuraEffect",{mod=mod("Armour","BASE",v,"Armour")},"LIST")
		add(db,"ExtraAuraDebuffEffect",{mod=flat(v,"Debuff")},"LIST")
	end
end
test("aura fallback","Aura",aura)
test("extra aura of the skill","Aura",function(e,s,b,mods,db)
	aura(e,s,b,mods,db)
	add(mods,"ExtraAuraEffect",{mod=mod("Evasion","BASE",5)},"LIST")
	add(db,"ExtraAuraEffect",{mod=mod("Life","BASE",11)},"LIST",{type="Condition",var="BannerPlanted"})
	flag(mods,"Condition:BannerPlanted")
end)
-- The rows come from the list of the skill and from its parent
local function extra(text,fn)
	test("extra aura "..text,"Aura",function(e,s,b,mods,db) aura(e,s,b,mods,db) fn(mods,db) end)
end
local function life(value) return {mod=mod("Life","BASE",value)} end
extra("twice the same",function(mods,db)
	local same=life(11)
	add(mods,"ExtraAuraEffect",same,"LIST") add(db,"ExtraAuraEffect",same,"LIST")
end)
extra("of both in order",function(mods,db)
	add(mods,"ExtraAuraEffect",life(3),"LIST") add(db,"ExtraAuraEffect",life(11),"LIST")
	add(db,"ExtraAuraEffect",{mod=mod("Evasion","INC",4)},"LIST") add(mods,"ExtraAuraEffect",{mod=mod("Evasion","INC",9)},"LIST")
end)
extra("by skill name",function(mods,db)
	add(mods,"ExtraAuraEffect",life(3),"LIST",{type="SkillName",skillName="Nobody"})
	add(mods,"ExtraAuraEffect",{mod=mod("Evasion","INC",9)},"LIST",{type="SkillName",skillName="Active"})
end)
extra("behind a flag of the skill",function(mods,db)
	add(mods,"ExtraAuraDebuffEffect",life(3),"LIST")
	add(db,"ExtraAuraEffect",life(3),"LIST",{type="Condition",var="BannerPlanted",neg=true}) flag(mods,"Condition:BannerPlanted")
end)
extra("behind a condition of the skill",function(mods,db)
	mods.conditions.BannerPlanted=true add(db,"ExtraAuraEffect",life(3),"LIST",{type="Condition",var="BannerPlanted"})
end)
test("aura and debuff","Aura",function(e,s,b,mods,db)
	aura(e,s,b,mods,db)
	effect(s,"AuraDebuff","Debuff")
end)
test("totem aura","Aura",function(e,s,b,mods,db)
	aura(e,s,b,mods,db) s.skillFlags.totem=true s.skillData.auraCannotAffectSelf=true
	b.modList={mod("EnergyShield","BASE",9),mod("Evasion","INC",3.17),mod("ColdResistMax","BASE",1),flat(2),
		mod("FireResist","LIST",{mod=flat(7)})}
end)
test("self only","AuraDebuff",function(e,s,b,mods,db) flag(db,"SelfAurasOnlyAffectYou") end)
test("debuff","Debuff",function(e,s,b,mods)
	b.stackVar="Hits" b.stackLimitVar="MaxHits"
	add(mods,"Multiplier:Hits",8) add(mods,"Multiplier:MaxHits",3)
	add(mods,"Magnitude",8,"INC") add(mods,"TestNameMagnitude",51,"MORE")
	add(mods,"DebuffEffect",9,"INC")
	effect(s,"Buff","Next").enemyCond="AffectedByTestName"
end)
test("fixed debuff","Debuff",function(e,s,b,mods)
	b.stackVar="Hits" b.stackLimit=4 add(mods,"Multiplier:Hits",7)
end)
test("skill stacks","Debuff",function(e,s) s.skillData.stackCount=3 end)
test("curse","Curse",function(e,s,b,mods,db,enemy)
	b.name="Temporal Chains"
	s.socketGroup={slot="Ring 2",source="Test",gemList={{},{gemData={name=b.name}}}}
	add(mods,"CurseEffect",21,"INC") add(enemy,"CurseEffectOnSelf",-17,"MORE")
	add(db,"BuffEffectOnSelf",18,"INC")
	effect(s,"CurseBuff","Despair")
end)
test("aura curse","Curse",function(e,s,b,mods,db)
	s.skillTypes[SkillType.Aura]=true add(mods,"AuraEffect",33,"INC")
	flag(db,"SelfAurasOnlyAffectYou")
end)
test("mark","Curse",function(e,s,b,mods,db,enemy)
	s.skillTypes[SkillType.Mark]=true flag(enemy,"Hexproof") e.mode_effective=false
end)
test("hexproof","Curse",function(e,s,b,mods,db,enemy) flag(enemy,"Hexproof") end)
test("other effects","Link",function(e,s,b,mods,db,enemy)
	flag(mods,"Condition:CanWither") flag(mods,"ApplyCriticalWeakness") flag(mods,"CanParry")
	add(db,"WitherEffect",37,"INC")
	s.skillTypes[SkillType.Attack]=true flag(enemy,"Condition:Ignited")
	s.supportList={{grantedEffect={name="Combustion"}}} add(mods,"CombustionFireResist",-15)
end)
test("ray","Buff",function(e,s)
	s.activeEffect.grantedEffect.name="Scorching Ray" s.skillPart=2
end)
test("minion skills without buffs","Buff",function(e,s) s.minion={activeSkillList={{buffList={}}}} end)
test("limited stages","Buff",function(e,s)
	s.activeEffect.grantedEffect.name="Blight" s.skillPart=2
	e.build={partyTab={},skillsTab={socketGroupList={}}}
	e.limitedSkills={[cacheSkillUUID(s,e)]=true}
end)
test("inactive","Aura",function(e,s,b) e.mode_buffs=false e.mode_effective=false end)

local function caster(e,name,kind,tag)
	local s=skill(e,name)
	if tag then s.skillTypes[SkillType[tag]]=true end
	effect(s,kind or "Curse",name,{flat(20,name)})
	return s
end
do
	local e=state()
	add(e.modDB,"EnemyCurseLimit",2) add(e.modDB,"EnemyMarkLimit",1)
	for _,name in ipairs({"Enfeeble","Temporal Chains","Frostbite","Frostbite","Despair","Conductivity"}) do caster(e,name) end
	caster(e,"Sniper's Mark","Curse","Mark")
	caster(e,"Poacher's Mark","CurseBuff","Mark")
	local s=caster(e,"Despair","CurseBuff")
	s.socketGroup={slot="Weapon 1 Swap",gemList={}}
	run("priorities",e)
end
do
	local e=state()
	local db=e.modDB
	flag(db,"CurseLimitIsMaximumPowerCharges")
	e.player.output.PowerChargesMax=1
	caster(e,"Despair")
	caster(e,"Temporal Chains").skillData.ignoreCurseLimit=true
	local s=caster(e,"Despair","CurseBuff","Aura")
	flag(s.skillModList,"CursesIgnoreCurseLimit")
	s=caster(e,"Temporal Chains","CurseBuff")
	s.skillData.ignoreCurseLimit=true
	s.socketGroup.slot="Gloves"
	run("ignored limit",e)
end
do
	local e=state()
	flag(e.modDB,"SocketedCursesAdditionalLimit")
	add(e.modDB,"SocketedCursesHexLimitValue",2)
	for _,name in ipairs({"Temporal Chains","Despair","Flammability","Despair"}) do caster(e,name) end
	e.player.activeSkillList[4].socketGroup.slot="Helmet"
	run("socket limit",e)
end
test("molten","Guard",function(e,s,b)
	effect(s,"Guard","Vaal Grace")
	effect(s,"Guard","Vaal Molten Shell")
	effect(s,"Guard","After")
end)
test("impale replace","Link",function(e,s,b,mods,db,enemy)
	add(db,"ImpaleStacksMax",4) add(db,"ImpaleAdditionalDurationChance",35)
	enemy:NewMod("Multiplier:ImpaleStacks","BASE",11,"Config")
end)
test("impale keep","Link",function(e,s,b,mods,db,enemy)
	add(db,"ImpaleStacksMax",10)
	add(enemy,"Multiplier:ImpaleStacks",3)
end)
test("extra aura","Link",function(e,s,b,mods,db)
	s.skillFlags.totem=true
	add(db,"AuraEffectOnSelf",12,"INC") add(db,"BuffEffectOnSelf",47,"MORE")
	add(db,"ExtraAura",{mod=flat(13)},"LIST")
	add(db,"ExtraAura",{mod=mod("Condition:OnFire","FLAG",true),onlyAllies=true},"LIST")
	add(db,"ExtraAura",{mod=mod("Speed","INC",14),notBuff=true},"LIST")
end)
test("extra curse","Link",function(e,s,b,mods,db)
	add(db,"ExtraCurse",{skillId="Missing"},"LIST")
end,'refused Unsupported("ExtraCurse requires mergeSkillInstanceMods")')
test("missing affected","Link",function(e,s,b,mods,db)
	add(db,"AffectedByAuraMod",{mod=flat(19)},"LIST")
end,'refused Raises("affectedByAura is nil")')
do
	local e=make("Link")
	affectedByAura={[e.player]=true,[e.enemy]=true}
	add(e.modDB,"AffectedByAuraMod",{mod=flat(19)},"LIST")
	run("affected actors",e)
	affectedByAura=nil
end

test("calcs aura","Aura",function(e,s,b,mods,db)
	e.mode="CALCS" e.mode_combat=true
	s.activeEffect.statSetCalcs.skillFlags.totem=true
	add(db,"ExtraAura",{mod=flat(13)},"LIST")
	effect(s,"Aura")
end)
test("payload fields","Buff",function(e,s,b,mods,db)
	add(db,"BuffEffect",25,"INC")
	b.modList={list({keyOfScaledMod="amount",amount=6,value=5}),list({keyOfScaledMod="value",value=3}),
		list({mod=flat(8,"Nested",1,2,condition("Combat"))})}
end)
test("wither minion source","Buff",function(e,s,b,mods,db)
	s.minion={} flag(mods,"Condition:CanWither") add(db,"WitherEffect",40,"INC")
end)
test("disabled Spectre","Buff",function(e,s)
	s.activeEffect.grantedEffect.id="SummonSpectre_1" s.skillFlags.disable=true
end)
test("zero stack","Debuff",function(e,s,b) b.stackVar="Hits" end)
test("ignore hexproof","Curse",function(e,s,b,mods,db,enemy)
	s.skillData.ignoreHexproof=true
	s.skillTypes[SkillType.Triggered]=true
	flag(enemy,"Hexproof") add(db,"EnemyCurseLimit",1)
end)
test("ignore hexproof flag","CurseBuff",function(e,s,b,mods,db,enemy)
	flag(enemy,"Hexproof") flag(db,"CursesIgnoreHexproof")
	add(db,"CursesIgnoreCurseLimit",true,"FLAG",{type="SkillName",skillName="Active"})
	add(db,"BuffEffectOnSelf",42,"MORE")
end)
test("socket cap","Curse",function(e,s,b)
	for i=1,9 do table.insert(s.socketGroup.gemList,{}) end
	table.insert(s.socketGroup.gemList,{gemData={name=b.name}})
end)
test("blocked totem","Aura",function(e,s,b,mods,db)
	s.skillFlags.totem=true flag(db,"SelfAuraSkillsCannotAffectAllies")
end)
test("blocked allies","Aura",function(e,s,b,mods,db)
	s.skillFlags.totem=true flag(db,"SelfAurasCannotAffectAllies")
	add(db,"ExtraAura",{mod=flat(13)},"LIST")
end)
test("warcry opt out","Warcry",function(e,s,b,mods,db)
	cry(e,s,b,mods,db) b.applyNotPlayer=true
end)
do
	local e=make("Warcry",cry)
	local b=e.player.mainSkill.buffList[1]
	local shared=b.modList[1]
	effect(skill(e,"Read"),"Buff","Shared",{shared})
	run("warcry first pass",e)
	assert(shared[1].warcryPowerBonus==3)
	flag(e.player.mainSkill.skillModList,"CannotShareWarcryBuffs")
	run("warcry same object second pass",e)
	assert(e.buffs.Shared[1]==shared and shared[1].warcryPowerBonus==3)
end

test("mana default","Buff",function(e,s,b,mods,db)
	flag(db,"ManaAppliesToShockEffect") add(db,"Mana",200,"INC")
end)
test("extra aura integer boundary","Link",function(e,s,b,mods,db)
	add(db,"AuraEffectOnSelf",25,"INC")
	add(db,"ExtraAura",{mod=flat(400)},"LIST")
end)
test("blocked combustion","Link",function(e,s,b,mods,db,enemy)
	s.skillTypes[SkillType.Damage]=true flag(enemy,"Condition:Ignited")
	s.supportList={{grantedEffect={name="Combustion"}}}
	flag(mods,"CannotIgnite")
end)
test("wither boundary","Link",function(e,s,b,mods,db)
	flag(mods,"Condition:CanWither") add(db,"WitherEffect",20,"INC")
end)
test("active cfg","Buff",function(e,s,b,mods)
	b.activeSkillBuff=true
	add(mods,"BuffEffect",40,"INC",{type="SkillName",skillName="Active"})
end)
test("curse scales","Curse",function(e,s,b,mods,db,enemy)
	s.skillTypes[SkillType.Aura]=true
	add(mods,"CurseEffect",60,"MORE") add(mods,"AuraEffect",70,"INC")
	add(enemy,"CurseEffectOnSelf",55,"INC")
end)
test("minimum power","Warcry",function(e,s,b,mods,db)
	cry(e,s,b,mods,db)
	add(db,"WarcryPower",-15)
	effect(s,"Warcry","No Div",{flat(9,"Tag",0,0,{type="GlobalEffect",effectType="Warcry"})})
end)
test("power rounding","Warcry",function(e,s,b,mods,db)
	cry(e,s,b,mods,db)
	add(db,"WarcryPower",-5) add(db,"WarcryPower",10,"INC")
	b.modList[1][1].div=1
end)
test("fractional base empowers","Warcry",function(e,s,b,mods,db)
	cry(e,s,b,mods,db)
	add(db,"WarcryPower",0,"OVERRIDE") add(mods,"GeneralEmpoweredAttacks",-0.5)
end)
test("debuff integer boundary","Debuff",function(e,s,b,mods)
	add(mods,"DebuffEffect",20,"INC") b.modList={flat(100)}
end)
test("fractional stack","Debuff",function(e,s) s.skillData.stackCount=0.5 end)
test("blocked fallback","Aura",function(e,s,b,mods,db)
	aura(e,s,b,mods,db) flag(db,"SelfAurasOnlyAffectYou")
end)
test("aura on self","Aura",function(e,s,b,mods)
	add(mods,"AuraEffectOnSelf",62,"INC")
end)
test("totem unit scale","Aura",function(e,s,b)
	s.skillFlags.totem=true
	b.modList={mod("Armour","INC",20)}
end)
test("totem clamp","Aura",function(e,s,b,mods)
	s.skillFlags.totem=true add(mods,"AuraEffect",-130,"INC")
	b.modList={mod("Armour","INC",20)}
end)
test("totem scale 1.75","Aura",function(e,s,b,mods)
	s.skillFlags.totem=true add(mods,"AuraEffect",75,"INC")
	b.modList={mod("Armour","INC",20)}
end)
test("buff more","Buff",function(e,s,b,mods,db) add(db,"BuffEffect",35,"MORE") end)

-- These modifiers are outside the evaluated branch. Reading through a
-- shortcut would try to sum a table or evaluate an unbound actor tag.
for _,key in ipairs({"BreachFlameChaosGain","Multiplier:PurpleFlamesCount"}) do
	local e=state()
	local s=skill(e,"Flames","GeneratesRemnants")
	if key~="BreachFlameChaosGain" then add(s.skillModList,"BreachFlameChaosGain",5)
	else add(s.skillModList,"Multiplier:PurpleFlamesCount",4) end
	add(s.skillModList,key,0)
	add(s.skillModList,"RemnantEffect",{value=3},"INC")
	pre("short circuit "..key,e)
end
test("unrelated flag","Aura",function(e,s,b,mods,db)
	add(db,"Life",true,"FLAG",{type="ActorCondition",actor=3,var="Combat"})
end)
test("totem condition prefix","Aura",function(e,s,b)
	s.skillFlags.totem=true
	b.modList={mod("Condition:ColdResist","FLAG",true)}
end)
local reject=select(4,...)
reject(make("Aura",function(e,s,b)
	s.skillFlags.totem=true b.modList={mod("Armour","INC",20)}
end),"missing totem modifier name")
reject(make("Aura",function(e,s,b,mods)
	s.skillFlags.totem=true add(mods,"AuraEffect",50,"INC")
	b.modList={mod("Armour","LIST",{mod=flat(true)})}
end),"non-numeric nested totem modifier")
reject(make("Aura",function(e,s,b,mods,db)
	for i=1,2 do add(db,"ExtraAuraEffect",{mod=list({mod=flat(i)})},"LIST") end
end),"adding table aura modifiers","Raises")
for _,name in ipairs({"Blight","Blight of Contagion","Blight of Atrophy","Earthquake of Amplification","Penance Brand of Dissipation"}) do
	local e=state()
	skill(e,name).skillPart=2
	reject(e,"cached skill stages")
end
reject(make("Buff",function(e,s) s.activeEffect.grantedEffect.id="SummonSpectre_X" end),"active Spectre buffs")
reject(make("Buff",function(e,s) s.minion={activeSkillList={{buffList={}},{buffList={{}}}}} end),"minion skill buffs")
reject(make("Buff",function(e) e.minion={} end),"buffs with env.minion")
reject(make("Buff",function(e) e.build={partyTab={enableExportBuffs=true}} end),"party buff export")

-- States of the independent review
do
	local ran=0
	local function mine(label,e,expected) ran=ran+1 run("own "..label,e,expected) end
	local function mk(label,kind,fn,expected) mine(label,make(kind,fn),expected) end
	local function only(name) return {type="SkillName",skillName=name} end
	mk("impale equal","Link",function(e,s,b,mods,db,enemy) add(db,"ImpaleStacksMax",4) add(enemy,"Multiplier:ImpaleStacks",4) end)
	mk("aura second curse","Aura",function(e,s,b,mods,db)
		s.skillTypes[SkillType.Aura]=true flag(db,"SelfAurasOnlyAffectYou") add(db,"EnemyCurseLimit",2)
		effect(s,"Curse","Despair") caster(e,"Enfeeble")
	end)
	mk("ignite cfg","Link",function(e,s,b,mods,db,enemy)
		s.skillTypes[SkillType.Damage]=true flag(enemy,"Condition:Ignited")
		s.supportList={{grantedEffect={name="Combustion"}}} add(mods,"CannotIgnite",true,"FLAG",only("Active"))
	end)
	mk("enemy cond","Buff",function(e,s,b,mods,db,enemy)
		b.enemyCond="Sleeping" db.conditions.Sleeping=true
		effect(s,"Buff","Awake").enemyCond="Awake" enemy.conditions.Awake=true
	end)
	do
		local e=state() local s=skill(e,"Early")
		local tag={type="GlobalEffect",effectType="Warcry",div=4,limit=15,warcryPowerBonus=9}
		local shared=flat(11,"Cry",0,0,tag)
		effect(s,"Buff","Sharing",{shared}) effect(s,"Buff","Scaled",{shared,flat(3,"Cry",0,0,copyTable(tag,true))}).activeSkillBuff=true
		add(s.skillModList,"BuffEffect",25,"INC")
		local w=skill(e,"Cry") local b=effect(w,"Warcry") cry(e,w,b,w.skillModList,e.modDB) b.modList={shared}
		local w2=skill(e,"Cry2") local b2=effect(w2,"Warcry") cry(e,w2,b2,w2.skillModList,e.modDB) b2.name="Second Cry"
		b2.modList={flat(8,"Cry",0,0,tag)} tag.limit=nil
		effect(w2,"Buff","Sharing",{shared,flat(4,"Cry",0,0,{type="GlobalEffect",effectType="Warcry",div=4,limit=15,warcryPowerBonus=5})})
		mine("shared early",e)
	end
	do
		local e=state() add(e.modDB,"EnemyCurseLimit",1) add(e.modDB,"SocketedCursesHexLimitValue",1)
		add(e.modDB,"SocketedCursesAdditionalLimit",true,"FLAG",only("Despair"))
		caster(e,"Despair") local s=caster(e,"Enfeeble") add(s.skillModList,"CursesIgnoreCurseLimit",true,"FLAG",only("Enfeeble"))
		caster(e,"Frostbite")
		mine("curse cfg",e)
	end
	do
		local e=state() skill(e,"Main")
		local s=skill(e,"Cry") local b=effect(s,"Warcry") cry(e,s,b,s.skillModList,e.modDB)
		add(s.skillModList,"GeneralEmpoweredAttacks",5,"BASE",only("Main")) add(s.skillModList,"GeneralEmpoweredAttacks",11,"BASE",only("Cry"))
		mine("empower main cfg",e)
	end
	do
		local e=state() local s=skill(e,"A") local b=effect(s,"Aura") aura(e,s,b,s.skillModList,e.modDB)
		add(e.modDB,"ExtraAuraEffect",{mod=mod("Evasion","BASE",5)},"LIST",only("B"))
		add(e.modDB,"ExtraAuraDebuffEffect",{mod=mod("Evasion","BASE",5)},"LIST",only("B"))
		effect(s,"Debuff","After") effect(skill(e,"B"),"Debuff","After B") effect(skill(e,"H","Herald"),"Buff","Herald")
		effect(e.player.activeSkillList[2],"AuraDebuff","Aura B")
		mine("extras leftover",e)
	end
	mk("guard effect","Guard",function(e,s,b,mods) add(mods,"TestNameEffect",50,"INC") end)
	mk("guard same buff name","Guard",function(e,s,b,mods) effect(s,"Buff","Test Name",{flat(50),flat(4,"Z",1)}) effect(s,"Guard","Vaal Molten Shell") s.skillData.thisIsNotABuff=true end)
	mk("guard same buff name 2","Guard",function(e,s,b,mods) effect(s,"Buff","Test Name",{flat(5),flat(4,"Z",1)}) s.skillData.thisIsNotABuff=true end)
	mk("nil flags","Buff",function(e,s,b) local a=flat(9,"N") a.flags=nil b.modList={flat(3),a} effect(s,"Buff",b.name,{flat(6),a}) end)
	do
		local e=state() add(e.modDB,"EnemyCurseLimit",1.5) add(e.modDB,"EnemyMarkLimit",0.5)
		for _,n in ipairs({"Enfeeble","Despair","Temporal Chains","Conductivity"}) do caster(e,n) end caster(e,"Sniper's Mark","Curse","Mark")
		mine("fractional limits",e)
		e=state() flag(e.modDB,"CurseLimitIsMaximumPowerCharges") add(e.modDB,"EnemyCurseLimit",1)
		caster(e,"Despair") caster(e,"Enfeeble") mine("no power charges max",e)
		e=state() flag(e.modDB,"CurseLimitIsMaximumPowerCharges") e.player.output.PowerChargesMax=0 caster(e,"Despair")
		flag(e.modDB,"SocketedCursesAdditionalLimit") caster(e,"Enfeeble") mine("socket limit zero",e)
	end
	do
		local e=state() local a,b=skill(e,"A"),skill(e,"B") a.skillData.thisIsNotABuff=true effect(a,"Buff","Same") effect(b,"Buff","Same") e.modDB.multipliers.BuffOnSelf=3
		mine("not buff twice",e)
	end
	mk("buff grants extra aura","Buff",function(e,s,b) b.modList={mod("ExtraAura","LIST",{mod=flat(13)},"Test")} end,'refused Unsupported("missing buff payload row")')
	mk("scaled buff grants extra aura","Buff",function(e,s,b,mods,db) add(db,"BuffEffect",30,"INC") b.modList={mod("ExtraAura","LIST",{mod=flat(13)},"Test")} end,'refused Unsupported("unbound buff list payload")')
	mk("buff raises limit","Buff",function(e,s,b,mods,db) b.modList={mod("ImpaleStacksMax","BASE",3),mod("BuffEffectOnSelf","INC",40),mod("SelfAurasCannotAffectAllies","FLAG",true)}
		s.skillFlags.totem=true b.allowTotemBuff=true add(db,"ExtraAura",{mod=flat(13)},"LIST") add(db,"ExtraAura",{mod=mod("Condition:OnFire","FLAG",true)},"LIST") end)
	mk("curse grants player","CurseBuff",function(e,s,b,mods,db) b.name="Despair" add(db,"EnemyCurseLimit",1) b.modList={mod("ImpaleStacksMax","BASE",3),mod("ExtraAura","LIST",{mod=flat(1)},"T")} s.skillData.stackCount=2 end,'refused Unsupported("missing buff payload row")')
	mk("no mods","Buff",function(e,s,b) b.modList={} effect(s,"Debuff","Empty",{}) effect(s,"Guard","None",{}) effect(s,"Curse","Zero",{}) end)
	mk("nan power","Warcry",function(e,s,b,mods,db) cry(e,s,b,mods,db) mods:ReplaceMod("WarcryPowerPer","BASE",0,"Test",0,0) end)
	mk("zero cooldown","Warcry",function(e,s,b,mods,db) cry(e,s,b,mods,db) s.skillData.cooldown=nil end)
	mk("zero both","Warcry",function(e,s,b,mods,db) cry(e,s,b,mods,db) s.skillData.cooldown=nil s.skillData.duration=nil end)
end

-- The order that the unchanged state had, used on a candidate with one condition more
local candidate=select(5,...)
local changed='refused Unsupported("changed buff key insertion order")'
for _,kind in ipairs({"Buff","Debuff"}) do
	local function build(fn)
		return function()
			local e=state()
			for _,name in ipairs({"First","Second","Third"}) do
				local s=skill(e,name)
				s.skillModList.parent=e.modDB
				fn(e,effect(s,kind,name),name)
			end
			return e
		end
	end
	candidate("same keys "..kind,build(function(e,b,name)
		if name=="First" then for _,k in ipairs({"BuffEffectOnSelf","DebuffEffect"}) do add(e.modDB,k,30,"INC",condition("Changed")) end end
	end),"Changed")
	for _,name in ipairs({"First","Third"}) do
		candidate("new key "..kind..name,build(function(e,b,n) if n==name then b.cond="Changed" end end),"Changed",changed)
	end
end
run("extra aura without a totem name",make("Buff",function(e,s,b,mods,db) s.skillFlags.totem=true
	add(db,"ExtraAura",{mod=mod("Armour","BASE",5)},"LIST") end),'refused Unsupported("missing totem modifier name")',"totemWord")
for _,kind in ipairs({"Buff","Guard"}) do reject(make(kind),"text without a symbol") end

-- What party members give, in tables like those of PartyTab.lua
local function given(e,kind,name,effect,mods,mark)
	local to=e.partyMembers
	if kind=="Warcry" or kind=="Link" or kind=="Curse" then to[kind]=to[kind] or {} to=to[kind] else to=to.Aura end
	to[kind]=to[kind] or {} to=to[kind]
	if name:sub(1,4)=="Vaal" then to.Vaal=to.Vaal or {} to=to.Vaal end
	to[name]={effectMult=effect,isMark=mark,modList=mods or {flat(7,name),mod("Speed","INC",3.3,name)}}
end
local function power(x,bonus)
	return flat(x,"Cry",0,0,{type="GlobalEffect",effectType="Warcry",div="4",limit="15",warcryPowerBonus=bonus})
end
test("party","Buff",function(e,s,b,mods,db,enemy)
	add(db,"BuffEffectOnSelf",11,"INC") add(db,"AuraEffectOnSelf",23,"MORE") add(enemy,"CurseEffectOnSelf",-31,"MORE")
	add(db,"EnemyCurseLimit",1) add(db,"EnemyMarkLimit",1)
	for _,kind in ipairs({"otherEffects","Aura","AuraDebuff","Warcry","Link","Curse","extraAura"}) do
		given(e,kind,"Test Name",kind=="otherEffects" and "130" or 130,kind=="Warcry" and {power(9,"3"),power(2)} or nil)
		given(e,kind,"Other "..kind,60,kind=="Warcry" and {power(5)} or nil)
	end
	given(e,"Curse","Some Mark",70,nil,true)
	for _,kind in ipairs({"Aura","AuraDebuff"}) do given(e,kind,"Vaal Test Name",80) given(e,kind,"Vaal Haste",100) end
end)
test("party without effects","Buff",function(e) given(e,"Warcry","Test Cry",nil,{power(9,"2")}) given(e,"Link","Test Link") end)
test("party buff without tags","Buff",function(e) given(e,"Warcry","Test Cry",100,{}) given(e,"Aura","None",100,{}) end)
for _,own in ipairs({"Aura","AuraDebuff"}) do
	for i,effect in ipairs({40,100,125,160}) do
		for _,name in ipairs({"SelfAurasOnlyAffectYou","AlliesAurasCannotAffectSelf","Other"}) do
			test("party "..own..i..name,own,function(e,s,b,mods,db)
				add(mods,"AuraEffect",25,"INC") flag(db,name) given(e,own,b.name,effect)
				if i==3 then given(e,own=="Aura" and "AuraDebuff" or "Aura",b.name,300) end
			end)
		end
	end
	test("party Vaal "..own,own,function(e,s,b) b.name="Vaal Test" given(e,own,b.name,300) end)
	test("party ineffective "..own,own,function(e,s,b) e.mode_effective=false given(e,own,"Gift",120) given(e,own,"Vaal Gift",120) end)
end
test("party debuff over extra effects","Aura",function(e,s,b,mods,db) aura(e,s,b,mods,db) b.name="Gift" given(e,"AuraDebuff",b.name,300) end)
test("party warcry","Warcry",function(e,s,b,mods,db)
	cry(e,s,b,mods,db) b.name="Test Cry"
	b.modList={flat(11,"Cry",0,0,{type="GlobalEffect",effectType="Warcry",div=4,limit=15}),flat(2,"Cry",0,0,condition("Combat"))}
	given(e,"Warcry",b.name,100,{power(30,"3"),power(40,"2"),power(50)})
	given(e,"Warcry","Test",100,{power(1)})
end)
for _,limit in ipairs({1,2,5}) do
	test("party curses "..limit,"Curse",function(e,s,b,mods,db,enemy)
		b.name="Despair" add(db,"EnemyCurseLimit",limit) add(enemy,"CurseEffectOnSelf",-20,"MORE")
		for _,name in ipairs({"Despair","Enfeeble","Frostbite"}) do given(e,"Curse",name,90) end
		given(e,"Curse","Sniper's Mark",110,nil,true) caster(e,"Poacher's Mark","Curse","Mark")
		add(db,"EnemyMarkLimit",limit==2 and 2 or 1)
		if limit==5 then flag(db,"SelfAurasOnlyAffectYou") s.skillTypes[SkillType.Aura]=true end
	end)
end
candidate("aura of the party",function()
	local e=make("Buff") given(e,"Aura","Gift",120) add(e.modDB,"Life",1) return e
end,"AffectedByGift",changed)
candidate("effect on the party's buffs",function()
	local e=make("Buff") given(e,"otherEffects","Gift",120) given(e,"extraAura","extraAura",0)
	add(e.modDB,"AuraEffectOnSelf",30,"INC",condition("Changed")) return e
end,"Changed")

-- Keep the sequence independent of other users of Lua's RNG.
local seed=174839
local function rand(n)
	seed=seed*16807%2147483647
	return 1+seed%n
end
local kinds={"Buff","Guard","Warcry","Aura","AuraDebuff","Debuff","Curse","CurseBuff","Link"}
local names={"Despair","Temporal Chains","Frostbite","Enfeeble","Flammability"}
local slots={"Ring 1","Ring 2","Ring 3","Gloves","Helmet","Weapon 1 Swap"}
for trial=1,1200 do
	local e=state()
	local db=e.modDB
	e.mode_buffs=rand(8)>1
	e.mode_effective=rand(6)>1
	e.mode_combat=rand(5)>1
	add(db,"EnemyCurseLimit",rand(3)) add(db,"EnemyMarkLimit",1)
	add(db,"BuffEffectOnSelf",rand(40),"INC") add(db,"BuffEffectOnSelf",rand(35)-20,"MORE")
	add(e.enemyDB,"CurseEffectOnSelf",-rand(25),"MORE")
	if rand(7)==1 then flag(e.enemyDB,"Hexproof") end
	if rand(9)==1 then flag(db,"SelfAurasOnlyAffectYou") end
	if rand(10)==1 then flag(db,"SocketedCursesAdditionalLimit") add(db,"SocketedCursesHexLimitValue",2) end
	for i=1,rand(6) do
		local kind=kinds[rand(#kinds)]
		local name=kind.." "..rand(4)
		local s=skill(e,name)
		local mods=s.skillModList
		mods.parent=db
		local b=effect(s,kind,name,{flat(rand(50)-25,name),mod("Speed","INC",rand(71)/10,name)})
		add(mods,"Magnitude",rand(55)-23,"MORE")
		add(mods,"BuffEffect",rand(40),"INC")
		if kind=="Warcry" then
			cry(e,s,b,mods,db)
			s.skillData.duration=rand(50)/10
			s.skillData.cooldown=rand(10)
			if rand(4)==1 then flag(db,"Condition:WarcryMaxHit") end
		elseif kind=="Aura" or kind=="AuraDebuff" then
			s.skillTypes[SkillType.Aura]=true
			add(mods,"AuraEffect",rand(50),"INC")
			add(mods,"AuraBuffEffect",rand(50),"MORE")
			if rand(4)==1 then e.player.mainSkill.skillFlags.totem=true b.modList={mod("Armour","INC",rand(50),name)} end
		elseif kind=="Curse" or kind=="CurseBuff" then
			b.name=names[rand(#names)]
			if rand(5)==1 then s.skillTypes[SkillType.Mark]=true b.name="Sniper's Mark" end
			if rand(4)==1 then s.skillTypes[SkillType.Aura]=true end
			if rand(6)==1 then s.skillData.ignoreCurseLimit=true end
			s.socketGroup.slot=slots[rand(#slots)]
			if rand(3)==1 then s.socketGroup.source="Equipment" end
			add(mods,"CurseEffect",rand(70),"INC")
		elseif kind=="Debuff" then
			s.skillData.stackCount=rand(10)
			add(mods,"DebuffEffect",rand(40),"MORE")
		else
			b.activeSkillBuff=rand(2)==1
			b.applyNotPlayer=rand(6)==1
		end
	end
	run("random "..trial,e)
end
for trial=1,300 do
	local e=state()
	local db=e.modDB
	e.mode_effective=rand(6)>1
	add(db,"EnemyCurseLimit",rand(3)) add(db,"EnemyMarkLimit",1)
	add(db,"BuffEffectOnSelf",rand(40),"INC") add(db,"AuraEffectOnSelf",rand(35)-20,"MORE")
	add(e.enemyDB,"CurseEffectOnSelf",-rand(25),"MORE")
	for _,name in ipairs({"AlliesAurasCannotAffectSelf","SelfAurasOnlyAffectYou"}) do if rand(7)==1 then flag(db,name) end end
	skill(e,"Main")
	for i=1,rand(4) do
		local kind=({"Buff","Aura","AuraDebuff","Debuff","Curse"})[rand(5)]
		local s=skill(e,kind..i,kind~="Buff" and kind~="Debuff" and "Aura" or nil)
		s.skillModList.parent=db
		add(s.skillModList,"AuraEffect",rand(90)-30,"INC")
		effect(s,kind,(rand(6)==1 and "Vaal " or "").."Gift "..rand(3),{flat(rand(50)),mod("Speed","INC",rand(71)/10)})
	end
	for i=1,rand(5) do
		local kind=({"otherEffects","Aura","AuraDebuff","Warcry","Link","Curse","extraAura"})[rand(7)]
		local aura=kind=="Aura" or kind=="AuraDebuff"
		given(e,kind,(aura and rand(4)==1 and "Vaal " or "").."Gift "..rand(3),rand(200),
			{kind=="Warcry" and power(rand(50),rand(2)==1 and tostring(rand(5)) or nil) or flat(rand(50)),mod("Speed","INC",rand(71)/10)},kind=="Curse" and rand(3)==1 or nil)
		if kind=="Warcry" then for _,cry in pairs(e.partyMembers.Warcry.Warcry) do cry.modList[2]=nil end end
	end
	run("party random "..trial,e)
end
