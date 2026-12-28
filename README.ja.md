# cvcue-exporter

[English](README.md) | 日本語

Arista CV-CUE（CloudVision CUE / Cognitive Unified Edge）の Wi-Fi 向けの Prometheus exporter。

cvcue-exporter は Rust で書いた CV-CUE exporter。
CV-CUE の REST API から、AP・無線・SSID・クライアントの集計・周囲の AP・デバイスログ・イベント・ネットワークヘルスを取って、Prometheus 形式で公開する。
クラウド版（Launchpad の API キー）とオンプレ版（ローカルユーザーでログイン）のどちらにも対応している。

> [!NOTE]
> Arista Networks の公式ツールではない。

取得はバックグラウンドで一定間隔ごとに実行する。
`/metrics` は最後に組み立てたテキストを返すだけなので、Prometheus がスクレイプしても CV-CUE の API は叩かない。
常駐メモリは数 MB 程度（モック相手の計測で約 4MB）。

クライアントの MAC アドレスはラベルにしない。
端末が入れ替わるたびに系列が増え、Prometheus が重くなるため。
クライアントの情報は、AP・バンド・SSID ごとに集計して出す。

## 使う API

| API | 間隔 | 用途 |
|---|---|---|
| `POST /session` | セッションが切れたとき | ログイン（API キー、またはオンプレのユーザー名とパスワード） |
| `GET /manageddevices/aps` | 毎回 | AP・無線・SSID・有線インターフェース（上流スイッチ、PoE） |
| `GET /manageddevices/aps/radios` | 毎回 | チャネル利用率の内訳、設定のモード |
| `GET /manageddevices/aps/wlans` | 毎回 | SSID プロファイルごとの接続数・通信量 |
| `GET /clients?activestatus=true` | 毎回 | 接続中のクライアント一覧（集計に使う） |
| `GET /aps?activestatus=true` | 毎回 | 電波で見えている AP（自前・外部・不正） |
| `GET /troubleshooting/devicelogs` | 毎回 | AP のイベント（デバイスログ） |
| `GET /events` | 毎回 | CV-CUE のイベント（セキュリティ・システム・性能・Wi-Fi） |
| `GET /troubleshooting/networkhealth` | 10 回に 1 回 | ロケーションごとのネットワークヘルス（直近 1 時間） |
| `GET /troubleshooting/clients/connectivitystats` | 10 回に 1 回 | クライアント接続の成功・失敗の内訳 |
| `GET /locations/tree` | 10 回に 1 回 | ロケーション名 |

セッションは使い回す。
401 / 403 / リダイレクトが返ったら、1 回だけ再ログインして取り直す。
終了時（SIGTERM / Ctrl-C）にはログアウトする。

## 準備

1. CV-CUE の **SYSTEM > Advanced Settings > Base URLs for APIs** で、Configuration and Management API の base URL を確認する。
2. クラウド版なら **Launchpad > Admin > Keys** で API キー（Key ID と Key Value）を発行する。
   この exporter は読み取りしかしない。
   なので、まずは閲覧だけの権限で試すとよい。
3. オンプレ版はローカルユーザーのログイン ID とパスワードを使う。
   自己署名証明書なら、その証明書を `CVCUE_CA_CERT` で指定する。

## インストール

### .deb パッケージ（Debian / Ubuntu）

```sh
curl -LO https://github.com/k22rs028/cvcue-exporter/releases/latest/download/cvcue-exporter_amd64.deb
sudo apt install ./cvcue-exporter_amd64.deb
```

ARM の機械（Raspberry Pi など）では `cvcue-exporter_arm64.deb` を使う。
バイナリは静的リンクなので、ディストリビューションや glibc の版を問わず動く。

パッケージで入るもの

| 場所 | 中身 |
|---|---|
| `/usr/bin/cvcue-exporter` | 本体 |
| `/etc/cvcue-exporter/cvcue-exporter.env` | 設定ファイル（0600。更新しても書き換えない） |
| `/usr/lib/systemd/system/cvcue-exporter.service` | systemd のユニット |

インストールしただけでは起動しない。
設定ファイルを書いてから有効にする。

```sh
sudoedit /etc/cvcue-exporter/cvcue-exporter.env
sudo systemctl daemon-reload
sudo systemctl enable --now cvcue-exporter
```

更新するときは、同じ 2 行で新しい `.deb` を入れて `sudo systemctl restart cvcue-exporter` する。

### .rpm パッケージ（Rocky Linux / AlmaLinux / RHEL / Fedora）

```sh
curl -LO https://github.com/k22rs028/cvcue-exporter/releases/latest/download/cvcue-exporter.x86_64.rpm
sudo dnf install ./cvcue-exporter.x86_64.rpm
```

ARM の機械では `cvcue-exporter.aarch64.rpm` を使う。
入るファイルは .deb と同じで、インストールしただけでは起動しない。
設定ファイルを書いてから、上と同じコマンドで有効にする。

- `dnf` で更新したときは、動いていれば自動で再起動する。
- 更新しても設定ファイルは書き換えない。
- パッケージを消すと、サービスを止めて無効にする。

Prometheus が別のマシンにあるなら、firewalld でポートを開ける。

```sh
sudo firewall-cmd --permanent --add-port=9910/tcp
sudo firewall-cmd --reload
```

Rocky Linux 8（systemd 239）では、`ProtectClock` などの知らない設定についての警告がログに数行出る。
systemd が古くて知らない制限の行を飛ばしているだけで、動作には影響しない。

### tar.gz（ほかのディストリビューション）

```sh
curl -LO https://github.com/k22rs028/cvcue-exporter/releases/latest/download/cvcue-exporter_linux_amd64.tar.gz
tar xzf cvcue-exporter_linux_amd64.tar.gz
cd cvcue-exporter_linux_amd64
sudo install -m 0755 cvcue-exporter /usr/bin/
sudo install -d -m 0755 /etc/cvcue-exporter
sudo install -m 0600 .env.example /etc/cvcue-exporter/cvcue-exporter.env
sudo install -m 0644 dist/cvcue-exporter.service /etc/systemd/system/
```

そのあとは .deb と同じく、設定ファイルを書いて `systemctl enable --now cvcue-exporter` する。
Rocky Linux など SELinux が有効な環境では、先にファイルのラベルを付け直す。

```sh
sudo restorecon -Rv /usr/bin/cvcue-exporter /etc/cvcue-exporter /etc/systemd/system/cvcue-exporter.service
```

### ソースからビルド

```sh
cargo build --release
```

バイナリは `target/release/cvcue-exporter` にできる。
配置は tar.gz と同じ。

## 手元で動かす

```sh
cp .env.example .env     # 中身を書き換える
cvcue-exporter           # ソースからなら ./target/release/cvcue-exporter
```

カレントディレクトリに `.env` があれば自動で読む。
別の場所のファイルは `--env-file PATH` で指定する。
同じ変数が環境変数にもあれば、環境変数のほうを使う。

`http://<host>:9910/metrics` で確認できる。
base URL の末尾に `/wifi/api` が無ければ自動で補う。

## systemd での動き

ログは `journalctl -u cvcue-exporter -f` で見られる。
イベントログは `/var/lib/cvcue-exporter/events.jsonl` に残る。
設定を変えたら `sudo systemctl restart cvcue-exporter` で読み直す。

設定ファイルは systemd の `EnvironmentFile=` で読ませている。
systemd が root で読んでから権限を落とすので、ファイルは 0600 のままでよい。
サービスは `DynamicUser=yes` で専用ユーザーを自動で作って動き、書き込めるのは `/var/lib/cvcue-exporter` だけ。
ほかにも書き込みやシステムコールを制限してある（`systemd-analyze security` で 1.5 / OK）。

## 設定

`.env` ファイルか環境変数で指定する。
`.env` は 1 行に `KEY=VALUE` を 1 つ書く。
値は `"` や `'` で囲んでもよい。
行の途中にコメントは書けない（systemd の `EnvironmentFile=` と同じ書式にそろえるため）。
`CVCUE_` で始まる知らない変数があれば、打ち間違いとして起動時に警告を出す。

| 変数 | 既定値 | 説明 |
|---|---|---|
| `CVCUE_BASE_URL` | （必須） | API の base URL |
| `CVCUE_KEY_ID` / `CVCUE_KEY_VALUE` | | クラウド版の API キー |
| `CVCUE_USERNAME` / `CVCUE_PASSWORD` | | オンプレ版のユーザー |
| `CVCUE_LISTEN` | `0.0.0.0:9910` | 待ち受けアドレス |
| `CVCUE_POLL_INTERVAL` | `60` | API を取りに行く間隔（秒、10 以上） |
| `CVCUE_HTTP_TIMEOUT` | `20` | 1 リクエストのタイムアウト（秒） |
| `CVCUE_SESSION_TIMEOUT` | `3600` | セッションのアイドルタイムアウト（秒） |
| `CVCUE_PAGE_SIZE` | `1000` | 1 ページあたりの件数 |
| `CVCUE_LOCATION_ID` | なし | 特定のロケーション配下だけにしぼる |
| `CVCUE_NODE_ID` | なし | クラスタ構成での子サーバの node ID |
| `CVCUE_CID` | なし | キーが複数の顧客にまたがる場合の Customer ID |
| `CVCUE_CA_CERT` | なし | 追加で信頼する CA 証明書（PEM） |
| `CVCUE_HEALTH_DIVISOR` | `100` | AP の CPU / メモリ値を割る数（下の注意を参照） |
| `CVCUE_CLIENT_IDENTIFIER` | `cvcue-exporter` | ログイン時に送る識別子 |
| `CVCUE_FETCH_RADIO_STATS` | `true` | `aps/radios` を取るか |
| `CVCUE_FETCH_WLANS` | `true` | `aps/wlans` を取るか |
| `CVCUE_FETCH_CLIENTS` | `true` | クライアント一覧を取って集計するか |
| `CVCUE_CLIENT_LIMIT` | `10000` | 取るクライアントの上限 |
| `CVCUE_FETCH_DETECTED_APS` | `true` | 電波で見えている AP を数えるか |
| `CVCUE_DETECTED_AP_LIMIT` | `5000` | 取る AP の上限 |
| `CVCUE_FETCH_DEVICE_LOGS` | `true` | デバイスログを追うか |
| `CVCUE_FETCH_EVENTS` | `true` | CV-CUE のイベントを追うか |
| `CVCUE_FETCH_HEALTH` | `true` | ネットワークヘルスと接続の統計を取るか |
| `CVCUE_EVENT_LOG` | なし | デバイスログとイベントを追記する JSON Lines ファイル |

`CVCUE_KEY_VALUE` と `CVCUE_PASSWORD` は、`_FILE` を付けた変数で別ファイルから読むこともできる。

## Prometheus の設定

```yaml
scrape_configs:
  - job_name: cvcue
    scrape_interval: 60s
    static_configs:
      - targets: ["exporter-host:9910"]
```

target は exporter 1 台だけでよい。
AP が増えても target は増えず、ラベル違いの系列が増える。

## メトリクス

ラベルは、AP 単位が `ap`, `location`、無線単位が `ap`, `location`, `radio`, `band`（`2.4GHz` / `5GHz` / `6GHz`）。
`location` は「Hall A/1F」のようなロケーションのパス。

AP の状態

| 名前 | 内容 |
|---|---|
| `cvcue_ap_info` | 常に 1。`mac`, `model`, `ip`, `version`, `mode`, `template`, `group` ラベル付き |
| `cvcue_ap_up` | active なら 1 |
| `cvcue_ap_status_info` | 状態の詳細（`state`, `connection`, `config`, `config_push`, `upgrade`, `firmware_compliance`） |
| `cvcue_ap_clients` | 接続クライアント数 |
| `cvcue_ap_up_since_timestamp_seconds` / `cvcue_ap_boot_timestamp_seconds` | 起動した時刻 |
| `cvcue_ap_last_crash_timestamp_seconds` | 最後にクラッシュした時刻 |
| `cvcue_ap_last_reboot_info` | 最後の再起動の理由（CV-CUE のコード。`reason_id`, `severity`, `subcategory`） |
| `cvcue_ap_upgrade_progress_percent` | アップグレードの進み具合 |
| `cvcue_ap_cpu_utilization_percent` / `cvcue_ap_memory_utilization_percent` | CPU / メモリ使用率（`stat` = min / avg / max / last_avg） |
| `cvcue_ap_low_power_supply` | 給電が足りなければ 1 |
| `cvcue_ap_power_info` | 給電元（`source`） |
| `cvcue_ap_mesh_enabled` / `cvcue_ap_fail_safe_mode` | メッシュ有効 / フェイルセーフ動作中なら 1 |
| `cvcue_ap_tunnels_down` | トンネルのどれかが落ちていれば 1 |
| `cvcue_ap_cip_tunnel_up` | Cloud Integration Point へのトンネルがつながっていれば 1 |
| `cvcue_ap_missing_vlans_detected` | 上流に無い VLAN を検出したら 1 |
| `cvcue_ap_monitored_vlans` / `cvcue_ap_vlans` | 監視している VLAN 数 / 見えている VLAN 数 |
| `cvcue_ap_troubleshooting` / `cvcue_ap_marked_for_replacement` | トラブルシュート中 / 交換予定なら 1 |
| `cvcue_ap_quarantine_info` | WIPS の隔離状態（`status`） |

有線インターフェース（ラベルに `port` を追加）

| 名前 | 内容 |
|---|---|
| `cvcue_ap_lldp_neighbor_info` | 上流スイッチ（`switch`, `switch_port`, `switch_vendor`, `switch_chassis_id`, `poe_port`, `primary`） |
| `cvcue_ap_port_ip_info` | ゲートウェイ・DHCP サーバ・DNS（`gateway`, `dhcp_server`, `dns`） |
| `cvcue_ap_port_link_status` / `cvcue_ap_port_link_speed` | リンクの状態コード / 速度（報告どおり） |
| `cvcue_ap_port_poe_power` | PoE 電力（`kind` = requested / negotiated、報告どおり） |
| `cvcue_ap_port_native_vlan` / `cvcue_ap_port_comm_vlan` | ネイティブ VLAN / CV-CUE と通信する VLAN |

無線（ラベル: `ap`, `location`, `radio`, `band`）

バンドが分からずチャネルも 0 の無線（C-460 のスキャン専用の無線など）は出さない。

| 名前 | 内容 |
|---|---|
| `cvcue_radio_info` | 設定のモード（`tx_power_mode`, `channel_selection_mode`, `channel_width`, `multi_function`） |
| `cvcue_radio_up` / `cvcue_radio_enabled` / `cvcue_radio_ap_mode` | 動作中 / 設定で有効 / AP モードなら 1 |
| `cvcue_radio_clients` | 接続クライアント数 |
| `cvcue_radio_channel` | チャネル番号 |
| `cvcue_radio_channel_punctured` | パンクチャリング中なら 1 |
| `cvcue_radio_tx_power_dbm` / `cvcue_radio_noise_floor_dbm` | 送信出力 / ノイズフロア |
| `cvcue_radio_worst_client_rssi_dbm` | いちばん弱いクライアントの RSSI |
| `cvcue_radio_channel_utilization_percent` | チャネル利用率（`type` = total / self_tx / self_rx / obss / non_wifi） |
| `cvcue_radio_rf_utilization_percent` / `cvcue_radio_retry_rate_percent` | RF 利用率 / 再送率 |
| `cvcue_radio_usage_kilobytes` | 通信量（`direction` = upstream / downstream） |

SSID

| 名前 | 内容 |
|---|---|
| `cvcue_ssid_up` / `cvcue_ssid_clients` | 無線ごとの SSID の状態 / 接続数（`ssid` ラベルを追加） |
| `cvcue_wlan_info` | SSID プロファイル（`ssid`, `profile_id`, `security`, `guest`） |
| `cvcue_wlan_clients` / `cvcue_wlan_radios` | SSID ごとの接続数 / 無線の数（`band`） |
| `cvcue_wlan_mlo_clients` / `cvcue_wlan_aps` | MLO の接続数 / その SSID を出している AP の数 |
| `cvcue_wlan_usage` | SSID ごとの通信量（`direction`、報告どおり） |

同じ名前の SSID が別のプロファイルにあることがあるので、`cvcue_wlan_*` には `ssid` と `profile_id` の両方のラベルを付ける。

クライアントの集計（クライアント一覧から。ラベル: `ap`, `location`, `band`）

クライアント一覧には、WIPS が見ているだけで、管理下の AP に接続していない端末も入っている。
AP・バンド・SSID ごとの集計には、接続している端末だけを使う。
CV-CUE が「値なし」の意味で入れる値（信号強度 -5000、再送率 -1、SNR 0）は、平均に入れない。

| 名前 | 内容 |
|---|---|
| `cvcue_client_list_radio_clients` | AP・バンドごとの接続数 |
| `cvcue_radio_client_signal_dbm` / `cvcue_radio_client_snr_db` | 信号強度 / SNR（`stat` = avg / min） |
| `cvcue_radio_clients_by_signal` | 信号強度別の台数（`signal` = good ≥ -67 / fair ≥ -75 / weak ≥ -80 / poor） |
| `cvcue_radio_client_retry_rate_percent` | 再送率の平均 |
| `cvcue_radio_client_data_rate` | データレートの平均（`direction` = uplink / downlink、報告どおり） |
| `cvcue_radio_sticky_clients` / `cvcue_radio_poor_coverage_clients` / `cvcue_radio_misbehaving_clients` | スティッキー / カバレッジ不足 / 振る舞いのおかしい端末の数 |
| `cvcue_client_list_ssid_clients` / `cvcue_client_list_ssid_usage` | AP・バンド・SSID ごとの接続数 / 通信量 |
| `cvcue_clients_by_vlan` / `cvcue_clients_by_os` | 接続している端末の、SSID・VLAN / OS 別の台数 |
| `cvcue_clients_by_group` / `cvcue_clients_by_band_capability` | 接続していない端末も含めた、WIPS の分類 / 対応バンド別の台数 |
| `cvcue_clients` | クライアント数（`state` = associated / unassociated） |

周囲の AP（電波で見えているもの）

| 名前 | 内容 |
|---|---|
| `cvcue_detected_aps` | 分類別の AP 数（`group` = authorized / external / rogue / uncategorized） |
| `cvcue_detected_radios` | 分類・バンド・チャネル別の無線の数（同じチャネルにどれだけいるか） |

ネットワークヘルス（ラベル: `location`, `category`）

| 名前 | 内容 |
|---|---|
| `cvcue_network_health_success_percent` | 直近 1 時間の成功率（`category` = connectivity / performance / applicationExperience / infrastructure / wips。0 件のときは出さない） |
| `cvcue_network_health_success` / `cvcue_network_health_total` | 成功数 / 全体数 |
| `cvcue_network_health_detail` | 内訳（`field` = association / authentication / dhcp / dns / lowCoverage / highRetryRate / rogue など） |
| `cvcue_client_connectivity_successes` / `cvcue_client_connectivity_failures_total_count` | 接続の成功数 / 失敗数 |
| `cvcue_client_connectivity_failures` | 失敗の理由別の数（`reason`） |
| `cvcue_client_connectivity_warnings` | 警告付きで成功した数（`warning`） |

イベント

| 名前 | 内容 |
|---|---|
| `cvcue_ap_events_total` | デバイスログの件数（`ap`, `level`, `event`） |
| `cvcue_ap_last_event_timestamp_seconds` | 種類ごとの最後のデバイスログの時刻 |
| `cvcue_events_total` | CV-CUE のイベントの件数（`type`, `subtype`, `severity`） |
| `cvcue_last_event_timestamp_seconds` | 種類ごとの最後のイベントの時刻 |

件数はどれも exporter を起動してからの数。
起動前に起きたイベントは 0 として始める（イベントログには残す）。

exporter 自身

| 名前 | 内容 |
|---|---|
| `cvcue_exporter_last_poll_success` | 直近の取得が成功したら 1 |
| `cvcue_exporter_last_success_timestamp_seconds` | 最後に成功した時刻 |
| `cvcue_exporter_last_poll_duration_seconds` | 直近の取得にかかった秒数 |
| `cvcue_exporter_aps` | 出力中の AP 数 |
| `cvcue_exporter_polls_total` / `_poll_failures_total` | 取得回数 / 失敗回数 |
| `cvcue_exporter_logins_total` / `_api_requests_total` | ログイン回数 / API を呼んだ回数 |
| `cvcue_exporter_api_errors_total` | API ごとの失敗回数（`endpoint` ラベル） |
| `cvcue_exporter_client_list_truncated` / `_detected_list_truncated` | 一覧が上限で切れたら 1 |

AP 一覧の取得に失敗したときは、前回のデータをそのまま出し続ける。
それ以外の API が失敗したときも、その部分は前回の値を使う。
データが古くなっていないかは `cvcue_exporter_last_success_timestamp_seconds` で確認できる。

## チャネルの切り替わりを追う

- `cvcue_radio_channel` の値の変化。
  `changes(cvcue_radio_channel[1h])` で、1 時間に何回変わったかが分かる。
- デバイスログ。
  CV-CUE はデバイスログに `Channel change detected` や `Channel Selection` を出すので、`cvcue_ap_events_total` で数えられる。
  AP ごとの回数は `increase(cvcue_ap_events_total{event="Channel change detected"}[1h])` で分かる。
  内容はログ（journald）とイベントログ（JSON Lines）に 1 件ずつ残る。

イベントログの 1 行はこんな形。

```json
{"source":"devicelog","id":2,"time":"2026-12-09T02:45:44Z","timestamp":1796784344.5,"ap":"hall-01","level":"ERROR","event":"Channel Changed","description":"Radar detected on channel 52, moved to 100","category":null,"type_id":null}
```

再起動したときは、イベントログにある id を取得済みとして扱う。
同じイベントを二重に書くことはない。

## PromQL の例

```promql
# AP ごとの接続数
cvcue_ap_clients

# SSID ごとの接続数
sum by (ssid) (cvcue_wlan_clients)

# 落ちている AP
cvcue_ap_up == 0

# 1 時間に 3 回以上チャネルが変わった無線
changes(cvcue_radio_channel[1h]) >= 3

# 他の BSS との干渉が大きい無線
cvcue_radio_channel_utilization_percent{type="obss"} > 30

# 同じチャネルにいる外部の AP の数
cvcue_detected_radios{group="external"}

# 電波の弱い端末が多い無線
cvcue_radio_clients_by_signal{signal=~"weak|poor"} > 5

# 重大度 HIGH のイベントが増えた
increase(cvcue_events_total{severity="HIGH"}[10m]) > 0
```

## 実機で確かめてほしい点

フィールド名は CV-CUE の公開 OpenAPI 定義（manageddevices v21 / clients v16 / aps v14 / events v12 / troubleshooting v19 / locations v12 / session v11）に合わせた。
ただし、次の点は定義から読み取れなかった。

- **AP の CPU / メモリの単位**
  公開されている LogicMonitor の連携スクリプトが 100 で割っていたので、既定値を 100 にした。
  C-460 では、この値でそれらしい数字（CPU は数 %、メモリは 20〜35 %）になった。
  UI の値と比べてずれていたら `CVCUE_HEALTH_DIVISOR` を変える（例: そのままの値なら `1`）。
- **通信量（`usage`）の単位と集計期間**
  無線の通信量は KB と書かれていた。
  ただし、累積値か直近の一定期間の値かは書かれていないので、gauge として出している。
  SSID やクライアントの通信量は単位も書かれていない。
- **データレート・PoE 電力・リンクの状態コードの単位**：報告どおりに出している。
- **`channel_width` の値**：CV-CUE のコード（0, 1, ...）のままラベルに入れている。
- **ページングの `startindex`**
  件数単位の開始位置として扱っている。
  既定の 1 ページ 1000 件なら、たいていの環境では 1 ページで収まる。
- **デバイスログでのレーダー検知（DFS）**：チャネル変更は出ることを確認した。レーダー検知がどう出るかはまだ確かめていない。

## モックで試す

`dev/mock_cvcue.py` は CV-CUE API の簡単なモック。

```sh
python3 dev/mock_cvcue.py 18080 &
CVCUE_BASE_URL=http://127.0.0.1:18080 CVCUE_KEY_ID=KEY-TEST-1 CVCUE_KEY_VALUE=s3cret \
CVCUE_POLL_INTERVAL=10 CVCUE_PAGE_SIZE=5 CVCUE_EVENT_LOG=/tmp/events.jsonl cargo run --release
curl -s localhost:9910/metrics
curl -s -X POST localhost:18080/mock/expire     # セッション切れを起こして再ログインを確認する
curl -s -X POST localhost:18080/mock/devicelog \
  -d '{"ap":"hall-01","name":"Channel Changed","text":"Radar detected on channel 52"}'
```

`cargo test` で単体テストも動く。

## リリースの手順

1. `Cargo.toml` の `version` を上げてコミットする。
2. 同じバージョンのタグを付けて push する。

```sh
git tag v0.1.1
git push origin v0.1.1
```

GitHub Actions が amd64 / arm64 の `.deb`・`.rpm`・tar.gz を作り、Releases に置く。
タグと `Cargo.toml` のバージョンが違うときは、ビルドを止める。

## ライセンス

MIT
