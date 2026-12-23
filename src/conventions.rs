use std::collections::BTreeMap;

use serde::Deserialize;

/// What differs between APIs, read from a `snowmelt.toml`. Every key is optional.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Conventions {
  /// The name of the generated package.
  pub package: String,
  /// A prefix every path may start with, removed before objects are found: `/api`.
  pub strip: String,
  /// How an id name ends: one, then many.
  pub ids: [String; 2],
  /// Names that are ids as they are: `symbol`. Each is its own object.
  pub keys: Vec<String>,
  /// Objects that are on every record, so a field that names one is not a link.
  pub tenant: Vec<String>,
  /// POSTs that only read: each is planned and written as a query.
  pub queries: Vec<String>,
  /// Mutations that refresh when they fail too: the server may have changed something.
  pub settled: Vec<String>,
  /// Mutation → objects it makes stale that its input and response never name.
  pub invalidates: BTreeMap<String, Vec<String>>,
  /// Mutation → objects whose data it replaces: their queries are reset.
  pub resets: BTreeMap<String, Vec<String>>,
  /// Mutation → queries it leaves as they are, each by its name or as an object's queries.
  pub keeps: BTreeMap<String, Vec<String>>,
  /// Mutation → the only objects and queries it makes stale, in place of what the plan finds.
  pub only: BTreeMap<String, Vec<String>>,
  /// Mutation → the objects it deletes, by the id in its path; an empty list for none.
  pub removes: BTreeMap<String, Vec<String>>,
  /// Mutation → an empty list: its answer is written into no query.
  pub writes: BTreeMap<String, Vec<String>>,
}

impl Default for Conventions {
  fn default() -> Self {
    Conventions {
      package: "data".into(),
      strip: String::new(),
      ids: ["Id".into(), "Ids".into()],
      keys: Vec::new(),
      tenant: vec!["user".into()],
      queries: Vec::new(),
      settled: Vec::new(),
      invalidates: BTreeMap::new(),
      resets: BTreeMap::new(),
      keeps: BTreeMap::new(),
      only: BTreeMap::new(),
      removes: BTreeMap::new(),
      writes: BTreeMap::new(),
    }
  }
}

impl Conventions {
  pub fn from_toml(text: &str) -> Result<Conventions, String> {
    let conventions: Conventions =
      toml::from_str(text).map_err(|error| error.message().replace('\n', " "))?;
    if conventions.ids.iter().any(String::is_empty) {
      return Err("`ids` needs two endings that are not empty".into());
    }
    // A key is an object, and an object that starts with `/` is taken as a path place.
    if let Some(key) = conventions.keys.iter().find(|key| key.starts_with('/')) {
      return Err(format!("`keys` has `{key}`: a key cannot start with `/`"));
    }
    Ok(conventions)
  }

  /// Every declaration: its table, its mutation and its objects.
  pub(crate) fn declarations(&self) -> impl Iterator<Item = (&'static str, &String, &Vec<String>)> {
    [("invalidates", &self.invalidates), ("resets", &self.resets)]
      .into_iter()
      .flat_map(|(table, declared)| {
        declared
          .iter()
          .map(move |(mutation, objects)| (table, mutation, objects))
      })
  }
}
