//! Paths by themselves, on this PC's card: a made-up street with a room beside it, whose real light is worked out by brute force, and the engine's as it
//! would be with a probe for each 16 x 16 points. `HUSTLER_PATHS_OUT=<folder>`: pictures of all three.
use super::super::super::passes::Pass;
use super::super::super::pictures::png;
use super::super::super::pipelines::tests::compiled;
use super::super::super::testgpu::{Gpu, committed};
use super::super::tests::{ONE, axes};
use super::*;

type Axis = [f32; 3];
const NEAR: f32 = 0.1;
/// Where the street lies in the world: far from its middle, as the game's.
const TOWN: Axis = [1830.0, -2210.0, 14.0];

/// Half the size of a box, its middle, what it is of, and whether rays ask before they hit it.
struct Thing(Axis, Axis, u32, bool);
const GREY: u32 = 0;
const RED: u32 = 1;
const WHITE: u32 = 2;
const GREEN: u32 = 3;
const LAMP: u32 = 4;
const LEAVES: u32 = 5;

/// x is across the street, y along it, z up.
fn street() -> Vec<Thing> {
    let mut all = vec![
        Thing([40.0, 40.0, 0.5], [0.0, 0.0, -0.5], GREY, false),
        // A red house to the left, a white one to the right with a room that is open to the street, a green one behind the camera.
        Thing([4.0, 14.0, 5.0], [-10.0, 6.0, 5.0], RED, false),
        Thing([4.0, 5.0, 5.0], [12.0, -3.0, 5.0], WHITE, false),
        Thing([4.0, 0.2, 2.0], [12.0, 8.0, 2.0], WHITE, false),
        Thing([0.2, 3.1, 2.0], [16.0, 5.0, 2.0], WHITE, false),
        Thing([4.0, 3.2, 3.0], [12.0, 5.0, 7.0], WHITE, false),
        Thing([20.0, 1.0, 6.0], [0.0, -16.0, 6.0], GREEN, false),
        Thing([0.3, 0.3, 0.1], [12.0, 5.0, 3.8], LAMP, false),
        // A stall by the red house: a roof on two boards, with things under it.
        Thing([1.6, 1.0, 0.08], [-4.0, 0.5, 1.9], GREY, false),
        Thing([0.06, 1.0, 0.95], [-5.6, 0.5, 0.95], WHITE, false),
        Thing([1.6, 0.06, 0.95], [-4.0, 1.5, 0.95], WHITE, false),
        Thing([0.35, 0.3, 0.3], [-4.3, 0.7, 0.3], RED, false),
        Thing([0.25, 0.25, 0.2], [-3.4, 0.4, 0.2], GREEN, false),
        // Things that stand about: where they meet the ground is what a probe for 16 x 16 points can't see.
        Thing([0.9, 2.1, 0.7], [-3.5, 4.0, 0.9], WHITE, false),
        Thing([0.5, 0.5, 0.5], [1.0, 1.0, 0.5], GREEN, false),
        Thing([0.35, 0.35, 0.9], [2.4, 2.6, 0.9], RED, false),
        Thing([1.2, 0.1, 0.6], [5.5, 3.2, 0.6], GREY, false),
    ];
    for i in 0..14 {
        let (x, y) = (f32::from(i as u8 % 5) * 0.45 - 1.0, f32::from(i as u8 / 5) * 0.5);
        all.push(Thing([0.35, 0.02, 0.3], [x - 1.5, 9.0 + y, 3.2 + 0.4 * x], LEAVES, true));
    }
    all
}

/// What the test's own programs share: the scene, what things are of, the camera (as `paths.hlsl` has it), and light.
const COMMON: &str = r"
cbuffer Set : register(b0) { float4 half_near; float4 across, up, ahead; float4 shift; uint2 size; uint frame, spare; float4 was_across, was_up, was_ahead; };
RaytracingAccelerationStructure scene : register(t0, space1);
static const float3 COLOUR[6] = { float3(0.35, 0.34, 0.33), float3(0.7, 0.1, 0.07), float3(0.8, 0.8, 0.78), float3(0.1, 0.55, 0.12), float3(0, 0, 0), float3(0.2, 0.4, 0.1) };
static const float3 SENDS[6] = { float3(0, 0, 0), float3(0, 0, 0), float3(0, 0, 0), float3(0, 0, 0), float3(60, 45, 25), float3(0, 0, 0) };
static const float3 SKY = float3(0.8, 1.1, 1.7), SUN = float3(14, 12.5, 10), SUN_AT = normalize(float3(0.75, -0.35, 0.8));
uint mix(uint v) { v = v * 747796405u + 2891336453u; uint w = (v >> ((v >> 28) + 4)) ^ v; w *= 277803737u; return (w >> 22) ^ w; }
float chance(inout uint s) { s = mix(s); return float(s >> 8) / 16777216.0; }
struct Met { float t; float3 n; uint of; };
bool meet(float3 from, float3 way, float most, inout uint seed, out Met m) {
    RayDesc r = { from, 0.0, way, most };
    RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES> q;
    q.TraceRayInline(scene, 0, 0xff, r);
    while (q.Proceed()) if (chance(seed) < 0.5) q.CommitNonOpaqueTriangleHit();
    m.t = most; m.n = -way; m.of = 0;
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return false;
    m.t = q.CommittedRayT(); m.of = q.CommittedInstanceID();
    // (Boxes: two triangles a side, in the order x, y, z, each with its far side first.)
    uint side = q.CommittedPrimitiveIndex() / 2;
    m.n = 0; m.n[side / 2] = side & 1 ? -1 : 1;
    return true;
}
float3 onward(float3 n, float2 u) {
    float a = 6.2831853 * u.x, z = u.y * 2 - 1, r = sqrt(saturate(1 - z * z));
    float3 d = n + float3(r * cos(a), r * sin(a), z); float l = length(d); return l > 1e-3 ? d / l : n;
}
float3 sunlight(float3 at, float3 n, inout uint seed) {
    Met m;
    float c = dot(n, SUN_AT);
    return c <= 0 || meet(at + n * 0.003, SUN_AT, 500, seed, m) ? 0 : SUN * c / 3.14159;
}
float3 ray_of(uint2 p) { float2 n = (float2(p) + 0.5) / float2(size) * float2(2, -2) + float2(-1, 1); return n.x * across.xyz + n.y * up.xyz + ahead.xyz; }
uint pack(float3 c) {
    float top = max(max(c.r, max(c.g, c.b)), 1e-9); int e = clamp(int(floor(log2(top))) + 16, 0, 31); float s = exp2(float(24 - e));
    if (top * s >= 511.5) { e = min(e + 1, 31); s = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * s + 0.5), 511u); return m.r | m.g << 9 | m.b << 18 | uint(e) << 27;
}
float3 unpack(uint v) { return float3(v & 511, v >> 9 & 511, v >> 18 & 511) * exp2(float(v >> 27) - 24.0); }
";
/// What the engine draws first: how far off things are, how they face, how they moved (they stand), what they are of.
const DRAWN: &str = r"
RWTexture2D<float> depth : register(u0); RWTexture2D<float4> normals : register(u1); RWTexture2D<float2> motion : register(u2); RWTexture2D<uint2> what : register(u3);
cbuffer Set2 : register(b0, space2) { uint unused; };
[numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) {
    if (any(p >= size)) return;
    float3 way = ray_of(p); uint seed = mix(p.x + mix(p.y));
    Met m;
    if (!meet(0, way, 400, seed, m)) { depth[p] = 0; normals[p] = 0; motion[p] = 0; what[p] = 0; return; }
    depth[p] = half_near.z / m.t;
    float3 n = m.n / (abs(m.n.x) + abs(m.n.y) + abs(m.n.z));
    float2 e = n.z >= 0 ? n.xy : (1 - abs(n.yx)) * select(n.xy >= 0, 1.0, -1.0);
    uint2 q = uint2(saturate(e * 0.5 + 0.5) * 4095 + 0.5); uint w = q.x | q.y << 12;
    normals[p] = float4(w & 255, w >> 8 & 255, w >> 16 & 255, 255) / 255.0;
    // (As the engine's, by the camera: where it was, less where it is.)
    float3 at = way * m.t + shift.xyz;
    float2 was = float2(dot(at, was_across.xyz) / dot(was_across.xyz, was_across.xyz), dot(at, was_up.xyz) / dot(was_up.xyz, was_up.xyz)) / dot(at, was_ahead.xyz);
    motion[p] = (was * float2(0.5, -0.5) + 0.5) - (float2(p) + 0.5) / float2(size);
    what[p] = uint2(m.of + 1, m.of == 5 ? 8 : 0);
}";
/// The light surfaces get from others, by many long paths that know what everything is of: added up over runs.
const TRUTH: &str = r"
Texture2D<float> depth : register(t0); Texture2D<uint2> what : register(t1);
RWTexture2D<float4> truth : register(u0);
[numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) {
    if (any(p >= size) || what[p].x == 0) return;
    uint seed = mix(p.x + mix(p.y + mix(frame * 977)));
    float3 to = ray_of(p); Met m;
    if (!meet(0, to, 400, seed, m)) return;
    float3 sum = 0;
    for (uint i = 0; i < 16; ++i) {
        float3 at = to * m.t, n = m.n, through = 1, light = 0;
        for (uint k = 0; k < 8; ++k) {
            float3 way = onward(n, float2(chance(seed), chance(seed))); Met h;
            if (!meet(at + n * 0.003, way, 400, seed, h)) { light += through * SKY; break; }
            at += n * 0.003 + way * h.t; n = h.n;
            through *= COLOUR[h.of];
            light += through * sunlight(at, n, seed) + (through / max(COLOUR[h.of], 1e-3)) * SENDS[h.of] * (any(COLOUR[h.of] > 0) ? 1 : 0);
            if (!any(COLOUR[h.of] > 0)) { light += SENDS[h.of] * spare_through; break; }
        }
        sum += min(light, 200);
    }
    truth[p] += float4(sum, 16);
}";
/// A stand-in for the engine's: the true light at one point of each 16 x 16, between the four around by how they lie to the surface, as probes on the
/// screen have it. (Better than those: they find their light by a few rays, and this one is told it.) In `theirs` with what chance does to it.
const PROBES: &str = r"
Texture2D<float> depth : register(t0); Texture2D<uint2> what : register(t1); Texture2D<float4> truth : register(t2); Texture2D<float4> normals : register(t3);
RWTexture2D<float4> theirs : register(u0); RWTexture2D<uint> light : register(u1);
[numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) {
    if (any(p >= size)) return;
    if (what[p].x == 0) { theirs[p] = 0; light[p] = 0; return; }
    float3 light_of = 0; float count = 0; float2 g = (float2(p) + 0.5) / 16 - 0.5; int2 first = int2(floor(g)); float2 f = g - first;
    float3 at = ray_of(p) * half_near.z / depth[p]; float z = length(at);
    for (uint i = 0; i < 4; ++i) {
        int2 q = min(clamp(first + int2(i & 1, i >> 1), 0, int2(size + 15) / 16 - 1) * 16 + 8, int2(size) - 1);
        if (what[q].x == 0) continue;
        float3 to = ray_of(q) * half_near.z / depth[q] - at;
        float faces = all(abs(normals[q].xyz - normals[p].xyz) < 0.02) ? 1 : 0.02;
        float w = ((i & 1 ? f.x : 1 - f.x) * (i >> 1 ? f.y : 1 - f.y) + 1e-3) * faces * exp(-4 * length(to) / z);
        light_of += w * truth[q].rgb / truth[q].w; count += w;
    }
    float3 l = count > 0 ? light_of / count : truth[p].rgb / truth[p].w;
    uint seed = mix(p.x + mix(p.y + mix(frame)));
    theirs[p] = float4(l * (0.5 + chance(seed)), 0);
    light[p] = pack(l);
}";
/// The engine lights its surfaces with the light there is.
const LIT: &str = r"
Texture2D<float> depth : register(t0); Texture2D<uint2> what : register(t1); Texture2D<uint> light : register(t2); Texture2D<float4> truth : register(t3);
RWTexture2D<float3> lit : register(u0); RWTexture2D<float4> shown : register(u1);
[numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) {
    if (any(p >= size)) return;
    float3 way = ray_of(p); uint seed = mix(p.x + mix(p.y)); Met m;
    if (what[p].x == 0 || !meet(0, way, 400, seed, m)) { lit[p] = 0; shown[p] = float4(sqrt(1 - exp(-0.5 * SKY)), 1); return; }
    float3 from_others = frame == 0xffffffff ? truth[p].rgb / truth[p].w : unpack(light[p]);
    float3 l = COLOUR[m.of] * (sunlight(way * m.t, m.n, seed) + from_others) + SENDS[m.of];
    lit[p] = l; shown[p] = float4(sqrt(1 - exp(-0.5 * l)), 1);
}";

/// The words of the test's own programs, and the engine's camera constants, for a camera there that was elsewhere a frame ago.
struct Sight {
    half: [f32; 2],
    axes: [Axis; 3],
    at: Axis,
    /// How it looked a frame ago, and from where.
    before: [Axis; 3],
    from: Axis,
}

impl Sight {
    fn words(&self, size: [u32; 2], frame: u32) -> Vec<u32> {
        let long = |a: Axis, by: f32| [a[0] * by, a[1] * by, a[2] * by, 0.0];
        let moved = [0, 1, 2].map(|k| self.at[k] - self.from[k]);
        let rows = [[self.half[0], self.half[1], NEAR, 0.0], long(self.axes[0], self.half[0]), long(self.axes[1], self.half[1]), long(self.axes[2], 1.0), long(moved, 1.0)];
        let before = [long(self.before[0], self.half[0]), long(self.before[1], self.half[1]), long(self.before[2], 1.0)];
        rows.into_iter().flatten().map(f32::to_bits).chain([size[0], size[1], frame, 0]).chain(before.into_iter().flatten().map(f32::to_bits)).collect()
    }

    fn camera(&self) -> Camera {
        let (mut w, [across, up, ahead]) = ([0f32; VIEW / 4], self.axes);
        let dot = |a: Axis, b: Axis| (0..3).map(|i| a[i] * b[i]).sum::<f32>();
        let moved = [0, 1, 2].map(|k| self.at[k] - self.from[k]);
        for k in 0..3 {
            (w[4 * k], w[4 * k + 1], w[4 * k + 2], w[48 + k]) = (across[k], up[k], -ahead[k], -self.at[k]);
        }
        let [across, up, ahead] = self.before;
        for k in 0..3 {
            (w[104 + 4 * k], w[105 + 4 * k], w[107 + 4 * k]) = (across[k] / self.half[0], up[k] / self.half[1], ahead[k]);
        }
        (w[15], w[16], w[21], w[27], w[30], w[51]) = (1.0, 1.0 / self.half[0], 1.0 / self.half[1], -1.0, NEAR, 1.0);
        (w[116], w[117], w[118], w[119]) = (dot(moved, across) / self.half[0], dot(moved, up) / self.half[1], NEAR, dot(moved, ahead));
        let mut bytes = [0; VIEW];
        bytes.chunks_exact_mut(4).zip(w).for_each(|(b, w)| b.copy_from_slice(&w.to_le_bytes()));
        Camera::of(&bytes).expect("a camera")
    }
}

/// The street on the card, and all the engine would have of a picture of it.
struct Street {
    gpu: Gpu,
    size: [u32; 2],
    things: Vec<Thing>,
    boxes: [ID3D12Resource; 2],
    top: ID3D12Resource,
    /// Rough shapes, as the engine's far structure has them.
    far: ID3D12Resource,
    scratch: ID3D12Resource,
    instances: ID3D12Resource,
    pool: ID3D12Resource,
    places: ID3D12Resource,
    /// The engine's scales and its camera's measure of motion.
    numbers: ID3D12Resource,
    depth: ID3D12Resource,
    normals: ID3D12Resource,
    motion: ID3D12Resource,
    what: ID3D12Resource,
    truth: ID3D12Resource,
    theirs: ID3D12Resource,
    light: ID3D12Resource,
    lit: ID3D12Resource,
    shown: ID3D12Resource,
    programs: Vec<Pass>,
}

const R32: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
const BYTES: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const FULL: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
const PLAIN: DXGI_FORMAT = DXGI_FORMAT_R11G11B10_FLOAT;

/// The corners of a box from -1 to 1, a side after the other: x, y, z, each with the side towards plus first.
fn corners() -> Vec<Axis> {
    let mut all = Vec::new();
    for axis in 0..3 {
        for sign in [1.0f32, -1.0] {
            let of = |a: f32, b: f32| {
                let mut c = [0.0; 3];
                (c[axis], c[(axis + 1) % 3], c[(axis + 2) % 3]) = (sign, a, b);
                c
            };
            // (Seen from outside its corners go round to the right, which is the front for the card.)
            let q = [of(-1.0, -1.0), of(1.0, -1.0), of(1.0, 1.0), of(-1.0, 1.0)];
            let turns = if sign > 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
            all.extend(turns.map(|i| q[i]));
        }
    }
    all
}

fn bytes_of(all: impl IntoIterator<Item = f32>) -> Vec<u8> {
    all.into_iter().flat_map(f32::to_le_bytes).collect()
}

impl Street {
    fn new(size: [u32; 2]) -> Option<Street> {
        let gpu = Gpu::get()?;
        let d = gpu.device.clone();
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
        // SAFETY: a plain question.
        unsafe { d.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, (&raw mut options).cast(), size_of_val(&options) as u32) }.ok()?;
        if options.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_1.0 {
            return None;
        }
        // (`spare_through`: what a path still had where it came to the lamp, which gives nothing on.)
        let truth = TRUTH.replace(
            "through *= COLOUR[h.of];\n            light += through * sunlight(at, n, seed) + (through / max(COLOUR[h.of], 1e-3)) * SENDS[h.of] * (any(COLOUR[h.of] > 0) ? 1 : 0);\n            if (!any(COLOUR[h.of] > 0)) { light += SENDS[h.of] * spare_through; break; }",
            "light += through * SENDS[h.of];\n            if (!any(COLOUR[h.of] > 0)) break;\n            through *= COLOUR[h.of];\n            light += through * sunlight(at, n, seed);",
        );
        // (Tables with nothing to read are none: the first is given one it leaves alone.)
        let own = [(DRAWN, 1, 4), (truth.as_str(), 2, 1), (PROBES, 4, 2), (LIT, 4, 2)];
        let programs = own.iter().map(|(source, reads, writes)| Some(Pass::with_buffers(&d, &compiled("cs_6_6", &format!("{COMMON}{source}"))?, 36, *reads, *writes, [1, 0]).unwrap())).collect::<Option<Vec<_>>>()?;
        let buffer = |bytes: u64, flags| committed(&d, D3D12_HEAP_TYPE_DEFAULT, bytes, flags);
        let corners = corners();
        let positions = buffer(36 * 12, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&positions, 0, &bytes_of(corners.iter().flatten().copied()));
        let things = street();
        let structure = |bytes: u64| {
            let mut made: Option<ID3D12Resource> = None;
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            // SAFETY: a plain creation.
            unsafe { d.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE, None, &mut made) }.unwrap();
            made.unwrap()
        };
        let scratch = buffer(4 << 20, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let boxes = [D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE, D3D12_RAYTRACING_GEOMETRY_FLAG_NO_DUPLICATE_ANYHIT_INVOCATION].map(|flags| {
            // SAFETY: buffers of the test's, there until the list has run.
            unsafe {
                let of = D3D12_RAYTRACING_GEOMETRY_DESC {
                    Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                    Flags: flags,
                    Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                        Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                            VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                            VertexCount: 36,
                            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: positions.GetGPUVirtualAddress(), StrideInBytes: 12 },
                            ..Default::default()
                        },
                    },
                };
                let to = structure(64 << 10);
                let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: to.GetGPUVirtualAddress(),
                    Inputs: rays::inputs(1, 4, 1, 0, &[of]),
                    ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
                    ..Default::default()
                };
                gpu.run(|list| list.BuildRaytracingAccelerationStructure(&desc, None));
                to
            }
        });
        // What the engine's structures have beside them: one geometry, its first triangle, twelve in all, and their corners.
        let pool = buffer(4096, D3D12_RESOURCE_FLAG_NONE);
        let mut kept: Vec<u8> = [1u32, 0, 12].iter().flat_map(|w| w.to_le_bytes()).collect();
        kept.extend(bytes_of(corners.iter().flatten().copied()));
        gpu.write_buffer(&pool, 256, &kept);
        let places = buffer(4096, D3D12_RESOURCE_FLAG_NONE);
        // (One thing has none, as some of the engine's: the paths go on without knowing how it faces.)
        let listed: Vec<u8> = (0..things.len()).flat_map(|i| if i == 16 { u32::MAX } else { 256u32 }.to_le_bytes()).collect();
        gpu.write_buffer(&places, 0, &listed);
        // (The same for the far structure's, in the pool itself.)
        gpu.write_buffer(&pool, FAR_LIST.into(), &[256u32; 4].iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
        let numbers = buffer(256, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&numbers, 0, &bytes_of([1.0, 1.0]));
        gpu.write_buffer(&numbers, 64 + 76, &bytes_of([1.0, 1.0]));
        let t = |format| texture(&d, size, format).unwrap();
        Some(Street {
            boxes,
            top: structure(256 << 10),
            far: structure(64 << 10),
            scratch,
            instances: committed(&d, D3D12_HEAP_TYPE_DEFAULT, 64 * things.len() as u64, D3D12_RESOURCE_FLAG_NONE),
            pool,
            places,
            numbers,
            depth: t(R32),
            normals: t(BYTES),
            motion: t(DXGI_FORMAT_R16G16_FLOAT),
            what: t(DXGI_FORMAT_R32G32_UINT),
            truth: t(FULL),
            theirs: t(LIGHT),
            light: t(DXGI_FORMAT_R32_UINT),
            lit: t(PLAIN),
            shown: t(BYTES),
            programs,
            things,
            size,
            gpu,
        })
    }

    /// The things as they lie from the eye.
    fn stand(&self, eye: Axis) {
        self.build(&self.top, &self.things, eye);
    }

    fn build(&self, to: &ID3D12Resource, things: &[Thing], eye: Axis) {
        let mut all = Vec::new();
        for Thing(half, at, of, asks) in things {
            for r in 0..3 {
                let mut row = [0f32; 4];
                (row[r], row[3]) = (half[r], TOWN[r] + at[r] - eye[r]);
                all.extend(bytes_of(row));
            }
            // SAFETY: a structure of the test's.
            let address = unsafe { self.boxes[usize::from(*asks)].GetGPUVirtualAddress() };
            all.extend([of | 0xff << 24, 0, address as u32, (address >> 32) as u32].iter().flat_map(|w| w.to_le_bytes()));
        }
        self.gpu.write_buffer(&self.instances, 0, &all);
        // SAFETY: as above, there until the list has run.
        unsafe {
            let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: to.GetGPUVirtualAddress(),
                Inputs: rays::inputs(0, 4, things.len() as u32, self.instances.GetGPUVirtualAddress(), &[]),
                ScratchAccelerationStructureData: self.scratch.GetGPUVirtualAddress(),
                ..Default::default()
            };
            self.gpu.run(|list| {
                list.BuildRaytracingAccelerationStructure(&desc, None);
                rays::barrier(list);
            });
        }
    }

    fn own(&mut self, program: usize, words: &[u32], reads: &[Option<Seen>], writes: &[Seen]) {
        // SAFETY: a structure of the test's.
        let top = unsafe { self.top.GetGPUVirtualAddress() };
        let (gpu, pass, size) = (&self.gpu, &mut self.programs[program], self.size);
        gpu.run(|list| {
            writes.iter().for_each(|t| turn(list, t.0, Is::Home, Is::Written));
            pass.run_with(&gpu.device, list, words, reads, writes, &[top], size.map(|s| s.div_ceil(8)));
            writes.iter().for_each(|t| turn(list, t.0, Is::Written, Is::Home));
        });
    }

    fn draw(&mut self, sight: &Sight) {
        self.stand(sight.at);
        let [a, b, c, d] = [&self.depth, &self.normals, &self.motion, &self.what].map(Clone::clone);
        self.own(0, &sight.words(self.size, 0), &[None], &[(&a, R32), (&b, BYTES), (&c, DXGI_FORMAT_R16G16_FLOAT), (&d, DXGI_FORMAT_R32G32_UINT)]);
    }

    /// The true light, by 16 paths a point for each run.
    fn work_out(&mut self, sight: &Sight, runs: u32) {
        self.truth = texture(&self.gpu.device, self.size, FULL).unwrap();
        let [depth, what, truth] = [&self.depth, &self.what, &self.truth].map(Clone::clone);
        for run in 0..runs {
            self.own(1, &sight.words(self.size, run), &[Some((&depth, R32)), Some((&what, DXGI_FORMAT_R32G32_UINT))], &[(&truth, FULL)]);
        }
    }

    /// The engine's light, by its probes.
    fn probe(&mut self, sight: &Sight, frame: u32) {
        let [depth, what, truth, normals, theirs, light] = [&self.depth, &self.what, &self.truth, &self.normals, &self.theirs, &self.light].map(Clone::clone);
        let reads = [Some((&depth, R32)), Some((&what, DXGI_FORMAT_R32G32_UINT)), Some((&truth, FULL)), Some((&normals, BYTES))];
        self.own(2, &sight.words(self.size, frame), &reads, &[(&theirs, LIGHT), (&light, DXGI_FORMAT_R32_UINT)]);
    }

    /// The engine lights the picture (by the true light for frame !0).
    fn shine(&mut self, sight: &Sight, frame: u32) {
        let [depth, what, light, truth, lit, shown] = [&self.depth, &self.what, &self.light, &self.truth, &self.lit, &self.shown].map(Clone::clone);
        let reads = [Some((&depth, R32)), Some((&what, DXGI_FORMAT_R32G32_UINT)), Some((&light, DXGI_FORMAT_R32_UINT)), Some((&truth, FULL))];
        self.own(3, &sight.words(self.size, frame), &reads, &[(&lit, PLAIN), (&shown, BYTES)]);
    }

    fn frame(&self, sight: &Sight, frame: u64, every: bool, tries: Tries) -> Frame<'_> {
        // SAFETY: buffers of the test's.
        let [near, places, pool, numbers] = [&self.top, &self.places, &self.pool, &self.numbers].map(|b| unsafe { b.GetGPUVirtualAddress() });
        Frame {
            full: self.size,
            every,
            depth: (&self.depth, R32),
            normals: (&self.normals, BYTES),
            kinds: Some((&self.what, DXGI_FORMAT_R32G32_UINT)),
            motion: (&self.motion, DXGI_FORMAT_R16G16_FLOAT),
            theirs: (&self.theirs, LIGHT),
            light: (&self.light, DXGI_FORMAT_R32_UINT),
            scene: Scene { near, places: Some(places), far: None, pool },
            scales: numbers,
            own_camera: numbers + 64,
            camera: sight.camera(),
            frame,
            tries,
        }
    }

    /// One frame of the engine's with ours in it.
    fn play(&mut self, sight: &Sight, frame: u64, every: bool, tries: Tries) {
        self.probe(sight, frame as u32);
        let f = self.frame(sight, frame, every, tries);
        self.gpu.run(|list| {
            record(&self.gpu.device, list, &f, None).unwrap();
        });
        self.shine(sight, frame as u32);
        self.gpu.run(|list| assert!(record_keep(&self.gpu.device, list, (&self.lit, PLAIN), self.size, frame)));
    }

    fn rows(&self, t: &ID3D12Resource, format: DXGI_FORMAT, bytes: u32) -> Vec<u8> {
        let [w, h] = self.size;
        let pitch = (w * bytes).next_multiple_of(256);
        let to = committed(&self.gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * h), D3D12_RESOURCE_FLAG_NONE);
        self.gpu.copy_rows(t, &to, format, self.size, pitch, false);
        self.gpu.read_buffer(&to, 0, u64::from(pitch * h)).chunks(pitch as usize).flat_map(|r| r[..(w * bytes) as usize].to_vec()).collect()
    }

    fn light(&self) -> Vec<Axis> {
        let of = |w: u32| [w & 511, w >> 9 & 511, w >> 18 & 511].map(|m| m as f32 * 2f32.powi((w >> 27) as i32 - 24));
        self.rows(&self.light, DXGI_FORMAT_R32_UINT, 4).chunks(4).map(|b| of(u32::from_le_bytes(b.try_into().unwrap()))).collect()
    }

    fn true_light(&self) -> Vec<Axis> {
        let of = |b: &[u8]| -> f32 { f32::from_le_bytes(b.try_into().unwrap()) };
        self.rows(&self.truth, FULL, 16).chunks(16).map(|b| std::array::from_fn(|i| of(&b[4 * i..4 * i + 4]) / of(&b[12..16]).max(1.0))).collect()
    }

    /// Whether a point is of something paths light. (Not the sky, not leaves.)
    fn counts(&self) -> Vec<bool> {
        self.rows(&self.what, DXGI_FORMAT_R32G32_UINT, 8).chunks(8).map(|b| b[0] != 0 && b[4] == 0).collect()
    }

    fn save(&self, name: &str) {
        let Ok(folder) = std::env::var("HUSTLER_PATHS_OUT") else { return };
        let texels: Vec<u8> = self.rows(&self.shown, BYTES, 4).chunks(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(std::path::Path::new(&folder).join(format!("{name}.png")), png(self.size, &texels)).unwrap();
    }

    fn quiet(&self) {
        let said = self.gpu.complaints();
        assert!(said.is_empty(), "{said:?}");
    }
}

/// How far a light is off the true one, beside it: the mean over all points, in the logarithm of brightness.
fn off(light: &[Axis], truth: &[Axis], counts: &[bool]) -> f64 {
    let bright = |c: &Axis| f64::from(0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).max(1e-3);
    let all: Vec<f64> = light.iter().zip(truth).zip(counts).filter(|(_, c)| **c).map(|((a, b), _)| (bright(a) / bright(b)).ln().abs()).collect();
    all.iter().sum::<f64>() / all.len() as f64
}

/// The points whose light differs by a tenth and more from the mean of its surface in their tile: beside what stands on the ground, in corners, under
/// eaves. There a probe for 16 x 16 points can't have it right.
fn fine(truth: &[Axis], counts: &[bool], normals: &[u8], width: usize) -> Vec<bool> {
    let bright = |c: &Axis| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let height = truth.len() / width;
    let mut all = vec![false; truth.len()];
    for (ty, tx) in (0..height.div_ceil(16)).flat_map(|y| (0..width.div_ceil(16)).map(move |x| (y, x))) {
        let tile: Vec<usize> = (16 * ty..(16 * ty + 16).min(height)).flat_map(|y| (16 * tx..(16 * tx + 16).min(width)).map(move |x| y * width + x)).filter(|&i| counts[i]).collect();
        for &i in &tile {
            let same: Vec<f32> = tile.iter().filter(|&&j| normals[4 * i..4 * i + 3] == normals[4 * j..4 * j + 3]).map(|&j| bright(&truth[j])).collect();
            let mean = same.iter().sum::<f32>() / same.len() as f32;
            all[i] = same.len() >= 16 && (bright(&truth[i]) / mean).ln().abs() > 0.1;
        }
    }
    all
}

fn look(from: Axis, aside: f32) -> Sight {
    let at = [0, 1, 2].map(|k| TOWN[k] + from[k]);
    let axes = axes(0.18, aside);
    Sight { half: [0.889, 0.5], axes, at, before: axes, from: at }
}

const START: Axis = [0.4, -6.0, 1.9];
/// Where in the pool it is said where the triangles of the far structure's instances are.
const FAR_LIST: u32 = 2048;

#[test]
fn paths_come_closer_to_the_true_light_than_a_probe_for_each_tile() {
    let _one = held(&ONE);
    forget();
    let Some(mut s) = Street::new([640, 360]) else { return };
    let sight = look(START, -0.25);
    s.draw(&sight);
    s.work_out(&sight, 40);
    s.probe(&sight, 0);
    let (truth, counts, probes) = (s.true_light(), s.counts(), s.light());
    let small = fine(&truth, &counts, &s.rows(&s.normals, BYTES, 4), 640);
    let small_by_probes = off(&probes, &truth, &small);
    assert!(counts.iter().filter(|c| **c).count() > 100_000);
    s.shine(&sight, 0);
    s.save("1-probes");
    s.shine(&sight, u32::MAX);
    s.save("0-true");
    let by_probes = off(&probes, &truth, &counts);
    let mut last = [0.0; 2];
    for (every, name) in [(false, "2-paths-on"), (true, "3-paths-max")] {
        forget();
        for frame in 100..180 {
            s.play(&sight, frame, every, USUAL);
        }
        s.save(name);
        let state = s.gpu.read_buffer(&state().unwrap(), 0, 64);
        let float = |i: usize| f32::from_le_bytes(state[4 * i..4 * i + 4].try_into().unwrap());
        let word = |i: usize| u32::from_le_bytes(state[4 * i..4 * i + 4].try_into().unwrap());
        let (by_paths, small_by_paths) = (off(&s.light(), &truth, &counts), off(&s.light(), &truth, &small));
        println!(
            "{name}: off by {by_paths:.4} where the probes are off by {by_probes:.4}, at the {} fine points {small_by_paths:.4} and {small_by_probes:.4}; mean {:.3}, measure {:.3}, sky {:.3} {:.3} {:.3}, {} of {} paths went on",
            small.iter().filter(|s| **s).count(), float(1), float(4), float(5), float(6), float(7), word(8), word(9)
        );
        // The sky the engine never told us, by its own light.
        assert!((4..5).all(|i| (0.6..=1.2).contains(&float(i))), "{}", float(4));
        assert!(word(9) as usize == if every { 640 * 360 } else { 320 * 180 } - skies(&s, every), "{}", word(9));
        assert!(word(8) > word(9) / 50, "paths of more than one piece: {}", word(8));
        last[usize::from(every)] = small_by_paths;
        // As bright as the engine has it on the whole, and nearer to the true light where that changes within a tile.
        assert!(std::env::var("HUSTLER_PATHS_LOOK").is_ok() || by_paths < 0.06, "{by_paths}");
    }
    assert!(std::env::var("HUSTLER_PATHS_LOOK").is_ok() || last.iter().all(|l| *l < small_by_probes), "{last:?} beside {small_by_probes}");
    s.quiet();
}

/// How many of the points that send paths see the sky.
fn skies(s: &Street, every: bool) -> usize {
    let depth = s.rows(&s.depth, R32, 4);
    let step = if every { 1 } else { 2 };
    let far = |x: usize, y: usize| depth[4 * (y * 640 + x)..][..4] == [0; 4];
    (0..360).step_by(step).flat_map(|y| (0..640).step_by(step).map(move |x| (x, y))).filter(|&(x, y)| far(x, y)).count()
}

/// The camera goes down the street and turns: the light stays as near to the true one, and nothing of the way there is left in it.
#[test]
fn paths_hold_while_the_camera_moves() {
    let _one = held(&ONE);
    forget();
    let Some(mut s) = Street::new([640, 360]) else { return };
    let on_way = |n: u32| {
        let part = n as f32 / 60.0;
        look([1.6 - 1.2 * part, -7.0 + 2.0 * part, 2.1], 0.0 - 0.25 * part)
    };
    for n in 0..=60u32 {
        let last = on_way(n.saturating_sub(1));
        let sight = Sight { from: last.at, before: last.axes, ..on_way(n) };
        s.draw(&sight);
        // (What the engine's probes find is made of the true light, so that is worked out anew for each picture, by fewer paths.)
        s.work_out(&sight, if n == 60 { 40 } else { 2 });
        s.play(&sight, 500 + u64::from(n), false, USUAL);
    }
    let sight = on_way(60);
    let (truth, counts, ours) = (s.true_light(), s.counts(), s.light());
    s.save("4-paths-on-moving");
    s.probe(&sight, 0);
    s.shine(&sight, 0);
    s.save("5-probes-there");
    let small = fine(&truth, &counts, &s.rows(&s.normals, BYTES, 4), 640);
    let [by_paths, by_probes] = [&ours, &s.light()].map(|l| [&counts, &small].map(|c| off(l, &truth, c)));
    println!("on the way: off by {:.4} where the probes are off by {:.4}, at the fine points {:.4} and {:.4}", by_paths[0], by_probes[0], by_paths[1], by_probes[1]);
    assert!(std::env::var("HUSTLER_PATHS_LOOK").is_ok() || by_paths[0] < 0.06, "{by_paths:?} beside {by_probes:?}");
    s.quiet();
}

/// Nothing is put over the engine's light where there is none of ours: no memory for it, a picture of no size, and the first half with `split`.
#[test]
fn the_engines_light_stays_where_paths_have_nothing() {
    let _one = held(&ONE);
    forget();
    let Some(mut s) = Street::new([640, 360]) else { return };
    let sight = look(START, -0.25);
    s.draw(&sight);
    s.work_out(&sight, 4);
    s.probe(&sight, 0);
    let before = s.light();
    let short = {
        let f = s.frame(&sight, 9, true, USUAL);
        let mut said = Ok([0; 2]);
        s.gpu.run(|list| said = record(&s.gpu.device, list, &f, Some([7 << 30, 7 << 30])));
        said
    };
    assert!(matches!(short, Err(No::Memory(mib)) if (404..444).contains(&mib)), "{short:?}");
    // (And it is not asked for again at once.)
    held(&KEPT).short = None;
    assert!(s.light() == before);
    for frame in 10..14 {
        let f = s.frame(&sight, frame, false, Tries { split: true, ..USUAL });
        s.gpu.run(|list| assert_eq!(record(&s.gpu.device, list, &f, None), Ok([320, 180])));
    }
    let after = s.light();
    // A smaller picture beside it (a phone's), and one of the same size and frame from elsewhere, are left alone, and nothing is made anew for them.
    let mut other = s.frame(&sight, 14, false, USUAL);
    other.full = [320, 180];
    s.gpu.run(|list| assert_eq!(record(&s.gpu.device, list, &other, None), Err(No::Beside)));
    let elsewhere = look([3.0, 9.0, 1.9], 2.6);
    s.gpu.run(|list| assert_eq!(record(&s.gpu.device, list, &s.frame(&elsewhere, 13, false, USUAL), None), Err(No::Beside)));
    assert!(s.light() == after);
    // What is lit is kept once, and only if it has the picture's shape.
    s.shine(&sight, 13);
    let keep = |size: [u32; 2]| {
        let mut kept = false;
        s.gpu.run(|list| kept = record_keep(&s.gpu.device, list, (&s.lit, PLAIN), size, 13));
        kept
    };
    assert_eq!([[360, 640], [640, 360], [640, 360]].map(keep), [false, true, false]);
    let differ = |half: std::ops::Range<usize>| (0..360).flat_map(|y| half.clone().map(move |x| 640 * y + x)).filter(|&i| after[i] != before[i]).count();
    assert_eq!(differ(0..320), 0);
    assert!(differ(320..640) > 50_000);
    // The sky and leaves are the engine's everywhere.
    let counts = s.counts();
    assert!((0..before.len()).filter(|&i| !counts[i]).all(|i| after[i] == before[i]));
    // Where the engine left its light out, to the bit, none of ours comes in.
    s.light = texture(&s.gpu.device, s.size, DXGI_FORMAT_R32_UINT).unwrap();
    s.gpu.run(|list| assert_eq!(record(&s.gpu.device, list, &s.frame(&sight, 14, false, USUAL), None), Ok([320, 180])));
    assert!(s.light().iter().all(|l| *l == [0.0; 3]));
    // Turned off, all of its memory goes, that of an earlier size too.
    s.gpu.run(|list| assert_eq!(record(&s.gpu.device, list, &s.frame(&sight, 15, true, USUAL), None), Ok([640, 360])));
    assert!(held(&KEPT).history.is_some() && !held(&KEPT).left.is_empty());
    ask(Some(1.0));
    ask(None);
    assert!(held(&KEPT).history.is_none() && held(&KEPT).left.is_empty());
    s.quiet();
}

/// The engine's far structure has rough shapes of near things too. A slab over the street that is only there shades nothing while the near structure
/// reaches past it, and it does where that ends before it.
#[test]
fn rough_shapes_count_only_past_the_near_ones() {
    let _one = held(&ONE);
    let Some(mut s) = Street::new([640, 360]) else { return };
    let sight = look(START, -0.25);
    s.draw(&sight);
    s.work_out(&sight, 4);
    s.build(&s.far, &[Thing([30.0, 30.0, 0.3], [0.0, 0.0, 14.0], GREY, false)], sight.at);
    // SAFETY: a structure of the test's.
    let at = unsafe { s.far.GetGPUVirtualAddress() };
    let counts = s.counts();
    let mut light = |far: Option<Far>| {
        forget();
        for frame in 0..12 {
            s.probe(&sight, frame);
            let mut f = s.frame(&sight, 300 + u64::from(frame), false, USUAL);
            f.scene.far = far;
            s.gpu.run(|list| assert!(record(&s.gpu.device, list, &f, None).is_ok()));
            s.shine(&sight, frame);
            s.gpu.run(|list| assert!(record_keep(&s.gpu.device, list, (&s.lit, PLAIN), s.size, 300 + u64::from(frame))));
        }
        let state = s.gpu.read_buffer(&state().unwrap(), 0, 64);
        (s.light(), f32::from_le_bytes(state[20..24].try_into().unwrap()))
    };
    let without = light(None);
    let far = |reach: f32, places| Some(Far { at, reach, places });
    // (Points that write one cell at the same time do so in any order: no two runs are the same to the bit.)
    let (again, past) = (light(None), light(far(80.0, Some(FAR_LIST))));
    println!("a slab over the street: light off by {:.5}, by {:.5} between two runs without it", off(&past.0, &without.0, &counts), off(&again.0, &without.0, &counts));
    assert!(off(&past.0, &without.0, &counts) < 0.001 && (past.1 - without.1).abs() < 0.002, "sky {} for {}", past.1, without.1);
    for places in [Some(FAR_LIST), None] {
        let short = light(far(6.0, places));
        println!("a slab past the near structure: light off by {:.4}, sky {:.3} for {:.3}", off(&short.0, &without.0, &counts), short.1, without.1);
        assert!((short.1 - without.1).abs() > 0.01 && off(&short.0, &without.0, &counts) > 0.005);
    }
    s.quiet();
}

/// What was seen some seconds ago still lights what is around, and what was seen long ago does not: paths go on there as if nobody had seen it.
#[test]
fn light_from_long_ago_is_not_taken() {
    let _one = held(&ONE);
    let Some(mut s) = Street::new([640, 360]) else { return };
    let sight = look(START, -0.25);
    s.draw(&sight);
    s.work_out(&sight, 4);
    let mut went_on = |before: std::ops::Range<u64>, then: u64| {
        forget();
        before.for_each(|frame| s.play(&sight, frame, false, USUAL));
        s.play(&sight, then, false, USUAL);
        let state = s.gpu.read_buffer(&state().unwrap(), 0, 64);
        f64::from(u32::from_le_bytes(state[32..36].try_into().unwrap()))
    };
    let (never, lately, long_ago) = (went_on(0..0, 20_000), went_on(100..130, 230), went_on(100..130, 20_000));
    println!("paths that went on: {never} where nothing was seen, {lately} where it was lately, {long_ago} where it was long ago");
    assert!(lately < 0.8 * never && (long_ago / never - 1.0).abs() < 0.03);
    s.quiet();
}

#[test]
fn each_of_the_engines_programs_has_its_part_and_no_other_has() {
    assert_eq!([RESOLVES, KEEPS, 0xf22a_76fc_b967_ee59, 0x2fc5_d11e_ce80_c884, 1].map(after), [Some(After::Resolves), Some(After::Keeps), Some(After::Traces(3, Some(1))), Some(After::ResolvesOtherwise), None]);
    assert_eq!((fits(1 << 30, None), fits(100 << 20, Some([1 << 30, 2 << 30]))), (Ok(()), Ok(())));
    // (What the menu says must be free is all of it, not only what is taken.)
    assert_eq!(fits(700 << 20, Some([1 << 30, 2 << 30])), Err(No::Memory(1084)));
    // A second picture is the smaller one of two right beside each other. A size that changed for good counts some frames later.
    let (scene, phone) = ([1707, 960], [512, 910]);
    assert!(is_beside(scene, phone, 0) && is_beside(scene, phone, 1));
    assert!(!is_beside(phone, scene, 0) && !is_beside(scene, scene, 0) && !is_beside(scene, phone, APART + 1));
    assert!(is_of([1707, 960], scene) && is_of([854, 480], scene) && is_of([2560, 1440], scene) && !is_of(phone, scene) && !is_of([0, 0], scene));
    assert_eq!([250.0, -250.0, 0.0, f32::NAN, f32::INFINITY, 1e9].map(reach), [Some(250.0), Some(250.0), None, None, None, None]);
    assert_eq!([lost_with(false), lost_with(true)], ["path_tracing", "path_tracing neural_rendering"]);
    // What comes and goes with every frame is in the log once.
    let mut said = Vec::new();
    let told = [Stands::NoLight, Stands::Works([1, 1]), Stands::NoLight, Stands::Works([1, 1]), Stands::Other].map(|s| is_new(&mut said, &s));
    assert_eq!(told, [true, true, false, false, true]);
    // What the settings say of its memory.
    let mib = |w: u32, h: u32| History::bytes([w, h]) >> 20;
    assert_eq!((mib(854, 480), mib(1707, 960)), (39, 135));
}

/// How long the card takes for it, piece by piece: `cargo test --release .. paths_cost -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_paths_cost() {
    let _one = held(&ONE);
    for (size, name) in [([1707, 960], "1440p, quality"), ([2560, 1440], "1440p, native")] {
        for every in [false, true] {
            forget();
            let Some(mut s) = Street::new(size) else { return };
            let sight = look(START, -0.25);
            s.draw(&sight);
            s.work_out(&sight, 1);
            for frame in 0..8 {
                s.play(&sight, frame, every, USUAL);
            }
            // SAFETY: a heap of times and a buffer they go to, there until the list has run.
            let mut took: Vec<f64> = (8..72)
                .map(|frame| unsafe {
                    let d = &s.gpu.device;
                    let mut times: Option<ID3D12QueryHeap> = None;
                    d.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut times).unwrap();
                    let (times, to) = (times.unwrap(), committed(d, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE));
                    let f = s.frame(&sight, frame, every, USUAL);
                    s.gpu.run(|list| {
                        rays::barrier(list);
                        list.EndQuery(&times, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        record(d, list, &f, None).unwrap();
                        record_keep(d, list, (&s.lit, PLAIN), s.size, frame);
                        list.EndQuery(&times, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        list.ResolveQueryData(&times, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &to, 0);
                    });
                    let b = s.gpu.read_buffer(&to, 0, 16);
                    let at = |i: usize| u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap());
                    (at(1) - at(0)) as f64 * 1000.0 / s.gpu.queue.GetTimestampFrequency().unwrap() as f64
                })
                .collect();
            took.sort_by(f64::total_cmp);
            println!("{name}, {} x {}, {}: {:.2} ms in the middle, {:.2} at the most", size[0], size[1], if every { "a path for every point" } else { "a path for each four" }, took[32], took[63]);
        }
    }
}
