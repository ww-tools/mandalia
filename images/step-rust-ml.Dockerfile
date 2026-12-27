# The Rust step image with Python and PyTorch, for products whose mandalia.json says "tools": "rust-ml".
# A step has no way to fetch packages, so what Python has is what is here.
# PyTorch from the ordinary Python registry carries NVIDIA support and also runs on the processor alone.
ARG RUST=mandalia/step-rust

# Built apart from the Rust image, so that a change of the code does not fetch PyTorch again.
FROM node:26.15.1-trixie-slim AS python
RUN apt-get update && apt-get install -y --no-install-recommends python3 python3-venv && rm -rf /var/lib/apt/lists/*
RUN python3 -m venv /opt/python && /opt/python/bin/pip install --no-cache-dir torch==2.16.0 numpy

FROM ${RUST}
USER 0
RUN apt-get update && apt-get install -y --no-install-recommends python3 && rm -rf /var/lib/apt/lists/*
COPY --from=python /opt/python /opt/python
ENV PATH=/opt/python/bin:/opt/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
USER 1000
