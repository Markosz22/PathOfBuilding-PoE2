-- Synthetic states. Sources are inputs, independent of which ones Lua and Rust ask for.
local pure, test, ct, compiledGrid = ...
local function skill(id,group,instance)
	local flags = { hit = true }
	local set = {skillFlags=flags,statSet={}}
	return { activeEffect={ grantedEffect={ id=id, name=id, castTime=0.73, modSource="Skill:"..id },
		statSet=set, statSetCalcs=set, srcInstance=instance or {} }, socketGroup=group, skillTypes={},
		skillData={}, skillModList=new("ModList"):ModList(), skillCfg={skillCond={}},effectList={},skillFlags=flags }
end

local function cached(s)
	local out = { DpsMultiplier=1.2, HitChance=76, CritChance=17.3, EnemyAilmentThreshold=987,
		ShockChance=15, IgniteChancePerHit=43, IgniteUnmitigatedDamage=184, FreezeBuildupAvg=42,
		FreezeDurationMod=0.6, PhysicalStoredCritAvg=145, ColdStoredCombinedAvg=52, FireHitAverage=8,
		LightningHitAverage=15, Duration=1.8, CurseDelay=0.26, Repeats=2, PoisonDPSUnmitigated=111 }
	return {Speed=3.7,HitSpeed=4.1,HitChance=74,CritChance=21,ActiveSkill=s,
		Env={player={mainSkill=s,output=out,modDB=new("ModDB"):ModDB()}}}
end

local function state(id)
	local group = {}
	local main, meta, a, b = skill(id or "Comet",group), skill("Meta",group), skill("First",{}), skill("Second",{})
	main.skillData = {energyPerCastTimeMs=10,triggered=true}
	main.skillModList:NewMod("TotalCastTime","BASE",0.17,"Test")
	meta.skillTypes[SkillType.Meta] = true
	meta.skillFlags.hit = false
	meta.skillData = {maxEnergyFromSocketedSkills=true,energyPerPowerOnCrit=2,energyPerPowerOnMeleeHit=3,
		energyPerPowerOnShock=1,energyPerPowerOnIgnite=1,energyPerPowerOnFreeze=10,energyOnBlock=25,
		energyPerMetreDodgeRolling=2,energyPerCharmCharge=2}
	for _,s in ipairs({a,b}) do
		for _,k in ipairs({"Melee","Spell","Attack","Projectile"}) do s.skillTypes[SkillType[k]]=true end
		s.effectList={main.activeEffect}
	end
	local out = {enemySkillTime=1.3,EffectiveBlockChance=12,EffectiveSpellBlockChance=17,EffectiveProjectileBlockChance=31,
		EffectiveSpellProjectileBlockChance=19,MeleeEvadeChance=13,EffectiveAttackDodgeChance=9,EffectiveSpellDodgeChance=15}
	local actor = {mainSkill=main,activeSkillList={main,meta,a,b},output=out,weaponData1={},weaponData2={},modDB=new("ModDB"):ModDB()}
	actor.modDB.actor = actor
	actor.modDB:NewMod("MonsterPower","BASE",18,"Test")
	local env = {mode="MAIN",build={skillsTab={socketGroupList={group}}},player=actor,modDB=actor.modDB,weaponSet=1,configInput={}}
	return env,{cached(a),cached(b)},main,meta,a,b
end

local function helpers()
	for i,k in ipairs({"Average","Melee","Projectile","Spell","SpellProjectile","Untyped","unknown","zero time"}) do
		local env,c,main,meta,a,b = state()
		env.configInput.enemyDamageType=k
		local out = c[1].Env.player.output
		if i==2 then main.skillData.storedUses=2 end
		if i==3 then main.skillData.VaalStoredUses=2 end
		if i==4 then main.skillModList:NewMod("AdditionalCooldownUses","BASE",1,"Test") end
		if i==1 then
			c[2]=nil
			out.MainHand={PhysicalStoredCritAvg=19,ColdStoredCombinedAvg=50}
			out.OffHand={FireStoredCritAvg=100,ChaosStoredCombinedAvg=0.1}
		elseif i==2 then
			out.MainHand={PhysicalStoredCritAvg=2}
			c[1].HitSpeed,c[1].Speed=false,0
		elseif i==3 then
			c[1].HitSpeed,c[1].Speed=nil,nil
			out.OffHand={ColdStoredCombinedAvg=2}
			out.CritChance,out.HitChance=nil,nil
		elseif i==4 then
			out.FreezeBuildupAvg,out.ShockChance,out.IgniteChancePerHit=nil,0,0
			out.FireHitAverage,out.LightningHitAverage=nil,nil
			env.modDB:NewMod("MonsterPower","OVERRIDE",0,"Test")
		elseif i==5 then
			meta.skillTypes[SkillType.Invocation]=true
			meta.skillData.maxEnergy=400
			a.socketGroup,a.skillData.energyPerCastTimeMs=main.socketGroup,15
			b.socketGroup,b.skillData.energyPerCastTimeMs,b.skillFlags.disable=main.socketGroup,1,true
			a.skillData.combinesHitsWhenDualWielding=true
			out.MainHand,out.OffHand={ColdStoredCombinedAvg=11},{ColdStoredCombinedAvg=9}
		elseif i==6 then
			meta.skillData.maxEnergyFromSocketedSkills,meta.skillData.maxEnergy=false,135
			out.EnemyAilmentThreshold=0
			c[1].HitSpeed=7
		elseif i==7 then
			main.activeEffect.grantedEffect.castTime=nil
			out.PhysicalStoredCritAvg,out.EnemyAilmentThreshold=0,0
			c[1].HitSpeed=0
		else
			env.player.output.enemySkillTime=0
			out.FreezeBuildupAvg=nil
			c[1].CritChance=0/0
		end
		pure("pure "..k,env,c,i==8 and 2 or 3.17,i==5 and 99 or 21.3,i==2 and 17 or 0.41,i==7 and math.huge or 0.23)
	end
end
helpers()

local crit, invocation = "SupportMetaCastOnCritPlayer","SupportElementalInvocationPlayer"
local dodge, block = "SupportMetaCastOnDodgePlayer","SupportMetaCastOnBlockPlayer"
local function metaCase(label,id,change,expected,compare)
	local env,c,main,meta,a,b = state()
	main.triggeredBy = {grantedEffect={id=id,name=id},srcInstance=meta.activeEffect.srcInstance}
	main.skillData.triggerRate,main.skillData.triggerSourceUUID=17,"previous"
	env.player.output.TriggerRateCap,env.player.output.SkillTriggerRate=13,14
	if id==invocation then
		meta.skillTypes[SkillType.Invocation]=true
		meta.skillData.maxEnergy=360
		meta.skillData.cooldown=1.2
	end
	env.modDB:NewMod("Multiplier:CharmChargesUsedPerSecond","BASE",5,"Test")
	env.modDB:NewMod("DodgeRollSpeed","INC",13,"Test")
	env.modDB:NewMod("DodgeRollDistance","BASE",4.1,"Test",0,0,{type="Condition",var="DodgeRolledRecently"})
	env.modDB:NewMod("DodgeRollTime","BASE",0.7,"Test")
	meta.skillModList:NewMod("EnergyGenerated","INC",57,"Test")
	for _, mod in ipairs({modLib.createMod("Damage","MORE",-20,"Skill:Test",1,2,{type="Condition",var="Combat"}),
		modLib.createMod("Speed","INC",11)}) do
		meta.skillModList:NewMod("TriggeredSkillMod","LIST",{mod=mod},"Test")
	end
	local options=change and change(env,c,main,meta,a,b)
	local check=compare or test
	check(label,env,c,expected,options)
end
for id in pairs(ct.meta) do metaCase(id,id) end
metaCase("no cost",crit,function(e,c,s) s.activeEffect.grantedEffect.castTime=-1 end)
metaCase("invocation short",invocation,function(e,c,s,m) m.skillData.maxEnergy=100 end)
metaCase("invocation capped",invocation,function(e,c,s,m) m.skillData.cooldown=200 end)
metaCase("own cooldown",crit,function(e,c,s) s.skillData.cooldown=1.17 end)
metaCase("no source",crit,function(e,c,s,m,a,b) a.skillFlags.totem=true b.skillFlags.fakeHit=true end)
metaCase("zero crit",crit,function(e,c) for _,v in ipairs(c) do v.Env.player.output.CritChance=0 end end)
metaCase("no block",block,function(e) e.player.output.enemySkillTime=0 end)
metaCase("no dodge",dodge,function(e) e.modDB:NewMod("Condition:CannotDodgeRoll","FLAG",true,"Test") end)
metaCase("zero roll speed",dodge,function(e) e.player.output.MovementSpeedMod=0 end)
metaCase("different power",crit,function(e,c,s,m,a,b)
	a.skillModList:NewMod("EnergyGeneratedFromSkill","MORE",-50,"Test")
	c[2].HitSpeed=14
end)
metaCase("no capacity award",invocation,function(e,c,s,m,a,b)
	a.skillModList:NewMod("EnergyGeneratedFromSkill","MORE",-100,"Test")
	c[2].HitSpeed=0
end)
metaCase("missing meta",crit,function(e,c,s) s.triggeredBy.srcInstance={} end)
metaCase("fake ailment",invocation,function(e,c,s,m,a,b) a.skillFlags.fakeHit=true b.skillFlags.mine=true end)
metaCase("refund",crit,function(e,c,s,m) m.skillModList:NewMod("EnergyRefundChance","BASE",35,"Test") end)
metaCase("half and refund",invocation,function(e,c,s,m)
	m.skillModList:NewMod("EnergyRefundChance","BASE",50,"Test")
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",50,"Test")
end)
metaCase("two costs",crit,function(e,c,s,m,a,b)
	m.skillModList:NewMod("EnergyRefundChance","BASE",50,"Test")
	b.socketGroup,b.skillData.energyPerCastTimeMs=s.socketGroup,10
end)
metaCase("unsupported meta","UnknownMeta")

local storm, flare, plague = "ElementalStormPlayer","TriggeredManaFlarePlayer","PlagueBearerNovaPlayer"
local doom, frog, expr = "DoomBlastPlayerTwo","ChaosFrogExplosionPlayer","ElementalExpressionTriggeredPlayer"
local function regular(label,id,change,expected)
	local env,c,main,meta,a,b = state(id)
	main.skillData = { triggered=true, triggerRate=8, triggerSourceUUID="old", triggerOverlapsDuration=true,
		cooldown=0.317, areaPerStoredPercent=0.85 }
	main.skillModList:NewMod("TriggerChance","BASE",53,"Test")
	main.skillModList:NewMod("CooldownChanceNotConsume","BASE",0.17,"Test")
	env.player.output.Speed=14
	env.player.output.PlagueBearerChargeTime=0.5
	if id==plague then
		env.modDB:NewMod("PlagueBearerMaxDamage","BASE",135,"Test")
		env.modDB:NewMod("PlagueBearerStorageRate","BASE",26,"Test")
	end
	if id==storm or id==flare or id==expr then main.skillData.triggerOnCrit=true end
	c[2].HitSpeed,c[2].CritChance=6.5,1.5
	a.skillModList:NewMod("TriggeredSkillMod","LIST",{mod=modLib.createMod("CooldownRecovery","INC",13)},"Test")
	local options=change and change(env,c,main,meta,a,b)
	test(label,env,c,expected,options)
end
for id in pairs(ct.config) do regular(id,id) end
regular("no supported source",flare,function(e,c,s,m,a,b)
	a.effectList={} b.activeEffect.srcInstance=s.activeEffect.srcInstance
end)
regular("elemental only",storm,function(e,c)
	c[1].Env.player.output.FireHitAverage,c[1].Env.player.output.LightningHitAverage=0,0
end)
regular("triggered sources",storm,function(e,c,s,m,a,b)
	a.skillData.triggered=true b.activeEffect.grantedEffect.triggered=true
end)
regular("no triggered sources",flare,function(e,c,s,m,a,b)
	a.skillData.triggeredByUnique=true b.activeEffect.srcInstance.triggered=true
end)
regular("weapon and limit",storm,function(e,c,s,m,a,b)
	a.socketGroup.usingSkillSet=2 e.limitedSkills={[cacheSkillUUID(b,e)]=true}
end)
regular("zero speed",flare,function(e,c)
	c[1].HitSpeed,c[2].HitSpeed=0,0
end)
regular("zero chance",flare,function(e,c,s)
	s.activeEffect.srcInstance.triggerChance=0
end)
regular("average cooldown",flare,function(e,c,s)
	e.configInput.cooldownMode="AVERAGE" s.skillData.chanceToTriggerOnCrit=71.5
end)
regular("charge skill",flare,function(e,c,s,m,a)
	s.skillData.storedUses=3 a.skillData.chanceToTriggerOnCrit=63
end)
regular("ignore ticks",flare,function(e,c,s)
	s.skillData.ignoresTickRate=0 s.skillData.cooldown=nil
end)
regular("dual crit",flare,function(e,c,s,m,a)
	e.player.weaponData1.type,e.player.weaponData2.type="Sword","Sword"
	a.skillData.doubleHitsWhenDualWielding=true
	local o=c[1].Env.player.output
	o.MainHand,o.OffHand={CritChance=40},{CritChance=70}
end)
regular("copied chance","TriggeredVolcanicEruptionPlayer",function(e,c,s,m,a,b)
	b.skillFlags.disable=true
	a.skillModList:NewMod("TriggeredSkillMod","LIST",{mod=modLib.createMod("TriggerChance","BASE",19)},"Test")
end)
regular("replacement",doom,function(e)
	e.configInput.doomBlastSource="replacement"
	e.modDB:NewMod("Multiplier:CurseOverlaps","BASE",3,"Test")
end)
regular("fast expiration",doom,function(e,c) c[2].Env.player.output.Duration=0.08 end)
regular("ground",doom,function(e,c,s,m,a,b) b.skillData.curseZone=true end)
regular("hexblast absent",doom,function(e) e.configInput.doomBlastSource="hexblast" end)
regular("hexblast",doom,function(e,c,s,m,a,b)
	e.configInput.doomBlastSource="hexblast"
	a.activeEffect.grantedEffect.id="HexblastPlayer"
end)
regular("cascade",frog,function(e,c,s,m,a,b)
	s.skillModList:NewMod("ToadSpawnInterval","BASE",370,"Test")
	b.skillData.spellCascadesPerSide=2 b.skillData.curseZoneLimit=7
	b.skillModList:NewMod("SkillLimit","BASE",6,"Test")
	c[2].Env.player.output.Duration=0.23
end)
for i,label in ipairs({"Fiery Explosion","Icy Wave","Arcing Bolt","no attributes"}) do
	regular(label,expr,function(e,c,s)
		local out=e.player.output
		if i<4 then out.Str,out.Int,out.Dex=143,79,22 end
		e.mode="CALCS"
		s.activeEffect.statSetCalcs={skillFlags=s.skillFlags,statSet={label=i==4 and "Arcing Bolt" or label}}
	end)
end
regular("no storage",plague,function(e)
	e.modDB:NewMod("PlagueBearerMaxDamage","BASE",-135,"Test")
end)
regular("best poison",plague,function(e,c,s,m,a,b)
	b.skillFlags.fakeHit=true c[2].Env.player.output.PoisonDPSUnmitigated=304
end)
regular("no poison",plague,function(e,c)
	for _,v in ipairs(c) do v.Env.player.output.PoisonDPSUnmitigated=nil end
end)

local function living(label,change)
	local e,c,s,m,a,b=state("Bolt")
	s.activeEffect.gemData={grantedEffectId="SupportLivingLightningPlayer"}
	s.skillTypes[SkillType.UsedByProxy],s.skillTypes[SkillType.Attack]=true,true
	a.socketGroup,b.socketGroup=s.socketGroup,s.socketGroup
	if change then change(e,c,s,m,a,b) end
	test(label,e,c,nil,{bolt=true})
end
living("attack bolt")
living("wrong group",function(e,c,s,m,a,b) a.socketGroup={} b.effectList={} end)
living("not a bolt",function(e,c,s) s.skillTypes[SkillType.UsedByProxy]=false end)
living("superseded",function(e,c,s,m,a,b)
	a.activeEffect.gemData={grantedEffectId="SupportLivingLightningPlayerTwo"}
	b.skillFlags.fakeHit=true
end)
living("hands only",function(e,c,s,m,a,b)
	a.skillTypes={} c[1].Env.player.modDB.conditions.UsingMartialWeapon=true
	local o=c[1].Env.player.output
	o.SkillTriggerRate=false o.HitChance=0 o.MainHand={HitChance=74,CritChance=100,LightningHitAverage=200}
	o.OffHand={HitChance=91,CritChance=0.1,LightningCritAverage=3}
	b.skillFlags.disable=true
end)
living("spell bolt",function(e,c,s,m,a,b)
	s.skillTypes[SkillType.Attack]=false s.skillTypes[SkillType.Spell]=true
	b.skillTypes[SkillType.Attack]=false
end)
living("never fires",function(e,c,s,m,a,b)
	c[1].Env.player.output.SkillTriggerRate=0
	c[2].Env.player.output.CritChance=100
end)
living("unsupported bolt",function(e,c,s,m,a,b)
	a.activeEffect.srcInstance=s.activeEffect.srcInstance b.skillFlags.hit=false
end)
for _,option in ipairs({
	{"cold cache",0},{"global hit",2},{"calculator rebuild",2,true},{"local hit",1,true},
	{"no local cache",0,true,true},{"nil after build",0,false,true,true},
}) do
	local e,c,s,m,a,b = state(doom)
	b.activeEffect.grantedEffect.id="HexblastPlayer"
	e.configInput.doomBlastSource="hexblast"
	if option[3] then e.mode="CALCULATOR" end
	if option[5] then c[2]=false end
	test(option[1],e,c,nil,{location=option[2],noCache=option[4]})
end
for _,mode in ipairs({"MAIN","CALCS","CALCULATOR"}) do
	local e,c,s,m,a,b=state(storm)
	e.mode=mode
	a.skillData.triggered,b.skillData.triggered=true,true
	local nested=cached(b)
	-- The nested B wins. A separate outer build of B would lose.
	nested.HitSpeed,c[2].HitSpeed=12,1
	test("nested "..mode,e,c,nil,{location=0,nested=nested})
end
do
	local e,c=state(storm)
	test("missing source input",e,c,'refused Unsupported("source input unavailable")',{location=3})
end
regular("unknown id","NoSuchGrant",nil,'refused Unsupported("unknown trigger id")')
regular("only spell sources",flare,function(e,c,s,m,a,b)
	a.skillTypes[SkillType.Spell]=false b.skillTypes[SkillType.Attack]=false b.skillTypes[SkillType.Melee]=false
	s.skillData.triggerOnCrit=false
end)
regular("kill chance zero","TriggeredFieryDeathPlayer",function(e,c,s)
	s.skillModList:NewMod("TriggerChance","BASE",-53,"Test")
end)
regular("disabled flag and trap",flare,function(e,c,s,m,a,b)
	a.skillFlags.disable=true b.skillFlags.trap=true
end)
regular("no hits needed",doom,function(e,c,s,m,a,b)
	a.skillFlags.hit=false b.skillFlags.hit=false
end)
regular("crit flag",flare,function(e,c,s,m,a,b)
	s.skillData.triggerOnCrit=nil s.skillModList:NewMod("TriggerOnCrit","FLAG",true,"Test")
	a.skillData.chanceToTriggerOnCrit=43
end)
regular("nil speed","RainOfBladesTriggeredPlayer",function(e,c,s,m,a,b)
	c[1].Speed,c[1].HitSpeed=nil,nil b.skillTypes[SkillType.Projectile]=false
end)
regular("early exclusion",storm,function(e,c,s,m,a,b)
	a.skillTypes[SkillType.UsedByProxy]=true b.skillFlags.totem=true
end)
regular("nil duration",frog,function(e,c,s,m,a,b)
	c[2].Env.player.output.Duration=nil
	s.skillModList:NewMod("ToadSpawnInterval","BASE",200,"Test")
end)
regular("hit dual","TriggeredBloodNovaPlayer",function(e,c,s,m,a,b)
	e.player.weaponData1.type,e.player.weaponData2.type="Sword","Sword"
	b.skillData.doubleHitsWhenDualWielding=true
	local o=c[2].Env.player.output
	o.MainHand,o.OffHand={HitChance=40},{HitChance=70}
end)
metaCase("no event data",block,function(e,c,s,m) m.skillData.energyOnBlock=false end)
metaCase("melee only","SupportMetaCastFireSpellOnHitPlayer",function(e,c,s,m,a,b)
	a.skillTypes[SkillType.Melee]=nil b.skillTypes[SkillType.Attack]=false
end)
metaCase("neither ailment",invocation,function(e,c)
	for _,v in ipairs(c) do v.Env.player.output.HitChance=0 end
end)
metaCase("other triggers",crit,function(e,c,s,m,a,b)
	a.skillTypes[SkillType.Triggered]=true b.activeEffect.grantedEffect.triggered=true
end)
metaCase("roll action",dodge,function(e)
	e.player.output.MovementSpeedMod=1.41 e.player.output.ActionSpeedMod=1.12
end)
metaCase("capped refund",crit,function(e,c,s,m)
	m.skillModList:NewMod("EnergyRefundChance","BASE",147,"Test")
end)

-- 3 different costs with two independent chances give more than 12 outcomes.
metaCase("refund bound",crit,function(e,c,s,m,a,b)
	m.skillModList:NewMod("EnergyRefundChance","BASE",50,"Test")
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",50,"Test")
	a.socketGroup,a.skillData.energyPerCastTimeMs=s.socketGroup,13
	b.socketGroup,b.skillData.energyPerCastTimeMs=s.socketGroup,23
end)
metaCase("sensitive refund",crit,function(e,c,s,m,a,b)
	m.skillModList:NewMod("EnergyRefundChance","BASE",37,"Test")
	b.socketGroup,b.skillData.energyPerCastTimeMs=s.socketGroup,13
end)

-- Malformed states only for verifying named errors. For missing input rows
-- the live Lua still has the row. A failed pack must not count as a refusal.
do
	local e,c,s,m,a,b=state("TriggeredBloodNovaPlayer")
	e.player.weaponData1.type,e.player.weaponData2.type="Sword","Sword"
	a.skillData.doubleHitsWhenDualWielding=true
	test("missing hand",e,c,'refused Raises("missing hand for double hit")',{raises="MainHand"})
end
do
	local e,c,s,m,a=state(flare)
	a.skillModList:NewMod("TriggeredSkillMod","LIST",{mod=modLib.createMod("Speed","INC",13)},"Test")
	test("missing row",e,c,'refused Unsupported("missing TriggeredSkillMod row")',{omit=true})
end
do
	local e,c,s,m,a=state(flare)
	a.skillModList:NewMod("TriggeredSkillMod","LIST",5,"Test")
	test("bad payload",e,c,'refused Raises("invalid TriggeredSkillMod payload")',{raises="number value"})
end
regular("bad mod source",plague,function(e,c,s)
	s.activeEffect.grantedEffect.modSource=35
end,'refused Unsupported("invalid Plague Bearer source")')
do
	local e,c,s,m=state()
	s.triggeredBy={grantedEffect={id=crit,name=crit},srcInstance=m.activeEffect.srcInstance}
	m.skillModList:NewMod("EnergyRefundChance","BASE",35,"Test")
	s.activeEffect.grantedEffect.castTime=0/0
	test("NaN refund",e,c,'refused Raises("NaN refund key")',{raises="NaN"})
end

-- Cache requests and tie-breaking are checked even if the rate is identical.
regular("tie fastest","TriggeredBloodNovaPlayer",function(e,c) c[2].HitSpeed=c[1].HitSpeed end)
regular("triggered mana",flare,function(e,c,s,m,a,b) a.skillData.triggered=true b.skillData.triggered=true end)
regular("unrelated support",flare,function(e,c,s,m,a,b) a.effectList={{srcInstance={}}} b.skillFlags.fakeHit=true end)
regular("no tick average",flare,function(e,c,s)
	s.skillData.cooldown=1 s.skillData.storedUses=2 e.configInput.cooldownMode="AVERAGE"
end)
regular("full accuracy","TriggeredBloodNovaPlayer",function(e,c) c[2].HitChance=100 end)
regular("missing accuracy","TriggeredBloodNovaPlayer",function(e,c) c[2].HitChance=nil end)
regular("cooldown override",flare,function(e,c,s)
	s.skillModList:NewMod("CooldownRecovery","OVERRIDE",0.9,"Test")
end)
regular("no attack",flare,function(e,c,s,m,a,b)
	s.skillData.triggerOnCrit=false a.skillTypes[SkillType.Attack]=nil a.skillTypes[SkillType.Melee]=nil
end)
regular("nonfinite min",flare,function(e,c,s)
	s.skillData.ignoresTickRate=true c[1].HitSpeed=0/0
end)
regular("nan ceil",flare,function(e,c,s) s.skillData.cooldown=0/0 end)
regular("infinite wait",doom,function(e,c,s,m,a)
	e.configInput.doomBlastSource="hexblast"
	a.activeEffect.grantedEffect.id="HexblastPlayer" c[1].Speed=0
end)
metaCase("other stat set",crit,function(e,c,s,m,a,b)
	e.mode="CALCS" a.activeEffect.statSetCalcs={skillFlags={disable=true}}
	b.activeEffect.statSetCalcs=nil
end)
metaCase("double collision",crit,function(e,c,s,m,a,b)
	s.activeEffect.grantedEffect.castTime=0.66
	m.skillModList:NewMod("EnergyRefundChance","BASE",50,"Test")
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",50,"Test")
	for _,source in ipairs({a,b}) do
		source.activeEffect.grantedEffect.castTime=1
		source.socketGroup,source.skillData.energyPerCastTimeMs=s.socketGroup,10
	end
end)
metaCase("all half",invocation,function(e,c,s,m)
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",113,"Test")
end)
metaCase("no excess award",invocation,function(e,c,s,m)
	m.skillData.maxEnergy=108 m.skillModList:NewMod("MaximumEnergy","INC",5,"Test")
end)
metaCase("round capacity",invocation,function(e,c,s,m) m.skillData.maxEnergy=106.51 end)

-- Fixed seed and stable ID order. Vary source, weapon, cooldown and Energy
-- inputs independently. No probability reductions with unknown order here.
local function keys(t)
	local names={}
	for id in pairs(t) do names[#names+1]=id end
	table.sort(names)
	return names
end
local metas,regulars=keys(ct.meta),keys(ct.config)
local seed=241226
local function random(limit)
	seed=seed*16807%2147483647
	return seed%limit
end
local function vary(e,c,s,m,a,b)
	for _,v in ipairs(c) do
		v.Speed=(1+random(6000))/123
		v.HitSpeed=random(4)>0 and random(8000)/337 or nil
		v.HitChance,v.CritChance=random(101),random(101)
		local out=v.Env.player.output
		out.HitChance,out.CritChance=random(101),random(101)
		out.FreezeBuildupAvg,out.FreezeDurationMod=random(800)/11,random(90)/31
		out.ShockChance,out.IgniteChancePerHit=random(71),random(32)
		out.EnemyAilmentThreshold,out.PoisonDPSUnmitigated=1+random(9000),random(3500)/19
		out.PhysicalStoredCritAvg,out.ColdStoredCombinedAvg=random(3000)/23,random(14000)/13
		out.Duration=random(900)/37
	end
	a.skillFlags.fakeHit=random(5)==1
	b.socketGroup.usingSkillSet=random(2)+1
	s.skillData.cooldown=random(1500)/997
	s.skillData.storedUses=random(3)
	s.activeEffect.srcInstance.triggerChance=random(101)
	e.configInput.cooldownMode=random(2)==1 and "AVERAGE" or nil
	e.player.output.MovementSpeedMod=random(170)/100
	e.player.output.EffectiveBlockChance=random(70)
	m.skillModList:NewMod("EnergyRefundChance","BASE",random(110),"Test")
end
for i=1,96 do
	metaCase("random meta "..i,metas[1+random(#metas)],vary)
	regular("random config "..i,regulars[1+random(#regulars)],vary)
end

-- Fourteen distinct refunds, formerly above the subset proof limit.
metaCase("small overrun",crit,function(e,c,s,m,a,b)
	m.skillModList:NewMod("EnergyRefundChance","BASE",50,"Test")
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",50,"Test")
	s.activeEffect.grantedEffect.castTime=0.66
	a.activeEffect.grantedEffect.castTime,b.activeEffect.grantedEffect.castTime=1,3
	a.socketGroup,a.skillData.energyPerCastTimeMs=s.socketGroup,10
	b.socketGroup,b.skillData.energyPerCastTimeMs=s.socketGroup,10
end)

-- Each skill can save 0, 50 or 75. At the third skill, 125 can
-- arise from each of the three previous amounts 125, 75 and 50.
-- The three contributions differ by one ulp, so grouping matters.
metaCase("collision order",crit,function(e,c,s,m,a,b)
	m.skillModList:NewMod("EnergyRefundChance","BASE",1,"Test")
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",8,"Test")
	s.activeEffect.grantedEffect.castTime=0.66
	for _,source in ipairs({a,b}) do
		source.activeEffect.grantedEffect.castTime=1
		source.socketGroup,source.skillData.energyPerCastTimeMs=s.socketGroup,10
	end
end)
regular("scaled payload",flare,function(e,c,s,m,a)
	a.skillModList.multipliers.Strength=3
	a.skillModList:NewMod("TriggeredSkillMod","LIST",{mod=modLib.createMod("CooldownRecovery","BASE",0.517)},
		"Test",0,0,{type="Multiplier",var="Strength"})
	a.skillModList:NewMod("TriggeredSkillMod","LIST",{mod=modLib.createMod("TriggerOnCrit","FLAG",true)},
		"Test",0,0,{type="Condition",var="Combat"})
end)
regular("different cached skill",doom,function(e,c,s,m,a,b)
	c[2].ActiveSkill=skill("Cached Curse",{})
	c[2].ActiveSkill.skillData.curseZone=true
end)
regular("zero mode crit",flare,function(e,c,s,m,a,b)
	s.skillData.chanceToTriggerOnCrit=0
	c[1].Env.player.mainSkill=skill("Different main",{})
	c[1].Env.player.mainSkill.skillData.chanceToTriggerOnCrit=80
end)
regular("different cached main",flare,function(e,c,s,m,a,b)
	c[1].Env.player.mainSkill=skill("Different main",{})
	c[1].Env.player.mainSkill.skillData.chanceToTriggerOnCrit=29
end)
do
	local e,c,s,m,a,b=state(flare)
	c[1].HitSpeed,c[1].Speed=nil,nil
	b.skillFlags.disable=true
	test("crit without speed",e,c,'refused NilArithmetic',{raises="sourceRate"})
end
regular("zero chance without speed",flare,function(e,c,s,m,a,b)
	c[1].HitSpeed,c[1].Speed=nil,nil
	b.skillFlags.disable=true
	s.activeEffect.srcInstance.triggerChance=0
	e.player.output.EffectiveSourceRate=25
end)
regular("cooldown charges",flare,function(e,c,s)
	s.skillModList:NewMod("AdditionalCooldownUses","BASE",1,"Test")
end)
metaCase("wrong instance and group",crit,function(e,c,s,m,a,b)
	m.socketGroup={}
	a.skillTypes[SkillType.Meta]=true
	a.socketGroup=s.socketGroup
end)
metaCase("zero monster power",crit,function(e) e.modDB:NewMod("MonsterPower","OVERRIDE",0,"Test") end)
metaCase("no hit speed",crit,function(e,c)
	for _,v in ipairs(c) do v.Speed,v.HitSpeed=nil,nil end
end)

-- Four independently seeded synthetic setups. Socketed casts use integral
-- costs with either one possible refund or dyadic probabilities so the
-- unordered sums have an exact representation.
local function chance()
	local k=random(8)
	if k==0 then return nil end
	if k==1 then return false end
	if k==2 then return 0 end
	if k==3 then return 100 end
	if k==4 then return 101+random(98) end
	return random(9900)/100
end
local function mix(e,c,s,m,a,b)
	for _,v in ipairs(c) do
		v.HitSpeed,v.Speed=random(2)==0 and random(80)/11 or nil,random(600)/117
		v.HitChance,v.CritChance=chance(),chance()
		local out=v.Env.player.output
		out.HitChance,out.CritChance=chance(),chance()
		out.IgniteChancePerHit,out.ShockChance=chance(),chance()
		out.FreezeBuildupAvg,out.FreezeDurationMod=random(301)/11,random(360)/193
		out.EnemyAilmentThreshold=1+random(10000)
		out.Duration,out.Repeats=random(61)/41,random(6)
		out.PoisonDPSUnmitigated=random(900)/37
		local function damage(t)
			t.LightningHitAverage,t.LightningCritAverage=random(2),random(2)
			for _,element in ipairs({"Physical","Lightning","Cold","Fire","Chaos"}) do
				t[element.."StoredCritAvg"]=random(327)/17
				t[element.."StoredCombinedAvg"]=random(349)/3
			end
		end
		damage(out)
		local hands=random(4)
		for j,hand in ipairs({"MainHand","OffHand"}) do
			if hands==j or hands==3 then
				local t={HitChance=random(131),CritChance=random(101)}
				damage(t)
				out[hand]=t
			end
		end
		local sd=v.ActiveSkill.skillData
		sd.combinesHitsWhenDualWielding=random(2)==1
		sd.doubleHitsWhenDualWielding=hands==3 and random(2)==1
	end
	if random(4)==0 then
		c[2].Speed,c[2].HitSpeed,c[2].CritChance=c[1].Speed,c[1].HitSpeed,c[1].CritChance
	end
	for _,v in ipairs({a,b}) do
		v.skillFlags.fakeHit=random(12)==0
		v.skillTypes[SkillType.Attack]=random(3)~=0
		v.skillTypes[SkillType.Spell]=random(3)~=0
		v.skillTypes[SkillType.Projectile]=random(5)~=0
		v.skillTypes[SkillType.Melee]=random(4)~=0
		v.socketGroup.usingSkillSet=random(5)==0 and 2 or 1
		v.skillData.triggered=random(6)==0
		v.skillData.chanceToTriggerOnCrit=chance()
		if random(4)==0 then v.effectList={} end
	end
	e.player.weaponData1.type,e.player.weaponData2.type="Sword","Sword"
	s.skillData.cooldown=random(100)/57
	s.skillData.ignoresTickRate=random(3)==0
	s.skillData.storedUses=random(3)
	s.activeEffect.srcInstance.triggerChance=chance()
	e.configInput.cooldownMode=random(2)==0 and "AVERAGE" or nil
end
local function socketed(e,c,s,m,a,b)
	mix(e,c,s,m,a,b)
	s.activeEffect.grantedEffect.castTime=0.66
	for j=2,1+random(4) do
		local other=skill("Socketed"..j,s.socketGroup)
		other.activeEffect.grantedEffect.castTime=(1+random(4))/2
		other.skillData.energyPerCastTimeMs=10
		other.skillData.triggered=true
		other.skillFlags.hit=false
		table.insert(e.player.activeSkillList,other)
	end
	local inv=m.skillTypes[SkillType.Invocation]
	if inv then m.skillData.maxEnergy=20+random(800) end
	local refunds=inv and 100*random(2) or 50*random(3)
	m.skillModList:NewMod("EnergyRefundChance","BASE",refunds,"Test")
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",100*random(2),"Test")
	e.player.output.MovementSpeedMod=random(120)/100
	e.player.output.EffectiveBlockChance=chance()
	e.player.output.ProjectileEvadeChance=chance()
end
for group=1,4 do
	seed=43117+group*73
	for i=1,1200 do
		local label="mix "..group.." "..i
		if group==1 then metaCase(label,metas[1+random(#metas)],socketed)
		elseif group==2 then metaCase(label,random(2)==0 and invocation or crit,socketed)
		elseif group==3 then regular(label,regulars[1+random(#regulars)],mix)
		else
			local ids={doom,frog,storm,expr,plague,flare}
			regular(label,ids[1+random(#ids)],function(e,c,s,m,a,b)
				mix(e,c,s,m,a,b)
				s.skillModList:NewMod("ToadSpawnInterval","BASE",random(513),"Test")
				local labels={"Icy Wave","Fiery Explosion","Arcing Bolt"}
				s.activeEffect.statSet.statSet.label=labels[1+random(3)]
				e.player.output.Str,e.player.output.Dex,e.player.output.Int=random(600),random(800),random(500)
				e.configInput.doomBlastSource=({"hexblast","expiration","replacement"})[1+random(3)]
				b.activeEffect.grantedEffect.id="HexblastPlayer"
			end)
		end
	end
end

-- Witnesses for individual defaults, guards and rounding sites.
for _,key in ipairs({"ColdHitAverage","LightningHitAverage"}) do
	regular("only "..key,storm,function(e,c,s,m,a,b)
		local out=c[1].Env.player.output
		out.FireHitAverage,out.LightningHitAverage=0,0
		out[key]=8
	end)
end
for _,k in ipairs({"hit","crit","damage","miss"}) do
	living("fractional "..k,function(e,c,s,m,a,b)
		local out=c[1].Env.player.output
		out.HitChance=k=="hit" and 0.1 or 100
		out.CritChance=k=="crit" and 0.1 or 0
		out.LightningCritAverage=0.1
		out.LightningHitAverage=k=="crit" and 0 or 0.1
		if k=="miss" then out.HitChance=0 end
		b.skillFlags.disable=true
	end)
end
regular("missing crit",flare,function(e,c)
	c[1].CritChance=nil c[2].CritChance=0.01
end)
local function conditional(store,key,kind,value,var)
	store:NewMod(key,kind,value,"Test",0,0,{type="Condition",var=var or "DodgeRolledRecently"})
end
local function on(skill,key,kind,value)
	skill.skillCfg.skillCond.Combat=true
	conditional(skill.skillModList,key,kind,value,"Combat")
end
do
	local e,c,s,m,a,b=state()
	local out=c[1].Env.player.output
	out.DpsMultiplier,out.HitChance,out.FreezeDurationMod=nil,nil,nil
	out.FreezeBuildupAvg=0.3
	out.MainHand,out.OffHand={ColdStoredCritAvg=0.1},{FireStoredCritAvg=1}
	e.player.output.SpellEvadeChance,e.player.output.SpellProjectileEvadeChance=71,38
	e.player.output.enemySkillTime=0.42
	on(s,"TotalCastTime","BASE",0.24)
	conditional(e.modDB,"MonsterPower","OVERRIDE",10)
	conditional(e.modDB,"MonsterPower","BASE",5)
	pure("defaults",e,c,2.1,18,0.3,math.huge)
	-- The nil cfg of Override and the nil cfg of Sum are independent.
	e.modDB=new("ModDB"):ModDB()
	conditional(e.modDB,"MonsterPower","BASE",17)
	pure("conditional power",e,c,1.005,16,0,math.huge)
	for i=1,20 do pure("threshold "..i,e,c,(i+0.5)/14,117,0.1,3) end
end
metaCase("small multiplier",invocation,function(e,c,s,m,a,b)
	b.skillFlags.disable=true
	m.skillData.maxEnergy=121
	m.skillData.energyPerPowerOnShock=300
	on(a,"EnergyGeneratedFromSkill","MORE",-75)
end)
metaCase("zero then slow",crit,function(e,c,s,m,a,b)
	c[1].Env.player.output.CritChance=0
	c[2].HitSpeed=0.2
end)
metaCase("fractional max",crit,function(e,c,s,m)
	m.skillData.maxEnergyFromSocketedSkills=false
	m.skillData.maxEnergy=0.4
end)
metaCase("missing capacity",invocation,function(e,c,s,m)
	m.skillData.maxEnergy=nil
	s.activeEffect.grantedEffect.castTime=-0.335
end)
metaCase("gated energy",crit,function(e,c,s,m,a,b)
	s.skillData.triggered=false
	s.skillTypes[SkillType.Triggered]=true
	on(m,"EnergyGenerated","INC",40)
	on(m,"EnergyRefundChance","BASE",38)
	on(m,"TriggeredSkillMod","LIST",{mod=modLib.createMod("Damage","INC",3)})
end)
metaCase("gated capacity",invocation,function(e,c,s,m)
	m.skillData.maxEnergy=80
	on(m,"MaximumEnergy","INC",100)
end)
metaCase("gated dodge",dodge,function(e)
	conditional(e.modDB,"DodgeRollSpeed","INC",37)
	conditional(e.modDB,"DodgeRollTime","BASE",0.21)
	conditional(e.modDB,"Condition:CannotDodgeRoll","FLAG",true)
end)
metaCase("gated charm","SupportMetaCastOnCharmUsePlayer",function(e)
	conditional(e.modDB,"Multiplier:CharmChargesUsedPerSecond","BASE",7)
end)
metaCase("truncated before whole metres",dodge,function(e)
	e.player.output.MovementSpeedMod=(3.9999999995/4.1)^2
end)
metaCase("events change winner",crit,function(e,c,s,m,a,b)
	e.modDB:NewMod("MonsterPower","OVERRIDE",100,"Test")
	m.skillModList:NewMod("EnergyGenerated","INC",-57,"Test")
	for i,v in ipairs(c) do
		local out=v.Env.player.output
		out.DpsMultiplier,out.EnemyAilmentThreshold,out.CritChance=1,1000,100
		v.HitSpeed=i==1 and 1 or 1.35
		out.PhysicalStoredCritAvg=i==1 and 300 or 250
	end
end)
regular("fractional uses",flare,function(e,c,s)
	s.skillData.storedUses=1.5
end)
regular("conditional uses",flare,function(e,c,s)
	on(s,"AdditionalCooldownUses","BASE",0.5)
end)
regular("conditional chance","TriggeredBloodNovaPlayer",function(e,c,s)
	s.skillData.triggered=nil
	on(s,"TriggerOnCrit","FLAG",true)
end)
regular("conditional volcanic","TriggeredVolcanicEruptionPlayer",function(e,c,s,m,a,b)
	a.skillData.triggered=true
	on(s,"TriggerChance","BASE",7)
end)
regular("perfect dual",flare,function(e,c,s,m,a,b)
	e.player.weaponData1.type,e.player.weaponData2.type="Sword","Sword"
	a.skillData.doubleHitsWhenDualWielding=true
	c[1].CritChance=100
	c[1].Env.player.output.MainHand,c[1].Env.player.output.OffHand={CritChance=22},{CritChance=44}
	s.activeEffect.srcInstance.triggerChance=100.75
end)
regular("negative zero",flare,function(e,c,s)
	s.skillModList:NewMod("CooldownRecovery","OVERRIDE",-0.0,"Test")
end)
regular("fractional attributes",expr,function(e,c,s)
	s.activeEffect.statSet.statSet.label="Icy Wave"
	e.player.output.Int=0.5
end)
regular("attribute shares",expr,function(e,c,s)
	s.activeEffect.statSet.statSet.label="Fiery Explosion"
	e.player.output.Str,e.player.output.Dex=7,-3
end)
regular("hex without delay",doom,function(e,c,s,m,a,b)
	e.configInput.doomBlastSource="hexblast"
	a.activeEffect.grantedEffect.id="HexblastPlayer"
	c[2].Env.player.output.CurseDelay=nil
end)
regular("triggered hex",doom,function(e,c,s,m,a,b)
	e.configInput.doomBlastSource="hexblast"
	a.skillData.triggered=true a.activeEffect.grantedEffect.id="HexblastPlayer"
end)
regular("fractional overlaps",doom,function(e)
	e.configInput.doomBlastSource="replacement"
	e.modDB:NewMod("Multiplier:CurseOverlaps","BASE",1.5,"Test")
	conditional(e.modDB,"Multiplier:CurseOverlaps","BASE",2)
end)
regular("frog limit",frog,function(e,c,s,m,a,b)
	on(b,"SkillLimit","BASE",3)
	on(s,"ToadSpawnInterval","BASE",130)
end)
regular("frog no repeats",frog,function(e,c,s,m,a,b)
	c[2].Env.player.output.Repeats=nil c[2].Env.player.output.Duration=0.01
	on(s,"ToadSpawnInterval","BASE",150)
end)
regular("fractional plague",plague,function(e,c,s,m,a,b)
	e.modDB:NewMod("PlagueBearerMaxDamage","BASE",-134.5,"Test")
	e.modDB:NewMod("PlagueBearerStorageRate","BASE",-25.5,"Test")
	conditional(e.modDB,"PlagueBearerMaxDamage","BASE",17)
	conditional(e.modDB,"PlagueBearerStorageRate","BASE",11)
	a.skillData.triggered=true
end)

do
	local e,c=state()
	-- Large enough to expose cancellation of a fractional initial hit.
	pure("large hit counter",e,c,1e15/11,13,0.73,2)
end
metaCase("zero damage then slow",crit,function(e,c)
	c[1].Env.player.output.PhysicalStoredCritAvg=0
	c[2].HitSpeed=0.2
end)
metaCase("sometimes half",invocation,function(e,c,s,m)
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",25,"Test")
end)

-- Nonfinite probabilities can leave the distribution empty. The Lua
-- reducer then returns its initial zero and the event rate divides by zero.
metaCase("empty refund distribution",crit,function(e,c,s,m)
	m.skillModList:NewMod("EnergyRefundChance","BASE",100,"Test")
	m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",-math.huge,"Test")
end)

-- Exercise full handlers with ordinary cast times and non-dyadic chances.
-- Cycle the full chance grid four times for each skill count and setup.
local function realCases(compare)
	seed=77123
	local times={0.6,0.7,0.75,0.8,0.85,0.9,1,1.1,1.2,1.4,1.5,2}
	local chances={9,12,15,20,25,35,40,50,100}
	for n=1,4 do
		for _,kind in ipairs({"refund","half","both"}) do
			for i=1,324 do
				local label=("real %d %s %d"):format(n,kind,i)
				metaCase(label,kind=="refund" and crit or invocation,function(e,c,s,m)
					for j=1,n do
						local o=j==1 and s or skill("Socketed"..j,s.socketGroup)
						o.activeEffect.grantedEffect.castTime=times[1+random(#times)]
						o.skillData.energyPerCastTimeMs=100
						if j>1 then
							o.skillData.triggered,o.skillFlags.hit=true,false
							table.insert(e.player.activeSkillList,o)
						end
					end
					if kind~="half" then
						m.skillModList:NewMod("EnergyRefundChance","BASE",chances[1+(i-1)%9],"Test")
					end
					if kind~="refund" then
						m.skillModList:NewMod("EnergyConsumeHalfChance","BASE",chances[1+math.floor((i-1)/9)%9],"Test")
					end
				end,nil,compare)
			end
		end
	end
end
realCases(test)
compiledGrid(realCases)

-- Separate the triggering actor, player and global stores. The actor owns
-- the result. The player supplies the active list and the UUID to limit.
local function separate(e,c,s,m,a,b)
	local actor={mainSkill=s,activeSkillList={s},modDB=new("ModDB"):ModDB(),
		output={MovementSpeedMod=1.21,ActionSpeedMod=1.13,SkillTriggerRate=9}}
	actor.modDB.actor=actor
	e.player.mainSkill=b
	e.modDB=new("ModDB"):ModDB()
	for i,db in ipairs({actor.modDB,e.player.modDB,e.modDB}) do
		db:NewMod("MonsterPower","OVERRIDE",7*i,"Test")
		db:NewMod("Multiplier:CharmChargesUsedPerSecond","BASE",2*i,"Test")
		db:NewMod("DodgeRollDistance","BASE",3*i,"Test")
		db:NewMod("DodgeRollTime","BASE",0.31*i,"Test")
		db:NewMod("DodgeRollSpeed","INC",17*i,"Test")
		if db~=e.modDB then db:NewMod("Condition:CannotDodgeRoll","FLAG",true,"Test") end
		db:NewMod("PlagueBearerMaxDamage","BASE",97*i,"Test")
		db:NewMod("PlagueBearerStorageRate","BASE",13*i,"Test")
		db:NewMod("Multiplier:CurseOverlaps","BASE",1+i,"Test")
	end
	e.configInput.doomBlastSource="replacement"
	return {actor=actor,location=0}
end
metaCase("separate hit",crit,separate)
metaCase("separate ailment",invocation,separate)
metaCase("separate dodge",dodge,separate)
metaCase("separate charm","SupportMetaCastOnCharmUsePlayer",separate)
regular("separate normal",storm,separate)
regular("separate plague",plague,separate)
regular("separate overlaps",doom,separate)

metaCase("cached energy",crit,function(e,c,s,m,a,b)
	local active=skill("First",{})
	c[1].ActiveSkill=active
	active.skillModList:NewMod("EnergyGeneratedFromSkill","MORE",80,"Test")
	a.skillModList:NewMod("EnergyGeneratedFromSkill","MORE",-70,"Test")
end)
regular("asked double hit",flare,function(e,c,s,m,a,b)
	e.player.weaponData1.type,e.player.weaponData2.type="Sword","Sword"
	a.skillData.doubleHitsWhenDualWielding=true
	c[1].ActiveSkill=skill("First",{})
	c[1].ActiveSkill.skillData.doubleHitsWhenDualWielding=false
	local out=c[1].Env.player.output
	out.MainHand,out.OffHand={CritChance=31},{CritChance=57}
end)
regular("inbuilt alone",flare,function(e,c,s,m,a,b)
	a.skillTypes[SkillType.InbuiltTrigger]=true
end)
