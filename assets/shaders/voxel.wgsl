#import bevy_pbr::mesh_functions::get_world_from_local
#import bevy_pbr::view_transformations::position_world_to_clip
#import bevy_pbr::mesh_view_bindings as view_bindings

struct VertexInput {
    @builtin(instance_index) instance_index: u32,
    @location(0) packed_data: u32,
    @location(1) flow_vector: vec2<f32>,
    @location(2) tex_index: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) @interpolate(perspective, center) uv: vec2<f32>,
    @location(3) @interpolate(flat) texture_index: u32,
    @location(4) sky_light: f32,
    @location(5) block_light: f32,
    @location(6) flow_vector: vec2<f32>,
};

@group(2) @binding(0) var array_texture: texture_2d_array<f32>;
@group(2) @binding(1) var array_sampler: sampler;

struct EnvironmentUniform {
    is_fluid: u32,
    fluid_scroll_speed: f32,
    sky_factor: f32,
    fog_start: f32,
    fog_end: f32,
    curvature_radius: f32,
    _pad1: f32,
    _pad2: f32,
    fog_color: vec4<f32>,
    camera_pos: vec4<f32>,
    mining_data: vec4<f32>,
    sun_dir: vec4<f32>,
    season_tint: vec4<f32>,
};
@group(2) @binding(2) var<uniform> env: EnvironmentUniform;

@vertex
fn vertex(
    input: VertexInput,
    @builtin(vertex_index) vertex_index: u32
) -> VertexOutput {
    var out: VertexOutput;
    
    let xyz = input.packed_data & 0xFFFFu;
    let x = f32(xyz % 33u);
    let y = f32((xyz / 33u) % 33u);
    let z = f32(xyz / 1089u);
    let face_id = (input.packed_data >> 16u) & 0x7u;
    
    var tex_id = input.tex_index;
    var y_offset_down = 0.0;
    
    if env.is_fluid == 1u {
        y_offset_down = f32((input.packed_data >> 19u) & 0x7u) / 8.0;
        tex_id = 4u;
    }

    let block_light_int = (input.packed_data >> 24u) & 0x0Fu;
    let sky_light_int = (input.packed_data >> 28u) & 0x0Fu;

    let local_pos = vec3<f32>(x, max(y - y_offset_down, -1.0), z);
    
    var normal: vec3<f32>;
    var uv: vec2<f32>;
    
    switch (face_id) {
        case 0u: { normal = vec3<f32>(1.0, 0.0, 0.0);  uv = vec2<f32>(z, -y); }
        case 1u: { normal = vec3<f32>(-1.0, 0.0, 0.0); uv = vec2<f32>(z, -y); }
        case 2u: { normal = vec3<f32>(0.0, 1.0, 0.0);  uv = vec2<f32>(x, z); }
        case 3u: { normal = vec3<f32>(0.0, -1.0, 0.0); uv = vec2<f32>(x, z); }
        case 4u: { normal = vec3<f32>(0.0, 0.0, 1.0);  uv = vec2<f32>(x, -y); }
        case 5u: { normal = vec3<f32>(0.0, 0.0, -1.0); uv = vec2<f32>(x, -y); }
        default: { normal = vec3<f32>(0.0, 1.0, 0.0);  uv = vec2<f32>(0.0, 0.0); }
    }
    
    var tangent: vec3<f32>;
    var bitangent: vec3<f32>;
    switch (face_id) {
        case 0u, 1u: {
            tangent   = vec3<f32>(0.0, 1.0, 0.0);
            bitangent = vec3<f32>(0.0, 0.0, 1.0);
        }
        case 2u, 3u: {
            tangent   = vec3<f32>(1.0, 0.0, 0.0);
            bitangent = vec3<f32>(0.0, 0.0, 1.0);
        }
        default: {
            tangent   = vec3<f32>(1.0, 0.0, 0.0);
            bitangent = vec3<f32>(0.0, 1.0, 0.0);
        }
    }
    
    var final_pos = local_pos;
    if env.is_fluid == 0u {
        if tex_id == 13u {
            let vid = vertex_index % 4u;
            let min_x = 0.4375; let max_x = 0.5625;
            let min_y = 0.0;    let max_y = 0.625;
            let min_z = 0.4375; let max_z = 0.5625;
            
            var dx = 0.0; var dy = 0.0; var dz = 0.0;
            var t_u = 0.0; var t_v = 0.0;
            
            if face_id == 0u {
                dx = max_x;
                dy = select(min_y, max_y, vid == 1u || vid == 2u);
                dz = select(max_z, min_z, vid == 2u || vid == 3u);
                t_u = select(0.5625, 0.4375, vid == 2u || vid == 3u);
                t_v = select(1.0, 0.375, vid == 1u || vid == 2u);
            } else if face_id == 1u {
                dx = min_x;
                dy = select(min_y, max_y, vid == 1u || vid == 2u);
                dz = select(min_z, max_z, vid == 2u || vid == 3u);
                t_u = select(0.4375, 0.5625, vid == 2u || vid == 3u);
                t_v = select(1.0, 0.375, vid == 1u || vid == 2u);
            } else if face_id == 2u {
                dy = max_y;
                dx = select(min_x, max_x, vid == 2u || vid == 3u);
                dz = select(min_z, max_z, vid == 1u || vid == 2u);
                t_u = select(0.4375, 0.5625, vid == 2u || vid == 3u);
                t_v = select(0.375, 0.5, vid == 1u || vid == 2u);
            } else if face_id == 3u {
                dy = min_y;
                dx = select(min_x, max_x, vid == 2u || vid == 3u);
                dz = select(max_z, min_z, vid == 1u || vid == 2u);
                t_u = select(0.4375, 0.5625, vid == 2u || vid == 3u);
                t_v = select(1.0, 0.875, vid == 1u || vid == 2u);
            } else if face_id == 4u {
                dz = max_z;
                dx = select(min_x, max_x, vid == 1u || vid == 2u);
                dy = select(min_y, max_y, vid == 2u || vid == 3u);
                t_u = select(0.4375, 0.5625, vid == 1u || vid == 2u);
                t_v = select(1.0, 0.375, vid == 2u || vid == 3u);
            } else if face_id == 5u {
                dz = min_z;
                dx = select(max_x, min_x, vid == 1u || vid == 2u);
                dy = select(min_y, max_y, vid == 2u || vid == 3u);
                t_u = select(0.5625, 0.4375, vid == 1u || vid == 2u);
                t_v = select(1.0, 0.375, vid == 2u || vid == 3u);
            }
            
            let flow = input.flow_vector;
            if flow.x != 0.0 || flow.y != 0.0 {
                dy += 0.2;
                dx += flow.x * 0.45;
                dz += flow.y * 0.45;
                if dy > 0.5 {
                    dx -= flow.x * 0.25;
                    dz -= flow.y * 0.25;
                }
            }
            final_pos = vec3<f32>(x + dx, y + dy, z + dz);
            uv = vec2<f32>(t_u, t_v);
        } else {
            let vid = vertex_index % 4u;
            let quad_sign_x = select(-1.0, 1.0, (vid == 1u || vid == 2u));
            let quad_sign_y = select(-1.0, 1.0, (vid == 2u || vid == 3u));
            let edge_bias = tangent * quad_sign_x * 0.0005 + bitangent * quad_sign_y * 0.0005;
            final_pos = local_pos + edge_bias;
        }
    }

    let model = get_world_from_local(input.instance_index);

    // 🌲 蓄力劈砍缺口 (Chop Notches in Shader)
    var adjusted_local = final_pos;
    if env.is_fluid == 0u && env.mining_data.w > 0.0 {
        let chunk_world_base = model[3].xyz;
        let world_v = chunk_world_base + final_pos;
        let target_center = env.mining_data.xyz + vec3<f32>(0.5, 0.5, 0.5);
        let diff = world_v - target_center;
        if abs(diff.x) <= 0.51 && abs(diff.y) <= 0.51 && abs(diff.z) <= 0.51 {
            let to_cam = normalize(env.camera_pos.xyz - target_center);
            let facing = dot(normal, to_cam);
            if facing > 0.2 {
                let vert_factor = 1.0 - abs(diff.y) * 1.5;
                let notch_depth = env.mining_data.w * 0.38 * max(vert_factor, 0.2);
                let indent = -to_cam * notch_depth;
                adjusted_local += indent;
            }
        }
    }

    let world_pos = model * vec4<f32>(adjusted_local, 1.0);

    // 🌍 世界曲率同步 (與 lod.wgsl 共用公式，確保近遠景交界無階差)
    var curved_pos = world_pos.xyz;
    if env.curvature_radius > 1.0 {
        let d_vec = world_pos.xz - view_bindings::view.world_position.xz;
        let dist_sq = dot(d_vec, d_vec);
        curved_pos.y -= dist_sq / (2.0 * env.curvature_radius);
    }

    out.world_position = world_pos;
    out.world_normal = (model * vec4<f32>(normal, 0.0)).xyz;
    out.clip_position = position_world_to_clip(curved_pos);
    out.uv = uv;
    out.texture_index = tex_id;
    out.sky_light = f32(sky_light_int);
    out.block_light = f32(block_light_int);
    out.flow_vector = input.flow_vector;
    
    return out;
}

struct FragmentInput {
    @builtin(front_facing) is_front: bool,
    @builtin(position) frag_coord: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) @interpolate(perspective, center) uv: vec2<f32>,
    @location(3) @interpolate(flat) texture_index: u32,
    @location(4) sky_light: f32,
    @location(5) block_light: f32,
    @location(6) flow_vector: vec2<f32>,
};

#ifdef PREPASS_PIPELINE
@fragment
fn fragment(in: FragmentInput) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
#else
@fragment
fn fragment(in: FragmentInput) -> @location(0) vec4<f32> {
    let cam_pos = view_bindings::view.world_position;
    let n = normalize(in.world_normal);
    let sun_d = normalize(env.sun_dir.xyz);
    let sun_vis = smoothstep(-0.06, 0.16, env.sun_dir.y);
    let sunset = clamp(1.0 - abs(env.sun_dir.y - 0.12) / 0.28, 0.0, 1.0) * smoothstep(-0.08, 0.06, env.sun_dir.y);
    let warm_sun = mix(vec3<f32>(1.08, 1.02, 0.92), vec3<f32>(1.28, 0.68, 0.36), sunset);
    let cool_sky = mix(vec3<f32>(0.68, 0.80, 1.00), vec3<f32>(0.76, 0.66, 0.80), sunset);

    var animated_uv = in.uv;
    if env.is_fluid == 1u && in.texture_index == 4u {
        var world_uv = in.uv;
        let abs_n = abs(n);
        if abs_n.y > 0.5 {
            world_uv = in.world_position.xz;
        } else if abs_n.x > 0.5 {
            world_uv = vec2<f32>(in.world_position.z, -in.world_position.y);
        } else {
            world_uv = vec2<f32>(in.world_position.x, -in.world_position.y);
        }
        animated_uv = world_uv + view_bindings::globals.time * env.fluid_scroll_speed * in.flow_vector;
    }

    let tex_color = textureSample(array_texture, array_sampler, animated_uv, in.texture_index);
    if env.is_fluid == 0u && tex_color.a < 0.1 {
        discard;
    }

    let eff_sky = in.sky_light * env.sky_factor;
    let final_light = max(eff_sky, in.block_light);
    let light_ratio = final_light / 15.0;
    let shadow_intensity = select(0.0, light_ratio * (0.25 + 0.75 * light_ratio), light_ratio > 0.0);

    var albedo = tex_color.rgb;
    var final_alpha = tex_color.a;
    var final_rgb = vec3<f32>(0.0);

    if env.is_fluid == 1u && in.texture_index == 4u {
        // 🌊 次世代有機水體：3 層非正交旋轉浪湧波紋 + 距離柔化（杜絕高空條紋）+ 菲涅爾倒影 + 太陽高光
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

        let water_base = tex_color.rgb * vec3<f32>(0.14, 0.36, 0.72) * shadow_intensity;
        let sky_refl = env.fog_color.rgb * (0.95 + 0.25 * sun_vis);

        let half_v = normalize(sun_d + view_to_cam);
        let spec = pow(max(dot(wave_n, half_v), 0.0), 96.0) * sun_vis * shadow_intensity * 1.4;

        final_rgb = mix(water_base, sky_refl, fresnel) + warm_sun * spec;
        final_alpha = clamp(mix(0.54, 0.92, fresnel * 0.85), 0.48, 0.96);
    } else {
        let frost = env.season_tint.w;
        if in.texture_index == 2u || in.texture_index == 7u {
            albedo = albedo * env.season_tint.rgb;
            albedo = mix(albedo, vec3<f32>(0.88, 0.92, 0.96), frost * 0.55 * max(n.y, 0.0));
        } else if in.texture_index == 29u {
            let spruce_tint = mix(vec3<f32>(0.28, 0.48, 0.32), vec3<f32>(0.42, 0.56, 0.52), frost * 0.5);
            albedo = albedo * spruce_tint;
            albedo = mix(albedo, vec3<f32>(0.88, 0.93, 0.97), frost * 0.45 * max(n.y, 0.0));
        } else if in.texture_index == 12u {
            albedo = albedo * vec3<f32>(0.8, 0.9, 1.0);
        } else if in.texture_index == 30u {
            albedo = albedo * vec3<f32>(0.80, 0.92, 1.0);
        }

        // ☀️ 方向暖陽光 + 冷藍半球天光 + 6 面經典立體明暗（與 lod.wgsl 100% 同步）
        let face_bias = select(
            select(0.84, 0.90, abs(n.z) > 0.5),
            select(0.56, 1.0, n.y > 0.0),
            abs(n.y) > 0.5
        );
        let n_dot_l = max(dot(n, sun_d), 0.0);
        let outdoor_shade = warm_sun * (0.58 * n_dot_l * sun_vis) + cool_sky * (0.62 * face_bias);
        let torch_shade = vec3<f32>(1.08, 0.92, 0.74) * (0.76 + 0.24 * face_bias);

        // 室外天光主導時用方向暖陽光＋冷影，洞穴純火把處用暖火光，火把本體 (13u) 恆定滿亮
        let sky_dom = clamp(eff_sky / max(final_light, 0.001), 0.0, 1.0);
        let lit_tint = select(
            mix(torch_shade, outdoor_shade, sky_dom),
            vec3<f32>(1.0, 1.0, 1.0),
            in.texture_index == 13u
        );

        final_rgb = albedo * shadow_intensity * lit_tint;
    }

    // 🚀 遠景大氣透視迷霧 + 向陽金色散射霞光 (Sun Haze)
    let to_frag = in.world_position.xyz - cam_pos;
    let dist = length(to_frag);
    let view_dir = to_frag / max(dist, 0.0001);
    let fog_range = max(env.fog_end - env.fog_start, 1.0);
    let fog_t = clamp((dist - env.fog_start) / fog_range, 0.0, 1.0);
    let fog_factor = pow(fog_t, 1.15);

    let sun_haze = pow(max(dot(view_dir, sun_d), 0.0), 6.0) * sun_vis;
    let scattered_fog = mix(env.fog_color.rgb, warm_sun * 0.92, sun_haze * (0.22 + 0.38 * sunset));

    // 🌌 洞穴深淵感知：僅在海平面以下無天光封閉洞穴過渡為深邃黑霧
    let is_underground = clamp((256.0 - in.world_position.y) / 64.0, 0.0, 1.0);
    let cave_darkness = (1.0 - clamp(eff_sky / 12.0, 0.0, 1.0)) * is_underground;
    let dark_abyss_color = vec3<f32>(0.001, 0.002, 0.005);
    let target_fog_color = mix(scattered_fog, dark_abyss_color, cave_darkness);

    final_rgb = mix(final_rgb, target_fog_color, fog_factor);
    if env.is_fluid == 1u {
        final_alpha = mix(final_alpha, 1.0, fog_factor);
    }

    return vec4<f32>(final_rgb, final_alpha);
}
#endif
