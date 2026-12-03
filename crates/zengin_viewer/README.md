# zengin_viewer

## Description

The game client binary: it opens the window, loads assets and input devices, and
hosts the debug tools and scenario replay.

## Purpose

Assemble the Bevy application around `zengin_world` and `zengin_app`, and own
everything that needs an OS, a GPU or a display. It turns command-line options
into app state and provides the concrete render/audio/input backends.

## Mental model

The outer shell. Game rules, entities and script state do not live here: the
viewer only registers plugins, consumes the world's public API and adds its own
debug and replay views on top. Removing the viewer should leave `zengin_world`
and `zengin_app` testable headless.

## Contract

- May depend on `zengin_world` and `zengin_app`; those crates must never depend
  on it.
- No gameplay rules and no direct script-vm access; debug and replay mutations
  go through the sim control/request channels.
- Renderless and scenario modes must exercise the same application logic as a
  windowed run, only without the renderer/window.
