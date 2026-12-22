//! TypeScript types from model types: names, declarations and the text of a type. It knows
//! nothing of a run time, so every TypeScript style can use it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::model::{identifier, Field, Model, Type};

/// Keywords and the global types a declaration may use: no named type takes one of them.
const KEYWORDS: &str = "as break case catch class const continue debugger default delete do else
  enum export extends false finally for function if import in instanceof new null return super
  switch this throw true try typeof var void while with implements interface let package private
  protected public static yield await any bigint boolean never number object string symbol
  undefined unknown FormData";

/// How a type binds, for the parentheses around it.
#[derive(Clone, Copy, PartialEq)]
enum Form {
  Atom,
  /// `{ … }`.
  Object,
  Union,
  And,
}

pub(crate) struct Ts {
  pub text: String,
  form: Form,
}

fn atom(text: impl Into<String>) -> Ts {
  Ts {
    text: text.into(),
    form: Form::Atom,
  }
}

/// `A | B` or `A & B`, each part once. A union of nothing is `never`.
fn join(parts: Vec<Ts>, form: Form) -> Ts {
  let mut seen = BTreeSet::new();
  let mut unique: Vec<Ts> = parts
    .into_iter()
    .filter(|part| seen.insert(part.text.clone()))
    .collect();
  if unique.len() < 2 {
    return unique.pop().unwrap_or_else(|| atom("never"));
  }
  let texts: Vec<String> = unique
    .into_iter()
    .map(|part| match (form, part.form) {
      (Form::And, Form::Union) => format!("({})", part.text),
      _ => part.text,
    })
    .collect();
  let separator = if form == Form::And { " & " } else { " | " };
  Ts {
    text: texts.join(separator),
    form,
  }
}

/// `{`, a line for each field one level in, then `}`.
pub(crate) fn block(fields: &[String], indent: usize) -> String {
  let inner = "  ".repeat(indent.saturating_add(1));
  let mut text = String::from("{\n");
  for field in fields {
    text.push_str(&inner);
    text.push_str(field);
    text.push('\n');
  }
  text.push_str(&"  ".repeat(indent));
  text.push('}');
  text
}

/// A single-quoted string literal.
pub(crate) fn quote(text: &str) -> String {
  let mut out = String::from("'");
  for c in text.chars() {
    match c {
      '\'' | '\\' => {
        out.push('\\');
        out.push(c);
      }
      c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
        out.push_str(&format!("\\u{:04x}", u32::from(c)));
      }
      c => out.push(c),
    }
  }
  out.push('\'');
  out
}

/// A property name: as it is when it is an identifier, else quoted.
pub(crate) fn key(name: &str) -> String {
  if identifier(name) == name {
    name.to_string()
  } else {
    quote(name)
  }
}

/// The named types of a model in TypeScript.
pub(crate) struct Types<'m> {
  model: &'m Model,
  /// Named type → the name it is written as.
  names: BTreeMap<&'m str, String>,
}

impl<'m> Types<'m> {
  /// `reserved` are the names the files of a style declare or import beside the types. Also a
  /// `name-clash` line for each type written under another name; a name that needs no change
  /// keeps it, whatever comes before it.
  pub(crate) fn new(model: &'m Model, reserved: &[&str]) -> (Types<'m>, Vec<String>) {
    let taken =
      |name: &str| KEYWORDS.split_whitespace().any(|word| word == name) || reserved.contains(&name);
    let fits = |name: &str| identifier(name) == name && !taken(name);
    let all = || model.types.iter().map(|named| named.name.as_str());
    let mut used: BTreeSet<String> = all().filter(|name| fits(name)).map(String::from).collect();
    let mut names = BTreeMap::new();
    let mut clashes = Vec::new();
    for name in all() {
      if fits(name) {
        names.insert(name, name.to_string());
        continue;
      }
      let mut free = identifier(name);
      while taken(&free) || used.contains(&free) {
        free.push('_');
      }
      clashes.push(format!("schema `{name}` is `{free}`"));
      used.insert(free.clone());
      names.insert(name, free);
    }
    (Types { model, names }, clashes)
  }

  /// `export interface Name { … }` for a record, else `export type Name = …;`, each in order.
  pub(crate) fn declarations(&self) -> Vec<String> {
    let model = self.model;
    model
      .types
      .iter()
      .map(|named| {
        let name = self.name(&named.name);
        let text = self.ty(&named.ty, 0).text;
        if matches!(named.ty, Type::Object { .. }) {
          format!("export interface {name} {text}\n")
        } else {
          format!("export type {name} = {text};\n")
        }
      })
      .collect()
  }

  fn name<'n>(&'n self, name: &'n str) -> &'n str {
    self.names.get(name).map_or(name, String::as_str)
  }

  /// `name?: type;` for each field. `indent` is the level of the line the block starts on.
  pub(crate) fn fields(&self, fields: &[Field], indent: usize) -> Vec<String> {
    fields
      .iter()
      .map(|field| {
        let mark = if field.required { "" } else { "?" };
        let ty = self.ty(&field.ty, indent.saturating_add(1));
        format!("{}{mark}: {};", key(&field.name), ty.text)
      })
      .collect()
  }

  /// The text of a type. `indent` is the level of the line it starts on.
  pub(crate) fn ty(&self, ty: &Type, indent: usize) -> Ts {
    match ty {
      Type::String => atom("string"),
      Type::Integer | Type::Number => atom("number"),
      Type::Boolean => atom("boolean"),
      Type::Null => atom("null"),
      Type::Literal(Value::String(text)) => atom(quote(text)),
      Type::Literal(value) => atom(value.to_string()),
      Type::Any | Type::Unknown | Type::Opaque(_) => atom("unknown"),
      Type::Form(_) => atom("FormData"),
      Type::Ref(name) => atom(self.name(name)),
      Type::List(item) => {
        let item = self.ty(item, indent);
        match item.form {
          Form::Union | Form::And => atom(format!("({})[]", item.text)),
          Form::Atom | Form::Object => atom(format!("{}[]", item.text)),
        }
      }
      Type::Map(rest) => self.object(&[], Some(rest), indent),
      Type::Object { fields, rest } => self.object(fields, rest.as_deref(), indent),
      Type::Nullable(inner) => join(vec![self.ty(inner, indent), atom("null")], Form::Union),
      Type::Union(members) => self.join(members, Form::Union, indent),
      Type::All(members) => self.join(members, Form::And, indent),
    }
  }

  fn join(&self, members: &[Type], form: Form, indent: usize) -> Ts {
    let parts = members.iter().map(|member| self.ty(member, indent));
    join(parts.collect(), form)
  }

  fn object(&self, fields: &[Field], rest: Option<&Type>, indent: usize) -> Ts {
    let mut lines = self.fields(fields, indent);
    if let Some(rest) = rest {
      let rest = self.ty(rest, indent.saturating_add(1));
      lines.push(format!("[key: string]: {};", rest.text));
    }
    Ts {
      text: block(&lines, indent),
      form: Form::Object,
    }
  }
}
