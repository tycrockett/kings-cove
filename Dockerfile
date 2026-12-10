# syntax=docker/dockerfile:1
# The authoritative game server, for Fly.io (fly.toml).
FROM rust:1-slim-bookworm AS build
WORKDIR /src

# Copy only workspace metadata and server-side crates so edits to `app/`
# never invalidate the server build cache.
COPY Cargo.toml Cargo.lock ./
COPY engine ./engine
COPY protocol ./protocol
COPY server ./server
COPY app/Cargo.toml ./app/Cargo.toml
RUN mkdir -p app/src && touch app/src/lib.rs app/src/main.rs

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p kings-cove-server && \
    cp /src/target/release/kings-cove-server /usr/local/bin/kings-cove-server

FROM debian:bookworm-slim
COPY --from=build /usr/local/bin/kings-cove-server /usr/local/bin/kings-cove-server
ENV KC_ADDR=0.0.0.0:8080 \
    KC_DATA=/data/kings-cove-data.json \
    KC_DB=/data/kings-cove.db
EXPOSE 8080
CMD ["kings-cove-server"]
