# syntax=docker/dockerfile:1

FROM rust:1.100-trixie AS chef
RUN cargo install cargo-chef --locked
ENV RUSTFLAGS="-Ctarget-cpu=x86-64-v3"
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json
COPY . .
RUN cargo build --release --locked

FROM debian:trixie-slim
COPY --from=builder /src/target/release/export /usr/local/bin/export
USER 10001:10001
ENTRYPOINT ["export"]
