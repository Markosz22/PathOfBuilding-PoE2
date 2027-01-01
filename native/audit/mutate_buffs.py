"""Plant independent buff calculation faults in a private build, one active per call."""
from pathlib import Path
import os
import re
import shutil
import subprocess

import shadow_buffs


# Each baseline call reports the sites it actually visited. Retest the
# same input against the same live Lua result with one such site changed.
SWITCH = """
thread_local! {
    static FAULT: std::cell::Cell<u32> = const {std::cell::Cell::new(0)};
    static HIT: std::cell::RefCell<[bool; 512]> = const {std::cell::RefCell::new([false; 512])};
}

fn fault(i: u32) -> bool {
    if FAULT.get() == 0 {
        HIT.with_borrow_mut(|hits| hits[i as usize] = true);
    }
    FAULT.get() == i
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_buffs_fault(id: u32) {
    FAULT.set(id);
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_buffs_hits(out: &mut [u8; 512]) {
    HIT.with_borrow_mut(|hits| {
        for (x, y) in out.iter_mut().zip(hits) {
            *x = u8::from(*y);
            *y = false;
        }
    });
}
"""

# In addition to each bound name, literal and error, target aliasing,
# branch precedence, rounding, key order and slot choice.
SPECIAL = {
    "buffs.rs": [
        ("!skill.remnants", "skill.remnants"), ("skill.disabled", "!skill.disabled"),
        ("!s.affects_enemies", "s.affects_enemies"),
        ("base <= 0.0", "base < 0.0"), ("stacks <= 0.0", "stacks < 0.0"),
        ("gain > 0.0", "gain >= 0.0"), ("!allies.truthy()", "allies.truthy()"),
        ("row.flags", "1"), ("row.keywords", "1"),
        ("s.herald", "!s.herald"), ("s.aura", "!s.aura"),
        ("work.heralds.clear()", "()"), ("g.not_buff = false", "()"),
    ],
    "rows.rs": [
        ("t.unscalable", "!t.unscalable"), ("scale == 1.0", "false"),
        ("v.floor() != v", "v.floor() == v"), ("i32::from(nearest)", "i32::from(!nearest)"),
        ("round_to(v, 2)", "round_to(v, 1)"), ("v.floor()", "v.ceil()"),
        ("a.flags == b.flags", "true"), ("a.keywords == b.keywords", "true"),
        ("a.params == b.params", "true"), ("a.kind == b.kind", "true"),
        ("self.name == other.name", "true"), ("after > before", "after >= before"),
        ("rows[item.template].kind != LIST", "true"),
        ("Some(self.bonus(rows, tags))", "None"),
        ("a.masks == b.masks", "true"), ("rows[old.template].target == Target::Direct", "true"),
    ],
    "apply.rs": [
        ("old.priority < c.priority", "old.priority >= c.priority"),
        ("old.priority < curses[id].priority", "true"),
        ("slots.len() as f64 + 1.0 <= limit", "false"),
        ("skip = true", "skip = false"), ("normal = true", "normal = false"),
        ("priority_slot(&w.curses, &mut w.marks, id, marks)", "priority_slot(&w.curses, &mut w.marks, id, limit)"),
        ("!group.not_buff", "group.not_buff"), ("!payload.only_allies", "payload.only_allies"),
        ("!payload.not_buff", "payload.not_buff"), ("!replace", "replace"),
        ("if curse.buff { db } else { enemy }", "enemy"),
        ("row.name = item.name", "row.name = t.name"),
        ("row.inner = item.value", "row.inner = Value::Nil"),
        ("item.name = name", "item.name = env.rows[payload.row].name"),
        ("w.selected.clear();\n            normal = false", "normal = false"),
        ("indices.push(i)", "indices.insert(0,i)"),
        ("orders.buffs.check(&w.buffs)?", "()"), ("orders.debuffs.check(&w.debuffs)?", "()"),
        ("chosen = Some(i)", "chosen = chosen.or(Some(i))"), ("c.ignore || c.socket.truthy()", "c.ignore"),
        ("s.list.first().is_some_and(|b| b.name == c.name)", "s.list.iter().any(|b| b.name == c.name)"),
        ("calc.sum(enemy, BASE, None, key)? > cap", "calc.sum(enemy, BASE, None, key)? >= cap"),
        ("(i + 1) as f64 >= x", "(i + 1) as f64 > x"),
    ],
    "party.rs": [
        ("a.name == name", "true"), ("a.effect / 100.0", "a.effect"), ("a.effect + inc", "a.effect"), ("calc.more(db, None, names)?", "1.0"),
        ("(1.0 + inc / 100.0) * more", "1.0 + inc / 100.0"), ("immune.truthy()", "false"), ("!env.effective", "false"),
        ("affected(calc, env.enemy, a)?", "affected(calc, db, a)?"), ("affected(calc, db, a)?", "false"),
        ("a.kind == Given::Link", "true"), ("a.kind == Given::Warcry", "false"),
        ("item.bonus(&env.rows, &w.tags).or(1.0.into()).num()?", "1.0"), ("true", "false", "&w.tags, scale, {})"),
        ("Value::True", "Value::Nil"), ("condition(calc, env.enemy, a.affected, true)?", "()"), ("&mut w.debuffs", "&mut w.buffs"),
        ("condition(calc, db, a.affected, true)?", "()"), ("condition(calc, db, key, true)?", "()"),
    ],
    "effects.rs": [
        ("immune.truthy()", "false"), ("x <= mult", "x < mult"), ("x > own", "x >= own"),
        ("b.socket.min(8)", "b.socket"),
        ("ring[0]", "b.slot"), ("b.priority + socket", "socket"),
        ("b.active.then_some(of.cfg)", "None"),
        ("old.value.num()? + item.value.num()?", "item.value.num()?"),
        ("item.shallow = true", "item.shallow = false"),
        ("w.flags[i].buff = Value::True", "w.flags[i].buff = Value::False"),
        ("w.flags[i].debuff = Value::True", "w.flags[i].debuff = Value::False"),
        ("w.flags[i].totem = Value::True", "w.flags[i].totem = Value::False"),
        ("!t.defence", "t.defence"),
        ("round_to(x * scale, 2).trunc()", "x * scale"),
        ("min(x, b.limit.num()?)", "x"), ("mult * stacks", "mult"),
        ("!b.not_player", "b.not_player"), ("!s.totem", "s.totem"),
        ("b.allow_totem", "!b.allow_totem"), ("b.allies", "!b.allies"),
        ("min(power, cap)", "power"), ("min(power, t.limit.num()?)", "power"),
        ("duration / cd", "cd / duration"), ("(base + extra) * mult", "base + extra"),
        ("(p / t.div.num()?).floor()", "p / t.div.num()?"),
        ("!w.warcries.contains(&b.name)", "true"), ("!combustion", "false"),
        ("s.triggered || s.aura", "s.aura"), ("s.mark.truthy()", "!s.mark.truthy()"),
        ("!s.minion", "s.minion"), ("item.scaled(&env.rows, &w.tags, scale, true)?", "item.scaled(&env.rows, &w.tags, scale, false)?"),
        ("b.totem_name", "b.name"), ("env.skills[env.main].of.cfg", "s.of.cfg"),
        ("w.warcries.clear()", "()"), ("w.curse_rows.used = 0", "()"),
        ("w.tags.clone_from(&env.tags)", "if w.tags.is_empty() { w.tags.clone_from(&env.tags) }"),
        ("priority(data, env.ring, s, b)", "priority(data, env.ring, s, b) + 0.0000001"),
        ("s.list.iter().any(|b| b.kind == Kind::AuraDebuff)", "s.list.iter().any(|b| matches!(b.kind, Kind::AuraDebuff | Kind::Debuff))"),
        ("count.truthy() || b.stack.is_some()", "count.truthy()"),
        # Only at this place: the text before and after it
        ("w.extra.clear()", "()", "{};\n        let mult"), ("of.mods", "env.global", "{}, of.cfg, n::EXTRA_AURA_EFFECT"),
        ("Some(of.cfg)", "None", "{},\n                    &[n::CANNOT_INFLICT["), ("Some(cfg)", "None", "{}, &[key]"),
        ("cfg", "None", "db, {}, &[n::SOCKETED_CURSES_ADDITIONAL_LIMIT]"),
        ("None", "cfg", "mods, {}, &[n::CURSES_IGNORE_CURSE_LIMIT]"),
        ("env.enemy.0", "env.global.0", ".get_condition({}, var, false)"),
    ],
}


def plant(path, faults):
    text = path.read_text(encoding="utf-8")
    edits = {}

    def add(start, end, wrong):
        if any(start < j and end > i for i, j in edits):
            return
        edits[start, end] = wrong

    for right, wrong, *place in SPECIAL[path.name]:
        before, after = place[0].split("{}") if place else ("", "")
        sites = [m.start() + len(before) for m in re.finditer(re.escape(before + right + after), text)]
        assert sites, right
        for i in sites:
            add(i, i + len(right), wrong)

    for m in re.finditer(r'\b[cfmn]::[A-Z_0-9]+(?:\[\w+::\w+\])?|\b\d+\.0\b|Refuse::\w+\(\s*"[^"]+"[,]?\s*\)', text):
        s = m[0]
        if s.startswith("Refuse"):
            wrong = 'Refuse::Unsupported("mutant")'
        elif s.endswith(".0"):
            wrong = str(float(s) + 0.75)
        else:
            wrong = {"c": "c::CURSED", "f": "f::LIFE", "m": "m::HERALD", "n": "n::LIFE"}[s[0]]
            if wrong == s:
                wrong = {"m": "m::BUFF_ON_SELF", "c": "c::MARKED"}[s[0]]
        add(m.start(), m.end(), wrong)

    for (i, j), wrong in sorted(edits.items(), reverse=True):
        line = text.count("\n", 0, i) + 1
        right = text[i:j]
        faults.append(f"{path.name}:{line} {right} -> {wrong}")
        either = f"(if fault({len(faults)}) {{ {wrong} }} else {{ {right} }})"
        text = text[:i] + either + text[j:]
    if path.name == "buffs.rs":
        text += SWITCH
    path.write_text(text, encoding="utf-8")


def run():
    base = Path("native/target/buff-mutants")
    src = base / "src"
    shutil.copytree("native/src", src, dirs_exist_ok=True)
    for name in ("Cargo.lock", "Cargo.toml"):
        shutil.copyfile(Path("native", name), base / name)
    faults = []
    for name in SPECIAL:
        plant(src / "calc" / ("" if name == "buffs.rs" else "buffs") / name, faults)
    assert len(faults) == 323, len(faults)
    print(f"{len(faults)} independent mutations")
    subprocess.run(["cargo", "build", "--release", "--locked", "--jobs", "2",
                    "--manifest-path", str(base / "Cargo.toml"), "--target-dir", str(base / "target")],
                   env=dict(os.environ, RUSTFLAGS="-Awarnings"), check=True)
    os.environ.update(POB_BUFFS_DLL=str((base / "target/release/pob_power.dll").resolve()),
                      POB_BUFFS_MUTATIONS=str(len(faults)),
                      POB_BUFFS_REASONS=",".join(str(i) for i, f in enumerate(faults, 1)
                                                 if "Refuse::" in f))
    result = shadow_buffs.run()
    survivors = result.partition("survivors ")[2].strip()
    if not survivors:
        raise SystemExit("missing mutation report")
    if survivors != "none":
        for i in survivors.split(","):
            print(faults[int(i) - 1])
        raise SystemExit("surviving mutations")


if __name__ == "__main__":
    run()
