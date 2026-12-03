# daedalus_typed

## Description

Typed Rust models of the Gothic 2 Daedalus classes (`C_Npc`, `C_Item`,
`C_Menu`, `C_Info`, …) with the hardcoded field offsets the converted scripts
use.

## Purpose

Turn raw `(byte offset, element)` accesses into named fields. It also carries the
fixed script constants (damage types, menu flags, talents) that the host and the
UI share.

## Contract

- Offsets must match the loaded script exactly; a mismatch must fail loudly
  instead of reading the wrong field.
- Model only fields the host or scripts actually use; everything else stays in
  the generic word store.
- No I/O and no VM: a pure data/schema crate, usable by both boundary sides.
