use bevy::prelude::*;
use crate::phys::components::FluidSensor;
use crate::world::WorldManager;
use crate::world::{DayNightCycle, GameCalendar, WeatherState};
use crate::world::weather::{compute_weather_wetness_rate, effective_weather_at};
use crate::item::{Inventory, ItemType};

/// 玩家生理狀態組件 (Hardcore Physiology Vitals)
#[derive(Component, Debug, Clone, Reflect)]
pub struct PlayerVitals {
    pub health: f32,             // 0.0 ~ 100.0 (生命值)
    pub max_health: f32,         // 100.0
    pub stamina: f32,            // 0.0 ~ 100.0 (體力耐力值)
    pub max_stamina: f32,        // 100.0
    pub thirst: f32,             // 0.0 ~ 100.0 (口渴含水量)
    pub max_thirst: f32,         // 100.0
    pub body_temperature: f32,  // 攝氏體溫，正常 37.0°C
    pub wetness: f32,            // 0.0 ~ 1.0 (潮濕度)
}

impl Default for PlayerVitals {
    fn default() -> Self {
        Self {
            health: 100.0,
            max_health: 100.0,
            stamina: 100.0,
            max_stamina: 100.0,
            thirst: 100.0,
            max_thirst: 100.0,
            body_temperature: 37.0,
            wetness: 0.0,
        }
    }
}

/// 計算背包當前負重比率 (0.0 ~ 1.0+)
pub fn calculate_inventory_encumbrance(inventory: &Inventory) -> f32 {
    let mut heavy_count = 0u32;
    for slot in inventory.slots.iter().flatten() {
        match slot.item_type {
            ItemType::Stone
            | ItemType::Sandstone
            | ItemType::IronOre
            | ItemType::IronIngot
            | ItemType::Gravel
            | ItemType::Clay
            | ItemType::CoalOre
            | ItemType::OakLog
            | ItemType::SpruceLog => {
                heavy_count += slot.count as u32;
            }
            _ => {}
        }
    }
    // 預設攜帶超過 384 個重物 (6 組 64) 即達 100% 滿負重
    (heavy_count as f32 / 384.0).min(1.5)
}

/// Computes per-second `(temp_delta_per_sec, thirst_drain_per_sec)` from local climate and state.
///
/// Cold climates (`temp_c < 0.0`) chill the player unless warmed by a nearby heat source
/// (`near_heat`), while hot climates (`temp_c > 26.0`, e.g., deserts) accelerate dehydration.
#[inline]
pub fn compute_ambient_vitals_rates(
    temp_c: f32,
    wetness: f32,
    sky_factor: f32,
    near_heat: bool,
    is_sprinting: bool,
) -> (f32, f32) {
    let temp_delta = if near_heat {
        0.5
    } else if wetness > 0.25 || temp_c < 0.0 {
        let wet_chill = if wetness > 0.25 {
            0.08 + wetness * 0.16 + (1.0 - sky_factor) * 0.08
        } else {
            0.0
        };
        let cold_chill = if temp_c < 0.0 {
            ((-temp_c) * 0.012).min(0.18) + (1.0 - sky_factor) * 0.05
        } else {
            0.0
        };
        -(wet_chill + cold_chill)
    } else {
        0.05
    };

    let base_thirst = if is_sprinting { 0.18 } else { 0.05 };
    let heat_mult = if temp_c > 26.0 {
        1.0 + ((temp_c - 26.0) * 0.06).clamp(0.0, 0.8)
    } else {
        1.0
    };
    (temp_delta, base_thirst * heat_mult)
}

/// 玩家生理狀態核心心跳結算系統
pub fn update_player_vitals_system(
    time: Res<Time>,
    world: Res<WorldManager>,
    cycle: Res<DayNightCycle>,
    calendar: Res<GameCalendar>,
    weather: Res<WeatherState>,
    keys: Res<ButtonInput<KeyCode>>,
    mut query: Query<(&Transform, &crate::player::Player, &FluidSensor, &Inventory, &mut PlayerVitals)>,
) {
    let dt = time.delta_seconds();
    if dt < 0.0001 { return; }

    for (transform, player, fluid, inventory, mut vitals) in query.iter_mut() {
        // 旁觀者飛行模式豁免生理失溫、口渴與體力消耗
        if player.is_spectator {
            continue;
        }
        let is_sprinting = keys.pressed(KeyCode::ShiftLeft);
        let is_moving = keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::KeyD);
        let encumbrance = calculate_inventory_encumbrance(inventory);

        // ── 1. 體力消耗與恢復 ──
        if is_sprinting && is_moving {
            let base_drain = if fluid.in_fluid { 18.0 } else { 12.0 };
            // 負重增加體力消耗 (最高 +50%)
            let drain_rate = base_drain * (1.0 + encumbrance * 0.5);
            vitals.stamina = (vitals.stamina - drain_rate * dt).max(0.0);
        } else {
            // 走動或站立時平滑恢復
            let recovery_rate = 15.0 / (1.0 + encumbrance * 0.3);
            vitals.stamina = (vitals.stamina + recovery_rate * dt).min(vitals.max_stamina);
        }

        // ── 2. 潮濕度、氣候環境採樣與火把烘烤 ──
        if fluid.in_fluid {
            vitals.wetness = (vitals.wetness + 0.6 * dt).min(1.0);
        }

        let player_eye = IVec3::new(
            transform.translation.x.floor() as i32,
            (transform.translation.y + 1.5).floor() as i32,
            transform.translation.z.floor() as i32,
        );
        let block_light = world.get_block_light_global(player_eye);
        let sky_light = world.get_sky_light_global(player_eye);
        let exposed_to_sky = sky_light >= 13;
        let season_offset = calendar.temperature_offset_c(cycle.time);
        let climate = world.sample_climate_seasonal(player_eye, season_offset);
        let local_weather = effective_weather_at(weather.current, climate.temp_c, climate.rainfall);
        let rain_wet_rate = compute_weather_wetness_rate(local_weather, weather.intensity, exposed_to_sky);
        let near_heat = block_light >= 9;

        if rain_wet_rate > 0.0 {
            vitals.wetness = (vitals.wetness + rain_wet_rate * dt).min(1.0);
        }

        // 靠近溫暖火把 (方塊光 >= 9): 急速烘乾蒸發；乾燥炎熱沙漠加速風乾（淋雨時須避雨才能自然風乾）
        if near_heat {
            vitals.wetness = (vitals.wetness - 0.25 * dt).max(0.0);
        } else if !fluid.in_fluid && rain_wet_rate <= 0.0 {
            let dry_rate = if climate.temp_c > 26.0 { 0.04 } else { 0.02 };
            vitals.wetness = (vitals.wetness - dry_rate * dt).max(0.0);
        }

        // ── 3 & 4. 體溫與口渴度結算（連動四季、生態系溫差與天氣遮蔽） ──
        let eff_sky = weather.effective_sky_factor(cycle.sky_factor);
        let (temp_delta, thirst_rate) = compute_ambient_vitals_rates(
            climate.temp_c,
            vitals.wetness,
            eff_sky,
            near_heat,
            is_sprinting,
        );
        if temp_delta < 0.0 {
            vitals.body_temperature = (vitals.body_temperature + temp_delta * dt).max(30.0);
        } else if vitals.body_temperature < 37.0 {
            vitals.body_temperature = (vitals.body_temperature + temp_delta * dt).min(37.0);
        }
        vitals.thirst = (vitals.thirst - thirst_rate * dt).max(0.0);

        // ── 5. 健康傷害與極限懲罰 ──
        // (a) 失溫凍傷 (體溫低於 35.0°C)
        if vitals.body_temperature < 35.0 {
            let frost_damage = (35.0 - vitals.body_temperature) * 0.8;
            vitals.health = (vitals.health - frost_damage * dt).max(0.0);
        }

        // (b) 嚴重脫水 (口渴度為 0)
        if vitals.thirst <= 0.0 {
            vitals.health = (vitals.health - 2.0 * dt).max(0.0);
        }

        // (c) 飽腹溫暖時自然緩慢治癒
        if vitals.body_temperature >= 36.5 && vitals.thirst >= 75.0 && vitals.stamina >= 70.0 && vitals.health < vitals.max_health {
            vitals.health = (vitals.health + 0.6 * dt).min(vitals.max_health);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vitals_initial_values() {
        let vitals = PlayerVitals::default();
        assert_eq!(vitals.health, 100.0);
        assert_eq!(vitals.stamina, 100.0);
        assert_eq!(vitals.thirst, 100.0);
        assert_eq!(vitals.body_temperature, 37.0);
        assert_eq!(vitals.wetness, 0.0);
    }

    #[test]
    fn test_encumbrance_calculation() {
        let mut inv = Inventory::new(36);
        let registry = crate::item::ItemRegistry;
        assert_eq!(calculate_inventory_encumbrance(&inv), 0.0);

        // 放滿 6 組 64 個石頭 = 384 個重物
        for i in 0..6 {
            inv.set_slot(i, Some(crate::item::ItemStack::new(ItemType::Stone, 64, &registry)));
        }
        let enc = calculate_inventory_encumbrance(&inv);
        assert!((enc - 1.0).abs() < 0.01, "384 個石頭應對應 100% 滿負重");
    }

    #[test]
    fn test_climate_vitals_cold_chill_and_desert_thirst() {
        let (cold_temp_delta, mild_thirst) = compute_ambient_vitals_rates(-8.0, 0.0, 1.0, false, false);
        assert!(cold_temp_delta < 0.0, "Freezing ambient biome must chill player");

        let (heated_temp_delta, _) = compute_ambient_vitals_rates(-8.0, 0.0, 0.1, true, false);
        assert!(heated_temp_delta > 0.0, "Nearby torch heat must warm player even in freezing biome");

        let (_, desert_thirst) = compute_ambient_vitals_rates(34.0, 0.0, 1.0, false, false);
        assert!(desert_thirst > mild_thirst, "Hot desert must accelerate thirst drain");
    }
}
