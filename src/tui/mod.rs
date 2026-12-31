//! The interactive view: a growth timeline and the changes behind it.
//!
//! [`state`] knows what is selected and what a key does, [`screen`] turns that
//! into lines of text, and this module connects both to the real terminal.

mod browse;
mod loader;
mod screen;
mod state;
#[cfg(test)]
mod testing;
mod timeline;

use std::io::{self, IsTerminal};
use std::time::Duration;

use crossterm::event::{self, Event};
use ratatui::DefaultTerminal;

use crate::app::color_wanted;
use crate::diff::DiffOptions;
use crate::snapshot::Store;
use crate::{Error, Result};
use loader::Loader;
use state::{Action, State};

/// Answers that arrive within this time replace the old one without flicker.
const SOON: Duration = Duration::from_millis(40);

/// How often to look for an answer while waiting for keys as well.
const TICK: Duration = Duration::from_millis(50);

/// With nothing to wait for, only an event wakes the loop up.
const IDLE: Duration = Duration::from_secs(3600);

/// Opens the view for the snapshots of `root` and returns when the user quits.
pub fn run(store: &Store, root: &str, options: &DiffOptions) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(Error::Usage(
            "the view needs a terminal, use 'whatgrew diff' for plain text".into(),
        ));
    }
    let listing = store.list(Some(root))?;
    if listing.entries.is_empty() {
        for error in &listing.damaged {
            eprintln!("whatgrew: {error}");
        }
        return Err(Error::Usage(
            "no snapshot of this folder yet, run 'whatgrew' on it first".into(),
        ));
    }
    let mut state = State::new(root, listing.entries, &listing.damaged);
    let loader = Loader::start(store.clone(), *options);

    // The guard comes first: starting can fail half way.
    let _restore = Restore;
    let mut terminal = ratatui::try_init().map_err(terminal_error)?;
    watch(&mut terminal, &mut state, &loader, color_wanted())
}

/// Gives the terminal back, whatever ends the view. A panic does the same
/// before it prints its message, `ratatui::try_init` takes care of that.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

fn watch(
    terminal: &mut DefaultTerminal,
    state: &mut State,
    loader: &Loader,
    color: bool,
) -> Result<()> {
    loader.request(state.request());
    loop {
        let soon = if state.is_loading() { SOON } else { Duration::ZERO };
        if let Some(loaded) = loader.answer(soon)?
            && state.loaded(loaded)? == Action::Load
        {
            loader.request(state.request());
        }
        let size = terminal.size().map_err(terminal_error)?;
        state.resize(size.width.into(), size.height.into());
        terminal.draw(|frame| screen::draw(frame, state, color)).map_err(terminal_error)?;

        let wait = if state.is_loading() { TICK } else { IDLE };
        if !event::poll(wait).map_err(terminal_error)? {
            continue;
        }
        // Take all waiting keys at once, so that a held key never lags behind.
        let mut load = false;
        loop {
            if let Event::Key(key) = event::read().map_err(terminal_error)? {
                match state.key(key) {
                    Action::Quit => return Ok(()),
                    Action::Load => load = true,
                    Action::None => {}
                }
            }
            if !event::poll(Duration::ZERO).map_err(terminal_error)? {
                break;
            }
        }
        if load {
            loader.request(state.request());
        }
    }
}

fn terminal_error(error: io::Error) -> Error {
    Error::io("use", "the terminal", error)
}
