# Disposable Linux sandbox for Tidy. Runs the whole test suite as a normal user, then a
# real `tidy clean --yes` against a synthetic home directory that exists only in the
# container. Nothing here can reach the host's files.
#
#   docker build -f docker/Dockerfile -t tidy-e2e .
#   docker run --rm tidy-e2e
FROM rust:1

RUN useradd --create-home --shell /bin/bash tester \
 && mkdir -p /src /build && chown tester:tester /src /build
ENV CARGO_HOME=/build/cargo CARGO_TARGET_DIR=/build/target
WORKDIR /src
COPY --chown=tester:tester . /src
USER tester

RUN cargo test --workspace --locked \
 && cargo build --release -p tidy-cli --locked

CMD ["bash", "scripts/e2e-linux.sh"]
