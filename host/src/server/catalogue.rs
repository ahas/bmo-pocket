//! The catalogue's routes, on the control socket and under the console face alike (docs/api.md, 「The catalogue」):
//! each asks its own of the caller, since the host's other removals ask an administrator.

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{DefaultBodyLimit, Extension, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bmo_pocket_client::catalogue::{
  CatalogueApp, CatalogueApprove, CatalogueBuiltin, CatalogueInstalledList, CatalogueList,
  CatalogueListingEdit, CataloguePromote, CataloguePromotions, CatalogueRecall, CatalogueSeen,
  CatalogueShare, CatalogueSource, CatalogueText, CatalogueUnitSwitch, ItemReceiver,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use super::{Caller, bearer, mark_taken, method_not_allowed, refused_for, relation_for};
use crate::account::{Admission, HOST, subject_of};
use crate::catalogue::judge::{Judge, Reader};
use crate::catalogue::refused::Refused;
use crate::catalogue::shop::Shop;
use crate::catalogue::{copies, keep, promotions, publish, receiver, sharing, store, texts, view};
use crate::error::HostError;
use crate::handler::Host;
use crate::records::Records;

#[path = "catalogue_sources.rs"]
mod sources;

/// The most bytes a catalogue's body holds: a bundle with its pictures.
pub(super) const BODY_MOST: usize = 128 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Gate {
  records: Arc<Records>,
  host: Arc<Host>,
  token: Arc<str>,
}

impl IntoResponse for Refused {
  fn into_response(self) -> Response {
    (self.status, Json(json!({ "code": self.code, "error": self.message }))).into_response()
  }
}

pub(super) fn routes(records: Arc<Records>, host: Arc<Host>, token: &str) -> Router {
  let gate = Gate {
    records,
    host,
    token: Arc::from(token),
  };

  Router::new()
    .route("/catalogue/{account}", get(list))
    .route("/catalogue/{account}/installed", get(installed))
    .route("/catalogue/{account}/apps/{appId}/source", get(source))
    .route("/catalogue/{account}/apps/{appId}/pictures/{sha256}", get(picture))
    .route("/catalogue/{account}/seen", post(seen))
    .route("/catalogue/{account}/keep", post(kept))
    .route("/catalogue/{account}/apps", post(share))
    .route("/catalogue/{account}/apps/{appId}/install", post(install).delete(uninstall))
    .route("/catalogue/{account}/apps/{appId}/update", post(update))
    .route("/catalogue/{account}/apps/{appId}/clone", post(adopt))
    .route("/catalogue/{account}/apps/{appId}/units/{unit}", post(switch_unit))
    .route("/catalogue/{account}/apps/{appId}/recall", post(recall))
    .route("/catalogue/{account}/apps/{appId}/withdraw", post(withdraw))
    .route("/catalogue/{account}/apps/{appId}/approve", post(approve))
    .route("/catalogue/{account}/apps/{appId}/promote", post(promote))
    .route("/catalogue/{account}/apps/{appId}/text", post(text))
    .route("/catalogue/{account}/apps/{appId}/listing", post(listing))
    .route("/catalogue/{account}/apps/{appId}/translate", post(translate))
    .route("/catalogue/{account}/builtins/{name}", post(builtin))
    .route("/catalogue-promotions", get(requests))
    .merge(sources::routes())
    .route_layer(middleware::from_fn_with_state(gate.clone(), authorise))
    .layer(DefaultBodyLimit::max(BODY_MOST))
    .method_not_allowed_fallback(method_not_allowed)
    .with_state(gate)
}

// The person a caller names beside its token.
fn named(headers: &HeaderMap) -> Option<&str> {
  headers.get(bmo_console_face::OWNER_KEY_HEADER).and_then(|value| value.to_str().ok())
}

// The refusal where the account service does not answer that the key's unit holds what was asked.
fn unheld(admission: Option<Admission>) -> Option<Option<Response>> {
  match admission {
    None | Some(Admission::Unknown) => Some(Some(HostError::UnknownToken.into_response())),
    Some(Admission::Held(_)) => None,
    Some(Admission::Refused) => Some(None),
    Some(Admission::Unchecked(why)) => {
      eprintln!("catalogue: a caller's key was not checked: {why}");
      Some(Some(Refused::unchecked().into_response()))
    }
  }
}

// A unit's key asked for what the route takes on the host.
async fn on_host(host: &Host, key: &str, relation: &str) -> Option<Response> {
  let refused = unheld(host.account.admit(key, relation, HOST, None).await)?;

  Some(refused.unwrap_or_else(|| HostError::KeyNotHeld(relation.to_owned()).into_response()))
}

// A key taken on the host asked whether its unit acts for the person of the path's account, and they may.
async fn on_account(host: &Host, key: &str, account: &str) -> Option<Response> {
  let Some(person) = subject_of(account) else {
    return Some(Refused::bad(format!("{account:?} is no account")).into_response());
  };
  let object = format!("pocket/session:{account}");

  match unheld(host.account.admit(key, "member", &object, Some(&person)).await)? {
    Some(refused) => Some(refused),
    None => Some(refused_for(host, key, &person).await.into_response()),
  }
}

// The account a catalogue's path names, none where it names none.
fn account_in(path: &str) -> Option<&str> {
  path.strip_prefix("/catalogue/")?.split('/').next()
}

// What stands against an admitted caller: a person named beside it who is not the path's account, or no receiver.
fn refused_admitted(gate: &Gate, headers: &HeaderMap, account: Option<&str>) -> Option<Response> {
  if let (Some(person), Some(account)) = (named(headers), account)
    && person != account
  {
    let refused = Refused::forbidden("The signed-in person acts on their own account's catalogue alone");

    return Some(refused.into_response());
  }

  if data_root(&gate.host).ok().and_then(|root| receiver::kept(&root)).is_none() {
    let refused = Refused::no_receiver("No receiver of installed items is registered with this host");

    return Some(refused.into_response());
  }

  None
}

// The caller is the issuer, the console, a session on its own account or a unit that acts for the path's account;
// a person named beside any of them is that account; and a receiver stands, else whoever asks goes on where the
// catalogue was served before. Every answer given once a unit's key is taken on the host says so, unless it refuses
// the key for what it holds.
async fn authorise(State(gate): State<Gate>, mut request: Request, next: Next) -> Response {
  let Some(token) = bearer(&request) else {
    return HostError::NoToken.into_response();
  };
  let account = account_in(request.uri().path()).map(str::to_owned);
  let session = gate.records.get(token).map(|(_, session)| session);
  let caller = if token == &*gate.token {
    Caller::Issuer
  } else if let Some(session) = session {
    gate.host.account.renew(&session).await;

    if session.owner_account.is_none() || session.owner_account != account {
      return Refused::forbidden("A session reads its own account's catalogue alone").into_response();
    }

    Caller::Session(session)
  } else {
    if let Some(refused) = on_host(&gate.host, token, relation_for(request.method())).await {
      return refused;
    }

    if let Some(account) = &account
      && let Some(refused) = on_account(&gate.host, token, account).await
    {
      return mark_taken(refused);
    }

    Caller::Keyed(token.to_owned())
  };
  let keyed = matches!(caller, Caller::Keyed(_));
  let answer = match refused_admitted(&gate, request.headers(), account.as_deref()) {
    Some(refused) => refused,
    None => {
      request.extensions_mut().insert(caller);
      next.run(request).await
    }
  };

  if keyed { mark_taken(answer) } else { answer }
}

fn data_root(host: &Host) -> Result<PathBuf, Refused> {
  host
    .placed
    .registry
    .as_ref()
    .and_then(|registry| registry.data_root())
    .map(PathBuf::from)
    .ok_or_else(|| Refused::failed("the host serves no registry"))
}

#[derive(Deserialize)]
struct Asked {
  company: Option<String>,
  version: Option<String>,
}

// The query and the reader the path's account and the company it names make.
async fn reading<'a>(
  gate: &'a Gate,
  account: &str,
  asked: Result<Query<Asked>, QueryRejection>,
) -> Result<(Judge<'a>, PathBuf, Reader, Option<String>), Refused> {
  let Query(asked) = asked.map_err(|why| Refused::bad(why.body_text()))?;
  let company = asked
    .company
    .map(|company| company.trim().parse().map_err(|_| Refused::bad("company is a unit's id")))
    .transpose()?;
  let judge = Judge::of(&gate.host.account)?;
  let reader = judge.reader(account, company).await?;

  Ok((judge, data_root(&gate.host)?, reader, asked.version))
}

async fn list(
  State(gate): State<Gate>,
  Path(account): Path<String>,
  asked: Result<Query<Asked>, QueryRejection>,
) -> Result<Json<CatalogueList>, Refused> {
  let (judge, root, reader, _) = reading(&gate, &account, asked).await?;

  let listed = view::list(judge, &root, &reader).await?;

  sources::look_behind(&gate, &root, &reader);
  Ok(Json(listed))
}

async fn installed(
  State(gate): State<Gate>,
  Path(account): Path<String>,
) -> Result<Json<CatalogueInstalledList>, Refused> {
  let person = account.parse().map_err(|_| Refused::bad(format!("{account:?} is no account")))?;

  Judge::of(&gate.host.account)?.ready(person).await?;

  let root = data_root(&gate.host)?;
  let items = view::blocking(move || view::installed(&root, &account)).await?;

  Ok(Json(CatalogueInstalledList { items }))
}

async fn source(
  State(gate): State<Gate>,
  Path((account, app)): Path<(String, String)>,
  asked: Result<Query<Asked>, QueryRejection>,
) -> Result<Json<CatalogueSource>, Refused> {
  let (judge, root, reader, version) = reading(&gate, &account, asked).await?;

  view::source(judge, &root, &reader, &app, version.as_deref()).await.map(Json)
}

async fn picture(
  State(gate): State<Gate>,
  Path((account, app, sha256)): Path<(String, String, String)>,
  asked: Result<Query<Asked>, QueryRejection>,
) -> Result<Response, Refused> {
  if !store::is_hash(&sha256) {
    return Err(Refused::bad("sha256 is 64 lower-case hex digits"));
  }

  let (judge, root, reader, _) = reading(&gate, &account, asked).await?;
  let (kind, bytes) = view::picture(judge, &root, &reader, &app, &sha256).await?;
  picture_answer(&kind, bytes)
}

// A picture's bytes under its type, one of those a picture is served as. An SVG opened by its own address runs
// nothing under these headers.
fn picture_answer(kind: &str, bytes: Vec<u8>) -> Result<Response, Refused> {
  let kind = ["image/png", "image/jpeg", "image/svg+xml"]
    .into_iter()
    .find(|one| *one == kind)
    .map(HeaderValue::from_static)
    .ok_or_else(|| Refused::failed("the picture's type does not read"))?;
  let headers = [
    (header::CONTENT_TYPE, kind),
    (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    (
      header::CONTENT_SECURITY_POLICY,
      HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
    ),
    (header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable")),
  ];

  Ok((headers, bytes).into_response())
}

async fn seen(
  State(gate): State<Gate>,
  Path(account): Path<String>,
  asked: Result<Query<Asked>, QueryRejection>,
) -> Result<Json<CatalogueSeen>, Refused> {
  let (_, root, reader, _) = reading(&gate, &account, asked).await?;

  view::blocking(move || view::seen(&root, &reader))
    .await
    .map(|at| Json(CatalogueSeen { at }))
}

// A change goes on to its end where the caller hangs up, so nothing placed is left unrecorded.
async fn finished<T: Send + 'static>(
  work: impl Future<Output = Result<T, Refused>> + Send + 'static,
) -> Result<T, Refused> {
  tokio::spawn(work).await.map_err(|why| Refused::failed(why.to_string()))?
}

// What a change is done with, and who asks it.
async fn changing(
  gate: &Gate,
  account: &str,
  asked: Result<Query<Asked>, QueryRejection>,
) -> Result<(Shop, Reader), Refused> {
  let (_, root, reader, _) = reading(gate, account, asked).await?;

  Ok((Shop::new(gate.host.clone(), root), reader))
}

// A body as it was sent, an empty one read as an empty object.
fn body<T: DeserializeOwned>(bytes: &Bytes) -> Result<T, Refused> {
  let bytes: &[u8] = if bytes.is_empty() { b"{}" } else { bytes };

  serde_json::from_slice(bytes).map_err(|why| Refused::bad(format!("the body does not read: {why}")))
}

type Named = Path<(String, String)>;
type Changed = Result<Json<CatalogueApp>, Refused>;
type Company = Result<Query<Asked>, QueryRejection>;

async fn share(
  State(gate): State<Gate>,
  Path(account): Path<String>,
  asked: Company,
  sent: Bytes,
) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;

  let share = body::<CatalogueShare>(&sent)?;

  finished(async move { publish::share(&shop, &reader, &share).await }).await.map(Json)
}

async fn install(State(gate): State<Gate>, Path((account, app)): Named, asked: Company) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;

  finished(async move { copies::install(&shop, &reader, &app).await }).await.map(Json)
}

async fn update(State(gate): State<Gate>, Path((account, app)): Named, asked: Company) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;

  finished(async move { copies::update(&shop, &reader, &app).await }).await.map(Json)
}

async fn uninstall(State(gate): State<Gate>, Path((account, app)): Named, asked: Company) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;

  finished(async move { copies::uninstall(&shop, &reader, &app).await }).await.map(Json)
}

async fn adopt(State(gate): State<Gate>, Path((account, app)): Named, asked: Company) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;

  finished(async move { copies::adopt(&shop, &reader, &app).await }).await.map(Json)
}

async fn switch_unit(
  State(gate): State<Gate>,
  Path((account, app, unit)): Path<(String, String, String)>,
  asked: Company,
  sent: Bytes,
) -> Changed {
  let unit: i64 = unit.trim().parse().map_err(|_| Refused::bad("unit is a unit's id"))?;
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let switch: CatalogueUnitSwitch = body(&sent)?;

  sharing::switch_unit(&shop, &reader, &app, unit, switch.on, switch.lock).await.map(Json)
}

async fn recall(
  State(gate): State<Gate>,
  Path((account, app)): Named,
  asked: Company,
  sent: Bytes,
) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let recall: CatalogueRecall = body(&sent)?;

  sharing::recall(&shop, &reader, &app, recall.unit).await.map(Json)
}

async fn withdraw(State(gate): State<Gate>, Path((account, app)): Named, asked: Company) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;

  sharing::withdraw(&shop, &reader, &app).await.map(Json)
}

async fn approve(
  State(gate): State<Gate>,
  Path((account, app)): Named,
  asked: Company,
  sent: Bytes,
) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let approve: CatalogueApprove = body(&sent)?;

  sharing::approve(&shop, &reader, &app, approve.version.trim()).await.map(Json)
}

async fn promote(
  State(gate): State<Gate>,
  Path((account, app)): Named,
  asked: Company,
  sent: Bytes,
) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let promote: CataloguePromote = body(&sent)?;

  sharing::promote(&shop, &reader, &app, promote.note.trim()).await.map(Json)
}

async fn text(
  State(gate): State<Gate>,
  Path((account, app)): Named,
  asked: Company,
  sent: Bytes,
) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let text: CatalogueText = body(&sent)?;
  let (title, description) = (text.title.as_deref(), text.description.as_deref());

  texts::text(&shop, &reader, &app, text.locale.trim(), title, description)
    .await
    .map(Json)
}

async fn listing(
  State(gate): State<Gate>,
  Path((account, app)): Named,
  asked: Company,
  sent: Bytes,
) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let edit: CatalogueListingEdit = body(&sent)?;

  texts::set_listing(&shop, &reader, &app, &edit).await.map(Json)
}

async fn translate(State(gate): State<Gate>, Path((account, app)): Named, asked: Company) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;

  texts::translate(&shop, &reader, &app).await.map(Json)
}

async fn builtin(
  State(gate): State<Gate>,
  Path((account, name)): Named,
  asked: Company,
  sent: Bytes,
) -> Changed {
  let (shop, reader) = changing(&gate, &account, asked).await?;
  let switch: CatalogueBuiltin = body(&sent)?;

  sharing::switch_builtin(&shop, &reader, name.trim(), switch.unit, switch.on)
    .await
    .map(Json)
}

// The account's copies kept now; answered once the keeping is over, its lessons and voices left to settle.
async fn kept(State(gate): State<Gate>, Path(account): Path<String>) -> Result<StatusCode, Refused> {
  let person = account.parse().map_err(|_| Refused::bad(format!("{account:?} is no account")))?;

  Judge::of(&gate.host.account)?.ready(person).await?;
  let shop = Shop::new(gate.host.clone(), data_root(&gate.host)?);

  finished(async move { keep::keep(&shop, &account).await }).await?;
  Ok(StatusCode::NO_CONTENT)
}

// The requests to make a plugin a platform app: a platform administrator's, or the calling service's own reading.
async fn requests(
  State(gate): State<Gate>,
  headers: HeaderMap,
) -> Result<Json<CataloguePromotions>, Refused> {
  if let Some(person) = named(&headers) {
    let judge = Judge::of(&gate.host.account)?;
    let person = person.parse().map_err(|_| Refused::bad(format!("{person:?} is no account")))?;

    judge.ready(person).await?;

    if !judge.is_admin(person).await? {
      return Err(Refused::forbidden(
        "The requests to make an app a platform app are a platform administrator's",
      ));
    }
  }

  let root = data_root(&gate.host)?;
  let found = view::blocking(move || Ok(promotions(&root))).await?;

  serde_json::from_value(json!({ "items": found }))
    .map(Json)
    .map_err(|why| Refused::failed(format!("a request does not read: {why}")))
}

/// `PUT /item-receiver`: the issuer's alone.
pub(super) async fn item_receiver(
  State(control): State<super::Control>,
  Extension(caller): Extension<Caller>,
  body: Bytes,
) -> Result<StatusCode, HostError> {
  caller.issuer()?;

  let asked: ItemReceiver =
    serde_json::from_slice(&body).map_err(|why| HostError::MalformedRequest(why.to_string()))?;

  if let Some(why) = receiver::fault(&asked.address) {
    return Err(HostError::MalformedRequest(why));
  }

  let root = data_root(&control.host).map_err(|why| HostError::Unwritable(why.message))?;

  receiver::keep(&root, &asked).map_err(HostError::Unwritable)?;
  Ok(StatusCode::NO_CONTENT)
}
