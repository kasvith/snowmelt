//! What the model means for a cache: its objects, the ids each operation has, and the plan. It
//! reads the model, never the description; the REST naming rules read the HTTP transport.

mod ids;
pub(crate) mod join;
mod links;
mod objects;
pub(crate) mod plan;

use std::collections::BTreeMap;

use crate::model::{Model, Operation};
use crate::{Conventions, Warning};
use join::{class, Class};
use objects::{Analysis, Lookup};
use plan::{Facts, Plan};

/// The plan of a model with what the conventions declare, and the warnings that belong to
/// finding it.
pub(crate) fn analyse(
  model: &Model,
  conventions: Option<&Conventions>,
) -> Result<(Plan, Vec<Warning>), String> {
  let analysis = Analysis::new(model);
  let (belongs_to, has_many) = analysis.links();
  let ops = &model.operations;
  let facts: Vec<Facts> = ops.iter().map(|op| analysis.facts(op)).collect();
  let mut plan = plan::build(&analysis.objects, ops, &facts, &belongs_to, &has_many);
  // No target has a call for an operation left out of it.
  for op in ops.iter().filter(|op| !op.flat()) {
    plan.queries.remove(&op.name);
    plan.mutations.remove(&op.name);
  }
  if let Some(conventions) = conventions {
    declare(&mut plan, ops, conventions)?;
  }
  let warnings = warnings(ops, &facts, &plan);
  Ok((plan, warnings))
}

/// Adds each declared object, with every object it invalidates, to its mutation.
fn declare(plan: &mut Plan, ops: &[Operation], conventions: &Conventions) -> Result<(), String> {
  for (table, name, objects) in conventions.declarations() {
    let refused = |why: String| format!("the conventions' `[{table}]` has `{name}`: {why}");
    let op = ops.iter().find(|op| op.name == *name);
    let op = op.ok_or_else(|| refused(crate::explain::unknown(ops, name)))?;
    let Some(mutation) = plan.mutations.get_mut(name) else {
      return Err(refused(if op.is_query() {
        "it is a query, not a mutation".into()
      } else {
        "the plan leaves it out, because its input cannot be flat".into()
      }));
    };
    if objects.is_empty() {
      return Err(refused("its list of objects is empty".into()));
    }
    let set = if table == "resets" {
      &mut mutation.resets
    } else {
      &mut mutation.invalidates
    };
    for name in objects {
      let object = plan.objects.get(name);
      let object = object.ok_or_else(|| refused(format!("no object is named `{name}`")))?;
      set.insert(name.clone());
      set.extend(object.invalidates.iter().cloned());
    }
  }
  Ok(())
}

fn warnings(ops: &[Operation], facts: &[Facts], plan: &Plan) -> Vec<Warning> {
  let mutations = || ops.iter().filter(|op| !op.is_query());
  let no_invalidation = mutations()
    .filter(|op| {
      let mutation = plan.mutations.get(&op.name);
      mutation.is_some_and(|mutation| class(plan, mutation) == Class::NoInvalidation)
    })
    .map(Operation::title)
    .collect();
  // A query with no response is typed unknown; a mutation with no response type has no id from
  // it.
  let no_response = ops
    .iter()
    .filter(|op| op.flat())
    .filter(|op| {
      let response = op.response.as_ref();
      if op.is_query() {
        response.is_none()
      } else {
        response.and_then(|ty| ty.content()).is_none()
      }
    })
    .map(Operation::title)
    .collect();
  let mut unmatched: BTreeMap<&str, usize> = BTreeMap::new();
  let mut loose: BTreeMap<(&str, &str), usize> = BTreeMap::new();
  for found in facts
    .iter()
    .flat_map(|facts| facts.ids.iter().chain(&facts.shows))
  {
    let count = match &found.lookup {
      Lookup::Unmatched => unmatched.entry(&found.name).or_default(),
      Lookup::Loose(object) => loose.entry((&found.name, object)).or_default(),
      _ => continue,
    };
    *count = count.saturating_add(1);
  }
  let cut = ops
    .iter()
    .zip(facts)
    .flat_map(|(op, facts)| {
      facts
        .cut
        .iter()
        .map(|root| format!("{}: {root}", op.title()))
    })
    .collect();
  let places = |n: &usize| crate::report::plural(*n, "place");
  let all = [
    ("no-invalidation", no_invalidation),
    ("no-response", no_response),
    (
      "unmatched-id",
      unmatched
        .iter()
        .map(|(name, n)| format!("{name} ({})", places(n)))
        .collect(),
    ),
    (
      "loose-match",
      loose
        .iter()
        .map(|((name, object), n)| format!("{name} as {object} ({})", places(n)))
        .collect(),
    ),
    ("cut", cut),
  ];
  crate::warnings(all)
}
