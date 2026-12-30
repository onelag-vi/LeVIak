use anyhow::Result;
use leviak_linux::input::Controllers;

/// What the title would be given: the pads XInput has.
pub fn run() -> Result<()> {
    let pads = Controllers::default().connected(true);
    if pads.is_empty() {
        println!("no pads: Windows has no XInput one, and no other kind is read here");
    }
    for (number, _) in &pads {
        println!("XInput pad {}", number + 1);
        println!("  rumble:  yes");
    }
    Ok(())
}
