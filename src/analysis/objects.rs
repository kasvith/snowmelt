use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::model::{camel, param, Model, Naming, Type};

/// What an id name names.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Lookup {
  NotId,
  Unmatched,
  Tenant,
  Object(String),
  /// Matched by its ending with more before it: `homeLocationId` as `location`.
  Loose(String),
}

impl Lookup {
  pub(crate) fn object(&self) -> Option<&str> {
    match self {
      Lookup::Object(object) | Lookup::Loose(object) => Some(object),
      _ => None,
    }
  }
}

/// The objects of an API and the records that describe them.
pub(crate) struct Analysis<'a> {
  pub model: &'a Model,
  pub naming: &'a Naming,
  pub bare: String,
  /// Named type → the type.
  pub types: BTreeMap<&'a str, &'a Type>,
  /// In the order they are found.
  pub objects: Vec<String>,
  /// Objects named by the first segment of a path.
  roots: Vec<String>,
  /// Longest first, in lower case, then the name.
  by_length: Vec<(String, String)>,
  /// Named type → the object it describes.
  pub records: BTreeMap<String, String>,
}

pub(crate) fn is_param(segment: &str) -> bool {
  param(segment).is_some()
}

pub(crate) fn param_name(segment: &str) -> &str {
  param(segment).unwrap_or_default()
}

/// A name a place can hold: `response.items[].bookId` cannot be split back if a name has `.`.
pub(crate) fn placeable(name: &str) -> bool {
  !name.is_empty() && !name.contains(['.', '[', ']'])
}

/// `book-loans` → `bookLoan`, `categories` → `category`.
pub(crate) fn singular(text: &str) -> String {
  let word = camel(text);
  if let Some(stem) = word.strip_suffix("ies") {
    format!("{stem}y")
  } else if let Some(stem) = word.strip_suffix('s') {
    stem.to_string()
  } else {
    word
  }
}

impl<'a> Analysis<'a> {
  pub(crate) fn new(model: &'a Model) -> Self {
    let naming = &model.naming;
    // 2. A path segment followed by a parameter names an object: `/books/{id}` → book.
    let mut objects: Vec<String> = Vec::new();
    let mut roots: Vec<String> = Vec::new();
    for op in &model.operations {
      for (at, pair) in op.transport.segments().windows(2).enumerate() {
        let [segment, next] = pair else { continue };
        let object = singular(segment);
        if is_param(segment) || !is_param(next) || object.is_empty() {
          continue;
        }
        if at == 0 && !roots.contains(&object) {
          roots.push(object.clone());
        }
        if !objects.contains(&object) {
          objects.push(object);
        }
      }
    }
    for key in &naming.keys {
      if !objects.contains(key) {
        objects.push(key.clone());
      }
    }
    let mut by_length: Vec<(String, String)> = objects
      .iter()
      .map(|object| (object.to_lowercase(), object.clone()))
      .collect();
    by_length.sort_by_key(|(_, object)| Reverse(object.chars().count()));
    let mut analysis = Analysis {
      model,
      naming,
      bare: naming.bare_id(),
      types: model
        .types
        .iter()
        .map(|named| (named.name.as_str(), &named.ty))
        .collect(),
      objects,
      roots,
      by_length,
      records: BTreeMap::new(),
    };
    analysis.records = analysis.records();
    analysis
  }

  /// 3. Which record describes which object: what `GET /books/{id}` responds with is a book.
  fn records(&self) -> BTreeMap<String, String> {
    let mut records = BTreeMap::new();
    for op in self.model.operations.iter().filter(|op| op.is_query()) {
      let segments = op.transport.segments();
      let response = op.response.as_ref().and_then(Type::content);
      let (Some(last), Some(response)) = (segments.last(), response) else {
        continue;
      };
      let items = match response.not_null() {
        Type::List(items) => Some(items.not_null()),
        _ => None,
      };
      let Some(reference) = named(response.not_null()).or_else(|| named(items?)) else {
        continue;
      };
      let object = if is_param(last) {
        let at = segments.len().saturating_sub(1);
        self.param_lookup(&segments, at).object().map(String::from)
      } else {
        let object = singular(last);
        (self.objects.contains(&object) && items.is_some()).then_some(object)
      };
      if let Some(object) = object {
        records.entry(reference.to_string()).or_insert(object);
      }
    }
    records
  }

  /// `homeLocationId` → location, `authorIds` → author.
  pub(crate) fn object_of(&self, name: &str) -> Lookup {
    let conventions = self.naming;
    if let Some(key) = conventions
      .keys
      .iter()
      .find(|key| name == key.as_str() || name.strip_suffix('s') == Some(key.as_str()))
    {
      return Lookup::Object(key.clone());
    }
    let [one, many] = &conventions.ids;
    let Some(stem) = name
      .strip_suffix(many.as_str())
      .or_else(|| name.strip_suffix(one.as_str()))
      .filter(|stem| !stem.is_empty())
    else {
      return Lookup::NotId;
    };
    let stem = stem.replace(['_', '-'], "").to_lowercase();
    match self
      .by_length
      .iter()
      .find(|(lower, _)| stem.ends_with(lower.as_str()))
    {
      None => Lookup::Unmatched,
      Some((_, object)) if conventions.tenant.contains(object) => Lookup::Tenant,
      Some((lower, object)) if stem == *lower => Lookup::Object(object.clone()),
      Some((_, object)) => Lookup::Loose(object.clone()),
    }
  }

  /// A name that holds many ids: `authorIds`, or a key followed by `s`.
  pub(crate) fn is_many(&self, name: &str) -> bool {
    let [_, many] = &self.naming.ids;
    name.ends_with(many.as_str())
      || self
        .naming
        .keys
        .iter()
        .any(|key| name.strip_suffix('s') == Some(key.as_str()))
  }

  /// The object a path parameter names: its own name, else the segment before it.
  pub(crate) fn param_lookup(&self, segments: &[String], at: usize) -> Lookup {
    let name = segments.get(at).map_or("", |segment| param_name(segment));
    let own = if name == self.bare {
      Lookup::NotId
    } else {
      self.object_of(name)
    };
    if own.object().is_some() {
      return own;
    }
    // First in the path, or after another parameter: there is no segment to name it.
    match at.checked_sub(1).and_then(|before| segments.get(before)) {
      Some(before) if !is_param(before) && !singular(before).is_empty() => {
        Lookup::Object(singular(before))
      }
      _ => own,
    }
  }

  /// The objects an operation sits in the whole of: `/books`, `/books/count` and
  /// `/book-loans/summary` cover all books.
  pub(crate) fn collections(&self, segments: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let nexts = segments.iter().skip(1).map(Some).chain([None]);
    for (segment, next) in segments.iter().zip(nexts) {
      let object = singular(segment);
      if !is_param(segment)
        && !next.is_some_and(|next| is_param(next))
        && self.objects.contains(&object)
        && !out.contains(&object)
      {
        out.push(object);
      }
    }
    let first = camel(segments.first().map_or("", String::as_str)).to_lowercase();
    if let Some(root) = self
      .roots
      .iter()
      .find(|root| first.starts_with(&root.to_lowercase()))
    {
      if !out.contains(root) {
        out.push(root.clone());
      }
    }
    out
  }
}

/// The name of a reference.
fn named(ty: &Type) -> Option<&str> {
  match ty {
    Type::Ref(name) => Some(name),
    _ => None,
  }
}
