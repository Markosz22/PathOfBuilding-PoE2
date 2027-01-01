"""Approved differences from pinned upstream. Every other result must match unmodified upstream.

Each entry holds the exact upstream text and its replacement. compare.py applies them to
the isolated upstream copy for the listed builds only, and requires each build to change
when its own entry is taken out. An upstream edit or fix therefore fails the comparison
until the entry is reviewed or removed.

Only the project owner approves an entry. Nothing here can check that, so review any edit
to DEVIATIONS for it.

An entry with candidates changes only multi-node overrides, which neither the build's own
outputs nor its recorded rankings reach. compare.py then also calculates the paths to those
target nodes with node_order.lua in fresh launches, and counts a change there.

Native runs replace buildDamageConversion with Rust. The comparison therefore covers the
Rust version, and bench_offence.lua and TestOffence_spec.lua cover the Lua version.

Run with --export to rebuild the fixtures, or --export followed by names to rebuild only those.
"""
import os
from pathlib import Path
import sys

DEVIATIONS = [
    dict(name="time-lost-cache", fixture="TimeLost", approved="2026-12-19",
         file="src/Modules/CalcSetup.lua", symbol="buildModListForNode",
         reason="The first passive in a Time-Lost jewel's radius used the cache entry from before the refresh.",
         old="""					refreshJewelStatCache(env)
				end
				if node.type == "Normal" and node.isAttribute and cache""",
         new="""					refreshJewelStatCache(env)
					cache = GlobalCache.cachedData[env.mode].radiusJewelData[rad.nodeId]
				end
				if node.type == "Normal" and node.isAttribute and cache"""),
    dict(name="node-order", fixture="NodeOrder", approved="2026-12-21",
         file="src/Modules/CalcSetup.lua", symbol="calcs.initEnv",
         reason="Nodes of a multi-node candidate joined the passive list in the order of their table "
                "addresses, which changes per launch and reaches order-sensitive sums of node modifiers.",
         candidates=(39517, 64327),
         old="""			if override.addNodes then
				for node in pairs(override.addNodes) do
					if not node.allocMode then""",
         new="""			if override.addNodes then
				-- Add in node ID order. The set is keyed by node tables, so its own order
				-- changes between launches and reaches order-sensitive sums of node modifiers.
				local addNodes = { }
				for node in pairs(override.addNodes) do
					t_insert(addNodes, node)
				end
				table.sort(addNodes, function(a, b) return a.id < b.id end)
				for _, node in ipairs(addNodes) do
					if not node.allocMode then"""),
]
FIXTURES = [entry["fixture"] for entry in DEVIATIONS]
# Upstream cce19dded fixed what Chained shows, so compare.py checks it like any other build.
EXPORTS = [*FIXTURES, "Chained"]


def swap(root, entry, old, new):
    path = Path(root, entry["file"])
    text = path.read_bytes().decode("utf-8").replace("\r\n", "\n")
    if text.count(entry[old]) != 1:
        raise SystemExit(f"Upstream changed the code behind deviation {entry['name']}. Review or remove it.")
    path.write_bytes(text.replace(entry[old], entry[new]).encode("utf-8"))


def apply(root):
    for entry in DEVIATIONS:
        swap(root, entry, "old", "new")


if __name__ == "__main__":
    if sys.argv[1:2] != ["--export"] or not set(sys.argv[2:]) <= set(EXPORTS):
        raise SystemExit(__doc__)
    from runtime import run
    folder = Path("native/audit/fixtures").resolve(strict=True)
    os.chdir("src")
    for fixture in sys.argv[2:] or EXPORTS:
        body = run("deviations.lua", fixture, "../runtime/lua51.dll")
        (folder / (fixture + ".xml")).write_text(body, encoding="utf-8", newline="\n")
        print(fixture, len(body))
