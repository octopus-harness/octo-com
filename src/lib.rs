pub mod app;
pub mod cli;
pub mod config;
pub mod format;
pub mod models;
pub mod store;
pub mod ui;
pub mod vars;

use std::io;
use std::time::Duration;

use crossterm::{
    event::{self, Event, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};

use crate::app::App;
use crate::cli::{execute_cli, CliOutcome};
use crate::config::{Config, TuiLaunchMode};

pub fn run() {
    if let Err(e) = try_run() {
        eprintln!("Error: {}", e);
        std::process::exit(1);
    }
}

pub fn try_run() -> anyhow::Result<()> {
    let config = Config::from_env_and_args()?;
    match execute_cli(&config)? {
        CliOutcome::Handled => Ok(()),
        CliOutcome::LaunchTui(mode) => run_tui(config.commands_dir, mode),
    }
}

pub fn run_tui(commands_dir: std::path::PathBuf, mode: TuiLaunchMode) -> anyhow::Result<()> {
    let mut app = App::new(commands_dir, mode);

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run_app(&mut terminal, &mut app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    result?;

    if let Some(out) = app.stdout_on_exit {
        print!("{}", out);
    }

    Ok(())
}

fn handle_term_event(event: Event, app: &mut App) -> bool {
    match event {
        Event::Key(key) if key.kind == KeyEventKind::Press => {
            app.handle_key(key.code);
            true
        }
        Event::Resize(_, _) => true,
        _ => false,
    }
}

fn run_app(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
) -> anyhow::Result<()> {
    let mut needs_redraw = true;

    loop {
        if let Some(path) = &app.pending_editor {
            let path_clone = path.clone();

            disable_raw_mode()?;
            execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
            terminal.show_cursor()?;

            let editor = std::env::var("EDITOR")
                .or_else(|_| std::env::var("VISUAL"))
                .unwrap_or_else(|_| "nano".to_string());

            let _ = std::process::Command::new(editor).arg(&path_clone).status();

            enable_raw_mode()?;
            execute!(io::stdout(), EnterAlternateScreen)?;
            terminal.clear()?;

            app.complete_external_editor();
            needs_redraw = true;
        }

        if needs_redraw {
            terminal.draw(|f| ui::render(f, app))?;
            needs_redraw = false;
        }

        if app.should_quit {
            return Ok(());
        }

        if handle_term_event(event::read()?, app) {
            needs_redraw = true;
        }

        // Drain any immediately queued events so rapid key repeats or resize bursts
        // coalesce into a single render pass.
        while !app.should_quit && app.pending_editor.is_none() && event::poll(Duration::ZERO)? {
            if handle_term_event(event::read()?, app) {
                needs_redraw = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyEventState, KeyModifiers};
    use tempfile::TempDir;

    #[test]
    fn test_handle_term_event_redraw_filtering() {
        let tmp = TempDir::new().unwrap();
        let mut app = App::new(tmp.path().join("commands"), TuiLaunchMode::Browse);

        // Non-actionable events do not request a redraw
        assert!(!handle_term_event(Event::FocusGained, &mut app));
        assert!(!handle_term_event(Event::FocusLost, &mut app));

        let release_event = Event::Key(KeyEvent {
            code: KeyCode::Char('j'),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Release,
            state: KeyEventState::NONE,
        });
        assert!(!handle_term_event(release_event, &mut app));

        // Resize triggers a redraw
        assert!(handle_term_event(Event::Resize(120, 40), &mut app));

        // Key press triggers state update + redraw
        let press_quit = Event::Key(KeyEvent {
            code: KeyCode::Char('q'),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        });
        assert!(handle_term_event(press_quit, &mut app));
        assert!(app.should_quit);
    }
}
