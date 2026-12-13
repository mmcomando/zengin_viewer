use crate::conversions::*;
use crate::misc::Mat3;
use crate::misc::Vec3;
use crate::misc::*;
use crate::stream::Read;
use ZenKitCAPI_sys::*;
use std::marker::PhantomData;
use std::ptr::NonNull;

pub struct VirtualObject<'a> {
    ptr: NonNull<ZkVirtualObject>,
    _marker: PhantomData<&'a ZkVirtualObject>,
    owned: bool,
}

impl VirtualObject<'_> {
    pub unsafe fn from_raw_ptr(ptr: *mut ZkVirtualObject, owned: bool) -> Option<Self> {
        NonNull::new(ptr).map(|ptr| Self {
            ptr,
            owned,
            _marker: PhantomData,
        })
    }

    pub fn load(reader: &Read, version: GameVersion) -> Option<Self> {
        unsafe {
            let ptr = ZkVirtualObject_load(reader.as_raw(), version);
            return Self::from_raw_ptr(ptr, false);
        };
    }

    pub fn load_path(path: &str, version: GameVersion) -> Option<Self> {
        let cstr = str_to_zk(path);
        unsafe {
            let ptr = ZkVirtualObject_loadPath(cstr.as_ptr(), version);
            return Self::from_raw_ptr(ptr, false);
        };
    }

    pub fn show_visual(&self) -> bool {
        unsafe { ZkVirtualObject_getShowVisual(self.ptr.as_ptr()).to_bool() }
    }
    pub fn cd_static(&self) -> bool {
        unsafe { ZkVirtualObject_getCdStatic(self.ptr.as_ptr()).to_bool() }
    }
    pub fn cd_dynamic(&self) -> bool {
        unsafe { ZkVirtualObject_getCdDynamic(self.ptr.as_ptr()).to_bool() }
    }
    pub fn vob_static(&self) -> bool {
        unsafe { ZkVirtualObject_getVobStatic(self.ptr.as_ptr()).to_bool() }
    }
    pub fn physics_enabled(&self) -> bool {
        unsafe { ZkVirtualObject_getPhysicsEnabled(self.ptr.as_ptr()).to_bool() }
    }
    pub fn ambient(&self) -> bool {
        unsafe { ZkVirtualObject_getAmbient(self.ptr.as_ptr()).to_bool() }
    }

    pub fn anim_strength(&self) -> f32 {
        unsafe { ZkVirtualObject_getAnimStrength(self.ptr.as_ptr()) }
    }
    pub fn far_clip_scale(&self) -> f32 {
        unsafe { ZkVirtualObject_getFarClipScale(self.ptr.as_ptr()) }
    }
    pub fn next_on_timer(&self) -> f32 {
        unsafe { ZkVirtualObject_getNextOnTimer(self.ptr.as_ptr()) }
    }

    pub fn preset_name(&self) -> String {
        unsafe { ZkVirtualObject_getPresetName(self.ptr.as_ptr()).to_string() }
    }
    pub fn name(&self) -> String {
        unsafe { ZkVirtualObject_getName(self.ptr.as_ptr()).to_string() }
    }

    pub fn get_type(&self) -> VobType {
        unsafe { ZkVirtualObject_getType(self.ptr.as_ptr()) }
    }
    pub fn id(&self) -> u32 {
        unsafe { ZkVirtualObject_getId(self.ptr.as_ptr()) }
    }

    pub fn bbox(&self) -> AxisAlignedBoundingBox {
        unsafe { ZkVirtualObject_getBbox(self.ptr.as_ptr()).to_own() }
    }
    pub fn position(&self) -> Vec3 {
        unsafe { ZkVirtualObject_getPosition(self.ptr.as_ptr()).to_own() }
    }
    pub fn rotation(&self) -> Mat3 {
        unsafe { ZkVirtualObject_getRotation(self.ptr.as_ptr()).to_own() }
    }

    /// Comma separated `itemInstance[:count]` tokens of an `oCMobContainer`.
    pub fn container_contents(&self) -> String {
        unsafe { ZkContainer_getContents(self.ptr.as_ptr().cast()).to_string() }
    }

    pub fn container_locked(&self) -> bool {
        unsafe { ZkContainer_getIsLocked(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Script instance name of the item which unlocks an `oCMobContainer`.
    pub fn container_key(&self) -> String {
        unsafe { ZkContainer_getKey(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Lockpick combination of an `oCMobContainer`, `R`/`L` per step, empty
    /// when the lock cannot be picked.
    pub fn container_pick_string(&self) -> String {
        unsafe { ZkContainer_getPickString(self.ptr.as_ptr().cast()).to_string() }
    }

    /// In-game focus name of an `oCMOB` object.
    pub fn movable_name(&self) -> String {
        unsafe { ZkMovableObject_getName(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Number of interaction states of an `oCMobInter` (`stateNum`).
    pub fn interactive_state(&self) -> i32 {
        unsafe { ZkInteractiveObject_getState(self.ptr.as_ptr().cast()) }
    }

    /// Script name of the vob notified when an `oCMobInter` is used.
    pub fn interactive_target(&self) -> String {
        unsafe { ZkInteractiveObject_getTarget(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Script item instance the user must carry to interact with an `oCMobInter`.
    pub fn interactive_use_with_item(&self) -> String {
        unsafe { ZkInteractiveObject_getItem(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Script condition function gating interaction with an `oCMobInter`.
    pub fn interactive_condition_function(&self) -> String {
        unsafe { ZkInteractiveObject_getConditionFunction(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Script function called when an `oCMobInter` changes state.
    pub fn interactive_on_state_change_function(&self) -> String {
        unsafe {
            ZkInteractiveObject_getOnStateChangeFunction(self.ptr.as_ptr().cast()).to_string()
        }
    }

    /// Whether an `oCMobInter` sends its trigger event on every interaction.
    pub fn interactive_rewind(&self) -> bool {
        unsafe { ZkInteractiveObject_getRewind(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Movement behaviour of a `zCMover`.
    pub fn mover_behavior(&self) -> MoverBehavior {
        unsafe { ZkMover_getBehavior(self.ptr.as_ptr().cast()) }
    }

    /// Absolute poses the mover travels between, keyframe 0 first.
    pub fn mover_keyframes(&self) -> Vec<MoverKeyframe> {
        unsafe {
            let ptr = self.ptr.as_ptr().cast();
            let count = ZkMover_getKeyframeCount(ptr);
            (0..count)
                .map(|i| {
                    let sample = ZkMover_getKeyframe(ptr, i);
                    MoverKeyframe {
                        position: sample.position.to_own(),
                        rotation: sample.rotation.to_own(),
                    }
                })
                .collect()
        }
    }

    /// Movement speed in the archive's units per millisecond.
    pub fn mover_speed(&self) -> f32 {
        unsafe { ZkMover_getSpeed(self.ptr.as_ptr().cast()) }
    }

    pub fn mover_locked(&self) -> bool {
        unsafe { ZkMover_getIsLocked(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether a `zCMover` orients itself along its movement direction.
    pub fn mover_auto_rotate(&self) -> bool {
        unsafe { ZkMover_getAutoRotate(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether the mover starts enabled (`zCTrigger.flags.startEnabled`).
    pub fn trigger_start_enabled(&self) -> bool {
        unsafe { ZkTrigger_getStartEnabled(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Name of the vob a trigger notifies when it fires.
    pub fn trigger_target(&self) -> String {
        unsafe { ZkTrigger_getTarget(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Whether the trigger also emits an untrigger event.
    pub fn trigger_send_untrigger(&self) -> bool {
        unsafe { ZkTrigger_getSendUntrigger(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether the trigger reacts to events sent to it by name.
    pub fn trigger_react_to_on_trigger(&self) -> bool {
        unsafe { ZkTrigger_getReactToOnTrigger(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether the trigger reacts to an npc/player entering its area.
    pub fn trigger_react_to_on_touch(&self) -> bool {
        unsafe { ZkTrigger_getReactToOnTouch(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether the trigger reacts to a projectile entering its area.
    pub fn trigger_respond_to_object(&self) -> bool {
        unsafe { ZkTrigger_getRespondToObject(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether the trigger reacts to the player inside its area.
    pub fn trigger_respond_to_pc(&self) -> bool {
        unsafe { ZkTrigger_getRespondToPC(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether the trigger reacts to an npc inside its area.
    pub fn trigger_respond_to_npc(&self) -> bool {
        unsafe { ZkTrigger_getRespondToNPC(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// How many times the trigger can fire, `-1` for unlimited.
    pub fn trigger_max_activation_count(&self) -> i32 {
        unsafe { ZkTrigger_getMaxActivationCount(self.ptr.as_ptr().cast()) }
    }

    /// Name of a single emitter vob the trigger additionally matches.
    pub fn trigger_vob_target(&self) -> String {
        unsafe { ZkTrigger_getVobTarget(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Name of the vob a `zCTriggerWorldStart` notifies on world start.
    pub fn world_start_target(&self) -> String {
        unsafe { ZkTriggerWorldStart_getTarget(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Whether a `zCTriggerWorldStart` fires only the first time the world loads.
    pub fn world_start_fire_once(&self) -> bool {
        unsafe { ZkTriggerWorldStart_getFireOnce(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// World path a `oCTriggerChangeLevel` switches to.
    pub fn change_level_name(&self) -> String {
        unsafe { ZkTriggerChangeLevel_getLevelName(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Vob name the player is placed at after a level change.
    pub fn change_level_start_vob(&self) -> String {
        unsafe { ZkTriggerChangeLevel_getStartVob(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Targets of a `zCTriggerList`: vob name and delay in seconds.
    pub fn trigger_list_targets(&self) -> Vec<(String, f32)> {
        unsafe {
            let ptr = self.ptr.as_ptr().cast();
            let count = ZkTriggerList_getTargetCount(ptr);
            (0..count)
                .map(|i| {
                    let target = ZkTriggerList_getTarget(ptr, i);
                    (
                        ZkTriggerListTarget_getName(target).to_string(),
                        ZkTriggerListTarget_getDelaySeconds(target),
                    )
                })
                .collect()
        }
    }

    /// `zCTriggerList` batch process mode.
    pub fn trigger_list_mode(&self) -> TriggerBatchMode {
        unsafe { ZkTriggerList_getMode(self.ptr.as_ptr().cast()) }
    }

    /// Seconds before a fired trigger can fire again.
    pub fn trigger_retrigger_delay(&self) -> f32 {
        unsafe { ZkTrigger_getRetriggerDelaySeconds(self.ptr.as_ptr().cast()) }
    }

    /// Seconds between a trigger event and the action it performs.
    pub fn trigger_fire_delay(&self) -> f32 {
        unsafe { ZkTrigger_getFireDelaySeconds(self.ptr.as_ptr().cast()) }
    }

    /// Daedalus function an `oCTriggerScript` calls when triggered.
    pub fn trigger_script_function(&self) -> String {
        unsafe { ZkTriggerScript_getFunction(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Name of the vob a `zCTriggerUntouch` notifies when the player leaves.
    pub fn trigger_untouch_target(&self) -> String {
        unsafe { ZkTriggerUntouch_getTarget(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Effect name a `zCPFXController` starts and stops.
    pub fn pfx_controller_effect(&self) -> String {
        unsafe { ZkParticleEffectController_getEffectName(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Whether a `zCPFXController` starts its effect when the level loads.
    pub fn pfx_controller_initially_running(&self) -> bool {
        unsafe {
            ZkParticleEffectController_getInitiallyRunning(self.ptr.as_ptr().cast()).to_bool()
        }
    }

    /// Whether a `zCPFXController` stops its effect after it runs once.
    pub fn pfx_controller_kill_when_done(&self) -> bool {
        unsafe { ZkParticleEffectController_getKillWhenDone(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Name of the vob a `zCMessageFilter` forwards transformed events to.
    pub fn message_filter_target(&self) -> String {
        unsafe { ZkMessageFilter_getTarget(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Action a `zCMessageFilter` performs on an incoming trigger event.
    pub fn message_filter_on_trigger(&self) -> MessageFilterAction {
        unsafe { ZkMessageFilter_getOnTrigger(self.ptr.as_ptr().cast()) }
    }

    /// Action a `zCMessageFilter` performs on an incoming untrigger event.
    pub fn message_filter_on_untrigger(&self) -> MessageFilterAction {
        unsafe { ZkMessageFilter_getOnUntrigger(self.ptr.as_ptr().cast()) }
    }

    /// Name of the vob a `zCCodeMaster` notifies after all slaves activated.
    pub fn code_master_target(&self) -> String {
        unsafe { ZkCodeMaster_getTarget(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Name of the vob a `zCCodeMaster` notifies when its sequence fails.
    pub fn code_master_failure_target(&self) -> String {
        unsafe { ZkCodeMaster_getFailureTarget(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Whether a `zCCodeMaster` requires its slaves to activate in order.
    pub fn code_master_ordered(&self) -> bool {
        unsafe { ZkCodeMaster_getOrdered(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether an out-of-order activation fails a `zCCodeMaster` immediately.
    pub fn code_master_first_false_is_failure(&self) -> bool {
        unsafe { ZkCodeMaster_getFirstFalseIsFailure(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether an untrigger from a slave cancels its activation.
    pub fn code_master_untriggered_cancels(&self) -> bool {
        unsafe { ZkCodeMaster_getUntriggeredCancels(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Slave vob names a `zCCodeMaster` waits for.
    pub fn code_master_slaves(&self) -> Vec<String> {
        unsafe {
            let ptr = self.ptr.as_ptr().cast();
            let count = ZkCodeMaster_getSlaveCount(ptr);
            (0..count)
                .map(|i| ZkCodeMaster_getSlave(ptr, i).to_string())
                .collect()
        }
    }

    /// SFX.DAT instance name of a `zCVobSound`.
    pub fn sound_name(&self) -> String {
        unsafe { ZkSound_getSoundName(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Playback volume in percent (`0-100`).
    pub fn sound_volume(&self) -> f32 {
        unsafe { ZkSound_getVolume(self.ptr.as_ptr().cast()) }
    }

    /// How the sound is repeated while the player is in range.
    pub fn sound_mode(&self) -> SoundMode {
        unsafe { ZkSound_getMode(self.ptr.as_ptr().cast()) }
    }

    /// Average delay between random repetitions in seconds.
    pub fn sound_random_delay(&self) -> f32 {
        unsafe { ZkSound_getRandomDelay(self.ptr.as_ptr().cast()) }
    }

    /// Maximum deviation of the random delay between repetitions in seconds.
    pub fn sound_random_delay_var(&self) -> f32 {
        unsafe { ZkSound_getRandomDelayVar(self.ptr.as_ptr().cast()) }
    }

    /// Whether the sound starts when the world loads.
    pub fn sound_initially_playing(&self) -> bool {
        unsafe { ZkSound_getInitiallyPlaying(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether the sound is an omnidirectional ambient sound.
    pub fn sound_ambient3d(&self) -> bool {
        unsafe { ZkSound_getAmbient3d(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether the sound is dampened without a direct path to the listener.
    pub fn sound_obstruction(&self) -> bool {
        unsafe { ZkSound_getObstruction(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Cone angle in degrees in front of the vob where the sound is heard, `0`
    /// disables the cone.
    pub fn sound_cone_angle(&self) -> f32 {
        unsafe { ZkSound_getConeAngle(self.ptr.as_ptr().cast()) }
    }

    /// Radius in game units the sound can be heard.
    pub fn sound_radius(&self) -> f32 {
        unsafe { ZkSound_getRadius(self.ptr.as_ptr().cast()) }
    }

    /// Volume shape used to decide when the sound is heard.
    pub fn sound_volume_type(&self) -> SoundTriggerVolumeType {
        unsafe { ZkSound_getVolumeType(self.ptr.as_ptr().cast()) }
    }

    /// Hour a `zCVobSoundDaytime` starts playing.
    pub fn sound_daytime_start(&self) -> f32 {
        unsafe { ZkSoundDaytime_getStartTime(self.ptr.as_ptr().cast()) }
    }

    /// Hour a `zCVobSoundDaytime` stops playing.
    pub fn sound_daytime_end(&self) -> f32 {
        unsafe { ZkSoundDaytime_getEndTime(self.ptr.as_ptr().cast()) }
    }

    /// SFX.DAT instance name played outside the daytime window.
    pub fn sound_daytime_name(&self) -> String {
        unsafe { ZkSoundDaytime_getSoundNameDaytime(self.ptr.as_ptr().cast()).to_string() }
    }

    /// Damage applied by an `oCTouchDamage` per hit.
    /// Size of a `zCDecal` quad in game units.
    pub fn decal_dimension(&self) -> Vec2 {
        unsafe { ZkVisualDecal_getDimension(self.ptr.as_ptr().cast()).to_own() }
    }

    /// Whether both faces of a `zCDecal` quad are drawn.
    pub fn decal_two_sided(&self) -> bool {
        unsafe { ZkVisualDecal_getTwoSided(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Alpha blending function of a `zCDecal`.
    pub fn decal_alpha_func(&self) -> AlphaFunction {
        unsafe { ZkVisualDecal_getAlphaFunc(self.ptr.as_ptr().cast()) }
    }

    /// Texture animation rate of a `zCDecal` in frames per second, `0` when
    /// static.
    pub fn decal_texture_anim_fps(&self) -> f32 {
        unsafe { ZkVisualDecal_getTextureAnimFps(self.ptr.as_ptr().cast()) }
    }

    /// Alpha multiplier of a `zCDecal` in `0..=255`.
    pub fn decal_alpha_weight(&self) -> u8 {
        unsafe { ZkVisualDecal_getAlphaWeight(self.ptr.as_ptr().cast()) }
    }

    /// Damage applied by an `oCTouchDamage` per hit.
    pub fn touch_damage(&self) -> f32 {
        unsafe { ZkTouchDamage_getDamage(self.ptr.as_ptr().cast()) }
    }

    /// Seconds between repeated `oCTouchDamage` hits while a subject stays inside.
    pub fn touch_damage_repeat_delay(&self) -> f32 {
        unsafe { ZkTouchDamage_getRepeatDelaySeconds(self.ptr.as_ptr().cast()) }
    }

    /// Whether an `oCTouchDamage` stops the subject from passing through.
    pub fn touch_damage_is_barrier(&self) -> bool {
        unsafe { ZkTouchDamage_getIsBarrier(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Radius in game units an `zCEarthquake` shakes.
    pub fn earthquake_radius(&self) -> f32 {
        unsafe { ZkEarthquake_getRadius(self.ptr.as_ptr().cast()) }
    }

    /// Duration in seconds of an `zCEarthquake`.
    pub fn earthquake_duration(&self) -> f32 {
        unsafe { ZkEarthquake_getDuration(self.ptr.as_ptr().cast()) }
    }

    /// Shake amplitude in game units of an `zCEarthquake`.
    pub fn earthquake_amplitude(&self) -> Vec3 {
        unsafe { ZkEarthquake_getAmplitude(self.ptr.as_ptr().cast()).to_own() }
    }

    /// Distance in game units where a `zCZoneZFog` reaches full density.
    pub fn zone_fog_range_center(&self) -> f32 {
        unsafe { ZkZoneFog_getRangeCenter(self.ptr.as_ptr().cast()) }
    }

    /// Inner range of a `zCZoneZFog` as a fraction of the range center.
    pub fn zone_fog_inner_range_percentage(&self) -> f32 {
        unsafe { ZkZoneFog_getInnerRangePercentage(self.ptr.as_ptr().cast()) }
    }

    /// RGBA color of a `zCZoneZFog`.
    pub fn zone_fog_color(&self) -> U8Vec4 {
        unsafe { ZkZoneFog_getColor(self.ptr.as_ptr().cast()).to_own() }
    }

    /// Whether a `zCZoneZFog` fades the sky into its color.
    pub fn zone_fog_fade_out_sky(&self) -> bool {
        unsafe { ZkZoneFog_getFadeOutSky(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Whether a `zCZoneZFog` replaces the scene fog color instead of blending.
    pub fn zone_fog_override_color(&self) -> bool {
        unsafe { ZkZoneFog_getOverrideColor(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Far plane distance in game units of a `zCZoneVobFarPlane`.
    pub fn zone_far_plane(&self) -> f32 {
        unsafe { ZkZoneFarPlane_getVobFarPlaneZ(self.ptr.as_ptr().cast()) }
    }

    /// Inner range of a `zCZoneVobFarPlane` as a fraction of the far plane.
    pub fn zone_far_plane_inner_range_percentage(&self) -> f32 {
        unsafe { ZkZoneFarPlane_getInnerRangePercentage(self.ptr.as_ptr().cast()) }
    }

    pub fn visual(&self) -> Visual<'_> {
        unsafe {
            let ptr = ZkVirtualObject_getVisual(self.ptr.as_ptr());
            return Visual::from_raw_ptr(ptr, false).unwrap();
        }
    }

    pub fn child_count(&self) -> u64 {
        unsafe { ZkVirtualObject_getChildCount(self.ptr.as_ptr()) }
    }

    pub fn child(&self, index: u64) -> VirtualObject<'_> {
        unsafe {
            let ptr = ZkVirtualObject_getChild(self.ptr.as_ptr(), index);
            return VirtualObject::from_raw_ptr(ptr.cast(), false).unwrap();
        }
    }

    pub fn children(&self) -> Vec<VirtualObject<'_>> {
        let count = self.child_count();
        (0..count).map(|i| self.child(i)).collect()
    }
}

impl Drop for VirtualObject<'_> {
    fn drop(&mut self) {
        if self.owned {
            unsafe { ZkVirtualObject_del(self.ptr.as_ptr()) };
        }
    }
}

// pub fn ZkVirtualObject_getSpriteCameraFacingMode(
// pub fn ZkVirtualObject_getDynamicShadows(slf: *const ZkVirtualObject) -> ZkShadowType;
// pub fn ZkVirtualObject_getAnimMode(slf: *const ZkVirtualObject) -> ZkAnimationType;
// pub fn ZkVirtualObject_getBias(slf: *const ZkVirtualObject) -> i32;

// pub fn ZkVirtualObject_getSleepMode(slf: *const ZkVirtualObject) -> ZkByte;

// pub fn ZkVirtualObject_getAi(slf: *const ZkVirtualObject) -> *mut ZkAi;
// pub fn ZkVirtualObject_getEventManager(slf: *const ZkVirtualObject) -> *mut ZkEventManager;
//
//
//
// pub fn ZkVirtualObject_new(type_: ZkVobType) -> *mut ZkVirtualObject;
// pub fn ZkVirtualObject_setBbox(slf: *mut ZkVirtualObject, bbox: ZkAxisAlignedBoundingBox);
// pub fn ZkVirtualObject_setPosition(slf: *mut ZkVirtualObject, position: ZkVec3f);
// pub fn ZkVirtualObject_setRotation(slf: *mut ZkVirtualObject, rotation: ZkMat3x3);
// pub fn ZkVirtualObject_setShowVisual(slf: *mut ZkVirtualObject, showVisual: ZkBool);
// pub fn ZkVirtualObject_setSpriteCameraFacingMode(
// pub fn ZkVirtualObject_setCdStatic(slf: *mut ZkVirtualObject, cdStatic: ZkBool);
// pub fn ZkVirtualObject_setCdDynamic(slf: *mut ZkVirtualObject, cdDynamic: ZkBool);
// pub fn ZkVirtualObject_setVobStatic(slf: *mut ZkVirtualObject, vobStatic: ZkBool);
// pub fn ZkVirtualObject_setDynamicShadows(
// pub fn ZkVirtualObject_setPhysicsEnabled(slf: *mut ZkVirtualObject, physicsEnabled: ZkBool);
// pub fn ZkVirtualObject_setAnimMode(slf: *mut ZkVirtualObject, animMode: ZkAnimationType);
// pub fn ZkVirtualObject_setBias(slf: *mut ZkVirtualObject, bias: i32);
// pub fn ZkVirtualObject_setAmbient(slf: *mut ZkVirtualObject, ambient: ZkBool);
// pub fn ZkVirtualObject_setAnimStrength(slf: *mut ZkVirtualObject, animStrength: f32);
// pub fn ZkVirtualObject_setFarClipScale(slf: *mut ZkVirtualObject, farClipScale: f32);
// pub fn ZkVirtualObject_setPresetName(slf: *mut ZkVirtualObject, presetName: ZkString);
// pub fn ZkVirtualObject_setName(slf: *mut ZkVirtualObject, name: ZkString);
// pub fn ZkVirtualObject_setVisual(slf: *mut ZkVirtualObject, visual: *mut ZkVisual);
// pub fn ZkVirtualObject_setSleepMode(slf: *mut ZkVirtualObject, sleepMode: ZkByte);
// pub fn ZkVirtualObject_setNextOnTimer(slf: *mut ZkVirtualObject, nextOnTimer: f32);
// pub fn ZkVirtualObject_setAi(slf: *mut ZkVirtualObject, ai: *mut ZkAi);
// pub fn ZkVirtualObject_setEventManager(slf: *mut ZkVirtualObject, em: *mut ZkEventManager);
// pub fn ZkVirtualObject_addChild(slf: *mut ZkVirtualObject, object: *mut ZkVirtualObject);
// pub fn ZkVirtualObject_removeChild(slf: *mut ZkVirtualObject, i: ZkSize);
// pub fn ZkVirtualObject_removeChildren(

pub struct Visual<'a> {
    ptr: NonNull<ZkVisual>,
    _marker: PhantomData<&'a ZkVisual>,
    _owned: bool,
}

impl Visual<'_> {
    pub unsafe fn from_raw_ptr(ptr: *mut ZkVisual, owned: bool) -> Option<Self> {
        NonNull::new(ptr).map(|ptr| Self {
            ptr,
            _owned: owned,
            _marker: PhantomData,
        })
    }

    pub fn name(&self) -> String {
        unsafe { ZkVisual_getName(self.ptr.as_ptr()).to_string() }
    }
    pub fn get_type(&self) -> VisualType {
        unsafe { ZkVisual_getType(self.ptr.as_ptr()) }
    }

    /// Size of a `zCDecal` quad in game units.
    pub fn decal_dimension(&self) -> Vec2 {
        unsafe { ZkVisualDecal_getDimension(self.ptr.as_ptr().cast()).to_own() }
    }

    /// Whether both faces of a `zCDecal` quad are drawn.
    pub fn decal_two_sided(&self) -> bool {
        unsafe { ZkVisualDecal_getTwoSided(self.ptr.as_ptr().cast()).to_bool() }
    }

    /// Alpha blending function of a `zCDecal`.
    pub fn decal_alpha_func(&self) -> AlphaFunction {
        unsafe { ZkVisualDecal_getAlphaFunc(self.ptr.as_ptr().cast()) }
    }

    /// Texture animation rate of a `zCDecal` in frames per second, `0` when
    /// static.
    pub fn decal_texture_anim_fps(&self) -> f32 {
        unsafe { ZkVisualDecal_getTextureAnimFps(self.ptr.as_ptr().cast()) }
    }

    /// Alpha multiplier of a `zCDecal` in `0..=255`.
    pub fn decal_alpha_weight(&self) -> u8 {
        unsafe { ZkVisualDecal_getAlphaWeight(self.ptr.as_ptr().cast()) }
    }
}

// ZKC_API ZkVisual* ZkVisual_new(ZkVisualType type);
// ZKC_API void ZkVisual_del(ZkVisual* slf);
// ZKC_API void ZkVisual_setName(ZkVisual* slf, ZkString name);

pub struct Npc<'a> {
    ptr: NonNull<ZkNpc>,
    _marker: PhantomData<&'a ZkNpc>,
    _owned: bool,
}

impl Npc<'_> {
    pub unsafe fn from_raw_ptr(ptr: *mut ZkNpc, owned: bool) -> Option<Self> {
        NonNull::new(ptr).map(|ptr| Self {
            ptr,
            _owned: owned,
            _marker: PhantomData,
        })
    }

    pub fn npc_instance(&self) -> String {
        unsafe { ZkNpc_getNpcInstance(self.ptr.as_ptr()).to_string() }
    }
    pub fn start_ai_state(&self) -> String {
        unsafe { ZkNpc_getStartAiState(self.ptr.as_ptr()).to_string() }
    }
    pub fn script_waypoint(&self) -> String {
        unsafe { ZkNpc_getScriptWaypoint(self.ptr.as_ptr()).to_string() }
    }
    pub fn current_state_name(&self) -> String {
        unsafe { ZkNpc_getCurrentStateName(self.ptr.as_ptr()).to_string() }
    }
    pub fn next_state_name(&self) -> String {
        unsafe { ZkNpc_getNextStateName(self.ptr.as_ptr()).to_string() }
    }
    pub fn current_routine(&self) -> String {
        unsafe { ZkNpc_getCurrentRoutine(self.ptr.as_ptr()).to_string() }
    }
    pub fn overlay(&self, index: u64) -> String {
        unsafe { ZkNpc_getOverlay(self.ptr.as_ptr(), index).to_string() }
    }
    pub fn packed(&self, index: u64) -> String {
        unsafe { ZkNpc_getPacked(self.ptr.as_ptr(), index).to_string() }
    }

    pub fn wounded(&self) -> bool {
        unsafe { ZkNpc_getWounded(self.ptr.as_ptr()).to_bool() }
    }
    pub fn mad(&self) -> bool {
        unsafe { ZkNpc_getMad(self.ptr.as_ptr()).to_bool() }
    }
    pub fn player(&self) -> bool {
        unsafe { ZkNpc_getPlayer(self.ptr.as_ptr()).to_bool() }
    }
    pub fn move_lock(&self) -> bool {
        unsafe { ZkNpc_getMoveLock(self.ptr.as_ptr()).to_bool() }
    }
    pub fn current_state_valid(&self) -> bool {
        unsafe { ZkNpc_getCurrentStateValid(self.ptr.as_ptr()).to_bool() }
    }
    pub fn current_state_is_routine(&self) -> bool {
        unsafe { ZkNpc_getCurrentStateIsRoutine(self.ptr.as_ptr()).to_bool() }
    }
    pub fn next_state_valid(&self) -> bool {
        unsafe { ZkNpc_getNextStateValid(self.ptr.as_ptr()).to_bool() }
    }
    pub fn next_state_is_routine(&self) -> bool {
        unsafe { ZkNpc_getNextStateIsRoutine(self.ptr.as_ptr()).to_bool() }
    }
    pub fn has_routine(&self) -> bool {
        unsafe { ZkNpc_getHasRoutine(self.ptr.as_ptr()).to_bool() }
    }
    pub fn routine_changed(&self) -> bool {
        unsafe { ZkNpc_getRoutineChanged(self.ptr.as_ptr()).to_bool() }
    }
    pub fn routine_overlay(&self) -> bool {
        unsafe { ZkNpc_getRoutineOverlay(self.ptr.as_ptr()).to_bool() }
    }

    pub fn weaponmode_routine(&self) -> bool {
        unsafe { ZkNpc_getWeaponmodeRoutine(self.ptr.as_ptr()).to_bool() }
    }
    pub fn start_new_routine(&self) -> bool {
        unsafe { ZkNpc_getStartNewRoutine(self.ptr.as_ptr()).to_bool() }
    }
    pub fn respawn(&self) -> bool {
        unsafe { ZkNpc_getRespawn(self.ptr.as_ptr()).to_bool() }
    }

    pub fn model_scale(&self) -> Vec3 {
        unsafe { ZkNpc_getModelScale(self.ptr.as_ptr()).to_own() }
    }
    pub fn ai_state_pos(&self) -> Vec3 {
        unsafe { ZkNpc_getAiStatePos(self.ptr.as_ptr()).to_own() }
    }
}

// pub fn ZkNpc_getFlags(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getGuild(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getGuildTrue(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getLevel(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getXp(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getXpNextLevel(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getLp(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getFightTactic(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getFightMode(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getMadTime(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getAttitude(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getAttitudeTemp(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getNameNr(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getCurrentStateIndex(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getNextStateIndex(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getLastAiState(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getRoutineOverlayCount(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getWalkmodeRoutine(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getAiStateDriven(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getRespawnTime(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getBsInterruptableOverride(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getNpcType(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getSpellMana(slf: *const ZkNpc) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getProtection(slf: *const ZkNpc, i: ZkSize) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getAttribute(slf: *const ZkNpc, i: ZkSize) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getHitChance(slf: *const ZkNpc, i: ZkSize) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getMission(slf: *const ZkNpc, i: ZkSize) -> ::std::os::raw::c_int;
// pub fn ZkNpc_getAiVars(slf: *const ZkNpc, len: *mut ZkSize) -> *const ::std::os::raw::c_int;

// pub fn ZkNpc_getModelFatness(slf: *const ZkNpc) -> f32;
// pub fn ZkNpc_getCarryVob(slf: *const ZkNpc) -> *mut ZkVirtualObject;
// pub fn ZkNpc_getEnemy(slf: *const ZkNpc) -> *mut ZkVirtualObject;
// pub fn ZkNpc_getOverlayCount(slf: *const ZkNpc) -> ZkSize;
// pub fn ZkNpc_getTalentCount(slf: *const ZkNpc) -> ZkSize;
// pub fn ZkNpc_getTalent(slf: *const ZkNpc, i: ZkSize) -> *mut ZkNpcTalent;
// pub fn ZkNpc_getItemCount(slf: *const ZkNpc) -> ZkSize;
// pub fn ZkNpc_getItem(slf: *const ZkNpc, i: ZkSize) -> *mut ZkItem;
// pub fn ZkNpc_getSlotCount(slf: *const ZkNpc) -> ZkSize;
// pub fn ZkNpc_getSlot(slf: *const ZkNpc, i: ZkSize) -> *mut ZkNpcSlot;
// pub fn ZkNpc_getNewsCount(slf: *const ZkNpc) -> ZkSize;
// pub fn ZkNpc_getNews(slf: *const ZkNpc, i: ZkSize) -> *mut ZkNpcNews;
//
//
// pub fn ZkNpc_setNpcInstance(slf: *mut ZkNpc, npcInstance: ZkString);
// pub fn ZkNpc_setModelScale(slf: *mut ZkNpc, modelScale: ZkVec3f);
// pub fn ZkNpc_setModelFatness(slf: *mut ZkNpc, modelFatness: f32);
// pub fn ZkNpc_setFlags(slf: *mut ZkNpc, flags: ::std::os::raw::c_int);
// pub fn ZkNpc_setGuild(slf: *mut ZkNpc, guild: ::std::os::raw::c_int);
// pub fn ZkNpc_setGuildTrue(slf: *mut ZkNpc, guildTrue: ::std::os::raw::c_int);
// pub fn ZkNpc_setLevel(slf: *mut ZkNpc, level: ::std::os::raw::c_int);
// pub fn ZkNpc_setXp(slf: *mut ZkNpc, xp: ::std::os::raw::c_int);
// pub fn ZkNpc_setXpNextLevel(slf: *mut ZkNpc, xpNextLevel: ::std::os::raw::c_int);
// pub fn ZkNpc_setLp(slf: *mut ZkNpc, lp: ::std::os::raw::c_int);
// pub fn ZkNpc_setFightTactic(slf: *mut ZkNpc, fightTactic: ::std::os::raw::c_int);
// pub fn ZkNpc_setFightMode(slf: *mut ZkNpc, fightMode: ::std::os::raw::c_int);
// pub fn ZkNpc_setWounded(slf: *mut ZkNpc, wounded: ZkBool);
// pub fn ZkNpc_setMad(slf: *mut ZkNpc, mad: ZkBool);
// pub fn ZkNpc_setMadTime(slf: *mut ZkNpc, madTime: ::std::os::raw::c_int);
// pub fn ZkNpc_setPlayer(slf: *mut ZkNpc, player: ZkBool);
// pub fn ZkNpc_setStartAiState(slf: *mut ZkNpc, startAiState: ZkString);
// pub fn ZkNpc_setScriptWaypoint(slf: *mut ZkNpc, scriptWaypoint: ZkString);
// pub fn ZkNpc_setAttitude(slf: *mut ZkNpc, attitude: ::std::os::raw::c_int);
// pub fn ZkNpc_setAttitudeTemp(slf: *mut ZkNpc, attitudeTemp: ::std::os::raw::c_int);
// pub fn ZkNpc_setNameNr(slf: *mut ZkNpc, nameNr: ::std::os::raw::c_int);
// pub fn ZkNpc_setMoveLock(slf: *mut ZkNpc, moveLock: ZkBool);
// pub fn ZkNpc_setCurrentStateValid(slf: *mut ZkNpc, currentStateValid: ZkBool);
// pub fn ZkNpc_setCurrentStateName(slf: *mut ZkNpc, currentStateName: ZkString);
// pub fn ZkNpc_setCurrentStateIndex(slf: *mut ZkNpc, currentStateIndex: ::std::os::raw::c_int);
// pub fn ZkNpc_setCurrentStateIsRoutine(slf: *mut ZkNpc, currentStateIsRoutine: ZkBool);
// pub fn ZkNpc_setNextStateValid(slf: *mut ZkNpc, nextStateValid: ZkBool);
// pub fn ZkNpc_setNextStateName(slf: *mut ZkNpc, nextStateName: ZkString);
// pub fn ZkNpc_setNextStateIndex(slf: *mut ZkNpc, nextStateIndex: ::std::os::raw::c_int);
// pub fn ZkNpc_setNextStateIsRoutine(slf: *mut ZkNpc, nextStateIsRoutine: ZkBool);
// pub fn ZkNpc_setLastAiState(slf: *mut ZkNpc, lastAiState: ::std::os::raw::c_int);
// pub fn ZkNpc_setHasRoutine(slf: *mut ZkNpc, hasRoutine: ZkBool);
// pub fn ZkNpc_setRoutineChanged(slf: *mut ZkNpc, routineChanged: ZkBool);
// pub fn ZkNpc_setRoutineOverlay(slf: *mut ZkNpc, routineOverlay: ZkBool);
// pub fn ZkNpc_setRoutineOverlayCount(
// pub fn ZkNpc_setWalkmodeRoutine(slf: *mut ZkNpc, walkmodeRoutine: ::std::os::raw::c_int);
// pub fn ZkNpc_setWeaponmodeRoutine(slf: *mut ZkNpc, weaponmodeRoutine: ZkBool);
// pub fn ZkNpc_setStartNewRoutine(slf: *mut ZkNpc, startNewRoutine: ZkBool);
// pub fn ZkNpc_setAiStateDriven(slf: *mut ZkNpc, aiStateDriven: ::std::os::raw::c_int);
// pub fn ZkNpc_setAiStatePos(slf: *mut ZkNpc, aiStatePos: ZkVec3f);
// pub fn ZkNpc_setCurrentRoutine(slf: *mut ZkNpc, currentRoutine: ZkString);
// pub fn ZkNpc_setRespawn(slf: *mut ZkNpc, respawn: ZkBool);
// pub fn ZkNpc_setRespawnTime(slf: *mut ZkNpc, respawnTime: ::std::os::raw::c_int);
// pub fn ZkNpc_setBsInterruptableOverride(
// pub fn ZkNpc_setNpcType(slf: *mut ZkNpc, npcType: ::std::os::raw::c_int);
// pub fn ZkNpc_setSpellMana(slf: *mut ZkNpc, spellMana: ::std::os::raw::c_int);
// pub fn ZkNpc_setCarryVob(slf: *mut ZkNpc, carryVob: *mut ZkVirtualObject);
// pub fn ZkNpc_setEnemy(slf: *mut ZkNpc, enemy: *mut ZkVirtualObject);
// pub fn ZkNpc_clearOverlays(slf: *mut ZkNpc);
// pub fn ZkNpc_removeOverlay(slf: *mut ZkNpc, i: ZkSize);
// pub fn ZkNpc_setOverlay(slf: *mut ZkNpc, i: ZkSize, overlay: ZkString);
// pub fn ZkNpc_addOverlay(slf: *mut ZkNpc, overlay: ZkString);
// pub fn ZkNpc_clearTalents(slf: *mut ZkNpc);
// pub fn ZkNpc_removeTalent(slf: *mut ZkNpc, i: ZkSize);
// pub fn ZkNpc_setTalent(slf: *mut ZkNpc, i: ZkSize, talent: *mut ZkNpcTalent);
// pub fn ZkNpc_addTalent(slf: *mut ZkNpc, talent: *mut ZkNpcTalent);
// pub fn ZkNpc_clearItems(slf: *mut ZkNpc);
// pub fn ZkNpc_removeItem(slf: *mut ZkNpc, i: ZkSize);
// pub fn ZkNpc_setItem(slf: *mut ZkNpc, i: ZkSize, item: *mut ZkItem);
// pub fn ZkNpc_addItem(slf: *mut ZkNpc, item: *mut ZkItem);
// pub fn ZkNpc_clearSlots(slf: *mut ZkNpc);
// pub fn ZkNpc_removeSlot(slf: *mut ZkNpc, i: ZkSize);
// pub fn ZkNpc_addSlot(slf: *mut ZkNpc) -> *mut ZkNpcSlot;
// pub fn ZkNpc_clearNews(slf: *mut ZkNpc);
// pub fn ZkNpc_removeNews(slf: *mut ZkNpc, i: ZkSize);
// pub fn ZkNpc_addNews(slf: *mut ZkNpc) -> *mut ZkNpcNews;
// pub fn ZkNpc_setProtection(slf: *mut ZkNpc, i: ZkSize, v: ::std::os::raw::c_int);
// pub fn ZkNpc_setAttribute(slf: *mut ZkNpc, i: ZkSize, v: ::std::os::raw::c_int);
// pub fn ZkNpc_setHitChance(slf: *mut ZkNpc, i: ZkSize, v: ::std::os::raw::c_int);
// pub fn ZkNpc_setMission(slf: *mut ZkNpc, i: ZkSize, v: ::std::os::raw::c_int);
// pub fn ZkNpc_setAiVars(slf: *const ZkNpc, vars: *const ::std::os::raw::c_int, len: ZkSize);
// pub fn ZkNpc_setPacked(slf: *const ZkNpc, i: ZkSize, v: ZkString);
