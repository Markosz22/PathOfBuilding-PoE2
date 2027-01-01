"""Compile a disposable copy. The unmodified path has to pass every shadow
case and fixture. Switch on a single mistake for its witness, then switch it
off and compare again. Never mutate the worktree sources or the Lua oracle.
"""
from pathlib import Path
import os
import re
import shutil
import subprocess

from shadow_trigger import run

ROOT = Path("native/target/trigger-mutants")
MAIN, ENERGY, META, DEFAULT, SHADOW = ("trigger_rates.rs", "trigger_rates/energy.rs",
                                       "trigger_rates/meta.rs", "trigger_rates/default.rs",
                                       "trigger_rates/shadow.rs")
TABLE = "trigger_rates/table.rs"
CRIT, FLARE = "SupportMetaCastOnCritPlayer", "TriggeredManaFlarePlayer"

# file, unique original, replacement (M is true only for this mutation), witness
MUTATIONS = [
    (ENERGY, "added * per_second * 2.0", "added * per_second * (if M {1.0} else {2.0})", "pure Average"),
    (ENERGY, "!skill.flags.disable.truthy()", "(M || !skill.flags.disable.truthy())", "pure SpellProjectile"),
    (ENERGY, "Ok((main + off) / 2.0)", "Ok((main + off) / (if M {1.0} else {2.0}))", "pure Average"),
    (ENERGY, "if fixed.truthy()", "if !M && fixed.truthy()", "pure Spell"),
    (ENERGY, "min(min(base, power), cap)", "if M {base} else {min(min(base, power), cap)}", "pure Average"),
    (ENERGY, "i + 1 - first", "i + (if M {2} else {1}) - first", "pure Average"),
    (ENERGY, "hit + needed - 1.0", "hit + needed - (if M {0.0} else {1.0})", "pure Average"),
    (ENERGY, "shock + ignite + freezes", "shock + ignite + (if M {0.0} else {freezes})", "pure Average"),
    (ENERGY, "energy * mult * 100.0", "energy * mult * (if M {99.0} else {100.0})", "pure Average"),
    (ENERGY, "chance / count / time", "chance / (if M {1.0} else {count}) / time", "pure Average"),
    (MAIN, "current.crit_rate()? > other.crit_rate()?", "current.crit_rate()? > (if M {0.0} else {other.crit_rate()?})", FLARE),
    (MAIN, "speed.num()? > other.rate().or(Value::ZERO).num()?",
     "if M {true} else {speed.num()? > other.rate().or(Value::ZERO).num()?}", "tie fastest"),
    (MAIN, "sum.is_nan() || sum <= 0.0", "!M && (sum.is_nan() || sum <= 0.0)", "elemental only"),
    (MAIN, "(events - 1.0)", "(events - (if M {0.0} else {1.0}))", "average cooldown"),
    (MAIN, "!self.limited.truthy()", "(M || !self.limited.truthy())", "weapon and limit"),
    (MAIN, "f::SKILL_TRIGGERED, Value::Nil", "f::SKILL_TRIGGERED, if M {Value::False} else {Value::Nil}", "no source"),
    (MAIN, "tags: Tags::Of(index)", "tags: if M {Tags::None} else {Tags::Of(index)}", CRIT),
    (MAIN, "flags: row.flags", "flags: if M {0} else {row.flags}", CRIT),
    (MAIN, "|| self.calculator", "|| (!M && self.calculator)", "calculator rebuild"),
    (SHADOW, "global.insert(child, cached);", "if !M {global.insert(child, cached);}", "nested MAIN"),
    (MAIN, "if !self.global.contains_key(&uuid)", "if M || !self.global.contains_key(&uuid)", "nested CALCS"),
    (MAIN, "t.insert(uuid, c);", "if !M {t.insert(uuid, c);}", "cold cache"),
    (MAIN, "if !skill.types.proxy.truthy()", "if !M && !skill.types.proxy.truthy()", "not a bolt"),
    (MAIN, "|| is_living_lightning_skill(s)", "|| (!M && is_living_lightning_skill(s))", "superseded"),
    (MAIN, "c.hands[0], c.hands[1]", "c.hands[0], if M {None} else {c.hands[1]}", "hands only"),
    (MAIN, "!calc.out(c.output, f::TRIGGER_RATE)?.same(Value::ZERO)", "(M || !calc.out(c.output, f::TRIGGER_RATE)?.same(Value::ZERO))", "never fires"),
    (META, "trigger > best_rate", "(if M {trigger >= best_rate} else {trigger > best_rate})", CRIT),
    (META, "metres * (1.0 / time)", "(if M {distance} else {metres}) * (1.0 / time)", "roll action"),
    (META, "if maximum > cap", "if !M && maximum > cap", "invocation short"),
    (META, "if cd > 0.0", "if !M && cd > 0.0", "invocation capped"),
    (META, "if keep", "if !M && keep", "SupportElementalInvocationPlayer"),
    (META, "cost * 3.0 / 4.0", "cost * (if M {2.0} else {3.0}) / 4.0", "half and refund"),
    (META, "next.add(amount + saved, prob * p)?;", "if !M {next.add(amount + saved, prob * p)?;}", "double collision"),
    (DEFAULT, "if self.overlaps", "if !M && self.overlaps", "ElementalStormPlayer"),
    (DEFAULT, "if self.chance_mods", "if !M && self.chance_mods", "copied chance"),
    (DEFAULT, "if env.dual", "if !M && env.dual", "dual crit"),
    (DEFAULT, "if env.average_cooldown", "if !M && env.average_cooldown", "average cooldown"),
    (DEFAULT, "!cd.rounded", "M || !cd.rounded", FLARE),
    (DEFAULT, "Rate::Use => c.speed,", "Rate::Use => if M {c.rate()} else {c.speed},", "DoomBlastPlayer"),
    (DEFAULT, "rate *= overlaps;", "if !M {rate *= overlaps;}", "replacement"),
    (DEFAULT, "1.0 / cast + wait", "1.0 / cast + (if M {0.0} else {wait})", "hexblast"),
    (DEFAULT, "active / interval", "active / (if M {1.0} else {interval})", "cascade"),
    (DEFAULT, "result *= mult;", "if !M {result *= mult;}", "Icy Wave"),
    (DEFAULT, "if dps > best", "if (M && dps >= best) || dps > best", "PlagueBearerNovaPlayer"),
    (DEFAULT, "best * percent / 100.0", "best * percent / (if M {10.0} else {100.0})", "best poison"),
    (DEFAULT, "f::MAX_OF[Damage::Physical], stored", "f::MAX_OF[Damage::Physical], if M {0.0} else {stored}", "best poison"),
    (ENERGY, "let available = if first <= i", "let available = if !M && first <= i", "pure Average"),
    (META, "env.skills[..env.active].iter().enumerate()", "env.skills[..env.active].iter().enumerate().map(|(i,s)| if M {(env.active-1-i,&env.skills[env.active-1-i])} else {(i,s)})", CRIT),
    (DEFAULT, "if eligible(i, s)?", "if (!M || i != 2) && eligible(i, s)?", "tie fastest"),
    (DEFAULT, "&& mult != 1.0", "&& !M && mult != 1.0", "Arcing Bolt"),
    (MAIN, "if let Some(c) = self.local.as_ref().and_then(|t| t.get(&uuid))",
     "if let Some(c) = self.local.as_ref().and_then(|t| t.get(&uuid)).filter(|_| !M)", "local hit"),
    (MAIN, "return Ok(Some(*c));", "return Ok(if M {None} else {Some(*c)});", "attack bolt"),
    (MAIN, "best: Option<Cached>) -> Step<bool> {", "best: Option<Cached>) -> Step<bool> { if M {return Ok(false);}", FLARE),
    # Mutations of every local refusal, including missing inputs and invalid Lua states.
    (ENERGY, 'return Err(Refuse::Unsupported("freeze buildup cannot advance"));',
     'return if M {Ok(0.0)} else {Err(Refuse::Unsupported("freeze buildup cannot advance"))};', "pure Average"),
    (META, "_ => return None,",
     "_ => if M {Kind::Block} else {return None},", "unsupported meta"),
    (META, '.ok_or(Refuse::Unsupported("unknown trigger id"))?',
     '.or(if M {Some(&fake)} else {None}).ok_or(Refuse::Unsupported("unknown trigger id"))?', "unknown id"),
    (TABLE, "if key.is_nan()", "if !M && key.is_nan()", "NaN refund"),
    (MAIN, '_ => return Err(Refuse::Raises("invalid TriggeredSkillMod payload"))',
     '_ => if M {continue} else {return Err(Refuse::Raises("invalid TriggeredSkillMod payload"))}', "bad payload"),
    (MAIN, '.ok_or(Refuse::Unsupported("missing TriggeredSkillMod row"))?',
     '.or(if M {Some(&(0,1))} else {None}).ok_or(Refuse::Unsupported("missing TriggeredSkillMod row"))?', "missing row"),
    (DEFAULT, 'return Err(Refuse::Raises("missing hand for double hit"));',
     'return if M {Ok(100.0)} else {Err(Refuse::Raises("missing hand for double hit"))};', "missing hand"),
    (DEFAULT, '_ => return Err(Refuse::Unsupported("invalid Plague Bearer source"))',
     '_ => if M {From::Nothing} else {return Err(Refuse::Unsupported("invalid Plague Bearer source"))}', "bad mod source"),
    (SHADOW, '.ok_or(Refuse::Unsupported("source input unavailable"))',
     '.or(if M {Some(None)} else {None}).ok_or(Refuse::Unsupported("source input unavailable"))', "missing source input"),
]

# The guard records the places reached by a healthy call. The same input
# then tests each unresolved fault in those places, one at a time.
SELECT = """
thread_local! {
    static ACTIVE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static SEEN: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn mutant(n:u32)->bool {
    let active=ACTIVE.get();
    if active==0 && n>MANUAL {
        SEEN.with_borrow_mut(|v| if !v.contains(&n) {v.push(n)});
    }
    active==n
}
#[unsafe(no_mangle)]
pub extern "C" fn pob_trigger_mutant(n:u32) {
    if n==0 {SEEN.with_borrow_mut(|v|v.clear());}
    ACTIVE.set(n)
}
#[unsafe(no_mangle)]
pub extern "C" fn pob_trigger_next()->u32 {
    SEEN.with_borrow_mut(|v|v.pop().unwrap_or(0))
}
fn bound(wrong:bool,op:fn(f64,f64)->f64,x:f64,y:f64)->f64 {
    if wrong {if op(1.,2.)==1. {max(x,y)} else {min(x,y)}} else {op(x,y)}
}
trait Rounding {
    fn unless(self,skip:bool,op:fn(f64)->f64)->f64;
}
impl Rounding for f64 {
    fn unless(self,skip:bool,op:fn(f64)->f64)->f64 {if skip {self} else {op(self)}}
}
trait Toggle {fn flip(self,wrong:bool)->bool;}
impl Toggle for Value {fn flip(self,wrong:bool)->bool {self.truthy()!=wrong}}
"""
# The first group is replaced. @ expands recursively, including inner sites.
PATTERNS = [
    ("name", r"\b(n::[A-Z_0-9]+)", "(if M {supername::NIL} else {@})"),
    ("field", r"\b(f::[A-Z_0-9]+(?:\[[^\]]+\])?)", "(if M {f::LIFE} else {@})"),
    ("number", r"(?<![\w.])(\d+(?:\.\d+|e-\d+))\b(?!\.\d)", "(if M {@ + 0.75} else {@})"),
    ("missing", r"\.or\((Value::ZERO)\)", "if M {Value::Num(7.5)} else {@}"),
    ("missing", r"\b(f64::INFINITY)", "(if M {0.25} else {@})"),
    ("cfg", r"(Some\((?:[\w.]+\.cfg|env.dodge_cfg)\))", "(if M {None} else {@})"),
    ("cfg", r"(?<=, )(cfg)(?=, &\[|,?\))", "(if M {None} else {@})"),
    ("cfg", r"\b(None)(?=,\s*&\[n::)", "(if M {calc.over.cfgs.packed(0)} else {@})"),
    ("store", r"\b((?:[\w.]+\(\)\.[\w.]+\.|[\w.]+\.)?(?:mods|env\.actor|env\.player|env\.global|db))(?=,)",
     "(if M {Db(0)} else {@})"),
    ("condition", r"\bif (?!let\b)([^{};]*?) \{", "(M != (@))"),
    ("truth", r"(\.truthy\(\))", ".flip(M)"),
    ("write", r"((?:calc|self)\.(?:set_out|new_mod)\([^;]*?\)\?;)", "if !M { @ }"),
    ("bound", r"(?<![\w.])((?:min|max)\()", "bound(M, OP, "),
    ("round", r"(\.(?:floor|ceil|sqrt)\(\))", ".unless(M,f64::OP)"),
    ("cast", r"\b(round\()", "(if M {std::convert::identity::<f64>} else {round})("),
    ("bool", r"\b(true|false)(?=[,;)])", "(M != @)"),
]


# Swap each store with both alternatives, independently at every call.
# Keep the original empty-store and flag mutations at these same sites.
SWAPS = [
    ("swap", r"\b(env\."+src+r")\b", "(if M {env."+dst+"} else {@})")
    for src in ("player", "actor", "global")
    for dst in ("player", "actor", "global") if src != dst
] + [
    ("swap", r"\b(env\.player_main_uuid)", "(if M {env.main().uuid} else {@})"),
    ("swap", r"\b(c\.active\.mods)", "(if M {s.of.mods} else {@})"),
    ("swap", r"\b(s\.of\.data)(?=, f::SKILL_DOUBLE_HITS)", "(if M {c.active.data} else {@})"),
]


# Only change layout decisions with valid chains. An arbitrary pointer
# change could loop forever during collision resolution.
LAYOUT = [
    ("vec![Some(1.0)]", "vec![Some(if M {0.0} else {1.0})]"),
    ("let bits = key.to_bits()", "let bits = if M {key.trunc()} else {key}.to_bits()"),
    ("hi.rotate_left(14)", "hi.rotate_left(if M {13} else {14})"),
    ("hi.rotate_left(19)", "hi.rotate_left(if M {18} else {19})"),
    ("lo.rotate_left(13)", "lo.rotate_left(if M {12} else {13})"),
    ("2 * sum >", "2 * sum + usize::from(M) >"),
    ("*self.entry(key) += value;", "if M {*self.entry(key) = value;} else {@}"),
    ("hashed.next_power_of_two().max(2)", "hashed.next_power_of_two().max(if M {4} else {2})"),
    ("old.into_iter().flatten()", "{let mut old=old; if M {old.reverse();} old.into_iter().flatten()}"),
    ("self.hash.iter().flatten().map(|n| (n.key, n.value))",
     "{let mut v:Vec<_>=self.hash.iter().flatten().map(|n| (n.key,n.value)).collect(); if M {v.reverse();} v}"),
    ("self.hash[self.free] = Some(node);", "self.hash[self.free] = Some(if M {Node{value:0.0,..node}} else {node});"),
    ("*self.entry(node.key) = node.value;", "*self.entry(node.key) = if M {0.0} else {node.value};"),
]


def inject(file, body, faults):
    spans = []
    for i, (name, old, new, _) in enumerate(MUTATIONS, 1):
        if name != file:
            continue
        if body.count(old) != 1:
            raise SystemExit(f"{file} mutation {i} occurs {body.count(old)} times: {old}")
        at = body.index(old)
        spans.append((at, at + len(old), i, new))
    manual = spans.copy()
    patterns = PATTERNS if file != SHADOW else []
    if file in (META, DEFAULT):
        patterns = patterns + SWAPS
    if file == MAIN:
        patterns = patterns + [("swap", r"(self\.types\.inbuilt\.truthy\(\))", "(!M && @)")]
    if file == TABLE:
        patterns = []
        for old, new in LAYOUT:
            if body.count(old) != 1:
                raise SystemExit(f"missing layout mutation {old}")
            patterns.append(("layout", "(" + re.escape(old) + ")", new))
    for what, pattern, replacement in patterns:
        for match in re.finditer(pattern, body):
            a, b = match.span(1)
            line = body[body.rfind("\n", 0, a)+1:body.find("\n", a)].strip()
            original = body[a:b]
            if line.startswith("//") or any(a < end and b > start for start, end, _, _ in manual):
                continue
            if what == "condition" and ("let " in original or "available.is_finite" in original):
                continue  # let-chains bind locals, the loop guard has its own safe manual fault
            if what == "store" and line.startswith(("use ", "pub ")):
                continue
            if what == "number" and line.startswith("let mut expiries"):
                continue  # array initialization overwritten before use
            if what == "cast" and a and body[a-1].isalnum():
                continue
            new = replacement.replace("OP", original.strip(".()")).replace("supername", "crate::calc::names::Name")
            faults.append((file, body.count("\n", 0, a)+1, what, original, line))
            spans.append((a, b, len(MUTATIONS)+len(faults), new))
    spans.sort(key=lambda t: (t[0], -t[1]))

    def emit(start, end):
        result = []
        while spans and spans[0][0] < end:
            a, b, i, replacement = spans.pop(0)
            if a < start or b > end:
                raise SystemExit(f"Overlapping mutation at {body[a:b]}")
            result.append(body[start:a])
            replacement = re.sub(r"\bM\b", f"crate::calc::trigger_rates::mutant({i})", replacement)
            result.append(replacement.replace("@", emit(a, b)))
            start = b
        return "".join(result) + body[start:end]

    text = emit(0, len(body))
    if file == MAIN:
        text += SELECT + f"\nconst MANUAL:u32={len(MUTATIONS)};\n"
    if file == META:
        text = text.replace("let (id, instance) = env", 'let fake=("SupportMetaCastOnBlockPlayer".to_owned(),Value::Nil); let (id, instance) = env')
    return text


def plant():
    ROOT.mkdir(parents=True, exist_ok=True)
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copyfile(Path("native", name), ROOT / name)
    shutil.copytree("native/src", ROOT / "src", dirs_exist_ok=True)
    calc = ROOT / "src/calc"
    faults = []
    for file in (MAIN, ENERGY, META, DEFAULT, SHADOW, TABLE):
        body = (calc / file).read_text(encoding="utf-8")
        (calc / file).write_text(inject(file, body, faults), encoding="utf-8")
    swaps = sum(kind == "swap" for _, _, kind, _, _ in faults)
    if swaps != 26:
        raise SystemExit(f"expected 26 independent source and store swaps, got {swaps}")
    target = ROOT / "target"
    subprocess.run(["cargo", "build", "--release", "--locked", "--jobs", "2",
                    "--manifest-path", str(ROOT / "Cargo.toml"), "--target-dir", str(target)],
                   check=True, env=dict(os.environ, RUSTFLAGS="-Awarnings"))
    return target / "release/pob_power.dll", faults


def audit(dll, faults):
    missed = run(dll, [entry[3] for entry in MUTATIONS], len(faults))
    # Identify the exact site, including which of two identical literals
    # on the same line. A new survivor or a disappeared exemption fails.
    equal = {}
    for file, line, index, reason in [
        (ENERGY, "let (mut first, mut hit, mut start) = (0, 0.0, 0.0);", 1,
         "measureStart is always assigned at freeze 33 before its only read"),
        (META, "let mut best_rate = 0.0;", 0,
         "the first eligible event wins regardless of best_rate, then overwrites it"),
    ]:
        ids = [i for i, (f, _, kind, text, row) in enumerate(faults, len(MUTATIONS)+1)
               if (f, kind, text, row) == (file, "number", "0.0", line)]
        equal[ids[index]] = reason
    print(len(faults), "generated,", len(MUTATIONS)+len(faults)-len(missed), "caught")
    for number in missed:
        print(number, *faults[number-len(MUTATIONS)-1], equal.get(number, "MISSED"))
    if set(missed) != equal.keys() or len(faults) < 510:
        raise SystemExit("Unexpected mutation result")


if __name__ == "__main__":
    audit(*plant())
