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
    // xy = resolution in pixels, z = how lit the obstruction lights are
    // (0 by day: the colour of their structure), w = how strongly a posed
    // model glows from inside (a hot-air balloon's burner)
    resolution: vec4<f32>,
    // x = scramble, y = dither magnitude, z = fade to the background
    params: vec4<f32>,
    full_tint: vec4<f32>,
    dark_tint: vec4<f32>,
    light_tint: vec4<f32>,
    background: vec4<f32>,
    // x = how far road paint goes toward its own colour (0 = the duotone
    // like everything else), y = how far the holiday lights go toward
    // theirs, z = how much they show, w = how bright road paint is (1 by
    // day, darker at night).
    paint: vec4<f32>,
    // The direction to the sun and the world's up, in view space.
    sun: vec4<f32>,
    up: vec4<f32>,
    // x, y = the sky's shade at the horizon and overhead, z = how much the
    // City's windows mirror the sky, w = how much the other windows (the
    // trains', towns', shopfronts', the Albatross's) do.
    glass: vec4<f32>,
    // The sky's palette.
    sky_dark: vec4<f32>,
    sky_full: vec4<f32>,
    sky_light: vec4<f32>,
    // x = 1 where the Central Systems Matrix's floor draws its glowing grid
    // (the Cartoon look), else 0; y, z, w unused.
    grid: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VertexIn {
    @location(0) position: vec3<f32>,
    // shade, alpha, (bulge + 1) / 2, cockpit light number / 255 (0 = none,
    // 255 = white road paint, 254 = yellow, 253 = the sky): bytes read as
    // 0..1.
    @location(1) packed: vec4<f32>,
    // The fade as 16-bit float bits, the piece's id (the blueprint look).
    @location(2) extra: vec2<u32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) shade: f32,
    @location(1) alpha: f32,
    // 0..1 toward the cockpit's amber flash colour.
    @location(2) flash: f32,
    @location(3) @interpolate(flat) id: u32,
    // View-space position before the bulge, for the faces' directions in
    // the outlined looks.
    @location(4) view: vec3<f32>,
    // Road paint: its shade before the distance fade, negative for the
    // yellow; 0 for anything else.
    @location(5) paint: f32,
    // A light: 1 for street lamps and the cars' headlights (shade 1 before
    // the distance fade), 2 for the obstruction lights high on tall
    // structures (the smokestacks), 3 for a train's window, 4 for its
    // headlamp, else 0.  Not the sky (blink 253), whose shade can pass 1 too.
    @location(6) lamp: f32,
    // A balloon's gore colour: its number + 1 (blink 240 to 247), else 0.
    @location(7) stripe: f32,
    // A City tower's window (blink 238): its world position, w 1; else 0.
    @location(8) window: vec4<f32>,
};

// Road paint: off-white and the centre line's yellow, mixed with the
// scene's own colour (render.rs PAINT_MIX) so they sit in the picture,
// and darker at night (paint.w).
const PAINT_WHITE: vec3<f32> = vec3<f32>(0.82, 0.82, 0.78);
const PAINT_YELLOW: vec3<f32> = vec3<f32>(0.92, 0.68, 0.12);

// Lights in the Cartoon look: white, as in Drivey, and aviation red on
// anything taller than OBSTRUCTION_HEIGHT metres.
const LAMP_WHITE: vec3<f32> = vec3<f32>(1.0, 1.0, 1.0);
// A lighthouse beam's light.
const BEAM_LIGHT: vec3<f32> = vec3<f32>(1.0, 0.95, 0.8);
const OBSTRUCTION_RED: vec3<f32> = vec3<f32>(1.0, 0.1, 0.06);
const OBSTRUCTION_HEIGHT: f32 = 30.0;
// Their shade when off by day: the dark of the structure they sit on.
const OBSTRUCTION_OFF_SHADE: f32 = 0.05;

// The cockpit light's glow: a warm amber, kept low.
const FLASH_COLOR: vec3<f32> = vec3<f32>(1.0, 0.8, 0.25);
const FLASH_STRENGTH: f32 = 0.6;
// Seconds of one cockpit light's cycle (see vs_main).
const LIGHT_CYCLE: f32 = 40.0;

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var view_pos = u.model_view * vec4<f32>(v.position, 1.0);
    let screen_z = (u.gl_projection * view_pos).z;
    var out: VertexOut;
    let shade = v.packed.x;
    var flash = 0.0;
    let light = round(v.packed.w * 255.0);
    if light == 255.0 {
        out.paint = max(shade, 1e-3);
    } else if light == 254.0 {
        out.paint = -max(shade, 1e-3);
    } else if light >= 240.0 && light < 250.0 {
        out.stripe = light - 239.0;
    } else if light == 239.0 {
        // The Albatross's porthole: brass (stripe colour 2) by day, lit
        // like a coach window (lamp 3, below) after sunset.
        out.stripe = 3.0;
    } else if light >= 222.0 && light < 238.0 {
        // A billboard's colour (drivey_core::billboard): 31 and up.
        out.stripe = light - 191.0;
    } else if light >= 174.0 && light < 190.0 {
        // The same colours on the blimp's screens, which shine by day too:
        // 47 and up.
        out.stripe = light - 127.0;
    } else if light >= 190.0 && light < 204.0 {
        // A modern hot-air balloon's colour: stripe colours 10 up.
        out.stripe = light - 179.0;
    } else if light >= 204.0 && light < 218.0 {
        // The same lit from inside by its burner: negative.
        out.stripe = -(light - 193.0);
    } else if light == 218.0 || light == 219.0 {
        // The Albatross's lower sides and belly: stripe colours 24 and 25.
        out.stripe = light - 193.0;
    } else if light == 220.0 {
        // The Matrix's grid floor (drivey_core::grid): static, so its
        // position is the world's; w = 2 tells it from a City window.
        out.window = vec4<f32>(v.position, 2.0);
    } else if light == 238.0 {
        // A City tower's window: static, so its position is the world's.
        out.window = vec4<f32>(v.position, 1.0);
    } else if light > 0.0 && light < 250.0 {
        // The cockpit's triangle lights (see drivey_core::cockpit), a slow
        // kaleidoscope: each runs its own 40 s cycle from its own offset:
        // fades in over 4 s, stays lit 16 to 30 s (a new pick each cycle),
        // fades out over 4 s, and stays dark the rest of the cycle (2 to
        // 16 s).  On average it glows 27 s of 40 counting half of each
        // fade, so about two thirds are lit at any moment.  600 s (the time
        // uniform's wrap) is 15 cycles.
        let t = u.params.w + fract(sin(light * 91.7) * 43758.5453) * LIGHT_CYCLE;
        let cycle = floor(t / LIGHT_CYCLE);
        let k = t - cycle * LIGHT_CYCLE;
        let lit = 16.0 + 14.0 * fract(sin(cycle * 12.9898 + light * 78.233) * 43758.5453);
        flash = smoothstep(0.0, 4.0, k) * (1.0 - smoothstep(4.0 + lit, 8.0 + lit, k));
    }
    let fade = unpack2x16float(v.extra.x).x;
    out.shade = clamp(shade - fade * screen_z / u.resolution.y, 0.0, 1.0);
    if light == 0.0 && shade >= 0.99 {
        out.lamp = select(1.0, 2.0, v.position.z > OBSTRUCTION_HEIGHT);
    } else if light == 239.0 {
        out.lamp = 3.0;
    } else if light == 251.0 || light == 252.0 {
        // A train's coach window (251) or headlamp (252), lit after sunset.
        out.lamp = light - 248.0;
    } else if light == 250.0 {
        // A lighthouse's beam, shown only after sunset.
        out.lamp = 5.0;
    }
    out.alpha = v.packed.y;
    out.id = v.extra.y;
    out.view = view_pos.xyz;
    out.flash = flash * FLASH_STRENGTH;
    // About a pixel up or down, to hide cracks between caps and walls.
    let bulge = v.packed.z * 2.0 - 1.0;
    view_pos.y += bulge * screen_z * 0.9 / u.resolution.y;
    out.clip = u.projection * view_pos;
    return out;
}

// Stars: one camera-facing sprite per star (six vertices, no vertex
// buffer), drawn by the fragment shader.  Three kinds: a crisp round dot;
// a big star (a darker disc under a bright four-pointed star); a neutron
// star (a darker disc with two twisting jets).  Never smaller than
// two pixels across; one that would be smaller is dimmed instead (in
// proportion to its size, not its area, so distant stars still read as
// speckles), and fades rather than flickers.
struct StarIn {
    @location(0) position: vec3<f32>,
    @location(1) size: f32,
    // shade, fade, alpha, kind
    @location(2) look: vec4<f32>,
    // angle (radians), animation seed, unused, unused
    @location(3) extra: vec4<f32>,
};

struct StarOut {
    @builtin(position) clip: vec4<f32>,
    // Sprite coordinates, in units of the star's radius.
    @location(0) local: vec2<f32>,
    @location(1) shade: f32,
    @location(2) alpha: f32,
    @location(3) @interpolate(flat) kind: f32,
    @location(4) @interpolate(flat) seed: f32,
    // A holiday bulb's colour: 0 warm white, 1 red, 2 green, 3 yellow; a
    // lantern's flame radius in sprite units.
    @location(5) @interpolate(flat) colour: f32,
};

const MIN_STAR_PIXELS: f32 = 2.0;
// Largest radius of an ordinary star, as a fraction of the screen height.
const MAX_STAR_SCREEN: f32 = 0.006;
// A neutron star's jets reach this many radii each way.
const JET_LENGTH: f32 = 4.0;
// A holiday bulb's warm white.
const BULB_WARM: vec3<f32> = vec3<f32>(1.0, 0.84, 0.55);
// An oil lantern's flame and its glow.
const LANTERN_FLAME: vec3<f32> = vec3<f32>(1.0, 0.86, 0.5);
const LANTERN_GLOW: vec3<f32> = vec3<f32>(1.0, 0.62, 0.22);
// The least a far lantern keeps of its brightness: a point of light
// stays visible however small its glow becomes.
const LANTERN_FAR: f32 = 0.8;
// A lantern's least radius on screen, pixels: a far town still shows its
// lights.
const LANTERN_PIXELS: f32 = 3.0;
// A lantern's flame: a fifth of its glow's radius, but never under this
// many pixels, so a far one is a bright point rather than a smudge.
const FLAME_PIXELS: f32 = 1.5;
// A coloured string's red, green and yellow.
const BULB_RED: vec3<f32> = vec3<f32>(1.0, 0.18, 0.12);
// A boat's navigation lamps.
const NAV_RED: vec3<f32> = vec3<f32>(1.0, 0.12, 0.08);
const NAV_GREEN: vec3<f32> = vec3<f32>(0.1, 1.0, 0.35);
const NAV_WHITE: vec3<f32> = vec3<f32>(1.0, 0.97, 0.9);
const BULB_GREEN: vec3<f32> = vec3<f32>(0.2, 0.9, 0.3);
const BULB_YELLOW: vec3<f32> = vec3<f32>(1.0, 0.82, 0.15);
// The jets' twist, radians a second: a whole turn every 2 s, so the
// 600 s wrap of the time uniform never shows as a jump.
const TWIST: f32 = 3.14159265;

@vertex
fn vs_star(@builtin(vertex_index) index: u32, s: StarIn) -> StarOut {
    var corners = array<vec2<f32>, 6>(
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0),
    );
    let kind = s.look.w;
    var extent = vec2<f32>(1.0, 1.0);
    if kind > 1.5 && kind < 2.5 {
        extent = vec2<f32>(1.0, JET_LENGTH);
    }
    let local = corners[index] * extent;
    let c = cos(s.extra.x);
    let sn = sin(s.extra.x);
    let turned = vec2<f32>(c * local.x - sn * local.y, sn * local.x + c * local.y);

    var view_pos = u.model_view * vec4<f32>(s.position, 1.0);
    if kind > 3.5 {
        // A lantern's glow comes forward by half its width, so that the
        // lamp's own case or glass room does not hide it.
        let d = length(view_pos.xyz);
        view_pos = vec4<f32>(view_pos.xyz * max(0.0, 1.0 - 0.5 * s.size / max(d, 1e-3)), 1.0);
    }
    let screen_z = (u.gl_projection * view_pos).z;
    var clip = u.projection * view_pos;
    // Radius in pixels at this distance (projection[1][1] is the focal
    // length in units of half the screen height).
    let w = max(clip.w, 1e-4);
    let pixels = 0.5 * s.size * u.projection[1][1] * 0.5 * u.resolution.y / w;
    var shown = max(pixels, select(MIN_STAR_PIXELS, LANTERN_PIXELS, kind > 3.5));
    // An ordinary star the path happens to pass right by (a hairpin brings
    // the camera within metres of one) would fill a corner like a moon;
    // it stays a dot of at most this radius instead.
    if kind < 0.5 || (kind > 2.5 && kind < 3.5) {
        shown = min(shown, MAX_STAR_SCREEN * u.resolution.y);
    }
    var dim = min(1.0, pixels / shown);
    if kind > 3.5 {
        dim = max(dim, LANTERN_FAR);
    }
    clip = vec4<f32>(clip.xy + turned * shown * 2.0 / u.resolution.xy * clip.w, clip.zw);
    var out: StarOut;
    out.clip = clip;
    out.local = local;
    out.shade = clamp(s.look.x - s.look.y * screen_z / u.resolution.y, 0.0, 1.0);
    out.alpha = s.look.z * dim;
    out.kind = kind;
    out.seed = s.extra.y;
    out.colour = s.extra.z;
    if kind > 3.5 {
        out.colour = min(max(0.2 * pixels, FLAME_PIXELS) / shown, 0.6);
    }
    if kind > 4.5 {
        // A lamp's colour rides in the seed: it does not flicker.
        out.seed = s.extra.z;
    }
    return out;
}

fn ramp(shade: f32) -> vec3<f32> {
    if shade > 1.0 {
        // Past the light end toward white: the night sky's lights, which
        // must show even where the palette's light end is a dim violet.
        return mix(u.light_tint.rgb, vec3<f32>(1.0), min(shade - 1.0, 1.0));
    }
    if shade < 0.5 {
        return mix(u.dark_tint.rgb, u.full_tint.rgb, shade * 2.0);
    }
    return mix(u.full_tint.rgb, u.light_tint.rgb, shade * 2.0 - 1.0);
}

// The darker disc under big and neutron stars: `radius` in sprite units,
// a soft edge and a faint halo.  Returns colour and coverage.
fn disc(p: vec2<f32>, radius: f32, shade: f32) -> vec4<f32> {
    let r = length(p);
    let body = 1.0 - smoothstep(radius * 0.85, radius, r);
    // Gone well before the sprite's edge, or the square would show.
    let halo = 0.35 * exp(-3.0 * r * r / (radius * radius * 4.0)) * (1.0 - smoothstep(0.6, 0.95, r));
    return vec4<f32>(ramp(shade - 0.2), max(body * 0.95, halo));
}

@fragment
fn fs_star(in: StarOut) -> @location(0) vec4<f32> {
    let t = u.params.w;
    var color: vec3<f32>;
    var cover: f32;
    if in.kind > 4.5 {
        // A navigation lamp: a steady white, red or green point in a soft
        // glow of its colour; lit after sunset (resolution.z) in the
        // Cartoon look (paint.y), out otherwise.
        let d = length(in.local);
        let edge = max(fwidth(d), 1e-4);
        var own = NAV_WHITE;
        if in.seed > 1.5 {
            own = NAV_GREEN;
        } else if in.seed > 0.5 {
            own = NAV_RED;
        }
        let core = 1.0 - smoothstep(in.colour - edge, in.colour + edge, d);
        let glow = 0.6 * exp(-5.0 * d * d) * (1.0 - smoothstep(0.7, 1.0, d));
        let lit = u.resolution.z * u.paint.y;
        color = mix(own, vec3<f32>(1.0), core * 0.5);
        cover = max(core, glow) * lit;
        return vec4<f32>(mix(color, u.background.rgb, u.params.z), in.alpha * cover);
    }
    if in.kind > 3.5 {
        // An oil lantern: a bright flame in a soft warm glow, flickering
        // a little; lit after sunset (resolution.z) in the Cartoon look
        // (paint.y), out otherwise.
        let d = length(in.local);
        let edge = max(fwidth(d), 1e-4);
        let flicker = 0.9 + 0.06 * sin(t * 7.3 + in.seed) + 0.04 * sin(t * 13.1 + in.seed * 1.7);
        let flame = 1.0 - smoothstep(in.colour - edge, in.colour + edge, d);
        let glow = 0.75 * exp(-4.0 * d * d) * (1.0 - smoothstep(0.7, 1.0, d));
        let lit = u.resolution.z * u.paint.y * flicker;
        color = mix(LANTERN_GLOW, LANTERN_FLAME, flame);
        cover = max(flame, glow) * lit;
        return vec4<f32>(mix(color, u.background.rgb, u.params.z), in.alpha * cover);
    }
    if in.kind > 2.5 {
        // A holiday bulb: a round dot, warm white (or the palette's light
        // end, whitened, in the looks that keep their own colours), each
        // slowly brightening and dimming on its own.
        let d = length(in.local);
        let edge = max(fwidth(d), 1e-4);
        let speed = 0.6 + 0.8 * fract(in.seed * 0.137);
        let twinkle = 0.75 + 0.25 * sin(t * speed + in.seed);
        cover = (1.0 - smoothstep(0.9 - edge, 0.9 + edge, d)) * twinkle * u.paint.z;
        var own = BULB_WARM;
        if in.colour > 2.5 {
            own = BULB_YELLOW;
        } else if in.colour > 1.5 {
            own = BULB_GREEN;
        } else if in.colour > 0.5 {
            own = BULB_RED;
        }
        color = mix(mix(u.light_tint.rgb, vec3<f32>(1.0), 0.6), own, u.paint.y);
        return vec4<f32>(mix(color, u.background.rgb, u.params.z), in.alpha * cover);
    }
    if in.kind < 0.5 {
        // A flat round dot with a crisp edge, smoothed over about a pixel
        // (Drivey's cut-out look; a glow made the stars look like clouds).
        let d = length(in.local);
        let edge = max(fwidth(d), 1e-4);
        cover = 1.0 - smoothstep(0.9 - edge, 0.9 + edge, d);
        color = ramp(in.shade);
    } else if in.kind < 1.5 {
        // Big star: a four-pointed star (an astroid, its tips rounded off
        // by the soft edge) over a darker disc.
        let under = disc(in.local, 0.55, in.shade);
        let p = abs(in.local) + vec2<f32>(1e-4);
        let twinkle = 1.0 + 0.04 * sin(t * 2.3 + in.seed);
        let f = pow(pow(p.x, 0.62) + pow(p.y, 0.62), 1.0 / 0.62) / twinkle;
        let rays = 1.0 - smoothstep(0.8, 1.0, f);
        color = mix(under.rgb, ramp(in.shade), rays);
        cover = max(under.a, rays);
    } else {
        // Neutron star: a darker disc and two jets.  Each jet is a flat
        // ribbon twisting about its axis: its two edges, at plus and minus
        // half its width times cos(twist), cross where it turns edge-on.
        // It flares toward the tip, curls a little and fades out.
        let under = disc(in.local, 0.6, in.shade);
        let side = sign(in.local.y);
        let along = abs(in.local.y);
        let s = clamp(along / JET_LENGTH, 0.0, 1.0);
        let half = 0.1 + 0.5 * s * s;
        let twist = along * 2.2 - side * t * TWIST + in.seed;
        let curl = 0.25 * s * sin(along * 1.3 + in.seed + side);
        let e = half * cos(twist);
        let thick = 0.05 + 0.04 * s;
        let a = in.local.x - curl - e;
        let b = in.local.x - curl + e;
        let edges = exp(-(a * a) / (thick * thick)) + exp(-(b * b) / (thick * thick));
        let inside = step(abs(in.local.x - curl), abs(e)) * 0.3;
        let fade_in = smoothstep(0.35, 0.65, along);
        let fade_out = pow(1.0 - s, 1.2);
        let jet = clamp(edges + inside, 0.0, 1.0) * fade_in * fade_out;
        let bright = clamp(jet * 1.8, 0.0, 1.0);
        color = mix(under.rgb, ramp(in.shade), bright);
        cover = max(under.a, bright);
    }
    return vec4<f32>(mix(color, u.background.rgb, u.params.z), in.alpha * cover);
}

// Billboards' colours (drivey_core::billboard), and how bright their
// lamps make them after sunset.
const BOARD_LIT: f32 = 0.9;
// How much of a billboard's own colour shows by day, the rest being the
// scene's shade: muted by day, bright only when lit.
const BOARD_DAY: f32 = 0.4;
// The clock's LED colour (billboard's ORANGE), shown in full by day.
const BOARD_LED: u32 = 6u;
fn board_colour(k: u32) -> vec3<f32> {
    switch k {
        case 0u: { return vec3<f32>(0.96, 0.95, 0.9); }
        case 1u: { return vec3<f32>(0.9, 0.16, 0.12); }
        case 2u: { return vec3<f32>(0.98, 0.82, 0.18); }
        case 3u: { return vec3<f32>(0.18, 0.36, 0.85); }
        case 4u: { return vec3<f32>(0.2, 0.8, 0.3); }
        case 5u: { return vec3<f32>(0.0, 0.42, 0.26); }
        case 6u: { return vec3<f32>(1.0, 0.55, 0.12); }
        case 7u: { return vec3<f32>(0.2, 0.1, 0.04); }
        case 8u: { return vec3<f32>(0.2, 0.8, 0.88); }
        case 9u: { return vec3<f32>(0.04, 0.04, 0.06); }
        case 10u: { return vec3<f32>(0.85, 0.2, 0.75); }
        case 11u: { return vec3<f32>(0.55, 0.55, 0.58); }
        case 12u: { return vec3<f32>(0.52, 0.22, 0.92); }
        case 13u: { return vec3<f32>(0.05, 0.3, 0.1); }
        case 14u: { return vec3<f32>(0.72, 1.0, 0.78); }
        default: { return vec3<f32>(1.0, 0.32, 0.48); }
    }
}

// The City's windows (drivey_core::city): each its own cell of a world
// grid, so a window's cell picks when it lights.  Only windows that light
// at night are built.
const WINDOW_CELL: vec3<f32> = vec3<f32>(3.0, 3.0, 1.75);
// The towers' grid, metres: a tower's floor shares one tone.
const TOWER_GRID: f32 = 90.0;
const ROOM_WARM: vec3<f32> = vec3<f32>(1.0, 0.8, 0.5);
const ROOM_COOL: vec3<f32> = vec3<f32>(0.78, 0.88, 1.0);

// Four numbers in 0..1 from a cell of `size` (PCG-style integer hash).
fn cell_hash(p: vec3<f32>, size: vec3<f32>) -> vec4<f32> {
    let c = vec3<i32>(floor(p / size));
    var v = vec4<u32>(bitcast<vec3<u32>>(c), 0x9E37u);
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
    v = v ^ (v >> vec4<u32>(16u));
    v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
    return vec4<f32>(v >> vec4<u32>(8u)) / 16777216.0;
}

// 1 if the window at `p` is lit now, else 0: windows light one by one as
// dusk deepens (the after-sunset fade, resolution.z, passing each one's
// own threshold) and then stay lit.
fn city_window_lit(p: vec3<f32>) -> f32 {
    let h = cell_hash(p, WINDOW_CELL);
    return select(0.0, 1.0, u.resolution.z > 0.05 + 0.9 * h.x);
}

// A lit window's colour: mostly cool office light, a floor of a tower
// sharing its tone, each window a little brighter or dimmer.
fn city_window(p: vec3<f32>) -> vec3<f32> {
    let floor_tone = cell_hash(p, vec3<f32>(TOWER_GRID, TOWER_GRID, WINDOW_CELL.z));
    let tone = select(ROOM_COOL, ROOM_WARM, floor_tone.x > 0.75);
    return tone * (0.8 + 0.2 * cell_hash(p, WINDOW_CELL).y);
}

fn rand(uv: vec2<f32>, t: f32) -> f32 {
    let a = 12.9898;
    let b = 78.233;
    let c = 43758.5453;
    let dt = dot(uv, vec2<f32>(a, b));
    let sn = dt - 3.14159265359 * floor(dt / 3.14159265359);
    return fract(sin(sn) * c + t);
}

// How brightly a hot-air balloon's envelope glows when its burner lights
// it from inside after sunset.
const BALLOON_GLOW: vec3<f32> = vec3<f32>(1.25, 1.1, 0.9);

// Painted colours (drivey_core::air): balloons' gores, the muted ones of
// 19th-century balloons; the Albatross's paint; modern hot-air balloons'
// bright ones.
fn stripe_colour(i: u32) -> vec3<f32> {
    switch i {
        case 0u: { return vec3<f32>(0.93, 0.88, 0.74); }
        case 1u: { return vec3<f32>(0.72, 0.16, 0.14); }
        case 2u: { return vec3<f32>(0.9, 0.7, 0.14); }
        case 3u: { return vec3<f32>(0.13, 0.19, 0.4); }
        case 4u: { return vec3<f32>(0.2, 0.42, 0.25); }
        case 5u: { return vec3<f32>(0.45, 0.62, 0.8); }
        case 6u: { return vec3<f32>(0.78, 0.38, 0.18); }
        case 7u: { return vec3<f32>(0.45, 0.2, 0.32); }
        // The Albatross: deep blue hull, red band and pennant.
        case 8u: { return vec3<f32>(0.05, 0.3, 0.7); }
        case 9u: { return vec3<f32>(0.92, 0.12, 0.1); }
        // Modern hot-air balloons (drivey_core::air::hot_air): deep red,
        // orange, golden yellow, lime, emerald, teal, sky blue, royal blue,
        // navy, purple, magenta, pink, white, black.
        case 10u: { return vec3<f32>(0.86, 0.06, 0.08); }
        case 11u: { return vec3<f32>(1.0, 0.42, 0.0); }
        case 12u: { return vec3<f32>(1.0, 0.78, 0.0); }
        case 13u: { return vec3<f32>(0.45, 0.8, 0.05); }
        case 14u: { return vec3<f32>(0.0, 0.55, 0.25); }
        case 15u: { return vec3<f32>(0.0, 0.55, 0.6); }
        case 16u: { return vec3<f32>(0.1, 0.55, 0.95); }
        case 17u: { return vec3<f32>(0.06, 0.18, 0.78); }
        case 18u: { return vec3<f32>(0.04, 0.07, 0.38); }
        case 19u: { return vec3<f32>(0.42, 0.08, 0.62); }
        case 20u: { return vec3<f32>(0.9, 0.06, 0.5); }
        case 21u: { return vec3<f32>(1.0, 0.45, 0.65); }
        case 22u: { return vec3<f32>(0.96, 0.95, 0.92); }
        case 23u: { return vec3<f32>(0.04, 0.04, 0.05); }
        // The Albatross's lower sides and belly, darker than its hull.
        case 24u: { return vec3<f32>(0.035, 0.2, 0.5); }
        case 25u: { return vec3<f32>(0.02, 0.11, 0.3); }
        default: { return vec3<f32>(0.92, 0.12, 0.1); }
    }
}

// The sky's colour at `shade`, through the sky's palette.
fn sky_tone(shade: f32) -> vec3<f32> {
    let s = clamp(shade, 0.0, 1.0);
    if s < 0.5 {
        return mix(u.sky_dark.rgb, u.sky_full.rgb, s * 2.0);
    }
    return mix(u.sky_full.rgb, u.sky_light.rgb, s * 2.0 - 1.0);
}

// How much of the sky a window mirrors looking straight at it; more at a
// glancing angle.
const GLASS_REFLECT: f32 = 0.6;
// The glass's own tint over what it mirrors.
const GLASS_TINT: vec3<f32> = vec3<f32>(0.78, 0.85, 0.92);
// How far a pane leans off its wall, at most (radians, roughly): real
// curtain walls are never quite flat, so each pane mirrors its own patch.
const PANE_TILT: f32 = 0.12;
// How much brighter or dimmer one pane's glass is than the next.
const PANE_TONE: f32 = 0.35;
// The street's far side as the glass mirrors it: blocks of this width
// along the facade (metres), rising this high (sine of the angle above
// the horizon, lowest and highest).
const MIRRORED_BLOCK: f32 = 11.0;
const MIRRORED_LOW: f32 = 0.03;
const MIRRORED_HIGH: f32 = 0.4;
// How bright the ground is in a window that mirrors it, of its own colour.
const GROUND_MIRRORED: f32 = 0.75;
// How sharp a sun glint is (higher is smaller) and how bright.
const GLINT_SHARPNESS: f32 = 40.0;
const GLINT_STRENGTH: f32 = 1.4;

// What a pane of glass facing `glass_normal` shows by day over `color`,
// seen along `view`: the sky it mirrors above `skyline` (the height,
// sine of the angle, where whatever stands opposite ends), with the sun
// glinting in it, and `opposite` below; `tone` brightens or dims the
// pane.  More of it at a glancing angle.
fn glass(color: vec3<f32>, glass_normal: vec3<f32>, view: vec3<f32>, skyline: f32, opposite: vec3<f32>, tone: f32) -> vec3<f32> {
    let eye = normalize(view);
    let mirrored = reflect(eye, glass_normal);
    let height = dot(mirrored, u.up.xyz);
    let sky = sky_tone(mix(u.glass.x, u.glass.y, max(height, 0.0))) * GLASS_TINT * tone;
    var seen = mix(opposite, sky, smoothstep(skyline - 0.01, skyline + 0.01, height));
    let glint = pow(max(dot(mirrored, u.sun.xyz), 0.0), GLINT_SHARPNESS) * step(skyline, height);
    seen = seen + u.light_tint.rgb * GLINT_STRENGTH * glint;
    let glancing = pow(1.0 - abs(dot(eye, glass_normal)), 5.0);
    return mix(color, seen, mix(GLASS_REFLECT, 1.0, glancing));
}

// The Central Systems Matrix's floor in the Cartoon look: glowing lines
// every GRID_CELL metres, cyan near and magenta far, over a dark floor
// that hazes into the sky's horizon glow.
const GRID_CELL: f32 = 20.0;
// A line's half width, in cells (4 cm).
const GRID_LINE: f32 = 0.002;
const GRID_NEAR: vec3<f32> = vec3<f32>(0.15, 0.95, 1.0);
const GRID_FAR: vec3<f32> = vec3<f32>(1.0, 0.2, 0.85);
const GRID_FLOOR: vec3<f32> = vec3<f32>(0.02, 0.0, 0.05);
// The glow the floor takes toward the horizon.
const GRID_GLOW: vec3<f32> = vec3<f32>(0.75, 0.05, 0.7);
// By the angle below the horizon (radians, about the eye's metre of
// height over the distance): the lines turn from cyan to magenta between
// GRID_TURN.x and .y, and the floor hazes into GRID_GLOW as
// exp(-angle / GRID_HAZE), so the glow is a band of steady height on
// screen.
const GRID_TURN: vec2<f32> = vec2<f32>(0.05, 0.008);
const GRID_HAZE: f32 = 0.06;

// `cells` = the world position in cells, `px` = its change across a
// pixel, `dist` = metres from the eye.
fn grid_floor(cells: vec2<f32>, px: vec2<f32>, dist: f32) -> vec3<f32> {
    // 0 on a line, 0.5 halfway between two.
    let off = abs(fract(cells + 0.5) - 0.5);
    let w = max(px, vec2<f32>(1e-5));
    // At least about a pixel wide, dimmed as it widens past its own width
    // so far lines keep their brightness per area.
    let half = max(vec2<f32>(GRID_LINE), w * 0.7);
    let core = 1.0 - smoothstep(half - w * 0.5, half + w * 0.5, off);
    let glow = exp(-off / (half * 2.5)) * 0.3;
    let each = max(core, glow) * (GRID_LINE / half);
    // Cells only a few pixels across blur into their average.
    let blur = smoothstep(0.15, 0.45, max(w.x, w.y));
    let line = mix(max(each.x, each.y), GRID_LINE * 8.0, blur);
    let angle = 1.0 / max(dist, 1.0);
    let tone = mix(GRID_NEAR, GRID_FAR, smoothstep(GRID_TURN.x, GRID_TURN.y, angle));
    let haze = exp(-angle / GRID_HAZE);
    let floor = mix(GRID_FLOOR, GRID_GLOW, haze);
    return min(floor + tone * line * (1.0 - 0.4 * haze), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // The face's direction in view space from the position's change across
    // the pixel, turned toward the eye; first, while every pixel still
    // runs the same code (derivatives need that).
    let facing = cross(dpdx(in.view), dpdy(in.view));
    var normal = facing / max(length(facing), 1e-12);
    if dot(normal, in.view) > 0.0 {
        normal = -normal;
    }
    // The grid floor's cells and their size on screen, likewise.
    let cells = in.window.xy / GRID_CELL;
    let cell_px = fwidth(cells);
    if in.lamp > 4.5 {
        // A lighthouse's beam: warm white light, after sunset (resolution.z)
        // in the Cartoon look (paint.y) only.
        let lit = u.resolution.z * u.paint.y;
        return vec4<f32>(mix(BEAM_LIGHT, u.background.rgb, u.params.z), in.alpha * lit);
    }
    // In the fragment stage the position builtin is the window coordinate.
    let dither = (rand(in.clip.xy, u.params.x) - 0.5) * u.params.y;
    let shade = clamp(in.shade + dither, 0.0, 1.0);
    var color: vec3<f32>;
    if shade < 0.5 {
        color = mix(u.dark_tint.rgb, u.full_tint.rgb, shade * 2.0);
    } else {
        // Lights keep their own colour where the Cartoon look (paint.y)
        // colours the palette's light end.
        var light = u.light_tint.rgb;
        if in.lamp > 0.5 && u.paint.y > 0.5 {
            light = select(LAMP_WHITE, OBSTRUCTION_RED, in.lamp > 1.5);
        }
        color = mix(u.full_tint.rgb, light, shade * 2.0 - 1.0);
        if in.lamp > 1.5 && in.lamp < 2.5 && u.paint.y > 0.5 {
            let off = mix(u.dark_tint.rgb, u.full_tint.rgb, OBSTRUCTION_OFF_SHADE * 2.0);
            color = mix(off, color, u.resolution.z);
        }
    }
    if in.stripe < -0.5 && u.paint.y > 0.5 {
        // A hot-air balloon lit by its burner: its colour in the sky's
        // light by day, glowing from inside after sunset.
        let paint = stripe_colour(u32(-in.stripe - 0.5));
        color = paint * mix(u.light_tint.rgb, BALLOON_GLOW, u.resolution.z * u.resolution.w);
    } else if in.stripe > 30.5 && u.paint.y > 0.5 {
        // A billboard's picture: its own colour in the Cartoon look, faded
        // into the scene's shade by day and lit by its lamps after sunset.
        // The clock's orange segments (colour 6) and the blimp's screens
        // (16 up) shine by day too.
        let k = u32(in.stripe - 30.5);
        let paint = board_colour(k % 16u);
        let shown = select(BOARD_DAY, 1.0, k == BOARD_LED || k >= 16u);
        let day = mix(color, paint * u.light_tint.rgb, shown);
        color = mix(day, paint * BOARD_LIT, u.resolution.z);
    } else if in.stripe > 0.5 && u.paint.y > 0.5 {
        // A balloon's gore or the Albatross's paint: its own colour in the
        // Cartoon look, lit by the sky's light (warm at sunset, dim at
        // night).
        color = stripe_colour(u32(in.stripe - 0.5)) * u.light_tint.rgb;
    }
    if in.lamp > 2.5 && in.lamp < 3.5 && abs(in.stripe) < 0.5 && u.glass.w > 0.0 {
        // A window (not a porthole, which is brass) by day: the sky it
        // mirrors above the far horizon, the ground (the clear colour)
        // below.
        let ground = u.background.rgb * GLASS_TINT * GROUND_MIRRORED;
        color = mix(color, glass(color, normal, in.view, MIRRORED_LOW, ground, 1.0), u.glass.w);
    }
    if in.lamp > 2.5 && u.paint.y > 0.5 {
        // A train's window (3) or headlamp (4), or a porthole: its own
        // shade (or paint) by day, lit after sunset.
        color = mix(color, select(BULB_WARM, LAMP_WHITE, in.lamp > 3.5), u.resolution.z);
    }
    if in.window.w > 0.5 && in.window.w < 1.5 && u.glass.z > 0.0 {
        // The City's glass by day: the sky it would mirror, the view
        // turned about the wall (the street below the horizon).
        // Each pane leans a little its own way.
        let up = u.up.xyz;
        let pane = cell_hash(in.window.xyz, WINDOW_CELL);
        let along = normalize(cross(up, normal));
        let lean = (pane.xy - 0.5) * 2.0 * PANE_TILT;
        let glass_normal = normalize(normal + along * lean.x + up * lean.y);
        // The blocks across the street: dark up to a jagged skyline that
        // changes every few metres along the facade.
        let block = cell_hash(in.window.xyz, vec3<f32>(MIRRORED_BLOCK, MIRRORED_BLOCK, 1.0e4));
        let skyline = mix(MIRRORED_LOW, MIRRORED_HIGH, block.x * block.x);
        let tone = 1.0 + (pane.z - 0.5) * PANE_TONE;
        // Below it the blocks themselves, dark, a little hazed.
        let opposite = mix(color, sky_tone(u.glass.x), 0.18);
        color = mix(color, glass(color, glass_normal, in.view, skyline, opposite, tone), u.glass.z);
    }
    if in.window.w > 0.5 && in.window.w < 1.5 && u.paint.y > 0.5 {
        color = mix(color, city_window(in.window.xyz), u.resolution.z * city_window_lit(in.window.xyz));
    }
    if in.window.w > 1.5 {
        // The grid floor shows only where its grid is drawn; elsewhere it
        // leaves the background and every model's edge as they were.
        if u.grid.x < 0.5 {
            discard;
        }
        color = grid_floor(cells, cell_px, length(in.view));
    }
    color = mix(color, FLASH_COLOR, in.flash);
    if in.paint != 0.0 {
        // The paint's own colour, fading toward the dark tint with
        // distance as the duotone shade does.
        let near = clamp(in.shade / abs(in.paint), 0.0, 1.0);
        let paint = select(PAINT_WHITE, PAINT_YELLOW, in.paint < 0.0) * u.paint.w;
        color = mix(color, mix(u.dark_tint.rgb, paint, near), u.paint.x);
    }
    return vec4<f32>(mix(color, u.background.rgb, u.params.z), in.alpha);
}

// The outlined looks.  First every piece writes its id (low 16 bits) and
// the direction its face points (high 16, octahedral, 8 bits a
// coordinate), see-through pieces into a texture of their own; then a
// full-screen pass draws the lines.  Blueprint (Drivey.js's wireframe
// effect): a pale line wherever a pixel's id differs from a neighbour's
// (Drivey.js runs a Sobel filter over flat id colours and keeps every
// edge it finds), on Prussian blue.  Retro: a green vector display, also
// drawing every crease between faces, with a phosphor glow.

// A unit vector in 16 bits (octahedral mapping).
fn oct_encode(n: vec3<f32>) -> u32 {
    var p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    if n.z < 0.0 {
        p = (1.0 - abs(p.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    }
    let q = vec2<u32>(round(clamp(p * 0.5 + 0.5, vec2<f32>(0.0), vec2<f32>(1.0)) * 255.0));
    return q.x | (q.y << 8u);
}

fn oct_decode(e: u32) -> vec3<f32> {
    let p = vec2<f32>(f32(e & 255u), f32((e >> 8u) & 255u)) / 255.0 * 2.0 - 1.0;
    var n = vec3<f32>(p, 1.0 - abs(p.x) - abs(p.y));
    if n.z < 0.0 {
        n = vec3<f32>((1.0 - abs(n.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), n.xy >= vec2<f32>(0.0)), n.z);
    }
    return normalize(n);
}

@fragment
fn fs_id(in: VertexOut) -> @location(0) u32 {
    // A beam of light is no shape to outline, nor the grid floor.
    if in.alpha < 0.01 || in.lamp > 4.5 || in.window.w > 1.5 {
        discard;
    }
    // The face's direction from the position's change across the pixel:
    // one value over a flat face, whatever triangles it is made of.
    let normal = normalize(cross(dpdx(in.view), dpdy(in.view)));
    return (in.id & 0xffffu) | (oct_encode(normal) << 16u);
}

// Stars are round pieces of their own; the jets are left out.
const STAR_IDS: u32 = 64000u;

@fragment
fn fs_star_id(in: StarOut) -> @location(0) u32 {
    // Lanterns are lights, not shapes: the outlined looks leave them out.
    if length(in.local) > 0.9 || in.kind > 3.5 {
        discard;
    }
    return STAR_IDS + u32(abs(in.seed) * 1000.0) % 1000u;
}

@group(1) @binding(0) var solid_ids: texture_2d<u32>;
@group(1) @binding(1) var glass_ids: texture_2d<u32>;

// Whether any of the 3×3 pixels around `here` has another id in `ids`.
fn id_edge(ids: texture_2d<u32>, here: vec2<i32>, size: vec2<i32>) -> bool {
    let id = textureLoad(ids, here, 0).r & 0xffffu;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let p = clamp(here + vec2<i32>(dx, dy), vec2<i32>(0, 0), size);
            if (textureLoad(ids, p, 0).r & 0xffffu) != id {
                return true;
            }
        }
    }
    return false;
}

const PRUSSIAN_BLUE: vec3<f32> = vec3<f32>(0.1, 0.15, 0.7);
const LINE: vec3<f32> = vec3<f32>(0.9, 0.9, 1.0);

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle covering the screen.
    let p = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_blueprint(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(solid_ids)) - vec2<i32>(1, 1);
    let here = vec2<i32>(at.xy);
    let edge = select(0.0, 1.0, id_edge(solid_ids, here, size) || id_edge(glass_ids, here, size));
    let color = mix(PRUSSIAN_BLUE, LINE, edge);
    return vec4<f32>(mix(color, PRUSSIAN_BLUE, u.params.z), 1.0);
}

// Faces meeting at more than about 25° make a crease line.
const CREASE: f32 = 0.9;
const PHOSPHOR: vec3<f32> = vec3<f32>(0.35, 1.0, 0.55);
// The other cars, like a vector game's enemies.
const ENEMY: vec3<f32> = vec3<f32>(1.0, 0.32, 0.25);
// The screen's own faint glow where nothing is drawn.
const DARK_GREEN: vec3<f32> = vec3<f32>(0.0, 0.03, 0.015);
// Ids of the other cars (the own car, model 0, is 60001).
const ENEMY_FIRST: u32 = 60002u;
const ENEMY_LAST: u32 = 61999u;

// Whether two pixels lie on different pieces or on faces at an angle.
fn differs(a: u32, b: u32) -> bool {
    let ia = a & 0xffffu;
    let ib = b & 0xffffu;
    if ia != ib {
        return true;
    }
    if ia == 0u || ia >= STAR_IDS {
        return false;
    }
    return dot(oct_decode(a >> 16u), oct_decode(b >> 16u)) < CREASE;
}

fn is_enemy(id: u32) -> bool {
    let i = id & 0xffffu;
    return i >= ENEMY_FIRST && i <= ENEMY_LAST;
}

@fragment
fn fs_retro(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(solid_ids));
    let size = dims - vec2<i32>(1, 1);
    let here = vec2<i32>(at.xy);
    // Lines about as thick on a 4K screen as on a 1080p one.
    let step = max(1, i32(round(f32(dims.y) / 1080.0)));
    let solid = textureLoad(solid_ids, here, 0).r;
    let glass = textureLoad(glass_ids, here, 0).r;
    // A line one pixel wide (scaled on big screens), on one side of each
    // edge only: Drivey's fine lines, not a stroke.
    var edge = 0.0;
    var enemy = is_enemy(solid);
    for (var k = 0; k < 2; k++) {
        let p = clamp(here + vec2<i32>(1 - k, k) * step, vec2<i32>(0, 0), size);
        let s = textureLoad(solid_ids, p, 0).r;
        if differs(solid, s) || differs(glass, textureLoad(glass_ids, p, 0).r) {
            edge = 1.0;
            enemy = enemy || is_enemy(s);
        }
    }
    // A faint phosphor halo: how many points on a ring two pixels out lie
    // across a line from here.
    var glow = 0.0;
    for (var k = 0; k < 8; k++) {
        let angle = (f32(k) + 0.5) * 0.7853982;
        let p = clamp(here + vec2<i32>(round(vec2<f32>(cos(angle), sin(angle)) * f32(2 * step))), vec2<i32>(0, 0), size);
        let s = textureLoad(solid_ids, p, 0).r;
        if differs(solid, s) {
            glow += 1.0 / 8.0;
            enemy = enemy || is_enemy(s);
        }
    }
    let ink = select(PHOSPHOR, ENEMY, enemy);
    var color = DARK_GREEN + ink * edge + ink * 0.25 * glow * (1.0 - edge);
    // Scanlines, and the tube darker toward its rim.
    let row = f32(here.y / step);
    color *= 0.74 + 0.26 * (0.5 + 0.5 * cos(row * 3.14159265));
    let uv = at.xy / vec2<f32>(dims) - 0.5;
    color *= 1.0 - 1.1 * dot(uv, uv);
    return vec4<f32>(mix(color, DARK_GREEN, u.params.z), 1.0);
}

// Weather clouds: flat discs seen from below, one instance each, a fan of
// CLOUD_SEGMENTS triangles made here (no vertex buffer), shaded like
// everything else by fs_main.
struct CloudIn {
    @location(0) center: vec3<f32>,
    @location(1) radius: f32,
    @location(2) shade: f32,
};

const CLOUD_SEGMENTS: u32 = 64u;

@vertex
fn vs_cloud(@builtin(vertex_index) index: u32, c: CloudIn) -> VertexOut {
    let triangle = index / 3u;
    let corner = index % 3u;
    var p = c.center;
    if corner != 0u {
        let k = f32(triangle + corner - 1u) / f32(CLOUD_SEGMENTS) * 6.28318530718;
        p += vec3<f32>(cos(k), sin(k), 0.0) * c.radius;
    }
    let view_pos = u.model_view * vec4<f32>(p, 1.0);
    var out: VertexOut;
    out.clip = u.projection * view_pos;
    out.shade = c.shade;
    out.alpha = 1.0;
    out.flash = 0.0;
    out.id = 0u;
    out.view = view_pos.xyz;
    return out;
}

// Rain streaks, snowflakes and lightning: a line between two points with
// round ends, `size` metres wide but never under `min_pixels` (fainter
// instead), as a screen-space quad round the projected line.
struct StreakIn {
    @location(0) a: vec3<f32>,
    @location(1) size: f32,
    @location(2) b: vec3<f32>,
    @location(3) shade: f32,
    @location(4) alpha: f32,
    @location(5) min_pixels: f32,
    // Width and opacity at the second end (the first end's are size and
    // alpha), and how soft the edge is: 0 a one-pixel edge and round
    // ends, 1 fading across the whole half width and flat ends (for
    // strokes joined end to end).
    @location(6) size_b: f32,
    @location(7) alpha_b: f32,
    @location(8) soft: f32,
};

struct StreakOut {
    @builtin(position) clip: vec4<f32>,
    // Pixels along the line from its first end, and across it.
    @location(0) @interpolate(linear) local: vec2<f32>,
    @location(1) @interpolate(flat) shade: f32,
    // Half widths in pixels and opacities at the two ends.
    @location(2) @interpolate(flat) ends: vec4<f32>,
    @location(3) @interpolate(flat) soft: f32,
    @location(4) @interpolate(flat) span: f32,
};

// Nearest a streak's end may come, metres in front of the eye.
const STREAK_NEAR: f32 = 0.1;

@vertex
fn vs_streak(@builtin(vertex_index) index: u32, s: StreakIn) -> StreakOut {
    var out: StreakOut;
    var va = u.model_view * vec4<f32>(s.a, 1.0);
    var vb = u.model_view * vec4<f32>(s.b, 1.0);
    // The eye looks down -z: cut the line where it passes behind.
    if va.z > -STREAK_NEAR && vb.z > -STREAK_NEAR {
        out.clip = vec4<f32>(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    if va.z > -STREAK_NEAR {
        va = mix(vb, va, (-STREAK_NEAR - vb.z) / (va.z - vb.z));
    }
    if vb.z > -STREAK_NEAR {
        vb = mix(va, vb, (-STREAK_NEAR - va.z) / (vb.z - va.z));
    }
    let ca = u.projection * va;
    let cb = u.projection * vb;
    let to_pixels = 0.5 * u.resolution.xy;
    let sa = ca.xy / ca.w * to_pixels;
    let sb = cb.xy / cb.w * to_pixels;
    let focal = u.projection[1][1] * 0.5 * u.resolution.y;
    let width_a = s.size * focal / ca.w;
    let width_b = s.size_b * focal / cb.w;
    let shown_a = max(width_a, s.min_pixels);
    let shown_b = max(width_b, s.min_pixels);
    var dir = sb - sa;
    let span = length(dir);
    if span > 1e-3 {
        dir = dir / span;
    } else {
        dir = vec2<f32>(1.0, 0.0);
    }
    let across = vec2<f32>(-dir.y, dir.x);
    var corners = array<vec2<f32>, 6>(
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0),
    );
    let c = corners[index];
    let at_b = c.x > 0.0;
    let end = select(ca, cb, at_b);
    let half_a = shown_a * 0.5;
    let half_b = shown_b * 0.5;
    let half_width = select(half_a, half_b, at_b);
    // Round ends stick out by the half width; soft strokes end flat.
    let cap = select(half_width, 0.0, s.soft > 0.0);
    let base = select(sa - dir * cap, sb + dir * cap, at_b);
    let pixel = base + across * half_width * c.y;
    out.clip = vec4<f32>(pixel / to_pixels * end.w, end.z, end.w);
    out.local = vec2<f32>(select(-cap, span + cap, at_b), c.y * half_width);
    out.shade = s.shade;
    // Thinner than its least pixels: fainter instead.
    out.ends = vec4<f32>(
        half_a,
        half_b,
        s.alpha * min(1.0, width_a / shown_a),
        s.alpha_b * min(1.0, width_b / shown_b),
    );
    out.soft = s.soft;
    out.span = span;
    return out;
}

@fragment
fn fs_streak(in: StreakOut) -> @location(0) vec4<f32> {
    let along = clamp(in.local.x, 0.0, in.span);
    let t = select(0.0, along / in.span, in.span > 1e-3);
    let half_width = mix(in.ends.x, in.ends.y, t);
    let alpha = mix(in.ends.z, in.ends.w, t);
    let d = length(vec2<f32>(in.local.x - along, in.local.y));
    let edge = max(1.0, in.soft * half_width);
    let cover = 1.0 - smoothstep(half_width - edge, half_width, d);
    let color = mix(ramp(in.shade), u.background.rgb, u.params.z);
    return vec4<f32>(color, alpha * cover);
}
