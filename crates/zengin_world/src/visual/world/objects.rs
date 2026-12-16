use super::*;

use zen_kit_rs::model_scripts::ModelScript;

use crate::loaders::asset_paths::normalize_mesh_name;

/// Interactive mob classes driven by `AI_UseMob`; `oCMobContainer` has its
/// own loot flow.
pub(super) fn is_interactive_mob(type_: VobType) -> bool {
    matches!(
        type_,
        VobType::oCMobInter
            | VobType::oCMobBed
            | VobType::oCMobFire
            | VobType::oCMobLadder
            | VobType::oCMobSwitch
            | VobType::oCMobWheel
            | VobType::oCMobDoor
    )
}

pub(super) fn handle_mob(vfs: &Vfs, obj: &VirtualObject, data: &mut ZenGinWorldData) {
    let visual = obj.visual();
    let visual_name = visual.name();
    if visual.get_type() == VisualType::PARTICLE_EFFECT {
        data.particle_effects
            .push(particle_effect_spawn(obj, &visual));
    } else if is_fire_mob(obj)
        && let Some(effect) = model_particle_effect(vfs, data, &visual_name)
    {
        let tr = get_obj_tr(obj);
        data.particle_effects.push(ParticleEffectSpawn {
            effect,
            position: tr.translation,
            rotation: tr.rotation,
        });
    }
    // The engine loads the mesh of a `showVisual=false` mob as well, it only
    // skips drawing it. Keep the model to read the `ZS_POS*` attachment nodes.
    let archetype = (!visual_name.is_empty())
        .then(|| visual_asset_path(vfs, &visual))
        .flatten()
        .unwrap_or_default();
    let scheme = mob_scheme(&visual_name);
    // Switch-like behaviour follows the visual-derived scheme, not the vob
    // class: NEWWORLD stores most `BEDHIGH_*` beds in the `oCMobDoor` class, and
    // class checks would make beds skip the attachment point and auto-end. The
    // scheme fallback still covers mods that use another class for these vobs.
    let auto_end = is_switch_mob_scheme(&scheme);
    let no_move = scheme.eq_ignore_ascii_case("DOOR");
    let radius = vob_residency_radius(obj).unwrap_or_else(|| {
        warn_once!(
            "No bounds for mob vob({}), assuming {RESIDENCY_FALLBACK_RADIUS}m residency radius",
            obj.id()
        );
        RESIDENCY_FALLBACK_RADIUS
    });
    data.prototypes.insert(
        obj.id(),
        VobPrototype::Mob(SpawnMob {
            base: MobBase {
                vob_id: obj.id(),
                vob_name: obj.name(),
                focus_name: obj.movable_name(),
            },
            tr: get_obj_tr(obj),
            archetype,
            visual_hidden: !obj.show_visual(),
            collides: obj.cd_dynamic(),
            radius,
            scheme: scheme.clone(),
            visual_stem: mob_visual_stem(&visual_name),
            state_num: obj.interactive_state(),
            kind: MobSpawnKind::Interactive(InteractiveSpawn {
                use_with_item: obj.interactive_use_with_item(),
                on_state_func: obj.interactive_on_state_change_function(),
                condition_func: obj.interactive_condition_function(),
                rewind: obj.interactive_rewind(),
                trigger_target: obj.interactive_target(),
                auto_end,
                no_move,
            }),
            residency: None,
        }),
    );
}

pub(super) fn handle_mover(
    vfs: &Vfs,
    obj: &VirtualObject,
    has_visual: bool,
    data: &mut ZenGinWorldData,
) {
    let visual = obj.visual();
    let archetype = has_visual
        .then(|| visual_asset_path(vfs, &visual))
        .flatten()
        .unwrap_or_default();
    let keyframes = obj
        .mover_keyframes()
        .into_iter()
        .map(|keyframe| {
            Transform::from_translation(get_world_pos(keyframe.position.to_glam()))
                // Keyframe quaternions are stored transposed relative to the
                // vob rotation matrix, so frame 0 would otherwise not match the
                // vob's rest pose and the mover would rotate around a wrong
                // axis.
                .with_rotation(get_world_quat(keyframe.rotation.to_glam().conjugate()))
        })
        .collect();
    let radius = vob_residency_radius(obj).unwrap_or_else(|| {
        warn_once!(
            "No bounds for mover vob({}), assuming {RESIDENCY_FALLBACK_RADIUS}m residency radius",
            obj.id()
        );
        RESIDENCY_FALLBACK_RADIUS
    });
    data.prototypes.insert(
        obj.id(),
        VobPrototype::Mover(SpawnMover {
            vob_id: obj.id(),
            tr: get_obj_tr(obj),
            archetype,
            collides: obj.cd_dynamic(),
            radius,
            name: obj.name(),
            keyframes,
            // Archive speed is in zengin units per millisecond.
            speed: obj.mover_speed() * 1000.0 / ZENGIN_UNITS_PER_WORLD_UNIT,
            start_enabled: obj.trigger_start_enabled(),
            behavior: obj.mover_behavior(),
            residency: None,
        }),
    );
}

pub(super) fn handle_container(
    vfs: &Vfs,
    item_ids: &HashMap<String, ItemSymbolId>,
    obj: &VirtualObject,
    has_visual: bool,
    data: &mut ZenGinWorldData,
) {
    let visual = obj.visual();
    let visual_name = visual.name();
    let archetype = has_visual
        .then(|| visual_asset_path(vfs, &visual))
        .flatten()
        .unwrap();
    let vob_id = obj.id();
    let items = container_items(&obj.container_contents(), item_ids);
    let radius = vob_residency_radius(obj).unwrap_or_else(|| {
        warn_once!(
            "No bounds for container vob({}), assuming {RESIDENCY_FALLBACK_RADIUS}m residency radius",
            vob_id
        );
        RESIDENCY_FALLBACK_RADIUS
    });
    data.prototypes.insert(
        vob_id,
        VobPrototype::Mob(SpawnMob {
            base: MobBase {
                vob_id,
                vob_name: obj.name(),
                focus_name: obj.movable_name(),
            },
            tr: get_obj_tr(obj),
            archetype,
            visual_hidden: false,
            collides: obj.cd_dynamic(),
            radius,
            scheme: mob_scheme(&visual_name),
            visual_stem: mob_visual_stem(&visual_name),
            state_num: obj.interactive_state(),
            kind: MobSpawnKind::Container(ContainerSpawn {
                items,
                locked: obj.container_locked(),
                key: obj.container_key(),
                pick_string: obj.container_pick_string(),
                cracked: false,
            }),
            residency: None,
        }),
    );
}

/// Parses the `oCMobContainer.contents` string: `itemInstance[:count]` tokens
/// separated by commas or semicolons.
fn container_items(
    contents: &str,
    item_ids: &HashMap<String, ItemSymbolId>,
) -> Vec<(ItemSymbolId, i32)> {
    contents
        .split([',', ';'])
        .filter_map(|token| fun_name(item_ids, token))
        .collect()
}

fn fun_name(item_ids: &HashMap<String, ItemSymbolId>, token: &str) -> Option<(ItemSymbolId, i32)> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let (name, count) = token.split_once(':').unwrap_or((token, "1"));
    let count = if let Ok(count) = count.trim().parse::<i32>() {
        count
    } else {
        warn!("Invalid item count in container contents({token})");
        1
    };
    if count <= 0 {
        return None;
    }
    let name = name.trim().to_lowercase();
    let Some(instance_id) = item_ids.get(name.as_str()).copied() else {
        // TODO hardcoded skip for cleaner logs, this is really itfo_mutton missing (itfomutton exists)
        if name != "itfo_mutton" {
            warn!("Not found instance id for container item({name})");
        }
        return None;
    };
    Some((instance_id, count))
}

/// `Newworld\DragonIsland.zen` -> `Newworld/DragonIsland`.
pub(super) fn change_level_world_name(level: &str) -> String {
    let path = level.replace('\\', "/");
    let path = path.trim().trim_matches('/');
    match path.rsplit_once('.') {
        Some((stem, extension)) if extension.eq_ignore_ascii_case("zen") => {
            stem.trim_end_matches('/').to_string()
        }
        _ => path.to_string(),
    }
}

/// World-space bounds of a vob in Bevy units.
fn vob_bounds(obj: &VirtualObject) -> Aabb3d {
    let bbox = obj.bbox();
    let corner_a = get_world_pos(bbox.min.to_glam());
    let corner_b = get_world_pos(bbox.max.to_glam());
    Aabb3d::from_min_max(corner_a.min(corner_b), corner_a.max(corner_b))
}

/// Radius in meters of the sphere around the vob origin enclosing its bounds.
pub(super) fn vob_residency_radius(obj: &VirtualObject) -> Option<f32> {
    let bbox = obj.bbox();
    let corner_a = get_world_pos(bbox.min.to_glam());
    let corner_b = get_world_pos(bbox.max.to_glam());
    let (min, max) = (corner_a.min(corner_b), corner_a.max(corner_b));
    let position = get_obj_tr(obj).translation;
    let extent = (min - position).abs().max((max - position).abs());
    let radius = extent.length();
    (radius.is_finite() && radius > 0.0).then_some(radius)
}

fn change_level_trigger(vfs: &Vfs, obj: &VirtualObject, name: &str) -> Option<ChangeLevelTrigger> {
    let level = change_level_world_name(&obj.change_level_name());
    if level.is_empty() {
        warn!("oCTriggerChangeLevel vob({name}) without a level name");
        return None;
    }
    let world_path = format!("/_WORK/DATA/WORLDS/{level}.ZEN");
    if vfs.resolve_path(&world_path).is_none() {
        warn!("oCTriggerChangeLevel vob({name}) targets missing world({world_path})");
        return None;
    }
    let bbox = obj.bbox();
    let corner_a = get_world_pos(bbox.min.to_glam());
    let corner_b = get_world_pos(bbox.max.to_glam());
    Some(ChangeLevelTrigger {
        name: name.to_string(),
        level,
        start_vob: obj.change_level_start_vob(),
        bounds: Aabb3d::from_min_max(corner_a.min(corner_b), corner_a.max(corner_b)),
        start_enabled: obj.trigger_start_enabled(),
        respond_to_pc: obj.trigger_respond_to_pc(),
    })
}

pub(super) fn get_obj_tr(obj: &VirtualObject) -> Transform {
    let pos = get_world_pos(obj.position().to_glam());
    let rot = get_world_rot(obj.rotation().to_glam());
    return Transform::from_translation(pos).with_rotation(rot);
}

/// Converts a music zone vob's bounds to world units. Degenerate boxes are
/// kept as-is; the half-open containment test never matches them.
fn music_zone(obj: &VirtualObject) -> Option<MusicZone> {
    let name = obj.name();
    if name.is_empty() {
        warn!("Music zone vob without a name, skipping");
        return None;
    }

    let bbox = obj.bbox();
    let corner_a = get_world_pos(bbox.min.to_glam());
    let corner_b = get_world_pos(bbox.max.to_glam());
    Some(MusicZone {
        name,
        bounds: bevy::shape::Aabb3d::from_min_max(corner_a.min(corner_b), corner_a.max(corner_b)),
    })
}

fn fog_zone(obj: &VirtualObject) -> FogZone {
    let color = obj.zone_fog_color();
    FogZone {
        bounds: vob_bounds(obj),
        range_center: to_world_units(obj.zone_fog_range_center()),
        inner_range: obj.zone_fog_inner_range_percentage().clamp(0.0, 1.0),
        color: bevy::color::Srgba::rgba_u8(color.x, color.y, color.z, color.w),
        fade_out_sky: obj.zone_fog_fade_out_sky(),
        override_color: obj.zone_fog_override_color(),
    }
}

fn touch_damage(obj: &VirtualObject) -> TouchDamageArea {
    TouchDamageArea {
        name: obj.name(),
        bounds: vob_bounds(obj),
        damage: obj.touch_damage().round() as i32,
        repeat_delay: obj.touch_damage_repeat_delay(),
    }
}

fn earthquake(obj: &VirtualObject) -> EarthquakeArea {
    EarthquakeArea {
        name: obj.name(),
        position: get_obj_tr(obj).translation,
        radius: to_world_units(obj.earthquake_radius()),
        duration: obj.earthquake_duration().max(0.1),
        amplitude: get_world_pos(obj.earthquake_amplitude().to_glam()),
    }
}

fn is_fire_mob(obj: &VirtualObject) -> bool {
    obj.get_type() == VobType::oCMobFire
        || normalize_mesh_name(&obj.visual().name()).contains("FIRE")
}

fn model_particle_effect(
    vfs: &Vfs,
    data: &mut ZenGinWorldData,
    visual_name: &str,
) -> Option<String> {
    let stem = normalize_mesh_name(visual_name);
    if let Some(cached) = data.model_pfx_cache.get(&stem) {
        return cached.clone();
    }
    let found = load_model_particle_effect(vfs, &stem);
    data.model_pfx_cache.insert(stem, found.clone());
    found
}

/// First particle effect carried by a model visual's animation events.
fn load_model_particle_effect(vfs: &Vfs, stem: &str) -> Option<String> {
    for extension in ["MSB", "MDS"] {
        let path = format!("/_WORK/DATA/ANIMS/_COMPILED/{stem}.{extension}");
        let Some(node) = vfs.resolve_path(&path) else {
            continue;
        };
        let Some(read) = node.open() else {
            continue;
        };
        let Some(script) = ModelScript::load(&read) else {
            continue;
        };
        for animation in script.animations() {
            for index in 0..animation.particle_effect_count() {
                let Some(effect) = animation.particle_effect(index) else {
                    continue;
                };
                let name = effect.name();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
    }
    None
}

pub(super) fn particle_effect_spawn(
    obj: &VirtualObject,
    visual: &Visual<'_>,
) -> ParticleEffectSpawn {
    let tr = get_obj_tr(obj);
    ParticleEffectSpawn {
        effect: visual.name(),
        position: tr.translation,
        rotation: tr.rotation,
    }
}

fn ambient_sound(obj: &VirtualObject, daytime: Option<(DaytimeWindow, String)>) -> AmbientSound {
    if !obj.sound_obstruction() {
        warn_unimplemented!("zCVobSound obstruction damping");
    }
    if obj.sound_cone_angle() != 0.0 {
        warn_unimplemented!("zCVobSound directional cone");
    }
    if obj.sound_volume_type() != zen_kit_rs::misc::SoundTriggerVolumeType::SPHERICAL {
        warn_unimplemented!("zCVobSound ellipsoidal hearing volume");
    }
    let (daytime, night_sound) = match daytime {
        Some((window, night)) => (Some(window), night),
        None => (None, String::new()),
    };
    AmbientSound {
        name: obj.name(),
        sound: obj.sound_name(),
        night_sound,
        daytime,
        position: get_obj_tr(obj).translation,
        radius: to_world_units(obj.sound_radius()),
        volume: (obj.sound_volume() / 100.0).clamp(0.0, 1.0),
        mode: obj.sound_mode(),
        random_delay: obj.sound_random_delay(),
        random_delay_var: obj.sound_random_delay_var(),
        initially_playing: obj.sound_initially_playing(),
    }
}

#[allow(clippy::cognitive_complexity, reason = "one arm per vob class")]
pub(super) fn handle_other_vob(
    vfs: &Vfs,
    data: &mut ZenGinWorldData,
    item_ids: &HashMap<String, ItemSymbolId>,
    obj: &VirtualObject,
) {
    let name = obj.name();
    let type_ = obj.get_type();
    match type_ {
        VobType::oCItem => {
            let tr = get_obj_tr(obj);
            let name = name.to_lowercase();

            let Some(instance_id) = item_ids.get(name.as_str()).copied() else {
                warn!("Not found instance id for item({}) vob", name);
                return;
            };

            data.prototypes.insert(
                obj.id(),
                VobPrototype::Item(SpawnItem {
                    instance_id: instance_id.instance(),
                    transform: Some(tr),
                    residency: None,
                }),
            );

            return;
        }
        VobType::zCVobLight | VobType::ignored => {
            // Light vobs only carry baked lighting, runtime lights are not spawned.
            return;
        }
        VobType::zCVobSpot | VobType::zCVobStartpoint => {
            let tr = get_obj_tr(obj);
            data.spots.insert(name.to_lowercase().clone(), tr);
            return;
        }
        VobType::zCVob => {
            warn_unimplemented!("VobType::zCVob");
        }
        // The level component is the ZEN root container: it has no behavior of
        // its own, and its children are visited separately.
        VobType::zCVobLevelCompo => return,
        VobType::zCPFXController => {
            let effect = obj.pfx_controller_effect();
            let visual = obj.visual();
            let visual = if visual.get_type() == VisualType::PARTICLE_EFFECT {
                visual.name()
            } else {
                String::default()
            };
            if effect.is_empty() && visual.is_empty() {
                warn!("zCPFXController vob({name}) without an effect");
                return;
            }
            let tr = get_obj_tr(obj);
            data.pfx_controllers.push(PfxControllerSpawn {
                name: name.clone(),
                effect,
                visual,
                position: tr.translation,
                rotation: tr.rotation,
                initially_running: obj.pfx_controller_initially_running(),
                kill_when_done: obj.pfx_controller_kill_when_done(),
            });
            return;
        }

        VobType::zCMessageFilter => {
            data.area_triggers.push(AreaTrigger {
                name: name.clone(),
                bounds: vob_bounds(obj),
                action: TriggerAction::Filter {
                    target: obj.message_filter_target(),
                    on_trigger: obj.message_filter_on_trigger(),
                    on_untrigger: obj.message_filter_on_untrigger(),
                },
                start_enabled: true,
                max_activations: -1,
                retrigger_wait: 0.0,
                fire_delay: 0.0,
                send_untrigger: true,
                react_to_name: true,
                react_to_on_touch: false,
                respond_to_pc: false,
                respond_to_npc: false,
            });
        }
        VobType::zCCodeMaster => {
            data.area_triggers.push(AreaTrigger {
                name: name.clone(),
                bounds: vob_bounds(obj),
                action: TriggerAction::CodeMaster(CodeMasterSpec {
                    target: obj.code_master_target(),
                    failure_target: obj.code_master_failure_target(),
                    slaves: obj.code_master_slaves(),
                    ordered: obj.code_master_ordered(),
                    first_false_is_failure: obj.code_master_first_false_is_failure(),
                    untriggered_cancels: obj.code_master_untriggered_cancels(),
                }),
                start_enabled: true,
                max_activations: -1,
                retrigger_wait: 0.0,
                fire_delay: 0.0,
                send_untrigger: true,
                react_to_name: true,
                react_to_on_touch: false,
                respond_to_pc: false,
                respond_to_npc: false,
            });
        }
        VobType::zCTriggerWorldStart => {
            let target = obj.world_start_target();
            if target.is_empty() {
                warn!("zCTriggerWorldStart vob({}) without a target", obj.name());
                return;
            }
            data.world_start_triggers.push(WorldStartTrigger {
                target,
                fire_only_first_time: obj.world_start_fire_once(),
            });
            return;
        }
        VobType::zCCSCamera => {
            warn_unimplemented!("VobType::zCCSCamera");
        }
        VobType::zCCamTrj_KeyFrame => {
            warn_unimplemented!("VobType::zCCamTrj_KeyFrame");
        }
        VobType::oCTouchDamage => {
            let area = touch_damage(obj);
            if area.damage > 0 {
                data.touch_damage.push(area);
            }
            return;
        }
        VobType::zCTriggerUntouch => {
            data.area_triggers.push(AreaTrigger {
                name: name.clone(),
                bounds: vob_bounds(obj),
                action: TriggerAction::UntouchTarget(obj.trigger_untouch_target()),
                start_enabled: true,
                max_activations: -1,
                retrigger_wait: 0.0,
                fire_delay: 0.0,
                send_untrigger: false,
                react_to_name: false,
                react_to_on_touch: true,
                respond_to_pc: true,
                respond_to_npc: true,
            });
            return;
        }
        VobType::zCEarthquake => {
            let quake = earthquake(obj);
            if quake.name.is_empty() {
                warn!("zCEarthquake vob without a name, skipping");
                return;
            }
            data.earthquakes.push(quake);
            return;
        }

        VobType::zCTrigger => {
            data.area_triggers.push(AreaTrigger {
                name: name.clone(),
                bounds: vob_bounds(obj),
                action: TriggerAction::EmitTarget(obj.trigger_target()),
                start_enabled: obj.trigger_start_enabled(),
                max_activations: obj.trigger_max_activation_count(),
                retrigger_wait: obj.trigger_retrigger_delay(),
                fire_delay: obj.trigger_fire_delay(),
                send_untrigger: obj.trigger_send_untrigger(),
                react_to_name: obj.trigger_react_to_on_trigger(),
                react_to_on_touch: obj.trigger_react_to_on_touch(),
                respond_to_pc: obj.trigger_respond_to_pc(),
                respond_to_npc: obj.trigger_respond_to_npc(),
            });
            return;
        }
        VobType::zCTriggerList => {
            data.area_triggers.push(AreaTrigger {
                name: name.clone(),
                bounds: vob_bounds(obj),
                action: TriggerAction::List {
                    mode: obj.trigger_list_mode(),
                    targets: obj.trigger_list_targets(),
                },
                start_enabled: obj.trigger_start_enabled(),
                max_activations: obj.trigger_max_activation_count(),
                retrigger_wait: obj.trigger_retrigger_delay(),
                fire_delay: obj.trigger_fire_delay(),
                send_untrigger: obj.trigger_send_untrigger(),
                react_to_name: obj.trigger_react_to_on_trigger(),
                react_to_on_touch: obj.trigger_react_to_on_touch(),
                respond_to_pc: obj.trigger_respond_to_pc(),
                respond_to_npc: obj.trigger_respond_to_npc(),
            });
            return;
        }
        VobType::oCTriggerScript => {
            let function = obj.trigger_script_function();
            if function.is_empty() {
                warn!("oCTriggerScript vob({name}) without a function");
                return;
            }
            data.area_triggers.push(AreaTrigger {
                name: name.clone(),
                bounds: vob_bounds(obj),
                action: TriggerAction::Script(function),
                start_enabled: obj.trigger_start_enabled(),
                max_activations: obj.trigger_max_activation_count(),
                retrigger_wait: obj.trigger_retrigger_delay(),
                fire_delay: obj.trigger_fire_delay(),
                send_untrigger: obj.trigger_send_untrigger(),
                react_to_name: obj.trigger_react_to_on_trigger(),
                react_to_on_touch: obj.trigger_react_to_on_touch(),
                respond_to_pc: obj.trigger_respond_to_pc(),
                respond_to_npc: obj.trigger_respond_to_npc(),
            });
            return;
        }
        VobType::oCTriggerChangeLevel => {
            if let Some(trigger) = change_level_trigger(vfs, obj, &name) {
                data.change_level_triggers.push(trigger);
            }
            return;
        }
        VobType::zCMover => {
            warn_unimplemented!("VobType::zCMover");
        }

        VobType::oCZoneMusic => {
            if let Some(zone) = music_zone(obj) {
                data.music_zones.push(zone);
            }
            return;
        }
        VobType::oCZoneMusicDefault => {
            if let Some(zone) = music_zone(obj) {
                data.default_music_zone = Some(zone);
            }
            return;
        }
        VobType::zCVobSound => {
            data.ambient_sounds.push(ambient_sound(obj, None));
            return;
        }
        VobType::zCVobSoundDaytime => {
            let window = DaytimeWindow {
                start: obj.sound_daytime_start(),
                end: obj.sound_daytime_end(),
            };
            let night = obj.sound_daytime_name();
            data.ambient_sounds
                .push(ambient_sound(obj, Some((window, night))));
            return;
        }

        VobType::zCZoneZFog => {
            data.fog_zones.push(fog_zone(obj));
            return;
        }
        VobType::zCZoneZFogDefault => {
            data.default_fog_zone = Some(fog_zone(obj));
            return;
        }
        // A shorter far plane saves little here: the Bevy renderer is usually
        // not the bottleneck, so the zone has no practical benefit.
        VobType::zCZoneVobFarPlane | VobType::zCZoneVobFarPlaneDefault => {}
        VobType::zCVobLensFlare => {
            warn_unimplemented!("VobType::zCVobLensFlare");
        }
        // These should be handled in other functions
        VobType::oCMobContainer | VobType::oCMobInter | VobType::oCMobSwitch => {
            panic!("should be handled in other function");
        }
        // These are not used in NEWWORLD.ZEN
        VobType::oCNpc
        | VobType::zCMoverController
        | VobType::zCVobScreenFX
        | VobType::zCVobStair
        | VobType::zCVobAnimate
        | VobType::oCMOB
        | VobType::oCMobBed
        | VobType::oCMobFire
        | VobType::oCMobLadder
        | VobType::oCMobWheel
        | VobType::oCMobDoor
        | VobType::oCCSTrigger
        | VobType::unknown => {
            panic!();
        }
    }
    // println!("VOB kind({type_:?}), name({name}) not handled");
}
