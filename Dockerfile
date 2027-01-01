# syntax=docker/dockerfile:1

FROM node:24-bookworm-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

FROM rust:1-slim-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev && rm -rf /var/lib/apt/lists/*
WORKDIR /src
# The dependencies first: this layer stays cached until Cargo.lock changes.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src web/dist && echo 'fn main() {}' > src/main.rs && cargo build --release --locked && rm -rf src
COPY build.rs ./
COPY src/ src/
COPY --from=web /web/dist/ web/dist/
RUN touch src/main.rs && cargo build --release --locked && mkdir /data

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/homelab-telemetry /usr/local/bin/homelab-telemetry
# A new volume takes over this folder's owner.
COPY --from=build --chown=nonroot:nonroot /data /data
ENV TELEMETRY_DB=/data/telemetry.db
VOLUME /data
EXPOSE 4318 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD ["/usr/local/bin/homelab-telemetry", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/homelab-telemetry"]
