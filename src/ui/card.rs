//! Carte d'aperçu, commune aux fonds installés et au Workshop.
use futures_channel::oneshot;
use gtk::{gdk, glib, pango, prelude::*};
use image::{AnimationDecoder, DynamicImage, codecs::gif::GifDecoder};
use std::{
    cell::{Cell, RefCell},
    fs::File,
    io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

#[derive(Clone)]
pub enum Source {
    File(PathBuf),
    Url(String),
}

pub struct Card {
    pub id: String,
    pub title: String,
    source: Source,
    pub button: gtk::Button,
    pub picture: gtk::Picture,
    pub still: RefCell<Option<gdk::Texture>>,
    pub badge: gtk::Label,
    pub loading: gtk::Box,
    /// Change à chaque entrée/sortie de la souris, ce qui arrête l'animation en cours.
    hover: Cell<u32>,
}

const MAX_PREVIEW: u64 = 20_000_000;

type Job = Box<dyn FnOnce() + Send>;

/// Petit pool dédié aux images, pour ne jamais bloquer l'interface ni le moteur.
static POOL: LazyLock<mpsc::Sender<Job>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<Job>();
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..8 {
        let rx = rx.clone();
        thread::spawn(move || {
            loop {
                let job = rx.lock().unwrap().recv();
                match job {
                    Ok(job) => job(),
                    Err(_) => return,
                }
            }
        });
    }
    tx
});

static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into()
});

async fn in_pool<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = oneshot::channel();
    let job: Job = Box::new(move || {
        let _ = tx.send(work());
    });
    POOL.send(job).ok()?;
    rx.await.ok()
}

fn open(source: &Source) -> Option<Box<dyn BufRead>> {
    let reader: Box<dyn Read> = match source {
        Source::File(path) => Box::new(File::open(path).ok()?),
        Source::Url(url) => Box::new(HTTP.get(url).call().ok()?.into_body().into_reader()),
    };
    Some(Box::new(BufReader::new(reader.take(MAX_PREVIEW))))
}

fn texture(img: image::RgbaImage) -> gdk::Texture {
    let (w, h) = img.dimensions();
    gdk::MemoryTexture::new(
        w as i32,
        h as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_owned(img.into_raw()),
        w as usize * 4,
    )
    .upcast()
}

/// `GifDecoder` exige `Seek` sans s'en servir pour lire la première image.
struct Forward(Box<dyn BufRead>);

impl Read for Forward {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}
impl BufRead for Forward {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.0.fill_buf()
    }
    fn consume(&mut self, n: usize) {
        self.0.consume(n);
    }
}
impl Seek for Forward {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

fn brightness(img: &image::RgbaImage) -> u32 {
    let (mut sum, mut count) = (0, 0);
    for p in img.pixels().step_by(97) {
        sum += p.0[..3].iter().map(|c| u32::from(*c)).sum::<u32>() / 3;
        count += 1;
    }
    sum / count.max(1)
}

fn decode_still(mut reader: Box<dyn BufRead>) -> Option<gdk::Texture> {
    let img = if reader.fill_buf().ok()?.starts_with(b"GIF8") {
        // Lecture en flux : le reste du GIF n'est pas téléchargé. Les premières images
        // trop sombres (fondu d'ouverture) sont sautées.
        let mut best = None;
        for frame in GifDecoder::new(Forward(reader))
            .ok()?
            .into_frames()
            .take(40)
        {
            let Ok(frame) = frame else { break };
            let frame = frame.into_buffer();
            let light = brightness(&frame);
            if best.as_ref().is_none_or(|(l, _)| light > *l) {
                best = Some((light, frame));
            }
            if light > 24 {
                break;
            }
        }
        DynamicImage::from(best?.1)
    } else {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).ok()?;
        image::load_from_memory(&bytes).ok()?
    };
    let img = if img.width() > 480 {
        img.thumbnail(480, 480)
    } else {
        img
    };
    Some(texture(img.into_rgba8()))
}

fn decode_frames(mut reader: Box<dyn BufRead>) -> Vec<(gdk::Texture, Duration)> {
    let mut bytes = Vec::new();
    if !reader.fill_buf().is_ok_and(|b| b.starts_with(b"GIF8"))
        || reader.read_to_end(&mut bytes).is_err()
    {
        return vec![];
    }
    let Ok(decoder) = GifDecoder::new(Cursor::new(bytes)) else {
        return vec![];
    };
    decoder
        .into_frames()
        .map_while(Result::ok)
        .map(|frame| {
            let delay = Duration::from(frame.delay()).max(Duration::from_millis(20));
            (texture(frame.into_buffer()), delay)
        })
        .collect()
}

pub fn cover_picture() -> gtk::Picture {
    gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .css_classes(["shot"])
        .build()
}

/// L'image est posée en surcouche pour que sa taille n'influence pas la mise en page.
pub fn framed(picture: &gtk::Picture, width: i32, height: i32) -> gtk::Overlay {
    let space = gtk::Box::builder()
        .width_request(width)
        .height_request(height)
        .hexpand(true)
        .build();
    let overlay = gtk::Overlay::builder()
        .child(&space)
        .overflow(gtk::Overflow::Hidden)
        .build();
    overlay.add_overlay(picture);
    overlay
}

impl Card {
    pub fn new(id: String, title: String, tooltip: &str, source: Source) -> Rc<Self> {
        let picture = cover_picture();
        let overlay = framed(&picture, 190, 170);
        let caption = gtk::Label::builder()
            .label(&title)
            .ellipsize(pango::EllipsizeMode::End)
            .xalign(0.0)
            .valign(gtk::Align::End)
            .css_classes(["caption"])
            .build();
        overlay.add_overlay(&caption);
        let badge = gtk::Label::builder()
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(10)
            .margin_top(10)
            .css_classes(["badge"])
            .visible(false)
            .build();
        overlay.add_overlay(&badge);
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .width_request(32)
            .height_request(32)
            .hexpand(true)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let loading = gtk::Box::builder()
            .css_classes(["loading"])
            .visible(false)
            .build();
        loading.append(&spinner);
        overlay.add_overlay(&loading);

        let button = gtk::Button::builder()
            .child(&overlay)
            .css_classes(["card"])
            .overflow(gtk::Overflow::Hidden)
            .tooltip_text(tooltip)
            .build();
        let card = Rc::new(Self {
            id,
            title,
            source,
            button,
            picture,
            still: RefCell::default(),
            badge,
            loading,
            hover: Cell::new(0),
        });

        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(&card);
        motion.connect_enter(move |_, _, _| {
            if let Some(card) = weak.upgrade() {
                animate(card);
            }
        });
        let weak = Rc::downgrade(&card);
        motion.connect_leave(move |_| {
            if let Some(card) = weak.upgrade() {
                card.hover.set(card.hover.get().wrapping_add(1));
                card.picture.set_paintable(card.still.borrow().as_ref());
            }
        });
        card.button.add_controller(motion);
        card
    }

    /// Charge l'aperçu fixe, sauf si `turn` a changé entre-temps (nouvelle recherche).
    pub async fn load(&self, turn: Option<(Arc<AtomicU32>, u32)>) {
        let source = self.source.clone();
        let still = in_pool(move || {
            if turn.is_some_and(|(now, then)| now.load(Ordering::Relaxed) != then) {
                return None;
            }
            decode_still(open(&source)?)
        })
        .await
        .flatten();
        if let Some(still) = still {
            self.picture.set_paintable(Some(&still));
            *self.still.borrow_mut() = Some(still);
        }
    }

    pub fn set_class(&self, name: &str, on: bool) {
        if on {
            self.button.add_css_class(name);
        } else {
            self.button.remove_css_class(name);
        }
    }

    pub fn set_badge(&self, text: &str, bad: bool) {
        self.badge.set_label(text);
        self.badge.set_visible(!text.is_empty());
        if bad {
            self.badge.add_css_class("bad");
        } else {
            self.badge.remove_css_class("bad");
        }
    }
}

/// Joue le GIF d'aperçu tant que la souris reste sur la carte.
fn animate(card: Rc<Card>) {
    let turn = card.hover.get().wrapping_add(1);
    card.hover.set(turn);
    glib::spawn_future_local(async move {
        // Évite de charger tous les GIF que la souris ne fait que traverser.
        glib::timeout_future(Duration::from_millis(180)).await;
        if card.hover.get() != turn {
            return;
        }
        let source = card.source.clone();
        let frames = in_pool(move || open(&source).map(decode_frames).unwrap_or_default())
            .await
            .unwrap_or_default();
        if frames.len() < 2 {
            return;
        }
        for (frame, delay) in frames.iter().cycle() {
            if card.hover.get() != turn || !card.button.is_mapped() {
                return;
            }
            card.picture.set_paintable(Some(frame));
            glib::timeout_future(*delay).await;
        }
    });
}
