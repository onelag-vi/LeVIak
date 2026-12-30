use std::cell::RefCell;
use std::io::Write;
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;

use leviak_gui::slint::ComponentHandle;
use leviak_gui::{AskWindow, Ink};
use leviak_hle::settings::TextEntry;

#[derive(clap::Args)]
pub struct Args {
    heading: String,
    description: String,
    default: String,
    max: u32,
}

fn limit(text: &str, max: u32) -> String {
    text.chars().take(max as usize).collect()
}

fn typed(args: &Args) -> Result<Option<String>, leviak_gui::slint::PlatformError> {
    let ui = AskWindow::new()?;
    if let Ok(preferences) = super::preferences::Preferences::load() {
        ui.global::<Ink>().set_theme(preferences.theme());
        leviak_gui::lang::choose(preferences.language());
    }
    leviak_gui::lang::speak(&ui);
    ui.set_heading(args.heading.as_str().into());
    ui.set_description(args.description.as_str().into());
    ui.set_text(limit(&args.default, args.max).into());
    ui.set_max_length(i32::try_from(args.max).unwrap_or(i32::MAX));
    ui.on_count(|text| i32::try_from(text.chars().count()).unwrap_or(i32::MAX));
    ui.invoke_select_default();
    let answer = Rc::new(RefCell::new(None::<String>));
    let (weak, given) = (ui.as_weak(), answer.clone());
    ui.on_ok(move |text| {
        *given.borrow_mut() = Some(text.to_string());
        if let Some(ui) = weak.upgrade() {
            let _ = ui.hide();
        }
    });
    let weak = ui.as_weak();
    ui.on_cancel(move || {
        if let Some(ui) = weak.upgrade() {
            let _ = ui.hide();
        }
    });
    ui.run()?;
    Ok(answer.take())
}

pub fn run(args: &Args) -> ExitCode {
    match typed(args) {
        Ok(Some(text)) => {
            let mut out = std::io::stdout().lock();
            match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            }
        }
        Ok(None) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("leviak: the text entry cannot open: {error}");
            ExitCode::FAILURE
        }
    }
}

pub fn from_the_title(asked: &TextEntry) -> Option<String> {
    let max = asked.max.to_string();
    open_dialog(&["ask", &asked.heading, &asked.description, &asked.default, &max], "")
}

/// Runs this program's dialog `args` (a hidden command and its arguments) beside the title, with `input` on its
/// input, and returns what it printed, or `None` when it was dismissed or could not open.
pub fn open_dialog(args: &[&str], input: &str) -> Option<String> {
    if !crate::desktop::has_display() {
        tracing::warn!("text entry: no display server, answered as dismissed");
        return None;
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            tracing::warn!(%error, "text entry: this program's own file is not known, answered as dismissed");
            return None;
        }
    };
    let mut dialog = Command::new(exe);
    dialog
        .args(args)
        .env("SLINT_BACKEND", "winit-software")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    match crate::desktop::run_while_we_live(&mut dialog, input) {
        Ok(output) if output.status.success() => Some(String::from_utf8_lossy(&output.stdout).into_owned()),
        Ok(output) => {
            tracing::info!(status = %output.status, "text entry: the dialog was dismissed");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "text entry: the dialog could not start, answered as dismissed");
            None
        }
    }
}
