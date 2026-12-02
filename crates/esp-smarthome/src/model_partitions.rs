//! Finds the three model partitions required at controller boot.

use crate::flash_map::Region;

/// Flash locations of the controller's command and speech models.
#[derive(Debug)]
pub struct ModelPartitions {
    /// Packed command model copied into PSRAM.
    pub command: Region,
    /// Oído acoustic and language models, in mapping order.
    pub speech: [Region; 2],
}

/// Looks up each required model in the controller's partition table.
///
/// # Panics
///
/// Panics with the missing label and provisioning command if a partition is absent.
pub fn find(lookup: impl Fn(&str) -> Option<Region>) -> ModelPartitions {
    let required = |label| {
        lookup(label).unwrap_or_else(|| {
            panic!("missing `{label}` partition; provision the controller with `just run`")
        })
    };
    ModelPartitions {
        command: required("model"),
        speech: [required("oido_am"), required("oido_lm")],
    }
}

#[cfg(test)]
mod tests {
    use super::find;
    use crate::flash_map::Region;

    #[test]
    fn assigns_each_model_its_labeled_region() {
        let command = Region {
            offset: 0x30000,
            len: 30,
        };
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
            "model" => Some(command),
            "oido_am" => Some(acoustic),
            _ => None,
        });

        assert_eq!(partitions.command, command);
        assert_eq!(partitions.speech, [acoustic, language]);
    }

    #[test]
    #[should_panic(
        expected = "missing `oido_am` partition; provision the controller with `just run`"
    )]
    fn missing_acoustic_partition_names_recovery_command() {
        find(|label| {
            ["model", "oido_lm"]
                .contains(&label)
                .then_some(Region { offset: 0, len: 1 })
        });
    }

    #[test]
    #[should_panic(
        expected = "missing `oido_lm` partition; provision the controller with `just run`"
    )]
    fn missing_language_partition_names_recovery_command() {
        find(|label| {
            ["model", "oido_am"]
                .contains(&label)
                .then_some(Region { offset: 0, len: 1 })
        });
    }
}
