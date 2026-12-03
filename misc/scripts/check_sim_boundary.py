#!/usr/bin/env python3
"""Ratchet for the sim/protocol boundary migration.

Fails when the current bridge grows instead of shrinking:

- direct `lock_script()` calls outside the sim module and the app's `script/`
  adapters,
- `NpcHandle`/`ItemHandle` reads in ECS systems,
- forbidden dependencies or tokens in `zengin_protocol`,
- sim, compiler or app crates in `zengin_world`'s dependency tree.

The baselines are intentionally equal to the state at the start of the
migration. Lower them as items of `todo/sim_protocol_migration.md` complete.
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

LOCK_BASELINE = 0
# Every world-side read of the script state now uses protocol facts/effects or
# the worker port. Keep this at zero.
# P5/P6 removed every ECS handle read; all remaining reads are inside the sim.
HANDLE_BASELINE = 0

SOURCE_ROOTS = [
    ROOT / "crates/zengin_world/src",
    ROOT / "crates/zengin_app/src",
    ROOT / "crates/zengin_lib/src",
    ROOT / "crates/zengin_viewer/src",
]
PROTOCOL_DIR = ROOT / "crates/zengin_protocol/src"
SIM_DIR = ROOT / "crates/zengin_sim/src"

FORBIDDEN_DEPENDENCIES = ("bevy", "wasmtime", "zengin_lib", "zengin_sim", "zengin_world")
WORLD_FORBIDDEN_DEPENDENCIES = (
    "zengin_sim",
    "zengin_app",
    "zengin_lib",
    "wasmtime",
    "daedalus_wasm",
)
SIM_FORBIDDEN_DEPENDENCIES = (
    "bevy",
    "zengin_lib",
    "zengin_world",
    "zengin_viewer",
    "dev_util",
    "input_core",
    "avian3d",
)
SIM_FORBIDDEN_TOKENS = ("bevy", "zengin_lib", "zengin_world")
FORBIDDEN_TOKENS = (
    "Entity",
    "Transform",
    "ResidencyHandle",
    "NpcHandle",
    "ItemHandle",
    "NpcRuntime",
    "LoadedState",
    "ScriptManager",
    "derive(Message",
    "pub mod ",
)


def rust_files(root: Path):
    if not root.exists():
        return
    for path in root.rglob("*.rs"):
        yield path


def count_outside_sim(pattern: str) -> int:
    regex = re.compile(pattern)
    total = 0
    for root in SOURCE_ROOTS:
        for path in rust_files(root):
            if "/script/" in path.as_posix():
                continue
            total += len(regex.findall(path.read_text(encoding="utf-8")))
    return total


def protocol_violations() -> list[str]:
    violations: list[str] = []
    for path in rust_files(PROTOCOL_DIR):
        text = path.read_text(encoding="utf-8")
        for token in FORBIDDEN_TOKENS:
            if token in text:
                violations.append(f"{path.relative_to(ROOT)}: {token}")
    return violations


def tree_violations(package: str, forbidden: tuple[str, ...]) -> list[str]:
    result = subprocess.run(
        ["cargo", "tree", "-p", package, "--prefix", "none"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        return [f"cargo tree failed: {result.stderr.strip()}"]

    violations: list[str] = []
    for line in result.stdout.splitlines():
        name = line.split()[0] if line.split() else ""
        if not name or name == package:
            continue
        for banned in forbidden:
            if name == banned or name.startswith(banned + "-"):
                violations.append(f"dependency: {line.strip()}")
    return violations


def dependency_violations() -> list[str]:
    return tree_violations("zengin_protocol", FORBIDDEN_DEPENDENCIES)


def sim_dependency_violations() -> list[str]:
    return tree_violations("zengin_sim", SIM_FORBIDDEN_DEPENDENCIES)


def world_dependency_violations() -> list[str]:
    return tree_violations("zengin_world", WORLD_FORBIDDEN_DEPENDENCIES)


def sim_source_violations() -> list[str]:
    violations: list[str] = []
    for path in rust_files(SIM_DIR):
        text = path.read_text(encoding="utf-8")
        for token in SIM_FORBIDDEN_TOKENS:
            if token in text:
                violations.append(f"{path.relative_to(ROOT)}: {token}")
    return violations


def main() -> int:
    lock_sites = count_outside_sim(r"lock_script\(\)")
    handle_reads = count_outside_sim(r"\.runtime\(\)|\.typed\(\)")
    violations = protocol_violations() + dependency_violations()
    sim_violations = sim_dependency_violations() + sim_source_violations()
    world_violations = world_dependency_violations()

    print(f"lock_script() outside sim: {lock_sites} (baseline {LOCK_BASELINE})")
    print(f"handle reads outside sim:  {handle_reads} (baseline {HANDLE_BASELINE})")
    print(f"protocol violations:       {len(violations)}")
    print(f"zengin_sim violations:     {len(sim_violations)}")
    print(f"zengin_world violations:   {len(world_violations)}")

    failed = False
    if lock_sites > LOCK_BASELINE:
        print(f"error: lock_script() count grew above {LOCK_BASELINE}")
        failed = True
    if handle_reads > HANDLE_BASELINE:
        print(f"error: handle read count grew above {HANDLE_BASELINE}")
        failed = True
    for violation in violations + sim_violations + world_violations:
        print(f"error: {violation}")
        failed = True

    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
