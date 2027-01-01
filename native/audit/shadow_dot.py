"""Compares native/src/calc/offence_dot.rs with section O-g of CalcOffence.lua in the way of shadow_ailment.py. Run from
the root after a release build. mutate_dot.py plants mistakes."""
import shadow_ailment

# Not made: "preDotFunc of the skill" and "damage of Heartbound Loop", which no skill in the data can have. Only the states of
# the minion have "seals of a skill that is not the player's".
DOTS = shadow_ailment.Section(
    "O-g", "Damage over time", ("DotCull", "DualWield", "Fireball", "TotemTrap"), 626, 3,
    # The loop over the damage of Forbidden Rite has no numbered entry, and section O-f sets the flag of Impale to false.
    [("if output[selfHitSkill] then", "output.SelfHitDamage = (output.SelfHitDamage or 0) + output[selfHitSkill]"),
     ("local mainHandImpaleDPS, offHandImpaleDPS", 't_insert(breakdown.ImpaleDPS, s_format("= %.1f", output.ImpaleDPS))')],
    # One instruction with the line above
    ("local decayBonus",))

if __name__ == "__main__":
    shadow_ailment.start(DOTS)
