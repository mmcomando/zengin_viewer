use std::path::PathBuf;

use crate::bindings::exports::mmcomando::zengine_scripts::manage::SymbolKind;
use crate::manager::ScriptManager;
use crate::ScriptOutputHandle;
use crate::FunctionId;
use crate::InstanceId;
use crate::SymbolId;
use daedalus_wasm::wasm::convert_daedalus_script;

/// Symbol printed in detail, including the script import calls it makes when
/// executed
const DEBUG_ID: u32 = 11145;

/// Path of the compiled script of the install named by `GOTHIC2_DIR`.
fn gothic_dat_path() -> PathBuf {
    let dir = std::env::var("GOTHIC2_DIR").expect("set GOTHIC2_DIR to the Gothic II directory");
    PathBuf::from(dir).join("_work/Data/Scripts/_compiled/GOTHIC.DAT")
}

/// Script vm debug tool: prints small info for all symbols and detailed info
/// with the import calls for [`DEBUG_ID`]
#[test]
#[ignore = "manual script VM debug tool"]
fn debug_zengin_scripts() {
    let script_path = gothic_dat_path();
    let wasm_bytes = convert_daedalus_script(&script_path);
    let mut executor = ScriptManager::new(&wasm_bytes, ScriptOutputHandle::default());
    executor.load_symbol_table();

    let init_function_id = executor
        .try_get_function_id("init_newworld")
        .expect("init_newworld function");
    executor.call_function(init_function_id);
    let startup_function_id = executor
        .try_get_function_id("startup_newworld")
        .expect("startup_newworld function");
    executor.call_function(startup_function_id);
    executor.drain_instance_inits();
    executor.call_npc_routines();
    executor.load_item_instances();
    executor.load_npc_instances();
    executor.load_dialogs_information();

    let symbols_num = executor.get_all_symbols_num();
    for index in 0..symbols_num {
        let Some(index) = SymbolId::new(index) else {
            continue;
        };
        let info = executor.get_symbol_info(index);
        let name = executor.call_get_name(index);
        match info.function {
            Some(function) => {
                println!(
                    "{}) kind({:?}), name({name}) fn({function})",
                    index.value(),
                    info.kind
                );
            }
            None => println!("{}) kind({:?}), name({name})", index.value(), info.kind),
        }
    }

    let debug_symbol = SymbolId::new(DEBUG_ID as i32).expect("DEBUG_ID should be a valid symbol");
    let debug_id = executor
        .ensure_object(debug_symbol)
        .expect("DEBUG_ID should be an instance symbol");

    println!("\n=== detailed info for {DEBUG_ID} ===");
    let info = executor.get_symbol_info(debug_symbol);
    println!("info: {info:?}");
    println!("name: {:?}", executor.call_get_name(debug_symbol));

    if info.kind == SymbolKind::Instance {
        debug_npc_routine(&mut executor, debug_id);
    } else {
        println!("calling symbol as function");
        // DEBUG_ID is verified as an instance above, instances are callable
        executor.call_function(FunctionId::from_symbol(debug_symbol));
    }
}

/// Verifies `Npc_ExchangeRoutine` name resolution: the suffix is the `C_Npc.id`
/// member, so `none_100_xardas` (instance symbol id 11156) must resolve
/// `rtn_start_100`, not `rtn_start_11156`.
#[test]
#[ignore = "manual script VM debug tool"]
fn debug_exchange_routine() {
    let script_path = gothic_dat_path();
    let wasm_bytes = convert_daedalus_script(&script_path);
    let mut executor = ScriptManager::new(&wasm_bytes, ScriptOutputHandle::default());
    executor.load_symbol_table();

    let symbol = executor.get_symbol_id("none_100_xardas");
    let Some(npc) = executor.ensure_object(symbol) else {
        println!("none_100_xardas is not an instance symbol");
        return;
    };
    println!("none_100_xardas instance id: {}", npc.value());

    executor.exchange_routine(npc, "START");

    let entries = crate::NpcObjectId::from_instance(npc)
        .and_then(|key| executor.npc_instances().get(&key))
        .map_or_default(|instance| {
            instance
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .routine
                .entries
                .len()
        });
    println!("routine entries after exchange: {entries}");
    assert_ne!(entries, 0, "rtn_start_100 did not register routine entries");
}

/// Verifies the save/restore of duplicated-spawn copies against the real script.
#[test]
#[ignore = "manual script VM debug tool"]
fn debug_npc_copy_save_restore() {
    let script_path = gothic_dat_path();
    let wasm_bytes = convert_daedalus_script(&script_path);
    let mut executor = ScriptManager::new(&wasm_bytes, ScriptOutputHandle::default());
    executor.load_symbol_table();

    let source = executor
        .try_get_symbol_id("ywolf")
        .expect("ywolf should be an instance symbol");
    let source_id = InstanceId::new(source.value()).expect("source id");
    let first = executor
        .store
        .data_mut()
        .allocate_instance_object(source_id)
        .expect("first object");
    let copy = executor
        .store
        .data_mut()
        .allocate_instance_object(source_id)
        .expect("second object");
    assert_ne!(copy, first, "the second spawn is a separate object");
    assert_eq!(
        executor.store.data().typed.source_of(copy.value() as u32),
        Some(source.value() as u32)
    );

    let snapshot = executor.snapshot_save();
    assert!(
        snapshot
            .instances
            .iter()
            .any(|values| values.id == copy.value()),
        "object typed words are saved in the instances section"
    );

    let mut restored = ScriptManager::new(&wasm_bytes, ScriptOutputHandle::default());
    restored.load_symbol_table();
    restored.insert_saved_objects(&snapshot.instances);
    restored.restore_saved_object_values(&snapshot.instances);

    assert!(
        restored
            .store
            .data()
            .typed
            .npc(copy.value() as u32)
            .is_some()
    );
    println!(
        "npc object({}) restored from source({})",
        copy.value(),
        source.value()
    );
}

/// Prints the hitpoints of a npc instance, verifying the `get-npc-info` export
#[test]
#[ignore = "manual script VM debug tool"]
fn debug_npc_hitpoints() {
    let script_path = gothic_dat_path();
    let wasm_bytes = convert_daedalus_script(&script_path);
    let mut executor = ScriptManager::new(&wasm_bytes, ScriptOutputHandle::default());
    executor.load_symbol_table();

    for name in ["pc_hero", "vlk_449_lares"] {
        let symbol = executor.get_symbol_id(name);
        let Some(npc) = executor.ensure_object(symbol) else {
            println!("symbol({name}) is not an instance");
            continue;
        };
        println!("{name} hitpoints: {:?}", executor.hitpoints(npc));
    }
}

/// Prints the routine entries of the npc instance and executes its active
/// routine state function, so its import calls show up in the recording
fn debug_npc_routine(executor: &mut ScriptManager, npc_id: InstanceId) {
    let hour = 8;
    let debug_info = {
        let Some(key) = crate::NpcObjectId::from_instance(npc_id) else {
            println!("npc {npc_id} is not an object id");
            return;
        };
        let Some(instance) = executor.npc_instances().get(&key) else {
            println!("npc {npc_id} has NO loaded_state.npc_instances entry");
            return;
        };
        let instance = instance
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let routine_entries = format!("{:?}", instance.routine.entries);
        let active_entry = instance
            .get_routine_entry(hour * 60)
            .map(|entry| (entry.state_fn, format!("{entry:?}")));
        (routine_entries, active_entry)
    };
    println!("routine entries: {}", debug_info.0);

    let Some((state_fn, entry_debug)) = debug_info.1 else {
        println!("no routine entry active at {hour}:00");
        return;
    };
    println!("active entry at {hour}:00: {entry_debug}");
    let Some(state_fn) = state_fn else {
        println!("entry has no state function");
        return;
    };

    println!(
        "state_fn name: {:?}",
        executor.call_get_name(state_fn.symbol())
    );
    let functions = executor.resolve_routine_functions(state_fn);
    executor.call_routine_start(npc_id, functions);
    let ended = executor.call_routine_loop(npc_id, functions);
    println!("loop ended: {ended}");
}

/// Documents why the player uses the `pc_hero` instance: the `hero` instance
/// global has no data of its own (hitpoints 0), the player data lives in
/// `PC_HERO`
#[test]
#[ignore = "manual script VM debug tool"]
fn debug_player_instance_hitpoints() {
    let script_path = gothic_dat_path();
    let wasm_bytes = convert_daedalus_script(&script_path);
    let mut executor = ScriptManager::new(&wasm_bytes, ScriptOutputHandle::default());
    executor.load_symbol_table();

    let Some(npc) = executor.symbol_object("pc_hero") else {
        println!("pc_hero is not an instance");
        return;
    };
    println!("player instance hitpoints: {:?}", executor.hitpoints(npc));
}
