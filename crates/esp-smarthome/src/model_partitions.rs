//! Finds the two speech model partitions required at controller boot.

use crate::flash_map::Region;

/// Looks up the Oído acoustic and language models in the controller's partition table.
///
/// The regions come in mapping order, acoustic model first. The command model is
/// part of the firmware image and has no partition.
///
/// # Panics
///
/// Panics with the missing label and provisioning command if a partition is absent.
pub fn find(lookup: impl Fn(&str) -> Option<Region>) -> [Region; 2] {
    let required = |label| {
        lookup(label).unwrap_or_else(|| {
            panic!("missing `{label}` partition; provision the controller with `just run`")
        })
    };
    [required("oido_am"), required("oido_lm")]
}

#[cfg(test)]
mod tests {
    use super::find;
    use crate::flash_map::Region;

    #[test]
    fn returns_the_speech_regions_in_mapping_order() {
        let acoustic = Region {
            offset: 0x10000,
            len: 10,
        };
        let language = Region {
            offset: 0x20000,
            len: 20,
        };
        let partitions = find(|label| match label {
            "oido_lm" => Some(language),
            "oido_am" => Some(acoustic),
            _ => None,
        });

        assert_eq!(partitions, [acoustic, language]);
    }

    #[test]
    #[should_panic(
        expected = "missing `oido_am` partition; provision the controller with `just run`"
    )]
    fn missing_acoustic_partition_names_recovery_command() {
        find(|label| (label == "oido_lm").then_some(Region { offset: 0, len: 1 }));
    }

    #[test]
    #[should_panic(
        expected = "missing `oido_lm` partition; provision the controller with `just run`"
    )]
    fn missing_language_partition_names_recovery_command() {
        find(|label| (label == "oido_am").then_some(Region { offset: 0, len: 1 }));
    }
}
