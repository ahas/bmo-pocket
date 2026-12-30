//! The platform's own services as items a person switches on and off, as the store lists them.

use std::collections::BTreeMap;
use std::path::Path;

use bmo_pocket_client::catalogue::{
  CatalogueApp, CatalogueApproval, CatalogueExtension, CatalogueIcon, CatalogueLinks, CatalogueListing,
  CatalogueMay, CataloguePart, CatalogueReview, PersonalAppPermissions,
};

use super::judge::{Asked, Judge, Reader};
use super::refused::Refused;
use crate::builtin::{self, BuiltIn};

const APP: &str = "app";

// The point a kind is listed under, and what a service names there.
const BUILT_POINTS: [(&str, &str); 8] = [
  ("apps", APP),
  ("tools", APP),
  ("skills", "skill"),
  ("mcp_servers", "mcp"),
  ("personas", "persona"),
  ("system_prompts", "system-prompt"),
  ("memory_packs", "memory-pack"),
  ("voices", "voice"),
];

fn contributes_of(one: &BuiltIn) -> Result<BTreeMap<String, Vec<String>>, Refused> {
  serde_json::to_value(&one.contributes)
    .and_then(serde_json::from_value)
    .map_err(|why| Refused::failed(format!("a built-in's record does not read: {why}")))
}

// What it contributes as the items it holds. A name two points of one kind list is one item.
fn parts(one: &BuiltIn, contributes: &BTreeMap<String, Vec<String>>) -> Vec<CataloguePart> {
  let mut parts: Vec<CataloguePart> = Vec::new();

  for (point, kind) in BUILT_POINTS {
    for name in contributes.get(point).into_iter().flatten() {
      let said = one.about.get(point).and_then(|ones| ones.get(name));
      let descriptions: BTreeMap<String, String> =
        said.map(|said| (one.language.clone(), said.clone())).into_iter().collect();

      match parts.iter_mut().find(|held| held.kind == kind && held.name == *name) {
        Some(held) if held.descriptions.is_empty() => held.descriptions = descriptions,
        Some(_) => {}
        None => parts.push(CataloguePart {
          kind: kind.to_owned(),
          name: name.clone(),
          descriptions,
          ..CataloguePart::default()
        }),
      }
    }
  }

  parts
}

fn listing(one: &BuiltIn) -> Result<CatalogueListing, Refused> {
  let icon = (one.icon_svg.is_some() || one.icon_name.is_some()).then(|| CatalogueIcon {
    svg: one.icon_svg.clone(),
    name: one.icon_name.clone().filter(|_| one.icon_svg.is_none()),
    picture: None,
  });
  let links: CatalogueLinks = serde_json::to_value(&one.links)
    .and_then(serde_json::from_value)
    .map_err(|why| Refused::failed(format!("a built-in's links do not read: {why}")))?;

  Ok(CatalogueListing {
    pictures: Vec::new(),
    category: one.category.clone(),
    details: one.details.clone(),
    icon,
    links,
    developer: one.developer.clone(),
  })
}

fn entry(one: &BuiltIn, on: bool, may: CatalogueMay) -> Result<CatalogueApp, Refused> {
  let contributes = contributes_of(one)?;
  let kind = BUILT_POINTS
    .iter()
    .find(|(point, _)| contributes.get(*point).is_some_and(|ones| !ones.is_empty()))
    .map_or(APP, |(_, kind)| *kind);
  let memories = serde_json::to_value(&one.memories)
    .and_then(serde_json::from_value)
    .map_err(|why| Refused::failed(format!("a built-in's lessons do not read: {why}")))?;

  Ok(CatalogueApp {
    id: format!("{}-{}", one.publisher, one.name),
    kind: kind.to_owned(),
    key: one.name.clone(),
    name: one.name.clone(),
    title: one.title.clone(),
    description: one.description.clone(),
    language: Some(one.language.clone()),
    titles: one.titles.clone(),
    descriptions: one.descriptions.clone(),
    machine: Vec::new(),
    server: None,
    parts: parts(one, &contributes),
    left_out: Vec::new(),
    listing: listing(one)?,
    shared_at: one.registered_at as i64,
    extension: Some(CatalogueExtension {
      publisher: Some(one.publisher.clone()),
      version: one.version.clone(),
      icon_svg: one.icon_svg.clone(),
      icon_name: one.icon_name.clone(),
      categories: if one.categories.is_empty() { vec![kind.to_owned()] } else { one.categories.clone() },
      repository: one.repository.clone(),
      engines: one.engines.clone(),
      dependencies: one.dependencies.clone(),
      pack: Vec::new(),
      adult: false,
      contributes,
      about: one.about.clone(),
    }),
    maker: one.service.clone(),
    owner: one.service.clone(),
    targets: Vec::new(),
    version: one.version.clone().unwrap_or_default(),
    versions: Vec::new(),
    permissions: PersonalAppPermissions {
      network: Vec::new(),
      secrets: Vec::new(),
    },
    memories,
    review: CatalogueReview {
      state: "written".to_owned(),
      report: None,
      at: None,
    },
    approval: CatalogueApproval {
      required: false,
      approved: true,
    },
    installs: 0,
    withdrawn: None,
    promotion: None,
    installed: None,
    built_in: true,
    on: Some(on),
    origin: None,
    registry_origin: None,
    update_waiting: false,
    permissions_grown: false,
    may,
  })
}

/// Every built-in extension as the reader sees it, its switch standing where the chain says it does for them.
pub(super) async fn builtins(
  judge: Judge<'_>,
  data_root: &Path,
  asked: &mut Asked,
  reader: &Reader,
  headed: &[String],
) -> Result<Vec<CatalogueApp>, Refused> {
  let mut seen = Vec::new();

  for one in builtin::list(data_root) {
    let on = asked.flag(judge, reader.person(), &format!("app.{}.on", one.name), true).await;
    let mut may = CatalogueMay::default();

    if !reader.administers() {
      may.turn_on_own = true;
      may.turn_on = headed.to_vec();
    }

    seen.push(entry(&one, on, may)?);
  }

  Ok(seen)
}
