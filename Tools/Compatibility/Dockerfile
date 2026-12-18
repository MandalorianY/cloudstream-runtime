# Build from the standalone Runtime root.
FROM python:3.14-slim-trixie@sha256:03d49e06b761277805c529646a538515c22d7b1e2240fc62b704b0e027a2ae2e AS python
FROM python AS fixtures
WORKDIR /src
COPY Tests/Fixtures/packages.json Tests/Fixtures/
COPY scripts/fixture_inventory.py scripts/sdk_inventory.py scripts/
RUN python3.14 scripts/fixture_inventory.py --fetch

FROM rust:1.100.1-trixie@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends clang libclang-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock README.md ./
COPY Adapters/ Adapters/
COPY Bridge/ Bridge/
COPY Contracts/ Contracts/
COPY Core/ Core/
COPY Hosts/Reference/ Hosts/Reference/
COPY Libraries/ Libraries/
COPY --from=fixtures /src/Tests/Fixtures/ Tests/Fixtures/
COPY Vendor/ Vendor/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo build --locked --release -p cloudstream-runtime \
        --bin runtime-probe --example reference --example headless \
    && install -D -t /out target/release/runtime-probe \
        target/release/examples/reference target/release/examples/headless

FROM python
RUN apt-get update \
    && apt-get install -y --no-install-recommends ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && ffmpeg -hide_banner -protocols | grep -Eq '^[[:space:]]+fd[[:space:]]*$'
WORKDIR /runtime
ENV CLOUDSTREAM_SDK_DIR=/runtime/Resources/Cloudstream \
    PYTHONDONTWRITEBYTECODE=1
COPY LICENSE ./
COPY Resources/Cloudstream/*-LICENSE.txt Resources/Cloudstream/
COPY Adapters/Cloudstream/SDK/inventory.json Adapters/Cloudstream/SDK/
COPY scripts/sdk_inventory.py scripts/
RUN python3.14 scripts/sdk_inventory.py --fetch
COPY --from=build /out/ /usr/local/bin/
COPY Tools/Compatibility/ Tools/Compatibility/
COPY Tests/Conformance/platforms.json Tests/Conformance/
COPY Tests/Conformance/Runner/matrix.py Tests/Conformance/Runner/
USER 65534:65534
RUN --network=none reference && headless
CMD ["reference"]
