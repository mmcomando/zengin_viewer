//! On-disk save game format.
//!
//! A save is a directory of RON documents sharing one [`SaveMetadata`]. Plain
//! runtime values are serialized directly; only the ECS-side payloads, the raw
//! script word containers and the per-file wrappers are dedicated types here.

use bevy::prelude::Transform;
use serde::{Deserialize, Serialize};

use crate::gameplay::game_time::GameTime;
use crate::{GameChest, GameItem, GameNpc, MobBase, NpcOverlay, PlayerCharacter, StaticMesh};
use crate::{InstanceId, ItemSymbolId, WorldVisualId};

pub use dev_util::time_format::{
    format_game_time, format_play_time, format_unix_utc, format_unix_utc_minutes,
};

/// Version of the on-disk save format. Increment on any incompatible change.
pub const SAVE_FORMAT_VERSION: u32 = 9;

/// Name of the metadata document inside a save directory.
pub const METADATA_FILE: &str = "metadata.ron";
/// Name of the thumbnail inside a save directory.
pub const SCREENSHOT_FILE: &str = "screenshot.png";
/// Name of the world document inside a save directory.
pub const WORLD_FILE: &str = "world.ron";
/// Name of the sim-owned script document inside a save directory.
pub const SCRIPT_FILE: &str = "script.ron";

/// Metadata shared by every file of one save. Stored in `metadata.ron` so the
/// load screen can list saves without parsing the larger state documents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveMetadata {
    pub format_version: u32,
    pub script_fingerprint: u64,
    pub world_name: String,
    /// Unix timestamp of the save, used in the directory name and the load-screen
    /// panel.
    pub saved_at_unix: u64,
    pub game_time: GameTime,
    /// Real time played in this save, in seconds.
    pub play_time_seconds: f64,
    /// Thumbnail file name inside the save directory, `None` when no screenshot
    /// could be captured.
    pub screenshot: Option<String>,
}

impl SaveMetadata {
    /// Checks the format version and the loaded script fingerprint.
    pub fn validate(&self, script_fingerprint: u64) -> Result<(), String> {
        if self.format_version != SAVE_FORMAT_VERSION {
            return Err(format!(
                "save format version {} does not match {}",
                self.format_version, SAVE_FORMAT_VERSION
            ));
        }
        if self.script_fingerprint != script_fingerprint {
            return Err(format!(
                "save script fingerprint {:#x} does not match {:#x}",
                self.script_fingerprint, script_fingerprint
            ));
        }
        Ok(())
    }

    /// `YYYY-MM-DD - HH:MM` in UTC, matching the load screen's saved-at field.
    pub fn saved_at_label(&self) -> String {
        format_unix_utc_minutes(self.saved_at_unix)
    }

    /// `Day: N  Time: HH:MM` of the in-game clock.
    pub fn game_time_label(&self) -> String {
        format_game_time(self.game_time.day, self.game_time.minutes_of_day())
    }

    /// `Xh Ymin` of real play time.
    pub fn play_time_label(&self) -> String {
        format_play_time(self.play_time_seconds)
    }
}

/// In-memory aggregate of one save, assembled from the directory files.
#[derive(Debug, Clone)]
pub struct SaveGame {
    pub metadata: SaveMetadata,
    /// Serialized script snapshot produced by the sim.
    pub script: String,
    pub objects: Vec<SavedObject>,
    pub movers: Vec<SavedMoverState>,
    pub camera: Option<SavedCamera>,
}

impl SaveGame {
    /// Checks the format version and the loaded script fingerprint.
    pub fn validate(&self, script_fingerprint: u64) -> Result<(), String> {
        self.metadata.validate(script_fingerprint)
    }

    /// Transform of the saved player entity, if the save has one.
    pub fn player_transform(&self) -> Option<Transform> {
        self.objects
            .iter()
            .find(|object| object.player.is_some())
            .map(|object| object.transform)
    }
}

/// One live world entity. The set of `Some` payloads describes what the entity
/// is, so the format never names entity kinds; each payload is the serialized
/// form of one optional component.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedObject {
    pub transform: Transform,
    /// Bounding radius in meters known when the object was saved, used for the
    /// pre-spawn residency decision before the entity exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// Residency radius multiplier known when the object was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residency_boost: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn_at_place: Option<SavedSpawnAtPlace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<SavedPlayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npc: Option<SavedNpc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<SavedOverlay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<SavedItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mob_base: Option<SavedMobBase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub static_object: Option<SavedStatic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chest: Option<SavedChest>,
    /// Runtime-only world-visual template id, never written to a save file.
    #[serde(skip)]
    pub visual_id: Option<WorldVisualId>,
}

impl SavedObject {
    /// Whether any serializable component is present. Transform-only entities
    /// (world meshes, GUI, camera) are skipped by the save.
    pub fn is_empty(&self) -> bool {
        self.player.is_none()
            && self.npc.is_none()
            && self.overlay.is_none()
            && self.item.is_none()
            && self.mob_base.is_none()
            && self.static_object.is_none()
            && self.chest.is_none()
    }

    /// Collects the saveable components of one entity. Each component maps to
    /// its own payload. Returns `None` when the entity carries no saveable
    /// component besides its transform.
    #[allow(clippy::too_many_arguments)]
    pub fn from_components(
        transform: &Transform,
        player: Option<&PlayerCharacter>,
        npc: Option<&GameNpc>,
        overlay: Option<&NpcOverlay>,
        item: Option<&GameItem>,
        chest: Option<&GameChest>,
        base: Option<&MobBase>,
        static_mesh: Option<&StaticMesh>,
        visual_id: Option<WorldVisualId>,
        radius: Option<f32>,
        residency_boost: Option<f32>,
    ) -> Option<Self> {
        let mut builder = SavedObjectBuilder::new(*transform);
        if let Some(radius) = radius {
            builder = builder.radius(radius);
        }
        if let Some(residency_boost) = residency_boost {
            builder = builder.residency_boost(residency_boost);
        }
        if player.is_some() {
            builder = builder.player();
        }
        if let Some(npc) = npc {
            builder = builder.npc(npc.instance_id());
        }
        if let Some(overlay) = overlay {
            builder = builder.overlay(overlay.0.clone());
        }
        if let Some(item) = item {
            builder = builder.item(item.instance_id());
        }
        if let Some(base) = base {
            builder = builder.mob_base(base.vob_id);
        }
        if static_mesh.is_some() {
            builder = builder.static_object();
        }
        if let Some(chest) = chest {
            builder = builder.chest(SavedChest {
                locked: chest.locked,
                items: chest.items.clone(),
                cracked: chest.cracked,
            });
        }
        if let Some(visual_id) = visual_id {
            builder = builder.visual_id(visual_id);
        }
        let object = builder.build();
        (!object.is_empty() || object.visual_id.is_some()).then_some(object)
    }
}

/// Builds a [`SavedObject`]; every payload starts empty.
#[derive(Debug, Clone)]
pub struct SavedObjectBuilder {
    object: SavedObject,
}

impl SavedObjectBuilder {
    pub fn new(transform: Transform) -> Self {
        Self {
            object: SavedObject {
                transform,
                radius: None,
                residency_boost: None,
                spawn_at_place: None,
                player: None,
                npc: None,
                overlay: None,
                item: None,
                mob_base: None,
                static_object: None,
                chest: None,
                visual_id: None,
            },
        }
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.object.radius = Some(radius);
        self
    }

    pub fn residency_boost(mut self, boost: f32) -> Self {
        self.object.residency_boost = Some(boost);
        self
    }

    pub fn spawn_at_place(mut self, place: String) -> Self {
        self.object.spawn_at_place = Some(SavedSpawnAtPlace { place });
        self
    }

    pub fn player(mut self) -> Self {
        self.object.player = Some(SavedPlayer);
        self
    }

    pub fn npc(mut self, instance_id: InstanceId) -> Self {
        self.object.npc = Some(SavedNpc { instance_id });
        self
    }

    pub fn overlay(mut self, scheme: Option<String>) -> Self {
        self.object.overlay = Some(SavedOverlay(scheme));
        self
    }

    pub fn item(mut self, instance_id: InstanceId) -> Self {
        self.object.item = Some(SavedItem { instance_id });
        self
    }

    pub fn mob_base(mut self, vob_id: u32) -> Self {
        self.object.mob_base = Some(SavedMobBase { vob_id });
        self
    }

    pub fn static_object(mut self) -> Self {
        self.object.static_object = Some(SavedStatic);
        self
    }

    pub fn chest(mut self, chest: SavedChest) -> Self {
        self.object.chest = Some(chest);
        self
    }

    pub fn visual_id(mut self, id: WorldVisualId) -> Self {
        self.object.visual_id = Some(id);
        self
    }

    pub fn build(self) -> SavedObject {
        self.object
    }
}

/// Serialized `SpawnAtPlace` component. When present the spawner places the
/// entity at this named waypoint or spot instead of at [`SavedObject::transform`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSpawnAtPlace {
    pub place: String,
}

/// Serialized `PlayerCharacter` component.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SavedPlayer;

/// Serialized `GameNpc` component.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedNpc {
    pub instance_id: InstanceId,
}

/// Serialized `NpcOverlay` component.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedOverlay(pub Option<String>);

/// Serialized `GameItem` component.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedItem {
    pub instance_id: InstanceId,
}

/// Serialized `MobBase` component. The vob is respawned from its prototype by
/// [`SavedMobBase::vob_id`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedMobBase {
    pub vob_id: u32,
}

/// Marker for a `StaticMesh` object. The vob id comes from the sibling
/// [`SavedMobBase`]; the geometry and transform are rebuilt from its prototype.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SavedStatic;

/// Remaining state of one chest. The entity itself is spawned from the world
/// definition and its vob id comes from the sibling [`SavedMobBase`]; only its
/// state is saved.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedChest {
    /// Defaults to the world-definition value when absent from the save.
    #[serde(default)]
    pub locked: bool,
    pub items: Vec<(ItemSymbolId, i32)>,
    /// Defaults to `false` (still locked) when absent from the save.
    #[serde(default)]
    pub cracked: bool,
}

/// Serialized main camera pose. Load always restores the third-person camera
/// controller and reuses the saved rotation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SavedCamera {
    pub transform: Transform,
}

/// Payload of `world.ron`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldSave {
    pub objects: Vec<SavedObject>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub movers: Vec<SavedMoverState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<SavedCamera>,
}

/// Logical state of one mover (`zCMover`), keyed by its vob id. The path
/// geometry comes from the world prototype, so only the mutable runtime state
/// is stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedMoverState {
    pub vob_id: u32,
    pub enabled: bool,
    pub current: u32,
    pub target: u32,
    pub progress: f32,
    pub looping: bool,
}

/// Payload of `script.ron`, the opaque sim-owned save.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptSave {
    pub snapshot: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata() -> SaveMetadata {
        SaveMetadata {
            format_version: SAVE_FORMAT_VERSION,
            script_fingerprint: 42,
            world_name: "NEWWORLD/NEWWORLD".to_string(),
            saved_at_unix: 1_762_957_800,
            game_time: GameTime {
                total_hours: 13.75,
                speed: 1.0,
                day: 49,
            },
            play_time_seconds: 28.0 * 3_600.0 + 54.0 * 60.0,
            screenshot: Some(SCREENSHOT_FILE.to_string()),
        }
    }

    #[test]
    fn metadata_round_trips_through_ron() {
        let metadata = metadata();
        let text = ron::ser::to_string_pretty(&metadata, ron::ser::PrettyConfig::default())
            .expect("serialize");
        let restored: SaveMetadata = ron::from_str(&text).expect("deserialize");

        assert_eq!(restored.format_version, metadata.format_version);
        assert_eq!(restored.script_fingerprint, metadata.script_fingerprint);
        assert_eq!(restored.world_name, metadata.world_name);
        assert_eq!(restored.saved_at_unix, metadata.saved_at_unix);
        assert_eq!(restored.play_time_seconds, metadata.play_time_seconds);
        assert_eq!(restored.screenshot, metadata.screenshot);
    }

    #[test]
    fn validate_rejects_version_and_fingerprint_mismatch() {
        let mut metadata = metadata();
        metadata
            .validate(42)
            .expect("matching metadata should validate");

        metadata.format_version = SAVE_FORMAT_VERSION + 1;
        assert!(metadata.validate(42).is_err());

        metadata.format_version = SAVE_FORMAT_VERSION;
        assert!(metadata.validate(43).is_err());
    }

    #[test]
    fn load_panel_labels_match_the_real_game_style() {
        let metadata = metadata();
        assert_eq!(metadata.saved_at_label(), "2025-11-12 - 14:30");
        assert_eq!(metadata.game_time_label(), "Day: 49  Time: 13:45");
        assert_eq!(metadata.play_time_label(), "28h 54min");
    }

    #[test]
    fn saved_objects_round_trip_component_payloads() {
        let npc_id = InstanceId::new(5).expect("npc id");
        let item_id = InstanceId::new(9).expect("item id");
        let chest_item = ItemSymbolId::new(9).expect("item symbol id");
        let part = WorldSave {
            movers: Vec::new(),
            camera: None,
            objects: vec![
                SavedObjectBuilder::new(Transform::IDENTITY)
                    .player()
                    .npc(npc_id)
                    .overlay(Some("HUMANS_SPRINT".to_string()))
                    .build(),
                SavedObjectBuilder::new(Transform::from_xyz(1.0, 2.0, 3.0))
                    .radius(2.5)
                    .residency_boost(0.5)
                    .item(item_id)
                    .build(),
                SavedObjectBuilder::new(Transform::IDENTITY)
                    .mob_base(42)
                    .chest(SavedChest {
                        locked: true,
                        items: vec![(chest_item, 3)],
                        cracked: true,
                    })
                    .build(),
                SavedObjectBuilder::new(Transform::from_xyz(4.0, 5.0, 6.0))
                    .mob_base(11)
                    .static_object()
                    .build(),
            ],
        };
        let text = ron::ser::to_string_pretty(&part, ron::ser::PrettyConfig::default())
            .expect("serialize");
        let restored: WorldSave = ron::from_str(&text).expect("deserialize");

        assert_eq!(restored.objects.len(), 4);
        let player = &restored.objects[0];
        assert!(player.player.is_some());
        assert_eq!(player.npc.as_ref().map(|npc| npc.instance_id), Some(npc_id));
        assert_eq!(
            player
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.0.as_deref()),
            Some("HUMANS_SPRINT")
        );
        assert_eq!(
            restored.objects[1]
                .item
                .as_ref()
                .map(|item| item.instance_id),
            Some(item_id)
        );
        assert_eq!(restored.objects[1].radius, Some(2.5));
        assert_eq!(restored.objects[1].residency_boost, Some(0.5));
        let chest = restored.objects[2].chest.as_ref().expect("chest payload");
        assert_eq!(
            restored.objects[2]
                .mob_base
                .as_ref()
                .map(|base| base.vob_id),
            Some(42)
        );
        assert!(chest.locked);
        assert_eq!(chest.items, vec![(chest_item, 3)]);
        assert!(chest.cracked);
        assert!(restored.objects[3].static_object.is_some());
        assert_eq!(
            restored.objects[3]
                .mob_base
                .as_ref()
                .map(|base| base.vob_id),
            Some(11)
        );
    }

    #[test]
    fn mover_state_round_trips_and_defaults_when_absent() {
        let save = WorldSave {
            objects: Vec::new(),
            camera: None,
            movers: vec![SavedMoverState {
                vob_id: 7,
                enabled: false,
                current: 1,
                target: 2,
                progress: 0.25,
                looping: true,
            }],
        };
        let text = ron::ser::to_string_pretty(&save, ron::ser::PrettyConfig::default())
            .expect("serialize");
        let restored: WorldSave = ron::from_str(&text).expect("deserialize");

        assert_eq!(restored.movers.len(), 1);
        let mover = &restored.movers[0];
        assert_eq!(mover.vob_id, 7);
        assert!(!mover.enabled);
        assert_eq!((mover.current, mover.target), (1, 2));
        assert!((mover.progress - 0.25).abs() < f32::EPSILON);
        assert!(mover.looping);

        let old: WorldSave = ron::from_str("(objects: [])").expect("old world save");
        assert!(old.movers.is_empty());
        assert!(old.camera.is_none());
    }

    #[test]
    fn camera_pose_round_trips_and_is_optional() {
        use bevy::prelude::{Quat, Vec3};

        let camera = SavedCamera {
            transform: Transform::from_xyz(1.0, 2.0, 3.0).with_rotation(Quat::from_rotation_y(0.5)),
        };
        let save = WorldSave {
            objects: Vec::new(),
            movers: Vec::new(),
            camera: Some(camera),
        };
        let text = ron::ser::to_string_pretty(&save, ron::ser::PrettyConfig::default())
            .expect("serialize");
        let restored: WorldSave = ron::from_str(&text).expect("deserialize");
        let restored = restored.camera.expect("camera payload");
        assert_eq!(restored.transform.translation, Vec3::new(1.0, 2.0, 3.0));
        assert!((restored.transform.rotation.y - 0.25f32.sin()).abs() < 1e-6);
    }

    #[test]
    fn spawn_at_place_round_trips_and_is_optional() {
        let object = SavedObjectBuilder::new(Transform::IDENTITY)
            .spawn_at_place("OC_WP".to_string())
            .build();
        let text = ron::ser::to_string(&object).expect("serialize");
        let restored: SavedObject = ron::from_str(&text).expect("deserialize");
        assert_eq!(
            restored.spawn_at_place.map(|place| place.place),
            Some("OC_WP".to_string())
        );

        let without = SavedObjectBuilder::new(Transform::IDENTITY).build();
        let text = ron::ser::to_string(&without).expect("serialize");
        assert!(!text.contains("spawn_at_place"));
        assert!(!text.contains("radius"));
        assert!(!text.contains("residency_boost"));

        let legacy: SavedObject = ron::from_str(&text).expect("deserialize without bounds");
        assert!(legacy.radius.is_none());
        assert!(legacy.residency_boost.is_none());
    }

    #[test]
    fn transform_only_object_is_empty() {
        let object = SavedObjectBuilder::new(Transform::IDENTITY).build();
        assert!(object.is_empty());
    }

    fn chest() -> GameChest {
        GameChest {
            locked: true,
            key: "KEY".to_string(),
            pick_string: "LR".to_string(),
            cracked: true,
            items: Vec::new(),
        }
    }

    fn mob_base() -> MobBase {
        MobBase {
            vob_id: 3,
            vob_name: "CHEST".to_string(),
            focus_name: "MOBNAME_CHEST".to_string(),
        }
    }

    #[test]
    fn chest_saves_its_state_and_takes_the_vob_id_from_mob_base() {
        let chest = chest();
        let base = mob_base();
        let object = SavedObject::from_components(
            &Transform::IDENTITY,
            None,
            None,
            None,
            None,
            Some(&chest),
            Some(&base),
            None,
            None,
            None,
            None,
        )
        .expect("chest object");

        assert_eq!(object.mob_base.as_ref().map(|base| base.vob_id), Some(3));
        let saved = object.chest.as_ref().expect("chest payload");
        assert!(saved.locked);
        assert!(saved.cracked);
    }

    #[test]
    fn mob_base_is_saved_with_its_vob_id() {
        let base = mob_base();
        let object = SavedObject::from_components(
            &Transform::IDENTITY,
            None,
            None,
            None,
            None,
            None,
            Some(&base),
            None,
            None,
            None,
            None,
        )
        .expect("mob base object");

        assert_eq!(object.mob_base.as_ref().map(|base| base.vob_id), Some(3));
        assert!(object.static_object.is_none());
        assert!(object.chest.is_none());
    }

    #[test]
    fn static_mesh_is_a_marker_and_takes_the_vob_id_from_mob_base() {
        let static_mesh = StaticMesh;
        let base = MobBase {
            vob_id: 5,
            ..MobBase::default()
        };
        let object = SavedObject::from_components(
            &Transform::IDENTITY,
            None,
            None,
            None,
            None,
            None,
            Some(&base),
            Some(&static_mesh),
            None,
            None,
            None,
        )
        .expect("static object");

        assert!(object.static_object.is_some());
        assert_eq!(object.mob_base.as_ref().map(|base| base.vob_id), Some(5));
    }

    #[test]
    fn overlay_is_saved_separately_from_the_npc() {
        let overlay = NpcOverlay(Some("HUMANS_SPRINT".to_string()));
        let object = SavedObject::from_components(
            &Transform::IDENTITY,
            None,
            None,
            Some(&overlay),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("overlay object");

        assert!(object.npc.is_none());
        assert_eq!(
            object
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.0.as_deref()),
            Some("HUMANS_SPRINT")
        );
    }
}
