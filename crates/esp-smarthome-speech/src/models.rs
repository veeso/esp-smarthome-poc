//! Oído model validation and decoder setup errors.

use core::fmt;

use sha2::{Digest as _, Sha256};

/// Why the speech engine cannot be set up.
#[derive(Debug)]
pub enum LoadError {
    /// The acoustic model bytes are not a valid model.
    AcousticModel(oido::ModelError),
    /// The language model bytes are not a valid model.
    LanguageModel(oido::LanguageModelError),
    /// The decoder cannot be set up, for example because the heap is too small.
    Decoder(oido::TranscribeError),
}

impl LoadError {
    /// Returns whether writing the models again with `just run` fixes the error.
    #[must_use]
    pub const fn is_fixed_by_flashing(&self) -> bool {
        matches!(
            self,
            Self::AcousticModel(_)
                | Self::LanguageModel(_)
                | Self::Decoder(oido::TranscribeError::VocabularyMismatch { .. })
        )
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AcousticModel(error) => write!(f, "the acoustic model is invalid: {error}"),
            Self::LanguageModel(error) => write!(f, "the language model is invalid: {error}"),
            Self::Decoder(oido::TranscribeError::OutOfMemory) => {
                f.write_str("the decoder does not fit in the heap")
            }
            Self::Decoder(error) => write!(f, "cannot initialize the decoder: {error}"),
        }
    }
}

/// Identifies a pinned Oído payload in the controller partition table.
#[derive(Debug, Clone, Copy)]
pub enum FlashModel {
    /// The pinned Oído v2B acoustic model.
    Acoustic,
    /// The pinned Oído v2 language model.
    Language,
}

impl FlashModel {
    /// Borrows the payload in its original flash mapping.
    ///
    /// Returns `None` if the partition is too short or the payload differs from the
    /// SHA-256 digest of the pinned download. Bytes after the payload are ignored.
    #[must_use]
    pub fn payload(self, partition: &[u8]) -> Option<&[u8]> {
        let (len, digest) = match self {
            Self::Acoustic => (
                5_931_424,
                [
                    0x9e, 0x8b, 0x40, 0x91, 0x3f, 0x53, 0x2f, 0xb4, 0x4b, 0x71, 0x6a, 0x1f, 0x88,
                    0x2f, 0x38, 0xb3, 0xb2, 0x1e, 0x22, 0x07, 0x13, 0xe4, 0x17, 0x89, 0x9a, 0xba,
                    0x32, 0xac, 0xe8, 0xc3, 0x50, 0x66,
                ],
            ),
            Self::Language => (
                1_288_852,
                [
                    0x83, 0x29, 0xa4, 0xc9, 0x49, 0x92, 0x65, 0x3f, 0x6d, 0x15, 0x92, 0xbe, 0x1d,
                    0x77, 0x47, 0xf2, 0xd3, 0x00, 0x94, 0x73, 0x76, 0x7d, 0x0d, 0x25, 0xc8, 0x1c,
                    0x17, 0xa7, 0x2a, 0xf9, 0x12, 0x83,
                ],
            ),
        };
        let data = partition.get(..len)?;
        (Sha256::digest(data)[..] == digest).then_some(data)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use alloc::string::ToString as _;
    use std::fs;
    use std::path::Path;

    use super::{FlashModel, LoadError};

    #[test]
    fn mapped_payload_excludes_partition_padding_and_rejects_interrupted_writes() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/oido");
        for (model, file, capacity) in [
            (FlashModel::Acoustic, "oido_v2b.tnm", 6 << 20),
            (FlashModel::Language, "oido_v2.tlm", 2 << 20),
        ] {
            let mut partition = fs::read(directory.join(file)).unwrap();
            let len = partition.len();
            assert!(model.payload(&partition[..len - 1]).is_none(), "{file}");
            partition.resize(capacity, 0xff);
            let payload = model.payload(&partition).unwrap();
            assert_eq!(payload.len(), len);
            assert_eq!(payload.as_ptr(), partition.as_ptr());
            partition[65_536..].fill(0xff);
            assert!(model.payload(&partition).is_none(), "{file}");
        }
    }

    #[test]
    fn vocabulary_mismatch_requires_reflashing() {
        let error = LoadError::Decoder(oido::TranscribeError::VocabularyMismatch {
            model: 1025,
            language_model: 1,
        });
        assert!(error.is_fixed_by_flashing());
        assert!(!error.to_string().contains("heap"));
    }

    #[test]
    fn decoder_allocation_failure_reports_the_heap() {
        let error = LoadError::Decoder(oido::TranscribeError::OutOfMemory);
        assert!(!error.is_fixed_by_flashing());
        assert!(error.to_string().contains("heap"));
    }
}
