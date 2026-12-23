//! Reads an API description into a neutral model, plans from the model, for every mutation,
//! which cached queries are now stale, and writes a package for one target. `compile` and `emit`
//! do all the work and never touch the disk, the clock or the environment.
#![deny(
  clippy::all,
  clippy::unwrap_used,
  clippy::expect_used,
  clippy::indexing_slicing,
  clippy::string_slice,
  clippy::arithmetic_side_effects,
  clippy::panic
)]

mod analysis;
mod conventions;
mod explain;
mod input;
mod model;
mod output;
mod report;

use serde::{Deserialize, Serialize};

pub use analysis::plan::{Mutation, Object, Places, Plan, Query};
pub use conventions::Conventions;
pub use explain::explain;
pub use input::{Input, Read, INPUTS};
pub use output::{Output, Written, OUTPUTS};
pub use report::summary;

use model::Model;

/// Every kind of warning, in the order the report lists them.
pub const KINDS: [&str; 9] = [
  "no-invalidation",
  "no-response",
  "unmatched-id",
  "loose-match",
  "optional-id",
  "bad-ref",
  "cut",
  "name-clash",
  "unknown-type",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Warning {
  /// One of `KINDS`.
  pub kind: String,
  pub items: Vec<String>,
}

/// The kinds that have items, as warnings.
pub(crate) fn warnings<const N: usize>(all: [(&str, Vec<String>); N]) -> Vec<Warning> {
  all
    .into_iter()
    .filter(|(_, items)| !items.is_empty())
    .map(|(kind, items)| Warning {
      kind: kind.into(),
      items,
    })
    .collect()
}

/// A description read and analysed: what every target writes from.
#[derive(Debug, Clone)]
pub struct Compiled {
  pub(crate) model: Model,
  /// What was read: `OpenAPI 3.0.0`.
  pub(crate) kind: String,
  /// As given, for the declarations the report lists.
  pub(crate) conventions: Option<Conventions>,
  pub plan: Plan,
  /// Reading's and the analysis's, in the order of `KINDS`; a target adds its own in `emit`.
  pub warnings: Vec<Warning>,
}

/// One operation as a check outside the tool sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
  pub name: String,
  /// `GET /books/{id}`.
  pub title: String,
  /// Its input cannot be flat, so no target has it and the plan leaves it out.
  pub left_out: bool,
}

impl Compiled {
  /// Every operation, in the order of the description.
  pub fn operations(&self) -> Vec<Listed> {
    let ops = &self.model.operations;
    ops
      .iter()
      .map(|op| Listed {
        name: op.name.clone(),
        title: op.title(),
        left_out: !op.flat(),
      })
      .collect()
  }
}

/// The input named, or the first that detects the text, else the first of all.
pub fn input(name: Option<&str>, text: &str) -> Result<&'static dyn Input, String> {
  let names = || INPUTS.map(|input| input.name());
  match name {
    Some(name) => INPUTS
      .into_iter()
      .find(|input| input.name() == name)
      .ok_or_else(|| unknown("format", name, &names())),
    None => Ok(
      INPUTS
        .into_iter()
        .find(|input| input.detects(text))
        .unwrap_or(INPUTS[0]),
    ),
  }
}

/// The output named.
pub fn output(name: &str) -> Result<&'static dyn Output, String> {
  OUTPUTS
    .into_iter()
    .find(|output| output.name() == name)
    .ok_or_else(|| unknown("target", name, &OUTPUTS.map(|output| output.name())))
}

fn unknown(what: &str, name: &str, names: &[&str]) -> String {
  format!(
    "no {what} is named `{name}`; there are {}",
    names.join(", ")
  )
}

/// Reads a description and plans from its model. Conventions that are given override what the
/// description says of them.
pub fn compile(
  text: &str,
  input: &dyn Input,
  conventions: Option<&Conventions>,
) -> Result<Compiled, String> {
  let Read { mut model, kind } = input.read(text, conventions)?;
  model.settle()?;
  if let Some(conventions) = conventions {
    declare_queries(&mut model.operations, &conventions.queries)?;
  }
  let (plan, found) = analysis::analyse(&model, conventions)?;
  let warnings = merge(&[&model.warnings, &found]);
  Ok(Compiled {
    model,
    kind,
    conventions: conventions.cloned(),
    plan,
    warnings,
  })
}

/// A POST the conventions list under `queries` only reads, which a description cannot say.
fn declare_queries(ops: &mut [model::Operation], names: &[String]) -> Result<(), String> {
  for name in names {
    let refused = |why: String| format!("the conventions' `queries` has `{name}`: {why}");
    let Some(op) = ops.iter_mut().find(|op| op.name == *name) else {
      return Err(refused(explain::unknown(ops, name)));
    };
    if op.is_query() {
      return Err(refused("it is a query already".into()));
    }
    // Only a POST has a run-time call that sends a body from a query.
    if !op.queryable {
      return Err(refused("only a POST can be a query".into()));
    }
    op.kind = model::Kind::Query;
  }
  Ok(())
}

/// What `build` writes and warns about for one target.
pub struct Emitted {
  /// By path inside the output folder: `plan.json`, `REPORT.md`, then the target's.
  pub files: Vec<(String, String)>,
  /// Every warning, in the order of `KINDS`.
  pub warnings: Vec<Warning>,
}

/// `source` is the description's file name, for the files that name it.
pub fn emit(compiled: &Compiled, output: &dyn Output, source: &str) -> Emitted {
  let written = output.write(compiled, source);
  let warnings = merge(&[&compiled.warnings, &written.warnings]);
  let mut files = vec![
    ("plan.json".into(), analysis::plan::json(&compiled.plan)),
    ("REPORT.md".into(), report::markdown(compiled, &warnings)),
  ];
  files.extend(written.files);
  Emitted { files, warnings }
}

/// The items of each kind from every list, in the order of `KINDS`.
fn merge(lists: &[&Vec<Warning>]) -> Vec<Warning> {
  let all = KINDS.map(|kind| {
    let items = lists
      .iter()
      .flat_map(|list| list.iter())
      .filter(|warning| warning.kind == kind)
      .flat_map(|warning| warning.items.iter().cloned())
      .collect();
    (kind, items)
  });
  warnings(all)
}
