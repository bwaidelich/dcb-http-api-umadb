FROM rust:1-trixie AS build
RUN apt-get update && apt-get install -y --no-install-recommends protobuf-compiler cmake
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN cargo build --release --locked

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /src/target/release/dcb-http-api-umadb /usr/local/bin/
ENV DCB_HTTP_LISTEN=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["dcb-http-api-umadb"]
