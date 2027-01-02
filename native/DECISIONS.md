# Decisions

The owner of this fork made them. Changing one needs the owner's yes.

- **The same results.** Rust gives what the official Lua gives, bit for bit, mistakes included. A mistake of the official version is reported, not corrected here.
- **Approved exceptions.** `native/audit/deviations.py` holds them with their text and their builds. `compare.py` shows that nothing else differs.
  - Time-Lost jewels: the first passive in the radius reads the refreshed entry of the cache, not the old one. The old entry gave the same build 76 or 65 Life. (2026-12-19)
  - Candidates with several nodes: they join the passives in the order of their IDs, not in the order of their addresses in memory, which changes at every start. (2026-12-21)
- **A direct port.** Rust calculates itself, in the order of the Lua statements. Nothing records what Lua did and plays it back.
- **Refuse instead of guess.** What Rust cannot calculate exactly goes back to Lua.
- **Speed first, in simple code.** A ranking that Rust serves runs in one go, without pauses for the window. (2026-12-31)
- **Packing stays in Lua.** A prototype that read the Lua tables from Rust took the same time. (2026-12-31)
- **Made builds only.** No build of a real player gets into the repository.
- **Git.** `dev` of the fork is the official version with the port on top. Changes come only through pull requests with passing checks and an independent review. (2027-01-01)
- **Little computing on GitHub.** One run for each pull request, with the checks that the change can affect. Every check at once runs only on the author's computer. (2027-01-02)
