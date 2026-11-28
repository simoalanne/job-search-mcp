use axum::Router;
use rmcp::{
    ServerHandler,
    handler::server::wrapper::{Json, Parameters},
    tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
struct SearchArgs {
    /// Free-text search, e.g. "rust developer", "Helsinki", or a Finnish field.
    query: String,
    /// 1-based page number. Defaults to 1.
    page: Option<u32>,
    /// Results per page, 1-50. Defaults to 10.
    page_size: Option<u32>,
    /// Return full job descriptions. Defaults to false.
    full_description: Option<bool>,
}

#[derive(Deserialize)]
struct ApiResponse {
    count: u64,
    next: Option<String>,
    results: Vec<ApiJob>,
}

#[derive(Deserialize)]
struct ApiJob {
    heading: String,
    date_posted: String,
    slug: String,
    municipality_name: Option<String>,
    company_name: Option<String>,
    descr: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct Job {
    title: String,
    company: Option<String>,
    location: Option<String>,
    posted: String,
    url: String,
    description: String,
}

#[derive(Serialize, JsonSchema)]
struct SearchResult {
    total_count: u64,
    page: u32,
    has_more: bool,
    jobs: Vec<Job>,
}

#[derive(Default, Clone)]
struct Server {
    client: reqwest::Client,
}

#[tool_handler(
    name = "job-search",
    instructions = "Search Finnish job boards. Share the job URL when the user asks where to view or apply."
)]
impl ServerHandler for Server {}

#[tool_router]
impl Server {
    #[tool(
        description = "Search Finnish job listings on Duunitori. Each result includes a URL to the listing on duunitori.fi.",
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn search_duunitori(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<Json<SearchResult>, String> {
        let query = args.query.trim();
        let page = args.page.unwrap_or(1).max(1);
        let page_size = args.page_size.unwrap_or(10).clamp(1, 50);
        let full_description = args.full_description.unwrap_or(false);

        let response: ApiResponse = async {
            self.client
                .get("https://duunitori.fi/api/v1/jobentries")
                .query(&[
                    ("search", query),
                    ("format", "json"),
                    ("page", &page.to_string()),
                    ("page_size", &page_size.to_string()),
                ])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await
        }
        .await
        .map_err(|e: reqwest::Error| format!("Failed to search Duunitori: {e:?}"))?;

        let jobs = response
            .results
            .into_iter()
            .map(|job| {
                let description = job.descr.unwrap_or_default().trim().to_string();
                let max_desc_len = 400;

                let description = if !full_description && description.chars().count() > max_desc_len
                {
                    format!(
                        "{}…",
                        description
                            .chars()
                            .take(max_desc_len)
                            .collect::<String>()
                            .trim_end()
                    )
                } else {
                    description
                };

                Job {
                    title: job.heading,
                    company: job.company_name,
                    location: job.municipality_name,
                    posted: job.date_posted,
                    url: format!("https://duunitori.fi/tyopaikat/tyo/{}", job.slug),
                    description,
                }
            })
            .collect();

        Ok(Json(SearchResult {
            total_count: response.count,
            page: page,
            has_more: response.next.is_some(),
            jobs,
        }))
    }
}

#[tokio::main]
async fn main() {
    let server = Server::default();

    let mcp = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    );

    let app = Router::new().nest_service("/mcp", mcp);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:8000")
        .await
        .unwrap();
    println!("Server running on 127.0.0.1:8000/mcp");
    axum::serve(listener, app).await.unwrap();
}
