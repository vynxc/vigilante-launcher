#[derive(Debug, Clone, serde::Deserialize)]
pub struct CefVersion {
    #[serde(rename = "Browser")]
    pub browser: String,
    #[serde(rename = "User-Agent")]
    pub user_agent: String,
    #[serde(rename = "webSocketDebuggerUrl")]
    pub web_socket_debugger_url: String,
}

pub fn probe_steam_cef(endpoint: &str) -> Result<CefVersion, reqwest::Error> {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()?
        .get(endpoint)
        .send()?
        .error_for_status()?
        .json()
}

pub fn default_cef_version_endpoint() -> &'static str {
    "http://127.0.0.1:8080/json/version"
}
