//! One test per rule and per pass of the analysis. Each fails when its rule is removed or inverted.
use serde_json::{json, Value};
use snowmelt::{Compiled, Conventions};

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

/// A whole description around `paths`, with `components`.
fn doc(paths: Value, components: Value) -> String {
  json!({
    "openapi": "3.0.3",
    "info": { "title": "test", "version": "1" },
    "paths": paths,
    "components": components,
  })
  .to_string()
}

fn compiled_with(conventions: &str, paths: Value, components: Value) -> Compiled {
  let conventions = Conventions::from_toml(conventions).unwrap();
  compile(&doc(paths, components), &conventions).unwrap()
}

/// The plan as JSON, with the default conventions.
fn plan(paths: Value, schemas: Value) -> Value {
  plan_with("", paths, schemas)
}

fn plan_with(conventions: &str, paths: Value, schemas: Value) -> Value {
  let compiled = compiled_with(conventions, paths, json!({ "schemas": schemas }));
  serde_json::to_value(&compiled.plan).unwrap()
}

fn warnings(compiled: &Compiled, kind: &str) -> Vec<String> {
  let all = emitted(compiled, "api.json").warnings;
  let found = all.iter().find(|warning| warning.kind == kind);
  found
    .map(|warning| warning.items.clone())
    .unwrap_or_default()
}

fn r(name: &str) -> Value {
  json!({ "$ref": format!("#/components/schemas/{name}") })
}

fn list(items: Value) -> Value {
  json!({ "type": "array", "items": items })
}

/// An object schema with string fields.
fn object(fields: &[&str]) -> Value {
  let properties: serde_json::Map<String, Value> = fields
    .iter()
    .map(|field| (field.to_string(), json!({ "type": "string" })))
    .collect();
  json!({ "type": "object", "properties": properties })
}

fn response(schema: Value) -> Value {
  json!({ "200": { "description": "ok", "content": { "application/json": { "schema": schema } } } })
}

/// An operation that responds with `schema`.
fn op(id: &str, schema: Value) -> Value {
  json!({ "operationId": id, "responses": response(schema) })
}

/// An operation that responds with nothing.
fn done(id: &str) -> Value {
  json!({ "operationId": id, "responses": { "204": { "description": "done" } } })
}

fn with_body(mut op: Value, schema: Value) -> Value {
  op["requestBody"] = json!({ "content": { "application/json": { "schema": schema } } });
  op
}

fn with_query(mut op: Value, names: &[&str]) -> Value {
  op["parameters"] = names
    .iter()
    .map(|name| json!({ "name": name, "in": "query", "schema": { "type": "string" } }))
    .collect();
  op
}

/// `GET /wallets/{id}` responding with a `Wallet` that belongs to a portfolio, and `GET /portfolios/{id}`.
fn wallets() -> (Value, Value) {
  (
    json!({
      "/wallets/{id}": { "get": op("getWallet", r("Wallet")) },
      "/portfolios/{id}": { "get": op("getPortfolio", r("Portfolio")) },
    }),
    json!({
      "Wallet": object(&["id", "portfolioId", "name"]),
      "Portfolio": object(&["id", "name"]),
    }),
  )
}

/// Adds paths to a set of paths.
fn and(mut paths: Value, more: Value) -> Value {
  for (path, item) in more.as_object().unwrap() {
    paths[path] = item.clone();
  }
  paths
}

fn keys(value: &Value) -> Vec<&str> {
  value
    .as_object()
    .unwrap()
    .keys()
    .map(String::as_str)
    .collect()
}

// Conventions.

#[test]
fn conventions_have_defaults_and_refuse_unknown_keys_and_empty_endings() {
  let defaults = Conventions::from_toml("").unwrap();
  assert_eq!(defaults.package, "data");
  assert_eq!(defaults.strip, "");
  assert_eq!(defaults.ids, ["Id", "Ids"]);
  assert!(defaults.keys.is_empty());
  assert_eq!(defaults.tenant, ["user"]);
  assert_eq!(
    Conventions::from_toml("package = '@x/data'")
      .unwrap()
      .package,
    "@x/data"
  );
  assert!(Conventions::from_toml("pakage = 'x'").is_err());
  assert!(Conventions::from_toml("ids = ['', 's']").is_err());
  assert!(Conventions::from_toml("ids = ['Id']").is_err());
}

#[test]
fn a_key_that_starts_with_a_slash_is_refused_so_no_object_looks_like_a_path_place() {
  assert_eq!(
    Conventions::from_toml("keys = ['isbn', '/a']").unwrap_err(),
    "`keys` has `/a`: a key cannot start with `/`"
  );
}

#[test]
fn strip_removes_the_prefix_before_objects_are_found() {
  let paths = json!({
    "/api/wallets/{id}": { "get": op("getWallet", r("Wallet")), "put": done("updateWallet") },
    "/api/wallet-transactions/summary": { "get": op("summary", json!({})) },
  });
  let schemas = json!({ "Wallet": object(&["id"]) });
  let stripped = plan_with("strip = '/api'", paths.clone(), schemas.clone());
  assert_eq!(
    keys(&stripped["queries"]["getWallet"]["ids"]),
    ["/wallets/{}", "wallet"]
  );
  assert_eq!(
    stripped["queries"]["summary"]["collections"],
    json!(["wallet"])
  );
  let kept = plan(paths, schemas);
  assert_eq!(
    keys(&kept["queries"]["getWallet"]["ids"]),
    ["/api/wallets/{}", "wallet"]
  );
  assert_eq!(kept["queries"]["summary"], json!({}));
}

#[test]
fn strip_removes_whole_segments_only() {
  let plan = plan_with(
    "strip = '/api'",
    json!({ "/apiary/{id}": { "get": done("a") }, "/api/wallets/{id}": { "get": done("b") } }),
    json!({}),
  );
  assert_eq!(keys(&plan["objects"]), ["apiary", "wallet"]);
}

#[test]
fn an_id_name_ends_with_one_or_many_after_at_least_one_character() {
  let (paths, schemas) = wallets();
  let names = ["walletId", "walletIds", "Id", "Ids", "walletid", "wallet"];
  let paths = and(
    paths,
    json!({ "/search": { "get": with_query(op("search", json!({})), &names) } }),
  );
  let compiled = compiled_with("", paths, json!({ "schemas": schemas }));
  assert_eq!(warnings(&compiled, "unmatched-id"), Vec::<String>::new());
  assert_eq!(
    serde_json::to_value(&compiled.plan).unwrap()["queries"]["search"]["ids"],
    json!({ "wallet": ["input.walletId", "input.walletIds"] })
  );
}

#[test]
fn the_many_ending_is_checked_before_the_one_ending() {
  let (paths, schemas) = wallets();
  let search = with_query(op("search", json!({})), &["walletListId"]);
  let paths = and(paths, json!({ "/search": { "get": search } }));
  let plan = plan_with("ids = ['Id', 'ListId']", paths, schemas);
  assert_eq!(
    plan["queries"]["search"]["ids"],
    json!({ "wallet": ["input.walletListId"] })
  );
}

#[test]
fn an_id_name_matches_after_dropping_underscore_and_dash_in_any_case() {
  let search = with_query(
    op("search", json!({})),
    &["merged_portfolio_id", "MERGED-PORTFOLIO_ids"],
  );
  let paths =
    json!({ "/merged-portfolios/{id}": { "get": done("a") }, "/search": { "get": search } });
  let plan = plan_with("ids = ['_id', '_ids']", paths, json!({}));
  assert_eq!(
    plan["queries"]["search"]["ids"],
    json!({ "mergedPortfolio": ["input.MERGED-PORTFOLIO_ids", "input.merged_portfolio_id"] })
  );
}

#[test]
fn the_longest_object_that_ends_the_name_wins() {
  let search = with_query(
    op("search", json!({})),
    &["mergedPortfolioId", "sourcePortfolioId"],
  );
  let paths = json!({
    "/portfolios/{id}": { "get": done("a") },
    "/merged-portfolios/{id}": { "get": done("b") },
    "/search": { "get": search },
  });
  assert_eq!(
    plan(paths, json!({}))["queries"]["search"]["ids"],
    json!({ "mergedPortfolio": ["input.mergedPortfolioId"], "portfolio": ["input.sourcePortfolioId"] })
  );
}

#[test]
fn a_tenant_object_is_no_match_and_no_shorter_object_is_tried() {
  let search = with_query(op("search", json!({})), &["userId", "erId"]);
  let paths = json!({
    "/users/{id}": { "get": done("a") },
    "/ers/{id}": { "get": done("b") },
    "/search": { "get": search },
  });
  assert_eq!(
    plan(paths, json!({}))["queries"]["search"]["ids"],
    json!({ "er": ["input.erId"] })
  );
}

#[test]
fn tenant_is_a_convention() {
  let search = with_query(op("search", json!({})), &["userId", "accountId"]);
  let paths = json!({
    "/users/{id}": { "get": done("a") },
    "/accounts/{id}": { "get": done("b") },
    "/search": { "get": search },
  });
  let plan = plan_with("tenant = ['account']", paths, json!({}));
  assert_eq!(
    plan["queries"]["search"]["ids"],
    json!({ "user": ["input.userId"] })
  );
}

#[test]
fn a_key_and_a_key_followed_by_s_name_the_key_object() {
  let search = with_query(op("search", json!({})), &["symbol", "symbols", "symbolic"]);
  let plan = plan_with(
    "keys = ['symbol']",
    json!({ "/search": { "get": search } }),
    json!({}),
  );
  assert_eq!(keys(&plan["objects"]), ["symbol"]);
  assert_eq!(
    plan["queries"]["search"]["ids"],
    json!({ "symbol": ["input.symbol", "input.symbols"] })
  );
}

#[test]
fn a_key_followed_by_s_on_a_record_is_held() {
  let paths = json!({ "/watchlists/{id}": { "get": op("watchlist", r("Watchlist")) } });
  let schemas = json!({ "Watchlist": object(&["id", "symbols", "symbol"]) });
  let plan = plan_with("keys = ['symbol']", paths, schemas);
  assert_eq!(
    plan["objects"]["watchlist"],
    json!({ "hasMany": ["symbol"], "belongsTo": ["symbol"], "invalidates": ["symbol"] })
  );
}

#[test]
fn a_segment_becomes_an_object_by_camel_case_on_dash_and_underscore() {
  let paths = json!({
    "/merged-portfolios/{id}": { "get": done("a") },
    "/watch_lists/{id}": { "get": done("b") },
  });
  assert_eq!(
    keys(&plan(paths, json!({}))["objects"]),
    ["mergedPortfolio", "watchList"]
  );
}

#[test]
fn a_segment_becomes_singular_by_ies_to_y_else_a_final_s_dropped() {
  let paths = json!({
    "/companies/{id}": { "get": done("a") },
    "/series/{id}": { "get": done("b") },
    "/wallets/{id}": { "get": done("c") },
    "/staff/{id}": { "get": done("d") },
  });
  assert_eq!(
    keys(&plan(paths, json!({}))["objects"]),
    ["company", "sery", "staff", "wallet"]
  );
}

#[test]
fn the_bare_id_name_is_the_one_ending_without_underscore() {
  let paths = json!({ "/wallets/{id}": { "get": op("getWallet", r("Wallet")) } });
  let schemas = json!({ "Wallet": object(&["id", "_id"]) });
  let plan = plan_with("ids = ['_id', '_ids']", paths, schemas);
  assert_eq!(
    plan["queries"]["getWallet"]["ids"]["wallet"],
    json!(["input.id", "response.id"])
  );
}

// Reading and linking.

#[test]
fn queries_are_get_operations_and_only_five_methods_are_operations() {
  let paths = json!({
    "/wallets/{id}": {
      "summary": "wallets",
      "parameters": [],
      "get": done("a"), "put": done("b"), "patch": done("c"), "delete": done("d"),
      "head": done("e"), "options": done("f"), "trace": done("g"),
    },
    "/wallets": { "post": done("h") },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(keys(&plan["queries"]), ["a"]);
  assert_eq!(keys(&plan["mutations"]), ["b", "c", "d", "h"]);
}

#[test]
fn a_field_naming_what_a_record_belongs_to_is_a_link_on_a_query_but_an_id_on_a_mutation() {
  let (paths, schemas) = wallets();
  let paths = and(
    paths,
    json!({ "/wallets/{id}/move": { "post": op("moveWallet", r("Wallet")) } }),
  );
  let plan = plan(paths, schemas);
  assert_eq!(
    plan["queries"]["getWallet"]["ids"],
    json!({ "/wallets/{}": ["input.id"], "wallet": ["input.id", "response.id"] })
  );
  assert_eq!(
    plan["mutations"]["moveWallet"]["ids"]["portfolio"],
    json!(["response.portfolioId"])
  );
}

#[test]
fn a_many_field_beside_the_own_id_is_not_a_link() {
  let paths = json!({
    "/wallets/{id}": { "get": op("getWallet", r("Wallet")) },
    "/tags/{id}": { "get": done("tag") },
  });
  let schemas = json!({ "Wallet": object(&["id", "tagIds"]) });
  assert_eq!(
    plan(paths, schemas)["queries"]["getWallet"]["ids"]["tag"],
    json!(["response.tagIds"])
  );
}

#[test]
fn a_field_that_is_not_beside_the_own_id_is_not_a_link() {
  let (paths, _) = wallets();
  let schemas = json!({
    "Wallet": { "properties": { "id": {}, "meta": object(&["portfolioId"]) } },
    "Portfolio": object(&["id"]),
  });
  assert_eq!(
    plan(paths, schemas)["queries"]["getWallet"]["ids"]["portfolio"],
    json!(["response.meta.portfolioId"])
  );
}

#[test]
fn a_mutation_has_every_place_of_its_ids_and_its_response() {
  let (paths, schemas) = wallets();
  let mutation = with_query(
    with_body(
      op("moveWallet", r("Wallet")),
      object(&["targetPortfolioId"]),
    ),
    &["portfolioId"],
  );
  let paths = and(paths, json!({ "/wallets/{id}/move": { "post": mutation } }));
  assert_eq!(
    plan(paths, schemas)["mutations"]["moveWallet"]["ids"],
    json!({
      "/wallets/{}": ["input.id"],
      "portfolio": ["input.body.targetPortfolioId", "input.portfolioId", "response.portfolioId"],
      "wallet": ["input.id", "response.id"],
    })
  );
}

#[test]
fn a_mutation_invalidates_every_reached_object_it_has_no_place_for() {
  let (paths, schemas) = wallets();
  let paths = and(
    paths,
    json!({
      "/wallets/{id}": { "get": op("getWallet", r("Wallet")), "put": done("updateWallet") },
      "/wallets/{id}/move": { "post": op("moveWallet", r("Wallet")) },
    }),
  );
  let plan = plan(paths, schemas);
  assert_eq!(
    plan["mutations"]["updateWallet"]["invalidates"],
    json!(["portfolio"])
  );
  assert_eq!(plan["mutations"]["moveWallet"].get("invalidates"), None);
}

#[test]
fn a_path_place_with_a_parameter_is_an_id_of_the_mutation_and_of_the_query() {
  let paths = json!({
    "/wallets/{id}": { "put": done("updateWallet") },
    "/wallets/{walletId}/history": { "get": op("history", json!({})) },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(
    plan["mutations"]["updateWallet"]["ids"]["/wallets/{}"],
    json!(["input.id"])
  );
  assert_eq!(
    plan["queries"]["history"]["ids"]["/wallets/{}"],
    json!(["input.walletId"])
  );
}

#[test]
fn a_path_place_without_a_parameter_is_invalidated_by_the_mutation_and_collected_by_the_query() {
  let paths = json!({
    "/settings": { "get": op("settings", json!({})) },
    "/settings/theme": { "put": done("setTheme") },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(
    plan["mutations"]["setTheme"],
    json!({ "invalidates": ["/settings"] })
  );
  assert_eq!(
    plan["queries"]["settings"],
    json!({ "collections": ["/settings"] })
  );
}

#[test]
fn a_mutation_lands_on_its_own_path_when_a_query_has_it() {
  let paths = json!({
    "/settings": { "get": op("settings", json!({})), "put": done("saveSettings") },
    "/settings/theme": { "get": op("theme", json!({})) },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(
    plan["mutations"]["saveSettings"],
    json!({ "invalidates": ["/settings"] })
  );
  assert_eq!(
    plan["queries"]["theme"],
    json!({ "collections": ["/settings"] })
  );
}

#[test]
fn a_mutation_with_no_query_under_its_place_and_a_query_with_a_parameter_below_it_get_no_place() {
  let paths = json!({
    "/jobs/run": { "post": done("run") },
    "/jobs/{id}/runs": { "get": op("runs", json!({})) },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(plan["mutations"]["run"], json!({ "invalidates": ["job"] }));
  assert_eq!(
    plan["queries"]["runs"],
    json!({ "ids": { "job": ["input.id"] } })
  );
}

#[test]
fn a_path_place_uses_the_last_parameter_on_each_side() {
  let paths = json!({
    "/a/{aId}/b/{bId}/do": { "post": done("act") },
    "/a/{x}/b/{y}": { "get": op("show", json!({})) },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(
    plan["mutations"]["act"]["ids"]["/a/{}/b/{}"],
    json!(["input.bId"])
  );
  assert_eq!(
    plan["queries"]["show"]["ids"]["/a/{}/b/{}"],
    json!(["input.y"])
  );
}

#[test]
fn an_operation_without_an_operation_id_is_named_from_its_method_and_path() {
  let paths = json!({
    "/pets/{petId}/photos": { "get": { "responses": response(json!({})) } },
    "/store/order-items": { "post": { "responses": response(json!({})) } },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(keys(&plan["queries"]), ["getPetsPhotosByPetId"]);
  assert_eq!(keys(&plan["mutations"]), ["postStoreOrderItems"]);
}

#[test]
fn a_second_operation_with_the_same_name_gets_a_number_and_a_warning() {
  let paths = json!({
    "/a": { "get": done("same") },
    "/b": { "get": done("same") },
    "/c": { "get": done("same") },
  });
  let compiled = compiled_with("", paths, json!({}));
  let plan = serde_json::to_value(&compiled.plan).unwrap();
  assert_eq!(keys(&plan["queries"]), ["same", "same2", "same3"]);
  assert_eq!(
    warnings(&compiled, "name-clash"),
    [
      "GET /b is `same2`: `same` is taken",
      "GET /c is `same3`: `same` is taken"
    ]
  );
}

#[test]
fn a_name_that_is_not_an_identifier_is_cleaned() {
  let paths = json!({ "/a": { "get": done("list-pets.v2") }, "/b": { "get": done("2fa") } });
  assert_eq!(
    keys(&plan(paths, json!({}))["queries"]),
    ["_2fa", "list_pets_v2"]
  );
}

#[test]
fn a_path_and_a_query_parameter_with_one_name_clash() {
  let paths = json!({ "/wallets/{id}": { "get": with_query(done("a"), &["id"]) } });
  let compiled = compiled_with("", paths, json!({}));
  assert_eq!(
    warnings(&compiled, "name-clash"),
    ["GET /wallets/{id} is left out: `id` is a path and a query parameter"]
  );
}

#[test]
fn a_ref_is_followed_in_parameters_request_bodies_and_responses() {
  let (paths, schemas) = wallets();
  let mutation = json!({
    "operationId": "move",
    "parameters": [{ "$ref": "#/components/parameters/WalletId" }],
    "requestBody": { "$ref": "#/components/requestBodies/Move" },
    "responses": { "200": { "$ref": "#/components/responses/WalletResponse" } },
  });
  let components = json!({
    "schemas": schemas,
    "parameters": { "WalletId": { "name": "walletId", "in": "query" } },
    "requestBodies": { "Move": { "content": { "application/json": { "schema": object(&["portfolioId"]) } } } },
    "responses": { "WalletResponse": { "description": "ok", "content": { "application/json": { "schema": r("Wallet") } } } },
  });
  let compiled = compiled_with(
    "",
    and(paths, json!({ "/moves": { "post": mutation } })),
    components,
  );
  let plan = serde_json::to_value(&compiled.plan).unwrap();
  assert_eq!(
    plan["mutations"]["move"]["ids"],
    json!({
      "portfolio": ["input.body.portfolioId", "response.portfolioId"],
      "wallet": ["input.walletId", "response.id"],
    })
  );
}

#[test]
fn path_item_parameters_apply_to_each_operation() {
  let (paths, schemas) = wallets();
  let shared = json!([{ "name": "walletId", "in": "query" }]);
  let paths = and(
    paths,
    json!({ "/search": { "parameters": shared, "get": done("find"), "post": done("post") } }),
  );
  let plan = plan(paths, schemas);
  assert_eq!(
    plan["queries"]["find"]["ids"]["wallet"],
    json!(["input.walletId"])
  );
  assert_eq!(
    plan["mutations"]["post"]["ids"]["wallet"],
    json!(["input.walletId"])
  );
}

#[test]
fn a_ref_that_leads_nowhere_is_an_empty_schema_and_a_warning() {
  let (paths, schemas) = wallets();
  let paths = and(paths, json!({ "/x": { "get": op("x", r("Missing")) } }));
  let compiled = compiled_with("", paths, json!({ "schemas": schemas }));
  assert_eq!(compiled.plan.queries["x"].ids.len(), 0);
  assert_eq!(
    warnings(&compiled, "bad-ref"),
    ["#/components/schemas/Missing"]
  );
}

#[test]
fn a_ref_chain_is_followed() {
  let (paths, mut schemas) = wallets();
  schemas["A"] = r("B");
  schemas["B"] = object(&["walletId"]);
  let paths = and(paths, json!({ "/x": { "get": op("x", r("A")) } }));
  assert_eq!(
    plan(paths, schemas)["queries"]["x"]["ids"],
    json!({ "wallet": ["response.walletId"] })
  );
}

#[test]
fn a_ref_loop_ends() {
  let paths =
    json!({ "/nodes/{id}": { "get": op("node", r("Node")), "put": op("saveNode", r("Node")) } });
  let schemas = json!({ "Node": { "properties": {
    "id": {}, "parentNodeId": {}, "children": list(r("Node")), "next": r("Node"),
  } } });
  let plan = plan(paths, schemas);
  assert_eq!(
    plan["queries"]["node"]["ids"]["node"],
    json!(["input.id", "response.id"])
  );
  assert_eq!(
    plan["mutations"]["saveNode"]["ids"]["node"],
    json!(["input.id", "response.id", "response.parentNodeId"])
  );
}

#[test]
fn nesting_deeper_than_64_levels_is_cut_and_warned() {
  // A chain of schemas, each holding the next: JSON refuses nesting this deep written inline.
  let (paths, mut schemas) = wallets();
  for (prefix, levels) in [("S", 64), ("T", 65)] {
    for at in 0..levels {
      let next = r(&format!("{prefix}{}", at + 1));
      schemas[format!("{prefix}{at}")] = json!({ "properties": { "a": next } });
    }
    schemas[format!("{prefix}{levels}")] = object(&["walletId"]);
  }
  let paths = and(
    paths,
    json!({
      "/deep": { "get": op("deep", r("S0")) },
      "/deeper": { "get": op("deeper", r("T0")) },
      "/mutate": { "post": with_body(op("mutate", r("S0")), r("T0")) },
    }),
  );
  let compiled = compiled_with("", paths, json!({ "schemas": schemas }));
  let plan = serde_json::to_value(&compiled.plan).unwrap();
  let place = format!("response{}.walletId", ".a".repeat(64));
  assert_eq!(plan["queries"]["deep"]["ids"], json!({ "wallet": [place] }));
  assert_eq!(plan["queries"]["deeper"], json!({}));
  assert_eq!(
    warnings(&compiled, "cut"),
    ["GET /deeper: response", "POST /mutate: input.body"]
  );
  assert!(summary(&compiled)
    .contains("\nwarning[cut]              2 schemas are too deep or too large to walk in full\n"));
}

#[test]
fn a_schema_too_large_to_walk_is_cut_fast_and_warned() {
  // Each of 24 schemas refers twice to the next: 16 million paths to the last.
  let mut schemas = json!({ "C24": object(&["walletId"]) });
  for at in 0..24 {
    let next = r(&format!("C{}", at + 1));
    schemas[format!("C{at}")] = json!({ "properties": { "a": next, "b": next } });
  }
  let paths = json!({
    "/wallets/{id}": { "get": done("wallet") },
    "/wide": { "get": op("wide", r("C0")) },
  });
  let started = std::time::Instant::now();
  let compiled = compiled_with("", paths, json!({ "schemas": schemas }));
  let took = started.elapsed();
  assert!(took < std::time::Duration::from_millis(500), "{took:?}");
  assert_eq!(warnings(&compiled, "cut"), ["GET /wide: response"]);
  assert!(!compiled.plan.queries["wide"].ids["wallet"].is_empty());
}

#[test]
fn only_a_2xx_response_counts() {
  let (paths, schemas) = wallets();
  let mutation = json!({ "operationId": "x", "responses": {
    "204": { "description": "done" },
    "400": { "description": "", "content": { "application/json": { "schema": object(&["walletId"]) } } },
  } });
  let compiled = compiled_with(
    "",
    and(paths, json!({ "/x": { "post": mutation } })),
    json!({ "schemas": schemas }),
  );
  let plan = serde_json::to_value(&compiled.plan).unwrap();
  assert_eq!(plan["mutations"]["x"], json!({}));
  assert_eq!(warnings(&compiled, "no-response"), ["POST /x"]);
}

#[test]
fn a_parameter_first_or_after_a_parameter_names_nothing_without_a_name_of_its_own() {
  let (paths, schemas) = wallets();
  let paths = and(
    paths,
    json!({
      "/{slug}": { "get": done("page") },
      "/wallets/{id}/{kind}": { "get": done("kind") },
      "/{walletId}/x": { "get": done("own") },
    }),
  );
  let plan = plan(paths, schemas);
  assert_eq!(plan["queries"]["page"], json!({}));
  assert_eq!(
    plan["queries"]["kind"]["ids"],
    json!({ "wallet": ["input.id"] })
  );
  assert_eq!(
    plan["queries"]["own"]["ids"],
    json!({ "wallet": ["input.walletId"] })
  );
}

#[test]
fn a_segment_is_a_parameter_only_when_it_is_one_name_in_braces() {
  let (paths, schemas) = wallets();
  let paths = and(
    paths,
    json!({
      "/wallets/{id}-{to}": { "get": done("pair") },
      "/wallets/{id}.json": { "get": done("file") },
      "/wallets/{a/b}": { "get": done("split") },
    }),
  );
  let plan = plan(paths, schemas);
  assert_eq!(
    plan["queries"]["pair"],
    json!({ "collections": ["wallet"] })
  );
  assert_eq!(
    plan["queries"]["file"],
    json!({ "collections": ["wallet"] })
  );
  assert_eq!(
    plan["queries"]["split"],
    json!({ "collections": ["wallet"] })
  );
}

#[test]
fn a_field_whose_name_has_a_dot_or_a_bracket_is_not_placed() {
  let (paths, schemas) = wallets();
  let search = with_query(
    op("search", object(&["b.walletId", "walletId"])),
    &["filter[walletId]", "a.walletId"],
  );
  let paths = and(paths, json!({ "/search": { "get": search } }));
  assert_eq!(
    plan(paths, schemas)["queries"]["search"]["ids"],
    json!({ "wallet": ["response.walletId"] })
  );
}

// The passes, numbered as in `src/analysis/`.

#[test]
fn pass_1_the_response_is_the_lowest_2xx_code_with_content() {
  let (paths, schemas) = wallets();
  let content = |fields: &[&str]| json!({ "description": "", "content": { "application/json": { "schema": object(fields) } } });
  let paths = and(
    paths,
    json!({
      "/x": { "get": { "operationId": "x", "responses": {
        "201": content(&["walletId"]), "200": content(&["portfolioId"]), "400": content(&["walletIds"]),
      } } },
      "/y": { "get": { "operationId": "y", "responses": {
        "204": { "description": "none" }, "202": content(&["walletId"]),
      } } },
    }),
  );
  let plan = plan(paths, schemas);
  assert_eq!(
    plan["queries"]["x"]["ids"],
    json!({ "portfolio": ["response.portfolioId"] })
  );
  assert_eq!(
    plan["queries"]["y"]["ids"],
    json!({ "wallet": ["response.walletId"] })
  );
}

#[test]
fn pass_1_the_body_is_the_json_media_type() {
  let (paths, schemas) = wallets();
  let mutation = json!({ "operationId": "x", "requestBody": { "content": {
    "application/xml": { "schema": object(&["portfolioId"]) },
    "application/json": { "schema": object(&["walletId"]) },
  } }, "responses": {} });
  let paths = and(paths, json!({ "/x": { "post": mutation } }));
  assert_eq!(
    plan(paths, schemas)["mutations"]["x"]["ids"],
    json!({ "wallet": ["input.body.walletId"] })
  );
}

#[test]
fn pass_2_a_segment_followed_by_a_parameter_is_an_object() {
  let paths = json!({
    "/merged-portfolios/{id}": { "get": done("a") },
    "/reports": { "get": done("b") },
    "/reports/summary/{day}": { "get": done("c") },
  });
  assert_eq!(
    keys(&plan(paths, json!({}))["objects"]),
    ["mergedPortfolio", "summary"]
  );
}

#[test]
fn pass_2_a_first_segment_that_starts_with_a_root_object_collects_it() {
  let paths = json!({
    "/wallets/{id}": { "get": done("a") },
    "/reports/wallets/{id}": { "get": done("b") },
    "/wallet-transactions/summary": { "get": done("c") },
    "/reports/wallets": { "get": done("d") },
    "/reportage": { "get": done("e") },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(plan["queries"]["c"], json!({ "collections": ["wallet"] }));
  assert_eq!(plan["queries"]["d"], json!({ "collections": ["wallet"] }));
  assert_eq!(plan["queries"]["e"], json!({}));
}

#[test]
fn pass_3_a_list_get_ending_in_an_object_describes_a_record() {
  let paths = json!({
    "/wallets/{id}": { "get": done("a") },
    "/wallets": { "get": op("all", list(r("Wallet"))) },
    "/x": { "get": op("x", r("Wallet")) },
  });
  let schemas = json!({ "Wallet": object(&["id"]) });
  let plan = plan(paths, schemas);
  assert_eq!(
    plan["queries"]["x"]["ids"],
    json!({ "wallet": ["response.id"] })
  );
  assert_eq!(
    plan["queries"]["all"]["ids"],
    json!({ "wallet": ["response[].id"] })
  );
}

#[test]
fn pass_3_a_get_ending_in_an_object_without_a_list_describes_no_record() {
  let paths = json!({
    "/wallets/{id}": { "get": done("a") },
    "/wallets": { "get": op("one", r("Wallet")) },
    "/x": { "get": op("x", r("Wallet")) },
  });
  let schemas = json!({ "Wallet": object(&["id"]) });
  assert_eq!(plan(paths, schemas)["queries"]["x"], json!({}));
}

#[test]
fn pass_3_the_first_get_that_describes_a_record_wins() {
  let paths = json!({
    "/wallets/{id}": { "get": op("wallet", r("Account")) },
    "/accounts/{id}": { "get": op("account", r("Account")) },
  });
  let schemas = json!({ "Account": object(&["id"]) });
  assert_eq!(
    plan(paths, schemas)["queries"]["account"]["ids"],
    json!({ "account": ["input.id"], "wallet": ["response.id"] })
  );
}

#[test]
fn pass_4_all_of_any_of_and_one_of_are_walked() {
  let (paths, schemas) = wallets();
  let schema = json!({
    "allOf": [object(&["walletId"])],
    "anyOf": [object(&["portfolioId"])],
    "oneOf": [{ "properties": { "a": object(&["walletIds"]) } }],
  });
  let paths = and(paths, json!({ "/x": { "get": op("x", schema) } }));
  assert_eq!(
    plan(paths, schemas)["queries"]["x"]["ids"],
    json!({ "portfolio": ["response.portfolioId"], "wallet": ["response.a.walletIds", "response.walletId"] })
  );
}

#[test]
fn pass_5_one_id_on_a_record_is_what_it_belongs_to_and_a_list_of_ids_is_what_it_has_many_of() {
  let paths = json!({
    "/wallets/{id}": { "get": op("wallet", r("Wallet")) },
    "/portfolios/{id}": { "get": done("portfolio") },
    "/tags/{id}": { "get": done("tag") },
    "/baskets/{id}": { "get": op("basket", r("Basket")) },
  });
  let schemas = json!({
    "Wallet": object(&["id", "portfolioId", "tagIds", "walletId"]),
    "Basket": { "properties": { "id": {}, "items": list(object(&["walletId"])) } },
  });
  let plan = plan(paths, schemas);
  assert_eq!(plan["objects"]["wallet"]["belongsTo"], json!(["portfolio"]));
  assert_eq!(plan["objects"]["wallet"]["hasMany"], json!(["tag"]));
  assert_eq!(plan["objects"]["basket"]["hasMany"], json!(["wallet"]));
}

#[test]
fn pass_5_a_parameter_that_names_another_object_inside_a_path_is_one_of_many() {
  let paths = json!({
    "/merged-portfolios/{id}/members/{portfolioId}": { "put": done("add") },
    "/portfolios/{id}": { "get": done("portfolio") },
    "/merged-portfolios/{mergedPortfolioId}/notes/{id}": { "put": done("note") },
  });
  let plan = plan(paths, json!({}));
  assert_eq!(
    plan["objects"]["mergedPortfolio"],
    json!({ "hasMany": ["portfolio"] })
  );
  assert_eq!(plan["objects"]["note"], json!({}));
}

#[test]
fn pass_6_a_query_does_not_collect_an_object_it_has_in_its_path() {
  let paths = json!({
    "/wallets/{id}/transactions": { "get": done("listWalletTransactions") },
    "/transactions/{id}": { "get": done("transaction") },
  });
  assert_eq!(
    plan(paths, json!({}))["queries"]["listWalletTransactions"],
    json!({ "ids": { "wallet": ["input.id"] }, "collections": ["transaction"] })
  );
}

#[test]
fn pass_7_invalidates_follows_belongs_to_and_has_many_any_number_of_times() {
  let paths = json!({
    "/positions/{id}": { "get": op("position", r("Position")) },
    "/portfolios/{id}": { "get": done("portfolio") },
    "/merged-portfolios/{id}": { "get": op("merged", r("Merged")) },
  });
  let schemas = json!({
    "Position": object(&["id", "portfolioId"]),
    "Merged": object(&["id", "portfolioIds"]),
  });
  let plan = plan(paths, schemas);
  assert_eq!(
    plan["objects"],
    json!({
      "mergedPortfolio": { "hasMany": ["portfolio"] },
      "portfolio": { "invalidates": ["mergedPortfolio"] },
      "position": { "belongsTo": ["portfolio"], "invalidates": ["mergedPortfolio", "portfolio"] },
    })
  );
}

#[test]
fn the_plan_is_sorted_has_no_empty_lists_and_gives_the_same_bytes_every_time() {
  let (paths, schemas) = wallets();
  let text = doc(paths, json!({ "schemas": schemas }));
  let once = emit(
    &compile(&text, &Conventions::default()).unwrap(),
    "api.json",
  );
  let twice = emit(
    &compile(&text, &Conventions::default()).unwrap(),
    "api.json",
  );
  assert_eq!(once, twice);
  let plan = &once[0].1;
  assert!(plan.starts_with("{\n  \"version\": 4,\n  \"objects\": {\n    \"portfolio\": {},\n"));
  assert!(!plan.contains("[]"));
}

#[test]
fn a_mutation_is_planned_by_ids_by_url_or_not_at_all() {
  let (paths, schemas) = wallets();
  let paths = and(
    paths,
    json!({
      "/wallets/{id}": { "get": op("getWallet", r("Wallet")), "put": done("updateWallet") },
      "/settings": { "get": op("settings", json!({})) },
      "/settings/theme": { "put": done("setTheme") },
      "/contact": { "post": done("contact") },
    }),
  );
  let compiled = compiled_with("", paths, json!({ "schemas": schemas }));
  let summary = summary(&compiled);
  let planned = format!("planned    {:<38} 1 by ids, 1 by URL\n", "2 of 3 mutations");
  assert!(summary.contains(&planned), "{summary}");
  assert_eq!(warnings(&compiled, "no-invalidation"), ["POST /contact"]);
  assert_eq!(
    warnings(&compiled, "no-response"),
    ["PUT /wallets/{id}", "PUT /settings/theme", "POST /contact"]
  );
}

#[test]
fn an_id_name_that_matches_no_object_is_listed_with_its_places() {
  let (paths, schemas) = wallets();
  let search = with_query(op("search", object(&["fooId", "barIds"])), &["fooId"]);
  let compiled = compiled_with(
    "",
    and(paths, json!({ "/search": { "get": search } })),
    json!({ "schemas": schemas }),
  );
  assert_eq!(
    warnings(&compiled, "unmatched-id"),
    ["barIds (1 place)", "fooId (2 places)"]
  );
}

#[test]
fn an_id_name_matched_by_its_ending_is_a_loose_match() {
  let (paths, schemas) = wallets();
  let search = with_query(
    op("search", json!({})),
    &["sourcePortfolioId", "portfolioId"],
  );
  let compiled = compiled_with(
    "",
    and(paths, json!({ "/search": { "get": search } })),
    json!({ "schemas": schemas }),
  );
  assert_eq!(
    warnings(&compiled, "loose-match"),
    ["sourcePortfolioId as portfolio (1 place)"]
  );
}

#[test]
fn a_file_that_is_not_openapi_3_is_an_error() {
  let conventions = Conventions::default();
  assert!(compile("{", &conventions)
    .unwrap_err()
    .starts_with("not JSON"));
  assert_eq!(
    compile(r#"{"swagger": "2.0", "paths": {}}"#, &conventions).unwrap_err(),
    "Swagger 2.0, not OpenAPI 3"
  );
  assert!(compile("[]", &conventions).is_err());
  assert!(compile(r#"{"openapi": 3}"#, &conventions).is_err());
}

#[test]
fn odd_shapes_do_not_panic() {
  let conventions = Conventions::default();
  let odd = [
    json!({ "openapi": "3.1.0" }),
    json!({ "openapi": "3.0.0", "paths": [] }),
    json!({ "openapi": "3.0.0", "paths": { "/a/{": { "get": "x", "post": [] } } }),
    json!({ "openapi": "3.0.0", "paths": { "{}": { "get": { "parameters": {}, "responses": 5 } } } }),
    json!({ "openapi": "3.0.0", "paths": { "/s/{}/{x}": { "get": { "responses": { "2": { "content": { "a": { "schema": {
      "properties": [], "items": [1], "allOf": {}, "$ref": "#/nope/~1x" } } } } } } } } }),
    json!({ "openapi": "3.0.0", "paths": { "/a": { "$ref": "#/paths/~1a" } } }),
    json!({ "openapi": "3.0.0", "components": { "schemas": { "A": { "$ref": "#/components/schemas/A" } } },
      "paths": { "/as/{id}": { "get": op("a", r("A")) } } }),
  ];
  for one in odd {
    let compiled = compile(&one.to_string(), &conventions).unwrap();
    emit(&compiled, "api.json");
  }
}

/// `GET /books/{id}` and `GET /members/{id}`, and a `Loan` that names a book.
fn library() -> (Value, Value) {
  (
    json!({
      "/books/{id}": { "get": op("getBook", r("Book")) },
      "/members/{id}": { "get": op("getMember", r("Member")) },
    }),
    json!({
      "Book": object(&["id", "title"]),
      "Member": object(&["id", "name"]),
      "Loan": object(&["id", "bookId"]),
    }),
  )
}

/// `POST /loans`, which sends a body with this content, beside `library()`.
fn lend(content: Value) -> Compiled {
  let (paths, mut schemas) = library();
  schemas["Shelf"] = json!({ "properties": { "loan": object(&["bookId"]) } });
  let mutation = json!({
    "operationId": "lend",
    "requestBody": { "content": content },
    "responses": { "204": { "description": "done" } },
  });
  let paths = and(paths, json!({ "/loans": { "post": mutation } }));
  compiled_with("", paths, json!({ "schemas": schemas }))
}

/// The ids of `POST /loans`, which sends `body` as `media`.
fn lend_ids(media: &str, body: Value) -> Value {
  let compiled = lend(json!({ media: { "schema": body } }));
  serde_json::to_value(&compiled.plan).unwrap()["mutations"]["lend"]["ids"].clone()
}

#[test]
fn ids_inside_a_nullable_record_are_found_in_both_spellings() {
  let reference = json!({ "$ref": "#/components/schemas/Loan", "nullable": true });
  assert_eq!(
    lend_ids("application/json", reference),
    json!({ "book": ["input.body.bookId"] })
  );
  let listed =
    json!({ "type": ["object", "null"], "properties": { "bookId": { "type": "string" } } });
  assert_eq!(
    lend_ids("application/json", listed),
    json!({ "book": ["input.body.bookId"] })
  );
}

#[test]
fn ids_inside_each_member_of_a_union_are_found_whatever_the_member_is() {
  let body = json!({ "oneOf": [
    r("Loan"),
    { "type": ["object", "null"], "properties": { "memberId": { "type": "string" } } },
    list(object(&["bookIds"])),
  ] });
  assert_eq!(
    lend_ids("application/json", body),
    json!({ "book": ["input.body.bookId", "input.body[].bookIds"], "member": ["input.body.memberId"] })
  );
}

#[test]
fn ids_inside_each_member_of_an_intersection_are_found() {
  let body = json!({ "allOf": [r("Loan"), object(&["memberId"])] });
  assert_eq!(
    lend_ids("application/json", body),
    json!({ "book": ["input.body.bookId"], "member": ["input.body.memberId"] })
  );
}

#[test]
fn ids_inside_a_form_body_are_found() {
  assert_eq!(
    lend_ids("multipart/form-data", object(&["bookId"])),
    json!({ "book": ["input.body.bookId"] })
  );
}

#[test]
fn ids_inside_content_that_is_not_json_are_found_when_its_schema_is_given() {
  assert_eq!(
    lend_ids("application/xml", object(&["bookId"])),
    json!({ "book": ["input.body.bookId"] })
  );
}

#[test]
fn a_cut_that_loses_nothing_is_not_warned() {
  // Past 64 levels there is only a list of anything and a string: no id can be there.
  let mut schemas =
    json!({ "U64": { "properties": { "a": { "type": "array" }, "b": { "type": "string" } } } });
  for at in 0..64 {
    schemas[format!("U{at}")] = json!({ "properties": { "a": r(&format!("U{}", at + 1)) } });
  }
  let paths = json!({ "/shelf": { "get": op("shelf", r("U0")) } });
  let compiled = compiled_with("", paths, json!({ "schemas": schemas }));
  assert_eq!(warnings(&compiled, "cut"), Vec::<String>::new());
}

#[test]
fn an_enum_is_its_values_so_properties_beside_it_name_nothing() {
  let body = json!({ "enum": ["a"], "properties": { "bookId": { "type": "string" } } });
  assert_eq!(lend_ids("application/json", body), Value::Null);
}

#[test]
fn a_string_is_a_string_so_properties_under_it_name_nothing() {
  let body = json!({ "type": "string", "properties": { "bookId": { "type": "string" } } });
  assert_eq!(lend_ids("application/json", body), Value::Null);
}

#[test]
fn a_ref_into_a_property_of_a_named_type_is_unknown_and_names_nothing() {
  let reference = "#/components/schemas/Shelf/properties/loan";
  let compiled = lend(json!({ "application/json": { "schema": { "$ref": reference } } }));
  let plan = serde_json::to_value(&compiled.plan).unwrap();
  assert_eq!(plan["mutations"]["lend"]["ids"], Value::Null);
  let line = format!("lend body: $ref \"{reference}\"");
  assert!(warnings(&compiled, "unknown-type").contains(&line));
}

#[test]
fn ids_are_read_from_the_json_body_when_another_media_type_comes_first() {
  let compiled = lend(json!({
    "application/xml": { "schema": object(&["memberId"]) },
    "application/json": { "schema": object(&["bookId"]) },
  }));
  let plan = serde_json::to_value(&compiled.plan).unwrap();
  assert_eq!(
    plan["mutations"]["lend"]["ids"],
    json!({ "book": ["input.body.bookId"] })
  );
}

// Declarations.

/// `library()` with loans that belong to books, a mutation of one book, two that name nothing and
/// one that is left out.
fn declared(conventions: &str) -> Result<Compiled, String> {
  let (paths, schemas) = library();
  let paths = and(
    paths,
    json!({
      "/books/{id}": { "get": op("getBook", r("Book")), "patch": done("renameBook") },
      "/loans": { "get": op("listLoans", list(r("Loan"))) },
      "/loans/{id}": { "get": op("getLoan", r("Loan")) },
      "/sync": { "post": done("syncShelves") },
      "/clear": { "post": done("clearLibrary") },
      "/import/{body}": { "post": with_body(done("importBooks"), json!({})) },
    }),
  );
  let text = doc(paths, json!({ "schemas": schemas }));
  compile(&text, &Conventions::from_toml(conventions)?)
}

fn mutation(compiled: &Compiled, name: &str) -> Value {
  serde_json::to_value(&compiled.plan.mutations[name]).unwrap()
}

/// The rows of `explain` that join a query or a mutation: the label, then the name.
fn rows(compiled: &Compiled, name: &str) -> Vec<String> {
  let text = snowmelt::explain(compiled, name).unwrap();
  let labels = ["by id", "all", "reset"];
  let row = |line: &str| {
    let label = labels
      .iter()
      .find(|label| line.starts_with(&format!("  {label:<13}")))?;
    let other = line[15..].split_whitespace().next()?;
    Some(format!("{label} {other}"))
  };
  text.lines().filter_map(row).collect()
}

fn last_line(compiled: &Compiled, name: &str) -> String {
  let text = snowmelt::explain(compiled, name).unwrap();
  text.lines().last().unwrap().trim().to_string()
}

#[test]
fn a_declared_object_is_invalidated_with_every_object_it_invalidates() {
  let compiled = declared("[invalidates]\nsyncShelves = ['loan']").unwrap();
  assert_eq!(
    mutation(&compiled, "syncShelves"),
    json!({ "invalidates": ["book", "loan"] })
  );
  assert_eq!(mutation(&compiled, "clearLibrary"), json!({}));
}

#[test]
fn a_declared_object_the_mutation_has_ids_of_is_stale_at_every_id() {
  assert_eq!(
    rows(&declared("").unwrap(), "renameBook"),
    ["by id getBook"]
  );
  let compiled = declared("[invalidates]\nrenameBook = ['book']").unwrap();
  let entry = mutation(&compiled, "renameBook");
  assert_eq!(entry["ids"]["book"], json!(["input.id"]));
  assert_eq!(entry["invalidates"], json!(["book"]));
  assert_eq!(rows(&compiled, "renameBook"), ["all getBook"]);
  assert_eq!(
    last_line(&compiled, "renameBook"),
    "1 query: 0 by id, 1 whole"
  );
}

#[test]
fn a_mutation_resets_a_declared_object_with_every_object_it_invalidates() {
  let compiled = declared("[resets]\nclearLibrary = ['loan']").unwrap();
  assert_eq!(
    mutation(&compiled, "clearLibrary"),
    json!({ "resets": ["book", "loan"] })
  );
  let text = snowmelt::explain(&compiled, "clearLibrary").unwrap();
  assert!(
    text.contains("\n  resets       book\n  resets       loan\n"),
    "{text}"
  );
  assert!(text.contains("collection loan, loan\n"), "{text}");
}

#[test]
fn a_query_that_is_reset_is_a_reset_row_and_not_counted_as_whole_or_by_id() {
  let compiled =
    declared("[invalidates]\nclearLibrary = ['member']\n[resets]\nclearLibrary = ['loan']\nrenameBook = ['book']")
      .unwrap();
  assert_eq!(
    rows(&compiled, "clearLibrary"),
    [
      "all getMember",
      "reset getBook",
      "reset getLoan",
      "reset listLoans"
    ]
  );
  assert_eq!(
    last_line(&compiled, "clearLibrary"),
    "4 queries: 0 by id, 1 whole, 3 reset"
  );
  // The mutation has an id of the book too.
  assert_eq!(rows(&compiled, "renameBook"), ["reset getBook"]);
  assert_eq!(
    rows(&compiled, "getBook"),
    ["reset clearLibrary", "reset renameBook"]
  );
  assert_eq!(
    last_line(&compiled, "getBook"),
    "2 mutations: 0 by id, 0 whole, 2 reset"
  );
}

#[test]
fn an_object_in_both_tables_is_reset() {
  let compiled =
    declared("[invalidates]\nclearLibrary = ['book']\n[resets]\nclearLibrary = ['book']").unwrap();
  assert_eq!(
    mutation(&compiled, "clearLibrary"),
    json!({ "invalidates": ["book"], "resets": ["book"] })
  );
  assert_eq!(rows(&compiled, "clearLibrary"), ["reset getBook"]);
}

#[test]
fn a_mutation_that_a_declaration_covers_is_planned_by_ids_and_not_warned() {
  let compiled = declared("").unwrap();
  assert_eq!(
    warnings(&compiled, "no-invalidation"),
    ["POST /sync", "POST /clear"]
  );
  let compiled =
    declared("[invalidates]\nsyncShelves = ['book']\n[resets]\nclearLibrary = ['book']").unwrap();
  assert_eq!(warnings(&compiled, "no-invalidation"), Vec::<String>::new());
  let summary = summary(&compiled);
  assert!(summary.contains(" 3 by ids, 0 by URL\n"), "{summary}");
}

#[test]
fn the_report_lists_each_declaration_as_it_is_written_and_no_section_without_one() {
  let report = |conventions: &str| {
    let files = emit(&declared(conventions).unwrap(), "api.json");
    files
      .into_iter()
      .find(|(path, _)| path == "REPORT.md")
      .unwrap()
      .1
  };
  assert!(!report("").contains("## Declared"));
  let report =
    report("[resets]\nclearLibrary = ['loan', 'book']\n[invalidates]\nsyncShelves = ['loan']");
  let section =
    "\n\n## Declared\n\n- `syncShelves` invalidates `loan`\n- `clearLibrary` resets `loan`, `book`\n\n## ";
  assert!(report.contains(section), "{report}");
}

#[test]
fn a_declaration_that_names_no_mutation_or_no_object_is_refused() {
  for table in ["invalidates", "resets"] {
    for (line, why) in [
      (
        "clearLibary = ['book']",
        "no operation is named `clearLibary`; the closest are clearLibrary, getLoan, getMember",
      ),
      ("getBook = ['book']", "it is a query, not a mutation"),
      (
        "importBooks = ['book']",
        "the plan leaves it out, because its input cannot be flat",
      ),
      (
        "syncShelves = ['book', 'shelf']",
        "no object or query is named `shelf`",
      ),
      (
        "syncShelves = ['/books/{}']",
        "no object or query is named `/books/{}`",
      ),
      ("syncShelves = []", "its list of objects is empty"),
    ] {
      let (name, _) = line.split_once(' ').unwrap();
      assert_eq!(
        declared(&format!("[{table}]\n{line}")).unwrap_err(),
        format!("the conventions' `[{table}]` has `{name}`: {why}")
      );
    }
  }
}

/// `POST /books/search`, which answers with books, beside a create and a rename of a book.
fn search(conventions: &str) -> Result<Compiled, String> {
  let (paths, schemas) = library();
  let paths = and(
    paths,
    json!({
      "/books": { "post": op("createBook", r("Book")) },
      "/books/{id}": { "get": op("getBook", r("Book")), "patch": done("renameBook") },
      "/books/search": {
        "post": with_body(op("searchBooks", list(r("Book"))), object(&["title"])),
      },
    }),
  );
  let text = doc(paths, json!({ "schemas": schemas }));
  compile(&text, &Conventions::from_toml(conventions)?)
}

#[test]
fn a_post_declared_a_query_is_planned_as_one_and_goes_stale_like_one() {
  let compiled = search("").unwrap();
  assert!(compiled.plan.mutations.contains_key("searchBooks"));
  assert!(!compiled.plan.queries.contains_key("searchBooks"));
  // As a mutation it would refresh the book it finds.
  assert_eq!(rows(&compiled, "searchBooks"), ["by id getBook"]);

  let compiled = search("queries = ['searchBooks']").unwrap();
  assert!(!compiled.plan.mutations.contains_key("searchBooks"));
  assert_eq!(
    serde_json::to_value(&compiled.plan.queries["searchBooks"]).unwrap(),
    json!({
      "collections": ["book"],
      "ids": { "book": ["response[].id"] },
      // `createBook` answers with a book: its copy replaces the one a search found.
      "records": { "Book": ["response[].id"] },
    })
  );
  // It collects books, so every mutation of a book makes it stale.
  assert_eq!(
    rows(&compiled, "searchBooks"),
    ["all createBook", "all renameBook"]
  );
}

#[test]
fn a_declared_query_is_written_as_a_query_and_listed_in_the_report() {
  let file = |conventions: &str, path: &str| {
    let files = emit(&search(conventions).unwrap(), "api.json");
    files.into_iter().find(|(at, _)| at == path).unwrap().1
  };
  let line = |text: String| {
    let found = text.lines().find(|line| line.contains("searchBooks"));
    found.unwrap().trim().to_string()
  };
  assert_eq!(line(file("", "src/types.ts")), "searchBooks: Post<{");
  assert_eq!(
    line(file("queries = ['searchBooks']", "src/types.ts")),
    "searchBooks(input?: {"
  );
  assert!(!file("", "REPORT.md").contains("## Declared"));
  let report = file("queries = ['searchBooks']", "REPORT.md");
  assert!(
    report.contains("\n\n## Declared\n\n- `searchBooks` is a query\n\n## "),
    "{report}"
  );
}

#[test]
fn a_declared_query_that_is_no_post_mutation_is_refused() {
  for (name, why) in [
    (
      "searchBook",
      "no operation is named `searchBook`; the closest are searchBooks, createBook, getBook",
    ),
    ("getBook", "it is a query already"),
    ("renameBook", "only a POST can be a query"),
  ] {
    assert_eq!(
      search(&format!("queries = ['{name}']")).unwrap_err(),
      format!("the conventions' `queries` has `{name}`: {why}")
    );
  }
  // Listed twice, it is a query the second time.
  assert_eq!(
    search("queries = ['searchBooks', 'searchBooks']").unwrap_err(),
    "the conventions' `queries` has `searchBooks`: it is a query already"
  );
}

#[test]
fn a_declaration_that_names_a_query_reaches_that_query_alone() {
  assert_eq!(rows(&declared("").unwrap(), "syncShelves"), [""; 0]);
  for (table, label) in [("invalidates", "all"), ("resets", "reset")] {
    let compiled = declared(&format!("[{table}]\nsyncShelves = ['getMember']")).unwrap();
    assert_eq!(
      rows(&compiled, "syncShelves"),
      [format!("{label} getMember")]
    );
    assert_eq!(
      rows(&compiled, "getMember")
        .iter()
        .filter(|row| row.ends_with("syncShelves"))
        .count(),
      1
    );
  }
}

#[test]
fn a_declared_name_that_is_an_object_and_a_query_is_the_object() {
  let (paths, schemas) = library();
  let paths = and(
    paths,
    json!({ "/books/{id}": { "get": op("book", r("Book")), "patch": done("renameBook") } }),
  );
  let text = doc(paths, json!({ "schemas": schemas }));
  let conventions = Conventions::from_toml("[invalidates]\nrenameBook = ['book']").unwrap();
  let compiled = compile(&text, &conventions).unwrap();
  assert!(!compiled.plan.queries["book"].collections.contains("book"));
}

/// `lend` names a book and a member in its body; only `bookId` is required.
fn lending(conventions: &str, answer: Value) -> Compiled {
  let (paths, schemas) = library();
  let mut body = object(&["bookId", "memberId"]);
  body["required"] = json!(["bookId"]);
  let lend = with_body(op("lend", answer), body);
  compiled_with(
    conventions,
    and(paths, json!({ "/lend": { "post": lend } })),
    json!({ "schemas": schemas }),
  )
}

#[test]
fn a_mutation_whose_only_id_of_an_object_is_optional_is_warned() {
  let compiled = lending("", json!({}));
  // The book id is required, so only the member is listed.
  assert_eq!(
    warnings(&compiled, "optional-id"),
    ["POST /lend: member at input.body.memberId"]
  );
}

#[test]
fn an_optional_id_is_not_warned_where_the_answer_or_a_declaration_covers_it() {
  let compiled = lending("", object(&["memberId"]));
  assert_eq!(warnings(&compiled, "optional-id"), [""; 0]);
  let compiled = lending("[invalidates]\nlend = ['member']", json!({}));
  assert_eq!(warnings(&compiled, "optional-id"), [""; 0]);
}

#[test]
fn a_kept_query_is_left_as_it_is_by_its_name_or_as_an_object_s_query() {
  let before = search("queries = ['searchBooks']").unwrap();
  assert_eq!(
    rows(&before, "renameBook"),
    ["by id getBook", "all searchBooks"]
  );

  let named = search("queries = ['searchBooks']\n[keeps]\nrenameBook = ['searchBooks']").unwrap();
  assert_eq!(rows(&named, "renameBook"), ["by id getBook"]);
  assert_eq!(rows(&named, "searchBooks"), ["all createBook"]);
  assert_eq!(
    serde_json::to_value(&named.plan.mutations["renameBook"].keeps).unwrap(),
    json!(["searchBooks"])
  );

  let object = search("queries = ['searchBooks']\n[keeps]\nrenameBook = ['book']").unwrap();
  assert_eq!(rows(&object, "renameBook"), [""; 0]);
  // It invalidates no query because the conventions say so: that is no warning.
  assert_eq!(warnings(&object, "no-invalidation"), [""; 0]);
  let report = emit(&object, "api.json")
    .into_iter()
    .find(|(path, _)| path == "REPORT.md")
    .unwrap()
    .1;
  assert!(
    report.contains("\n- `renameBook` keeps `book`\n"),
    "{report}"
  );
}

#[test]
fn a_keep_that_names_nothing_the_mutation_makes_stale_is_refused() {
  for (line, why) in [
    (
      "renameBok = ['book']",
      "no operation is named `renameBok`; the closest are renameBook, createBook, getBook",
    ),
    ("getBook = ['book']", "it is not a mutation of the plan"),
    ("renameBook = []", "its list of queries is empty"),
    (
      "renameBook = ['shelf']",
      "no object or query is named `shelf`",
    ),
    (
      "renameBook = ['getMember']",
      "it makes no query of `getMember` stale",
    ),
    (
      "renameBook = ['member']",
      "it makes no query of `member` stale",
    ),
  ] {
    let (name, _) = line.split_once(' ').unwrap();
    assert_eq!(
      search(&format!("[keeps]\n{line}")).unwrap_err(),
      format!("the conventions' `[keeps]` has `{name}`: {why}")
    );
  }
}

#[test]
fn a_mutation_with_an_only_list_makes_those_stale_and_keeps_the_rest() {
  let only = |list: &str| {
    search(&format!(
      "queries = ['searchBooks']\n[only]\nrenameBook = {list}"
    ))
    .unwrap()
  };
  // Without it: `["by id getBook", "all searchBooks"]`.
  let compiled = only("['searchBooks']");
  assert_eq!(rows(&compiled, "renameBook"), ["all searchBooks"]);
  assert_eq!(
    serde_json::to_value(&compiled.plan.mutations["renameBook"].keeps).unwrap(),
    json!(["getBook"])
  );
  // A query or an object the plan did not link to the mutation is reached too.
  assert_eq!(
    rows(&only("['getMember']"), "renameBook"),
    ["all getMember"]
  );
  assert_eq!(rows(&only("['member']"), "renameBook"), ["all getMember"]);
  // An object it has ids of goes stale whole, not by id.
  assert_eq!(
    rows(&only("['book']"), "renameBook"),
    ["all getBook", "all searchBooks"]
  );
  assert_eq!(rows(&only("[]"), "renameBook"), [""; 0]);

  let report = |compiled: &Compiled| {
    let files = emit(compiled, "api.json");
    files
      .into_iter()
      .find(|(path, _)| path == "REPORT.md")
      .unwrap()
      .1
  };
  let text = report(&only("['searchBooks', 'member']"));
  assert!(
    text.contains("\n- `renameBook` refreshes only `searchBooks`, `member`\n"),
    "{text}"
  );
  let text = report(&only("[]"));
  assert!(
    text.contains("\n- `renameBook` refreshes only nothing\n"),
    "{text}"
  );
}

#[test]
fn an_only_list_that_names_nothing_known_or_shares_its_mutation_is_refused() {
  for (conventions, why) in [
    (
      "[only]\nrenameBok = []",
      "no operation is named `renameBok`; the closest are renameBook, createBook, getBook",
    ),
    ("[only]\ngetBook = []", "it is not a mutation of the plan"),
    (
      "[only]\nrenameBook = ['shelf']",
      "no object or query is named `shelf`",
    ),
    (
      "[only]\nrenameBook = []\n[keeps]\nrenameBook = ['book']",
      "`[keeps]` has it too",
    ),
    (
      "[only]\nrenameBook = []\n[invalidates]\nrenameBook = ['member']",
      "`[invalidates]` has it too",
    ),
  ] {
    let name = conventions
      .lines()
      .nth(1)
      .unwrap()
      .split(' ')
      .next()
      .unwrap();
    assert_eq!(
      search(conventions).unwrap_err(),
      format!("the conventions' `[only]` has `{name}`: {why}")
    );
  }
}

/// Books with a detail record that adds to `Book`, a mixed feed and a group that books join.
fn shelf(conventions: &str) -> Value {
  serde_json::to_value(&try_shelf(conventions).unwrap().plan).unwrap()
}

fn try_shelf(conventions: &str) -> Result<Compiled, String> {
  let schemas = json!({
    "Book": object(&["id", "title"]),
    "Group": object(&["id", "name"]),
    "Tag": object(&["id", "label"]),
    "Loan": object(&["id", "due"]),
    "Shelf": { "oneOf": [object(&["id", "wall"]), object(&["id", "room"])] },
    "Author": object(&["id", "name"]),
    "BookDetail": { "allOf": [r("Book"), object(&["summary"])] },
    "Entry": { "oneOf": [r("Book"), r("Group")] },
  });
  let paths = json!({
    "/books": { "get": op("listBooks", list(r("Book"))), "post": op("createBook", r("Book")) },
    "/books/{id}": {
      "get": op("getBook", r("Book")),
      "patch": op("renameBook", r("Book")),
      "delete": op("deleteBook", r("Book")),
    },
    "/books/{id}/detail": {
      "get": op("getBookDetail", r("BookDetail")),
      "patch": op("describeBook", r("BookDetail")),
    },
    "/feed": { "get": op("feed", list(r("Entry"))), "post": op("post", r("Entry")) },
    "/groups/{id}": { "get": op("getGroup", r("Group")), "patch": op("renameGroup", r("Group")) },
    "/groups/{id}/books/{bookId}": { "delete": done("leaveGroup") },
    "/books/{id}/archive": { "delete": op("archiveBook", r("Book")) },
    "/shelves/{bookId}": { "delete": done("unshelve") },
    "/shelves/{id}": { "get": op("getShelf", r("Shelf")), "patch": op("moveShelf", r("Shelf")) },
    "/tags": { "post": op("createTag", r("Tag")) },
    // A query parameter named `body` leaves `listLoans` out of the plan.
    "/loans": { "get": with_query(op("listLoans", list(r("Loan"))), &["body"]) },
    "/loans/{id}": { "patch": op("renewLoan", r("Loan")) },
    "/tags/{.}": { "delete": done("deleteTag") },
    "/authors/{id}": { "get": op("getAuthor", r("Author")) },
  });
  let text = doc(paths, json!({ "schemas": schemas }));
  compile(&text, &Conventions::from_toml(conventions)?)
}

#[test]
fn a_mutation_writes_the_record_it_answers_with_where_a_query_holds_that_record() {
  let plan = shelf("");
  let (queries, mutations) = (&plan["queries"], &plan["mutations"]);
  let book = json!({ "Book": ["response.id"] });
  assert_eq!(mutations["renameBook"]["writes"], book);
  assert_eq!(mutations["createBook"]["writes"], book);
  assert_eq!(queries["getBook"]["records"], book);
  assert_eq!(
    queries["listBooks"]["records"],
    json!({ "Book": ["response[].id"] })
  );
  // An intersection adds fields to the record, and a union shares its place with another: a
  // plain book must not replace either, and neither is a copy to write.
  for query in ["getBookDetail", "feed"] {
    assert_eq!(queries[query]["records"], Value::Null, "{query}");
  }
  for mutation in ["describeBook", "post"] {
    assert_eq!(mutations[mutation]["writes"], Value::Null, "{mutation}");
  }
  // A record that is a union itself: two shelves with one id may be of two kinds.
  assert_eq!(mutations["moveShelf"]["writes"], Value::Null);
  // What it deleted is not written back.
  assert_eq!(mutations["deleteBook"]["writes"], Value::Null);
  // No query holds a tag, and nothing answers with an author: neither fact is in the plan.
  assert_eq!(mutations["createTag"]["writes"], Value::Null);
  assert_eq!(queries["getAuthor"]["records"], Value::Null);
  // No query holds a `Group` but `getGroup`, and that is enough.
  assert_eq!(
    mutations["renameGroup"]["writes"],
    json!({ "Group": ["response.id"] })
  );
}

#[test]
fn a_delete_removes_the_object_its_path_ends_in_the_id_of() {
  let plan = shelf("");
  let (queries, mutations) = (&plan["queries"], &plan["mutations"]);
  assert_eq!(
    mutations["deleteBook"]["removes"],
    json!({ "book": ["input.id"] })
  );
  // A book may only leave the group: a path with two ids does not say which.
  assert_eq!(mutations["leaveGroup"]["removes"], Value::Null);
  // A parameter whose name has no place is no id of the plan, so nothing can be removed by it.
  assert_eq!(mutations["deleteTag"]["removes"], Value::Null);
  // The id is a book's, the segment is not.
  assert_eq!(mutations["unshelve"]["removes"], Value::Null);
  // The path does not end in an id, and nothing else says the book is gone.
  assert_eq!(mutations["archiveBook"]["removes"], Value::Null);
  assert_eq!(mutations["renameBook"]["removes"], Value::Null);
  // Every copy of a book leaves, whatever its record.
  assert_eq!(
    queries["getBookDetail"]["copies"],
    json!({ "book": ["response.id"] })
  );
  assert_eq!(
    queries["feed"]["copies"],
    json!({ "book": ["response[].id"] })
  );
  // Nothing removes a group.
  assert_eq!(queries["getGroup"]["copies"], Value::Null);
}

#[test]
fn a_settled_mutation_is_marked_and_listed_and_a_wrong_name_is_refused() {
  let plan = shelf("settled = ['renameBook']");
  assert_eq!(plan["mutations"]["renameBook"]["settled"], json!(true));
  assert_eq!(plan["mutations"]["createBook"]["settled"], Value::Null);
  let report = emit(&search("settled = ['renameBook']").unwrap(), "api.json")
    .into_iter()
    .find(|(path, _)| path == "REPORT.md")
    .unwrap()
    .1;
  assert!(
    report.contains("\n- `renameBook` refreshes when it fails too\n"),
    "{report}"
  );
  for (name, why) in [
    (
      "renameBok",
      "no operation is named `renameBok`; the closest are renameBook, createBook, getBook",
    ),
    ("getBook", "it is not a mutation of the plan"),
  ] {
    assert_eq!(
      search(&format!("settled = ['{name}']")).unwrap_err(),
      format!("the conventions' `settled` has `{name}`: {why}")
    );
  }
}

#[test]
fn the_conventions_say_what_a_mutation_removes_or_that_it_writes_nothing() {
  // A nested delete the plan leaves alone, declared: the id in the path, not another.
  let plan = shelf("[removes]\nleaveGroup = ['book']");
  assert_eq!(
    plan["mutations"]["leaveGroup"]["removes"],
    json!({ "book": ["input.bookId"] })
  );
  // What the plan found, turned off. Nothing removes a book now, so no query lists its copies.
  let plan = shelf("[removes]\ndeleteBook = []\n[writes]\nrenameBook = []");
  assert_eq!(plan["mutations"]["deleteBook"]["removes"], Value::Null);
  assert_eq!(plan["queries"]["getBookDetail"]["copies"], Value::Null);
  assert_eq!(plan["mutations"]["renameBook"]["writes"], Value::Null);
  // Another mutation still writes a book.
  assert_eq!(
    plan["mutations"]["createBook"]["writes"],
    json!({ "Book": ["response.id"] })
  );

  let compiled =
    try_shelf("[removes]\nleaveGroup = ['book']\ndeleteBook = []\n[writes]\nrenameBook = []");
  let files = emit(&compiled.unwrap(), "api.json");
  let report = &files
    .iter()
    .find(|(path, _)| path == "REPORT.md")
    .unwrap()
    .1;
  let lines = "\n- `deleteBook` removes nothing\n- `leaveGroup` removes `book`\n- `renameBook` writes nothing\n";
  assert!(report.contains(lines), "{report}");
}

#[test]
fn a_removal_or_a_write_the_conventions_cannot_mean_is_refused() {
  for (conventions, why) in [
    (
      "[removes]\ndeleteBok = []",
      "no operation is named `deleteBok`; the closest are deleteBook, deleteTag, createBook",
    ),
    (
      "[removes]\ngetBook = ['book']",
      "it is not a mutation of the plan",
    ),
    (
      "[removes]\ndeleteBook = ['shelf']",
      "no object is named `shelf`",
    ),
    // A body or an answer may name a book that stays.
    (
      "[removes]\ncreateBook = ['book']",
      "its path has no id of `book`",
    ),
    (
      "[removes]\nrenameBook = []",
      "the plan found that it removes nothing",
    ),
    (
      "[writes]\ndeleteBook = []",
      "the plan found that it writes nothing",
    ),
    // It answers with a loan, and the one query that holds loans is left out of the plan: there
    // is no write to turn off.
    (
      "[writes]\nrenewLoan = []",
      "the plan found that it writes nothing",
    ),
    (
      "[writes]\nrenameBook = ['Book']",
      "only an empty list is known, which keeps its answer out of every query",
    ),
  ] {
    let (table, line) = conventions.split_once('\n').unwrap();
    let name = line.split(' ').next().unwrap();
    assert_eq!(
      try_shelf(conventions).unwrap_err(),
      format!("the conventions' `{table}` has `{name}`: {why}")
    );
  }
}
