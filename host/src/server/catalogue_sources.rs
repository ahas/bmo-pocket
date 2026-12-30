//! The catalogue's routes of what stands outside it: repositories, the public lists and their setting, and outside
//! registries (docs/api.md, 「The catalogue」).

use std::collections::HashMap;
use std::path::Path as Folder;

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use bmo_pocket_client::catalogue::{
  CatalogueApp, CatalogueGithub, CatalogueIndexes, CataloguePreview, CataloguePublicPage,
  CatalogueRegistries, CatalogueRegistryHits, CatalogueRegistryPick, CatalogueRegistryPreview,
};

use super::{Asked, Gate, body, changing, data_root, finished, named, picture_answer};
use crate::catalogue::judge::{Judge, Reader};
use crate::catalogue::refused::Refused;
use crate::catalogue::registries::{self, Registry};
use crate::catalogue::shop::Shop;
use crate::catalogue::{Catalogue, github, public_lists, store, view};
use crate::server::Caller;

pub(super) fn routes() -> Router<Gate> {
  Router::new()
    .route("/catalogue/{account}/github/preview", post(preview))
    .route("/catalogue/{account}/github/install", post(install))
    .route("/catalogue/{account}/public", get(search))
    .route("/catalogue/{account}/public/pictures/{sha256}", get(picture))
    .route("/catalogue/{account}/registries", get(attached))
    .route("/catalogue/{account}/registries/{registry}/search", get(registry_search))
    .route("/catalogue/{account}/registries/{registry}/preview", post(registry_preview))
    .route("/catalogue/{account}/registries/{registry}/install", post(registry_install))
    .route("/catalogue-lists", get(lists).put(write_lists))
}

/// The looks upstream of what the reader's catalogue installed from outside, begun where they have fallen behind.
pub(super) fn look_behind(gate: &Gate, root: &Folder, reader: &Reader) {
  let Ok(catalogue) = Catalogue::of(root, &reader.company().to_string()) else {
    return;
  };
  let (upstreams, root) = (gate.host.upstreams.clone(), root.to_owned());

  tokio::spawn(async move {
    let kept = catalogue.clone();
    let Ok(records) = view::blocking(move || Ok(kept.list())).await else {
      return;
    };

    github::look_behind(&root, &upstreams, &catalogue, &records);
    registries::look_behind(&upstreams, &catalogue, &records);
  });
}

type Company = Result<Query<Asked>, QueryRejection>;

// Whether the caller may name the road a review is asked on: the service's own call, or a platform administrator's,
// so no member picks a lax reviewer.
async fn may_name_road(shop: &Shop, caller: &Caller, headers: &HeaderMap) -> Result<(), Refused> {
  let person = match (named(headers), caller) {
    (Some(person), _) => Some(person.to_owned()),
    (None, Caller::Session(session)) => Some(session.owner_account.clone().unwrap_or_default()),
    (None, _) => None,
  };
  let allowed = match person {
    None => true,
    Some(person) => match person.parse() {
      Ok(person) => shop.judge()?.is_admin(person).await?,
      Err(_) => false,
    },
  };

  if allowed {
    Ok(())
  } else {
    Err(Refused::forbidden("Only a platform administrator names the road of a review."))
  }
}

async fn preview(
  State(gate): State<Gate>,
  Path(account): Path<String>,
  asked: Company,
  sent: Bytes,
) -> Result<Json<CataloguePreview>, Refused> {
  let (shop, _) = changing(&gate, &account, asked).await?;
  let asked: CatalogueGithub = body(&sent)?;

  github::preview(&shop, &asked.url).await.map(Json)
}

async fn install(
  State(gate): State<Gate>,
  Extension(caller): Extension<Caller>,
  headers: HeaderMap,
  Path(account): Path<String>,
  asked: Company,
  sent: Bytes,
) -> Result<Json<CatalogueApp>, Refused> {
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let asked: CatalogueGithub = body(&sent)?;

  if let Some(road) = &asked.review_road {
    may_name_road(&shop, &caller, &headers).await?;

    if road.provider.trim().is_empty() || road.model.trim().is_empty() {
      return Err(Refused::bad("A review's road names its provider and its model."));
    }
  }

  finished(async move { github::install(&shop, &reader, &asked).await }).await.map(Json)
}

async fn search(
  State(gate): State<Gate>,
  Path(account): Path<String>,
  asked: Company,
  Query(query): Query<HashMap<String, String>>,
) -> Result<Json<CataloguePublicPage>, Refused> {
  let search =
    public_lists::Search::read(|name| query.get(name).cloned()).map_err(|(_, why)| Refused::bad(why))?;
  let (shop, _) = changing(&gate, &account, asked).await?;

  public_lists::search(&shop, &search).await.map(Json)
}

async fn picture(
  State(gate): State<Gate>,
  Path((account, sha256)): Path<(String, String)>,
  asked: Company,
) -> Result<Response, Refused> {
  if !store::is_hash(&sha256) {
    return Err(Refused::bad("sha256 is 64 lower-case hex digits"));
  }

  let (shop, _) = changing(&gate, &account, asked).await?;
  let (kind, bytes) = public_lists::picture(&shop, &sha256)
    .await?
    .ok_or_else(|| Refused::not_found("no picture of this hash is kept"))?;

  picture_answer(&kind, bytes)
}

async fn attached(
  State(gate): State<Gate>,
  Path(account): Path<String>,
  asked: Company,
) -> Result<Json<CatalogueRegistries>, Refused> {
  let (shop, reader) = changing(&gate, &account, asked).await?;

  registries::list(&shop, &reader).await.map(Json)
}

fn registry_of(id: &str) -> Result<Registry, Refused> {
  Registry::of(id.trim()).ok_or_else(|| Refused::not_found(format!("{id:?} is no registry of the store")))
}

#[derive(serde::Deserialize)]
struct Wanted {
  q: Option<String>,
  cursor: Option<String>,
}

async fn registry_search(
  State(gate): State<Gate>,
  Path((account, registry)): Path<(String, String)>,
  asked: Company,
  Query(query): Query<Wanted>,
) -> Result<Json<CatalogueRegistryHits>, Refused> {
  let registry = registry_of(&registry)?;
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let (words, cursor) = (query.q.unwrap_or_default(), query.cursor);

  registries::search(&shop, &reader, registry, &words, cursor.as_deref()).await.map(Json)
}

async fn registry_preview(
  State(gate): State<Gate>,
  Path((account, registry)): Path<(String, String)>,
  asked: Company,
  sent: Bytes,
) -> Result<Json<CatalogueRegistryPreview>, Refused> {
  let registry = registry_of(&registry)?;
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let pick: CatalogueRegistryPick = body(&sent)?;

  registries::preview(&shop, &reader, registry, &pick).await.map(Json)
}

async fn registry_install(
  State(gate): State<Gate>,
  Path((account, registry)): Path<(String, String)>,
  asked: Company,
  sent: Bytes,
) -> Result<Json<CatalogueApp>, Refused> {
  let registry = registry_of(&registry)?;
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let pick: CatalogueRegistryPick = body(&sent)?;

  finished(async move { registries::install(&shop, &reader, registry, &pick).await })
    .await
    .map(Json)
}

// The list setting is a platform administrator's, or the calling service's own.
async fn may_set_lists(gate: &Gate, headers: &HeaderMap) -> Result<std::path::PathBuf, Refused> {
  if let Some(person) = named(headers) {
    let judge = Judge::of(&gate.host.account)?;
    let person = person.parse().map_err(|_| Refused::bad(format!("{person:?} is no account")))?;

    judge.ready(person).await?;

    if !judge.is_admin(person).await? {
      return Err(Refused::forbidden("The public plugin lists are a platform administrator's"));
    }
  }

  data_root(&gate.host)
}

async fn lists(State(gate): State<Gate>, headers: HeaderMap) -> Result<Json<CatalogueIndexes>, Refused> {
  let root = may_set_lists(&gate, &headers).await?;

  view::blocking(move || store::lists(&root).map_err(Refused::failed)).await.map(Json)
}

// The setting written whole, `null` returning to the default.
async fn write_lists(
  State(gate): State<Gate>,
  headers: HeaderMap,
  sent: Bytes,
) -> Result<Json<CatalogueIndexes>, Refused> {
  let root = may_set_lists(&gate, &headers).await?;
  let asked: Option<CatalogueIndexes> =
    serde_json::from_slice(&sent).map_err(|why| Refused::bad(format!("the body does not read: {why}")))?;

  if asked.as_ref().is_some_and(|asked| !public_lists::holds_setting(asked)) {
    return Err(Refused::bad(
      "The lists are at most ten, each a GitHub repository or an https .json address named once and on or off, \
       with blocked owners or <owner>/<name> repositories; or null.",
    ));
  }

  view::blocking(move || {
    public_lists::write_setting(&root, asked.as_ref()).map_err(Refused::failed)?;
    store::lists(&root).map_err(Refused::failed)
  })
  .await
  .map(Json)
}
