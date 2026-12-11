use std::fmt::Debug;

use zen_kit_rs::{stream::Read, texture::Texture};

use bevy::{
    asset::{AssetLoader, LoadContext, RenderAssetUsages, io::Reader},
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    reflect::TypePath,
    render::render_resource::{Extent3d, TextureDataOrder, TextureDimension, TextureFormat},
};

#[derive(Default, TypePath)]
pub struct ZenGinTextureLoader;

/// How the loader prepares the stored bytes before uploading them as an
/// `Rgba8UnormSrgb` texture. Gothic color is gamma-encoded, and GPU sRGB decode
/// (`v^~2.4`) crushes dark albedo in a linear renderer. Pre-warping the RGB with
/// a smaller effective exponent keeps darks readable while the texture stays
/// sRGB: `albedo_gamma = 1.0` reproduces the old gamma-space darks, `~2.4` is
/// standard sRGB, values in between are a tunable middle ground. `None` skips
/// the warp (true sRGB) and is used for unlit GUI art.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct ZenGinTextureLoaderSettings {
    pub albedo_gamma: Option<f32>,
}

impl Default for ZenGinTextureLoaderSettings {
    fn default() -> Self {
        Self { albedo_gamma: None }
    }
}

impl AssetLoader for ZenGinTextureLoader {
    type Asset = Image;
    type Settings = ZenGinTextureLoaderSettings;
    type Error = BevyError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        settings: &ZenGinTextureLoaderSettings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;

        let zengin_data_with_mips = get_zengin_texture_data(&bytes);
        let zengin_data = zengin_data_with_mips.mips[0].clone();
        assert_eq!(
            zengin_data.size.width * zengin_data.size.height * 4,
            zengin_data.data_rgba.len() as u32
        );
        if zengin_data.size.width == 0 || zengin_data.size.height == 0 {
            return Err(BevyError::from("Texture has 0 dimensions"));
        }

        let mut image_data = Vec::new();
        image_data.reserve_exact(
            zengin_data_with_mips
                .mips
                .iter()
                .map(|mip| mip.data_rgba.len())
                .sum(),
        );
        zengin_data_with_mips
            .mips
            .iter()
            .for_each(|mip| image_data.extend(&mip.data_rgba));

        let mut image = Image::default();
        // GUI art and the lit 3D world both use sRGB textures; 3D albedo is
        // optionally pre-warped below to keep dark values readable.
        image.texture_descriptor.format = TextureFormat::Rgba8UnormSrgb;
        if let Some(gamma) = settings.albedo_gamma {
            let lut = build_lift_lut(gamma);
            for pixel in image_data.chunks_exact_mut(4) {
                pixel[0] = lut[pixel[0] as usize];
                pixel[1] = lut[pixel[1] as usize];
                pixel[2] = lut[pixel[2] as usize];
            }
        }
        image.data = Some(image_data);
        image.data_order = TextureDataOrder::MipMajor;
        image.texture_descriptor.size = zengin_data_with_mips.mips[0].size;
        image.texture_descriptor.mip_level_count = zengin_data_with_mips.mips.len() as u32;
        image.texture_descriptor.dimension = TextureDimension::D2;

        image.asset_usage = RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;

        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            address_mode_w: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            ..ImageSamplerDescriptor::default()
        });

        Ok(image)
    }

    fn extensions(&self) -> &[&str] {
        &["TEX"]
    }
}

/// Effective albedo exponent for lit 3D textures. `1.0` keeps the authored
/// gamma-space brightness (dark clothing stays readable); `~2.4` would be plain
/// sRGB. See [`ZenGinTextureLoaderSettings::albedo_gamma`].
pub const WORLD_ALBEDO_GAMMA: f32 = 2.0;

/// `[u8; 256]` table mapping an authored sRGB byte to the byte that, once the
/// GPU decodes the sRGB texture, yields `(value/255)^gamma` as linear albedo.
fn build_lift_lut(gamma: f32) -> [u8; 256] {
    let mut lut = [0u8; 256];
    for (value, entry) in lut.iter_mut().enumerate() {
        let normalized = value as f32 / 255.0;
        let encoded = srgb_encode(normalized.powf(gamma));
        *entry = (encoded * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    lut
}

/// sRGB opto-electronic transfer function (linear -> display-encoded).
fn srgb_encode(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

#[derive(Debug, Clone)]
pub struct ZenGinTexture {
    data_rgba: Vec<u8>,
    size: Extent3d,
}

#[derive(Debug, Clone)]
pub struct ZenGinTextureWithMips {
    mips: Vec<ZenGinTexture>,
}

pub fn get_zengin_texture_data(bytes: &[u8]) -> ZenGinTextureWithMips {
    let texture_read = Read::from_slice(bytes).unwrap();
    let texture = Texture::load(&texture_read).unwrap();

    let mips_count = texture.mipmap_count();

    let mut mips: Vec<ZenGinTexture> = vec![];
    for mip_index in 0..mips_count {
        let width = texture.width_mipmap(u64::from(mip_index));
        let height = texture.height_mipmap(u64::from(mip_index));

        let size = (4 * width * height) as usize;
        let data = texture.mipmap_rgba(u64::from(mip_index));
        assert_eq!(size, data.len());

        let zengin_texture = ZenGinTexture {
            data_rgba: data,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        };
        mips.push(zengin_texture);
    }

    ZenGinTextureWithMips { mips }
}
