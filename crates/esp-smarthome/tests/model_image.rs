//! Checks the partition loader's header reader against the image that esp-agent-pack writes.

use std::path::Path;

use esp_agent::model::{Encoding, Model, model};
use esp_agent_pack::pack;
use esp_smarthome::model_image::{HEADER_LEN, image_len};

static POTION: Model = model!("../../models/potion-base-2M");

#[test]
fn should_load_the_packed_command_model_by_its_header() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/potion-base-2M");
    let image = pack(&folder).unwrap();
    let header = image.first_chunk::<HEADER_LEN>().unwrap();

    // The size of the `model` partition in partitions.csv.
    assert_eq!(image_len(header, 0x80_0000), Ok(image.len()));

    let model = Model::from_bytes(image.leak()).unwrap();
    assert_eq!(model.encoding(), Encoding::F32);
    assert_eq!(model.fingerprint(), POTION.fingerprint());
}
