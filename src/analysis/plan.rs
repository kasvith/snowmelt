use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::ids::Found;
use super::links::Links;
use super::objects::{is_param, param_name, placeable, singular, Analysis};
use crate::model::{Method, Operation, Part};

/// Object → the places where an id of it is.
pub type Places = BTreeMap<String, BTreeSet<String>>;

/// For every mutation, which cached queries are now stale. Every map, a struct included, is
/// sorted by key.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Plan {
  pub version: u32,
  pub objects: BTreeMap<String, Object>,
  pub queries: BTreeMap<String, Query>,
  pub mutations: BTreeMap<String, Mutation>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Object {
  #[serde(skip_serializing_if = "BTreeSet::is_empty")]
  pub belongs_to: BTreeSet<String>,
  #[serde(skip_serializing_if = "BTreeSet::is_empty")]
  pub has_many: BTreeSet<String>,
  /// Every object reached through what it belongs to and what has many of it, without itself.
  #[serde(skip_serializing_if = "BTreeSet::is_empty")]
  pub invalidates: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Query {
  #[serde(skip_serializing_if = "BTreeSet::is_empty")]
  pub collections: BTreeSet<String>,
  /// Object → the own ids of its copies in the response: a removed object leaves these.
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub copies: Places,
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub ids: Places,
  /// Named record → the own ids of its copies in the response: a written record replaces these.
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub records: Places,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Mutation {
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub ids: Places,
  #[serde(skip_serializing_if = "BTreeSet::is_empty")]
  pub invalidates: BTreeSet<String>,
  /// Queries it leaves as they are, whatever else it says.
  #[serde(skip_serializing_if = "BTreeSet::is_empty")]
  pub keeps: BTreeSet<String>,
  /// Object → where the id of the one it deletes is: the end of its path.
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub removes: Places,
  /// Objects whose queries lose their data; a query it resets is not also invalidated.
  #[serde(skip_serializing_if = "BTreeSet::is_empty")]
  pub resets: BTreeSet<String>,
  /// Refreshes when it fails too: the conventions say the server may have changed something.
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub settled: bool,
  /// Named record → the own ids of the copies its response holds: the newest there are.
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub writes: Places,
}

pub(crate) fn json(plan: &Plan) -> String {
  let mut text = serde_json::to_string_pretty(plan).unwrap_or_default();
  text.push('\n');
  text
}

/// 6. What an operation names: the ids in its arguments and its response, and its collections.
pub(crate) struct Facts {
  pub ids: Vec<Found>,
  pub shows: Vec<Found>,
  pub collections: Vec<String>,
  /// The object a `DELETE` removes, and where its id is: the one its path ends in the id of.
  pub removes: Option<(String, String)>,
  /// The roots whose walk was cut: `input.body`, `response`.
  pub cut: Vec<String>,
}

impl Analysis<'_> {
  pub(crate) fn facts(&self, op: &Operation) -> Facts {
    let segments = &op.transport.segments();
    let mut ids: Vec<Found> = segments
      .iter()
      .enumerate()
      .filter(|(_, segment)| is_param(segment) && placeable(param_name(segment)))
      .map(|(at, segment)| {
        let name = param_name(segment);
        Found::new(
          name,
          format!("input.{name}"),
          self.param_lookup(segments, at),
        )
      })
      .collect();
    let in_path: BTreeSet<String> = ids
      .iter()
      .filter_map(Found::object)
      .map(String::from)
      .collect();
    for param in op.sent(Part::Query).filter(|p| placeable(&p.name)) {
      let lookup = self.object_of(&param.name);
      ids.push(Found {
        optional: !param.required,
        ..Found::new(&param.name, format!("input.{}", param.name), lookup)
      });
    }
    let mut cut = Vec::new();
    for field in op.sent(Part::Body) {
      let root = format!("input.{}", field.name);
      let (body, body_cut) = self.ids_in(Some(&field.ty), &root, false);
      ids.extend(body);
      cut.extend(body_cut.then_some(root));
    }
    let (mut shows, response_cut) = self.ids_in(op.response.as_ref(), "response", false);
    cut.extend(response_cut.then(|| "response".to_string()));
    self.mark_links(&mut shows);
    let mut collections = self.collections(segments);
    collections.retain(|object| !in_path.contains(object));
    // `DELETE /groups/{id}/books/{bookId}` may take a book out of a group and delete no book, so
    // the id must be the only one in the path, and name what the segment before it names.
    let params = segments.iter().filter(|segment| is_param(segment)).count();
    let removes = match segments.as_slice() {
      [.., before, last]
        if op.transport.method == Method::Delete
          && params == 1
          && is_param(last)
          // As for an id: a name with a dot or a bracket has no place.
          && placeable(param_name(last))
          && !is_param(before) =>
      {
        let lookup = self.param_lookup(segments, segments.len().saturating_sub(1));
        let object = lookup.object().filter(|object| *object == singular(before));
        object.map(|object| (object.to_string(), format!("input.{}", param_name(last))))
      }
      _ => None,
    };
    Facts {
      ids,
      shows,
      removes,
      collections,
      cut,
    }
  }

  /// A record that names what it belongs to beside its own id: that is the link, not a copy of it.
  fn mark_links(&self, shows: &mut [Found]) {
    let parent = |at: &str| {
      at.rsplit_once('.')
        .map_or(at, |(parent, _)| parent)
        .to_string()
    };
    let owns: Vec<String> = shows
      .iter()
      .filter(|id| id.own)
      .map(|id| parent(&id.at))
      .collect();
    for id in shows.iter_mut() {
      if !id.own
        && id.object().is_some()
        && !self.is_many(&id.name)
        && owns.contains(&parent(&id.at))
      {
        id.link = true;
      }
    }
  }
}

/// The places of each named record's copies.
fn records<'f>(ids: impl Iterator<Item = &'f Found>) -> Places {
  let mut places = Places::new();
  for id in ids {
    if let Some(record) = &id.record {
      places
        .entry(record.clone())
        .or_default()
        .insert(id.at.clone());
    }
  }
  places
}

fn group<'f>(ids: impl Iterator<Item = &'f Found>) -> Places {
  let mut places = Places::new();
  for id in ids {
    if let Some(object) = id.object() {
      places
        .entry(object.to_string())
        .or_default()
        .insert(id.at.clone());
    }
  }
  places
}

/// Every object reached from `start` through "what I belong to" and "what has many of me".
fn closure(start: Vec<String>, belongs_to: &Links, has_many: &Links) -> Vec<String> {
  let mut reached: Vec<String> = Vec::new();
  for object in start {
    if !reached.contains(&object) {
      reached.push(object);
    }
  }
  let mut next = 0;
  while let Some(object) = reached.get(next).cloned() {
    next = next.saturating_add(1);
    let above = belongs_to.get(&object).into_iter().flatten();
    let containers = has_many
      .iter()
      .filter(|(_, many)| many.contains(&object))
      .map(|(container, _)| container);
    for other in above.chain(containers) {
      if !reached.contains(other) {
        reached.push(other.clone());
      }
    }
  }
  reached
}

fn shape(segments: &[String]) -> Vec<&str> {
  segments
    .iter()
    .map(|segment| {
      if is_param(segment) {
        "{}"
      } else {
        segment.as_str()
      }
    })
    .collect()
}

/// 7. The plan: objects and links, query ids and collections, mutation ids and invalidations.
pub(crate) fn build(
  objects: &[String],
  ops: &[Operation],
  facts: &[Facts],
  belongs_to: &Links,
  has_many: &Links,
) -> Plan {
  let mut plan = Plan {
    version: 4,
    ..Plan::default()
  };
  for object in objects {
    let reached = closure(vec![object.clone()], belongs_to, has_many);
    plan.objects.insert(
      object.clone(),
      Object {
        belongs_to: belongs_to.get(object).cloned().unwrap_or_default(),
        has_many: has_many.get(object).cloned().unwrap_or_default(),
        invalidates: reached
          .into_iter()
          .filter(|other| other != object)
          .collect(),
      },
    );
  }
  for (op, facts) in ops.iter().zip(facts) {
    if op.is_query() {
      let shown = facts.shows.iter().filter(|id| !id.link);
      let copies = || facts.shows.iter().filter(|id| id.own);
      let query = Query {
        collections: facts.collections.iter().cloned().collect(),
        ids: group(facts.ids.iter().chain(shown)),
        copies: group(copies()),
        records: records(copies()),
      };
      plan.queries.insert(op.name.clone(), query);
    } else {
      let ids = group(facts.ids.iter().chain(&facts.shows));
      let start = ids.keys().chain(&facts.collections).cloned().collect();
      let invalidates = closure(start, belongs_to, has_many)
        .into_iter()
        .filter(|object| !ids.contains_key(object))
        .collect();
      // What it deleted is not written back.
      let written = facts.shows.iter().filter(|id| {
        id.own && id.object() != facts.removes.as_ref().map(|(object, _)| object.as_str())
      });
      let mutation = Mutation {
        ids,
        invalidates,
        writes: records(written),
        removes: facts
          .removes
          .iter()
          .map(|(object, at)| (object.clone(), BTreeSet::from([at.clone()])))
          .collect(),
        ..Mutation::default()
      };
      plan.mutations.insert(op.name.clone(), mutation);
    }
  }
  add_places(&mut plan, ops);
  plan
}

/// Leaves out a copy nothing writes or removes, and a write no query has a copy of.
pub(crate) fn prune(plan: &mut Plan) {
  let of = |facts: fn(&Mutation) -> Vec<&String>| -> BTreeSet<String> {
    let all = plan.mutations.values().flat_map(facts);
    all.cloned().collect()
  };
  let written = of(|mutation| mutation.writes.keys().collect());
  let removed = of(|mutation| mutation.removes.keys().collect());
  let mut held = BTreeSet::new();
  for query in plan.queries.values_mut() {
    query.copies.retain(|object, _| removed.contains(object));
    query.records.retain(|record, _| written.contains(record));
    held.extend(query.records.keys().cloned());
  }
  for mutation in plan.mutations.values_mut() {
    mutation.writes.retain(|record, _| held.contains(record));
  }
}

/// A path place stands for "the same URL": `PUT /settings/opening-hours` makes `GET /settings`
/// stale.
fn add_places(plan: &mut Plan, ops: &[Operation]) {
  let paths: Vec<(&Operation, Vec<String>)> =
    ops.iter().map(|op| (op, op.transport.segments())).collect();
  let (queries, mutations): (Vec<_>, Vec<_>) = paths.iter().partition(|(op, _)| op.is_query());
  let query_shapes: BTreeSet<Vec<&str>> = queries
    .iter()
    .map(|(_, segments)| shape(segments))
    .collect();
  for (mutation, segments) in mutations {
    let own = shape(segments);
    let ends_in_param = segments.last().is_some_and(|last| is_param(last));
    let place = if query_shapes.contains(&own) || ends_in_param {
      &own[..]
    } else {
      own.split_last().map_or(&own[..], |(_, above)| above)
    };
    if place.is_empty() {
      continue;
    }
    let object = format!("/{}", place.join("/"));
    let last = place.iter().rposition(|segment| *segment == "{}");
    let param_at = |segments: &[String]| {
      let name = last
        .and_then(|at| segments.get(at))
        .map(|segment| param_name(segment));
      name
        .filter(|name| placeable(name))
        .map(|name| format!("input.{name}"))
    };
    let mutation_at = param_at(segments);
    if last.is_some() && mutation_at.is_none() {
      continue;
    }
    let mut used = false;
    for (query, query_segments) in &queries {
      let theirs = shape(query_segments);
      let under = theirs.starts_with(place)
        && !theirs
          .get(place.len()..)
          .unwrap_or_default()
          .contains(&"{}");
      let Some(entry) = plan.queries.get_mut(&query.name).filter(|_| under) else {
        continue;
      };
      match param_at(query_segments) {
        Some(at) => {
          entry.ids.entry(object.clone()).or_default().insert(at);
        }
        None if last.is_none() => {
          entry.collections.insert(object.clone());
        }
        None => continue,
      }
      used = true;
    }
    let Some(entry) = plan.mutations.get_mut(&mutation.name).filter(|_| used) else {
      continue;
    };
    match mutation_at {
      Some(at) => {
        entry.ids.entry(object).or_default().insert(at);
      }
      None => {
        entry.invalidates.insert(object);
      }
    }
  }
}
