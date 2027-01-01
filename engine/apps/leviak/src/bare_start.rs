//! `leviak.exe` started with nothing after its name (a double click): the game. As Darner's
//! own program does, the title's `game_scarlett_master.exe` is looked for beside the program
//! (else in `LEVIAK_GAME_DIR`, else in the folder the player chose once: [`crate::game_pick`]), and the start is `darner run <it> --execute`: the console the
//! F1 menu chose, the DLSS files in `dlss\` beside the program, as `run` takes them anyway.
//! No launcher file is needed.
//!
//! A start that fails keeps its window open until Enter is pressed when the window is the
//! program's own (a double click's), so what went wrong can be read.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use leviak_core::i18n::{format as tr_format, text as tr};

/// The title's executable.
const GAME: &str = "game_scarlett_master.exe";

/// The command line a bare start runs: `run <game> --execute`, or the text that says where
/// the game was looked for.
pub(crate) fn play_args(program: &OsString) -> Result<Vec<OsString>, String> {
    leviak_core::i18n::initialize(None);
    let (beside, named) = places();
    // (With the game beside it, or told where it is, it starts as it always did: who plays so has his saves there.)
    let known = find_game(beside.as_deref(), named.as_deref());
    if known.is_none() && goes_by_its_script(beside.as_deref(), leviak_core::folders::outside(leviak_core::folders::HOME)) {
        return Err("Abre el juego desde el launcher, o con scripts\\PLAY_AMD.ps1 (lo explica LEEME.md): asi usa tus partidas y tus ajustes.\n\
             Start the game from the launcher, or with scripts\\PLAY_AMD.ps1: that is what gives it your saves and settings."
            .to_owned());
    }
    match known.or_else(|| crate::game_pick::kept(GAME)).or_else(|| crate::game_pick::ask(GAME)) {
        Some(game) => Ok(vec![program.clone(), "run".into(), game.into_os_string(), "--execute".into()]),
        None => {
            let folder = places().0.map_or_else(String::new, |b| b.display().to_string());
            Err(tr_format("start.no_game", &[&GAME, &folder]))
        }
    }
}

/// The program's own folder, and the one `LEVIAK_GAME_DIR` names.
fn places() -> (Option<PathBuf>, Option<PathBuf>) {
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    (beside, std::env::var_os("LEVIAK_GAME_DIR").filter(|d| !d.is_empty()).map(PathBuf::from))
}

/// Whether this is LeVIak's package opened by itself: its start script, which names the folder of the player's saves, settings and cache
/// (`LEVIAK_HOME`, `named`), did not start it. Without it the game would begin in `%LOCALAPPDATA%\leviak`, with none of them.
fn goes_by_its_script(beside: Option<&Path>, named: bool) -> bool {
    !named && beside.is_some_and(|dir| dir.join("scripts").join("PLAY_AMD.ps1").is_file())
}

/// The title's executable, where a bare start looks for it.
pub(crate) fn game() -> Option<PathBuf> {
    let (beside, named) = places();
    find_game(beside.as_deref(), named.as_deref()).or_else(|| crate::game_pick::kept(GAME))
}

/// The title's executable beside the program, else in the folder `LEVIAK_GAME_DIR` names.
fn find_game(beside: Option<&Path>, named: Option<&Path>) -> Option<PathBuf> {
    [beside, named].into_iter().flatten().map(|dir| dir.join(GAME)).find(|game| game.is_file())
}

/// Whether this process is alone in its console: started by a double click (a console of its
/// own), not from a shell, which keeps its window.
pub(crate) fn console_is_ours() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::GetConsoleProcessList;
        let mut ids = [0u32; 4];
        // SAFETY: the list has the room it says.
        let count = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
        count == 1
    }
    #[cfg(not(windows))]
    false
}

/// Says `text` and, in a console of its own, waits for Enter before the window closes.
pub(crate) fn say_and_hold(text: &str) {
    eprintln!("{text}");
    if console_is_ours() {
        eprintln!("{}", tr("start.press_enter_to_close"));
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_does_not_ask_for_the_game_without_its_script() {
        let root = std::env::temp_dir().join(format!("leviak-bare-script-{}", std::process::id()));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        assert!(!goes_by_its_script(Some(&root), false) && !goes_by_its_script(None, false));
        std::fs::write(root.join("scripts").join("PLAY_AMD.ps1"), b"").unwrap();
        assert!(goes_by_its_script(Some(&root), false) && !goes_by_its_script(Some(&root), true));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_game_is_found_beside_the_program_first_then_in_the_named_folder() {
        let root = std::env::temp_dir().join(format!("leviak-bare-start-{}", std::process::id()));
        let (beside, named) = (root.join("beside"), root.join("named"));
        std::fs::create_dir_all(&beside).unwrap();
        std::fs::create_dir_all(&named).unwrap();
        assert_eq!(find_game(Some(&beside), Some(&named)), None);
        std::fs::write(named.join(GAME), b"").unwrap();
        assert_eq!(find_game(Some(&beside), Some(&named)), Some(named.join(GAME)));
        std::fs::write(beside.join(GAME), b"").unwrap();
        assert_eq!(find_game(Some(&beside), Some(&named)), Some(beside.join(GAME)));
        assert_eq!(find_game(None, None), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
