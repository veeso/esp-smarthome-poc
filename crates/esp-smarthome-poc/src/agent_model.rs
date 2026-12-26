//! The esp-agent embedder of the firmware, with the `µSEM` command model in the firmware image.

use esp_agent::{Embedder, model};

/// The embedder over the English usem-500k-en model with INT8 rows, read in place from flash.
pub static EMBEDDER: Embedder =
    Embedder::new(model!("../../models/usem-500k-en", encoding = "int8-row"));
