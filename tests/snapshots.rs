//! A made-up snake_case API and the public Petstore, written and explained in full.

use std::fs;

use snowmelt::{explain, Compiled, Conventions};

/// The description read as OpenAPI with these conventions.
fn compile(text: &str, conventions: &Conventions) -> Result<Compiled, String> {
  snowmelt::compile(
    text,
    snowmelt::input(Some("openapi"), text)?,
    Some(conventions),
  )
}

/// What `build` writes for the TypeScript target.
fn emitted(compiled: &Compiled, source: &str) -> snowmelt::Emitted {
  snowmelt::emit(
    compiled,
    snowmelt::output("typescript-tanstack").unwrap(),
    source,
  )
}

fn emit(compiled: &Compiled, source: &str) -> Vec<(String, String)> {
  emitted(compiled, source).files
}

fn summary(compiled: &Compiled) -> String {
  snowmelt::summary(compiled, &emitted(compiled, "api.json").warnings)
}

fn fixture(name: &str) -> String {
  fs::read_to_string(format!(
    "{}/tests/fixtures/{name}",
    env!("CARGO_MANIFEST_DIR")
  ))
  .unwrap()
}

fn library() -> Compiled {
  let conventions = Conventions::from_toml(&fixture("library.toml")).unwrap();
  compile(&fixture("library.json"), &conventions).unwrap()
}

fn file(compiled: &Compiled, path: &str) -> String {
  let files = emit(compiled, "api.json");
  files.into_iter().find(|(name, _)| name == path).unwrap().1
}

#[test]
fn library_plan() {
  insta::assert_snapshot!(file(&library(), "plan.json"));
}

#[test]
fn library_report() {
  insta::assert_snapshot!(file(&library(), "REPORT.md"));
}

#[test]
fn library_summary() {
  insta::assert_snapshot!(summary(&library()));
}

#[test]
fn library_explain_an_action() {
  insta::assert_snapshot!(explain(&library(), "check_out_book").unwrap());
}

#[test]
fn library_explain_a_query() {
  insta::assert_snapshot!(explain(&library(), "get_book").unwrap());
}

#[test]
fn library_explain_an_unknown_name() {
  insta::assert_snapshot!(explain(&library(), "checkout_book").unwrap_err());
}

/// Every file of the TypeScript package but the run time, which a test in `typescript.rs` compares
/// byte for byte.
fn package(name: &str, compiled: &Compiled) {
  for (path, text) in emit(compiled, &format!("{name}.json")) {
    if path == "package.json" || (path.starts_with("src/") && path != "src/runtime.ts") {
      insta::assert_snapshot!(format!("{name}_{}", path.replace(['/', '.'], "_")), text);
    }
  }
}

#[test]
fn library_package() {
  package("library", &library());
}

#[test]
fn petstore_package() {
  let compiled = compile(&fixture("petstore.json"), &Conventions::default()).unwrap();
  package("petstore", &compiled);
}

#[test]
fn petstore_plan_and_report() {
  let compiled = compile(&fixture("petstore.json"), &Conventions::default()).unwrap();
  insta::assert_snapshot!("petstore_plan", file(&compiled, "plan.json"));
  insta::assert_snapshot!("petstore_report", file(&compiled, "REPORT.md"));
}
