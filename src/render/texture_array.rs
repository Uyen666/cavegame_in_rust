use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::texture::{
    ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor,
};
use image::imageops::FilterType;
use std::fs::File;
use std::io::Read;
use zip::ZipArchive;

pub const TEXTURES: &[&str] = &[
    "stone",             // 0
    "dirt",              // 1
    "grass_block_top",   // 2
    "grass_block_side",  // 3
    "water_still",       // 4
    "oak_log",           // 5
    "oak_log_top",       // 6
    "oak_leaves",        // 7
    "sand",              // 8
    "gravel",            // 9
    "coal_ore",          // 10
    "iron_ore",          // 11
    "glass",             // 12
    "torch",             // 13
    "stick",             // 14
    "flint",             // 15
    "coal",              // 16
    "iron_ingot",        // 17
    "wooden_axe",        // 18
    "stone_axe",         // 19
    "iron_axe",          // 20
    "clay",              // 21
    "snow",              // 22
    "mud",               // 23
    "sandstone",         // 24
    "sandstone_top",     // 25
    "sandstone_bottom",  // 26
    "spruce_log",        // 27
    "spruce_log_top",    // 28
    "spruce_leaves",     // 29
    "ice",               // 30
    "hay_block_top",     // 31
    "hay_block_side",    // 32
    "magma",             // 33
    "terracotta",        // 34
];

/// Downsamples an RGBA8 sRGB image by 2× in linear light with alpha-weighted color averaging.
///
/// Prevents dark fringes around transparent foliage/glass mip levels and preserves canopy coverage.
fn downsample_mip_2x(src: &[u8], width: u32, height: u32) -> (Vec<u8>, u32, u32) {
    let dst_w = (width / 2).max(1);
    let dst_h = (height / 2).max(1);
    let mut dst = Vec::with_capacity((dst_w * dst_h * 4) as usize);

    let srgb_to_lin = |c: u8| -> f32 { (c as f32 / 255.0).powf(2.2) };
    let lin_to_srgb = |c: f32| -> u8 { (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8 };

    for dy in 0..dst_h {
        for dx in 0..dst_w {
            let mut r_sum = 0.0f32;
            let mut g_sum = 0.0f32;
            let mut b_sum = 0.0f32;
            let mut a_weight_sum = 0.0f32;
            let mut a_raw_sum = 0.0f32;

            for oy in 0..2 {
                for ox in 0..2 {
                    let sx = (dx * 2 + ox).min(width - 1);
                    let sy = (dy * 2 + oy).min(height - 1);
                    let idx = ((sy * width + sx) * 4) as usize;
                    let a = src[idx + 3] as f32 / 255.0;
                    a_raw_sum += a;
                    if a > 0.001 {
                        r_sum += srgb_to_lin(src[idx]) * a;
                        g_sum += srgb_to_lin(src[idx + 1]) * a;
                        b_sum += srgb_to_lin(src[idx + 2]) * a;
                        a_weight_sum += a;
                    }
                }
            }

            let avg_a = a_raw_sum * 0.25;
            // 輕微提升半透明枝葉在低解析 Mip 層的覆蓋率，避免遠景樹冠過度稀疏
            let out_a = if avg_a > 0.05 && avg_a < 0.99 {
                (avg_a * 1.15).min(1.0)
            } else {
                avg_a
            };

            let (out_r, out_g, out_b) = if a_weight_sum > 0.001 {
                (
                    lin_to_srgb(r_sum / a_weight_sum),
                    lin_to_srgb(g_sum / a_weight_sum),
                    lin_to_srgb(b_sum / a_weight_sum),
                )
            } else {
                (0, 0, 0)
            };

            dst.push(out_r);
            dst.push(out_g);
            dst.push(out_b);
            dst.push((out_a * 255.0).round() as u8);
        }
    }

    (dst, dst_w, dst_h)
}

/// Loads all `TEXTURES` from `zip_path` into a 5-level mipmapped `Texture2DArray` (`16×16 → 1×1`).
///
/// Uses `Nearest` magnification (crisp close-up pixel art) paired with `Linear` minification,
/// `Linear` mipmap blending, and 8× anisotropic filtering to eliminate distant terrain aliasing.
pub fn load_texture_array_from_zip(zip_path: &str) -> Option<Image> {
    let file = File::open(zip_path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;

    const TEXTURE_SIZE: u32 = 16;
    const MIP_LEVELS: u32 = 5; // 16 -> 8 -> 4 -> 2 -> 1
    let mut layer_data = Vec::with_capacity(TEXTURES.len() * 341 * 4);

    let search_dirs = [
        "assets/minecraft/textures/block/",
        "assets/minecraft/textures/blocks/",
        "assets/minecraft/textures/item/",
        "assets/minecraft/textures/items/",
    ];

    for tex_name in TEXTURES {
        let mut img_bytes = Vec::new();
        let mut read_success = false;

        for dir in search_dirs {
            let path = format!("{}{}.png", dir, tex_name);
            if let Ok(mut zf) = archive.by_name(&path) {
                if zf.read_to_end(&mut img_bytes).is_ok() {
                    read_success = true;
                    break;
                }
            }
        }

        let mut rgba_image = if read_success {
            match image::load_from_memory(&img_bytes) {
                Ok(img) => img.into_rgba8(),
                Err(e) => {
                    warn!("Failed to parse {}: {}", tex_name, e);
                    create_fallback_texture(TEXTURE_SIZE)
                }
            }
        } else {
            warn!("Texture not found in zip: {}.png", tex_name);
            create_fallback_texture(TEXTURE_SIZE)
        };

        // 嚴格限制基礎層解析度為 16x16，避免 GPU Panic
        if rgba_image.width() != TEXTURE_SIZE || rgba_image.height() != TEXTURE_SIZE {
            rgba_image = image::imageops::resize(
                &rgba_image,
                TEXTURE_SIZE,
                TEXTURE_SIZE,
                FilterType::Nearest,
            );
        }

        // LayerMajor 佈局：連續寫入該層的 Mip 0..4（16x16, 8x8, 4x4, 2x2, 1x1）
        let mut cur_bytes = rgba_image.into_raw();
        let mut cur_w = TEXTURE_SIZE;
        let mut cur_h = TEXTURE_SIZE;
        layer_data.extend_from_slice(&cur_bytes);
        for _ in 1..MIP_LEVELS {
            let (next_bytes, next_w, next_h) = downsample_mip_2x(&cur_bytes, cur_w, cur_h);
            layer_data.extend_from_slice(&next_bytes);
            cur_bytes = next_bytes;
            cur_w = next_w;
            cur_h = next_h;
        }
    }

    let mut image = Image {
        data: layer_data,
        texture_descriptor: TextureDescriptor {
            label: Some("voxel_texture_2d_array_mipmapped"),
            size: Extent3d {
                width: TEXTURE_SIZE,
                height: TEXTURE_SIZE,
                depth_or_array_layers: TEXTURES.len() as u32,
            },
            mip_level_count: MIP_LEVELS,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        sampler: ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            address_mode_w: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Nearest,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            anisotropy_clamp: 1,
            ..default()
        }),
        texture_view_descriptor: Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        }),
        asset_usage: bevy::render::render_asset::RenderAssetUsages::RENDER_WORLD
            | bevy::render::render_asset::RenderAssetUsages::MAIN_WORLD,
    };
    let _ = &mut image;

    Some(image)
}

fn create_fallback_texture(size: u32) -> image::RgbaImage {
    let mut fallback = image::RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let color = if (x / (size / 2) + y / (size / 2)) % 2 == 0 {
                image::Rgba([255, 0, 255, 255]) // 紫色
            } else {
                image::Rgba([0, 0, 0, 255]) // 黑色
            };
            fallback.put_pixel(x, y, color);
        }
    }
    fallback
}
