use bevy::prelude::*;

pub const MAX_FLUID_LEVEL: u8 = 8;
#[allow(dead_code)]
pub const MAX_LIGHT_LEVEL: u8 = 15;

#[derive(Clone)]
pub struct PhysicsConfig {
    pub gravity: f32,                  // 預設 25.0, 陸地重力
    pub land_jump_impulse: f32,        // 預設 8.5, 陸地跳躍衝量
    pub water_gravity_multiplier: f32, // 預設 0.25, 水中重力削弱比
    pub water_damping: f32,            // 預設 4.0, 水體阻尼係數
    pub water_buoyancy: f32,           // 預設 15.0, 水下空白鍵上升力
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            gravity: 25.0,
            land_jump_impulse: 8.5,
            water_gravity_multiplier: 0.25,
            water_damping: 6.0,
            water_buoyancy: 15.0,
        }
    }
}

#[derive(Resource, Clone)]
pub struct EngineConfig {
    pub fluid_scroll_speed: f32, // GPU 材質流速
    pub fluid_tick_speed: f32,   // CPU BFS 蔓延心跳 (秒)
    pub min_ambient_light: f32,  // 基礎環境光 (0.02)
    pub render_distance: u32,    // 渲染半徑 (8)
    pub max_mesh_uploads_per_frame: usize, // 每影格最大 GPU 上傳區塊數 (推薦預設 2 或 3)
    pub smooth_lighting: bool,   // 平滑光照開關
    pub world_curvature_radius: f32, // 世界曲率虛擬星球半徑 (公尺；0.0 代表關閉曲率)
    pub master_volume: f32,      // 全域主音量 (0.0 ~ 1.0)
    pub physics: PhysicsConfig,  // 動態物理參數註冊表
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            fluid_scroll_speed: 0.12,
            fluid_tick_speed: 0.1,
            min_ambient_light: 0.0, // 🚀 真黑環境：地底無光源處徹底為 0.0 絕對純黑
            render_distance: 10,    // 🚀 核心體素視野半徑：10 區塊 (320 米)，兼顧近景壯麗自然景觀與 200+ FPS 極速效能！320m~1,800m 由 Distant Horizons LOD 地平線接管！
            max_mesh_uploads_per_frame: 16,
            smooth_lighting: true,
            world_curvature_radius: 24000.0, // 🌍 24km 虛擬星球曲率：近景 320m 僅降 2.1m，6km 遠景呈現自然地平線弧度
            master_volume: 0.65,
            physics: PhysicsConfig::default(),
        }
    }
}
