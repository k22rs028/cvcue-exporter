//! イベント（デバイスログ、CV-CUE のイベント）を追いかける。
//!
//! - どちらの API も新しい順に取れて、1 件ずつ一意の id を持つ。
//!   取得済みの id は読み飛ばし、新しいものだけを数える。
//! - 新しいイベントは件数（counter）と最終時刻（gauge）に反映し、ログにも 1 行ずつ出す。
//! - CVCUE_EVENT_LOG を指定すると JSON Lines で追記する。
//!   再起動したときは、そのファイルにある id を取得済みとして扱う。
//! - ファイルが無い状態で起動したときは、最初に見えたイベントは数えない（ファイルには残す）。

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;

use serde_json::{Map, Value};

/// 覚えておく id の数
const MAX_SEEN: usize = 50_000;

/// 1 件のイベント（API の形の違いを吸収したもの）
pub struct Item {
    pub id: i64,
    pub ts: f64,
    /// 件数を数える単位（メトリクスのラベルの値、順番は呼び出し側で決める）
    pub labels: Vec<String>,
    /// ログに残す中身
    pub detail: Map<String, Value>,
    /// ログの 1 行に出す説明
    pub summary: String,
}

#[derive(Debug, Default, Clone)]
pub struct Count {
    pub total: u64,
    pub last_timestamp: f64,
}

pub struct IdTracker {
    source: &'static str,
    seen: HashSet<i64>,
    order: VecDeque<i64>,
    /// 一度でも取り込んだか（false のうちは基準取り）
    initialized: bool,
    pub counts: BTreeMap<Vec<String>, Count>,
    log_path: Option<PathBuf>,
}

/// エポック秒 → "2026-12-09T05:12:33Z"
pub fn iso8601_utc(ts: f64) -> String {
    let secs = ts.floor() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant の civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

impl IdTracker {
    pub fn new(source: &'static str, log_path: Option<PathBuf>) -> Self {
        let mut t = IdTracker {
            source,
            seen: HashSet::new(),
            order: VecDeque::new(),
            initialized: false,
            counts: BTreeMap::new(),
            log_path,
        };
        t.load_log();
        t
    }

    fn remember(&mut self, id: i64) -> bool {
        if !self.seen.insert(id) {
            return false;
        }
        self.order.push_back(id);
        while self.order.len() > MAX_SEEN {
            if let Some(old) = self.order.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }

    fn load_log(&mut self) {
        let Some(path) = self.log_path.clone() else {
            return;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                log_warn!("cannot read event log {}: {e}", path.display());
                return;
            }
        };
        let mut n = 0;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if v.get("source").and_then(Value::as_str) != Some(self.source) {
                continue;
            }
            if let Some(id) = v.get("id").and_then(Value::as_i64) {
                self.remember(id);
                n += 1;
            }
        }
        if n > 0 {
            self.initialized = true;
            log_info!(
                "event log {}: {n} {} events already recorded",
                path.display(),
                self.source
            );
        }
    }

    /// この id を取得済みか（ページを続けて取るかの判断に使う）
    pub fn has_seen(&self, id: i64) -> bool {
        self.seen.contains(&id)
    }

    /// 基準取りが済んでいるか
    pub fn initialized(&self) -> bool {
        self.initialized
    }

    /// 取得したイベントを取り込む。新しく数えたイベントの数を返す。
    pub fn ingest(&mut self, mut items: Vec<Item>) -> usize {
        let baseline = !self.initialized;
        self.initialized = true;
        items.sort_by(|a, b| a.ts.total_cmp(&b.ts).then(a.id.cmp(&b.id)));

        let mut new_items = 0;
        for it in items {
            let is_new = self.remember(it.id);
            if is_new {
                self.append_log(&it);
            }
            // 取得済みのイベントでも、件数の系列は 0 から用意しておく（increase() が初回の増加を拾えるように）
            let entry = self.counts.entry(it.labels.clone()).or_default();
            entry.last_timestamp = entry.last_timestamp.max(it.ts);
            if !is_new || baseline {
                continue; // 起動前のイベント: 件数は 0 から始める
            }
            entry.total += 1;
            new_items += 1;
            log_info!("{}: {} at {}", self.source, it.summary, iso8601_utc(it.ts));
        }
        new_items
    }

    fn append_log(&self, it: &Item) {
        let Some(path) = &self.log_path else { return };
        let mut line = Map::new();
        line.insert("source".into(), self.source.into());
        line.insert("id".into(), it.id.into());
        line.insert("time".into(), iso8601_utc(it.ts).into());
        line.insert("timestamp".into(), it.ts.into());
        for (k, v) in &it.detail {
            line.insert(k.clone(), v.clone());
        }
        let result = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| writeln!(f, "{}", Value::Object(line)));
        if let Err(err) = result {
            log_warn!("cannot write event log {}: {err}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, ts: f64, kind: &str) -> Item {
        Item {
            id,
            ts,
            labels: vec!["ap1".into(), kind.into()],
            detail: serde_json::json!({"event": kind})
                .as_object()
                .unwrap()
                .clone(),
            summary: kind.into(),
        }
    }

    #[test]
    fn formats_iso8601() {
        assert_eq!(iso8601_utc(0.0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_utc(951_782_400.0), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn baseline_then_counts_new_ids_once() {
        let mut t = IdTracker::new("devicelog", None);
        assert_eq!(
            t.ingest(vec![item(1, 10.0, "AP down"), item(2, 11.0, "AP up")]),
            0
        );
        let k = vec!["ap1".to_string(), "AP down".to_string()];
        assert_eq!(t.counts[&k].total, 0);
        assert_eq!(
            t.ingest(vec![item(2, 11.0, "AP up"), item(3, 20.0, "AP down")]),
            1
        );
        assert_eq!(t.counts[&k].total, 1);
        assert_eq!(t.counts[&k].last_timestamp, 20.0);
        assert!(t.has_seen(3));
    }

    #[test]
    fn resumes_from_event_log() {
        let dir = std::env::temp_dir().join(format!("cvcue-exporter-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("events.jsonl");
        let _ = std::fs::remove_file(&path);

        let mut t = IdTracker::new("devicelog", Some(path.clone()));
        t.ingest(vec![item(1, 10.0, "AP down")]); // 基準取り（ファイルには残す）
        t.ingest(vec![item(2, 20.0, "AP up")]);
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 2);

        // 別の種類のトラッカーは、このログの行を読まない
        assert!(!IdTracker::new("event", Some(path.clone())).initialized());

        // 再起動: 記録済みの id は数えず、新しい id だけ数える
        let mut t2 = IdTracker::new("devicelog", Some(path.clone()));
        assert!(t2.initialized());
        assert_eq!(
            t2.ingest(vec![item(2, 20.0, "AP up"), item(3, 30.0, "AP down")]),
            1
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
