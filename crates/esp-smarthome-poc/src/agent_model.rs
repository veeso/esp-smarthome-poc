//! The µSEM command model, embedded in the firmware image.

use esp_agent::model::{Model, model};

/// The English usem-500k-en model with INT8 rows, read in place from flash.
pub static USEM: Model = model!("../../models/usem-500k-en", encoding = "int8-row");
