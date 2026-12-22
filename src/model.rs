//! The neutral description of an API: every input fills it, the analysis and every output read it.
//! Only the transport has words for HTTP.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Warning, KINDS};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
  /// The version of this format: 1.
  pub snowmelt: u32,
  /// The name a target gives the package it writes: `data`.
  pub name: String,
  pub naming: Naming,
  /// In the order the description gives them.
  pub types: Vec<Named>,
  /// In the order the description gives them.
  pub operations: Vec<Operation>,
  /// What reading found, in the order of `KINDS`.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub warnings: Vec<Warning>,
}

/// How the API spells ids; the analysis finds objects with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Naming {
  /// How an id name ends: one, then many.
  pub ids: [String; 2],
  /// Names that are ids as they are: `isbn`. Each is its own object.
  pub keys: Vec<String>,
  /// Objects that are on every record, so a field that names one is not a link.
  pub tenant: Vec<String>,
}

impl Model {
  /// What the analysis and every target take for granted, checked whatever the input read: then
  /// each reference that closes a loop of type aliases is unknown, with a warning.
  pub(crate) fn settle(&mut self) -> Result<(), String> {
    self.check()?;
    let loops = loops(&self.types);
    let mut lines = Vec::new();
    for named in &mut self.types {
      if let Some(back) = loops.get(&named.name) {
        cut(&mut named.ty, &named.name, back, &mut lines);
      }
    }
    if !lines.is_empty() {
      // Types come before operations, as an input reads them.
      let kind = "unknown-type";
      let found = self
        .warnings
        .iter_mut()
        .find(|warning| warning.kind == kind);
      match found {
        Some(warning) => {
          lines.append(&mut warning.items);
          warning.items = lines;
        }
        None => self.warnings.push(Warning {
          kind: kind.into(),
          items: lines,
        }),
      }
    }
    Ok(())
  }

  fn check(&self) -> Result<(), String> {
    let mut types = BTreeSet::new();
    for named in &self.types {
      if !types.insert(named.name.as_str()) {
        return Err(format!("the type `{}` is there twice", named.name));
      }
    }
    let mut operations = BTreeSet::new();
    for op in &self.operations {
      let name = &op.name;
      if identifier(name) != *name || !operations.insert(name.as_str()) {
        return Err(format!("`{name}` is not an identifier, or there twice"));
      }
      if op.input.len() != op.transport.sends.len() {
        return Err(format!(
          "`{name}` says where to send some of its input, not all"
        ));
      }
      let named = templated(&op.transport.path);
      let sent: Vec<&str> = op
        .sent(Part::Path)
        .map(|field| field.name.as_str())
        .collect();
      if let Some(missing) = named.iter().find(|param| !sent.contains(param)) {
        return Err(format!(
          "`{name}` sends nothing for `{{{missing}}}` in its path"
        ));
      }
      if let Some(extra) = sent.iter().find(|field| !named.contains(field)) {
        return Err(format!(
          "`{name}` sends `{extra}` in its path, which has no `{{{extra}}}`"
        ));
      }
      let bodies: Vec<&str> = op
        .sent(Part::Body)
        .map(|field| field.name.as_str())
        .collect();
      if bodies.len() > 1 || bodies.iter().any(|field| *field != "body") {
        return Err(format!(
          "`{name}` sends `{}` as its body, which is one field named `body`",
          bodies.join("`, `")
        ));
      }
    }
    let kinds = self.warnings.iter().map(|warning| warning.kind.as_str());
    if let Some(kind) = kinds.clone().find(|kind| !KINDS.contains(kind)) {
      return Err(format!("no warning is of the kind `{kind}`"));
    }
    let mut stack: Vec<&Type> = self.types.iter().map(|named| &named.ty).collect();
    for op in &self.operations {
      stack.extend(op.input.iter().map(|field| &field.ty));
      stack.extend(&op.response);
    }
    while let Some(ty) = stack.pop() {
      match ty {
        Type::Ref(name) if !types.contains(name.as_str()) => {
          return Err(format!("`{name}` is no type of the model"));
        }
        Type::List(inner) | Type::Map(inner) | Type::Nullable(inner) => stack.push(inner),
        Type::Object { fields, rest } => {
          stack.extend(fields.iter().map(|field| &field.ty));
          stack.extend(rest.as_deref());
        }
        Type::Union(members) | Type::All(members) => stack.extend(members),
        Type::Form(inner) | Type::Opaque(inner) => stack.extend(inner.as_deref()),
        _ => {}
      }
    }
    Ok(())
  }
}

/// For each named type, the references outside any object or list that lead back to it: such a
/// type would be itself.
pub(crate) fn loops(types: &[Named]) -> BTreeMap<String, BTreeSet<String>> {
  let eager: BTreeMap<&str, BTreeSet<&str>> = types
    .iter()
    .map(|named| {
      let mut refs = BTreeSet::new();
      outside(&named.ty, &mut refs);
      (named.name.as_str(), refs)
    })
    .collect();
  let leads_to = |from: &str, to: &str| {
    let mut stack = vec![from];
    let mut seen = BTreeSet::new();
    while let Some(at) = stack.pop() {
      if at == to {
        return true;
      }
      if seen.insert(at) {
        stack.extend(eager.get(at).into_iter().flatten());
      }
    }
    false
  };
  let mut loops = BTreeMap::new();
  for (name, refs) in &eager {
    let back: BTreeSet<String> = refs
      .iter()
      .filter(|to| leads_to(to, name))
      .map(|to| to.to_string())
      .collect();
    if !back.is_empty() {
      loops.insert(name.to_string(), back);
    }
  }
  loops
}

/// The references of a type outside any object or list.
fn outside<'t>(ty: &'t Type, refs: &mut BTreeSet<&'t str>) {
  match ty {
    Type::Ref(name) => {
      refs.insert(name);
    }
    Type::Nullable(inner) => outside(inner, refs),
    Type::Union(members) | Type::All(members) => {
      for member in members {
        outside(member, refs);
      }
    }
    _ => {}
  }
}

/// Makes each reference in `back` outside any object or list unknown. `at` names the place in
/// the words of `model.json`: `Shelf/union/0`.
fn cut(ty: &mut Type, at: &str, back: &BTreeSet<String>, lines: &mut Vec<String>) {
  let (key, members) = match ty {
    Type::Ref(name) if back.contains(name) => {
      lines.push(format!("{at}: a loop of type aliases"));
      *ty = Type::Unknown;
      return;
    }
    Type::Nullable(inner) => return cut(inner, at, back, lines),
    Type::Union(members) => ("union", members),
    Type::All(members) => ("all", members),
    _ => return,
  };
  for (n, member) in members.iter_mut().enumerate() {
    cut(member, &format!("{at}/{key}/{n}"), back, lines);
  }
}

impl Naming {
  /// The name of a record's own id: `id`.
  pub(crate) fn bare_id(&self) -> String {
    let [one, _] = &self.ids;
    one
      .to_lowercase()
      .trim_start_matches(['_', '-'])
      .to_string()
  }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
  pub name: String,
  #[serde(rename = "type")]
  pub ty: Type,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
  /// An identifier: see `identifier`.
  pub name: String,
  pub kind: Kind,
  /// A mutation that can also run as a query: a search sent by POST.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub queryable: bool,
  /// One flat input, as the caller writes it: `{ id, body }`. The body, when there is one, is the
  /// one field named `body`.
  pub input: Vec<Field>,
  /// `None` when the description gives no response.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub response: Option<Type>,
  /// Another transport, such as GraphQL, makes this an enum.
  pub transport: Http,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
  Query,
  Mutation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Http {
  pub method: Method,
  /// As written: `/api/books/{id}`.
  pub path: String,
  /// The start of `path` that names no object, from the `strip` convention: `/api`.
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub prefix: String,
  /// Where each field of the input goes, in the same order.
  pub sends: Vec<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
  Get,
  Put,
  Post,
  Delete,
  Patch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
  Path,
  Query,
  Body,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
  pub name: String,
  #[serde(rename = "type")]
  pub ty: Type,
  pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Type {
  String,
  Integer,
  Number,
  Boolean,
  Null,
  /// One fixed value: a string, a number, `true`, `false` or `null`.
  Literal(Value),
  /// Any value: the description allows anything here.
  Any,
  /// The description does not say; reading warns about each one.
  Unknown,
  List(Box<Type>),
  /// Any key, one type of value.
  Map(Box<Type>),
  /// A record with named fields, and the type of any other key when it may have others.
  Object {
    fields: Vec<Field>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rest: Option<Box<Type>>,
  },
  /// The type, or null.
  Nullable(Box<Type>),
  /// One of these. A union of nothing has no value.
  Union(Vec<Type>),
  /// All of these at once.
  All(Vec<Type>),
  /// A named type in `Model::types`.
  Ref(String),
  /// A form with files, and what its fields hold when the description says.
  Form(Option<Box<Type>>),
  /// Content that is not JSON, passed on as it is, and what it holds when the description says.
  Opaque(Option<Box<Type>>),
}

impl Type {
  /// Inside a nullable.
  pub(crate) fn not_null(&self) -> &Type {
    match self {
      Type::Nullable(inner) => inner,
      other => other,
    }
  }

  /// What a form or other content holds, else the type itself.
  pub(crate) fn content(&self) -> Option<&Type> {
    match self {
      Type::Form(inner) | Type::Opaque(inner) => inner.as_deref(),
      other => Some(other),
    }
  }
}

impl Operation {
  pub fn is_query(&self) -> bool {
    self.kind == Kind::Query
  }

  /// `POST /api/books/{id}/check-out`.
  pub fn title(&self) -> String {
    let http = &self.transport;
    format!("{} {}", http.method.name().to_uppercase(), http.path)
  }

  /// The fields of the input sent in one part.
  pub(crate) fn sent(&self, part: Part) -> impl Iterator<Item = &Field> {
    let sends = self.transport.sends.iter();
    self
      .input
      .iter()
      .zip(sends)
      .filter(move |(_, sent)| **sent == part)
      .map(|(field, _)| field)
  }

  /// Whether every name of the input is its own: two fields that share a name, or a field named
  /// `body` that is not the body, leave the operation out of every target. It still counts, and
  /// still names objects.
  pub fn flat(&self) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    let sends = self.transport.sends.iter();
    self.input.iter().zip(sends).all(|(field, part)| {
      seen.insert(field.name.as_str()) && (field.name != "body" || *part == Part::Body)
    })
  }
}

impl Method {
  /// In lower case: `get`.
  pub fn name(self) -> &'static str {
    match self {
      Method::Get => "get",
      Method::Put => "put",
      Method::Post => "post",
      Method::Delete => "delete",
      Method::Patch => "patch",
    }
  }
}

impl Http {
  /// The start of `path` that `strip` removes: whole segments only.
  pub(crate) fn prefix(path: &str, strip: &str) -> String {
    let strip = strip.trim_end_matches('/');
    match path.strip_prefix(strip) {
      Some(rest) if rest.is_empty() || rest.starts_with('/') => strip.to_string(),
      _ => String::new(),
    }
  }

  /// The path after its prefix, split on `/`.
  pub(crate) fn segments(&self) -> Vec<String> {
    let rest = self.path.strip_prefix(&self.prefix).unwrap_or(&self.path);
    rest
      .split('/')
      .filter(|segment| !segment.is_empty())
      .map(String::from)
      .collect()
  }
}

/// Every `{name}` in a path, in order, as the run time finds them: `{id}.json` included, and no
/// name with `/` or a brace in it.
pub(crate) fn templated(path: &str) -> Vec<&str> {
  let mut names = Vec::new();
  let mut rest = path;
  while let Some((_, after)) = rest.split_once('{') {
    let Some((name, tail)) = after
      .find(['/', '{', '}'])
      .and_then(|end| after.split_at_checked(end))
    else {
      break;
    };
    if tail.starts_with('}') {
      names.push(name);
    }
    rest = tail;
  }
  names
}

/// `{id}` → `id`. Only a whole segment is one: `{id}.json` taken as one is `id}.jso`, a name the
/// run time never fills in.
pub(crate) fn param(segment: &str) -> Option<&str> {
  let name = segment.strip_prefix('{')?.strip_suffix('}')?;
  (!name.contains(['{', '}'])).then_some(name)
}

/// Every character a name cannot hold becomes `_`, and a name never starts with a digit.
pub fn identifier(name: &str) -> String {
  let clean: String = name
    .chars()
    .map(|c| {
      if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
        c
      } else {
        '_'
      }
    })
    .collect();
  match clean.chars().next() {
    Some(first) if !first.is_ascii_digit() => clean,
    _ => format!("_{clean}"),
  }
}

/// `book-loans` → `bookLoans`.
pub(crate) fn camel(text: &str) -> String {
  let mut out = String::with_capacity(text.len());
  let mut chars = text.chars().peekable();
  while let Some(c) = chars.next() {
    match chars.peek() {
      Some(&next) if (c == '-' || c == '_') && (next.is_ascii_alphanumeric() || next == '_') => {
        out.push(next.to_ascii_uppercase());
        chars.next();
      }
      _ => out.push(c),
    }
  }
  out
}
