# zengin_world

## Description

The ECS world: physics, animation, interaction, GUI, world spawning and save
files.

## Purpose

Simulate and render everything the player can see, touch or collide with, using
Bevy entities and systems. It consumes script decisions as protocol effects and
asks the script side for work through the request port.

## Mental model

The visible half of the game. The world never runs the script vm; it reacts to
effects/events, keeps mirrored read models for decisions, and owns time, physics
and UI. The sim is a service behind a port, not a dependency.

## Contract

- No dependency on `zengin_sim`, wasmtime, the script compiler or `zengin_app`.
- Speaks only `zengin_protocol` at the boundary: no `Entity` in payloads, no
  script types.
- World → sim goes through the request port and control stream; sim → world
  through ordered effects/events.
- `messages` is its one public module (the payload vocabulary); all other
  modules are private with root re-exports.
