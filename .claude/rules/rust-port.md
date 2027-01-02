# Rules for the Rust port

These add to AGENTS.md. [native/README.md](../../native/README.md) explains the port and its checks, [native/DECISIONS.md](../../native/DECISIONS.md) what the owner decided.

## Flow

- `dev` of this fork is the official version with the port on top. The main folder only holds `dev`. Nobody works there.
- One task is one branch from `origin/dev`, one work folder in `.claude/worktrees/`, one session and one pull request. At most three are open. Finish those before starting another.
- A pull request does one thing, best under 400 changed lines, and is done within two days. Split larger work into steps that each leave `dev` working.
- Open a pull request as a draft. Mark it ready for review when it is finished, its checks have passed on your computer and someone who did not write the change has reviewed it. This starts its one run on GitHub. Update the branch from `dev` first, because only a run on its last commit counts. After a later push, make it a draft and mark it ready again. Merge when the run passes. Squash work branches. Take in official changes often, in a pull request of their own, with a merge commit.
- After the merge, remove the work folder and the branch.
- Never push to the official project or open anything there. The remote `upstream` is for fetching only.
- Plans, status, open questions and measurements belong in the fork's Issues. The repository holds no logs, reports or plans.
- Everything here is public: no real builds, names, e-mail addresses, tokens or local paths. Commits use GitHub's no-reply address.

## Checks

- While working, run the script of your part. Before you mark a pull request ready, run `cargo clippy --manifest-path native/Cargo.toml`, which has to stay without warnings, and `python -B native/audit/gate.py --changed`. Write the result into the pull request, because GitHub never runs every check.
- Every difference has a cause. Find it. Never weaken a check, lower a recorded number or change the Lua side to make the port pass.
- Recorded numbers such as `CHAIN_COUNTS` change only with an explanation in the pull request.
- Do not change files in a work folder while a check runs in it.

## Code

- Rust follows the Lua statement by statement and refuses what it cannot calculate exactly.
- Generated files such as `NativeRawReads.lua` and everything in `src/Data` come from their scripts, never from an editor.
- Keep changes to official Lua files small. They are what conflicts with the next official version.
- Before optimising, measure on `LargeTree` what a click costs, and give both numbers in the pull request.
