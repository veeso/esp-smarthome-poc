# Build the release firmware and check which binaries embed the pinned Oído models.
[group('test')]
test_oido_artifacts: (build_s3 "--release --bins --example oido-bench")
  python3 -E just/test_oido_artifacts.py \
    "${CARGO_TARGET_DIR:-target}/xtensa-esp32s3-none-elf/release/{{ firmware }}" \
    "${CARGO_TARGET_DIR:-target}/xtensa-esp32s3-none-elf/release/{{ mic_demo }}" \
    "${CARGO_TARGET_DIR:-target}/xtensa-esp32s3-none-elf/release/examples/oido-bench" \
    "{{ oido_assets_dir }}"

# Run the unit, integration, and documentation tests on this computer.
[group('test')]
test args="" doc_args="": download_agent_model _download_oido_models
  python3 -E just/test_controller_flash.py
  {{ host_cargo }} nextest run --locked {{ host_packages }} --all-targets --target host-tuple {{ args }}
  {{ host_cargo }} test --locked {{ host_libraries }} --features esp-smarthome-hw/mock --doc --target host-tuple {{ doc_args }}

# Generate an LCOV coverage report of the tests.
# cargo-llvm-cov does not resolve the `host-tuple` alias, so it gets the real triple.
[doc("Generate an LCOV coverage report of the tests.")]
[group('test')]
coverage output="lcov.info": download_agent_model _download_oido_models
  {{ host_cargo }} llvm-cov nextest --locked {{ host_packages }} --all-targets --target "$(rustc +{{ host_toolchain }} --print host-tuple)" --lcov --output-path {{ output }}
