use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use avian3d::prelude::LinearVelocity;
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;

use super::animation_triggers::defs::{AnimationSoundDef, AnimationTriggerDef};
use super::animation_triggers::{AnimationTriggers, crossed_sounds, crossed_triggers};
use super::auto_anim_sequencer::AutoAnimSequencer;
use super::components::{AnimationEnds, AnimationState, AnimationTrigger, FrameState};
use super::data::{AnimationData, AnimationSample};
use super::locomotion::{ATOMIC_SCALE, TIME_SCALE, advance_animation, update_animations};
use crate::PlayerCharacter;
use crate::gameplay::character::{CharacterController, NpcPhysicsActiveMarker, NpcPhysicsMarker};

#[test]
fn plays_half_frame_at_natural_pace() {
    let state = runl_state(Some(runl_movement()));
    // Half of one frame time (1/25 s)
    let update = advance_animation(&state, 0.02).unwrap();

    assert_eq!(update.start_frame, 0);
    assert_eq!(update.end_frame, 1);
    assert!((update.mul_1000 as f32 / ATOMIC_SCALE - 0.5).abs() < 0.01);
    assert!(!update.finished);
    // Movement of half a frame: linear interpolation into the first frame step
    assert!((update.delta_movement.y - 0.5 * 0.135_191_35).abs() < 1e-4);
}

#[test]
fn advances_one_frame_per_frame_time() {
    let state = runl_state(Some(runl_movement()));
    let update = advance_animation(&state, 1.0 / 25.0).unwrap();

    // Exactly one frame time lands on frame 1
    assert_eq!(update.start_frame, 1);
    assert_eq!(update.end_frame, 2);
    assert_eq!(update.mul_1000, 0);
    assert!(!update.finished);
    assert!((update.delta_movement.y - 0.135_191_35).abs() < 1e-3);
    assert!((update.time_us as f32 / TIME_SCALE - 0.04).abs() < 1e-5);
}

#[test]
fn loop_travels_the_full_root_movement() {
    let movement = runl_movement();
    let total = movement[19].y + (movement[19].y - movement[18].y);

    let state = runl_state(Some(movement));
    // Simulate one loop with 60 fps steps; travelled distance must match the
    // extrapolated full loop movement.
    let mut travelled = 0.0;
    for _ in 0..48 {
        let update = advance_animation(&state, 1.0 / 60.0).unwrap();
        state.time_us.store(update.time_us, Ordering::Release);
        travelled += update.delta_movement.y;
    }
    assert!((travelled - total).abs() < 1e-3, "travelled {travelled}");
}

#[test]
fn lateral_root_movement_moves_entity_sideways() {
    let mut world = World::new();
    let mut assets = Assets::<AnimationData>::default();
    let handle = assets.add(test_animation());
    world.insert_resource(assets);
    let mut time = Time::<()>::default();
    time.advance_by(Duration::from_secs_f32(1.0 / 60.0));
    world.insert_resource(time);
    world.init_resource::<Messages<AnimationEnds>>();
    world.init_resource::<Messages<AnimationTrigger>>();
    world.init_resource::<Messages<super::components::AnimationSound>>();
    world.init_resource::<Messages<super::components::AnimationGroundSound>>();
    world.init_resource::<AnimationTriggers>();

    let lateral: Vec<Vec2> = runl_movement()
        .iter()
        .map(|movement| Vec2::new(movement.y, 0.0))
        .collect();
    let mut sequencer = AutoAnimSequencer::new(handle);
    sequencer.set_root_motion(true);
    let model = world
        .spawn((
            runl_state(Some(lateral)),
            sequencer,
            Transform::default(),
            GlobalTransform::default(),
        ))
        .id();

    world.run_system_once(update_animations).unwrap();

    let translation = world.get::<Transform>(model).unwrap().translation;
    assert!(translation.x > 0.0, "translation {translation:?}");
    assert!(translation.z.abs() < 1e-6, "translation {translation:?}");
}

#[test]
fn root_motion_becomes_velocity_for_physics_npcs() {
    let mut world = World::new();
    let mut assets = Assets::<AnimationData>::default();
    let handle = assets.add(test_animation());
    world.insert_resource(assets);
    let mut time = Time::<()>::default();
    time.advance_by(Duration::from_secs_f32(1.0 / 60.0));
    world.insert_resource(time);
    world.init_resource::<Messages<AnimationEnds>>();
    world.init_resource::<Messages<AnimationTrigger>>();
    world.init_resource::<Messages<super::components::AnimationSound>>();
    world.init_resource::<Messages<super::components::AnimationGroundSound>>();
    world.init_resource::<AnimationTriggers>();

    let lateral: Vec<Vec2> = runl_movement()
        .iter()
        .map(|movement| Vec2::new(movement.y, 0.0))
        .collect();
    let mut sequencer = AutoAnimSequencer::new(handle);
    sequencer.set_root_motion(true);
    let model = world
        .spawn((
            runl_state(Some(lateral)),
            sequencer,
            Transform::default(),
            GlobalTransform::default(),
            NpcPhysicsMarker,
            NpcPhysicsActiveMarker,
            LinearVelocity::default(),
        ))
        .id();

    world.run_system_once(update_animations).unwrap();

    let velocity = world.get::<LinearVelocity>(model).unwrap();
    assert!(velocity.x > 0.0, "velocity {velocity:?}");
    assert!(velocity.z.abs() < 1e-6, "velocity {velocity:?}");
    // A physics npc is moved by `move_and_slide`, not by the animation update.
    assert_eq!(
        world.get::<Transform>(model).unwrap().translation,
        Vec3::ZERO
    );
}

#[test]
fn root_motion_becomes_velocity_for_player() {
    let mut world = World::new();
    let mut assets = Assets::<AnimationData>::default();
    let handle = assets.add(test_animation());
    world.insert_resource(assets);
    let mut time = Time::<()>::default();
    time.advance_by(Duration::from_secs_f32(1.0 / 60.0));
    world.insert_resource(time);
    world.init_resource::<Messages<AnimationEnds>>();
    world.init_resource::<Messages<AnimationTrigger>>();
    world.init_resource::<Messages<super::components::AnimationSound>>();
    world.init_resource::<Messages<super::components::AnimationGroundSound>>();
    world.init_resource::<AnimationTriggers>();

    let lateral: Vec<Vec2> = runl_movement()
        .iter()
        .map(|movement| Vec2::new(movement.y, 0.0))
        .collect();
    let mut sequencer = AutoAnimSequencer::new(handle);
    sequencer.set_root_motion(true);
    let model = world
        .spawn((
            runl_state(Some(lateral)),
            sequencer,
            Transform::default(),
            GlobalTransform::default(),
            CharacterController,
            LinearVelocity(Vec3::Y * 7.0),
        ))
        .id();

    world.run_system_once(update_animations).unwrap();

    let velocity = world.get::<LinearVelocity>(model).unwrap();
    assert!(velocity.x > 0.0, "velocity {velocity:?}");
    assert!(velocity.z.abs() < 1e-6, "velocity {velocity:?}");
    assert_eq!(velocity.y, 7.0, "velocity {velocity:?}");
    assert_eq!(
        world.get::<Transform>(model).unwrap().translation,
        Vec3::ZERO
    );
}

#[test]
fn long_pause_wraps_multiple_loops() {
    let movement = runl_movement();
    let total = movement[19].y + (movement[19].y - movement[18].y);

    let state = runl_state(Some(movement.clone()));
    // 1.7 s is two loops (1.6 s) plus 0.1 s into the new loop
    let update = advance_animation(&state, 1.7).unwrap();

    let expected = 2.0 * total + movement[2].y + (movement[3].y - movement[2].y) * 0.5;
    assert!((update.delta_movement.y - expected).abs() < 1e-3);
    assert_eq!(update.start_frame, 2);
    assert!(update.finished);
}

#[test]
fn animation_without_root_movement_does_not_move_entity() {
    let state = runl_state(None);
    let update = advance_animation(&state, 0.02).unwrap();

    assert_eq!(update.delta_movement, Vec2::ZERO);
    assert_eq!(update.start_frame, 0);
}

#[test]
fn invalid_animation_data_is_skipped() {
    let state = runl_state(None);
    let state = AnimationState {
        fps: 0.0,
        frames_num: 0,
        ..state
    };
    assert!(advance_animation(&state, 0.02).is_none());
}

#[test]
fn queued_next_replaces_finished_animation() {
    let mut assets = Assets::<AnimationData>::default();
    let first = assets.add(test_animation());
    let second = assets.add(test_animation());

    // 2 s into the 0.8 s loop: the animation finished this step
    let state = runl_state(Some(runl_movement()));
    state.time_us.store(2_000_000, Ordering::Release);
    let mut sequencer = AutoAnimSequencer::new(first.clone());
    sequencer.queue_animation(second.clone(), false);
    let (mut world, model) = run_update_animations(assets, state, sequencer);
    world.run_system_once(update_animations).unwrap();

    let sequencer = world.get::<AutoAnimSequencer>(model).unwrap();
    assert_eq!(sequencer.current_animation(), &second);
    assert_eq!(sequencer.planned_animation(), None);
}

#[test]
fn interrupt_current_replaces_playing_animation() {
    let mut assets = Assets::<AnimationData>::default();
    let first = assets.add(test_animation());
    let second = assets.add(test_animation());

    // The animation just started, but the queued next may interrupt it
    let mut sequencer = AutoAnimSequencer::new(first.clone());
    sequencer.queue_animation(second.clone(), true);
    let (mut world, model) =
        run_update_animations(assets, runl_state(Some(runl_movement())), sequencer);
    world.run_system_once(update_animations).unwrap();

    let sequencer = world.get::<AutoAnimSequencer>(model).unwrap();
    assert_eq!(sequencer.current_animation(), &second);
    assert_eq!(sequencer.planned_animation(), None);
}

#[test]
fn queued_next_waits_for_current_to_end() {
    let mut assets = Assets::<AnimationData>::default();
    let first = assets.add(AnimationData::default());
    let second = assets.add(AnimationData::default());

    // The animation just started and may not be interrupted
    let mut sequencer = AutoAnimSequencer::new(first.clone());
    sequencer.queue_animation(second.clone(), false);
    let (mut world, model) =
        run_update_animations(assets, runl_state(Some(runl_movement())), sequencer);
    world.run_system_once(update_animations).unwrap();

    let sequencer = world.get::<AutoAnimSequencer>(model).unwrap();
    assert_eq!(sequencer.current_animation(), &first);
    assert_eq!(sequencer.planned_animation(), Some(&second));
}

#[test]
fn single_frame_animation_holds_its_frame() {
    let state = runl_state(None);
    let state = AnimationState {
        fps: 25.0,
        frames_num: 1,
        ..state
    };
    let update = advance_animation(&state, 0.04).unwrap();

    assert_eq!(update.start_frame, 0);
    assert_eq!(update.end_frame, 0);
    assert!(update.finished);
    assert_eq!(update.delta_movement, Vec2::ZERO);
}

#[test]
fn animation_ends_fires_when_entering_end_window() {
    let mut assets = Assets::<AnimationData>::default();
    let current = assets.add(test_animation());
    let state = runl_state(Some(runl_movement()));
    // 16 frames in (of 20): the next two frame step crosses into the
    // last_frame-2 window (frame 18)
    state.time_us.store(640_000, Ordering::Release);
    let (mut world, model) =
        run_update_animations(assets, state, AutoAnimSequencer::new(current.clone()));
    world.entity_mut(model).insert(PlayerCharacter);
    world
        .resource_mut::<Time<()>>()
        .advance_by(Duration::from_secs_f32(0.08));

    world.run_system_once(update_animations).unwrap();

    let ends: Vec<_> = world
        .resource::<Messages<AnimationEnds>>()
        .iter_current_update_messages()
        .collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].who, model);
    assert_eq!(ends[0].what_animation, current);
}

#[test]
fn two_frame_loop_emits_end_at_the_wrap() {
    let mut assets = Assets::<AnimationData>::default();
    let current = assets.add(AnimationData::default());
    // A two frame loop (0.08 s) has no end window: progress can never go
    // below frame 0, so the wrap itself must be the end signal.
    let mut state = runl_state(None);
    state.fps = 25.0;
    state.frames_num = 2;
    state.time_us.store(70_000, Ordering::Release);
    let (mut world, model) =
        run_update_animations(assets, state, AutoAnimSequencer::new(current.clone()));
    world.entity_mut(model).insert(PlayerCharacter);
    world
        .resource_mut::<Time<()>>()
        .advance_by(Duration::from_secs_f32(0.02));

    world.run_system_once(update_animations).unwrap();

    let ends: Vec<_> = world
        .resource::<Messages<AnimationEnds>>()
        .iter_current_update_messages()
        .collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].who, model);
    assert_eq!(ends[0].what_animation, current);
}

#[test]
fn two_frame_loop_emits_one_end_per_loop() {
    let mut assets = Assets::<AnimationData>::default();
    let current = assets.add(AnimationData::default());
    let mut state = runl_state(None);
    state.fps = 25.0;
    state.frames_num = 2;
    state.time_us.store(70_000, Ordering::Release);
    let (mut world, model) =
        run_update_animations(assets, state, AutoAnimSequencer::new(current.clone()));
    world.entity_mut(model).insert(PlayerCharacter);

    let mut ends = 0;
    for _ in 0..4 {
        world
            .resource_mut::<Time<()>>()
            .advance_by(Duration::from_secs_f32(0.02));
        world.run_system_once(update_animations).unwrap();
        // `Messages::update` (the buffer swap/clear) is a separate system that
        // `run_system_once` does not run, so drain the ends manually.
        ends += world
            .resource_mut::<Messages<AnimationEnds>>()
            .update_drain()
            .count();
    }

    // 4 steps of 0.02 s cover 0.08 s = exactly one loop: the wrap fires a
    // single end, not one per step.
    assert_eq!(ends, 1);
}

#[test]
fn animation_messages_only_fire_for_players() {
    let mut assets = Assets::<AnimationData>::default();
    let current = assets.add(test_animation());
    let state = runl_state(Some(runl_movement()));
    state.time_us.store(640_000, Ordering::Release);
    let (mut world, _model) = run_update_animations(assets, state, AutoAnimSequencer::new(current));

    world.run_system_once(update_animations).unwrap();

    assert_eq!(
        world
            .resource::<Messages<AnimationEnds>>()
            .iter_current_update_messages()
            .count(),
        0
    );
    assert_eq!(
        world
            .resource::<Messages<AnimationTrigger>>()
            .iter_current_update_messages()
            .count(),
        0
    );
}

#[test]
fn triggers_fire_on_frame_crossing() {
    let triggers = [AnimationTriggerDef {
        frame: 12,
        name: "BOWSHOOT".to_string(),
    }];

    let crossed: Vec<&str> = crossed_triggers(&triggers, 10.0, 13.0, false)
        .map(|trigger| trigger.name.as_str())
        .collect();
    assert_eq!(crossed, ["BOWSHOOT"]);

    let crossed: Vec<&str> = crossed_triggers(&triggers, 13.0, 14.0, false)
        .map(|trigger| trigger.name.as_str())
        .collect();
    assert!(crossed.is_empty());

    // A step that wrapped fires the trigger when it lies in the covered span
    // (from after `old_progress` around to `new_progress`)
    let crossed: Vec<&str> = crossed_triggers(&triggers, 1.0, 2.0, true)
        .map(|trigger| trigger.name.as_str())
        .collect();
    assert_eq!(crossed, ["BOWSHOOT"]);

    // ... but not when the wrap skipped over it in both directions
    let crossed: Vec<&str> = crossed_triggers(&triggers, 13.0, 2.0, true)
        .map(|trigger| trigger.name.as_str())
        .collect();
    assert!(crossed.is_empty());
}

#[test]
fn frame_zero_trigger_fires_at_animation_start() {
    let triggers = [AnimationTriggerDef {
        frame: 0,
        name: "HIT_LIMB".to_string(),
    }];

    let crossed: Vec<&str> = crossed_triggers(&triggers, 0.0, 0.5, false)
        .map(|trigger| trigger.name.as_str())
        .collect();
    assert_eq!(crossed, ["HIT_LIMB"]);
}

#[test]
fn sounds_fire_on_frame_crossing() {
    let sounds = [AnimationSoundDef {
        frame: 12,
        name: "WAR_AMBIENT".to_string(),
        range: 2500.0,
    }];

    let crossed: Vec<&str> = crossed_sounds(&sounds, 10.0, 13.0, false)
        .map(|sound| sound.name.as_str())
        .collect();
    assert_eq!(crossed, ["WAR_AMBIENT"]);

    let crossed: Vec<&str> = crossed_sounds(&sounds, 13.0, 14.0, false)
        .map(|sound| sound.name.as_str())
        .collect();
    assert!(crossed.is_empty());

    let crossed: Vec<&str> = crossed_sounds(&sounds, 1.0, 2.0, true)
        .map(|sound| sound.name.as_str())
        .collect();
    assert_eq!(crossed, ["WAR_AMBIENT"]);
}

/// Root movement dumped from the real `HUMANS-S_RUNL.MAN` (20 frames, 25 fps),
/// forward is the Z component.
fn runl_movement() -> Vec<Vec2> {
    vec![
        0.0,
        0.135_191_35,
        0.278_536_53,
        0.417_026_82,
        0.548_234_6,
        0.678_073_1,
        0.807_911_5,
        0.939_866_3,
        1.072_817,
        1.203_651_1,
        1.329_132_7,
        1.436_812_8,
        1.538_019_4,
        1.655_036,
        1.813_443_9,
        1.985_109_6,
        2.161_007_6,
        2.332_237_5,
        2.489_898_7,
        2.624_903_2,
    ]
    .into_iter()
    .map(|z| Vec2::new(0.0, z))
    .collect()
}

fn runl_state(movement: Option<Vec<Vec2>>) -> AnimationState {
    AnimationState {
        frame_state: Arc::new(FrameState {
            start_frame: AtomicU32::new(0),
            end_frame: AtomicU32::new(1),
            mul_1000: AtomicU32::new(0),
            needs_update: AtomicBool::new(true),
            root_motion: AtomicBool::new(false),
            cancel_root_translation: AtomicBool::new(false),
            pose_offset: Mutex::new(Vec3::ZERO),
        }),
        fps: 25.0,
        frames_num: 20,
        time_us: AtomicU32::new(0),
        movement,
        base_pos_node_index: 0,
    }
}

/// Builds a two-frame animation so it passes the `frames_num > 1` guard
/// in `update_animations`.
fn test_animation() -> AnimationData {
    AnimationData::new(
        vec![
            AnimationSample::default(),
            AnimationSample::default(),
            AnimationSample::default(),
            AnimationSample::default(),
        ],
        vec![0],
        2,
        25.0,
    )
}

/// Builds a world with a single near skeleton for `update_animations`.
/// Time does not advance; the animation progress is pre-loaded via the
/// state's `time_us`.
fn run_update_animations(
    assets: Assets<AnimationData>,
    state: AnimationState,
    sequencer: AutoAnimSequencer,
) -> (World, Entity) {
    let mut world = World::new();
    world.insert_resource(assets);
    // `update_animations` reads the generic `Time`, which TimePlugin
    // normally inserts alongside the specialized ones
    world.insert_resource(Time::<()>::default());
    world.init_resource::<Messages<AnimationEnds>>();
    world.init_resource::<Messages<AnimationTrigger>>();
    world.init_resource::<Messages<super::components::AnimationSound>>();
    world.init_resource::<Messages<super::components::AnimationGroundSound>>();
    world.init_resource::<AnimationTriggers>();
    let model = world
        .spawn((state, sequencer, GlobalTransform::default()))
        .id();
    (world, model)
}
