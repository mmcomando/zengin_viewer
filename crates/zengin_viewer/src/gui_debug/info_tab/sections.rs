use std::collections::HashMap;

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use bevy_egui::egui::{self, Ui};

use crate::debug::{DebugNpc, ReloadWorldEntities};
use crate::graphics::RenderOptions;
use crate::gui_debug::gizmos::GizmosOptions;
use crate::gui_debug::toggle_visibility::ShowOptions;
use dev_util::ImportantLoadedManager;
use dev_util::statistics::{RefreshStatistics, Statistics};
use zengin_protocol::SimControl;
use zengin_world::{
    AppState, GameTime, NpcAutoTalkOptions, ParticleOptions, RestartWorld, SimConnection,
    StatisticsZengin, TELEPORT_LOCATIONS, TeleportToLocation,
};
use zengin_world::{QuickLoad, QuickSave};

use super::{add_checkbox, add_value, add_visible_elements, clock_string, parse_clock_string};

/// Info grid with game time and render options.
///
/// Returns `true` when a render option that controls visibility changed.
pub(super) fn info_section(
    ui: &mut Ui,
    game_time: &mut GameTime,
    auto_talk_options: &mut NpcAutoTalkOptions,
    render_options: &mut RenderOptions,
) -> bool {
    let mut changed = false;
    egui::Grid::new("Grid Info").num_columns(2).show(ui, |ui| {
        ui.label("Game Time");
        ui.add(
            egui::Slider::new(&mut game_time.total_hours, 0.0..=24.0)
                .custom_formatter(|hours, _| clock_string(hours as f32))
                .custom_parser(|text| parse_clock_string(text).map(f64::from)),
        );
        ui.end_row();

        ui.label("Time Speed");
        ui.add(egui::Slider::new(&mut game_time.speed, 0.0..=10.0).suffix("x"));
        ui.end_row();

        add_checkbox(
            ui,
            "Npc Auto Talk",
            &mut auto_talk_options.enabled,
            &mut false,
        );

        // Render options apply immediately, no message needed.
        add_checkbox(
            ui,
            "Sun Shadow Maps",
            &mut render_options.sun_shadow_maps,
            &mut changed,
        );
    });
    changed
}

/// Counters of loaded vs visible meshes, with a manual refresh button.
pub(super) fn statistics_section(
    ui: &mut Ui,
    statistics: &Statistics,
    statistics_zengin: &StatisticsZengin,
    important_loaded: &ImportantLoadedManager,
    refresh_statistics: &mut MessageWriter<RefreshStatistics>,
) {
    egui::CollapsingHeader::new("Statistics")
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new("Grid Statistics")
                .num_columns(2)
                .show(ui, |ui| {
                    add_visible_elements(
                        ui,
                        "Zengin Models",
                        statistics_zengin.zengin_models,
                        statistics_zengin.zengin_models_visible,
                    );
                    add_visible_elements(
                        ui,
                        "Bevy Meshes",
                        statistics.meshes,
                        statistics.meshes_visible,
                    );
                    add_visible_elements(
                        ui,
                        "NPCs",
                        statistics_zengin.npcs,
                        statistics_zengin.npcs_visible,
                    );
                    add_visible_elements(
                        ui,
                        "Particle Emitters",
                        statistics_zengin.particle_emitters,
                        statistics_zengin.particle_emitters_visible,
                    );
                    add_value(
                        ui,
                        "Particle Emitters Running",
                        statistics_zengin.particle_emitters_running,
                    );
                    add_value(
                        ui,
                        "Particles Spawned/Frame",
                        statistics_zengin.particles_spawned_per_frame,
                    );
                    add_value(
                        ui,
                        "Objects Loading (Important)",
                        important_loaded.important_pending() as i64,
                    );
                    add_value(
                        ui,
                        "Objects Loading (Total)",
                        important_loaded.total_pending() as i64,
                    );

                    ui.label("Refresh");
                    if ui.button("Refresh").clicked() {
                        refresh_statistics.write(RefreshStatistics);
                    }
                    ui.end_row();
                });
        });
}

/// Frame time, GPU pass timings and render-encode CPU time from `DiagnosticsStore`.
pub(super) fn performance_section(ui: &mut Ui, diagnostics: &DiagnosticsStore) {
    egui::CollapsingHeader::new("Performance")
        .default_open(true)
        .show(ui, |ui| {
            let fps = diagnostics
                .get(&FrameTimeDiagnosticsPlugin::FPS)
                .and_then(|diagnostic| diagnostic.smoothed());
            let frame_time = diagnostics
                .get(&FrameTimeDiagnosticsPlugin::FRAME_TIME)
                .and_then(|diagnostic| diagnostic.smoothed());
            let passes = render_pass_timings(diagnostics);
            let gpu_total: Option<f64> = passes
                .iter()
                .filter_map(|(_, gpu, _)| *gpu)
                .reduce(|sum, value| sum + value);
            let cpu_total: Option<f64> = passes
                .iter()
                .filter_map(|(_, _, cpu)| *cpu)
                .reduce(|sum, value| sum + value);

            egui::Grid::new("Grid Performance")
                .num_columns(2)
                .show(ui, |ui| {
                    add_metric(ui, "FPS", fps, "");
                    add_metric(ui, "Frame Time", frame_time, "ms");
                    ui.label("GPU Render")
                        .on_hover_text(
                            "Sum of GPU timestamps of all recorded render passes. Close to Frame Time means GPU-bound.",
                        );
                    ui.label(format_metric(gpu_total, "ms"));
                    ui.end_row();
                    ui.label("CPU Render")
                        .on_hover_text(
                            "Sum of CPU time spent encoding render passes. Compare with Frame Time to spot CPU-bound frames.",
                        );
                    ui.label(format_metric(cpu_total, "ms"));
                    ui.end_row();
                });

            if passes.is_empty() {
                ui.label("No render pass timings (renderless or diagnostics disabled)");
                return;
            }
            egui::Grid::new("Grid Render Passes")
                .num_columns(3)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("Pass");
                    ui.strong("GPU ms");
                    ui.strong("CPU ms");
                    ui.end_row();
                    for (name, gpu, cpu) in passes {
                        ui.label(egui::RichText::new(name).monospace());
                        ui.label(format_metric(gpu, ""));
                        ui.label(format_metric(cpu, ""));
                        ui.end_row();
                    }
                });
        });
}

fn add_metric(ui: &mut Ui, label: &str, value: Option<f64>, unit: &str) {
    ui.label(label);
    ui.label(format_metric(value, unit));
    ui.end_row();
}

fn format_metric(value: Option<f64>, unit: &str) -> String {
    match value {
        Some(value) if unit.is_empty() => format!("{value:.2}"),
        Some(value) => format!("{value:.2} {unit}"),
        None => "-".to_string(),
    }
}

/// Collects the `render/<pass>/elapsed_{gpu,cpu}` diagnostics, sorted by GPU
/// time descending.
fn render_pass_timings(diagnostics: &DiagnosticsStore) -> Vec<(String, Option<f64>, Option<f64>)> {
    let mut passes: HashMap<String, (Option<f64>, Option<f64>)> = HashMap::new();
    for diagnostic in diagnostics.iter() {
        let components: Vec<&str> = diagnostic.path().components().collect();
        if components.first() != Some(&"render") || components.len() < 3 {
            continue;
        }
        let Some(field) = components.last() else {
            continue;
        };
        let Some(value) = diagnostic.smoothed().or_else(|| diagnostic.value()) else {
            continue;
        };
        let entry = passes
            .entry(components[1..components.len() - 1].join("/"))
            .or_default();
        match *field {
            "elapsed_gpu" => entry.0 = Some(value),
            "elapsed_cpu" => entry.1 = Some(value),
            _ => {}
        }
    }
    let mut passes: Vec<_> = passes
        .into_iter()
        .filter(|(_, (gpu, cpu))| gpu.is_some() || cpu.is_some())
        .map(|(name, (gpu, cpu))| (name, gpu, cpu))
        .collect();
    passes.sort_by(|left, right| {
        right
            .1
            .unwrap_or(0.0)
            .partial_cmp(&left.1.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| left.0.cmp(&right.0))
    });
    passes
}

/// Visibility toggles for world entities, collapsed by default.
///
/// Returns `true` when any toggle changed.
pub(super) fn visibility_section(
    ui: &mut Ui,
    options: &mut ShowOptions,
    particle_options: &mut ParticleOptions,
) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Visibility")
        .default_open(false)
        .show(ui, |ui| {
            egui::Grid::new("Grid Visibility")
                .num_columns(2)
                .show(ui, |ui| {
                    add_checkbox(ui, "World Mesh", &mut options.show_world_mesh, &mut changed);
                    add_checkbox(
                        ui,
                        "Static Meshes",
                        &mut options.show_static_meshes,
                        &mut changed,
                    );
                    add_checkbox(ui, "NPCs", &mut options.show_npcs, &mut changed);
                    add_checkbox(ui, "Chests", &mut options.show_chests, &mut changed);
                    add_checkbox(ui, "Mobs", &mut options.show_mobs, &mut changed);
                    add_checkbox(ui, "Items", &mut options.show_items, &mut changed);
                    add_checkbox(ui, "Decals", &mut options.show_decals, &mut changed);
                    add_checkbox(ui, "Particles", &mut particle_options.enabled, &mut false);
                });
        });
    changed
}

/// Gizmo toggles, collapsed by default.
pub(super) fn gizmos_section(ui: &mut Ui, options: &mut GizmosOptions) {
    let mut changed = false;
    egui::CollapsingHeader::new("Gizmos")
        .default_open(false)
        .show(ui, |ui| {
            egui::Grid::new("Grid Gizmos")
                .num_columns(2)
                .show(ui, |ui| {
                    add_checkbox(
                        ui,
                        "Convex Colliders",
                        &mut options.convex_colliders,
                        &mut changed,
                    );
                    add_checkbox(
                        ui,
                        "Cuboid Colliders",
                        &mut options.cuboid_colliders,
                        &mut changed,
                    );
                    add_checkbox(
                        ui,
                        "Sphere Colliders",
                        &mut options.sphere_colliders,
                        &mut changed,
                    );
                    add_checkbox(
                        ui,
                        "Trimesh Colliders",
                        &mut options.trimesh_colliders,
                        &mut changed,
                    );
                    add_checkbox(
                        ui,
                        "Characters Colliders",
                        &mut options.characters_colliders,
                        &mut changed,
                    );
                    add_checkbox(ui, "Bones", &mut options.bones, &mut changed);
                    add_checkbox(ui, "Waypoints", &mut options.way_points, &mut changed);
                });
        });
}

pub(super) fn debug_npc_section(ui: &mut Ui, debug_npc: &mut DebugNpc, text: &mut String) {
    egui::CollapsingHeader::new("Debug NPC Trace")
        .default_open(false)
        .show(ui, |ui| {
            // Pick up filters set elsewhere, e.g. replay commands.
            let current = debug_npc.text();
            if text.trim().to_lowercase() != current {
                text.clear();
                text.push_str(&current);
            }
            ui.horizontal(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text("npc symbol substring, comma separated"),
                );
                if response.changed() {
                    debug_npc.set(text);
                }
                if ui.button("Clear").clicked() {
                    text.clear();
                    debug_npc.set(text);
                }
            });
        });
}

pub(super) fn spawn_section(
    ui: &mut Ui,
    connection: &SimConnection,
    camera: &Query<&GlobalTransform, With<Camera3d>>,
) {
    egui::CollapsingHeader::new("Spawn")
        .default_open(true)
        .show(ui, |ui| {
            if !ui.button("Spawn Characterhelper").clicked() {
                return;
            }
            let Ok(camera) = camera.single() else {
                bevy::log::warn!("spawn characterhelper: no active camera");
                return;
            };
            let position = camera.translation() + camera.forward() * 3.0;
            if connection
                .send_control(SimControl::SpawnNpc {
                    name: "ch".to_string(),
                    position: Some(position),
                    rotation: None,
                })
                .is_err()
            {
                bevy::log::warn!("spawn characterhelper: the sim control stream is closed");
            }
        });
}

pub(super) fn teleport_section(ui: &mut Ui, teleports: &mut MessageWriter<TeleportToLocation>) {
    egui::CollapsingHeader::new("Teleport")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (index, location) in TELEPORT_LOCATIONS.iter().enumerate() {
                    if ui.button(location.name).clicked() {
                        teleports.write(TeleportToLocation(index));
                    }
                }
            });
        });
}

pub(super) fn world_section(
    ui: &mut Ui,
    restart_world: &mut MessageWriter<RestartWorld>,
    quick_save: &mut MessageWriter<QuickSave>,
    quick_load: &mut MessageWriter<QuickLoad>,
    reload_world_entities: &mut MessageWriter<ReloadWorldEntities>,
    next_app_state: &mut NextState<AppState>,
) {
    egui::CollapsingHeader::new("World").show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.button("Restart World").clicked() {
                restart_world.write(RestartWorld);
            }
            if ui.button("Main Menu").clicked() {
                next_app_state.set(AppState::MainMenu);
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Quick Save").clicked() {
                quick_save.write(QuickSave);
            }
            if ui.button("Quick Load").clicked() {
                quick_load.write(QuickLoad);
            }
        });
        if ui
            .button("Reload Entities (10 frames)")
            .on_hover_text(
                "Serialize saveable objects, despawn world entities, then spawn the objects back",
            )
            .clicked()
        {
            reload_world_entities.write(ReloadWorldEntities);
        }
    });
}
