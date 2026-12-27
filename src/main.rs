mod store;

use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use dcb_http_gateway::{ServerOptions, Software};

use store::{Connection, UmaDb};

/// Offers the DCB HTTP API in front of UmaDB.
#[derive(Parser)]
#[command(version)]
struct Options {
    /// Where UmaDB listens, https:// for TLS
    #[arg(long, env = "DCB_HTTP_UMADB_URL", default_value = "http://127.0.0.1:50051")]
    umadb: String,

    /// API key of UmaDB, which needs TLS
    #[arg(long, env = "DCB_HTTP_UMADB_API_KEY", hide_env_values = true)]
    umadb_api_key: Option<String>,

    /// PEM file of the certificate authority that signed UmaDB's certificate
    #[arg(long, env = "DCB_HTTP_UMADB_CA")]
    umadb_ca: Option<String>,

    /// Seconds to wait for an answer of UmaDB
    #[arg(long, env = "DCB_HTTP_UMADB_TIMEOUT", default_value_t = 10)]
    umadb_timeout: u64,

    #[command(flatten)]
    server: ServerOptions,
}

#[tokio::main]
async fn main() -> ExitCode {
    let options = Options::parse();
    let gateway = Software { name: env!("CARGO_PKG_NAME"), version: env!("CARGO_PKG_VERSION") };
    dcb_http_gateway::run(gateway, options.server, async {
        if let Some(path) = &options.umadb_ca {
            std::fs::File::open(path).map_err(|error| format!("cannot read {path}: {error}"))?;
        }
        let connection = Connection {
            url: options.umadb.clone(),
            api_key: options.umadb_api_key,
            ca_path: options.umadb_ca,
            timeout: Duration::from_secs(options.umadb_timeout.max(1)),
        };
        UmaDb::connect(connection).await.map_err(|error| format!("{}: {error}", options.umadb))
    })
    .await
}
