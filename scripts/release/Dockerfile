# syntax=docker/dockerfile:1.7
#
# The Linux half of a release, built for the platform of the build
# (linux/amd64 or linux/arm64). scripts/release/build.sh drives it:
#
# - `commands` builds the syswatch command for glibc and static musl,
# - `armv5te` builds the static command for 32-bit ARM (linux/amd64 only),
# - `app` packages the desktop app with the commands of every host platform,
#   given as the `hosts` build context, and launches it on a virtual display.
#
# Ubuntu 22.04 builds for the widest glibc reach; its software Vulkan presents
# blank frames, so the app is launched on 24.04.

ARG RUST_VERSION
ARG GO_VERSION
ARG AGENT_SNIP_VERSION=1.0.0

FROM ubuntu:22.04 AS toolchain
ARG RUST_VERSION
ARG GO_VERSION
ARG TARGETARCH
RUN apt-get update \
  && apt-get install -y --no-install-recommends build-essential ca-certificates curl \
    desktop-file-utils jq libxkbcommon-dev libxkbcommon-x11-dev musl-tools pkg-config \
  && rm -rf /var/lib/apt/lists/*
ENV CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup \
  PATH=/usr/local/cargo/bin:/usr/local/go/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain "$RUST_VERSION" \
  && rustup target add "$(uname -m)-unknown-linux-musl"
RUN curl -fsSL "https://go.dev/dl/go${GO_VERSION}.linux-${TARGETARCH}.tar.gz" \
    | tar xzf - -C /usr/local
WORKDIR /src

FROM toolchain AS commands-build
# Tests run where the platform is native; emulated runs only build.
ARG TEST=1
COPY . .
RUN --mount=type=cache,id=syswatch-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=syswatch-target-linux-${TARGETARCH},target=/src/target \
  set -eu; \
  arch=$(uname -m); \
  if [ "$TEST" = 1 ]; then cargo test --locked; fi; \
  mkdir -p /out; \
  for target in "$arch-unknown-linux-gnu" "$arch-unknown-linux-musl"; do \
    cargo build --release --locked -p syswatch --target "$target"; \
    cp "target/$target/release/syswatch" "/out/syswatch-$target"; \
  done; \
  for binary in /out/*; do "$binary" --version; "$binary" --help >/dev/null; done

FROM scratch AS commands
COPY --from=commands-build /out/ /

# cross-rs's image carries the musl toolchain and the atomics libgcc provides,
# which zig's musl lacks for this target.
FROM ghcr.io/cross-rs/armv5te-unknown-linux-musleabi:0.2.5 AS armv5te-build
ARG RUST_VERSION
ENV CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain "$RUST_VERSION" \
  && rustup target add armv5te-unknown-linux-musleabi
WORKDIR /src
COPY . .
RUN --mount=type=cache,id=syswatch-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=syswatch-target-armv5te,target=/src/target \
  set -eu; \
  cargo build --release --locked -p syswatch --target armv5te-unknown-linux-musleabi; \
  mkdir -p /out; \
  cp target/armv5te-unknown-linux-musleabi/release/syswatch /out/syswatch-armv5te-unknown-linux-musleabi; \
  /qemu-runner arm /out/syswatch-armv5te-unknown-linux-musleabi --version

FROM scratch AS armv5te
COPY --from=armv5te-build /out/ /

FROM toolchain AS app-build
COPY . .
COPY --from=hosts . /hosts
RUN --mount=type=cache,id=syswatch-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=syswatch-target-linux-${TARGETARCH},target=/src/target \
    --mount=type=cache,id=syswatch-go,target=/root/go \
  set -eu; \
  target="$(uname -m)-unknown-linux-gnu"; \
  (cd crates/gui/sessions && go test -mod=readonly ./...); \
  desktop-file-validate crates/gui/packaging/syswatch.desktop; \
  cargo build --release --locked -p syswatch-gui -p syswatch-reader --target "$target"; \
  bash scripts/package-app.sh "$target" /hosts; \
  mkdir -p /out && cp dist/*.tar.gz /out/

FROM ubuntu:24.04 AS app-launch
ARG AGENT_SNIP_VERSION
ARG TARGETARCH
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates curl jq libxkbcommon-x11-0 \
    mesa-vulkan-drivers x11-utils xauth xvfb \
  && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL "https://github.com/alexgorbatchev/agent-snip/releases/download/v${AGENT_SNIP_VERSION}/agent-snip_${AGENT_SNIP_VERSION}_linux_${TARGETARCH}.tar.gz" \
    | tar xzf - -C /usr/local/bin agent-snip
COPY scripts/smoke-app.sh /smoke-app.sh
COPY --from=app-build /out/ /out/
RUN set -eu; \
  archive=$(ls /out/*.tar.gz); \
  bash /smoke-app.sh "$archive" "/out/launch-$(basename "$archive" .tar.gz).png"

FROM scratch AS app
COPY --from=app-launch /out/ /
