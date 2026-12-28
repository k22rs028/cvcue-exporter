//! API の結果をスナップショットにまとめ、Prometheus のテキスト形式に書き出す。
//!
//! 取得のたびに一度だけテキストを組み立てて保持し、/metrics はそれを返すだけにしている。

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use serde_json::Value;

use crate::events::IdTracker;
use crate::model::{
    band_from_operating, band_from_protocol, band_from_protocol_and_channel, epoch_seconds,
    ConnectivityStats, DetectedAp, HealthByLocation, LocationRef, ManagedDevice, ManagedWifiRadio,
    WifiClient, WiredInterface, Wlan,
};

// ---------------------------------------------------------------------------
// AP・無線・SSID のスナップショット
// ---------------------------------------------------------------------------

pub struct ApEntry {
    pub ap: String,
    pub location: String,
    pub mac: String,
    pub dev: ManagedDevice,
}

pub struct SsidRow {
    pub ap: String,
    pub location: String,
    pub radio: String,
    pub band: String,
    pub ssid: String,
    pub up: Option<bool>,
    pub clients: Option<f64>,
}

#[derive(Default)]
pub struct RadioRow {
    pub ap: String,
    pub location: String,
    pub radio: String,
    pub band: String,
    pub up: Option<bool>,
    pub enabled: Option<bool>,
    pub ap_mode: Option<bool>,
    pub clients: Option<f64>,
    pub channel: Option<f64>,
    pub channel_width_code: String,
    pub channel_punctured: Option<bool>,
    pub tx_power_mode: String,
    pub channel_selection_mode: String,
    pub multi_function: String,
    pub tx_power: Option<f64>,
    pub noise_floor: Option<f64>,
    pub worst_client_rssi: Option<f64>,
    pub rf_utilization: Option<f64>,
    pub retry_rate: Option<f64>,
    pub upstream_kb: Option<f64>,
    pub downstream_kb: Option<f64>,
    /// total / self_tx / self_rx / obss / non_wifi
    pub chan_util: [Option<f64>; 5],
}

#[derive(Default)]
pub struct Snapshot {
    pub aps: Vec<ApEntry>,
    pub ssids: Vec<SsidRow>,
    pub radios: Vec<RadioRow>,
    /// boxId → (AP 名, ロケーション)
    pub by_box: HashMap<i64, (String, String)>,
}

const STAT_LABELS: [&str; 4] = ["min", "avg", "max", "last_avg"];
const UTIL_LABELS: [&str; 5] = ["total", "self_tx", "self_rx", "obss", "non_wifi"];

fn location_name(r: Option<LocationRef>, locs: &HashMap<i64, String>) -> String {
    match r.and_then(|r| r.0) {
        Some(id) => locs.get(&id).cloned().unwrap_or_else(|| id.to_string()),
        None => String::new(),
    }
}

fn opt_id(v: Option<i64>) -> String {
    v.map(|v| v.to_string()).unwrap_or_default()
}

impl Snapshot {
    pub fn build(
        devices: Vec<ManagedDevice>,
        radios: Option<Vec<ManagedWifiRadio>>,
        locs: &HashMap<i64, String>,
    ) -> Self {
        let mut snap = Snapshot::default();
        // (boxId, radioId) → snap.radios の添字
        let mut radio_index: HashMap<(i64, i64), usize> = HashMap::new();

        for mut d in devices {
            let mac = d.macaddress.clone().unwrap_or_default();
            let ap = d
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .or_else(|| (!mac.is_empty()).then(|| mac.clone()))
                .unwrap_or_else(|| opt_id(d.box_id));
            let location = location_name(d.location_id, locs);
            if let Some(b) = d.box_id {
                snap.by_box.insert(b, (ap.clone(), location.clone()));
            }

            for r in std::mem::take(&mut d.radios) {
                let radio = opt_id(r.radio_id);
                let band = r
                    .operating_band
                    .as_deref()
                    .map(band_from_operating)
                    .unwrap_or_default();
                for wi in &r.wireless_interfaces {
                    let Some(ssid) = wi.ssid.clone().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    snap.ssids.push(SsidRow {
                        ap: ap.clone(),
                        location: location.clone(),
                        radio: radio.clone(),
                        band: band.clone(),
                        ssid,
                        up: wi.active,
                        clients: wi.num_assoc_clients,
                    });
                }
                if let (Some(b), Some(rid)) = (d.box_id, r.radio_id) {
                    radio_index.insert((b, rid), snap.radios.len());
                }
                snap.radios.push(RadioRow {
                    ap: ap.clone(),
                    location: location.clone(),
                    radio,
                    band,
                    up: r.active,
                    channel: r.channel,
                    tx_power: r.tx_power,
                    noise_floor: r.noise_floor,
                    worst_client_rssi: r.worst_client_rssi,
                    rf_utilization: r.rf_utilization,
                    retry_rate: r.retry_rate,
                    upstream_kb: r.upstream_usage,
                    downstream_kb: r.downstream_usage,
                    ..Default::default()
                });
            }

            snap.aps.push(ApEntry {
                ap,
                location,
                mac,
                dev: d,
            });
        }

        // radios API の値で上書き・補完する（チャネル利用率の内訳や設定のモードはこちらにしかない）
        for r in radios.unwrap_or_default() {
            let key = r.box_id.zip(r.radio_id);
            let idx = match key.and_then(|k| radio_index.get(&k).copied()) {
                Some(i) => i,
                None => {
                    let (ap, location) = r
                        .box_id
                        .and_then(|b| snap.by_box.get(&b).cloned())
                        .unwrap_or_else(|| {
                            (
                                r.ap_name.clone().unwrap_or_else(|| opt_id(r.box_id)),
                                location_name(r.location_id, locs),
                            )
                        });
                    snap.radios.push(RadioRow {
                        ap,
                        location,
                        radio: opt_id(r.radio_id),
                        ..Default::default()
                    });
                    if let Some(k) = key {
                        radio_index.insert(k, snap.radios.len() - 1);
                    }
                    snap.radios.len() - 1
                }
            };
            let row = &mut snap.radios[idx];
            if row.band.is_empty() {
                if let Some(b) = r.protocol.as_deref().and_then(band_from_protocol) {
                    row.band = b;
                }
            }
            row.up = r.active.or(row.up);
            row.enabled = r.enabled;
            row.ap_mode = r.ap_mode_configured;
            row.clients = r.number_of_clients.or(row.clients);
            row.channel = r.channel.or(row.channel);
            row.channel_width_code = r.channel_width.unwrap_or_default();
            row.channel_punctured = r.channel_punctured;
            row.tx_power_mode = r.tx_power_mode.unwrap_or_default();
            row.channel_selection_mode = r.channel_selection_mode.unwrap_or_default();
            row.multi_function = r.multi_function_radio_status.unwrap_or_default();
            row.tx_power = r.tx_power.or(row.tx_power);
            row.noise_floor = r.noise_floor.or(row.noise_floor);
            row.worst_client_rssi = r.worst_client_rssi.or(row.worst_client_rssi);
            row.rf_utilization = r.rf_utilization.or(row.rf_utilization);
            row.retry_rate = r.retry_rate.or(row.retry_rate);
            row.upstream_kb = r.upstream_usage.or(row.upstream_kb);
            row.downstream_kb = r.downstream_usage.or(row.downstream_kb);
            row.chan_util = [
                r.total_chan_util,
                r.self_tx,
                r.self_rx,
                r.obss_util,
                r.non_wifi_util,
            ];
        }

        snap.aps.sort_by(|a, b| a.ap.cmp(&b.ap));
        snap.ssids
            .sort_by(|a, b| (&a.ap, &a.radio, &a.ssid).cmp(&(&b.ap, &b.radio, &b.ssid)));
        snap.radios
            .sort_by(|a, b| (&a.ap, &a.radio).cmp(&(&b.ap, &b.radio)));
        snap
    }
}

// ---------------------------------------------------------------------------
// クライアント一覧と、検出した AP の集計
// ---------------------------------------------------------------------------

/// 信号強度の区切り（dBm）。good: -67 以上 / fair: -75 以上 / weak: -80 以上 / poor: それ未満
const SIGNAL_LABELS: [&str; 4] = ["good", "fair", "weak", "poor"];

fn signal_bucket(rssi: f64) -> usize {
    if rssi >= -67.0 {
        0
    } else if rssi >= -75.0 {
        1
    } else if rssi >= -80.0 {
        2
    } else {
        3
    }
}

#[derive(Default, Clone)]
pub struct Avg {
    sum: f64,
    n: f64,
    min: Option<f64>,
}

impl Avg {
    fn add(&mut self, v: Option<f64>) {
        if let Some(v) = v {
            self.sum += v;
            self.n += 1.0;
            self.min = Some(self.min.map_or(v, |m| m.min(v)));
        }
    }
    fn avg(&self) -> Option<f64> {
        (self.n > 0.0).then(|| self.sum / self.n)
    }
}

#[derive(Default, Clone)]
pub struct RadioClients {
    pub count: f64,
    pub signal: Avg,
    pub snr: Avg,
    pub buckets: [f64; 4],
    pub retry: Avg,
    pub up_rate: Avg,
    pub down_rate: Avg,
    pub sticky: f64,
    pub poor_coverage: f64,
    pub misbehaving: f64,
}

#[derive(Default, Clone)]
pub struct SsidClients {
    pub clients: f64,
    pub up_usage: f64,
    pub down_usage: f64,
}

/// クライアント一覧の集計結果。MAC アドレスはラベルにしない（端末の数だけ系列が増えるため）。
#[derive(Default, Clone)]
pub struct ClientAgg {
    /// (AP, ロケーション, バンド)
    pub radios: BTreeMap<(String, String, String), RadioClients>,
    /// (AP, ロケーション, バンド, SSID)
    pub ssids: BTreeMap<(String, String, String, String), SsidClients>,
    pub os: BTreeMap<String, f64>,
    pub vlans: BTreeMap<(String, String), f64>,
    pub groups: BTreeMap<String, f64>,
    pub band_capability: BTreeMap<String, f64>,
    /// AP に接続しているクライアントの数
    pub associated: f64,
    /// WIPS のセンサーが見ているだけで、管理下の AP に接続していないクライアントの数
    pub unassociated: f64,
    pub truncated: bool,
}

/// 実機では、値が無いときに信号強度 -5000、再送率 -1、SNR 0 が入っていた。
/// それらは平均に入れない。
fn valid_signal(v: Option<f64>) -> Option<f64> {
    v.filter(|s| (-150.0..0.0).contains(s))
}
fn valid_snr(v: Option<f64>) -> Option<f64> {
    v.filter(|s| *s > 0.0)
}
fn valid_non_negative(v: Option<f64>) -> Option<f64> {
    v.filter(|s| *s >= 0.0)
}

fn lower_or(v: &Option<String>, default: &str) -> String {
    v.as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| default.to_string())
}

pub fn aggregate_clients(
    clients: &[WifiClient],
    by_box: &HashMap<i64, (String, String)>,
) -> ClientAgg {
    let mut agg = ClientAgg::default();
    for c in clients {
        if c.active_status == Some(false) || c.active == Some(false) {
            continue;
        }
        // 分類と対応バンドは、接続していない端末（WIPS が見ているだけ）も含めて数える
        *agg.groups.entry(lower_or(&c.group, "unknown")).or_default() += 1.0;
        *agg.band_capability
            .entry(lower_or(&c.band_capability, "unknown"))
            .or_default() += 1.0;

        // ここから下は、管理下の AP に接続しているクライアントだけ
        let assoc = c.radio.as_ref().and_then(|r| {
            if let Some(ap) = r.assoc_managed_device_box_id.and_then(|b| by_box.get(&b)) {
                return Some(ap.clone());
            }
            r.associated_ap_name
                .clone()
                .filter(|n| !n.is_empty())
                .map(|n| (n, String::new()))
        });
        let (Some(r), Some((ap, location))) = (&c.radio, assoc) else {
            agg.unassociated += 1.0;
            continue;
        };
        agg.associated += 1.0;
        let band = band_from_protocol_and_channel(r.protocol.as_deref(), r.channel);

        let rc = agg
            .radios
            .entry((ap.clone(), location.clone(), band.clone()))
            .or_default();
        rc.count += 1.0;
        let signal = valid_signal(r.signal_strength);
        rc.signal.add(signal);
        if let Some(s) = signal {
            rc.buckets[signal_bucket(s)] += 1.0;
        }
        rc.snr.add(valid_snr(c.snr));
        rc.retry.add(valid_non_negative(r.retry_rate));
        rc.up_rate.add(valid_non_negative(r.uplink_data_rate));
        rc.down_rate.add(valid_non_negative(r.downlink_data_rate));
        if c.sticky == Some(true) {
            rc.sticky += 1.0;
        }
        if c.poor_coverage == Some(true) {
            rc.poor_coverage += 1.0;
        }
        if c.misbehaving.as_deref() == Some("YES") {
            rc.misbehaving += 1.0;
        }

        let ssid = r.ssid.clone().unwrap_or_default();
        if !ssid.is_empty() {
            let s = agg
                .ssids
                .entry((ap, location, band, ssid.clone()))
                .or_default();
            s.clients += 1.0;
            s.up_usage += r.uplink_usage.unwrap_or_default();
            s.down_usage += r.downlink_usage.unwrap_or_default();
        }
        let vlan = c.vlan_id.map(|v| format!("{v}")).unwrap_or_default();
        *agg.vlans.entry((ssid, vlan)).or_default() += 1.0;
        *agg.os
            .entry(
                c.os_type
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "unknown".into()),
            )
            .or_default() += 1.0;
    }
    agg
}

/// 検出した AP の集計
#[derive(Default, Clone)]
pub struct DetectedAgg {
    /// 分類 → AP 数
    pub aps: BTreeMap<String, f64>,
    /// (分類, バンド, チャネル) → 無線の数
    pub radios: BTreeMap<(String, String, String), f64>,
    pub truncated: bool,
}

pub fn aggregate_detected(aps: &[DetectedAp]) -> DetectedAgg {
    let mut agg = DetectedAgg::default();
    for a in aps {
        if a.active == Some(false) {
            continue;
        }
        let group = lower_or(&a.group, "unknown");
        *agg.aps.entry(group.clone()).or_default() += 1.0;
        for r in &a.radios {
            if r.active == Some(false) {
                continue;
            }
            let band = band_from_protocol_and_channel(r.protocol.as_deref(), r.channel);
            let channel = r.channel.map(|c| format!("{c}")).unwrap_or_default();
            *agg.radios
                .entry((group.clone(), band, channel))
                .or_default() += 1.0;
        }
    }
    agg
}

// ---------------------------------------------------------------------------
// exporter 自身の状態
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Stats {
    pub polls_total: u64,
    pub poll_failures_total: u64,
    pub logins_total: u64,
    pub api_requests_total: u64,
    pub last_poll_ok: bool,
    pub last_poll_duration: f64,
    pub last_success_timestamp: f64,
    pub api_errors: HashMap<&'static str, u64>,
}

impl Stats {
    pub fn api_error(&mut self, endpoint: &'static str) {
        *self.api_errors.entry(endpoint).or_default() += 1;
    }
}

// ---------------------------------------------------------------------------
// テキスト形式への書き出し
// ---------------------------------------------------------------------------

struct Family {
    name: &'static str,
    help: &'static str,
    kind: &'static str,
    samples: String,
}

#[derive(Default)]
struct Builder {
    families: Vec<Family>,
    index: HashMap<&'static str, usize>,
}

fn escape_label(v: &str, out: &mut String) {
    for c in v.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
}

fn fmt_value(v: f64, out: &mut String) {
    if v.is_nan() {
        out.push_str("NaN");
    } else if v.is_infinite() {
        out.push_str(if v > 0.0 { "+Inf" } else { "-Inf" });
    } else {
        let _ = write!(out, "{v}");
    }
}

impl Builder {
    fn sample(
        &mut self,
        name: &'static str,
        help: &'static str,
        kind: &'static str,
        labels: &[(&str, &str)],
        value: Option<f64>,
    ) {
        let Some(value) = value else { return };
        let idx = *self.index.entry(name).or_insert_with(|| {
            self.families.push(Family {
                name,
                help,
                kind,
                samples: String::new(),
            });
            self.families.len() - 1
        });
        let s = &mut self.families[idx].samples;
        s.push_str(name);
        if !labels.is_empty() {
            s.push('{');
            for (i, (k, v)) in labels.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(k);
                s.push_str("=\"");
                escape_label(v, s);
                s.push('"');
            }
            s.push('}');
        }
        s.push(' ');
        fmt_value(value, s);
        s.push('\n');
    }

    fn gauge(
        &mut self,
        name: &'static str,
        help: &'static str,
        labels: &[(&str, &str)],
        v: Option<f64>,
    ) {
        self.sample(name, help, "gauge", labels, v);
    }

    fn counter(
        &mut self,
        name: &'static str,
        help: &'static str,
        labels: &[(&str, &str)],
        v: Option<f64>,
    ) {
        self.sample(name, help, "counter", labels, v);
    }

    fn finish(self) -> String {
        let mut out = String::new();
        for f in self.families {
            let _ = writeln!(out, "# HELP {} {}", f.name, f.help);
            let _ = writeln!(out, "# TYPE {} {}", f.name, f.kind);
            out.push_str(&f.samples);
        }
        out
    }
}

fn b(v: Option<bool>) -> Option<f64> {
    v.map(|x| if x { 1.0 } else { 0.0 })
}

fn s(v: &Option<String>) -> &str {
    v.as_deref().unwrap_or_default()
}

fn render_ap(m: &mut Builder, e: &ApEntry, health_divisor: f64) {
    let d = &e.dev;
    let l = [("ap", e.ap.as_str()), ("location", e.location.as_str())];
    m.gauge(
        "cvcue_ap_info",
        "AP information (value is always 1).",
        &[
            l[0],
            l[1],
            ("mac", &e.mac),
            ("model", s(&d.model)),
            ("ip", s(&d.ip_address)),
            ("version", s(&d.software_version)),
            ("mode", s(&d.device_mode)),
            ("template", s(&d.template_name)),
            ("group", s(&d.group_name)),
        ],
        Some(1.0),
    );
    m.gauge(
        "cvcue_ap_up",
        "1 if CV-CUE reports the AP as active.",
        &l,
        b(d.active
            .or_else(|| d.connection_status.as_deref().map(|st| st == "CONNECTED"))),
    );
    m.gauge(
        "cvcue_ap_status_info",
        "AP state, connection, configuration and upgrade status (value is always 1).",
        &[
            l[0],
            l[1],
            ("state", s(&d.state)),
            ("connection", s(&d.connection_status)),
            ("config", s(&d.device_config_status)),
            ("config_push", s(&d.config_push_status)),
            ("upgrade", s(&d.upgrade_progress_status)),
            (
                "firmware_compliance",
                s(&d.firmware_version_compliance_status),
            ),
        ],
        Some(1.0),
    );
    m.gauge(
        "cvcue_ap_clients",
        "Clients associated with the AP.",
        &l,
        d.assoc_count,
    );
    m.gauge(
        "cvcue_ap_up_since_timestamp_seconds",
        "Unix time when the AP came up.",
        &l,
        d.up_since.filter(|v| *v > 0.0).map(epoch_seconds),
    );
    m.gauge(
        "cvcue_ap_boot_timestamp_seconds",
        "Unix time of the last AP boot.",
        &l,
        d.device_boot_time.filter(|v| *v > 0.0).map(epoch_seconds),
    );
    m.gauge(
        "cvcue_ap_last_crash_timestamp_seconds",
        "Unix time of the last AP crash.",
        &l,
        d.last_crashed_time.filter(|v| *v > 0.0).map(epoch_seconds),
    );
    if let Some(r) = &d.reboot_info {
        m.gauge(
            "cvcue_ap_last_reboot_info",
            "Reason of the last AP reboot as CV-CUE codes (value is always 1).",
            &[
                l[0],
                l[1],
                ("reason_id", &opt_id(r.last_reboot_reason_id)),
                ("severity", &opt_id(r.last_reboot_severity)),
                ("subcategory", &opt_id(r.last_reboot_subcategory)),
            ],
            Some(1.0),
        );
    }
    m.gauge(
        "cvcue_ap_upgrade_progress_percent",
        "Progress of the running firmware upgrade.",
        &l,
        d.upgrade_progress_percentage,
    );

    if let Some(h) = &d.health_stats {
        let scale = |v: Option<f64>| v.map(|x| x / health_divisor);
        let cpu = [
            h.min_cpu_utilization,
            h.avg_cpu_utilization,
            h.max_cpu_utilization,
            h.last_avg_cpu_utilization,
        ];
        let mem = [
            h.min_memory_utilization,
            h.avg_memory_utilization,
            h.max_memory_utilization,
            h.last_avg_memory_utilization,
        ];
        for (i, stat) in STAT_LABELS.iter().enumerate() {
            let ls = [l[0], l[1], ("stat", stat)];
            m.gauge(
                "cvcue_ap_cpu_utilization_percent",
                "AP CPU utilization (raw API value / CVCUE_HEALTH_DIVISOR).",
                &ls,
                scale(cpu[i]),
            );
            m.gauge(
                "cvcue_ap_memory_utilization_percent",
                "AP memory utilization (raw API value / CVCUE_HEALTH_DIVISOR).",
                &ls,
                scale(mem[i]),
            );
        }
    }

    // 状態のフラグ
    m.gauge(
        "cvcue_ap_low_power_supply",
        "1 if the AP reports a low power supply.",
        &l,
        b(d.low_power_supply),
    );
    if d.power_source.is_some() {
        m.gauge(
            "cvcue_ap_power_info",
            "Power source of the AP (value is always 1).",
            &[l[0], l[1], ("source", s(&d.power_source))],
            Some(1.0),
        );
    }
    m.gauge(
        "cvcue_ap_mesh_enabled",
        "1 if mesh is enabled on the AP.",
        &l,
        b(d.mesh_enabled),
    );
    m.gauge(
        "cvcue_ap_fail_safe_mode",
        "1 if the AP runs in fail-safe mode.",
        &l,
        b(d.fail_safe_mode),
    );
    m.gauge(
        "cvcue_ap_tunnels_down",
        "1 if any tunnel of the AP is down (absent when not applicable).",
        &l,
        match d.any_tunnels_down.as_deref() {
            Some("YES") => Some(1.0),
            Some("NO") => Some(0.0),
            _ => None,
        },
    );
    if let Some(st) = &d.cip_tunnel_status {
        m.gauge(
            "cvcue_ap_cip_tunnel_up",
            "1 if the Cloud Integration Point tunnel is connected.",
            &l,
            Some(if st == "CONNECTED" { 1.0 } else { 0.0 }),
        );
    }
    m.gauge(
        "cvcue_ap_missing_vlans_detected",
        "1 if the AP detected VLANs missing on its uplink.",
        &l,
        b(d.missing_vlans_detected),
    );
    m.gauge(
        "cvcue_ap_monitored_vlans",
        "VLANs monitored by the AP.",
        &l,
        d.monitored_vlan_count,
    );
    m.gauge(
        "cvcue_ap_vlans",
        "VLANs seen by the AP.",
        &l,
        d.total_vlan_count,
    );
    m.gauge(
        "cvcue_ap_troubleshooting",
        "1 if troubleshooting is running on the AP.",
        &l,
        d.troubleshooting_status
            .map(|v| if v != 0.0 { 1.0 } else { 0.0 }),
    );
    m.gauge(
        "cvcue_ap_marked_for_replacement",
        "1 if the AP is marked for replacement.",
        &l,
        b(d.marked_for_replacement),
    );
    if let Some(q) = &d.quarantine_status {
        m.gauge(
            "cvcue_ap_quarantine_info",
            "WIPS quarantine status of the AP (value is always 1).",
            &[l[0], l[1], ("status", q)],
            Some(1.0),
        );
    }

    // 有線インターフェース（上流スイッチ・PoE）
    let mut wired: Vec<&WiredInterface> = d.wired_interfaces.iter().collect();
    if wired.is_empty() {
        if let Some(p) = &d.primary_wired_interface {
            wired.push(p);
        }
    }
    for w in wired {
        let port = w.name.clone().unwrap_or_default();
        let lp = [l[0], l[1], ("port", port.as_str())];
        m.gauge(
            "cvcue_ap_lldp_neighbor_info",
            "Upstream switch of the AP port (value is always 1).",
            &[
                lp[0],
                lp[1],
                lp[2],
                (
                    "primary",
                    if w.primary_interface == Some(true) {
                        "true"
                    } else {
                        "false"
                    },
                ),
                ("switch", s(&w.switch_name)),
                ("switch_port", s(&w.switch_port_id)),
                ("switch_vendor", s(&w.switch_vendor)),
                ("switch_chassis_id", s(&w.switch_chassis_id)),
                ("poe_port", s(&w.poe_port_name)),
            ],
            Some(1.0),
        );
        m.gauge(
            "cvcue_ap_port_ip_info",
            "Gateway, DHCP server and DNS learned on the AP port (value is always 1).",
            &[
                lp[0],
                lp[1],
                lp[2],
                ("gateway", s(&w.v4_default_gateway)),
                ("dhcp_server", s(&w.v4_dhcp_server_ip)),
                ("dns", s(&w.v4_name_server)),
            ],
            Some(1.0),
        );
        m.gauge(
            "cvcue_ap_port_link_status",
            "Link status code of the AP port, as reported.",
            &lp,
            w.link_status,
        );
        m.gauge(
            "cvcue_ap_port_link_speed",
            "Link speed of the AP port, as reported.",
            &lp,
            w.link_speed,
        );
        for (kind, v) in [
            ("requested", w.requested_poe_power),
            ("negotiated", w.negotiated_poe_power),
        ] {
            m.gauge(
                "cvcue_ap_port_poe_power",
                "PoE power of the AP port (requested / negotiated), as reported.",
                &[lp[0], lp[1], lp[2], ("kind", kind)],
                v,
            );
        }
        m.gauge(
            "cvcue_ap_port_native_vlan",
            "Native VLAN of the AP port.",
            &lp,
            w.native_vlan,
        );
        m.gauge(
            "cvcue_ap_port_comm_vlan",
            "VLAN the AP uses to talk to CV-CUE.",
            &lp,
            w.comm_vlan,
        );
    }
}

fn render_radio(m: &mut Builder, r: &RadioRow) {
    // バンドが分からずチャネルも 0 の無線（C-460 のスキャン専用の無線など）は出さない
    if r.band.is_empty() && r.channel.unwrap_or(0.0) == 0.0 {
        return;
    }
    let l = [
        ("ap", r.ap.as_str()),
        ("location", r.location.as_str()),
        ("radio", r.radio.as_str()),
        ("band", r.band.as_str()),
    ];
    m.gauge(
        "cvcue_radio_info",
        "Radio settings (value is always 1). channel_width is the CV-CUE code.",
        &[
            l[0],
            l[1],
            l[2],
            l[3],
            ("tx_power_mode", &r.tx_power_mode),
            ("channel_selection_mode", &r.channel_selection_mode),
            ("channel_width", &r.channel_width_code),
            ("multi_function", &r.multi_function),
        ],
        Some(1.0),
    );
    m.gauge("cvcue_radio_up", "1 if the radio is active.", &l, b(r.up));
    m.gauge(
        "cvcue_radio_enabled",
        "1 if the radio is enabled in the configuration.",
        &l,
        b(r.enabled),
    );
    m.gauge(
        "cvcue_radio_ap_mode",
        "1 if the radio serves clients (AP mode).",
        &l,
        b(r.ap_mode),
    );
    m.gauge(
        "cvcue_radio_clients",
        "Clients associated with the radio.",
        &l,
        r.clients,
    );
    m.gauge(
        "cvcue_radio_channel",
        "Current channel number.",
        &l,
        r.channel,
    );
    m.gauge(
        "cvcue_radio_channel_punctured",
        "1 if the channel is punctured.",
        &l,
        b(r.channel_punctured),
    );
    m.gauge(
        "cvcue_radio_tx_power_dbm",
        "Transmit power in dBm.",
        &l,
        r.tx_power,
    );
    m.gauge(
        "cvcue_radio_noise_floor_dbm",
        "Noise floor in dBm.",
        &l,
        r.noise_floor,
    );
    m.gauge(
        "cvcue_radio_worst_client_rssi_dbm",
        "RSSI of the weakest associated client in dBm (only while clients are associated).",
        &l,
        r.worst_client_rssi
            .filter(|_| r.clients.unwrap_or(0.0) > 0.0),
    );
    m.gauge(
        "cvcue_radio_rf_utilization_percent",
        "RF utilization in percent (the API reports it multiplied by 100).",
        &l,
        r.rf_utilization.map(|v| v / 100.0),
    );
    m.gauge(
        "cvcue_radio_retry_rate_percent",
        "Retransmission rate in percent.",
        &l,
        r.retry_rate,
    );
    for (dir, v) in [("upstream", r.upstream_kb), ("downstream", r.downstream_kb)] {
        m.gauge(
            "cvcue_radio_usage_kilobytes",
            "Data usage reported by CV-CUE in KB.",
            &[l[0], l[1], l[2], l[3], ("direction", dir)],
            v,
        );
    }
    for (t, v) in UTIL_LABELS.iter().zip(r.chan_util) {
        m.gauge(
            "cvcue_radio_channel_utilization_percent",
            "Channel utilization in percent by type.",
            &[l[0], l[1], l[2], l[3], ("type", t)],
            v,
        );
    }
}

fn render_wlans(m: &mut Builder, wlans: &[Wlan]) {
    for w in wlans {
        let ssid = s(&w.ssid);
        // 同じ名前の SSID が別のプロファイルで複数あるので、profile_id で区別する
        let profile = opt_id(w.ssid_profile_id);
        let l = [("ssid", ssid), ("profile_id", profile.as_str())];
        m.gauge(
            "cvcue_wlan_info",
            "SSID profile (value is always 1).",
            &[
                ("ssid", ssid),
                ("profile_id", profile.as_str()),
                ("security", s(&w.security_type)),
                (
                    "guest",
                    if w.guest == Some(true) {
                        "true"
                    } else {
                        "false"
                    },
                ),
            ],
            Some(1.0),
        );
        for (band, clients, radios) in [
            ("2.4GHz", w.number_of_bg_clients, w.number_of_bg_radios),
            ("5GHz", w.number_of_a_clients, w.number_of_a_radios),
            ("6GHz", w.number_of_6ghz_clients, w.number_of_6ghz_radios),
        ] {
            let lb = [l[0], l[1], ("band", band)];
            m.gauge(
                "cvcue_wlan_clients",
                "Clients on the SSID by band.",
                &lb,
                clients,
            );
            m.gauge(
                "cvcue_wlan_radios",
                "Radios serving the SSID by band.",
                &lb,
                radios,
            );
        }
        m.gauge(
            "cvcue_wlan_mlo_clients",
            "Clients on the SSID using MLO.",
            &l,
            w.number_of_mlo_clients,
        );
        m.gauge(
            "cvcue_wlan_aps",
            "APs using the SSID profile.",
            &l,
            w.number_of_devices,
        );
        for (dir, v) in [
            ("upstream", w.uplink_usage),
            ("downstream", w.downlink_usage),
        ] {
            m.gauge(
                "cvcue_wlan_usage",
                "Data usage of the SSID as reported by CV-CUE.",
                &[l[0], l[1], ("direction", dir)],
                v,
            );
        }
    }
}

fn render_clients(m: &mut Builder, agg: &ClientAgg) {
    for ((ap, location, band), r) in &agg.radios {
        let l = [
            ("ap", ap.as_str()),
            ("location", location.as_str()),
            ("band", band.as_str()),
        ];
        m.gauge(
            "cvcue_client_list_radio_clients",
            "Active clients per AP and band (from the client list).",
            &l,
            Some(r.count),
        );
        for (stat, sig, snr) in [
            ("avg", r.signal.avg(), r.snr.avg()),
            ("min", r.signal.min, r.snr.min),
        ] {
            m.gauge(
                "cvcue_radio_client_signal_dbm",
                "Signal strength of the clients (avg / min).",
                &[l[0], l[1], l[2], ("stat", stat)],
                sig,
            );
            m.gauge(
                "cvcue_radio_client_snr_db",
                "SNR of the clients (avg / min).",
                &[l[0], l[1], l[2], ("stat", stat)],
                snr,
            );
        }
        for (i, sig) in SIGNAL_LABELS.iter().enumerate() {
            m.gauge(
                "cvcue_radio_clients_by_signal",
                "Clients by signal: good >= -67, fair >= -75, weak >= -80, poor < -80 dBm.",
                &[l[0], l[1], l[2], ("signal", sig)],
                Some(r.buckets[i]),
            );
        }
        m.gauge(
            "cvcue_radio_client_retry_rate_percent",
            "Average retry rate of the clients.",
            &l,
            r.retry.avg(),
        );
        for (dir, rate) in [("uplink", &r.up_rate), ("downlink", &r.down_rate)] {
            m.gauge(
                "cvcue_radio_client_data_rate",
                "Average data rate of the clients, as reported.",
                &[l[0], l[1], l[2], ("direction", dir)],
                rate.avg(),
            );
        }
        m.gauge(
            "cvcue_radio_sticky_clients",
            "Clients marked as sticky.",
            &l,
            Some(r.sticky),
        );
        m.gauge(
            "cvcue_radio_poor_coverage_clients",
            "Clients with poor coverage.",
            &l,
            Some(r.poor_coverage),
        );
        m.gauge(
            "cvcue_radio_misbehaving_clients",
            "Clients marked as misbehaving.",
            &l,
            Some(r.misbehaving),
        );
    }
    for ((ap, location, band, ssid), v) in &agg.ssids {
        let l = [
            ("ap", ap.as_str()),
            ("location", location.as_str()),
            ("band", band.as_str()),
            ("ssid", ssid.as_str()),
        ];
        m.gauge(
            "cvcue_client_list_ssid_clients",
            "Active clients per AP, band and SSID (from the client list).",
            &l,
            Some(v.clients),
        );
        for (dir, u) in [("uplink", v.up_usage), ("downlink", v.down_usage)] {
            m.gauge(
                "cvcue_client_list_ssid_usage",
                "Sum of client data usage per AP, band and SSID, as reported.",
                &[l[0], l[1], l[2], l[3], ("direction", dir)],
                Some(u),
            );
        }
    }
    for ((ssid, vlan), n) in &agg.vlans {
        m.gauge(
            "cvcue_clients_by_vlan",
            "Active clients by SSID and VLAN.",
            &[("ssid", ssid), ("vlan", vlan)],
            Some(*n),
        );
    }
    for (os, n) in &agg.os {
        m.gauge(
            "cvcue_clients_by_os",
            "Active clients by OS.",
            &[("os", os)],
            Some(*n),
        );
    }
    for (g, n) in &agg.groups {
        m.gauge(
            "cvcue_clients_by_group",
            "Active clients by WIPS group.",
            &[("group", g)],
            Some(*n),
        );
    }
    for (c, n) in &agg.band_capability {
        m.gauge(
            "cvcue_clients_by_band_capability",
            "Active clients by band capability.",
            &[("capability", c)],
            Some(*n),
        );
    }
    for (state, n) in [
        ("associated", agg.associated),
        ("unassociated", agg.unassociated),
    ] {
        m.gauge(
            "cvcue_clients",
            "Active clients in the client list (associated to a managed AP, or only seen by WIPS).",
            &[("state", state)],
            Some(n),
        );
    }
    m.gauge(
        "cvcue_exporter_client_list_truncated",
        "1 if the client list reached CVCUE_CLIENT_LIMIT, so client counts may be too low.",
        &[],
        Some(if agg.truncated { 1.0 } else { 0.0 }),
    );
}

fn render_detected(m: &mut Builder, agg: &DetectedAgg) {
    for (group, n) in &agg.aps {
        m.gauge(
            "cvcue_detected_aps",
            "Active APs seen over the air by WIPS group.",
            &[("group", group)],
            Some(*n),
        );
    }
    for ((group, band, channel), n) in &agg.radios {
        m.gauge(
            "cvcue_detected_radios",
            "Active radios seen over the air by WIPS group, band and channel.",
            &[("group", group), ("band", band), ("channel", channel)],
            Some(*n),
        );
    }
    m.gauge(
        "cvcue_exporter_detected_list_truncated",
        "1 if the detected AP list reached CVCUE_DETECTED_AP_LIMIT.",
        &[],
        Some(if agg.truncated { 1.0 } else { 0.0 }),
    );
}

fn render_health(m: &mut Builder, rows: &[(String, &HealthByLocation)]) {
    for (location, h) in rows {
        let mut cats: Vec<_> = h.data.iter().collect();
        cats.sort_by(|a, b| a.0.cmp(b.0));
        for (category, v) in cats {
            let Some(obj) = v.as_object() else { continue };
            let l = [
                ("location", location.as_str()),
                ("category", category.as_str()),
            ];
            let num = |k: &str| obj.get(k).and_then(Value::as_f64);
            // 0 件のときも API は 0 % を返すが、「全部失敗」に見えるので出さない
            let percent = num("successPercent").filter(|_| num("totalCount") != Some(0.0));
            m.gauge(
                "cvcue_network_health_success_percent",
                "Network health over the last hour: share of good results by category (absent when there are no results).",
                &l,
                percent,
            );
            m.gauge(
                "cvcue_network_health_success",
                "Network health: good results by category.",
                &l,
                num("successCount"),
            );
            m.gauge(
                "cvcue_network_health_total",
                "Network health: all results by category.",
                &l,
                num("totalCount"),
            );
            let mut fields: Vec<_> = obj.iter().collect();
            fields.sort_by(|a, b| a.0.cmp(b.0));
            for (field, fv) in fields {
                if matches!(
                    field.as_str(),
                    "successPercent" | "successCount" | "totalCount"
                ) {
                    continue;
                }
                m.gauge(
                    "cvcue_network_health_detail",
                    "Network health breakdown (e.g. connectivity: association, dhcp; wips: rogue).",
                    &[l[0], l[1], ("field", field.as_str())],
                    fv.as_f64(),
                );
            }
        }
    }
}

fn render_connectivity(m: &mut Builder, c: &ConnectivityStats) {
    m.gauge(
        "cvcue_client_connectivity_successes",
        "Successful client connections, as reported.",
        &[],
        c.success_count,
    );
    m.gauge(
        "cvcue_client_connectivity_failures_total_count",
        "Failed client connections, as reported.",
        &[],
        c.failure_count,
    );
    let item = |v: &Value, key: &str| -> Option<(String, f64)> {
        let label = v
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| v.get("code").and_then(Value::as_i64).map(|c| c.to_string()))?;
        Some((label, v.get("count").and_then(Value::as_f64)?))
    };
    let mut failures: BTreeMap<String, f64> = BTreeMap::new();
    for v in &c.failure_details {
        if let Some((k, n)) = item(v, "failure") {
            *failures.entry(k).or_default() += n;
        }
    }
    for (reason, n) in failures {
        m.gauge(
            "cvcue_client_connectivity_failures",
            "Failed client connections by reason, as reported.",
            &[("reason", &reason)],
            Some(n),
        );
    }
    let mut warnings: BTreeMap<String, f64> = BTreeMap::new();
    for v in &c.success_details {
        if let Some((k, n)) = item(v, "warning") {
            *warnings.entry(k).or_default() += n;
        }
    }
    for (w, n) in warnings {
        m.gauge(
            "cvcue_client_connectivity_warnings",
            "Successful client connections with warnings, by warning.",
            &[("warning", &w)],
            Some(n),
        );
    }
}

fn render_tracker(
    m: &mut Builder,
    t: &IdTracker,
    names: &[&'static str],
    total: &'static str,
    last: &'static str,
    help: &'static str,
) {
    for (labels, c) in &t.counts {
        let l: Vec<(&str, &str)> = names
            .iter()
            .zip(labels.iter())
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        m.counter(total, help, &l, Some(c.total as f64));
        m.gauge(
            last,
            "Unix time of the latest event of this kind.",
            &l,
            Some(c.last_timestamp),
        );
    }
}

pub struct RenderInput<'a> {
    pub snap: Option<&'a Snapshot>,
    pub wlans: Option<&'a [Wlan]>,
    pub clients: Option<&'a ClientAgg>,
    pub detected: Option<&'a DetectedAgg>,
    pub health: Vec<(String, &'a HealthByLocation)>,
    pub connectivity: Option<&'a ConnectivityStats>,
    pub device_logs: &'a IdTracker,
    pub events: &'a IdTracker,
    pub stats: &'a Stats,
    pub health_divisor: f64,
}

pub fn render(input: &RenderInput) -> String {
    let mut m = Builder::default();

    if let Some(snap) = input.snap {
        for a in &snap.aps {
            render_ap(&mut m, a, input.health_divisor);
        }
        for x in &snap.ssids {
            let l = [
                ("ap", x.ap.as_str()),
                ("location", x.location.as_str()),
                ("radio", x.radio.as_str()),
                ("band", x.band.as_str()),
                ("ssid", x.ssid.as_str()),
            ];
            m.gauge(
                "cvcue_ssid_up",
                "1 if the SSID is active on the radio.",
                &l,
                b(x.up),
            );
            m.gauge(
                "cvcue_ssid_clients",
                "Clients associated with the SSID on the radio.",
                &l,
                x.clients,
            );
        }
        for r in &snap.radios {
            render_radio(&mut m, r);
        }
    }
    if let Some(w) = input.wlans {
        render_wlans(&mut m, w);
    }
    if let Some(c) = input.clients {
        render_clients(&mut m, c);
    }
    if let Some(d) = input.detected {
        render_detected(&mut m, d);
    }
    render_health(&mut m, &input.health);
    if let Some(c) = input.connectivity {
        render_connectivity(&mut m, c);
    }
    render_tracker(
        &mut m,
        input.device_logs,
        &["ap", "level", "event"],
        "cvcue_ap_events_total",
        "cvcue_ap_last_event_timestamp_seconds",
        "AP events from the device logs since the exporter started.",
    );
    render_tracker(
        &mut m,
        input.events,
        &["type", "subtype", "severity"],
        "cvcue_events_total",
        "cvcue_last_event_timestamp_seconds",
        "CV-CUE events (security, system, performance, Wi-Fi) since the exporter started.",
    );

    let st = input.stats;
    m.gauge(
        "cvcue_exporter_last_poll_success",
        "1 if the last poll of the CV-CUE API succeeded.",
        &[],
        Some(if st.last_poll_ok { 1.0 } else { 0.0 }),
    );
    m.gauge(
        "cvcue_exporter_last_poll_duration_seconds",
        "Duration of the last poll.",
        &[],
        Some(st.last_poll_duration),
    );
    m.gauge(
        "cvcue_exporter_last_success_timestamp_seconds",
        "Unix time of the last successful poll (0 if none yet).",
        &[],
        Some(st.last_success_timestamp),
    );
    m.gauge(
        "cvcue_exporter_aps",
        "APs in the data currently exported.",
        &[],
        Some(input.snap.map_or(0.0, |s| s.aps.len() as f64)),
    );
    m.counter(
        "cvcue_exporter_polls_total",
        "Polls of the CV-CUE API.",
        &[],
        Some(st.polls_total as f64),
    );
    m.counter(
        "cvcue_exporter_poll_failures_total",
        "Polls that failed.",
        &[],
        Some(st.poll_failures_total as f64),
    );
    m.counter(
        "cvcue_exporter_logins_total",
        "Session logins to CV-CUE.",
        &[],
        Some(st.logins_total as f64),
    );
    m.counter(
        "cvcue_exporter_api_requests_total",
        "Requests sent to the CV-CUE API.",
        &[],
        Some(st.api_requests_total as f64),
    );
    let mut errs: Vec<_> = st.api_errors.iter().collect();
    errs.sort();
    for (endpoint, n) in errs {
        m.counter(
            "cvcue_exporter_api_errors_total",
            "Failed API calls by endpoint.",
            &[("endpoint", endpoint)],
            Some(*n as f64),
        );
    }

    m.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ClientRadio;

    #[test]
    fn escapes_and_groups() {
        let mut s = String::new();
        escape_label("a\"b\\c\nd", &mut s);
        assert_eq!(s, "a\\\"b\\\\c\\nd");

        let mut m = Builder::default();
        m.gauge("x", "h", &[("a", "1")], Some(1.0));
        m.gauge("y", "h", &[], Some(2.0));
        m.gauge("x", "h", &[("a", "2")], Some(3.5));
        m.gauge("x", "h", &[("a", "3")], None);
        assert_eq!(
            m.finish(),
            "# HELP x h\n# TYPE x gauge\nx{a=\"1\"} 1\nx{a=\"2\"} 3.5\n# HELP y h\n# TYPE y gauge\ny 2\n"
        );
    }

    #[test]
    fn health_percent_absent_without_results() {
        let h: HealthByLocation = serde_json::from_str(
            r#"{"data":{"connectivity":{"successPercent":0,"successCount":0,"totalCount":0},
                        "wips":{"successPercent":100,"successCount":63,"totalCount":63}}}"#,
        )
        .unwrap();
        let mut m = Builder::default();
        render_health(&mut m, &[("hall".to_string(), &h)]);
        let out = m.finish();
        assert!(!out.contains(
            "cvcue_network_health_success_percent{location=\"hall\",category=\"connectivity\"}"
        ));
        assert!(out.contains(
            "cvcue_network_health_success_percent{location=\"hall\",category=\"wips\"} 100"
        ));
        assert!(out
            .contains("cvcue_network_health_total{location=\"hall\",category=\"connectivity\"} 0"));
    }

    #[test]
    fn aggregates_clients_and_detected() {
        let by_box: HashMap<i64, (String, String)> =
            [(1, ("ap1".to_string(), "Hall".to_string()))].into();
        let c = |sig: f64, proto: &str, ssid: &str| WifiClient {
            snr: Some(sig + 95.0),
            os_type: Some("iOS".into()),
            vlan_id: Some(10.0),
            group: Some("AUTHORIZED".into()),
            sticky: Some(sig < -80.0),
            radio: Some(ClientRadio {
                signal_strength: Some(sig),
                protocol: Some(proto.into()),
                ssid: Some(ssid.into()),
                assoc_managed_device_box_id: Some(1),
                uplink_usage: Some(10.0),
                ..Default::default()
            }),
            ..Default::default()
        };
        // WIPS が見ているだけの端末（実機の値をまねる）
        let unassoc = WifiClient {
            snr: Some(0.0),
            group: Some("UNCATEGORIZED".into()),
            radio: Some(ClientRadio {
                signal_strength: Some(-5000.0),
                protocol: Some("BG".into()),
                retry_rate: Some(-1.0),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut bad = c(-65.0, "A", "event");
        bad.radio.as_mut().unwrap().signal_strength = Some(-5000.0);
        bad.radio.as_mut().unwrap().retry_rate = Some(-1.0);
        let agg = aggregate_clients(
            &[
                c(-60.0, "A", "event"),
                c(-82.0, "A", "event"),
                c(-70.0, "BG", "staff"),
                unassoc,
            ],
            &by_box,
        );
        assert_eq!(agg.associated, 3.0);
        assert_eq!(agg.unassociated, 1.0);
        assert_eq!(agg.groups["uncategorized"], 1.0);
        assert!(!agg.radios.keys().any(|k| k.0.is_empty()));
        // 値が無い印（-5000、-1）は平均に入れない
        let agg2 = aggregate_clients(&[bad], &by_box);
        let r = &agg2.radios[&("ap1".to_string(), "Hall".to_string(), "5GHz".to_string())];
        assert_eq!(r.count, 1.0);
        assert_eq!(r.signal.avg(), None);
        assert_eq!(r.retry.avg(), None);
        assert_eq!(r.buckets, [0.0; 4]);
        let r5 = &agg.radios[&("ap1".to_string(), "Hall".to_string(), "5GHz".to_string())];
        assert_eq!(r5.count, 2.0);
        assert_eq!(r5.buckets, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(r5.sticky, 1.0);
        assert_eq!(r5.signal.avg(), Some(-71.0));
        let k = (
            "ap1".to_string(),
            "Hall".to_string(),
            "5GHz".to_string(),
            "event".to_string(),
        );
        assert_eq!(agg.ssids[&k].clients, 2.0);
        assert_eq!(agg.ssids[&k].up_usage, 20.0);
        assert_eq!(agg.os["iOS"], 3.0);
        assert_eq!(agg.vlans[&("event".to_string(), "10".to_string())], 2.0);

        let det: Vec<DetectedAp> = serde_json::from_str(
            r#"[{"group":"EXTERNAL","radios":[{"channel":36,"protocol":"A"},{"channel":6,"protocol":"BG"}]},
                {"group":"EXTERNAL","radios":[{"channel":36,"protocol":"A"}]},
                {"group":"ROGUE","active":false,"radios":[{"channel":1,"protocol":"BG"}]}]"#,
        )
        .unwrap();
        let d = aggregate_detected(&det);
        assert_eq!(d.aps["external"], 2.0);
        assert!(!d.aps.contains_key("rogue"));
        assert_eq!(
            d.radios[&("external".to_string(), "5GHz".to_string(), "36".to_string())],
            2.0
        );

        // protocol が BG でもチャネル 108 なら 5GHz
        let det: Vec<DetectedAp> = serde_json::from_str(
            r#"[{"group":"EXTERNAL","radios":[{"channel":108,"protocol":"BG"}]}]"#,
        )
        .unwrap();
        let d = aggregate_detected(&det);
        assert_eq!(
            d.radios[&(
                "external".to_string(),
                "5GHz".to_string(),
                "108".to_string()
            )],
            1.0
        );
    }
}
