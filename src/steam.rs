//! Accès au Workshop par le client Steam déjà connecté (Steamworks).
use futures_channel::oneshot;
use steamworks::{AppIDs, AppId, Client, ItemState, PublishedFileId, UGCQueryType, UGCType};

const APP: AppId = AppId(431960);

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub kind: &'static str,
    pub size: u32,
    pub preview: String,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Sort {
    Trend,
    Popular,
    Rated,
    Recent,
}

pub struct Search {
    pub text: String,
    pub sort: Sort,
    pub kind: Option<&'static str>,
    pub genre: Option<&'static str>,
    pub page: u32,
}

pub enum Progress {
    Waiting,
    Percent(u32),
    Done,
}

pub struct Steam(Client);

impl Steam {
    /// Tant que la connexion existe, Steam considère que Wallpaper Engine est lancé.
    pub fn connect() -> Result<Self, String> {
        Client::init_app(APP)
            .map(Self)
            .map_err(|e| format!("Steam ne répond pas, est-il lancé et connecté ? ({e})"))
    }

    pub fn poll(&self) {
        self.0.run_callbacks();
    }

    pub async fn search(&self, search: Search) -> Result<(Vec<Item>, u32), String> {
        let order = match search.sort {
            Sort::Trend if !search.text.is_empty() => UGCQueryType::RankedByTextSearch,
            Sort::Trend => UGCQueryType::RankedByTrend,
            Sort::Popular => UGCQueryType::RankedByTotalUniqueSubscriptions,
            Sort::Rated => UGCQueryType::RankedByVote,
            Sort::Recent => UGCQueryType::RankedByPublicationDate,
        };
        let ids = AppIDs::Both {
            creator: APP,
            consumer: APP,
        };
        let mut query = self
            .0
            .ugc()
            .query_all(order, UGCType::Items, ids, search.page)
            .map_err(|_| "requête refusée par Steam".to_string())?
            .set_allow_cached_response(120)
            .add_required_tag("Wallpaper")
            .add_required_tag("Everyone")
            // Types que linux-wallpaperengine n'affiche pas correctement.
            .add_excluded_tag("Web")
            .add_excluded_tag("Application");
        // Steam refuse ce réglage (et le crate panique) pour les autres tris.
        if matches!(order, UGCQueryType::RankedByTrend) {
            query = query.set_ranked_by_trend_days(7);
        }
        for tag in [search.kind, search.genre].into_iter().flatten() {
            query = query.add_required_tag(tag);
        }
        if !search.text.is_empty() {
            query = query.set_search_text(&search.text);
        }
        let (tx, rx) = oneshot::channel();
        query.fetch(move |results| {
            let _ = tx.send(match results {
                Ok(r) => {
                    let items = (0..r.returned_results())
                        .filter_map(|i| {
                            let item = r.get(i)?;
                            Some(Item {
                                id: item.published_file_id.0.to_string(),
                                kind: if item.tags.iter().any(|t| t == "Video") {
                                    "Vidéo"
                                } else {
                                    "Scène"
                                },
                                title: item.title,
                                size: item.file_size,
                                preview: r.preview_url(i)?,
                            })
                        })
                        .collect();
                    Ok((items, r.total_results()))
                }
                Err(e) => Err(format!("recherche impossible : {e}")),
            });
        });
        rx.await.map_err(|_| "recherche interrompue".to_string())?
    }

    pub async fn subscribe(&self, id: &str) -> Result<(), String> {
        let file = file_id(id)?;
        let (tx, rx) = oneshot::channel();
        self.0.ugc().subscribe_item(file, move |r| {
            let _ = tx.send(r.map_err(|e| format!("abonnement refusé : {e}")));
        });
        rx.await
            .map_err(|_| "abonnement interrompu".to_string())??;
        self.0.ugc().download_item(file, true);
        Ok(())
    }

    pub fn progress(&self, id: &str) -> Progress {
        let Ok(file) = file_id(id) else {
            return Progress::Waiting;
        };
        let state = self.0.ugc().item_state(file);
        let pending =
            ItemState::DOWNLOADING | ItemState::DOWNLOAD_PENDING | ItemState::NEEDS_UPDATE;
        if state.contains(ItemState::INSTALLED) && !state.intersects(pending) {
            return Progress::Done;
        }
        match self.0.ugc().item_download_info(file) {
            Some((done, total)) if total > 0 => Progress::Percent((done * 100 / total) as u32),
            _ => Progress::Waiting,
        }
    }
}

fn file_id(id: &str) -> Result<PublishedFileId, String> {
    id.parse()
        .map(PublishedFileId)
        .map_err(|_| format!("identifiant invalide : {id}"))
}
