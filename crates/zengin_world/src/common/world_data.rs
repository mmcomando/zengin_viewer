use std::collections::{BTreeMap, HashMap};

use bevy::color::Srgba;
use bevy::prelude::*;
use bevy::shape::Aabb3d;
use zen_kit_rs::misc::{AlphaFunction, MessageFilterAction, SoundMode, TriggerBatchMode};

use super::Aabb3dExt;
use crate::waypoint_graph::WaypointGraph;
use crate::world_spawn::VobPrototype;

#[allow(dead_code)] // consumed by the music director step
#[derive(Debug, Clone)]
pub struct MusicZone {
    /// Raw vob name, e.g. `KHORINIS_KHO`.
    pub name: String,
    /// Zone bounds in Bevy world units.
    pub bounds: Aabb3d,
}

#[allow(dead_code)] // consumed by the music director step
impl MusicZone {
    /// Theme tag: the part of the vob name after the first `_`.
    ///
    /// `KHORINIS_KHO` -> `KHO`, which prefixes the `KHO_DAY_STD` music themes.
    pub fn tag(&self) -> &str {
        self.name
            .split_once('_')
            .map_or(self.name.as_str(), |(_, tag)| tag)
    }

    /// Same half-open point test as the original engine.
    pub fn contains(&self, position: Vec3) -> bool {
        self.bounds.contains_point(position)
    }
}

/// Music zones of the current world, replaced on every world spawn.
#[allow(dead_code)] // consumed by the music director step
#[derive(Resource, Debug, Default)]
pub struct MusicZones {
    pub zones: Vec<MusicZone>,
    pub default: Option<MusicZone>,
}

#[derive(Debug, Default)]
pub struct ZenGinWorldData {
    pub spots: HashMap<String, Transform>,
    pub way_points: HashMap<String, Transform>,
    /// Waypoint navigation graph built from the world way net
    pub waypoint_graph: WaypointGraph,
    pub music_zones: Vec<MusicZone>,
    pub default_music_zone: Option<MusicZone>,
    /// `zCTriggerWorldStart` vobs of the world, fired once it is in game.
    pub world_start_triggers: Vec<WorldStartTrigger>,
    /// `oCTriggerChangeLevel` areas of the world.
    pub change_level_triggers: Vec<ChangeLevelTrigger>,
    /// Touch and name-addressed trigger vobs (`zCTrigger`, `zCTriggerList`,
    /// `zCTriggerUntouch`).
    pub area_triggers: Vec<AreaTrigger>,
    /// `zCZoneZFog` areas of the world.
    pub fog_zones: Vec<FogZone>,
    /// `zCZoneZFogDefault` fallback.
    pub default_fog_zone: Option<FogZone>,
    /// `oCTouchDamage` areas of the world.
    pub touch_damage: Vec<TouchDamageArea>,
    /// `zCEarthquake` event nodes of the world.
    pub earthquakes: Vec<EarthquakeArea>,
    /// `zCVobSound`/`zCVobSoundDaytime` ambient emitters of the world.
    pub ambient_sounds: Vec<AmbientSound>,
    /// `zCDecal` flat textured quads of the world.
    pub decals: Vec<Decal>,
    /// Static `zCParticleFX` emitters of the world.
    pub particle_effects: Vec<ParticleEffectSpawn>,
    /// `zCPFXController` vobs of the world.
    pub pfx_controllers: Vec<PfxControllerSpawn>,
    /// Pre-resolved spawn data of every spawnable vob, keyed by archive id.
    pub prototypes: BTreeMap<u32, VobPrototype>,
    /// Lowercased vob name to archive id, for name-addressed spawns.
    pub names: HashMap<String, u32>,
    /// Cache of model-visual stem to its first animation particle effect.
    pub(crate) model_pfx_cache: HashMap<String, Option<String>>,
}

/// A `zCVobSound` or `zCVobSoundDaytime` ambient emitter.
#[derive(Debug, Clone)]
pub struct AmbientSound {
    pub name: String,
    /// SFX.DAT instance played inside the daytime window (or always).
    pub sound: String,
    /// SFX.DAT instance played outside the daytime window.
    pub night_sound: String,
    /// `Some` for `zCVobSoundDaytime`.
    pub daytime: Option<DaytimeWindow>,
    /// World position in meters.
    pub position: Vec3,
    /// Hearing radius in meters, `0` when unbounded.
    pub radius: f32,
    /// Linear volume in `[0, 1]`.
    pub volume: f32,
    pub mode: SoundMode,
    /// Average delay between random repetitions in seconds.
    pub random_delay: f32,
    /// Maximum deviation of the random delay in seconds.
    pub random_delay_var: f32,
    pub initially_playing: bool,
}

/// Time-of-day window in hours (`0..24`) a `zCVobSoundDaytime` plays in.
#[derive(Debug, Clone, Copy)]
pub struct DaytimeWindow {
    pub start: f32,
    pub end: f32,
}

impl DaytimeWindow {
    /// Whether `hour` falls inside the window. A window whose end is before its
    /// start wraps past midnight.
    pub fn contains(&self, hour: f32) -> bool {
        if self.start <= self.end {
            hour >= self.start && hour < self.end
        } else {
            hour >= self.start || hour < self.end
        }
    }
}

/// A `zCDecal` visual: a flat textured quad in the world.
#[derive(Debug, Clone)]
pub struct Decal {
    /// World position in meters.
    pub position: Vec3,
    pub rotation: Quat,
    /// Texture name referenced by the decal visual.
    pub texture: String,
    /// Quad size in meters.
    pub dimension: Vec2,
    pub two_sided: bool,
    /// Linear alpha multiplier in `[0, 1]`.
    pub alpha: f32,
    /// Blend function authored on the decal visual.
    pub alpha_func: AlphaFunction,
}

/// A `zCParticleFX` visual that emits a named particle effect.
#[derive(Debug, Clone)]
pub struct ParticleEffectSpawn {
    /// Particle effect instance name in `PARTICLEFX.DAT`.
    pub effect: String,
    pub position: Vec3,
    pub rotation: Quat,
}

/// A `zCPFXController` that starts and stops a named particle effect.
#[derive(Debug, Clone)]
pub struct PfxControllerSpawn {
    /// Raw vob name; triggers address it by this name.
    pub name: String,
    /// Particle effect instance name in `PARTICLEFX.DAT` started by triggers.
    pub effect: String,
    /// Visual effect played constantly by the controller, e.g. a torch flame.
    pub visual: String,
    pub position: Vec3,
    pub rotation: Quat,
    pub initially_running: bool,
    pub kill_when_done: bool,
}

/// Area that loads another world when the player enters it
/// (`oCTriggerChangeLevel`).
#[derive(Debug, Clone)]
pub struct ChangeLevelTrigger {
    /// Raw vob name, empty for unnamed triggers.
    pub name: String,
    /// Target world path without the `.ZEN` extension (`OLDWORLD/OLDWORLD`).
    pub level: String,
    /// Vob in the target world the player is placed at.
    pub start_vob: String,
    /// Trigger area in Bevy world units.
    pub bounds: Aabb3d,
    pub start_enabled: bool,
    pub respond_to_pc: bool,
}

impl ChangeLevelTrigger {
    /// Same half-open point test as the other zones. Degenerate boxes never
    /// contain a point.
    pub fn contains(&self, position: Vec3) -> bool {
        self.start_enabled && self.respond_to_pc && self.bounds.contains_point(position)
    }
}

/// Vob notified when the world starts (`zCTriggerWorldStart`).
#[derive(Debug, Clone)]
pub struct WorldStartTrigger {
    /// Name of the vob the trigger event is addressed to.
    pub target: String,
    /// `fireOnlyFirstTime`: ignored when a saved world is restored.
    pub fire_only_first_time: bool,
}

/// A trigger vob loaded into an ECS entity.
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the flags mirror the vob trigger block"
)]
pub struct AreaTrigger {
    /// Raw vob name; empty for unnamed triggers.
    pub name: String,
    /// World-space AABB in Bevy units. Degenerate for pure event nodes.
    pub bounds: Aabb3d,
    pub action: TriggerAction,
    pub start_enabled: bool,
    /// Fires allowed before disabling, `-1` for unlimited.
    pub max_activations: i32,
    /// Seconds before the trigger can fire again.
    pub retrigger_wait: f32,
    /// Seconds between the trigger event and its action.
    pub fire_delay: f32,
    /// Emit an untrigger event to the target when the trigger is untriggered.
    pub send_untrigger: bool,
    pub react_to_name: bool,
    pub react_to_on_touch: bool,
    pub respond_to_pc: bool,
    pub respond_to_npc: bool,
}

/// A `zCZoneZFog` area with its world-space bounds.
#[derive(Debug, Clone)]
pub struct FogZone {
    pub bounds: Aabb3d,
    /// Distance in meters where the fog reaches full density.
    pub range_center: f32,
    /// Fraction of `range_center` where the fog starts.
    pub inner_range: f32,
    pub color: Srgba,
    #[allow(dead_code, reason = "sky fading is not rendered yet")]
    pub fade_out_sky: bool,
    #[allow(dead_code, reason = "base-fog blending is not modelled")]
    pub override_color: bool,
}

/// An `oCTouchDamage` area with its world-space bounds.
#[derive(Debug, Clone)]
pub struct TouchDamageArea {
    /// Raw vob name, empty for unnamed areas.
    pub name: String,
    pub bounds: Aabb3d,
    /// Damage per hit, already rounded to a whole number.
    pub damage: i32,
    /// Seconds between hits while a subject stays inside.
    pub repeat_delay: f32,
}

/// A `zCEarthquake` event node.
#[derive(Debug, Clone)]
pub struct EarthquakeArea {
    /// Raw vob name; triggers address it by this name.
    pub name: String,
    /// World position in meters.
    pub position: Vec3,
    /// Radius in meters, `0` when the quake is global.
    pub radius: f32,
    /// Duration in seconds.
    pub duration: f32,
    /// Shake amplitude in meters per axis.
    pub amplitude: Vec3,
}

/// What a trigger does when it fires.
#[derive(Debug, Clone)]
pub enum TriggerAction {
    /// Send a trigger event to one vob name (`zCTrigger`).
    EmitTarget(String),
    /// Send a trigger event when the player leaves (`zCTriggerUntouch`).
    UntouchTarget(String),
    /// Run a Daedalus function (`oCTriggerScript`).
    Script(String),
    /// Notify a list of vob names (`zCTriggerList`).
    List {
        mode: TriggerBatchMode,
        targets: Vec<(String, f32)>,
    },
    /// Transform an incoming trigger/untrigger event before forwarding it
    /// (`zCMessageFilter`).
    Filter {
        target: String,
        on_trigger: MessageFilterAction,
        on_untrigger: MessageFilterAction,
    },
    /// Fire after every slave activated, optionally in order (`zCCodeMaster`).
    CodeMaster(CodeMasterSpec),
}

/// A `zCCodeMaster` sequence: it succeeds once every slave activated, or fails
/// when the activation order is wrong.
#[derive(Debug, Clone)]
pub struct CodeMasterSpec {
    pub target: String,
    pub failure_target: String,
    pub slaves: Vec<String>,
    pub ordered: bool,
    pub first_false_is_failure: bool,
    pub untriggered_cancels: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::shape::Aabb3d;

    fn zone(name: &str, min: Vec3, max: Vec3) -> MusicZone {
        MusicZone {
            name: name.to_string(),
            bounds: Aabb3d::from_min_max(min, max),
        }
    }

    #[test]
    fn change_level_area_is_half_open_and_respects_flags() {
        let mut trigger = ChangeLevelTrigger {
            name: "NW_2_OW".to_string(),
            level: "OLDWORLD/OLDWORLD".to_string(),
            start_vob: "START_OW".to_string(),
            bounds: Aabb3d::from_min_max(Vec3::ZERO, Vec3::ONE),
            start_enabled: true,
            respond_to_pc: true,
        };
        assert!(trigger.contains(Vec3::new(0.5, 0.5, 0.5)));
        assert!(
            !trigger.contains(Vec3::new(1.0, 0.5, 0.5)),
            "max is exclusive"
        );
        assert!(!trigger.contains(Vec3::new(0.5, -0.1, 0.5)));

        trigger.respond_to_pc = false;
        assert!(!trigger.contains(Vec3::new(0.5, 0.5, 0.5)));
        trigger.respond_to_pc = true;
        trigger.start_enabled = false;
        assert!(!trigger.contains(Vec3::new(0.5, 0.5, 0.5)));
    }

    #[test]
    fn tag_is_the_part_after_the_first_underscore() {
        let z = zone("KHORINIS_KHO", Vec3::ZERO, Vec3::ONE);
        assert_eq!(z.tag(), "KHO");

        let z = zone("DEFAULT_DEF", Vec3::ZERO, Vec3::ONE);
        assert_eq!(z.tag(), "DEF");

        let z = zone("PLAIN", Vec3::ZERO, Vec3::ONE);
        assert_eq!(z.tag(), "PLAIN");
    }

    #[test]
    fn contains_uses_half_open_bounds() {
        let z = zone("Z_Z", Vec3::ZERO, Vec3::splat(10.0));
        assert!(z.contains(Vec3::ZERO));
        assert!(z.contains(Vec3::splat(9.9)));
        assert!(!z.contains(Vec3::splat(10.0)));
        assert!(!z.contains(Vec3::splat(-0.1)));
    }

    #[test]
    fn degenerate_zone_contains_nothing() {
        let z = zone("Z_Z", Vec3::splat(5.0), Vec3::splat(5.0));
        assert!(!z.contains(Vec3::splat(5.0)));
    }

    #[test]
    fn daytime_window_wraps_past_midnight() {
        let day = DaytimeWindow {
            start: 8.0,
            end: 18.0,
        };
        assert!(!day.contains(7.9));
        assert!(day.contains(8.0));
        assert!(day.contains(17.9));
        assert!(!day.contains(18.0));

        let night = DaytimeWindow {
            start: 22.0,
            end: 6.0,
        };
        assert!(night.contains(23.0));
        assert!(night.contains(2.0));
        assert!(!night.contains(12.0));
    }
}
