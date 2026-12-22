mod card;
mod workshop;

use crate::engine::{self, Monitor, Wallpaper};
use card::{Card, Source, cover_picture, framed};
use gtk::{gdk, gio, glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};
use workshop::Workshop;

struct Screen {
    name: String,
    button: gtk::ToggleButton,
    picture: gtk::Picture,
}

struct Ui {
    /// Fonds installés, dans le même ordre que la grille.
    cards: RefCell<Vec<Rc<Card>>>,
    /// Texte de recherche de chaque carte (titre, catégorie, type).
    keywords: RefCell<Vec<String>>,
    grid: gtk::FlowBox,
    stack: gtk::Stack,
    search: gtk::Entry,
    workshop: Workshop,
    screens: Vec<Screen>,
    all: gtk::ToggleButton,
    status: gtk::Label,
    power: gtk::Switch,
    busy: Cell<bool>,
    pending: RefCell<Option<(Rc<Card>, Vec<String>)>>,
}

fn load_css() {
    let mut css = String::new();
    // Valeurs de secours, puis palette du shell par-dessus.
    for (name, color) in [
        ("surface", "#16130f"),
        ("on_surface", "#eae1d9"),
        ("on_surface_variant", "#cfc5b9"),
        ("surface_container", "#231f1b"),
        ("surface_container_high", "#2d2925"),
        ("surface_container_highest", "#38342f"),
        ("primary", "#e6c08d"),
        ("on_primary", "#422c05"),
        ("primary_container", "#5b421a"),
        ("on_primary_container", "#ffddb0"),
        ("secondary_container", "#544433"),
        ("on_secondary_container", "#f7dfc7"),
        ("tertiary", "#b7ceA0"),
        ("outline_variant", "#4e463c"),
        ("error_container", "#93000a"),
        ("on_error_container", "#ffdad6"),
    ] {
        css += &format!("@define-color {name} {color};\n");
    }
    let palette = std::fs::read(engine::colors_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    for (name, value) in palette.iter().filter_map(|p| p.as_object()).flatten() {
        if let Some(color) = value.as_str().filter(|c| gdk::RGBA::parse(*c).is_ok()) {
            css += &format!("@define-color {name} {color};\n");
        }
    }
    css += include_str!("style.css");
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css);
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().expect("aucun affichage"),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_USER,
    );
}

fn make_screen(monitor: &Monitor, group: &gtk::ToggleButton) -> Screen {
    let picture = cover_picture();
    let overlay = framed(&picture, 176, 99);
    overlay.add_overlay(
        &gtk::Label::builder()
            .label(&monitor.name)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::End)
            .css_classes(["screen-name"])
            .build(),
    );
    let button = gtk::ToggleButton::builder()
        .child(&overlay)
        .group(group)
        .active(monitor.focused)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["screen"])
        .build();
    Screen {
        name: monitor.name.clone(),
        button,
        picture,
    }
}

impl Ui {
    fn targets(&self) -> Vec<String> {
        self.screens
            .iter()
            .filter(|s| self.all.is_active() || s.button.is_active())
            .map(|s| s.name.clone())
            .collect()
    }

    fn local_card(&self, id: &str) -> Option<Rc<Card>> {
        self.cards.borrow().iter().find(|c| c.id == id).cloned()
    }

    fn decorate(
        &self,
        card: &Card,
        assigned: &[(String, String)],
        broken: &HashSet<String>,
        default: &str,
    ) {
        let on: Vec<&str> = assigned
            .iter()
            .filter(|(s, i)| *i == card.id && self.screens.iter().any(|x| x.name == *s))
            .map(|(s, _)| s.as_str())
            .collect();
        let is_broken = broken.contains(&card.id);
        card.set_class("active", !on.is_empty());
        card.set_class("broken", is_broken);
        if is_broken {
            card.set_badge("Incompatible", true);
        } else if on.is_empty() {
            card.set_badge(default, false);
        } else {
            card.set_badge(&on.join(" · "), false);
        }
    }

    /// Ajoute à la grille les fonds installés qui n'y sont pas encore.
    fn sync_installed(self: &Rc<Self>) {
        for (index, w) in engine::wallpapers().into_iter().enumerate() {
            if self.local_card(&w.id).is_some() {
                continue;
            }
            self.add_card(index, w);
        }
        self.refresh();
    }

    fn add_card(self: &Rc<Self>, index: usize, w: Wallpaper) {
        let index = index.min(self.cards.borrow().len());
        let tooltip = format!("{}\n{} · {} · {}", w.title, w.kind, w.tag, w.id);
        let keywords = format!("{} {} {}", w.title, w.tag, w.kind).to_lowercase();
        let card = Card::new(w.id, w.title, &tooltip, Source::File(w.preview));
        self.keywords.borrow_mut().insert(index, keywords);
        self.cards.borrow_mut().insert(index, card.clone());
        let child = gtk::FlowBoxChild::builder()
            .child(&card.button)
            .focusable(false)
            .build();
        self.grid.insert(&child, index as i32);

        let (weak, target) = (Rc::downgrade(self), Rc::downgrade(&card));
        card.button.connect_clicked(move |_| {
            if let (Some(ui), Some(card)) = (weak.upgrade(), target.upgrade()) {
                ui.apply(card, ui.targets());
            }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            card.load(None).await;
            // Aperçu des écrans qui utilisent ce fond.
            let Some(ui) = weak.upgrade() else { return };
            for (screen, id) in engine::assignments() {
                if id == card.id
                    && let Some(s) = ui.screens.iter().find(|s| s.name == screen)
                {
                    s.picture.set_paintable(card.still.borrow().as_ref());
                }
            }
        });
    }

    fn on_workshop(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some("workshop")
    }

    /// Remet badges, aperçus d'écrans et interrupteur en accord avec l'état réel.
    fn refresh(&self) {
        let assigned = engine::assignments();
        let broken = engine::broken();
        let running = engine::is_running();
        for card in self.cards.borrow().iter() {
            self.decorate(card, &assigned, &broken, "");
        }
        for card in self.workshop.cards.borrow().iter() {
            // Une carte en cours de téléchargement affiche sa progression.
            if !card.loading.is_visible() {
                let installed = self.local_card(&card.id).is_some();
                self.decorate(
                    card,
                    &assigned,
                    &broken,
                    if installed { "Installé" } else { "" },
                );
            }
        }
        for screen in &self.screens {
            let still = assigned
                .iter()
                .find(|(s, _)| *s == screen.name)
                .and_then(|(_, id)| self.local_card(id))
                .and_then(|c| c.still.borrow().clone());
            screen.picture.set_paintable(still.as_ref());
            screen.picture.set_opacity(if running { 1.0 } else { 0.35 });
        }
        self.power.set_active(running);
        self.power.set_state(running);
    }

    fn apply(self: &Rc<Self>, card: Rc<Card>, targets: Vec<String>) {
        if targets.is_empty() {
            self.status.set_label("Choisis d'abord un écran");
            return;
        }
        if self.busy.get() {
            // Seul le dernier clic compte.
            *self.pending.borrow_mut() = Some((card, targets));
            return;
        }
        self.busy.set(true);
        self.power.set_sensitive(false);
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let mut next = Some((card, targets));
            while let Some((card, targets)) = next {
                let title = &card.title;
                let place = targets.join(", ");
                card.loading.set_visible(true);
                ui.status.set_label(&format!("Chargement de « {title} »…"));
                let id = card.id.clone();
                let result = gio::spawn_blocking(move || engine::apply(&targets, &id))
                    .await
                    .unwrap_or_else(|_| Err("erreur interne".into()));
                card.loading.set_visible(false);
                ui.status.set_label(&match result {
                    Ok(()) => format!("« {title} » appliqué sur {place}"),
                    Err(e) => format!("« {title} » : {e}"),
                });
                ui.refresh();
                next = ui.pending.borrow_mut().take();
            }
            ui.busy.set(false);
            ui.power.set_sensitive(true);
        });
    }

    fn toggle_power(self: &Rc<Self>, on: bool) {
        if self.busy.replace(true) {
            return;
        }
        self.power.set_sensitive(false);
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || engine::set_running(on))
                .await
                .unwrap_or_else(|_| Err("erreur interne".into()));
            ui.status.set_label(&match (result, on) {
                (Err(e), _) => e,
                (Ok(()), true) => "Fonds animés activés".into(),
                (Ok(()), false) => "Fonds animés désactivés, fond du shell rétabli".into(),
            });
            ui.refresh();
            ui.power.set_sensitive(true);
            ui.busy.set(false);
            let next = ui.pending.borrow_mut().take();
            if let Some((card, targets)) = next {
                ui.apply(card, targets);
            }
        });
    }
}

pub fn build(app: &gtk::Application) {
    load_css();
    let monitors = engine::monitors();
    let installed = engine::wallpapers();

    let search = gtk::Entry::builder()
        .placeholder_text("Rechercher un fond…")
        .width_chars(24)
        .css_classes(["search"])
        .build();
    let random = gtk::Button::builder()
        .label("Au hasard")
        .css_classes(["pill"])
        .build();
    let power = gtk::Switch::builder()
        .valign(gtk::Align::Center)
        .tooltip_text("Activer les fonds animés")
        .build();
    let topbar = gtk::Box::builder()
        .spacing(10)
        .css_classes(["topbar"])
        .build();
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(150)
        .vexpand(true)
        .build();
    let tabs = gtk::StackSwitcher::builder()
        .stack(&stack)
        .hexpand(true)
        .halign(gtk::Align::Start)
        .css_classes(["tabs"])
        .build();
    topbar.append(&tabs);
    topbar.append(&search);
    topbar.append(&random);
    topbar.append(&power);

    let all = gtk::ToggleButton::builder()
        .child(
            &gtk::Label::builder()
                .label("Tous les\nécrans")
                .justify(gtk::Justification::Center)
                .build(),
        )
        .width_request(99)
        .css_classes(["screen"])
        .build();
    let screens: Vec<Screen> = monitors.iter().map(|m| make_screen(m, &all)).collect();
    let row = gtk::Box::builder()
        .spacing(14)
        .halign(gtk::Align::Center)
        .css_classes(["screens"])
        .build();
    for screen in &screens {
        row.append(&screen.button);
    }
    row.append(&all);

    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .valign(gtk::Align::Start)
        .min_children_per_line(2)
        .max_children_per_line(8)
        .build();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&grid)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let status = gtk::Label::builder()
        .label(if installed.is_empty() {
            "Aucun fond : télécharges-en dans l'onglet Workshop".to_string()
        } else {
            format!(
                "{} fonds · clic pour appliquer · Échap pour fermer",
                installed.len()
            )
        })
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes(["status", "muted"])
        .build();

    let workshop = Workshop::new();
    stack.add_titled(&scroll, Some("installed"), "Mes fonds");
    stack.add_titled(&workshop.page, Some("workshop"), "Workshop");

    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&topbar);
    content.append(&row);
    content.append(&stack);
    content.append(&status);
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Fonds d'écran")
        .default_width(1080)
        .default_height(720)
        .decorated(false)
        .child(&content)
        .build();

    let ui = Rc::new(Ui {
        cards: RefCell::default(),
        keywords: RefCell::default(),
        grid: grid.clone(),
        stack,
        search: search.clone(),
        workshop,
        screens,
        all,
        status,
        power,
        busy: Cell::new(false),
        pending: RefCell::default(),
    });
    for (index, wallpaper) in installed.into_iter().enumerate() {
        ui.add_card(index, wallpaper);
    }
    ui.refresh();
    ui.connect_workshop();
    let weak = Rc::downgrade(&ui);
    let shuffle = random.clone();
    ui.stack.connect_visible_child_notify(move |_| {
        let Some(ui) = weak.upgrade() else { return };
        let workshop = ui.on_workshop();
        shuffle.set_visible(!workshop);
        ui.search.set_text("");
        ui.search.set_placeholder_text(Some(if workshop {
            "Rechercher dans le Workshop…"
        } else {
            "Rechercher un fond…"
        }));
        if workshop {
            ui.open_workshop();
        } else {
            ui.sync_installed();
        }
        ui.search.grab_focus();
    });

    let weak = Rc::downgrade(&ui);
    ui.power.connect_state_set(move |switch, on| {
        // `refresh` règle aussi l'interrupteur : n'agir que sur un vrai changement.
        if let Some(ui) = weak.upgrade()
            && switch.state() != on
            && !ui.busy.get()
        {
            ui.toggle_power(on);
        }
        glib::Propagation::Stop
    });
    let weak = Rc::downgrade(&ui);
    random.connect_clicked(move |_| {
        let Some(ui) = weak.upgrade() else { return };
        let (broken, used) = (engine::broken(), engine::assignments());
        let choices: Vec<Rc<Card>> = ui
            .cards
            .borrow()
            .iter()
            .filter(|c| !broken.contains(&c.id) && !used.iter().any(|(_, u)| *u == c.id))
            .cloned()
            .collect();
        if !choices.is_empty() {
            let pick = glib::random_int_range(0, choices.len() as i32) as usize;
            ui.apply(choices[pick].clone(), ui.targets());
        }
    });

    let (weak, entry) = (Rc::downgrade(&ui), search.clone());
    grid.set_filter_func(move |child| {
        let Some(ui) = weak.upgrade() else {
            return true;
        };
        let wanted = entry.text().to_lowercase();
        let keywords = ui.keywords.borrow();
        keywords
            .get(child.index() as usize)
            .is_none_or(|k| k.contains(wanted.trim()))
    });
    let weak = Rc::downgrade(&ui);
    search.connect_changed(move |_| match weak.upgrade() {
        Some(ui) if ui.on_workshop() => ui.search_soon(),
        _ => grid.invalidate_filter(),
    });

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (win, entry) = (window.downgrade(), search.clone());
    let tabs = ui.stack.clone();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if key == gdk::Key::Tab && modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
            let workshop = tabs.visible_child_name().as_deref() == Some("workshop");
            tabs.set_visible_child_name(if workshop { "installed" } else { "workshop" });
            return glib::Propagation::Stop;
        }
        if key != gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        if !entry.text().is_empty() {
            entry.set_text("");
        } else if let Some(win) = win.upgrade() {
            win.close();
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    // La fenêtre garde l'interface en vie ; tout est libéré à la fermeture.
    let keep = RefCell::new(Some(ui));
    window.connect_destroy(move |_| {
        keep.borrow_mut().take();
    });
    search.grab_focus();
    window.present();
}
