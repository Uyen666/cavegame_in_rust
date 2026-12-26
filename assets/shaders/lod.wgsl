#import bevy_pbr::mesh_functions::get_world_from_local
#import bevy_pbr::view_transformations::position_world_to_clip
#import bevy_pbr::mesh_view_bindings as view_bindings

struct VertexInput {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) tex_index: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) tex_index: u32,
};

@group(2) @binding(0) var array_texture: texture_2d_array<f32>;
@group(2) @binding(1) var array_sampler: sampler;

struct LODEnvironmentUniform {
    inner_radius: f32,
    outer_radius: f32,
    fog_start: f32,
    fog_end: f32,
    sky_factor: f32,
    curvature_radius: f32,
    detail_fade_end: f32,
    flags: u32,
    fog_color: vec4<f32>,
    inner_bounds: vec4<f32>,
    sun_dir: vec4<f32>,
    season_tint: vec4<f32>,
};

@group(2) @binding(2) var<uniform> env: LODEnvironmentUniform;

@vertex
fn vertex(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let model = get_world_from_local(input.instance_index);
    let world_pos = model * vec4<f32>(input.position, 1.0);

    // 🌍 世界曲率投影 (World Curvature): y -= dist_sq / (2 * R)
    var curved_pos = world_pos.xyz;
    if env.curvature_radius > 1.0 {
        let d_vec = world_pos.xz - view_bindings::view.world_position.xz;
        let dist_sq = dot(d_vec, d_vec);
        curved_pos.y -= dist_sq / (2.0 * env.curvature_radius);
    }

    out.world_position = world_pos;
    out.clip_position = position_world_to_clip(curved_pos);
    out.normal = input.normal;
    out.color = input.color;
    out.tex_index = input.tex_index;
    return out;
}

#ifdef PREPASS_PIPELINE
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let cam_pos = view_bindings::view.world_position;
    let d_vec = in.world_position.xz - cam_pos.xz;
    let dist_sq = dot(d_vec, d_vec);
    let inner_r = env.inner_radius;
    let outer_r = env.outer_radius;
    if (env.flags & 2u) != 0u {
        if in.world_position.x > env.inner_bounds.x
            && in.world_position.x < env.inner_bounds.y
            && in.world_position.z > env.inner_bounds.z
            && in.world_position.z < env.inner_bounds.w {
            discard;
        }
    } else if dist_sq < inner_r * inner_r {
        discard;
    }
    if dist_sq > outer_r * outer_r {
        discard;
    }
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
#else
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let cam_pos = view_bindings::view.world_position;
    let d_vec = in.world_position.xz - cam_pos.xz;
    let dist_sq = dot(d_vec, d_vec);
    let inner_r = env.inner_radius;
    let outer_r = env.outer_radius;

    if (env.flags & 2u) != 0u {
        if in.world_position.x > env.inner_bounds.x
            && in.world_position.x < env.inner_bounds.y
            && in.world_position.z > env.inner_bounds.z
            && in.world_position.z < env.inner_bounds.w {
            discard;
        }
    } else if dist_sq < inner_r * inner_r {
        discard;
    }
    if dist_sq > outer_r * outer_r {
        discard;
    }

    let dist = sqrt(dist_sq);
    let is_water = (env.flags & 1u) != 0u;
    let n = normalize(in.normal);
    let abs_n = abs(n);

    // ☀️ 與 voxel.wgsl 100% 同步的太陽方向、暖陽光與冷藍天光
    let sun_d = normalize(env.sun_dir.xyz);
    let sun_vis = smoothstep(-0.06, 0.16, env.sun_dir.y);
    let sunset = clamp(1.0 - abs(env.sun_dir.y - 0.12) / 0.28, 0.0, 1.0) * smoothstep(-0.08, 0.06, env.sun_dir.y);
    let warm_sun = mix(vec3<f32>(1.08, 1.02, 0.92), vec3<f32>(1.28, 0.68, 0.36), sunset);
    let cool_sky = mix(vec3<f32>(0.68, 0.80, 1.00), vec3<f32>(0.76, 0.66, 0.80), sunset);

    let light_ratio = clamp(env.sky_factor, 0.05, 1.0);
    let shadow_intensity = light_ratio * (0.25 + 0.75 * light_ratio);

    // 🧱 世界座標連續 UV（不取 fract 讓硬體 Mipmap dFdx/dFdy 導數完全平滑無縫！）
    var world_uv: vec2<f32>;
    if abs_n.y > 0.5 {
        world_uv = in.world_position.xz;
    } else if abs_n.x > 0.5 {
        world_uv = vec2<f32>(in.world_position.z, -in.world_position.y);
    } else {
        world_uv = vec2<f32>(in.world_position.x, -in.world_position.y);
    }

    let tex_sample = textureSample(array_texture, array_sampler, world_uv, in.tex_index);

    let fade_span = max(env.detail_fade_end - 650.0, 1.0);
    let detail_weight = 1.0 - clamp((dist - 650.0) / fade_span, 0.0, 1.0);

    var lit_rgb = vec3<f32>(0.0);
    var out_alpha = in.color.a;

    if is_water {
        // 🌊 與 voxel.wgsl 100% 同公式的 3 層非正交旋轉有機浪湧 + 距離柔化 + 菲涅爾倒影 + 太陽高光
        let t = view_bindings::globals.time;
        let p = in.world_position.xz;
        let dist_w = length(in.world_position.xyz - cam_pos);
        let wave_fade = 1.0 - clamp((dist_w - 80.0) / 500.0, 0.0, 0.82);

        let w1 = sin(dot(p, vec2<f32>(0.21, 0.09)) + t * 1.15);
        let w2 = sin(dot(p, vec2<f32>(-0.14, 0.31)) - t * 1.45);
        let w3 = sin(dot(p, vec2<f32>(0.47, -0.39)) + t * 1.95) * 0.45;
        let wx = (w1 * 0.21 - w2 * 0.14 + w3 * 0.47) * 0.055 * wave_fade;
        let wz = (w1 * 0.09 + w2 * 0.31 - w3 * 0.39) * 0.055 * wave_fade;
        let wave_n = normalize(vec3<f32>(wx, 1.0, wz));

        let view_to_cam = normalize(cam_pos - in.world_position.xyz);
        let ndotv = max(dot(wave_n, view_to_cam), 0.0);
        let fresnel = clamp(0.06 + 0.78 * pow(1.0 - ndotv, 4.0), 0.0, 0.86);

        let exact_water = tex_sample.rgb * vec3<f32>(0.14, 0.36, 0.72);
        let deep_tint = in.color.rgb;
        let water_albedo = mix(deep_tint, exact_water, detail_weight);
        let water_base = water_albedo * shadow_intensity;
        let sky_refl = env.fog_color.rgb * (0.95 + 0.25 * sun_vis);

        let half_v = normalize(sun_d + view_to_cam);
        let spec = pow(max(dot(wave_n, half_v), 0.0), 96.0) * sun_vis * shadow_intensity * 1.4;

        lit_rgb = mix(water_base, sky_refl, fresnel) + warm_sun * spec;
        out_alpha = clamp(mix(in.color.a, 0.92, fresnel * 0.85), 0.48, 0.96);
    } else {
        let frost = env.season_tint.w;
        var albedo = in.color.rgb;
        if in.tex_index == 2u || in.tex_index == 7u {
            let seasonal_ratio = env.season_tint.rgb / vec3<f32>(0.45, 0.75, 0.35);
            let macro_seasonal = in.color.rgb * mix(vec3<f32>(1.0), seasonal_ratio, 0.85);
            let exact_foliage = tex_sample.rgb * env.season_tint.rgb;
            albedo = mix(macro_seasonal, exact_foliage, detail_weight);
            albedo = mix(albedo, vec3<f32>(0.88, 0.92, 0.96), frost * 0.55 * max(n.y, 0.0));
        } else if in.tex_index == 29u {
            let spruce_tint = mix(vec3<f32>(0.28, 0.48, 0.32), vec3<f32>(0.42, 0.56, 0.52), frost * 0.5);
            let exact_spruce = tex_sample.rgb * spruce_tint;
            albedo = mix(in.color.rgb, exact_spruce, detail_weight);
            albedo = mix(albedo, vec3<f32>(0.88, 0.93, 0.97), frost * 0.45 * max(n.y, 0.0));
        } else {
            albedo = mix(in.color.rgb, tex_sample.rgb, detail_weight);
        }

        // ☀️ 與 voxel.wgsl 完全一致的方向暖陽光 + 冷藍半球天光
        let face_bias = select(
            select(0.84, 0.90, abs_n.z > 0.5),
            select(0.56, 1.0, n.y > 0.0),
            abs_n.y > 0.5
        );
        let n_dot_l = max(dot(n, sun_d), 0.0);
        let outdoor_shade = warm_sun * (0.58 * n_dot_l * sun_vis) + cool_sky * (0.62 * face_bias);

        lit_rgb = albedo * shadow_intensity * outdoor_shade;
    }

    // 🌫️ 超遠景大氣透視迷霧 + 向陽金色散射霞光 (與 voxel.wgsl & sky.wgsl 100% 同步)
    let to_frag = in.world_position.xyz - cam_pos;
    let dist_3d = length(to_frag);
    let view_dir = to_frag / max(dist_3d, 0.0001);
    let fog_range = max(env.fog_end - env.fog_start, 1.0);
    let fog_t = clamp((dist_3d - env.fog_start) / fog_range, 0.0, 1.0);
    let fog_factor = pow(fog_t, 1.15);

    let sun_haze = pow(max(dot(view_dir, sun_d), 0.0), 6.0) * sun_vis;
    let scattered_fog = mix(env.fog_color.rgb, warm_sun * 0.92, sun_haze * (0.22 + 0.38 * sunset));

    let final_rgb = mix(lit_rgb, scattered_fog, fog_factor);
    let final_alpha = mix(out_alpha, 1.0, fog_factor);

    return vec4<f32>(final_rgb, final_alpha);
}
#endif
