# zengin_protocol

## Description

The shared vocabulary between the simulation and the ECS world: ids, time,
facts, effects, events, requests, read models and channel endpoints.

## Purpose

Let both sides talk without depending on each other. It defines the data shapes
and the typed channel handles; neither the sim nor the world owns these types.

## Mental model

A data-only contract crate. One effect stream and one event stream carry the sim
out; facts and requests carry the world in. Adding a variant is a deliberate
breaking change that forces every consumer to handle it.

## Contract

- Depends on `daedalus_typed` — no Bevy, wasmtime, sim or world.
- Payloads carry stable ids, never `Entity`; no Bevy derives.
- Modules are private: every symbol has exactly one public path at the crate
  root.
- Effects and events are exhaustive enums on ordered streams; no per-variant
  channels.
