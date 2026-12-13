//! Particle effect definitions from the compiled `PARTICLEFX.DAT` script:
//! effect instance name mapped to its emitter configuration.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;

use ZenKitCAPI_sys::*;

use crate::conversions::{ZkStringToString, str_to_zk};
use crate::misc::{Vec2, Vec3};
use crate::vfs::Vfs;

/// One `C_PARTICLEFX` instance with the fields used for rendering.
#[derive(Debug, Clone)]
pub struct ParticleEffectDefinition {
    /// Texture name (`visName_S`).
    pub texture: String,
    /// Particles per second (`ppsValue`).
    pub pps: f32,
    /// Particle lifetime in milliseconds (`lspPartAvg`).
    pub lifespan_ms: f32,
    /// Lifetime deviation in milliseconds (`lspPartVar`).
    pub lifespan_var_ms: f32,
    /// Initial speed in game units per second (`velAvg`).
    pub velocity: f32,
    /// Speed deviation in game units per second (`velVar`).
    pub velocity_var: f32,
    /// Gravity in game units per second squared (`flyGravity_S`).
    pub gravity: Vec3,
    /// Emission shape name (`shpType_S`), e.g. `box` or `sphere`.
    pub shape: String,
    /// Emission volume size in game units (`shpDim_S`).
    pub shape_dim: Vec3,
    /// Emission volume offset in game units (`shpOffsetVec_S`).
    pub shape_offset: Vec3,
    /// Initial particle size in game units (`visSizeStart_S`).
    pub size_start: Vec2,
    /// Size multiplier at the end of the lifetime (`visSizeEndScale`).
    pub size_end_scale: f32,
    /// Start color channels in `0..=255` (`visTexColorStart_S`).
    pub color_start: Vec3,
    /// End color channels in `0..=255` (`visTexColorEnd_S`).
    pub color_end: Vec3,
    /// Start alpha in `0..=255` (`visAlphaStart`).
    pub alpha_start: f32,
    /// End alpha in `0..=255` (`visAlphaEnd`).
    pub alpha_end: f32,
    /// Texture animation rate in frames per second (`visTexAniFPS`).
    pub texture_anim_fps: f32,
    /// Alpha blending function name (`visAlphaFunc_S`), e.g. `ADD` or `BLEND`.
    pub alpha_func: String,
    /// Velocity direction mode (`dirMode_S`), `Dir` for a fixed cone.
    pub dir_mode: String,
    /// Head angle in degrees (`dirAngleHead`).
    pub dir_angle_head: f32,
    /// Head angle deviation in degrees (`dirAngleHeadVar`).
    pub dir_angle_head_var: f32,
    /// Elevation angle in degrees (`dirAngleElev`), `90` is straight up.
    pub dir_angle_elev: f32,
    /// Elevation angle deviation in degrees (`dirAngleElevVar`).
    pub dir_angle_elev_var: f32,
    /// Whether the sprite is a quad poly (`visTexIsQuadPoly`); non-quad-poly
    /// sprites use a larger expanded quad in the original engine.
    pub texture_is_quadpoly: bool,
    /// Whether the effect uses a particle-per-second spline (`ppsScaleKeys_S`).
    pub has_pps_spline: bool,
    /// PPS multiplier keys (`ppsScaleKeys_S`); empty when constant.
    pub pps_scale_keys: Vec<f32>,
    /// Keys-per-second playback of `pps_scale_keys` (`ppsFPS`).
    pub pps_fps: f32,
    pub pps_is_looping: bool,
    pub pps_is_smooth: bool,
    /// Emitter shape-scale keys (`shpScaleKeys_S`); empty when constant.
    pub shp_scale_keys: Vec<f32>,
    /// Keys-per-second playback of `shp_scale_keys` (`shpScaleFPS`).
    pub shp_scale_fps: f32,
    pub shp_scale_is_looping: bool,
    pub shp_scale_is_smooth: bool,
    /// Whether the emitter renders a mesh instead of sprites (`shpMesh_S`).
    pub has_mesh: bool,
    /// Whether the effect draws trails (`trlTexture_S`).
    pub has_trails: bool,
    /// Whether the effect draws marks (`mrkTexture_S`).
    pub has_marks: bool,
}

impl Default for ParticleEffectDefinition {
    fn default() -> Self {
        Self {
            texture: String::new(),
            pps: 0.0,
            lifespan_ms: 0.0,
            lifespan_var_ms: 0.0,
            velocity: 0.0,
            velocity_var: 0.0,
            gravity: Vec3::new(0.0, 0.0, 0.0),
            shape: String::new(),
            shape_dim: Vec3::new(0.0, 0.0, 0.0),
            shape_offset: Vec3::new(0.0, 0.0, 0.0),
            size_start: Vec2::new(0.0, 0.0),
            size_end_scale: 0.0,
            color_start: Vec3::new(0.0, 0.0, 0.0),
            color_end: Vec3::new(0.0, 0.0, 0.0),
            alpha_start: 0.0,
            alpha_end: 0.0,
            texture_anim_fps: 0.0,
            texture_is_quadpoly: false,
            alpha_func: String::new(),
            dir_mode: String::new(),
            dir_angle_head: 0.0,
            dir_angle_head_var: 0.0,
            dir_angle_elev: 0.0,
            dir_angle_elev_var: 0.0,
            has_pps_spline: false,
            pps_scale_keys: Vec::new(),
            pps_fps: 0.0,
            pps_is_looping: false,
            pps_is_smooth: false,
            shp_scale_keys: Vec::new(),
            shp_scale_fps: 0.0,
            shp_scale_is_looping: false,
            shp_scale_is_smooth: false,
            has_mesh: false,
            has_trails: false,
            has_marks: false,
        }
    }
}

pub struct ParticleDefinitions {
    effects: HashMap<String, ParticleEffectDefinition>,
}

impl ParticleDefinitions {
    pub fn load_path(path: &str) -> Option<Self> {
        let cstr = str_to_zk(path);
        let vm = unsafe { ZkDaedalusVm_loadPath(cstr.as_ptr(), 0) };
        Self::from_vm(vm)
    }

    pub fn load_vfs(vfs: &Vfs, name: &str) -> Option<Self> {
        let cstr = str_to_zk(name);
        let vm = unsafe { ZkDaedalusVm_loadVfs(vfs.get_raw(), cstr.as_ptr(), 0) };
        Self::from_vm(vm)
    }

    /// Effect definition by its instance name.
    pub fn get(&self, name: &str) -> Option<&ParticleEffectDefinition> {
        self.effects.get(name)
    }

    pub fn len(&self) -> usize {
        self.effects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    /// All loaded effect instance names.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.effects.keys().map(String::as_str)
    }

    fn from_vm(raw: *mut ZkDaedalusVm) -> Option<Self> {
        let vm = NonNull::new(raw)?;
        let effects = Self::read_effects(vm);
        unsafe { ZkDaedalusVm_del(vm.as_ptr()) };
        Some(Self { effects })
    }

    fn read_effects(vm: NonNull<ZkDaedalusVm>) -> HashMap<String, ParticleEffectDefinition> {
        // The C API exposes symbol access only on the script, and the VM
        // wrapper stores the (single, offset zero) script base as its first
        // member.
        let script = vm.as_ptr().cast::<ZkDaedalusScript>();
        let members = Members::lookup(script);

        let mut effects = HashMap::new();
        let mut ctx = CollectCtx {
            vm: vm.as_ptr(),
            members,
            effects: &mut effects,
        };
        let class_name = str_to_zk("C_PARTICLEFX");
        unsafe {
            ZkDaedalusScript_enumerateInstanceSymbols(
                script,
                class_name.as_ptr(),
                Some(collect_effect),
                std::ptr::from_mut(&mut ctx).cast::<c_void>(),
            );
        }
        effects
    }
}

struct Members {
    texture: Option<NonNull<ZkDaedalusSymbol>>,
    pps: Option<NonNull<ZkDaedalusSymbol>>,
    lifespan: Option<NonNull<ZkDaedalusSymbol>>,
    lifespan_var: Option<NonNull<ZkDaedalusSymbol>>,
    velocity: Option<NonNull<ZkDaedalusSymbol>>,
    velocity_var: Option<NonNull<ZkDaedalusSymbol>>,
    gravity: Option<NonNull<ZkDaedalusSymbol>>,
    shape: Option<NonNull<ZkDaedalusSymbol>>,
    shape_dim: Option<NonNull<ZkDaedalusSymbol>>,
    shape_offset: Option<NonNull<ZkDaedalusSymbol>>,
    size_start: Option<NonNull<ZkDaedalusSymbol>>,
    size_end_scale: Option<NonNull<ZkDaedalusSymbol>>,
    color_start: Option<NonNull<ZkDaedalusSymbol>>,
    color_end: Option<NonNull<ZkDaedalusSymbol>>,
    alpha_start: Option<NonNull<ZkDaedalusSymbol>>,
    alpha_end: Option<NonNull<ZkDaedalusSymbol>>,
    texture_anim_fps: Option<NonNull<ZkDaedalusSymbol>>,
    texture_is_quadpoly: Option<NonNull<ZkDaedalusSymbol>>,
    alpha_func: Option<NonNull<ZkDaedalusSymbol>>,
    dir_mode: Option<NonNull<ZkDaedalusSymbol>>,
    dir_angle_head: Option<NonNull<ZkDaedalusSymbol>>,
    dir_angle_head_var: Option<NonNull<ZkDaedalusSymbol>>,
    dir_angle_elev: Option<NonNull<ZkDaedalusSymbol>>,
    dir_angle_elev_var: Option<NonNull<ZkDaedalusSymbol>>,
    pps_spline: Option<NonNull<ZkDaedalusSymbol>>,
    pps_fps: Option<NonNull<ZkDaedalusSymbol>>,
    pps_is_looping: Option<NonNull<ZkDaedalusSymbol>>,
    pps_is_smooth: Option<NonNull<ZkDaedalusSymbol>>,
    shp_scale_keys: Option<NonNull<ZkDaedalusSymbol>>,
    shp_scale_fps: Option<NonNull<ZkDaedalusSymbol>>,
    shp_scale_is_looping: Option<NonNull<ZkDaedalusSymbol>>,
    shp_scale_is_smooth: Option<NonNull<ZkDaedalusSymbol>>,
    mesh: Option<NonNull<ZkDaedalusSymbol>>,
    trail_texture: Option<NonNull<ZkDaedalusSymbol>>,
    mark_texture: Option<NonNull<ZkDaedalusSymbol>>,
}

impl Members {
    fn lookup(script: *mut ZkDaedalusScript) -> Self {
        Self {
            texture: member(script, "C_PARTICLEFX.VISNAME_S"),
            pps: member(script, "C_PARTICLEFX.PPSVALUE"),
            lifespan: member(script, "C_PARTICLEFX.LSPPARTAVG"),
            lifespan_var: member(script, "C_PARTICLEFX.LSPPARTVAR"),
            velocity: member(script, "C_PARTICLEFX.VELAVG"),
            velocity_var: member(script, "C_PARTICLEFX.VELVAR"),
            gravity: member(script, "C_PARTICLEFX.FLYGRAVITY_S"),
            shape: member(script, "C_PARTICLEFX.SHPTYPE_S"),
            shape_dim: member(script, "C_PARTICLEFX.SHPDIM_S"),
            shape_offset: member(script, "C_PARTICLEFX.SHPOFFSETVEC_S"),
            size_start: member(script, "C_PARTICLEFX.VISSIZESTART_S"),
            size_end_scale: member(script, "C_PARTICLEFX.VISSIZEENDSCALE"),
            color_start: member(script, "C_PARTICLEFX.VISTEXCOLORSTART_S"),
            color_end: member(script, "C_PARTICLEFX.VISTEXCOLOREND_S"),
            alpha_start: member(script, "C_PARTICLEFX.VISALPHASTART"),
            alpha_end: member(script, "C_PARTICLEFX.VISALPHAEND"),
            texture_anim_fps: member(script, "C_PARTICLEFX.VISTEXANIFPS"),
            texture_is_quadpoly: member(script, "C_PARTICLEFX.VISTEXISQUADPOLY"),
            alpha_func: member(script, "C_PARTICLEFX.VISALPHAFUNC_S"),
            dir_mode: member(script, "C_PARTICLEFX.DIRMODE_S"),
            dir_angle_head: member(script, "C_PARTICLEFX.DIRANGLEHEAD"),
            dir_angle_head_var: member(script, "C_PARTICLEFX.DIRANGLEHEADVAR"),
            dir_angle_elev: member(script, "C_PARTICLEFX.DIRANGLEELEV"),
            dir_angle_elev_var: member(script, "C_PARTICLEFX.DIRANGLEELEVVAR"),
            pps_spline: member(script, "C_PARTICLEFX.PPSSCALEKEYS_S"),
            pps_fps: member(script, "C_PARTICLEFX.PPSFPS"),
            pps_is_looping: member(script, "C_PARTICLEFX.PPSISLOOPING"),
            pps_is_smooth: member(script, "C_PARTICLEFX.PPSISSMOOTH"),
            shp_scale_keys: member(script, "C_PARTICLEFX.SHPSCALEKEYS_S"),
            shp_scale_fps: member(script, "C_PARTICLEFX.SHPSCALEFPS"),
            shp_scale_is_looping: member(script, "C_PARTICLEFX.SHPSCALEISLOOPING"),
            shp_scale_is_smooth: member(script, "C_PARTICLEFX.SHPSCALEISSMOOTH"),
            mesh: member(script, "C_PARTICLEFX.SHPMESH_S"),
            trail_texture: member(script, "C_PARTICLEFX.TRLTEXTURE_S"),
            mark_texture: member(script, "C_PARTICLEFX.MRKTEXTURE_S"),
        }
    }

    fn read(&self, instance: *const ZkDaedalusInstance) -> ParticleEffectDefinition {
        unsafe {
            ParticleEffectDefinition {
                texture: string_of(self.texture, instance),
                pps: float_of(self.pps, instance),
                lifespan_ms: float_of(self.lifespan, instance),
                lifespan_var_ms: float_of(self.lifespan_var, instance),
                velocity: float_of(self.velocity, instance),
                velocity_var: float_of(self.velocity_var, instance),
                gravity: parse_vec3(&string_of(self.gravity, instance)),
                shape: string_of(self.shape, instance),
                shape_dim: parse_vec3(&string_of(self.shape_dim, instance)),
                shape_offset: parse_vec3(&string_of(self.shape_offset, instance)),
                size_start: parse_vec2(&string_of(self.size_start, instance)),
                size_end_scale: float_of(self.size_end_scale, instance),
                color_start: parse_color(&string_of(self.color_start, instance)),
                color_end: parse_color(&string_of(self.color_end, instance)),
                alpha_start: float_of(self.alpha_start, instance),
                alpha_end: float_of(self.alpha_end, instance),
                texture_anim_fps: float_of(self.texture_anim_fps, instance),
                texture_is_quadpoly: int_of(self.texture_is_quadpoly, instance) != 0,
                alpha_func: string_of(self.alpha_func, instance),
                dir_mode: string_of(self.dir_mode, instance),
                dir_angle_head: float_of(self.dir_angle_head, instance),
                dir_angle_head_var: float_of(self.dir_angle_head_var, instance),
                dir_angle_elev: float_of(self.dir_angle_elev, instance),
                dir_angle_elev_var: float_of(self.dir_angle_elev_var, instance),
                has_pps_spline: !is_blank(&string_of(self.pps_spline, instance)),
                pps_scale_keys: parse_all_floats(&string_of(self.pps_spline, instance)),
                pps_fps: float_of(self.pps_fps, instance),
                pps_is_looping: int_of(self.pps_is_looping, instance) != 0,
                pps_is_smooth: int_of(self.pps_is_smooth, instance) != 0,
                shp_scale_keys: parse_all_floats(&string_of(self.shp_scale_keys, instance)),
                shp_scale_fps: float_of(self.shp_scale_fps, instance),
                shp_scale_is_looping: int_of(self.shp_scale_is_looping, instance) != 0,
                shp_scale_is_smooth: int_of(self.shp_scale_is_smooth, instance) != 0,
                has_mesh: !is_blank(&string_of(self.mesh, instance)),
                has_trails: !is_blank(&string_of(self.trail_texture, instance)),
                has_marks: !is_blank(&string_of(self.mark_texture, instance)),
            }
        }
    }
}

fn member(script: *mut ZkDaedalusScript, name: &str) -> Option<NonNull<ZkDaedalusSymbol>> {
    let cname = str_to_zk(name);
    NonNull::new(unsafe { ZkDaedalusScript_getSymbolByName(script, cname.as_ptr()) })
}

unsafe fn float_of(
    member: Option<NonNull<ZkDaedalusSymbol>>,
    instance: *const ZkDaedalusInstance,
) -> f32 {
    match member {
        Some(member) => unsafe { ZkDaedalusSymbol_getFloat(member.as_ptr(), 0, instance) },
        None => 0.0,
    }
}

unsafe fn int_of(
    member: Option<NonNull<ZkDaedalusSymbol>>,
    instance: *const ZkDaedalusInstance,
) -> i32 {
    match member {
        Some(member) => unsafe { ZkDaedalusSymbol_getInt(member.as_ptr(), 0, instance) },
        None => 0,
    }
}

unsafe fn string_of(
    member: Option<NonNull<ZkDaedalusSymbol>>,
    instance: *const ZkDaedalusInstance,
) -> String {
    match member {
        Some(member) => {
            unsafe { ZkDaedalusSymbol_getString(member.as_ptr(), 0, instance) }.to_string()
        }
        None => String::new(),
    }
}

fn is_blank(source: &str) -> bool {
    source.is_empty() || source == "="
}

fn parse_all_floats(source: &str) -> Vec<f32> {
    if source == "=" || source.is_empty() {
        return Vec::new();
    }
    source
        .split_whitespace()
        .filter_map(|token| token.parse::<f32>().ok())
        .collect()
}

fn parse_floats(source: &str, count: usize) -> Vec<f32> {
    if source == "=" || source.is_empty() {
        return Vec::new();
    }
    source
        .split_whitespace()
        .filter_map(|token| token.parse::<f32>().ok())
        .take(count)
        .collect()
}

fn parse_color(source: &str) -> Vec3 {
    if is_blank(source) {
        Vec3::new(255.0, 255.0, 255.0)
    } else {
        parse_vec3(source)
    }
}

fn parse_vec3(source: &str) -> Vec3 {
    let values = parse_floats(source, 3);
    match values.as_slice() {
        [] => Vec3::new(0.0, 0.0, 0.0),
        [x] => Vec3::new(*x, *x, *x),
        [x, y] => Vec3::new(*x, *y, 0.0),
        [x, y, z, ..] => Vec3::new(*x, *y, *z),
    }
}

fn parse_vec2(source: &str) -> Vec2 {
    let values = parse_floats(source, 2);
    match values.as_slice() {
        [] => Vec2::new(0.0, 0.0),
        [x] => Vec2::new(*x, *x),
        [x, y, ..] => Vec2::new(*x, *y),
    }
}

struct CollectCtx<'a> {
    vm: *mut ZkDaedalusVm,
    members: Members,
    effects: &'a mut HashMap<String, ParticleEffectDefinition>,
}

unsafe extern "C" fn collect_effect(ctx: *mut c_void, symbol: *mut ZkDaedalusSymbol) -> ZkBool {
    let ctx = unsafe { &mut *ctx.cast::<CollectCtx<'_>>() };
    let Some(symbol) = NonNull::new(symbol) else {
        return 0;
    };

    let instance = unsafe {
        ZkDaedalusVm_initInstance(
            ctx.vm,
            symbol.as_ptr(),
            ZkDaedalusInstanceType::ParticleEffect,
        )
    };
    let Some(instance) = NonNull::new(instance) else {
        return 0;
    };

    let name = unsafe { ZkDaedalusSymbol_getName(symbol.as_ptr()) }.to_string();
    let definition = ctx.members.read(instance.as_ptr());
    unsafe { ZkDaedalusInstance_release(instance.as_ptr()) };

    ctx.effects.insert(name, definition);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vectors_and_defaults() {
        assert_eq!(parse_vec3("1 2 3"), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(parse_vec3("5"), Vec3::new(5.0, 5.0, 5.0));
        assert_eq!(parse_vec3("1 2"), Vec3::new(1.0, 2.0, 0.0));
        assert_eq!(parse_vec3("="), Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(parse_vec2("4 6"), Vec2::new(4.0, 6.0));
    }
}
