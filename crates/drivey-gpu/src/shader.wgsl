// The Drivey silhouette shader (materials.js), in WGSL.
//
// Every vertex carries a shade 0..1 through a duotone ramp
// dark → full → light, an alpha, a distance fade and a bulge direction.
// `screen_z` is the OpenGL clip-space z before the divide (about the view
// distance in metres), which Drivey used for both the fade and the bulge;
// the GPU gets a reverse-z projection instead, so both are passed.

struct Uniforms {
    model_view: mat4x4<f32>,
    projection: mat4x4<f32>,
    gl_projection: mat4x4<f32>,
    // xy = resolution in pixels
    resolution: vec4<f32>,
    // x = scramble, y = dither magnitude, z = fade to the background
    params: vec4<f32>,
    full_tint: vec4<f32>,
    dark_tint: vec4<f32>,
    light_tint: vec4<f32>,
    background: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VertexIn {
    @location(0) position: vec3<f32>,
    // shade, alpha, (bulge + 1) / 2, unused: bytes read as 0..1.
    @location(1) packed: vec4<f32>,
    @location(2) fade: f32,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) shade: f32,
    @location(1) alpha: f32,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var view_pos = u.model_view * vec4<f32>(v.position, 1.0);
    let screen_z = (u.gl_projection * view_pos).z;
    var out: VertexOut;
    out.shade = clamp(v.packed.x - v.fade * screen_z / u.resolution.y, 0.0, 1.0);
    out.alpha = v.packed.y;
    // About a pixel up or down, to hide cracks between caps and walls.
    let bulge = v.packed.z * 2.0 - 1.0;
    view_pos.y += bulge * screen_z * 0.9 / u.resolution.y;
    out.clip = u.projection * view_pos;
    return out;
}

fn rand(uv: vec2<f32>, t: f32) -> f32 {
    let a = 12.9898;
    let b = 78.233;
    let c = 43758.5453;
    let dt = dot(uv, vec2<f32>(a, b));
    let sn = dt - 3.14159265359 * floor(dt / 3.14159265359);
    return fract(sin(sn) * c + t);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // In the fragment stage the position builtin is the window coordinate.
    let dither = (rand(in.clip.xy, u.params.x) - 0.5) * u.params.y;
    let shade = clamp(in.shade + dither, 0.0, 1.0);
    var color: vec3<f32>;
    if shade < 0.5 {
        color = mix(u.dark_tint.rgb, u.full_tint.rgb, shade * 2.0);
    } else {
        color = mix(u.full_tint.rgb, u.light_tint.rgb, shade * 2.0 - 1.0);
    }
    return vec4<f32>(mix(color, u.background.rgb, u.params.z), in.alpha);
}
