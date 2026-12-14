//! Fighter tactic tables from `FIGHT.DAT`.
//!
//! In a retail install `FIGHT.DAT` carries the instantiated `C_FIGHTAI`
//! tables: one instance per situation and tactic (`FA_MY_W_FOCUS_<tactic>`,
//! `FA_ENEMY_PREHIT_<tactic>`), each filling its `move[6]` array in the
//! instance-init bytecode. The instance init only pushes constants and writes
//! them into the member array, so the tables are read without a second script
//! vm.

use std::io;
use std::path::Path;

use crate::daedalus::{CompiledDaedalusScript, Instruction, Symbol, SymbolKind};
use daedalus_typed::{FIGHT_AI_MOVES, FightAiMove, FightAiTables};

/// Name of the `C_FIGHTAI` member array filled by the instance init.
const MOVE_MEMBER_NAME: &str = "c_fightai.move";
/// Name of the constant holding the number of tactic tables.
const MAX_FIGHT_AI_NAME: &str = "max_fightai";
/// Prefix of the per-tactic instance the focused attack pool is read from.
const FOCUS_PREFIX: &str = "fa_my_w_focus_";
/// Prefix of the per-tactic instance the enemy wind-up reactions are read from.
const PREHIT_PREFIX: &str = "fa_enemy_prehit_";

/// Reads the tables from a compiled `FIGHT.DAT`.
///
/// The file needs the `C_FIGHTAI` class with its `MOVE` member; without it
/// the data is not a fighter table and the call fails.
pub fn load_fight_ai_tables(path: &Path) -> io::Result<FightAiTables> {
    let script = CompiledDaedalusScript::from_file(path)?;
    let Some(move_member) = script
        .symbols
        .iter()
        .position(|symbol| symbol.name == MOVE_MEMBER_NAME)
    else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} has no {MOVE_MEMBER_NAME} symbol", path.display()),
        ));
    };

    let count = tactic_count(&script);
    let mut focus = vec![Vec::new(); count];
    let mut enemy_prehit = vec![Vec::new(); count];
    for symbol in &script.symbols {
        if symbol.kind != SymbolKind::Instance {
            continue;
        }
        let Some(slot) = pool_slot(&mut focus, &mut enemy_prehit, &symbol.name) else {
            continue;
        };
        let Some(moves) = instance_moves(&script.symbols, symbol, move_member as u32) else {
            continue;
        };
        let moves: Vec<FightAiMove> = moves
            .iter()
            .map_while(|value| FightAiMove::from_value(*value))
            .collect();
        *slot = moves;
    }

    Ok(FightAiTables::new(focus, enemy_prehit))
}

/// Move pool of the instance's tactic, if the instance is a pool table.
fn pool_slot<'a>(
    focus: &'a mut [Vec<FightAiMove>],
    enemy_prehit: &'a mut [Vec<FightAiMove>],
    name: &str,
) -> Option<&'a mut Vec<FightAiMove>> {
    if let Some(tactic) = pool_tactic(name, FOCUS_PREFIX) {
        return focus.get_mut(tactic);
    }
    enemy_prehit.get_mut(pool_tactic(name, PREHIT_PREFIX)?)
}

/// Number of tactic tables, from `MAX_FIGHTAI` widened to the highest
/// instantiated tactic so a missing constant does not drop data.
fn tactic_count(script: &CompiledDaedalusScript) -> usize {
    let declared = script
        .symbols
        .iter()
        .find(|symbol| symbol.name == MAX_FIGHT_AI_NAME)
        .and_then(|symbol| symbol.default_values.first().copied())
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or_default();
    let instantiated = script
        .symbols
        .iter()
        .filter_map(|symbol| {
            pool_tactic(&symbol.name, FOCUS_PREFIX)
                .or_else(|| pool_tactic(&symbol.name, PREHIT_PREFIX))
        })
        .max()
        .map_or(0, |tactic| tactic + 1);
    declared.max(instantiated)
}

/// Tactic index of a `<prefix><tactic>` instance name.
fn pool_tactic(name: &str, prefix: &str) -> Option<usize> {
    let tactic = name.strip_prefix(prefix)?;
    tactic.parse().ok()
}

/// Values of the instance's `C_FIGHTAI.MOVE` array, read from its init code.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Only the instance-init instruction subset is interpreted"
)]
fn instance_moves(
    symbols: &[Symbol],
    instance: &Symbol,
    move_member: u32,
) -> Option<[i32; FIGHT_AI_MOVES]> {
    let function = instance.function.as_ref()?;
    let mut moves = [0; FIGHT_AI_MOVES];
    let mut stack: Vec<InitValue> = Vec::new();
    let mut current_instance = instance.index;

    for instruction in &function.instructions {
        match *instruction {
            Instruction::PushInt(value) => stack.push(InitValue::Int(value)),
            Instruction::PushVar(symbol) => {
                let data = symbols.get(symbol as usize)?;
                if data.is_class_var {
                    stack.push(InitValue::Reference { symbol, element: 0 });
                } else {
                    stack.push(InitValue::Int(*data.default_values.first()?));
                }
            }
            Instruction::PushArrayVar(symbol, element) => stack.push(InitValue::Reference {
                symbol,
                element: element as usize,
            }),
            Instruction::SetInstance(symbol) => current_instance = symbol,
            Instruction::AssignInteger => {
                let (reference, value) = (stack.pop()?, stack.pop()?);
                let InitValue::Reference { symbol, element } = reference else {
                    return None;
                };
                let InitValue::Int(value) = value else {
                    return None;
                };
                if symbol == move_member && current_instance == instance.index {
                    *moves.get_mut(element)? = value;
                }
            }
            Instruction::Return => break,
            _ => return None,
        }
    }

    Some(moves)
}

/// Stack entry of the instance-init interpreter.
#[derive(Debug, Clone, Copy)]
enum InitValue {
    Int(i32),
    Reference { symbol: u32, element: usize },
}
