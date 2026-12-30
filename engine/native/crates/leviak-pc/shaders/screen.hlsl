// What the window shows (src/render/screen.rs): the engine's picture, and its interface over it.
//
//   dxc -T vs_6_6 -E corner -Fo screen_corner.dxil screen.hlsl
//   dxc -T ps_6_6 -E texel -Fo screen_texel.dxil screen.hlsl
//   dxc -T ps_6_6 -E pane -Fo screen_pane.dxil screen.hlsl
//   dxc -T ps_6_6 -E frost -Fo screen_frost.dxil screen.hlsl
//   dxc -T ps_6_6 -E glass -Fo screen_glass.dxil screen.hlsl
//
// The interface has a size of its own, and its colours are multiplied by how much they cover. On a screen in HDR the engine makes its picture for
// that (PQ, BT.2020), but not its interface: that is brought there, its white as bright as `white` says (nits).
cbuffer C : register(b0) {
    uint under, over, what;
    float white;
    float2 size;
    // What the light of the picture is multiplied by; 1: it stays as it is.
    float times;
    // How the interface lies on the picture (`Wanted::places` in src/render/laid.rs): how much of its width it takes, in the middle; how large the
    // radar is, 0: it stays where it is; where the radar's left end is.
    float fit, radar, edge;
    // Where the picture begins on the buffer (src/render/canvas.rs); `size` is how large it is there, and black is around it.
    float2 origin;
    // How many of the picture's texels go into a pixel, across and down.
    float by;
    // How much of the height is black, from above and from below, beside the interface.
    float beside;
    // How much lighter its dark parts get, on an ordinary screen (from Darner's planes.rs, GPL-3.0-or-later).
    float lift;
    // What the colours of the interface are multiplied by (src/render/oled.rs).
    float less;
    // What its red, green and blue are multiplied by besides, for how warm it is (`Wanted::tint`); 1 each: they stay as they are.
    float3 tint;
    // How wide the radar's corner is, of its usual share: a wide interface has it as many pixels wide.
    float narrow;
    // By how many pixels the interface lies beside its place (src/render/oled.rs).
    float2 nudge;
    // For a picture that was made for a screen in HDR and is shown on an ordinary one: how bright white is in it (nits); `top` times that is the brightest.
    float own_white, top;
};
SamplerState stretch : register(s0);

static const uint COVERED = 1, UNDER_IS_PLAIN = 2, OVER_IS_PLAIN = 4, UNDER_IS_BRIGHT = 8;

float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float2(i & 1, i >> 1) * 4.0 - 1.0, 0.0, 1.0);
}

float3 pq(float3 nits) {
    float3 p = pow(saturate(nits / 10000.0), 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}

float3 nits_of(float3 c) {
    float3 p = pow(saturate(c), 1.0 / 78.84375);
    return 10000.0 * pow(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p), 1.0 / 0.1593017578125);
}

float4 brought(float4 c, float white) {
    float covers = saturate(c.a);
    float3 l = pow(saturate(c.rgb / max(covers, 1e-4)), 2.2);
    float3 wide = float3(
        dot(l, float3(0.6274039, 0.3292830, 0.0433131)),
        dot(l, float3(0.0690973, 0.9195404, 0.0113623)),
        dot(l, float3(0.0163914, 0.0880133, 0.8955953)));
    return float4(pq(wide * white) * covers, covers);
}

// The other way: a colour for a screen in HDR as an ordinary one shows it. All above half of white moves closer together, so that sky and water by day
// are not one white; the three colours go together (as `dimmed` in src/render/screen.rs).
float3 brought_down(float3 c) {
    float3 wide = nits_of(c) / max(own_white, 1.0);
    float3 l = float3(
        dot(wide, float3(1.6604910, -0.5876411, -0.0728499)),
        dot(wide, float3(-0.1245505, 1.1328999, -0.0083494)),
        dot(wide, float3(-0.0181508, -0.1005789, 1.1187297)));
    float bright = max(l.r, max(l.g, l.b));
    if (bright > 0.5 && top > 1.0)
        l *= pow(bright / 0.5, log(2.0) / log(top / 0.5) - 1.0);
    return pow(saturate(l), 1.0 / 2.2);
}

// The radar and what belongs to it lie in this corner of the interface: left of the one, below the other.
// It is widest in a car: a player's picture has its map end at 0.233, and the signs on its frame at 0.242 and from 0.752 down.
static const float2 CORNER = float2(0.25, 0.74);

bool in_corner(float2 p) {
    return p.x >= 0.0 && p.x < CORNER.x * narrow && p.y > CORNER.y;
}

// The interface at a place of the picture (0 to 1).
float4 interface_at(Texture2D<float4> laid, float2 p) {
    float2 own = p;
    if (fit != 1.0)
        own.x = (p.x - (1.0 - fit) * 0.5) / fit;
    float4 c = own.x < 0.0 || own.x > 1.0 ? 0.0 : laid.SampleLevel(stretch, own, 0.0);
    if (radar > 0.0) {
        if (in_corner(own))
            c = 0.0;
        float2 by = 1.0 / float2(fit * radar, radar);
        float2 from = float2((p.x - edge) * by.x, 1.0 - (1.0 - p.y) * by.y);
        if (in_corner(from)) {
            // (Smaller than it was drawn: a texel for each quarter of the pixel.)
            float2 q = 0.25 * by / size;
            float4 r = laid.SampleLevel(stretch, from + q, 0.0) + laid.SampleLevel(stretch, from - q, 0.0)
                + laid.SampleLevel(stretch, from + float2(q.x, -q.y), 0.0) + laid.SampleLevel(stretch, from + float2(-q.x, q.y), 0.0);
            r *= 0.25;
            c = r + c * (1.0 - r.a);
        }
    }
    return c;
}

// What is on the picture under a pixel that takes several of its texels: their mean, each as much as is under the pixel, as light.
float3 mean(Texture2D<float4> picture, float2 p, bool bright) {
    float2 first = (p - 0.5) * by, last = first + by;
    float2 most = size * by - 1.0;
    float3 sum = 0.0;
    float parts = 0.0;
    for (float y = floor(first.y); y < last.y; y++) {
        for (float x = floor(first.x); x < last.x; x++) {
            float2 t = float2(x, y);
            float2 there = min(last, t + 1.0) - max(first, t);
            float part = max(there.x, 0.0) * max(there.y, 0.0);
            float3 c = picture.Load(int3(clamp(t, 0.0, most), 0)).rgb;
            sum += part * (bright ? nits_of(c) : pow(max(c, 0.0), 2.2));
            parts += part;
        }
    }
    sum /= max(parts, 1e-6);
    return bright ? pq(sum) : pow(sum, 1.0 / 2.2);
}

float4 texel(float4 pixel : SV_Position) : SV_Target {
    float2 at = pixel.xy - origin;
    if (any(at < 0.0) || any(at >= size))
        return float4(0.0, 0.0, 0.0, 1.0);
    Texture2D<float4> picture = ResourceDescriptorHeap[under];
    float4 c = float4(by == 1.0 ? picture.Load(int3(at, 0)).rgb : mean(picture, at, (what & UNDER_IS_BRIGHT) || (white > 0.0 && !(what & UNDER_IS_PLAIN))), 1.0);
    if (what & UNDER_IS_PLAIN)
        c = brought(c, white);
    if (what & UNDER_IS_BRIGHT)
        c.rgb = brought_down(c.rgb);
    float3 more = times * tint;
    if (any(more != 1.0))
        c.rgb = white > 0.0 ? pq(nits_of(c.rgb) * more) : pow(saturate(pow(max(c.rgb, 0.0), 2.2) * more), 1.0 / 2.2);
    if (lift > 0.0 && !(white > 0.0)) {
        float dark = saturate(1.0 - 2.0 * max(c.r, max(c.g, c.b)));
        c.rgb += lift * dark * dark;
    }
    if (what & COVERED) {
        Texture2D<float4> laid = ResourceDescriptorHeap[over];
        // (Two pixels of the black are under the interface's edge.)
        if (abs(at.x / size.x - 0.5) * 2.0 > fit - 4.0 / size.x && min(at.y, size.y - at.y) < beside * size.y)
            c.rgb = 0.0;
        float4 i = interface_at(laid, (at - nudge) / size);
        i.rgb *= less;
        if (what & OVER_IS_PLAIN)
            i = brought(i, white);
        c.rgb = c.rgb * (1.0 - i.a) + i.rgb;
    }
    return float4(c.rgb, 1.0);
}

// A panel of ours over it, texel for texel: from where it begins on, row by row, blue in the lowest byte.
//
// This runs for pixels beside the panel as well: they are drawn four at a time, and at its edge some of the four lie outside. Nobody sees what
// comes of them, but they read too, and the card does not know how long the buffer is.
cbuffer P : register(b0) {
    uint2 begins, extent;
    float nits;
    // What its colours are multiplied by.
    float paler;
    // For a panel of glass: the first of the views of what lies behind it (the picture as it is, half way, frosted), and how large its cut corners are.
    // For `frost`: the view it reads, and 0 for the way across, 1 for the way down.
    uint behind;
    float cut;
};
ByteAddressBuffer sheet : register(t0);

// How much of a panel of glass is its own at the least (`GLASS` in src/panels/leviak/view.rs): less than that is the rim of its cut corners.
static const float GLASS = 0.62;

// What a panel of glass is where there is no frosted picture (`behind` is none): nearly closed.
float4 closed(float4 t) {
    return float4(t.rgb, max(t.a, 0.96 * saturate(t.a / GLASS)));
}

float4 pane(float4 at : SV_Position) : SV_Target {
    uint2 p = min(uint2(at.xy) - begins, extent - 1);
    uint c = sheet.Load(4 * (p.y * extent.x + p.x));
    float4 t = float4(c >> 16 & 255, c >> 8 & 255, c & 255, c >> 24) / 255.0;
    // (One of glass, and the picture behind it could not be had.)
    if (cut > 0.0)
        t = closed(t);
    t.rgb *= paler;
    return nits > 0.0 ? brought(t, nits) : t;
}

// The picture behind a panel, a quarter as large and soft: across and to that size first, then down. (As many pixels as `extent` says.)
float4 frost(float4 at : SV_Position) : SV_Target {
    Texture2D<float4> from = ResourceDescriptorHeap[behind];
    bool down = cut > 0.0;
    float2 pixel = 1.0 / float2(extent), p = at.xy * pixel;
    float3 sum = 0.0;
    float parts = 0.0;
    for (int i = -8; i <= 8; i++) {
        float part = exp(-0.5 * i * i / 14.0);
        if (down) {
            sum += part * from.SampleLevel(stretch, p + float2(0.0, i * pixel.y), 0.0).rgb;
        } else {
            // (Four rows of the picture go into one.)
            float x = p.x + i * pixel.x;
            sum += 0.5 * part * (from.SampleLevel(stretch, float2(x, p.y - 0.25 * pixel.y), 0.0).rgb + from.SampleLevel(stretch, float2(x, p.y + 0.25 * pixel.y), 0.0).rgb);
        }
        parts += part;
    }
    return float4(sum / parts, 1.0);
}

// A colour of the window as an ordinary screen has it, white as one.
float3 plainly(float3 c) {
    if (!(nits > 0.0))
        return saturate(c);
    float3 wide = nits_of(c) / nits;
    float3 l = float3(
        dot(wide, float3(1.6604910, -0.5876411, -0.0728499)),
        dot(wide, float3(-0.1245505, 1.1328999, -0.0083494)),
        dot(wide, float3(-0.0181508, -0.1005789, 1.1187297)));
    return pow(saturate(l), 1.0 / 2.2);
}

float4 glass(float4 at : SV_Position) : SV_Target {
    int2 i = clamp(int2(at.xy) - int2(begins), 0, int2(extent) - 1);
    uint c = sheet.Load(4 * (i.y * extent.x + i.x));
    float4 t = float4(c >> 16 & 255, c >> 8 & 255, c & 255, c >> 24) / 255.0;
    float2 size = float2(extent), p = float2(i) + 0.5;
    // How far it is to the edge, and which way that is.
    float2 far = min(p, size - p);
    float2 way = far.x < far.y ? float2(p.x < far.x + 0.5 ? -1.0 : 1.0, 0.0) : float2(0.0, p.y < far.y + 0.5 ? -1.0 : 1.0);
    float off = min(far.x, far.y);
    float upper = (size.x - p.x + p.y - cut) * 0.7071, lower = (p.x + size.y - p.y - cut) * 0.7071;
    if (upper < off) { off = upper; way = float2(0.7071, -0.7071); }
    if (lower < off) { off = lower; way = float2(-0.7071, 0.7071); }
    // Glass is round at its edge: what is seen there lies further out, and light gathers in it.
    float bend = saturate(1.0 - off / (1.1 * max(cut, 1.0)));
    bend *= bend;
    Texture2D<float4> sharp = ResourceDescriptorHeap[behind];
    Texture2D<float4> soft = ResourceDescriptorHeap[behind + 2];
    float2 from = (p - way * bend * 1.6 * cut) / size;
    float3 seen = plainly(lerp(soft.SampleLevel(stretch, from, 0.0).rgb, sharp.SampleLevel(stretch, from, 0.0).rgb, 0.35 * bend));
    // Its colours a little stronger, and never so bright that words on it cannot be read.
    float grey = dot(seen, float3(0.2126, 0.7152, 0.0722));
    seen = max(lerp(grey.xxx, seen, 1.3), 0.0);
    float most = max(seen.r, max(seen.g, seen.b));
    seen *= 0.42 * (1.0 - exp(-most / 0.42)) / max(most, 1e-3);
    seen += 0.10 * bend * (0.4 + 0.6 * saturate(1.0 - p.y / size.y));
    float whole = saturate(t.a / GLASS);
    float4 all = float4((t.rgb + seen * max(whole - t.a, 0.0)) * paler, whole);
    return nits > 0.0 ? brought(all, nits) : all;
}
