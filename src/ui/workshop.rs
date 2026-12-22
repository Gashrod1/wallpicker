//! Onglet Workshop : recherche, défilement infini et téléchargement.
use super::{
    Ui,
    card::{Card, Source},
};
use crate::steam::{Item, Progress, Search, Sort, Steam};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

const SORTS: [(&str, Sort); 4] = [
    ("Tendances", Sort::Trend),
    ("Populaires", Sort::Popular),
    ("Mieux notés", Sort::Rated),
    ("Récents", Sort::Recent),
];
const KINDS: [(&str, Option<&str>); 3] = [
    ("Tous les types", None),
    ("Scènes", Some("Scene")),
    ("Vidéos", Some("Video")),
];
const GENRES: [(&str, Option<&str>); 22] = [
    ("Toutes catégories", None),
    ("Abstrait", Some("Abstract")),
    ("Animaux", Some("Animal")),
    ("Anime", Some("Anime")),
    ("Cartoon", Some("Cartoon")),
    ("CGI", Some("CGI")),
    ("Cyberpunk", Some("Cyberpunk")),
    ("Fantasy", Some("Fantasy")),
    ("Jeux", Some("Game")),
    ("Médiéval", Some("Medieval")),
    ("Memes", Some("Memes")),
    ("Musique", Some("Music")),
    ("Nature", Some("Nature")),
    ("Paysages", Some("Landscape")),
    ("Pixel art", Some("Pixel art")),
    ("Relaxant", Some("Relaxing")),
    ("Rétro", Some("Retro")),
    ("Science-fiction", Some("Sci-Fi")),
    ("Sport", Some("Sports")),
    ("Technologie", Some("Technology")),
    ("Télévision", Some("Television")),
    ("Véhicules", Some("Vehicle")),
];

pub struct Workshop {
    pub page: gtk::Box,
    pub cards: RefCell<Vec<Rc<Card>>>,
    grid: gtk::FlowBox,
    scroll: gtk::ScrolledWindow,
    sort: gtk::DropDown,
    kind: gtk::DropDown,
    genre: gtk::DropDown,
    count: gtk::Label,
    steam: RefCell<Option<Rc<Steam>>>,
    /// Numéro de la recherche en cours : les réponses des précédentes sont ignorées.
    turn: Arc<AtomicU32>,
    next_page: Cell<u32>,
    fetching: Cell<bool>,
    finished: Cell<bool>,
}

fn dropdown<T>(options: &[(&str, T)]) -> gtk::DropDown {
    let labels: Vec<&str> = options.iter().map(|(label, _)| *label).collect();
    gtk::DropDown::from_strings(&labels)
}

fn megabytes(bytes: u32) -> String {
    format!("{:.0} Mo", (f64::from(bytes) / 1e6).max(1.0))
}

fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

impl Workshop {
    pub fn new() -> Self {
        let (sort, kind, genre) = (dropdown(&SORTS), dropdown(&KINDS), dropdown(&GENRES));
        let count = gtk::Label::builder()
            .hexpand(true)
            .xalign(1.0)
            .css_classes(["muted"])
            .build();
        let filters = gtk::Box::builder()
            .spacing(10)
            .css_classes(["filters"])
            .build();
        filters.append(&sort);
        filters.append(&kind);
        filters.append(&genre);
        filters.append(&count);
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
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.append(&filters);
        page.append(&scroll);
        Self {
            page,
            cards: RefCell::default(),
            grid,
            scroll,
            sort,
            kind,
            genre,
            count,
            steam: RefCell::default(),
            turn: Arc::default(),
            next_page: Cell::new(1),
            fetching: Cell::new(false),
            finished: Cell::new(true),
        }
    }
}

impl Ui {
    pub fn connect_workshop(self: &Rc<Self>) {
        let w = &self.workshop;
        for menu in [&w.sort, &w.kind, &w.genre] {
            let weak = Rc::downgrade(self);
            menu.connect_selected_notify(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.new_search();
                }
            });
        }
        let near_end = {
            let weak = Rc::downgrade(self);
            move |a: &gtk::Adjustment| {
                if let Some(ui) = weak.upgrade()
                    && ui.on_workshop()
                    && a.value() + a.page_size() > a.upper() - 700.0
                {
                    ui.load_more();
                }
            }
        };
        let adjustment = w.scroll.vadjustment();
        adjustment.connect_value_changed(near_end.clone());
        adjustment.connect_changed(near_end);
    }

    /// La connexion à Steam n'est ouverte qu'à la première visite de l'onglet.
    pub fn open_workshop(self: &Rc<Self>) {
        if self.workshop.steam.borrow().is_some() {
            self.refresh();
            return;
        }
        match Steam::connect() {
            Ok(steam) => {
                let steam = Rc::new(steam);
                let weak = Rc::downgrade(&steam);
                glib::timeout_add_local(Duration::from_millis(30), move || match weak.upgrade() {
                    Some(steam) => {
                        steam.poll();
                        glib::ControlFlow::Continue
                    }
                    None => glib::ControlFlow::Break,
                });
                *self.workshop.steam.borrow_mut() = Some(steam);
                self.status
                    .set_label("Clic pour télécharger, puis clic pour appliquer");
                self.new_search();
            }
            Err(e) => self.status.set_label(&e),
        }
    }

    /// Attend une courte pause dans la frappe avant d'interroger Steam.
    pub fn search_soon(self: &Rc<Self>) {
        let w = &self.workshop;
        if w.steam.borrow().is_none() {
            return;
        }
        let turn = w.turn.fetch_add(1, Ordering::Relaxed) + 1;
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(350), move || {
            if let Some(ui) = weak.upgrade()
                && ui.workshop.turn.load(Ordering::Relaxed) == turn
            {
                ui.new_search();
            }
        });
    }

    fn new_search(self: &Rc<Self>) {
        let w = &self.workshop;
        w.turn.fetch_add(1, Ordering::Relaxed);
        w.cards.borrow_mut().clear();
        w.grid.remove_all();
        w.scroll.vadjustment().set_value(0.0);
        w.count.set_label("Recherche…");
        w.next_page.set(1);
        w.finished.set(false);
        w.fetching.set(false);
        self.load_more();
    }

    fn load_more(self: &Rc<Self>) {
        let w = &self.workshop;
        let Some(steam) = w.steam.borrow().clone() else {
            return;
        };
        if w.finished.get() || w.fetching.replace(true) {
            return;
        }
        let turn = w.turn.load(Ordering::Relaxed);
        let page = w.next_page.get();
        let search = Search {
            text: self.search.text().trim().to_string(),
            sort: SORTS[w.sort.selected() as usize].1,
            kind: KINDS[w.kind.selected() as usize].1,
            genre: GENRES[w.genre.selected() as usize].1,
            page,
        };
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = steam.search(search).await;
            let Some(ui) = weak.upgrade() else { return };
            let w = &ui.workshop;
            if w.turn.load(Ordering::Relaxed) != turn {
                return;
            }
            match result {
                Ok((items, total)) => {
                    w.count.set_label(&match total {
                        0 => "Aucun résultat".to_string(),
                        n => format!("{} fonds", thousands(n)),
                    });
                    w.finished.set(items.is_empty() || page * 50 >= total);
                    w.next_page.set(page + 1);
                    for item in items {
                        // Le classement peut bouger entre deux pages.
                        if !w.cards.borrow().iter().any(|c| c.id == item.id) {
                            ui.add_workshop_card(item, turn);
                        }
                    }
                    ui.refresh();
                }
                Err(e) => {
                    w.finished.set(true);
                    w.count.set_label("");
                    ui.status.set_label(&e);
                }
            }
            w.fetching.set(false);
        });
    }

    fn add_workshop_card(self: &Rc<Self>, item: Item, turn: u32) {
        let w = &self.workshop;
        let tooltip = format!("{}\n{} · {}", item.title, item.kind, megabytes(item.size));
        let card = Card::new(item.id, item.title, &tooltip, Source::Url(item.preview));
        w.grid.insert(
            &gtk::FlowBoxChild::builder()
                .child(&card.button)
                .focusable(false)
                .build(),
            -1,
        );
        w.cards.borrow_mut().push(card.clone());
        let (weak, target) = (Rc::downgrade(self), Rc::downgrade(&card));
        card.button.connect_clicked(move |_| {
            let (Some(ui), Some(card)) = (weak.upgrade(), target.upgrade()) else {
                return;
            };
            match ui.local_card(&card.id) {
                Some(local) => ui.apply(local, ui.targets()),
                None => ui.download(card),
            }
        });
        let turn = (w.turn.clone(), turn);
        glib::spawn_future_local(async move { card.load(Some(turn)).await });
    }

    fn download(self: &Rc<Self>, card: Rc<Card>) {
        let Some(steam) = self.workshop.steam.borrow().clone() else {
            return;
        };
        if card.loading.is_visible() {
            return;
        }
        card.loading.set_visible(true);
        card.set_badge("En attente", false);
        self.status
            .set_label(&format!("Téléchargement de « {} »…", card.title));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut result = steam.subscribe(&card.id).await;
            let (mut last, mut moved) = (None, Instant::now());
            while result.is_ok() {
                glib::timeout_future(Duration::from_millis(200)).await;
                if weak.strong_count() == 0 {
                    return;
                }
                match steam.progress(&card.id) {
                    Progress::Done => break,
                    Progress::Percent(p) => {
                        card.set_badge(&format!("{p} %"), false);
                        if last.replace(p) != Some(p) {
                            moved = Instant::now();
                        }
                    }
                    Progress::Waiting => {}
                }
                if moved.elapsed() > Duration::from_secs(90) {
                    result = Err("toujours en attente, Steam finira le téléchargement".into());
                }
            }
            let Some(ui) = weak.upgrade() else { return };
            card.loading.set_visible(false);
            ui.sync_installed();
            ui.status.set_label(&match result {
                Ok(()) => format!(
                    "« {} » téléchargé, clique dessus pour l'appliquer",
                    card.title
                ),
                Err(e) => format!("« {} » : {e}", card.title),
            });
        });
    }
}
