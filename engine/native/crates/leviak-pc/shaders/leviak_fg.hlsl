// Bogdy FG: pictures between two of the engine's, at any part `t` of the way from the one before to this one. Written for VIctory Bogdy (GPL-3.0-or-later).
// A movement goes from a place of this picture to where it was in the one before, in pixels of the picture. The grid is half the picture's width and height.
// Once a frame:   light, shrink (what is compared), prepare (movement and distance), coarse, fine (movements found by blocks), choose (which of them fits).
// Once a picture: clear, scatter (every place goes to where it is at `t`, the nearest wins), resolve (holes, who sees it), picture.
// Compiled: shaders/leviak_fg.sh (dxc -T cs_6_0 -E <entry> -Fo leviak_fg_<entry>.dxil leviak_fg.hlsl)
cbuffer Frame : register(b0) {
    row_major float4x4 to_earlier;
    // What was drawn, the part of the movements' texture that is used, and what makes pixels of that of a movement.
    uint2 render, vectors_size;
    float2 scale;
    uint2 shown, grid;
    // One by the distance is (depth + z.x) / z.y.
    float2 z;
    float t;
    // PIECES below; HDR: the picture has numbers above one.
    uint pieces;
    row_major float4x4 from_earlier;
};
#define FLOW 1u
#define OCCLUSION 2u
#define FILL 4u
#define STILL 8u
#define SHARP 16u
#define CUTS 32u
#define LINEAR 256u

SamplerState smooth : register(s0);

static const float FITS = 0.012;
// A movement that was looked for has to fit so much better than the engine's.
#ifndef CLEARLY
#define CLEARLY 0.2
#endif

float luma(float3 c) {
    c = max(c, 0);
    if (pieces & LINEAR)
        c = sqrt(c / (1 + c));
    return dot(c, float3(0.25, 0.5, 0.25));
}

bool inside(float2 uv) {
    return all(uv >= 0) && all(uv <= 1);
}

// ---- light: the picture at half its size, as light alone ------------------------------------------------------------------------------------
Texture2D<float4> light_picture : register(t0);
RWTexture2D<float> light_out : register(u0);
RWTexture2D<uint> light_counts : register(u1);

[numthreads(8, 8, 1)]
void light(uint3 id : SV_DispatchThreadID) {
    if (all(id.xy < uint2(4, 1)))
        light_counts[id.xy] = 0;
    if (any(id.xy >= grid))
        return;
    light_out[id.xy] = luma(light_picture.SampleLevel(smooth, (float2(id.xy) * 2 + 1) / float2(shown), 0).rgb);
}

// ---- shrink: a quarter of that --------------------------------------------------------------------------------------------------------------
Texture2D<float> shrink_in : register(t0);
RWTexture2D<float> shrink_out : register(u0);

[numthreads(8, 8, 1)]
void shrink(uint3 id : SV_DispatchThreadID) {
    uint2 size = (grid + 3) / 4;
    if (any(id.xy >= size))
        return;
    float2 at = float2(id.xy) * 4 + 2;
    float all_of = 0;
    for (uint i = 0; i < 4; i++)
        all_of += shrink_in.SampleLevel(smooth, (at + float2(i & 1 ? 1 : -1, i & 2 ? 1 : -1)) / float2(grid), 0);
    shrink_out[id.xy] = all_of / 4;
}

// ---- prepare: movement of the nearest around each place, one by its distance now and in the picture before (below nought: it does not stand still) ----------------------------------------
Texture2D<float> prepare_depth : register(t0);
Texture2D<float2> prepare_vectors : register(t1);
RWTexture2D<float4> prepare_out : register(u0);

// Where what stands still at `uv` was, and one by its distance then.
float3 stood(float2 uv, float near) {
    float4 was = mul(float4(uv.x * 2 - 1, 1 - uv.y * 2, near * z.y - z.x, 1), to_earlier);
    if (was.w <= 0)
        return float3(0, 0, near);
    return float3((was.xy / was.w * float2(0.5, -0.5) + 0.5 - uv) * float2(shown), max((was.z / was.w + z.x) / z.y, 0));
}

[numthreads(8, 8, 1)]
void prepare(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= grid))
        return;
    int2 centre = int2((float2(id.xy) * 2 + 1) / float2(shown) * float2(render)), last = int2(render) - 1, at = min(centre, last);
    float near = -1;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++) {
            int2 there = clamp(centre + int2(x, y), 0, last);
            float n = (prepare_depth.Load(int3(there, 0)) + z.x) / z.y;
            if (n > near) {
                near = n;
                at = there;
            }
        }
    near = max(near, 0);
    float2 uv = (float2(at) + 0.5) / float2(render);
    float2 moved = prepare_vectors.Load(int3(uv * float2(vectors_size), 0)) * scale / float2(vectors_size) * float2(shown);
    if (any(isnan(moved)) || any(isinf(moved)))
        moved = 0;
    float3 still = stood(uv, near);
    bool stands = distance(still.xy, moved) <= 1.5 + 0.06 * length(still.xy);
    prepare_out[id.xy] = float4(moved, near, stands ? still.z : -near);
}

// ---- coarse: each block of 8x8 of the grid that does not fit by the engine's movement is looked for around that and around where it is ----------------
Texture2D<float4> coarse_field : register(t0);
Texture2D<float> coarse_now : register(t1);
Texture2D<float> coarse_before : register(t2);
RWTexture2D<float4> coarse_out : register(u0);

float differs_coarse(float2 at, float2 by) {
    float2 one = 1 / float2((grid + 3) / 4);
    float sum = 0;
    for (int y = -2; y <= 1; y++)
        for (int x = -2; x <= 1; x++) {
            float2 uv = (at + float2(x, y) + 0.5) * one;
            sum += abs(coarse_now.SampleLevel(smooth, uv, 0) - coarse_before.SampleLevel(smooth, uv + by * one, 0));
        }
    return sum / 16;
}

[numthreads(8, 8, 1)]
void coarse(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= (grid + 7) / 8))
        return;
    float2 at = float2(id.xy) * 2 + 1;
    float2 engines = coarse_field.Load(int3(min(id.xy * 8 + 4, grid - 1), 0)).xy / 8;
    float best = differs_coarse(at, engines), first = best;
    float2 found = engines;
    if (first > FITS * 0.7 && (pieces & FLOW)) {
        for (uint around = 0; around < 2; around++) {
            float2 from = around ? 0 : engines;
            if (around && dot(engines, engines) < 4)
                break;
            for (int y = -4; y <= 4; y++)
                for (int x = -4; x <= 4; x++) {
                    float2 by = from + float2(x, y);
                    float d = differs_coarse(at, by) + 0.0004 * length(by - engines);
                    if (d < best) {
                        best = d;
                        found = by;
                    }
                }
        }
    }
    coarse_out[id.xy] = float4(found * 8, best, first);
}

// ---- fine: the best of those around a block and of the frame before, to a quarter of the grid's step ------------------------------------------------
Texture2D<float4> fine_field : register(t0);
Texture2D<float4> fine_coarse : register(t1);
Texture2D<float4> fine_earlier : register(t2);
Texture2D<float> fine_now : register(t3);
Texture2D<float> fine_before : register(t4);
RWTexture2D<float4> fine_out : register(u0);
RWTexture2D<uint> fine_counts : register(u1);

float differs_fine(float2 at, float2 by) {
    float2 one = 1 / float2(grid);
    float sum = 0;
    for (int y = -4; y <= 3; y++)
        for (int x = -4; x <= 3; x++) {
            float2 uv = (at + float2(x, y) + 0.5) * one;
            sum += abs(fine_now.SampleLevel(smooth, uv, 0) - fine_before.SampleLevel(smooth, uv + by * one, 0));
        }
    return sum / 64;
}

[numthreads(8, 8, 1)]
void fine(uint3 id : SV_DispatchThreadID) {
    int2 blocks = int2((grid + 7) / 8);
    if (any(int2(id.xy) >= blocks))
        return;
    float2 at = float2(id.xy) * 8 + 4;
    float2 engines = fine_field.Load(int3(min(id.xy * 8 + 4, grid - 1), 0)).xy / 2;
    float first = differs_fine(at, engines), best = first;
    float2 found = engines;
    if (first > FITS && (pieces & FLOW)) {
        static const int2 AROUND[8] = { int2(0, 0), int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1), int2(0, -2), int2(0, -4), int2(0, -7) };
        for (uint i = 0; i < 9; i++) {
            float2 by = i < 8 ? fine_coarse.Load(int3(clamp(int2(id.xy) + AROUND[i], 0, blocks - 1), 0)).xy / 2 : fine_earlier.Load(int3(id.xy, 0)).xy / 2;
            float d = differs_fine(at, by) + 0.0001 * length(by - engines);
            if (d < best) {
                best = d;
                found = by;
            }
        }
        for (float step = 2; step > 0.2; step *= 0.5) {
            float2 from = found;
            for (int y = -1; y <= 1; y++)
                for (int x = -1; x <= 1; x++) {
                    if (x == 0 && y == 0)
                        continue;
                    float2 by = from + float2(x, y) * step;
                    float d = differs_fine(at, by) + 0.0001 * length(by - engines);
                    if (d < best) {
                        best = d;
                        found = by;
                    }
                }
        }
    }
    fine_out[id.xy] = float4(found * 2, best, first);
    // How many blocks have something on them, and how many of those are nowhere in the picture before.
    float mean = 0, apart = 0;
    int i;
    for (i = 0; i < 16; i++)
        mean += fine_now.Load(int3(int2(id.xy) * 8 + int2(i & 3, i >> 2) * 2 + 1, 0)) / 16;
    for (i = 0; i < 16; i++)
        apart += abs(fine_now.Load(int3(int2(id.xy) * 8 + int2(i & 3, i >> 2) * 2 + 1, 0)) - mean) / 16;
    if (apart > 0.015) {
        uint unused;
        InterlockedAdd(fine_counts[uint2(0, 0)], 1, unused);
        InterlockedAdd(fine_counts[uint2(1, 0)], best > 0.4 * apart ? 1 : 0, unused);
    }
}

// ---- choose: for each place the movement by which its surroundings fit the picture before ----------------------------------------------------------
Texture2D<float4> choose_field : register(t0);
Texture2D<float4> choose_flow : register(t1);
Texture2D<float> choose_now : register(t2);
Texture2D<float> choose_before : register(t3);
Texture2D<float> choose_earlier : register(t4);
RWTexture2D<float4> choose_out : register(u0);
RWTexture2D<float> choose_near : register(u1);

float differs(float2 at, float2 by) {
    float2 one = 1 / float2(grid);
    float sum = 0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++) {
            float2 uv = (at + float2(x, y) * 1.5 + 0.5) * one;
            sum += abs(choose_now.SampleLevel(smooth, uv, 0) - choose_before.SampleLevel(smooth, uv + by * one / 2, 0));
        }
    return sum / 9;
}

[numthreads(8, 8, 1)]
void choose(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= grid))
        return;
    float4 field = choose_field.Load(int3(id.xy, 0));
    float2 at = float2(id.xy), uv = (at + 0.5) / float2(grid), moved = field.xy, was = uv + moved / float2(shown);
    choose_near[id.xy] = field.z;
    // (What came out from behind something, or into the picture, fits nowhere: the engine knows better.)
    bool seen = inside(was) && choose_earlier.Load(int3(was * float2(grid), 0)) <= abs(field.w) * 1.1 + 1e-5;
    if (seen && (pieces & (FLOW | STILL))) {
        float first = differs(at, moved);
        if (first > FITS) {
            float best = first * CLEARLY - 0.004;
            float2 found = moved;
            if (pieces & FLOW) {
                int2 blocks = int2((grid + 7) / 8), corner = int2(floor((at - 3.5) / 8));
                for (uint i = 0; i < 4; i++) {
                    float2 by = choose_flow.Load(int3(clamp(corner + int2(i & 1, i >> 1), 0, blocks - 1), 0)).xy;
                    float d = differs(at, by);
                    if (d < best) {
                        best = d;
                        found = by;
                    }
                }
            }
            // (What lies still in the picture itself: only its own places.)
            if ((pieces & STILL) && abs(choose_now.Load(int3(id.xy, 0)) - choose_before.Load(int3(id.xy, 0))) < FITS) {
                float d = differs(at, 0);
                if (d < best) {
                    best = d;
                    found = 0;
                }
            }
            field.xy = found;
        }
    }
    choose_out[id.xy] = field;
}

// ---- clear, scatter ---------------------------------------------------------------------------------------------------------------------------------
RWTexture2D<uint> clear_out : register(u0);

[numthreads(8, 8, 1)]
void clear(uint3 id : SV_DispatchThreadID) {
    clear_out[id.xy] = 0;
}

Texture2D<float4> scatter_field : register(t0);
RWTexture2D<uint> scatter_out : register(u0);

[numthreads(8, 8, 1)]
void scatter(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= grid))
        return;
    float4 field = scatter_field.Load(int3(id.xy, 0));
    float2 to = float2(id.xy) + (1 - t) * field.xy / 2, low = floor(to), part = to - low;
    // From 65 km away to 1.5 cm, in 13 bits; how far away it came from in 9 each.
    uint near = 1 + uint(saturate((log2(max(field.z, 1.6e-5)) + 16) / 22) * 8190);
    for (uint i = 0; i < 4; i++) {
        int2 there = int2(low) + int2(i & 1, i >> 1), from = int2(id.xy) - there;
        float weight = (i & 1 ? part.x : 1 - part.x) * (i >> 1 ? part.y : 1 - part.y);
        if (weight < 0.1 || any(there < 0) || any(there >= int2(grid)) || any(abs(from) > 255))
            continue;
        InterlockedMax(scatter_out[there], near << 18 | uint(from.x + 256) << 9 | uint(from.y + 256));
    }
}

// ---- resolve: the movement at `t` of each place, and how far each of the two pictures shows it ---------------------------------------------------------
Texture2D<uint> resolve_from : register(t0);
Texture2D<float4> resolve_field : register(t1);
Texture2D<float> resolve_now : register(t2);
Texture2D<float> resolve_earlier : register(t3);
RWTexture2D<float4> resolve_out : register(u0);

bool found_at(int2 at, out float4 field) {
    field = 0;
    if (any(at < 0) || any(at >= int2(grid)))
        return false;
    uint from = resolve_from.Load(int3(at, 0));
    if (from == 0)
        return false;
    field = resolve_field.Load(int3(at + int2(from >> 9 & 511, from & 511) - 256, 0));
    return true;
}

[numthreads(8, 8, 1)]
void resolve(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= grid))
        return;
    int2 at = int2(id.xy);
    float4 field;
    bool hole = !found_at(at, field);
    if (hole) {
        // (Nothing of this picture is here at `t`: what is behind, which the one before still shows.)
        field = float4(resolve_field.Load(int3(at, 0)));
        if (pieces & FILL) {
            static const int2 WAYS[8] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1), int2(1, 1), int2(-1, 1), int2(1, -1), int2(-1, -1) };
            float farthest = 1e9;
            uint left = 255;
            for (int far = 1; far <= 64 && left; far += max(far / 2, 1))
                for (uint i = 0; i < 8; i++) {
                    float4 there;
                    if ((left & 1u << i) && found_at(at + WAYS[i] * far, there)) {
                        left &= ~(1u << i);
                        // (Of two as far away the closer one.)
                        if (there.z < farthest * 0.9) {
                            farthest = there.z;
                            field = there;
                        }
                    }
                }
        }
    }
    if (hole && (pieces & FILL) && field.w > 0) {
        // (What stands still goes by where the picture before has it: that also knows what has left the picture since.)
        float2 place = (float2(at) + 0.5) / float2(grid), moved = field.xy / float2(shown), was = 0;
        float near = field.w, there = field.z;
        for (uint i = 0; i < 8; i++) {
            was = place + t * moved;
            if (!inside(was))
                break;
            near = resolve_earlier.Load(int3(was * float2(grid), 0));
            float4 now_at = mul(float4(was.x * 2 - 1, 1 - was.y * 2, near * z.y - z.x, 1), from_earlier);
            if (now_at.w <= 0)
                break;
            there = max((now_at.z / now_at.w + z.x) / z.y, 0);
            moved = was - (now_at.xy / now_at.w * float2(0.5, -0.5) + 0.5);
        }
        if (all(abs(place + t * moved - was) * float2(shown) < 3) && near < field.w * 1.5)
            field = float4(moved * float2(shown), there, near);
    }
    float2 uv = (float2(at) + 0.5) / float2(grid), step = field.xy / float2(shown), now = uv - (1 - t) * step, before = uv + t * step;
    float sees_now = inside(now), sees_before = inside(before);
    if (pieces & OCCLUSION) {
        if (sees_now && resolve_now.Load(int3(now * float2(grid), 0)) > field.z * 1.1 + 1e-5)
            sees_now = 0;
        if (sees_before && resolve_earlier.Load(int3(before * float2(grid), 0)) > abs(field.w) * 1.1 + 1e-5)
            sees_before = 0;
    }
    resolve_out[id.xy] = float4(field.xy, sees_now, sees_before);
}

// ---- picture ------------------------------------------------------------------------------------------------------------------------------------------
Texture2D<float4> picture_now : register(t0);
Texture2D<float4> picture_before : register(t1);
Texture2D<float4> picture_field : register(t2);
Texture2D<uint> picture_counts : register(t3);
RWTexture2D<float4> picture_out : register(u0);

// Catmull-Rom of nine texels' weight by five looks.
float4 sharp(Texture2D<float4> from, float2 at) {
    float2 one = 1 / float2(shown);
    if (!(pieces & SHARP))
        return from.SampleLevel(smooth, at * one, 0);
    float2 centre = floor(at - 0.5) + 0.5, f = at - centre;
    float2 w0 = f * (-0.5 + f * (1 - 0.5 * f)), w1 = 1 + f * f * (-2.5 + 1.5 * f), w2 = f * (0.5 + f * (2 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f);
    float2 w12 = w1 + w2, p0 = (centre - 1) * one, p3 = (centre + 2) * one, p12 = (centre + w2 / w12) * one;
    float4 middle = from.SampleLevel(smooth, p12, 0);
    float4 a = from.SampleLevel(smooth, float2(p12.x, p0.y), 0), b = from.SampleLevel(smooth, float2(p0.x, p12.y), 0);
    float4 c = from.SampleLevel(smooth, float2(p3.x, p12.y), 0), d = from.SampleLevel(smooth, float2(p12.x, p3.y), 0);
    float4 weights = float4(w12.x * w0.y, w0.x * w12.y, w3.x * w12.y, w12.x * w3.y);
    float whole = w12.x * w12.y;
    float4 all_of = (middle * whole + a * weights.x + b * weights.y + c * weights.z + d * weights.w) / (whole + dot(weights, 1));
    // (No darker or brighter than what is around it: no rings.)
    return clamp(all_of, min(middle, min(min(a, b), min(c, d))), max(middle, max(max(a, b), max(c, d))));
}

[numthreads(8, 8, 1)]
void picture(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= shown))
        return;
    float2 at = float2(id.xy) + 0.5;
    float4 stays = picture_now.Load(int3(id.xy, 0));
    uint2 blocks = (grid + 7) / 8;
    uint some = picture_counts.Load(int3(0, 0, 0)), strange = picture_counts.Load(int3(1, 0, 0));
    // (Another scene: nothing of one belongs into the other.)
    if ((pieces & CUTS) && strange * 5 > some * 3 && some * 10 > blocks.x * blocks.y) {
        picture_out[id.xy] = stays;
        return;
    }
    // The grid's own, evened out with those around that go the same way.
    int2 own = int2(id.xy / 2), last = int2(grid) - 1, side = int2(id.xy & 1) * 2 - 1;
    float4 field = picture_field.Load(int3(min(own, last), 0)), sum = field * 9;
    float weight = 9;
    for (uint i = 1; i < 4; i++) {
        float4 other = picture_field.Load(int3(clamp(own + side * int2(i & 1, i >> 1), 0, last), 0));
        float w = (i == 3 ? 1 : 3) * (all(abs(other.xy - field.xy) < 1) ? 1 : 0);
        sum += other * w;
        weight += w;
    }
    field = sum / weight;
    float4 now = sharp(picture_now, at - (1 - t) * field.xy), before = sharp(picture_before, at + t * field.xy);
    float2 sees = field.zw;
    if (sees.x + sees.y < 0.01)
        sees = 1;
    float2 weights = sees * float2(t, 1 - t);
    float apart = abs(luma(now.rgb) - luma(before.rgb));
    bool both = sees.x > 0.5 && sees.y > 0.5;
    if (apart > 0.03 || !both) {
        // (Two that do not agree are laid over each other all the same: one of them alone was further from the truth, with smoke by two decibels.)
        // What lies still in the picture while all behind it goes (a mark, letters) stays, and is not taken for what is behind it.
        if ((pieces & STILL) && apart > 0.03 && dot(field.xy, field.xy) > 1) {
            float4 was = picture_before.Load(int3(id.xy, 0));
            if (all(abs(was.rgb - stays.rgb) < 0.012)) {
                picture_out[id.xy] = stays;
                return;
            }
            float2 one = 1 / float2(shown);
            bool now_is = abs(luma(picture_before.SampleLevel(smooth, (at - (1 - t) * field.xy) * one, 0).rgb) - luma(now.rgb)) < 0.012;
            bool before_is = abs(luma(picture_now.SampleLevel(smooth, (at + t * field.xy) * one, 0).rgb) - luma(before.rgb)) < 0.012;
            if (now_is != before_is && both)
                weights = now_is ? float2(0, 1) : float2(1, 0);
        }
    }
    picture_out[id.xy] = (now * weights.x + before * weights.y) / (weights.x + weights.y);
}
