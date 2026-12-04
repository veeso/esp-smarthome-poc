//! Reads the length of a packed esp-agent model in a flash partition.

use esp_agent::ModelError;

/// Number of bytes in the header written by esp-agent-pack 0.5.
pub const HEADER_LEN: usize = 48;

/// Returns the number of bytes to copy from the model partition.
///
/// # Errors
///
/// Returns [`ModelError::NotAModelImage`] or [`ModelError::UnsupportedVersion`] for an
/// unrecognized header, and [`ModelError::Truncated`] if the table end lies outside
/// the image bounds. [`esp_agent::Model::from_bytes`] validates the complete image.
pub fn image_len(header: &[u8; HEADER_LEN], partition_len: usize) -> Result<usize, ModelError> {
    if &header[..8] != b"ESPAGENT" {
        return Err(ModelError::NotAModelImage);
    }
    let field = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let version = field(8);
    if version != 1 {
        return Err(ModelError::UnsupportedVersion { found: version });
    }
    // The embedding table is the final section of a version 1 image.
    let table_offset = field(36);
    let table_len = field(40);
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
        bytes[36..40].copy_from_slice(&table_offset.to_le_bytes());
        bytes[40..44].copy_from_slice(&table_len.to_le_bytes());
        bytes
    }

    #[test]
    fn validates_version_and_table_end() {
        for (version, offset, len, expected) in [
            (2, 64, 8, Err(ModelError::UnsupportedVersion { found: 2 })),
            (1, u32::MAX, 65, Err(ModelError::Truncated)),
            (1, 47, 0, Err(ModelError::Truncated)),
            (1, 48, 0, Ok(48)),
            (1, 64, 8, Ok(72)),
            (1, 120, 8, Ok(128)),
            (1, 120, 9, Err(ModelError::Truncated)),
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
