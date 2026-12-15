//! The esp-agent agent of the firmware, with the `µSEM` command model in the firmware image.

use esp_agent::{Agent, model};

/// The agent over the English usem-500k-en model with INT8 rows, read in place from flash.
pub static AGENT: Agent = Agent::new(model!("../../models/usem-500k-en", encoding = "int8-row"));
