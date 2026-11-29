//! The bundled US English voice, `lh0`.
//!
//! [`Engine::en_us`](crate::Engine::en_us) loads both resources:
//!
//! ```
//! use picotts::Engine;
//!
//! let engine = Engine::en_us()?;
//! # drop(engine);
//! # Ok::<(), picotts::Error>(())
//! ```

use crate::Aligned;

/// Text analysis resource of the voice, from `pico/lang/en-US_ta.bin`.
pub static TEXT_ANALYSIS: &Aligned<[u8]> = &Aligned(*include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../third_party/esp-picotts/pico/lang/en-US_ta.bin"
)));

/// Signal generation resource of the voice, from `pico/lang/en-US_lh0_sg.bin`.
pub static SIGNAL_GENERATION: &Aligned<[u8]> = &Aligned(*include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../third_party/esp-picotts/pico/lang/en-US_lh0_sg.bin"
)));
