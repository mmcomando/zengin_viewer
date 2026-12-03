# daedalus_wasm

## Description

Converts the game's already-compiled Daedalus scripts (`.dat` files) into a wasm
component implementing the interface defined in the WIT file.

## Purpose

Replace the Daedalus VM with a wasm component on the host side, without changing
script semantics. The converter is the toolchain that makes the compiled scripts
runnable inside a standard wasm runtime.

## Contract

- Input is a compiled Gothic II `.dat`; raw `.d` sources are not supported.
- The produced module implements the WIT interface and owns no script state.
- Conversion is deterministic and must keep the wasm stack shape valid even for
  host-owned assignments.

## Library usage

```rust
use daedalus_wasm::wasm::convert_daedalus_script;
let wasm_bytes = convert_daedalus_script(&PathBuf::from("path_to_gothic_scripts/GOTHIC.dat"));
```

## Conversion challenges

Daedalus and wasm are both stack based virtual machines but there are differences
between these two which are harder to solve.

### Control flow

Daedalus assembly uses unstructured control flow (goto) but wasm uses structured
control flow (ifs, blocks). Converting from unstructured to structured might be
challenging in some corner cases. This library cuts corners by assuming that the
Gothic daedalus compiler doesn't optimize and produces straight forward assembly.
Daedalus also doesn't support loops. These two facts allow a simplified algorithm
to reconstruct structured control flow.

### Push instructions

When daedalus push instruction pushes value to the stack it also allows to get
the source of this value for later instructions. It provides the value and the
address of the given variable. Wasm, when pushing to the stack, only preserves
the value information, so later assign daedalus instructions can't be translated
as we don't know where to assign. This requires an additional analysis pass that
gathers whether a daedalus instruction has to push a value or a reference to a
variable.

### Symbol values

Runtime symbol values (globals and class instance records) are owned by the host
and accessed through the `symbols` component interface, not kept in wasm memory.
Converted assign instructions carry the target from the analysis pass instead of
a runtime address, and only push a placeholder value to keep the wasm stack shape
unchanged.

Member access passes the member symbol id. Typed class models live in the
`daedalus_typed` crate (`C_Npc`, `C_Item`, `C_Menu`, `C_MenuItem`, `C_Info`);
this crate only provides the generic word store and the symbol metadata/name
index. Typed fields use hardcoded G2 offsets validated against the loaded script
by member name, and unmodeled members/elements fall back to the flat word space.

## Known gaps

- Setting and assigning strings is not supported.
