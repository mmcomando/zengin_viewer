build:
    cargo build

run:
    cargo run

run-renderless:
    cargo run -- --renderless --frames 600

# Record actions into the scenario file of the given scenario ID (without .ron).
record-replay id:
    cargo run -- --fixed-time --save-actions misc/scenario/{{id}}.ron

# Replay the scenario with the given ID (a path under misc/scenario).
run-scenario id:
    cargo run -- --fixed-time --no-debug-gui --scenario {{id}}

# Replay a scenario that starts in the main menu instead of a new game.
run-scenario-menu id:
    cargo run -- --fixed-time --no-debug-gui --main-menu --scenario {{id}} --frames 1000

# Run a scenario containing Test commands, comparing TestScreenshot references.
test-scenario id:
    cargo run -- --fixed-time --no-debug-gui --scenario {{id}}

# Bless the TestScreenshot references of a scenario.
update-test-scenario id:
    cargo run -- --fixed-time --no-debug-gui --scenario {{id}} --update-reference

all-test-scenarios:
    just test-scenario tests/dialog_lares
    just test-scenario tests/dialog_guard_entrance
    just test-scenario tests/dialog_lothar # Broke 1
    just test-scenario tests/wolf_combat # Broke 1
    just test-scenario tests/player_use_chair
    just test-scenario tests/player_use_chair_throne
    just test-scenario tests/player_use_forge_bookboard
    just test-scenario tests/player_use_lever
    just test-scenario tests/player_use_door
    just test-scenario tests/chest_open
    just test-scenario tests/corpse_loot
    just test-scenario tests/npc_use_mob
    just test-scenario tests/npc_use_repair # Broke 1
    just test-scenario tests/npc_death_scripts
    just test-scenario tests/npc_falls
    just test-scenario tests/npc_sleep_routine
    just test-scenario tests/stats
    just test-scenario tests/journal


# Check the sim/protocol boundary ratchet (see todo/sim_protocol_migration.md).
check-sim-boundary:
    python3 misc/scripts/check_sim_boundary.py

regressions:
    # Player stands up after initial lay animation
    just test-scenario tests/player_use_bed
    # NPC sands after killing wolf and doesn't go to desired waypoint
    just test-scenario tests/npc_attacked_during_goto

benchmark-flight:
    cargo run --release -- --fixed-time --no-debug-gui --scenario benchmark/new_world_flythrough

# Headless CPU profile: writes a ~1GB chrome trace, then prints heaviest spans.
trace-chrome:
    cargo run --release --features trace_chrome -- --renderless --scenario walk_through_city --frames 600
    python3 misc/scripts/analyze_trace.py "$(ls -t trace-*.json | head -n1)"

# Profile a headless run to target/flamegraph.svg (skips 4s startup; needs perf+cargo-flamegraph).
flamegraph frames="4000":
    perf record -F 299 --call-graph fp -D 4000 -o target/perf.data -- cargo run -- --fixed-time --scenario walk_through_city --frames {{frames}}
    flamegraph --perfdata target/perf.data -o target/flamegraph.svg

# Run with per-frame `debug_perf` logging, then print the heaviest systems.
perf-debug scenario="benchmark/new_world_flythrough" frames="3000":
    mkdir -p misc/workdir_tmp
    cargo run --release --features debug_perf -- --renderless --fixed-time --no-debug-gui --scenario {{scenario}} --frames {{frames}} > misc/workdir_tmp/perf_debug.log 2>&1
    python3 misc/scripts/analyze_perf_debug.py misc/workdir_tmp/perf_debug.log --init-frames 200

export-symbol-names:
    cargo test -p ZenGinViewer -- --ignored --nocapture debug_zengin_scripts > misc/script_game_symbols.log

# List Rust functions and types grouped by module (extra args go to the script).
# Skips the vendored/helper crates; pass --skip-crate to narrow further.
symbol-dump *args:
    python3 misc/scripts/rust_symbol_dump.py \
        --skip-crate ZenKitCAPI_sys \
        --skip-crate ZenKit_rs \
        --skip-crate daedalus_typed \
        --skip-crate daedalus_wasm \
        --skip-crate dmusic_sys \
        {{args}}

generate-animation-graph:
    cargo run -p dev_tools --bin animation_graph_export

get-submodules:
    git submodule update --init --recursive --checkout
