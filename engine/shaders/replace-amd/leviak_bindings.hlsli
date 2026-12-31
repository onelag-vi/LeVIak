// How a program written for bindings of its own reads them here: through the lists of t252 (view tables),
// with the raw views' shifts of t253 (README.md, "Descriptors"). `table` is the user dword of a table.
#ifndef LEVIAK_BINDINGS_INCLUDED
#define LEVIAK_BINDINGS_INCLUDED
#include "view_heap_layout.hlsli"

ByteAddressBuffer lv_tables : register(t252, space1);
ByteAddressBuffer lv_shifts : register(t253, space1);

uint lv_word(uint table, uint entry)
{
    return lv_tables.Load(((table + entry * 32u) >> 5u) << 2u);
}

uint lv_view(uint table, uint entry)
{
    return min(lv_word(table, entry), NULL_SLOT);
}

uint lv_off(uint base, uint o)
{
    uint sum = base + o;
    return min(select(sum < base, o, sum), 2147483584u);
}

uint lv_slot(uint word)
{
    return min(select((word >> 31u) != 0u, HEAP_VIEW_SLOT, word), NULL_SLOT);
}

uint lv_shift(uint word)
{
    return lv_shifts.Load(min(word, 2097151u) << 2u);
}

// A raw buffer view of a table.
struct LvRaw
{
    uint slot;
    uint base;
    uint Load(uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b.Load(lv_off(base, o)); }
    uint2 Load2(uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b.Load2(lv_off(base, o)); }
    uint3 Load3(uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b.Load3(lv_off(base, o)); }
    uint4 Load4(uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b.Load4(lv_off(base, o)); }
    template<typename T> T Load(uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b.Load<T>(lv_off(base, o)); }
};

LvRaw lv_raw(uint table, uint entry)
{
    uint word = lv_word(table, entry);
    LvRaw r;
    r.slot = lv_slot(word);
    r.base = select((word >> 31u) != 0u, word << 4u, lv_shift(word));
    return r;
}

// A raw buffer view of a table, written.
struct LvRWRaw
{
    uint slot;
    uint base;
    uint Load(uint o) { RWByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b.Load(lv_off(base, o)); }
    template<typename T> T Load(uint o) { RWByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b.Load<T>(lv_off(base, o)); }
    void Store(uint o, uint v) { RWByteAddressBuffer b = ResourceDescriptorHeap[slot]; b.Store(lv_off(base, o), v); }
    void Store2(uint o, uint2 v) { RWByteAddressBuffer b = ResourceDescriptorHeap[slot]; b.Store2(lv_off(base, o), v); }
    void Store3(uint o, uint3 v) { RWByteAddressBuffer b = ResourceDescriptorHeap[slot]; b.Store3(lv_off(base, o), v); }
    void Store4(uint o, uint4 v) { RWByteAddressBuffer b = ResourceDescriptorHeap[slot]; b.Store4(lv_off(base, o), v); }
    void InterlockedAdd(uint o, uint v) { RWByteAddressBuffer b = ResourceDescriptorHeap[slot]; b.InterlockedAdd(lv_off(base, o), v); }
    void InterlockedAdd(uint o, uint v, out uint was)
    {
        RWByteAddressBuffer b = ResourceDescriptorHeap[slot];
        b.InterlockedAdd(lv_off(base, o), v, was);
    }
    void InterlockedOr(uint o, uint v) { RWByteAddressBuffer b = ResourceDescriptorHeap[slot]; b.InterlockedOr(lv_off(base, o), v); }
};

LvRWRaw lv_rwraw(uint table, uint entry)
{
    uint word = lv_view(table, entry);
    LvRWRaw r;
    r.slot = word;
    r.base = lv_shift(word);
    return r;
}

// A constant view of a table: its constants lie in the heap view, or in a raw view of their own.
struct LvConstants
{
    uint slot;
    uint base;
    uint4 row(uint i) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b.Load4(base + i * 16u); }
};

LvConstants lv_constants(uint table, uint entry)
{
    uint word = lv_word(table, entry);
    LvConstants r;
    r.slot = lv_slot(word);
    r.base = select((word >> 31u) != 0u, word << 4u, 0u);
    return r;
}

struct LvRowsF { LvConstants c; uint first; float4 operator[](uint i) { return asfloat(c.row(first + i)); } };
struct LvRowsU { LvConstants c; uint first; uint4 operator[](uint i) { return c.row(first + i); } };
LvRowsF lv_rows_f(LvConstants c, uint first) { LvRowsF r; r.c = c; r.first = first; return r; }
LvRowsU lv_rows_u(LvConstants c, uint first) { LvRowsU r; r.c = c; r.first = first; return r; }
#endif
