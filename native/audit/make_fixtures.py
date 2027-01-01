"""Write synthetic fixture builds from the recipes in make_fixtures.lua. Run from the root.

  python -B native/audit/make_fixtures.py NAME [NAME ...] [--out FOLDER]

Each build is made in a fresh PoB process in this checkout and saved as FOLDER/NAME.xml (default
native/audit/fixtures). The offence builds Ailments, BoostedSlam, BowArrows, CastOnCrit, DotCull, DualWield, EnemyMods,
Grenade, MinionDamage, SealedSpell, TotemTrap and WarcrySkill live in native/audit/shadow-fixtures until their slice has
native code, and so do ChargesUsed, RageOnce, RageSlows and StepRefusals and the defence builds BlockCaps, BlockRecently,
InoculationReservation, ResourceConversion and WardConversion, which only the shadows need; rebuild them with
--out native/audit/shadow-fixtures. Exposures is for shadow_exposure.py alone and lives in native/audit/exposure-fixtures.
Review the diff of a rebuilt fixture like any other source change.
"""
import argparse
import os
from pathlib import Path
import subprocess
import sys

parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
parser.add_argument("names", nargs="+")
parser.add_argument("--out", default="native/audit/fixtures")
args = parser.parse_args()
env = {k: v for k, v in os.environ.items() if not k.startswith("POB_")}
for name in args.names:
    xml = subprocess.check_output([sys.executable, "-B", "-c",
        "import sys; sys.path.insert(0, sys.argv[1]); from runtime import run; "
        "sys.stdout.buffer.write(run('make_fixtures.lua', sys.argv[2], '../runtime/lua51.dll').encode())",
        str(Path(__file__).parent.resolve()), name], cwd="src", env=env, timeout=600)
    path = Path(args.out, name + ".xml")
    path.write_bytes(xml.replace(b"\r\n", b"\n"))
    print("Wrote", path, len(xml), "bytes", flush=True)
