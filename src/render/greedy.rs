use bevy::prelude::*;
use bevy::render::mesh::{Indices, MeshVertexAttribute, VertexAttributeValues};
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{PrimitiveTopology, VertexFormat};
use crate::world::{Chunk, BlockType, WorldManager};
use crate::utils::math::CHUNK_SIZE;
use super::textures::GameTextures;

// ── Custom Attribute ─────────────────────────────────────────────────────────

// 將 x(6), y(6), z(6), face_id(3), fluid_y_offset(3), block_light(4), sky_light(4) 壓縮進一個 u32
pub const ATTRIBUTE_PACKED_DATA: MeshVertexAttribute =
    MeshVertexAttribute::new("Vertex_Packed_Data", 99887, VertexFormat::Uint32);

pub const ATTRIBUTE_FLOW_VECTOR: MeshVertexAttribute =
    MeshVertexAttribute::new("Mesh_Flow_Vector", 987654, VertexFormat::Float32x2);

/// Dedicated 32-bit `Texture2DArray` layer attribute (removes the legacy 5-bit / 32-layer ceiling).
pub const ATTRIBUTE_TEX_INDEX: MeshVertexAttribute =
    MeshVertexAttribute::new("Vertex_Tex_Index", 987655, VertexFormat::Uint32);

// ── Deterministic texture layer mapping ─────────────────────────────────────
// MUST match the order in texture_array.rs TEXTURES:
//   Layer 0: stone
//   Layer 1: dirt
//   Layer 2: grass_block_top
//   Layer 3: grass_block_side

#[inline(always)]
fn get_texture_layer(block: BlockType, d: usize, normal: i32) -> u32 {
    block.texture_mapping().get_layer(d, normal)
}

// ── Face mask ────────────────────────────────────────────────────────────────
//
// `tex_layer` is stored in the mask so that:
//   1. Greedy merge only fuses cells with the EXACT SAME material layer
//      (prevents top ↔ side confusion even if block type is the same)
//   2. The layer is computed once at mask-build time, no recomputation later

#[derive(Clone, Copy, PartialEq, Eq)]
struct FaceInfo {
    block:     BlockType,
    normal:    i32,
    tex_layer: u32,
    sky_lights: [u8; 4],
    block_lights: [u8; 4],
    y_offset_down: u8,
}

// ── Mesh accumulator ─────────────────────────────────────────────────────────

type MeshData = (
    Vec<u32>,      // packed vertex data (x, y, z, face_id, fluid_offset, block_light, sky_light)
    Vec<u32>,      // triangle indices
    Vec<[f32; 2]>, // flow vector
    Vec<u32>,      // texture array layer index (unbounded u32)
);

fn empty_mesh() -> MeshData { Default::default() }

/// Push a single greedy quad into the mesh accumulator.
///
/// Vertex order (quad corners in world space):
///   v1 = origin
///   v2 = origin + du  (width step)
///   v3 = origin + du + dv
///   v4 = origin + dv  (height step)
///
/// Winding proof (all axes, for POSITIVE normals with rev=false):
///   d=0: (v2-v1)×(v3-v1) = (0,w,0)×(0,w,h) = (+X,0,0)  ✓
///   d=1: (v2-v1)×(v3-v1) = (0,0,w)×(h,0,w) = (0,+Y,0)  ✓
///   d=2: (v2-v1)×(v3-v1) = (w,0,0)×(w,h,0) = (0,0,+Z)  ✓
/// → rev = (normal < 0)  for ALL axes (unified rule)
///
/// UV mapping per axis (ensures texture is right-side-up on all faces):
///   d=0  X-face  (u=Y vert, v=Z horiz):
///         v1(Y-low,Z-low)  v2(Y-high,Z-low)  v3(Y-high,Z-hi)  v4(Y-low,Z-hi)
///     UV: [0,w]            [0,0]             [h,0]            [h,w]
///         U → Z-horiz, V → Y-vert inverted (V=0=top, V=w=bottom)
///
///   d=1  Y-face  (u=Z, v=X) — top/bottom, no vertical concept needed:
///     UV: [0,0] [w,0] [w,h] [0,h]   (no change)
///
///   d=2  Z-face  (u=X horiz, v=Y vert):
///         v1(X-low,Y-low)  v2(X-hi,Y-low)  v3(X-hi,Y-hi)  v4(X-low,Y-hi)
///     UV: [0,h]            [w,h]            [w,0]          [0,0]
///         U → X-horiz, V → Y-vert inverted (V=0=top, V=h=bottom)
fn push_quad(
    bucket:    &mut MeshData,
    v1: [f32; 3], v2: [f32; 3], v3: [f32; 3], v4: [f32; 3],
    normal_vec: [f32; 3],
    _color:     [f32; 4],
    tex_layer:  u32,
    sky_lights: [u8; 4],
    block_lights:[u8; 4],
    _y_offset_down: u8,
    _quad_w:    i32,
    _quad_h:    i32,
    rev:        bool,
    d:          usize,  // face axis
) {
    let base = bucket.0.len() as u32;

    let normal_val = normal_vec[d];
    let face_id = (d * 2) + if normal_val > 0.0 { 0 } else { 1 };
    
    for (i, v) in [v1, v2, v3, v4].iter().enumerate() {
        let x = v[0] as u32;
        let y = v[1] as u32;
        let z = v[2] as u32;
        let sky_light = sky_lights[i];

        let packed: u32 = ((x & 0x3F) + (y & 0x3F) * 33 + (z & 0x3F) * 1089)
                        | ((face_id as u32 & 0x07) << 16)
                        | ((block_lights[i] as u32 & 0x0F) << 24)
                        | ((sky_light as u32 & 0x0F) << 28);
                        
        bucket.0.push(packed);
        bucket.3.push(tex_layer);
        // 【角落展開方向】：讓 Shader 能沿切線/副切線方向外擴面片邊緣，堵死 T-Junction
        // 頂點 0: 最小u最小v = (-1,-1), 1: 最大u最小v = (+1,-1)
        // 頂點 2: 最大u最大v = (+1,+1), 3: 最小u最大v = (-1,+1)
        let corner_sign: [f32; 2] = match i {
            0 => [-1.0, -1.0],
            1 => [ 1.0, -1.0],
            2 => [ 1.0,  1.0],
            _ => [-1.0,  1.0],
        };
        bucket.2.push(corner_sign);
    }

    // 對角線翻轉檢測 (Voxel Quad Diagonal Flipping)：
    // 避免固定分割 (0, 2) 對角線時，若頂點 0 與 2 較暗而 1 與 3 較亮，
    // 會在面片中央產生一道貫穿兩暗角的暗色條紋/摺痕。
    // 當 (l0 + l2) < (l1 + l3) 時翻轉對角線連接 (1, 3)，實現均勻平滑的光照過渡。
    let l0 = sky_lights[0] as i32 + block_lights[0] as i32;
    let l1 = sky_lights[1] as i32 + block_lights[1] as i32;
    let l2 = sky_lights[2] as i32 + block_lights[2] as i32;
    let l3 = sky_lights[3] as i32 + block_lights[3] as i32;
    let flip_diagonal = (l0 + l2) < (l1 + l3);

    // Triangle indices — CCW for rev=false, CW (reversed) for rev=true
    if rev {
        if flip_diagonal {
            bucket.1.extend_from_slice(&[
                base, base + 3, base + 1,
                base + 1, base + 3, base + 2,
            ]);
        } else {
            bucket.1.extend_from_slice(&[
                base, base + 2, base + 1,
                base, base + 3, base + 2,
            ]);
        }
    } else {
        if flip_diagonal {
            bucket.1.extend_from_slice(&[
                base, base + 1, base + 3,
                base + 1, base + 2, base + 3,
            ]);
        } else {
            bucket.1.extend_from_slice(&[
                base, base + 1, base + 2,
                base, base + 2, base + 3,
            ]);
        }
    }
}

pub struct ChunkMeshInputData {
    pub chunk_pos: IVec3,
    pub blocks: [Option<std::sync::Arc<crate::world::generator::ChunkBuffer>>; 27],
    pub fluids: [Option<std::sync::Arc<[u8; 32768]>>; 27],
    pub lights: [Option<std::sync::Arc<crate::world::chunk::ChunkLightBuffer>>; 27],
    pub surface_heights: Option<Box<[i32; 1156]>>, // 34x34 cache for [-1..=32]
}

impl ChunkMeshInputData {
    pub fn get_block_global(&self, gp: IVec3) -> crate::world::voxel::BlockType {
        let (cp, lp) = crate::world::WorldManager::global_to_chunk_pos(gp);
        let diff = cp - self.chunk_pos;
        if diff.x < -1 || diff.x > 1 || diff.y < -1 || diff.y > 1 || diff.z < -1 || diff.z > 1 {
            return if gp.y >= 64 { crate::world::voxel::BlockType::Air } else { crate::world::voxel::BlockType::Stone };
        }
        let idx = ((diff.x + 1) * 9 + (diff.y + 1) * 3 + (diff.z + 1)) as usize;
        if let Some(buf) = &self.blocks[idx] {
            let i = crate::utils::math::voxel_pos_to_index(lp.x as usize, lp.y as usize, lp.z as usize);
            buf.blocks[i]
        } else {
            if gp.y >= 64 { crate::world::voxel::BlockType::Air } else { crate::world::voxel::BlockType::Stone }
        }
    }

    pub fn get_fluid_global(&self, gp: IVec3) -> u8 {
        let (cp, lp) = crate::world::WorldManager::global_to_chunk_pos(gp);
        let diff = cp - self.chunk_pos;
        if diff.x < -1 || diff.x > 1 || diff.y < -1 || diff.y > 1 || diff.z < -1 || diff.z > 1 {
            return 0;
        }
        let idx = ((diff.x + 1) * 9 + (diff.y + 1) * 3 + (diff.z + 1)) as usize;
        if let Some(buf) = &self.fluids[idx] {
            let i = crate::utils::math::voxel_pos_to_index(lp.x as usize, lp.y as usize, lp.z as usize);
            buf[i]
        } else if self.blocks[idx].is_none() && gp.y <= crate::world::generator::SEA_LEVEL {
            // 🌊 邊界防禦：鄰接區塊尚未載入時，若低於海平面且高於數學海床，隱含視為連續海洋水源，
            // 徹底消滅載入正方形邊緣憑空長出的一圈「垂直藍色假水牆」！
            if let Some(ref heights) = self.surface_heights {
                let lx = (gp.x - (self.chunk_pos.x * 32)).clamp(-1, 32);
                let lz = (gp.z - (self.chunk_pos.z * 32)).clamp(-1, 32);
                let h_idx = ((lz + 1) * 34 + (lx + 1)) as usize;
                let surface_y = heights[h_idx];
                if gp.y > surface_y {
                    return 8 | 0x80;
                }
            }
            0
        } else {
            0
        }
    }

    pub fn get_light_global(&self, gp: IVec3) -> (u8, u8) {
        let block = self.get_block_global(gp);
        if block.is_opaque() {
            return (0, 0); // 🚀 不透明方塊光照剛性歸零律 (產生 AO 陰影)
        }

        let (cp, lp) = crate::world::WorldManager::global_to_chunk_pos(gp);
        let diff = cp - self.chunk_pos;
        if diff.x < -1 || diff.x > 1 || diff.y < -1 || diff.y > 1 || diff.z < -1 || diff.z > 1 {
            // 🚀 工業級 O(1) 查表：零代價完美預判邊界光照
            let lx = (gp.x - (self.chunk_pos.x * 32)).clamp(-1, 32);
            let lz = (gp.z - (self.chunk_pos.z * 32)).clamp(-1, 32);
            let h_idx = ((lz + 1) * 34 + (lx + 1)) as usize;
            let surface_y = self.surface_heights.as_ref().unwrap()[h_idx];
            return if gp.y >= surface_y { (15, 0) } else { (0, 0) };
        }
        let idx = ((diff.x + 1) * 9 + (diff.y + 1) * 3 + (diff.z + 1)) as usize;
        if let Some(buf) = &self.lights[idx] {
            let i = crate::utils::math::voxel_pos_to_index(lp.x as usize, lp.y as usize, lp.z as usize);
            (buf.get_sky_light(i), buf.get_block_light(i))
        } else {
            // 🚀 工業級 O(1) 查表：零代價完美預判邊界光照
            let lx = (gp.x - (self.chunk_pos.x * 32)).clamp(-1, 32);
            let lz = (gp.z - (self.chunk_pos.z * 32)).clamp(-1, 32);
            let h_idx = ((lz + 1) * 34 + (lx + 1)) as usize;
            let surface_y = self.surface_heights.as_ref().unwrap()[h_idx];
            if gp.y >= surface_y {
                (15, 0) // 高於數學地表，絕對是開闊天空，賞它滿格陽光！
            } else {
                (0, 0)  // 低於數學地表，絕對埋在未來的山體內部，剛性鎖死全黑！
            }
        }
    }
}

#[derive(Component)]
pub struct ComputeMeshTask(pub bevy::tasks::Task<Option<(MeshData, MeshData)>>);

// ── Finalise mesh ─────────────────────────────────────────────────────────────

fn finalize_mesh(data: MeshData, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
    let (packed, idx, flow, tex_indices) = data;
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(ATTRIBUTE_PACKED_DATA, packed);
    mesh.insert_attribute(ATTRIBUTE_FLOW_VECTOR, flow);
    mesh.insert_attribute(ATTRIBUTE_TEX_INDEX, tex_indices);
    mesh.insert_indices(Indices::U32(idx));
    meshes.add(mesh)
}

// ── ECS system ────────────────────────────────────────────────────────────────

pub fn mesh_dirty_chunks(
    mut commands:   Commands,
    mut q_chunks:   Query<(Entity, &mut Chunk)>,
    mut world_manager:  ResMut<WorldManager>,
    game_textures:  Option<Res<GameTextures>>,
    config: Res<crate::config::EngineConfig>,
) {
    let Some(gt) = game_textures else { return; };
    if !gt.ready { return; }

    // Sync pure-data layer dirty flags to ECS layer
    let drained_dirty: Vec<IVec3> = world_manager.dirty_chunks_for_meshing.drain().collect();
    let mut respawn_later = Vec::new();
    
    for chunk_pos in drained_dirty {
        if let Some(entry) = world_manager.chunks.get_mut(&chunk_pos) {
            if let Some(entity) = entry.entity {
                if let Ok((_, mut chunk)) = q_chunks.get_mut(entity) {
                    // 🚀 數據真理之源剛性回寫外殼，確保存檔系統拿到的是最新狀態
                    chunk.buffer.blocks = entry.buffer.blocks.clone();
                    chunk.light_buffer = (*entry.light_buffer).clone();
                    chunk.is_modified = entry.is_modified;
                    chunk.is_dirty = true;
                }
            } else {
                // 🚀 初生實體喚醒：為剛放入方塊的全空區塊建立渲染實體
                let mut chunk = Chunk::new(chunk_pos);
                chunk.buffer = crate::world::generator::ChunkBuffer { blocks: entry.buffer.blocks };
                chunk.light_buffer = (*entry.light_buffer).clone();
                chunk.is_dirty = true;
                chunk.is_modified = entry.is_modified;
                
                let chunk_entity = commands.spawn((
                    chunk,
                    SpatialBundle {
                        transform: Transform::from_xyz(
                            (chunk_pos.x * crate::utils::math::CHUNK_SIZE) as f32,
                            (chunk_pos.y * crate::utils::math::CHUNK_SIZE) as f32,
                            (chunk_pos.z * crate::utils::math::CHUNK_SIZE) as f32,
                        ),
                        ..default()
                    },
                    bevy::render::primitives::Aabb::from_min_max(Vec3::ZERO, Vec3::splat(crate::utils::math::CHUNK_SIZE as f32)),
                )).id();
                
                // 雙向綁定
                entry.entity = Some(chunk_entity);
                
                // 🚀 剛性時序防線：將實體推回髒污佇列，確保下一幀 Flush 後能被 q_chunks 捕獲並烘焙
                respawn_later.push(chunk_pos);
            }
        }
    }
    
    for pos in respawn_later {
        world_manager.dirty_chunks_for_meshing.insert(pos);
    }

    let mut dirty_chunks = Vec::new();
    for (entity, chunk) in q_chunks.iter() {
        if chunk.is_dirty {
            // 🚀 渲染前直接向資料層對齊真理之源
            if !world_manager.is_chunk_lighting_ready(chunk.position) {
                world_manager.dirty_chunks_for_meshing.insert(chunk.position); // 🚀 被攔截區塊剛性重入佇列機制
                continue; // 光照未完工，攔截施工
            }

            // 🚀 3x3 鄰居光照完工鎖（AO Neighbor Barrier）
            let mut neighbors_ready = true;
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if dx == 0 && dz == 0 { continue; }
                    let n_pos = chunk.position + IVec3::new(dx, 0, dz);
                    
                    // 🚀 邊界視距與隱式優化雙重豁免
                    if !world_manager.chunks.contains_key(&n_pos) {
                        if !world_manager.loading_chunks.contains(&n_pos) {
                            // 既不在 chunks 也不在 loading_chunks 中
                            // 說明它要麼在視距外永遠不加載，要麼是已經處理完的隱式優化全空/全固體區塊
                            continue; // 🚀 立刻解除死鎖，直接視為 ready 放行！
                        } else {
                            // 正處於非同步加載、雕刻或光照隊列的中間狀態，必須掛起等待！
                            neighbors_ready = false;
                            break;
                        }
                    }
                    
                    if !world_manager.is_chunk_lighting_ready(n_pos) {
                        neighbors_ready = false;
                        break;
                    }
                }
                if !neighbors_ready { break; }
            }
            if !neighbors_ready {
                world_manager.dirty_chunks_for_meshing.insert(chunk.position); // 🚀 被攔截區塊剛性重入佇列機制
                continue; // 鄰居未完工，暫緩施工以防破圖
            }

            dirty_chunks.push((entity, chunk.position));
        }
    }

    if dirty_chunks.is_empty() { return; }
    dirty_chunks.truncate(24); // 🚀 平滑影格節流：每幀最多派發 24 個網格任務，消滅 Worker 隊列峰值卡頓

    let thread_pool = bevy::tasks::ComputeTaskPool::get();

    for (entity, chunk_pos) in dirty_chunks {
        // 極速局部提取：只拷貝當前區塊與周圍 26 個鄰居 (3x3x3，確保斜角水流與邊界遮蔽正確)
        let mut input_data = ChunkMeshInputData {
            chunk_pos,
            blocks: std::array::from_fn(|_| None),
            fluids: std::array::from_fn(|_| None),
            lights: std::array::from_fn(|_| None),
            surface_heights: None,
        };

        let mut is_completely_empty = true;

        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let n_pos = chunk_pos + IVec3::new(dx, dy, dz);
                    if let Some(entry) = world_manager.get_chunk_ref(n_pos) {
                        let idx = ((dx + 1) * 9 + (dy + 1) * 3 + (dz + 1)) as usize;
                        input_data.blocks[idx] = Some(std::sync::Arc::clone(&entry.buffer));
                        input_data.fluids[idx] = entry.fluid_buffer.clone();
                        if entry.is_lighting_ready {
                            input_data.lights[idx] = Some(std::sync::Arc::clone(&entry.light_buffer));
                        }
                        
                        let has_fluid = entry.fluid_buffer.as_ref().map_or(false, |fb| fb.iter().any(|&f| f > 0));
                        if !entry.buffer.is_pure_air() || has_fluid {
                            is_completely_empty = false;
                        }
                    } else {
                        // 如果鄰居尚未加載，且該鄰居在海平面地下，我們會把它視為石頭，這會產生實體邊界，不能視為全空！
                        if n_pos.y * crate::utils::math::CHUNK_SIZE < crate::world::generator::SEA_LEVEL {
                            is_completely_empty = false;
                        }
                    }
                }
            }
        }

        if is_completely_empty {
            // 不派發任務，直接清理髒標記並返回
            if let Ok((_, mut chunk)) = q_chunks.get_mut(entity) {
                chunk.is_dirty = false;
            }
            continue;
        }

        let mut cached_heightmaps: [Option<std::sync::Arc<[i32; 1024]>>; 9] = std::array::from_fn(|_| None);
        for dx in -1..=1 {
            for dz in -1..=1 {
                let col = IVec2::new(chunk_pos.x + dx, chunk_pos.z + dz);
                let col_idx = ((dx + 1) * 3 + (dz + 1)) as usize;
                cached_heightmaps[col_idx] = world_manager.heightmap_cache.get(&col).cloned();
            }
        }

        let is_smooth_lighting = config.smooth_lighting;
        let seed = world_manager.seed;
        let task = thread_pool.spawn(async move {
            let mut surface_heights = Box::new([0i32; 1156]);
            let base_x = chunk_pos.x * 32;
            let base_z = chunk_pos.z * 32;
            let mut generator_opt = None;

            for lz in -1..=32 {
                let (col_dz, bz) = if lz < 0 { (-1, (lz + 32) as usize) } else if lz >= 32 { (1, (lz - 32) as usize) } else { (0, lz as usize) };
                for lx in -1..=32 {
                    let (col_dx, bx) = if lx < 0 { (-1, (lx + 32) as usize) } else if lx >= 32 { (1, (lx - 32) as usize) } else { (0, lx as usize) };
                    let col_idx = ((col_dx + 1) * 3 + (col_dz + 1)) as usize;
                    let idx = ((lz + 1) * 34 + (lx + 1)) as usize;

                    if let Some(hmap) = &cached_heightmaps[col_idx] {
                        surface_heights[idx] = hmap[bx + bz * 32];
                    } else {
                        let gen = generator_opt.get_or_insert_with(|| {
                            let fbm = noise::Fbm::<noise::Perlin>::new(seed);
                            crate::world::generator::TerrainGenerator {
                                noise_provider: crate::world::TerrainNoise(fbm),
                            }
                        });
                        let gx = base_x + lx;
                        let gz = base_z + lz;
                        surface_heights[idx] = gen.get_max_surface_y(gx, gz);
                    }
                }
            }
            
            let mut input_with_cache = input_data;
            input_with_cache.surface_heights = Some(surface_heights);

            let mut solid_data = empty_mesh();
            let mut fluid_data = empty_mesh();
            generate_greedy_mesh(entity, chunk_pos, &input_with_cache, false, &mut solid_data, is_smooth_lighting);
            generate_greedy_mesh(entity, chunk_pos, &input_with_cache, true, &mut fluid_data, is_smooth_lighting);
            Some((solid_data, fluid_data))
        });
        
        commands.add(move |world: &mut World| {
            if let Some(mut e) = world.get_entity_mut(entity) {
                e.insert(ComputeMeshTask(task));
            }
        });
        
        // 即時標記為乾淨，避免下一幀重複派發。若後續被修改，將會重新觸發新任務蓋掉舊的
        if let Ok((_, mut chunk)) = q_chunks.get_mut(entity) {
            chunk.is_dirty = false;
        }
    }
}

pub fn poll_mesh_tasks(
    mut commands: Commands,
    mut q_tasks: Query<(Entity, &mut ComputeMeshTask)>,
    game_textures: Option<Res<crate::render::textures::GameTextures>>,
    config: Res<crate::config::EngineConfig>,
) {
    let Some(gt) = game_textures else { return; };
    if !gt.ready { return; }

    let gt_mat = gt.material.clone();
    let gt_fluid = gt.fluid_material.clone();

    let mut uploaded = 0;
    for (entity, mut task) in q_tasks.iter_mut() {
        if let Some(Some((solid_data, fluid_data))) = futures_lite::future::block_on(futures_lite::future::poll_once(&mut task.0)) {
            let mat = gt_mat.clone();
            let fluid_mat = gt_fluid.clone();
            
            commands.add(move |world: &mut World| {
                if let Some(mut e) = world.get_entity_mut(entity) {
                    e.despawn_descendants();
                    e.remove::<ComputeMeshTask>();

                    let has_geometry = !solid_data.0.is_empty() || !fluid_data.0.is_empty();

                    if has_geometry {
                        let mut children = Vec::new();
                        if !solid_data.0.is_empty() {
                            let mesh_handle = {
                                let mut meshes = world.resource_mut::<Assets<Mesh>>();
                                finalize_mesh(solid_data, &mut meshes)
                            };
                            let child = world.spawn((
                                mesh_handle,
                                mat.clone(),
                                SpatialBundle::default(),
                            )).id();
                            children.push(child);
                        }

                        if !fluid_data.0.is_empty() {
                            let mesh_handle = {
                                let mut meshes = world.resource_mut::<Assets<Mesh>>();
                                finalize_mesh(fluid_data, &mut meshes)
                            };
                            let child = world.spawn((
                                mesh_handle,
                                fluid_mat.clone(),
                                SpatialBundle::default(),
                            )).id();
                            children.push(child);
                        }

                        if !children.is_empty() {
                            world.entity_mut(entity).push_children(&children);
                        }
                    }
                }
            });

            uploaded += 1;
            if uploaded >= config.max_mesh_uploads_per_frame {
                break;
            }
        }
    }
}

// ── Core greedy mesher ────────────────────────────────────────────────────────
//
// Axis layout
//   d  = axis being sliced (0=X, 1=Y, 2=Z)
//   u  = (d+1)%3  — "width"  direction within the face
//   v  = (d+2)%3  — "height" direction within the face
//
// Face detection rule (mask)
//   b0 = block at current voxel, b1 = block one step in +d
//   Face appears only when exactly ONE of the two is solid.
//   Two different solid types share a hidden internal boundary → no face.
//
// Merge rule (greedy)
//   Two adjacent mask cells merge into one quad only when their FaceInfo
//   is IDENTICAL — meaning same block, same outward normal, AND same tex_layer.
//   Storing tex_layer in FaceInfo makes it impossible to merge a grass top
//   (tex 2) with a grass side (tex 3) even if the struct fields happen to
//   collide in a future block type redesign.

fn generate_greedy_mesh(
    _entity: Entity,
    chunk_pos: IVec3,
    world: &ChunkMeshInputData,
    fluid_pass: bool,
    out:   &mut MeshData,
    is_smooth_lighting: bool,
) {
    if fluid_pass {
        generate_fluid_mesh(chunk_pos, world, out);
        return;
    }

    let chunk_size_i = CHUNK_SIZE as i32;

    for d in 0..3usize {
        let (u, v) = match d {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };

        let mut q = [0i32; 3];
        q[d] = 1;

        let mask_len = (CHUNK_SIZE * CHUNK_SIZE) as usize;
        let mut mask = vec![None::<FaceInfo>; mask_len];

        // 🚀 雙向獨立法線切面掃描 (Two-Way Directional Slice Pass)：
        // 分別處理 normal_dir = +1 與 -1，使樹葉 (OakLeaves) 能享有正統 Fancy Leaves 茂密內部渲染，杜絕空心穿透！
        for normal_dir in [1i32, -1i32] {
            for slice in -1..chunk_size_i {
                let mut n = 0usize;
                for j in 0..chunk_size_i {
                    for i in 0..chunk_size_i {
                        let mut x = [0i32; 3];
                        x[d] = slice;
                        x[u] = i;
                        x[v] = j;

                        let gp0 = chunk_pos * chunk_size_i + IVec3::new(x[0], x[1], x[2]);
                        let gp1 = chunk_pos * chunk_size_i + IVec3::new(x[0] + q[0], x[1] + q[1], x[2] + q[2]);
                        
                        let b0 = world.get_block_global(gp0);
                        let b1 = world.get_block_global(gp1);

                        let (gp_air, block, normal) = if normal_dir == 1 {
                            // b0 朝向 b1 繪製 (+1 面)
                            let draws = (b0 != BlockType::Air && !b0.is_torch())
                                && (b1 == BlockType::Air || b1.is_torch() || !b1.is_opaque() || (b0.is_leaves() && b1.is_leaves()))
                                && !(b0 == b1 && (b0 == BlockType::Glass || b0 == BlockType::Ice));
                            if draws && slice >= 0 {
                                (if b1.is_leaves() { gp0 } else { gp1 }, b0, 1)
                            } else {
                                (IVec3::ZERO, BlockType::Air, 0)
                            }
                        } else {
                            // b1 朝向 b0 繪製 (-1 面)
                            let draws = (b1 != BlockType::Air && !b1.is_torch())
                                && (b0 == BlockType::Air || b0.is_torch() || !b0.is_opaque() || (b0.is_leaves() && b1.is_leaves()))
                                && !(b0 == b1 && (b0 == BlockType::Glass || b0 == BlockType::Ice));
                            if draws && slice < chunk_size_i - 1 {
                                (if b0.is_leaves() { gp1 } else { gp0 }, b1, -1)
                            } else {
                                (IVec3::ZERO, BlockType::Air, 0)
                            }
                        };

                    if block != BlockType::Air {
                        let tex_layer = get_texture_layer(block, d, normal);
                        let (sky_lights, block_lights) = if is_smooth_lighting {
                            let get_smooth_light = |cu: i32, cv: i32| -> (u8, u8) {
                                let mut s_sum = 0;
                                let mut b_sum = 0;
                                for du in (cu - 1)..=cu {
                                    for dv in (cv - 1)..=cv {
                                        let mut offset = [0i32; 3];
                                        offset[u] = du;
                                        offset[v] = dv;
                                        let sample_p = gp_air + IVec3::new(offset[0], offset[1], offset[2]);
                                        let (sl, bl) = world.get_light_global(sample_p);
                                        s_sum += sl as u32;
                                        b_sum += bl as u32;
                                    }
                                }
                                ((s_sum / 4) as u8, (b_sum / 4) as u8)
                            };
                            let l00 = get_smooth_light(0, 0);
                            let l10 = get_smooth_light(1, 0);
                            let l11 = get_smooth_light(1, 1);
                            let l01 = get_smooth_light(0, 1);
                            (
                                [l00.0, l10.0, l11.0, l01.0],
                                [l00.1, l10.1, l11.1, l01.1]
                            )
                        } else {
                            let l = world.get_light_global(gp_air);
                            ([l.0, l.0, l.0, l.0], [l.1, l.1, l.1, l.1])
                        };

                        mask[n] = Some(FaceInfo {
                            block,
                            normal,
                            tex_layer,
                            sky_lights,
                            block_lights,
                            y_offset_down: 0,
                        });
                    } else {
                        mask[n] = None;
                    }
                    n += 1;
                }
            }

            let face_coord = slice + 1;
            let mut n = 0usize;
            for j in 0..CHUNK_SIZE {
                let mut i = 0i32;
                while i < CHUNK_SIZE {
                    if let Some(face) = mask[n] {
                        let mut w = 1i32;
                        let mut h = 1i32;

                        let is_uniform = face.sky_lights[0] == face.sky_lights[1]
                            && face.sky_lights[1] == face.sky_lights[2]
                            && face.sky_lights[2] == face.sky_lights[3]
                            && face.block_lights[0] == face.block_lights[1]
                            && face.block_lights[1] == face.block_lights[2]
                            && face.block_lights[2] == face.block_lights[3];

                        if !is_smooth_lighting || is_uniform {
                            // 均勻光照表面（平原日光、夜間無光、洞穴深處等佔比 90% 以上之廣袤區域）：
                            // 完全安全地進行最大貪婪矩形合併 (Greedy Merging)，保持極致渲染效能
                            while i + w < CHUNK_SIZE {
                                if let Some(next) = mask[n + w as usize] {
                                    if next == face {
                                        w += 1;
                                    } else {
                                        break;
                                    }
                                } else {
                                    break;
                                }
                            }

                            'outer: while j + h < CHUNK_SIZE {
                                for k in 0..w {
                                    if let Some(curr) = mask[n + (h * CHUNK_SIZE + k) as usize] {
                                        if curr != face {
                                            break 'outer;
                                        }
                                    } else {
                                        break 'outer;
                                    }
                                }
                                h += 1;
                            }
                        }
                        // 🚀 關鍵修復：若啟用平滑光照且面片具有光照梯度 (is_smooth_lighting && !is_uniform，如火把光暈周遭、AO 陰影邊角)：
                        // 嚴格維持 w=1, h=1 逐體素獨立面片，絕不進行跨方塊合併！
                        // 過去因在 h 方向漏檢 block_lights 並嘗試跨光階合併，導致中間頂點光照被粗暴抹除，
                        // 在相鄰列邊界產生嚴重的光階斷層、矩形割裂縫與巨大對角線陰影褶痕。
                        // 維持 1x1 確保所有頂點光照在相鄰方塊間 100% 連續平滑無縫插值！

                        let mut x    = [0i32; 3];
                        x[d] = face_coord;
                        x[u] = i;
                        x[v] = j;

                        let mut du = [0i32; 3]; du[u] = w;
                        let mut dv = [0i32; 3]; dv[v] = h;

                        let v1 = [ x[0]             as f32,  x[1]             as f32,  x[2]             as f32];
                        let v2 = [(x[0]+du[0])       as f32, (x[1]+du[1])       as f32, (x[2]+du[2])       as f32];
                        let v3 = [(x[0]+du[0]+dv[0]) as f32, (x[1]+du[1]+dv[1]) as f32, (x[2]+du[2]+dv[2]) as f32];
                        let v4 = [(x[0]+dv[0])       as f32, (x[1]+dv[1])       as f32, (x[2]+dv[2])       as f32];

                        let normal_vec = match d {
                            0 => [face.normal as f32, 0.0, 0.0],
                            1 => [0.0, face.normal as f32, 0.0],
                            _ => [0.0, 0.0, face.normal as f32],
                        };

                        let mut rev = face.normal < 0;
                        if d == 1 { rev = !rev; }

                        let merged_sky_lights = face.sky_lights;
                        let merged_block_lights = face.block_lights;

                        push_quad(
                            out,
                            v1, v2, v3, v4,
                            normal_vec,
                            [1.0, 1.0, 1.0, 1.0],
                            face.tex_layer,
                            merged_sky_lights,
                            merged_block_lights,
                            face.y_offset_down,
                            w, h,
                            rev,
                            d,
                        );

                        for l in 0..h {
                            for k in 0..w {
                                mask[n + (l * CHUNK_SIZE + k) as usize] = None;
                            }
                        }

                        i += w;
                        n += w as usize;
                    } else {
                        i += 1;
                        n += 1;
                    }
                }
            }
        }
    }
}

    // 🚀 生成火把的獨立幾何體 (Slim Torch Model)
    for z in 0..32 {
        for y in 0..32 {
            for x in 0..32 {
                let gp = chunk_pos * 32 + IVec3::new(x, y, z);
                let block = world.get_block_global(gp);
                if block.is_torch() {
                    push_torch_quads(out, world, gp, x, y, z, block);
                }
            }
        }
    }
}

fn push_fluid_quad(
    out: &mut MeshData,
    base_gp: IVec3,
    world: &ChunkMeshInputData,
    x: i32, _y: i32, z: i32,
    face_id: u8,
    y_coords: [i32; 4],
    offsets: [u8; 4],
    flip_diagonal: bool,
    flow: [f32; 2],
) {
    let (v1, v2, v3, v4) = match face_id {
        0 => ( [x+1, y_coords[0], z+1], [x+1, y_coords[1], z], [x+1, y_coords[2], z], [x+1, y_coords[3], z+1] ), // +X
        1 => ( [x, y_coords[0], z], [x, y_coords[1], z+1], [x, y_coords[2], z+1], [x, y_coords[3], z] ),         // -X
        2 => ( [x, y_coords[0], z+1], [x+1, y_coords[1], z+1], [x+1, y_coords[2], z], [x, y_coords[3], z] ),     // +Y
        3 => ( [x, y_coords[0], z], [x+1, y_coords[1], z], [x+1, y_coords[2], z+1], [x, y_coords[3], z+1] ),     // -Y
        4 => ( [x+1, y_coords[0], z+1], [x, y_coords[1], z+1], [x, y_coords[2], z+1], [x+1, y_coords[3], z+1] ), // +Z
        5 => ( [x, y_coords[0], z], [x+1, y_coords[1], z], [x+1, y_coords[2], z], [x, y_coords[3], z] ),         // -Z
        _ => unreachable!(),
    };

    // let tex_layer = 4u32; // water_still (現在由 Shader 內部寫死以騰出 bit 給 y_offset_down)
    let base = out.0.len() as u32;

    for (i, v) in [v1, v2, v3, v4].iter().enumerate() {
        let vx = v[0];
        let vy = v[1];
        let vz = v[2];
        let y_offset_down = offsets[i] as u32;

        // 🚀 邊界頂點雙軌光照平滑校準 (Vertex Ambient Dual-Light Averaging)
        let (dx_min, dx_max, dy_min, dy_max, dz_min, dz_max) = match face_id {
            0 => (0, 0, -1, 0, -1, 0), // +X
            1 => (-1,-1, -1, 0, -1, 0), // -X
            2 => (-1, 0, 0, 0, -1, 0),  // +Y
            3 => (-1, 0, -1,-1, -1, 0), // -Y
            4 => (-1, 0, -1, 0, 0, 0),  // +Z
            5 => (-1, 0, -1, 0, -1,-1), // -Z
            _ => unreachable!(),
        };
        
        let mut sky_light_sum = 0;
        let mut block_light_sum = 0;
        for dx in dx_min..=dx_max {
            for dy in dy_min..=dy_max {
                for dz in dz_min..=dz_max {
                    let sample_gp = base_gp + IVec3::new(vx + dx, vy + dy, vz + dz);
                    let (sl, bl) = world.get_light_global(sample_gp);
                    sky_light_sum += sl as u32;
                    block_light_sum += bl as u32;
                }
            }
        }
        let smooth_sky_light = (sky_light_sum / 4).min(15) as u8;
        let smooth_block_light = (block_light_sum / 4).min(15) as u8;

        let packed: u32 = (((vx as u32) & 0x3F) + ((vy as u32) & 0x3F) * 33 + ((vz as u32) & 0x3F) * 1089)
                        | ((face_id as u32 & 0x07) << 16)
                        | ((y_offset_down & 0x07) << 19)
                        | (((smooth_block_light as u32) & 0x0F) << 24)
                        | (((smooth_sky_light as u32) & 0x0F) << 28);
                        
        out.0.push(packed);
        out.2.push(flow);
        out.3.push(4u32); // water_still texture layer
    }

    let indices = match face_id {
        0 => [0, 1, 2, 0, 2, 3], 
        1 => [0, 1, 2, 0, 2, 3], 
        2 => if flip_diagonal { [1, 2, 3, 1, 3, 0] } else { [0, 1, 2, 0, 2, 3] }, 
        3 => [0, 1, 2, 0, 2, 3], 
        4 => [0, 2, 1, 0, 3, 2], 
        5 => [0, 2, 1, 0, 3, 2], 
        _ => unreachable!(),
    };

    out.1.extend_from_slice(&[
        base + indices[0], base + indices[1], base + indices[2],
        base + indices[3], base + indices[4], base + indices[5],
    ]);
}

fn generate_fluid_mesh(
    chunk_pos: IVec3,
    world: &ChunkMeshInputData,
    out: &mut MeshData,
) {
    let chunk_size_i = CHUNK_SIZE as i32;
    let base_gp = chunk_pos * chunk_size_i;

    for y in 0..chunk_size_i {
        for z in 0..chunk_size_i {
            for x in 0..chunk_size_i {
                let gp = base_gp + IVec3::new(x, y, z);
                let b0 = world.get_block_global(gp);
                let raw_f0_base = world.get_fluid_global(gp);
                let is_source0 = (raw_f0_base & 0x80) != 0;
                let f0 = raw_f0_base & 0x0F;
                
                if !(b0 == BlockType::Air && f0 > 0) {
                    continue;
                }

                // 【垂直落水獨立柱狀】：只要上方有水，就強制呈現筆直的垂直柱狀，不與平地拉扯
                let is_waterfall_column = (world.get_fluid_global(gp + IVec3::Y) & 0x0F) > 0;

                let get_corner_offset = |cx: i32, cz: i32| -> u8 {
                    if is_source0 {
                        return 0; // 🚀 剛性繞過：無限水源強制滿格 (offset 0)，維持完美立方體
                    }
                    if is_waterfall_column {
                        return 0; // 垂直落水強制滿格
                    }

                    // 🚀 核心防線：為了保證左右牆壁鏡像對稱，f0 必須是該頂點四周的「最高真實水位」，
                    // 這樣無論是從左邊的方塊還是右邊的方塊呼叫，這個頂點算出的 f0 都會絕對一致，徹底消除歪斜！
                    let mut max_fluid = 0;
                    for (dx, dz) in [(0,0), (-1,0), (0,-1), (-1,-1)] {
                        let ngp = base_gp + IVec3::new(cx + dx, y, cz + dz);
                        let raw_f = world.get_fluid_global(ngp);
                        let f = raw_f & 0x0F;
                        let n_is_source = (raw_f & 0x80) != 0;
                        let raw_f_above = world.get_fluid_global(ngp + IVec3::Y);
                        let n_is_waterfall_column = (raw_f_above & 0x0F) > 0;

                        if n_is_source || n_is_waterfall_column {
                            return 0; // 只要有任何一角是無限水源或垂直落水柱，剛性強制滿格 (offset 0)
                        }
                        if f > max_fluid {
                            max_fluid = f;
                        }
                    }
                    let f0 = max_fluid;

                    let mut fluid_sum = 0.0;
                    let mut valid_water_count = 0.0;

                    for (dx, dz) in [(0,0), (-1,0), (0,-1), (-1,-1)] {
                        let ngp = base_gp + IVec3::new(cx + dx, y, cz + dz);
                        
                        // 2. 動態流體分母演算法：消滅先凹陷 Bug
                        let b = world.get_block_global(ngp);
                        let raw_f = world.get_fluid_global(ngp);
                        let f = raw_f & 0x0F;

                        if b.is_solid() {
                            // 鄰居是固體：虛擬水位複製本體 f0
                            fluid_sum += f0 as f32;
                            valid_water_count += 1.0;
                        } else if f > 0 {
                            // 鄰居是流動水：正常累加
                            fluid_sum += f as f32;
                            valid_water_count += 1.0;
                        }
                        // 鄰居是空氣 (f == 0)：直接 skip，不累加水位，絕對不准增加分母
                    }

                    if valid_water_count > 0.0 {
                        let corner_height = fluid_sum / valid_water_count;
                        let off = 8.0 - corner_height;
                        off.clamp(0.0, 7.0) as u8
                    } else {
                        7 // valid_water_count == 0.0，強制限制在 7 防止 3-bit 溢位 (8 & 0x07 == 0 導致尖刺爆炸)
                    }
                };

                let nw_off = get_corner_offset(x, z);
                let ne_off = get_corner_offset(x + 1, z);
                let sw_off = get_corner_offset(x, z + 1);
                let se_off = get_corner_offset(x + 1, z + 1);


                let check_face = |ngp: IVec3, face_idx: usize| -> bool {
                    let nb = world.get_block_global(ngp);
                    let nf = world.get_fluid_global(ngp) & 0x0F;
                    
                    // 1. 頂面 (Top Face) 專屬邏輯
                    if face_idx == 2 {
                        // 正上方也是水，隱藏內側面
                        if nf > 0 {
                            return false;
                        }
                        // 唯二防閃爍特權：滿格水源且上方是固體，隱藏頂面防止 Z-Fighting
                        if f0 == 8 && nb.is_solid() {
                            return false;
                        }
                        // 🚀 其他情況（一格高隧道內流動水）絕對必須渲染！
                        return true;
                    }

                    // 2. 側面與底面：若隔壁是固體，隱藏網格
                    if nb.is_solid() {
                        return false;
                    }

                    // 3. 底面 (Bottom Face) 專屬邏輯
                    if face_idx == 3 {
                        return nf == 0;
                    }

                    // 4. 側面 (Side Faces) 專屬邏輯
                    // 跨 Y 軸垂直斷層縫合線
                    let neighbor_is_waterfall = (world.get_fluid_global(ngp + IVec3::Y) & 0x0F) > 0;
                    nf == 0 || (is_waterfall_column != neighbor_is_waterfall)
                };

                let h_nw = nw_off as i32;
                let h_se = se_off as i32;
                let h_ne = ne_off as i32;
                let h_sw = sw_off as i32;
                
                let diff_a = (h_nw - h_se).abs();
                let diff_b = (h_ne - h_sw).abs();
                let flip_diagonal = diff_a > diff_b;

                let nf_px = world.get_fluid_global(gp + IVec3::X) & 0x0F;
                let nf_nx = world.get_fluid_global(gp - IVec3::X) & 0x0F;
                let nf_pz = world.get_fluid_global(gp + IVec3::Z) & 0x0F;
                let nf_nz = world.get_fluid_global(gp - IVec3::Z) & 0x0F;

                let flow_x = (nf_px as f32) - (nf_nx as f32);
                let flow_z = (nf_pz as f32) - (nf_nz as f32);
                let mut flow_vec = bevy::math::Vec2::new(flow_x, flow_z);
                
                if flow_vec.length_squared() > 0.001 {
                    flow_vec = flow_vec.normalize();
                } else {
                    flow_vec = bevy::math::Vec2::ZERO;
                }
                let top_flow = [flow_vec.x, flow_vec.y];
                // For side faces, we use positive V = down.
                // world_uv for side faces uses -y for V.
                // If we want it to flow down (negative Y direction),
                // V should decrease? Wait.
                // world_uv = vec2(z, -y).
                // We want to sample higher Y (smaller -y).
                // So we want V to DECREASE over time.
                // animated_uv = world_uv + time * flow.
                // So flow for V should be NEGATIVE!
                let side_flow = [0.0, -1.0];

                let get_side_anchors = |nf: u8| -> (i32, u8) {
                    if nf == 0 {
                        (y, 0)
                    } else {
                        (y + 1, crate::config::MAX_FLUID_LEVEL - nf)
                    }
                };

                let (y_bot_px, off_px) = get_side_anchors(nf_px);
                let (y_bot_nx, off_nx) = get_side_anchors(nf_nx);
                let (y_bot_pz, off_pz) = get_side_anchors(nf_pz);
                let (y_bot_nz, off_nz) = get_side_anchors(nf_nz);

                if check_face(gp + IVec3::X, 0) {
                    push_fluid_quad(out, base_gp, world, x, y, z, 0, [y_bot_px, y_bot_px, y+1, y+1], [off_px, off_px, ne_off, se_off], false, side_flow);
                }
                if check_face(gp - IVec3::X, 1) {
                    push_fluid_quad(out, base_gp, world, x, y, z, 1, [y_bot_nx, y_bot_nx, y+1, y+1], [off_nx, off_nx, sw_off, nw_off], false, side_flow);
                }
                if check_face(gp + IVec3::Y, 2) {
                    push_fluid_quad(out, base_gp, world, x, y, z, 2, [y+1, y+1, y+1, y+1], [sw_off, se_off, ne_off, nw_off], flip_diagonal, top_flow);
                }
                if check_face(gp - IVec3::Y, 3) {
                    push_fluid_quad(out, base_gp, world, x, y, z, 3, [y+1, y+1, y+1, y+1], [7, 7, 7, 7], false, side_flow);
                }
                if check_face(gp + IVec3::Z, 4) {
                    push_fluid_quad(out, base_gp, world, x, y, z, 4, [y_bot_pz, y_bot_pz, y+1, y+1], [off_pz, off_pz, sw_off, se_off], false, side_flow);
                }
                if check_face(gp - IVec3::Z, 5) {
                    push_fluid_quad(out, base_gp, world, x, y, z, 5, [y_bot_nz, y_bot_nz, y+1, y+1], [off_nz, off_nz, ne_off, nw_off], false, side_flow);
                }
            }
        }
    }
}

/// 構建用於 UI 物品欄（Hotbar / Inventory）與 3D 物理掉落物的獨立體素網格。
///
/// 採用與區塊貪婪網格生成器完全一致的座標系、頂點位元壓縮（Packed Format）與頂點繞行法（Winding Order），
/// 支援傳入自訂天空光（sky_light）與方塊光（block_light），使掉落物能真實融入世界環境光照。
pub fn build_single_voxel_mesh_with_light(block: BlockType, sky_light: u8, block_light: u8) -> Mesh {
    let mut bucket = empty_mesh();
    if block == BlockType::Air {
        return Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    }

    if block.is_torch() {
        // 🔥 火把特化幾何：使用程序化頂點解算，並進行雙面渲染以確保在所有角度清晰可見
        push_single_torch_mesh(&mut bucket, block);
    } else {
        // 標準 1x1x1 體素方塊：逐軸解算 6 個獨立面，嚴格遵循與區塊網格化一致之 (u, v) 切線空間與 CCW 正確環繞
        for d in 0..3usize {
            let (u, v) = match d {
                0 => (1, 2), // d=0 (X-face): u=Y, v=Z
                1 => (0, 2), // d=1 (Y-face): u=X, v=Z
                _ => (0, 1), // d=2 (Z-face): u=X, v=Y
            };

            for normal_val in [1i32, -1i32] {
                let normal_vec = match d {
                    0 => [normal_val as f32, 0.0, 0.0],
                    1 => [0.0, normal_val as f32, 0.0],
                    2 => [0.0, 0.0, normal_val as f32],
                    _ => [0.0, 0.0, 0.0],
                };

                let tex_layer = get_texture_layer(block, d, normal_val);
                let sky_lights = [sky_light, sky_light, sky_light, sky_light];
                let block_lights = [block_light, block_light, block_light, block_light];

                let mut x = [0i32; 3];
                x[d] = if normal_val > 0 { 1 } else { 0 };

                let mut du = [0i32; 3];
                du[u] = 1;
                let mut dv = [0i32; 3];
                dv[v] = 1;

                let v1 = [x[0] as f32, x[1] as f32, x[2] as f32];
                let v2 = [(x[0] + du[0]) as f32, (x[1] + du[1]) as f32, (x[2] + du[2]) as f32];
                let v3 = [(x[0] + du[0] + dv[0]) as f32, (x[1] + du[1] + dv[1]) as f32, (x[2] + du[2] + dv[2]) as f32];
                let v4 = [(x[0] + dv[0]) as f32, (x[1] + dv[1]) as f32, (x[2] + dv[2]) as f32];

                // 繞行方向與貪婪網格算法嚴格對齊：
                // 當 d=1 (Y-face) 時，du × dv = X × Z = -Y，因此需要反轉 rev 以維持 CCW 朝外法線
                let mut rev = normal_val < 0;
                if d == 1 {
                    rev = !rev;
                }

                push_quad(
                    &mut bucket,
                    v1, v2, v3, v4,
                    normal_vec,
                    [1.0, 1.0, 1.0, 1.0],
                    tex_layer,
                    sky_lights,
                    block_lights,
                    0,
                    1, 1,
                    rev, d,
                );
            }
        }
    }

    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    let positions = vec![[0.0, 0.0, 0.0]; bucket.0.len()]; // dummy positions for Bevy AABB calculation

    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(ATTRIBUTE_PACKED_DATA, bucket.0);
    mesh.insert_attribute(ATTRIBUTE_FLOW_VECTOR, bucket.2);
    mesh.insert_attribute(ATTRIBUTE_TEX_INDEX, bucket.3);
    mesh.insert_indices(Indices::U32(bucket.1));
    mesh
}

#[inline(always)]
pub fn build_single_voxel_mesh(block: BlockType) -> Mesh {
    build_single_voxel_mesh_with_light(block, 15, 15)
}

/// 構建 3D 物品掉落物網格 (Item Drop Mesh)
/// 支援方塊多面紋理以及木棍、燧石、斧頭等獨立物品專屬材質層級 (Layer 14..=20)，
/// 同時精準綁定初始環境光，消滅生成瞬間極亮閃白的破綻！
pub fn build_item_drop_mesh(item_type: crate::item::ItemType, sky_light: u8, block_light: u8) -> Mesh {
    use crate::item::ItemType;
    if let Some(block) = item_type.to_block() {
        return build_single_voxel_mesh_with_light(block, sky_light, block_light);
    }

    // 專屬物品材質映射 (TEXTURES index 14..=20)
    let tex_layer = match item_type {
        ItemType::Stick => 14,
        ItemType::Flint => 15,
        ItemType::FlintAxeHead | ItemType::FlintPickaxeHead | ItemType::FlintShovelHead | ItemType::FlintKnifeBlade => 15,
        ItemType::Coal => 16,
        ItemType::IronIngot => 17,
        ItemType::WoodenAxe | ItemType::WoodenPickaxe | ItemType::WoodenShovel => 18,
        ItemType::StoneAxe | ItemType::StonePickaxe | ItemType::StoneShovel => 19,
        ItemType::IronAxe | ItemType::IronPickaxe | ItemType::IronShovel => 20,
        ItemType::FlintAxe | ItemType::FlintPickaxe | ItemType::FlintShovel | ItemType::FlintKnife => 15,
        ItemType::UnfiredJug | ItemType::UnfiredBowl => 21, // raw clay layer
        ItemType::CeramicJugEmpty | ItemType::CeramicJugWater | ItemType::CeramicBowl => 34, // terracotta layer
        _ => 0, // Fallback Stone
    };

    let mut bucket = empty_mesh();
    // 🚀 2D 物品掉落物：僅生成頂面 (+Y) 與底面 (-Y) 雙面 Quad，徹底消滅側面 4 邊的貼圖拉伸與鋸齒肋骨階梯！
    let d = 1usize;
    let (u, v) = (0, 2);

    for normal_val in [1i32, -1i32] {
        let normal_vec = [0.0, normal_val as f32, 0.0];
        let sky_lights = [sky_light, sky_light, sky_light, sky_light];
        let block_lights = [block_light, block_light, block_light, block_light];

        let mut x = [0i32; 3];
        x[d] = if normal_val > 0 { 1 } else { 0 };

        let mut du = [0i32; 3]; du[u] = 1;
        let mut dv = [0i32; 3]; dv[v] = 1;

        let v1 = [x[0] as f32, x[1] as f32, x[2] as f32];
        let v2 = [(x[0] + du[0]) as f32, (x[1] + du[1]) as f32, (x[2] + du[2]) as f32];
        let v3 = [(x[0] + du[0] + dv[0]) as f32, (x[1] + du[1] + dv[1]) as f32, (x[2] + du[2] + dv[2]) as f32];
        let v4 = [(x[0] + dv[0]) as f32, (x[1] + dv[1]) as f32, (x[2] + dv[2]) as f32];

        let mut rev = normal_val < 0;
        if d == 1 { rev = !rev; }

        push_quad(
            &mut bucket,
            v1, v2, v3, v4,
            normal_vec,
            [1.0, 1.0, 1.0, 1.0],
            tex_layer,
            sky_lights,
            block_lights,
            0,
            1, 1,
            rev, d,
        );
    }

    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    let positions = vec![[0.0, 0.0, 0.0]; bucket.0.len()];
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(ATTRIBUTE_PACKED_DATA, bucket.0);
    mesh.insert_attribute(ATTRIBUTE_FLOW_VECTOR, bucket.2);
    mesh.insert_attribute(ATTRIBUTE_TEX_INDEX, bucket.3);
    mesh.insert_indices(Indices::U32(bucket.1));
    mesh
}

/// 動態更新單體體素網格頂點的光照數據 (Real-time Mesh Light Update)
pub fn update_single_voxel_mesh_light(mesh: &mut Mesh, sky_light: u8, block_light: u8) {
    if let Some(VertexAttributeValues::Uint32(ref mut data)) = mesh.attribute_mut(ATTRIBUTE_PACKED_DATA) {
        let light_mask = ((block_light as u32 & 0x0F) << 24) | ((sky_light as u32 & 0x0F) << 28);
        for val in data.iter_mut() {
            *val = (*val & 0x00FF_FFFF) | light_mask;
        }
    }
}

/// 構建多體素複合動態網格 (Compound Voxel Mesh)
/// 用於實體化倒木物理 (Falling Trees)、動態殘骸與剛體載具，支援內部接觸面剔除以維持頂級效能。
#[allow(dead_code)]
#[inline(always)]
pub fn build_compound_voxel_mesh(blocks: &[(IVec3, BlockType)]) -> Mesh {
    build_compound_voxel_mesh_with_light(blocks, 15, 0)
}

/// 構建帶有自訂環境雙軌光照 (天空光與方塊光) 之多體素複合動態網格
pub fn build_compound_voxel_mesh_with_light(
    blocks: &[(IVec3, BlockType)],
    sky_light: u8,
    block_light: u8,
) -> Mesh {
    let mut bucket: MeshData = empty_mesh();
    let block_map: std::collections::HashMap<IVec3, BlockType> = blocks.iter().copied().collect();

    for &(local_pos, block) in blocks {
        if block == BlockType::Air {
            continue;
        }

        for d in 0..3usize {
            let (u, v) = match d {
                0 => (1, 2), // d=0 (X-face): u=Y, v=Z
                1 => (0, 2), // d=1 (Y-face): u=X, v=Z
                _ => (0, 1), // d=2 (Z-face): u=X, v=Y
            };

            for normal_val in [1i32, -1i32] {
                let mut dir = [0i32; 3];
                dir[d] = normal_val;
                let neighbor_pos = local_pos + IVec3::from_array(dir);

                // 內部相鄰面剔除：若相鄰方塊為實心不透明方塊，則不繪製接觸面
                if let Some(&n_block) = block_map.get(&neighbor_pos) {
                    if n_block.is_opaque() && block.is_opaque() {
                        continue;
                    }
                }

                let normal_vec = match d {
                    0 => [normal_val as f32, 0.0, 0.0],
                    1 => [0.0, normal_val as f32, 0.0],
                    2 => [0.0, 0.0, normal_val as f32],
                    _ => [0.0, 0.0, 0.0],
                };

                let tex_layer = get_texture_layer(block, d, normal_val);
                let sky_lights = [sky_light, sky_light, sky_light, sky_light];
                let block_lights = [block_light, block_light, block_light, block_light];

                let mut x = [local_pos.x, local_pos.y, local_pos.z];
                x[d] += if normal_val > 0 { 1 } else { 0 };

                let mut du = [0i32; 3]; du[u] = 1;
                let mut dv = [0i32; 3]; dv[v] = 1;

                let v1 = [x[0] as f32, x[1] as f32, x[2] as f32];
                let v2 = [(x[0] + du[0]) as f32, (x[1] + du[1]) as f32, (x[2] + du[2]) as f32];
                let v3 = [(x[0] + du[0] + dv[0]) as f32, (x[1] + du[1] + dv[1]) as f32, (x[2] + du[2] + dv[2]) as f32];
                let v4 = [(x[0] + dv[0]) as f32, (x[1] + dv[1]) as f32, (x[2] + dv[2]) as f32];

                let mut rev = normal_val < 0;
                if d == 1 {
                    rev = !rev;
                }

                push_quad(
                    &mut bucket,
                    v1, v2, v3, v4,
                    normal_vec,
                    [1.0, 1.0, 1.0, 1.0],
                    tex_layer,
                    sky_lights,
                    block_lights,
                    0,
                    1, 1,
                    rev, d,
                );
            }
        }
    }

    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    let positions = vec![[0.0, 0.0, 0.0]; bucket.0.len()];
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(ATTRIBUTE_PACKED_DATA, bucket.0);
    mesh.insert_attribute(ATTRIBUTE_FLOW_VECTOR, bucket.2);
    mesh.insert_attribute(ATTRIBUTE_TEX_INDEX, bucket.3);
    mesh.insert_indices(Indices::U32(bucket.1));
    mesh
}

/// 構建單一火把的 UI 預覽網格（雙面渲染以杜絕任何角度背面剔除漏面）
fn push_single_torch_mesh(bucket: &mut MeshData, block: BlockType) {
    let sky_lights = [15, 15, 15, 15];
    let block_lights = [15, 15, 15, 15];
    let v_base = [0.0f32, 0.0, 0.0];

    for d in 0..3usize {
        for normal_val in [1i32, -1i32] {
            let normal_vec = match d {
                0 => [normal_val as f32, 0.0, 0.0],
                1 => [0.0, normal_val as f32, 0.0],
                2 => [0.0, 0.0, normal_val as f32],
                _ => [0.0, 0.0, 0.0],
            };

            let tex_layer = get_texture_layer(block, d, normal_val);

            // 雙面渲染：推入正面與背面，使得在任何角度觀察均能完整顯色
            for rev in [false, true] {
                let start_len = bucket.2.len();
                push_quad(
                    bucket,
                    v_base, v_base, v_base, v_base,
                    normal_vec,
                    [1.0, 1.0, 1.0, 1.0],
                    tex_layer,
                    sky_lights,
                    block_lights,
                    0,
                    1, 1,
                    rev, d,
                );
                for i in start_len..bucket.2.len() {
                    bucket.2[i] = [0.0, 0.0];
                }
            }
        }
    }
}

pub fn push_torch_quads(
    out: &mut MeshData,
    world: &ChunkMeshInputData,
    gp: IVec3,
    x: i32,
    y: i32,
    z: i32,
    torch_type: BlockType,
) {
    let block = BlockType::Torch; // always use Torch texture
    
    let b_lights = world.get_light_global(gp);
    let sl = b_lights.0;
    let sky_lights = [sl, sl, sl, sl];
    // 🔥 火把本體 Fullbright：頂點光照鎖定 15 級滿亮，永不受環境衰減
    let block_lights: [u8; 4] = [15, 15, 15, 15];

    let w0 = 0.0;
    let w1 = 1.0;
    let h0 = 0.0;
    let h1 = 1.0;

    let faces = [
        (0, false, [w1, h0, w1], [w1, h1, w1], [w1, h1, w0], [w1, h0, w0], [1.0, 0.0, 0.0]),
        (0, true,  [w0, h0, w0], [w0, h1, w0], [w0, h1, w1], [w0, h0, w1], [-1.0, 0.0, 0.0]),
        (1, false, [w0, h1, w0], [w0, h1, w1], [w1, h1, w1], [w1, h1, w0], [0.0, 1.0, 0.0]),
        (1, true,  [w0, h0, w1], [w0, h0, w0], [w1, h0, w0], [w1, h0, w1], [0.0, -1.0, 0.0]),
        (2, false, [w0, h0, w1], [w1, h0, w1], [w1, h1, w1], [w0, h1, w1], [0.0, 0.0, 1.0]),
        (2, true,  [w1, h0, w0], [w0, h0, w0], [w0, h1, w0], [w1, h1, w0], [0.0, 0.0, -1.0]),
    ];

    let flow = match torch_type {
        BlockType::TorchWallN => [0.0, -1.0], // attached to North wall, torch sticks out South? Let's use flow as the direction of the wall.
        BlockType::TorchWallS => [0.0, 1.0],
        BlockType::TorchWallE => [1.0, 0.0],
        BlockType::TorchWallW => [-1.0, 0.0],
        _ => [0.0, 0.0],
    };

    for (d, rev, _v1, _v2, _v3, _v4, n_vec) in faces {
        let normal_val = if rev { -1 } else { 1 };
        let tex_layer = get_texture_layer(block, d as usize, normal_val);
        
        let v_base = [x as f32, y as f32, z as f32];

        // 正面 (Front face - 正常繞行)
        let start_len = out.2.len();
        push_quad(
            out,
            v_base, v_base, v_base, v_base,
            n_vec,
            [1.0, 1.0, 1.0, 1.0],
            tex_layer,
            sky_lights,
            block_lights,
            0,
            1, 1,
            false, d as usize
        );
        for i in start_len..out.2.len() {
            out.2[i] = flow;
        }

        // 背面 (Back face - 翻轉繞行，使雙面皆可見)
        let start_len2 = out.2.len();
        push_quad(
            out,
            v_base, v_base, v_base, v_base,
            n_vec,
            [1.0, 1.0, 1.0, 1.0],
            tex_layer,
            sky_lights,
            block_lights,
            0,
            1, 1,
            true, d as usize
        );
        for i in start_len2..out.2.len() {
            out.2[i] = flow;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_single_voxel_mesh_air() {
        let mesh = build_single_voxel_mesh(BlockType::Air);
        assert_eq!(mesh.count_vertices(), 0);
        assert!(mesh.indices().is_none());
    }

    #[test]
    fn test_build_single_voxel_mesh_oak_log() {
        let mesh = build_single_voxel_mesh(BlockType::OakLog);
        assert_eq!(mesh.count_vertices(), 24); // 6 faces * 4 vertices

        let indices = mesh.indices().expect("Indices must exist");
        assert_eq!(indices.len(), 36); // 6 faces * 2 triangles * 3 vertices

        // Verify packed data attributes
        let packed_attr = mesh.attribute(ATTRIBUTE_PACKED_DATA).expect("Packed attribute exists");
        let packed_data: &[u32] = match packed_attr {
            bevy::render::mesh::VertexAttributeValues::Uint32(v) => v,
            _ => panic!("Expected Uint32 format"),
        };
        assert_eq!(packed_data.len(), 24);

        let tex_attr = mesh.attribute(ATTRIBUTE_TEX_INDEX).expect("Tex index attribute exists");
        let tex_data: &[u32] = match tex_attr {
            bevy::render::mesh::VertexAttributeValues::Uint32(v) => v,
            _ => panic!("Expected Uint32 format for ATTRIBUTE_TEX_INDEX"),
        };
        assert_eq!(tex_data.len(), 24);

        // Check that all 6 face IDs (0..=5) are covered
        let mut face_seen = [false; 6];
        for (&packed, &tex_layer) in packed_data.iter().zip(tex_data.iter()) {
            let face_id = ((packed >> 16) & 0x07) as usize;
            assert!(face_id < 6);
            face_seen[face_id] = true;

            // OakLog: Top (+Y, face_id 2) = 6, Bottom (-Y, face_id 3) = 6, Sides (0, 1, 4, 5) = 5
            if face_id == 2 || face_id == 3 {
                assert_eq!(tex_layer, 6, "Oak log top/bottom must use texture layer 6");
            } else {
                assert_eq!(tex_layer, 5, "Oak log sides must use texture layer 5");
            }
        }
        assert!(face_seen.iter().all(|&seen| seen), "All 6 faces must be present in single voxel mesh");
    }

    #[test]
    fn test_build_single_voxel_mesh_torch() {
        let mesh = build_single_voxel_mesh(BlockType::Torch);
        // Double-sided rendering: 6 faces * 2 sides * 4 vertices = 48 vertices
        assert_eq!(mesh.count_vertices(), 48);

        let indices = mesh.indices().expect("Indices must exist");
        assert_eq!(indices.len(), 72); // 48 / 4 * 6 = 72 indices

        let tex_attr = mesh.attribute(ATTRIBUTE_TEX_INDEX).expect("Tex index attribute exists");
        let tex_data: &[u32] = match tex_attr {
            bevy::render::mesh::VertexAttributeValues::Uint32(v) => v,
            _ => panic!("Expected Uint32 format for ATTRIBUTE_TEX_INDEX"),
        };

        for &tex_layer in tex_data {
            assert_eq!(tex_layer, 13, "Torch must use texture layer 13");
        }
    }

    #[test]
    fn test_fluid_mesh_dual_lighting_packing() {
        let chunk_pos = IVec3::ZERO;
        let mut blocks = [const { None }; 27];
        let mut fluids = [const { None }; 27];
        let mut lights = [const { None }; 27];

        let center_idx = 13; // (0, 0, 0) chunk in 3x3x3: (0+1)*9 + (0+1)*3 + (0+1) = 13
        blocks[center_idx] = Some(std::sync::Arc::new(crate::world::generator::ChunkBuffer {
            blocks: [BlockType::Air; 32768],
        }));

        let mut fluid_arr = [0u8; 32768];
        let idx = crate::utils::math::voxel_pos_to_index(10, 10, 10);
        fluid_arr[idx] = 8 | 0x80; // Source block (level 8)
        fluids[center_idx] = Some(std::sync::Arc::new(fluid_arr));

        let mut light_buf = crate::world::chunk::ChunkLightBuffer::default();
        for i in 0..32768 {
            light_buf.set_sky_light(i, 15);
            light_buf.set_block_light(i, 0);
        }
        lights[center_idx] = Some(std::sync::Arc::new(light_buf));

        let input_data = ChunkMeshInputData {
            chunk_pos,
            blocks,
            fluids,
            lights,
            surface_heights: Some(Box::new([100; 1156])),
        };

        let mut out = empty_mesh();
        generate_fluid_mesh(chunk_pos, &input_data, &mut out);

        assert!(!out.0.is_empty(), "Fluid mesh vertices should be generated");
        for &packed in &out.0 {
            let sky_light = (packed >> 28) & 0x0F;
            let block_light = (packed >> 24) & 0x0F;
            // 天空光應維持 15 滿亮
            assert_eq!(sky_light, 15, "Sky light should be 15 on surface");
            // 方塊光在無光源時必須嚴格為 0，不得被天空光污染寫入 15
            assert_eq!(block_light, 0, "Block light must be 0 without any light source nearby");
        }
    }

    #[test]
    fn test_quad_diagonal_flip_on_lighting_gradient() {
        let mut bucket: MeshData = empty_mesh();
        let v1 = [0.0, 0.0, 0.0];
        let v2 = [1.0, 0.0, 0.0];
        let v3 = [1.0, 1.0, 0.0];
        let v4 = [0.0, 1.0, 0.0];
        let normal = [0.0, 0.0, 1.0];

        // 1. 均勻光照 (0, 0, 0, 0)：不觸發翻轉，維持 [0, 1, 2, 0, 2, 3]
        push_quad(
            &mut bucket,
            v1, v2, v3, v4,
            normal,
            [1.0; 4],
            0,
            [10, 10, 10, 10],
            [0, 0, 0, 0],
            0, 1, 1,
            false, 2,
        );
        assert_eq!(&bucket.1[0..6], &[0, 1, 2, 0, 2, 3]);

        // 2. 異向暗角梯度：頂點 0, 2 為暗 (0)，頂點 1, 3 為亮 (12)
        // (l0 + l2 = 0) < (l1 + l3 = 24) -> 觸發對角線翻轉，生成 [base+0, base+1, base+3, base+1, base+2, base+3]
        let base = bucket.0.len() as u32;
        push_quad(
            &mut bucket,
            v1, v2, v3, v4,
            normal,
            [1.0; 4],
            0,
            [0, 12, 0, 12],
            [0, 0, 0, 0],
            0, 1, 1,
            false, 2,
        );
        assert_eq!(&bucket.1[6..12], &[base, base + 1, base + 3, base + 1, base + 2, base + 3]);
    }

    #[test]
    fn test_greedy_mesh_preserves_1x1_quads_on_lighting_gradient() {
        let chunk_pos = IVec3::new(0, 0, 0);
        let mut blocks = [const { None }; 27];
        let fluids = [const { None }; 27];
        let mut lights = [const { None }; 27];
        let center_idx = 13;

        let mut block_buf = crate::world::generator::ChunkBuffer { blocks: [BlockType::Air; 32768] };
        // 在 y=10 放置 2 個相鄰的石頭方塊 (x=10, z=10) 與 (x=11, z=10)
        let idx0 = crate::utils::math::voxel_pos_to_index(10, 10, 10);
        let idx1 = crate::utils::math::voxel_pos_to_index(11, 10, 10);
        block_buf.blocks[idx0] = BlockType::Stone;
        block_buf.blocks[idx1] = BlockType::Stone;
        blocks[center_idx] = Some(std::sync::Arc::new(block_buf));

        // 設置非均勻火把光照梯度 (模擬火把光暈)：
        let mut light_buf = crate::world::chunk::ChunkLightBuffer::default();
        let a_idx0 = crate::utils::math::voxel_pos_to_index(10, 11, 10);
        let a_idx1 = crate::utils::math::voxel_pos_to_index(11, 11, 10);
        light_buf.set_block_light(a_idx0, 14);
        light_buf.set_block_light(a_idx1, 10);
        lights[center_idx] = Some(std::sync::Arc::new(light_buf));

        let input_data = ChunkMeshInputData {
            chunk_pos,
            blocks,
            fluids,
            lights,
            surface_heights: Some(Box::new([100; 1156])),
        };

        let mut out = empty_mesh();
        generate_greedy_mesh(Entity::PLACEHOLDER, chunk_pos, &input_data, false, &mut out, true);

        // 驗證頂面 (+Y face_id = 2)：因具有非均勻火把光梯度，必須嚴格拆解為 2 個獨立的 1x1 quad (共 8 個頂點)，
        // 絕不可被暴力合併為單一 2x1 quad (4 頂點)，以杜絕 T-Junction 斷層與接縫撕裂！
        let top_faces: Vec<_> = out.0.iter().filter(|&&packed| ((packed >> 16) & 0x07) == 2).collect();
        assert_eq!(top_faces.len(), 8, "非均勻光照梯度下頂面必須保持 2 個獨立 1x1 quad (8 頂點)，當前: {}", top_faces.len());
    }

    #[test]
    fn test_build_compound_voxel_mesh_culls_internal_faces() {
        // 兩個上下相鄰的 OakLog：y=0 與 y=1
        let blocks = vec![
            (IVec3::new(16, 0, 16), BlockType::OakLog),
            (IVec3::new(16, 1, 16), BlockType::OakLog),
        ];
        let mesh = build_compound_voxel_mesh(&blocks);
        if let Some(VertexAttributeValues::Uint32(ref data)) = mesh.attribute(ATTRIBUTE_PACKED_DATA) {
            for (idx, &packed) in data.iter().enumerate().take(6) {
                let xyz = packed & 0xFFFF;
                let x = xyz % 33;
                let y = (xyz / 33) % 33;
                let z = xyz / 1089;
                let face_id = (packed >> 16) & 0x07;
                let tex_id = (packed >> 19) & 0x1F;
                let bl = (packed >> 24) & 0x0F;
                let sl = (packed >> 28) & 0x0F;
                println!("vertex {}: pos=({}, {}, {}), face_id={}, tex_id={}, bl={}, sl={}", idx, x, y, z, face_id, tex_id, bl, sl);
            }
        }
        // 單一原木有 24 頂點 (6 面 * 4)，兩個相鄰原木內部接觸面被剔除 2 面，應剩餘 10 面 = 40 頂點
        assert_eq!(mesh.count_vertices(), 40, "複合網格應正確剔除兩原木接觸的內部面");
        let indices = mesh.indices().expect("Indices must exist");
        assert_eq!(indices.len(), 60, "10 面 * 2 三角形 * 3 索引 = 60");
    }

    #[test]
    fn test_build_compound_voxel_mesh_with_light_custom_lighting() {
        let blocks = vec![
            (IVec3::new(16, 0, 16), BlockType::OakLog),
        ];
        // 傳入雙軌環境光：天空光 14 級、火把方塊光 11 級
        let mesh = build_compound_voxel_mesh_with_light(&blocks, 14, 11);
        if let Some(VertexAttributeValues::Uint32(ref data)) = mesh.attribute(ATTRIBUTE_PACKED_DATA) {
            assert!(!data.is_empty(), "網格頂點數據不得為空");
            for &packed in data.iter() {
                let bl = (packed >> 24) & 0x0F;
                let sl = (packed >> 28) & 0x0F;
                assert_eq!(sl, 14, "頂點天空光必須為傳入的 14");
                assert_eq!(bl, 11, "頂點方塊光必須為傳入的 11 (非零)");
            }
        } else {
            panic!("缺少 ATTRIBUTE_PACKED_DATA 頂點屬性");
        }
    }

    #[test]
    fn test_fancy_leaves_preserves_faces_between_adjacent_leaves() {
        let chunk_pos = IVec3::new(0, 0, 0);
        let mut blocks = [const { None }; 27];
        let fluids = [const { None }; 27];
        let lights = [const { None }; 27];
        let center_idx = 13;

        let mut block_buf = crate::world::generator::ChunkBuffer { blocks: [BlockType::Air; 32768] };
        // 在 y=10 放置 2 個相鄰的樹葉方塊 (x=10, z=10) 與 (x=11, z=10)
        let idx0 = crate::utils::math::voxel_pos_to_index(10, 10, 10);
        let idx1 = crate::utils::math::voxel_pos_to_index(11, 10, 10);
        block_buf.blocks[idx0] = BlockType::OakLeaves;
        block_buf.blocks[idx1] = BlockType::OakLeaves;
        blocks[center_idx] = Some(std::sync::Arc::new(block_buf));

        let input_data = ChunkMeshInputData {
            chunk_pos,
            blocks,
            fluids,
            lights,
            surface_heights: Some(Box::new([100; 1156])),
        };

        let mut out = empty_mesh();
        generate_greedy_mesh(Entity::PLACEHOLDER, chunk_pos, &input_data, false, &mut out, true);

        // 驗證貪婪網格生成：
        // 外部面（+Y, -Y, +Z, -Z）各被貪婪合併為 2x1 quad（共 4 個 quad = 16 頂點）
        // 兩端外側面（-X, +X）各為 1x1 quad（共 2 個 quad = 8 頂點）
        // 樹葉交界內部面（+X 朝右，-X 朝左）完整保留雙向面片（共 2 個 quad = 8 頂點）
        // 總計 8 個 quad = 32 個頂點 (若被舊版內部剔除則僅剩 6 個 quad = 24 頂點)
        assert_eq!(out.0.len(), 32, "Fancy Leaves 必須在相鄰樹葉之間保留雙向面片 (包含外圍合併共 32 頂點)");
    }

    #[test]
    fn test_tex_index_supports_layers_above_32() {
        let mut bucket = empty_mesh();
        push_quad(
            &mut bucket,
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0; 4],
            128,
            [15; 4],
            [0; 4],
            0,
            1,
            1,
            false,
            2,
        );
        assert_eq!(bucket.3.len(), 4);
        assert!(
            bucket.3.iter().all(|&t| t == 128),
            "ATTRIBUTE_TEX_INDEX must preserve texture layers >= 32 without 5-bit truncation"
        );
    }
}

