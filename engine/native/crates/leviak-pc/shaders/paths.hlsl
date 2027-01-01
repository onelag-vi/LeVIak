// Path tracing of the light surfaces get from others (src/render/smooth/paths.rs; experimental, off by default).
//
//   shaders/paths.sh   (one program an entry: dxc -HV 2021 -T cs_6_6 -E <entry> -Fo paths_<entry>.dxil paths.hlsl)
//
// The engine has its light from a probe for each 16 x 16 points and spreads that between them. Here every point (or one of four) sends a path of its own
// into the engine's own structures for rays, up to `segments` pieces long, and what the paths bring is gathered over frames and neighbours.
//
// What a surface sends out where a path meets it is known in two ways: from the picture of the frame before, if it was in it, and from `cells`, which
// keep the light of what was seen in the last seconds by where it is in the world. Both have all light in them, that of paths of earlier frames too, so
// each frame adds a bounce. Where neither knows it the path goes on from there, by the way the triangle faces, and half of what it had is `unknown`:
// for that share the engine's own light of the point stands in. A path that meets nothing sees the sky, whose brightness nobody tells us: it is
// worked out of the engine's own light (`solve`), with the measure of all we know, so the whole stays as bright as the engine has it.
//
// The engine has two structures: what is near, as it is, and rough shapes of all there is, the near things too. It looks into the second only from where
// a ray leaves a sphere of `reach` round the eye, and so do we: anywhere nearer the rough shape of a house would stand before the house.
//
// Places are from the eye in the world's axes, as in the engine's structures.
cbuffer Set : register(b0) {
    // Half the picture's width and height at a distance of one; how far off something is: depth_of.y / (depth - depth_of.x).
    float2 half_size; float2 depth_of;
    // From the camera's axes now to the picture before (x and y through z).
    float4 before_x, before_y, before_z;
    // The camera's axes in the world, the first two as long as half the picture at a distance of one.
    float4 across, up, ahead;
    float3 eye; uint frame;
    uint2 full; uint2 small_;
    uint flags; uint segments; float strength; uint far_apart;
    uint2 lit_size; float longest; float reach;
    // Where in the pool it is listed where the triangles of the far structure's instances are (all ones: nowhere).
    uint far_places;
};
#define HAS_FAR 1
#define HAS_BEFORE 2
#define HAS_PLACES 4
#define HAS_KEPT 8
#define PACKED 16
#define SPLIT 32
#define HAS_KINDS 64

RaytracingAccelerationStructure near_scene : register(t0, space1);
RaytracingAccelerationStructure far_scene : register(t1, space1);
// For each instance where in the pool its triangles are; the pool.
ByteAddressBuffer places : register(t2, space1);
ByteAddressBuffer pool : register(t3, space1);
// The engine's: what a picture's light is to be taken by, and what it is written by; its camera, for how its motion is counted.
ByteAddressBuffer scales : register(t4, space1);
ByteAddressBuffer camera : register(t5, space1);
// CELLS times: a sum of its place, its light, when it was seen and how often.
RWByteAddressBuffer cells : register(u0, space1);
// 0: whether it was solved before, the mean light, the scales (2), our light's measure, the sky (3), how many paths went on past their first
// surface and how many there were; from TILES on what `sum` found.
RWByteAddressBuffer state : register(u1, space1);
SamplerState smooth_ : register(s0);

#define CELLS (1u << 19)
#define TILES 256
#define TILE 16
// (Of a tile all its points together, then those of each of the six ways to face.)
#define TILE_BYTES 336
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
// As much light a surface of unknown colour gives on.
static const float GIVES = 0.5;
// No light on a path counts for more than so many times the mean: a lamp's glass hit once in a hundred frames would be a spot for long.
static const float BRIGHTEST = 24.0;
static const uint NOWHERE = 0xffffffff;
// What was seen last so many frames ago has its light no longer: the sun went on, a lamp was put out. In between it is a matter of chance, so that not all
// of it goes at once.
static const float FRESH = 1800.0, STALE = 5400.0;

float light_in() { float s = asfloat(state.Load(8)); return s > 0.0 && isfinite(s) ? s : 1.0; }
float light_out() { float s = asfloat(state.Load(12)); return s > 0.0 && isfinite(s) ? s : 1.0; }

float away(float depth) { return depth > 0.0 ? min(depth_of.y / max(depth - depth_of.x, 1e-7), 20000.0) : 0.0; }
float3 ray_of(float2 uv) { float2 n = uv * float2(2, -2) + float2(-1, 1); return n.x * across.xyz + n.y * up.xyz + ahead.xyz; }
float3 to_camera(float3 p) { return float3(dot(p, across.xyz) / (half_size.x * half_size.x), dot(p, up.xyz) / (half_size.y * half_size.y), dot(p, ahead.xyz)) * float3(half_size, 1); }
// Where it was in the picture before, and how far off.
float3 was_at(float3 p) {
    float4 q = float4(to_camera(p), 1);
    float z = dot(before_z, q);
    return float3(float2(dot(before_x, q), -dot(before_y, q)) / max(z, 1e-4) * 0.5 + 0.5, z);
}

// 12 and 12 bits of an octahedron, in three bytes.
float3 unfold(float2 e) {
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.xy += select(n.xy >= 0.0, -t, t);
    return normalize(n);
}
float3 engines_normal(float3 c) {
    uint3 b = uint3(255.0 * c + 0.5);
    uint w = b.x | b.y << 8 | b.z << 16;
    return unfold(float2(w & 4095, w >> 12 & 4095) / 2047.5 - 1.0);
}
uint fold(float3 n) {
    n /= abs(n.x) + abs(n.y) + abs(n.z);
    float2 e = n.z >= 0.0 ? n.xy : (1.0 - abs(n.yx)) * select(n.xy >= 0.0, 1.0, -1.0);
    uint2 q = uint2(saturate(e * 0.5 + 0.5) * 65535.0 + 0.5);
    return q.x | q.y << 16;
}
// The point of the picture one that sends paths stands for, and its place.
uint2 whole_of(uint2 p) { return min(p * full / small_, full - 1); }
float2 uv_of(uint2 p) { return (float2(whole_of(p)) + 0.5) / float2(full); }
float3 unfolded(uint w) { return unfold(float2(w & 0xffff, w >> 16) / 32767.5 - 1.0); }

uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    int e = clamp(int(floor(log2(max(top, 1e-9)))) + 16, 0, 31);
    float scale = exp2(float(24 - e));
    if (top * scale >= 511.5) { e = min(e + 1, 31); scale = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | m.g << 9 | m.b << 18 | uint(e) << 27;
}
float3 unpack(uint v) { return float3(v & 511, v >> 9 & 511, v >> 18 & 511) * exp2(float(v >> 27) - 24.0); }
float3 sound(float3 c) { return all(isfinite(c)) ? max(c, 0.0) : 0.0; }

uint mix(uint v) { v = v * 747796405u + 2891336453u; uint w = (v >> ((v >> 28) + 4)) ^ v; w *= 277803737u; return (w >> 22) ^ w; }
float chance(inout uint s) { s = mix(s); return float(s >> 8) / 16777216.0; }

// ---- Cells ---------------------------------------------------------------------------------------------------------------------------------
// The one a place belongs to: larger the farther off it is, one for each of six ways to face.
uint side_of(float3 n) {
    float3 a = abs(n);
    return a.x > a.y && a.x > a.z ? (n.x > 0 ? 0 : 1) : a.y > a.z ? (n.y > 0 ? 2 : 3) : (n.z > 0 ? 4 : 5);
}
struct Cell { uint at, sum; };
Cell cell_of(float3 p, float3 n, float off, uint coarser) {
    uint level = min(uint(log2(max(off, 4.0) / 4.0)) + coarser, 12u);
    int3 q = int3(floor((p + eye) / (0.15 * float(1u << level))));
    uint side = side_of(n);
    uint h = mix(uint(q.x) + mix(uint(q.y) + mix(uint(q.z) + mix(level * 8 + side))));
    Cell c;
    c.at = h & (CELLS - 1);
    c.sum = mix(h ^ uint(q.x) * 73856093u ^ uint(q.y) * 19349663u ^ uint(q.z) * 83492791u) | 1;
    return c;
}
#define LOOKS 6
bool known_by_cells(float3 p, float3 n, inout uint seed, out float3 light) {
    float off = length(p);
    light = 0;
    for (uint coarser = 0; coarser < 2; ++coarser) {
        float side = 0.15 * exp2(floor(log2(max(off, 4.0) / 4.0)) + coarser);
        float3 shake = float3(chance(seed), chance(seed), chance(seed)) - 0.5;
        Cell c = cell_of(p + (shake - n * dot(shake, n)) * side, n, off, coarser);
        for (uint i = 0; i < LOOKS; ++i) {
            uint3 e = cells.Load3(16 * ((c.at + i) & (CELLS - 1)));
            if (e.x == c.sum && float(frame - e.z) < lerp(FRESH, STALE, chance(seed))) { light = unpack(e.y); return true; }
            if (e.x == 0) break;
        }
    }
    return false;
}

// ---- A frame begins --------------------------------------------------------------------------------------------------------------------------
[numthreads(1, 1, 1)]
void begin(uint3 at : SV_DispatchThreadID) {
    state.Store2(8, scales.Load2(0));
    state.Store2(32, uint2(0, 0));
}

// ---- What the points that send paths are ----------------------------------------------------------------------------------------------------
Texture2D<float> depth : register(t0);
Texture2D<float4> normals : register(t1);
Texture2D<uint2> kinds : register(t2);
RWTexture2D<uint2> geometry_out : register(u0);
[numthreads(8, 8, 1)]
void geometry(uint2 p : SV_DispatchThreadID) {
    if (any(p >= small_)) return;
    uint2 q = whole_of(p);
    float z = away(depth.Load(int3(q, 0)));
    geometry_out[p] = uint2(fold(engines_normal(normals.Load(int3(q, 0)).xyz)), asuint(z));
}

// ---- Paths ---------------------------------------------------------------------------------------------------------------------------------
Texture2D<uint2> here : register(t0);
Texture2D<uint2> before : register(t1);
Texture2D<float4> theirs : register(t2);
Texture2D<float4> kept : register(t3);
// What is known of the light, and how much of the path went into the sky; the engine's own light, and how much is unknown.
RWTexture2D<float4> found_out : register(u0);
RWTexture2D<float4> theirs_out : register(u1);

struct Met { float t; float3 normal; };
// What it goes through is as the engine's own probes have it (its mask, and no triangle from behind). Triangles that are cut out by a texture (leaves,
// fences) let half of the rays through: which half of them is cut out only their material knows.
bool meet(RaytracingAccelerationStructure scene, bool is_far, float3 from, float3 way, float most, inout uint seed, out Met met) {
    RayDesc ray = { from, 0.0, way, most };
    RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0xda, ray);
    uint tries = 0;
    while (q.Proceed()) {
        if (q.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE && chance(seed) < 0.5) q.CommitNonOpaqueTriangleHit();
        if (++tries >= 48) { q.Abort(); break; }
    }
    met.t = most;
    met.normal = -way;
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return false;
    met.t = q.CommittedRayT();
    // (Each structure has a list of its own: an instance's number says nothing in the other's.)
    uint instance = q.CommittedInstanceIndex(), place = NOWHERE;
    if (is_far) { if (far_places != NOWHERE) place = pool.Load(far_places + 4 * instance); }
    else if (flags & HAS_PLACES) place = places.Load(4 * instance);
    if (place != NOWHERE) {
        uint geometries = pool.Load(place);
        uint at = place + 4 * (geometries + 2) + 36 * (pool.Load(place + 4 + 4 * q.CommittedGeometryIndex()) + q.CommittedPrimitiveIndex());
        float3 a = asfloat(pool.Load3(at)), b = asfloat(pool.Load3(at + 12)), c = asfloat(pool.Load3(at + 24));
        float3x3 turned = (float3x3)q.CommittedObjectToWorld3x4();
        float3 n = cross(mul(turned, b - a), mul(turned, c - a));
        float l = length(n);
        if (l > 0.0 && isfinite(l)) met.normal = n / l * (dot(n, way) > 0.0 ? -1.0 : 1.0);
    }
    return true;
}

// What a ray meets first, as the engine's probes look for it: in the near structure from inside the sphere, and in the far one from where it leaves that.
bool first_met(float3 from, float3 way, inout uint seed, out Met met, out bool is_far) {
    is_far = false;
    float along = dot(from, way), inside = reach * reach - dot(from, from), leaves = 0.0;
    if (!(flags & HAS_FAR) || inside > 0.0) {
        if (flags & HAS_FAR) leaves = max(sqrt(max(along * along + inside, 0.0)) - along, 0.0);
        if (meet(near_scene, false, from, way, max(1500.0, leaves), seed, met)) return true;
        if (!(flags & HAS_FAR)) return false;
    }
    is_far = true;
    bool any = meet(far_scene, true, from + way * leaves, way, 8000.0, seed, met);
    met.t += leaves;
    return any;
}

// By the cosine to the way a surface faces.
float3 onward(float3 n, float2 u) {
    float a = 6.2831853 * u.x, z = u.y * 2.0 - 1.0, r = sqrt(saturate(1.0 - z * z));
    float3 d = n + float3(r * cos(a), r * sin(a), z);
    float l = length(d);
    return l > 1e-3 ? d / l : n;
}

// The light a surface sends out, if anybody saw it.
bool known(float3 p, float3 n, inout uint seed, out float3 light) {
    light = 0;
    if ((flags & (HAS_BEFORE | HAS_KEPT)) == (HAS_BEFORE | HAS_KEPT)) {
        float3 was = was_at(p);
        if (was.z > 0.05 && all(was.xy > 0.0) && all(was.xy < 1.0)) {
            uint2 g = before.Load(int3(was.xy * small_, 0));
            if (abs(asfloat(g.y) - was.z) < 0.03 * was.z + 0.03 && dot(unfolded(g.x), n) > 0.25) {
                light = sound(kept.SampleLevel(smooth_, was.xy, 0).rgb);
                return true;
            }
        }
    }
    return known_by_cells(p, n, seed, light);
}

[numthreads(8, 4, 1)]
void trace(uint2 p : SV_DispatchThreadID) {
    if (any(p >= small_)) return;
    uint2 g = here.Load(int3(p, 0));
    float z = asfloat(g.y);
    float2 uv = uv_of(p);
    if (z <= 0.0) { found_out[p] = 0; theirs_out[p] = 0; return; }
    float3 own = sound(theirs.Load(int3(whole_of(p), 0)).rgb * light_in());
    float3 n = unfolded(g.x), from = ray_of(uv) * z, seen = -normalize(from);
    if (dot(n, seen) < 0.0) n = normalize(n - seen * (dot(n, seen) - 0.02));
    uint seed = mix(p.x + mix(p.y + mix(frame)));
    // The first way of a point goes evenly over all ways from frame to frame.
    uint still = mix(p.x + 7919 * mix(p.y));
    float2 u = frac(float2(still & 0xffff, still >> 16) / 65536.0 + float(frame & 1023) * float2(0.7548776662, 0.5698402910));
    float mean = asfloat(state.Load(4));
    float brightest = mean > 0.0 ? BRIGHTEST * mean : 1e6;

    bool went_on = false;
    float3 light = 0;
    float sky = 0, unknown = 0, left = 1;
    float3 way = onward(n, u);
    from += (n + seen) * (0.002 + 0.0008 * z);
    for (uint i = 0; i < segments; ++i) {
        Met met;
        bool is_far;
        if (!first_met(from, way, seed, met, is_far)) { sky += left; break; }
        float3 at = from + way * met.t, l;
        if (known(at, met.normal, seed, l)) {
            float bright = dot(l, LUMA);
            light += left * l * min(1.0, brightest / max(bright, 1e-9));
            break;
        }
        // (The far structure's rough shapes tell where something stands, not how light goes on between them.)
        if (is_far || i + 1 == segments) { unknown += left; break; }
        went_on = true;
        // Nobody has seen it. Half of what comes from it is guessed (it may stand in the sun), and the path goes on for the other half.
        left *= GIVES;
        unknown += left;
        from = at + met.normal * (0.002 + 0.0008 * length(at));
        way = onward(met.normal, float2(chance(seed), chance(seed)));
    }
    found_out[p] = float4(light, sky);
    theirs_out[p] = float4(own, unknown);
    uint2 of_these = uint2(WaveActiveCountBits(went_on), WaveActiveCountBits(true));
    if (WaveIsFirstLane()) { state.InterlockedAdd(32, of_these.x); state.InterlockedAdd(36, of_these.y); }
}

// ---- By how much our light is to be taken, and how bright the sky is -------------------------------------------------------------------------
Texture2D<float4> found : register(t1);
Texture2D<float4> theirs_of : register(t2);
groupshared float4 part_a[256];
groupshared float4 part_b[256];
groupshared uint part_side[256];
[numthreads(8, 8, 1)]
void sum(uint2 tile : SV_GroupID, uint2 q : SV_GroupThreadID, uint one : SV_GroupIndex) {
    for (uint i = 0; i < 4; ++i) {
        uint2 p = tile * TILE + 2 * q + uint2(i & 1, i >> 1);
        uint2 g = any(p >= small_) ? 0 : here.Load(int3(p, 0));
        bool there = asfloat(g.y) > 0.0;
        part_a[4 * one + i] = there ? found.Load(int3(p, 0)) : 0;
        part_b[4 * one + i] = there ? theirs_of.Load(int3(p, 0)) : 0;
        part_side[4 * one + i] = there ? side_of(unfolded(g.x)) : 7;
    }
    GroupMemoryBarrierWithGroupSync();
    // (One thread for each way to face, and one for all.)
    if (one > 6) return;
    float4 a = 0, b = 0;
    float n = 0;
    for (uint k = 0; k < 256; ++k) {
        if (part_side[k] == 7 || (one != 6 && part_side[k] != one)) continue;
        a += part_a[k]; b += part_b[k]; n += 1;
    }
    uint2 all_tiles = (small_ + TILE - 1) / TILE;
    uint at = TILES + TILE_BYTES * (tile.y * all_tiles.x + tile.x) + (one == 6 ? 0 : 48 + 48 * one);
    state.Store4(at, asuint(a));
    state.Store4(at + 16, asuint(b));
    state.Store4(at + 32, asuint(float4(n, 0, 0, 0)));
}

groupshared float4 of_lines[64];
groupshared float4 of_sky[64];
groupshared float4 of_known[64];
groupshared float2 of_mean[64];
[numthreads(64, 1, 1)]
void solve(uint one : SV_GroupIndex) {
    uint2 all_tiles = (small_ + TILE - 1) / TILE;
    uint count = all_tiles.x * all_tiles.y;
    float2 mean = 0;
    for (uint t = one; t < count; t += 64) {
        float n = asfloat(state.Load(TILES + TILE_BYTES * t + 32));
        float l = dot(asfloat(state.Load3(TILES + TILE_BYTES * t + 16)), LUMA);
        if (n > 0 && isfinite(l)) mean += float2(l, n);
    }
    of_mean[one] = mean;
    GroupMemoryBarrierWithGroupSync();
    float2 whole = 0;
    for (uint k = 0; k < 64; ++k) whole += of_mean[k];
    float usual = whole.x / max(whole.y, 1.0);
    // Least squares over the tiles: the engine's light is `measure` times what we know, and `sky` for the share that sees it. Each tile counts by how
    // far it is off beside its own light.
    float4 a = 0, s = 0, kn = 0;
    for (uint t2 = one; t2 < count; t2 += 64) {
        uint at = TILES + TILE_BYTES * t2;
        float n = asfloat(state.Load(at + 32));
        if (n < 32) continue;
        float4 f = asfloat(state.Load4(at)) / n, e = asfloat(state.Load4(at + 16)) / n;
        float3 rest = e.rgb * saturate(1.0 - e.w);
        float w = 1.0 / (dot(e.rgb, LUMA) + 0.2 * usual + 1e-6);
        // (What nobody has seen may stand in the sun: tiles that look at much of it say little.)
        w *= w * pow(saturate(1.0 - 1.4 * e.w), 2.0);
        float l = dot(f.rgb, LUMA), y = dot(rest, LUMA);
        if (!isfinite(l + y + f.w)) continue;
        a += w * float4(l * l, l * f.w, f.w * f.w, l * y);
        s += float4(w * f.w * rest, 1);
        kn += w * float4(f.w * f.rgb, f.w * y);
    }
    of_lines[one] = a; of_sky[one] = s; of_known[one] = kn;
    GroupMemoryBarrierWithGroupSync();
    if (one != 0) return;
    a = 0; s = 0; kn = 0;
    for (uint j = 0; j < 64; ++j) { a += of_lines[j]; s += of_sky[j]; kn += of_known[j]; }
    bool solved = state.Load(0) != 0;
    float was = solved ? asfloat(state.Load(16)) : 1.0;
    float3 sky_was = solved ? asfloat(state.Load3(20)) : usual.xxx;
    if (s.w < 4 || usual <= 0.0) { state.Store(4, asuint(usual)); return; }
    // (The sky is held a little to what it was: a room has none to go by.
    // Light is counted as the engine counts it, so ours is worth 1 unless much speaks against it.)
    float hold = 0.3 * s.w / (usual * usual + 1e-9), holds = 0.1 * hold;
    float aa = a.x + hold, ab = a.y, bb = a.z + holds, ya = a.w + hold, yb = kn.w + holds * dot(sky_was, LUMA);
    float d = aa * bb - ab * ab;
    float measure = d > 1e-9 * aa * bb ? (ya * bb - yb * ab) / d : was;
    // (More than one for long would be light that makes light.)
    measure = clamp(isfinite(measure) ? measure : was, 0.5, 1.2);
    float3 sky = max((s.rgb + holds * sky_was - measure * kn.rgb) / bb, 0.0);
    if (!all(isfinite(sky))) sky = sky_was;
    float follows = solved ? 0.08 : 1.0;
    state.Store2(0, uint2(1, asuint(solved ? lerp(asfloat(state.Load(4)), usual, 0.2) : usual)));
    state.Store4(16, asuint(float4(lerp(was, measure, follows), lerp(sky_was, sky, follows))));
}

// ---- Over the frames ------------------------------------------------------------------------------------------------------------------------
Texture2D<uint2> earlier : register(t3);
Texture2D<float4> history : register(t4);
Texture2D<float2> spread_of : register(t5);
Texture2D<float4> motion : register(t6);
RWTexture2D<float4> history_out : register(u0);
RWTexture2D<float2> spread_out : register(u1);
RWTexture2D<float4> blended_out : register(u2);

// The light of what nobody has seen, as it must be for the engine's light around here to come out: of the four tiles around, by the points that face as
// this one does. So the light of a whole tile stays the engine's where much is unknown, and is ours alone where nothing is.
float3 unseen(float2 p, float3 n) {
    uint2 all_tiles = (small_ + TILE - 1) / TILE;
    float2 g = (p + 0.5) / TILE - 0.5;
    int2 first = int2(floor(g));
    float2 f = g - first;
    float4 a = 0, b = 0;
    float count = 1e-4;
    uint side = side_of(n);
    for (uint i = 0; i < 4; ++i) {
        uint2 t = uint2(clamp(first + int2(i & 1, i >> 1), 0, int2(all_tiles) - 1));
        uint at = TILES + TILE_BYTES * (t.y * all_tiles.x + t.x) + 48 + 48 * side;
        float w = (i & 1 ? f.x : 1 - f.x) * (i >> 1 ? f.y : 1 - f.y) + 0.01;
        a += w * asfloat(state.Load4(at));
        b += w * asfloat(state.Load4(at + 16));
        count += w * asfloat(state.Load(at + 32));
    }
    float3 rest = b.rgb - asfloat(state.Load(16)) * a.rgb - a.w * asfloat(state.Load3(20));
    // (Where nearly all is known that would be a small rest by a small share.)
    float most = 6.0 * dot(b.rgb, LUMA) / count;
    return sound(min(rest / max(b.w, 0.02 * count), most.xxx));
}
float3 whole_light(int2 p, float3 not_seen) {
    float4 f = found.Load(int3(p, 0));
    return sound(asfloat(state.Load(16)) * f.rgb + f.w * asfloat(state.Load3(20)) + theirs_of.Load(int3(p, 0)).w * not_seen);
}

[numthreads(8, 8, 1)]
void blend(uint2 p : SV_DispatchThreadID) {
    if (any(p >= small_)) return;
    uint2 g = here.Load(int3(p, 0));
    float z = asfloat(g.y);
    if (z <= 0.0) { history_out[p] = 0; spread_out[p] = 0; blended_out[p] = 0; return; }
    float3 n = unfolded(g.x), not_seen = unseen(float2(p), n), now = whole_light(p, not_seen);
    float bright = dot(now, LUMA);
    // This frame's light of the points around it that are of its surface.
    float2 around = float2(bright, bright * bright);
    float count = 1;
    for (int y = -2; y <= 2; ++y) for (int x = -2; x <= 2; ++x) {
        int2 q = int2(p) + int2(x, y);
        if ((x == 0 && y == 0) || any(q < 0) || any(q >= int2(small_))) continue;
        uint2 o = here.Load(int3(q, 0));
        if (abs(asfloat(o.y) - z) > 0.05 * z || dot(unfolded(o.x), n) < 0.8) continue;
        float l = dot(whole_light(q, not_seen), LUMA);
        around += float2(l, l * l);
        count += 1;
    }
    around /= count;
    float wide = sqrt(max(around.y - around.x * around.x, 0.0));

    float2 uv = uv_of(p);
    float3 was = 0;
    float frames = 0, sum_of = 0;
    float2 spread = 0;
    if (flags & HAS_BEFORE) {
        float2 to = uv + motion.SampleLevel(smooth_, uv, 0).xy * asfloat(camera.Load2(76));
        float at_rest = was_at(ray_of(uv) * z).z;
        float2 q = to * small_ - 0.5 * float2(small_) / float2(full);
        int2 first = int2(floor(q));
        float2 f = q - first;
        if (all(to > 0.0) && all(to < 1.0)) for (uint i = 0; i < 4; ++i) {
            int2 o = first + int2(i & 1, i >> 1);
            if (any(o < 0) || any(o >= int2(small_))) continue;
            uint2 e = earlier.Load(int3(o, 0));
            float there = asfloat(e.y);
            if (there <= 0.0 || min(abs(there - z), abs(there - at_rest)) > 0.04 * z + 0.02 || dot(unfolded(e.x), n) < 0.8) continue;
            float w = (i & 1 ? f.x : 1 - f.x) * (i >> 1 ? f.y : 1 - f.y) + 1e-4;
            float4 h = history.Load(int3(o, 0));
            if (!all(isfinite(h))) continue;
            was += w * h.rgb;
            frames += w * h.w;
            spread += w * spread_of.Load(int3(o, 0));
            sum_of += w;
        }
    }
    if (sum_of > 0.01) {
        was /= sum_of; frames /= sum_of; spread /= sum_of;
        // The light changed for all around: what was is worth less.
        float old = dot(was, LUMA), off = abs(old - around.x);
        float apart = off / (3.0 * wide / sqrt(count) + 0.25 * around.x + 1e-6);
        if (apart > 1.0) frames = min(frames, max(longest / (apart * apart), 2.0));
        frames = min(frames + 1, longest);
    } else {
        frames = 1;
    }
    float share = 1.0 / frames;
    float3 light = lerp(was, now, share);
    spread = lerp(spread, float2(bright, bright * bright), share);
    // How far off the mean may be: by the frames there are, or by what is around while there are few.
    float varies = max(spread.y - spread.x * spread.x, 0.0);
    if (frames < 6) varies = max(varies, wide * wide);
    history_out[p] = float4(light, frames);
    spread_out[p] = spread;
    blended_out[p] = float4(light, varies / frames);
}

// ---- Over the neighbours --------------------------------------------------------------------------------------------------------------------
Texture2D<float4> blended : register(t1);
[numthreads(8, 8, 1)]
void even(uint2 p : SV_DispatchThreadID) {
    if (any(p >= small_)) return;
    uint2 g = here.Load(int3(p, 0));
    float z = asfloat(g.y);
    float4 c = blended.Load(int3(p, 0));
    if (z <= 0.0) { found_out[p] = 0; return; }
    float3 n = unfolded(g.x), at = ray_of(uv_of(p)) * z;
    float bright = dot(c.rgb, LUMA);
    // How far apart lights may be: by how sure the light is, a little smoothed.
    float varies = 0, weights = 0;
    for (int y0 = -1; y0 <= 1; ++y0) for (int x0 = -1; x0 <= 1; ++x0) {
        int2 q = clamp(int2(p) + int2(x0, y0), 0, int2(small_) - 1);
        float w = (x0 == 0 ? 2.0 : 1.0) * (y0 == 0 ? 2.0 : 1.0);
        varies += w * blended.Load(int3(q, 0)).w;
        weights += w;
    }
    float apart = 2.0 * sqrt(max(varies / weights, 0.0)) + 0.01 * bright + 1e-6;
    float4 all_of = float4(c.rgb, c.w);
    float sum_of = 1;
    for (int y = -2; y <= 2; ++y) for (int x = -2; x <= 2; ++x) {
        if (x == 0 && y == 0) continue;
        int2 q = int2(p) + int2(x, y) * int(far_apart);
        if (any(q < 0) || any(q >= int2(small_))) continue;
        uint2 o = here.Load(int3(q, 0));
        float zo = asfloat(o.y);
        if (zo <= 0.0) continue;
        float3 to = ray_of(uv_of(uint2(q))) * zo - at;
        float4 l = blended.Load(int3(q, 0));
        const float SHARE[3] = { 1.0, 0.6666667, 0.1666667 };
        float w = SHARE[abs(x)] * SHARE[abs(y)];
        w *= exp(-abs(dot(to, n)) / (0.006 * z + 0.004));
        w *= pow(saturate(dot(unfolded(o.x), n)), 48.0);
        w *= exp(-abs(dot(l.rgb, LUMA) - bright) / apart);
        all_of += w * float4(l.rgb, w * l.w);
        sum_of += w;
    }
    found_out[p] = float4(all_of.rgb / sum_of, all_of.w / (sum_of * sum_of));
}

// ---- Into the engine's picture ----------------------------------------------------------------------------------------------------------------
Texture2D<uint2> geometry_in : register(t3);
Texture2D<float4> evened : register(t4);
RWTexture2D<uint> light : register(u0);
RWTexture2D<float3> light_plain : register(u0);

// `true`: there is a light for this point.
bool ours(uint2 p, out float3 found_here) {
    found_here = 0;
    float z = away(depth.Load(int3(p, 0)));
    if (z <= 0.0) return false;
    // (Leaves have light through them, which paths know nothing of: by their flag, and the kind of surface the engine's own light takes for them.)
    if (flags & HAS_KINDS) {
        uint kind = kinds.Load(int3(p, 0)).y;
        if ((kind & 72) != 0 || (kind & 7) == 3) return false;
    }
    float3 n = engines_normal(normals.Load(int3(p, 0)).xyz), at = ray_of((float2(p) + 0.5) / float2(full)) * z;
    float2 q = float2(p) * float2(small_) / float2(full);
    int2 first = int2(floor(q));
    float2 f = q - first;
    float4 all_of = 0;
    for (uint i = 0; i < 4; ++i) {
        int2 o = min(first + int2(i & 1, i >> 1), int2(small_) - 1);
        uint2 g = geometry_in.Load(int3(o, 0));
        float zo = asfloat(g.y);
        if (zo <= 0.0) continue;
        float3 to = ray_of(uv_of(uint2(o))) * zo - at;
        float w = (i & 1 ? f.x : 1 - f.x) * (i >> 1 ? f.y : 1 - f.y) + 1e-3;
        w *= exp(-abs(dot(to, n)) / (0.01 * z + 0.005)) + 1e-6;
        w *= pow(saturate(dot(unfolded(g.x), n)), 8.0) + 1e-6;
        all_of += w * float4(evened.Load(int3(o, 0)).rgb, 1);
    }
    // (None of the four is of its surface: the engine's own stays.)
    if (all_of.w < 1e-4) return false;
    found_here = all_of.rgb / all_of.w;
    return all(isfinite(found_here));
}

[numthreads(8, 8, 1)]
void apply(uint2 p : SV_DispatchThreadID) {
    if (any(p >= full) || ((flags & SPLIT) != 0 && p.x * 2 < full.x)) return;
    float3 l;
    if (state.Load(0) == 0 || !ours(p, l)) return;
    float3 own = unpack(light[p]);
    // (Nought to the bit: the engine left this tile out.)
    if (!any(own > 0.0)) return;
    light[p] = pack(max(lerp(own, l * light_out(), strength), 0.0));
}
[numthreads(8, 8, 1)]
void apply_plain(uint2 p : SV_DispatchThreadID) {
    if (any(p >= full) || ((flags & SPLIT) != 0 && p.x * 2 < full.x)) return;
    float3 l;
    if (state.Load(0) == 0 || !ours(p, l)) return;
    float3 own = light_plain[p];
    if (!any(own > 0.0)) return;
    light_plain[p] = max(lerp(own, l * light_out(), strength), 0.0);
}

// ---- What the surfaces of this frame send out, for the next ----------------------------------------------------------------------------------
Texture2D<float4> lit : register(t1);
RWTexture2D<float4> kept_out : register(u0);
[numthreads(8, 8, 1)]
void keep(uint2 p : SV_DispatchThreadID) {
    if (any(p >= small_)) return;
    uint2 g = here.Load(int3(p, 0));
    float z = asfloat(g.y);
    float2 uv = uv_of(p);
    // (The engine's 11, 11 and 10 bits a number cut what they can't hold off: half a step of theirs is given back, or each bounce loses it anew.)
    float3 l = sound(lit.Load(int3(min(uint2(uv * lit_size), lit_size - 1), 0)).rgb * float3(1.0055, 1.0055, 1.011) * light_in());
    kept_out[p] = float4(l, z);
    // One of four goes into the cells.
    if (z <= 0.0 || z > 600.0 || ((p.x + 2 * p.y + frame) & 3) != 0) return;
    float3 at = ray_of(uv) * z, n = unfolded(g.x);
    Cell c = cell_of(at, n, length(at), 0);
    uint worst = 0, oldest = 0;
    for (uint i = 0; i < LOOKS; ++i) {
        uint where = 16 * ((c.at + i) & (CELLS - 1));
        uint4 e = cells.Load4(where);
        if (e.x == c.sum || e.x == 0) {
            // (Nobody saw it for some seconds: what it had is not to be blended with what is there now.)
            uint often = e.x == 0 || frame - e.z > 240 ? 0 : min(e.w, 31u);
            cells.Store4(where, uint4(c.sum, pack(often == 0 ? l : lerp(unpack(e.y), l, 1.0 / float(often + 1))), frame, often + 1));
            return;
        }
        uint old = frame - e.z;
        if (old >= oldest) { oldest = old; worst = where; }
    }
    // (All of its places are taken: the one longest unseen goes, once nobody saw it for some seconds.)
    if (oldest > 240) cells.Store4(worst, uint4(c.sum, pack(l), frame, 1));
}
