//! The title's window on Windows, as it is seen on the screen.

use std::ptr;
use std::time::{Duration, Instant};

use leviak_win32::window::{self, NativeWindow};

use super::*;
use crate::vk::compose::Space;
use crate::vk::harness::{Runner, SAMPLED};
use crate::vk::image::NativeImageDesc;
use crate::vk::retile::cmd_transition_image;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetDC(window: usize) -> usize;
    fn ReleaseDC(window: usize, dc: usize) -> i32;
    fn ClientToScreen(window: usize, point: *mut [i32; 2]) -> i32;
    fn SetWindowPos(window: usize, after: isize, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn ShowWindow(window: usize, how: i32) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetPixel(dc: usize, x: i32, y: i32) -> u32;
}

const COLOUR: [u8; 4] = [200, 125, 50, 255];

/// What the screen shows at the middle of the window.
fn seen(window: usize) -> [u8; 3] {
    let (width, height) = window::client_size().unwrap();
    let mut at = [width as i32 / 2, height as i32 / 2];
    // SAFETY: a valid point, and the screen's own context, given back.
    let pixel = unsafe {
        ClientToScreen(window, &mut at);
        let dc = GetDC(0);
        let pixel = GetPixel(dc, at[0], at[1]);
        ReleaseDC(0, dc);
        pixel
    };
    let [r, g, b, _] = pixel.to_le_bytes();
    [r, g, b]
}

/// Opens the title's window as a title does.
fn open(width: i32, height: i32) -> usize {
    let jump = [[0x48, 0xFF, 0x25, 1, 0, 0, 0, 0], (window::DefWindowProcA as *const () as usize).to_le_bytes()];
    let name = c"TestTitle";
    let class = window::WNDCLASSEXA {
        cbSize: size_of::<window::WNDCLASSEXA>() as u32,
        style: 0,
        lpfnWndProc: jump.as_ptr() as usize,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: 0,
        hIcon: 0,
        hCursor: 0,
        hbrBackground: 0,
        lpszMenuName: ptr::null(),
        lpszClassName: name.as_ptr(),
        hIconSm: 0,
    };
    // SAFETY: a title's class, whose procedure jumps to `DefWindowProcA`, and its window.
    let title = unsafe {
        assert_ne!(window::RegisterClassExA(&class), 0);
        window::CreateWindowExA(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, width, height, 0, 0, 0, ptr::null())
    };
    assert_ne!(title, 0);
    window::ShowWindow(title, 5);
    let NativeWindow::Win32 { window, .. } = window::title_window().unwrap();
    window as usize
}

#[test]
#[ignore = "shows a window on the screen"]
fn the_picture_is_on_the_screen_whatever_is_done_to_the_window() {
    const MINIMIZE: i32 = 6;
    const RESTORE: i32 = 9;
    /// `SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE`.
    const ONLY_SIZE: u32 = 0x16;
    /// Over the other windows, so that the screen shows this one.
    const TOPMOST: isize = -1;
    let ctx = VkContext::global().unwrap();
    let runner = Runner::new(ctx).unwrap();
    let image = runner.texture(NativeImageDesc::tex2d(28, 1, 1, 1), &COLOUR).unwrap();
    ctx.submit_one_shot(ctx.graphics_queue(), |cmd| {
        cmd_transition_image(
            ctx,
            cmd,
            image.image,
            VK_IMAGE_ASPECT_COLOR_BIT,
            SAMPLED,
            VK_IMAGE_LAYOUT_GENERAL,
            VK_PIPELINE_STAGE_2_ALL_GRAPHICS_BIT,
            VK_ACCESS_2_SHADER_SAMPLED_READ_BIT,
            VK_PIPELINE_STAGE_2_FRAGMENT_SHADER_BIT,
            VK_ACCESS_2_SHADER_SAMPLED_READ_BIT,
        );
        Ok(())
    })
    .unwrap();
    let planes = [Plane { image: &image, space: Space::Srgb, source: None, placement: None, key: None }];
    let begun = Instant::now();
    let hwnd = open(960, 540);
    // SAFETY: the window just made.
    unsafe { SetWindowPos(hwnd, TOPMOST, 0, 0, 0, 0, 0x13) };
    let (width, height) = window::client_size().unwrap();
    let native = window::title_window().unwrap();
    let mut presenter = SwapchainPresenter::new(ctx, native, width, height, Output::Sdr).unwrap();
    println!("{} of {:?} after {:?}", presenter.present_mode(), presenter.surface_modes(), begun.elapsed());

    let mut frame = 0;
    let mut present = |presenter: &mut SwapchainPresenter| {
        frame += 1;
        let (width, height) = window::client_size().unwrap();
        presenter.resize(width, height);
        presenter.present(&planes, frame).unwrap()
    };
    let mut shows = |presenter: &mut SwapchainPresenter, what: &str, size: &dyn Fn((u32, u32)) -> bool| {
        let begun = Instant::now();
        let end = begun + Duration::from_secs(5);
        loop {
            let shown = present(presenter);
            let extent = (presenter.extent().width, presenter.extent().height);
            let seen = seen(hwnd);
            let right = seen.iter().zip(COLOUR).all(|(&seen, want)| seen.abs_diff(want) <= 12);
            if shown && right && size(extent) && window::client_size() == Some(extent) {
                println!("{what}: {extent:?} after {:?}", begun.elapsed());
                break;
            }
            assert!(Instant::now() < end, "{what}: shown {shown}, {extent:?}, {seen:?}");
            std::thread::sleep(Duration::from_millis(4));
        }
    };
    shows(&mut presenter, "first", &|size| size == (960, 540));
    window::set_fullscreen(true);
    let screen = window::screen_size().unwrap();
    shows(&mut presenter, "whole screen", &|size| size == screen);
    window::set_fullscreen(false);
    shows(&mut presenter, "window again", &|size| size == (960, 540));
    // SAFETY: as above.
    unsafe { SetWindowPos(hwnd, 0, 0, 0, 700, 500, ONLY_SIZE) };
    shows(&mut presenter, "another size", &|(width, _)| width < 700);
    set_live_vsync(Some(true));
    shows(&mut presenter, "vsync", &|_| true);
    set_live_vsync(Some(false));
    shows(&mut presenter, "no vsync", &|_| true);
    // SAFETY: as above.
    unsafe { ShowWindow(hwnd, MINIMIZE) };
    let minimized = Instant::now();
    for _ in 0..30 {
        presenter.needs_recreate = true;
        presenter.present(&planes, 0).unwrap();
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(minimized.elapsed() < Duration::from_secs(3), "a minimized window holds no frame back");
    // SAFETY: as above.
    unsafe { ShowWindow(hwnd, RESTORE) };
    shows(&mut presenter, "restored", &|(width, _)| width < 700);
}
