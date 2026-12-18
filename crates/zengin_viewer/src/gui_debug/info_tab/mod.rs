use bevy::diagnostic::DiagnosticsStore;
use bevy::ecs::system::{Local, SystemParam};
use bevy::prelude::*;
use bevy_egui::egui::{self, Ui};

use crate::debug::{DebugNpc, ReloadWorldEntities};
use crate::graphics::RenderOptions;
use crate::gui_debug::gizmos::GizmosOptions;
use crate::gui_debug::toggle_visibility::{OptionsChanged, ShowOptions};
use dev_util::ImportantLoadedManager;
use dev_util::statistics::{RefreshStatistics, Statistics};
use zengin_world::AppState;
use zengin_world::GameTime;
use zengin_world::{
    NpcAutoTalkOptions, ParticleOptions, RestartWorld, SimConnection, StatisticsZengin,
};
use zengin_world::{QuickLoad, QuickSave};

mod sections;

use sections::{
    debug_npc_section, gizmos_section, info_section, performance_section, spawn_section,
    statistics_section, teleport_section, visibility_section, world_section,
};
use zengin_world::TeleportToLocation;

/// Resources and message writers used by the generic options tab.
#[derive(SystemParam)]
pub(crate) struct InfoParams<'w, 's> {
    game_time: ResMut<'w, GameTime>,
    auto_talk_options: ResMut<'w, NpcAutoTalkOptions>,
    particle_options: ResMut<'w, ParticleOptions>,
    render_options: ResMut<'w, RenderOptions>,
    statistics: Res<'w, Statistics>,
    statistics_zengin: Res<'w, StatisticsZengin>,
    diagnostics: Res<'w, DiagnosticsStore>,
    important_loaded: Res<'w, ImportantLoadedManager>,
    show_options: ResMut<'w, ShowOptions>,
    gizmos_options: ResMut<'w, GizmosOptions>,
    statistics_changed: MessageWriter<'w, OptionsChanged>,
    refresh_statistics: MessageWriter<'w, RefreshStatistics>,
    restart_world: MessageWriter<'w, RestartWorld>,
    quick_save: MessageWriter<'w, QuickSave>,
    quick_load: MessageWriter<'w, QuickLoad>,
    teleports: MessageWriter<'w, TeleportToLocation>,
    reload_world_entities: MessageWriter<'w, ReloadWorldEntities>,
    next_app_state: ResMut<'w, NextState<AppState>>,
    debug_npc: ResMut<'w, DebugNpc>,
    debug_npc_text: Local<'s, String>,
    connection: Res<'w, SimConnection>,
    camera: Query<'w, 's, &'static GlobalTransform, With<Camera3d>>,
}

pub(crate) fn info_tab_ui(ui: &mut Ui, info: &mut InfoParams) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut options_changed = info_section(
                ui,
                &mut info.game_time,
                &mut info.auto_talk_options,
                &mut info.render_options,
            );
            statistics_section(
                ui,
                &info.statistics,
                &info.statistics_zengin,
                &info.important_loaded,
                &mut info.refresh_statistics,
            );
            performance_section(ui, &info.diagnostics);
            options_changed |=
                visibility_section(ui, &mut info.show_options, &mut info.particle_options);
            gizmos_section(ui, &mut info.gizmos_options);
            debug_npc_section(ui, &mut info.debug_npc, &mut info.debug_npc_text);
            spawn_section(ui, &info.connection, &info.camera);
            teleport_section(ui, &mut info.teleports);
            world_section(
                ui,
                &mut info.restart_world,
                &mut info.quick_save,
                &mut info.quick_load,
                &mut info.reload_world_entities,
                &mut info.next_app_state,
            );

            if options_changed {
                info.statistics_changed.write(OptionsChanged);
            }
        });
}

pub(super) fn add_checkbox(ui: &mut Ui, label: &str, value: &mut bool, changed: &mut bool) {
    let mut value_tmp = *value;
    ui.label(label);
    ui.add(egui::Checkbox::new(&mut value_tmp, ""));
    ui.end_row();
    *changed |= *value != value_tmp;
    *value = value_tmp;
}

pub(super) fn add_visible_elements(ui: &mut Ui, label: &str, value_all: i64, value_visible: i64) {
    let mut value_visible_mut = value_visible;
    let mut value_all_mut = value_all;
    ui.label(label);
    ui.add_enabled(false, egui::DragValue::new(&mut value_visible_mut));
    ui.add_enabled(false, egui::DragValue::new(&mut value_all_mut));
    ui.end_row();
}

pub(super) fn add_value(ui: &mut Ui, label: &str, value: i64) {
    let mut value_mut = value;
    ui.label(label);
    ui.add_enabled(false, egui::DragValue::new(&mut value_mut));
    ui.end_row();
}

fn hour_of(total_hours: f32) -> u32 {
    (total_hours.floor() as u32) % 24
}

fn minute_of(total_hours: f32) -> u32 {
    (total_hours.fract() * 60.0).floor() as u32
}

/// Formats hours in `[0, 24)` as a `HH:MM` clock string.
pub(super) fn clock_string(total_hours: f32) -> String {
    format!("{:02}:{:02}", hour_of(total_hours), minute_of(total_hours))
}

/// Parses `HH:MM` (a missing part defaults to `0`) into hours in `[0, 24)`.
pub(super) fn parse_clock_string(text: &str) -> Option<f32> {
    let (hour, minute) = match text.trim().split_once(':') {
        Some((hour, minute)) => (hour, minute),
        None => (text.trim(), "0"),
    };
    let hour: f32 = hour.trim().parse().ok()?;
    let minute: f32 = minute.trim().parse().ok()?;
    if !(0.0..=23.0).contains(&hour) || !(0.0..=59.0).contains(&minute) {
        return None;
    }
    Some(hour + minute / 60.0)
}
