use crate::analysis::join::{class, Class};
use crate::{Compiled, Conventions, Warning};

/// `1 mutation`, `2 mutations`, `2 queries`.
pub(crate) fn plural(n: usize, word: &str) -> String {
  match (n, word.strip_suffix('y')) {
    (1, _) => format!("1 {word}"),
    (_, Some(stem)) => format!("{n} {stem}ies"),
    _ => format!("{n} {word}s"),
  }
}

fn line(label: &str, middle: &str, right: &str) -> String {
  format!("{label:>7}    {middle:<38} {right}")
    .trim_end()
    .to_string()
}

/// The `read`, `found` and `planned` lines.
fn head(compiled: &Compiled) -> Vec<String> {
  let plan = &compiled.plan;
  let belongs_to: usize = plan
    .objects
    .values()
    .map(|object| object.belongs_to.len())
    .sum();
  let has_many: usize = plan
    .objects
    .values()
    .map(|object| object.has_many.len())
    .sum();
  let classes: Vec<Class> = plan
    .mutations
    .values()
    .map(|mutation| class(plan, mutation))
    .collect();
  let count = |kind: Class| classes.iter().filter(|one| **one == kind).count();
  let planned = classes.len().saturating_sub(count(Class::NoInvalidation));
  vec![
    line(
      "read",
      &format!(
        "{}, {}",
        plural(compiled.model.operations.len(), "operation"),
        plural(compiled.model.types.len(), "schema")
      ),
      &compiled.kind,
    ),
    line(
      "found",
      &format!(
        "{}, {}, {}",
        plural(plan.objects.len(), "object"),
        plural(belongs_to, "belongs-to link"),
        plural(has_many, "has-many link")
      ),
      "",
    ),
    line(
      "planned",
      &format!("{planned} of {}", plural(classes.len(), "mutation")),
      &format!(
        "{} by ids, {} by URL",
        count(Class::ByIds),
        count(Class::ByUrl)
      ),
    ),
  ]
}

/// `12 mutations invalidate no query`.
fn says(warning: &Warning) -> String {
  let (one, many) = match warning.kind.as_str() {
    "no-invalidation" => (
      "mutation invalidates no query",
      "mutations invalidate no query",
    ),
    "no-response" => (
      "operation describes no response",
      "operations describe no response",
    ),
    "unmatched-id" => ("id name matches no object", "id names match no object"),
    "loose-match" => (
      "id name matched an object by its ending",
      "id names matched an object by their ending",
    ),
    "optional-id" => (
      "mutation may leave out its only id of an object",
      "mutations may leave out their only id of an object",
    ),
    "bad-ref" => ("$ref leads nowhere", "$refs lead nowhere"),
    "cut" => (
      "schema is too deep or too large to walk in full",
      "schemas are too deep or too large to walk in full",
    ),
    "name-clash" => ("name clashes", "names clash"),
    _ => (
      "schema part is written as unknown",
      "schema parts are written as unknown",
    ),
  };
  let n = warning.items.len();
  format!("{n} {}", if n == 1 { one } else { many })
}

fn count_line(warning: &Warning) -> String {
  let kind = format!("warning[{}]", warning.kind);
  format!("{kind:<26}{}", says(warning))
}

/// What `build` prints, without the line that names the output folder.
pub fn summary(compiled: &Compiled, warnings: &[Warning]) -> String {
  let mut lines = head(compiled);
  for warning in warnings {
    lines.push(count_line(warning));
    lines.extend(warning.items.first().map(|item| format!("    {item}")));
    let more = warning.items.len().saturating_sub(1);
    if more > 0 {
      lines.push(format!("    … {more} more in REPORT.md"));
    }
  }
  lines.join("\n") + "\n"
}

/// `` `book`, `loan` ``.
fn quoted<'n>(names: impl IntoIterator<Item = &'n String>) -> String {
  let names: Vec<String> = names.into_iter().map(|name| format!("`{name}`")).collect();
  names.join(", ")
}

pub(crate) fn markdown(compiled: &Compiled, warnings: &[Warning]) -> String {
  let plan = &compiled.plan;
  let mut out = vec!["```text".to_string()];
  out.extend(head(compiled));
  out.extend(warnings.iter().map(count_line));
  out.push("```".into());
  out.push(String::new());
  out.push("## Objects".into());
  out.push(String::new());
  out.push(if plan.objects.is_empty() {
    "None.".into()
  } else {
    quoted(plan.objects.keys())
  });
  let linked: Vec<_> = plan
    .objects
    .iter()
    .filter(|(_, object)| !object.belongs_to.is_empty() || !object.has_many.is_empty())
    .collect();
  if !linked.is_empty() {
    out.push(String::new());
    out.push("## Relations".into());
    out.push(String::new());
    out.push("| Object | Belongs to | Has many | Invalidates |".into());
    out.push("| --- | --- | --- | --- |".into());
    for (name, object) in linked {
      out.push(format!(
        "| `{name}` | {} | {} | {} |",
        quoted(&object.belongs_to),
        quoted(&object.has_many),
        quoted(&object.invalidates)
      ));
    }
  }
  let declared: Vec<String> = compiled
    .conventions
    .iter()
    .flat_map(Conventions::declarations)
    .map(|(table, mutation, objects)| format!("- `{mutation}` {table} {}", quoted(objects)))
    .chain(
      compiled
        .conventions
        .iter()
        .flat_map(|conventions| &conventions.queries)
        .map(|query| format!("- `{query}` is a query")),
    )
    .chain(
      compiled
        .conventions
        .iter()
        .flat_map(|conventions| &conventions.settled)
        .map(|mutation| format!("- `{mutation}` refreshes when it fails too")),
    )
    .chain(
      compiled
        .conventions
        .iter()
        .flat_map(|conventions| &conventions.keeps)
        .map(|(mutation, kept)| format!("- `{mutation}` keeps {}", quoted(kept))),
    )
    .chain(
      compiled
        .conventions
        .iter()
        .flat_map(|conventions| &conventions.only)
        .map(|(mutation, only)| {
          let only = if only.is_empty() {
            "nothing".into()
          } else {
            quoted(only)
          };
          format!("- `{mutation}` refreshes only {only}")
        }),
    )
    .chain(compiled.conventions.iter().flat_map(|conventions| {
      let tables = [
        ("removes", &conventions.removes),
        ("writes", &conventions.writes),
      ];
      tables.into_iter().flat_map(|(table, declared)| {
        declared.iter().map(move |(mutation, listed)| {
          let listed = if listed.is_empty() {
            "nothing".into()
          } else {
            quoted(listed)
          };
          format!("- `{mutation}` {table} {listed}")
        })
      })
    }))
    .collect();
  if !declared.is_empty() {
    out.push(String::new());
    out.push("## Declared".into());
    out.push(String::new());
    out.extend(declared);
  }
  for warning in warnings {
    out.push(String::new());
    out.push(format!("## warning[{}]: {}", warning.kind, says(warning)));
    out.push(String::new());
    if warning.kind == "no-response" {
      let queries = warning
        .items
        .iter()
        .filter(|item| item.starts_with("GET "))
        .count();
      let mutations = warning.items.len().saturating_sub(queries);
      let (query, mutation) = match (queries, mutations) {
        (1, 1) => ("is", "carries no id in its"),
        (1, _) => ("is", "carry no id in their"),
        (_, 1) => ("are", "carries no id in its"),
        _ => ("are", "carry no id in their"),
      };
      out.push(format!(
        "{} {query} typed unknown; {} {mutation} response.",
        plural(queries, "query"),
        plural(mutations, "mutation")
      ));
      out.push(String::new());
    }
    out.extend(warning.items.iter().map(|item| format!("- {item}")));
  }
  out.join("\n") + "\n"
}
