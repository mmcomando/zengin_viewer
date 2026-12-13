//! Trigger vobs: the name-addressed event bus plus area touch activation.

use bevy::prelude::*;
use zen_kit_rs::misc::{MessageFilterAction, TriggerBatchMode};

use crate::AppState;
use crate::common::{AreaTrigger, TriggerAction};
use crate::sim_port::{SimPort, SimRequest};
use crate::world_entity::WorldEntityMarker;

use super::{AreaEntered, AreaLeft, AreaOccupants, AreaSubjects, AreaTransitions, VolumeArea};

pub struct TriggersPlugin;

impl Plugin for TriggersPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<VobTrigger>();
        app.add_message::<VobUntrigger>();
        app.add_message::<VobEnable>();
        app.add_systems(
            Update,
            (
                on_vob_trigger,
                on_vob_untrigger,
                on_vob_enable,
                on_area_entered,
                on_area_left,
                advance_pending_triggers,
            )
                .chain()
                .after(AreaTransitions)
                .run_if(in_state(AppState::InGame)),
        );
    }
}

/// Trigger event addressed to every vob whose name matches `target`.
#[derive(Message, Debug, Clone)]
pub struct VobTrigger {
    pub target: String,
}

/// Untrigger event addressed to every vob whose name matches `target`.
#[derive(Message, Debug, Clone)]
pub struct VobUntrigger {
    pub target: String,
}

/// Enable-state change addressed to every vob whose name matches `target`.
#[derive(Message, Debug, Clone)]
pub struct VobEnable {
    pub target: String,
    pub change: EnableChange,
}

#[derive(Debug, Clone, Copy)]
pub enum EnableChange {
    Enable,
    Disable,
    Toggle,
}

impl EnableChange {
    pub(crate) fn apply(self, enabled: &mut bool) {
        *enabled = match self {
            EnableChange::Enable => true,
            EnableChange::Disable => false,
            EnableChange::Toggle => !*enabled,
        };
    }
}

#[derive(Debug, Clone, Copy)]
enum Incoming {
    Trigger,
    Untrigger,
}

struct PendingFire {
    remaining: f32,
    action: PendingAction,
}

enum PendingAction {
    Trigger(String),
    Untrigger(String),
    Enable {
        target: String,
        change: EnableChange,
    },
    Script(String),
}

/// Runtime state of one trigger vob.
#[derive(Component)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the flags mirror the vob trigger block"
)]
pub struct Trigger {
    pub name: String,
    action: TriggerAction,
    enabled: bool,
    activations_left: i32,
    retrigger_wait: f32,
    fire_delay: f32,
    send_untrigger: bool,
    react_to_name: bool,
    react_to_on_touch: bool,
    last_fire: Option<f32>,
    pending: Vec<PendingFire>,
    list_next: usize,
    random_state: u32,
}

impl Trigger {
    fn new(data: AreaTrigger) -> Self {
        let random_state = data.name.bytes().fold(0x9E37_79B9u32, |state, byte| {
            state.wrapping_mul(31).wrapping_add(u32::from(byte))
        });
        Self {
            name: data.name,
            action: data.action,
            enabled: data.start_enabled,
            activations_left: data.max_activations,
            retrigger_wait: data.retrigger_wait,
            fire_delay: data.fire_delay,
            send_untrigger: data.send_untrigger,
            react_to_name: data.react_to_name,
            react_to_on_touch: data.react_to_on_touch,
            last_fire: None,
            pending: Vec::new(),
            list_next: 0,
            random_state,
        }
    }

    fn next_random(&mut self) -> u32 {
        self.random_state = self
            .random_state
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.random_state
    }

    fn queue(&mut self, target: String, delay: f32) {
        if target.is_empty() {
            return;
        }
        self.pending.push(PendingFire {
            remaining: self.fire_delay + delay,
            action: PendingAction::Trigger(target),
        });
    }

    fn queue_filter(&mut self, target: String, action: MessageFilterAction) {
        if target.is_empty() {
            return;
        }
        let pending = match action {
            MessageFilterAction::NONE => return,
            MessageFilterAction::TRIGGER => PendingAction::Trigger(target),
            MessageFilterAction::UNTRIGGER => PendingAction::Untrigger(target),
            MessageFilterAction::ENABLE => PendingAction::Enable {
                target,
                change: EnableChange::Enable,
            },
            MessageFilterAction::DISABLE => PendingAction::Enable {
                target,
                change: EnableChange::Disable,
            },
            MessageFilterAction::TOGGLE => PendingAction::Enable {
                target,
                change: EnableChange::Toggle,
            },
        };
        self.pending.push(PendingFire {
            remaining: self.fire_delay,
            action: pending,
        });
    }

    fn queue_script(&mut self, function: String) {
        self.pending.push(PendingFire {
            remaining: self.fire_delay,
            action: PendingAction::Script(function),
        });
    }

    fn queue_action(&mut self, incoming: Incoming) {
        let action = self.action.clone();
        match action {
            TriggerAction::EmitTarget(target) | TriggerAction::UntouchTarget(target) => {
                self.queue(target, 0.0);
            }
            TriggerAction::Script(function) => self.queue_script(function),
            TriggerAction::Filter {
                target,
                on_trigger,
                on_untrigger,
            } => {
                let eval = match incoming {
                    Incoming::Trigger => on_trigger,
                    Incoming::Untrigger => on_untrigger,
                };
                self.queue_filter(target, eval);
            }
            TriggerAction::List { mode, targets } => match mode {
                TriggerBatchMode::ALL => {
                    for (target, delay) in targets {
                        self.queue(target, delay);
                    }
                }
                TriggerBatchMode::NEXT => {
                    if targets.is_empty() {
                        return;
                    }
                    let index = self.list_next % targets.len();
                    self.list_next = (index + 1) % targets.len();
                    let (target, delay) = &targets[index];
                    self.queue(target.clone(), *delay);
                }
                TriggerBatchMode::RANDOM => {
                    if targets.is_empty() {
                        return;
                    }
                    let index = (self.next_random() as usize) % targets.len();
                    let (target, delay) = &targets[index];
                    self.queue(target.clone(), *delay);
                }
            },
        }
    }
}

/// Builds a trigger entity from a loaded vob. The area is degenerate for pure
/// event nodes, which never report a touch.
pub(crate) fn spawn_triggers(commands: &mut Commands, triggers: Vec<AreaTrigger>) {
    for data in triggers {
        let touch =
            data.react_to_on_touch || matches!(&data.action, TriggerAction::UntouchTarget(_));
        commands.spawn((
            WorldEntityMarker,
            VolumeArea {
                name: data.name.clone(),
                bounds: data.bounds,
                body_offset: 0.0,
            },
            AreaSubjects {
                player: touch && data.respond_to_pc,
                npc: touch && data.respond_to_npc,
            },
            AreaOccupants::default(),
            Trigger::new(data),
        ));
    }
}

fn can_fire(trigger: &Trigger, now: f32) -> bool {
    if !trigger.enabled || trigger.activations_left == 0 {
        return false;
    }
    !trigger
        .last_fire
        .is_some_and(|last| now - last < trigger.retrigger_wait)
}

fn activate(trigger: &mut Trigger, now: f32, incoming: Incoming) {
    if trigger.activations_left > 0 {
        trigger.activations_left -= 1;
    }
    trigger.last_fire = Some(now);
    trigger.queue_action(incoming);
}

fn on_vob_trigger(
    mut events: MessageReader<VobTrigger>,
    mut triggers: Query<&mut Trigger>,
    time: Res<Time>,
) {
    let now = time.elapsed_secs();
    for event in events.read() {
        for mut trigger in &mut triggers {
            if !trigger.react_to_name
                || !trigger.name.eq_ignore_ascii_case(&event.target)
                || !can_fire(&trigger, now)
            {
                continue;
            }
            activate(&mut trigger, now, Incoming::Trigger);
        }
    }
}

fn on_vob_untrigger(
    mut events: ParamSet<(MessageReader<VobUntrigger>, MessageWriter<VobUntrigger>)>,
    mut triggers: Query<&mut Trigger>,
    time: Res<Time>,
) {
    let now = time.elapsed_secs();
    let mut targets = Vec::new();
    for event in events.p0().read() {
        for mut trigger in &mut triggers {
            if !trigger.name.eq_ignore_ascii_case(&event.target) {
                continue;
            }
            // A message filter transforms every event it receives, so it takes
            // untriggers regardless of the `sendUntrigger` flag.
            if matches!(&trigger.action, TriggerAction::Filter { .. }) {
                if can_fire(&trigger, now) {
                    activate(&mut trigger, now, Incoming::Untrigger);
                }
                continue;
            }
            if !trigger.send_untrigger {
                continue;
            }
            let TriggerAction::EmitTarget(target) = &trigger.action else {
                continue;
            };
            if !target.is_empty() {
                targets.push(target.clone());
            }
        }
    }
    for target in targets {
        events.p1().write(VobUntrigger { target });
    }
}

fn on_vob_enable(mut events: MessageReader<VobEnable>, mut triggers: Query<&mut Trigger>) {
    for event in events.read() {
        for mut trigger in &mut triggers {
            if trigger.name.eq_ignore_ascii_case(&event.target) {
                event.change.apply(&mut trigger.enabled);
            }
        }
    }
}

fn on_area_entered(
    mut events: MessageReader<AreaEntered>,
    mut triggers: Query<&mut Trigger>,
    time: Res<Time>,
) {
    let now = time.elapsed_secs();
    for event in events.read() {
        let Ok(mut trigger) = triggers.get_mut(event.area) else {
            continue;
        };
        if !trigger.react_to_on_touch || !can_fire(&trigger, now) {
            continue;
        }
        activate(&mut trigger, now, Incoming::Trigger);
    }
}

fn on_area_left(
    mut events: MessageReader<AreaLeft>,
    mut triggers: Query<&mut Trigger>,
    time: Res<Time>,
) {
    let now = time.elapsed_secs();
    for event in events.read() {
        let Ok(mut trigger) = triggers.get_mut(event.area) else {
            continue;
        };
        if !matches!(&trigger.action, TriggerAction::UntouchTarget(_)) || !can_fire(&trigger, now) {
            continue;
        }
        activate(&mut trigger, now, Incoming::Untrigger);
    }
}

fn advance_pending_triggers(
    time: Res<Time>,
    sim: Res<SimPort>,
    mut triggers: Query<&mut Trigger>,
    mut out: MessageWriter<VobTrigger>,
    mut untrigger_out: MessageWriter<VobUntrigger>,
    mut enable_out: MessageWriter<VobEnable>,
) {
    let dt = time.delta_secs();
    for mut trigger in &mut triggers {
        if trigger.pending.is_empty() {
            continue;
        }
        trigger.pending.retain_mut(|pending| {
            pending.remaining -= dt;
            if pending.remaining > 0.0 {
                return true;
            }
            match &pending.action {
                PendingAction::Trigger(target) => {
                    out.write(VobTrigger {
                        target: target.clone(),
                    });
                }
                PendingAction::Untrigger(target) => {
                    untrigger_out.write(VobUntrigger {
                        target: target.clone(),
                    });
                }
                PendingAction::Enable { target, change } => {
                    enable_out.write(VobEnable {
                        target: target.clone(),
                        change: *change,
                    });
                }
                PendingAction::Script(function) => {
                    sim.send(SimRequest::CallScriptFunction {
                        name: function.clone(),
                    });
                }
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::AreaTrigger;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::shape::Aabb3d;

    fn trigger_data(action: TriggerAction, max_activations: i32) -> AreaTrigger {
        AreaTrigger {
            name: "TRIG".to_string(),
            bounds: Aabb3d::from_min_max(Vec3::splat(-1.0), Vec3::splat(1.0)),
            action,
            start_enabled: true,
            max_activations,
            retrigger_wait: 0.0,
            fire_delay: 0.0,
            send_untrigger: false,
            react_to_name: true,
            react_to_on_touch: true,
            respond_to_pc: true,
            respond_to_npc: true,
        }
    }

    fn trigger_world(action: TriggerAction, max_activations: i32) -> (World, Entity) {
        let mut world = World::new();
        world.init_resource::<Messages<VobTrigger>>();
        world.init_resource::<Messages<VobUntrigger>>();
        world.init_resource::<Messages<VobEnable>>();
        world.init_resource::<Time>();
        world.init_resource::<SimPort>();
        let entity = world
            .spawn(Trigger::new(trigger_data(action, max_activations)))
            .id();
        (world, entity)
    }

    fn send(world: &mut World, name: &str) {
        world
            .resource_mut::<Messages<VobTrigger>>()
            .write(VobTrigger {
                target: name.to_string(),
            });
    }

    fn pending(world: &World, entity: Entity) -> Vec<String> {
        world
            .get::<Trigger>(entity)
            .unwrap()
            .pending
            .iter()
            .map(|pending| match &pending.action {
                PendingAction::Trigger(target)
                | PendingAction::Untrigger(target)
                | PendingAction::Script(target)
                | PendingAction::Enable { target, .. } => target.clone(),
            })
            .collect()
    }

    fn advance(world: &mut World) {
        world.run_system_once(advance_pending_triggers).unwrap();
    }

    #[test]
    fn emit_target_fires_once_when_capped() {
        let (mut world, entity) = trigger_world(TriggerAction::EmitTarget("MOV".to_string()), 1);
        send(&mut world, "TRIG");
        world.run_system_once(on_vob_trigger).unwrap();
        assert_eq!(pending(&world, entity), vec!["MOV".to_string()]);
        advance(&mut world);
        assert!(pending(&world, entity).is_empty());

        world.resource_mut::<Messages<VobTrigger>>().clear();
        send(&mut world, "TRIG");
        world.run_system_once(on_vob_trigger).unwrap();
        assert!(pending(&world, entity).is_empty(), "activation cap reached");
    }

    #[test]
    fn list_next_cycles_targets() {
        let (mut world, entity) = trigger_world(
            TriggerAction::List {
                mode: TriggerBatchMode::NEXT,
                targets: vec![("A".to_string(), 0.0), ("B".to_string(), 0.0)],
            },
            -1,
        );
        let mut fired = Vec::new();
        for _ in 0..3 {
            world.resource_mut::<Messages<VobTrigger>>().clear();
            send(&mut world, "TRIG");
            world.run_system_once(on_vob_trigger).unwrap();
            fired.extend(pending(&world, entity));
            advance(&mut world);
        }
        assert_eq!(fired, vec!["A", "B", "A"]);
    }

    #[test]
    fn message_filter_forwards_transformed_untrigger_without_send_untrigger() {
        let (mut world, entity) = trigger_world(
            TriggerAction::Filter {
                target: "OUT".to_string(),
                on_trigger: MessageFilterAction::NONE,
                on_untrigger: MessageFilterAction::TRIGGER,
            },
            -1,
        );
        world
            .resource_mut::<Messages<VobUntrigger>>()
            .write(VobUntrigger {
                target: "TRIG".to_string(),
            });
        world.run_system_once(on_vob_untrigger).unwrap();
        assert_eq!(pending(&world, entity), vec!["OUT".to_string()]);
    }

    #[test]
    fn message_filter_enable_changes_named_trigger() {
        let (mut world, entity) = trigger_world(
            TriggerAction::Filter {
                target: "T2".to_string(),
                on_trigger: MessageFilterAction::DISABLE,
                on_untrigger: MessageFilterAction::NONE,
            },
            -1,
        );
        let mut target_data = trigger_data(TriggerAction::EmitTarget("X".to_string()), -1);
        target_data.name = "T2".to_string();
        let target = world.spawn(Trigger::new(target_data)).id();

        send(&mut world, "TRIG");
        world.run_system_once(on_vob_trigger).unwrap();
        assert_eq!(pending(&world, entity).len(), 1);
        advance(&mut world);
        world.run_system_once(on_vob_enable).unwrap();

        assert!(!world.get::<Trigger>(target).unwrap().enabled);
    }
}
