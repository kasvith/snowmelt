use std::collections::{BTreeMap, BTreeSet};

use super::objects::{is_param, param_name, Analysis};
use crate::model::Type;

/// Object → the objects it links to.
pub(crate) type Links = BTreeMap<String, BTreeSet<String>>;

fn add(links: &mut Links, from: &str, to: &str) {
  if from != to {
    links
      .entry(from.to_string())
      .or_default()
      .insert(to.to_string());
  }
}

impl Analysis<'_> {
  /// 5. Links between objects: one id on a record is a belongs-to link, a list of ids a has-many.
  pub(crate) fn links(&self) -> (Links, Links) {
    let mut belongs_to = Links::new();
    let mut has_many = Links::new();
    for (name, object) in &self.records {
      let (found, _) = self.ids_in(Some(&Type::Ref(name.clone())), "record", false);
      for found in found {
        let Some(other) = found.object() else {
          continue;
        };
        if found.own {
          continue;
        }
        let table = if found.listed || self.is_many(&found.name) {
          &mut has_many
        } else {
          &mut belongs_to
        };
        add(table, object, other);
      }
    }
    // A parameter that names another object inside a path: `/members/{id}/loans/{bookId}`.
    for op in &self.model.operations {
      let segments = &op.transport.segments();
      let params: Vec<Option<String>> = segments
        .iter()
        .enumerate()
        .filter(|(_, segment)| is_param(segment))
        .map(|(at, _)| self.param_lookup(segments, at).object().map(String::from))
        .collect();
      let Some(Some(first)) = params.first() else {
        continue;
      };
      for (at, segment) in segments.iter().enumerate() {
        let name = param_name(segment);
        if !is_param(segment) || name == self.bare || self.object_of(name).object().is_none() {
          continue;
        }
        let inner = self.param_lookup(segments, at).object().map(String::from);
        let Some(inner_object) = &inner else { continue };
        if first != inner_object && params.iter().position(|p| *p == inner) > Some(0) {
          add(&mut has_many, first, inner_object);
        }
      }
    }
    (belongs_to, has_many)
  }
}
