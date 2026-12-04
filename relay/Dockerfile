# routee-relay (docs/relay.md). Built from a git checkout of the whole repository: the build context
# is the repository root (see docker-compose.yml), and Dockerfile.dockerignore keeps it to relay/ and
# relay-proto/.

# ---- build ----
FROM rust:1-slim-bookworm AS build
WORKDIR /src
# SQLite is compiled in (rusqlite "bundled"), which needs a C compiler; the slim image has gcc.
COPY relay-proto ./relay-proto
COPY relay ./relay
WORKDIR /src/relay
# --locked: exactly the dependency versions in Cargo.lock.
RUN cargo build --release --locked && cp target/release/routee-relay /routee-relay

# ---- runtime ----
# Distroless: glibc and CA certificates, no shell, no package manager.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /routee-relay /routee-relay
USER 65532:65532
ENV DATA_DIR=/data
EXPOSE 47700 47701
ENTRYPOINT ["/routee-relay"]
