//! Longer: `PROPTEST_CASES=20000 cargo test --release --test fuzz_snowmelt`; a real description is damaged too when `SNOWMELT_FUZZ_DEFINITION=<openapi.json>` is set, with the `snowmelt.toml` beside it; P8's batch is `SNOWMELT_FUZZ_TS_CASES` (120).
//! The properties P1 to P9 of the compiler on generated input. The checks share nothing with the
//! compiler: they read the description, the files `emit` writes and what `explain` prints.

mod generate;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, OnceLock};
use std::time::Duration;
use std::{env, fs, thread};

use generate::{damage, edits, shaped, snake_doc, snake_path, templated, Mode};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::{RngAlgorithm, TestRng, TestRunner};
use serde_json::{Map, Value};
use snowmelt::{explain, Compiled, Conventions};

/// The description read as OpenAPI with these conventions.
fn compile(text: &str, conventions: &Conventions) -> Result<Compiled, String> {
  snowmelt::compile(
    text,
    snowmelt::input(Some("openapi"), text)?,
    Some(conventions),
  )
}

/// What `build` writes for the TypeScript target, and the summary it prints.
fn emit(compiled: &Compiled, source: &str) -> (Vec<(String, String)>, String) {
  let emitted = snowmelt::emit(
    compiled,
    snowmelt::output("typescript-tanstack").unwrap(),
    source,
  );
  let summary = snowmelt::summary(compiled, &emitted.warnings);
  (emitted.files, summary)
}

/// `PROPTEST_CASES` when it is set, else `default`.
fn cases(default: u32) -> ProptestConfig {
  let cases = env::var("PROPTEST_CASES").ok().and_then(|n| n.parse().ok());
  ProptestConfig::with_cases(cases.unwrap_or(default))
}

fn conventions(table: &toml::Table) -> Conventions {
  Conventions::from_toml(&toml::to_string(table).unwrap()).unwrap()
}

/// What one input gives, compiled and written twice.
struct Run {
  compiled: Compiled,
  files: Vec<(String, String)>,
  again: Vec<(String, String)>,
  /// The files again, from a definition in another folder named in the Windows way.
  elsewhere: Vec<(String, String)>,
  summaries: [String; 2],
  /// `explain` of every operation, and of a name that is none.
  explained: Vec<(String, Result<String, String>)>,
}

const BUDGET: Duration = Duration::from_secs(10);
const SOURCE: &str = "/home/zq-someone/zq-private/api.json";

/// P1: compile, emit and explain finish within the budget without a panic. P2: the same text
/// compiles to the same result twice.
fn run(text: &str, conventions: &Conventions) -> Option<Run> {
  let (text, conventions) = (text.to_string(), conventions.clone());
  let (send, receive) = mpsc::channel();
  thread::spawn(move || {
    let first = compile(&text, &conventions);
    let second = compile(&text, &conventions);
    let run = match (first, second) {
      (Ok(compiled), Ok(again)) => {
        let mut explained: Vec<(String, Result<String, String>)> = compiled
          .operations()
          .into_iter()
          .map(|op| (op.name.clone(), explain(&compiled, &op.name)))
          .collect();
        explained.push(("".into(), explain(&compiled, "")));
        let (files, first) = emit(&compiled, SOURCE);
        let (again_files, second) = emit(&again, SOURCE);
        Ok(Some(Run {
          files,
          again: again_files,
          elsewhere: emit(&compiled, "C:\\zq-private\\api.json").0,
          summaries: [first, second],
          explained,
          compiled,
        }))
      }
      (Err(a), Err(b)) if a == b => Ok(None),
      (a, b) => Err(format!(
        "P2: two compiles differ: {:?} and {:?}",
        a.err(),
        b.err()
      )),
    };
    send.send(run).ok();
  });
  match receive.recv_timeout(BUDGET) {
    Ok(run) => run.unwrap_or_else(|message| panic!("{message}")),
    Err(mpsc::RecvTimeoutError::Timeout) => panic!("P1: over the budget of {BUDGET:?}"),
    Err(mpsc::RecvTimeoutError::Disconnected) => panic!("P1: compile, emit or explain panicked"),
  }
}

/// P1 to P5 on one input.
fn properties_hold(text: &str, conventions: &Conventions) {
  let Some(run) = run(text, conventions) else {
    return;
  };
  for ((path, one), (_, two)) in run.files.iter().zip(&run.again) {
    assert!(one == two, "P2: {path} differs between two builds");
  }
  assert_eq!(
    run.files.len(),
    run.again.len(),
    "P2: the file lists differ"
  );
  assert_eq!(
    run.summaries[0], run.summaries[1],
    "P2: the summaries differ"
  );
  let doc: Value = serde_json::from_str(text).unwrap();
  let plan = plan_is_well_formed(&doc, conventions, &run);
  join_is_explained(&plan, &run.explained);
  names_are_safe(&run);
}

fn file<'f>(files: &'f [(String, String)], path: &str) -> &'f str {
  let found = files.iter().find(|(name, _)| name == path);
  found.map(|(_, text)| text.as_str()).unwrap_or_default()
}

fn strings(value: &Value) -> Vec<&str> {
  let list = value.as_array().into_iter().flatten();
  list.filter_map(Value::as_str).collect()
}

fn keys(value: &Value) -> BTreeSet<&str> {
  let map = value.as_object().into_iter().flatten();
  map.map(|(key, _)| key.as_str()).collect()
}

/// An operation with its name, read from the description by this test.
struct Op {
  name: String,
  method: String,
  path: String,
  params: BTreeSet<String>,
  query: BTreeSet<String>,
  body: bool,
  response: bool,
}

/// A `$ref` followed to a value that is not one; a dead end or a loop is `None`.
fn follow<'v>(doc: &'v Value, mut value: &'v Value) -> Option<&'v Value> {
  for _ in 0..100 {
    match value.get("$ref").and_then(Value::as_str) {
      None => return Some(value),
      Some(reference) => value = doc.pointer(reference.strip_prefix('#')?)?,
    }
  }
  None
}

/// `-` or `_` before a letter, a digit or `_` goes, and that one is upper case.
fn camel(text: &str) -> String {
  let mut out = String::new();
  let mut chars = text.chars().peekable();
  while let Some(c) = chars.next() {
    let next = chars.peek().copied();
    match next {
      Some(n) if matches!(c, '-' | '_') && (n.is_ascii_alphanumeric() || n == '_') => {
        out.push(n.to_ascii_uppercase());
        chars.next();
      }
      _ => out.push(c),
    }
  }
  out
}

fn capital(word: &str) -> String {
  let mut chars = word.chars();
  let first = chars.next().map(|c| c.to_uppercase().to_string());
  first.unwrap_or_default() + chars.as_str()
}

/// Any other character is `_`, and a digit first gets `_` before it.
fn clean(name: &str) -> String {
  let ok = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
  let clean: String = name.chars().map(|c| if ok(c) { c } else { '_' }).collect();
  if clean.starts_with(|c: char| c.is_ascii_digit()) {
    format!("_{clean}")
  } else {
    clean
  }
}

/// Every operation of the description, by name, in file order.
fn operations(doc: &Value, strip: &str) -> Vec<Op> {
  const METHODS: [&str; 5] = ["get", "put", "post", "delete", "patch"];
  let mut used = BTreeSet::new();
  let mut out = Vec::new();
  let paths = doc.get("paths").and_then(Value::as_object);
  for (path, item) in paths.into_iter().flatten() {
    let Some(item) = follow(doc, item).and_then(Value::as_object) else {
      continue;
    };
    let strip = strip.trim_end_matches('/');
    let rest = match path.strip_prefix(strip) {
      Some(rest) if rest.is_empty() || rest.starts_with('/') => rest,
      _ => path,
    };
    let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    for (method, op) in item.iter().filter(|(m, _)| METHODS.contains(&m.as_str())) {
      let wanted = match op.get("operationId").and_then(Value::as_str) {
        Some(id) if !id.is_empty() => clean(id),
        _ => {
          // A parameter is a whole segment `{name}`.
          let param = |s: &str| {
            let name = s.strip_prefix('{')?.strip_suffix('}')?;
            (!name.contains(['{', '}'])).then(|| name.to_string())
          };
          let params: Vec<String> = segments.iter().filter_map(|s| param(s)).collect();
          let mut name = method.clone();
          let words = segments.iter().filter(|s| param(s).is_none());
          name.extend(words.map(|w| capital(&camel(w))));
          if !params.is_empty() {
            name.push_str("By");
            name.extend(params.iter().map(|p| capital(&camel(p))));
          }
          clean(&name)
        }
      };
      let mut name = wanted.clone();
      let mut n = 2;
      while used.contains(&name) {
        name = format!("{wanted}{n}");
        n += 1;
      }
      used.insert(name.clone());
      let declared = [op.get("parameters"), item.get("parameters")];
      let declared = declared.into_iter().flatten().filter_map(Value::as_array);
      let query = declared
        .flatten()
        .filter_map(|p| follow(doc, p))
        .filter(|p| p.get("in").and_then(Value::as_str) == Some("query"))
        .filter_map(|p| Some(p.get("name")?.as_str()?.to_string()))
        .collect();
      let responses = op.get("responses").and_then(|r| follow(doc, r));
      let codes = responses.and_then(Value::as_object).into_iter().flatten();
      out.push(Op {
        name,
        method: method.clone(),
        path: path.clone(),
        params: templated(&segments.join("/")),
        query,
        body: op.get("requestBody").is_some(),
        response: codes
          .map(|(code, _)| code)
          .any(|code| code.starts_with('2')),
      });
    }
  }
  out
}

/// A place: a root, then fields joined by `.`, each with `[]` after it when it is a
/// list; `input` holds one parameter of the operation's own, or `body` and a field inside it.
fn fits(place: &str, op: &Op) -> bool {
  let mut parts = place.split('.');
  let root = parts.next().unwrap_or_default();
  let fields: Vec<&str> = parts.collect();
  let field = |f: &&str| {
    let name = f.trim_end_matches("[]");
    !name.is_empty() && !name.contains(['[', ']'])
  };
  if fields.is_empty() || !fields.iter().all(field) {
    return false;
  }
  let one = fields.len() == 1 && !fields[0].ends_with("[]");
  match (
    root.trim_end_matches("[]"),
    fields[0].trim_end_matches("[]"),
  ) {
    ("input", "body") => op.body && fields.len() > 1,
    ("input", name) => one && (op.params.contains(name) || op.query.contains(name)),
    ("response", _) => op.response,
    _ => false,
  }
}

fn ascending(list: &[&str]) -> bool {
  list.windows(2).all(|pair| pair[0] < pair[1])
}

/// Every list sorted without duplicates, every map sorted by key, no empty list or map below
/// the top of an object, query or mutation.
fn sorted_and_full(plan: &Value) {
  for section in ["objects", "queries", "mutations"] {
    let map = plan[section].as_object().expect(section);
    let names: Vec<&str> = map.keys().map(String::as_str).collect();
    assert!(ascending(&names), "P3: {section} is not sorted");
    for (name, entry) in map {
      let entry = entry.as_object().expect("an object");
      let fields: Vec<&str> = entry.keys().map(String::as_str).collect();
      assert!(ascending(&fields), "P3: {section}.{name} is not sorted");
      for (field, value) in entry {
        let at = format!("{section}.{name}.{field}");
        let arrays: Vec<(String, &Value)> = match value {
          Value::Object(places) => {
            let objects: Vec<&str> = places.keys().map(String::as_str).collect();
            assert!(ascending(&objects) && !objects.is_empty(), "P3: {at}");
            places
              .iter()
              .map(|(o, list)| (format!("{at}.{o}"), list))
              .collect()
          }
          // The one fact that is no list: written only when it is true.
          Value::Bool(true) if field == "settled" => Vec::new(),
          list => vec![(at, list)],
        };
        for (at, list) in arrays {
          let items = strings(list);
          let all = list.as_array().map_or(0, Vec::len);
          assert!(
            all == items.len() && !items.is_empty() && ascending(&items),
            "P3: {at} is empty, not sorted or not text: {list}"
          );
        }
      }
    }
  }
}

/// Every object reached from `start` through `belongsTo` and `hasMany`, without `start`.
fn closure<'p>(objects: &'p Map<String, Value>, start: &'p str) -> BTreeSet<&'p str> {
  let mut reached = BTreeSet::from([start]);
  let mut todo = vec![start];
  while let Some(object) = todo.pop() {
    let belongs_to = objects
      .get(object)
      .map(|o| strings(&o["belongsTo"]))
      .unwrap_or_default();
    let containers = objects
      .iter()
      .filter(|(_, other)| strings(&other["hasMany"]).contains(&object))
      .map(|(name, _)| name.as_str());
    for other in belongs_to.into_iter().chain(containers) {
      if reached.insert(other) {
        todo.push(other);
      }
    }
  }
  reached.remove(start);
  reached
}

/// P3, and the plan as `plan.json` has it.
fn plan_is_well_formed(doc: &Value, conventions: &Conventions, run: &Run) -> Value {
  let plan: Value = serde_json::from_str(file(&run.files, "plan.json")).expect("plan.json");
  let written = serde_json::to_value(&run.compiled.plan).unwrap();
  assert_eq!(plan, written, "P3: plan.json parses back into another plan");
  sorted_and_full(&plan);
  let left_out: BTreeSet<String> = run
    .compiled
    .operations()
    .into_iter()
    .filter(|op| op.left_out)
    .map(|op| op.title)
    .collect();
  let ops: BTreeMap<String, Op> = operations(doc, &conventions.strip)
    .into_iter()
    .filter(|op| !left_out.contains(&format!("{} {}", op.method.to_uppercase(), op.path)))
    .map(|op| (op.name.clone(), op))
    .collect();
  let named = |get: bool| -> BTreeSet<&str> {
    // A POST the conventions declare a query is one.
    let query = |op: &&Op| op.method == "get" || conventions.queries.contains(&op.name);
    let ops = ops.values().filter(|op| query(op) == get);
    ops.map(|op| op.name.as_str()).collect()
  };
  assert_eq!(
    keys(&plan["queries"]),
    named(true),
    "P3: the queries are not the GETs"
  );
  assert_eq!(
    keys(&plan["mutations"]),
    named(false),
    "P3: the mutations are not the other operations"
  );
  let objects = plan["objects"].as_object().unwrap();
  // A query's own name is a place too, where the conventions name the query.
  let known = |object: &str| {
    object.starts_with('/') || objects.contains_key(object) || plan["queries"].get(object).is_some()
  };
  for (name, object) in objects {
    assert!(
      !name.starts_with('/'),
      "P3: the path place {name} is an object"
    );
    for link in ["belongsTo", "hasMany", "invalidates"] {
      for other in strings(&object[link]) {
        assert!(
          objects.contains_key(other),
          "P3: {name}.{link} has {other}, no object"
        );
      }
    }
    let invalidates: BTreeSet<&str> = strings(&object["invalidates"]).into_iter().collect();
    assert_eq!(
      invalidates,
      closure(objects, name),
      "P3: {name}.invalidates is not its closure"
    );
  }
  for (section, places, more) in [
    ("queries", "ids", "collections"),
    ("mutations", "ids", "invalidates"),
  ] {
    for (name, entry) in plan[section].as_object().unwrap() {
      let op = &ops[name];
      for (object, at) in entry[places].as_object().into_iter().flatten() {
        assert!(
          known(object),
          "P3: {name}.{places} has {object:?}, no object"
        );
        for place in strings(at) {
          assert!(
            fits(place, op),
            "P3: {name}.{places}.{object} has the place {place:?}"
          );
        }
      }
      for object in strings(&entry[more]) {
        assert!(known(object), "P3: {name}.{more} has {object:?}, no object");
        assert!(
          section == "queries"
            || entry["ids"].get(object).is_none()
            || conventions.invalidates.contains_key(name)
            || conventions.only.contains_key(name),
          "P3: {name} has ids of and invalidates {object}"
        );
      }
      for object in strings(&entry["resets"]) {
        assert!(
          objects.contains_key(object),
          "P3: {name}.resets has {object:?}, no object"
        );
      }
      for query in strings(&entry["keeps"]) {
        assert!(
          plan["queries"].get(query).is_some(),
          "P3: {name}.keeps has {query:?}, no query"
        );
      }
      // What a mutation's answer shows at once: every place is where its root says, a removed
      // id is one of the mutation's ids, and a written record has a copy to replace.
      for (field, root) in [
        ("copies", "response"),
        ("records", "response"),
        ("writes", "response"),
        ("removes", "input"),
      ] {
        for (key, at) in entry[field].as_object().into_iter().flatten() {
          for place in strings(at) {
            assert!(
              place.starts_with(root) && fits(place, op),
              "P3: {name}.{field}.{key} has the place {place:?}"
            );
            let id = entry["ids"][key].as_array().into_iter().flatten();
            assert!(
              field == "records" || field == "writes" || id.clone().any(|id| id == place),
              "P3: {name}.{field}.{key} has {place:?}, which is no id of {key}"
            );
          }
          let other = if field == "writes" {
            "records"
          } else {
            "writes"
          };
          let sections = if field == "writes" {
            "queries"
          } else {
            "mutations"
          };
          let all = plan[sections].as_object().unwrap();
          assert!(
            (field != "records" && field != "writes")
              || all.values().any(|entry| entry[other].get(key).is_some()),
            "P3: {name}.{field} has {key:?}, which no {other} has"
          );
        }
      }
    }
  }
  plan
}

/// Query → `by id`, `all` or `reset`, as `explain` of a mutation prints them.
fn explained_rows<'t>(text: &'t str, plan: &Value) -> BTreeMap<&'t str, &'static str> {
  let mut said = BTreeMap::new();
  for line in text.lines() {
    for kind in ["by id", "all", "reset"] {
      let rest = line.strip_prefix(&format!("  {kind:<13}"));
      let query = rest.and_then(|rest| rest.split_whitespace().next());
      if let Some(query) = query.filter(|query| plan["queries"].get(*query).is_some()) {
        assert!(
          said.insert(query, kind).is_none(),
          "P4: explain says {query} twice"
        );
      }
    }
  }
  said
}

/// P4: the join, done here from the plan alone, is what `explain` prints.
fn join_is_explained(plan: &Value, explained: &[(String, Result<String, String>)]) {
  let queries = plan["queries"].as_object().unwrap();
  for (mutation, entry) in plan["mutations"].as_object().unwrap() {
    let ids = keys(&entry["ids"]);
    let invalidates: BTreeSet<&str> = strings(&entry["invalidates"]).into_iter().collect();
    let resets: BTreeSet<&str> = strings(&entry["resets"]).into_iter().collect();
    let keeps = strings(&entry["keeps"]);
    let mut expected = BTreeMap::new();
    for (query, facts) in queries {
      if keeps.contains(&query.as_str()) {
        continue;
      }
      let query_ids = keys(&facts["ids"]);
      let collections = strings(&facts["collections"]);
      let whole = collections
        .iter()
        .any(|o| ids.contains(o) || invalidates.contains(o))
        || query_ids.iter().any(|o| invalidates.contains(o));
      let reset = collections.iter().any(|o| resets.contains(o))
        || query_ids.iter().any(|o| resets.contains(o));
      if reset {
        expected.insert(query.as_str(), "reset");
      } else if whole {
        expected.insert(query.as_str(), "all");
      } else if query_ids.iter().any(|o| ids.contains(o)) {
        expected.insert(query.as_str(), "by id");
      }
    }
    let text = explained.iter().find(|(name, _)| name == mutation);
    let text = text
      .and_then(|(_, text)| text.as_ref().ok())
      .expect("P4: no explain");
    let said = explained_rows(text, plan);
    assert_eq!(said, expected, "P4: explain {mutation} is not the join");
    let count = |wanted: &str| expected.values().filter(|kind| **kind == wanted).count();
    let n = expected.len();
    let resets = match count("reset") {
      0 => String::new(),
      n => format!(", {n} reset"),
    };
    let count = format!(
      "  {n} quer{}: {} by id, {} whole{resets}\n",
      if n == 1 { "y" } else { "ies" },
      count("by id"),
      count("all")
    );
    assert!(
      text.ends_with(&count),
      "P4: explain {mutation} does not end with {count:?}"
    );
  }
  let unknown = explained.iter().find(|(name, _)| name.is_empty());
  assert!(
    unknown.is_some_and(|(_, said)| said.is_err()),
    "P1: explain of no name"
  );
}

/// A name `export type` or a method of `Api` can take.
fn is_identifier(name: &str) -> bool {
  let mut chars = name.chars();
  let ok = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
  chars.next().is_some_and(|c| ok(c) && !c.is_ascii_digit()) && chars.all(ok)
}

/// Words TypeScript refuses as the name of a type.
const RESERVED: &str = "break case catch class const continue debugger default delete do else enum
  export extends false finally for function if import in instanceof new null return super switch
  this throw true try typeof var void while with implements interface let package private
  protected public static yield await any boolean never number object string symbol undefined
  unknown bigint";

/// `name`, `'quoted'` or `['quoted']`, before the `:` or `(` that ends a key.
fn key_name(text: &str) -> String {
  let text = text.strip_prefix('[').unwrap_or(text);
  let Some(quoted) = text.strip_prefix('\'') else {
    let end = text.find([':', '(', '?']).unwrap_or(text.len());
    return text[..end].to_string();
  };
  let mut name = String::new();
  let mut chars = quoted.chars();
  while let Some(c) = chars.next() {
    match c {
      '\\' => name.extend(chars.next()),
      '\'' => break,
      c => name.push(c),
    }
  }
  name
}

/// The keys of a block that starts at a line equal to `open`, `indent` spaces in.
fn block_keys(text: &str, open: &str, indent: usize) -> Vec<String> {
  let pad = " ".repeat(indent);
  let mut out = Vec::new();
  let mut inside = false;
  for line in text.lines() {
    if line == open {
      inside = true;
    } else if inside && line.starts_with(&pad[2..]) && line[indent - 2..].starts_with('}') {
      inside = false;
    } else if inside && line.starts_with(&pad) {
      let rest = &line[indent..];
      if !rest.starts_with([' ', '}', '|']) {
        out.push(key_name(rest));
      }
    }
  }
  out
}

fn unique(names: &[String], what: &str) -> BTreeSet<String> {
  let set: BTreeSet<String> = names.iter().cloned().collect();
  assert_eq!(
    set.len(),
    names.len(),
    "P5: a name is twice in {what}: {names:?}"
  );
  set
}

/// P5: operation and type names are identifiers, once each; the three lists of operations agree;
/// only the definition's file name is written.
fn names_are_safe(run: &Run) {
  assert!(
    run.files == run.elsewhere,
    "P5: the folder of the definition changed the files"
  );
  for (path, text) in &run.files {
    assert!(
      !text.contains("zq-private"),
      "P5: {path} has the definition's folder"
    );
    if path.ends_with(".ts") && path != "src/runtime.ts" {
      let head = "// Generated by snowmelt from api.json. Do not edit.\n";
      assert!(
        text.starts_with(head),
        "P5: {path} does not start with {head:?}"
      );
    }
  }
  let operations = file(&run.files, "src/operations.ts");
  let operations = block_keys(operations, "export const operations = {", 2);
  let plan = file(&run.files, "src/plan.ts");
  let mut planned = block_keys(plan, "  queries: {", 4);
  planned.extend(block_keys(plan, "  mutations: {", 4));
  let types = file(&run.files, "src/types.ts");
  let api = block_keys(types, "export interface Api {", 2);
  for (names, what) in [
    (&operations, "operations.ts"),
    (&planned, "plan.ts"),
    (&api, "Api"),
  ] {
    for name in names {
      assert!(
        is_identifier(name),
        "P5: {name:?} in {what} is no identifier"
      );
    }
  }
  let operations = unique(&operations, "operations.ts");
  assert_eq!(
    operations,
    unique(&planned, "plan.ts"),
    "P5: plan.ts and operations.ts"
  );
  assert_eq!(operations, unique(&api, "Api"), "P5: Api and operations.ts");
  let mut declared = Vec::new();
  for line in types.lines() {
    if let Some(names) = line.strip_prefix("import type { ") {
      let names = names.split(" }").next().unwrap_or_default();
      declared.extend(names.split(", ").map(String::from));
    }
    let name = line
      .strip_prefix("export interface ")
      .or_else(|| line.strip_prefix("export type "));
    if let Some(name) = name.and_then(|rest| rest.split([' ', '<']).next()) {
      assert!(
        is_identifier(name),
        "P5: the type {name:?} is no identifier"
      );
      let reserved = RESERVED.split_whitespace().any(|word| word == name);
      assert!(!reserved, "P5: the type {name:?} is a reserved word");
      declared.push(name.to_string());
    }
  }
  unique(&declared, "types.ts");
}

fn fixture(name: &str) -> String {
  let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
  fs::read_to_string(path).unwrap()
}

/// The fixtures with their conventions, read once.
fn fixtures() -> &'static [(Value, Conventions)] {
  static FIXTURES: OnceLock<Vec<(Value, Conventions)>> = OnceLock::new();
  FIXTURES.get_or_init(|| {
    let library = Conventions::from_toml(&fixture("library.toml")).unwrap();
    [
      ("petstore.json", Conventions::default()),
      ("library.json", library),
      ("odd.json", Conventions::default()),
    ]
    .into_iter()
    .map(|(name, conventions)| (serde_json::from_str(&fixture(name)).unwrap(), conventions))
    .collect()
  })
}

/// `SNOWMELT_FUZZ_DEFINITION` and the conventions beside it, read once.
fn definition() -> Option<&'static (Value, Conventions)> {
  static DEFINITION: OnceLock<Option<(Value, Conventions)>> = OnceLock::new();
  let read = || {
    let path = PathBuf::from(env::var_os("SNOWMELT_FUZZ_DEFINITION")?);
    let doc = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let beside = path.with_file_name("snowmelt.toml");
    let conventions = match fs::read_to_string(beside) {
      Ok(text) => Conventions::from_toml(&text).unwrap(),
      Err(_) => Conventions::default(),
    };
    Some((doc, conventions))
  };
  DEFINITION.get_or_init(read).as_ref()
}

proptest! {
  #![proptest_config(cases(1000))]

  #[test]
  fn shaped_descriptions((doc, table) in shaped(Mode::Shaped)) {
    properties_hold(&doc.to_string(), &conventions(&table));
  }

  #[test]
  fn hostile_names((doc, table) in shaped(Mode::Hostile)) {
    properties_hold(&doc.to_string(), &conventions(&table));
  }

  #[test]
  fn damaged_descriptions((doc, table) in shaped(Mode::Shaped), edits in edits()) {
    let mut doc = doc;
    damage(&mut doc, &edits);
    properties_hold(&doc.to_string(), &conventions(&table));
  }

  #[test]
  fn damaged_fixtures(at in any::<Index>(), edits in edits(), own in any::<bool>(), table in generate::conventions(Mode::Shaped)) {
    let (doc, theirs) = &fixtures()[at.index(fixtures().len())];
    let mut doc = doc.clone();
    damage(&mut doc, &edits);
    properties_hold(&doc.to_string(), &if own { theirs.clone() } else { conventions(&table) });
  }
}

proptest! {
  #![proptest_config(cases(64))]

  /// Without `SNOWMELT_FUZZ_DEFINITION` there is nothing to damage.
  #[test]
  fn damaged_definition(edits in edits()) {
    if let Some((doc, conventions)) = definition() {
      let mut doc = doc.clone();
      damage(&mut doc, &edits);
      properties_hold(&doc.to_string(), conventions);
    }
  }
}

proptest! {
  #![proptest_config(cases(2000))]

  #[test]
  fn json_that_is_not_openapi(text in generate::json_text(), table in generate::conventions(Mode::Hostile)) {
    properties_hold(&text, &conventions(&table));
  }

  #[test]
  fn any_text(text in generate::bytes()) {
    properties_hold(&text, &Conventions::default());
  }
}

/// An object with path places named as the snake-case description names them.
fn snake_object(object: &str) -> String {
  if object.starts_with('/') {
    snake_path(object)
  } else {
    object.to_string()
  }
}

/// Object → how many places, and the objects of the second field, of one query or mutation.
type Facts = (BTreeMap<String, usize>, BTreeSet<String>);

fn facts(places: &snowmelt::Places, more: &BTreeSet<String>, snake: bool) -> Facts {
  let name = |object: &String| {
    if snake {
      snake_object(object)
    } else {
      object.clone()
    }
  };
  (
    places
      .iter()
      .map(|(object, at)| (name(object), at.len()))
      .collect(),
    more.iter().map(name).collect(),
  )
}

fn facts_of(compiled: &Compiled, name: &str, snake: bool) -> Option<Facts> {
  let plan = &compiled.plan;
  match (plan.queries.get(name), plan.mutations.get(name)) {
    (Some(query), _) => Some(facts(&query.ids, &query.collections, snake)),
    (_, Some(mutation)) => Some(facts(&mutation.ids, &mutation.invalidates, snake)),
    _ => None,
  }
}

proptest! {
  #![proptest_config(cases(500))]

  /// P6: a camel-case description with `Id` endings and the same in snake case with `_id`
  /// endings plan the same. Path places are named by their URL, so they are compared rewritten.
  #[test]
  fn conventions_carry_over((doc, table) in shaped(Mode::Camel)) {
    let mut snake = doc.clone();
    snake_doc(&mut snake);
    let mut snake_table = table.clone();
    let ids = vec!["_id".into(), "_ids".into()];
    snake_table.insert("ids".into(), toml::Value::Array(ids));
    let camel = compile(&doc.to_string(), &conventions(&table)).unwrap();
    let snaked = compile(&snake.to_string(), &conventions(&snake_table)).unwrap();
    let objects = |c: &Compiled| serde_json::to_value(&c.plan.objects).unwrap();
    prop_assert_eq!(objects(&camel), objects(&snaked), "P6: the objects differ");
    let (camel_ops, snaked_ops) = (camel.operations(), snaked.operations());
    prop_assert_eq!(camel_ops.len(), snaked_ops.len());
    for (one, other) in camel_ops.iter().zip(&snaked_ops) {
      prop_assert_eq!(one.left_out, other.left_out, "P6: {}", &one.title);
      let facts = (facts_of(&camel, &one.name, true), facts_of(&snaked, &other.name, false));
      prop_assert_eq!(facts.0, facts.1, "P6: {}", &one.title);
    }
  }
}

/// Whether a query collects or has ids of an object.
fn shows(query: &snowmelt::Query, object: &str) -> bool {
  query.collections.contains(object) || query.ids.contains_key(object)
}

proptest! {
  #![proptest_config(cases(500))]

  /// P9: a declaration reaches every query of its objects and of what they invalidate, takes
  /// nothing away, and is refused when it names no mutation or no object.
  #[test]
  fn declarations_only_add(
    (doc, table) in shaped(Mode::Shaped),
    picks in vec((any::<bool>(), any::<Index>(), vec(any::<Index>(), 1..4)), 1..4),
    wrong in prop_oneof![generate::hostile(), Just("/books".to_string())],
    reset in any::<bool>(),
  ) {
    let text = doc.to_string();
    let mut conventions = conventions(&table);
    let before = compile(&text, &conventions).unwrap();
    let mutations: Vec<&String> = before.plan.mutations.keys().collect();
    let objects: Vec<&String> = before.plan.objects.keys().collect();
    if mutations.is_empty() || objects.is_empty() {
      return Ok(());
    }
    for (resets, mutation, listed) in &picks {
      let table = if *resets { &mut conventions.resets } else { &mut conventions.invalidates };
      let listed = listed.iter().map(|object| objects[object.index(objects.len())].clone());
      table.insert(mutations[mutation.index(mutations.len())].clone(), listed.collect());
    }
    properties_hold(&text, &conventions);
    let after = compile(&text, &conventions).unwrap();
    let plan = serde_json::to_value(&after.plan).unwrap();
    for &mutation in &mutations {
      let (was, is) = (explain(&before, mutation).unwrap(), explain(&after, mutation).unwrap());
      let (was, is) = (explained_rows(&was, &plan), explained_rows(&is, &plan));
      for (query, kind) in &was {
        let kept = is.get(query).is_some_and(|now| now == kind || *now == "reset" || *now == "all");
        prop_assert!(kept, "P9: {} lost {}", mutation, query);
      }
      for (declared, kinds) in [
        (&conventions.invalidates, &["all", "reset"][..]),
        (&conventions.resets, &["reset"][..]),
      ] {
        for object in declared.get(mutation).into_iter().flatten() {
          let reached = &before.plan.objects[object].invalidates;
          for (query, facts) in &before.plan.queries {
            if shows(facts, object) || reached.iter().any(|object| shows(facts, object)) {
              let kind = is.get(query.as_str());
              prop_assert!(kind.is_some_and(|kind| kinds.contains(kind)), "P9: {mutation} → {query}: {kind:?}");
            }
          }
        }
      }
    }
    let refused = |mutation: &String, object: &String| {
      let mut conventions = conventions.clone();
      let table = if reset { &mut conventions.resets } else { &mut conventions.invalidates };
      table.insert(mutation.clone(), vec![object.clone()]);
      compile(&text, &conventions).is_err()
    };
    if !mutations.contains(&&wrong) {
      prop_assert!(refused(&wrong, objects[0]), "P9: {:?} is no mutation", wrong);
    }
    if !objects.contains(&&wrong) {
      prop_assert!(refused(mutations[0], &wrong), "P9: {:?} is no object", wrong);
    }
    for query in before.plan.queries.keys() {
      prop_assert!(refused(query, objects[0]), "P9: {} is a query", query);
    }
  }
}

proptest! {
  #![proptest_config(cases(200))]

  /// P10: each of the other settings does to one mutation what it says and nothing else, and is
  /// refused where it would do nothing.
  #[test]
  fn settings_do_what_they_say(
    (doc, table) in shaped(Mode::Shaped),
    pick in any::<Index>(),
    listed in vec(any::<Index>(), 0..3),
    by_object in any::<bool>(),
  ) {
    let text = doc.to_string();
    let base = conventions(&table);
    let before = compile(&text, &base).unwrap();
    let mutations: Vec<&String> = before.plan.mutations.keys().collect();
    if mutations.is_empty() {
      return Ok(());
    }
    let mutation = mutations[pick.index(mutations.len())];
    let rows = |compiled: &Compiled| -> BTreeMap<String, &'static str> {
      let plan = serde_json::to_value(&compiled.plan).unwrap();
      let text = explain(compiled, mutation).unwrap();
      let rows = explained_rows(&text, &plan);
      rows.into_iter().map(|(query, kind)| (query.to_string(), kind)).collect()
    };
    let with = |change: &dyn Fn(&mut Conventions)| {
      let mut conventions = base.clone();
      change(&mut conventions);
      (compile(&text, &conventions), conventions)
    };
    let was = rows(&before);
    let found = &before.plan.mutations[mutation];

    let (after, conventions) = with(&|c| c.settled.push(mutation.clone()));
    let after = after.unwrap();
    prop_assert!(after.plan.mutations[mutation].settled, "P10: {} is not settled", mutation);
    prop_assert_eq!(&rows(&after), &was, "P10: settled changed what {} refreshes", mutation);
    properties_hold(&text, &conventions);

    // An object's name stands for its queries, as in the compiler; any other name is a query's.
    let objects = &before.plan.objects;
    let pool: Vec<&String> = if by_object {
      objects.keys().collect()
    } else {
      before.plan.queries.keys().collect()
    };
    let names: Vec<String> = listed
      .iter()
      .filter(|_| !pool.is_empty())
      .map(|at| pool[at.index(pool.len())].clone())
      .collect();
    let named = |name: &String, query: &String| {
      if objects.contains_key(name) {
        shows(&before.plan.queries[query], name)
      } else {
        name == query
      }
    };

    let (after, conventions) = with(&|c| drop(c.only.insert(mutation.clone(), names.clone())));
    if base.invalidates.contains_key(mutation) || base.resets.contains_key(mutation) {
      prop_assert!(after.is_err(), "P10: {} is in `[only]` and another table", mutation);
    } else {
      let expected: BTreeMap<String, &str> = before
        .plan
        .queries
        .keys()
        .filter(|query| names.iter().any(|name| named(name, query)))
        .map(|query| (query.clone(), "all"))
        .collect();
      prop_assert_eq!(rows(&after.unwrap()), expected, "P10: `[only]` of {}", mutation);
      properties_hold(&text, &conventions);
    }

    // Each name must keep a query that the mutation makes stale and no earlier name kept.
    let mut kept = BTreeSet::new();
    let mut every_name_keeps = !names.is_empty();
    for name in &names {
      let more: Vec<&String> = was.keys().filter(|query| named(name, query)).collect();
      every_name_keeps &= more.iter().any(|query| !kept.contains(*query));
      kept.extend(more);
    }
    let (after, conventions) = with(&|c| drop(c.keeps.insert(mutation.clone(), names.clone())));
    if every_name_keeps {
      let mut expected = was.clone();
      expected.retain(|query, _| !kept.contains(query));
      prop_assert_eq!(rows(&after.unwrap()), expected, "P10: `[keeps]` of {}", mutation);
      properties_hold(&text, &conventions);
    } else {
      prop_assert!(after.is_err(), "P10: a `[keeps]` line of {} that keeps nothing", mutation);
    }

    // An empty list turns off what the plan found, and is refused where it found nothing.
    let (after, _) = with(&|c| drop(c.removes.insert(mutation.clone(), Vec::new())));
    prop_assert_eq!(after.is_ok(), !found.removes.is_empty(), "P10: `[removes]` of {}", mutation);
    if let Ok(after) = after {
      prop_assert!(after.plan.mutations[mutation].removes.is_empty());
      prop_assert_eq!(&rows(&after), &was);
    }
    let (after, _) = with(&|c| drop(c.writes.insert(mutation.clone(), Vec::new())));
    prop_assert_eq!(after.is_ok(), !found.writes.is_empty(), "P10: `[writes]` of {}", mutation);
    if let Ok(after) = after {
      prop_assert!(after.plan.mutations[mutation].writes.is_empty());
      prop_assert_eq!(&rows(&after), &was);
    }

    // Only a POST can be declared a query; one that is refreshes nothing.
    let (after, conventions) = with(&|c| c.queries.push(mutation.clone()));
    if let Ok(after) = after {
      prop_assert!(after.plan.queries.contains_key(mutation), "P10: {} is no query", mutation);
      prop_assert!(!after.plan.mutations.contains_key(mutation));
      properties_hold(&text, &conventions);
    }
  }
}

/// `snowmelt` with these arguments: the exit code and what it printed.
fn snowmelt(args: &[&Path]) -> (Option<i32>, String) {
  let ran = Command::new(env!("CARGO_BIN_EXE_snowmelt"))
    .args(args)
    .output()
    .unwrap();
  (
    ran.status.code(),
    String::from_utf8_lossy(&ran.stdout).into_owned(),
  )
}

proptest! {
  #![proptest_config(cases(64))]

  /// P7: `check` passes right after `build`, and names the one file changed, removed or added.
  #[test]
  fn check_agrees_with_build(
    (doc, table) in shaped(Mode::Hostile),
    change in 0..3u8,
    which in any::<Index>(),
    at in any::<Index>(),
    extra in proptest::sample::select(&["notes.txt", "src/extra.ts", "src/deep/more.ts", "plan.json.bak", "x"][..]),
  ) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fuzz-check");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let (definition, toml, out) = (folder.join("api.json"), folder.join("snowmelt.toml"), folder.join("out"));
    fs::write(&definition, doc.to_string()).unwrap();
    fs::write(&toml, toml::to_string(&table).unwrap()).unwrap();
    let command = |name: &str| {
      let name = Path::new(name);
      snowmelt(&[name, &definition, Path::new("--out"), &out, Path::new("--conventions"), &toml])
    };
    let (code, said) = command("build");
    prop_assert_eq!(code, Some(0), "{}", said);
    let files = emit(&compile(&doc.to_string(), &conventions(&table)).unwrap(), "api.json").0;
    let (code, said) = command("check");
    prop_assert_eq!(code, Some(0));
    prop_assert_eq!(said, format!("  check    {} files are up to date\n", files.len()));
    let (path, _) = &files[which.index(files.len())];
    let expected = match change {
      0 => {
        let mut bytes = fs::read(out.join(path)).unwrap();
        let at = at.index(bytes.len());
        bytes[at] ^= 1;
        fs::write(out.join(path), bytes).unwrap();
        format!("different  {path}\n")
      }
      1 => {
        fs::remove_file(out.join(path)).unwrap();
        format!("missing    {path}\n")
      }
      _ => {
        fs::create_dir_all(out.join(extra).parent().unwrap()).unwrap();
        fs::write(out.join(extra), "").unwrap();
        format!("extra      {extra}\n")
      }
    };
    let (code, said) = command("check");
    prop_assert_eq!(code, Some(1));
    prop_assert_eq!(said, expected);
    fs::remove_dir_all(&folder).unwrap();
  }
}

/// One P8 case: a shaped description with hostile names, or every third a damaged one that
/// still compiles, from a fixed seed. Its first mutation resets its first object.
fn typescript_case(n: u32) -> (Value, Conventions) {
  let mut seed = [0u8; 32];
  seed[..4].copy_from_slice(&n.to_le_bytes());
  let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &seed);
  let mut runner = TestRunner::new_with_rng(ProptestConfig::default(), rng);
  loop {
    let (mut doc, table) = shaped(Mode::Hostile)
      .new_tree(&mut runner)
      .unwrap()
      .current();
    if n % 3 == 2 {
      damage(&mut doc, &edits().new_tree(&mut runner).unwrap().current());
    }
    let mut conventions = conventions(&table);
    if let Ok(compiled) = compile(&doc.to_string(), &conventions) {
      let plan = &compiled.plan;
      if let (Some(mutation), Some(object)) =
        (plan.mutations.keys().next(), plan.objects.keys().next())
      {
        let resets = vec![object.clone()];
        conventions.resets.insert(mutation.clone(), resets);
      }
      return (doc, conventions);
    }
  }
}

/// P8: what `emit` writes type-checks under the strictest settings an app may turn on, each
/// package with a file that imports it.
#[test]
fn what_it_writes_type_checks() {
  let tool = Path::new(env!("CARGO_MANIFEST_DIR"));
  let tsc = tool.join("node_modules/typescript/bin/tsc");
  assert!(
    tsc.exists(),
    "P8 needs {}: run `pnpm install` first",
    tsc.display()
  );
  let root = tool.join("target/fuzz-ts");
  let _ = fs::remove_dir_all(&root);
  let batch: u32 = env::var("SNOWMELT_FUZZ_TS_CASES")
    .ok()
    .and_then(|n| n.parse().ok())
    .unwrap_or(120);
  for n in 0..batch {
    let (doc, conventions) = typescript_case(n);
    let compiled = compile(&doc.to_string(), &conventions).unwrap();
    let folder = root.join(n.to_string());
    for (path, text) in emit(&compiled, "api.json").0 {
      fs::create_dir_all(folder.join(&path).parent().unwrap()).unwrap();
      fs::write(folder.join(path), text).unwrap();
    }
    fs::write(folder.join("api.json"), doc.to_string()).unwrap();
    let use_it = "import { createData, type Api, type ObjectName } from './src/index';\n\n\
      export const data = createData({ request: async () => null });\n\
      export type Used = [Api, ObjectName];\n";
    fs::write(folder.join("use.ts"), use_it).unwrap();
  }
  let config = serde_json::json!({
    "compilerOptions": {
      "target": "ES2022", "module": "ESNext", "moduleResolution": "bundler", "lib": ["ES2022", "DOM"],
      "types": [], "strict": true, "noUncheckedIndexedAccess": true, "exactOptionalPropertyTypes": true,
      "noUnusedLocals": true, "noUnusedParameters": true, "noImplicitReturns": true,
      "verbatimModuleSyntax": true, "skipLibCheck": true, "noEmit": true,
    },
    "include": ["*/src/**/*.ts", "*/use.ts"],
  });
  fs::write(root.join("tsconfig.json"), config.to_string()).unwrap();
  let ran = Command::new("node")
    .arg(&tsc)
    .arg("-p")
    .arg(root.join("tsconfig.json"))
    .current_dir(tool)
    .output()
    .unwrap();
  let said = String::from_utf8_lossy(&ran.stdout);
  let mut failed: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
  for line in said.lines().filter(|line| line.contains("error TS")) {
    let case = line
      .split(['/', '\\'])
      .find_map(|part| part.parse().ok())
      .unwrap_or(u32::MAX);
    failed.entry(case).or_default().push(line);
  }
  let first: Vec<String> = failed
    .iter()
    .take(5)
    .map(|(case, lines)| {
      format!(
        "case {case} (target/fuzz-ts/{case}/api.json):\n  {}",
        lines[..lines.len().min(5)].join("\n  ")
      )
    })
    .collect();
  assert!(
    ran.status.success() && failed.is_empty(),
    "P8: {} of {batch} cases fail to type-check\n{}\n{said:.2000}",
    failed.len(),
    first.join("\n")
  );
  fs::remove_dir_all(&root).unwrap();
}
