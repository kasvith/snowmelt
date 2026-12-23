use super::objects::{placeable, Analysis, Lookup};
use crate::model::Type;

/// An id name found in a type, an argument or a path.
#[derive(Debug, Clone)]
pub(crate) struct Found {
  pub name: String,
  /// The place: `response.items[].bookId`.
  pub at: String,
  pub lookup: Lookup,
  /// The record's own `id`.
  pub own: bool,
  /// Inside a list.
  pub listed: bool,
  /// May be left out or null: a field that is not required, or anything inside one.
  pub optional: bool,
  /// A record naming what it belongs to: not a reason to refetch a query that shows it.
  pub link: bool,
  /// The named record this is the own id of, when the place holds that record itself: a copy.
  pub record: Option<String>,
}

impl Found {
  pub(crate) fn new(name: &str, at: String, lookup: Lookup) -> Found {
    Found {
      name: name.to_string(),
      at,
      lookup,
      own: false,
      listed: false,
      optional: false,
      link: false,
      record: None,
    }
  }

  pub(crate) fn object(&self) -> Option<&str> {
    self.lookup.object()
  }
}

/// Nesting deeper than this is cut.
const DEEPEST: usize = 64;
// ponytail: a type graph that fans out without a loop costs visits exponential in its depth; this
// stops it, at the price of missing ids past the budget, which a `cut` warning names.
const BUDGET: usize = 20_000;

/// What a place is under: a list, and something that may be left out or null.
#[derive(Clone, Copy)]
struct Under {
  listed: bool,
  optional: bool,
  /// One member of a union or an intersection: the place holds more or less than the member.
  mixed: bool,
}

struct Walk<'v> {
  out: Vec<Found>,
  seen: Vec<&'v str>,
  visits: usize,
  cut: bool,
}

/// Whether a walk goes into a type: a type that it does not go into loses nothing at a cut.
fn walked(ty: &Type) -> bool {
  match ty {
    Type::Ref(_) | Type::Object { .. } => true,
    // A list that says nothing of its items holds anything.
    Type::List(item) => **item != Type::Any,
    Type::Nullable(inner) => walked(inner),
    Type::Union(members) | Type::All(members) => members.iter().any(walked),
    _ => false,
  }
}

impl Analysis<'_> {
  /// 4. The id names in a type, where they are and what each names; `true` when the walk is cut.
  ///
  /// A level is a field, a list item or a member of a union or an intersection; following a
  /// reference is none.
  pub(crate) fn ids_in(&self, ty: Option<&Type>, root: &str, optional: bool) -> (Vec<Found>, bool) {
    let mut walk = Walk {
      out: Vec::new(),
      seen: Vec::new(),
      visits: 0,
      cut: false,
    };
    if let Some(ty) = ty.and_then(Type::content) {
      let under = Under {
        listed: false,
        optional,
        mixed: false,
      };
      self.walk(ty, root, None, under, 0, &mut walk);
    }
    (walk.out, walk.cut)
  }

  fn walk<'v>(
    &'v self,
    ty: &'v Type,
    at: &str,
    own: Option<&'v str>,
    under: Under,
    depth: usize,
    walk: &mut Walk<'v>,
  ) {
    if depth > DEEPEST || walk.visits >= BUDGET {
      walk.cut |= walked(ty);
      return;
    }
    walk.visits = walk.visits.saturating_add(1);
    let mark = walk.seen.len();
    self.inside(ty, at, own, under, depth, walk);
    walk.seen.truncate(mark);
  }

  /// One level: through references and nullables, into fields, items and members.
  fn inside<'v>(
    &'v self,
    ty: &'v Type,
    at: &str,
    own: Option<&'v str>,
    under: Under,
    depth: usize,
    walk: &mut Walk<'v>,
  ) {
    let deeper = depth.saturating_add(1);
    match ty {
      Type::Ref(name) => {
        if walk.seen.contains(&name.as_str()) {
          return;
        }
        walk.seen.push(name);
        let own = self.records.get(name).map(String::as_str).or(own);
        if let Some(named) = self.types.get(name.as_str()) {
          let mark = walk.out.len();
          self.inside(named, at, own, under, depth, walk);
          // Only where the place holds the record and nothing else: a member of a union shares
          // its place with other records, and an intersection adds fields to it.
          let whole = !under.mixed && matches!(named, Type::Object { .. });
          if whole && self.records.contains_key(name) {
            let id = format!("{at}.{}", self.bare);
            for found in walk.out.iter_mut().skip(mark) {
              if found.own && found.at == id {
                found.record = Some(name.clone());
              }
            }
          }
        }
      }
      Type::Nullable(inner) => self.inside(
        inner,
        at,
        own,
        Under {
          optional: true,
          ..under
        },
        depth,
        walk,
      ),
      Type::Object { fields, .. } => {
        for field in fields.iter().filter(|field| placeable(&field.name)) {
          let name = &field.name;
          let place = format!("{at}.{name}");
          let is_own = *name == self.bare;
          let optional = under.optional || !field.required || matches!(field.ty, Type::Nullable(_));
          let under = Under {
            optional,
            mixed: false,
            ..under
          };
          let lookup = match own {
            Some(object) if is_own => Lookup::Object(object.to_string()),
            _ if is_own => Lookup::NotId,
            _ => self.object_of(name),
          };
          if lookup != Lookup::NotId {
            walk.out.push(Found {
              own: is_own,
              listed: under.listed,
              optional,
              ..Found::new(name, place.clone(), lookup)
            });
          }
          self.walk(&field.ty, &place, None, under, deeper, walk);
        }
      }
      Type::List(item) => self.walk(
        item,
        &format!("{at}[]"),
        own,
        Under {
          listed: true,
          mixed: false,
          ..under
        },
        deeper,
        walk,
      ),
      Type::Union(members) | Type::All(members) => {
        // A value is one member of a union, so a field of a member may not be there.
        let optional = under.optional || matches!(ty, Type::Union(_));
        let under = Under {
          optional,
          mixed: true,
          ..under
        };
        for member in members.iter().filter(|member| walked(member)) {
          self.walk(member, at, own, under, deeper, walk);
        }
      }
      _ => {}
    }
  }
}
