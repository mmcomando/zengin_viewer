# dev_util

## Description

Small developer-facing utilities shared by the project crates: perf timing,
test logging, warn-once, stable hashing, external message bridging, UI helpers,
residency streaming and small format readers.

## Purpose

Keep generic, game-agnostic helpers in one place so the game crates do not grow
private copies of them. Nothing here knows about Gothic formats or gameplay.
