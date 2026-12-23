//! What the model means for a cache: its objects, the ids each operation has, and the plan. It
//! reads the model, never the description; the REST naming rules read the HTTP transport.

mod ids;
pub(crate) mod join;
mod links;
mod objects;
pub(crate) mod plan;

use std::collections::BTreeMap;

use crate::model::{Model, Operation, Part};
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
  // Before, so that a line is judged by what the plan keeps; after, for what the line took away.
  plan::prune(&mut plan);
  if let Some(conventions) = conventions {
    effects(&mut plan, ops, conventions)?;
  }
  plan::prune(&mut plan);
  if let Some(conventions) = conventions {
    for name in &conventions.settled {
      let refused = |why: String| format!("the conventions' `settled` has `{name}`: {why}");
      if !ops.iter().any(|op| op.name == *name) {
        return Err(refused(crate::explain::unknown(ops, name)));
      }
      let mutation = plan.mutations.get_mut(name);
      mutation
        .ok_or_else(|| refused("it is not a mutation of the plan".into()))?
        .settled = true;
    }
    declare(&mut plan, ops, conventions)?;
    only(&mut plan, ops, conventions)?;
    keep(&mut plan, ops, conventions)?;
  }
  let warnings = warnings(ops, &facts, &plan);
  Ok((plan, warnings))
}

/// Adds each declared object, with every object it invalidates, or each declared query, to its
/// mutation.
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
      // A query's own name is a place only it collects, so a mutation can reach it alone. An
      // object of the same name comes first, as it did before a query could be named.
      if let Some(object) = plan.objects.get(name) {
        set.extend(object.invalidates.iter().cloned());
      } else if let Some(query) = plan.queries.get_mut(name) {
        query.collections.insert(name.clone());
      } else {
        return Err(refused(format!("no object or query is named `{name}`")));
      }
      set.insert(name.clone());
    }
  }
  Ok(())
}

/// What the conventions say a mutation's answer shows at once, in place of what the plan found: the
/// objects it removes, and no written record.
fn effects(plan: &mut Plan, ops: &[Operation], conventions: &Conventions) -> Result<(), String> {
  let tables = [
    ("removes", &conventions.removes),
    ("writes", &conventions.writes),
  ];
  for (table, declared) in tables {
    for (name, listed) in declared {
      let refused = |why: String| format!("the conventions' `[{table}]` has `{name}`: {why}");
      let op = ops.iter().find(|op| op.name == *name);
      let op = op.ok_or_else(|| refused(crate::explain::unknown(ops, name)))?;
      let Some(mutation) = plan.mutations.get_mut(name) else {
        return Err(refused("it is not a mutation of the plan".into()));
      };
      let found = if table == "removes" {
        &mut mutation.removes
      } else {
        &mut mutation.writes
      };
      // An empty list turns off what the plan found; one that turns off nothing is a mistake.
      if listed.is_empty() && found.is_empty() {
        return Err(refused(format!("the plan found that it {table} nothing")));
      }
      found.clear();
      if table == "writes" && !listed.is_empty() {
        return Err(refused(
          "only an empty list is known, which keeps its answer out of every query".into(),
        ));
      }
      for object in listed {
        if !plan.objects.contains_key(object) {
          return Err(refused(format!("no object is named `{object}`")));
        }
        // Only an id in the path says which one is gone.
        let in_path = |place: &&String| {
          let mut path = op.sent(Part::Path);
          path.any(|param| **place == format!("input.{}", param.name))
        };
        let places = mutation.ids.get(object).into_iter().flatten();
        let places: std::collections::BTreeSet<String> = places.filter(in_path).cloned().collect();
        if places.is_empty() {
          return Err(refused(format!("its path has no id of `{object}`")));
        }
        mutation.removes.insert(object.clone(), places);
      }
    }
  }
  Ok(())
}

/// Makes each listed object and query stale whole after its mutation, and keeps every other query
/// the plan would make stale. A query added to the API later is kept too.
fn only(plan: &mut Plan, ops: &[Operation], conventions: &Conventions) -> Result<(), String> {
  for (name, listed) in &conventions.only {
    let refused = |why: String| format!("the conventions' `[only]` has `{name}`: {why}");
    if !ops.iter().any(|op| op.name == *name) {
      return Err(refused(crate::explain::unknown(ops, name)));
    }
    let Some(mut mutation) = plan.mutations.get(name).cloned() else {
      return Err(refused("it is not a mutation of the plan".into()));
    };
    let tables = [
      ("invalidates", &conventions.invalidates),
      ("resets", &conventions.resets),
      ("keeps", &conventions.keeps),
    ];
    if let Some((table, _)) = tables.iter().find(|(_, table)| table.contains_key(name)) {
      return Err(refused(format!("`[{table}]` has it too")));
    }
    for listed in listed {
      if !plan.objects.contains_key(listed) {
        // As in `[invalidates]`: a query's own name is a place only it collects.
        let query = plan.queries.get_mut(listed);
        let query =
          query.ok_or_else(|| refused(format!("no object or query is named `{listed}`")))?;
        query.collections.insert(listed.clone());
      }
      mutation.invalidates.insert(listed.clone());
    }
    let wanted = |query: &plan::Query| {
      let mut places = query.collections.iter().chain(query.ids.keys());
      places.any(|place| listed.contains(place))
    };
    mutation.keeps = plan
      .queries
      .iter()
      .filter(|(query, facts)| !wanted(facts) && join::join(&mutation, query, facts).is_some())
      .map(|(query, _)| query.clone())
      .collect();
    plan.mutations.insert(name.clone(), mutation);
  }
  Ok(())
}

/// Adds each query the conventions say a mutation leaves as it is: one by its name, or every
/// query of an object. One that the mutation would not make stale is refused, so a line that no
/// longer does anything is found.
fn keep(plan: &mut Plan, ops: &[Operation], conventions: &Conventions) -> Result<(), String> {
  for (name, kept) in &conventions.keeps {
    let refused = |why: String| format!("the conventions' `[keeps]` has `{name}`: {why}");
    if !ops.iter().any(|op| op.name == *name) {
      return Err(refused(crate::explain::unknown(ops, name)));
    }
    let Some(mutation) = plan.mutations.get(name) else {
      return Err(refused("it is not a mutation of the plan".into()));
    };
    if kept.is_empty() {
      return Err(refused("its list of queries is empty".into()));
    }
    let mut keeps = std::collections::BTreeSet::new();
    for kept in kept {
      let of_object = plan.objects.contains_key(kept);
      if !of_object && !plan.queries.contains_key(kept) {
        return Err(refused(format!("no object or query is named `{kept}`")));
      }
      let before = keeps.len();
      keeps.extend(
        plan
          .queries
          .iter()
          .filter(|(query, facts)| {
            if of_object {
              facts.collections.contains(kept) || facts.ids.contains_key(kept)
            } else {
              *query == kept
            }
          })
          .filter(|(query, facts)| join::join(mutation, query, facts).is_some())
          .map(|(query, _)| query.clone()),
      );
      if keeps.len() == before {
        return Err(refused(format!("it makes no query of `{kept}` stale")));
      }
    }
    if let Some(mutation) = plan.mutations.get_mut(name) {
      mutation.keeps = keeps;
    }
  }
  Ok(())
}

fn warnings(ops: &[Operation], facts: &[Facts], plan: &Plan) -> Vec<Warning> {
  let mutations = || ops.iter().filter(|op| !op.is_query());
  let no_invalidation = mutations()
    .filter(|op| {
      let mutation = plan.mutations.get(&op.name);
      // One that keeps queries invalidates none because the conventions say so.
      mutation.is_some_and(|mutation| {
        mutation.keeps.is_empty() && class(plan, mutation) == Class::NoInvalidation
      })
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
  // The mutation's only ids of an object may be left out of what is sent, and then no query of
  // that object goes stale by id.
  let mut optional = Vec::new();
  for (op, facts) in ops.iter().zip(facts) {
    let Some(mutation) = plan.mutations.get(&op.name) else {
      continue;
    };
    for (object, at) in &mutation.ids {
      let sent = |place: &String| facts.ids.iter().find(|found| found.at == *place);
      if !mutation.invalidates.contains(object)
        && at
          .iter()
          .all(|place| sent(place).is_some_and(|found| found.optional))
        && plan
          .queries
          .values()
          .any(|query| query.ids.contains_key(object))
      {
        let at: Vec<&str> = at.iter().map(String::as_str).collect();
        optional.push(format!("{}: {object} at {}", op.title(), at.join(", ")));
      }
    }
  }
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
    ("optional-id", optional),
    ("cut", cut),
  ];
  crate::warnings(all)
}
