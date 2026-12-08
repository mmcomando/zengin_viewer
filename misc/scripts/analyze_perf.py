"""Print the functions with the highest self time in a `perf.data` recording.

Self time is the share of samples attributed directly to a function, excluding
time spent in functions it called. Symbols from this workspace's crates are
reported by default, so the listing points at code in this repository rather
than at Bevy or the standard library.

Usage:
    python3 analyze_perf.py [perf.data] [--top N] [--all] [--include NAME]
"""

import argparse
import re
import subprocess
import sys
import tomllib
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OVERHEAD_RE = re.compile(r"^\s*([\d.]+)%")
SYMBOL_KIND_RE = re.compile(r"^\[\S+\]\s+")


def workspace_crate_names() -> set[str]:
    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    names: set[str] = set()
    for member in workspace.get("workspace", {}).get("members", []):
        for manifest in sorted(ROOT.glob(f"{member}/Cargo.toml")):
            data = tomllib.loads(manifest.read_text(encoding="utf-8"))
            package = data.get("package", {})
            for name in (package.get("name"), data.get("lib", {}).get("name")):
                if name:
                    names.add(name.replace("-", "_"))
    return names


def read_report(path: str) -> dict[str, float]:
    command = [
        "perf",
        "report",
        "-i",
        path,
        "--stdio",
        "--no-children",
        "-g",
        "none",
        "--sort",
        "symbol",
        "--percent-limit",
        "0",
        "--fields",
        "overhead,symbol",
    ]
    result = subprocess.run(command, capture_output=True, text=True)
    if result.returncode != 0:
        sys.exit(f"perf report failed:\n{result.stderr.strip()}")

    lines = result.stdout.splitlines()
    header = next(
        (line for line in lines if line.startswith("#") and "Symbol" in line),
        None,
    )
    if header is None:
        sys.exit("perf report produced no symbol table (empty recording?)")
    symbol_col = header.index("Symbol")
    # `perf report` appends IPC columns after the symbol; cut them off by column
    # position so symbol text containing spaces stays intact.
    ipc_col = header.find("IPC")

    overhead: dict[str, float] = defaultdict(float)
    for line in lines:
        if not line.strip() or line.startswith("#"):
            continue
        match = OVERHEAD_RE.match(line[:symbol_col])
        if not match:
            continue
        symbol = line[symbol_col:ipc_col].strip() if ipc_col >= 0 else line[symbol_col:]
        symbol = SYMBOL_KIND_RE.sub("", symbol.strip())
        if symbol:
            overhead[symbol] += float(match.group(1))
    return overhead


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("perf_data", nargs="?", default="perf.data")
    parser.add_argument("--top", type=int, default=20)
    parser.add_argument(
        "--all",
        action="store_true",
        help="include symbols from dependencies and the standard library",
    )
    parser.add_argument(
        "--include",
        action="append",
        default=[],
        metavar="NAME",
        help="additional crate or module name to treat as project code",
    )
    args = parser.parse_args()

    overhead = read_report(args.perf_data)
    prefixes = set(args.include)
    if not args.all:
        prefixes |= workspace_crate_names()

    def is_project(symbol: str) -> bool:
        if args.all:
            return True
        # Restrict matching to the symbol's own path: drop `impl ... as ...`
        # tails and generic arguments, which can mention project types from
        # dependency functions.
        head = symbol.split(" as ", 1)[0].split("::<", 1)[0]
        return any(f"{name}::" in head for name in prefixes)

    selected = [(name, pct) for name, pct in overhead.items() if is_project(name)]
    selected.sort(key=lambda item: item[1], reverse=True)
    top = selected[: args.top]

    total = sum(pct for _, pct in selected)
    print(f"{args.perf_data}: {total:.2f}% of samples in project code")
    print(f"{'self_%':>8}  function")
    for name, pct in top:
        print(f"{pct:8.2f}  {name}")


if __name__ == "__main__":
    main()
