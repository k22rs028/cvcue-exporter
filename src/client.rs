//! CV-CUE REST API クライアント。
//!
//! - POST /session でログインし、Set-Cookie（JSESSIONID）を以後のリクエストに付ける。
//! - 401 / 403 / リダイレクトが返ったらセッション切れとみなし、1 回だけ再ログインして取り直す。
//! - ページングは startindex / pagesize で進める。

use std::collections::HashMap;

use reqwest::header::{ACCEPT, COOKIE, SET_COOKIE};
use reqwest::redirect::Policy;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::config::{Config, Credentials};
use crate::model::{
    location_paths, ClientPage, ConnectivityStats, DetectedAp, DetectedApPage, DeviceLog,
    DeviceLogPage, Event, EventPage, LocationTree, ManagedDevice, ManagedDevicePage,
    ManagedWifiRadio, NetworkHealthPage, RadioPage, WifiClient, Wlan,
};

/// ページングの暴走を防ぐ上限
const MAX_PAGES: usize = 1000;

pub struct Client {
    http: reqwest::Client,
    base: String,
    creds: Credentials,
    session_timeout: u32,
    client_identifier: String,
    cid: Option<String>,
    page_size: u32,
    location_id: Option<i64>,
    node_id: Option<i64>,
    cookie: Option<String>,
    logins: u64,
    requests: u64,
    /// networkhealth の時刻の単位（1 秒あたりの数）。HEALTH_TIME_UNITS のどれを使っているか
    health_unit: usize,
}

/// networkhealth の fromtime / totime の単位の候補（1 秒あたりの数）。
/// OpenAPI 定義ではマイクロ秒だが、実機はミリ秒で解釈したので、ミリ秒から試す。
/// 「開始時刻が現在より後」と言われたら、次の単位に切り替える。
const HEALTH_TIME_UNITS: [(i64, &str); 3] = [
    (1_000, "milliseconds"),
    (1, "seconds"),
    (1_000_000, "microseconds"),
];

/// 時刻の単位が合っていないときに CV-CUE が返すエラーコード
const HEALTH_TIME_ERROR: &str = "START_TIME_GREATER_THAN_CURRENT_TIME";

/// 直近 1 時間の範囲（per_sec は 1 秒あたりの数。ミリ秒なら 1000）
fn health_range(now_secs: f64, per_sec: i64) -> (i64, i64) {
    let to = (now_secs * per_sec as f64) as i64;
    (to - 3_600 * per_sec, to)
}

fn snippet(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 200 {
        format!("{}...", s.chars().take(200).collect::<String>())
    } else {
        s.to_string()
    }
}

impl Client {
    pub fn new(cfg: &Config) -> Result<Self, String> {
        let mut builder = reqwest::Client::builder()
            .timeout(cfg.http_timeout)
            // セッション切れで SSO 画面へ飛ばされても気づけるよう、リダイレクトは追わない
            .redirect(Policy::none())
            .user_agent(concat!("cvcue-exporter/", env!("CARGO_PKG_VERSION")));

        if let Some(path) = &cfg.ca_cert {
            let pem = std::fs::read(path)
                .map_err(|e| format!("CVCUE_CA_CERT: cannot read {}: {e}", path.display()))?;
            let cert = reqwest::Certificate::from_pem(&pem)
                .map_err(|e| format!("CVCUE_CA_CERT: invalid PEM: {e}"))?;
            builder = builder.add_root_certificate(cert);
        }

        Ok(Client {
            http: builder.build().map_err(|e| format!("HTTP client: {e}"))?,
            base: cfg.base_url.clone(),
            creds: cfg.creds.clone(),
            session_timeout: cfg.session_timeout,
            client_identifier: cfg.client_identifier.clone(),
            cid: cfg.cid.clone(),
            page_size: cfg.page_size,
            location_id: cfg.location_id,
            node_id: cfg.node_id,
            cookie: None,
            logins: 0,
            requests: 0,
            health_unit: 0,
        })
    }

    pub fn logins(&self) -> u64 {
        self.logins
    }

    /// これまでに API を呼んだ回数（ログインを含む）
    pub fn requests(&self) -> u64 {
        self.requests
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base, path)
    }

    async fn login(&mut self) -> Result<(), String> {
        let mut body = match &self.creds {
            Credentials::ApiKey { key_id, key_value } => json!({
                "type": "apikeycredentials",
                "keyId": key_id,
                "keyValue": key_value,
            }),
            Credentials::UserPass { username, password } => json!({
                "type": "usernamepasswordcredentials",
                "username": username,
                "password": password,
            }),
        };
        body["timeout"] = json!(self.session_timeout);
        body["clientIdentifier"] = json!(self.client_identifier);

        self.requests += 1;
        let mut req = self.http.post(self.url("session")).json(&body);
        if let Some(cid) = &self.cid {
            req = req.query(&[("CID", cid)]);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("login request failed: {e}"))?;
        let status = resp.status();

        // "JSESSIONID=xxx; Path=/; Secure" → "JSESSIONID=xxx"
        let cookies: Vec<String> = resp
            .headers()
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|v| v.split(';').next())
            .map(|v| v.trim().to_string())
            .filter(|v| v.contains('='))
            .collect();

        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(format!("login failed: HTTP {status}: {}", snippet(&text)));
        }
        if cookies.is_empty() {
            return Err("login returned no Set-Cookie header".into());
        }
        self.cookie = Some(cookies.join("; "));
        self.logins += 1;
        log_info!("logged in to {}", self.base);
        Ok(())
    }

    pub async fn logout(&mut self) {
        let Some(cookie) = self.cookie.take() else {
            return;
        };
        match self
            .http
            .delete(self.url("session"))
            .header(COOKIE, cookie)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => log_info!("logged out"),
            Ok(r) => log_warn!("logout: HTTP {}", r.status()),
            Err(e) => log_warn!("logout failed: {e}"),
        }
    }

    async fn get_json<T: DeserializeOwned>(
        &mut self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, String> {
        for attempt in 0..2 {
            if self.cookie.is_none() {
                self.login().await?;
            }
            let cookie = self.cookie.clone().unwrap_or_default();
            self.requests += 1;
            let resp = self
                .http
                .get(self.url(path))
                .query(query)
                .header(COOKIE, cookie)
                .header(ACCEPT, "application/json")
                .send()
                .await
                .map_err(|e| format!("GET {path} failed: {e}"))?;
            let status = resp.status();

            let auth_problem =
                status.as_u16() == 401 || status.as_u16() == 403 || status.is_redirection();
            if auth_problem && attempt == 0 {
                log_warn!("GET {path}: HTTP {status}, session looks expired; logging in again");
                self.cookie = None;
                continue;
            }

            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("GET {path}: reading body failed: {e}"))?;
            if !status.is_success() {
                return Err(format!(
                    "GET {path}: HTTP {status}: {}",
                    snippet(&String::from_utf8_lossy(&bytes))
                ));
            }
            return serde_json::from_slice(&bytes)
                .map_err(|e| format!("GET {path}: unexpected JSON: {e}"));
        }
        Err(format!(
            "GET {path}: still unauthorized after logging in again"
        ))
    }

    fn scope_query(&self) -> Vec<(&'static str, String)> {
        let mut q = Vec::new();
        if let Some(id) = self.location_id {
            q.push(("locationid", id.to_string()));
        }
        if let Some(id) = self.node_id {
            q.push(("nodeid", id.to_string()));
        }
        q
    }

    /// startindex / pagesize でたどる。max_items を超えたら打ち切る。
    async fn paged<P, T>(
        &mut self,
        path: &str,
        extra: &[(&str, String)],
        max_items: usize,
        split: impl Fn(P) -> (Vec<T>, Option<u64>),
    ) -> Result<Vec<T>, String>
    where
        P: DeserializeOwned,
    {
        let mut out = Vec::new();
        let mut start: u64 = 0;
        for _ in 0..MAX_PAGES {
            let mut q: Vec<(&str, String)> = vec![
                ("startindex", start.to_string()),
                ("pagesize", self.page_size.to_string()),
                ("totalcountrequired", "true".to_string()),
            ];
            q.extend(self.scope_query());
            q.extend(extra.iter().cloned());

            let page: P = self.get_json(path, &q).await?;
            let (items, total) = split(page);
            let n = items.len() as u64;
            out.extend(items);
            start += n;

            if n == 0 || n < u64::from(self.page_size) || out.len() >= max_items {
                break;
            }
            if total.is_some_and(|t| start >= t) {
                break;
            }
        }
        Ok(out)
    }

    /// GET /manageddevices/aps（無線・SSID・有線インターフェースの情報込み）
    pub async fn managed_devices(&mut self) -> Result<Vec<ManagedDevice>, String> {
        self.paged(
            "manageddevices/aps",
            &[
                ("fetchradios", "true".to_string()),
                ("populatewiredinterfaces", "true".to_string()),
            ],
            usize::MAX,
            |p: ManagedDevicePage| (p.managed_devices, p.total_count),
        )
        .await
    }

    /// GET /manageddevices/aps/radios（チャネル利用率の内訳など）
    pub async fn radios(&mut self) -> Result<Vec<ManagedWifiRadio>, String> {
        self.paged(
            "manageddevices/aps/radios",
            &[],
            usize::MAX,
            |p: RadioPage| (p.managed_wifi_radios, p.total_count),
        )
        .await
    }

    /// GET /manageddevices/aps/wlans（SSID プロファイルごとの接続数・通信量）
    pub async fn wlans(&mut self) -> Result<Vec<Wlan>, String> {
        let q = self.scope_query();
        self.get_json("manageddevices/aps/wlans", &q).await
    }

    /// GET /clients?activestatus=true（接続中のクライアント）
    pub async fn clients(&mut self, max_items: usize) -> Result<Vec<WifiClient>, String> {
        self.paged(
            "clients",
            &[("activestatus", "true".to_string())],
            max_items,
            |p: ClientPage| (p.client_list, p.total_count),
        )
        .await
    }

    /// GET /aps（検出した AP。自前・外部・不正）
    pub async fn detected_aps(&mut self, max_items: usize) -> Result<Vec<DetectedAp>, String> {
        self.paged(
            "aps",
            &[("activestatus", "true".to_string())],
            max_items,
            |p: DetectedApPage| (p.ap_list, p.total_count),
        )
        .await
    }

    /// GET /troubleshooting/devicelogs（新しい順の 1 ページ）
    pub async fn device_logs(&mut self, start: u32, size: u32) -> Result<Vec<DeviceLog>, String> {
        let mut q = vec![
            ("startindex", start.to_string()),
            ("pagesize", size.to_string()),
            ("sortcolumn", "creationdate".to_string()),
            ("sortascending", "false".to_string()),
        ];
        q.extend(self.scope_query());
        let page: DeviceLogPage = self.get_json("troubleshooting/devicelogs", &q).await?;
        Ok(page.device_logs)
    }

    /// GET /events（新しい順の 1 ページ）
    pub async fn events(&mut self, start: u32, size: u32) -> Result<Vec<Event>, String> {
        let mut q = vec![
            ("startindex", start.to_string()),
            ("pagesize", size.to_string()),
            ("sortcolumn", "eventId".to_string()),
            ("sortascending", "false".to_string()),
        ];
        q.extend(self.scope_query());
        let page: EventPage = self.get_json("events", &q).await?;
        Ok(page.event_list)
    }

    /// GET /troubleshooting/networkhealth（直近 1 時間）
    ///
    /// 時刻の単位が環境によって違うかもしれないので、HEALTH_TIME_UNITS を順に試す。
    /// 通った単位は覚えておき、次からはそれを使う。
    pub async fn network_health(&mut self, now_secs: f64) -> Result<NetworkHealthPage, String> {
        let mut last_err = String::new();
        for _ in 0..HEALTH_TIME_UNITS.len() {
            let (per_sec, name) = HEALTH_TIME_UNITS[self.health_unit];
            let (from, to) = health_range(now_secs, per_sec);
            let mut q = vec![
                ("fromtime", from.to_string()),
                ("totime", to.to_string()),
                ("pagesize", self.page_size.to_string()),
            ];
            q.extend(self.scope_query());
            match self.get_json("troubleshooting/networkhealth", &q).await {
                Err(e) if e.contains(HEALTH_TIME_ERROR) => {
                    self.health_unit = (self.health_unit + 1) % HEALTH_TIME_UNITS.len();
                    log_warn!(
                        "networkhealth rejected the time range in {name}; trying {}",
                        HEALTH_TIME_UNITS[self.health_unit].1
                    );
                    last_err = e;
                }
                other => return other,
            }
        }
        Err(last_err)
    }

    /// GET /troubleshooting/clients/connectivitystats（接続の成功・失敗の内訳）
    pub async fn connectivity_stats(&mut self) -> Result<ConnectivityStats, String> {
        let q = self.scope_query();
        self.get_json("troubleshooting/clients/connectivitystats", &q)
            .await
    }

    /// GET /locations/tree → ロケーション ID とパスの対応表
    pub async fn location_paths(&mut self) -> Result<HashMap<i64, String>, String> {
        let tree: LocationTree = self.get_json("locations/tree", &[]).await?;
        Ok(location_paths(tree))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_range_units() {
        assert_eq!(
            health_range(1_800_000_000.5, 1),
            (1_799_996_400, 1_800_000_000)
        );
        assert_eq!(
            health_range(1_800_000_000.5, 1_000),
            (1_799_996_400_500, 1_800_000_000_500)
        );
        // ミリ秒から試す
        assert_eq!(HEALTH_TIME_UNITS[0].0, 1_000);
    }
}
