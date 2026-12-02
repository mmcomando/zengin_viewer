use bevy::prelude::*;
use bevy::reflect::TypeRegistry;
use bevy_egui::egui;
use bevy_inspector_egui::reflect_inspector::{Context, InspectorUi};

use crate::gui_debug::state::{DetailsData, WorldEntityKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DetailsAction {
    Close,
    Collapse,
}

#[derive(Reflect, Debug)]
struct NpcIdentityView {
    instance_id: String,
    symbol: Option<String>,
    display_name: Option<String>,
}

#[derive(Reflect, Debug)]
struct ItemIdentityView {
    instance_id: String,
    symbol: Option<String>,
    display_name: Option<String>,
}

#[derive(Reflect, Debug)]
struct ChestView {
    locked: bool,
    key: String,
    pick_string: String,
    cracked: bool,
    items: Vec<String>,
}

/// Draws the details of `details`. `snapshot` is the latest sim-owned state dump
/// of the selected instance, empty until the sim answers. Returns the requested
/// panel action.
pub(crate) fn entity_details_ui(
    ui: &mut egui::Ui,
    details: &DetailsData,
    type_registry: &TypeRegistry,
    snapshot: &str,
) -> Option<DetailsAction> {
    let kind = details.kind();

    let mut action = None;
    ui.horizontal(|ui| {
        ui.heading(details.name());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Close").clicked() {
                action = Some(DetailsAction::Close);
            }
            if ui.button("Collapse").clicked() {
                action = Some(DetailsAction::Collapse);
            }
        });
    });
    ui.label(kind.map_or("unknown", WorldEntityKind::label));
    ui.monospace(details.entity.to_string());
    if let Some(tr) = details.global_transform {
        let position = tr.translation();
        ui.monospace(format!(
            "pos: {:.2}, {:.2}, {:.2}",
            position.x, position.y, position.z
        ));
    }

    ui.separator();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            match kind {
                Some(WorldEntityKind::Player | WorldEntityKind::Npc) => {
                    npc_details(ui, details, type_registry, snapshot);
                }
                Some(WorldEntityKind::Item) => {
                    item_details(ui, details, type_registry, snapshot);
                }
                Some(WorldEntityKind::Chest) => chest_details(ui, details, type_registry),
                Some(WorldEntityKind::Mob) => mob_details(ui, details, type_registry),
                Some(WorldEntityKind::Mover) => {
                    reflect_component(ui, details.mover, type_registry, "Mover");
                }
                None => {}
            }

            ui.separator();
            ui.label("Components");
            reflect_component(ui, details.transform, type_registry, "Transform");
            reflect_component(
                ui,
                details.global_transform,
                type_registry,
                "GlobalTransform",
            );
            reflect_component(ui, details.visibility, type_registry, "Visibility");
            reflect_component(
                ui,
                details.inherited_visibility,
                type_registry,
                "InheritedVisibility",
            );
            reflect_component(ui, details.view_visibility, type_registry, "ViewVisibility");
        });

    action
}

fn reflect_component<T: Reflect>(
    ui: &mut egui::Ui,
    value: Option<&T>,
    type_registry: &TypeRegistry,
    label: &str,
) {
    let Some(value) = value else {
        return;
    };
    reflect_view(ui, label, label, value, type_registry, false);
}

fn reflect_view<T: Reflect>(
    ui: &mut egui::Ui,
    label: &str,
    id: &str,
    value: &T,
    type_registry: &TypeRegistry,
    default_open: bool,
) {
    egui::CollapsingHeader::new(label)
        .id_salt(id)
        .default_open(default_open)
        .show(ui, |ui| {
            let id = ui.make_persistent_id(id);
            let mut context = Context::default();
            let mut inspector = InspectorUi::new_no_short_circuit(type_registry, &mut context);
            inspector.ui_for_reflect_readonly_with_options(value.as_partial_reflect(), ui, id, &());
        });
}

fn npc_details(
    ui: &mut egui::Ui,
    details: &DetailsData,
    type_registry: &TypeRegistry,
    snapshot: &str,
) {
    let Some(npc) = details.npc else {
        return;
    };
    let identity = NpcIdentityView {
        instance_id: npc.instance_id().to_string(),
        symbol: details.symbol_name.map(|name| name.0.clone()),
        display_name: details.display_name.map(|name| name.0.clone()),
    };
    reflect_view(ui, "NPC", "npc_identity", &identity, type_registry, true);
    if let Some(stats) = details.npc_stats {
        collapsible_debug(ui, "Stats", stats);
    }
    reflect_component(ui, details.npc_health, type_registry, "Health");
    if let Some(mode) = details.npc_weapon_mode {
        collapsible_debug(ui, "Weapon mode", mode);
    }
    if let Some(equipped) = details.npc_equipped_weapon {
        egui::CollapsingHeader::new("Equipped")
            .id_salt("npc_equipped")
            .show(ui, |ui| {
                ui.monospace(format!(
                    "class: {:?}\nkind: {:?}\nmelee: {:?}\nranged: {:?}",
                    equipped.melee_class,
                    equipped.ranged_kind,
                    equipped.melee_visual,
                    equipped.ranged_visual
                ));
            });
    }
    reflect_component(
        ui,
        details.npc_body_root_offset,
        type_registry,
        "Body root offset",
    );
    reflect_component(ui, details.npc_model, type_registry, "Model");
    if let Some(executor) = details.npc_routine_executor {
        collapsible_debug(ui, "Flow state", executor);
    }
    snapshot_section(ui, snapshot);
}

fn item_details(
    ui: &mut egui::Ui,
    details: &DetailsData,
    type_registry: &TypeRegistry,
    snapshot: &str,
) {
    let Some(item) = details.item else {
        return;
    };
    let identity = ItemIdentityView {
        instance_id: item.instance_id().to_string(),
        symbol: details.item_data.map(|data| data.name.clone()),
        display_name: details.display_name.map(|name| name.0.clone()),
    };
    reflect_view(ui, "Item", "item_identity", &identity, type_registry, true);
    if let Some(data) = details.item_data {
        collapsible_debug(ui, "Item data", data);
    }
    snapshot_section(ui, snapshot);
}

fn chest_details(ui: &mut egui::Ui, details: &DetailsData, type_registry: &TypeRegistry) {
    reflect_component(ui, details.mob_base, type_registry, "Vob");
    reflect_component(ui, details.mob_pose, type_registry, "Pose");
    if let Some(chest) = details.chest {
        let view = ChestView {
            locked: chest.locked,
            key: chest.key.clone(),
            pick_string: chest.pick_string.clone(),
            cracked: chest.cracked,
            items: chest
                .items
                .iter()
                .map(|(item, count)| format!("{item} x{count}"))
                .collect(),
        };
        reflect_view(ui, "Chest", "chest", &view, type_registry, true);
    }
}

fn mob_details(ui: &mut egui::Ui, details: &DetailsData, type_registry: &TypeRegistry) {
    reflect_component(ui, details.mob_base, type_registry, "Vob");
    reflect_component(ui, details.mob_pose, type_registry, "Pose");
    reflect_component(ui, details.mob, type_registry, "Mob");
}

fn collapsible_debug(ui: &mut egui::Ui, label: &str, value: &impl core::fmt::Debug) {
    ui.collapsing(label, |ui| {
        ui.monospace(format!("{value:#?}"));
    });
}

fn snapshot_section(ui: &mut egui::Ui, snapshot: &str) {
    ui.collapsing("Sim snapshot", |ui| {
        if snapshot.is_empty() {
            ui.label("waiting for the sim snapshot");
        } else {
            ui.monospace(snapshot);
        }
    });
}
