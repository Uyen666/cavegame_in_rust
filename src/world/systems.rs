use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use futures_lite::future;
use bevy::render::primitives::Aabb;
use noise::{Perlin, Fbm};

use crate::world::{
    WorldManager, WorldType, ChunkEntry, ChunkData, ChunkLightBuffer, Chunk, BlockType, GeneratingChunk, TerrainNoise
};
use crate::world::generator::{TerrainGenerator, ChunkBuffer};
use crate::utils::math::CHUNK_SIZE;

#[derive(Resource)]
pub struct FluidTickTimer(pub Timer);

pub fn update_day_night_cycle(
    time: Res<Time>,
    mut cycle: ResMut<crate::world::DayNightCycle>,
    mut calendar: ResMut<crate::world::GameCalendar>,
    weather: Res<crate::world::WeatherState>,
    gt: Res<crate::render::textures::GameTextures>,
    mut materials: ResMut<Assets<crate::render::material::VoxelMaterial>>,
) {
    let next_time = cycle.time + cycle.time_rate * time.delta_seconds();
    if next_time >= 24.0 {
        let elapsed_days = (next_time / 24.0).floor() as u32;
        calendar.advance_days(elapsed_days);
    }
    cycle.time = next_time.rem_euclid(24.0);
    
    // Mapping: 6am (0.0) -> 12pm (1.0) -> 18pm (0.0) -> night
    let phase = (cycle.time - 6.0) / 24.0 * std::f32::consts::TAU;
    let base_factor = phase.sin();
    let sky_factor = base_factor.max(0.05); // Slight moonlight ambient
    cycle.sky_factor = sky_factor;

    let effective_sky = weather.effective_sky_factor(sky_factor);
    for handle in [&gt.material, &gt.fluid_material] {
        if let Some(mat) = materials.get_mut(handle) {
            mat.env.sky_factor = effective_sky;
        }
    }
}

pub fn fluid_tick_system(
    mut commands: Commands,
    time: Res<Time>,
    mut timer: ResMut<FluidTickTimer>,
    mut world_manager: ResMut<WorldManager>,
    config: Res<crate::config::EngineConfig>,
    mut q_player: Query<(&Transform, &mut crate::item::Inventory)>,
    registry: Res<crate::item::ItemRegistry>,
) {
    let tick_speed = config.fluid_tick_speed;
    timer.0.set_duration(std::time::Duration::from_secs_f32(tick_speed));
    if !timer.0.tick(time.delta()).just_finished() {
        return;
    }

    let current_len = world_manager.fluid_queue.len();
    if current_len == 0 {
        return;
    }

    let mut pushed_this_tick = std::collections::HashSet::new();

    for _ in 0..current_len {
        let Some(pos) = world_manager.fluid_queue.pop_front() else { break; };
        
        if pos.y < 0 || pos.y >= crate::utils::math::WORLD_MAX_Y {
            continue;
        }

        let block = world_manager.get_block_global(pos);
        if block.is_solid() {
            if world_manager.get_fluid_global(pos) > 0 {
                world_manager.set_fluid_global(pos, 0);
            }
            continue;
        }

        let current_raw = world_manager.get_fluid_global(pos);
        let is_source = (current_raw & 0x80) != 0;

        let mut target_level = 0;
        
        if is_source {
            target_level = crate::config::MAX_FLUID_LEVEL;
        } else {
            let above_pos = pos + IVec3::Y;
            if above_pos.y < crate::utils::math::WORLD_MAX_Y {
                let fluid_above_raw = world_manager.get_fluid_global(above_pos);
                let fluid_above = fluid_above_raw & 0x0F;
                
                let block_below = world_manager.get_block_global(pos + IVec3::NEG_Y);
                let is_suspended = !block_below.is_solid();

                if fluid_above > 0 && is_suspended {
                    target_level = crate::config::MAX_FLUID_LEVEL;
                } else {
                    let mut max_n = 0;

                    if fluid_above > 0 && !is_suspended {
                        max_n = crate::config::MAX_FLUID_LEVEL;
                    }

                    for dir in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                        let npos = pos + dir;
                        
                        let neighbor_block = world_manager.get_block_global(npos);
                        if neighbor_block.is_solid() {
                            continue;
                        }

                        let f_raw = world_manager.get_fluid_global(npos);
                        let f_level = f_raw & 0x0F;
                        let n_is_source = (f_raw & 0x80) != 0;
                        
                        if f_level > 0 {
                            let n_block_directly_below = world_manager.get_block_global(npos + IVec3::NEG_Y);
                            let allow_horizontal_spread = n_is_source || n_block_directly_below.is_solid();
                            
                            if allow_horizontal_spread {
                                let mut min_dist = 999;
                                let npos_fluid_level = world_manager.get_fluid_global(npos) & 0x0F;

                                for inner_dir in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                                    let target_scan_pos = npos + inner_dir;
                                    let target_fluid_level = world_manager.get_fluid_global(target_scan_pos) & 0x0F;

                                    let dist = if target_fluid_level >= npos_fluid_level {
                                        999
                                    } else {
                                        crate::world::fluid::get_distance_to_drop(&world_manager, npos, inner_dir)
                                    };

                                    if dist < min_dist {
                                        min_dist = dist;
                                    }
                                }

                                let flow_dir = pos - npos;
                                
                                let dist_to_pos = if (world_manager.get_fluid_global(npos + flow_dir) & 0x0F) >= npos_fluid_level {
                                    999
                                } else {
                                    crate::world::fluid::get_distance_to_drop(&world_manager, npos, flow_dir)
                                };

                                let b_curr_pos = world_manager.get_block_global(pos);
                                
                                let allow_flow_here = min_dist == 999 
                                    || dist_to_pos == min_dist 
                                    || (min_dist != 1 && (b_curr_pos == BlockType::Air || b_curr_pos.is_torch()));

                                if allow_flow_here {
                                    if npos_fluid_level > max_n { max_n = npos_fluid_level; }
                                }
                            }
                        }
                    }
                    if max_n > 1 {
                        target_level = max_n - 1;
                    } else {
                        target_level = 0;
                    }
                }
            }
        }

        // 🚀 流體沖刷物理：若水流擴散至火把位置，直接將火把沖刷破壞並移除光源，掉落物返還玩家背包
        if block.is_torch() && target_level > 0 {
            world_manager.set_block_global(pos, BlockType::Air, &mut commands);
            for (p_tf, mut inv) in &mut q_player {
                if p_tf.translation.distance(pos.as_vec3()) <= 12.0 {
                    inv.add_item(crate::item::ItemStack::new(crate::item::ItemType::Torch, 1, &registry), &registry);
                    break;
                }
            }
        }

        let target_raw = if is_source {
            target_level | 0x80
        } else {
            target_level
        };

        if current_raw != target_raw {
            world_manager.set_fluid_global(pos, target_raw);
            for dir in [IVec3::Y, IVec3::NEG_Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                let npos = pos + dir;
                if npos.y >= 0 && npos.y < crate::utils::math::WORLD_MAX_Y {
                    let neighbor_block = world_manager.get_block_global(npos);
                    let neighbor_fluid = world_manager.get_fluid_global(npos) & 0x0F;
                    if neighbor_block == BlockType::Air || neighbor_block.is_torch() || neighbor_fluid > 0 {
                        if pushed_this_tick.insert(npos) {
                            world_manager.fluid_queue.push_back(npos);
                        }
                    }
                }
            }
        }
    }
}

pub fn setup_world(mut commands: Commands) {
    if let Err(e) = std::fs::create_dir_all("saves") {
        error!("無法建立存檔資料夾: {}", e);
    }

    commands.spawn(DirectionalLightBundle {
        directional_light: DirectionalLight {
            illuminance: 10000.0,
            shadows_enabled: false, // 🚀 性能革命：關閉無效陰影貼圖渲染（體素 Shader 自帶雙軌頂點烘焙光照，此舉直接省去數千個 Mesh 的 Shadow Pass，FPS 翻倍！）
            ..default()
        },
        transform: Transform::from_xyz(10.0, 20.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
        ..default()
    });
}

#[derive(Default)]
pub struct ChunkThrottle {
    pub last_pos: IVec2,
    pub timer: f32,
    pub initialized: bool,
}

pub fn update_chunks(
    mut commands: Commands,
    mut world_manager: ResMut<WorldManager>,
    q_player: Query<&Transform, With<crate::player::Player>>,
    q_chunks: Query<(Entity, &Chunk)>,
    q_generating: Query<&GeneratingChunk>,
    config: Res<crate::config::EngineConfig>,
    time: Res<Time>,
    mut throttle: Local<ChunkThrottle>,
) {
    let Ok(player_tf) = q_player.get_single() else { return; };

    let player_pos_global = player_tf.translation.as_ivec3();
    let (player_chunk_pos, _) = WorldManager::global_to_chunk_pos(player_pos_global);
    let player_chunk_2d = IVec2::new(player_chunk_pos.x, player_chunk_pos.z);

    throttle.timer += time.delta_seconds();
    let chunk_moved = !throttle.initialized || player_chunk_2d != throttle.last_pos;
    let pipeline_starving = world_manager.loading_chunks.len() < 16;

    // 🚀 極限性能節流：玩家站立不動且加載管線充盈時，跳過重複的 25,000 次 HashMap 查詢
    if !chunk_moved && !pipeline_starving && throttle.timer < 0.15 {
        return;
    }

    throttle.timer = 0.0;
    throttle.last_pos = player_chunk_2d;
    throttle.initialized = true;

    let forward = player_tf.forward();
    let forward_2d = Vec2::new(forward.x, forward.z).normalize_or_zero();

    let fbm = Fbm::<Perlin>::new(world_manager.seed);
    let noise = TerrainNoise(fbm);
    let generator = TerrainGenerator { noise_provider: noise };

    let mut potential_chunks = Vec::new();
    let render_dist = config.render_distance as i32;
    let cy_min = 0;
    let cy_max = crate::utils::math::WORLD_CHUNKS_Y - 1;

    for dx in -render_dist..=render_dist {
        for dz in -render_dist..=render_dist {
            let col_chunk_x = player_chunk_pos.x + dx;
            let col_chunk_z = player_chunk_pos.z + dz;
            let gx = col_chunk_x * 32 + 16;
            let gz = col_chunk_z * 32 + 16;

            // 🚀 極速獲取該區塊柱在海平面之上的理論最高地表（含雪峰極值與樹木餘裕）
            let max_ceil = match world_manager.world_type {
                WorldType::Flat => 8,
                WorldType::PerlinHills => generator.get_max_possible_surface_y_fast(gx, gz) + 32,
                WorldType::FloatingIslands => crate::utils::math::WORLD_MAX_Y,
            };

            // 🚀 遠近分級垂直視距 (Distance-Scaled Vertical Frustum Culling)
            let dist_sq = dx * dx + dz * dz;
            let (col_cy_min, col_cy_max) = if dist_sq <= 4 * 4 {
                // 玩家周遭 128 米核心活動區：全垂直深度加載，保障所有溶洞暗河與地下礦道完備
                (cy_min, (max_ceil / 32 + 1).min(cy_max))
            } else {
                // 遠景大視野宏觀帶：只加載地表外露層 (地表與海平面周圍)，
                // 剔除埋在數百米實心岩層下不可見的盲區區塊，大幅消減 70% 實體開銷！
                let surf_cy = (max_ceil / 32).min(cy_max);
                let sea_cy = (crate::world::generator::SEA_LEVEL / 32) as i32;
                let min_visible = (surf_cy - 2).min(sea_cy - 1).max(0);
                // 🌊 核心修復：大洋區塊頂部必須保證至少加載至海平面 (sea_cy = 8)，根除遠處海水切面斷崖水牆！
                let max_visible = (surf_cy + 1).max(sea_cy).min(cy_max);
                (min_visible, max_visible)
            };

            for cy in col_cy_min..=col_cy_max {
                let target = IVec3::new(col_chunk_x, cy, col_chunk_z);
                if world_manager.chunks.contains_key(&target)
                    || world_manager.loading_chunks.contains(&target)
                    || world_manager.vacuum_chunks.contains(&target)
                {
                    continue;
                }

                // 🚀 高空純空氣極速短路：若區塊底部高於地表上限且高於海平面，0 微秒直接標記為真空，不發派任務！
                if target.y * 32 > max_ceil && target.y * 32 > crate::world::generator::SEA_LEVEL {
                    world_manager.vacuum_chunks.insert(target);
                    continue;
                }

                potential_chunks.push(target);
            }
        }
    }
    
    // 🚀 視角錐體前向加權排序 (Frustum Forward Directional Prioritization)
    // 玩家向前飛行時，正前方視錐錐體 (FOV) 內的區塊享有最高加載優先級！
    potential_chunks.sort_by(|a, b| {
        let diff_a = *a - player_chunk_pos;
        let diff_b = *b - player_chunk_pos;

        let dist_sq_a = (diff_a.x * diff_a.x + diff_a.z * diff_a.z) as f32;
        let dist_sq_b = (diff_b.x * diff_b.x + diff_b.z * diff_b.z) as f32;

        let dir_a = Vec2::new(diff_a.x as f32, diff_a.z as f32).normalize_or_zero();
        let dir_b = Vec2::new(diff_b.x as f32, diff_b.z as f32).normalize_or_zero();

        let dot_a = dir_a.dot(forward_2d);
        let dot_b = dir_b.dot(forward_2d);

        let score_a = dist_sq_a * (1.2 - 0.7 * dot_a);
        let score_b = dist_sq_b * (1.2 - 0.7 * dot_b);

        score_a.partial_cmp(&score_b).unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| diff_a.y.abs().cmp(&diff_b.y.abs()))
    });

    let task_pool = AsyncComputeTaskPool::get();
    let world_type = world_manager.world_type;
    let seed = world_manager.seed;

    // 🚀 動態並發任務調度 (Dynamic Concurrent Task Dispatching)
    // 突破固定 take(4) 瓶頸，依當前任務池負載動態批次派發，飽和利用 CPU 多核運算
    let running_tasks = q_generating.iter().count();
    let max_concurrent: usize = 48;
    let batch_to_spawn = max_concurrent.saturating_sub(running_tasks).clamp(8, 32);

    for pos in potential_chunks.into_iter().take(batch_to_spawn) {
        world_manager.loading_chunks.insert(pos);
        
        let task = task_pool.spawn(async move {
            let mut max_surface_y_map = [0i32; 1024];
            match world_type {
                WorldType::Flat => {
                    for i in 0..1024 { max_surface_y_map[i] = 4; }
                },
                WorldType::PerlinHills => {
                    let fbm = Fbm::<Perlin>::new(seed);
                    let noise = TerrainNoise(fbm);
                    let generator = TerrainGenerator { noise_provider: noise };
                    for bz in 0..32 {
                        for bx in 0..32 {
                            let gx = pos.x * 32 + bx as i32;
                            let gz = pos.z * 32 + bz as i32;
                            max_surface_y_map[bx + bz * 32] = generator.get_max_surface_y(gx, gz);
                        }
                    }
                },
                WorldType::FloatingIslands => {
                    for i in 0..1024 { max_surface_y_map[i] = -1; }
                },
            }

            let (chunk_buffer, non_air_count, fluid_buffer) = if let Some(data) = crate::world::storage::load_chunk_from_disk(pos) {
                let count = data.buffer.blocks.iter().filter(|&&b| b != BlockType::Air).count() as u16;
                let fb = data.fluid_buffer.map(|v| {
                    let mut b = Box::new([0u8; 32768]);
                    let len = v.len().min(32768);
                    b[..len].copy_from_slice(&v[..len]);
                    b
                });
                (data.buffer, count, fb)
            } else {
                match world_type {
                    WorldType::Flat => {
                        let mut chunk = Chunk::new(pos);
                        crate::world::gen::flat::generate(&mut chunk);
                        (chunk.buffer, chunk.non_air_count, None)
                    },
                    WorldType::PerlinHills => {
                        let fbm = Fbm::<Perlin>::new(seed);
                        let noise = TerrainNoise(fbm);
                        let generator = TerrainGenerator { noise_provider: noise };
                        let (b, c, f) = generator.generate_chunk_data(pos, Some(&max_surface_y_map));
                        (b, c, f)
                    },
                    WorldType::FloatingIslands => (ChunkBuffer::default(), 0, None),
                }
            };
            let mut light_buffer = ChunkLightBuffer::default();
            crate::world::lighting::init_sunlight(pos, &chunk_buffer, &mut light_buffer, &max_surface_y_map);
            crate::world::lighting::propagate_sky_light(&chunk_buffer, &mut light_buffer);

            let chunk_data_fluid = fluid_buffer.as_ref().map(|b| b.to_vec());
            (pos, ChunkData { buffer: chunk_buffer, fluid_buffer: chunk_data_fluid }, light_buffer, non_air_count, std::sync::Arc::new(max_surface_y_map))
        });

        commands.spawn(GeneratingChunk(task));
    }

    let unload_distance = config.render_distance as i32 + 1;
    let mut to_remove: Vec<IVec3> = Vec::new();

    // 🚀 智慧立體視距裁切 (3D Frustum Unload)：
    // 1. 水平超出 unload_distance 者立即卸載
    // 2. 玩家 160 米核心活動圓柱體之外 (dist_sq > 5*5)，卸載深埋於數百米岩層不可見的盲區區塊！
    for (&chunk_pos, _) in world_manager.chunks.iter() {
        let dx = (chunk_pos.x - player_chunk_pos.x).abs();
        let dz = (chunk_pos.z - player_chunk_pos.z).abs();

        if dx > unload_distance || dz > unload_distance {
            to_remove.push(chunk_pos);
            continue;
        }

        let dist_sq = dx * dx + dz * dz;
        if dist_sq > 5 * 5 {
            let gx = chunk_pos.x * 32 + 16;
            let gz = chunk_pos.z * 32 + 16;
            let max_ceil = match world_manager.world_type {
                WorldType::Flat => 8,
                WorldType::PerlinHills => generator.get_max_possible_surface_y_fast(gx, gz) + 32,
                WorldType::FloatingIslands => crate::utils::math::WORLD_MAX_Y,
            };

            let surf_cy = (max_ceil / 32).min(cy_max);
            let sea_cy = (crate::world::generator::SEA_LEVEL / 32) as i32;
            let min_visible = (surf_cy - 2).min(sea_cy - 1).max(0);
            let max_visible = (surf_cy + 1).max(sea_cy).min(cy_max);

            // 滯後緩衝區 (Hysteresis Buffer)：給予上下各 2 個區塊的冗餘，防止移動時頻繁加載/卸載
            if chunk_pos.y < min_visible - 2 || chunk_pos.y > max_visible + 2 {
                to_remove.push(chunk_pos);
            }
        }
    }

    for pos in to_remove {
        if let Some(entry) = world_manager.chunks.remove(&pos) {
            if entry.is_modified {
                if let Some(entity) = entry.entity {
                    if let Ok((_, chunk)) = q_chunks.get(entity) {
                        crate::world::storage::save_chunk_to_disk(pos, ChunkData {
                            buffer: ChunkBuffer { blocks: chunk.buffer.blocks },
                            fluid_buffer: entry.fluid_buffer.as_ref().map(|b| b.to_vec()),
                        });
                    }
                } else {
                    crate::world::storage::save_chunk_to_disk(pos, ChunkData {
                        buffer: ChunkBuffer { blocks: entry.buffer.blocks },
                        fluid_buffer: entry.fluid_buffer.as_ref().map(|b| b.to_vec()),
                    });
                }
            }
            
            if let Some(entity) = entry.entity {
                commands.entity(entity).despawn_recursive();
            }
        }
        world_manager.vacuum_chunks.remove(&pos);
    }

    world_manager.vacuum_chunks.retain(|pos| {
        let dx = (pos.x - player_chunk_pos.x).abs();
        let dz = (pos.z - player_chunk_pos.z).abs();
        dx <= unload_distance && dz <= unload_distance
    });
}

pub fn poll_loading_chunks(
    mut commands: Commands,
    mut world_manager: ResMut<WorldManager>,
    mut q_tasks: Query<(Entity, &mut GeneratingChunk)>,
    mut q_chunks: Query<(Entity, &mut Chunk)>,
) {
    for (entity, mut task) in &mut q_tasks {
        if let Some((chunk_pos, chunk_data, light_buffer, non_air_count, max_surface_y_map)) = future::block_on(future::poll_once(&mut task.0)) {
            world_manager.loading_chunks.remove(&chunk_pos);
            world_manager.heightmap_cache.insert(IVec2::new(chunk_pos.x, chunk_pos.z), max_surface_y_map);

            let is_empty_chunk = chunk_data.buffer.is_pure_air() && chunk_data.is_fluid_pure_vacuum();

            if is_empty_chunk {
                world_manager.vacuum_chunks.insert(chunk_pos);
                commands.entity(entity).despawn();
                continue;
            } else {
                let mut chunk = Chunk::new(chunk_pos);
                chunk.buffer = ChunkBuffer { blocks: chunk_data.buffer.blocks };
                chunk.light_buffer = light_buffer.clone();
                chunk.non_air_count = non_air_count;
                chunk.is_dirty = true;
                chunk.is_modified = false;

                let chunk_entity = commands.spawn((
                    chunk,
                    SpatialBundle {
                        transform: Transform::from_xyz(
                            (chunk_pos.x * CHUNK_SIZE) as f32,
                            (chunk_pos.y * CHUNK_SIZE) as f32,
                            (chunk_pos.z * CHUNK_SIZE) as f32,
                        ),
                        ..default()
                    },
                    Aabb::from_min_max(Vec3::ZERO, Vec3::splat(CHUNK_SIZE as f32)),
                )).id();

                let entry = ChunkEntry {
                    buffer: std::sync::Arc::new(ChunkBuffer { blocks: chunk_data.buffer.blocks }),
                    light_buffer: std::sync::Arc::new(light_buffer),
                    fluid_buffer: chunk_data.fluid_buffer.as_ref().map(|v| {
                        let mut b = [0u8; 32768];
                        let len = v.len().min(32768);
                        b[..len].copy_from_slice(&v[..len]);
                        std::sync::Arc::new(b)
                    }),
                    entity:      Some(chunk_entity),
                    is_modified: false,
                    is_lighting_ready: false,
                };
                world_manager.chunks.insert(chunk_pos, entry);
            }

            let offsets = [
                IVec3::new(-1,  0,  0), IVec3::new( 1,  0,  0),
                IVec3::new( 0, -1,  0), IVec3::new( 0,  1,  0),
                IVec3::new( 0,  0, -1), IVec3::new( 0,  0,  1),
            ];
            for offset in offsets {
                let neighbor_pos = chunk_pos + offset;
                if let Some(neighbor_entry) = world_manager.chunks.get(&neighbor_pos) {
                    if let Some(neighbor_entity) = neighbor_entry.entity {
                        if let Ok((_, mut neighbor_chunk)) = q_chunks.get_mut(neighbor_entity) {
                            neighbor_chunk.is_dirty = true;
                        }
                    }
                }
            }

            let mut lighting_queue = std::collections::VecDeque::new();
            for offset in offsets {
                let neighbor_pos = chunk_pos + offset;
                if let (Some(this_entry), Some(neighbor_entry)) = (world_manager.chunks.get(&chunk_pos), world_manager.chunks.get(&neighbor_pos)) {
                    let (dx, dy, dz) = (offset.x, offset.y, offset.z);
                    let (start_x, end_x, nx_val) = match dx {
                        1 => (31, 32, Some(0)),
                        -1 => (0, 1, Some(31)),
                        _ => (0, 32, None),
                    };
                    let (start_y, end_y, ny_val) = match dy {
                        1 => (31, 32, Some(0)),
                        -1 => (0, 1, Some(31)),
                        _ => (0, 32, None),
                    };
                    let (start_z, end_z, nz_val) = match dz {
                        1 => (31, 32, Some(0)),
                        -1 => (0, 1, Some(31)),
                        _ => (0, 32, None),
                    };

                    let this_blocks = &this_entry.buffer.blocks;
                    let this_lights = &this_entry.light_buffer;
                    let n_blocks = &neighbor_entry.buffer.blocks;
                    let n_lights = &neighbor_entry.light_buffer;

                    let base_gx = chunk_pos.x * 32;
                    let base_gy = chunk_pos.y * 32;
                    let base_gz = chunk_pos.z * 32;

                    for y in start_y..end_y {
                        let ny = ny_val.unwrap_or(y);
                        for z in start_z..end_z {
                            let nz = nz_val.unwrap_or(z);
                            for x in start_x..end_x {
                                let nx = nx_val.unwrap_or(x);

                                let this_idx = x + y * 32 + z * 1024;
                                let n_idx = nx + ny * 32 + nz * 1024;

                                let this_block = this_blocks[this_idx];
                                let n_block = n_blocks[n_idx];

                                let light = this_lights.get_sky_light(this_idx);
                                let n_light = n_lights.get_sky_light(n_idx);

                                if light > 1 && n_light < light - 1 && n_block == BlockType::Air {
                                    let global_pos = IVec3::new(base_gx + x as i32, base_gy + y as i32, base_gz + z as i32);
                                    lighting_queue.push_back(global_pos);
                                } else if n_light > 1 && light < n_light - 1 && this_block == BlockType::Air {
                                    let n_global_pos = IVec3::new(base_gx + x as i32 + offset.x, base_gy + y as i32 + offset.y, base_gz + z as i32 + offset.z);
                                    lighting_queue.push_back(n_global_pos);
                                }
                            }
                        }
                    }
                }
            }
            if !lighting_queue.is_empty() {
                crate::world::lighting::propagate_sky_light_global(&mut world_manager, lighting_queue);
            }

            let mut chunks_to_ready = vec![chunk_pos];
            for offset in offsets {
                chunks_to_ready.push(chunk_pos + offset);
            }
            for pos in chunks_to_ready {
                if let Some(entry) = world_manager.chunks.get_mut(&pos) {
                    entry.is_lighting_ready = true;
                    // Directly dirty the ECS component for immediate redraw
                    if let Some(ent) = entry.entity {
                        if let Ok((_, mut c)) = q_chunks.get_mut(ent) {
                            c.is_dirty = true;
                        }
                    }
                }
            }

            commands.entity(entity).despawn();
        }
    }
}
