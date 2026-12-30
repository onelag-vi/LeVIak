//! The controller's four-channel USB sound card.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use leviak_linux::input::audio::{Backend, Player, usb_card};

use super::*;

pub(super) const AVAILABLE: bool = true;

fn primary_card() -> Option<u32> {
    let pad = crate::sony_pad::primary(false)?;
    usb_card(std::path::Path::new("/sys"), &pad)
}

pub(super) fn play() {
    let backend = match Backend::load() {
        Ok(backend) => backend,
        Err(error) => {
            tracing::warn!(%error, "haptics: could not load the audio backend");
            return;
        }
    };
    let mut previous = String::new();
    loop {
        match connect(&backend) {
            Ok((card, mut player)) => {
                previous.clear();
                let result = play_on(card, &mut player);
                crate::pad_speaker::set_output_active(false);
                PLAYING.store(false, Ordering::Release);
                for ring in [lock(), lock_speaker()]
                    .iter_mut()
                    .filter_map(|ring| ring.as_mut())
                {
                    ring.clear();
                }
                tracing::info!(?result, card, "haptics: controller audio stopped");
            }
            Err(error) => {
                let why = error.to_string();
                if previous != why {
                    tracing::info!(%why, "haptics: waiting for controller audio");
                    previous = why;
                }
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn connect(backend: &Backend) -> std::io::Result<(u32, Player<'_>)> {
    let card =
        primary_card().ok_or_else(|| std::io::Error::other("no wired DualSense audio card"))?;
    let player = Player::open(backend, card, RATE)?.ok_or_else(|| {
        std::io::Error::other("no four-channel sink for the DualSense audio card")
    })?;
    Ok((card, player))
}

fn play_on(card: u32, player: &mut Player<'_>) -> std::io::Result<()> {
    let (mut haptic, mut speaker) = ([[0.0; 2]; FRAME], [[0.0; 2]; FRAME]);
    let mut buffer = [[0.0; 4]; FRAME];
    let mut next_scan = Instant::now() + Duration::from_secs(1);
    loop {
        // Drain both streams as usual so the pad never plays buffered benchmark effects later.
        let gain = haptics_gain(crate::pad_effects::benchmark_controls_player());
        let written = player.play(&mut buffer, |out| {
            let want = out.len();
            let h = drain(lock().as_mut(), &mut haptic[..want]);
            let s = drain(lock_speaker().as_mut(), &mut speaker[..want]);
            interleave(&haptic[..h], &speaker[..s], gain, out);
        })?;
        if !PLAYING.swap(true, Ordering::AcqRel) {
            let speaker = speaker_active();
            crate::pad_speaker::set_output_active(speaker);
            tracing::info!(
                card,
                speaker,
                gain,
                "haptics: playing on the four-channel USB sink"
            );
        } else {
            let want = speaker_active();
            if crate::pad_speaker::output_active() != want {
                crate::pad_speaker::set_output_active(want);
            }
        }
        if Instant::now() >= next_scan {
            if primary_card() != Some(card) {
                return Ok(());
            }
            next_scan = Instant::now() + Duration::from_secs(1);
        }
        if written == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
