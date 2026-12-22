//! Each target the tool writes, and the list `--target` chooses from.

mod model;
mod typescript;
mod typescript_tanstack;

use crate::{Compiled, Warning};

/// One target. It owns everything about its language: reserved words, renames, its fixed
/// run-time file and its warnings. `plan.json` and `REPORT.md` are written for every target.
pub trait Output: Sync {
  /// The name `--target` takes.
  fn name(&self) -> &'static str;
  /// The files by path inside the output folder, with the warnings that belong to writing them.
  /// `source` is the description's file name.
  fn write(&self, compiled: &Compiled, source: &str) -> Written;
}

pub struct Written {
  pub files: Vec<(String, String)>,
  pub warnings: Vec<Warning>,
}

/// Every output. The first is the default.
pub const OUTPUTS: [&dyn Output; 2] = [
  &typescript_tanstack::TypeScriptTanStack,
  &model::ModelOutput,
];
