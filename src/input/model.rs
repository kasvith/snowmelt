//! The model as the `model` output writes it.

use super::{Input, Read};
use crate::model::{Http, Model, Naming};
use crate::Conventions;

pub(crate) struct ModelInput;

impl Input for ModelInput {
  fn name(&self) -> &'static str {
    "model"
  }

  fn detects(&self, text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|value| value.get("thence").is_some())
  }

  fn read(&self, text: &str, conventions: Option<&Conventions>) -> Result<Read, String> {
    let mut model: Model =
      serde_json::from_str(text).map_err(|error| format!("not a thence model: {error}"))?;
    if model.thence != 1 {
      return Err(format!("thence model {}, not 1", model.thence));
    }
    if let Some(conventions) = conventions {
      model.name = conventions.package.clone();
      model.naming = Naming {
        ids: conventions.ids.clone(),
        keys: conventions.keys.clone(),
        tenant: conventions.tenant.clone(),
      };
      for op in &mut model.operations {
        let http = &mut op.transport;
        http.prefix = Http::prefix(&http.path, &conventions.strip);
      }
    }
    Ok(Read {
      kind: format!("thence model {}", model.thence),
      model,
    })
  }
}
