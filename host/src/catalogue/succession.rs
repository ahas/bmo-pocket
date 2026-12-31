//! The apps of an account that is deleted for good passed to a head of their company (docs/catalogue.md, 「When an
//! account or a company is deleted for good」).

use std::collections::BTreeSet;
use std::path::Path;

use super::judge::Judge;
use super::{Catalogue, Record, every_catalogue, owners, pass};
use crate::account::{Account, subject_of};

/// Every app the account being deleted owns in any company's catalogue passed to that company's head. Every head is
/// read before the first app passes, so an account service that does not answer leaves all of them as they are.
/// Where no account service judges, nothing passes.
pub(crate) async fn pass_deleted(account: &Account, data_root: &Path, deleted: &str) -> Result<(), String> {
  let Ok(judge) = Judge::of(account) else {
    return Ok(());
  };
  let mut passing = Vec::new();

  for catalogue in every_catalogue(data_root) {
    if catalogue.list().iter().any(|record| record.owner == deleted) {
      let head = judge.relations().head(&catalogue.company, deleted).await?;

      passing.push((catalogue, head.unwrap_or_default()));
    }
  }

  for (catalogue, head) in passing {
    pass_apps(judge, data_root, &catalogue, deleted, &head).await?;
  }

  Ok(())
}

/// The apps a reading found with no owner passed to the company's head, where it has one by now; an account service
/// that does not answer leaves them to the next reading.
pub(super) async fn pass_ownerless(
  judge: Judge<'_>,
  data_root: &Path,
  catalogue: &Catalogue,
  records: &mut [Record],
) {
  if !records.iter().any(|record| record.owner.is_empty()) {
    return;
  }

  let Ok(Some(head)) = judge.relations().head(&catalogue.company, "").await else {
    return;
  };

  match pass_apps(judge, data_root, catalogue, "", &head).await {
    Ok(()) => {
      for record in records.iter_mut().filter(|record| record.owner.is_empty()) {
        record.owner.clone_from(&head);
      }
    }
    Err(why) => eprintln!("catalogue: the apps of no owner were not passed: {why}"),
  }
}

// The apps `from` owns passed to `to`, either empty for no owner, and the new owner written.
async fn pass_apps(
  judge: Judge<'_>,
  data_root: &Path,
  catalogue: &Catalogue,
  from: &str,
  to: &str,
) -> Result<(), String> {
  if from == to {
    return Ok(());
  }

  let passed = pass(catalogue, from, to)?;
  let records: Vec<Record> = passed.iter().filter_map(|id| catalogue.get(id)).collect();
  let new_owner = if to.is_empty() { "nobody" } else { to };

  for id in &passed {
    eprintln!("catalogue: the app {id} of company {} passed to {new_owner}", catalogue.company);
  }

  owners::file_owners(judge, data_root, &catalogue.company, &records).await;
  Ok(())
}

/// What a host that is starting has judged of the owners its catalogues name, so that each is asked of until it is
/// judged and said once while it is not.
#[derive(Default)]
pub(crate) struct Sweep {
  standing: BTreeSet<String>,
  said: BTreeSet<(String, String)>,
}

impl Sweep {
  /// Every app whose owner stands no longer, or that has none, passed to its company's head. Answers the owners not
  /// judged, which a later turn asks of again.
  pub(crate) async fn turn(&mut self, judge: Judge<'_>, data_root: &Path) -> BTreeSet<String> {
    let mut unjudged = BTreeSet::new();

    for catalogue in every_catalogue(data_root) {
      let named: BTreeSet<String> = catalogue.list().into_iter().map(|record| record.owner).collect();

      for owner in named {
        if let Err(why) = self.judge(judge, data_root, &catalogue, &owner).await {
          if self.said.insert((catalogue.company.clone(), owner.clone())) {
            eprintln!("catalogue: the apps of company {} are not judged yet: {why}", catalogue.company);
          }

          unjudged.insert(owner);
        }
      }
    }

    unjudged
  }

  async fn judge(
    &mut self,
    judge: Judge<'_>,
    data_root: &Path,
    catalogue: &Catalogue,
    owner: &str,
  ) -> Result<(), String> {
    if !owner.is_empty() {
      if subject_of(owner).is_none() || self.standing.contains(owner) {
        return Ok(());
      }

      if judge.relations().stands(owner).await? {
        self.standing.insert(owner.to_owned());
        return Ok(());
      }
    }

    let head = judge.relations().head(&catalogue.company, owner).await?.unwrap_or_default();

    pass_apps(judge, data_root, catalogue, owner, &head).await
  }
}
