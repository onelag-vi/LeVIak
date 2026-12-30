use super::*;
use leviak_gpu::{pager_vram, um};
use leviak_linux::mem::{Owner, Place};

const WINDOW: usize = 32 * GRAIN;

/// The store shown at `at`, and from where in it.
fn shown(at: usize) -> (mem::Store, u64) {
    let info = mem::query(at).expect("a window of the title's");
    match info.source {
        mem::Source::Store { store, offset } => (store, offset + (at - info.run.start) as u64),
        source => panic!("{at:#x} shows {source:?}"),
    }
}

fn write(at: usize, len: usize, seed: usize) -> Vec<u8> {
    let bytes: Vec<u8> = (0..len).map(|k| (k * 31 + (k >> 8) + seed) as u8).collect();
    // SAFETY: a live hand-out of at least `len` bytes, this test's alone.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, len) };
    bytes
}

fn map(virtuals: &[u64], physicals: &[u64]) -> Vec<u8> {
    let mut map = vec![0; 16];
    (map[0], map[1]) = (virtuals.len() as u8, physicals.len() as u8);
    for size in virtuals.iter().chain(physicals) {
        map.extend([0; 16]);
        map.extend(size.to_le_bytes());
    }
    map
}

fn windows() -> (usize, usize) {
    let inside = Place::Within { lowest: mem::SPACE.start, highest: mem::SPACE.end };
    let window = || mem::reserve(inside, WINDOW, GRAIN, Owner::Title).unwrap();
    (window(), window())
}

/// Hands a virtual and a placed chunk out and takes them back, 64 times over.
fn churn<V: Views>(mut owner: StreamPagerOwner<ProviderBacking<V>>, a: usize, b: usize) {
    assert!(owner.keep_kinds_apart(Box::new(|| Box::new(|| true))));
    assert!(owner.pager.host_mut().place_in_vram());
    pager_vram::refresh_budget(true);
    let mut used = crate::stream_pager::Unbudgeted::default();
    let sizes = (PAGE as u64, GRAIN as u64);
    let mut calls = None;
    let mut last = Vec::new();
    for round in 0..64 {
        let mut chunks = map(&[sizes.0], &[sizes.1]);
        assert!(owner.allocate(&mut used, &mut chunks, false), "round {round}");
        let at: Vec<usize> = crate::stream_pager::map_chunks(&chunks).unwrap().map(|(at, _)| at).collect();
        let (cpu, placed) = (at[0], at[1]);
        for at in [cpu, placed] {
            assert_eq!(shown(at), shown(b + (at - a)), "round {round}: one memory at both windows");
        }
        assert_eq!(um::flush_at_queue_point(), 0, "round {round}: the card's binds");
        if round != 0 {
            // SAFETY: the chunk is live, over the bytes of the last round's.
            let kept = unsafe { std::slice::from_raw_parts(placed as *const u8, GRAIN) };
            assert!(kept == last, "round {round}: a reused extent holds what its last user left");
        }
        write(cpu, PAGE, round);
        last = write(placed, GRAIN, 100 + round);
        // SAFETY: the chunk is live and written.
        let done = unsafe { pager_vram::place(placed, b + (placed - a), GRAIN) };
        assert_eq!((done.cpu, done.card, done.outside), (0, 0, GRAIN as u64), "the card reads the title's bytes");

        assert_eq!(owner.release(&mut used, &chunks).unwrap().returned, 2, "round {round}");
        let now = owner.pager.host().counts;
        assert_eq!((now.refused_pools, now.refused_shows, now.refused_hides, now.stuck), (0, 0, 0, 0));
        let before = *calls.get_or_insert(now.calls);
        assert_eq!(now.calls, before, "round {round}: kept backing asks nothing of the system");
    }
    assert_eq!(pager_vram::counts().binds, 0);
    assert_eq!(owner.pager.host().backed().0, 2 * GRAIN);
}

/// The provider's part with no card: pools of the system's memory, shown by the table alone.
#[cfg(windows)]
#[derive(Default)]
struct Sections {
    pools: Vec<mem::Store>,
    card: Range<usize>,
}

#[cfg(windows)]
impl Views for Sections {
    fn pool(&mut self, len: usize) -> Option<u32> {
        let section = std::sync::Arc::new(mem::os::Section::new(len).ok()?);
        let pages = mem::Pages { kind: mem::Kind::Ram, section, bytes: len, grain: len, offsets: vec![Some(0)], window: true };
        self.pools.push(mem::store(pages).ok()?);
        Some(self.pools.len() as u32 - 1)
    }
    fn show(&mut self, pool: u32, offset: usize, at: usize, len: usize) -> bool {
        let access = if self.card.contains(&at) { mem::Access::None } else { mem::Access::ReadWrite };
        mem::map(at, len, self.pools[pool as usize], offset as u64, access).is_ok()
    }
    fn hide(&mut self, at: usize, len: usize) -> bool {
        mem::unmap(at, len).is_ok()
    }
    fn discard(&mut self, pool: u32) {
        mem::close(self.pools[pool as usize]).unwrap();
    }
    fn let_go(&mut self, _: usize, _: usize, _: bool) {}
    fn handed_again(&mut self, _: usize, _: usize) {}
    fn bind_vram(&mut self, b: usize) -> leviak_gpu::pager_vram::Bind {
        pager_vram::bind(b)
    }
    fn unbind_vram(&mut self, _: usize) -> bool {
        false
    }
}

#[cfg(windows)]
#[test]
fn chunks_over_the_systems_own_memory_are_one_at_both_windows_and_are_handed_out_again_without_a_call() {
    let (a, b) = windows();
    let views = Sections { card: b..b + WINDOW, ..Default::default() };
    let backing = ProviderBacking::new(views, a..a + WINDOW, b..b + WINDOW, WINDOW).unwrap();
    churn(StreamPagerOwner::new(backing, a..a + WINDOW).unwrap(), a, b);
}

#[test]
#[ignore = "hardware: a card whose title memory goes through the arena"]
fn through_the_arena_chunks_stay_in_ram_shown_at_both_windows_and_are_handed_out_again_without_a_call() {
    // Windows may have put something there already: the test then starts again, as `main` does.
    #[cfg(windows)]
    leviak_linux::launch::hold(mem::SPACE).unwrap();
    let (a, b) = windows();
    assert!(um::cpu_only(a, WINDOW), "as the title asks for A");
    let owner = StreamPagerOwner::from_windows(a..a + WINDOW, b..b + WINDOW, WINDOW).unwrap();
    assert!(um::up(), "unified memory");
    um::placed_by_owner(a, WINDOW);
    um::placed_by_owner(b, WINDOW);
    um::cpu_only_gone(a, WINDOW, "the card copies placed chunks from window A");
    churn(owner, a, b);
}
