//! The `model` target and the `model` input: a description written as a model and read back
//! gives the same package, the same plan and the same warnings.

use std::fs;

use snowmelt::{compile, emit, input, output, Compiled, Conventions};

fn fixture(name: &str) -> String {
  let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
  fs::read_to_string(format!("{folder}/{name}")).unwrap()
}

/// The text read with the input that detects it.
fn read(text: &str, conventions: Option<&Conventions>) -> Compiled {
  compile(text, input(None, text).unwrap(), conventions).unwrap()
}

fn plan(compiled: &Compiled) -> serde_json::Value {
  serde_json::to_value(&compiled.plan).unwrap()
}

/// The files of one target, by path.
fn files(compiled: &Compiled, target: &str) -> Vec<(String, String)> {
  emit(compiled, output(target).unwrap(), "model.json").files
}

#[test]
fn a_model_read_back_writes_the_same_package() {
  let library = Conventions::from_toml(&fixture("library.toml")).unwrap();
  for (name, conventions) in [
    ("library.json", Some(&library)),
    ("petstore.json", None),
    ("odd.json", None),
  ] {
    let first = read(&fixture(name), conventions);
    let written = files(&first, "model");
    let paths: Vec<&str> = written.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(paths, ["plan.json", "REPORT.md", "model.json"], "{name}");
    let (_, model) = &written[2];
    let again = read(model, None);
    assert_eq!(plan(&again), plan(&first), "{name}");
    assert_eq!(again.warnings, first.warnings, "{name}");
    assert_eq!(again.operations(), first.operations(), "{name}");
    for ((path, before), (_, after)) in files(&first, "typescript-tanstack")
      .iter()
      .zip(&files(&again, "typescript-tanstack"))
    {
      // Only the line that says what was read names its kind.
      let before = before.lines().filter(|line| !line.contains("   read    "));
      let after = after.lines().filter(|line| !line.contains("   read    "));
      assert!(before.eq(after), "{name}: {path}");
    }
    assert_eq!(&files(&again, "model")[2].1, model, "{name}");
  }
}

#[test]
fn a_model_that_is_not_whole_is_an_error() {
  let model = &files(&read(&fixture("petstore.json"), None), "model")[2].1;
  let broken = model.replacen("\"Pet\"", "\"Pets\"", 1);
  let error = compile(&broken, input(None, &broken).unwrap(), None).unwrap_err();
  assert_eq!(error, "`Pet` is no type of the model");
  assert!(compile("{\"snowmelt\": 2}", input(Some("model"), "").unwrap(), None).is_err());
}

#[test]
fn conventions_given_to_a_model_replace_its_own() {
  let library = Conventions::from_toml(&fixture("library.toml")).unwrap();
  let model = &files(&read(&fixture("library.json"), Some(&library)), "model")[2].1;
  let plain = read(model, Some(&Conventions::default()));
  // Names made from a path keep the prefix they were made with; the objects follow the naming.
  let objects = |compiled: &Compiled| plan(compiled)["objects"].clone();
  assert_eq!(
    objects(&plain),
    objects(&read(&fixture("library.json"), None))
  );
  assert_ne!(objects(&plain), objects(&read(model, None)));
  let package = &files(&plain, "typescript-tanstack")[2].1;
  assert!(package.contains("\"name\": \"data\""), "{package}");
}

/// An OpenAPI description of `GET /books/{id}` and these named types.
fn books(schemas: serde_json::Value) -> String {
  serde_json::json!({
    "openapi": "3.1.0",
    "paths": { "/books/{id}": { "get": { "operationId": "getBook", "responses": {} } } },
    "components": { "schemas": schemas },
  })
  .to_string()
}

/// The model the `model` target writes for a description, as JSON to change.
fn model_of(text: &str) -> serde_json::Value {
  serde_json::from_str(&files(&read(text, None), "model")[2].1).unwrap()
}

fn unknown(compiled: &Compiled) -> Vec<String> {
  let found = compiled.warnings.iter().find(|w| w.kind == "unknown-type");
  found.unwrap().items.clone()
}

fn file(compiled: &Compiled, path: &str) -> String {
  let files = files(compiled, "typescript-tanstack");
  files.into_iter().find(|(name, _)| name == path).unwrap().1
}

#[test]
fn a_loop_of_type_aliases_in_a_model_is_unknown_as_from_openapi() {
  let openapi = books(serde_json::json!({
    "Loop": { "$ref": "#/components/schemas/Loop", "nullable": true },
  }));
  let mut model = model_of(&books(serde_json::json!({})));
  model["types"] =
    serde_json::json!([{ "name": "Loop", "type": { "nullable": { "ref": "Loop" } } }]);
  let (direct, hand) = (read(&openapi, None), read(&model.to_string(), None));
  assert_eq!(hand.warnings, direct.warnings);
  assert_eq!(unknown(&hand)[0], "Loop: a loop of type aliases");
  assert_eq!(file(&hand, "src/types.ts"), file(&direct, "src/types.ts"));
  assert!(file(&hand, "src/types.ts").contains("export type Loop = unknown | null;\n"));
}

#[test]
fn a_loop_through_a_union_names_its_place_in_the_words_of_the_model() {
  let mut model = model_of(&books(serde_json::json!({})));
  model["types"] = serde_json::json!([
    { "name": "Shelf", "type": { "union": ["string", { "ref": "Rack" }] } },
    { "name": "Rack", "type": { "all": [{ "ref": "Shelf" }] } },
  ]);
  let hand = read(&model.to_string(), None);
  assert_eq!(
    unknown(&hand)[..2],
    [
      "Shelf/union/1: a loop of type aliases",
      "Rack/all/0: a loop of type aliases"
    ]
  );
}

#[test]
fn every_path_parameter_is_sent_in_the_path_and_nothing_else_is() {
  let model = model_of(&books(serde_json::json!({})));
  let mut missing = model.clone();
  missing["operations"][0]["input"] = serde_json::json!([]);
  missing["operations"][0]["transport"]["sends"] = serde_json::json!([]);
  let text = missing.to_string();
  let error = compile(&text, input(None, &text).unwrap(), None).unwrap_err();
  assert_eq!(error, "`getBook` sends nothing for `{id}` in its path");
  let mut extra = model;
  extra["operations"][0]["transport"]["path"] = serde_json::json!("/books");
  let text = extra.to_string();
  let error = compile(&text, input(None, &text).unwrap(), None).unwrap_err();
  assert_eq!(
    error,
    "`getBook` sends `id` in its path, which has no `{id}`"
  );
}

#[test]
fn the_body_is_one_field_named_body() {
  let model = model_of(&books(serde_json::json!({})));
  let refused = |fields: serde_json::Value, sends: serde_json::Value| {
    let mut changed = model.clone();
    changed["operations"][0]["input"] = fields;
    changed["operations"][0]["transport"]["sends"] = sends;
    let text = changed.to_string();
    compile(&text, input(None, &text).unwrap(), None).unwrap_err()
  };
  let field = |name: &str| serde_json::json!({ "name": name, "type": "string", "required": true });
  assert_eq!(
    refused(
      serde_json::json!([field("id"), field("payload")]),
      serde_json::json!(["path", "body"])
    ),
    "`getBook` sends `payload` as its body, which is one field named `body`"
  );
  assert_eq!(
    refused(
      serde_json::json!([field("id"), field("body"), field("body")]),
      serde_json::json!(["path", "body", "body"])
    ),
    "`getBook` sends `body`, `body` as its body, which is one field named `body`"
  );
}
