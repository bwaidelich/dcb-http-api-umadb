# DCB HTTP API for UmaDB

A gateway that offers the [DCB HTTP API](https://github.com/dcb-events/dcb-http-api) in front of [UmaDB](https://umadb.io). Tools such as an event explorer can then work with UmaDB over plain HTTP.

> **Draft.** It implements version 0.1 of the specification, which may still change.

## Quick start

All you need is Docker. Start UmaDB, then the gateway:

```bash
docker network create umadb
docker run -d --name umadb --network umadb -v umadb-data:/data umadb/umadb
docker run --rm --network umadb -p 127.0.0.1:8080:8080 \
  -e DCB_HTTP_UMADB_URL=http://umadb:50051 ghcr.io/bwaidelich/dcb-http-api-umadb
```

In a second terminal, read the latest events:

```bash
curl http://127.0.0.1:8080/read \
  -H 'content-type: application/json' \
  -d '{"backwards": true, "limit": 10}'
```

By default the gateway only reads. `--allow-append` at the end of the command lets clients append events, too.

### With a UmaDB that is already running

If UmaDB listens on port 50051 of your machine, the gateway alone is enough:

```bash
docker run --rm -p 127.0.0.1:8080:8080 \
  -e DCB_HTTP_UMADB_URL=http://host.docker.internal:50051 ghcr.io/bwaidelich/dcb-http-api-umadb
```

On Linux, add `--add-host host.docker.internal:host-gateway` before the name of the image, and let UmaDB listen on an address the container can reach.

## Options

| Option | Environment variable | Default | |
| --- | --- | --- | --- |
| `--umadb` | `DCB_HTTP_UMADB_URL` | `http://127.0.0.1:50051` | Where UmaDB listens, `https://` for TLS |
| `--umadb-api-key` | `DCB_HTTP_UMADB_API_KEY` | | API key of UmaDB, which needs TLS |
| `--umadb-ca` | `DCB_HTTP_UMADB_CA` | | PEM file of the authority that signed UmaDB's certificate |
| `--umadb-timeout` | `DCB_HTTP_UMADB_TIMEOUT` | `10` | Seconds to wait for an answer of UmaDB |
| `--listen` | `DCB_HTTP_LISTEN` | `127.0.0.1:8080` | Address to listen on |
| `--allow-append` | `DCB_HTTP_ALLOW_APPEND` | off | Allow clients to append events |
| `--token` | `DCB_HTTP_TOKEN` | | Bearer token that clients have to send |
| `--allow-origin` | `DCB_HTTP_ALLOW_ORIGIN` | none | Origin of a web page that may use the API, repeatable, separated by commas in the variable |

`RUST_LOG` sets the log level, such as `debug`.

## Security

The API exposes every event in the store. Before you listen on anything but the loopback interface, set a token and put a reverse proxy with TLS in front, because the gateway itself speaks plain HTTP only.

While it listens on the loopback interface, it answers only requests whose `Host` header names `localhost`, `127.0.0.1` or `[::1]`.

## How UmaDB's events are mapped

- **Position:** UmaDB's number, as a string.
- **`id`:** UmaDB's UUID. Ids that are not lowercase, hyphenated UUIDs are rejected with `400`.
- **`contentType`:** kept in UmaDB's metadata under the key `content-type`, because UmaDB has no field for it. Clients therefore cannot use that key in `metadata`.
- **`recordedAt`:** never set, because UmaDB does not record the time.
- **Size:** an event can take up to about 4 MiB, as can a whole append. Larger ones are rejected with `413`.
- **Pages:** 100 events by default and at most 1000, fewer if they are large.
- **Tracking information** of UmaDB is not exposed.

## Docker image

Every [release](https://github.com/bwaidelich/dcb-http-api-umadb/releases) is published as an image for x86-64 and ARM. The licences of everything in it are in `/usr/share/doc/dcb-http-api-umadb`.

To build it yourself, run `docker build -t dcb-http-api-umadb .`.

## Build from source

This needs a Rust toolchain and `protoc`, the Protocol Buffers compiler:

```bash
cargo run --release
```

The gateway then listens on `http://127.0.0.1:8080` and expects UmaDB at `http://127.0.0.1:50051`.

## Development

`cargo test` covers the messages. Everything else is covered by the conformance tests of the specification, which run against a UmaDB whose events do not matter:

```bash
umadb --db-path "$(mktemp -d)" &
cargo run -- --allow-append &
node ../dcb-http-api/conformance/src/cli.js http://127.0.0.1:8080
```

The CI runs them against the Docker image, at the commit of the specification that `.github/workflows/ci.yml` names.

To release a version, set it in `Cargo.toml` and `Cargo.lock`, and publish a GitHub release with the tag `v` and that version, such as `v0.1.0`. A workflow then builds the image.

## Licence

[MIT](LICENSE)
