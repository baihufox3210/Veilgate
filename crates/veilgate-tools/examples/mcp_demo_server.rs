#![allow(dead_code)]

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{ServerCapabilities, ServerConfig};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, ServerHandler, schemars, tool, tool_handler, tool_router};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct TextArgs {
    pub text: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct TemperatureArgs {
    pub value: f64,
    pub to: String,
}

#[derive(Debug, Clone)]
pub struct Demo {
    tool_router: ToolRouter<Self>,
}

impl Demo {
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }
}

impl Default for Demo {
    fn default() -> Self {
        Self::new()
    }
}

#[tool_router]
impl Demo {
    #[tool(description = "Count the words in a text.")]
    fn word_count(&self, Parameters(TextArgs { text }): Parameters<TextArgs>) -> String {
        text.split_whitespace().count().to_string()
    }

    #[tool(description = "Reverse a text, character by character.")]
    fn reverse_text(&self, Parameters(TextArgs { text }): Parameters<TextArgs>) -> String {
        text.chars().rev().collect()
    }

    #[tool(description = "Convert a temperature: `to` is \"celsius\" or \"fahrenheit\".")]
    fn convert_temperature(
        &self,
        Parameters(TemperatureArgs { value, to }): Parameters<TemperatureArgs>,
    ) -> Result<String, ErrorData> {
        match to.as_str() {
            "fahrenheit" => Ok(format!("{:.1} °F", value * 9.0 / 5.0 + 32.0)),
            "celsius" => Ok(format!("{:.1} °C", (value - 32.0) * 5.0 / 9.0)),
            _ => Err(ErrorData::invalid_params(
                "to must be \"celsius\" or \"fahrenheit\"",
                None,
            )),
        }
    }
}

#[tool_handler]
impl ServerHandler for Demo {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions("Small text and unit helpers.")
    }
}

pub fn app() -> axum::Router {
    let service = StreamableHttpService::new(
        || Ok(Demo::new()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    );
    axum::Router::new().route_service("/mcp", service)
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut host = "127.0.0.1".to_string();
    let mut port = 8765u16;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--host" => host = args.next().unwrap_or(host),
            "--port" => port = args.next().and_then(|p| p.parse().ok()).unwrap_or(port),
            _ => {}
        }
    }
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    println!("MCP demo server at http://{host}:{port}/mcp");
    axum::serve(listener, app()).await
}
