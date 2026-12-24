//! The placed tools' catalogue (docs/mcp-host.md, 「The catalogue」): read from the tools root — each folder's
//! `.placed/` alone — and from the registry's pointers (docs/registry.md), and read again whole once the changes
//! under either settle, so a tool placed, replaced or taken away is served from the next call with nothing
//! restarted. A registered version is taken away once no pointer names it and nothing holds it. An external
//! server's registration in the registry adds the tools its server last listed (docs/mcp-host.md, 「External
//! servers」). Each reading after the first tells the event stream which tools it placed and removed (docs/api.md,
//! 「Events」).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use bmo_pocket_client::{Booked, EventKind as Change, ReachedBy, ToolChange};
use bmo_tool::Hints;
pub use bmo_tool::manifest::PLACED;
use bmo_tool::manifest::{AppPart, MANIFEST, Manifest, PERSONAL_NAMESPACE};
use notify::event::ModifyKind;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::events::Events;
use crate::external::{self, External, Externals, REGISTRATION, Registration};
use crate::registry::Registry;
use crate::toolbook::first_sentence;

/// A tool as it is placed: its folder's name, where it is placed, and its manifest; for an external server, the
/// manifest its listed tools read as and its link to the server.
#[derive(Debug)]
pub struct PlacedTool {
  pub folder: String,
  pub dir: PathBuf,
  pub manifest: Manifest,
  pub external: Option<External>,
  /// The account whose personal tool it is, where it is one: its calls are relayed to that owner's runner
  /// (docs/mcp-host.md, 「Personal tools」).
  pub owner: Option<String>,
  /// The repository whose own tool it is, where a service registered it (docs/registry.md).
  pub service: Option<String>,
}

impl PlacedTool {
  /// The version it is placed as: its folder's own name.
  pub fn version(&self) -> String {
    self.dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
  }
}

/// Every placed tool and shared helper, as one reading of the tools root and the registry found them.
#[derive(Debug, Default)]
pub struct Catalogue {
  pub tools: Vec<Arc<PlacedTool>>,
  pub helpers: BTreeMap<String, Arc<PlacedTool>>,
  /// Every pointer the registry held that read, by name: the version folder each names.
  pub pointers: BTreeMap<String, PathBuf>,
  /// Every owner's personal tools, by the owner's account (docs/mcp-host.md, 「Personal tools」).
  pub personal: BTreeMap<String, Vec<Arc<PlacedTool>>>,
}

// The folders standing in `dir`, by name.
fn folders(dir: &Path) -> Vec<(String, PathBuf)> {
  let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
    .into_iter()
    .flatten()
    .flatten()
    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
    .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
    .collect();

  found.sort();
  found
}

/// What is wrong with a manifest's schemas as JSON Schema, where anything is.
pub fn schema_faults(manifest: &Manifest) -> Option<String> {
  manifest.entries.iter().find_map(|entry| {
    std::iter::once(&entry.input_schema)
      .chain(&entry.output_schema)
      .find_map(|schema| jsonschema::validator_for(schema).err())
      .map(|why| format!("{}: its schema is not a JSON Schema: {why}", entry.full_name()))
  })
}

/// Why a platform tool's manifest does not read as one: an entry in the namespace personal tools stand in.
pub fn platform_faults(manifest: &Manifest) -> Option<String> {
  manifest
    .entries
    .iter()
    .find(|entry| entry.namespace == PERSONAL_NAMESPACE)
    .map(|entry| {
      format!("{}: the namespace `{PERSONAL_NAMESPACE}` is the personal tools' own", entry.full_name())
    })
}

impl Catalogue {
  /// The catalogue the tools root and the registry hold together, the tools root's read first, and why each tool
  /// left out was left out. An external server's registration is read through `externals`, which keeps its link
  /// and its last listing, and lets go of the links of registrations no longer read; with none, it is left out.
  pub fn read_all(
    dir: Option<&Path>,
    registry: Option<&Registry>,
    externals: Option<&Externals>,
  ) -> (Self, Vec<String>) {
    let mut catalogue = Self::default();
    let mut faults = Vec::new();
    let mut held = BTreeSet::new();

    for (folder, path) in dir.map(folders).unwrap_or_default() {
      let placed = path.join(PLACED);

      if folder.starts_with('_') || !placed.join(MANIFEST).exists() {
        continue;
      }

      match Manifest::read(&placed, &folder) {
        Ok(manifest) if manifest.helper.is_some() => {
          faults.push(format!("tools/{folder}: a shared helper is found through the registry alone"));
        }
        Ok(manifest) => {
          let at = format!("tools/{folder}");

          catalogue.take_in(at, (folder, placed, None), (manifest, None), &mut held, &mut faults)
        }
        Err(why) => faults.push(format!("tools/{folder}: {why}")),
      }
    }

    let (pointers, unread) = registry.map(Registry::entries).unwrap_or_default();

    faults.extend(unread);
    catalogue.pointers =
      pointers.iter().map(|pointer| (pointer.name.clone(), pointer.dir.clone())).collect();

    let mut linked = BTreeSet::new();

    for pointer in pointers {
      let at = format!("registry/{}", pointer.name);

      if pointer.dir.join(REGISTRATION).exists() {
        match (Registration::read(&pointer.dir), externals) {
          (Err(why), _) => faults.push(format!("{at}: {why}")),
          (Ok(registration), _) if registration.name != pointer.name => {
            faults.push(format!("{at}: its registration names `{}`", registration.name));
          }
          (Ok(_), None) => {
            faults.push(format!("{at}: an external server is read by the running host alone"))
          }
          (Ok(registration), Some(externals)) => {
            let link = externals.link(&pointer.dir, registration);

            linked.insert(pointer.dir.clone());

            let Some(listed) = link.listing() else {
              let why = link.why().map_or_else(String::new, |why| format!(": {why}"));

              faults.push(format!("{at}: its server's tools are not listed yet{why}"));
              continue;
            };
            let (manifest, names, left) = external::entries(&link.registration, &listed);
            let linked = External { link, names };

            faults.extend(left.into_iter().map(|why| format!("{at}: {why}")));
            catalogue.take_in(
              at,
              (pointer.name, pointer.dir, pointer.service),
              (manifest, Some(linked)),
              &mut held,
              &mut faults,
            );
          }
        }

        continue;
      }

      if !pointer.dir.join(MANIFEST).exists() {
        faults.push(format!("{at}: its placed folder {} is gone", pointer.dir.display()));
        continue;
      }

      match Manifest::read(&pointer.dir, &pointer.name) {
        Ok(manifest) if manifest.helper.is_some() => {
          catalogue.helpers.insert(
            pointer.name.clone(),
            Arc::new(PlacedTool {
              folder: pointer.name,
              dir: pointer.dir,
              manifest,
              external: None,
              owner: None,
              service: pointer.service,
            }),
          );
        }
        Ok(manifest) => catalogue.take_in(
          at,
          (pointer.name, pointer.dir, pointer.service),
          (manifest, None),
          &mut held,
          &mut faults,
        ),
        Err(why) => faults.push(format!("{at}: {why}")),
      }
    }

    if let Some(externals) = externals {
      externals.keep_only(&linked);
    }

    for (owner, owned) in registry.map(Registry::owners).unwrap_or_default() {
      catalogue.take_owned(&owner, &owned, &mut faults);
    }

    (catalogue, faults)
  }

  // One owner's personal tools taken in from the owner's registry: each a placed tool of the owner's whose manifest
  // reads as a personal tool's, no full name of it another of the same owner's already (docs/mcp-host.md, 「Personal
  // tools」). Another owner's tool of the same name stands beside it.
  fn take_owned(&mut self, owner: &str, owned: &Registry, faults: &mut Vec<String>) {
    let (pointers, unread) = owned.entries();
    let mut held = BTreeSet::new();
    let mut tools = Vec::new();

    faults.extend(unread.into_iter().map(|why| format!("owners/{owner}/{why}")));

    for pointer in pointers {
      let at = format!("owners/{owner}/registry/{}", pointer.name);

      if pointer.owner.as_deref() != Some(owner) {
        faults.push(format!("{at}: it names no owner, or another than its folder's"));
        continue;
      }

      if !pointer.dir.join(MANIFEST).exists() {
        faults.push(format!("{at}: its placed folder {} is gone", pointer.dir.display()));
        continue;
      }

      let mut manifest = match Manifest::read(&pointer.dir, &pointer.name) {
        Ok(manifest) => manifest,
        Err(why) => {
          faults.push(format!("{at}: {why}"));
          continue;
        }
      };

      // A received tool is of the shared app its pointer names, whatever `[app]` its maker's manifest names
      // (docs/mcp-host.md, 「Apps」).
      if let Some(key) = &pointer.app {
        let named = manifest.app.take();

        manifest.app = Some(AppPart {
          key: key.clone(),
          name: named.as_ref().map_or_else(|| pointer.name.clone().into(), |app| app.name.clone()),
          description: named.as_ref().map(|app| app.description.clone()).unwrap_or_default(),
          language: named.as_ref().and_then(|app| app.language.clone()),
          icon: named.and_then(|app| app.icon),
          offered: true,
          on: false,
        });
      }

      if let Some(why) = schema_faults(&manifest).or_else(|| manifest.personal_faults().err()) {
        faults.push(format!("{at}: {why}"));
        continue;
      }

      let names: Vec<String> = manifest.entries.iter().map(|entry| entry.full_name()).collect();

      if let Some(taken) = names.iter().find(|name| held.contains(*name)) {
        faults.push(format!("{at}: {taken} is another of the owner's tools already"));
        continue;
      }

      held.extend(names);
      tools.push(Arc::new(PlacedTool {
        folder: pointer.name,
        dir: pointer.dir,
        manifest,
        external: None,
        owner: Some(owner.to_owned()),
        service: None,
      }));
    }

    if !tools.is_empty() {
      self.personal.insert(owner.to_owned(), tools);
    }
  }

  // One tool taken into the catalogue where its schemas read and no entry of it is another tool's already.
  fn take_in(
    &mut self,
    at: String,
    (folder, dir, service): (String, PathBuf, Option<String>),
    (manifest, external): (Manifest, Option<External>),
    held: &mut BTreeSet<String>,
    faults: &mut Vec<String>,
  ) {
    if let Some(why) = schema_faults(&manifest).or_else(|| platform_faults(&manifest)) {
      faults.push(format!("{at}: {why}"));
      return;
    }

    let names: Vec<String> = manifest.entries.iter().map(|entry| entry.full_name()).collect();

    if let Some(taken) = names.iter().find(|name| held.contains(*name)) {
      faults.push(format!("{at}: {taken} is another tool's already"));
      return;
    }

    held.extend(names);
    self.tools.push(Arc::new(PlacedTool {
      folder,
      dir,
      manifest,
      external,
      owner: None,
      service,
    }));
  }

  /// Every namespace a placed entry is declared in.
  pub fn namespaces(&self) -> BTreeSet<String> {
    self
      .tools
      .iter()
      .flat_map(|tool| tool.manifest.entries.iter().map(|entry| entry.namespace.clone()))
      .chain(
        self
          .tools
          .iter()
          .filter_map(|tool| tool.manifest.resources.as_ref().map(|res| res.namespace.clone())),
      )
      .collect()
  }

  // Every placed folder it serves from, tools and helpers alike.
  fn dirs(&self) -> BTreeSet<PathBuf> {
    self
      .tools
      .iter()
      .chain(self.helpers.values())
      .chain(self.personal.values().flatten())
      .map(|tool| tool.dir.clone())
      .collect()
  }
}

/// Whether a change under a watched folder can move what is placed: a file or folder made, written, renamed or
/// taken away. Opening and reading one — the host reading a manifest, a tool run reading its own files — moves
/// nothing, and is never a reason to read again.
pub fn moves(kind: &EventKind) -> bool {
  !matches!(kind, EventKind::Access(_) | EventKind::Modify(ModifyKind::Metadata(_)))
}

/// The catalogue the host serves from, and where it is read.
pub struct Placed {
  /// The tools root; none where the host serves no tool from one.
  pub dir: Option<PathBuf>,
  /// The registry read beside it; none where the host serves no registered tool.
  pub registry: Option<Registry>,
  /// Where each call's call-back socket and each helper's socket are bound.
  pub sockets: PathBuf,
  /// Every external server's link, by its registration's placed version.
  pub externals: Externals,
  current: RwLock<Arc<Catalogue>>,
  /// The registered versions that have left the catalogue, each taken away once nothing else holds it.
  retired: Mutex<Vec<Arc<PlacedTool>>>,
  /// The registered versions as earlier readings held them, each while something still holds that reading's: every
  /// reading holds a version anew, so what started under an earlier one holds its folder through here.
  earlier: Mutex<Vec<Weak<PlacedTool>>>,
  /// Set once this host is asked to stop, and while another host still stands on the same data root: either keeps
  /// every version where it is, since the other's calls are not this one's to see.
  stopping: AtomicBool,
  others: AtomicBool,
  /// The event stream each reading tells what it placed and removed.
  pub events: Events,
  /// What the event stream was last told of each tool, by name; none before the first reading.
  told: Mutex<Option<Told>>,
  /// The relay a personal tool's call is handed to, as words: `bmo-pocket relay` beside the host's own binary by
  /// default (docs/mcp-host.md, 「Personal tools」).
  pub relay: Vec<String>,
}

/// The relay beside the host's own binary: `bmo-pocket relay`, from the same `bin/`; none where the binary's own
/// path does not read, so a personal tool's call is refused saying so.
pub fn default_relay() -> Vec<String> {
  std::env::current_exe()
    .ok()
    .and_then(|exe| exe.parent().map(|bin| bin.join("bmo-pocket")))
    .map_or_else(Vec::new, |beside| vec![beside.to_string_lossy().into_owned(), "relay".to_owned()])
}

/// What the event stream was last told of each tool, by name: the folder it was served from, or its pointer
/// names, and the tool as an event carries it.
pub type Told = BTreeMap<String, (PathBuf, ToolChange)>;

/// A tool as an event carries it: its name, the namespaces of its entries a session can be shown, and those
/// entries as the toolbook's list answers them.
pub fn change_of(tool: &PlacedTool, replaced: bool) -> ToolChange {
  let mut entries: Vec<Booked> = tool
    .manifest
    .entries
    .iter()
    .filter(|entry| !entry.system)
    .map(|entry| Booked {
      tool: entry.full_name(),
      reached_by: if Hints::from(entry.hints).read_only { ReachedBy::Call } else { ReachedBy::Act },
      summary: first_sentence(&entry.description).to_owned(),
    })
    .collect();

  entries.sort_by(|one, other| one.tool.cmp(&other.tool));

  let namespaces: BTreeSet<String> = entries
    .iter()
    .filter_map(|entry| entry.tool.split_once('/').map(|(namespace, _)| namespace.to_owned()))
    .collect();

  ToolChange {
    tool: tool.folder.clone(),
    namespaces: namespaces.into_iter().collect(),
    entries,
    replaced,
  }
}

/// What a reading's catalogue serves, by name, the first of a name read keeping it.
fn served(catalogue: &Catalogue) -> BTreeMap<&str, &Arc<PlacedTool>> {
  let mut served = BTreeMap::new();

  for tool in &catalogue.tools {
    served.entry(tool.folder.as_str()).or_insert(tool);
  }

  served
}

/// What the first reading of a run serves, told as standing without an event: each tool it serves, and each
/// pointer naming no helper whose tool it could not serve yet, an external server not yet listed among them.
pub fn first_told(catalogue: &Catalogue) -> Told {
  let mut told: Told = served(catalogue)
    .into_iter()
    .map(|(name, tool)| (name.to_owned(), (tool.dir.clone(), change_of(tool, false))))
    .collect();

  for (name, dir) in &catalogue.pointers {
    if catalogue.helpers.contains_key(name) || told.contains_key(name) {
      continue;
    }

    let unread = ToolChange {
      tool: name.clone(),
      namespaces: Vec::new(),
      entries: Vec::new(),
      replaced: false,
    };

    told.insert(name.clone(), (dir.clone(), unread));
  }

  told
}

/// What a later reading changed against what was told, and what is told from then on: a tool served that was not
/// told, or served from another folder, is placed; a tool told whose name neither the catalogue serves nor a
/// pointer names is removed. A tool whose pointer stands but which the reading could not serve stays told as it
/// was.
pub fn changes(told: &mut Told, catalogue: &Catalogue) -> Vec<(Change, ToolChange)> {
  let served = served(catalogue);
  let mut changed = Vec::new();

  for (name, tool) in &served {
    let replaced = match told.get(*name) {
      Some((dir, _)) if *dir == tool.dir => continue,
      Some(_) => true,
      None => false,
    };
    let change = change_of(tool, replaced);

    told.insert((*name).to_owned(), (tool.dir.clone(), change.clone()));
    changed.push((Change::ToolPlaced, change));
  }

  let gone: Vec<String> = told
    .keys()
    .filter(|name| !served.contains_key(name.as_str()) && !catalogue.pointers.contains_key(*name))
    .cloned()
    .collect();

  for name in gone {
    if let Some((_, mut change)) = told.remove(&name) {
      change.replaced = false;
      changed.push((Change::ToolRemoved, change));
    }
  }

  changed
}

impl Placed {
  pub fn new(dir: Option<PathBuf>, sockets: PathBuf) -> Self {
    Self {
      dir,
      registry: None,
      sockets,
      externals: Externals::default(),
      current: RwLock::new(Arc::new(Catalogue::default())),
      retired: Mutex::new(Vec::new()),
      earlier: Mutex::new(Vec::new()),
      stopping: AtomicBool::new(false),
      others: AtomicBool::new(false),
      events: Events::default(),
      told: Mutex::new(None),
      relay: default_relay(),
    }
  }

  /// The same, handing a personal tool's call to the relay these words start.
  pub fn relayed_by(mut self, relay: Vec<String>) -> Self {
    self.relay = relay;
    self
  }

  /// The same, reading the registry beside the tools root.
  pub fn registered(mut self, registry: Registry) -> Self {
    self.registry = Some(registry);
    self
  }

  /// The catalogue as the last reading left it.
  pub fn current(&self) -> Arc<Catalogue> {
    self.current.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
  }

  /// The tools root and the registry read again whole and put in place at once, each tool left out said in the
  /// log; every registered version no pointer names that left the catalogue is retired, and taken away once
  /// nothing holds it.
  pub fn reread(&self) {
    if self.dir.is_none() && self.registry.is_none() {
      return;
    }

    let (catalogue, faults) =
      Catalogue::read_all(self.dir.as_deref(), self.registry.as_ref(), Some(&self.externals));

    for fault in &faults {
      eprintln!("mcp-host: left out {fault}");
    }

    let read = match (&self.dir, &self.registry) {
      (Some(dir), Some(_)) => format!("{} and the registry", dir.display()),
      (Some(dir), None) => dir.display().to_string(),
      (None, _) => "the registry".to_owned(),
    };

    eprintln!(
      "mcp-host: read {read}: {} tools and {} shared helpers placed",
      catalogue.tools.len(),
      catalogue.helpers.len()
    );

    let kept = catalogue.dirs();
    let catalogue = Arc::new(catalogue);
    // The old reading's versions are held before it is out of place, so `clear_unnamed` always sees them in one.
    let (old, versions) = {
      let mut earlier = self.earlier.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
      let old = std::mem::replace(
        &mut *self.current.write().unwrap_or_else(std::sync::PoisonError::into_inner),
        catalogue.clone(),
      );
      let versions: Vec<Arc<PlacedTool>> = old
        .tools
        .iter()
        .chain(old.helpers.values())
        .chain(old.personal.values().flatten())
        .filter(|tool| self.is_version(&tool.dir))
        .cloned()
        .collect();

      earlier.retain(|tool| tool.strong_count() > 0);
      earlier.extend(versions.iter().map(Arc::downgrade));
      (old, versions)
    };

    self.tell(&catalogue);

    let leaving: Vec<Arc<PlacedTool>> = versions
      .into_iter()
      .filter(|tool| !kept.contains(&tool.dir) && !self.named(&tool.dir))
      .collect();

    drop(old);
    self.retired.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(leaving);
    self.sweep();
  }

  // What the reading now in place changed told on the event stream, under the lock that keeps readings in order;
  // the first reading of the run tells nothing.
  fn tell(&self, catalogue: &Catalogue) {
    let mut told = self.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(standing) = told.as_mut() else {
      *told = Some(first_told(catalogue));
      return;
    };

    for (kind, change) in changes(standing, catalogue) {
      eprintln!("mcp-host: told {} {}", kind.as_str(), change.tool);
      self.events.publish(kind, change);
    }
  }

  /// Every external server wanting a listing listed, and the catalogue read again where a listing moved.
  pub async fn refresh(&self) {
    if self.externals.list().await {
      self.reread();
    }
  }

  // Whether a folder is one of the registry's placed versions, the only folders the host ever takes away.
  fn is_version(&self, dir: &Path) -> bool {
    self.registry.as_ref().is_some_and(|registry| registry.holds_version(dir))
  }

  // Whether a registry pointer names the folder: a version a name collision displaced keeps its pointer, so it
  // stays and is served again once the colliding folder goes.
  fn named(&self, dir: &Path) -> bool {
    self
      .registry
      .as_ref()
      .is_some_and(|registry| registry.every_pointer().iter().any(|pointer| pointer.dir == dir))
  }

  /// No version is taken away from now on: this host is stopping, and the next one's calls may use any of them.
  pub fn keep_for_stop(&self) {
    self.stopping.store(true, Ordering::SeqCst);
  }

  /// Whether another host stands on the same data root; as the last one goes, what it left behind is taken away.
  pub fn others_stand(&self, stand: bool) {
    if self.others.swap(stand, Ordering::SeqCst) && !stand {
      self.clear_unnamed();
      self.sweep();
    }
  }

  fn keeps_all(&self) -> bool {
    self.stopping.load(Ordering::SeqCst) || self.others.load(Ordering::SeqCst)
  }

  // Every folder a reading of this host holds: the catalogue's, and each earlier one's while something holds it.
  fn held(&self) -> BTreeSet<PathBuf> {
    let earlier = self.earlier.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut held = self.current().dirs();

    held.extend(earlier.iter().filter_map(Weak::upgrade).map(|tool| tool.dir.clone()));
    held
  }

  /// Every retired version no pointer names and nothing holds any longer taken away: no call, server or helper
  /// started from it runs. None is while this host is stopping or another stands.
  pub fn sweep(&self) {
    if self.keeps_all() {
      return;
    }

    let serving = self.current().dirs();
    let mut retired = self.retired.lock().unwrap_or_else(std::sync::PoisonError::into_inner);

    retired.retain(|tool| {
      // A folder the catalogue serves again, or a pointer still names, is no longer retired: only a version no
      // pointer names is the host's to take away.
      if serving.contains(&tool.dir) || self.named(&tool.dir) {
        return false;
      }

      if Arc::strong_count(tool) > 1 || self.held_from_earlier(tool) {
        return true;
      }

      match std::fs::remove_dir_all(&tool.dir) {
        Ok(()) => eprintln!("mcp-host: took away the retired {}", tool.dir.display()),
        Err(why) => {
          eprintln!("mcp-host: the retired {} could not be taken away: {why}", tool.dir.display())
        }
      }

      false
    });
  }

  // Whether another reading's hold on the same version is still held.
  fn held_from_earlier(&self, retired: &Arc<PlacedTool>) -> bool {
    self
      .earlier
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .iter()
      .filter(|tool| !std::ptr::eq(tool.as_ptr(), Arc::as_ptr(retired)))
      .filter_map(Weak::upgrade)
      .any(|tool| tool.dir == retired.dir)
  }

  /// Every registered version no pointer names and no reading of this host holds taken away, under the registry's
  /// lock: at the host's start and as the last other host goes. None is while this host is stopping or another
  /// stands.
  pub fn clear_unnamed(&self) {
    let Some(registry) = &self.registry else {
      return;
    };

    if self.keeps_all() {
      return;
    }

    let owned: Vec<Registry> = registry.owners().into_iter().map(|(_, owned)| owned).collect();

    for registry in std::iter::once(registry).chain(&owned) {
      let Ok(_locked) = registry.lock() else {
        continue;
      };
      let (pointers, _) = registry.entries();
      let named: BTreeSet<PathBuf> = pointers.into_iter().map(|pointer| pointer.dir).collect();

      let held = self.held();

      for (_, tool) in folders(&registry.versions()) {
        for (version, dir) in folders(&tool) {
          if version.starts_with('.') || named.contains(&dir) || held.contains(&dir) {
            continue;
          }

          match std::fs::remove_dir_all(&dir) {
            Ok(()) => eprintln!("mcp-host: took away {}, which no pointer names", dir.display()),
            Err(why) => eprintln!("mcp-host: {} could not be taken away: {why}", dir.display()),
          }
        }
      }
    }
  }

  /// The tools root and the registry read now and again once every run of changes under either has settled for
  /// `settle`, for as long as the host runs. A tools root taken away whole is made again and watched anew, and one
  /// whose real path moves — a link on its path flipped onto another release — is watched where it now lies and
  /// read there. An external server not yet listed is tried again at each reading, and once `RETRY` passes with
  /// nothing read.
  pub fn watch(self: &Arc<Self>, settle: Duration) -> notify::Result<()> {
    if self.dir.is_none() && self.registry.is_none() {
      return Ok(());
    }

    if let Some(dir) = &self.dir {
      std::fs::create_dir_all(dir).map_err(notify::Error::io)?;
    }

    let links = self.dir.as_deref().map(links_on).unwrap_or_default();
    let folders: Vec<PathBuf> =
      links.iter().filter_map(|link| link.parent().map(Path::to_path_buf)).collect();
    let mut real = match &self.dir {
      Some(dir) => Some(std::fs::canonicalize(dir).map_err(notify::Error::io)?),
      None => None,
    };
    let (changed, mut changes) = tokio::sync::mpsc::unbounded_channel::<()>();
    let owners = self.registry.as_ref().map(Registry::owners_root);

    self.externals.poke_with(changed.clone());
    let mut watcher: RecommendedWatcher = {
      let (links, folders, owners) = (links.clone(), folders.clone(), owners.clone());

      notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|event| {
          moves(&event.kind) && worth_reading(&event.paths, &links, &folders, owners.as_deref())
        }) {
          let _ = changed.send(());
        }
      })?
    };

    if let Some(real) = &real {
      watcher.watch(real, RecursiveMode::Recursive)?;
    }

    for folder in &folders {
      watcher.watch(folder, RecursiveMode::NonRecursive)?;
    }

    if let Some(registry) = &self.registry {
      std::fs::create_dir_all(registry.pointers()).map_err(notify::Error::io)?;
      watcher.watch(&registry.pointers(), RecursiveMode::NonRecursive)?;
      std::fs::create_dir_all(registry.owners_root()).map_err(notify::Error::io)?;
      watcher.watch(&registry.owners_root(), RecursiveMode::Recursive)?;
    }

    self.reread();
    self.clear_unnamed();

    let placed = self.clone();
    let dir = self.dir.clone();

    tokio::spawn(async move {
      // The external servers are listed beside the watch, never in its way: a server that has not yet answered
      // holds back no reading of the tools placed meanwhile.
      let listing = |placed: &Arc<Self>| {
        let placed = placed.clone();

        tokio::spawn(async move { placed.refresh().await });
      };

      listing(&placed);

      loop {
        let woken = if placed.externals.wanting() {
          tokio::time::timeout(external::RETRY, changes.recv()).await.unwrap_or(Some(()))
        } else {
          changes.recv().await
        };

        if woken.is_none() {
          return;
        }

        loop {
          match tokio::time::timeout(settle, changes.recv()).await {
            Ok(Some(())) => {}
            Ok(None) => return,
            Err(_) => break,
          }
        }

        if let (Some(dir), Some(was)) = (&dir, &mut real) {
          // A tools root taken away whole is made again, and its watch went with it.
          let remade = !dir.is_dir();

          if remade && let Err(why) = std::fs::create_dir_all(dir) {
            eprintln!("mcp-host: {} could not be made again: {why}", dir.display());
          }

          match std::fs::canonicalize(dir) {
            Ok(now) if remade || now != *was => {
              let _ = watcher.unwatch(was);

              match watcher.watch(&now, RecursiveMode::Recursive) {
                Ok(()) => *was = now,
                Err(why) => eprintln!("mcp-host: {} could not be watched again: {why}", now.display()),
              }
            }
            Ok(_) => {}
            Err(why) => eprintln!("mcp-host: {} could not be followed: {why}", dir.display()),
          }
        }

        placed.reread();
        listing(&placed);
      }
    });

    Ok(())
  }
}

/// Whether a change is worth reading the catalogue again for: one under the owners' registries that touches an
/// owner's folder or its pointers, never a version folder being written or taken away; or any other the watched
/// folders' rule keeps (「concerns」).
pub fn worth_reading(
  paths: &[PathBuf],
  links: &[PathBuf],
  folders: &[PathBuf],
  owners: Option<&Path>,
) -> bool {
  if paths.is_empty() {
    return true;
  }

  let (owned, rest): (Vec<&PathBuf>, Vec<&PathBuf>) =
    paths.iter().partition(|path| owners.is_some_and(|root| path.starts_with(root)));
  let rest: Vec<PathBuf> = rest.into_iter().cloned().collect();
  let pointer_moved = owned.iter().any(|path| {
    owners.and_then(|root| path.strip_prefix(root).ok()).is_some_and(|under| {
      let parts: Vec<_> = under.components().collect();

      parts.len() <= 1 || parts[1].as_os_str() == "registry"
    })
  });

  pointer_moved || (!rest.is_empty() && concerns(&rest, links, folders))
}

/// Every link on the way to `dir`, itself included where it is one: a rename over any of them moves where
/// `dir` really lies.
fn links_on(dir: &Path) -> Vec<PathBuf> {
  dir
    .ancestors()
    .filter(|step| std::fs::symlink_metadata(step).is_ok_and(|meta| meta.file_type().is_symlink()))
    .map(Path::to_path_buf)
    .collect()
}

/// Whether a change concerns a watched folder: one under it, or one in a directory a link on its way stands in
/// that touches the link itself. The rest of such a directory — the deploy tree's neighbours — is no reason to
/// read.
pub fn concerns(paths: &[PathBuf], links: &[PathBuf], folders: &[PathBuf]) -> bool {
  paths.is_empty()
    || paths.iter().any(|path| {
      links.contains(path)
        || !path.parent().is_some_and(|parent| folders.iter().any(|folder| folder == parent))
    })
}
