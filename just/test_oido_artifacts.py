"""Verify that the demo and benchmark embed the Oído models."""

import sys
from pathlib import Path

controller_path, demo_path, bench_path, model_dir = map(Path, sys.argv[1:])
controller = controller_path.read_bytes()
embedded = [(path, path.read_bytes()) for path in (demo_path, bench_path)]

for filename in ("oido_v2b.tnm", "oido_v2.tlm"):
    payload = (model_dir / filename).read_bytes()
    if payload in controller:
        sys.exit(f"{controller_path} embeds {filename}")
    for path, binary in embedded:
        if payload not in binary:
            sys.exit(f"{path} is missing {filename}")
