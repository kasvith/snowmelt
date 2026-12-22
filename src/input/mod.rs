//! Each kind of description the tool reads, and the list `--format` chooses from.

mod model;
mod openapi;

use crate::model::Model;
use crate::Conventions;

/// One kind of description.
pub trait Input: Sync {
  /// The name `--format` takes: `openapi`.
  fn name(&self) -> &'static str;
  /// Whether a text is of this kind, to choose one when `--format` is left out.
  fn detects(&self, text: &str) -> bool;
  /// The model of a description, with the warnings that belong to reading it. Conventions that
  /// are given override what the description says of them. `compile` checks the model after.
  fn read(&self, text: &str, conventions: Option<&Conventions>) -> Result<Read, String>;
}

pub struct Read {
  pub model: Model,
  /// What was read, for the summary: `OpenAPI 3.0.0`.
  pub kind: String,
}

/// Every input. The first reads a text that no input detects, so its errors say what is wrong.
pub const INPUTS: [&dyn Input; 2] = [&openapi::OpenApi, &model::ModelInput];
