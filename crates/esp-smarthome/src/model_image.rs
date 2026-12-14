//! Reads the length of a packed esp-agent model in a flash partition.

use esp_agent::model::ModelError;

/// Number of bytes in the header written by esp-agent-pack 0.8.
pub const HEADER_LEN: usize = 72;

/// Returns the number of bytes to copy from the model partition.
///
/// # Errors
///
/// Returns [`ModelError::NotAModelImage`] or [`ModelError::UnsupportedVersion`] for an
/// unrecognized header, and [`ModelError::Truncated`] if the table end lies outside
/// the image bounds. [`esp_agent::model::Model::from_bytes`] validates the complete image.
pub fn image_len(header: &[u8; HEADER_LEN], partition_len: usize) -> Result<usize, ModelError> {
    if &header[..8] != b"ESPAGENT" {
        return Err(ModelError::NotAModelImage);
    }
    let field = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let version = field(8);
    if version != 3 {
        return Err(ModelError::UnsupportedVersion { found: version });
    }
    // The embedding table is the final section of a version 3 image.
    let table_offset = field(52);
    let table_len = field(56);
    let end = table_offset
        .checked_add(table_len)
        .ok_or(ModelError::Truncated)? as usize;
    if !(HEADER_LEN..=partition_len).contains(&end) {
        return Err(ModelError::Truncated);
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(version: u32, table_offset: u32, table_len: u32) -> [u8; HEADER_LEN] {
        let mut bytes = [0; HEADER_LEN];
        bytes[..8].copy_from_slice(b"ESPAGENT");
        bytes[8..12].copy_from_slice(&version.to_le_bytes());
        bytes[52..56].copy_from_slice(&table_offset.to_le_bytes());
        bytes[56..60].copy_from_slice(&table_len.to_le_bytes());
        bytes
    }

    #[test]
    fn validates_version_and_table_end() {
        for (version, offset, len, expected) in [
            (1, 80, 8, Err(ModelError::UnsupportedVersion { found: 1 })),
            (2, 80, 8, Err(ModelError::UnsupportedVersion { found: 2 })),
            (3, u32::MAX, 73, Err(ModelError::Truncated)),
            (3, 71, 0, Err(ModelError::Truncated)),
            (3, 72, 0, Ok(72)),
            (3, 80, 8, Ok(88)),
            (3, 120, 8, Ok(128)),
            (3, 120, 9, Err(ModelError::Truncated)),
        ] {
            assert_eq!(
                image_len(&header(version, offset, len), 128),
                expected,
                "version {version}, table offset {offset}, table length {len}"
            );
        }
    }

    #[test]
    fn rejects_an_erased_partition_before_allocating() {
        assert_eq!(
            image_len(&[0xff; HEADER_LEN], 128),
            Err(ModelError::NotAModelImage)
        );
    }
}
