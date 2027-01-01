-- Live CalcTriggers oracle. Load the original chunk with its own calcs table,
-- appending only a return so we can test the local functions independently.
local ffi = require("ffi")
local files={}
for path in (...):gmatch("[^|]+") do
	local xml=assert(io.open(path,"rb"))
	files[#files+1]={path:match("([^/]+)%.xml$"),xml:read("*a")}
	xml:close()
end
local cases = assert(loadfile("native/audit/shadow_trigger_cases.lua"))
local file = assert(io.open("src/Modules/CalcTriggers.lua", "rb"))
local source = file:read("*a")
file:close()
package.preload["Modules.NativeSnapshot"] = function() return { attach = function() end } end
local init = assert(loadfile("native/src/worker.lua"))("profile")
local calcs = require("Modules.CalcBase")
local own = setmetatable({}, { __index = calcs })
local chunk = assert(loadstring(source .. [[

return { socketed = calcSocketedSkillEnergy, maximum = calcMaxEnergy, damage = unmitigatedDamage,
	hit = calcHitEnergy, freeze = calcFreezeRate, ailment = calcAilmentEnergy, rounded = roundEnergy,
	block = blockEnergy, alignment = calcCooldownAlignmentImpact, compare = { defaultComparer, critComparer, elementalCritComparer },
	config = configTable, meta = metaGemConfigs, flags = getSkillFlags, get = getSourceData }
]], "@pinned/CalcTriggers.lua"))
setfenv(chunk, setmetatable({ require = function(name) assert(name == "Modules.CalcBase") return own end }, { __index = _G }))
local seen = {}
jit.off(chunk,true)
debug.sethook(function(_,line)
	if debug.getinfo(2,"S").source=="@pinned/CalcTriggers.lua" then seen[line]=true end
end,"l")
local ct = chunk()
debug.sethook()
local lib = ffi.load(os.getenv("POB_TRIGGER_DLL") or "native/target/release/pob_power.dll")
local D = require("Modules.NativeData")(lib)
local why = D.loadStatic()
assert(not why, why)
ffi.cdef[[
const char *pob_trigger_refunds(const double *, size_t, const double *, size_t, bool, size_t *);
const char *pob_trigger_check(const char *, size_t, const uint32_t *, size_t, const char *, size_t, size_t *);
]]
local length = ffi.new("size_t[1]")
local packed
local api = require("Modules.NativeStore")({
	pob_store_load = function(bytes, size) packed = ffi.string(bytes, size) return 0 end,
	pob_store_free = function() end,
})
local NONE = 0xffffffff
local function index(list, target)
	for i, v in ipairs(list) do if v == target then return i end end
end
local function context(env, actor, cached)
	local ctx = { env = env, actor = actor, cached = cached, skills = {}, frames = {}, configs = {}, inner = {},
		stores = { actor.modDB, env.player.modDB, env.modDB }, cfgs = { { skillCond = { DodgeRolledRecently = true } } } }
	-- Only writes require a bound name. Copied modifiers already supply theirs.
	local texts = { ChoosesDoomBlastSource=true, UsesCurseOverlaps=true, AreaOfEffect=true, Config=true }
	local tail = { output = texts, player = actor }
	ctx.root = tail
	local function frame(t)
		if t and not ctx.frames[t] then
			tail.enemy = { output = t }
			tail = tail.enemy
			ctx.frames[t] = tail
		end
	end
	local function add(skill)
		if not ctx.configs[skill] then
			ctx.stores[#ctx.stores+1] = skill.skillModList
			ctx.configs[skill] = #ctx.cfgs
			ctx.cfgs[#ctx.cfgs+1] = assert(skill.skillCfg)
			frame(skill.skillData)
		end
	end
	local function remember(s) if type(s) == "string" then texts[s] = true end end
	for i, skill in ipairs(env.player.activeSkillList) do ctx.skills[i] = skill end
	if not index(ctx.skills, actor.mainSkill) then ctx.skills[#ctx.skills+1] = actor.mainSkill end
	for _, skill in ipairs(ctx.skills) do
		add(skill)
		local e = skill.activeEffect
		remember(cacheSkillUUID(skill,env))
		remember(e.grantedEffect.id)
		remember("Skill:" .. e.grantedEffect.id)
		remember(e.grantedEffect.modSource)
		remember(e.gemData and e.gemData.grantedEffectId)
		for _, set in pairs({ e.statSet, e.statSetCalcs }) do remember(set.statSet and set.statSet.label) end
		local store = skill.skillModList
		while store do
			for _, row in ipairs(store.mods and store.mods.TriggeredSkillMod or store) do
				if row.name == "TriggeredSkillMod" and type(row.value)=="table" and row.value.mod then ctx.inner[#ctx.inner+1] = row.value end
			end
			store = store.parent
		end
	end
	for _, c in pairs(cached) do
		local p = c.Env.player
		add(c.ActiveSkill)
		frame(p.mainSkill.skillData)
		frame(p.output)
		frame(p.output.MainHand)
		frame(p.output.OffHand)
	end
	remember(env.configInput.enemyDamageType)
	remember(env.configInput.doomBlastSource)
	remember(actor.mainSkill.triggeredBy and actor.mainSkill.triggeredBy.grantedEffect.id)
	return ctx
end

local function pack(ctx)
	local store = new("ModList"):ModList()
	store.actor = ctx.root
	store:NewMod("ShadowTexts","LIST",true)
	for _, payload in ipairs(ctx.inner) do store:AddMod(payload.mod) end
	local handle = api.pack(store, ctx.stores, ctx.cfgs)
	assert(not handle.broken,handle.broken)
	ctx.a = handle.arena
	return packed
end

-- Extra inputs, in the order of trigger_rates/shadow.rs. Table identity
-- (group and srcInstance) is local to this message.
local function attach(ctx)
	local env, actor, a = ctx.env, ctx.actor, ctx.a
	local words, ids, nextId = {}, {}, 0
	local function put(x) words[#words+1] = assert(x) end
	local function sym(x) put(x and assert(a.strings.map[x], x) or NONE) end
	local number = ffi.new("PobDataNumber")
	local function value(x)
		if x == nil then put(0)
		elseif x == false then put(1)
		elseif x == true then put(2)
		elseif type(x) == "number" then
			number.number = x
			put(3) put(number.words[0]) put(number.words[1])
		elseif type(x) == "string" then put(4) sym(x)
		else
			assert(type(x) == "table")
			if not ids[x] then nextId = nextId + 1 ids[x] = nextId end
			put(5) put(ids[x])
		end
	end
	local function frame(t) put(t and assert(a.actors.map[ctx.frames[t]]) or NONE) end
	local function of(skill)
		put(a.stores.map[skill.skillModList])
		put(ctx.configs[skill])
		frame(skill.skillData)
	end
	put(#ctx.skills)
	for _, s in ipairs(ctx.skills) do
		local e, uuid = s.activeEffect, cacheSkillUUID(s,env)
		of(s) sym(uuid) sym(e.grantedEffect.id) sym(e.gemData and e.gemData.grantedEffectId) value(e.grantedEffect.modSource)
		value(s.socketGroup) value(e.srcInstance)
		put(#(s.effectList or {}))
		for _, effect in ipairs(s.effectList or {}) do value(effect.srcInstance) end
		value(s.socketGroup and s.socketGroup.usingSkillSet) value(env.limitedSkills and env.limitedSkills[uuid])
		value(e.grantedEffect.castTime) value(e.srcInstance and e.srcInstance.triggerChance)
		value(e.grantedEffect.triggered) value(e.srcInstance and e.srcInstance.triggered)
		for _, k in ipairs({"Attack","Spell","Melee","Projectile","Meta","Invocation","UsedByProxy","OtherThingUsesSkill","InbuiltTrigger","Triggered"}) do
			value(s.skillTypes[SkillType[k]])
		end
		local set = env.mode == "CALCS" and e.statSetCalcs or e.statSet
		local flags = set and set.skillFlags or {}
		for _, k in ipairs({"hit","fakeHit","disable","totem","trap","mine"}) do value(flags[k]) end
		sym(set and set.statSet and set.statSet.label)
	end
	put(#env.player.activeSkillList) put(index(ctx.skills, actor.mainSkill)-1) sym(cacheSkillUUID(env.player.mainSkill,env))
	value(env.weaponSet) put(a.actors.map[actor])
	for i=1,3 do put(a.stores.map[ctx.stores[i]]) end
	put(env.player.weaponData1.type and env.player.weaponData2.type and 1 or 0)
	put(env.configInput.cooldownMode == "AVERAGE" and 1 or 0)
	sym(env.configInput.enemyDamageType) sym(env.configInput.doomBlastSource)
	local support = actor.mainSkill.triggeredBy
	sym(support and support.grantedEffect.id)
	if support then value(support.srcInstance) end
	put(ctx.omit and 0 or #ctx.inner)
	for _, payload in ipairs(ctx.omit and {} or ctx.inner) do put(a.refs.map[payload]) put(a.rows.map[payload.mod]) end
	local function cached(c)
		local p = c.Env.player
		value(c.Speed) value(c.HitSpeed) value(c.HitChance) value(c.CritChance)
		of(c.ActiveSkill) frame(p.mainSkill.skillData) frame(p.output) frame(p.output.MainHand) frame(p.output.OffHand)
		value(p.modDB.conditions.UsingMartialWeapon)
	end
	return words, put, value, cached
end

local function check(bytes, words, after)
	after = after or ""
	local message = ffi.new("uint32_t[?]",#words,words)
	local err = lib.pob_trigger_check(bytes,#bytes,message,#words,after,#after,length)
	if err ~= nil then return ffi.string(err,tonumber(length[0])) end
end
local mutations, caught, shown, tried = {}, {}, {}, {}
local manual, generated = 0,tonumber(os.getenv("POB_TRIGGER_GENERATED") or "0")
local plan = os.getenv("POB_TRIGGER_MUTATIONS") or ""
if plan~="" then
	ffi.cdef[[void pob_trigger_mutant(uint32_t); uint32_t pob_trigger_next(void);]]
	for id,label in plan:gmatch("(%d+)=([^;]+);") do
		manual=manual+1
		mutations[label]=mutations[label] or {}
		table.insert(mutations[label],tonumber(id))
	end
end
local function generatedChecks(label,expected,compare)
	while true do
		local id=lib.pob_trigger_next()
		if id==0 then break end
		if not shown[id] then
			tried[id]=true
			lib.pob_trigger_mutant(id)
			local diff=compare()
			if diff and diff:find("panicked") then error("mutant panic "..id.." "..label) end
			if diff~=expected then shown[id]=true end
		end
	end
	lib.pob_trigger_mutant(0)
end

-- Compare every key and accumulated value in traversal order. Also run
-- the original refund block separately to see averageCost even when the
-- cooldown cap hides it. In this probe the skills are already numeric costs.
local function probe(keys,expected,sums)
	local input,output=ffi.new("double[?]",#keys,keys),ffi.new("double[?]",#expected,expected)
	local function compare()
		local err=lib.pob_trigger_refunds(input,#keys,output,#expected,sums,length)
		if err~=nil then return ffi.string(err,tonumber(length[0])) end
	end
	local err=compare()
	if err then error(err) end
	if generated>0 then generatedChecks("refund probe",nil,compare) end
end
local function order(keys)
	local t,result={},{}
	for i,k in ipairs(keys) do t[k]=(t[k] or 0)+i end
	for k,v in pairs(t) do
		result[#result+1]=k
		result[#result+1]=v
	end
	return result
end
local block = assert(source:match("(local refunds = .-)\n%s*output%.EnergyPerSecond ="))
local sums = assert(loadstring([[
local m_ceil = math.ceil
local function calcSocketedSkillEnergy(cost) return cost end
return function(refundChance,consumeHalfChance,maxEnergy,energyPerEvent,keepExcessEnergy,triggeredSkills)
]]..block..[[
return events,averageCost
end]],"@pinned/refunds.lua"))()
local function probeRefunds()
	local enabled = jit.status()
	-- Require real traces from both loops on the second pass.
	local compiled,active={},{}
	local function trace(what,id,func)
		if what=="start" then active[id]=func
		elseif what=="stop" and active[id] then compiled[active[id]]=true end
	end
	for pass=1,2 do
		if pass==1 then jit.off() else jit.on() jit.attach(trace,"trace") end
		local seed=99171
		local function rand(n)
			seed=seed*16807%2147483647
			return seed%n
		end
		for n=1,81 do
			for i=1,64 do
				local keys={}
				for j=1,n do
					local k=j-1
					if i%8==1 then k=k*4096+rand(4096)
					elseif i%4==1 then k=k*4096
					elseif i%4==2 then k=k+rand(1000)/1000
					elseif i%4==3 then k=(k-40)/4 end
					keys[j]=k
					local r=1+rand(j)
					keys[j],keys[r]=keys[r],keys[j]
				end
				-- Repeat writes after collisions and resizes, including key zero.
				for j=1,n,4 do keys[#keys+1]=keys[1+rand(n)] end
				probe(keys,order(keys),false)
			end
		end
		local chances={0,9,12,15,20,25,35,40,50,100}
		for n=1,4 do
			for _,r in ipairs(chances) do
				for _,h in ipairs(chances) do
					for j=1,16 do
						local costs,total={},0
						for k=1,n do
							costs[k]=(1+rand(200))/100*(1000/({10,13,100})[1+rand(3)])
							total=total+costs[k]
						end
						local energy,keep=(1+rand(3000))/100,j%2==0
						local expected={sums(r/100,h/100,total,energy,keep,costs)}
						probe({r/100,h/100,total,energy,keep and 1 or 0,unpack(costs)},expected,true)
					end
				end
			end
		end
	end
	jit.attach(trace)
	assert(compiled[order] and compiled[sums],"missing LuaJIT refund traces")
	if not enabled then jit.off() end
end
probeRefunds()

local function verify(label,bytes,words,after,expected)
	local sample=generated>0 and (not label:match("^mix ") or tonumber(label:match("(%d+)$"))<=45)
	if sample then lib.pob_trigger_mutant(0) end
	local err=check(bytes,words,after)
	if err~=expected then error(label.." "..tostring(err).." expected "..tostring(expected)) end
	if sample then
		generatedChecks(label,expected,function() return check(bytes,words,after) end)
	end
	for _,id in ipairs(mutations[label] or {}) do
		lib.pob_trigger_mutant(id)
		local diff=check(bytes,words,after)
		lib.pob_trigger_mutant(0)
		if diff==expected or (diff and diff:find("panicked")) then
			error(("mutant %d at %s: %s"):format(id,label,tostring(diff)))
		end
		caught[#caught+1]=id
		assert(check(bytes,words,after)==expected,"mutation leaked")
	end
end

local hook
local count = 0
local function pure(label, env, sources, rate, buildup, time, cap)
	local actor, list, c, other = env.player, env.player.activeSkillList, sources[1], sources[2]
	local ctx = context(env,actor,sources)
	local bytes = pack(ctx)
	local words, put, value, cached = attach(ctx)
	cached(c) put(other and 1 or 0)
	if other then cached(other) end
	value(rate) value(buildup) value(time) value(cap)
	local at, n = #words+1, 0
	put(0)
	local function result(x) value(x) n = n+1 end
	local meta = list[2].skillData
	debug.sethook(hook,"l")
	local _, rounded = calcSkillCooldown(list[1].skillModList,list[1].skillCfg,list[1].skillData)
	result(rounded)
	result(ct.socketed(list[1]))
	local total, skills = ct.maximum(env,list[2])
	result(total) result(#skills)
	for _, skill in ipairs(skills) do result(cacheSkillUUID(skill,env)) end
	for _, crit in ipairs({true,false}) do
		result(ct.damage(c.Env.player.output,crit and "StoredCritAvg" or "StoredCombinedAvg",c.ActiveSkill.skillData))
		local energy, hits = ct.hit(env,c,meta,{onCrit=crit,energyStat=crit and "energyPerPowerOnCrit" or "energyPerPowerOnMeleeHit"},cap)
		result(energy) result(hits)
	end
	result(ct.freeze(rate,buildup,time))
	local energy, hits = ct.ailment(env,c,meta,{},cap)
	result(energy) result(hits)
	result(ct.rounded(rate,buildup))
	local _, blocks = ct.block(env,actor,meta)
	result(blocks)
	result(ct.alignment(rate,time,buildup,cap))
	for _, cmp in ipairs(ct.compare) do result(not not cmp(c,other)) end
	debug.sethook()
	words[at] = n
	verify(label,bytes,words)
	count = count+1
end


-- As in shadow_offence.lua, reserve the original identities in the second
-- pack before visiting any of the new keys and rows.
local function packAfter(ctx)
	local a, lists = ctx.a, {}
	for i, k in ipairs({"strings","refs"}) do
		local t = {}
		for j=0,a[k].n-1 do t[j+1] = a[k].list[j] end
		lists[i] = {type="MonsterTag",monsterTagList=t}
	end
	local store = new("ModList"):ModList()
	store.actor = ctx.root
	store:NewMod("ShadowTexts","LIST",true,nil,0,0,unpack(lists))
	for i=1,a.rows.n-1 do store:AddMod(a.rows.list[i]) end
	local handle = api.pack(store, ctx.stores, ctx.cfgs)
	assert(not handle.broken,handle.broken)
	for _, k in ipairs({"strings","refs","rows","stores","actors","items","links","conditions","stats","skillTypes","gemTags","baseFlags","searches"}) do
		for i=(k=="rows" or k=="stores") and 1 or 0,a[k].n-1 do
			assert(a[k].list[i]==handle.arena[k].list[i],"renumbered "..k.." "..i)
		end
	end
	return packed
end

local labels, calls, refusals, faults = {}, 0, 0, 0
local multi, declined, real = 0,0,0
local rates={}
local observed
hook = function(_,line)
	if debug.getinfo(2,"S").source ~= "@pinned/CalcTriggers.lua" then return end
	seen[line]=true
	if not observed then return end
	if line==428 then observed.kind=0 end
	if line==297 or line==341 or line==789 or line==1095 then
		local key = line==297 and "skill" or "source"
		for i=1,100 do
			local name, skill = debug.getlocal(2,i)
			if not name then break end
			if name==key then
				local id = skill and assert(index(observed.skills,skill))-1 or NONE
				if line==297 then table.insert(observed.asked,id)
				else observed.source=id end
				return
			end
		end
		error("missing local "..key)
	end
end

local function run(label,env,sources,expected,options)
	options = options or {}
	assert(not labels[label], label)
	labels[label] = true
	local actor, list = options.actor or env.player, env.player.activeSkillList
	local cached = {}
	local location=options.location or 1
	local global = {}
	local old = GlobalCache.cachedData[env.mode]
	GlobalCache.cachedData[env.mode] = global
	if not options.noCache then env.triggerSourceCache={} end
	for i,c in ipairs(sources) do
		local uuid=cacheSkillUUID(list[i+2],env)
		if c then cached[uuid]=c end
		if location==1 then env.triggerSourceCache[uuid]=c end
		if location==2 then global[uuid]=c end
	end
	if options.nested then cached.nested=options.nested end
	local ctx = context(env,actor,cached)
	ctx.omit=options.omit
	local bytes = pack(ctx)
	local words, put, value, send = attach(ctx)
	put(env.triggerSourceCache and 1 or 0) put(env.mode=="CALCULATOR" and 1 or 0)
	put(#sources)
	for i,c in ipairs(sources) do
		put(ctx.a.strings.map[cacheSkillUUID(list[i+2],env)])
		put(c and 1 or 0)
		if c then send(c) end
		put(location)
	end
	local parent,child=cacheSkillUUID(list[3],env),cacheSkillUUID(list[4],env)
	put(options.nested and 1 or 0)
	if options.nested then
		put(ctx.a.strings.map[parent]) put(ctx.a.strings.map[child]) send(options.nested)
	end
	observed = {skills=ctx.skills,asked={},kind=actor.mainSkill.activeEffect.grantedEffect.id=="PlagueBearerNovaPlayer" and 2 or 1}
	local builds={}
	own.buildActiveSkill=function(e,mode,s,uuid,limits)
		assert(mode==env.mode and uuid==cacheSkillUUID(s,e))
		local limited=next(limits)
		assert(limits[limited]==true and not next(limits,limited))
		if e~=env then
			assert(uuid==child and limited==parent and e.limitedSkills[cacheSkillUUID(env.player.mainSkill,env)])
			global[uuid]=assert(options.nested)
			return
		end
		builds[#builds+1]={index(ctx.skills,s)-1,ctx.a.strings.map[limited]}
		if options.nested and uuid==parent then
			-- A fresh build has the caller's main skill limited. Asking for
			-- B inside A adds A to that list and populates the shared cache.
			local inner=setmetatable({player={mainSkill=s},limitedSkills=limits},{__index=env})
			inner.triggerSourceCache={}
			local outer=observed
			observed=nil
			assert(ct.get(inner,list[4])==options.nested)
			observed=outer
		end
		global[uuid]=cached[uuid]
	end
	debug.sethook(hook,"l")
	local has,living = own.hasTriggerConfig(actor.mainSkill),own.isLivingLightningSkill(actor.mainSkill)
	if options.bolt then
		observed.kind=own.canTriggerLivingBolt(env,actor.mainSkill) and 4 or 3
	elseif options.raises then
		local ok,why=pcall(own.triggers,env,actor)
		assert(not ok and tostring(why):find(options.raises,1,true),label.." wrong Lua error "..tostring(why))
	else
		own.triggers(env,actor)
	end
	debug.sethook()
	own.buildActiveSkill=nil
	GlobalCache.cachedData[env.mode]=old
	if options.nested then
		local rebuild=env.mode=="CALCULATOR"
		assert(#builds==(rebuild and 2 or 1) and observed.source==(rebuild and 2 or 3),label)
		assert(global[child]==(rebuild and sources[2] or options.nested))
	end
	put(#observed.asked)
	for _, id in ipairs(observed.asked) do put(id) end
	put(#builds)
	for _,pair in ipairs(builds) do put(pair[1]) put(pair[2]) end
	put(#sources)
	for i=1,#sources do
		local uuid=cacheSkillUUID(list[i+2],env)
		put(ctx.a.strings.map[uuid])
		put(env.triggerSourceCache and env.triggerSourceCache[uuid] and 1 or 0)
		put(global[uuid] and 1 or 0)
	end
	put(has and 1 or 0) put(living and 1 or 0)
	put(observed.kind) put(observed.source or NONE)
	observed=nil
	local after = packAfter(ctx)
	verify(label,bytes,words,after,expected)
	if expected then refusals=refusals+1 else calls=calls+1 end
	if actor.mainSkill.triggeredBy then
		local _,skills=ct.maximum(env,list[2])
		local n=label:match("^real (%d)")
		if n then
			assert(#skills==tonumber(n) and not expected and actor.output.EnergyPerSecond>0,label)
			rates[label]=actor.output
			real=real+1
		end
		if #skills>1 then
			multi=multi+1
			if expected then declined=declined+1 end
		end
	end
	if label=="SupportMetaCastOnCritPlayer" then
		local sd,out,mods=actor.mainSkill.skillData,actor.output,actor.mainSkill.skillModList
		local function plant(t,k,x)
			local old=t[k]
			t[k]=x
			local diff=check(bytes,words,packAfter(ctx))
			t[k]=old
			assert(diff and not diff:find("refused") and not diff:find("panicked"), "missed fault "..k)
			faults=faults+1
		end
		plant(sd,"triggered",false)
		plant(sd,"triggerSourceUUID","Speed")
		plant(sd,"ignoresTickRate",false)
		plant(out,"TriggerRateCap",0)
		plant(out,"SkillTriggerRate",nil)
		local bits=ffi.new("PobDataNumber")
		bits.number=out.EnergyPerSecond
		bits.words[0]=bit.bxor(bits.words[0],1)
		plant(out,"EnergyPerSecond",bits.number)
		local m=mods[#mods-1]
		plant(m,"flags",0)
		plant(m,"keywordFlags",0)
		plant(m,"source","Speed")
		plant(m,"value",4)
		plant(m,1,{type="Condition",var="MainHandAttack"})
		mods[#mods-1],mods[#mods]=mods[#mods],mods[#mods-1]
		assert(check(bytes,words,packAfter(ctx)),"missed mod order")
		mods[#mods-1],mods[#mods]=mods[#mods],mods[#mods-1]
		faults=faults+1
		assert(not check(bytes,words,packAfter(ctx)),"fault leaked")
	end
end
-- Fixture runs use Lua's real buildActiveSkill. Save the three writable
-- tables at entry so the pack can also include the independent source
-- results once they are available. No Lua operation is replayed.
local function copy(t)
	local c={}
	for k,v in pairs(t) do c[k]=v end
	return setmetatable(c,getmetatable(t))
end
local fixture, compared, visits = "", {}, 0
local original=calcs.triggers
local function live(env,actor)
	visits=visits+1
	if not actor then return original(env,actor) end
	local main=actor.mainSkill
	if ct.flags(env,main).disable or not (own.hasTriggerConfig(main) or (main.triggeredBy and main.skillData.energyPerCastTimeMs)) then
		return original(env,actor)
	end
	local list=env.player.activeSkillList
	local beforeOut,beforeData,beforeMods=copy(actor.output),copy(main.skillData),copy(main.skillModList)
	local global=GlobalCache.cachedData[env.mode]
	local localCache=env.triggerSourceCache
	local locations={}
	for _,s in ipairs(list) do
		local uuid=cacheSkillUUID(s,env)
		locations[uuid]=localCache and localCache[uuid] and (global[uuid] and 4 or 1) or global[uuid] and 2 or 0
	end
	local builds={}
	observed={skills=list,asked={},kind=main.activeEffect.grantedEffect.id=="PlagueBearerNovaPlayer" and 2 or 1}
	own.buildActiveSkill=function(e,mode,s,uuid,limits)
		assert(e==env and mode==env.mode and uuid==cacheSkillUUID(s,e))
		local limited=next(limits)
		assert(limits[limited]==true and not next(limits,limited))
		builds[#builds+1]={index(list,s)-1,limited}
		debug.sethook()
		local parent=observed
		observed=nil
		own.buildActiveSkill=nil
		calcs.buildActiveSkill(e,mode,s,uuid,limits)
		observed=parent
		debug.sethook(hook,"l")
	end
	local buildSource=own.buildActiveSkill
	-- Nested calculations can themselves call triggers.
	local function buildWithCache(...)
		buildSource(...)
		own.buildActiveSkill=buildWithCache
	end
	own.buildActiveSkill=buildWithCache
	debug.sethook(hook,"l")
	own.triggers(env,actor)
	debug.sethook()
	own.buildActiveSkill=nil
	local cached,uuids={},{}
	for uuid in pairs(locations) do
		local c=localCache and localCache[uuid] or global[uuid]
		if c and c.ActiveSkill and c.Env then
			cached[uuid]=c
			uuids[#uuids+1]=uuid
		end
	end
	local out,sd,mods=actor.output,main.skillData,main.skillModList
	actor.output,main.skillData,main.skillModList=beforeOut,beforeData,beforeMods
	local ctx=context(env,actor,cached)
	local bytes=pack(ctx)
	local words,put,value,send=attach(ctx)
	put(localCache and 1 or 0) put(env.mode=="CALCULATOR" and 1 or 0)
	put(#uuids)
	for _,uuid in ipairs(uuids) do
		put(ctx.a.strings.map[uuid]) put(1) send(cached[uuid]) put(locations[uuid])
	end
	put(0) -- no synthetic nested build
	put(#observed.asked)
	for _,id in ipairs(observed.asked) do put(id) end
	put(#builds)
	for _,pair in ipairs(builds) do put(pair[1]) put(ctx.a.strings.map[pair[2]]) end
	put(#observed.asked)
	for _,i in ipairs(observed.asked) do
		local uuid=cacheSkillUUID(list[i+1],env)
		put(ctx.a.strings.map[uuid])
		put(localCache and localCache[uuid] and 1 or 0)
		put(global[uuid] and 1 or 0)
	end
	put(own.hasTriggerConfig(main) and 1 or 0) put(own.isLivingLightningSkill(main) and 1 or 0)
	put(observed.kind) put(observed.source or NONE)
	observed=nil
	actor.output,main.skillData,main.skillModList=out,sd,mods
	ctx.frames[beforeData].output=sd
	-- Keep the same store identity for the second pack.
	assert(#mods>=#beforeMods)
	for i=1,#mods do beforeMods[i]=mods[i] end
	local err=check(bytes,words,packAfter(ctx))
	if err then error(fixture.." "..main.activeEffect.grantedEffect.id.." "..err) end
	compared[fixture]=(compared[fixture] or 0)+1
end

local function fixtures()
	local stat
	for i, entry in ipairs(data.powerStatList) do if entry.stat=="CombinedDPS" then stat=i end end
	calcs.triggers=live
	for _,entry in ipairs(files) do
		fixture=entry[1]
		local prev=visits
		local calc=init(entry[2],-assert(stat))
		calc("")
		assert(visits>prev,fixture.." did not call triggers")
	end
	calcs.triggers=original
	local summary={}
	for name,n in pairs(compared) do summary[#summary+1]=name.."="..n end
	table.sort(summary)
	return #files.." fixtures, "..visits.." calls, "..table.concat(summary,", ")
end

-- Rerun the realistic grid on fresh inputs with the entire pinned
-- handler JIT-enabled and no coverage hook. The first pass has already
-- compared the complete interpreted state with Rust.
local function compiledGrid(grid)
	local hot={}
	local chunk=assert(loadstring(source.."\nreturn metaGemTriggerHandler","@hot/CalcTriggers.lua"))
	setfenv(chunk,setmetatable({require=function(name)
		assert(name=="Modules.CalcBase")
		return hot
	end},{__index=_G}))
	local handler=chunk()
	local traced,active=false,{}
	local function trace(what,id,func)
		if what=="start" then active[id]=func
		elseif what=="stop" and active[id]==handler then traced=true end
	end
	local enabled=jit.status()
	jit.on()
	jit.attach(trace,"trace")
	grid(function(label,env,sources)
		local actor=env.player
		env.triggerSourceCache={}
		for i,c in ipairs(sources) do
			env.triggerSourceCache[cacheSkillUUID(actor.activeSkillList[i+2],env)]=c
		end
		hot.triggers(env,actor)
		local expected=assert(rates[label])
		for _,key in ipairs({"EnergyPerSecond","MaxEnergy","TriggerRateCap","SkillTriggerRate"}) do
			local a,b=ffi.new("PobDataNumber"),ffi.new("PobDataNumber")
			a.number,b.number=expected[key],actor.output[key]
			assert(a.words[0]==b.words[0] and a.words[1]==b.words[1],label.." JIT "..key)
		end
		rates[label]=nil
	end)
	jit.attach(trace)
	if not enabled then jit.off() end
	assert(traced and not next(rates),"missing compiled handler or unmatched cases")
end

cases(pure,run,ct,compiledGrid)
for _,group in ipairs({ct.config,ct.meta}) do
	for id in pairs(group) do assert(labels[id],"untested config "..id) end
end
local report=fixtures()
table.sort(caught)
for i,id in ipairs(caught) do assert(i==id,"missing mutation "..i) end
debug.sethook()
local lines,missed={},{}
for i=manual+1,manual+generated do
	assert(tried[i],"unexercised mutation "..i)
	if not shown[i] then missed[#missed+1]=i end
end
for n=1,1189 do if seen[n] then lines[#lines+1]=n end end
return report.."\n"..("pure %d compared %d refused %d faults %d multi %d declined %d real %d mutants %d\n%s"):format(count,calls,refusals,faults,multi,declined,real,#caught,table.concat(lines,",")).."\n"..table.concat(missed,",").."\n"
