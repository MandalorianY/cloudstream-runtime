# Build from the standalone Runtime root.
FROM python:3.14-slim-trixie@sha256:03d49e06b761277805c529646a538515c22d7b1e2240fc62b704b0e027a2ae2e AS python
# Google publishes the Linux resource compiler for x86-64.
FROM --platform=linux/amd64 eclipse-temurin:21-jdk-noble@sha256:a14f6874e06bff96fbb3eba067a30fdb3581cf6ec59e1666b0e32b8635242138 AS fixture-tools
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl python3 unzip \
    && rm -rf /var/lib/apt/lists/*
ENV ANDROID_HOME=/opt/android
RUN mkdir -p "$ANDROID_HOME/build-tools/37.0.0" "$ANDROID_HOME/platforms" \
    && cd /tmp \
    && curl -fsSLo build-tools.zip https://dl.google.com/android/repository/build-tools_r37_linux.zip \
    && curl -fsSLo platform.zip https://dl.google.com/android/repository/platform-36_r02.zip \
    && printf '%s\n' \
      '01af179347cbcd9c208b7f8171f7b21f6dd1d2f85bcd15e88caa51d5d7b86060  build-tools.zip' \
      '37607369a28c5b640b3a7998868d45898ebcb777565a0e85f9acf36f29631d2e  platform.zip' \
      | sha256sum -c - \
    && unzip -q build-tools.zip android-37.0/d8 android-37.0/lib/d8.jar android-37.0/aapt2 \
    && cp -R android-37.0/. "$ANDROID_HOME/build-tools/37.0.0/" \
    && unzip -q platform.zip android-36/android.jar -d "$ANDROID_HOME/platforms" \
    && rm -rf build-tools.zip platform.zip android-37.0

FROM fixture-tools AS fixtures
WORKDIR /src
COPY Tests/Sources/ Tests/Sources/
COPY Tests/Fixtures/packages.json Tests/Fixtures/
COPY scripts/fixture_inventory.py scripts/android_sdk.py scripts/build-*-fixture*.sh scripts/
RUN --network=none python3 scripts/fixture_inventory.py --build

FROM scratch AS fixture-bundle
COPY --from=fixtures /src/Tests/Fixtures/*.apk /src/Tests/Fixtures/*.cs3 /src/Tests/Fixtures/*.dex /src/Tests/Fixtures/.built-fixtures.json /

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
COPY --from=fixture-bundle / Tests/Fixtures/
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
