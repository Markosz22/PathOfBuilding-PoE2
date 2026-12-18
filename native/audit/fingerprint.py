"""Hash application code and data plus Rust and parity drivers, excluding reports."""
from hashlib import sha256
from pathlib import Path
import subprocess


def fingerprint():
    paths = subprocess.check_output(["git", "ls-files", "-co", "--exclude-standard", "--",
                                     "src", "native", "runtime/lua", "runtime/lua51.dll"], text=True)
    digest = sha256()
    for path in sorted(set(paths.splitlines())):
        if path.startswith("native/audit/") or not path.endswith((".lua", ".py", ".rs", ".toml", ".lock", ".dll", ".zst")):
            continue
        data = Path(path).read_bytes()
        if path.endswith((".lua", ".py", ".rs", ".toml", ".lock")):
            data = data.replace(b"\r\n", b"\n")
        digest.update(path.encode() + b"\0" + sha256(data).digest())
    return digest.hexdigest()
