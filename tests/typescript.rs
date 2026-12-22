//! One test per rule of the TypeScript target: how each form of schema, each operation and each
//! name is written. Each asserts the exact text.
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

fn compiled(paths: Value, schemas: Value) -> Compiled {
  let doc = json!({
    "openapi": "3.1.0",
    "info": { "title": "test", "version": "1" },
    "paths": paths,
    "components": { "schemas": schemas },
  });
  compile(&doc.to_string(), &Conventions::default()).unwrap()
}

fn file(compiled: &Compiled, path: &str) -> String {
  let files = emit(compiled, "api.json");
  files.into_iter().find(|(name, _)| name == path).unwrap().1
}

fn warnings(compiled: &Compiled, kind: &str) -> Vec<String> {
  let all = emitted(compiled, "api.json").warnings;
  let found = all.iter().find(|w| w.kind == kind);
  found.map(|w| w.items.clone()).unwrap_or_default()
}

/// The parts of `src/types.ts` after its first line, each without its line break.
fn declarations(compiled: &Compiled) -> Vec<String> {
  let types = file(compiled, "src/types.ts");
  let (_, rest) = types.split_once('\n').unwrap();
  rest
    .split("\n\n")
    .map(|part| part.trim_end().to_string())
    .collect()
}

/// The declaration of the schema `X` when it is the only one.
fn written(schema: Value) -> String {
  declarations(&compiled(json!({}), json!({ "X": schema })))[0].clone()
}

fn r(name: &str) -> Value {
  json!({ "$ref": format!("#/components/schemas/{name}") })
}

fn s() -> Value {
  json!({ "type": "string" })
}

/// The `Api` member of the one operation at `/x`.
fn member(method: &str, op: Value, schemas: Value) -> String {
  let compiled = compiled(json!({ "/x/{id}": { method: op } }), schemas);
  let api = declarations(&compiled)
    .into_iter()
    .find(|part| part.starts_with("export interface Api"))
    .unwrap();
  api
    .strip_prefix("export interface Api {\n")
    .unwrap()
    .strip_suffix("\n}")
    .unwrap()
    .to_string()
}

fn json_content(schema: Value) -> Value {
  json!({ "application/json": { "schema": schema } })
}

fn responses(schema: Value) -> Value {
  json!({ "200": { "description": "", "content": json_content(schema) } })
}

// The table of schema forms.

#[test]
fn a_component_object_with_properties_is_an_interface() {
  assert_eq!(
    written(json!({ "type": "object", "properties": { "a": s() }, "required": ["a"] })),
    "export interface X {\n  a: string;\n}"
  );
}

#[test]
fn any_other_component_schema_is_a_type() {
  assert_eq!(written(s()), "export type X = string;");
  assert_eq!(
    written(json!({ "type": "object", "properties": { "a": s() }, "nullable": true })),
    "export type X = {\n  a?: string;\n} | null;"
  );
  assert_eq!(
    written(json!({ "type": "object", "additionalProperties": s() })),
    "export type X = {\n  [key: string]: string;\n};"
  );
}

#[test]
fn a_ref_to_a_component_schema_is_its_name() {
  let compiled = compiled(
    json!({}),
    json!({
      "X": { "properties": { "y": r("Y") } },
      "Y": s(),
      "Z": r("Y"),
      "a/b~c": s(),
      "W": r("a~1b~0c"),
      "a~1b": s(),
      "V": r("a~01b"),
    }),
  );
  let parts = declarations(&compiled);
  assert_eq!(parts[0], "export interface X {\n  y?: Y;\n}");
  assert_eq!(parts[2], "export type Z = Y;");
  assert_eq!(parts[4], "export type W = a_b_c;");
  assert_eq!(parts[5], "export type a_1b = string;");
  assert_eq!(parts[6], "export type V = a_1b;");
}

#[test]
fn a_ref_to_anything_else_is_unknown_and_a_warning() {
  let compiled = compiled(
    json!({}),
    json!({ "X": { "properties": { "a": r("Y/properties/b"), "c": r("Missing") } }, "Y": s() }),
  );
  assert_eq!(
    declarations(&compiled)[0],
    "export interface X {\n  a?: unknown;\n  c?: unknown;\n}"
  );
  assert_eq!(
    warnings(&compiled, "unknown-type"),
    [
      "X/properties/a: $ref \"#/components/schemas/Y/properties/b\"",
      "X/properties/c: $ref \"#/components/schemas/Missing\"",
    ]
  );
}

#[test]
fn a_string_of_any_format_is_a_string() {
  for format in ["date-time", "binary", "uuid"] {
    assert_eq!(
      written(json!({ "type": "string", "format": format })),
      "export type X = string;"
    );
  }
}

#[test]
fn a_number_and_an_integer_are_numbers() {
  assert_eq!(
    written(json!({ "type": "number" })),
    "export type X = number;"
  );
  assert_eq!(
    written(json!({ "type": "integer" })),
    "export type X = number;"
  );
}

#[test]
fn a_boolean_is_a_boolean() {
  assert_eq!(
    written(json!({ "type": "boolean" })),
    "export type X = boolean;"
  );
}

#[test]
fn an_enum_is_a_union_of_its_literals_of_any_type() {
  assert_eq!(
    written(json!({ "type": "string", "enum": ["a", "it's", "back\\slash", 1.5, -2, true, null] })),
    "export type X = 'a' | 'it\\'s' | 'back\\\\slash' | 1.5 | -2 | true | null;"
  );
  assert_eq!(
    written(json!({ "enum": ["line\nbreak\u{2028}"] })),
    "export type X = 'line\\u000abreak\\u2028';"
  );
  assert_eq!(written(json!({ "enum": [] })), "export type X = never;");
}

#[test]
fn a_const_is_its_literal() {
  assert_eq!(written(json!({ "const": "a" })), "export type X = 'a';");
  assert_eq!(written(json!({ "const": 3 })), "export type X = 3;");
}

#[test]
fn an_array_is_a_list_with_parentheses_around_a_union_or_an_intersection() {
  let array = |items: Value| json!({ "type": "array", "items": items });
  assert_eq!(written(array(s())), "export type X = string[];");
  assert_eq!(
    written(array(json!({ "enum": ["a", "b"] }))),
    "export type X = ('a' | 'b')[];"
  );
  assert_eq!(
    written(array(json!({ "allOf": [s(), { "type": "number" }] }))),
    "export type X = (string & number)[];"
  );
  assert_eq!(
    written(array(array(json!({ "type": "boolean", "nullable": true })))),
    "export type X = (boolean | null)[][];"
  );
  assert_eq!(
    written(array(json!({ "anyOf": [s()], "allOf": [s()] }))),
    "export type X = string[];"
  );
}

#[test]
fn an_array_without_items_is_a_list_of_unknown() {
  let compiled = compiled(json!({}), json!({ "X": { "type": "array" } }));
  assert_eq!(declarations(&compiled)[0], "export type X = unknown[];");
  assert!(emitted(&compiled, "api.json").warnings.is_empty());
}

#[test]
fn an_object_lists_its_properties_by_required_and_quotes_a_name_that_is_no_identifier() {
  assert_eq!(
    written(json!({
      "properties": { "a": s(), "b-c": s(), "2d": s(), "it's": s(), "$e_1": s() },
      "required": ["a", "b-c"],
    })),
    "export interface X {\n  a: string;\n  'b-c': string;\n  '2d'?: string;\n  'it\\'s'?: string;\n  $e_1?: string;\n}"
  );
}

#[test]
fn additional_properties_that_are_a_schema_are_an_index_signature() {
  assert_eq!(
    written(json!({ "additionalProperties": { "type": "number" } })),
    "export type X = {\n  [key: string]: number;\n};"
  );
  assert_eq!(
    written(json!({ "properties": { "a": s() }, "additionalProperties": { "type": "number" } })),
    "export interface X {\n  a?: string;\n  [key: string]: unknown;\n}"
  );
}

#[test]
fn additional_properties_that_are_true_or_empty_are_unknown() {
  for extra in [json!(true), json!({})] {
    let compiled = compiled(
      json!({}),
      json!({
        "X": { "type": "object", "additionalProperties": extra },
        "Y": { "properties": { "a": s() }, "additionalProperties": extra },
      }),
    );
    let parts = declarations(&compiled);
    assert_eq!(parts[0], "export type X = {\n  [key: string]: unknown;\n};");
    assert_eq!(
      parts[1],
      "export interface Y {\n  a?: string;\n  [key: string]: unknown;\n}"
    );
    assert!(emitted(&compiled, "api.json").warnings.is_empty());
  }
}

#[test]
fn additional_properties_that_are_false_add_nothing_to_properties() {
  assert_eq!(
    written(json!({ "properties": { "a": s() }, "additionalProperties": false })),
    "export interface X {\n  a?: string;\n}"
  );
  assert_eq!(
    written(json!({ "type": "object", "additionalProperties": false })),
    "export type X = {\n  [key: string]: never;\n};"
  );
}

#[test]
fn an_object_with_neither_is_a_map_of_unknown() {
  assert_eq!(
    written(json!({ "type": "object" })),
    "export type X = {\n  [key: string]: unknown;\n};"
  );
}

#[test]
fn nested_objects_are_indented() {
  assert_eq!(
    written(
      json!({ "properties": { "a": { "properties": { "b": { "items": { "properties": { "c": s() } } } } } } })
    ),
    "export interface X {\n  a?: {\n    b?: {\n      c?: string;\n    }[];\n  };\n}"
  );
}

#[test]
fn all_of_is_an_intersection_with_a_union_in_parentheses() {
  let compiled = compiled(
    json!({}),
    json!({
      "A": s(), "B": s(), "C": s(),
      "X": { "allOf": [r("A"), { "anyOf": [r("B"), r("C")] }] },
      "Y": { "allOf": [r("A"), { "properties": { "b": r("B") } }] },
    }),
  );
  let parts = declarations(&compiled);
  assert_eq!(parts[3], "export type X = A & (B | C);");
  assert_eq!(parts[4], "export type Y = A & {\n  b?: B;\n};");
}

#[test]
fn any_of_and_one_of_are_unions() {
  assert_eq!(
    written(json!({ "anyOf": [s(), { "type": "number" }] })),
    "export type X = string | number;"
  );
  assert_eq!(
    written(json!({ "oneOf": [s(), { "type": "boolean" }, s()] })),
    "export type X = string | boolean;"
  );
}

#[test]
fn nullable_and_null_in_a_type_list_add_null_around_the_whole_type() {
  let compiled = compiled(
    json!({}),
    json!({
      "A": s(),
      "B": { "nullable": true, "allOf": [r("A")] },
      "C": { "nullable": true, "anyOf": [r("A"), { "type": "number" }] },
      "D": { "type": ["string", "null"] },
      "E": { "type": "string", "enum": ["a", null], "nullable": true },
      "F": { "type": "null" },
      "G": { "$ref": "#/components/schemas/A", "nullable": true },
    }),
  );
  assert_eq!(
    &declarations(&compiled)[1..],
    [
      "export type B = A | null;",
      "export type C = A | number | null;",
      "export type D = string | null;",
      "export type E = 'a' | null;",
      "export type F = null;",
      "export type G = A | null;",
      "export interface Api {}",
      "export type ObjectName = never;",
    ]
  );
}

#[test]
fn a_type_list_is_a_union_of_its_members() {
  assert_eq!(
    written(json!({ "type": ["string", "integer", "boolean"] })),
    "export type X = string | number | boolean;"
  );
}

#[test]
fn an_empty_schema_or_anything_else_is_unknown_and_a_warning_that_names_where() {
  let compiled = compiled(
    json!({}),
    json!({
      "X": {},
      "Y": { "type": "file" },
      "Z": { "properties": { "a": {}, "b": 5, "c/d~": { "items": { "enum": [{}] } } } },
    }),
  );
  assert_eq!(
    &declarations(&compiled)[0..3],
    [
      "export type X = unknown;",
      "export type Y = unknown;",
      "export interface Z {\n  a?: unknown;\n  b?: unknown;\n  'c/d~'?: unknown[];\n}",
    ]
  );
  assert_eq!(
    warnings(&compiled, "unknown-type"),
    [
      "X: no type",
      "Y: type \"file\"",
      "Z/properties/a: no type",
      "Z/properties/b: not a schema",
      "Z/properties/c~1d~0/items: a list or an object as a value",
    ]
  );
}

// Names.

#[test]
fn a_schema_name_that_cannot_be_used_is_cleaned_then_given_underscores_until_free() {
  let compiled = compiled(
    json!({}),
    json!({
      "my-type": s(), "my_type": s(), "Api": s(), "Api_": s(), "string": s(), "FormData": s(),
      "Request": s(), "2fa": s(), "X": { "properties": { "a": r("my-type"), "b": r("Api") } },
    }),
  );
  assert_eq!(
    &declarations(&compiled)[0..9],
    [
      "export type my_type_ = string;",
      "export type my_type = string;",
      "export type Api__ = string;",
      "export type Api_ = string;",
      "export type string_ = string;",
      "export type FormData_ = string;",
      "export type Request_ = string;",
      "export type _2fa = string;",
      "export interface X {\n  a?: my_type_;\n  b?: Api__;\n}",
    ]
  );
  assert_eq!(
    warnings(&compiled, "name-clash"),
    [
      "schema `my-type` is `my_type_`",
      "schema `Api` is `Api__`",
      "schema `string` is `string_`",
      "schema `FormData` is `FormData_`",
      "schema `Request` is `Request_`",
      "schema `2fa` is `_2fa`",
    ]
  );
}

#[test]
fn a_schema_named_like_a_type_of_the_run_time_is_renamed_and_one_named_like_an_old_type_is_not() {
  let compiled = compiled(
    json!({}),
    json!({
      "Query": s(), "Mutation": s(), "Post": s(), "ObjectName": s(),
      "Read": s(), "Save": s(), "Ask": s(), "Thing": s(),
    }),
  );
  assert_eq!(
    &declarations(&compiled)[0..8],
    [
      "export type Query_ = string;",
      "export type Mutation_ = string;",
      "export type Post_ = string;",
      "export type ObjectName_ = string;",
      "export type Read = string;",
      "export type Save = string;",
      "export type Ask = string;",
      "export type Thing = string;",
    ]
  );
  assert_eq!(
    warnings(&compiled, "name-clash"),
    [
      "schema `Query` is `Query_`",
      "schema `Mutation` is `Mutation_`",
      "schema `Post` is `Post_`",
      "schema `ObjectName` is `ObjectName_`",
    ]
  );
}

#[test]
fn maps_and_lists_use_no_global_type_so_a_schema_named_record_or_array_breaks_nothing() {
  let compiled = compiled(
    json!({}),
    json!({
      "Record": { "additionalProperties": s() },
      "Array": { "items": s() },
      "X": { "properties": { "a": { "additionalProperties": r("Array") }, "b": { "items": r("Record") } } },
    }),
  );
  let types = file(&compiled, "src/types.ts");
  assert!(types.contains("export type Record = {\n  [key: string]: string;\n};"));
  assert!(types.contains("export type Array = string[];"));
  assert!(types.contains("  a?: {\n    [key: string]: Array;\n  };\n  b?: Record[];\n"));
  assert!(!types.contains('<'), "{types}");
}

#[test]
fn aliases_that_refer_to_each_other_at_once_are_cut_and_a_loop_through_an_object_or_list_is_kept() {
  let compiled = compiled(
    json!({}),
    json!({
      "A": { "anyOf": [r("B"), s()] },
      "B": { "allOf": [r("A"), r("Node")] },
      "Self": r("Self"),
      "Node": { "properties": { "next": r("Node"), "all": { "items": r("A") } } },
      "List": { "items": r("List") },
      "Map": { "additionalProperties": r("Map"), "nullable": true },
    }),
  );
  assert_eq!(
    &declarations(&compiled)[0..6],
    [
      "export type A = unknown | string;",
      "export type B = unknown & Node;",
      "export type Self = unknown;",
      "export interface Node {\n  next?: Node;\n  all?: A[];\n}",
      "export type List = List[];",
      "export type Map = {\n  [key: string]: Map;\n} | null;",
    ]
  );
  assert_eq!(
    warnings(&compiled, "unknown-type"),
    [
      "A/anyOf/0: a loop of type aliases",
      "B/allOf/0: a loop of type aliases",
      "Self: a loop of type aliases",
    ]
  );
}

// Operations.

#[test]
fn the_input_is_flat_path_query_and_body_without_headers_or_cookies() {
  let op = json!({
    "operationId": "x",
    "parameters": [
      { "name": "id", "in": "path", "required": true, "schema": s() },
      { "name": "from", "in": "query", "schema": { "type": "integer" } },
      { "name": "to", "in": "query", "required": true, "schema": s() },
      { "name": "page-size", "in": "query", "schema": { "type": "integer" } },
      { "name": "X-Trace", "in": "header", "schema": s() },
      { "name": "session", "in": "cookie", "schema": s() },
    ],
    "requestBody": { "content": json_content(r("A")) },
    "responses": responses(r("A")),
  });
  assert_eq!(
    member("put", op, json!({ "A": s() })),
    "  x: Mutation<{\n    id: string;\n    from?: number;\n    to: string;\n    'page-size'?: number;\n    body?: A;\n  }, A>;"
  );
}

#[test]
fn a_required_body_is_required() {
  let op = json!({
    "operationId": "x",
    "requestBody": { "required": true, "content": json_content(json!({ "properties": { "a": s() } })) },
    "responses": {},
  });
  assert_eq!(
    member("patch", op, json!({})),
    "  x: Mutation<{\n    id: string | number;\n    body: {\n      a?: string;\n    };\n  }, void>;"
  );
}

#[test]
fn a_json_body_is_typed_a_multipart_body_is_form_data_and_any_other_body_is_unknown() {
  let body = |content: Value| {
    let op = json!({
      "operationId": "x",
      "parameters": [{ "name": "id", "in": "path", "schema": s() }],
      "requestBody": { "required": true, "content": content },
      "responses": {},
    });
    member("post", op, json!({}))
  };
  let typed = |ty: &str| format!("  x: Post<{{\n    id: string;\n    body: {ty};\n  }}, void>;");
  assert_eq!(
    body(
      json!({ "application/xml": { "schema": s() }, "application/json": { "schema": { "type": "number" } } })
    ),
    typed("number")
  );
  assert_eq!(
    body(json!({ "multipart/form-data": { "schema": { "properties": { "file": s() } } } })),
    typed("FormData")
  );
  assert_eq!(
    body(json!({ "application/octet-stream": { "schema": s() } })),
    typed("unknown")
  );
}

#[test]
fn the_response_is_the_first_2xx_json_schema_else_unknown_for_other_content_else_void() {
  let member_for = |responses: Value| {
    let op = json!({ "operationId": "x", "responses": responses });
    member("delete", op, json!({}))
  };
  let typed = |ty: &str| format!("  x: Mutation<{{\n    id: string | number;\n  }}, {ty}>;");
  let content = |media: &str, schema: Value| json!({ "description": "", "content": { media: { "schema": schema } } });
  assert_eq!(
    member_for(json!({
      "201": content("application/json", s()),
      "200": content("text/csv", s()),
      "204": { "description": "" },
    })),
    typed("string")
  );
  assert_eq!(
    member_for(
      json!({ "200": content("application/pdf", s()), "400": content("application/json", s()) })
    ),
    typed("unknown")
  );
  assert_eq!(
    member_for(json!({ "204": { "description": "" }, "400": content("application/json", s()) })),
    typed("void")
  );
  assert_eq!(
    member_for(json!({ "200": { "description": "", "content": {} } })),
    typed("void")
  );
}

#[test]
fn a_get_with_no_response_is_a_query_of_unknown_and_is_warned_like_a_mutation_with_none() {
  let csv = json!({ "200": { "description": "", "content": { "text/csv": {} } } });
  let compiled = compiled(
    json!({
      "/a": {
        "get": { "operationId": "query", "responses": { "204": { "description": "" } } },
        "put": { "operationId": "mutation", "responses": {} },
      },
      "/b": { "get": { "operationId": "csv", "responses": csv } },
    }),
    json!({}),
  );
  assert_eq!(
    declarations(&compiled)[1],
    "export interface Api {\n  query(): Query<unknown>;\n  mutation: Mutation<void, void>;\n  csv(): Query<unknown>;\n}"
  );
  assert_eq!(warnings(&compiled, "no-response"), ["GET /a", "PUT /a"]);
  assert!(summary(&compiled)
    .contains("\nwarning[no-response]      2 operations describe no response\n    GET /a\n"));
  assert!(file(&compiled, "REPORT.md").contains(
    "## warning[no-response]: 2 operations describe no response\n\n\
     1 query is typed unknown; 1 mutation carries no id in its response.\n\n- GET /a\n- PUT /a\n"
  ));
}

#[test]
fn a_path_parameter_with_no_schema_is_a_string_or_a_number_with_a_warning() {
  let op = json!({
    "operationId": "x",
    "parameters": [{ "name": "q", "in": "query" }],
    "responses": responses(s()),
  });
  let compiled = compiled(json!({ "/a/{id}": { "get": op } }), json!({}));
  assert_eq!(
    declarations(&compiled)[1],
    "export interface Api {\n  x(input: {\n    id: string | number;\n    q?: unknown;\n  }): Query<string>;\n}"
  );
  assert_eq!(
    warnings(&compiled, "unknown-type"),
    [
      "x path/id: no schema, so string | number",
      "x query/q: no schema"
    ]
  );
}

#[test]
fn every_name_in_braces_is_a_path_argument_even_inside_a_segment() {
  let compiled = compiled(
    json!({ "/a/{id}.{ext}": { "get": { "operationId": "x", "responses": responses(s()) } } }),
    json!({}),
  );
  assert_eq!(
    declarations(&compiled)[1],
    "export interface Api {\n  x(input: {\n    id: string | number;\n    ext: string | number;\n  }): Query<string>;\n}"
  );
}

#[test]
fn a_name_in_braces_never_spans_a_slash_or_a_brace() {
  let compiled = compiled(
    json!({ "/{/a/{b{id}": { "get": { "operationId": "x", "responses": responses(s()) } } }),
    json!({}),
  );
  assert_eq!(
    declarations(&compiled)[1],
    "export interface Api {\n  x(input: {\n    id: string | number;\n  }): Query<string>;\n}"
  );
}

#[test]
fn a_get_is_a_method_whose_input_is_optional_when_no_field_is_required() {
  let get = |parameters: Value| {
    let compiled = compiled(
      json!({ "/x": { "get": { "operationId": "x", "parameters": parameters, "responses": responses(s()) } } }),
      json!({}),
    );
    declarations(&compiled)[1].clone()
  };
  assert_eq!(
    get(json!([])),
    "export interface Api {\n  x(): Query<string>;\n}"
  );
  assert_eq!(
    get(json!([{ "name": "q", "in": "query", "schema": s() }])),
    "export interface Api {\n  x(input?: {\n    q?: string;\n  }): Query<string>;\n}"
  );
  assert_eq!(
    get(json!([{ "name": "q", "in": "query", "required": true, "schema": s() }])),
    "export interface Api {\n  x(input: {\n    q: string;\n  }): Query<string>;\n}"
  );
}

#[test]
fn a_post_is_a_post_and_a_put_patch_or_delete_a_mutation_with_void_or_optional_input() {
  let compiled = compiled(
    json!({
      "/a": {
        "post": { "operationId": "post", "responses": {} },
        "put": { "operationId": "put", "responses": {}, "parameters": [{ "name": "q", "in": "query", "schema": s() }] },
        "patch": { "operationId": "patch", "responses": {} },
        "delete": { "operationId": "remove", "responses": {} },
      },
    }),
    json!({}),
  );
  assert_eq!(
    declarations(&compiled),
    [
      "import type { Mutation, Post } from './runtime';",
      "export interface Api {\n  post: Post<void, void>;\n  put: Mutation<{\n    q?: string;\n  } | void, void>;\n  patch: Mutation<void, void>;\n  remove: Mutation<void, void>;\n}",
      "export type ObjectName = never;",
    ]
  );
}

#[test]
fn an_operation_whose_input_cannot_be_flat_is_left_out_with_a_warning() {
  let query = |name: &str| json!({ "name": name, "in": "query", "schema": s() });
  let compiled = compiled(
    json!({
      "/a/{id}": { "get": { "operationId": "clash", "parameters": [query("id")], "responses": {} } },
      "/b/{body}": { "get": { "operationId": "inPath", "responses": {} } },
      "/c": {
        "get": { "operationId": "inQuery", "parameters": [query("body")], "responses": {} },
        "post": { "operationId": "kept", "responses": {} },
      },
    }),
    json!({}),
  );
  assert_eq!(
    declarations(&compiled)[1],
    "export interface Api {\n  kept: Post<void, void>;\n}"
  );
  assert_eq!(
    file(&compiled, "src/operations.ts"),
    "// Generated by snowmelt from api.json. Do not edit.\nimport type { Operations } from './runtime';\n\nexport const operations = {\n  kept: ['POST', '/c'],\n} as const satisfies Operations;\n"
  );
  assert_eq!(
    warnings(&compiled, "name-clash"),
    [
      "GET /a/{id} is left out: `id` is a path and a query parameter",
      "GET /b/{body} is left out: a parameter is named `body`",
      "GET /c is left out: a parameter is named `body`",
    ]
  );
  assert_eq!(
    compiled.plan.queries.keys().collect::<Vec<_>>(),
    Vec::<&String>::new()
  );
  assert_eq!(compiled.plan.mutations.keys().collect::<Vec<_>>(), ["kept"]);
  assert_eq!(warnings(&compiled, "no-response"), ["POST /c"]);
}

#[test]
fn a_repeated_parameter_is_written_once() {
  let op = json!({
    "operationId": "x",
    "parameters": [
      { "name": "q", "in": "query", "required": true, "schema": s() },
      { "name": "q", "in": "query", "schema": { "type": "number" } },
    ],
    "responses": {},
  });
  let compiled = compiled(json!({ "/a/{id}/b/{id}": { "get": op } }), json!({}));
  assert_eq!(
    declarations(&compiled)[1],
    "export interface Api {\n  x(input: {\n    id: string | number;\n    q: string;\n  }): Query<unknown>;\n}"
  );
}

#[test]
fn an_operation_named_new_is_quoted_so_it_stays_a_method() {
  let compiled = compiled(
    json!({ "/a": { "get": { "operationId": "new", "responses": {} } } }),
    json!({}),
  );
  assert_eq!(
    declarations(&compiled)[1],
    "export interface Api {\n  'new'(): Query<unknown>;\n}"
  );
}

#[test]
fn object_name_is_the_union_of_the_objects_or_never() {
  let compiled = compiled(
    json!({ "/wallets/{id}": { "get": { "operationId": "a", "responses": {} } }, "/o'k/{id}": { "get": { "operationId": "b", "responses": {} } } }),
    json!({}),
  );
  assert_eq!(
    declarations(&compiled).last().unwrap(),
    "export type ObjectName =\n  | 'o\\'k'\n  | 'wallet';"
  );
}

// The other files.

#[test]
fn each_generated_file_starts_with_the_file_name_of_the_definition() {
  let compiled = compiled(json!({}), json!({}));
  let files = emit(&compiled, "/home/someone/api\nspec.json");
  for (path, text) in &files {
    if path.ends_with(".ts") && path != "src/runtime.ts" {
      assert!(
        text.starts_with("// Generated by snowmelt from api_spec.json. Do not edit.\n"),
        "{path}"
      );
    }
  }
  let names: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
  assert_eq!(
    names,
    [
      "plan.json",
      "REPORT.md",
      "package.json",
      "src/types.ts",
      "src/operations.ts",
      "src/plan.ts",
      "src/runtime.ts",
      "src/index.ts",
    ]
  );
}

#[test]
fn the_run_time_is_copied_byte_for_byte() {
  let runtime = std::fs::read_to_string(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/runtime/typescript-tanstack/runtime.ts"
  ))
  .unwrap();
  assert_eq!(
    file(&compiled(json!({}), json!({})), "src/runtime.ts"),
    runtime
  );
}

#[test]
fn package_json_has_the_package_name_and_query_core_as_a_peer() {
  let doc = json!({ "openapi": "3.0.0", "paths": {} }).to_string();
  let conventions = Conventions::from_toml("package = '@x/data'").unwrap();
  let compiled = compile(&doc, &conventions).unwrap();
  assert_eq!(
    file(&compiled, "package.json"),
    "{\n  \"name\": \"@x/data\",\n  \"private\": true,\n  \"type\": \"module\",\n  \"exports\": {\n    \".\": \"./src/index.ts\"\n  },\n  \"peerDependencies\": {\n    \"@tanstack/query-core\": \"^5.101.0\"\n  }\n}\n"
  );
}

#[test]
fn a_key_named_proto_is_written_so_it_stays_a_key() {
  let compiled = compiled(
    json!({ "/a/{id}": { "get": { "operationId": "__proto__", "responses": {} } } }),
    json!({}),
  );
  assert!(file(&compiled, "src/operations.ts").contains("  ['__proto__']: ['GET', '/a/{id}'],\n"));
  let plan = file(&compiled, "src/plan.ts");
  assert!(
    plan.contains("  queries: {\n    ['__proto__']: {\n"),
    "{plan}"
  );
}

#[test]
fn only_the_run_time_and_package_json_name_tanstack() {
  for name in ["library.json", "petstore.json", "odd.json"] {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let files = emit(&compile(&text, &Conventions::default()).unwrap(), name);
    for (path, text) in files {
      let named = text.to_lowercase().contains("tanstack");
      let allowed = path == "src/runtime.ts" || path == "package.json";
      assert_eq!(named, allowed, "{name}: {path}");
    }
  }
}
