mod engine;
mod steam;
mod ui;

use gtk::{glib, prelude::*};

pub const APP_ID: &str = "local.wallpicker";

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {}
        ["set", screen, id] => return set(screen, id),
        _ => {
            eprintln!("usage : wallpicker [set ÉCRAN|all ID]");
            return glib::ExitCode::FAILURE;
        }
    }
    let app = gtk::Application::builder().application_id(APP_ID).build();
    // Instance unique : relancer l'app (raccourci clavier) referme la fenêtre.
    app.connect_activate(|app| match app.active_window() {
        Some(window) => window.close(),
        None => ui::build(app),
    });
    app.run()
}

fn set(screen: &str, id: &str) -> glib::ExitCode {
    let mut screens: Vec<String> = engine::monitors().into_iter().map(|m| m.name).collect();
    if screen != "all" {
        screens.retain(|s| s == screen);
    }
    let result = if screens.is_empty() {
        Err(format!("écran inconnu : {screen}"))
    } else if !engine::wallpapers().iter().any(|w| w.id == id) {
        Err(format!("fond inconnu : {id}"))
    } else {
        engine::apply(&screens, id)
    };
    match result {
        Ok(()) => glib::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            glib::ExitCode::FAILURE
        }
    }
}
