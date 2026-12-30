// Reads through a view that may differ between lanes, for RX 7000 cards: the lanes with one view together, one view after the other. The place in
// the heap is one for all of them (WaveReadLaneFirst) and bounded behind that, so whatever the first lane's register holds, nothing outside the heap
// is opened. (NonUniformResourceIndex leaves both to the driver, whose own turns lost these cards: `crates/leviak-pack/build.rs`, `in_turns`.)
#include "view_heap_layout.hlsli"

uint turns_word(uint slot, uint at)
{
    uint got = 0u;
    for (;;)
    {
        uint one = WaveReadLaneFirst(slot);
        if (one == slot)
        {
            ByteAddressBuffer view = ResourceDescriptorHeap[min(one, NULL_SLOT)];
            got = view.Load(at);
            break;
        }
    }
    return got;
}

float4 turns_texel(uint slot, uint at)
{
    float4 got = 0.0f;
    for (;;)
    {
        uint one = WaveReadLaneFirst(slot);
        if (one == slot)
        {
            Buffer<float4> view = ResourceDescriptorHeap[min(one, NULL_SLOT)];
            got = view.Load(at);
            break;
        }
    }
    return got;
}

float4 turns_sample(uint slot, SamplerState samp, float2 at, float level)
{
    float4 got = 0.0f;
    for (;;)
    {
        uint one = WaveReadLaneFirst(slot);
        if (one == slot)
        {
            Texture2D<float4> view = ResourceDescriptorHeap[min(one, NULL_SLOT)];
            got = view.SampleLevel(samp, at, level);
            break;
        }
    }
    return got;
}
