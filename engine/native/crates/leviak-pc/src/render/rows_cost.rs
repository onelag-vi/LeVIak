//! Times for people: what clears cost with and without the value they were made for, and what the rows for the title's processor cost on the graphics
//! queue and beside it (measurements, not tests of anything).
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::testgpu::{Gpu, committed};

/// What the engine draws in for 2560x1440 with FSR.
const SIZE: [u32; 2] = [1971, 1109];

fn texture(device: &ID3D12Device, format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS, clear: Option<D3D12_CLEAR_VALUE>) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: SIZE[0].into(),
        Height: SIZE[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    };
    let mut r: Option<ID3D12Resource> = None;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let device: ID3D12Device10 = device.cast().unwrap();
    let clear = clear.as_ref().map(|c| std::ptr::from_ref(c));
    // SAFETY: a plain creation; the value lives for the call.
    unsafe { device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_COMMON, clear, None, None, &mut r) }.unwrap();
    r.unwrap()
}

type Way = (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, D3D12_BARRIER_LAYOUT);
const HOME: Way = (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON);
const TARGET: Way = (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET);
const DEPTH: Way = (D3D12_BARRIER_SYNC_DEPTH_STENCIL, D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE, D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE);

fn turn(list: &ID3D12GraphicsCommandList7, t: &ID3D12Resource, from: Way, to: Way) {
    let b = D3D12_TEXTURE_BARRIER {
        SyncBefore: from.0,
        SyncAfter: to.0,
        AccessBefore: from.1,
        AccessAfter: to.1,
        LayoutBefore: from.2,
        LayoutAfter: to.2,
        // SAFETY: lent for the call.
        pResource: unsafe { std::mem::transmute_copy(t) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    };
    let g = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &b } };
    // SAFETY: the descriptions live for the call.
    unsafe { list.Barrier(&[g]) };
}

/// Microseconds of the card's for what `f` records, the least of seven.
fn timed(gpu: &Gpu, f: &dyn Fn(&ID3D12GraphicsCommandList7)) -> f64 {
    let mut queries: Option<ID3D12QueryHeap> = None;
    let what = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 };
    // SAFETY: plain creations and lists of our own, run to their end.
    unsafe {
        gpu.device.CreateQueryHeap(&what, &mut queries).unwrap();
        let (queries, times) = (queries.unwrap(), committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE));
        let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
        let mut least = f64::MAX;
        for _ in 0..7 {
            gpu.run(|l| {
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                f(l);
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
            });
            let t: Vec<u64> = gpu.read_buffer(&times, 0, 16).chunks(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
            least = least.min((t[1] - t[0]) as f64 / rate * 1e6);
        }
        least
    }
}

#[test]
#[ignore = "a measurement"]
fn what_clears_cost() {
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    const EACH: u32 = 50;
    let heap = |kind| -> ID3D12DescriptorHeap {
        // SAFETY: a plain creation.
        unsafe { d.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 1, ..Default::default() }) }.unwrap()
    };
    let (rtv, dsv) = (heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV), heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV));
    // SAFETY: descriptors of live heaps.
    let (rtv_at, dsv_at) = unsafe { (rtv.GetCPUDescriptorHandleForHeapStart(), dsv.GetCPUDescriptorHandleForHeapStart()) };
    for format in [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16_FLOAT] {
        for color in [[0f32; 4], [0.0, 0.0, 0.0, 1.0], [0.3, 0.4, 0.5, 0.6]] {
            for (how, flags) in [("target", D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET), ("target that shaders write", D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)] {
                let us = [false, true].map(|told| {
                    let value = D3D12_CLEAR_VALUE { Format: format, Anonymous: D3D12_CLEAR_VALUE_0 { Color: color } };
                    let t = texture(d, format, flags, told.then_some(value));
                    // SAFETY: a live texture and heap; lists run to their end.
                    unsafe {
                        d.CreateRenderTargetView(&t, None, rtv_at);
                        timed(&gpu, &|l| {
                            for _ in 0..EACH {
                                turn(l, &t, HOME, TARGET);
                                l.ClearRenderTargetView(rtv_at, &color, None);
                                turn(l, &t, TARGET, HOME);
                            }
                        }) / f64::from(EACH)
                    }
                });
                println!("format {:3} {color:?} {how}: {:.2} us without the value, {:.2} with it", format.0, us[0], us[1]);
            }
        }
    }
    for (format, view) in [(DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_D32_FLOAT), (DXGI_FORMAT_R32G8X24_TYPELESS, DXGI_FORMAT_D32_FLOAT_S8X24_UINT), (DXGI_FORMAT_R16_TYPELESS, DXGI_FORMAT_D16_UNORM)] {
        for depth in [0f32, 1.0, 0.5] {
            let us = [false, true].map(|told| {
                let value = D3D12_CLEAR_VALUE { Format: view, Anonymous: D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: depth, Stencil: 0 } } };
                let t = texture(d, format, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, told.then_some(value));
                let of = D3D12_DEPTH_STENCIL_VIEW_DESC { Format: view, ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D, ..Default::default() };
                // SAFETY: as above.
                unsafe {
                    d.CreateDepthStencilView(&t, Some(&of), dsv_at);
                    timed(&gpu, &|l| {
                        for _ in 0..EACH {
                            turn(l, &t, HOME, DEPTH);
                            l.ClearDepthStencilView(dsv_at, D3D12_CLEAR_FLAG_DEPTH, depth, 0, None);
                            turn(l, &t, DEPTH, HOME);
                        }
                    }) / f64::from(EACH)
                }
            });
            println!("depth {:3} {depth}: {:.2} us without the value, {:.2} with it", view.0, us[0], us[1]);
        }
    }
}

#[test]
#[ignore = "a measurement"]
fn what_rows_for_the_processor_cost() {
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    let pitch = (SIZE[0] * 4).next_multiple_of(256);
    let bytes = u64::from(pitch) * u64::from(SIZE[1]);
    let t = texture(d, DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, None);
    let here = committed(d, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
    let there = committed(d, D3D12_HEAP_TYPE_READBACK, bytes, D3D12_RESOURCE_FLAG_NONE);
    let rows = |to: &ID3D12Resource| timed(&gpu, &|l| Gpu::records_rows(l, &t, to, DXGI_FORMAT_R8G8B8A8_UNORM, SIZE, pitch, false));
    println!("{:.1} MiB of rows: {:.0} us into the PC's memory, {:.0} us into the card's", bytes as f64 / 1048576.0, rows(&there), rows(&here));
    // SAFETY: plain creations, and a list of our own run to its end.
    unsafe {
        let queue: ID3D12CommandQueue = d.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() }).unwrap();
        let fence: ID3D12Fence = d.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut least = f64::MAX;
        for n in 1..8 {
            let a: ID3D12CommandAllocator = d.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
            let l: ID3D12GraphicsCommandList = d.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &a, None).unwrap();
            l.CopyBufferRegion(&there, 0, &here, 0, bytes);
            l.Close().unwrap();
            let began = std::time::Instant::now();
            queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
            queue.Signal(&fence, n).unwrap();
            fence.SetEventOnCompletion(n, Default::default()).unwrap();
            least = least.min(began.elapsed().as_secs_f64() * 1e6);
        }
        println!("the copy queue takes them there in {least:.0} us, all told");
    }
}
