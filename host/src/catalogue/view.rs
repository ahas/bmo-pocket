//! An item as one reader sees it, the list of those they see and what stands installed for an account
//! (docs/catalogue.md, 「Who sees what」).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bmo_pocket_client::catalogue::{
  CatalogueApp, CatalogueApproval, CatalogueCopy, CatalogueInstalled, CatalogueList, CatalogueMay,
  CatalogueNotice, CatalogueOrigin, CataloguePart, CatalogueRegistryOrigin, CatalogueReview,
  CatalogueServer, CatalogueSource, CatalogueVersion,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::judge::{Asked, Judge, Place, Reader};
use super::refused::Refused;
use super::{
  Catalogue, FALLBACK_LANGUAGE, Install, McpFile, Part, Record, Version, builtins_view, every_catalogue,
  owners, pass, succession,
};

/// The head of the key an MCP server held in a shared plugin stands under.
const PART_KEY_HEAD: &str = "part-";

pub(super) const SKILL: &str = "skill";
pub(super) const MCP: &str = "mcp";
pub(super) const PERSONA: &str = "persona";
pub(super) const SYSTEM_PROMPT: &str = "system-prompt";
pub(super) const MEMORY_PACK: &str = "memory-pack";
pub(super) const VOICE: &str = "voice";

/// The kinds whose whole is a text: nothing of theirs is placed on a PC or written into a folder.
pub(super) const CONTENT: [&str; 4] = [PERSONA, SYSTEM_PROMPT, MEMORY_PACK, VOICE];

/// The settings a copy's offer and install are judged by.
pub(super) const INSTALL: &str = "personal-apps.install";

/// What a copy standing under a shared app's key is: the kind of the item and its titles.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ItemFacts {
  pub kind: String,
  pub title: String,
  pub titles: BTreeMap<String, String>,
}

/// Every company's records under the data root.
pub fn every_record(data_root: &Path) -> Vec<Record> {
  every_catalogue(data_root).iter().flat_map(Catalogue::list).collect()
}

/// The item the account's tool `name` standing under `key` is: found by the record's own key, and for the key an
/// MCP server held in a plugin stands under, by the name among the plugins the account holds.
pub fn item_of_key(records: &[Record], account: &str, key: &str, name: &str) -> Option<ItemFacts> {
  let named = |record: &Record| {
    let installed = record.installs.get(account);
    let installed =
      installed.and_then(|copy| record.versions.iter().find(|one| one.version == copy.version));

    installed.into_iter().chain(record.versions.iter().rev()).find_map(|version| {
      let part = version.parts.iter().find(|part| part.name == name && on_pc(part))?;

      Some((part.clone(), version.parts.len() == 1))
    })
  };
  let (record, held) = if key.starts_with(PART_KEY_HEAD) {
    records
      .iter()
      .filter(|record| record.installs.contains_key(account))
      .find_map(|record| {
        named(record).filter(|(part, _)| part.kind == MCP).map(|held| (record, Some(held)))
      })?
  } else {
    let record = records.iter().find(|record| record.key == key)?;

    (record, named(record))
  };
  let (kind, own) = match held {
    // An item alone is the plugin, whose text its publisher sets.
    Some((part, alone)) => (part.kind, (!alone).then_some(part.titles)),
    None => (record.kind.clone(), None),
  };
  let (title, titles) = match own {
    Some(titles) => {
      let language = record.language.as_deref().unwrap_or(FALLBACK_LANGUAGE);
      let title = titles.get(language).or_else(|| titles.values().next()).cloned();

      (title.unwrap_or_else(|| name.to_owned()), titles)
    }
    None => (record.title.clone(), record.titles.clone()),
  };

  Some(ItemFacts {
    kind,
    title,
    titles,
  })
}

/// Disk work and file locks, off the runtime's own threads.
pub async fn blocking<T: Send + 'static>(
  work: impl FnOnce() -> Result<T, Refused> + Send + 'static,
) -> Result<T, Refused> {
  tokio::task::spawn_blocking(work)
    .await
    .map_err(|why| Refused::failed(why.to_string()))?
}

// What a record's JSON reads as on the wire: the record's own shapes are what callers were answered all along.
fn wire<T: DeserializeOwned>(held: &impl Serialize) -> Result<T, Refused> {
  serde_json::to_value(held)
    .and_then(serde_json::from_value)
    .map_err(|why| Refused::failed(format!("a record does not read: {why}")))
}

pub(super) fn catalogue_of(data_root: &Path, reader: &Reader) -> Result<Catalogue, Refused> {
  Catalogue::of(data_root, &reader.company().to_string()).map_err(Refused::bad)
}

pub(super) fn setting(record: &Record, name: &str) -> String {
  format!("app.{}.{name}", record.key)
}

// The unit the plugin was shared from, the maker's home unit then.
pub(super) fn unit_of(record: &Record) -> i64 {
  record.unit.parse().unwrap_or_default()
}

pub(super) fn targets_of(record: &Record) -> Vec<Value> {
  record.targets.as_array().cloned().unwrap_or_default()
}

pub(super) fn on_pc(part: &Part) -> bool {
  part.kind != SKILL && !CONTENT.contains(&part.kind.as_str())
}

// The name a persona or voice of a plugin goes by once installed.
pub(super) fn piece_of(part: &Part, app_key: &str) -> String {
  if part.path.is_empty() {
    app_key.to_owned()
  } else {
    format!("{app_key}/{}/{}", part.kind, part.name)
  }
}

pub(super) fn part_wire(part: &Part, app_key: &str) -> Result<CataloguePart, Refused> {
  let mut shown: CataloguePart = wire(part)?;

  shown.piece = (part.kind == PERSONA).then(|| piece_of(part, app_key));
  Ok(shown)
}

// Whether a copy moving from one version to another takes on anything its holder has not agreed to: a new item, or
// an item asking for more or running commands on more events.
pub(super) fn grows(from: &Version, to: &Version) -> bool {
  let slot =
    |part: &Part| (if on_pc(part) { "pc".to_owned() } else { part.kind.clone() }, part.name.clone());
  let more = |after: &[String], before: &[String]| after.iter().any(|one| !before.contains(one));
  let asks_more = |after: &super::Permissions, before: &super::Permissions| {
    more(&after.network, &before.network) || more(&after.secrets, &before.secrets)
  };

  asks_more(&to.permissions, &from.permissions)
    || to.parts.iter().any(|part| {
      from
        .parts
        .iter()
        .find(|one| slot(one) == slot(part))
        .is_none_or(|one| asks_more(&part.permissions, &one.permissions) || more(&part.hooks, &one.hooks))
    })
}

pub(super) fn approved(version: &Version) -> bool {
  !version.approval.required || version.approval.by.is_some()
}

// Whether a target takes the person in.
async fn takes_in(
  judge: Judge<'_>,
  asked: &mut Asked,
  place: &Place,
  record: &Record,
  target: &Value,
) -> bool {
  let maker_unit = unit_of(record);
  let number = |field: &str| target[field].as_i64().or_else(|| target[field].as_str()?.parse().ok());

  if target["company"] == true {
    return true;
  }

  if target["team"] == true {
    return place.units.contains(&maker_unit);
  }

  if target["heads"] == true {
    return asked.heads(judge, place.person, maker_unit).await;
  }

  if let Some(person) = number("person") {
    return person == place.person;
  }

  if let Some(unit) = number("unit") {
    return place.units.contains(&unit);
  }

  match number("group") {
    Some(group) => asked.in_group(judge, place.person, &group.to_string()).await,
    None => false,
  }
}

// Whether the reader sees the plugin: its maker, its owner, a head of the maker's home unit, whoever a target takes
// in, whoever holds a copy, and the administrator.
async fn sees(judge: Judge<'_>, asked: &mut Asked, reader: &Reader, record: &Record) -> bool {
  let Reader::Person(place) = reader else { return true };
  let account = place.person.to_string();

  if record.maker == account || record.owner == account || record.installs.contains_key(&account) {
    return true;
  }

  if asked.heads(judge, place.person, unit_of(record)).await {
    return true;
  }

  for target in targets_of(record) {
    if takes_in(judge, asked, place, record, &target).await {
      return true;
    }
  }

  false
}

// The units on the reader's path they head, as the links a turning on or a recall is written at.
pub(super) async fn headed_links(judge: Judge<'_>, asked: &mut Asked, reader: &Reader) -> Vec<String> {
  match reader {
    Reader::Administrator { .. } => vec!["platform".to_owned()],
    Reader::Person(place) => {
      let mut links = Vec::new();

      for unit in &place.units {
        if asked.heads(judge, place.person, *unit).await {
          links.push(format!("unit:{unit}"));
        }
      }

      links
    }
  }
}

// What the reading of one catalogue stands on.
struct Reading<'a> {
  judge: Judge<'a>,
  reader: &'a Reader,
  catalogue: Catalogue,
  headed: Vec<String>,
}

impl Reading<'_> {
  async fn may(
    &self,
    asked: &mut Asked,
    record: &Record,
    latest: &Version,
    copy: Option<&Install>,
    editable: bool,
  ) -> CatalogueMay {
    let account = self.reader.account();
    let person = self.reader.person();
    let administrator = self.reader.administers();
    let from = copy.and_then(|copy| record.versions.iter().find(|one| one.version == copy.version));
    let heads_maker = !administrator && asked.heads(self.judge, person, unit_of(record)).await;
    let owns = record.maker == account || record.owner == account;
    let open = record.withdrawn.is_none() && approved(latest);
    let mut may = CatalogueMay::default();

    if self.reader.member().is_some() {
      let install = asked.flag(self.judge, person, INSTALL, true).await;
      let offered = asked.flag(self.judge, person, &setting(record, "offered"), true).await;

      may.install = copy.is_none() && record.maker != account && open && install && offered;
      may.update = copy.is_some_and(|copy| copy.version != latest.version) && approved(latest);
      may.uninstall = copy.is_some();
      may.clone =
        from.is_some_and(|from| from.parts.iter().any(|part| !CONTENT.contains(&part.kind.as_str())));
    }

    if !administrator {
      may.approve = latest.approval.required && latest.approval.by.is_none() && heads_maker;
      may.promote = owns || heads_maker;
    }

    // An app that passed on from its maker is also withdrawn by whoever sets its listing.
    let inherited = record.owner != record.maker && editable;

    may.withdraw = record.withdrawn.is_none() && (administrator || owns || inherited);
    may.text = editable;
    may.translate = may.text || heads_maker;
    may.recall = self.headed.clone();
    may.turn_on = if open && !administrator { self.headed.clone() } else { Vec::new() };
    may
  }

  // How each MCP server of a version is reached, by its folder, read off their `mcp.toml`.
  fn servers(&self, id: &str, version: &str) -> BTreeMap<String, CatalogueServer> {
    let Ok(source) = self.catalogue.source(id, Some(version)) else {
      return BTreeMap::new();
    };

    source["files"]
      .as_object()
      .into_iter()
      .flatten()
      .filter_map(|(path, text)| {
        let folder = match path.strip_suffix("mcp.toml")? {
          "" => "",
          folder => folder.strip_suffix('/')?,
        };

        Some((folder.to_owned(), server_in(text.as_str()?)?))
      })
      .collect()
  }

  fn parts(&self, record: &Record, latest: &Version) -> Result<Vec<CataloguePart>, Refused> {
    let mut parts: Vec<CataloguePart> =
      latest.parts.iter().map(|part| part_wire(part, &record.key)).collect::<Result<_, _>>()?;

    if parts.iter().any(|part| part.kind == MCP) {
      let mut servers = self.servers(&record.id, &latest.version);

      for part in parts.iter_mut().filter(|part| part.kind == MCP) {
        part.server = servers.remove(&part.path);
      }
    }

    Ok(parts)
  }

  // The plugin as the reader is shown it, none where it holds no version.
  async fn view(
    &self,
    asked: &mut Asked,
    record: &Record,
    editable: bool,
  ) -> Result<Option<CatalogueApp>, Refused> {
    let Some(latest) = record.versions.last() else {
      return Ok(None);
    };

    let copy = record.installs.get(&self.reader.account());
    let from = copy.and_then(|copy| record.versions.iter().find(|one| one.version == copy.version));
    let may = self.may(asked, record, latest, copy, editable).await;
    let parts = self.parts(record, latest)?;
    let server = parts.first().filter(|_| record.kind == MCP).and_then(|part| part.server.clone());
    let versions = record.versions.iter().map(|one| version_wire(record, one)).collect::<Result<_, _>>()?;

    Ok(Some(CatalogueApp {
      id: record.id.clone(),
      kind: record.kind.clone(),
      key: record.key.clone(),
      name: record.name.clone(),
      title: record.title.clone(),
      description: record.description.clone(),
      language: record.language.clone(),
      titles: record.titles.clone(),
      descriptions: record.descriptions.clone(),
      machine: record.machine.iter().cloned().collect(),
      server,
      parts,
      left_out: wire(&latest.left_out)?,
      listing: wire(&record.listing)?,
      shared_at: record.shared_at as i64,
      extension: latest.extension.as_ref().map(wire).transpose()?,
      maker: record.maker.clone(),
      owner: record.owner.clone(),
      targets: targets_of(record),
      version: latest.version.clone(),
      versions,
      permissions: wire(&latest.permissions)?,
      memories: lessons(latest),
      review: review_wire(latest),
      approval: CatalogueApproval {
        required: latest.approval.required,
        approved: latest.approval.by.is_some(),
      },
      installs: record.installs.len() as i64,
      withdrawn: record.withdrawn.map(|at| at as i64),
      promotion: record.promotion.as_ref().map(wire).transpose()?,
      installed: copy.map(|copy| CatalogueCopy {
        version: copy.version.clone(),
        how: copy.how.clone(),
      }),
      built_in: false,
      on: None,
      origin: origin_wire(record),
      registry_origin: registry_wire(record),
      update_waiting: copy.is_some_and(|copy| copy.version != latest.version),
      permissions_grown: from.is_some_and(|from| grows(from, latest)),
      may,
    }))
  }
}

fn review_wire(version: &Version) -> CatalogueReview {
  CatalogueReview {
    state: version.review.state.clone(),
    report: version.review.report.clone(),
    at: version.review.at.map(|at| at as i64),
  }
}

// The lessons of a version's memory pack; one out of shape is left out, as no brain would take it.
fn lessons(version: &Version) -> Vec<bmo_pocket_client::catalogue::CatalogueLesson> {
  version.memories.iter().filter_map(|lesson| wire(lesson).ok()).collect()
}

fn version_wire(record: &Record, version: &Version) -> Result<CatalogueVersion, Refused> {
  Ok(CatalogueVersion {
    version: version.version.clone(),
    shared_at: version.shared_at as i64,
    source_hash: version.source_hash.clone(),
    permissions: wire(&version.permissions)?,
    memories: lessons(version),
    review: review_wire(version),
    parts: version
      .parts
      .iter()
      .map(|part| part_wire(part, &record.key))
      .collect::<Result<_, _>>()?,
    left_out: wire(&version.left_out)?,
  })
}

fn origin_wire(record: &Record) -> Option<CatalogueOrigin> {
  let held = record.origin.as_ref()?.value.as_ref()?;

  Some(CatalogueOrigin {
    repository: held.repository.clone(),
    git_ref: held.git_ref.clone(),
    commit: held.commit.clone(),
    upstream: (!held.upstream.is_empty()).then(|| held.upstream.clone()),
    waiting: held.waiting,
  })
}

fn registry_wire(record: &Record) -> Option<CatalogueRegistryOrigin> {
  let held = record.registry_origin.as_ref()?.value.as_ref()?;

  Some(CatalogueRegistryOrigin {
    registry: held.registry.clone(),
    publisher: held.publisher.clone(),
    slug: held.slug.clone(),
    version: held.version.clone(),
    source_hash: held.source_hash.clone(),
    verdict: held.verdict.clone(),
    upstream: (!held.upstream.is_empty()).then(|| held.upstream.clone()),
    waiting: held.waiting,
  })
}

/// How an MCP server's `mcp.toml` says it is reached, where it reads.
fn server_in(mcp_toml: &str) -> Option<CatalogueServer> {
  let server = toml::from_str::<McpFile>(mcp_toml).ok()?.server;

  Some(CatalogueServer {
    transport: server.transport,
    url: server.url,
    auth: server.auth,
    header: server.header,
    secret: server.secret,
    command: (!server.command.is_empty()).then_some(server.command),
  })
}

async fn reading<'a>(
  judge: Judge<'a>,
  data_root: &Path,
  asked: &mut Asked,
  reader: &'a Reader,
) -> Result<Reading<'a>, Refused> {
  Ok(Reading {
    judge,
    reader,
    catalogue: catalogue_of(data_root, reader)?,
    headed: headed_links(judge, asked, reader).await,
  })
}

// Every plugin whose owner left passed to a head of the maker's home unit, the nearest unit up its line holding one
// who has not left; a plugin whose maker no longer stands in that unit, or whose unit cannot be read, stays.
async fn pass_departed(judge: Judge<'_>, catalogue: &Catalogue, records: &mut [Record]) {
  let mut asked: BTreeMap<(i64, String), Option<Option<String>>> = BTreeMap::new();
  let mut leavers: BTreeMap<String, String> = BTreeMap::new();

  for record in records.iter().filter(|record| record.owner == record.maker) {
    let of = (unit_of(record), record.owner.clone());

    if let Entry::Vacant(slot) = asked.entry(of) {
      let (unit, owner) = slot.key().clone();
      let found = heir(judge, unit, &owner).await;

      if let Some(Some(head)) = &found {
        leavers.insert(owner, head.clone());
      }

      slot.insert(found);
    }
  }

  for (leaver, head) in leavers {
    let (catalogue, from, to) = (catalogue.clone(), leaver.clone(), head.clone());

    if blocking(move || pass(&catalogue, &from, &to).map_err(Refused::failed)).await.is_ok() {
      for record in records.iter_mut().filter(|record| record.owner == leaver) {
        record.owner = head.clone();
      }
    }
  }
}

// The head who takes over from `owner` where they left `unit`: none where the unit does not read or they are still
// there, and no head where their line holds nobody else.
async fn heir(judge: Judge<'_>, unit: i64, owner: &str) -> Option<Option<String>> {
  if unit == 0 {
    return None;
  }

  let read = judge.chain().read(&format!("/units/{unit}"), None).await.ok()?;
  let gone = |body: &Value| -> BTreeSet<i64> {
    body["left"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect()
  };

  if !gone(&read.body).iter().any(|id| id.to_string() == owner) {
    return None;
  }

  let mut line: Vec<i64> = read.body["path"]
    .as_array()
    .into_iter()
    .flatten()
    .filter_map(|step| step["id"].as_i64().or_else(|| step.as_i64()))
    .collect();

  if !line.contains(&unit) {
    line.push(unit);
  }

  for step in line.iter().rev() {
    let Ok(read) = judge.chain().read(&format!("/units/{step}"), None).await else {
      continue;
    };
    let left = gone(&read.body);
    let found = read.body["heads"]
      .as_array()
      .into_iter()
      .flatten()
      .filter_map(Value::as_i64)
      .find(|head| !left.contains(head) && head.to_string() != owner);

    if let Some(head) = found {
      return Some(Some(head.to_string()));
    }
  }

  Some(None)
}

// What the reader is told of the plugins listed, newest first.
fn notices(reader: &Reader, apps: &[CatalogueApp], since: i64) -> Vec<CatalogueNotice> {
  let account = reader.account();
  let mut notices = Vec::new();
  let mut tell = |kind: &str, app: &CatalogueApp, at: i64| {
    notices.push(CatalogueNotice {
      kind: kind.to_owned(),
      app: app.id.clone(),
      at,
    });
  };

  for app in apps {
    let at = app.versions.last().map_or(0, |version| version.shared_at);

    if app.may.install && app.maker != account && at > since {
      tell("shared", app, at);
    }

    if app.may.update && app.permissions_grown {
      tell("update", app, at);
    }

    // An item installed from a repository tells of its own: the repository moved past the commit it is pinned to.
    if app.origin.as_ref().is_some_and(|origin| origin.waiting) {
      tell("update", app, at);
    }

    if app.may.approve {
      tell("approval", app, at);
    }
  }

  notices.sort_by_key(|notice| std::cmp::Reverse(notice.at));
  notices
}

/// The reader's company's catalogue as they see it.
pub async fn list(judge: Judge<'_>, data_root: &Path, reader: &Reader) -> Result<CatalogueList, Refused> {
  let company = reader.company().to_string();
  let account = reader.account();
  let mut asked = Asked::default();
  let reading = reading(judge, data_root, &mut asked, reader).await?;
  let catalogue = reading.catalogue.clone();
  let mut records = blocking(move || Ok(catalogue.list())).await?;

  pass_departed(judge, &reading.catalogue, &mut records).await;
  succession::pass_ownerless(judge, data_root, &reading.catalogue, &mut records).await;
  owners::file_owners(judge, data_root, &company, &records).await;

  let editable = owners::editable(judge, reader, &records).await;
  let mut apps = Vec::new();

  for record in &records {
    let editable = editable.contains(&record.id);

    if !sees(judge, &mut asked, reader, record).await {
      continue;
    }

    if let Some(view) = reading.view(&mut asked, record, editable).await? {
      apps.push(view);
    }
  }

  // The platform's own services stand in the store beside what the company shares.
  apps.extend(builtins_view::builtins(judge, data_root, &mut asked, reader, &reading.headed).await?);

  let seen_at = reading.catalogue.seen_at(&account).map(|at| at as i64);
  let notices = notices(reader, &apps, seen_at.unwrap_or(0));

  Ok(CatalogueList {
    company,
    ceiling: match reader {
      Reader::Person(place) => place.ceiling.clone(),
      Reader::Administrator { .. } => Vec::new(),
    },
    apps,
    notices,
    seen_at,
  })
}

// The record of a plugin the reader sees, or not found where they do not.
async fn seen_record(
  judge: Judge<'_>,
  data_root: &Path,
  reader: &Reader,
  id: &str,
) -> Result<(Catalogue, Record), Refused> {
  let none = || Refused::not_found(format!("the catalogue holds no app {id}"));
  let catalogue = catalogue_of(data_root, reader)?;
  let record = catalogue.get(id).ok_or_else(none)?;
  let mut asked = Asked::default();

  if record.versions.is_empty() || !sees(judge, &mut asked, reader, &record).await {
    return Err(none());
  }

  Ok((catalogue, record))
}

/// The record of a plugin and the plugin as the reader sees it, or not found where they do not.
pub(super) async fn seen_app(
  judge: Judge<'_>,
  data_root: &Path,
  reader: &Reader,
  id: &str,
) -> Result<(Record, CatalogueApp), Refused> {
  let none = || Refused::not_found(format!("the catalogue holds no app {id}"));
  let record = record_of(data_root, reader, id).await?.ok_or_else(none)?;
  let mut asked = Asked::default();

  if !sees(judge, &mut asked, reader, &record).await {
    return Err(none());
  }

  let view = shown(judge, data_root, &mut asked, reader, &record).await?.ok_or_else(none)?;

  Ok((record, view))
}

async fn shown(
  judge: Judge<'_>,
  data_root: &Path,
  asked: &mut Asked,
  reader: &Reader,
  record: &Record,
) -> Result<Option<CatalogueApp>, Refused> {
  let reading = reading(judge, data_root, asked, reader).await?;
  let editable = !owners::editable(judge, reader, std::slice::from_ref(record)).await.is_empty();

  reading.view(asked, record, editable).await
}

/// The plugin whose copy the reader just let go, which they may see no longer.
pub(super) async fn let_go(
  judge: Judge<'_>,
  data_root: &Path,
  reader: &Reader,
  id: &str,
) -> Result<CatalogueApp, Refused> {
  let none = || Refused::not_found(format!("the catalogue holds no app {id}"));
  let record = record_of(data_root, reader, id).await?.ok_or_else(none)?;

  shown(judge, data_root, &mut Asked::default(), reader, &record).await?.ok_or_else(none)
}

/// The record of a plugin of the reader's company, as it stands now.
pub(super) async fn record_of(
  data_root: &Path,
  reader: &Reader,
  id: &str,
) -> Result<Option<Record>, Refused> {
  let catalogue = catalogue_of(data_root, reader)?;
  let id = id.to_owned();

  blocking(move || Ok(catalogue.get(&id))).await
}

/// One plugin as the reader sees it.
pub async fn entry(
  judge: Judge<'_>,
  data_root: &Path,
  reader: &Reader,
  id: &str,
) -> Result<CatalogueApp, Refused> {
  seen_app(judge, data_root, reader, id).await.map(|(_, view)| view)
}

/// A version's source, for a reader who sees the plugin.
pub async fn source(
  judge: Judge<'_>,
  data_root: &Path,
  reader: &Reader,
  id: &str,
  version: Option<&str>,
) -> Result<CatalogueSource, Refused> {
  let (catalogue, _) = seen_record(judge, data_root, reader, id).await?;
  let (id, version) = (id.to_owned(), version.map(str::to_owned));
  let read = blocking(move || catalogue.source(&id, version.as_deref()).map_err(Refused::app)).await?;

  serde_json::from_value(read).map_err(|why| Refused::failed(format!("the source does not read: {why}")))
}

/// One picture of the plugin's listing, its type and bytes, for a reader who sees the plugin.
pub async fn picture(
  judge: Judge<'_>,
  data_root: &Path,
  reader: &Reader,
  id: &str,
  sha256: &str,
) -> Result<(String, Vec<u8>), Refused> {
  let (catalogue, _) = seen_record(judge, data_root, reader, id).await?;
  let (id, sha256) = (id.to_owned(), sha256.to_owned());
  let read = blocking(move || catalogue.picture(&id, &sha256).map_err(Refused::picture)).await?;
  let unread = || Refused::failed("the picture does not read");
  let kind = read["type"].as_str().ok_or_else(unread)?.to_owned();
  let bytes = read["data"].as_str().and_then(|data| STANDARD.decode(data).ok()).ok_or_else(unread)?;

  Ok((kind, bytes))
}

/// The personas and voices installed for an account, whichever company's catalogue holds the plugin, each with the
/// titles and the icon its plugin gives it.
pub fn installed(data_root: &Path, account: &str) -> Result<Vec<CatalogueInstalled>, Refused> {
  let mut held = Vec::new();

  for record in every_catalogue(data_root).iter().flat_map(Catalogue::list) {
    let Some(version) = record
      .installs
      .get(account)
      .and_then(|copy| record.versions.iter().find(|one| one.version == copy.version))
    else {
      continue;
    };

    for part in version.parts.iter().filter(|part| [PERSONA, VOICE].contains(&part.kind.as_str())) {
      held.push(CatalogueInstalled {
        kind: part.kind.clone(),
        item: piece_of(part, &record.key),
        titles: part.titles.clone(),
        app: record.id.clone(),
        icon: record.listing.icon.as_ref().map(wire).transpose()?,
      });
    }
  }

  Ok(held)
}

/// The moment the reader looked at what was shared with them, kept as now.
pub fn seen(data_root: &Path, reader: &Reader) -> Result<i64, Refused> {
  catalogue_of(data_root, reader)?
    .seen(&reader.account())
    .map(|at| at as i64)
    .map_err(Refused::failed)
}
