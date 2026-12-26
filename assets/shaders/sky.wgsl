#import bevy_pbr::mesh_functions::get_world_from_local
#import bevy_pbr::view_transformations::position_world_to_clip
#import bevy_pbr::mesh_view_bindings as view_bindings

struct VertexInput {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local_dir: vec3<f32>,
};

struct SkyUniform {
    sun_dir: vec4<f32>,   // xyz = normalized sun dir, w = elevation
    fog_color: vec4<f32>, // horizon base color synced with terrain fog
    sky_factor: f32,
    cloud_coverage: f32,
    storm_dimming: f32,
    lightning_flash: f32,
};

@group(2) @binding(0) var<uniform> sky: SkyUniform;

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i + vec2<f32>(0.0, 0.0));
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn cloud_fbm(p: vec2<f32>) -> f32 {
    var val = 0.0;
    var amp = 0.5;
    var freq = 1.0;
    for (var i = 0; i < 4; i++) {
        val += amp * value_noise(p * freq);
        freq *= 2.08;
        amp *= 0.5;
    }
    return val;
}

@vertex
fn vertex(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let model = get_world_from_local(input.instance_index);
    let world_pos = model * vec4<f32>(input.position, 1.0);
    out.clip_position = position_world_to_clip(world_pos.xyz);
    out.local_dir = input.position;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(in.local_dir);
    let sun_d = normalize(sky.sun_dir.xyz);
    let sun_vis = smoothstep(-0.08, 0.16, sky.sun_dir.y);
    let sunset = clamp(1.0 - abs(sky.sun_dir.y - 0.10) / 0.26, 0.0, 1.0) * smoothstep(-0.10, 0.05, sky.sun_dir.y);

    // 1. Rayleigh 天頂到地平線漸層（地平線嚴格錨定 fog_color，達成無縫融合）
    let elev = clamp(dir.y, 0.0, 1.0);
    let horizon_col = sky.fog_color.rgb;
    let day_zenith = vec3<f32>(0.11, 0.30, 0.72);
    let dusk_zenith = vec3<f32>(0.10, 0.14, 0.34);
    let night_zenith = vec3<f32>(0.004, 0.008, 0.022);

    let clear_zenith = mix(night_zenith, mix(day_zenith, dusk_zenith, sunset), clamp(sky.sky_factor, 0.0, 1.0));
    let storm_zenith = mix(vec3<f32>(0.012, 0.015, 0.022), vec3<f32>(0.24, 0.28, 0.34), clamp(sky.sky_factor, 0.0, 1.0));
    let day_night_zenith = mix(clear_zenith, storm_zenith, clamp(sky.storm_dimming * 1.4, 0.0, 0.92));
    var col = mix(horizon_col, day_night_zenith, pow(elev, 0.55));

    // 2. 太陽圓盤 + Mie 前向大氣霞光（陰雨／雷暴雲層遮蔽太陽）
    let clear_sky_vis = clamp(1.0 - sky.cloud_coverage * 0.92, 0.05, 1.0);
    let sun_dot = max(dot(dir, sun_d), 0.0);
    let warm_sun = mix(vec3<f32>(1.15, 1.06, 0.92), vec3<f32>(1.45, 0.65, 0.28), sunset);
    let halo = pow(sun_dot, 8.0) * (0.24 + 0.45 * sunset) * sun_vis * clear_sky_vis;
    let tight_glow = pow(sun_dot, 96.0) * 0.75 * sun_vis * clear_sky_vis;
    let sun_disk = smoothstep(0.9986, 0.9993, sun_dot) * 2.4 * sun_vis * clear_sky_vis;
    col += warm_sun * (halo + tight_glow + sun_disk);

    // 3. 高空漂移程序化雲層（dir.y > 0.03，受天氣 cloud_coverage 與 storm_dimming 驅動）
    if dir.y > 0.03 {
        let t = view_bindings::globals.time * (0.012 + sky.storm_dimming * 0.025);
        let cloud_uv = (dir.xz / (dir.y + 0.18)) * 1.45 + vec2<f32>(t, t * 0.35);
        let n = cloud_fbm(cloud_uv);
        let cov = clamp(sky.cloud_coverage, 0.0, 1.0);
        let edge_lo = mix(0.56, 0.22, cov);
        let edge_hi = mix(0.76, 0.56, cov);
        let cloud_density = smoothstep(edge_lo, edge_hi, n) * smoothstep(0.03, 0.22, dir.y);
        let cloud_lit_clear = mix(
            vec3<f32>(0.03, 0.04, 0.07),
            mix(vec3<f32>(0.96, 0.98, 1.0), vec3<f32>(1.15, 0.72, 0.48), sunset),
            clamp(sky.sky_factor, 0.0, 1.0)
        );
        let cloud_lit = mix(cloud_lit_clear, storm_zenith * 1.15, clamp(sky.storm_dimming * 1.35, 0.0, 0.9));
        let cloud_shadow = mix(
            vec3<f32>(0.015, 0.02, 0.04),
            horizon_col * mix(0.92, 0.55, sky.storm_dimming),
            clamp(sky.sky_factor, 0.0, 1.0)
        );
        let cloud_col = mix(cloud_shadow, cloud_lit, 0.55 + 0.45 * pow(sun_dot, 2.0) * clear_sky_vis);
        col = mix(col, cloud_col, cloud_density * mix(0.78, 0.94, cov));
    }

    // ⚡ 雷暴閃電天幕瞬間照亮
    if sky.lightning_flash > 0.01 {
        let flash_glow = sky.lightning_flash * (0.35 + 0.45 * elev);
        col += vec3<f32>(0.78, 0.86, 1.0) * flash_glow;
    }

    // 4. 夜間清澈星空（陰雲覆蓋時隱藏）
    let night_vis = clamp(1.0 - sky.sky_factor * 3.5, 0.0, 1.0) * smoothstep(0.05, 0.25, dir.y) * clear_sky_vis;
    if night_vis > 0.01 {
        let star_cell = floor(dir.xz / max(dir.y + 0.1, 0.1) * 140.0);
        let s = hash21(star_cell);
        if s > 0.994 {
            let twinkle = 0.65 + 0.35 * sin(view_bindings::globals.time * 2.5 + s * 600.0);
            col += vec3<f32>(0.85, 0.90, 1.0) * night_vis * twinkle * 0.9;
        }
    }

    // 地平線以下柔順融回霧色（防止低空看穿球底）
    if dir.y < 0.0 {
        col = mix(col, horizon_col, clamp(-dir.y * 6.0, 0.0, 1.0));
    }

    return vec4<f32>(col, 1.0);
}
