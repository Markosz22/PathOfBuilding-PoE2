"""Fail closed unless the live upstream revision and the tested port agree."""
import argparse
from contextlib import redirect_stdout
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

from compare import compare
from drift import commit, git, report
from fingerprint import fingerprint
from ports import PROOFS

UPSTREAM = "https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2.git"
PIN = "native/upstream.sha"
FIRST = "18719539359dcfdc7a8121d88dbc6c2ca60ad816"
BUILDS = ("fireball", "minion", "Leech", "Conversion", "MixedPools", "LargeTree")
SEARCHES = ("search", "large-search")


def latest():
    head, branch = git("ls-remote", "--exit-code", UPSTREAM, "refs/heads/dev").decode().split()
    if not re.fullmatch("[0-9a-f]{40}", head) or branch != "refs/heads/dev":
        raise SystemExit("Invalid upstream response")
    return head


def validate(logs, rev, signature):
    for case in (*BUILDS, *SEARCHES, "routes", "hits"):
        body = (logs / (case + ".log")).read_text(encoding="utf-8")
        required = ["Source SHA256 " + signature]
        if case in BUILDS or case in SEARCHES:
            required += ["Reference calculation modules from " + rev, "Main and Calcs numeric outputs matched Lua"]
            required += [marker for _, name, marker, *_ in PROOFS.values()
                         if name == "fireball" and marker != "CombinedDPS exact"]
        if case in BUILDS:
            expected = ["CombinedDPS", "combined", "Life", "FullDPS", "TotalEHP", "PhysicalTakenHit", "CombinedDPS"]
            if case == "minion":
                expected.append("MinionLife")
            if re.findall(r"^(\w+) exact \|", body, re.M) != expected:
                raise SystemExit(f"{case}: incomplete ranking checks")
        elif case in SEARCHES:
            required.append("Every candidate matched serial Lua")
            if not re.search(r"^[1-9]\d* path combinations in ", body, re.M):
                raise SystemExit(f"{case}: empty search")
        elif case == "routes":
            required.append("Promotion and skipped-root paths matched Lua")
            if re.findall(r"^Set (\d+) \| [1-9]\d* exact paths", body, re.M) != list("0123"):
                raise SystemExit("Incomplete route checks")
        else:
            required.append("1000000 hit simulations exact")
        if not body.rstrip().endswith("Exit 0") or any(marker not in body for marker in required):
            raise SystemExit(f"{case}: failed, stale or incomplete evidence")


def require_current(pin, head):
    if pin != head:
        raise SystemExit(f"Upstream dev is {head}, reviewed revision is {pin}. Sync and review drift before merging.")


def check_sync(previous, head, base):
    # Advancing the pin alone cannot acknowledge a missed source change.
    # Compare trees, so squash and rebase syncs work without ancestry checks.
    def paths(*refs):
        return set(git("diff", "--no-renames", "--name-only", "-z", *refs,
                       "--", "src", "runtime").decode().split("\0")) - {""}

    missing = (paths(previous, head) & paths(head)) - paths(base)
    if missing:
        raise SystemExit("Unapplied upstream changes. Review:\n" + "\n".join(sorted(missing)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default="HEAD", help="Pull request base commit")
    parser.add_argument("--scan", action="store_true", help="Report live drift without running parity")
    args = parser.parse_args()
    base = commit(args.base or "HEAD")
    pin = Path(PIN).read_text().strip()
    previous = git("show", f"{base}:{PIN}").decode().strip() if git("ls-tree", base, "--", PIN) else FIRST
    head = latest()
    git("fetch", "--no-tags", "--no-write-fetch-head", UPSTREAM, "refs/heads/dev")
    commit(head)
    if not re.fullmatch("[0-9a-f]{40}", previous):
        raise SystemExit("Invalid base pin")
    folder = Path("native/target/parity")
    folder.mkdir(parents=True, exist_ok=True)
    report(previous, head, folder / "upstream")
    report(base, "HEAD" if os.getenv("GITHUB_ACTIONS") else "WORKTREE", folder / "candidate")
    if os.getenv("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            for name in ("upstream", "candidate"):
                text = (folder / (name + ".md")).read_text(encoding="utf-8")
                print(text[:40000], "\n\nFull Markdown and JSON in the drift artifact.\n", file=summary)
    require_current(pin, head)
    check_sync(previous, head, base)
    if args.scan:
        return
    signature = fingerprint()
    # Existing reports, including the checked-in dashboard, can never satisfy CI.
    with tempfile.TemporaryDirectory(dir=folder) as temp:
        logs = Path(temp)
        result = subprocess.run([sys.executable, "-B", "native/audit/verify.py", head, "--output", logs])
        for log in logs.glob("*.log"):
            shutil.copyfile(log, folder / log.name)
        result.check_returncode()
        validate(logs, head, signature)
    print("Comparing independent upstream and native applications", flush=True)
    with (folder / "isolated.log").open("w", encoding="utf-8") as log:
        print("Upstream", head, "source", signature, file=log)
        with redirect_stdout(log):
            compare(head)
    print((folder / "isolated.log").read_text(encoding="utf-8"), flush=True)
    if signature != fingerprint():
        raise SystemExit("Source changed during parity verification")
    require_current(head, latest())
    print(f"All differential checks passed against {head}", flush=True)


if __name__ == "__main__":
    main()
