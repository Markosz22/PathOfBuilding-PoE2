"""Compare the native application with a clean upstream source and runtime in separate processes."""
import difflib
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

from runtime import run


def snapshot(root, fixture, native):
    env = {k: v for k, v in os.environ.items() if not k.startswith("POB_") and k != "CI"}
    if native:
        env["POB_POWER_THREADS"] = "4"
    return subprocess.check_output([sys.executable, "-B", str(Path(__file__).resolve()), "--snapshot", fixture],
                                   cwd=root, env=env, timeout=600)


def compare(rev):
    with tempfile.TemporaryDirectory() as tmp:
        upstream = Path(tmp)
        archive = upstream / "source.zip"
        subprocess.run(["git", "archive", "--format=zip", "-o", archive, rev, "src", "runtime"], check=True)
        with zipfile.ZipFile(archive) as source:
            source.extractall(upstream)
        for name in ("Fireball", "minion", "Conversion", "Leech", "MixedPools", "LargeTree"):
            fixture = "minion" if name == "minion" else str(
                Path("native/audit/fixtures", name + ".xml").resolve(strict=True))
            expected = snapshot(upstream, fixture, False)
            actual = snapshot(Path.cwd(), fixture, True)
            if not expected or actual != expected:
                diff = difflib.unified_diff(expected.decode().splitlines(), actual.decode().splitlines(),
                                            "upstream", "native", n=0)
                from itertools import islice
                raise SystemExit(name + " failed\n" + "\n".join(islice(diff, 30)))
            print(name, len(actual.splitlines()), "exact fields", hashlib.sha256(actual).hexdigest(), flush=True)


if __name__ == "__main__":
    if sys.argv[1] == "--snapshot":
        os.chdir("src")
        sys.stdout.buffer.write(run("snapshot.lua", sys.argv[2], "../runtime/lua51.dll").encode())
    else:
        compare(sys.argv[1])
