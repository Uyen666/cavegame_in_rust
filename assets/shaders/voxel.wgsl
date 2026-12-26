#import bevy_pbr::mesh_functions::{get_world_from_local, mesh_position_local_to_clip}
#import bevy_pbr::mesh_view_bindings as view_bindings

struct VertexInput {
    @builtin(instance_index) instance_index: u32,
    @location(0) packed_data: u32,
    @location(1) flow_vector: vec2<f32>,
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
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
    fog_color: vec4<f32>,
    camera_pos: vec4<f32>,
    mining_data: vec4<f32>,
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
    
    var tex_id = 4u;
    var y_offset_down = 0.0;
    
    if env.is_fluid == 1u {
        y_offset_down = f32((input.packed_data >> 19u) & 0x7u) / 8.0;
    } else {
        tex_id = (input.packed_data >> 19u) & 0x1Fu;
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
                // 牆面火把：底座抬高至 0.2，向牆面靠攏，頭部向外傾斜
                dy += 0.2;
                // 推送 0.45 以將底部強制推入牆體 0.1 單位 (0.5 + 0.45 + 0.125 = 1.075)
                dx += flow.x * 0.45;
                dz += flow.y * 0.45;
                if dy > 0.5 { // 如果是頂部頂點 (0.625 + 0.2 = 0.825)
                    dx -= flow.x * 0.25; // 遠離牆面 (向外傾斜)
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
    // 當玩家蓄力砍伐原木時，根據 mining_progress 在面朝玩家的一側頂點即時凹陷形成 V 型切口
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

    out.world_position = model * vec4<f32>(adjusted_local, 1.0);
    out.world_normal = (model * vec4<f32>(normal, 0.0)).xyz;
    out.clip_position = mesh_position_local_to_clip(
        model,
        vec4<f32>(adjusted_local, 1.0)
    );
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
    var animated_uv = in.uv;
    if env.is_fluid == 1u && in.texture_index == 4u {
        var world_uv = in.uv;
        let abs_n = abs(in.world_normal);
        if abs_n.y > 0.5 {
            world_uv = fract(in.world_position.xz);
        } else if abs_n.x > 0.5 {
            world_uv = fract(vec2<f32>(in.world_position.z, -in.world_position.y));
        } else {
            world_uv = fract(vec2<f32>(in.world_position.x, -in.world_position.y));
        }
        animated_uv = fract(world_uv + view_bindings::globals.time * env.fluid_scroll_speed * in.flow_vector);
    }

    let tex_color = textureSample(array_texture, array_sampler, animated_uv, in.texture_index);
    if env.is_fluid == 0u && tex_color.a < 0.1 {
        discard;
    }
    let final_light = max(in.sky_light * env.sky_factor, in.block_light);
    let light_ratio = final_light / 15.0;
    // 平滑感官光照衰減曲線 (Smooth Perceptual Lighting Falloff)：
    // 解決純二次方 (x^2) 在相鄰光階間過於陡峭造成的光圈斷層，
    // 同時在 final_light == 0.0 時嚴格保持 0.0 (絕對漆黑無光)。
    let shadow_intensity = select(0.0, light_ratio * (0.25 + 0.75 * light_ratio), light_ratio > 0.0);
    
    var final_rgb = tex_color.rgb * shadow_intensity;
    var final_alpha = tex_color.a; 

    if env.is_fluid == 1u && in.texture_index == 4u {
        let water_tint = vec4<f32>(0.15, 0.35, 0.75, 0.55);
        final_rgb = final_rgb * water_tint.rgb;
        final_alpha = water_tint.a;
    } else if env.is_fluid == 0u {
        if in.texture_index == 2u || in.texture_index == 7u {
            // Grass top and Oak leaves
            let foliage_tint = vec3<f32>(0.45, 0.75, 0.35); // Natural lush green
            final_rgb = final_rgb * foliage_tint;
        } else if in.texture_index == 29u {
            // Spruce leaves deeper boreal conifer green
            let spruce_tint = vec3<f32>(0.28, 0.48, 0.32);
            final_rgb = final_rgb * spruce_tint;
        } else if in.texture_index == 12u {
            // Glass slight blue/cyan tint for better visibility
            let glass_tint = vec3<f32>(0.8, 0.9, 1.0);
            final_rgb = final_rgb * glass_tint;
        }
    }
    
    // 🚀 遠景迷霧平滑插值 (Distance Fog Falloff)
    // 使用當前 View 相機的真實世界坐標 (view_bindings::view.world_position) 計算幾何距離，
    // 徹底消除 UI 離屏 3D 預覽攝影棚因距離主玩家世界坐標過遠而被誤染為 100% 天空迷霧的致命破綻！
    let cam_pos = view_bindings::view.world_position;
    let dist = length(in.world_position.xyz - cam_pos);
    let fog_range = max(env.fog_end - env.fog_start, 1.0);
    let fog_factor = clamp((dist - env.fog_start) / fog_range, 0.0, 1.0);

    // 🌌 洞穴深淵感知 (Cave Abyss Absorption)：
    // 僅在地底深處且無陽光的封閉空間 (Y < 256.0 且 sky_light 缺失)，遠景迷霧才向深邃黑色過渡；
    // 高空與開闊陸地 (Y >= 256.0) 的大氣迷霧永遠保持純淨壯闊的天空散射色，根絕遠山明暗不一雜斑！
    let is_underground = clamp((256.0 - in.world_position.y) / 64.0, 0.0, 1.0);
    let cave_darkness = (1.0 - clamp((in.sky_light * env.sky_factor) / 12.0, 0.0, 1.0)) * is_underground;
    let dark_abyss_color = vec3<f32>(0.001, 0.002, 0.005);
    let target_fog_color = mix(env.fog_color.rgb, dark_abyss_color, cave_darkness);

    final_rgb = mix(final_rgb, target_fog_color, fog_factor);
    if env.is_fluid == 1u {
        final_alpha = mix(final_alpha, 1.0, fog_factor);
    }

    return vec4<f32>(final_rgb, final_alpha);
}
#endif
