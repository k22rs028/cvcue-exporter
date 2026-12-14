//! 設定を読む。
//!
//! 読み先は環境変数と .env ファイル。
//! 同じ変数が両方にあるときは環境変数を優先する。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const HELP: &str = "\
cvcue-exporter: Prometheus exporter for Arista CV-CUE Wi-Fi

Usage: cvcue-exporter [--env-file PATH]

Settings come from environment variables or a .env file (one KEY=VALUE per line).
Without --env-file, ./.env is read when it exists.
Environment variables take precedence over the file.

Required:
  CVCUE_BASE_URL            CV-CUE API base URL (SYSTEM > Advanced Settings > Base URLs for APIs).
                            \"/wifi/api\" is appended when missing.
  Cloud (API key from Launchpad > Admin > Keys):
    CVCUE_KEY_ID            API key ID
    CVCUE_KEY_VALUE         API key value (or CVCUE_KEY_VALUE_FILE)
  On-premises (local user):
    CVCUE_USERNAME          login ID
    CVCUE_PASSWORD          password (or CVCUE_PASSWORD_FILE)

Optional:
  CVCUE_LISTEN              listen address              (default 0.0.0.0:9910)
  CVCUE_POLL_INTERVAL       seconds between API polls   (default 60, minimum 10)
  CVCUE_HTTP_TIMEOUT        seconds per API request     (default 20)
  CVCUE_SESSION_TIMEOUT     session idle timeout, s     (default 3600, max 86400)
  CVCUE_PAGE_SIZE           items per API page          (default 1000)
  CVCUE_LOCATION_ID         limit to a location ID      (default: whole tree the key can see)
  CVCUE_NODE_ID             child server node ID (cluster / MSU deployments)
  CVCUE_CID                 customer ID, only when the key can access several customers
  CVCUE_CA_CERT             PEM file of an extra CA (e.g. self-signed on-prem server)
  CVCUE_FETCH_RADIO_STATS   also call /manageddevices/aps/radios (default true)
  CVCUE_HEALTH_DIVISOR      divisor for AP CPU/memory values (default 100)
  CVCUE_FETCH_WLANS         SSID profile stats from /manageddevices/aps/wlans (default true)
  CVCUE_FETCH_CLIENTS       aggregate the active client list from /clients (default true)
  CVCUE_CLIENT_LIMIT        max clients fetched (default 10000)
  CVCUE_FETCH_DETECTED_APS  count APs seen over the air from /aps (default true)
  CVCUE_DETECTED_AP_LIMIT   max detected APs fetched (default 5000)
  CVCUE_FETCH_DEVICE_LOGS   follow AP events from /troubleshooting/devicelogs (default true)
  CVCUE_FETCH_EVENTS        follow CV-CUE events from /events (default true)
  CVCUE_FETCH_HEALTH        network health and connectivity stats (default true)
  CVCUE_EVENT_LOG           append device logs and events to this JSON Lines file
  CVCUE_CLIENT_IDENTIFIER   clientIdentifier sent at login (default cvcue-exporter)

Endpoints: /metrics, /healthz
";

/// 設定として読む変数名。.env にこれ以外の CVCUE_ 変数があれば打ち間違いとして警告する。
const KNOWN_KEYS: &[&str] = &[
    "CVCUE_BASE_URL",
    "CVCUE_KEY_ID",
    "CVCUE_KEY_VALUE",
    "CVCUE_KEY_VALUE_FILE",
    "CVCUE_USERNAME",
    "CVCUE_PASSWORD",
    "CVCUE_PASSWORD_FILE",
    "CVCUE_LISTEN",
    "CVCUE_POLL_INTERVAL",
    "CVCUE_HTTP_TIMEOUT",
    "CVCUE_SESSION_TIMEOUT",
    "CVCUE_PAGE_SIZE",
    "CVCUE_LOCATION_ID",
    "CVCUE_NODE_ID",
    "CVCUE_CID",
    "CVCUE_CA_CERT",
    "CVCUE_FETCH_RADIO_STATS",
    "CVCUE_HEALTH_DIVISOR",
    "CVCUE_CLIENT_IDENTIFIER",
    "CVCUE_FETCH_WLANS",
    "CVCUE_FETCH_CLIENTS",
    "CVCUE_CLIENT_LIMIT",
    "CVCUE_FETCH_DETECTED_APS",
    "CVCUE_DETECTED_AP_LIMIT",
    "CVCUE_FETCH_DEVICE_LOGS",
    "CVCUE_FETCH_EVENTS",
    "CVCUE_FETCH_HEALTH",
    "CVCUE_EVENT_LOG",
];

#[derive(Debug, Clone)]
pub enum Credentials {
    ApiKey { key_id: String, key_value: String },
    UserPass { username: String, password: String },
}

#[derive(Debug, Clone)]
pub struct Config {
    pub base_url: String,
    pub creds: Credentials,
    pub listen: SocketAddr,
    pub poll_interval: Duration,
    pub http_timeout: Duration,
    pub session_timeout: u32,
    pub page_size: u32,
    pub location_id: Option<i64>,
    pub node_id: Option<i64>,
    pub cid: Option<String>,
    pub ca_cert: Option<PathBuf>,
    pub fetch_radio_stats: bool,
    pub health_divisor: f64,
    pub client_identifier: String,
    pub fetch_wlans: bool,
    pub fetch_clients: bool,
    pub client_limit: usize,
    pub fetch_detected_aps: bool,
    pub detected_ap_limit: usize,
    pub fetch_device_logs: bool,
    pub fetch_events: bool,
    pub fetch_health: bool,
    pub event_log: Option<PathBuf>,
}

// ---------------------------------------------------------------------------
// .env ファイル
// ---------------------------------------------------------------------------

/// .env 形式を読む。
///
/// - 1 行に `KEY=VALUE` を 1 つ書く
/// - `#` か `;` で始まる行と空行は読み飛ばす
/// - 値全体を `"` か `'` で囲んでもよい（囲みは外す）
/// - 先頭の `export ` は無視する
///
/// systemd の EnvironmentFile= でも同じファイルを読めるよう、行の途中のコメントは扱わない。
pub fn parse_env_file(text: &str) -> Result<HashMap<String, String>, String> {
    let mut map = HashMap::new();
    for (i, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let line = line
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {}: expected KEY=VALUE", i + 1));
        };
        let key = key.trim();
        let valid = key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err(format!("line {}: invalid variable name {key:?}", i + 1));
        }
        map.insert(key.to_string(), unquote(value.trim()).to_string());
    }
    Ok(map)
}

fn unquote(v: &str) -> &str {
    for q in ['"', '\''] {
        if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
            return &v[1..v.len() - 1];
        }
    }
    v
}

// ---------------------------------------------------------------------------
// 変数の読み先
// ---------------------------------------------------------------------------

/// 環境変数を優先し、無ければ .env ファイルの値を返す。
#[derive(Debug, Default)]
pub struct Vars {
    file: HashMap<String, String>,
}

impl Vars {
    pub fn from_env_file(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let file = parse_env_file(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Vars { file })
    }

    /// .env にある、設定として読まない CVCUE_ 変数
    pub fn unknown_keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self
            .file
            .keys()
            .map(String::as_str)
            .filter(|k| k.starts_with("CVCUE_") && !KNOWN_KEYS.contains(k))
            .collect();
        keys.sort_unstable();
        keys
    }

    fn get(&self, name: &str) -> Option<String> {
        let clean = |v: &str| Some(v.trim().to_string()).filter(|v| !v.is_empty());
        std::env::var(name)
            .ok()
            .and_then(|v| clean(&v))
            .or_else(|| self.file.get(name).and_then(|v| clean(v)))
    }

    /// `NAME` か `NAME_FILE`（中身を値として読むファイル）のどちらかから読む。
    fn secret(&self, name: &str) -> Result<Option<String>, String> {
        if let Some(v) = self.get(name) {
            return Ok(Some(v));
        }
        let file_var = format!("{name}_FILE");
        match self.get(&file_var) {
            Some(path) => std::fs::read_to_string(&path)
                .map(|s| Some(s.trim().to_string()))
                .map_err(|e| format!("{file_var}: cannot read {path}: {e}")),
            None => Ok(None),
        }
    }

    fn parse<T: std::str::FromStr>(&self, name: &str, default: T) -> Result<T, String> {
        match self.get(name) {
            Some(v) => v
                .parse()
                .map_err(|_| format!("{name}: invalid value {v:?}")),
            None => Ok(default),
        }
    }

    fn parse_opt<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>, String> {
        match self.get(name) {
            Some(v) => v
                .parse()
                .map(Some)
                .map_err(|_| format!("{name}: invalid value {v:?}")),
            None => Ok(None),
        }
    }

    fn parse_bool(&self, name: &str, default: bool) -> Result<bool, String> {
        match self.get(name).map(|v| v.to_ascii_lowercase()) {
            None => Ok(default),
            Some(v) if matches!(v.as_str(), "1" | "true" | "yes" | "on") => Ok(true),
            Some(v) if matches!(v.as_str(), "0" | "false" | "no" | "off") => Ok(false),
            Some(v) => Err(format!("{name}: invalid boolean {v:?}")),
        }
    }
}

/// UI に表示される base URL は `/wifi/api` が付いていないことがあるので補う。
pub fn normalize_base_url(raw: &str) -> Result<String, String> {
    let mut url = raw.trim().trim_end_matches('/').to_string();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        url = format!("https://{url}");
    }
    if !url.ends_with("/wifi/api") {
        url.push_str("/wifi/api");
    }
    Ok(url)
}

impl Config {
    pub fn from_vars(v: &Vars) -> Result<Self, String> {
        let base_url = normalize_base_url(
            &v.get("CVCUE_BASE_URL")
                .ok_or("CVCUE_BASE_URL is required")?,
        )?;

        let creds = match (v.get("CVCUE_KEY_ID"), v.secret("CVCUE_KEY_VALUE")?) {
            (Some(key_id), Some(key_value)) => Credentials::ApiKey { key_id, key_value },
            (Some(_), None) => {
                return Err("CVCUE_KEY_ID is set but CVCUE_KEY_VALUE is missing".into())
            }
            _ => match (v.get("CVCUE_USERNAME"), v.secret("CVCUE_PASSWORD")?) {
                (Some(username), Some(password)) => Credentials::UserPass { username, password },
                _ => {
                    return Err("set CVCUE_KEY_ID + CVCUE_KEY_VALUE (cloud) \
                                or CVCUE_USERNAME + CVCUE_PASSWORD (on-premises)"
                        .into())
                }
            },
        };

        let listen: SocketAddr = v.parse("CVCUE_LISTEN", "0.0.0.0:9910".parse().unwrap())?;
        let poll_secs: u64 = v.parse("CVCUE_POLL_INTERVAL", 60)?;
        if poll_secs < 10 {
            return Err("CVCUE_POLL_INTERVAL must be at least 10 seconds".into());
        }
        let session_timeout: u32 = v.parse("CVCUE_SESSION_TIMEOUT", 3600)?;
        if !(60..=86_400).contains(&session_timeout) {
            return Err("CVCUE_SESSION_TIMEOUT must be between 60 and 86400".into());
        }
        let page_size: u32 = v.parse("CVCUE_PAGE_SIZE", 1000)?;
        if page_size == 0 {
            return Err("CVCUE_PAGE_SIZE must be greater than 0".into());
        }
        let health_divisor: f64 = v.parse("CVCUE_HEALTH_DIVISOR", 100.0)?;
        if health_divisor.is_nan() || health_divisor <= 0.0 {
            return Err("CVCUE_HEALTH_DIVISOR must be greater than 0".into());
        }

        Ok(Config {
            base_url,
            creds,
            listen,
            poll_interval: Duration::from_secs(poll_secs),
            http_timeout: Duration::from_secs(v.parse("CVCUE_HTTP_TIMEOUT", 20)?),
            session_timeout,
            page_size,
            location_id: v.parse_opt("CVCUE_LOCATION_ID")?,
            node_id: v.parse_opt("CVCUE_NODE_ID")?,
            cid: v.get("CVCUE_CID"),
            ca_cert: v.get("CVCUE_CA_CERT").map(PathBuf::from),
            fetch_radio_stats: v.parse_bool("CVCUE_FETCH_RADIO_STATS", true)?,
            health_divisor,
            client_identifier: v
                .get("CVCUE_CLIENT_IDENTIFIER")
                .unwrap_or_else(|| "cvcue-exporter".to_string()),
            fetch_wlans: v.parse_bool("CVCUE_FETCH_WLANS", true)?,
            fetch_clients: v.parse_bool("CVCUE_FETCH_CLIENTS", true)?,
            client_limit: v.parse("CVCUE_CLIENT_LIMIT", 10_000)?,
            fetch_detected_aps: v.parse_bool("CVCUE_FETCH_DETECTED_APS", true)?,
            detected_ap_limit: v.parse("CVCUE_DETECTED_AP_LIMIT", 5_000)?,
            fetch_device_logs: v.parse_bool("CVCUE_FETCH_DEVICE_LOGS", true)?,
            fetch_events: v.parse_bool("CVCUE_FETCH_EVENTS", true)?,
            fetch_health: v.parse_bool("CVCUE_FETCH_HEALTH", true)?,
            event_log: v.get("CVCUE_EVENT_LOG").map(PathBuf::from),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_is_normalized() {
        let n = |s| normalize_base_url(s).unwrap();
        assert_eq!(
            n("https://awm1.srv.wifi.arista.com"),
            "https://awm1.srv.wifi.arista.com/wifi/api"
        );
        assert_eq!(
            n("https://awm1.srv.wifi.arista.com/wifi/api/"),
            "https://awm1.srv.wifi.arista.com/wifi/api"
        );
        assert_eq!(
            n("awm1.srv.wifi.arista.com"),
            "https://awm1.srv.wifi.arista.com/wifi/api"
        );
        assert_eq!(
            n("http://127.0.0.1:8080/wifi/api"),
            "http://127.0.0.1:8080/wifi/api"
        );
    }

    #[test]
    fn parses_env_file() {
        let text = "\u{feff}# comment\n; also comment\n\nCVCUE_A=plain\n  CVCUE_B = spaced  \n\
                    CVCUE_C=\"double quoted\"\nCVCUE_D='single'\nexport CVCUE_E=exported\n\
                    CVCUE_F=a=b=c\nCVCUE_G=\n";
        let m = parse_env_file(text).unwrap();
        assert_eq!(m["CVCUE_A"], "plain");
        assert_eq!(m["CVCUE_B"], "spaced");
        assert_eq!(m["CVCUE_C"], "double quoted");
        assert_eq!(m["CVCUE_D"], "single");
        assert_eq!(m["CVCUE_E"], "exported");
        assert_eq!(m["CVCUE_F"], "a=b=c");
        assert_eq!(m["CVCUE_G"], "");
    }

    #[test]
    fn rejects_broken_lines() {
        assert!(parse_env_file("JUST_A_WORD\n").is_err());
        assert!(parse_env_file("1BAD=x\n").is_err());
        assert!(parse_env_file("BAD-NAME=x\n").is_err());
    }

    #[test]
    fn environment_wins_over_file() {
        // 他のテストとぶつからない名前を使う
        let vars = Vars {
            file: parse_env_file("CVCUE_TEST_PRECEDENCE=file\nCVCUE_TEST_FILE_ONLY=file\n")
                .unwrap(),
        };
        std::env::set_var("CVCUE_TEST_PRECEDENCE", "env");
        assert_eq!(vars.get("CVCUE_TEST_PRECEDENCE").as_deref(), Some("env"));
        assert_eq!(vars.get("CVCUE_TEST_FILE_ONLY").as_deref(), Some("file"));
        assert_eq!(vars.get("CVCUE_TEST_MISSING"), None);
    }

    #[test]
    fn reports_unknown_keys() {
        let vars = Vars {
            file: parse_env_file("CVCUE_BASE_URL=x\nCVCUE_KEYID=typo\nOTHER=x\n").unwrap(),
        };
        assert_eq!(vars.unknown_keys(), vec!["CVCUE_KEYID"]);
    }
}
