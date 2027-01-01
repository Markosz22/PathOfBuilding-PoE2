"""What the checks read: the files of the repository and the DLL."""
from hashlib import sha256
import os
from pathlib import Path
import subprocess

DLL = Path("native/target/release/pob_power.dll")
# Locations only
KEEP = ("CARGO_HOME", "RUSTUP_HOME")
SCOPE = ("src", "native", "runtime", "spec", ".gitattributes", ".github/workflows", ".cargo")
# Fixtures whose player pool pass the native adapter must refuse in every capture:
# fallback reason, the modifier that causes it and its tag type.
POOL_FALLBACKS = {"ArmourRecoup": ("tag", "LifeConvertToArmour", "PerStat"),
                  "TotemReservation": ("tag", "ExtraSpirit", "SkillType")}


def build_env():
    """The environment without settings that would change a build, such as RUSTFLAGS, CARGO_BUILD_*,
    CARGO_PROFILE_*, RUSTC_WRAPPER or RUSTUP_TOOLCHAIN. Relative entries of PATH go too: through them Windows
    can find a DLL by a wrong path that no other computer finds."""
    env = {k: v for k, v in os.environ.items()
           if k in KEEP or not k.upper().startswith(("CARGO", "RUST"))}
    env["PATH"] = os.pathsep.join(p for p in env["PATH"].split(os.pathsep) if Path(p).is_absolute())
    return env


def actor_fixtures():
    """capture_actor.py writes one trace per bundled fixture."""
    return sorted(path.stem for path in Path("native/audit/fixtures").glob("*.xml"))


def dll_hash():
    return sha256(DLL.read_bytes()).hexdigest()


def inputs(*command):
    """The files of SCOPE that a git command lists with -z, without those that no check reads."""
    names = set(subprocess.check_output(["git", *command, "--", *SCOPE]).split(b"\0")) - {b""}
    return sorted(name for name in names
                  if b"__pycache__" not in name.split(b"/") and not name.endswith((b".pyc", b".md")))


def file_digests():
    digests = {}
    for name in inputs("ls-files", "-coz", "--exclude-standard"):
        try:
            digests[name] = sha256(Path(name.decode("utf-8")).read_bytes()).digest()
        except FileNotFoundError:
            # Unstaged deletions remain in the index. Hash the actual working tree.
            continue
    return digests


def changes(before):
    """Name what differs from an earlier file_digests(), so that a changed input can be traced."""
    now = file_digests()
    return [f"{name.decode('utf-8')} {before[name].hex()[:12] if name in before else 'absent'} -> "
            f"{now[name].hex()[:12] if name in now else 'absent'}"
            for name in sorted(before.keys() | now.keys()) if before.get(name) != now.get(name)]
