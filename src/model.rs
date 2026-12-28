//! CV-CUE API のレスポンス型。
//!
//! 使うフィールドだけを定義し、欠けていても null でも落ちないようにしている。
//! フィールド名は CV-CUE の OpenAPI 定義（manageddevices v21 / clients v16 / aps v14 /
//! events v12 / troubleshooting v19 / locations v12）に合わせた。

use std::collections::HashMap;

use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// null を Default として扱う（serde の `default` は「キーが無い」場合しか効かないため）。
fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// 文字列でも数値でも文字列として読む。
fn string_or_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::String(s)) => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    })
}

/// locationId は `{"type":"locallocationid","id":2}` の形が基本。
/// 数値や文字列で来ても読めるようにしておく。
#[derive(Debug, Clone, Copy, Default)]
pub struct LocationRef(pub Option<i64>);

impl<'de> Deserialize<'de> for LocationRef {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        Ok(LocationRef(match v {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.parse().ok(),
            Value::Object(o) => o.get("id").and_then(|x| match x {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.parse().ok(),
                _ => None,
            }),
            _ => None,
        }))
    }
}

// ---- GET /manageddevices/aps ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ManagedDevicePage {
    #[serde(deserialize_with = "null_default")]
    pub managed_devices: Vec<ManagedDevice>,
    pub total_count: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ManagedDevice {
    pub box_id: Option<i64>,
    pub name: Option<String>,
    pub macaddress: Option<String>,
    pub model: Option<String>,
    pub software_version: Option<String>,
    pub ip_address: Option<String>,
    pub location_id: Option<LocationRef>,
    pub device_mode: Option<String>,
    pub template_name: Option<String>,
    pub group_name: Option<String>,
    pub active: Option<bool>,
    /// ACTIVE / INACTIVE / REBOOT
    pub state: Option<String>,
    /// UNUSED / CONNECTED / DISCONNECTED
    pub connection_status: Option<String>,
    pub device_config_status: Option<String>,
    pub config_push_status: Option<String>,
    pub upgrade_progress_status: Option<String>,
    pub upgrade_progress_percentage: Option<f64>,
    pub firmware_version_compliance_status: Option<String>,
    pub power_source: Option<String>,
    pub low_power_supply: Option<bool>,
    pub mesh_enabled: Option<bool>,
    pub fail_safe_mode: Option<bool>,
    /// NA / NO / YES
    pub any_tunnels_down: Option<String>,
    pub cip_tunnel_status: Option<String>,
    pub missing_vlans_detected: Option<bool>,
    pub monitored_vlan_count: Option<f64>,
    pub total_vlan_count: Option<f64>,
    pub quarantine_status: Option<String>,
    pub troubleshooting_status: Option<f64>,
    pub marked_for_replacement: Option<bool>,
    pub ble_status: Option<String>,
    pub afc_status: Option<String>,
    /// AP が起動した時刻（エポックミリ秒）
    pub up_since: Option<f64>,
    pub device_boot_time: Option<f64>,
    pub last_crashed_time: Option<f64>,
    pub assoc_count: Option<f64>,
    pub health_stats: Option<HealthStats>,
    pub reboot_info: Option<RebootInfo>,
    pub primary_wired_interface: Option<WiredInterface>,
    #[serde(deserialize_with = "null_default")]
    pub wired_interfaces: Vec<WiredInterface>,
    #[serde(deserialize_with = "null_default")]
    pub radios: Vec<PhysicalRadio>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HealthStats {
    pub min_cpu_utilization: Option<f64>,
    pub avg_cpu_utilization: Option<f64>,
    pub max_cpu_utilization: Option<f64>,
    pub last_avg_cpu_utilization: Option<f64>,
    pub min_memory_utilization: Option<f64>,
    pub avg_memory_utilization: Option<f64>,
    pub max_memory_utilization: Option<f64>,
    pub last_avg_memory_utilization: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RebootInfo {
    pub last_reboot_severity: Option<i64>,
    pub last_reboot_subcategory: Option<i64>,
    pub last_reboot_reason_id: Option<i64>,
}

/// AP の有線インターフェース（上流スイッチ、PoE、DHCP で得た情報）
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WiredInterface {
    pub name: Option<String>,
    pub primary_interface: Option<bool>,
    pub link_status: Option<f64>,
    pub link_speed: Option<f64>,
    #[serde(rename = "requestedPoEPower")]
    pub requested_poe_power: Option<f64>,
    #[serde(rename = "negotiatedPoEPower")]
    pub negotiated_poe_power: Option<f64>,
    #[serde(rename = "poEPortName")]
    pub poe_port_name: Option<String>,
    #[serde(rename = "nativeVLAN")]
    pub native_vlan: Option<f64>,
    #[serde(rename = "commVLAN")]
    pub comm_vlan: Option<f64>,
    pub switch_name: Option<String>,
    pub switch_port_id: Option<String>,
    pub switch_chassis_id: Option<String>,
    pub switch_vendor: Option<String>,
    #[serde(rename = "v4dhcpServerIp")]
    pub v4_dhcp_server_ip: Option<String>,
    #[serde(rename = "v4defaultGateway")]
    pub v4_default_gateway: Option<String>,
    #[serde(rename = "v4nameServer")]
    pub v4_name_server: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PhysicalRadio {
    pub radio_id: Option<i64>,
    pub operating_band: Option<String>,
    pub active: Option<bool>,
    pub channel: Option<f64>,
    pub noise_floor: Option<f64>,
    pub worst_client_rssi: Option<f64>,
    pub tx_power: Option<f64>,
    pub rf_utilization: Option<f64>,
    pub retry_rate: Option<f64>,
    pub upstream_usage: Option<f64>,
    pub downstream_usage: Option<f64>,
    #[serde(deserialize_with = "null_default")]
    pub wireless_interfaces: Vec<WirelessInterface>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WirelessInterface {
    pub ssid: Option<String>,
    pub active: Option<bool>,
    pub num_assoc_clients: Option<f64>,
}

// ---- GET /manageddevices/aps/radios ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RadioPage {
    #[serde(deserialize_with = "null_default")]
    pub managed_wifi_radios: Vec<ManagedWifiRadio>,
    pub total_count: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ManagedWifiRadio {
    pub radio_id: Option<i64>,
    pub box_id: Option<i64>,
    pub ap_name: Option<String>,
    pub location_id: Option<LocationRef>,
    pub protocol: Option<String>,
    pub active: Option<bool>,
    pub enabled: Option<bool>,
    pub ap_mode_configured: Option<bool>,
    pub channel: Option<f64>,
    #[serde(deserialize_with = "string_or_number")]
    pub channel_width: Option<String>,
    pub channel_punctured: Option<bool>,
    pub tx_power_mode: Option<String>,
    pub channel_selection_mode: Option<String>,
    pub multi_function_radio_status: Option<String>,
    pub number_of_clients: Option<f64>,
    pub noise_floor: Option<f64>,
    pub worst_client_rssi: Option<f64>,
    pub tx_power: Option<f64>,
    pub rf_utilization: Option<f64>,
    pub retry_rate: Option<f64>,
    pub upstream_usage: Option<f64>,
    pub downstream_usage: Option<f64>,
    pub total_chan_util: Option<f64>,
    pub self_tx: Option<f64>,
    pub self_rx: Option<f64>,
    pub obss_util: Option<f64>,
    pub non_wifi_util: Option<f64>,
}

// ---- GET /manageddevices/aps/wlans ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Wlan {
    pub ssid_profile_id: Option<i64>,
    pub ssid: Option<String>,
    pub security_type: Option<String>,
    pub guest: Option<bool>,
    #[serde(rename = "numberOfBGClients")]
    pub number_of_bg_clients: Option<f64>,
    #[serde(rename = "numberOfAClients")]
    pub number_of_a_clients: Option<f64>,
    #[serde(rename = "numberOf6GhzClients")]
    pub number_of_6ghz_clients: Option<f64>,
    #[serde(rename = "numberOfMLOClients")]
    pub number_of_mlo_clients: Option<f64>,
    #[serde(rename = "numberOfBGRadios")]
    pub number_of_bg_radios: Option<f64>,
    #[serde(rename = "numberOfARadios")]
    pub number_of_a_radios: Option<f64>,
    #[serde(rename = "numberOf6GhzRadios")]
    pub number_of_6ghz_radios: Option<f64>,
    pub number_of_devices: Option<f64>,
    pub uplink_usage: Option<f64>,
    pub downlink_usage: Option<f64>,
}

// ---- GET /clients ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientPage {
    #[serde(deserialize_with = "null_default")]
    pub client_list: Vec<WifiClient>,
    pub total_count: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WifiClient {
    pub active: Option<bool>,
    pub active_status: Option<bool>,
    pub snr: Option<f64>,
    pub os_type: Option<String>,
    pub vlan_id: Option<f64>,
    /// AUTHORIZED / EXTERNAL / UNCATEGORIZED / ROGUE / GUEST
    pub group: Option<String>,
    pub band_capability: Option<String>,
    pub sticky: Option<bool>,
    pub poor_coverage: Option<bool>,
    /// NO / YES / NA
    pub misbehaving: Option<String>,
    pub average_data_rate: Option<f64>,
    pub mlo_mode: Option<String>,
    pub radio: Option<ClientRadio>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientRadio {
    pub signal_strength: Option<f64>,
    /// A / B / BG / SIX など（接続しているバンドの見分けに使う）
    pub protocol: Option<String>,
    pub channel: Option<f64>,
    pub ssid: Option<String>,
    pub associated_ap_name: Option<String>,
    pub assoc_managed_device_box_id: Option<i64>,
    pub uplink_data_rate: Option<f64>,
    pub downlink_data_rate: Option<f64>,
    pub uplink_usage: Option<f64>,
    pub downlink_usage: Option<f64>,
    pub retry_rate: Option<f64>,
}

// ---- GET /aps（検出した AP。自前・外部・不正） ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DetectedApPage {
    #[serde(deserialize_with = "null_default")]
    pub ap_list: Vec<DetectedAp>,
    pub total_count: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DetectedAp {
    /// AUTHORIZED / ROGUE / EXTERNAL / UNCATEGORIZED / UNKNOWN
    pub group: Option<String>,
    pub active: Option<bool>,
    #[serde(deserialize_with = "null_default")]
    pub radios: Vec<DetectedRadio>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DetectedRadio {
    pub active: Option<bool>,
    pub channel: Option<f64>,
    pub protocol: Option<String>,
}

// ---- GET /troubleshooting/devicelogs ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceLogPage {
    #[serde(deserialize_with = "null_default")]
    pub device_logs: Vec<DeviceLog>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceLog {
    pub id: Option<i64>,
    pub device_name: Option<String>,
    pub device_box_id: Option<i64>,
    pub device_mac: Option<String>,
    pub type_id: Option<i64>,
    pub category: Option<String>,
    /// CRITICAL / ALERT / ERROR / INFO / DEBUG
    pub level: Option<String>,
    /// エポックミリ秒
    pub creation_date: Option<f64>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub en_description: Option<String>,
}

// ---- GET /events ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EventPage {
    #[serde(deserialize_with = "null_default")]
    pub event_list: Vec<Event>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    pub id: Option<i64>,
    /// SECURITY / SYSTEM / PERFORMANCE / WIFI
    pub major_type: Option<String>,
    pub intermediate_type: Option<String>,
    pub minor_type: Option<i64>,
    pub summary: Option<String>,
    pub event_severity: Option<String>,
    pub activity_status: Option<String>,
    /// エポックミリ秒
    pub start_time: Option<f64>,
    pub location_id: Option<LocationRef>,
}

// ---- GET /troubleshooting/networkhealth ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkHealthPage {
    pub parent_loc_health_metrics: Option<HealthByLocation>,
    #[serde(deserialize_with = "null_default")]
    pub children: Vec<HealthByLocation>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HealthByLocation {
    pub location_id: Option<LocationRef>,
    pub location_name: Option<String>,
    /// connectivity / performance / applicationExperience / infrastructure / wips。
    /// 各カテゴリの数値フィールドをまとめて扱うため、Map のまま持つ。
    #[serde(deserialize_with = "null_default")]
    pub data: HashMap<String, Value>,
}

// ---- GET /troubleshooting/clients/connectivitystats ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConnectivityStats {
    pub success_count: Option<f64>,
    pub failure_count: Option<f64>,
    #[serde(deserialize_with = "null_default")]
    pub success_details: Vec<Value>,
    #[serde(deserialize_with = "null_default")]
    pub failure_details: Vec<Value>,
}

// ---- GET /locations/tree ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LocationTree {
    #[serde(deserialize_with = "null_default")]
    pub locations: HashMap<String, Location>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Location {
    pub id: Option<LocationRef>,
    pub parent_id: Option<LocationRef>,
    pub name: Option<String>,
}

/// ロケーション ID → 「建物/フロア」のようなパスの対応表を作る。
/// ルート（親を持たないノード）は、AP が直接そこにいる場合を除いてパスから外す。
pub fn location_paths(tree: LocationTree) -> HashMap<i64, String> {
    let mut nodes: HashMap<i64, (Option<i64>, String)> = HashMap::new();
    for (key, loc) in tree.locations {
        let id = loc.id.and_then(|r| r.0).or_else(|| key.parse().ok());
        if let Some(id) = id {
            let parent = loc.parent_id.and_then(|r| r.0);
            nodes.insert(id, (parent, loc.name.unwrap_or_else(|| id.to_string())));
        }
    }

    let mut paths = HashMap::with_capacity(nodes.len());
    for &id in nodes.keys() {
        let mut names = Vec::new();
        let mut cur = Some(id);
        // 親をたどる。壊れたデータでループしないよう深さに上限を置く。
        for _ in 0..32 {
            let Some(c) = cur else { break };
            let Some((parent, name)) = nodes.get(&c) else {
                break;
            };
            if parent.is_none() && !names.is_empty() {
                break; // ルートは省く
            }
            names.push(name.as_str());
            cur = *parent;
        }
        names.reverse();
        paths.insert(id, names.join("/"));
    }
    paths
}

/// "BAND_2_4_GHZ" → "2.4GHz"
pub fn band_from_operating(b: &str) -> String {
    match b {
        "BAND_2_4_GHZ" => "2.4GHz".into(),
        "BAND_5_GHZ" => "5GHz".into(),
        "BAND_6_GHZ" => "6GHz".into(),
        other => other.trim_start_matches("BAND_").to_ascii_lowercase(),
    }
}

/// 無線の protocol（B / BG / A / SIX）→ バンド
pub fn band_from_protocol(p: &str) -> Option<String> {
    match p {
        "B" | "BG" => Some("2.4GHz".into()),
        "A" => Some("5GHz".into()),
        "SIX" => Some("6GHz".into()),
        _ => None,
    }
}

/// protocol とチャネルからバンドを決める。
/// 実機では 5GHz のチャネル（108 など）なのに protocol が BG の AP があったので、
/// 6GHz 以外はチャネル番号を優先する（1〜14 は 2.4GHz、32 以上は 5GHz）。
/// protocol が分からないときは、6GHz とチャネルが重なるので決めない。
pub fn band_from_protocol_and_channel(protocol: Option<&str>, channel: Option<f64>) -> String {
    match protocol.and_then(band_from_protocol) {
        Some(b) if b == "6GHz" => b,
        Some(b) => match channel {
            Some(c) if (1.0..=14.0).contains(&c) => "2.4GHz".into(),
            Some(c) if c >= 32.0 => "5GHz".into(),
            _ => b,
        },
        None => String::new(),
    }
}

/// エポック秒かミリ秒か分からない値を秒にそろえる。
pub fn epoch_seconds(v: f64) -> f64 {
    if v > 100_000_000_000.0 {
        v / 1000.0
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_device_with_nulls_and_missing_fields() {
        let json = r#"{"managedDevices":[{"boxId":1,"name":"ap1","radios":null,"wiredInterfaces":null,
            "locationId":{"type":"locallocationid","id":5},
            "primaryWiredInterface":{"name":"eth0","switchName":"sw1","switchPortId":"Ethernet3",
              "requestedPoEPower":25.5,"nativeVLAN":10}},{"boxId":2,"locationId":7}],
            "totalCount":2}"#;
        let page: ManagedDevicePage = serde_json::from_str(json).unwrap();
        assert_eq!(page.managed_devices.len(), 2);
        let d = &page.managed_devices[0];
        assert!(d.radios.is_empty());
        assert!(d.wired_interfaces.is_empty());
        assert_eq!(d.location_id.unwrap().0, Some(5));
        let w = d.primary_wired_interface.as_ref().unwrap();
        assert_eq!(w.switch_name.as_deref(), Some("sw1"));
        assert_eq!(w.requested_poe_power, Some(25.5));
        assert_eq!(w.native_vlan, Some(10.0));
        assert_eq!(page.managed_devices[1].location_id.unwrap().0, Some(7));
    }

    #[test]
    fn parses_wlan_and_client() {
        let w: Vec<Wlan> = serde_json::from_str(
            r#"[{"ssid":"event","numberOfBGClients":3,"numberOfAClients":10,"numberOf6GhzClients":1}]"#,
        )
        .unwrap();
        assert_eq!(w[0].number_of_a_clients, Some(10.0));
        let c: ClientPage = serde_json::from_str(
            r#"{"clientList":[{"snr":30,"radio":{"signalStrength":-60,"protocol":"A","ssid":"event",
            "assocManagedDeviceBoxId":1}}]}"#,
        )
        .unwrap();
        assert_eq!(
            c.client_list[0].radio.as_ref().unwrap().signal_strength,
            Some(-60.0)
        );
    }

    #[test]
    fn builds_location_paths_without_root() {
        let json = r#"{"locations":{
            "0":{"id":{"type":"locallocationid","id":0},"name":"Locations"},
            "1":{"id":{"type":"locallocationid","id":1},"parentId":{"type":"locallocationid","id":0},"name":"Hall A"},
            "2":{"id":{"type":"locallocationid","id":2},"parentId":{"type":"locallocationid","id":1},"name":"1F"}}}"#;
        let tree: LocationTree = serde_json::from_str(json).unwrap();
        let p = location_paths(tree);
        assert_eq!(p[&0], "Locations");
        assert_eq!(p[&1], "Hall A");
        assert_eq!(p[&2], "Hall A/1F");
    }

    #[test]
    fn helpers() {
        assert_eq!(band_from_operating("BAND_5_GHZ"), "5GHz");
        assert_eq!(band_from_protocol("BG").as_deref(), Some("2.4GHz"));
        assert_eq!(band_from_protocol("SIX").as_deref(), Some("6GHz"));
        assert_eq!(
            band_from_protocol_and_channel(Some("BG"), Some(108.0)),
            "5GHz"
        );
        assert_eq!(
            band_from_protocol_and_channel(Some("BG"), Some(6.0)),
            "2.4GHz"
        );
        assert_eq!(
            band_from_protocol_and_channel(Some("A"), Some(36.0)),
            "5GHz"
        );
        assert_eq!(
            band_from_protocol_and_channel(Some("SIX"), Some(5.0)),
            "6GHz"
        );
        assert_eq!(band_from_protocol_and_channel(None, Some(5.0)), "");
        assert_eq!(epoch_seconds(1_700_000_000_000.0), 1_700_000_000.0);
    }
}
