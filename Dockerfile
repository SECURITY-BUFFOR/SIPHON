# syntax=docker/dockerfile:1.7

# ---------- Web app ----------
FROM node:22-bookworm-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
COPY web/app/package.json ./app/
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY web ./
RUN npm run build

# ---------- Program ----------
FROM rust:1-bookworm AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=siphon-target,sharing=locked \
    cargo build --release --locked -p siphon && cp target/release/siphon /usr/local/bin/siphon

# ---------- Programs for agents ----------
# Without any library of the machine they run on, for both processors.
FROM rust:1-bookworm AS agents
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends python3-venv \
    && rm -rf /var/lib/apt/lists/* \
    && python3 -m venv /opt/zig \
    && /opt/zig/bin/pip install --no-cache-dir --quiet cargo-zigbuild==0.25.1 ziglang==0.17.1 \
    && rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
ENV PATH="/opt/zig/bin:${PATH}"
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=siphon-agent-target,sharing=locked \
    cargo zigbuild --release --locked -p siphon-agent \
        --target x86_64-unknown-linux-musl --target aarch64-unknown-linux-musl \
    && mkdir /agents \
    && for machine in x86_64 aarch64; do \
        cp "target/$machine-unknown-linux-musl/release/siphon-agent" "/agents/siphon-agent-$machine" || exit 1; \
    done

# ---------- The agent as a container (--target agent) ----------
FROM debian:bookworm-slim AS agent
ARG SIPHON_VERSION=dev
LABEL org.opencontainers.image.title="SIPHON agent" \
      org.opencontainers.image.description="The agent of SIPHON, which serves the pages of a campaign" \
      org.opencontainers.image.version="${SIPHON_VERSION}" \
      org.opencontainers.image.source="https://github.com/SECURITY-BUFFOR/SIPHON" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"
RUN --mount=type=bind,from=agents,source=/agents,target=/agents \
    install -m 755 "/agents/siphon-agent-$(uname -m)" /usr/local/bin/siphon-agent \
    && useradd --system --user-group --no-create-home --home-dir /var/lib/siphon-agent --shell /usr/sbin/nologin siphon-agent \
    && install -d -m 700 -o siphon-agent -g siphon-agent /var/lib/siphon-agent
COPY crates/siphon-agent/container.sh /usr/local/bin/start-agent
USER siphon-agent
WORKDIR /var/lib/siphon-agent
VOLUME ["/var/lib/siphon-agent"]
ENTRYPOINT ["start-agent"]

# ---------- Runtime ----------
FROM debian:bookworm-slim AS runtime
ARG SIPHON_VERSION=dev
LABEL org.opencontainers.image.title="SIPHON" \
      org.opencontainers.image.description="Authorized social engineering campaigns" \
      org.opencontainers.image.version="${SIPHON_VERSION}" \
      org.opencontainers.image.source="https://github.com/SECURITY-BUFFOR/SIPHON" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"
# A new value gets the packages anew, such as OpenSSL with its fixes. Otherwise Docker keeps those of the first build.
ARG SYSTEM_PACKAGES=
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        ca-certificates curl libssl3 tini \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 1000 --create-home --shell /usr/sbin/nologin siphon \
    && mkdir -p /app /data /backups \
    && chown siphon:siphon /data /backups \
    && chmod 700 /data /backups

COPY --from=builder /usr/local/bin/siphon /usr/local/bin/siphon
COPY --from=web /web/dist /app/web
COPY --from=agents /agents /app/agent

ENV MEDIA_ROOT=/data \
    BACKUP_DIR=/backups \
    FRONTEND_DIR=/app/web \
    AGENT_DIR=/app/agent \
    BIND_ADDRESS=0.0.0.0:8100 \
    RUST_LOG=info

USER 1000
WORKDIR /app
VOLUME ["/data"]
EXPOSE 8100
ENTRYPOINT ["tini", "--", "siphon"]
CMD ["serve"]
