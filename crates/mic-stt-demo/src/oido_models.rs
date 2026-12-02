//! The Oído models that the demo and its bench example embed in the firmware.

/// The acoustic model.
pub static ACOUSTIC_MODEL: &oido::Aligned<[u8]> = oido::include_aligned_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../models/oido/oido_v2b.tnm"
));

/// The language model.
pub static LANGUAGE_MODEL: &oido::Aligned<[u8]> = oido::include_aligned_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../models/oido/oido_v2.tlm"
));
