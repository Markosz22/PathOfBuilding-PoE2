# Rust calculator

Optional Rust code that replaces parts of the Lua calculation in the Windows app. Every result has to equal the official version, bit for bit. [DECISIONS.md](DECISIONS.md) lists the approved exceptions, and the [rules](../.claude/rules/rust-port.md) say how a change gets in.

## Build and use it

Run these commands from the repository root in 64-bit Windows PowerShell with a Windows MSVC Rust toolchain. The DLL links to the repository's LuaJIT via `lua51.dll`. Close any native-enabled PoB process before rebuilding.

```powershell
cargo build --manifest-path native/Cargo.toml --release
& '.\runtime\Path{space}of{space}Building-PoE2.exe'
```

In **Options → Application options**, enable **Use Rust calculator (experimental)** and choose **Worker threads** (default 4). **Use Rust for Node Power ranking** separately opts into direct Rust ranking for supported candidates. Save and restart PoB. To return to Lua, clear the calculator checkbox, save and restart. F5 retains the worker pool.

Until you save a change to these settings, a positive `POB_POWER_THREADS` enables the backend and sets the worker count. `POB_NATIVE_RANKING=1` opts into Rust ranking. Saved preferences take priority in the desktop app.

Open Tree, enable Show Node Power, select Combined DPS and open Show Power Report. Change the stat, depth and allocated passives. Each worker loads its own copy of the game data, so start with a small count and measure memory on your builds.

Build again after every update of the repository, because an older DLL does not fit newer Lua files. Restart PoB after any change to Lua files or data.

## What runs in Rust

- **Rankings of passives and paths**, by every stat of the player. Rust adds the modifiers of a node to the packed build and runs all of `calcs.perform` itself. Lua calculates what Rust refuses, such as nodes that change a skill.
- **Workers** rank what Rust cannot: Full DPS of skills, main skills with a minion and a few others. Each thread has a Lua state with the app in it, which calls Rust for conversion, hits, resources and repeated hits.
- **Path search** (Show Power Report → Search paths) and the shortest paths of weapon sets.

After a click, Lua calculates the build and calls Rust for a few parts of it: attributes, life, mana and spirit, resistances, conversion, hit chances, repeated hits and long sums of modifiers. Items, skills and everything on screen are Lua.

| Path | Content |
|---|---|
| `native/src/calc` | `calcs.perform`, one file for each part. `chain.rs` runs them in order |
| `native/src/rank.rs`, `store.rs` | The ranking and the queries of modifiers |
| `native/src/lib.rs`, `lua.rs`, `worker.lua` | The workers |
| `src/Modules/Native*.lua` | What packs a build for Rust and calls it |
| `native/upstream.sha` | The official version that everything is compared with |
| `native/audit`, `native/bench.py` | The checks and the comparison of a build of yours |

## Checks

The checks need 64-bit Python 3.12. They use made builds, never anyone's own. `native/audit/make_fixtures.py` writes more of them.

```powershell
python -B native/audit/gate.py --quick
```

Runs the unit tests and whatever else needs no calculation, builds the DLL and counts how many nodes of each build Rust ranks. About 40 seconds.

```powershell
python -B native/audit/gate.py --changed
```

Also runs the checks that the changes of your branch can affect, in 1 to 6 minutes on 16 threads. `AREAS` in `gate.py` lists them for each file. If a changed file is not listed there, it runs every check, which took 19 minutes on 8 threads.

GitHub runs the same command and the Lua tests once, when a pull request is marked ready for review. It never runs every check: for a change that needs them it only runs the quick check, and the run on your computer counts.

| Check | Compares with Lua |
|---|---|
| `isolated`, `deviations` | The whole app, in separate processes |
| `bench`, `store` | Workers, search, paths, repeated hits and the queries of modifiers |
| `ranking`, `totals`, `dps` | Rankings in the app, also after clicks, and every stat of their candidates |
| `chain` | The whole state after each part of `calcs.perform` |
| `start`, `buffs`, `defence`, `recovery`, `exposure`, `ehp`, `trigger` | The parts up to the estimations |
| `offence`, `order`, `ailment`, `dot` | The sections of `calcs.offence`, and when each output is written |
| `boundary` | What the rankings of Life, Mana and attributes start from |
| `reload` | Builds that a worker reloads in part |
| `calc_names`, `calc_math`, `calc_data` | Names, rounding, powers and game data |

`isolated`, `deviations`, `bench`, `store`, `start`, `buffs` and `trigger` read the Lua files of the pinned official version. The others read those of this branch, and `isolated` shows that these give the official results.

`gate.py NAME` runs one of them. Its script explains itself at the top, takes names of builds and often has `--timing`. Outputs are in `native/target/checks`. Without names, `recovery`, `ehp`, `exposure`, `offence`, `ailment` and `dot` run a few builds only, because the others found no random mistake that these miss. `defence`, `chain`, `ranking`, `totals`, `dps` and `boundary` still run all.

The comparisons also change builds to reach every branch, and plant mistakes that they have to find. New code needs both: a state for each branch and each refusal, and a planted mistake for each risky step. After a change of ported code, run its `native/audit/mutate_*.py` once. It plants many more, and each has to be found.

To compare one of your own builds, or to measure speed:

```powershell
python native/bench.py 'D:\builds\example.xml' --reference (Get-Content native/upstream.sha)
```

## Take in a new official version

Run everything from the repository root.

1. Merge `upstream/dev` into a new branch. Write the number of the official commit, not of your merge, into `native/upstream.sha`.
2. `python -B native/audit/drift.py OLD NEW --sections --review` lists the changed functions and sections that Rust has. Make the same changes in Rust.
3. Write who reviewed each, with decision and evidence, into `native/audit/reviewed.json`. Entries of earlier versions can go.
4. Correct the lines in `sections.json`, then run `python -B native/audit/drift.py --anchor-sections NEW` and `raw_reads.py` beside it, which writes its file itself.
5. Run the quick check. If it misses an official change in lines that now run in Rust, list the change in `PORTED` or `CONTEXT` in `gate.py`. If it reports other totals, find the official change behind them before you copy the new numbers.
6. Run `--changed`, which means every check here.
7. Merge the pull request with a merge commit. Squashing would lose the official history. Then build the DLL again.

Parts of official files that often need care: `ModStore:EvalMod` and its order of tags, `calcs.initEnv` up to `specCopy`, new stats in `data.powerStatList`, and anything that iterates with `pairs`.
