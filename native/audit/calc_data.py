"""Compares the data that native/src/calc/data.rs holds with the live Lua tables on every synthetic
fixture, and checks that wrong data is refused. Run from the root after a release build."""
from pathlib import Path

import runtime


def main():
    folders = (Path("native/audit/fixtures"), Path("native/audit/shadow-fixtures"))
    files = [path.as_posix() for folder in folders for path in sorted(folder.glob("*.xml"))]
    out = runtime.run("calc_data.lua", "|".join(files))
    print(out)
    if not out.endswith("\n0 failures"):
        raise SystemExit("Exported data differs from Lua")
    print("Exported data validated")


if __name__ == "__main__":
    main()
