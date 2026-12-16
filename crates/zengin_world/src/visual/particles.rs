//! `zCParticleFX` emitters and `zCPFXController` vobs rendered with `bevy_hanabi`.
//!
//! Effect definitions come from the compiled `PARTICLEFX.DAT` Daedalus script.
//! Only the sprite/box emitter properties are mapped; trails, marks, mesh
//! emitters, pps splines and animated textures are reported as unimplemented.

use std::{borrow::Cow, collections::HashMap};

use bevy::prelude::*;
use bevy_hanabi::{
    Attribute, BoxedModifier, ExprError, Modifier, ModifierContext, Module, RenderContext,
    RenderModifier, ShaderWriter, prelude::*,
};
use input_core::Options;
use zen_kit_rs::particle_definitions::{
    ParticleDefinitions as ZkParticleDefinitions, ParticleEffectDefinition,
};

use crate::areas::{VobTrigger, VobUntrigger};
use crate::common::{PfxControllerSpawn, to_world_units};
use crate::loaders::texture::ZenGinTextureLoaderSettings;
use crate::world_entity::WorldEntityMarker;
use crate::{AppState, ZenginVfs, gothic2_dir, resolve_texture_asset};
use dev_util::{perf_debug, warn_unimplemented};

/// Particle textures are authored in gamma space; a plain sRGB decode darkens
/// them (a mid-gray becomes ~0.25 linear), so pre-warp to keep the authored
/// brightness (`linear = v^1.0`).
const PARTICLE_TEXTURE_GAMMA: f32 = 1.0;

/// Debug A/B switch: when set, no particle emitter entities are created, so a
/// render-side cost can be ruled out.
const DISABLE_PARTICLES: bool = false;

pub struct ParticlesPlugin;

impl Plugin for ParticlesPlugin {
    fn build(&self, app: &mut App) {
        let renderless = app
            .world()
            .get_resource::<Options>()
            .is_some_and(Options::renderless);
        if !renderless {
            app.add_plugins(HanabiPlugin);
        }
        app.init_resource::<ParticleOptions>();
        app.init_resource::<ParticleDefinitions>();
        app.init_resource::<ParticleEffectCache>();
        app.add_systems(Startup, load_particle_definitions);
        app.add_systems(Update, apply_particle_options);
        app.add_systems(
            Update,
            update_pfx_controllers
                .run_if(in_state(AppState::InGame))
                .run_if(resource_exists::<ParticleDefinitions>),
        );
    }
}

/// Debug switch controlling whether particle effects simulate and render.
#[derive(Resource, Debug, Clone, Copy)]
pub struct ParticleOptions {
    pub enabled: bool,
}

impl Default for ParticleOptions {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Hides every emitter when particles are disabled. Hanabi skips hidden effects
/// with its default `WhenVisible` simulation condition, so this stops both the
/// GPU simulation and the draw while keeping the entities for a later toggle.
#[allow(clippy::type_complexity)]
fn apply_particle_options(
    options: Res<ParticleOptions>,
    mut visuals: Query<&mut Visibility, Or<(With<ParticleEffect>, With<PfxController>)>>,
) {
    let target = if options.enabled {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut visuals {
        if *visibility != target {
            *visibility = target;
        }
    }
}

/// `PARTICLEFX.DAT` effect definitions, possibly absent when the script is
/// missing.
#[derive(Resource, Default)]
pub struct ParticleDefinitions(Option<ZkParticleDefinitions>);

impl ParticleDefinitions {
    fn get(&self, name: &str) -> Option<&ParticleEffectDefinition> {
        self.0.as_ref()?.get(name)
    }
}

/// Built `EffectAsset` handles keyed by effect name, `None` for unknown names.
#[derive(Resource, Default)]
pub struct ParticleEffectCache {
    effects: HashMap<String, Option<CachedEffect>>,
}

#[derive(Clone)]
struct CachedEffect {
    handle: Handle<EffectAsset>,
    images: Vec<Handle<Image>>,
    /// Maximum particle lifetime in seconds.
    lifetime: f32,
}

impl ParticleEffectCache {
    fn get_or_build(
        &mut self,
        name: &str,
        definitions: &ParticleDefinitions,
        asset_server: &AssetServer,
        vfs: &ZenginVfs,
        effects: &mut Assets<EffectAsset>,
    ) -> Option<CachedEffect> {
        let name = normalize_effect_name(name);
        if let Some(cached) = self.effects.get(name) {
            return cached.clone();
        }
        let built = definitions
            .get(name)
            .map(|definition| build_effect(name, definition, asset_server, vfs, effects));
        self.effects.insert(name.to_string(), built.clone());
        built
    }
}

fn load_particle_definitions(mut commands: Commands, vfs: Res<ZenginVfs>) {
    let _perf = perf_debug!();
    let loose_path = format!(
        "{}/_work/Data/Scripts/_compiled/PARTICLEFX.DAT",
        gothic2_dir()
    );
    let loaded = ZkParticleDefinitions::load_path(&loose_path).or_else(|| {
        let vfs = vfs.0.lock().unwrap();
        ZkParticleDefinitions::load_vfs(&vfs, "PARTICLEFX.DAT")
    });

    let Some(definitions) = loaded else {
        warn!("Particle definitions(PARTICLEFX.DAT) not loaded, particle effects will not play");
        commands.insert_resource(ParticleDefinitions(None));
        return;
    };
    info!("Loaded {} particle effect definitions", definitions.len());
    commands.insert_resource(ParticleDefinitions(Some(definitions)));
}

fn build_effect(
    name: &str,
    definition: &ParticleEffectDefinition,
    asset_server: &AssetServer,
    vfs: &ZenginVfs,
    effects: &mut Assets<EffectAsset>,
) -> CachedEffect {
    warn_unsupported(definition);
    let lifetime = (definition.lifespan_ms * 0.001).max(0.1);
    let lifetime_var = (definition.lifespan_var_ms * 0.001).max(0.0);
    let lifetime_max = lifetime + lifetime_var;

    let pps = if definition.pps > 0.0 {
        definition.pps
    } else {
        warn_unimplemented!("particle effect without a constant pps");
        5.0
    };
    let capacity = {
        let estimate = pps * lifetime_max * 2.0 + 16.0;
        if estimate.is_finite() {
            estimate.clamp(16.0, 8192.0) as u32
        } else {
            1024
        }
    };

    let offset = world_vec3(definition.shape_offset);
    let extent = world_vec3(definition.shape_dim);
    let speed = definition.velocity.max(0.0) * 10.0;
    let gravity = world_vec3_scaled(definition.gravity, 10_000.0);
    let size_start = to_world_units(definition.size_start.x.max(definition.size_start.y)).max(0.05);
    let size_end_scale = if definition.size_end_scale > 0.0 {
        definition.size_end_scale
    } else {
        1.0
    };

    let color_start = color(definition.color_start, definition.alpha_start);
    let color_end = color(definition.color_end, definition.alpha_end);
    let size_end = size_start * size_end_scale;

    let writer = ExprWriter::new();
    let lifetime_expr = writer.lit(lifetime).expr();
    let offset_expr = writer.lit(offset).expr();
    let extent_expr = writer.lit(extent).expr();
    let radius_expr = writer.lit(extent.max_element() * 0.5).expr();
    let velocity_expr = velocity_expression(&writer, definition, speed);
    let gravity_expr = writer.lit(gravity).expr();

    let texture = (!definition.texture.is_empty())
        .then(|| resolve_texture_asset(vfs, &definition.texture))
        .flatten();
    if texture.is_none() && !definition.texture.is_empty() {
        // TODO hardcoded exception, this texture is missing in real game,
        // silence it while development so it doesn't draw attention
        if definition.texture != "BLOODKAI.TGA" {
            warn!("Particle texture({}) not found", definition.texture);
        }
    }
    let mut module = writer.finish();
    if texture.is_some() {
        // bevy_hanabi caches material bind groups by texture *layout* only, not
        // by the bound image. Two effects with an identically shaped layout
        // (one 2D slot) would therefore share whichever texture was bound
        // first. A per-effect slot name makes the layouts compare unequal so
        // each effect keeps its own texture.
        module.add_texture_slot(format!("color_{name}"), SlotDimension::D2);
    }

    let shape = definition.shape.to_ascii_lowercase();
    let spherical = shape.contains("sphere") || shape.contains("circle");
    let alpha_mode = alpha_mode(&definition.alpha_func);

    let mut effect = EffectAsset::new(capacity, SpawnerSettings::rate(pps.into()), module)
        .with_name(name.to_string())
        .with_alpha_mode(alpha_mode)
        .init(SetAttributeModifier::new(
            Attribute::LIFETIME,
            lifetime_expr,
        ))
        .init(SetAttributeModifier::new(
            Attribute::VELOCITY,
            velocity_expr,
        ))
        .update(AccelModifier::new(gravity_expr))
        .render(ColorOverLifetimeModifier::new(
            bevy_hanabi::Gradient::linear(color_start, color_end),
        ))
        .render(SizeOverLifetimeModifier {
            gradient: bevy_hanabi::Gradient::linear(Vec3::splat(size_start), Vec3::splat(size_end)),
            screen_space_size: false,
        })
        .render(OrientModifier::new(OrientMode::FaceCameraPosition));

    effect = if spherical {
        effect.init(SetPositionSphereModifier {
            center: offset_expr,
            radius: radius_expr,
            dimension: ShapeDimension::Volume,
        })
    } else {
        effect.init(SetPositionBoxModifier {
            center: offset_expr,
            extent: extent_expr,
            dimension: ShapeDimension::Volume,
        })
    };

    let mut images = Vec::new();
    if let Some(path) = texture {
        images.push(
            asset_server
                .load_builder()
                .with_settings(|settings: &mut ZenGinTextureLoaderSettings| {
                    settings.albedo_gamma = Some(PARTICLE_TEXTURE_GAMMA);
                })
                .load(path),
        );
        // Additive/multiplicative effects draw the texture's own color (e.g. the
        // fire flame). Alpha-blended effects only take the texture's alpha mask:
        // their RGB is dark (smoke), so modulating it would darken the scene.
        effect = if matches!(
            alpha_mode,
            bevy_hanabi::AlphaMode::Add | bevy_hanabi::AlphaMode::Multiply
        ) {
            effect.render(ParticleTextureModifier::new(0))
        } else {
            effect.render(AlphaOnlyTextureModifier { texture_slot: 0 })
        };
    }

    CachedEffect {
        handle: effects.add(effect),
        images,
        lifetime: lifetime_max,
    }
}

/// Samples a particle texture and multiplies only the opacity by its alpha,
/// keeping RGB from the authored particle color.
///
/// Gothic blend-mode pfx textures (e.g. `FIRESMOKE.TGA`) are dark gray-brown
/// images with a real alpha mask. Hanabi has no built-in mapping for this and
/// `Modulate` would multiply the dark RGB over the scene, showing each sprite
/// as a dark square. `colorStart`/`colorEnd` already carry the intended tint.
#[derive(Clone, Copy, Debug, Reflect)]
struct AlphaOnlyTextureModifier {
    texture_slot: u32,
}

impl Modifier for AlphaOnlyTextureModifier {
    fn context(&self) -> ModifierContext {
        ModifierContext::Render
    }

    fn as_render(&self) -> Option<&dyn RenderModifier> {
        Some(self)
    }

    fn as_render_mut(&mut self) -> Option<&mut dyn RenderModifier> {
        Some(self)
    }

    fn into_boxed_render(self: Box<Self>) -> Option<Box<dyn RenderModifier>> {
        Some(self)
    }

    fn attributes(&self) -> Cow<'_, [Attribute]> {
        Cow::Borrowed(&[])
    }

    fn boxed_clone(&self) -> BoxedModifier {
        Box::new(*self)
    }

    fn apply(&self, _module: &mut Module, context: &mut ShaderWriter) -> Result<(), ExprError> {
        Err(ExprError::InvalidModifierContext(
            context.modifier_context(),
            ModifierContext::Render,
            "",
        ))
    }
}

impl RenderModifier for AlphaOnlyTextureModifier {
    fn apply_render(
        &self,
        _module: &mut Module,
        context: &mut RenderContext,
    ) -> Result<(), ExprError> {
        context.set_needs_uv();
        let slot = self.texture_slot;
        let code = format!(
            "    // AlphaOnlyTextureModifier\n    \
             var texColor{slot} = textureSample(material_texture_{slot}, material_sampler_{slot}, uv);\n    \
             color.a = color.a * texColor{slot}.a;\n"
        );
        context.fragment_code += &code;
        Ok(())
    }

    fn boxed_render_clone(&self) -> Box<dyn RenderModifier> {
        Box::new(*self)
    }

    fn as_modifier(&self) -> &dyn Modifier {
        self
    }
}

fn warn_unsupported(definition: &ParticleEffectDefinition) {
    if definition.has_pps_spline {
        warn_unimplemented!("particle effect pps spline");
    }
    if definition.has_mesh {
        warn_unimplemented!("particle effect mesh emitter");
    }
    if definition.has_trails {
        warn_unimplemented!("particle effect trails");
    }
    if definition.has_marks {
        warn_unimplemented!("particle effect marks");
    }
    if definition.texture_anim_fps > 0.0 {
        warn_unimplemented!("particle effect animated texture");
    }
    if !definition.dir_mode.is_empty() && !definition.dir_mode.eq_ignore_ascii_case("dir") {
        warn_unimplemented!("particle effect direction mode");
    }
}

fn alpha_mode(func: &str) -> bevy_hanabi::AlphaMode {
    match func.to_ascii_uppercase().as_str() {
        "ADD" => bevy_hanabi::AlphaMode::Add,
        "MUL" => bevy_hanabi::AlphaMode::Multiply,
        _ => bevy_hanabi::AlphaMode::Blend,
    }
}

fn normalize_effect_name(name: &str) -> &str {
    let name = name.trim();
    let suffix = name.len().saturating_sub(4);
    if name.len() >= 4 && name.as_bytes()[suffix..].eq_ignore_ascii_case(b".PFX") {
        name.get(..suffix).unwrap_or(name)
    } else {
        name
    }
}

/// Per-particle velocity: independent random elevation and head angles around
/// the authored ones, plus a random speed around `velocity +- velocity_var`.
fn velocity_expression(
    writer: &ExprWriter,
    definition: &ParticleEffectDefinition,
    speed: f32,
) -> ExprHandle {
    let elevation = definition.dir_angle_elev.to_radians();
    let elevation_var = definition.dir_angle_elev_var.to_radians();
    let head = (90.0 + definition.dir_angle_head).to_radians();
    let head_var = definition.dir_angle_head_var.to_radians();

    let one = writer.lit(1.0f32);
    let two = writer.lit(2.0f32);
    let negative = writer.lit(0.0f32).sub(one.clone());

    // OpenGothic's randf(base, var) = (2*rand - 1)*var + base.
    let head_random = writer
        .rand(ScalarType::Float)
        .mul(two.clone())
        .add(negative.clone());
    let elevation_random = writer
        .rand(ScalarType::Float)
        .mul(two.clone())
        .add(negative.clone());
    let elevation = writer
        .lit(elevation)
        .add(elevation_random.mul(writer.lit(elevation_var)));
    let head = writer.lit(head).add(head_random.mul(writer.lit(head_var)));

    let sin_elevation = elevation.clone().sin();
    let cos_elevation = elevation.cos();
    let sin_head = head.clone().sin();
    let cos_head = head.cos();
    let direction = cos_elevation
        .clone()
        .mul(cos_head)
        .vec3(sin_elevation, cos_elevation.mul(sin_head));

    let speed_random = writer.rand(ScalarType::Float).mul(two).add(negative);
    let speed = writer
        .lit(speed)
        .add(speed_random.mul(writer.lit(definition.velocity_var.max(0.0) * 10.0)));
    let speed = speed.clone().vec3(speed.clone(), speed);

    direction.mul(speed).expr()
}

fn world_vec3(value: zen_kit_rs::misc::Vec3) -> Vec3 {
    Vec3::new(
        to_world_units(value.x),
        to_world_units(value.y),
        to_world_units(value.z),
    )
}

fn world_vec3_scaled(value: zen_kit_rs::misc::Vec3, scale: f32) -> Vec3 {
    Vec3::new(value.x * scale, value.y * scale, value.z * scale)
}

fn color(channels: zen_kit_rs::misc::Vec3, alpha: f32) -> Vec4 {
    Vec4::new(
        (channels.x / 255.0).clamp(0.0, 1.0),
        (channels.y / 255.0).clamp(0.0, 1.0),
        (channels.z / 255.0).clamp(0.0, 1.0),
        (alpha / 255.0).clamp(0.0, 1.0),
    )
}

fn spawn_effect(
    commands: &mut Commands,
    effect: &CachedEffect,
    transform: Transform,
    parent: Option<Entity>,
) -> Option<Entity> {
    if DISABLE_PARTICLES {
        return None;
    }
    let transform = if parent.is_some() {
        Transform::default()
    } else {
        transform
    };
    let mut entity = commands.spawn((
        WorldEntityMarker,
        ParticleEffect::new(effect.handle.clone()),
        Visibility::default(),
        transform,
    ));
    if let Some(parent) = parent {
        entity.insert(ChildOf(parent));
    }
    if !effect.images.is_empty() {
        entity.insert(EffectMaterial {
            images: effect.images.clone(),
        });
    }
    Some(entity.id())
}

/// Spawns one static `zCParticleFX` emitter; `None` when its effect is unknown.
pub(crate) fn spawn_particle_effect_visual(
    commands: &mut Commands,
    asset_server: &AssetServer,
    vfs: &ZenginVfs,
    definitions: &ParticleDefinitions,
    cache: &mut ParticleEffectCache,
    effects: &mut Assets<EffectAsset>,
    spawn: &crate::common::ParticleEffectSpawn,
) -> Option<Entity> {
    let Some(effect) = cache.get_or_build(&spawn.effect, definitions, asset_server, vfs, effects)
    else {
        warn!("Particle effect({}) not found", spawn.effect);
        return None;
    };
    let transform = Transform::from_translation(spawn.position).with_rotation(spawn.rotation);
    spawn_effect(commands, &effect, transform, None)
}

/// Spawns a `zCPFXController` and its always-on visual effect as its child.
/// The named trigger effect is toggled by triggers at runtime.
pub(crate) fn spawn_pfx_controller(
    commands: &mut Commands,
    asset_server: &AssetServer,
    vfs: &ZenginVfs,
    definitions: &ParticleDefinitions,
    cache: &mut ParticleEffectCache,
    effects: &mut Assets<EffectAsset>,
    spawn: &PfxControllerSpawn,
) -> Entity {
    let trigger = build_controller_effect(
        &spawn.effect,
        definitions,
        asset_server,
        vfs,
        cache,
        effects,
    );
    let visual = build_controller_effect(
        &spawn.visual,
        definitions,
        asset_server,
        vfs,
        cache,
        effects,
    );
    let transform = Transform::from_translation(spawn.position).with_rotation(spawn.rotation);
    let controller = commands
        .spawn((
            WorldEntityMarker,
            PfxController {
                name: spawn.name.clone(),
                effect: trigger,
                running: spawn.initially_running,
                kill_when_done: spawn.kill_when_done,
                remaining: 0.0,
                active: None,
            },
            Visibility::default(),
            transform,
        ))
        .id();
    if let Some(visual) = &visual {
        spawn_effect(commands, visual, transform, Some(controller));
    }
    controller
}

/// Builds one controller effect; an absent name (e.g. the `.PFX` placeholder
/// the base game stores for trigger-only controllers) yields `None` silently.
fn build_controller_effect(
    name: &str,
    definitions: &ParticleDefinitions,
    asset_server: &AssetServer,
    vfs: &ZenginVfs,
    cache: &mut ParticleEffectCache,
    effects: &mut Assets<EffectAsset>,
) -> Option<CachedEffect> {
    if normalize_effect_name(name).is_empty() {
        return None;
    }
    let built = cache.get_or_build(name, definitions, asset_server, vfs, effects);
    if built.is_none() {
        warn!("Particle effect({name}) not found");
    }
    built
}

#[derive(Component)]
pub(crate) struct PfxController {
    name: String,
    effect: Option<CachedEffect>,
    running: bool,
    kill_when_done: bool,
    remaining: f32,
    active: Option<Entity>,
}

/// Spawns one named particle effect at `transform`.
pub fn spawn_particle_effect(world: &mut World, name: &str, transform: Transform) {
    if DISABLE_PARTICLES {
        return;
    }
    let Some(mut cache) = world.remove_resource::<ParticleEffectCache>() else {
        return;
    };
    let Some(mut effect_assets) = world.remove_resource::<Assets<EffectAsset>>() else {
        world.insert_resource(cache);
        return;
    };

    let asset_server = world.resource::<AssetServer>().clone();
    let built = {
        let Some(definitions) = world.get_resource::<ParticleDefinitions>() else {
            world.insert_resource(cache);
            world.insert_resource(effect_assets);
            return;
        };
        let vfs = world.resource::<ZenginVfs>();
        cache.get_or_build(name, definitions, &asset_server, vfs, &mut effect_assets)
    };

    let Some(effect) = built else {
        warn!("Particle effect({name}) not found");
        world.insert_resource(cache);
        world.insert_resource(effect_assets);
        return;
    };
    let mut entity = world.spawn((
        WorldEntityMarker,
        ParticleEffect::new(effect.handle.clone()),
        Visibility::default(),
        transform,
    ));
    if !effect.images.is_empty() {
        entity.insert(EffectMaterial {
            images: effect.images.clone(),
        });
    }

    world.insert_resource(cache);
    world.insert_resource(effect_assets);
}

fn update_pfx_controllers(
    time: Res<Time>,
    mut triggers: MessageReader<VobTrigger>,
    mut untriggers: MessageReader<VobUntrigger>,
    mut commands: Commands,
    mut controllers: Query<(Entity, &mut PfxController)>,
) {
    let _perf = perf_debug!();
    let mut started = Vec::new();
    for event in triggers.read() {
        started.push(event.target.to_ascii_lowercase());
    }
    let mut stopped = Vec::new();
    for event in untriggers.read() {
        stopped.push(event.target.to_ascii_lowercase());
    }
    let dt = time.delta_secs();

    for (controller_entity, mut controller) in &mut controllers {
        let name = controller.name.to_ascii_lowercase();
        if started.contains(&name)
            && let Some(lifetime) = controller.effect.as_ref().map(|effect| effect.lifetime)
        {
            controller.running = true;
            controller.remaining = lifetime;
        }
        if stopped.contains(&name) {
            controller.running = false;
        }

        if controller.running
            && let Some(effect) = &controller.effect
        {
            if controller.active.is_none() {
                if DISABLE_PARTICLES {
                    continue;
                }
                let mut entity = commands.spawn((
                    WorldEntityMarker,
                    ParticleEffect::new(effect.handle.clone()),
                    Visibility::default(),
                    Transform::default(),
                    ChildOf(controller_entity),
                ));
                if !effect.images.is_empty() {
                    entity.insert(EffectMaterial {
                        images: effect.images.clone(),
                    });
                }
                controller.active = Some(entity.id());
            }
            if controller.kill_when_done {
                controller.remaining -= dt;
                if controller.remaining <= 0.0 {
                    controller.running = false;
                }
            }
        }

        if !controller.running
            && let Some(entity) = controller.active.take()
        {
            commands.entity(entity).try_despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_effect_name;

    #[test]
    fn effect_names_drop_the_pfx_suffix() {
        assert_eq!(normalize_effect_name("TORCH.pfx"), "TORCH");
        assert_eq!(normalize_effect_name("TORCH"), "TORCH");
        // The base game stores this placeholder for trigger-only controllers.
        assert_eq!(normalize_effect_name(".PFX"), "");
        assert_eq!(normalize_effect_name(""), "");
    }
}
