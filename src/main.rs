//! Arista CV-CUE の REST API から AP・無線・クライアントの状態とイベントを取り、
//! Prometheus 形式で公開する exporter。
//!
//! 取得はバックグラウンドで一定間隔に実行し、/metrics は最後に組み立てたテキストを返す。

macro_rules! log_info {
    ($($arg:tt)*) => { eprintln!("[INFO] {}", format_args!($($arg)*)) };
}
macro_rules! log_warn {
    ($($arg:tt)*) => { eprintln!("[WARN] {}", format_args!($($arg)*)) };
}
macro_rules! log_error {
    ($($arg:tt)*) => { eprintln!("[ERROR] {}", format_args!($($arg)*)) };
}

mod client;
mod config;
mod events;
mod metrics;
mod model;
mod server;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use hyper::body::Bytes;
use tokio::time::MissedTickBehavior;

use crate::client::Client;
use crate::config::{Config, Vars};
use crate::events::{IdTracker, Item};
use crate::metrics::{
    aggregate_clients, aggregate_detected, render, ClientAgg, DetectedAgg, RenderInput, Snapshot,
    Stats,
};
use crate::model::{epoch_seconds, ConnectivityStats, HealthByLocation, NetworkHealthPage, Wlan};

/// ロケーションツリーとネットワークヘルスは頻繁に変わらないので、この回数ごとに取り直す
const LOCATION_REFRESH_POLLS: u64 = 10;

fn exit_usage(msg: &str) -> ! {
    log_error!("{msg}");
    eprintln!("Run with --help to see the settings.");
    std::process::exit(2);
}

/// 引数を読んで、設定の読み先を決める。
/// --env-file が無ければ、カレントディレクトリの .env があればそれを読む。
fn load_vars() -> Vars {
    let mut env_file: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{}", config::HELP);
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("cvcue-exporter {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--env-file" => match args.next() {
                Some(p) => env_file = Some(PathBuf::from(p)),
                None => exit_usage("--env-file needs a path"),
            },
            a if a.starts_with("--env-file=") => {
                env_file = Some(PathBuf::from(&a["--env-file=".len()..]));
            }
            other => exit_usage(&format!("unknown argument {other:?}")),
        }
    }

    let path = match env_file {
        Some(p) => p,
        None => {
            let default = PathBuf::from(".env");
            if !default.is_file() {
                return Vars::default();
            }
            default
        }
    };
    match Vars::from_env_file(&path) {
        Ok(vars) => {
            log_info!("read settings from {}", path.display());
            for key in vars.unknown_keys() {
                log_warn!("{}: unknown setting {key} (typo?)", path.display());
            }
            vars
        }
        Err(e) => exit_usage(&e),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let vars = load_vars();
    let cfg = match Config::from_vars(&vars) {
        Ok(c) => c,
        Err(e) => exit_usage(&e),
    };
    drop(vars); // API キーなどを早めに手放す
    let mut client = match Client::new(&cfg) {
        Ok(c) => c,
        Err(e) => {
            log_error!("{e}");
            std::process::exit(2);
        }
    };

    let listener = match tokio::net::TcpListener::bind(cfg.listen).await {
        Ok(l) => l,
        Err(e) => {
            log_error!("cannot listen on {}: {e}", cfg.listen);
            std::process::exit(1);
        }
    };
    log_info!(
        "cvcue-exporter {} listening on http://{}/metrics (API {}, every {}s)",
        env!("CARGO_PKG_VERSION"),
        cfg.listen,
        cfg.base_url,
        cfg.poll_interval.as_secs()
    );

    let state = State::new(&cfg);
    let shared = Arc::new(RwLock::new(Bytes::from(state.render())));
    tokio::spawn(server::serve(listener, shared.clone()));

    tokio::select! {
        _ = poll_loop(&cfg, &mut client, state, &shared) => {}
        _ = shutdown_signal() => log_info!("shutting down"),
    }
    client.logout().await;
}

/// 取得のあいだ持ち続ける状態
struct State {
    stats: Stats,
    locations: HashMap<i64, String>,
    snap: Option<Snapshot>,
    wlans: Option<Vec<Wlan>>,
    clients: Option<ClientAgg>,
    detected: Option<DetectedAgg>,
    health: Option<NetworkHealthPage>,
    connectivity: Option<ConnectivityStats>,
    device_logs: IdTracker,
    events: IdTracker,
    health_divisor: f64,
}

impl State {
    fn new(cfg: &Config) -> Self {
        State {
            stats: Stats::default(),
            locations: HashMap::new(),
            snap: None,
            wlans: None,
            clients: None,
            detected: None,
            health: None,
            connectivity: None,
            device_logs: IdTracker::new("devicelog", cfg.event_log.clone()),
            events: IdTracker::new("event", cfg.event_log.clone()),
            health_divisor: cfg.health_divisor,
        }
    }

    fn render(&self) -> String {
        let mut health = Vec::new();
        if let Some(h) = &self.health {
            let name = |x: &HealthByLocation| {
                x.location_name
                    .clone()
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| {
                        x.location_id
                            .and_then(|r| r.0)
                            .map(|id| {
                                self.locations
                                    .get(&id)
                                    .cloned()
                                    .unwrap_or_else(|| id.to_string())
                            })
                            .unwrap_or_default()
                    })
            };
            if let Some(p) = &h.parent_loc_health_metrics {
                health.push((name(p), p));
            }
            for c in &h.children {
                health.push((name(c), c));
            }
        }
        render(&RenderInput {
            snap: self.snap.as_ref(),
            wlans: self.wlans.as_deref(),
            clients: self.clients.as_ref(),
            detected: self.detected.as_ref(),
            health,
            connectivity: self.connectivity.as_ref(),
            device_logs: &self.device_logs,
            events: &self.events,
            stats: &self.stats,
            health_divisor: self.health_divisor,
        })
    }
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or_default()
}

/// 新しい順に 1 ページずつ取り、取得済みの id が出てきたら止める
const EVENT_PAGE_SIZE: u32 = 200;
const EVENT_MAX_PAGES: u32 = 5;

async fn poll_device_logs(client: &mut Client, state: &mut State) {
    let mut items = Vec::new();
    for page in 0..EVENT_MAX_PAGES {
        let logs = match client
            .device_logs(page * EVENT_PAGE_SIZE, EVENT_PAGE_SIZE)
            .await
        {
            Ok(l) => l,
            Err(e) => {
                state.stats.api_error("devicelogs");
                log_warn!("device logs failed (will retry): {e}");
                return;
            }
        };
        let n = logs.len();
        let mut reached_seen = false;
        for d in logs {
            let Some(id) = d.id else { continue };
            reached_seen |= state.device_logs.has_seen(id);
            let ap = d
                .device_name
                .clone()
                .or_else(|| {
                    d.device_box_id
                        .and_then(|b| state.snap.as_ref()?.by_box.get(&b).map(|x| x.0.clone()))
                })
                .unwrap_or_default();
            let level = d.level.clone().unwrap_or_default();
            let event = d
                .name
                .clone()
                .or(d.category.clone())
                .unwrap_or_else(|| "unknown".into());
            let text = d
                .en_description
                .clone()
                .or(d.description.clone())
                .unwrap_or_default();
            let ts = d.creation_date.map(epoch_seconds).unwrap_or_else(now_secs);
            let detail = serde_json::json!({
                "ap": ap, "level": level, "event": event, "category": d.category,
                "type_id": d.type_id, "description": text,
            });
            items.push(Item {
                id,
                ts,
                summary: format!("ap={ap} level={level} event={event:?} {text:?}"),
                labels: vec![ap, level, event],
                detail: detail.as_object().cloned().unwrap_or_default(),
            });
        }
        // 初回は 1 ページだけで基準を取る。以降は取得済みの id に届くまでさかのぼる
        if !state.device_logs.initialized() || reached_seen || n < EVENT_PAGE_SIZE as usize {
            break;
        }
    }
    state.device_logs.ingest(items);
}

async fn poll_events(client: &mut Client, state: &mut State) {
    let mut items = Vec::new();
    for page in 0..EVENT_MAX_PAGES {
        let events = match client.events(page * EVENT_PAGE_SIZE, EVENT_PAGE_SIZE).await {
            Ok(l) => l,
            Err(e) => {
                state.stats.api_error("events");
                log_warn!("events failed (will retry): {e}");
                return;
            }
        };
        let n = events.len();
        let mut reached_seen = false;
        for ev in events {
            let Some(id) = ev.id else { continue };
            reached_seen |= state.events.has_seen(id);
            let kind = ev.major_type.clone().unwrap_or_default();
            let sub = ev.intermediate_type.clone().unwrap_or_default();
            let severity = ev.event_severity.clone().unwrap_or_default();
            let summary = ev.summary.clone().unwrap_or_default();
            let location = ev
                .location_id
                .and_then(|r| r.0)
                .map(|id| {
                    state
                        .locations
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| id.to_string())
                })
                .unwrap_or_default();
            let ts = ev.start_time.map(epoch_seconds).unwrap_or_else(now_secs);
            let detail = serde_json::json!({
                "type": kind, "subtype": sub, "severity": severity, "minor_type": ev.minor_type,
                "status": ev.activity_status, "location": location, "summary": summary,
            });
            items.push(Item {
                id,
                ts,
                summary: format!("type={kind} subtype={sub} severity={severity} location={location:?} {summary:?}"),
                labels: vec![kind, sub, severity],
                detail: detail.as_object().cloned().unwrap_or_default(),
            });
        }
        if !state.events.initialized() || reached_seen || n < EVENT_PAGE_SIZE as usize {
            break;
        }
    }
    state.events.ingest(items);
}

async fn poll_once(cfg: &Config, client: &mut Client, state: &mut State) -> Result<(), String> {
    let slow = state
        .stats
        .polls_total
        .is_multiple_of(LOCATION_REFRESH_POLLS);

    if state.locations.is_empty() || slow {
        match client.location_paths().await {
            Ok(l) => state.locations = l,
            Err(e) => {
                state.stats.api_error("locations");
                log_warn!("location tree unavailable, using IDs as labels: {e}");
            }
        }
    }

    // AP 一覧。これが取れなければ、この回は失敗として前回のデータを出し続ける
    let devices = client
        .managed_devices()
        .await
        .inspect_err(|_| state.stats.api_error("aps"))?;
    let radios = if cfg.fetch_radio_stats {
        match client.radios().await {
            Ok(r) => Some(r),
            Err(e) => {
                state.stats.api_error("radios");
                log_warn!("radio statistics unavailable: {e}");
                None
            }
        }
    } else {
        None
    };
    let snap = Snapshot::build(devices, radios, &state.locations);
    let first = state.snap.is_none();
    if first {
        log_info!(
            "first poll: {} APs, {} radios, {} SSID entries",
            snap.aps.len(),
            snap.radios.len(),
            snap.ssids.len()
        );
    }
    state.snap = Some(snap);

    // ここから下は失敗しても前回の値を使い続ける
    if cfg.fetch_wlans {
        match client.wlans().await {
            Ok(w) => state.wlans = Some(w),
            Err(e) => {
                state.stats.api_error("wlans");
                log_warn!("SSID profile stats failed: {e}");
            }
        }
    }
    if cfg.fetch_clients {
        match client.clients(cfg.client_limit).await {
            Ok(list) => {
                let by_box = state.snap.as_ref().map(|s| &s.by_box);
                let mut agg = aggregate_clients(&list, by_box.unwrap_or(&HashMap::new()));
                agg.truncated = list.len() >= cfg.client_limit;
                state.clients = Some(agg);
            }
            Err(e) => {
                state.stats.api_error("clients");
                log_warn!("client list failed: {e}");
            }
        }
    }
    if cfg.fetch_detected_aps {
        match client.detected_aps(cfg.detected_ap_limit).await {
            Ok(list) => {
                let mut agg = aggregate_detected(&list);
                agg.truncated = list.len() >= cfg.detected_ap_limit;
                state.detected = Some(agg);
            }
            Err(e) => {
                state.stats.api_error("detected_aps");
                log_warn!("detected AP list failed: {e}");
            }
        }
    }
    if cfg.fetch_device_logs {
        poll_device_logs(client, state).await;
    }
    if cfg.fetch_events {
        poll_events(client, state).await;
    }
    if cfg.fetch_health && (slow || state.health.is_none()) {
        match client.network_health(now_secs()).await {
            Ok(h) => state.health = Some(h),
            Err(e) => {
                state.stats.api_error("networkhealth");
                log_warn!("network health failed: {e}");
            }
        }
        match client.connectivity_stats().await {
            Ok(c) => state.connectivity = Some(c),
            Err(e) => {
                state.stats.api_error("connectivitystats");
                log_warn!("connectivity stats failed: {e}");
            }
        }
    }
    Ok(())
}

async fn poll_loop(cfg: &Config, client: &mut Client, mut state: State, shared: &RwLock<Bytes>) {
    let mut ticker = tokio::time::interval(cfg.poll_interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        ticker.tick().await;
        let started = Instant::now();
        let result = poll_once(cfg, client, &mut state).await;

        let st = &mut state.stats;
        st.polls_total += 1;
        st.last_poll_duration = started.elapsed().as_secs_f64();
        st.logins_total = client.logins();
        st.api_requests_total = client.requests();
        match result {
            Ok(()) => {
                if !st.last_poll_ok && st.polls_total > 1 {
                    log_info!("poll ok again");
                }
                st.last_poll_ok = true;
                st.last_success_timestamp = now_secs();
            }
            Err(e) => {
                // 前回のデータは残し、失敗したことは exporter のメトリクスで分かるようにする
                st.last_poll_ok = false;
                st.poll_failures_total += 1;
                log_error!("poll failed: {e}");
            }
        }

        let text = state.render();
        if let Ok(mut guard) = shared.write() {
            *guard = Bytes::from(text);
        }
    }
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
