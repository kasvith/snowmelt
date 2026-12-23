use std::collections::BTreeSet;

use crate::analysis::join::{join, Hit};
use crate::analysis::plan::Places;
use crate::model::Operation;
use crate::Compiled;

/// One mutation and every query it makes stale, or one query and every mutation that makes it
/// stale.
pub fn explain(compiled: &Compiled, name: &str) -> Result<String, String> {
  let Some(op) = compiled.model.operations.iter().find(|op| op.name == name) else {
    return Err(unknown(&compiled.model.operations, name));
  };
  let plan = &compiled.plan;
  let mut out = vec![format!("{:<35} {}", op.name, op.title())];
  let mut facts: Vec<(&str, &str, String)> = Vec::new();
  let mut hits: Vec<(&str, &Places, Hit)> = Vec::new();
  let other = if let Some(mutation) = plan.mutations.get(name) {
    facts.extend(places("ids", &mutation.ids));
    facts.extend(
      mutation
        .invalidates
        .iter()
        .map(|object| ("invalidates", object.as_str(), String::new())),
    );
    facts.extend(
      mutation
        .resets
        .iter()
        .map(|object| ("resets", object.as_str(), String::new())),
    );
    facts.extend(places("writes", &mutation.writes));
    facts.extend(places("removes", &mutation.removes));
    facts.extend(
      mutation
        .keeps
        .iter()
        .map(|query| ("keeps", query.as_str(), String::new())),
    );
    for (query_name, query) in &plan.queries {
      hits.extend(
        join(mutation, query_name, query).map(|hit| (query_name.as_str(), &query.ids, hit)),
      );
    }
    "query"
  } else if let Some(query) = plan.queries.get(name) {
    facts.extend(places("ids", &query.ids));
    facts.extend(
      query
        .collections
        .iter()
        .map(|object| ("collections", object.as_str(), String::new())),
    );
    for (mutation_name, mutation) in &plan.mutations {
      hits.extend(
        join(mutation, name, query).map(|hit| (mutation_name.as_str(), &mutation.ids, hit)),
      );
    }
    "mutation"
  } else {
    "query"
  };
  let width = facts
    .iter()
    .map(|(_, object, _)| object.len())
    .max()
    .unwrap_or(0)
    .max(10)
    .saturating_add(2);
  for (label, object, at) in &facts {
    out.push(
      format!("  {label:<13}{object:<width$}{at}")
        .trim_end()
        .to_string(),
    );
  }
  let rows: Vec<(&str, &str, String, String)> = hits
    .iter()
    .filter(|(_, _, hit)| hit.reset.is_empty() && hit.whole.is_empty())
    .map(|(other, places, hit)| {
      let at: BTreeSet<&String> = hit
        .by_id
        .iter()
        .flat_map(|object| places.get(*object).into_iter().flatten())
        .collect();
      let at: Vec<&str> = at.into_iter().map(String::as_str).collect();
      ("by id", *other, at.join(", "), hit.by_id.join(", "))
    })
    .chain(
      hits
        .iter()
        .filter(|(_, _, hit)| hit.reset.is_empty() && !hit.whole.is_empty())
        .map(|(other, _, hit)| ("all", *other, String::new(), reasons(&hit.whole))),
    )
    .chain(
      hits
        .iter()
        .filter(|(_, _, hit)| !hit.reset.is_empty())
        .map(|(other, _, hit)| ("reset", *other, String::new(), reasons(&hit.reset))),
    )
    .collect();
  let names = rows
    .iter()
    .map(|(_, other, _, _)| other.len())
    .max()
    .unwrap_or(0)
    .max(29)
    .saturating_add(2);
  for (label, other, at, why) in &rows {
    out.push(
      format!("  {label:<13}{other:<names$}{at:<29}  {why}")
        .trim_end()
        .to_string(),
    );
  }
  let count = |kind: &str| rows.iter().filter(|(label, ..)| *label == kind).count();
  let mut last = format!(
    "  {}: {} by id, {} whole",
    crate::report::plural(rows.len(), other),
    count("by id"),
    count("all")
  );
  if count("reset") > 0 {
    last.push_str(&format!(", {} reset", count("reset")));
  }
  out.push(last);
  Ok(out.join("\n") + "\n")
}

/// `collection book, loan`: the objects a query is stale or reset through.
fn reasons(objects: &[(bool, &str)]) -> String {
  let why: Vec<String> = objects
    .iter()
    .map(|(collection, object)| {
      if *collection {
        format!("collection {object}")
      } else {
        object.to_string()
      }
    })
    .collect();
  why.join(", ")
}

fn places<'p>(
  label: &'static str,
  places: &'p Places,
) -> impl Iterator<Item = (&'static str, &'p str, String)> {
  places.iter().map(move |(object, at)| {
    let at: Vec<&str> = at.iter().map(String::as_str).collect();
    (label, object.as_str(), at.join(", "))
  })
}

/// The error for a name that is no operation, with the three closest names.
pub(crate) fn unknown(operations: &[Operation], name: &str) -> String {
  let wanted = name.to_lowercase();
  let mut close: Vec<(usize, &str)> = operations
    .iter()
    .map(|op| (distance(&wanted, &op.name.to_lowercase()), op.name.as_str()))
    .collect();
  close.sort();
  let close: Vec<&str> = close.into_iter().take(3).map(|(_, name)| name).collect();
  if close.is_empty() {
    format!("no operation is named `{name}`")
  } else {
    format!(
      "no operation is named `{name}`; the closest are {}",
      close.join(", ")
    )
  }
}

/// How many characters to add, drop or change to turn `a` into `b`.
fn distance(a: &str, b: &str) -> usize {
  let b: Vec<char> = b.chars().collect();
  let mut row: Vec<usize> = (0..=b.len()).collect();
  for (i, ca) in a.chars().enumerate() {
    let mut next = vec![i.saturating_add(1)];
    for ((cb, diagonal), up) in b.iter().zip(&row).zip(row.iter().skip(1)) {
      let left = next.last().copied().unwrap_or(0);
      next.push(
        diagonal
          .saturating_add(usize::from(ca != *cb))
          .min(up.saturating_add(1))
          .min(left.saturating_add(1)),
      );
    }
    row = next;
  }
  row.last().copied().unwrap_or(0)
}
