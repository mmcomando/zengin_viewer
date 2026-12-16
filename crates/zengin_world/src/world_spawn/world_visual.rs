//! Residency templates for static world visuals: decals, particle emitters and
//! `zCPFXController` vobs. An entity carries a [`WorldVisualId`] into
//! [`WorldVisualTemplates`]; the residency manager stores only that id in
//! `SavedObject` and rebuilds the entity from the template on approach.

use std::collections::HashMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_hanabi::EffectAsset;
use dev_util::{ResidencyHandle, RoughPositionXZ, StreamingProxy};
use zen_kit_rs::misc::AlphaFunction;

use super::spawn::spawn_decal;
use crate::ResidencyBoost;
use crate::WorldVisualId;
use crate::ZenginVfs;
use crate::common::{Decal, ParticleEffectSpawn, PfxControllerSpawn};
use crate::visual::particles::{
    ParticleDefinitions, ParticleEffectCache, spawn_particle_effect_visual, spawn_pfx_controller,
};
use crate::world_spawn::{PARTICLE_RESIDENCY_RADIUS, RESIDENCY_FALLBACK_RADIUS};

/// Particle emitters are treated as four times smaller than their default
/// residency radius, so they despawn at a quarter of the default distance.
const PARTICLE_RESIDENCY_BOOST: f32 = 0.25;

pub(crate) struct WorldVisualPlugin;

impl Plugin for WorldVisualPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WorldVisualTemplates>();
        app.init_resource::<WorldVisualAssets>();
    }
}

/// Static world visual spawn descriptor.
#[derive(Clone, Debug)]
pub(crate) enum WorldVisual {
    Decal(Decal),
    ParticleEffect(ParticleEffectSpawn),
    PfxController(PfxControllerSpawn),
}

impl WorldVisual {
    pub(crate) fn position(&self) -> Vec3 {
        match self {
            Self::Decal(decal) => decal.position,
            Self::ParticleEffect(spawn) => spawn.position,
            Self::PfxController(spawn) => spawn.position,
        }
    }

    fn is_particle(&self) -> bool {
        matches!(self, Self::ParticleEffect(_) | Self::PfxController(_))
    }

    /// Bounding radius in meters used for the initial residency decision.
    pub(crate) fn residency_radius(&self) -> f32 {
        match self {
            Self::Decal(decal) => {
                let radius = decal.dimension.length() * 0.5;
                if radius.is_finite() && radius > 0.0 {
                    return radius;
                }
                warn_once!(
                    "Decal({}) has invalid dimension, assuming {RESIDENCY_FALLBACK_RADIUS}m residency radius",
                    decal.texture
                );
                RESIDENCY_FALLBACK_RADIUS
            }
            Self::ParticleEffect(_) | Self::PfxController(_) => PARTICLE_RESIDENCY_RADIUS,
        }
    }

    pub(crate) fn residency_boost(&self) -> f32 {
        if self.is_particle() {
            PARTICLE_RESIDENCY_BOOST
        } else {
            1.0
        }
    }
}

/// Per-world list of world visual templates, indexed by [`WorldVisualId`].
#[derive(Resource, Default)]
pub(crate) struct WorldVisualTemplates(Vec<WorldVisual>);

impl WorldVisualTemplates {
    pub(crate) fn add(&mut self, visual: WorldVisual) -> WorldVisualId {
        let id = WorldVisualId(u32::try_from(self.0.len()).unwrap_or(u32::MAX));
        self.0.push(visual);
        id
    }

    pub(crate) fn get(&self, id: WorldVisualId) -> Option<&WorldVisual> {
        self.0.get(id.0 as usize)
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

/// Decal meshes and materials kept across despawn/respawn cycles so recreating
/// a decal reuses its render assets instead of allocating new ones.
#[derive(Resource, Default)]
pub(crate) struct WorldVisualAssets {
    decal_meshes: HashMap<(u32, u32), Handle<Mesh>>,
    decal_materials: HashMap<DecalMaterialKey, Handle<StandardMaterial>>,
}

impl WorldVisualAssets {
    pub(crate) fn decal_mesh(
        &mut self,
        meshes: &mut Assets<Mesh>,
        dimension: Vec2,
    ) -> Handle<Mesh> {
        let key = (dimension.x.to_bits(), dimension.y.to_bits());
        self.decal_meshes
            .entry(key)
            .or_insert_with(|| meshes.add(Rectangle::new(dimension.x, dimension.y)))
            .clone()
    }

    pub(crate) fn decal_material(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
        key: DecalMaterialKey,
        build: impl FnOnce() -> StandardMaterial,
    ) -> Handle<StandardMaterial> {
        self.decal_materials
            .entry(key)
            .or_insert_with(|| materials.add(build()))
            .clone()
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct DecalMaterialKey {
    pub(crate) texture: String,
    pub(crate) alpha_bits: u32,
    pub(crate) alpha_func: AlphaFunction,
    pub(crate) two_sided: bool,
}

/// Render assets and effect data needed to spawn a world visual.
#[derive(SystemParam)]
pub(crate) struct WorldVisualSpawner<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    visual_assets: ResMut<'w, WorldVisualAssets>,
    particle_definitions: Option<Res<'w, ParticleDefinitions>>,
    particle_cache: Option<ResMut<'w, ParticleEffectCache>>,
    effect_assets: Option<ResMut<'w, Assets<EffectAsset>>>,
}

impl WorldVisualSpawner<'_> {
    pub(crate) fn spawn(
        &mut self,
        commands: &mut Commands,
        asset_server: &AssetServer,
        vfs: &ZenginVfs,
        visual: &WorldVisual,
        id: WorldVisualId,
        residency: Option<ResidencyHandle>,
    ) -> Option<Entity> {
        spawn_world_visual(
            commands,
            &mut self.meshes,
            &mut self.materials,
            &mut self.visual_assets,
            asset_server,
            vfs,
            self.particle_definitions.as_deref(),
            self.particle_cache.as_deref_mut(),
            self.effect_assets.as_deref_mut(),
            visual,
            id,
            residency,
        )
    }
}

/// Spawns `visual` and registers it for residency despawn. `residency` is set
/// when the manager asked to recreate an earlier despawned visual.
#[allow(clippy::too_many_arguments)]
fn spawn_world_visual(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    visual_assets: &mut WorldVisualAssets,
    asset_server: &AssetServer,
    vfs: &ZenginVfs,
    definitions: Option<&ParticleDefinitions>,
    cache: Option<&mut ParticleEffectCache>,
    effects: Option<&mut Assets<EffectAsset>>,
    visual: &WorldVisual,
    id: WorldVisualId,
    residency: Option<ResidencyHandle>,
) -> Option<Entity> {
    let entity = match visual {
        WorldVisual::Decal(decal) => spawn_decal(
            commands,
            meshes,
            materials,
            visual_assets,
            asset_server,
            vfs,
            decal,
        )?,
        WorldVisual::ParticleEffect(spawn) => {
            let (Some(definitions), Some(cache), Some(effects)) = (definitions, cache, effects)
            else {
                return None;
            };
            spawn_particle_effect_visual(
                commands,
                asset_server,
                vfs,
                definitions,
                cache,
                effects,
                spawn,
            )?
        }
        WorldVisual::PfxController(spawn) => {
            let (Some(definitions), Some(cache), Some(effects)) = (definitions, cache, effects)
            else {
                return None;
            };
            spawn_pfx_controller(
                commands,
                asset_server,
                vfs,
                definitions,
                cache,
                effects,
                spawn,
            )
        }
    };

    let mut entity_commands = commands.entity(entity);
    entity_commands.insert(id);
    if visual.is_particle() {
        entity_commands.insert(ResidencyBoost(PARTICLE_RESIDENCY_BOOST));
    }
    if let Some(handle) = residency {
        entity_commands.insert((
            StreamingProxy::new(handle),
            RoughPositionXZ::from_world(visual.position()),
        ));
    }
    Some(entity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decal_radius_comes_from_its_dimensions() {
        let visual = WorldVisual::Decal(Decal {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            texture: "T".to_string(),
            dimension: Vec2::new(6.0, 8.0),
            two_sided: false,
            alpha: 1.0,
            alpha_func: AlphaFunction::DEFAULT,
        });

        assert_eq!(visual.residency_radius(), 5.0);
        assert_eq!(visual.residency_boost(), 1.0);
    }

    #[test]
    fn particle_and_pfx_use_the_small_default_radius() {
        let particle = WorldVisual::ParticleEffect(ParticleEffectSpawn {
            effect: "FX".to_string(),
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        });
        let controller = WorldVisual::PfxController(PfxControllerSpawn {
            name: "PFX".to_string(),
            effect: "FX".to_string(),
            visual: "FX".to_string(),
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            initially_running: true,
            kill_when_done: false,
        });

        assert!((particle.residency_radius() - PARTICLE_RESIDENCY_RADIUS).abs() < f32::EPSILON);
        assert!((controller.residency_radius() - PARTICLE_RESIDENCY_RADIUS).abs() < f32::EPSILON);
        assert!((particle.residency_boost() - PARTICLE_RESIDENCY_BOOST).abs() < f32::EPSILON);
        assert!(
            (controller.residency_boost() - PARTICLE_RESIDENCY_BOOST).abs() < f32::EPSILON
        );
    }
}
