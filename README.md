# cvcue-exporter

English | [日本語](README.ja.md)

A Prometheus exporter for **Arista CV-CUE** (CloudVision CUE / Cognitive Unified Edge) Wi-Fi.

cvcue-exporter is a CV-CUE exporter written in Rust.
It polls the CV-CUE REST API and exposes access points (APs), radios, SSIDs, aggregated client statistics, nearby APs, device logs, events and network health as Prometheus metrics.
It works with both the cloud-hosted CV-CUE (API keys from Launchpad) and on-premises CV-CUE (local user login).

> [!NOTE]
> This is an unofficial tool and is not affiliated with Arista Networks.

The exporter polls the API in the background at a fixed interval.
`/metrics` only returns the text built by the last poll, so a Prometheus scrape never hits the CV-CUE API.
Resident memory is a few MB (about 4 MB against the mock API).

Client MAC addresses are never used as labels.
Every new device would create new series, and Prometheus would get slower over time.
Client information is aggregated per AP, band and SSID instead.

## APIs used

| API | How often | Purpose |
|---|---|---|
| `POST /session` | When the session expires | Login (API key, or username and password on-premises) |
| `GET /manageddevices/aps` | Every poll | APs, radios, SSIDs, wired interfaces (upstream switch, PoE) |
| `GET /manageddevices/aps/radios` | Every poll | Channel utilization breakdown, configured modes |
| `GET /manageddevices/aps/wlans` | Every poll | Clients and traffic per SSID profile |
| `GET /clients?activestatus=true` | Every poll | Connected clients (used for aggregation) |
| `GET /aps?activestatus=true` | Every poll | APs seen over the air (authorized, external, rogue) |
| `GET /troubleshooting/devicelogs` | Every poll | AP events (device logs) |
| `GET /events` | Every poll | CV-CUE events (security, system, performance, Wi-Fi) |
| `GET /troubleshooting/networkhealth` | Every 10th poll | Network health per location (last hour) |
| `GET /troubleshooting/clients/connectivitystats` | Every 10th poll | Client connection successes and failures |
| `GET /locations/tree` | Every 10th poll | Location names |

The session is reused.
On 401, 403 or a redirect, the exporter logs in again once and retries the request.
It logs out on shutdown (SIGTERM or Ctrl-C).

## Prerequisites

1. In CV-CUE, open **SYSTEM > Advanced Settings > Base URLs for APIs** and note the base URL of the Configuration and Management API.
2. For the cloud-hosted CV-CUE, create an API key (Key ID and Key Value) in **Launchpad > Admin > Keys**.
   The exporter only reads data.
   A read-only role is a good place to start.
3. For on-premises CV-CUE, use the login ID and password of a local user.
   If the server uses a self-signed certificate, point `CVCUE_CA_CERT` to it.

## Installation

### .deb package (Debian / Ubuntu)

```sh
curl -LO https://github.com/k22rs028/cvcue-exporter/releases/latest/download/cvcue-exporter_amd64.deb
sudo apt install ./cvcue-exporter_amd64.deb
```

On ARM machines (such as a Raspberry Pi), use `cvcue-exporter_arm64.deb`.
The binary is statically linked, so it runs on any distribution regardless of the glibc version.

What the package installs:

| Path | Contents |
|---|---|
| `/usr/bin/cvcue-exporter` | The exporter |
| `/etc/cvcue-exporter/cvcue-exporter.env` | Configuration file (mode 0600, kept on upgrade) |
| `/usr/lib/systemd/system/cvcue-exporter.service` | systemd unit |

Installing the package does not start the service.
Edit the configuration file first, then enable it.

```sh
sudoedit /etc/cvcue-exporter/cvcue-exporter.env
sudo systemctl daemon-reload
sudo systemctl enable --now cvcue-exporter
```

To upgrade, install the new `.deb` with the same two commands and run `sudo systemctl restart cvcue-exporter`.

### .rpm package (Rocky Linux / AlmaLinux / RHEL / Fedora)

```sh
curl -LO https://github.com/k22rs028/cvcue-exporter/releases/latest/download/cvcue-exporter.x86_64.rpm
sudo dnf install ./cvcue-exporter.x86_64.rpm
```

On ARM machines, use `cvcue-exporter.aarch64.rpm`.
The package installs the same files as the .deb, and does not start the service either.
Edit the configuration file and enable the service with the same commands as above.

- Upgrading with `dnf` restarts the service if it is running.
- The configuration file is kept on upgrade.
- Removing the package stops and disables the service.

If Prometheus runs on another machine, open the port in firewalld.

```sh
sudo firewall-cmd --permanent --add-port=9910/tcp
sudo firewall-cmd --reload
```

On Rocky Linux 8 (systemd 239), a few warnings about unknown options such as `ProtectClock` appear in the logs.
systemd only skips hardening options it does not know, and the exporter works normally.

### tar.gz (other distributions)

```sh
curl -LO https://github.com/k22rs028/cvcue-exporter/releases/latest/download/cvcue-exporter_linux_amd64.tar.gz
tar xzf cvcue-exporter_linux_amd64.tar.gz
cd cvcue-exporter_linux_amd64
sudo install -m 0755 cvcue-exporter /usr/bin/
sudo install -d -m 0755 /etc/cvcue-exporter
sudo install -m 0600 .env.example /etc/cvcue-exporter/cvcue-exporter.env
sudo install -m 0644 dist/cvcue-exporter.service /etc/systemd/system/
```

Then edit the configuration file and run `systemctl enable --now cvcue-exporter`, as with the .deb.
On SELinux systems such as Rocky Linux, restore the file labels first.

```sh
sudo restorecon -Rv /usr/bin/cvcue-exporter /etc/cvcue-exporter /etc/systemd/system/cvcue-exporter.service
```

### Build from source

```sh
cargo build --release
```

The binary is written to `target/release/cvcue-exporter`.
Install it the same way as the tar.gz.

## Running locally

```sh
cp .env.example .env     # then edit it
cvcue-exporter           # or ./target/release/cvcue-exporter when built from source
```

A `.env` file in the current directory is loaded automatically.
Use `--env-file PATH` to load a file from somewhere else.
If the same variable is also set in the environment, the environment wins.

Metrics are served at `http://<host>:9910/metrics`.
If the base URL does not end with `/wifi/api`, it is appended automatically.

## Running with systemd

Logs: `journalctl -u cvcue-exporter -f`.
Event log: `/var/lib/cvcue-exporter/events.jsonl`.
After changing the configuration, run `sudo systemctl restart cvcue-exporter`.

The configuration file is read through systemd's `EnvironmentFile=`.
systemd reads it as root before dropping privileges, so the file can stay at mode 0600.
The service runs as a dynamically created user (`DynamicUser=yes`) and can only write to `/var/lib/cvcue-exporter`.
Writes and system calls are restricted further (`systemd-analyze security` reports 1.5 / OK).

## Configuration

Set options in a `.env` file or as environment variables.
A `.env` file has one `KEY=VALUE` per line.
Values may be wrapped in `"` or `'`.
Inline comments are not supported, to match the format of systemd's `EnvironmentFile=`.
Unknown variables starting with `CVCUE_` are reported as likely typos at startup.

| Variable | Default | Description |
|---|---|---|
| `CVCUE_BASE_URL` | (required) | Base URL of the API |
| `CVCUE_KEY_ID` / `CVCUE_KEY_VALUE` | | API key for the cloud-hosted CV-CUE |
| `CVCUE_USERNAME` / `CVCUE_PASSWORD` | | User for on-premises CV-CUE |
| `CVCUE_LISTEN` | `0.0.0.0:9910` | Listen address |
| `CVCUE_POLL_INTERVAL` | `60` | Polling interval in seconds (10 or more) |
| `CVCUE_HTTP_TIMEOUT` | `20` | Timeout per request in seconds |
| `CVCUE_SESSION_TIMEOUT` | `3600` | Session idle timeout in seconds |
| `CVCUE_PAGE_SIZE` | `1000` | Items per page |
| `CVCUE_LOCATION_ID` | none | Limit to one location subtree |
| `CVCUE_NODE_ID` | none | Node ID of a child server in a cluster |
| `CVCUE_CID` | none | Customer ID when the key spans several customers |
| `CVCUE_CA_CERT` | none | Extra CA certificate to trust (PEM) |
| `CVCUE_HEALTH_DIVISOR` | `100` | Divisor for AP CPU / memory values (see below) |
| `CVCUE_CLIENT_IDENTIFIER` | `cvcue-exporter` | Client identifier sent at login |
| `CVCUE_FETCH_RADIO_STATS` | `true` | Fetch `aps/radios` |
| `CVCUE_FETCH_WLANS` | `true` | Fetch `aps/wlans` |
| `CVCUE_FETCH_CLIENTS` | `true` | Fetch and aggregate the client list |
| `CVCUE_CLIENT_LIMIT` | `10000` | Maximum number of clients to fetch |
| `CVCUE_FETCH_DETECTED_APS` | `true` | Count APs seen over the air |
| `CVCUE_DETECTED_AP_LIMIT` | `5000` | Maximum number of detected APs to fetch |
| `CVCUE_FETCH_DEVICE_LOGS` | `true` | Follow device logs |
| `CVCUE_FETCH_EVENTS` | `true` | Follow CV-CUE events |
| `CVCUE_FETCH_HEALTH` | `true` | Fetch network health and connectivity statistics |
| `CVCUE_EVENT_LOG` | none | JSON Lines file to append device logs and events to |

`CVCUE_KEY_VALUE` and `CVCUE_PASSWORD` can also be read from a file by adding `_FILE` to the variable name.

## Prometheus configuration

```yaml
scrape_configs:
  - job_name: cvcue
    scrape_interval: 60s
    static_configs:
      - targets: ["exporter-host:9910"]
```

One target (the exporter) is enough.
Adding APs does not add targets; it adds series with different labels.

## Metrics

Per-AP metrics have the labels `ap` and `location`.
Per-radio metrics have `ap`, `location`, `radio` and `band` (`2.4GHz` / `5GHz` / `6GHz`).
`location` is the location path, such as `Hall A/1F`.

AP status

| Name | Description |
|---|---|
| `cvcue_ap_info` | Always 1, with `mac`, `model`, `ip`, `version`, `mode`, `template` and `group` labels |
| `cvcue_ap_up` | 1 if the AP is active |
| `cvcue_ap_status_info` | Detailed state (`state`, `connection`, `config`, `config_push`, `upgrade`, `firmware_compliance`) |
| `cvcue_ap_clients` | Connected clients |
| `cvcue_ap_up_since_timestamp_seconds` / `cvcue_ap_boot_timestamp_seconds` | When the AP came up |
| `cvcue_ap_last_crash_timestamp_seconds` | When the AP last crashed |
| `cvcue_ap_last_reboot_info` | Reason for the last reboot (CV-CUE codes: `reason_id`, `severity`, `subcategory`) |
| `cvcue_ap_upgrade_progress_percent` | Firmware upgrade progress |
| `cvcue_ap_cpu_utilization_percent` / `cvcue_ap_memory_utilization_percent` | CPU / memory utilization (`stat` = min / avg / max / last_avg) |
| `cvcue_ap_low_power_supply` | 1 if the AP is underpowered |
| `cvcue_ap_power_info` | Power source (`source`) |
| `cvcue_ap_mesh_enabled` / `cvcue_ap_fail_safe_mode` | 1 if mesh is enabled / the AP runs in fail-safe mode |
| `cvcue_ap_tunnels_down` | 1 if any tunnel is down |
| `cvcue_ap_cip_tunnel_up` | 1 if the tunnel to the Cloud Integration Point is up |
| `cvcue_ap_missing_vlans_detected` | 1 if VLANs missing upstream were detected |
| `cvcue_ap_monitored_vlans` / `cvcue_ap_vlans` | Monitored VLANs / VLANs seen |
| `cvcue_ap_troubleshooting` / `cvcue_ap_marked_for_replacement` | 1 if the AP is being troubleshot / marked for replacement |
| `cvcue_ap_quarantine_info` | WIPS quarantine status (`status`) |

Wired interfaces (adds a `port` label)

| Name | Description |
|---|---|
| `cvcue_ap_lldp_neighbor_info` | Upstream switch (`switch`, `switch_port`, `switch_vendor`, `switch_chassis_id`, `poe_port`, `primary`) |
| `cvcue_ap_port_ip_info` | Gateway, DHCP server and DNS (`gateway`, `dhcp_server`, `dns`) |
| `cvcue_ap_port_link_status` / `cvcue_ap_port_link_speed` | Link status code / link speed (as reported) |
| `cvcue_ap_port_poe_power` | PoE power (`kind` = requested / negotiated, as reported) |
| `cvcue_ap_port_native_vlan` / `cvcue_ap_port_comm_vlan` | Native VLAN / VLAN used to talk to CV-CUE |

Radios (labels: `ap`, `location`, `radio`, `band`)

Radios with no band and channel 0, such as the dedicated scanning radio of the C-460, are not exported.

| Name | Description |
|---|---|
| `cvcue_radio_info` | Configured modes (`tx_power_mode`, `channel_selection_mode`, `channel_width`, `multi_function`) |
| `cvcue_radio_up` / `cvcue_radio_enabled` / `cvcue_radio_ap_mode` | 1 if the radio is operating / enabled in the configuration / in AP mode |
| `cvcue_radio_clients` | Connected clients |
| `cvcue_radio_channel` | Channel number |
| `cvcue_radio_channel_punctured` | 1 if puncturing is active |
| `cvcue_radio_tx_power_dbm` / `cvcue_radio_noise_floor_dbm` | Transmit power / noise floor |
| `cvcue_radio_worst_client_rssi_dbm` | RSSI of the weakest client |
| `cvcue_radio_channel_utilization_percent` | Channel utilization (`type` = total / self_tx / self_rx / obss / non_wifi) |
| `cvcue_radio_rf_utilization_percent` / `cvcue_radio_retry_rate_percent` | RF utilization / retry rate |
| `cvcue_radio_usage_kilobytes` | Traffic (`direction` = upstream / downstream) |

SSIDs

| Name | Description |
|---|---|
| `cvcue_ssid_up` / `cvcue_ssid_clients` | SSID state / clients per radio (adds an `ssid` label) |
| `cvcue_wlan_info` | SSID profile (`ssid`, `profile_id`, `security`, `guest`) |
| `cvcue_wlan_clients` / `cvcue_wlan_radios` | Clients / radios per SSID (`band`) |
| `cvcue_wlan_mlo_clients` / `cvcue_wlan_aps` | MLO clients / APs broadcasting the SSID |
| `cvcue_wlan_usage` | Traffic per SSID (`direction`, as reported) |

All `cvcue_wlan_*` metrics have both `ssid` and `profile_id` labels, because the same SSID name can exist in several profiles.

Client aggregates (from the client list; labels: `ap`, `location`, `band`)

The client list also contains clients that are only seen by WIPS and not associated to a managed AP.
Only associated clients are aggregated per AP, band and SSID.
Values that CV-CUE uses for "not available" (signal -5000, retry rate -1, SNR 0) are left out of the averages.

| Name | Description |
|---|---|
| `cvcue_client_list_radio_clients` | Clients per AP and band |
| `cvcue_radio_client_signal_dbm` / `cvcue_radio_client_snr_db` | Signal strength / SNR (`stat` = avg / min) |
| `cvcue_radio_clients_by_signal` | Clients by signal strength (`signal` = good ≥ -67 / fair ≥ -75 / weak ≥ -80 / poor) |
| `cvcue_radio_client_retry_rate_percent` | Average retry rate |
| `cvcue_radio_client_data_rate` | Average data rate (`direction` = uplink / downlink, as reported) |
| `cvcue_radio_sticky_clients` / `cvcue_radio_poor_coverage_clients` / `cvcue_radio_misbehaving_clients` | Sticky / poor-coverage / misbehaving clients |
| `cvcue_client_list_ssid_clients` / `cvcue_client_list_ssid_usage` | Clients / traffic per AP, band and SSID |
| `cvcue_clients_by_vlan` / `cvcue_clients_by_os` | Associated clients by SSID and VLAN / OS |
| `cvcue_clients_by_group` / `cvcue_clients_by_band_capability` | All clients, including unassociated ones, by WIPS category / supported bands |
| `cvcue_clients` | Clients in total (`state` = associated / unassociated) |

Nearby APs (seen over the air)

| Name | Description |
|---|---|
| `cvcue_detected_aps` | APs by category (`group` = authorized / external / rogue / uncategorized) |
| `cvcue_detected_radios` | Radios by category, band and channel (how crowded each channel is) |

Network health (labels: `location`, `category`)

| Name | Description |
|---|---|
| `cvcue_network_health_success_percent` | Success rate over the last hour (`category` = connectivity / performance / applicationExperience / infrastructure / wips; absent when there are no results) |
| `cvcue_network_health_success` / `cvcue_network_health_total` | Successes / total |
| `cvcue_network_health_detail` | Breakdown (`field` = association / authentication / dhcp / dns / lowCoverage / highRetryRate / rogue and so on) |
| `cvcue_client_connectivity_successes` / `cvcue_client_connectivity_failures_total_count` | Successful / failed connections |
| `cvcue_client_connectivity_failures` | Failures by reason (`reason`) |
| `cvcue_client_connectivity_warnings` | Connections that succeeded with a warning (`warning`) |

Events

| Name | Description |
|---|---|
| `cvcue_ap_events_total` | Device log entries (`ap`, `level`, `event`) |
| `cvcue_ap_last_event_timestamp_seconds` | Time of the last device log entry of each kind |
| `cvcue_events_total` | CV-CUE events (`type`, `subtype`, `severity`) |
| `cvcue_last_event_timestamp_seconds` | Time of the last event of each kind |

All counts start when the exporter starts.
Events from before startup start at 0 (they are still written to the event log).

The exporter itself

| Name | Description |
|---|---|
| `cvcue_exporter_last_poll_success` | 1 if the last poll succeeded |
| `cvcue_exporter_last_success_timestamp_seconds` | Time of the last successful poll |
| `cvcue_exporter_last_poll_duration_seconds` | Duration of the last poll in seconds |
| `cvcue_exporter_aps` | APs currently exported |
| `cvcue_exporter_polls_total` / `_poll_failures_total` | Polls / failed polls |
| `cvcue_exporter_logins_total` / `_api_requests_total` | Logins / API requests |
| `cvcue_exporter_api_errors_total` | Failures per API (`endpoint` label) |
| `cvcue_exporter_client_list_truncated` / `_detected_list_truncated` | 1 if a list was cut off at its limit |

If fetching the AP list fails, the exporter keeps serving the previous data.
If another API fails, the previous values are used for that part.
Use `cvcue_exporter_last_success_timestamp_seconds` to check whether the data is stale.

## Tracking channel changes

- Changes in `cvcue_radio_channel`.
  `changes(cvcue_radio_channel[1h])` shows how many times the channel changed in an hour.
- Device logs.
  CV-CUE writes `Channel change detected` and `Channel Selection` to the device logs, so `cvcue_ap_events_total` counts them.
  `increase(cvcue_ap_events_total{event="Channel change detected"}[1h])` shows the changes per AP.
  Each entry is also written to the log (journald) and the event log (JSON Lines).

A line of the event log looks like this:

```json
{"source":"devicelog","id":2,"time":"2026-12-09T02:45:44Z","timestamp":1796784344.5,"ap":"hall-01","level":"ERROR","event":"Channel Changed","description":"Radar detected on channel 52, moved to 100","category":null,"type_id":null}
```

After a restart, IDs already in the event log are treated as seen.
The same event is never written twice.

## PromQL examples

```promql
# Clients per AP
cvcue_ap_clients

# Clients per SSID
sum by (ssid) (cvcue_wlan_clients)

# APs that are down
cvcue_ap_up == 0

# Radios that changed channel 3 or more times in an hour
changes(cvcue_radio_channel[1h]) >= 3

# Radios with heavy interference from other BSSs
cvcue_radio_channel_utilization_percent{type="obss"} > 30

# External APs on the same channel
cvcue_detected_radios{group="external"}

# Radios with many clients on a weak signal
cvcue_radio_clients_by_signal{signal=~"weak|poor"} > 5

# New HIGH-severity events
increase(cvcue_events_total{severity="HIGH"}[10m]) > 0
```

## Things to verify on real hardware

Field names follow the public CV-CUE OpenAPI definitions (manageddevices v21 / clients v16 / aps v14 / events v12 / troubleshooting v19 / locations v12 / session v11).
The following points could not be determined from the definitions.

- **Units of AP CPU / memory**
  A public LogicMonitor integration script divides these by 100, so the default divisor is 100.
  On a C-460, this gave plausible values (CPU a few percent, memory 20 to 35 percent).
  If the values differ from the UI, change `CVCUE_HEALTH_DIVISOR` (for example, `1` to use the raw values).
- **Unit and period of traffic (`usage`)**
  Radio traffic is documented in KB.
  The definitions do not say whether it is cumulative or a recent window, so it is exported as a gauge.
  The unit of SSID and client traffic is not documented.
- **Units of data rate, PoE power and link status codes**: exported as reported.
- **`channel_width` values**: the CV-CUE codes (0, 1, ...) are used as label values.
- **Paging `startindex`**
  It is treated as an item offset.
  With the default page size of 1000, most deployments fit in one page.
- **Radar detection (DFS) in device logs**: channel changes appear, but it is not yet confirmed how radar detection is reported.

## Testing with the mock API

`dev/mock_cvcue.py` is a simple mock of the CV-CUE API.

```sh
python3 dev/mock_cvcue.py 18080 &
CVCUE_BASE_URL=http://127.0.0.1:18080 CVCUE_KEY_ID=KEY-TEST-1 CVCUE_KEY_VALUE=s3cret \
CVCUE_POLL_INTERVAL=10 CVCUE_PAGE_SIZE=5 CVCUE_EVENT_LOG=/tmp/events.jsonl cargo run --release
curl -s localhost:9910/metrics
curl -s -X POST localhost:18080/mock/expire     # expire the session to test re-login
curl -s -X POST localhost:18080/mock/devicelog \
  -d '{"ap":"hall-01","name":"Channel Changed","text":"Radar detected on channel 52"}'
```

Unit tests run with `cargo test`.

## Releasing

1. Bump `version` in `Cargo.toml` and commit.
2. Push a tag with the same version.

```sh
git tag v0.1.1
git push origin v0.1.1
```

GitHub Actions builds the amd64 / arm64 `.deb`, `.rpm` and tar.gz and publishes them on the Releases page.
The build stops if the tag does not match the version in `Cargo.toml`.

## License

MIT
