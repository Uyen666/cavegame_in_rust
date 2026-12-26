#![allow(dead_code)]
use bevy::prelude::*;
use bevy::render::mesh::MeshVertexAttribute;
use bevy::render::primitives::Aabb;
use bevy::render::render_resource::{AsBindGroup, ShaderRef, ShaderType, VertexFormat};
use bevy::tasks::{AsyncComputeTaskPool, Task};
use bevy::utils::{HashMap, HashSet};
use futures_lite::future;
use noise::{Fbm, Perlin};

use crate::render::textures::GameTextures;
use crate::world::biome::{self, Biome, ClimateSample, SNOWLINE_TEMP_C};
use crate::world::generator::{TerrainGenerator, SEA_LEVEL};
use crate::world::{TerrainNoise, WorldManager, WorldType};

/// 🚀 3 層級多解析度 Clipmap 微體素階梯 LOD 地平線系統（4m / 8m / 32m → 6.1 km）
///
/// 核心設計：
/// 1. 三環 Clipmap 解析度分級：
///    - Tier 0 (`4m` step, `128m` Region)：覆蓋 `near_voxel_radius .. 768m`（2× 精細中近景山勢）
///    - Tier 1 (`8m` step, `256m` Region)：覆蓋 `768m .. 2,048m`（中遠景群山與森林）
///    - Tier 2 (`32m` step, `1,024m` Region)：覆蓋 `2,048m .. 6,144m`（超遠 6.1 km 地平線與大洋）
///    各環由 `lod.wgsl` 依 `[inner_radius, outer_radius)` 精準裁切，100% 零重疊、零 Z-Fighting。
/// 2. 真實方塊貼圖（Texture2DArray）：
///    - 綁定與近景體素相同的 30 層 `Texture2DArray`，每頂點攜帶 `ATTRIBUTE_LOD_TEX_INDEX`，
///      在 320m~1,200m 呈現真實草地／砂岩／積雪／岩石紋理，遠處平滑淡化回群系巨觀色防摩爾紋。
/// 3. 世界曲率（World Curvature）：
///    - 與 `voxel.wgsl` 共用 `y -= dist_sq / (2 * R)` 曲率公式，320m 交界無縫焊死，
///      6 km 遠景呈現自然球面地平線弧度，並以擴張 `Aabb` 保護避免誤剔除。

pub const LOD_CELLS: usize = 32;      // 每個 Region 固定 32×32 微體素列（各環網格成本一致）
pub const LOD_STEP: i32 = 8;          // 預設相容步長（Tier 1）
pub const LOD_REGION_SIZE: i32 = LOD_CELLS as i32 * LOD_STEP; // 256 米
pub const LOD_MAX_RADIUS: i32 = 8;    // 相容常數
pub const LOD_FOG_START: f32 = 380.0; // 大氣迷霧溫和起霧距離
pub const LOD_FOG_END: f32 = 4600.0;  // 4.6 km 完全融於天光地平線，消除 4.8 km 外環切線
pub const LOD_DETAIL_FADE_END: f32 = 1800.0; // 紋理細節平滑淡出距離（Tier 0 全程 100% 真實紋理，遠距自動融回巨觀色）

/// Custom vertex attribute passing the `Texture2DArray` layer index for LOD surfaces.
pub const ATTRIBUTE_LOD_TEX_INDEX: MeshVertexAttribute =
    MeshVertexAttribute::new("LodTexIndex", 988540921, VertexFormat::Uint32);

// Texture2DArray layer IDs matching `src/render/texture_array.rs`
const TEX_STONE: u32 = 0;
const TEX_DIRT: u32 = 1;
const TEX_GRASS_TOP: u32 = 2;
const TEX_GRASS_SIDE: u32 = 3;
const TEX_WATER: u32 = 4;
const TEX_OAK_LEAVES: u32 = 7;
const TEX_SAND: u32 = 8;
const TEX_GRAVEL: u32 = 9;
const TEX_CLAY: u32 = 21;
const TEX_SNOW: u32 = 22;
const TEX_MUD: u32 = 23;
const TEX_SANDSTONE: u32 = 24;
const TEX_SPRUCE_LEAVES: u32 = 29;

/// Configuration for one concentric Clipmap LOD tier.
#[derive(Debug, Clone, Copy)]
pub struct LODTierConfig {
    /// Tier index (`0` = finest near-mid, `1` = mid-far, `2` = far horizon).
    pub tier: u8,
    /// Horizontal sample spacing in meters per micro-voxel column.
    pub step: i32,
    /// World width of one square LOD region (`step * LOD_CELLS`).
    pub region_size: i32,
    /// Inner radial cutoff in meters for opaque terrain (includes underlap behind finer tier to seal 1px sky cracks).
    pub inner_radius: f32,
    /// Inner radial cutoff in meters for translucent water (exact contiguous boundary to prevent double-alpha).
    pub water_inner_radius: f32,
    /// Outer radial cutoff in meters.
    pub outer_radius: f32,
    /// Search grid half-extent in region units covering `outer_radius` from any corner.
    pub max_ring_radius: i32,
}

/// Three concentric LOD rings (`4m` / `8m` / `16m`) extending seamlessly from real chunks out to 4.86 km.
///
/// Opaque terrain on Tier 1/2 underlaps inward by 12m/24m (with tiny downward Y bias) so the finer
/// tier always wins depth cleanly with zero 1-pixel sky cracks along ring transitions.
pub const LOD_TIERS: [LODTierConfig; 3] = [
    LODTierConfig {
        tier: 0,
        step: 4,
        region_size: 4 * LOD_CELLS as i32, // 128m
        inner_radius: 0.0,                 // Dynamically driven by 4-sided loaded `inner_bounds`
        water_inner_radius: 0.0,
        outer_radius: 768.0,
        max_ring_radius: 7,
    },
    LODTierConfig {
        tier: 1,
        step: 8,
        region_size: 8 * LOD_CELLS as i32, // 256m
        inner_radius: 756.0,               // 12m underlap behind Tier 0's 768m edge
        water_inner_radius: 768.0,
        outer_radius: 1920.0,
        max_ring_radius: 9,
    },
    LODTierConfig {
        tier: 2,
        step: 16,
        region_size: 16 * LOD_CELLS as i32, // 512m
        inner_radius: 1896.0,               // 24m underlap behind Tier 1's 1920m edge
        water_inner_radius: 1920.0,
        outer_radius: 4864.0,
        max_ring_radius: 11,
    },
];

/// Unique key identifying a loaded or loading LOD region across Clipmap tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LODRegionKey {
    pub tier: u8,
    pub pos: IVec2,
}

/// GPU uniform block for `lod.wgsl` (80 bytes, strictly 16-byte std140 aligned).
#[allow(dead_code)]
#[derive(Clone, Default, ShaderType, Debug)]
pub struct LODEnvironmentUniform {
    pub inner_radius: f32,
    pub outer_radius: f32,
    pub fog_start: f32,
    pub fog_end: f32,
    pub sky_factor: f32,
    pub curvature_radius: f32,
    pub detail_fade_end: f32,
    /// Bit 0: `is_water`, Bit 1: `inner_is_box` (Per-edge loaded AABB inner cutoff for Tier 0).
    pub flags: u32,
    pub fog_color: Vec4,
    /// Loaded real-chunk world-space bounds `(min_x, max_x, min_z, max_z)` used when `inner_is_box` is set.
    pub inner_bounds: Vec4,
    /// Normalized sun direction (`xyz`) and sun warmth/elevation factor (`w`).
    pub sun_dir: Vec4,
    /// Seasonal broadleaf foliage tint (`xyz`) and winter frost factor (`w` in `0..=1`).
    pub season_tint: Vec4,
}

/// 🏔️ 體素階梯地表材質（含真實 Texture2DArray 綁定，不透明 / AlphaMask 寫入深度緩衝）
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct LODMaterial {
    #[texture(0, dimension = "2d_array")]
    #[sampler(1)]
    pub texture_array: Handle<Image>,
    #[uniform(2)]
    pub env: LODEnvironmentUniform,
    pub tier: u8,
}

impl Material for LODMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/lod.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/lod.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(0.5)
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/lod.wgsl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "shaders/lod.wgsl".into()
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline<Self>,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::render::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = Some(bevy::render::render_resource::Face::Back);

        let vertex_layout = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(2),
            ATTRIBUTE_LOD_TEX_INDEX.at_shader_location(3),
        ])?;

        descriptor.vertex.buffers[0] = vertex_layout;
        Ok(())
    }
}

/// 🌊 遠景大洋水面材質（半透明混合 / AlphaMode::Blend，透出水下海床沙石）
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct LODWaterMaterial {
    #[texture(0, dimension = "2d_array")]
    #[sampler(1)]
    pub texture_array: Handle<Image>,
    #[uniform(2)]
    pub env: LODEnvironmentUniform,
    pub tier: u8,
}

impl Material for LODWaterMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/lod.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/lod.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/lod.wgsl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "shaders/lod.wgsl".into()
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline<Self>,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::render::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = Some(bevy::render::render_resource::Face::Back);

        let vertex_layout = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(2),
            ATTRIBUTE_LOD_TEX_INDEX.at_shader_location(3),
        ])?;

        descriptor.vertex.buffers[0] = vertex_layout;
        Ok(())
    }
}

#[allow(dead_code)]
#[derive(Component)]
pub struct LODRegionChunk {
    pub tier: u8,
    pub rx: i32,
    pub rz: i32,
}

#[derive(Component)]
pub struct GeneratingLOD(pub Task<(LODRegionKey, Mesh, Option<Mesh>)>);

#[derive(Resource)]
pub struct LODManager {
    pub loaded_regions: HashMap<LODRegionKey, Entity>,
    pub loading_regions: HashSet<LODRegionKey>,
    pub terrain_materials: [Handle<LODMaterial>; 3],
    pub water_materials: [Handle<LODWaterMaterial>; 3],
    pub timer: f32,
    pub last_player_region_t0: IVec2,
    pub initialized: bool,
}

pub struct LODPlugin;

impl Plugin for LODPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MaterialPlugin::<LODMaterial> {
                prepass_enabled: false,
                ..default()
            },
            MaterialPlugin::<LODWaterMaterial> {
                prepass_enabled: false,
                ..default()
            },
        ))
        .add_systems(Startup, setup_lod)
        .add_systems(Update, (update_lod_regions, poll_lod_tasks));
    }
}

pub fn setup_lod(
    mut commands: Commands,
    mut terrain_materials: ResMut<Assets<LODMaterial>>,
    mut water_materials: ResMut<Assets<LODWaterMaterial>>,
    game_textures: Res<GameTextures>,
    config: Res<crate::config::EngineConfig>,
) {
    let half_ext = (config.render_distance as f32 + 0.5) * 32.0;
    let init_bounds = Vec4::new(16.0 - half_ext, 16.0 + half_ext, 16.0 - half_ext, 16.0 + half_ext);
    let tex_handle = game_textures.array_texture.clone();

    let make_tier_handles = |cfg: LODTierConfig,
                             t_mats: &mut Assets<LODMaterial>,
                             w_mats: &mut Assets<LODWaterMaterial>| {
        let box_flag: u32 = if cfg.tier == 0 { 2 } else { 0 };
        let terrain_env = LODEnvironmentUniform {
            inner_radius: cfg.inner_radius,
            outer_radius: cfg.outer_radius,
            fog_start: LOD_FOG_START,
            fog_end: LOD_FOG_END,
            sky_factor: 1.0,
            curvature_radius: config.world_curvature_radius,
            detail_fade_end: LOD_DETAIL_FADE_END,
            flags: box_flag,
            fog_color: Vec4::new(0.5, 0.8, 1.0, 1.0),
            inner_bounds: init_bounds,
            sun_dir: Vec4::new(0.4, 0.85, 0.35, 1.0),
            season_tint: Vec4::new(0.45, 0.78, 0.35, 0.0),
        };
        let mut water_env = terrain_env.clone();
        water_env.inner_radius = cfg.water_inner_radius;
        water_env.flags |= 1;

        let t_handle = t_mats.add(LODMaterial {
            texture_array: tex_handle.clone(),
            env: terrain_env,
            tier: cfg.tier,
        });
        let w_handle = w_mats.add(LODWaterMaterial {
            texture_array: tex_handle.clone(),
            env: water_env,
            tier: cfg.tier,
        });
        (t_handle, w_handle)
    };

    let (t0, w0) = make_tier_handles(LOD_TIERS[0], &mut terrain_materials, &mut water_materials);
    let (t1, w1) = make_tier_handles(LOD_TIERS[1], &mut terrain_materials, &mut water_materials);
    let (t2, w2) = make_tier_handles(LOD_TIERS[2], &mut terrain_materials, &mut water_materials);

    commands.insert_resource(LODManager {
        loaded_regions: HashMap::new(),
        loading_regions: HashSet::new(),
        terrain_materials: [t0, t1, t2],
        water_materials: [w0, w1, w2],
        timer: 0.0,
        last_player_region_t0: IVec2::splat(i32::MAX),
        initialized: false,
    });
}

/// Generates a default Tier-1 (`8m` step) Voxy-style stepped LOD region mesh.
pub fn generate_lod_region_mesh(
    rx: i32,
    rz: i32,
    seed: u32,
    world_type: WorldType,
) -> (Mesh, Option<Mesh>) {
    generate_lod_region_mesh_for_step(rx, rz, LOD_STEP, seed, world_type)
}

/// Generates a Voxy-style stepped LOD region mesh for any Clipmap tier `step` (`4m`, `8m`, `32m`).
///
/// Each `step × step` micro-voxel column carries a horizontal top quad, neighbor-culled vertical
/// side quads, pure biome macro albedo (for anti-moiré distant shading), and a `Texture2DArray`
/// layer ID (`ATTRIBUTE_LOD_TEX_INDEX`) for crisp near/mid-range block textures.
pub fn generate_lod_region_mesh_for_step(
    rx: i32,
    rz: i32,
    step: i32,
    seed: u32,
    world_type: WorldType,
) -> (Mesh, Option<Mesh>) {
    let region_size = step * LOD_CELLS as i32;
    let base_gx = rx * region_size;
    let base_gz = rz * region_size;
    let seam_overlap = (step as f32 * 0.004).clamp(0.03, 0.12);

    let mut positions = Vec::with_capacity(LOD_CELLS * LOD_CELLS * 10);
    let mut normals = Vec::with_capacity(LOD_CELLS * LOD_CELLS * 10);
    let mut colors = Vec::with_capacity(LOD_CELLS * LOD_CELLS * 10);
    let mut tex_indices = Vec::with_capacity(LOD_CELLS * LOD_CELLS * 10);
    let mut indices = Vec::with_capacity(LOD_CELLS * LOD_CELLS * 15);

    let mut water_positions = Vec::with_capacity(512);
    let mut water_normals = Vec::with_capacity(512);
    let mut water_colors = Vec::with_capacity(512);
    let mut water_tex_indices = Vec::with_capacity(512);
    let mut water_indices = Vec::with_capacity(768);

    match world_type {
        WorldType::Flat => {
            for cz in 0..LOD_CELLS {
                let z0 = (cz as i32 * step) as f32;
                let z1 = ((cz as i32 + 1) * step) as f32;
                for cx in 0..LOD_CELLS {
                    let x0 = (cx as i32 * step) as f32;
                    let x1 = ((cx as i32 + 1) * step) as f32;

                    let base_idx = positions.len() as u32;
                    positions.push([x0 - seam_overlap, 4.0, z0 - seam_overlap]);
                    positions.push([x0 - seam_overlap, 4.0, z1 + seam_overlap]);
                    positions.push([x1 + seam_overlap, 4.0, z1 + seam_overlap]);
                    positions.push([x1 + seam_overlap, 4.0, z0 - seam_overlap]);

                    for _ in 0..4 {
                        normals.push([0.0, 1.0, 0.0]);
                        colors.push([0.30, 0.55, 0.22, 1.0]);
                        tex_indices.push(TEX_GRASS_TOP);
                    }

                    indices.extend_from_slice(&[
                        base_idx, base_idx + 1, base_idx + 2,
                        base_idx, base_idx + 2, base_idx + 3,
                    ]);
                }
            }
        }
        WorldType::PerlinHills => {
            let fbm = Fbm::<Perlin>::new(seed);
            let noise = TerrainNoise(fbm);
            let generator = TerrainGenerator { noise_provider: noise };

            // 建立 34x34 快取查找表，涵蓋 cx: -1..=32, cz: -1..=32
            // 包含鄰接區域邊界高度，以便無縫縫合跨區域垂直側壁
            const TABLE_DIM: usize = LOD_CELLS + 2; // 34
            let mut ground_table = [0i32; TABLE_DIM * TABLE_DIM];
            let mut height_table = [0i32; TABLE_DIM * TABLE_DIM];
            let mut foliage_table = [false; TABLE_DIM * TABLE_DIM];
            let default_climate = ClimateSample {
                base_temp_c: 14.0,
                temp_c: 14.0,
                rainfall: 0.5,
                biome: Biome::TemperateForest,
            };
            let mut climate_table = [default_climate; TABLE_DIM * TABLE_DIM];

            // Pass 1: 先採樣純地表高度與氣候
            for svz in 0..TABLE_DIM {
                let cell_z = svz as i32 - 1;
                let sample_z = base_gz + cell_z * step + step / 2;
                for svx in 0..TABLE_DIM {
                    let cell_x = svx as i32 - 1;
                    let sample_x = base_gx + cell_x * step + step / 2;

                    let y = generator.get_max_surface_y(sample_x, sample_z);
                    let climate = generator.sample_climate(sample_x, y, sample_z);

                    let idx = svz * TABLE_DIM + svx;
                    ground_table[idx] = y;
                    height_table[idx] = y;
                    climate_table[idx] = climate;
                }
            }

            // Pass 2: 僅在平緩地形上疊加樹冠高度（陡峭山壁絕不長樹，徹底杜絕「山腰綠葉瀑布長柱」穿幫！）
            let tree_height_bump = if step <= 4 { 4 } else { 5 };
            for svz in 1..(TABLE_DIM - 1) {
                let cell_z = svz as i32 - 1;
                let sample_z = base_gz + cell_z * step + step / 2;
                for svx in 1..(TABLE_DIM - 1) {
                    let cell_x = svx as i32 - 1;
                    let sample_x = base_gx + cell_x * step + step / 2;
                    let idx = svz * TABLE_DIM + svx;
                    let y = ground_table[idx];
                    let climate = climate_table[idx];

                    let max_ground_drop = (y - ground_table[idx - 1])
                        .max(y - ground_table[idx + 1])
                        .max(y - ground_table[idx - TABLE_DIM])
                        .max(y - ground_table[idx + TABLE_DIM]);

                    // 坡度過陡（高差大於 step * 1.2）不生成樹冠柱
                    if max_ground_drop > (step * 6 / 5).max(4) {
                        continue;
                    }

                    let mut h = (sample_x as u32)
                        .wrapping_mul(374761393)
                        .wrapping_add((sample_z as u32).wrapping_mul(668265263));
                    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
                    h ^= h >> 16;

                    let min_tree_y = if climate.biome == Biome::Swamp { SEA_LEVEL + 1 } else { SEA_LEVEL + 4 };
                    let max_tree_y = if climate.biome.uses_spruce_trees() { 485 } else { 495 };
                    let base_tree_chance = climate.biome.lod_tree_chance_per_mille();
                    let scaled_tree_chance = if step <= 4 {
                        (base_tree_chance * 3) / 4
                    } else {
                        base_tree_chance
                    };
                    if (h % 1000 < scaled_tree_chance) && (y > min_tree_y) && (y <= max_tree_y) {
                        height_table[idx] = y + tree_height_bump;
                        foliage_table[idx] = true;
                    }
                }
            }

            for cz in 0..LOD_CELLS {
                let z0 = (cz as i32 * step) as f32;
                let z1 = ((cz as i32 + 1) * step) as f32;
                let sample_z = base_gz + (cz as i32) * step + step / 2;

                for cx in 0..LOD_CELLS {
                    let x0 = (cx as i32 * step) as f32;
                    let x1 = ((cx as i32 + 1) * step) as f32;
                    let sample_x = base_gx + (cx as i32) * step + step / 2;

                    let table_idx = (cz + 1) * TABLE_DIM + (cx + 1);
                    let ground_y = ground_table[table_idx];
                    let curr_y = height_table[table_idx];
                    let is_tree = foliage_table[table_idx];
                    let climate = climate_table[table_idx];
                    let rockline_y = biome::alpine_rockline_y(sample_x, sample_z);
                    let snow_cap_y = biome::alpine_snow_cap_y(sample_x, sample_z);

                    let y_west = height_table[table_idx - 1];
                    let y_east = height_table[table_idx + 1];
                    let y_north = height_table[table_idx - TABLE_DIM];
                    let y_south = height_table[table_idx + TABLE_DIM];

                    let max_drop = (ground_y - ground_table[table_idx - 1])
                        .max(ground_y - ground_table[table_idx + 1])
                        .max(ground_y - ground_table[table_idx - TABLE_DIM])
                        .max(ground_y - ground_table[table_idx + TABLE_DIM]);
                    let slope_threshold = (step as f32 * 0.65).max(3.0);
                    let slope_factor = ((max_drop as f32 - slope_threshold) / (step as f32 * 1.25)).clamp(0.0, 1.0);

                    let terrain_y_bias = if step <= 4 {
                        -0.06
                    } else if step <= 8 {
                        -0.45
                    } else {
                        -0.95
                    };
                    let y_f32 = (curr_y as f32 + terrain_y_bias).max(0.0);

                    // ── 1. 水平微體素頂面 (Top Quad, normal = +Y) ──
                    let ox0 = x0 - seam_overlap;
                    let ox1 = x1 + seam_overlap;
                    let oz0 = z0 - seam_overlap;
                    let oz1 = z1 + seam_overlap;

                    let base_idx = positions.len() as u32;
                    positions.push([ox0, y_f32, oz0]);
                    positions.push([ox0, y_f32, oz1]);
                    positions.push([ox1, y_f32, oz1]);
                    positions.push([ox1, y_f32, oz0]);

                    let (top_base_rgb, top_tex) = if ground_y < SEA_LEVEL - 6 {
                        (Vec3::new(0.36, 0.36, 0.36), TEX_STONE)
                    } else if ground_y < SEA_LEVEL {
                        if climate.biome == Biome::Swamp {
                            (Vec3::new(0.45, 0.48, 0.52), TEX_CLAY)
                        } else {
                            (Vec3::new(0.48, 0.46, 0.42), TEX_GRAVEL)
                        }
                    } else if ground_y <= SEA_LEVEL + 4 {
                        // 🏖️ 與 generator.rs 嚴格對齊水岸沉積高度 (SEA_LEVEL - 6 ..= SEA_LEVEL + 4)
                        match climate.biome {
                            Biome::Swamp => (Vec3::new(0.24, 0.22, 0.23), TEX_MUD),
                            Biome::SnowyTaiga if climate.temp_c < SNOWLINE_TEMP_C => {
                                (Vec3::new(0.92, 0.94, 0.97), TEX_SNOW)
                            }
                            _ => (Vec3::new(0.84, 0.79, 0.58), TEX_SAND),
                        }
                    } else if ground_y > rockline_y {
                        if climate.temp_c < SNOWLINE_TEMP_C && (ground_y > snow_cap_y || climate.temp_c < -3.0) {
                            (Vec3::new(0.92, 0.94, 0.97), TEX_SNOW)
                        } else {
                            (Vec3::new(0.48, 0.48, 0.50), TEX_STONE)
                        }
                    } else if is_tree {
                        match climate.biome {
                            Biome::SnowyTaiga => (Vec3::new(0.16, 0.30, 0.20), TEX_SPRUCE_LEAVES),
                            Biome::Swamp => (Vec3::new(0.22, 0.38, 0.17), TEX_OAK_LEAVES),
                            _ => (Vec3::new(0.25, 0.46, 0.20), TEX_OAK_LEAVES),
                        }
                    } else {
                        // 🌿 頂面材質嚴格對齊 generator.rs：自然草坡／雪地／沙漠
                        let far_slope_blend = if step >= 8 { slope_factor * 0.30 } else { 0.0 };
                        let slope_rock = Vec3::new(0.44, 0.42, 0.40);
                        match climate.biome {
                            Biome::Desert => {
                                let sand_dune = Vec3::new(0.84, 0.79, 0.58);
                                let sandstone = Vec3::new(0.76, 0.70, 0.50);
                                (sand_dune.lerp(sandstone, far_slope_blend), TEX_SAND)
                            }
                            Biome::Plains => {
                                let meadow = Vec3::new(0.32, 0.54, 0.24);
                                (meadow.lerp(slope_rock, far_slope_blend), TEX_GRASS_TOP)
                            }
                            Biome::TemperateForest => {
                                let lush_grass = Vec3::new(0.29, 0.50, 0.22);
                                (lush_grass.lerp(slope_rock, far_slope_blend), TEX_GRASS_TOP)
                            }
                            Biome::Swamp => {
                                let marsh = Vec3::new(0.26, 0.42, 0.20);
                                let mud_slope = Vec3::new(0.26, 0.24, 0.24);
                                let tex = if ground_y <= SEA_LEVEL + 10 { TEX_MUD } else { TEX_GRASS_TOP };
                                (marsh.lerp(mud_slope, far_slope_blend), tex)
                            }
                            Biome::SnowyTaiga => {
                                if climate.temp_c < SNOWLINE_TEMP_C {
                                    let snow = Vec3::new(0.92, 0.94, 0.97);
                                    let alpine_slate = Vec3::new(0.54, 0.56, 0.60);
                                    (snow.lerp(alpine_slate, far_slope_blend), TEX_SNOW)
                                } else {
                                    let taiga_turf = Vec3::new(0.27, 0.46, 0.23);
                                    (taiga_turf.lerp(slope_rock, far_slope_blend), TEX_GRASS_TOP)
                                }
                            }
                        }
                    };

                    for _ in 0..4 {
                        normals.push([0.0, 1.0, 0.0]);
                        colors.push([top_base_rgb.x, top_base_rgb.y, top_base_rgb.z, 1.0]);
                        tex_indices.push(top_tex);
                    }
                    indices.extend_from_slice(&[
                        base_idx, base_idx + 1, base_idx + 2,
                        base_idx, base_idx + 2, base_idx + 3,
                    ]);

                    // ── 2. 四向垂直側壁階梯 (Side Quads) ──
                    // 若為樹冠柱，僅樹冠本身 (`ground_y..curr_y`) 著色樹葉，下方山壁維持真實岩土，杜絕「綠葉長條」！
                    let (terrain_side_rgb, terrain_side_tex) = if ground_y > rockline_y {
                        if climate.temp_c < SNOWLINE_TEMP_C && (ground_y > snow_cap_y || climate.temp_c < -3.0) && max_drop <= 4 {
                            (Vec3::new(0.88, 0.91, 0.95), TEX_SNOW)
                        } else {
                            (Vec3::new(0.46, 0.46, 0.48), TEX_STONE)
                        }
                    } else if ground_y < SEA_LEVEL {
                        (Vec3::new(0.34, 0.34, 0.36), TEX_STONE)
                    } else if ground_y <= SEA_LEVEL + 4 && climate.biome != Biome::Swamp {
                        (Vec3::new(0.80, 0.75, 0.55), TEX_SAND)
                    } else {
                        match climate.biome {
                            Biome::Desert => {
                                let sand_side = Vec3::new(0.82, 0.77, 0.55);
                                let sandstone_cliff = Vec3::new(0.76, 0.70, 0.50);
                                let tex = if max_drop > 3 { TEX_SANDSTONE } else { TEX_SAND };
                                (sand_side.lerp(sandstone_cliff, slope_factor * 0.5), tex)
                            }
                            Biome::Swamp => {
                                let mud_side = Vec3::new(0.26, 0.28, 0.22);
                                let dark_cliff = Vec3::new(0.34, 0.31, 0.28);
                                (mud_side.lerp(dark_cliff, slope_factor * 0.5), TEX_MUD)
                            }
                            Biome::SnowyTaiga if climate.temp_c < SNOWLINE_TEMP_C => {
                                let snow_side = Vec3::new(0.86, 0.89, 0.94);
                                let cold_rock = Vec3::new(0.48, 0.48, 0.50);
                                let tex = if max_drop > 4 { TEX_STONE } else { TEX_SNOW };
                                (snow_side.lerp(cold_rock, slope_factor * 0.6), tex)
                            }
                            _ => {
                                let gentle_side = Vec3::new(0.38, 0.44, 0.28);
                                let steep_cliff = Vec3::new(0.46, 0.44, 0.42);
                                let tex = if max_drop > 5 {
                                    TEX_STONE
                                } else if max_drop > 2 {
                                    TEX_DIRT
                                } else {
                                    TEX_GRASS_SIDE
                                };
                                (gentle_side.lerp(steep_cliff, slope_factor * 0.6), tex)
                            }
                        }
                    };

                    let (side_base_rgb, side_tex) = if is_tree {
                        match climate.biome {
                            Biome::SnowyTaiga => (Vec3::new(0.16, 0.30, 0.20), TEX_SPRUCE_LEAVES),
                            Biome::Swamp => (Vec3::new(0.22, 0.36, 0.17), TEX_OAK_LEAVES),
                            _ => (Vec3::new(0.25, 0.44, 0.20), TEX_OAK_LEAVES),
                        }
                    } else {
                        (terrain_side_rgb, terrain_side_tex)
                    };

                    // 若相鄰落差很大且此格有樹，只用岩土側壁避免掛出超長綠條（頂面仍保樹冠綠）
                    let pick_side = |y_neighbor: i32| -> (Vec3, u32) {
                        if is_tree && (curr_y - y_neighbor) > tree_height_bump + 3 {
                            (terrain_side_rgb, terrain_side_tex)
                        } else {
                            (side_base_rgb, side_tex)
                        }
                    };

                    // 西側 (-X)
                    if curr_y > y_west {
                        let (s_rgb, s_tex) = pick_side(y_west);
                        let y_low = y_west as f32 + terrain_y_bias;
                        let s_idx = positions.len() as u32;
                        positions.push([x0, y_low - seam_overlap, oz1]);
                        positions.push([x0, y_f32 + seam_overlap, oz1]);
                        positions.push([x0, y_f32 + seam_overlap, oz0]);
                        positions.push([x0, y_low - seam_overlap, oz0]);

                        for _ in 0..4 {
                            normals.push([-1.0, 0.0, 0.0]);
                            colors.push([s_rgb.x, s_rgb.y, s_rgb.z, 1.0]);
                            tex_indices.push(s_tex);
                        }
                        indices.extend_from_slice(&[
                            s_idx, s_idx + 1, s_idx + 2,
                            s_idx, s_idx + 2, s_idx + 3,
                        ]);
                    }

                    // 東側 (+X)
                    if curr_y > y_east {
                        let (s_rgb, s_tex) = pick_side(y_east);
                        let y_low = y_east as f32 + terrain_y_bias;
                        let s_idx = positions.len() as u32;
                        positions.push([x1, y_low - seam_overlap, oz0]);
                        positions.push([x1, y_f32 + seam_overlap, oz0]);
                        positions.push([x1, y_f32 + seam_overlap, oz1]);
                        positions.push([x1, y_low - seam_overlap, oz1]);

                        for _ in 0..4 {
                            normals.push([1.0, 0.0, 0.0]);
                            colors.push([s_rgb.x, s_rgb.y, s_rgb.z, 1.0]);
                            tex_indices.push(s_tex);
                        }
                        indices.extend_from_slice(&[
                            s_idx, s_idx + 1, s_idx + 2,
                            s_idx, s_idx + 2, s_idx + 3,
                        ]);
                    }

                    // 北側 (-Z)
                    if curr_y > y_north {
                        let (s_rgb, s_tex) = pick_side(y_north);
                        let y_low = y_north as f32 + terrain_y_bias;
                        let s_idx = positions.len() as u32;
                        positions.push([ox0, y_low - seam_overlap, z0]);
                        positions.push([ox0, y_f32 + seam_overlap, z0]);
                        positions.push([ox1, y_f32 + seam_overlap, z0]);
                        positions.push([ox1, y_low - seam_overlap, z0]);

                        for _ in 0..4 {
                            normals.push([0.0, 0.0, -1.0]);
                            colors.push([s_rgb.x, s_rgb.y, s_rgb.z, 1.0]);
                            tex_indices.push(s_tex);
                        }
                        indices.extend_from_slice(&[
                            s_idx, s_idx + 1, s_idx + 2,
                            s_idx, s_idx + 2, s_idx + 3,
                        ]);
                    }

                    // 南側 (+Z)
                    if curr_y > y_south {
                        let (s_rgb, s_tex) = pick_side(y_south);
                        let y_low = y_south as f32 + terrain_y_bias;
                        let s_idx = positions.len() as u32;
                        positions.push([ox1, y_low - seam_overlap, z1]);
                        positions.push([ox1, y_f32 + seam_overlap, z1]);
                        positions.push([ox0, y_f32 + seam_overlap, z1]);
                        positions.push([ox0, y_low - seam_overlap, z1]);

                        for _ in 0..4 {
                            normals.push([0.0, 0.0, 1.0]);
                            colors.push([s_rgb.x, s_rgb.y, s_rgb.z, 1.0]);
                            tex_indices.push(s_tex);
                        }
                        indices.extend_from_slice(&[
                            s_idx, s_idx + 1, s_idx + 2,
                            s_idx, s_idx + 2, s_idx + 3,
                        ]);
                    }

                    // ── 3. 半透明大洋水面頂面 (Water Quad, Y = SEA_LEVEL + 1.0) ──
                    // 注意：AlphaMode::Blend 半透明網格嚴禁施加 seam_overlap，必須使用精確的 x0..x1 / z0..z1
                    // 否則相鄰 Quad 邊界會發生雙重 Alpha 疊加，在海面上形成發亮格線條紋！
                    if ground_y <= SEA_LEVEL {
                        let w_idx = water_positions.len() as u32;
                        let sea_y = (SEA_LEVEL + 1) as f32;
                        water_positions.push([x0, sea_y, z0]);
                        water_positions.push([x0, sea_y, z1]);
                        water_positions.push([x1, sea_y, z1]);
                        water_positions.push([x1, sea_y, z0]);

                        // 與近景水體 (alpha 0.54) 無縫銜接，深海僅緩慢加深吸光
                        let depth = ((SEA_LEVEL - ground_y).max(0) as f32 / 64.0).clamp(0.0, 1.0);
                        let shallow_col = Vec3::new(0.14, 0.36, 0.72);
                        let deep_col = Vec3::new(0.09, 0.24, 0.56);
                        let w_rgb = shallow_col.lerp(deep_col, depth);
                        let w_alpha = 0.54 + depth * 0.16;
                        let water_color = [w_rgb.x, w_rgb.y, w_rgb.z, w_alpha];
                        for _ in 0..4 {
                            water_normals.push([0.0, 1.0, 0.0]);
                            water_colors.push(water_color);
                            water_tex_indices.push(TEX_WATER);
                        }
                        water_indices.extend_from_slice(&[
                            w_idx, w_idx + 1, w_idx + 2,
                            w_idx, w_idx + 2, w_idx + 3,
                        ]);
                    }
                }
            }
        }
        WorldType::FloatingIslands => {}
    }

    let mut terrain_mesh = Mesh::new(
        bevy::render::mesh::PrimitiveTopology::TriangleList,
        bevy::render::render_asset::RenderAssetUsages::default(),
    );
    terrain_mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    terrain_mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    terrain_mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    terrain_mesh.insert_attribute(ATTRIBUTE_LOD_TEX_INDEX, tex_indices);
    terrain_mesh.insert_indices(bevy::render::mesh::Indices::U32(indices));

    let water_mesh = if !water_positions.is_empty() {
        let mut wm = Mesh::new(
            bevy::render::mesh::PrimitiveTopology::TriangleList,
            bevy::render::render_asset::RenderAssetUsages::default(),
        );
        wm.insert_attribute(Mesh::ATTRIBUTE_POSITION, water_positions);
        wm.insert_attribute(Mesh::ATTRIBUTE_NORMAL, water_normals);
        wm.insert_attribute(Mesh::ATTRIBUTE_COLOR, water_colors);
        wm.insert_attribute(ATTRIBUTE_LOD_TEX_INDEX, water_tex_indices);
        wm.insert_indices(bevy::render::mesh::Indices::U32(water_indices));
        Some(wm)
    } else {
        None
    };

    (terrain_mesh, water_mesh)
}

/// 🚀 後台多層級動態加載管理：依玩家位置並行調度 Tier 0/1/2 三環 Clipmap，近環優先派發
pub fn update_lod_regions(
    mut commands: Commands,
    mut lod_manager: ResMut<LODManager>,
    world_manager: Res<WorldManager>,
    q_player: Query<&Transform, With<crate::player::Player>>,
    config: Res<crate::config::EngineConfig>,
    time: Res<Time>,
) {
    let Ok(player_tf) = q_player.get_single() else { return; };
    let player_pos = player_tf.translation;

    let t0_size = LOD_TIERS[0].region_size as f32;
    let current_region_t0 = IVec2::new(
        (player_pos.x / t0_size).floor() as i32,
        (player_pos.z / t0_size).floor() as i32,
    );

    lod_manager.timer += time.delta_seconds();
    let region_changed = !lod_manager.initialized || current_region_t0 != lod_manager.last_player_region_t0;

    if !region_changed && lod_manager.timer < 0.25 {
        return;
    }

    lod_manager.timer = 0.0;
    lod_manager.last_player_region_t0 = current_region_t0;
    lod_manager.initialized = true;

    let chunk_center_x = (player_pos.x.div_euclid(32.0) + 0.5) * 32.0;
    let chunk_center_z = (player_pos.z.div_euclid(32.0) + 0.5) * 32.0;
    // 預留 2 區塊 (64m) 移動緩衝區：即使玩家高速飛行，Tier 0 LOD 也會持續覆蓋正在背景加載的邊緣區塊，杜絕空腔！
    let keep_inner_half_extent = (config.render_distance as f32 - 2.0).max(2.0) * 32.0;

    // 1. 淘汰超出該層級外半徑或完全落於內環內的區域
    let mut to_despawn = Vec::new();
    for (&key, &entity) in lod_manager.loaded_regions.iter() {
        let cfg = LOD_TIERS[key.tier as usize];
        let r_size = cfg.region_size as f32;
        let r_min_x = (key.pos.x * cfg.region_size) as f32;
        let r_max_x = r_min_x + r_size;
        let r_min_z = (key.pos.y * cfg.region_size) as f32;
        let r_max_z = r_min_z + r_size;
        let r_center_x = r_min_x + r_size * 0.5;
        let r_center_z = r_min_z + r_size * 0.5;
        let center_dist = ((r_center_x - player_pos.x).powi(2) + (r_center_z - player_pos.z).powi(2)).sqrt();
        let half_diag = (r_size * 0.5) * 1.4142;

        let outside_outer = center_dist - half_diag > cfg.outer_radius + r_size * 0.5;
        let entirely_inside_inner = if cfg.tier == 0 {
            r_min_x >= chunk_center_x - keep_inner_half_extent
                && r_max_x <= chunk_center_x + keep_inner_half_extent
                && r_min_z >= chunk_center_z - keep_inner_half_extent
                && r_max_z <= chunk_center_z + keep_inner_half_extent
        } else {
            center_dist + half_diag < cfg.inner_radius
        };

        if outside_outer || entirely_inside_inner {
            to_despawn.push(key);
            commands.entity(entity).despawn_recursive();
        }
    }

    for key in to_despawn {
        lod_manager.loaded_regions.remove(&key);
    }

    lod_manager.loading_regions.retain(|key| {
        let cfg = LOD_TIERS[key.tier as usize];
        let r_size = cfg.region_size as f32;
        let r_center_x = (key.pos.x * cfg.region_size + cfg.region_size / 2) as f32;
        let r_center_z = (key.pos.y * cfg.region_size + cfg.region_size / 2) as f32;
        let center_dist = ((r_center_x - player_pos.x).powi(2) + (r_center_z - player_pos.z).powi(2)).sqrt();
        let half_diag = (r_size * 0.5) * 1.4142;
        center_dist - half_diag <= cfg.outer_radius + r_size * 0.5
    });

    // 2. 收集三個環級需要加載的候選區域（Tier 0 優先，其次 Tier 1、Tier 2）
    let mut candidates: Vec<(LODRegionKey, i32)> = Vec::new();

    for cfg in LOD_TIERS {
        let r_size = cfg.region_size as f32;
        let player_rx = (player_pos.x / r_size).floor() as i32;
        let player_rz = (player_pos.z / r_size).floor() as i32;
        let half_diag = (r_size * 0.5) * 1.4142;
        let max_r = cfg.max_ring_radius;

        for dz in -max_r..=max_r {
            for dx in -max_r..=max_r {
                let rpos = IVec2::new(player_rx + dx, player_rz + dz);
                let r_min_x = (rpos.x * cfg.region_size) as f32;
                let r_max_x = r_min_x + r_size;
                let r_min_z = (rpos.y * cfg.region_size) as f32;
                let r_max_z = r_min_z + r_size;
                let r_center_x = r_min_x + r_size * 0.5;
                let r_center_z = r_min_z + r_size * 0.5;
                let center_dist = ((r_center_x - player_pos.x).powi(2) + (r_center_z - player_pos.z).powi(2)).sqrt();

                if center_dist - half_diag > cfg.outer_radius {
                    continue;
                }
                let entirely_inside_inner = if cfg.tier == 0 {
                    r_min_x >= chunk_center_x - keep_inner_half_extent
                        && r_max_x <= chunk_center_x + keep_inner_half_extent
                        && r_min_z >= chunk_center_z - keep_inner_half_extent
                        && r_max_z <= chunk_center_z + keep_inner_half_extent
                } else {
                    center_dist + half_diag < cfg.inner_radius
                };
                if entirely_inside_inner {
                    continue;
                }

                let key = LODRegionKey {
                    tier: cfg.tier,
                    pos: rpos,
                };
                if !lod_manager.loaded_regions.contains_key(&key)
                    && !lod_manager.loading_regions.contains(&key)
                {
                    candidates.push((key, dx * dx + dz * dz));
                }
            }
        }
    }

    candidates.sort_by_key(|(key, dist_sq)| (key.tier, *dist_sq));

    let seed = world_manager.seed;
    let world_type = world_manager.world_type;
    let task_pool = AsyncComputeTaskPool::get();

    // 每輪最多派發 8 個背景生成任務，兼顧 6.1km 秒速展開與主執行緒流暢度
    for (key, _) in candidates.into_iter().take(8) {
        lod_manager.loading_regions.insert(key);
        let step = LOD_TIERS[key.tier as usize].step;

        let task = task_pool.spawn(async move {
            let (terrain_mesh, water_mesh) =
                generate_lod_region_mesh_for_step(key.pos.x, key.pos.y, step, seed, world_type);
            (key, terrain_mesh, water_mesh)
        });

        commands.spawn(GeneratingLOD(task));
    }
}

/// 🚀 輪詢異步遠景網格任務並實例化 Entity（含世界曲率防誤剔除擴張 Aabb）
pub fn poll_lod_tasks(
    mut commands: Commands,
    mut lod_manager: ResMut<LODManager>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut q_tasks: Query<(Entity, &mut GeneratingLOD)>,
) {
    for (entity, mut task) in &mut q_tasks {
        if let Some((key, terrain_mesh, water_mesh)) = future::block_on(future::poll_once(&mut task.0)) {
            lod_manager.loading_regions.remove(&key);

            let cfg = LOD_TIERS[key.tier as usize];
            let region_size_f = cfg.region_size as f32;
            // 擴張 Y 軸包圍盒以容納 6km 世界曲率下彎（約 -750m），兼顧背面視錐剔除與地平線防誤裁
            let curved_aabb = Aabb::from_min_max(
                Vec3::new(0.0, -900.0, 0.0),
                Vec3::new(region_size_f, 1024.0, region_size_f),
            );

            let terrain_mesh_handle = meshes.add(terrain_mesh);
            let terrain_material_handle = lod_manager.terrain_materials[key.tier as usize].clone();

            let region_entity = commands.spawn((
                LODRegionChunk {
                    tier: key.tier,
                    rx: key.pos.x,
                    rz: key.pos.y,
                },
                terrain_mesh_handle,
                terrain_material_handle,
                curved_aabb,
                SpatialBundle {
                    transform: Transform::from_xyz(
                        (key.pos.x * cfg.region_size) as f32,
                        0.0,
                        (key.pos.y * cfg.region_size) as f32,
                    ),
                    ..default()
                },
            )).id();

            if let Some(wmesh) = water_mesh {
                let water_mesh_handle = meshes.add(wmesh);
                let water_material_handle = lod_manager.water_materials[key.tier as usize].clone();
                commands.entity(region_entity).with_children(|parent| {
                    parent.spawn((
                        water_mesh_handle,
                        water_material_handle,
                        curved_aabb,
                        SpatialBundle::default(),
                    ));
                });
            }

            lod_manager.loaded_regions.insert(key, region_entity);
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lod_region_mesh_vertex_and_triangle_counts() {
        let (mesh, water) = generate_lod_region_mesh(0, 0, 1337, WorldType::Flat);
        assert!(water.is_none(), "Flat world has no water below sea level");

        let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        // 32 * 32 cells * 4 vertices = 4096
        assert_eq!(positions.len(), LOD_CELLS * LOD_CELLS * 4);
        assert_eq!(positions.len(), 4096);

        let tex_ids = mesh.attribute(ATTRIBUTE_LOD_TEX_INDEX).unwrap();
        assert_eq!(tex_ids.len(), 4096);

        let indices = mesh.indices().unwrap();
        let expected_tris = LOD_CELLS * LOD_CELLS * 2;
        assert_eq!(indices.len(), expected_tris * 3);
    }

    #[test]
    fn test_lod_region_coordinates_and_sea_level_anchor() {
        let (terrain_mesh, water_mesh) = generate_lod_region_mesh(2, -3, 42, WorldType::PerlinHills);
        let positions = terrain_mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let colors = terrain_mesh.attribute(Mesh::ATTRIBUTE_COLOR).unwrap();
        let tex_ids = terrain_mesh.attribute(ATTRIBUTE_LOD_TEX_INDEX).unwrap();

        assert!(positions.len() >= LOD_CELLS * LOD_CELLS * 4);
        assert_eq!(positions.len(), colors.len());
        assert_eq!(positions.len(), tex_ids.len());

        match positions {
            bevy::render::mesh::VertexAttributeValues::Float32x3(pts) => {
                for p in pts {
                    assert!(p[1] >= 0.0, "Vertex height cannot be negative: {}", p[1]);
                    assert!(p[1] <= 1024.0, "Vertex height exceeded max world limit: {}", p[1]);
                }
            }
            _ => panic!("Expected Float32x3 position attributes"),
        }

        match tex_ids {
            bevy::render::mesh::VertexAttributeValues::Uint32(ids) => {
                let max_layers = crate::render::texture_array::TEXTURES.len() as u32;
                for &id in ids {
                    assert!(id < max_layers, "LOD texture index {} out of bounds (< {})", id, max_layers);
                }
            }
            _ => panic!("Expected Uint32 LodTexIndex attributes"),
        }

        if let Some(wmesh) = water_mesh {
            let w_positions = wmesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
            match w_positions {
                bevy::render::mesh::VertexAttributeValues::Float32x3(pts) => {
                    for p in pts {
                        assert_eq!(p[1], (SEA_LEVEL + 1) as f32, "Water top surface must align with gy=SEA_LEVEL voxel top");
                    }
                }
                _ => panic!("Expected Float32x3 water position attributes"),
            }
        }
    }

    #[test]
    fn test_three_tier_clipmap_continuity_and_steps() {
        // 驗證三層級 Clipmap 無縫接軌：水體嚴格相接，不透明地形帶微內縮重疊杜絕 1px 天空縫
        assert_eq!(LOD_TIERS[0].step, 4);
        assert_eq!(LOD_TIERS[1].step, 8);
        assert_eq!(LOD_TIERS[2].step, 16);
        assert_eq!(LOD_TIERS[0].outer_radius, LOD_TIERS[1].water_inner_radius);
        assert_eq!(LOD_TIERS[1].outer_radius, LOD_TIERS[2].water_inner_radius);
        assert!(LOD_TIERS[1].inner_radius < LOD_TIERS[0].outer_radius);
        assert!(LOD_TIERS[2].inner_radius < LOD_TIERS[1].outer_radius);
        assert!(LOD_TIERS[2].outer_radius >= 4800.0);

        for cfg in LOD_TIERS {
            let (mesh, _) = generate_lod_region_mesh_for_step(0, 0, cfg.step, 12345, WorldType::PerlinHills);
            let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
            assert!(positions.len() >= LOD_CELLS * LOD_CELLS * 4);
        }
    }
}
