//! What lies behind a panel of glass (the menu of F10): that part of the window's picture, copied, brought to a quarter and made soft in two passes. Only
//! while such a panel is seen. `LEVIAK_PC_GLASS=0`: no panel is of glass (`panels::f1::leviak_menu`).
use super::*;

/// Views of these: three for each [`Behind`], behind those of the lists.
const SETS: usize = 3;
pub(super) const VIEWS: u32 = 3 * SETS as u32;
const SOFT: DXGI_FORMAT = DXGI_FORMAT_R10G10B10A2_UNORM;

/// The buffer a panel is laid on, which is drawn into; the present that does it, and the last one the card is through with.
pub(super) struct Onto<'a> {
    pub(super) buffer: &'a ID3D12Resource,
    pub(super) view: D3D12_CPU_DESCRIPTOR_HANDLE,
    pub(super) size: [u32; 2],
    pub(super) until: u64,
    pub(super) done: u64,
}

pub(super) struct Behind {
    of: ([u32; 2], DXGI_FORMAT),
    /// The picture as it is, and two of a quarter of its size: across, and then down.
    sharp: ID3D12Resource,
    soft: [ID3D12Resource; 2],
    targets: ID3D12DescriptorHeap,
    until: u64,
}

const HOME: How = (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON);
const FILLED: How = (D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_DEST, D3D12_BARRIER_LAYOUT_COPY_DEST);
const READ: How = (D3D12_BARRIER_SYNC_PIXEL_SHADING, D3D12_BARRIER_ACCESS_SHADER_RESOURCE, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE);

fn quarter(size: [u32; 2]) -> [u32; 2] {
    size.map(|n| n.div_ceil(4).max(1))
}

impl Pass {
    /// Makes ready what is behind `pane`: the first of its three views. The list is as [`Self::draw`] left it, but for the pipeline and the scissors.
    ///
    /// # Safety
    /// As [`Self::lay`].
    pub(super) unsafe fn behind(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, format: DXGI_FORMAT, pane: &Pane, onto: &Onto<'_>) -> Result<u32, String> {
        let (at, size) = (pane.at, pane.size);
        if (0..2).any(|i| size[i] == 0 || at[i] + size[i] > onto.size[i]) {
            return Err(format!("glass of {size:?} at {at:?} on {:?}", onto.size));
        }
        let pipeline = self.pipeline(device, SOFT, Draws::Frost)?;
        let set = self.set(device, size, format, onto)?;
        let behind = &mut self.behind[set];
        behind.until = onto.until;
        let first = 2 * IN_THE_AIR as u32 + 3 * set as u32;
        let into = quarter(size);
        // SAFETY: an open list; the buffer is being drawn into, and is again when this ends; the textures live until the list has run (`until`), and are at
        // home before it, as every list leaves them.
        unsafe {
            barrier(list, onto.buffer, Use::Target, Use::CopiedFrom);
            turn(list, &behind.sharp, HOME, FILLED);
            let part = |of: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(of),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let room = D3D12_BOX { left: at[0], top: at[1], front: 0, right: at[0] + size[0], bottom: at[1] + size[1], back: 1 };
            list.CopyTextureRegion(&part(&behind.sharp), 0, 0, 0, &part(onto.buffer), Some(&room));
            barrier(list, onto.buffer, Use::CopiedFrom, Use::Target);
            turn(list, &behind.sharp, FILLED, READ);
            list.SetPipelineState(&pipeline);
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: into[0] as f32, Height: into[1] as f32, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[RECT { right: into[0] as i32, bottom: into[1] as i32, ..Default::default() }]);
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            for (i, soft) in behind.soft.iter().enumerate() {
                turn(list, soft, HOME, Use::Target.api());
                let view = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: behind.targets.GetCPUDescriptorHandleForHeapStart().ptr + i * step };
                list.OMSetRenderTargets(1, Some(&view), false, None);
                let constants = [0, 0, into[0], into[1], 0, 0, first + i as u32, (i as f32).to_bits()];
                list.SetGraphicsRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
                list.DrawInstanced(3, 1, 0, 0);
                turn(list, soft, Use::Target.api(), READ);
            }
            list.OMSetRenderTargets(1, Some(&onto.view), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: onto.size[0] as f32, Height: onto.size[1] as f32, MaxDepth: 1.0, ..Default::default() }]);
        }
        Ok(first)
    }

    /// The panel is laid: its textures go home, for the next list.
    ///
    /// # Safety
    /// The list [`Self::behind`] was recorded into, still open.
    pub(super) unsafe fn put_back(&self, list: &ID3D12GraphicsCommandList7, first: u32) {
        let Some(behind) = self.behind.get((first as usize).saturating_sub(2 * IN_THE_AIR) / 3) else { return };
        // SAFETY: the caller's.
        unsafe { [&behind.sharp, &behind.soft[0], &behind.soft[1]].into_iter().for_each(|t| turn(list, t, READ, HOME)) };
    }

    /// Which of the sets is for a panel of that size: one that is there, or a new one in the place of one the card is through with.
    fn set(&mut self, device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT, onto: &Onto<'_>) -> Result<usize, String> {
        if let Some(i) = self.behind.iter().position(|b| b.of == (size, format)) {
            return Ok(i);
        }
        let free = if self.behind.len() < SETS { self.behind.len() } else { self.behind.iter().position(|b| b.until <= onto.done).ok_or("the card still has every picture behind glass")? };
        let small = || generate::texture(device, &generate::plain(quarter(size), SOFT, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET));
        let sharp = generate::texture(device, &generate::plain(size, format, D3D12_RESOURCE_FLAG_NONE))?;
        let soft = [small()?, small()?];
        let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 2, ..Default::default() };
        // SAFETY: a plain creation, and views of live textures in heaps with room for them; nothing the card still runs reads these.
        let targets = unsafe {
            let targets: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).map_err(err("views of what is behind glass"))?;
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            for (i, t) in soft.iter().enumerate() {
                device.CreateRenderTargetView(t, None, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: targets.GetCPUDescriptorHandleForHeapStart().ptr + i * step });
            }
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            for (i, t) in [&sharp, &soft[0], &soft[1]].into_iter().enumerate() {
                let at = self.views.GetCPUDescriptorHandleForHeapStart().ptr + (2 * IN_THE_AIR + 3 * free + i) * step;
                device.CreateShaderResourceView(t, None, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at });
            }
            targets
        };
        let made = Behind { of: (size, format), sharp, soft, targets, until: onto.until };
        if free < self.behind.len() { self.behind[free] = made } else { self.behind.push(made) }
        Ok(free)
    }
}
