# syntax=docker/dockerfile:1.7
# ==============================================================================
# Stage 1: Chef - Dependency Caching Layer
# Multi-arch: supports linux/amd64 and linux/arm64 (Graviton, Apple Silicon)
# ==============================================================================
FROM --platform=$BUILDPLATFORM lukemathwalker/cargo-chef:latest-rust-1.93-bookworm@sha256:1b3265ad4dcf77b16c3c8ceff703ecf5cb61922b3b6c5d50bab54732a92cf32b AS chef
WORKDIR /app

# Kafka's SASL/GSSAPI and TLS features require native development headers.
RUN apt-get update -qq && apt-get install -y --no-install-recommends \
      pkg-config cmake libsasl2-dev libssl-dev zlib1g-dev && \
    rm -rf /var/lib/apt/lists/*

# ==============================================================================
# Stage 2: Planner - Generate recipe.json for dependency caching
# ==============================================================================
FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# ==============================================================================
# Stage 3: Builder - Build dependencies (cached) then application
# TARGETPLATFORM / TARGETARCH are injected by docker buildx automatically.
# ==============================================================================
FROM chef AS builder

ARG TARGETPLATFORM
ARG TARGETARCH
ARG BUILDPLATFORM

# Install cross-compilation toolchains when building for arm64 on amd64 host.
RUN if [ "$TARGETARCH" = "arm64" ] && [ "$BUILDPLATFORM" != "$TARGETPLATFORM" ]; then \
      dpkg --add-architecture arm64 && \
      apt-get update -qq && \
      apt-get install -y --no-install-recommends \
        gcc-aarch64-linux-gnu libc6-dev-arm64-cross \
        libsasl2-dev:arm64 libssl-dev:arm64 zlib1g-dev:arm64 && \
      rm -rf /var/lib/apt/lists/* && \
      rustup target add aarch64-unknown-linux-gnu; \
    fi

# Set Cargo target based on TARGETARCH.
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
ENV PKG_CONFIG_ALLOW_CROSS=1
ENV PKG_CONFIG_LIBDIR_aarch64_unknown_linux_gnu=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig

# Copy the recipe and build dependencies first (cached layer)
COPY --from=planner /app/recipe.json recipe.json
COPY --from=planner /app/telemetry ./telemetry
RUN --mount=type=cache,target=/usr/local/cargo/registry \
  --mount=type=cache,target=/usr/local/cargo/git \
  --mount=type=cache,target=/app/target \
  if [ "$TARGETARCH" = "arm64" ] && [ "$BUILDPLATFORM" != "$TARGETPLATFORM" ]; then \
    cargo chef cook --release --target aarch64-unknown-linux-gnu --recipe-path recipe.json; \
  else \
    cargo chef cook --release --recipe-path recipe.json; \
  fi

# Now copy source and build binaries in a single step to share
# the dependency cache layer and avoid redundant recompilation.
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
  --mount=type=cache,target=/usr/local/cargo/git \
  --mount=type=cache,target=/app/target \
  if [ "$TARGETARCH" = "arm64" ] && [ "$BUILDPLATFORM" != "$TARGETPLATFORM" ]; then \
    cargo build --release --target aarch64-unknown-linux-gnu \
      --bin stellar-operator \
      --bin kubectl-stellar \
      --bin stellar-sidecar \
      --bin stellar-watcher \
      --bin stellar-fork-detector \
      --bin soroban-cache-proxy && \
    artifact_dir=target/aarch64-unknown-linux-gnu/release; \
  else \
    cargo build --release \
      --bin stellar-operator \
      --bin kubectl-stellar \
      --bin stellar-sidecar \
      --bin stellar-watcher \
      --bin stellar-fork-detector \
      --bin soroban-cache-proxy && \
    artifact_dir=target/release; \
  fi && \
  mkdir -p /app/bin && \
  for bin in stellar-operator kubectl-stellar stellar-sidecar stellar-watcher stellar-fork-detector soroban-cache-proxy; do \
    cp "$artifact_dir/$bin" "/app/bin/$bin" || exit 1; \
  done

# Strip binaries with the target architecture's strip utility.
RUN if [ "$TARGETARCH" = "arm64" ] && [ "$BUILDPLATFORM" != "$TARGETPLATFORM" ]; then \
      aarch64-linux-gnu-strip /app/bin/*; \
    else \
      strip /app/bin/*; \
    fi

# Pull target-architecture Kafka runtime libraries from Debian bookworm.
# Leave the system loader and glibc supplied by the pinned distroless image.
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS runtime-libraries
RUN set -eu; \
    apt-get update -qq; \
    apt-get install -y --no-install-recommends \
      libsasl2-2 libsasl2-modules libsasl2-modules-gssapi-mit libssl3 zlib1g; \
    case "$(dpkg --print-architecture)" in \
      amd64) arch=x86_64-linux-gnu ;; \
      arm64) arch=aarch64-linux-gnu ;; \
      *) echo "Unsupported architecture"; exit 1 ;; \
    esac; \
    mkdir -p /runtime-libs/sasl2 /runtime-status; \
    record_package() { \
      owner="$(dpkg-query -S "$1" 2>/dev/null || dpkg-query -S "${1#/usr}" 2>/dev/null || dpkg-query -S "/usr$1")"; \
      package="$(printf '%s\n' "$owner" | head -1 | sed 's/: .*//')"; \
      dpkg-query -s "$package" > "/runtime-status/$package"; \
    }; \
    for plugin in /usr/lib/"$arch"/sasl2/*.so*; do \
      cp -L "$plugin" /runtime-libs/sasl2/; record_package "$plugin"; \
    done; \
    for file in /usr/lib/"$arch"/libsasl2.so.2 /usr/lib/"$arch"/libssl.so.3 \
        /usr/lib/"$arch"/libcrypto.so.3 /usr/lib/"$arch"/libz.so.1 /runtime-libs/sasl2/*.so*; do \
      case "$file" in /runtime-libs/sasl2/*) ;; *) cp -L "$file" "/runtime-libs/$(basename "$file")"; record_package "$file" ;; esac; \
      ldd "$file" > /tmp/runtime-ldd; \
      if grep -q 'not found' /tmp/runtime-ldd; then cat /tmp/runtime-ldd; exit 1; fi; \
      awk '$2 == "=>" && $3 ~ "^/" {print $3}' /tmp/runtime-ldd > /tmp/runtime-dependencies; \
      while IFS= read -r library; do \
        case "$(basename "$library")" in libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|ld-linux*) continue ;; esac; \
        cp -L "$library" "/runtime-libs/$(basename "$library")"; record_package "$library"; \
      done < /tmp/runtime-dependencies; \
    done; \
    rm -rf /var/lib/apt/lists/*

# ==============================================================================
# Stage 4: Local Binaries - Fast local packaging from host build artifacts
# ==============================================================================
FROM scratch AS local-binaries
COPY target/release/stellar-operator /stellar-operator
COPY target/release/kubectl-stellar /kubectl-stellar
COPY target/release/soroban-cache-proxy /soroban-cache-proxy

# ==============================================================================
# Stage 5: Runtime Local - Minimal image for local dev (no container recompile)
# ==============================================================================
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f AS runtime-local

# Labels for container registry
LABEL org.opencontainers.image.source="https://github.com/stellar/stellar-k8s"
LABEL org.opencontainers.image.description="Stellar-K8s Kubernetes Operator"
LABEL org.opencontainers.image.licenses="Apache-2.0"

# Copy prebuilt local binaries
COPY --from=local-binaries /stellar-operator /stellar-operator
COPY --from=local-binaries /kubectl-stellar /kubectl-stellar
COPY --from=local-binaries /soroban-cache-proxy /soroban-cache-proxy

# Keep runtime dependencies separate from the pinned distroless system libraries.
COPY --from=runtime-libraries /runtime-libs/ /opt/stellar/lib/
# Retain package records so vulnerability scanners recognize copied libraries.
COPY --from=runtime-libraries /runtime-status/ /var/lib/dpkg/status.d/
ENV LD_LIBRARY_PATH=/opt/stellar/lib
ENV SASL_PATH=/opt/stellar/lib/sasl2

# Run as non-root user (UID 65532 is the nonroot user in distroless)
USER nonroot:nonroot

# Expose metrics and REST API ports
EXPOSE 8080 9090

# Health check endpoint
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD ["/stellar-operator", "--health-check"] || exit 1

ENTRYPOINT ["/stellar-operator"]

# ==============================================================================
# Stage 6: Runtime - Minimal distroless image (~15-20MB total)
# ==============================================================================
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f AS runtime

# Labels for container registry
LABEL org.opencontainers.image.source="https://github.com/stellar/stellar-k8s"
LABEL org.opencontainers.image.description="Stellar-K8s Kubernetes Operator"
LABEL org.opencontainers.image.licenses="Apache-2.0"

# Copy stripped binaries
COPY --from=builder /app/bin/stellar-operator /stellar-operator
COPY --from=builder /app/bin/kubectl-stellar /kubectl-stellar
COPY --from=builder /app/bin/stellar-sidecar /stellar-sidecar
COPY --from=builder /app/bin/stellar-watcher /stellar-watcher
COPY --from=builder /app/bin/stellar-fork-detector /stellar-fork-detector
COPY --from=builder /app/bin/soroban-cache-proxy /soroban-cache-proxy

# Keep runtime dependencies separate from the pinned distroless system libraries.
COPY --from=runtime-libraries /runtime-libs/ /opt/stellar/lib/
# Retain package records so vulnerability scanners recognize copied libraries.
COPY --from=runtime-libraries /runtime-status/ /var/lib/dpkg/status.d/
ENV LD_LIBRARY_PATH=/opt/stellar/lib
ENV SASL_PATH=/opt/stellar/lib/sasl2

# Run as non-root user (UID 65532 is the nonroot user in distroless)
USER nonroot:nonroot

# Expose metrics and REST API ports
EXPOSE 8080 9090

# Health check endpoint
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD ["/stellar-operator", "--health-check"] || exit 1

ENTRYPOINT ["/stellar-operator"]
