//! OpenAPI 3: the only code that reads the description. JSON Schema becomes model types here, once.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::{Input, Read};
use crate::model::{
  camel, identifier, loops, param, templated, Field, Http, Kind, Method, Model, Named, Naming,
  Operation, Part, Type,
};
use crate::Conventions;

pub(crate) struct OpenApi;

impl Input for OpenApi {
  fn name(&self) -> &'static str {
    "openapi"
  }

  fn detects(&self, text: &str) -> bool {
    serde_json::from_str::<Value>(text)
      .is_ok_and(|spec| spec.get("openapi").is_some() || spec.get("swagger").is_some())
  }

  fn read(&self, text: &str, conventions: Option<&Conventions>) -> Result<Read, String> {
    let spec: Value = serde_json::from_str(text).map_err(|error| format!("not JSON: {error}"))?;
    let version = spec
      .get("openapi")
      .and_then(Value::as_str)
      .unwrap_or_default();
    if !version.starts_with("3.") {
      return Err(match spec.get("swagger").and_then(Value::as_str) {
        Some(version) => format!("Swagger {version}, not OpenAPI 3"),
        None => "not OpenAPI 3: no `openapi: 3.x` field".into(),
      });
    }
    let conventions = conventions.cloned().unwrap_or_default();
    let empty = Map::new();
    let schemas = spec
      .pointer("/components/schemas")
      .and_then(Value::as_object)
      .unwrap_or(&empty);
    let mut reader = Reader {
      schemas,
      cut: BTreeSet::new(),
      unknown: None,
    };
    // A first reading, without warnings, finds the loops; the second makes them unknown.
    let first: Vec<Named> = schemas
      .iter()
      .map(|(name, schema)| Named {
        name: name.clone(),
        ty: reader.ty(schema, name, true),
      })
      .collect();
    let loops = loops(&first);
    reader.unknown = Some(Vec::new());
    let mut types = Vec::new();
    for (name, schema) in schemas {
      reader.cut = loops.get(name).cloned().unwrap_or_default();
      let ty = reader.ty(schema, name, true);
      types.push(Named {
        name: name.clone(),
        ty,
      });
    }
    reader.cut.clear();
    let (operations, clashes) = operations(&spec, &conventions.strip, &mut reader);
    let unknown = reader.unknown.unwrap_or_default();
    let warnings = crate::warnings([
      ("bad-ref", bad_refs(&spec).into_iter().collect()),
      ("name-clash", clashes),
      ("unknown-type", unknown),
    ]);
    let Conventions {
      package,
      ids,
      keys,
      tenant,
      ..
    } = conventions;
    Ok(Read {
      model: Model {
        snowmelt: 1,
        name: package,
        naming: Naming { ids, keys, tenant },
        types,
        operations,
        warnings,
      },
      kind: format!("OpenAPI {version}"),
    })
  }
}

/// Turns JSON Schema into model types the way the description means them.
struct Reader<'s> {
  schemas: &'s Map<String, Value>,
  /// The references that close a loop of named types, for the type being read.
  cut: BTreeSet<String>,
  /// One `unknown-type` line for each part the description does not say, or `None` while the
  /// lines would belong to no target.
  unknown: Option<Vec<String>>,
}

impl Reader<'_> {
  fn unknown(&mut self, at: &str, why: &str) -> Type {
    if let Some(lines) = &mut self.unknown {
      lines.push(format!("{at}: {why}"));
    }
    Type::Unknown
  }

  /// `eager` is true outside any object or list of a named type, where a reference that leads
  /// back to the type has no meaning.
  fn ty(&mut self, schema: &Value, at: &str, eager: bool) -> Type {
    let Some(map) = schema.as_object() else {
      let why = if schema.is_null() {
        "no schema"
      } else {
        "not a schema"
      };
      return self.unknown(at, why);
    };
    let nullable = map.get("nullable") == Some(&Value::Bool(true));
    if let Some(reference) = map.get("$ref") {
      let named = self.reference(reference, at, eager);
      return if nullable {
        Type::Nullable(Box::new(named))
      } else {
        named
      };
    }
    let types: Vec<&Value> = match map.get("type") {
      Some(Value::Array(list)) => list.iter().collect(),
      Some(one) => vec![one],
      None => Vec::new(),
    };
    let null = types.iter().any(|kind| kind.as_str() == Some("null"));
    let mut values = if let Some(value) = map.get("const") {
      vec![self.literal(value, at)]
    } else if let Some(values) = map.get("enum").and_then(Value::as_array) {
      values.iter().map(|value| self.literal(value, at)).collect()
    } else {
      let mut parts = Vec::new();
      let own: Vec<Type> = types
        .iter()
        .filter(|kind| kind.as_str() != Some("null"))
        .map(|kind| self.of_type(map, kind, at))
        .collect();
      if !own.is_empty() {
        parts.push(one_or(own, Type::Union));
      } else if types.is_empty() && has(map, &["properties", "additionalProperties"]) {
        parts.push(self.object(map, at));
      } else if types.is_empty() && map.contains_key("items") {
        parts.push(self.array(map, at));
      }
      for (key, all) in [("allOf", true), ("anyOf", false), ("oneOf", false)] {
        let list = map.get(key).and_then(Value::as_array);
        let members: Vec<Type> = list
          .into_iter()
          .flatten()
          .enumerate()
          .map(|(n, part)| self.ty(part, &format!("{at}/{key}/{n}"), eager))
          .collect();
        if !members.is_empty() {
          parts.push(if all {
            Type::All(members)
          } else {
            Type::Union(members)
          });
        }
      }
      if parts.is_empty() {
        return if null {
          Type::Null
        } else {
          self.unknown(at, "no type")
        };
      }
      let body = one_or(parts, Type::All);
      return if nullable || null {
        Type::Nullable(Box::new(body))
      } else {
        body
      };
    };
    if nullable || null {
      values.push(Type::Null);
    }
    one_or(values, Type::Union)
  }

  fn of_type(&mut self, map: &Map<String, Value>, kind: &Value, at: &str) -> Type {
    match kind.as_str() {
      Some("string") => Type::String,
      Some("number") => Type::Number,
      Some("integer") => Type::Integer,
      Some("boolean") => Type::Boolean,
      Some("object") => self.object(map, at),
      Some("array") => self.array(map, at),
      _ => self.unknown(at, &format!("type {kind}")),
    }
  }

  fn object(&mut self, map: &Map<String, Value>, at: &str) -> Type {
    let properties = map
      .get("properties")
      .and_then(Value::as_object)
      .filter(|properties| !properties.is_empty());
    let required: BTreeSet<&str> = map
      .get("required")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(Value::as_str)
      .collect();
    let mut fields = Vec::new();
    for (name, schema) in properties.into_iter().flatten() {
      let ty = self.ty(schema, &format!("{at}/properties/{}", escape(name)), false);
      fields.push(Field {
        name: name.clone(),
        ty,
        required: required.contains(name.as_str()),
      });
    }
    // With properties, any other key holds anything: a narrower type would clash with theirs.
    let rest = match map.get("additionalProperties") {
      Some(Value::Bool(false)) => properties.is_none().then(|| Type::Union(Vec::new())),
      None if properties.is_some() => None,
      Some(extra) if properties.is_none() && !is_any(extra) => {
        Some(self.ty(extra, &format!("{at}/additionalProperties"), false))
      }
      _ => Some(Type::Any),
    };
    if map.get("properties").is_some_and(Value::is_object) {
      Type::Object {
        fields,
        rest: rest.map(Box::new),
      }
    } else {
      Type::Map(Box::new(rest.unwrap_or(Type::Any)))
    }
  }

  fn array(&mut self, map: &Map<String, Value>, at: &str) -> Type {
    let item = match map.get("items") {
      Some(items) => self.ty(items, &format!("{at}/items"), false),
      None => Type::Any,
    };
    Type::List(Box::new(item))
  }

  /// A named type. Any other `$ref` is unknown.
  fn reference(&mut self, reference: &Value, at: &str, eager: bool) -> Type {
    let wanted = reference
      .as_str()
      .and_then(|text| text.strip_prefix("#/components/schemas/"))
      .filter(|rest| !rest.contains('/'))
      .map(|rest| rest.replace("~1", "/").replace("~0", "~"));
    match wanted.filter(|name| self.schemas.contains_key(name)) {
      Some(name) if eager && self.cut.contains(&name) => self.unknown(at, "a loop of type aliases"),
      Some(name) => Type::Ref(name),
      None => self.unknown(at, &format!("$ref {reference}")),
    }
  }

  fn literal(&mut self, value: &Value, at: &str) -> Type {
    match value {
      Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null => {
        Type::Literal(value.clone())
      }
      _ => self.unknown(at, "a list or an object as a value"),
    }
  }
}

/// One type as it is, several as a union or an intersection.
fn one_or(mut types: Vec<Type>, many: fn(Vec<Type>) -> Type) -> Type {
  if types.len() == 1 {
    if let Some(one) = types.pop() {
      return one;
    }
  }
  many(types)
}

fn has(map: &Map<String, Value>, keys: &[&str]) -> bool {
  keys.iter().any(|key| map.contains_key(*key))
}

/// `true` or `{}`: any value.
fn is_any(schema: &Value) -> bool {
  *schema == Value::Bool(true) || schema.as_object().is_some_and(Map::is_empty)
}

/// A name inside a JSON pointer.
fn escape(name: &str) -> String {
  name.replace('~', "~0").replace('/', "~1")
}

const METHODS: [(&str, Method); 5] = [
  ("get", Method::Get),
  ("put", Method::Put),
  ("post", Method::Post),
  ("delete", Method::Delete),
  ("patch", Method::Patch),
];
static NULL: Value = Value::Null;

/// What a local `$ref` points at, or `None` when it leads nowhere.
fn target<'a>(spec: &'a Value, reference: &str) -> Option<&'a Value> {
  spec.pointer(reference.strip_prefix('#')?)
}

/// Follows `$ref` to a value that is not one. A dead end or a loop is `null`.
fn resolve<'a>(spec: &'a Value, mut value: &'a Value) -> &'a Value {
  for _ in 0..64 {
    match value.get("$ref").and_then(Value::as_str) {
      None => return value,
      Some(reference) => value = target(spec, reference).unwrap_or(&NULL),
    }
  }
  &NULL
}

/// Every `$ref` in the document that leads nowhere.
fn bad_refs(spec: &Value) -> BTreeSet<String> {
  let mut bad = BTreeSet::new();
  let mut stack = vec![spec];
  while let Some(value) = stack.pop() {
    match value {
      Value::Object(map) => {
        if let Some(Value::String(reference)) = map.get("$ref") {
          if target(spec, reference).is_none() {
            bad.insert(reference.clone());
          }
        }
        stack.extend(map.values());
      }
      Value::Array(list) => stack.extend(list),
      _ => {}
    }
  }
  bad
}

/// The schema of the first media type.
fn content(holder: &Value) -> Option<&Value> {
  let schema = holder
    .get("content")?
    .as_object()?
    .values()
    .next()?
    .get("schema")?;
  (!schema.is_null()).then_some(schema)
}

/// The `application/json` schema of a request body or a response.
fn json_schema(holder: &Value) -> Option<&Value> {
  let schema = holder
    .get("content")?
    .get("application/json")?
    .get("schema")?;
  (!schema.is_null()).then_some(schema)
}

fn has_content(holder: &Value) -> bool {
  holder
    .get("content")
    .and_then(Value::as_object)
    .is_some_and(|content| !content.is_empty())
}

/// A parameter as declared: the first of each name, as the flat input holds a name once.
struct Param<'s> {
  name: String,
  required: bool,
  schema: &'s Value,
}

fn unique(params: Vec<Param>) -> Vec<Param> {
  let mut seen = BTreeSet::new();
  params
    .into_iter()
    .filter(|param| seen.insert(param.name.clone()))
    .collect()
}

/// Every operation in file order, and a line for each name that clashed.
fn operations(spec: &Value, strip: &str, reader: &mut Reader) -> (Vec<Operation>, Vec<String>) {
  let mut out: Vec<Operation> = Vec::new();
  let mut clashes = Vec::new();
  let mut used = BTreeSet::new();
  let Some(paths) = spec.get("paths").and_then(Value::as_object) else {
    return (out, clashes);
  };
  for (path, item) in paths {
    let item = resolve(spec, item);
    let Some(methods) = item.as_object() else {
      continue;
    };
    let shared = params(spec, item.get("parameters"));
    for (method, op) in methods {
      let Some(&(_, method_kind)) = METHODS.iter().find(|(name, _)| name == method) else {
        continue;
      };
      let prefix = Http::prefix(path, strip);
      let rest = path.strip_prefix(&prefix).unwrap_or(path);
      let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
      let mut declared = params(spec, op.get("parameters"));
      for one in &shared {
        if !declared
          .iter()
          .any(|mine| mine.get("name") == one.get("name") && mine.get("in") == one.get("in"))
        {
          declared.push(one);
        }
      }
      let find = |name: &str, place: &str| {
        declared.iter().find(|p| {
          p.get("name").and_then(Value::as_str) == Some(name)
            && p.get("in").and_then(Value::as_str) == Some(place)
        })
      };
      let path_params = unique(
        templated(path)
          .into_iter()
          .map(|name| Param {
            name: name.to_string(),
            required: true,
            schema: find(name, "path")
              .and_then(|p| p.get("schema"))
              .unwrap_or(&NULL),
          })
          .collect(),
      );
      let query_params = unique(
        declared
          .iter()
          .filter(|p| p.get("in").and_then(Value::as_str) == Some("query"))
          .filter_map(|p| {
            Some(Param {
              name: p.get("name")?.as_str()?.to_string(),
              required: p.get("required").and_then(Value::as_bool).unwrap_or(false),
              schema: p.get("schema").unwrap_or(&NULL),
            })
          })
          .collect(),
      );
      let request = op.get("requestBody").map(|body| resolve(spec, body));
      let mut successes: Vec<(&String, &Value)> = op
        .get("responses")
        .map(|responses| resolve(spec, responses))
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(code, _)| code.starts_with('2'))
        .collect();
      // The lowest status code first, then `2XX`.
      successes.sort_by_key(|(code, _)| {
        code
          .parse::<u32>()
          .ok()
          .filter(|number| number.to_string() == **code)
          .map_or(u64::MAX, u64::from)
      });
      let responses: Vec<&Value> = successes
        .iter()
        .map(|(_, response)| resolve(spec, response))
        .collect();
      let title = format!("{} {path}", method.to_uppercase());
      let before = clashes.len();
      for p in &query_params {
        if path_params.iter().any(|mine| mine.name == p.name) {
          clashes.push(format!(
            "{title} is left out: `{}` is a path and a query parameter",
            p.name
          ));
        }
      }
      if path_params
        .iter()
        .chain(&query_params)
        .any(|p| p.name == "body")
      {
        clashes.push(format!("{title} is left out: a parameter is named `body`"));
      }
      // The types of an operation left out of every target warn about nothing.
      let held = (clashes.len() > before).then(|| reader.unknown.take());
      let wanted = name_of(op, method, &segments);
      let name = if used.contains(&wanted) {
        let free = (2u64..)
          .map(|n| format!("{wanted}{n}"))
          .find(|name| !used.contains(name))
          .unwrap_or_default();
        clashes.push(format!("{title} is `{free}`: `{wanted}` is taken"));
        free
      } else {
        wanted
      };
      used.insert(name.clone());
      let mut input = Vec::new();
      let mut sends = Vec::new();
      for (part, list) in [(Part::Path, &path_params), (Part::Query, &query_params)] {
        for p in list {
          let at = format!("{name} {}/{}", part_name(part), escape(&p.name));
          // A path segment is text, so even without a schema it is never an object or a list.
          let ty = if part == Part::Path && p.schema.is_null() {
            if let Some(lines) = &mut reader.unknown {
              lines.push(format!("{at}: no schema, so string | number"));
            }
            Type::Union(vec![Type::String, Type::Number])
          } else {
            reader.ty(p.schema, &at, false)
          };
          input.push(Field {
            name: p.name.clone(),
            ty,
            required: p.required,
          });
          sends.push(part);
        }
      }
      if let Some(body) = request {
        let ty = match json_schema(body) {
          Some(schema) => reader.ty(schema, &format!("{name} body"), false),
          None => {
            let inner = quietly(reader, content(body));
            if body.pointer("/content/multipart~1form-data").is_some() {
              Type::Form(inner)
            } else {
              Type::Opaque(inner)
            }
          }
        };
        input.push(Field {
          name: "body".into(),
          ty,
          required: body
            .get("required")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        });
        sends.push(Part::Body);
      }
      let response = match responses.iter().find_map(|r| json_schema(r)) {
        Some(schema) => Some(reader.ty(schema, &format!("{name} response"), false)),
        None => responses.iter().any(|r| has_content(r)).then(|| {
          let first = responses.iter().find_map(|r| content(r));
          Type::Opaque(quietly(reader, first))
        }),
      };
      if let Some(lines) = held {
        reader.unknown = lines;
      }
      out.push(Operation {
        name,
        kind: if method_kind == Method::Get {
          Kind::Query
        } else {
          Kind::Mutation
        },
        queryable: method_kind == Method::Post,
        input,
        response,
        transport: Http {
          method: method_kind,
          path: path.clone(),
          prefix,
          sends,
        },
      });
    }
  }
  (out, clashes)
}

/// The type of content no target reads, which warns about nothing.
fn quietly(reader: &mut Reader, schema: Option<&Value>) -> Option<Box<Type>> {
  let lines = reader.unknown.take();
  let ty = schema.map(|schema| Box::new(reader.ty(schema, "", false)));
  reader.unknown = lines;
  ty
}

fn part_name(part: Part) -> &'static str {
  match part {
    Part::Path => "path",
    Part::Query => "query",
    Part::Body => "body",
  }
}

fn params<'a>(spec: &'a Value, list: Option<&'a Value>) -> Vec<&'a Value> {
  list
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .map(|param| resolve(spec, param))
    .collect()
}

/// The `operationId`, or one made from the method and path: `GET /books/{id}/loans` is
/// `getBooksLoansById`.
fn name_of(op: &Value, method: &str, segments: &[&str]) -> String {
  if let Some(id) = op
    .get("operationId")
    .and_then(Value::as_str)
    .filter(|id| !id.is_empty())
  {
    return identifier(id);
  }
  let (params, words): (Vec<&str>, Vec<&str>) = segments
    .iter()
    .partition(|segment| param(segment).is_some());
  let mut name = method.to_lowercase();
  name.extend(words.iter().map(|word| capital(&camel(word))));
  if !params.is_empty() {
    name.push_str("By");
    name.extend(
      params
        .iter()
        .map(|segment| capital(&camel(param(segment).unwrap_or_default()))),
    );
  }
  identifier(&name)
}

fn capital(word: &str) -> String {
  let mut chars = word.chars();
  chars
    .next()
    .map(|first| first.to_uppercase().chain(chars).collect())
    .unwrap_or_default()
}
