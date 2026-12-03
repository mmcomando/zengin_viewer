# zengin_sim

## Description

The simulation: the Daedalus wasm VM, the script state and the gameplay
decisions that depend on it.

## Purpose

Run the game scripts and compute their consequences without the ECS. It owns
script state, the worker thread's operations, the async flows (dialog, combat,
perception, npc actions) and the snapshots used for saving.

## Mental model

The invisible half of the game. It has no entities: it knows instances by id,
reads world state from protocol facts, and announces everything it decides as
effects or events. The ECS is an output, not a collaborator.

## Contract

- Bevy-free and `Entity`-free; it must run in a test without a renderer.
- It is the only place that owns script state and the script mutex; callers see
  it through the worker/runtime adapters, never directly.
- Uses `zengin_protocol` for all boundary data and never names world types.
