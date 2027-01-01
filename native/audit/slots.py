"""One limit of running programs for all checks. gate.py runs several checks at once and
sets POB_AUDIT_SLOTS to "folder|count". Each program that does the work, not the script
that starts it, holds one of the lock files in the folder while it runs. Without the
variable, a check started by hand keeps its own number of processes."""
from contextlib import contextmanager
from hashlib import sha256
import os
from pathlib import Path
import re
import subprocess
import time

ENV = "POB_AUDIT_SLOTS"
REUSE = "POB_AUDIT_REUSE"


def jobs(alone):
    """How many threads a check needs to start its programs, alone or under the gate."""
    return int(os.environ[ENV].rpartition("|")[2]) if ENV in os.environ else alone


@contextmanager
def slot():
    if ENV not in os.environ:
        yield
        return
    import msvcrt

    folder, _, count = os.environ[ENV].rpartition("|")
    while True:
        for number in range(int(count)):
            file = open(Path(folder, str(number)), "a+b")
            try:
                file.seek(0)
                msvcrt.locking(file.fileno(), msvcrt.LK_NBLCK, 1)
            except OSError:
                file.close()
                continue
            # Windows gives the lock back with the handle, also after a crash
            with file:
                yield
            return
        time.sleep(0.05)


def run(command, **options):
    """subprocess.run in a slot. A timeout starts with the program, not with the wait."""
    with slot():
        start = time.time()
        try:
            return subprocess.run(command, **options)
        finally:
            if ENV in os.environ:
                note(command, start)


def note(command, start):
    """One line per program in the file "times" of the folder: start, seconds, command."""
    words = " ".join(re.split(r"[\\/]", str(word))[-1] for word in command[1:] if len(str(word)) < 400)
    with open(Path(os.environ[ENV].rpartition("|")[0], "times"), "a", encoding="utf-8") as file:
        file.write(f"{start:.1f}\t{time.time() - start:.1f}\t{words}\n")


def reuse(parts, produce):
    """What upstream's own code gives for the same inputs, kept between runs of gate.py on this computer. A machine of
    GitHub starts without any. parts are all inputs as bytes, and produce returns bytes."""
    if REUSE not in os.environ:
        return produce()
    key = sha256(b"".join(sha256(part).digest() for part in parts)).hexdigest()
    path = Path(os.environ[REUSE], key)
    if path.is_file():
        digest, _, body = path.read_bytes().partition(b"\n")
        if sha256(body).hexdigest().encode() == digest:
            # gate.py removes what no run has used for a week
            os.utime(path)
            return body
    body = produce()
    # Readers never see half a file
    part = path.with_suffix(f".{os.getpid()}.{time.monotonic_ns()}")
    part.write_bytes(sha256(body).hexdigest().encode() + b"\n" + body)
    part.replace(path)
    return body
