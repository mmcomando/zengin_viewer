# input_core

## Description

Input action definitions, the entity markers that carry them, the active input
mode and the input-profile loader.

## Purpose

Define the action vocabulary shared by the input layer and every system that
reads player input, so gameplay crates do not re-declare it. It also parses the
command-line options and the input profile.

## Contract

- No game-specific dependencies: it sits below the game crates and must not
  depend on them.
- Adding an action means adding the variant, its map binding and its profile
  entry; a missing binding makes the action dead.
- Systems read input only through a marker/`ActionState` pair, never by scanning
  all action states.
