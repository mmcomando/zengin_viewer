# zengin_app

## Description

Application wiring: the script-host adapters, the async flows, the request-port
drain and the MENU.DAT projection.

## Purpose

Connect the ECS world to the simulation. It owns the worker thread, the flow
runtime, the change bridge and the control inbox, and translates world requests
into sim operations and sim output into world messages.

## Mental model

The seam. Everything that must know both sides lives here: the adapters under
`script/`, the flow bodies, and the systems that move data across the boundary.
It is the only crate allowed to hold the script lock or spawn script threads.

## Contract

- World → sim only through `SimRequest`, `SimControl` and protocol facts; sim →
  world only through protocol effects/events and world message payloads.
- The script lock is taken only inside the adapters, once per operation, never
  across another lock or a guest call.
- The world must not need anything from this crate except plugins and the few
  world-read components it exports; no gameplay rules belong here.
