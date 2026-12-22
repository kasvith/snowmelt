//! `model.json`: the model as the `model` input reads it back.

use super::{Output, Written};
use crate::Compiled;

pub(crate) struct ModelOutput;

impl Output for ModelOutput {
  fn name(&self) -> &'static str {
    "model"
  }

  fn write(&self, compiled: &Compiled, _source: &str) -> Written {
    let text = serde_json::to_string_pretty(&compiled.model).unwrap_or_default() + "\n";
    Written {
      files: vec![("model.json".into(), text)],
      warnings: Vec::new(),
    }
  }
}
