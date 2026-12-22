//! What the fuzz tests feed the compiler: shaped descriptions, hostile names, damage and bytes.
//! A shaped description is built from a small vocabulary, so objects, links, path places and id
//! names arise and collide; its index choices shrink towards the first, plainest word.
use std::collections::BTreeSet;

use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;
use proptest::sample::{select, Index};
use serde_json::{json, Map, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
  /// Names from the vocabulary, in camel, kebab and snake case.
  Shaped,
  /// Shaped, with hostile names mixed in everywhere a name goes.
  Hostile,
  /// Shaped, every name in camel case: what the conventions property rewrites to snake case.
  Camel,
}

const OBJECTS: [&str; 7] = [
  "wallet",
  "portfolio",
  "mergedPortfolio",
  "company",
  "user",
  "book",
  "transaction",
];
const OTHERS: [&str; 4] = ["source", "target", "funding", "merged"];
const ACTIONS: [&str; 8] = [
  "deposit",
  "summary",
  "totalBalance",
  "checkOut",
  "search",
  "members",
  "settings",
  "killSwitch",
];
const PLAIN: [&str; 7] = [
  "name",
  "amount",
  "status",
  "items",
  "data",
  "createdAt",
  "total",
];
const KEYS: [&str; 4] = ["isbn", "isbns", "symbol", "tickers"];
const SCHEMAS: [&str; 8] = [
  "Wallet",
  "Portfolio",
  "Company",
  "Book",
  "Transaction",
  "Page",
  "Node",
  "Missing",
];
const VERBS: [&str; 6] = [
  "FindOne", "FindAll", "Create", "Update", "Remove", "Deposit",
];
/// Names a generated file must still write correctly, and pairs that differ only in a character
/// the name rule replaces.
pub const HOSTILE: [&str; 66] = [
  "",
  "a",
  "Z",
  "_",
  "$",
  "1",
  "2fa",
  "9lives",
  "Record",
  "Array",
  "Promise",
  "Error",
  "Object",
  "string",
  "null",
  "Query",
  "Mutation",
  "Post",
  "Api",
  "ObjectName",
  "default",
  "delete",
  "class",
  "constructor",
  "__proto__",
  "toString",
  "valueOf",
  "hasOwnProperty",
  "new",
  "void",
  "enum",
  "await",
  "type",
  "FormData",
  "Request",
  "Call",
  "createData",
  "Operations",
  "Plan",
  "it's",
  "say \"hi\"",
  "back\\slash",
  "*/",
  "/*",
  "${x}",
  "`tick`",
  "line\nbreak",
  "tab\there",
  "\u{2028}",
  ".",
  "a.b",
  "[]",
  "a[0]",
  "{}",
  "{",
  "}",
  "/",
  "a/b",
  "~1",
  "with space",
  "naïve",
  "na_ve",
  "名前",
  "😀",
  "x-y",
  "x_y",
];

fn capital(word: &str) -> String {
  let mut chars = word.chars();
  chars
    .next()
    .map(|first| first.to_uppercase().chain(chars).collect())
    .unwrap_or_default()
}

fn plural(object: &str) -> String {
  match object.strip_suffix('y') {
    Some(stem) => format!("{stem}ies"),
    None => format!("{object}s"),
  }
}

/// `mergedPortfolioIds` → `merged_portfolio_ids`, with `sep` between the words.
fn split_camel(word: &str, sep: char) -> String {
  let mut out = String::new();
  for c in word.chars() {
    if c.is_ascii_uppercase() {
      out.push(sep);
      out.push(c.to_ascii_lowercase());
    } else {
      out.push(c);
    }
  }
  out
}

pub fn snake(word: &str) -> String {
  split_camel(word, '_')
}

/// A path with every segment and parameter name in snake case: `/mergedPortfolios/{walletId}`.
pub fn snake_path(path: &str) -> String {
  let segments: Vec<String> = path
    .split('/')
    .map(
      |segment| match segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        Some(name) => format!("{{{}}}", snake(name)),
        None => snake(segment),
      },
    )
    .collect();
  segments.join("/")
}

/// Rewrites a description to snake case: path segments, parameter names and field names.
pub fn snake_doc(doc: &mut Value) {
  if let Some(paths) = doc.get_mut("paths").and_then(Value::as_object_mut) {
    let old = std::mem::take(paths);
    *paths = old
      .into_iter()
      .map(|(path, item)| (snake_path(&path), item))
      .collect();
  }
  snake_names(doc);
}

fn snake_names(value: &mut Value) {
  match value {
    Value::Object(map) => {
      if let Some(Value::Object(properties)) = map.get_mut("properties") {
        let old = std::mem::take(properties);
        *properties = old
          .into_iter()
          .map(|(name, schema)| (snake(&name), schema))
          .collect();
      }
      if let Some(Value::Array(required)) = map.get_mut("required") {
        for name in required.iter_mut() {
          if let Value::String(text) = name {
            *text = snake(text);
          }
        }
      }
      if map.get("in").is_some_and(Value::is_string) {
        if let Some(Value::String(name)) = map.get_mut("name") {
          *name = snake(name);
        }
      }
      map.values_mut().for_each(snake_names);
    }
    Value::Array(list) => list.iter_mut().for_each(snake_names),
    _ => {}
  }
}

/// `~` and `/` escaped for a JSON pointer.
pub fn pointer(name: &str) -> String {
  name.replace('~', "~0").replace('/', "~1")
}

fn words(list: &'static [&'static str]) -> BoxedStrategy<String> {
  select(list).prop_map(String::from).boxed()
}

pub fn hostile() -> BoxedStrategy<String> {
  prop_oneof![
    8 => words(&HOSTILE),
    1 => "\\PC{0,6}",
  ]
  .boxed()
}

/// A camel-case name, kept as it is, in snake case, or, for hostile input, swapped for a hostile one.
fn styled(camel: BoxedStrategy<String>, mode: Mode) -> BoxedStrategy<String> {
  match mode {
    Mode::Camel => camel,
    Mode::Shaped => prop_oneof![7 => camel.clone(), 1 => camel.prop_map(|n| snake(&n))].boxed(),
    Mode::Hostile => prop_oneof![
      4 => camel.clone(),
      1 => camel.prop_map(|n| snake(&n)),
      2 => hostile(),
    ]
    .boxed(),
  }
}

/// A field or parameter name: the bare id, `walletId`, `walletIds`, `sourceWalletId`, a key, or
/// a name that is no id.
fn name(mode: Mode) -> BoxedStrategy<String> {
  let object = || select(&OBJECTS[..]);
  let camel = prop_oneof![
    3 => Just("id".to_string()),
    4 => object().prop_map(|o| format!("{o}Id")),
    2 => object().prop_map(|o| format!("{o}Ids")),
    1 => (select(&OTHERS[..]), object()).prop_map(|(other, o)| format!("{other}{}Id", capital(o))),
    1 => (select(&OTHERS[..]), object()).prop_map(|(other, o)| format!("{other}{}Ids", capital(o))),
    1 => words(&KEYS),
    3 => words(&PLAIN),
  ];
  styled(camel.boxed(), mode)
}

/// A word after a record: `deposit`, `total-balance`.
fn action(mode: Mode) -> BoxedStrategy<String> {
  (select(&ACTIONS[..]), any::<bool>())
    .prop_map(move |(word, kebab)| {
      if kebab && mode != Mode::Camel {
        split_camel(word, '-')
      } else {
        word.to_string()
      }
    })
    .boxed()
}

/// A record's segment, `wallets`, with the parameter after it: `{id}`, `{walletId}` or any name,
/// now and then with more in the segment: `{id}.json`, `{fromId}-{toId}`.
fn resource(mode: Mode) -> BoxedStrategy<(String, String)> {
  let word = (select(&OBJECTS[..]), 0..4u8).prop_map(move |(object, form)| {
    let word = match (form, mode) {
      (0 | 1, _) => plural(object),
      (2, _) => object.to_string(),
      (_, Mode::Camel) => plural(object),
      _ => split_camel(&plural(object), '-'),
    };
    (object, word)
  });
  let word = word.boxed();
  let word = match mode {
    Mode::Shaped => {
      prop_oneof![6 => word.clone(), 1 => word.prop_map(|(o, w)| (o, snake(&w)))].boxed()
    }
    Mode::Camel => word,
    Mode::Hostile => prop_oneof![5 => word, 1 => hostile().prop_map(|w| ("x", w))].boxed(),
  };
  (
    word,
    0..8u8,
    name(mode),
    name(mode),
    select(&["json", "pdf"][..]),
  )
    .prop_map(|((object, word), form, a, b, extension)| {
      let param = match form {
        0..=2 => "{id}".to_string(),
        3 | 4 => format!("{{{object}Id}}"),
        5 => format!("{{{a}}}"),
        6 => format!("{{{a}}}.{extension}"),
        _ => format!("{{{a}}}-{{{b}}}"),
      };
      (word, param)
    })
    .boxed()
}

/// `/api/wallets/{id}/transactions/{transactionId}`: records, each with its parameter, and the
/// paths above it come with it in `description`.
fn path(mode: Mode) -> BoxedStrategy<String> {
  (
    option::weighted(0.25, Just("/api")),
    option::weighted(0.05, name(mode)),
    option::weighted(0.1, action(mode)),
    vec(resource(mode), 1..4),
  )
    .prop_map(|(prefix, first, top, steps)| {
      let mut path = prefix.unwrap_or_default().to_string();
      if let Some(first) = first {
        path.push_str(&format!("/{{{first}}}"));
      }
      if let Some(top) = top {
        path.push_str(&format!("/{top}"));
      }
      for (word, param) in steps {
        path.push_str(&format!("/{word}/{param}"));
      }
      path
    })
    .boxed()
}

fn reference(name: &str) -> Value {
  json!({ "$ref": format!("#/components/schemas/{}", pointer(name)) })
}

fn schema_name(mode: Mode) -> BoxedStrategy<String> {
  match mode {
    Mode::Hostile => prop_oneof![3 => words(&SCHEMAS), 1 => hostile()].boxed(),
    _ => words(&SCHEMAS),
  }
}

fn text(mode: Mode) -> BoxedStrategy<String> {
  let shaped = select(&["active", "closed", "a b", ""][..]).prop_map(String::from);
  match mode {
    Mode::Hostile => prop_oneof![shaped, hostile()].boxed(),
    _ => shaped.boxed(),
  }
}

/// A value of an `enum` or a `const`: every literal type, and now and then a list or an object.
fn literal(mode: Mode) -> BoxedStrategy<Value> {
  prop_oneof![
    3 => text(mode).prop_map(Value::from),
    2 => any::<i64>().prop_map(Value::from),
    1 => select(&[1.5, -0.0, 1e300, -2.5e-8][..]).prop_map(Value::from),
    1 => any::<bool>().prop_map(Value::from),
    1 => Just(Value::Null),
    1 => Just(json!([1, "a"])),
    1 => Just(json!({ "a": 1 })),
  ]
  .boxed()
}

fn leaf(mode: Mode) -> BoxedStrategy<Value> {
  prop_oneof![
    4 => Just(json!({ "type": "string" })),
    1 => Just(json!({ "type": "string", "format": "date-time" })),
    2 => Just(json!({ "type": "integer" })),
    1 => Just(json!({ "type": "number" })),
    1 => Just(json!({ "type": "boolean" })),
    4 => schema_name(mode).prop_map(|n| reference(&n)),
    1 => vec(literal(mode), 0..4).prop_map(|values| json!({ "enum": values })),
    1 => literal(mode).prop_map(|value| json!({ "const": value })),
    1 => Just(json!({})),
    1 => Just(json!({ "type": ["string", "null"] })),
    1 => Just(json!({ "type": "null" })),
  ]
  .boxed()
}

/// An object: properties, some required, and every form of `additionalProperties`.
fn object(
  fields: BoxedStrategy<(String, Value, bool)>,
  inner: BoxedStrategy<Value>,
  least: usize,
) -> BoxedStrategy<Value> {
  (
    vec(fields, least..5),
    0..7u8,
    inner,
    any::<bool>(),
    any::<bool>(),
  )
    .prop_map(|(fields, extra, rest, typed, nullable)| {
      let mut map = Map::new();
      if typed {
        map.insert("type".into(), json!("object"));
      }
      let mut properties = Map::new();
      let mut required = Vec::new();
      for (name, schema, needed) in fields {
        if needed {
          required.push(Value::from(name.clone()));
        }
        properties.insert(name, schema);
      }
      if !properties.is_empty() || extra == 6 {
        map.insert("properties".into(), Value::Object(properties));
      }
      if !required.is_empty() {
        map.insert("required".into(), Value::Array(required));
      }
      let rest = match extra {
        1 => Some(json!(true)),
        2 => Some(json!(false)),
        3 => Some(json!({})),
        4 => Some(rest),
        _ => None,
      };
      if let Some(rest) = rest {
        map.insert("additionalProperties".into(), rest);
      }
      if nullable {
        map.insert("nullable".into(), json!(true));
      }
      Value::Object(map)
    })
    .boxed()
}

pub fn schema(mode: Mode) -> BoxedStrategy<Value> {
  leaf(mode)
    .prop_recursive(4, 24, 4, move |inner| {
      let field = (name(mode), inner.clone(), any::<bool>()).boxed();
      prop_oneof![
        4 => object(field, inner.clone(), 0),
        2 => inner.clone().prop_map(|items| json!({ "type": "array", "items": items })),
        1 => inner.clone().prop_map(|items| json!({ "items": items })),
        2 => (select(&["allOf", "anyOf", "oneOf"][..]), vec(inner.clone(), 1..4))
          .prop_map(|(key, parts)| json!({ key: parts })),
        1 => inner.clone().prop_map(|mut schema| {
          if let Some(map) = schema.as_object_mut() {
            map.insert("nullable".into(), json!(true));
          }
          schema
        }),
        1 => inner.prop_map(|items| json!({ "type": ["array", "null"], "items": items })),
      ]
    })
    .boxed()
}

/// A record: an object with its own `id` and fields that are mostly ids.
fn record(mode: Mode) -> BoxedStrategy<Value> {
  let belongs_to = select(&OBJECTS[..]).prop_map(|object| format!("{object}Id"));
  let named = prop_oneof![2 => styled(belongs_to.boxed(), mode), 3 => name(mode)];
  let field = (named, schema(mode), any::<bool>()).boxed();
  object(field, schema(mode), 1)
    .prop_map(|mut record| {
      if let Some(map) = record.as_object_mut() {
        map.insert("type".into(), json!("object"));
        let properties = map.entry("properties").or_insert_with(|| json!({}));
        if let Some(properties) = properties.as_object_mut() {
          properties.insert("id".into(), json!({ "type": "string" }));
        }
      }
      record
    })
    .boxed()
}

/// What a GET responds with: mostly a record or a list of records, so records are found.
fn query_response(mode: Mode) -> BoxedStrategy<Value> {
  prop_oneof![
    5 => schema_name(mode).prop_map(|n| reference(&n)),
    5 => schema_name(mode).prop_map(|n| json!({ "type": "array", "items": reference(&n) })),
    1 => schema_name(mode).prop_map(|n| json!({
      "type": "object",
      "properties": { "items": { "type": "array", "items": reference(&n) }, "total": { "type": "integer" } },
    })),
    2 => schema(mode),
  ]
  .boxed()
}

fn json_content(schema: Value) -> Value {
  json!({ "application/json": { "schema": schema } })
}

fn responses(schema: BoxedStrategy<Value>) -> BoxedStrategy<Value> {
  (schema, 0..10u8)
    .prop_map(|(schema, shape)| match shape {
      0..=2 => json!({ "200": { "description": "", "content": json_content(schema) } }),
      3 => json!({ "201": { "description": "", "content": json_content(schema) } }),
      4 => json!({ "204": { "description": "done" } }),
      5 => json!({ "2XX": { "description": "", "content": json_content(schema) } }),
      6 => json!({
        "202": { "description": "", "content": { "text/plain": { "schema": { "type": "string" } } } },
        "201": { "description": "", "content": json_content(schema) },
      }),
      7 => json!({ "200": { "$ref": "#/components/responses/Response" } }),
      8 => json!({ "200": { "description": "", "content": { "application/json": {} } } }),
      _ => json!({ "default": { "description": "", "content": json_content(schema) }, "404": { "description": "" } }),
    })
    .boxed()
}

fn body(mode: Mode) -> BoxedStrategy<Option<Value>> {
  option::weighted(
    0.6,
    (schema(mode), 0..6u8, any::<bool>()).prop_map(|(schema, shape, required)| match shape {
      0..=2 => json!({ "required": required, "content": json_content(schema) }),
      3 => json!({ "content": { "multipart/form-data": { "schema": schema } } }),
      4 => json!({ "content": { "text/plain": { "schema": { "type": "string" } } } }),
      _ => json!({ "$ref": "#/components/requestBodies/Body" }),
    }),
  )
  .boxed()
}

fn query(mode: Mode) -> BoxedStrategy<Value> {
  let named = prop_oneof![8 => name(mode), 1 => Just("body".to_string())];
  (named, 0..6u8, any::<bool>())
    .prop_map(|(name, shape, required)| match shape {
      0..=2 => json!({ "name": name, "in": "query", "required": required, "schema": { "type": "string" } }),
      3 => json!({ "name": name, "in": "query", "schema": { "type": "array", "items": { "type": "string" } } }),
      4 => json!({ "$ref": "#/components/parameters/Page" }),
      _ => json!({ "name": name, "in": "header", "schema": { "type": "string" } }),
    })
    .boxed()
}

/// The `{name}` parts of a path, the way the run time fills them in: `/\{([^/{}]*)\}/g`.
pub fn templated(path: &str) -> BTreeSet<String> {
  let mut names = BTreeSet::new();
  for (at, _) in path.match_indices('{') {
    let after = &path[at + 1..];
    let end = after.find(['/', '{', '}']);
    if let Some(end) = end.filter(|end| after[*end..].starts_with('}')) {
      names.insert(after[..end].to_string());
    }
  }
  names
}

/// One operation before its path: which path of the description's own, an action after it, the
/// method, the `operationId`, query parameters, a body, the responses and how path parameters
/// are declared.
type Operation = (
  Index,
  Option<String>,
  &'static str,
  Option<String>,
  Vec<Value>,
  Option<Value>,
  (Value, Value),
  u8,
);

fn operation(mode: Mode) -> BoxedStrategy<Operation> {
  let verb =
    (select(&OBJECTS[..]), select(&VERBS[..])).prop_map(|(t, v)| format!("{}{v}", plural(t)));
  let id = match mode {
    Mode::Hostile => {
      prop_oneof![1 => Just(None), 4 => verb.prop_map(Some), 2 => hostile().prop_map(Some)].boxed()
    }
    _ => prop_oneof![1 => Just(None), 4 => verb.prop_map(Some)].boxed(),
  };
  let method = select(
    &[
      "get", "get", "get", "get", "post", "post", "put", "patch", "delete",
    ][..],
  );
  let method = match mode {
    Mode::Hostile => prop_oneof![9 => method, 1 => select(&["head", "GET", "trace"][..])].boxed(),
    _ => method.boxed(),
  };
  (
    any::<Index>(),
    option::weighted(0.3, action(mode)),
    method,
    id,
    vec(query(mode), 0..3),
    body(mode),
    (responses(query_response(mode)), responses(schema(mode))),
    0..5u8,
  )
    .boxed()
}

/// The path item with the operation at its path from `paths`.
fn place(paths: &[String], op: Operation, mode: Mode, items: &mut Map<String, Value>) {
  let (at, action, method, id, mut parameters, body, (record, other), style) = op;
  // A GET responds with a record, so records are found; a mutation responds with anything.
  let responses = if method == "get" { record } else { other };
  let mut path = paths[at.index(paths.len())].clone();
  if let Some(action) = action {
    path = format!("{path}/{action}");
  }
  let declared: Vec<Value> = templated(&path)
    .into_iter()
    .map(|name| match style {
      1 => json!({ "name": name, "in": "path", "required": true, "schema": { "type": "integer" } }),
      4 if name == "id" => json!({ "$ref": "#/components/parameters/Id" }),
      _ => json!({ "name": name, "in": "path", "required": true, "schema": { "type": "string" } }),
    })
    .collect();
  let item = items.entry(path).or_insert_with(|| json!({}));
  match style {
    2 => {}
    3 => item["parameters"] = Value::Array(declared),
    _ => parameters.extend(declared),
  }
  let mut op = Map::new();
  if let Some(id) = id {
    op.insert("operationId".into(), Value::from(id));
  }
  if !parameters.is_empty() {
    op.insert("parameters".into(), Value::Array(parameters));
  }
  // A GET with a body is allowed, and rare.
  if let Some(body) = body.filter(|_| method != "get" || mode == Mode::Hostile) {
    op.insert("requestBody".into(), body);
  }
  op.insert("responses".into(), responses);
  item[method] = Value::Object(op);
}

/// A whole description: a few paths that operations share, and the components they use.
pub fn description(mode: Mode) -> BoxedStrategy<Value> {
  let component = prop_oneof![3 => record(mode), 1 => schema(mode)].boxed();
  let more = match mode {
    Mode::Hostile => vec((hostile(), component.clone()), 0..3).boxed(),
    _ => Just(Vec::new()).boxed(),
  };
  (
    select(&["3.0.3", "3.1.0"][..]),
    vec(path(mode), 1..5),
    vec(operation(mode), 1..14),
    vec(option::weighted(0.75, component), SCHEMAS.len() - 1),
    more,
  )
    .prop_map(move |(version, paths, ops, components, more)| {
      // Every path with each shorter path above it: `/wallets/{id}/books`, `/wallets/{id}`, `/wallets`.
      let mut all: Vec<String> = Vec::new();
      for path in paths {
        let mut above = String::new();
        for segment in path.split('/').filter(|s| !s.is_empty()) {
          above = format!("{above}/{segment}");
          if !all.contains(&above) {
            all.push(above.clone());
          }
        }
      }
      let paths = if all.is_empty() { vec!["/".to_string()] } else { all };
      let mut items = Map::new();
      for op in ops {
        place(&paths, op, mode, &mut items);
      }
      let named = SCHEMAS.iter().zip(components);
      let named = named.filter_map(|(name, schema)| Some((name.to_string(), schema?)));
      let schemas: Map<String, Value> = named.chain(more).collect();
      json!({
        "openapi": version,
        "info": { "title": "fuzz", "version": "1" },
        "paths": items,
        "components": {
          "schemas": schemas,
          "parameters": {
            "Page": { "name": "page", "in": "query", "schema": { "type": "integer" } },
            "Id": { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } },
          },
          "requestBodies": { "Body": { "required": true, "content": json_content(reference("Wallet")) } },
          "responses": { "Response": { "description": "", "content": json_content(reference("Wallet")) } },
        },
      })
    })
    .boxed()
}

/// A conventions file: every key, with values that match the descriptions and values that do not.
pub fn conventions(mode: Mode) -> BoxedStrategy<toml::Table> {
  let ids = match mode {
    Mode::Camel => Just(("Id", "Ids")).boxed(),
    _ => select(
      &[
        ("Id", "Ids"),
        ("Id", "Ids"),
        ("Id", "Ids"),
        ("Id", "Ids"),
        ("Id", "Ids"),
        ("Id", "Ids"),
        ("_id", "_ids"),
        ("ID", "IDs"),
        ("Id", "s"),
        ("Key", "Keys"),
      ][..],
    )
    .boxed(),
  };
  let keys = match mode {
    Mode::Hostile => vec(
      select(&["isbn", "symbol", "wallet", "", "a.b", "a/b"][..]),
      0..3,
    )
    .boxed(),
    _ => vec(select(&["isbn", "symbol", "wallet"][..]), 0..3).boxed(),
  };
  let package = match mode {
    Mode::Hostile => prop_oneof![words(&["data", "@x/data"]), hostile()].boxed(),
    _ => words(&["data", "@x/data"]),
  };
  (
    package,
    select(&["", "", "", "/api", "/api/", "/", "/v2"][..]),
    ids,
    keys,
    select(vec![
      vec!["user"],
      vec![],
      vec!["user", "company"],
      vec!["wallet"],
    ]),
  )
    .prop_map(|(package, strip, (one, many), keys, tenant)| {
      let mut table = toml::Table::new();
      table.insert("package".into(), package.into());
      table.insert("strip".into(), strip.into());
      table.insert(
        "ids".into(),
        toml::Value::Array(vec![one.into(), many.into()]),
      );
      let keys = keys.into_iter().map(toml::Value::from).collect();
      table.insert("keys".into(), toml::Value::Array(keys));
      let tenant = tenant.into_iter().map(toml::Value::from).collect();
      table.insert("tenant".into(), toml::Value::Array(tenant));
      table
    })
    .boxed()
}

/// A shaped description with its conventions; now and then all in snake case, with `_id` endings.
pub fn shaped(mode: Mode) -> BoxedStrategy<(Value, toml::Table)> {
  (
    description(mode),
    conventions(mode),
    option::weighted(0.25, Just(())),
  )
    .prop_map(move |(mut doc, mut table, snake)| {
      if snake.is_some() && mode != Mode::Camel {
        snake_doc(&mut doc);
        table.insert(
          "ids".into(),
          toml::Value::Array(vec!["_id".into(), "_ids".into()]),
        );
      }
      (doc, table)
    })
    .boxed()
}

/// One random change to a description.
#[derive(Clone, Debug)]
pub enum Edit {
  Delete(Index),
  Replace(Index, Junk),
  Swap(Index, Index),
  /// A path again under a new name.
  Duplicate(Index),
  /// A `$ref` somewhere wrong: a fixed target, or any node of the description.
  Ref(Index, Index),
}

#[derive(Clone, Debug)]
pub enum Junk {
  Null,
  Number,
  Text,
  Object,
  List,
  /// A nest of this kind and depth.
  Deep(u8, usize),
}

impl Junk {
  fn value(&self) -> Value {
    match self {
      Junk::Null => Value::Null,
      Junk::Number => json!(-1.5),
      Junk::Text => json!("x"),
      Junk::Object => json!({}),
      Junk::List => json!([]),
      Junk::Deep(kind, depth) => (0..*depth).fold(json!(null), |inner, _| match kind {
        0 => json!({ "a": inner }),
        1 => json!([inner]),
        2 => json!({ "items": inner }),
        3 => json!({ "properties": { "a": inner } }),
        _ => json!({ "allOf": [inner] }),
      }),
    }
  }
}

pub fn edits() -> BoxedStrategy<Vec<Edit>> {
  let junk = prop_oneof![
    Just(Junk::Null),
    Just(Junk::Number),
    Just(Junk::Text),
    Just(Junk::Object),
    Just(Junk::List),
    (0..5u8, 1..100usize).prop_map(|(kind, depth)| Junk::Deep(kind, depth)),
  ];
  let edit = prop_oneof![
    2 => any::<Index>().prop_map(Edit::Delete),
    3 => (any::<Index>(), junk).prop_map(|(at, junk)| Edit::Replace(at, junk)),
    1 => (any::<Index>(), any::<Index>()).prop_map(|(a, b)| Edit::Swap(a, b)),
    1 => any::<Index>().prop_map(Edit::Duplicate),
    2 => (any::<Index>(), any::<Index>()).prop_map(|(at, to)| Edit::Ref(at, to)),
  ];
  vec(edit, 1..=5).boxed()
}

/// Every node of a document by its JSON pointer, the root first.
fn pointers(value: &Value, at: String, out: &mut Vec<String>) {
  match value {
    Value::Object(map) => {
      for (key, inner) in map {
        pointers(inner, format!("{at}/{}", pointer(key)), out);
      }
    }
    Value::Array(list) => {
      for (n, inner) in list.iter().enumerate() {
        pointers(inner, format!("{at}/{n}"), out);
      }
    }
    _ => {}
  }
  out.push(at);
}

fn parent(at: &str) -> (&str, String) {
  let (parent, key) = at.rsplit_once('/').unwrap_or(("", at));
  (parent, key.replace("~1", "/").replace("~0", "~"))
}

pub fn damage(doc: &mut Value, edits: &[Edit]) {
  for edit in edits {
    let mut all = Vec::new();
    pointers(doc, String::new(), &mut all);
    all.reverse();
    let pick = |index: &Index| all[index.index(all.len())].clone();
    match edit {
      Edit::Delete(at) => {
        let at = pick(at);
        let (above, key) = parent(&at);
        match doc.pointer_mut(above) {
          Some(Value::Object(map)) if !at.is_empty() => {
            map.shift_remove(&key);
          }
          Some(Value::Array(list)) => {
            if let Ok(n) = key.parse::<usize>() {
              if n < list.len() {
                list.remove(n);
              }
            }
          }
          _ => {}
        }
      }
      Edit::Replace(at, junk) => {
        if let Some(node) = doc.pointer_mut(&pick(at)) {
          *node = junk.value();
        }
      }
      Edit::Swap(a, b) => {
        let (a, b) = (pick(a), pick(b));
        let inside = |x: &str, y: &str| x == y || x.starts_with(&format!("{y}/"));
        if inside(&a, &b) || inside(&b, &a) {
          continue;
        }
        let (va, vb) = (doc.pointer(&a).cloned(), doc.pointer(&b).cloned());
        if let (Some(va), Some(vb)) = (va, vb) {
          if let Some(node) = doc.pointer_mut(&a) {
            *node = vb;
          }
          if let Some(node) = doc.pointer_mut(&b) {
            *node = va;
          }
        }
      }
      Edit::Duplicate(at) => {
        if let Some(paths) = doc.get_mut("paths").and_then(Value::as_object_mut) {
          let picked = (!paths.is_empty()).then(|| at.index(paths.len()));
          let copy = picked.and_then(|n| paths.iter().nth(n));
          if let Some((path, item)) = copy.map(|(p, i)| (format!("{p}/copy"), i.clone())) {
            paths.insert(path, item);
          }
        }
      }
      Edit::Ref(at, to) => {
        let at = pick(at);
        let targets = [
          "#/components/schemas/Missing".to_string(),
          format!("#{at}"),
          format!("#{}", parent(&at).0),
          "#".into(),
          "#/paths".into(),
          String::new(),
          "other.json#/components/schemas/Wallet".into(),
          "#/components/schemas".into(),
          "#/components/schemas/Wallet".into(),
          "#/components/schemas/Wallet/properties/id".into(),
          "#/components/schemas/~2".into(),
          format!("#{}", pick(to)),
        ];
        let target = targets[to.index(targets.len())].clone();
        match doc.pointer_mut(&at) {
          Some(Value::Object(map)) => {
            map.insert("$ref".into(), Value::from(target));
          }
          Some(node) => *node = json!({ "$ref": target }),
          None => {}
        }
      }
    }
  }
}

/// Keys that steer random JSON into the parts of a description the compiler reads.
const KEYWORDS: [&str; 30] = [
  "openapi",
  "paths",
  "components",
  "schemas",
  "$ref",
  "properties",
  "items",
  "allOf",
  "anyOf",
  "oneOf",
  "parameters",
  "responses",
  "content",
  "application/json",
  "schema",
  "get",
  "post",
  "delete",
  "requestBody",
  "in",
  "name",
  "type",
  "required",
  "200",
  "/as/{id}",
  "/as/{id}/bs",
  "id",
  "aId",
  "additionalProperties",
  "enum",
];

/// Valid JSON that is not OpenAPI: any value, or one that claims to be with random paths and
/// schemas.
pub fn json_text() -> BoxedStrategy<String> {
  let leaf = prop_oneof![
    Just(Value::Null),
    any::<bool>().prop_map(Value::from),
    any::<i32>().prop_map(Value::from),
    select(
      &[
        "3.0.0",
        "#/components/schemas/A",
        "#/paths",
        "path",
        "query",
        "array",
        "object",
        "string",
        ""
      ][..]
    )
    .prop_map(Value::from),
  ];
  let value = leaf.prop_recursive(6, 48, 5, |inner| {
    prop_oneof![
      vec(inner.clone(), 0..4).prop_map(Value::Array),
      vec(
        (prop_oneof![9 => words(&KEYWORDS), 1 => "\\PC{0,4}"], inner),
        0..5
      )
      .prop_map(|fields| Value::Object(fields.into_iter().collect())),
    ]
  });
  let named = |names: &'static [&'static str], value: BoxedStrategy<Value>| {
    vec((words(names), value), 0..4).prop_map(|fields| Value::Object(fields.into_iter().collect()))
  };
  let value = value.boxed();
  let item = named(
    &["get", "post", "put", "delete", "parameters", "$ref"],
    value.clone(),
  )
  .boxed();
  prop_oneof![
    1 => value.clone().prop_map(|value| value.to_string()),
    3 => (
      named(&["/as", "/as/{id}", "/as/{id}/bs", "/{id}", "/as/{aId}/bs/{id}"], item),
      named(&["A", "B", "aId"], value),
      select(&["3.0.0", "3.1.0", "3"][..]),
    )
      .prop_map(|(paths, schemas, version)| {
        json!({ "openapi": version, "paths": paths, "components": { "schemas": schemas } }).to_string()
      }),
  ]
  .boxed()
}

/// Any text, and text made of JSON's own characters.
pub fn bytes() -> BoxedStrategy<String> {
  prop_oneof![any::<String>(), "[\\[\\]{}\":,0-9a-z. ]{0,40}"].boxed()
}
