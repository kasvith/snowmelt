use std::collections::BTreeSet;

use super::plan::{Mutation, Places, Plan, Query};

/// Why a finished mutation makes a cached query stale.
pub(crate) struct Hit<'p> {
  /// Reset, and so not invalidated: an object it collects (`true`) or has ids of that the
  /// mutation resets.
  pub(crate) reset: Vec<(bool, &'p str)>,
  /// Stale whatever its ids: an object it collects (`true`) or has ids of that the mutation has
  /// ids of or invalidates.
  pub(crate) whole: Vec<(bool, &'p str)>,
  /// Stale when an id matches: objects both the query and the mutation have ids of.
  pub(crate) by_id: Vec<&'p str>,
}

impl Hit<'_> {
  /// Through an object that is not a path place.
  pub(crate) fn by_object(&self) -> bool {
    let whole = self.reset.iter().chain(&self.whole);
    let whole = whole.map(|(_, object)| object);
    whole
      .chain(&self.by_id)
      .any(|object| !object.starts_with('/'))
  }
}

/// What the query collects (`true`) or has ids of among `objects`, and what it collects in `ids`.
fn through<'p>(query: &'p Query, objects: &BTreeSet<String>, ids: &Places) -> Vec<(bool, &'p str)> {
  let collections = query
    .collections
    .iter()
    .filter(|object| ids.contains_key(*object) || objects.contains(*object));
  let named = query.ids.keys().filter(|object| objects.contains(*object));
  collections
    .map(|object| (true, object.as_str()))
    .chain(named.map(|object| (false, object.as_str())))
    .collect()
}

/// The join, for one mutation and one query.
pub(crate) fn join<'p>(mutation: &'p Mutation, name: &str, query: &'p Query) -> Option<Hit<'p>> {
  if mutation.keeps.contains(name) {
    return None;
  }
  let reset = through(query, &mutation.resets, &Places::new());
  let whole = through(query, &mutation.invalidates, &mutation.ids);
  let by_id: Vec<&str> = query
    .ids
    .keys()
    .filter(|object| mutation.ids.contains_key(*object))
    .map(String::as_str)
    .collect();
  (!reset.is_empty() || !whole.is_empty() || !by_id.is_empty()).then_some(Hit {
    reset,
    whole,
    by_id,
  })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
  /// Invalidates no query.
  NoInvalidation,
  /// Invalidates or resets at least one query through an object that is not a path place.
  ByIds,
  /// Invalidates queries only through path places.
  ByUrl,
}

pub(crate) fn class(plan: &Plan, mutation: &Mutation) -> Class {
  let hits: Vec<Hit> = plan
    .queries
    .iter()
    .filter_map(|(name, query)| join(mutation, name, query))
    .collect();
  if hits.is_empty() {
    Class::NoInvalidation
  } else if hits.iter().any(Hit::by_object) {
    Class::ByIds
  } else {
    Class::ByUrl
  }
}
