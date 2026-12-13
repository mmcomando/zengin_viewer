//! Shared helpers: unit conversion and world transforms, asset paths, mob
//! schemes and world zone/trigger data.

mod aabb;
mod mobs;
mod paths;
mod units;
mod world_data;

pub use aabb::Aabb3dExt;

pub use mobs::{
    DEFAULT_SIGHT_RANGE_METERS, MAX_AI_USE_DISTANCE, MOB_SEARCH_RADIUS, MobPosition,
    is_switch_mob_scheme, mob_scheme, mob_visual_stem,
};
pub use paths::{
    animation_file_name, choose_animation_scheme, get_animation_path, get_dialog_sound_path,
    get_full_texture_path, gothic_dat_path, gothic2_dir, print_nodes, to_asset_path,
};
pub use units::{
    MIRROR_X, ZENGIN_UNITS_PER_WORLD_UNIT, face_direction_quat, get_world_dir_quat, get_world_pos,
    get_world_quat, get_world_rot, get_world_transform, horizontal_offset, to_world_units,
};
pub use world_data::{
    AmbientSound, AreaTrigger, ChangeLevelTrigger, CodeMasterSpec, DaytimeWindow, Decal,
    EarthquakeArea, FogZone, MusicZone, MusicZones, ParticleEffectSpawn, PfxControllerSpawn,
    TouchDamageArea, TriggerAction, WorldStartTrigger, ZenGinWorldData,
};
