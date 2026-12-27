use crate::error::{CoreError, Result};
use crate::model::AppConfig;
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 可移植目录布局：一切都在 exe 同级目录（或用 WANKE_HOME 覆盖，便于测试）。
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    pub config_path: PathBuf,
    pub data_dir: PathBuf,
    pub progress_path: PathBuf,
    pub logs_dir: PathBuf,
    pub log_path: PathBuf,
}

impl Paths {
    pub fn portable() -> Self {
        if let Ok(v) = std::env::var("WANKE_HOME") {
            let v = v.trim();
            if !v.is_empty() {
                return Self::from_root(PathBuf::from(v));
            }
        }
        let root = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        Self::from_root(root)
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let data_dir = root.join("data");
        let logs_dir = root.join("logs");
        Self {
            config_path: root.join("config.json"),
            progress_path: data_dir.join("progress.json"),
            log_path: logs_dir.join("wangke.log"),
            data_dir,
            logs_dir,
            root,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        fs::create_dir_all(&self.root).map_err(|e| CoreError::Storage(format!("无法创建目录 {}：{e}", self.root.display())))?;
        fs::create_dir_all(&self.data_dir)?;
        fs::create_dir_all(&self.logs_dir)?;
        Ok(())
    }
}

fn now_stamp() -> String {
    Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// 原子写入：先写同目录临时文件，再替换目标。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|s| s.to_str()).unwrap_or("json")
    ));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all().ok();
    }
    if let Err(e) = fs::rename(&tmp, path) {
        // Windows 某些情况下 rename 不能覆盖，退一步先删再改名（仍是同目录内操作）。
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|e2| {
            let _ = fs::remove_file(&tmp);
            CoreError::Storage(format!("写入 {} 失败：{e} / {e2}", path.display()))
        })?;
    }
    Ok(())
}

fn backup_corrupt(path: &Path) {
    if path.exists() {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("config.json");
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("json");
        let backup = path.with_file_name(format!("{name}.corrupt-{}.{ext}", now_stamp()));
        let _ = fs::rename(path, backup);
    }
}

/// 加载配置；文件不存在或损坏时自动生成默认配置，并返回提示信息。
pub fn load_config_or_default(paths: &Paths) -> (AppConfig, Vec<String>) {
    let mut warnings = Vec::new();
    if let Err(e) = paths.ensure() {
        warnings.push(format!("初始化数据目录失败：{e}"));
        return (AppConfig::default(), warnings);
    }
    match fs::read_to_string(&paths.config_path) {
        Ok(text) => match serde_json::from_str::<AppConfig>(&text) {
            Ok(cfg) => {
                let cfg = cfg.sanitized();
                return (cfg, warnings);
            }
            Err(e) => {
                backup_corrupt(&paths.config_path);
                warnings.push(format!("config.json 无法解析（{e}），已备份原文件并恢复默认配置"));
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            warnings.push("首次运行：已生成默认配置，可在「设置」里调整后保存".into());
        }
        Err(e) => {
            warnings.push(format!("读取 config.json 失败：{e}"));
        }
    }
    let cfg = AppConfig::default();
    if let Err(e) = save_config(paths, &cfg) {
        warnings.push(format!("写入默认配置失败：{e}"));
    }
    (cfg, warnings)
}

pub fn save_config(paths: &Paths, cfg: &AppConfig) -> Result<()> {
    paths.ensure()?;
    let cfg = cfg.sanitized();
    let text = serde_json::to_vec_pretty(&cfg)?;
    atomic_write(&paths.config_path, &text)
}

pub fn append_log(paths: &Paths, line: &str) {
    let _ = fs::create_dir_all(&paths.logs_dir);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&paths.log_path) {
        let _ = writeln!(f, "{line}");
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ProgressEntry {
    pub played_secs: u64,
    pub duration_secs: u64,
    pub completed: bool,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ProgressData {
    #[serde(default)]
    pub entries: HashMap<String, ProgressEntry>,
    /// key = `YYYY-MM-DD|account_id`，value = 当日累计学习秒数
    #[serde(default)]
    pub daily: HashMap<String, u64>,
    #[serde(flatten, default)]
    pub unknown: Map<String, Value>,
}

/// 本地进度：断点续播 + 已完成标记 + 每日累计时长。
#[derive(Clone, Debug)]
pub struct ProgressStore {
    pub path: PathBuf,
    data: ProgressData,
}

impl ProgressStore {
    pub fn open(path: &Path) -> Self {
        let data = match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<ProgressData>(&text) {
                Ok(d) => d,
                Err(_) => {
                    backup_corrupt(path);
                    ProgressData::default()
                }
            },
            Err(_) => ProgressData::default(),
        };
        Self {
            path: path.to_path_buf(),
            data,
        }
    }

    fn key(account_id: &str, task_id: &str) -> String {
        format!("{account_id}::{task_id}")
    }

    pub fn save(&self) -> Result<()> {
        let text = serde_json::to_vec_pretty(&self.data)?;
        atomic_write(&self.path, &text)
    }

    pub fn get(&self, account_id: &str, task_id: &str) -> Option<&ProgressEntry> {
        self.data.entries.get(&Self::key(account_id, task_id))
    }

    pub fn is_completed(&self, account_id: &str, task_id: &str) -> bool {
        self.get(account_id, task_id).map(|e| e.completed).unwrap_or(false)
    }

    pub fn update(&mut self, account_id: &str, task_id: &str, played_secs: u64, duration_secs: u64) {
        let entry = self
            .data
            .entries
            .entry(Self::key(account_id, task_id))
            .or_default();
        // 进度只增不减（同一次运行里偶发乱序回调不能把进度改小）。
        if played_secs >= entry.played_secs || entry.duration_secs != duration_secs {
            entry.played_secs = played_secs;
        }
        entry.duration_secs = duration_secs;
        entry.updated_at = chrono::Utc::now().timestamp();
    }

    pub fn mark_completed(&mut self, account_id: &str, task_id: &str, duration_secs: u64) {
        let entry = self
            .data
            .entries
            .entry(Self::key(account_id, task_id))
            .or_default();
        entry.completed = true;
        entry.duration_secs = duration_secs;
        if duration_secs > 0 {
            entry.played_secs = duration_secs;
        }
        entry.updated_at = chrono::Utc::now().timestamp();
    }

    pub fn clear_completed(&mut self) {
        for e in self.data.entries.values_mut() {
            e.completed = false;
            e.played_secs = 0;
        }
    }

    fn day_key(account_id: &str) -> String {
        format!("{}|{account_id}", Local::now().format("%Y-%m-%d"))
    }

    pub fn daily_used_secs(&self, account_id: &str) -> u64 {
        self.data.daily.get(&Self::day_key(account_id)).copied().unwrap_or(0)
    }

    pub fn add_daily_secs(&mut self, account_id: &str, secs: u64) {
        if secs == 0 {
            return;
        }
        let k = Self::day_key(account_id);
        *self.data.daily.entry(k).or_insert(0) += secs;
    }

    pub fn entries_snapshot(&self) -> &HashMap<String, ProgressEntry> {
        &self.data.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!(
                "wangke-test-{tag}-{}-{}",
                std::process::id(),
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn progress_roundtrip_and_resume() {
        let root = temp_root("progress");
        let paths = Paths::from_root(&root);
        paths.ensure().unwrap();
        let mut store = ProgressStore::open(&paths.progress_path);
        store.update("acc1", "t1", 42, 600);
        store.add_daily_secs("acc1", 42);
        store.save().unwrap();
        let loaded = ProgressStore::open(&paths.progress_path);
        assert_eq!(loaded.get("acc1", "t1").unwrap().played_secs, 42);
        assert_eq!(loaded.daily_used_secs("acc1"), 42);
        let mut again = loaded;
        again.mark_completed("acc1", "t1", 600);
        assert!(again.is_completed("acc1", "t1"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn config_recovers_from_corruption() {
        let root = temp_root("config");
        let paths = Paths::from_root(&root);
        paths.ensure().unwrap();
        fs::write(&paths.config_path, b"{not valid json").unwrap();
        let (cfg, warnings) = load_config_or_default(&paths);
        assert!(cfg.accounts.is_empty());
        assert!(warnings.iter().any(|w| w.contains("已备份")));
        let backups = fs::read_dir(&root)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
            .count();
        assert_eq!(backups, 1);
        assert!(paths.config_path.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unknown_fields_survive_config_roundtrip() {
        let root = temp_root("unknown");
        let paths = Paths::from_root(&root);
        paths.ensure().unwrap();
        fs::write(
            &paths.config_path,
            br#"{"accounts":[],"settings":{"speed":1.5,"future_setting":true},"future_top":"x"}"#,
        )
        .unwrap();
        let (cfg, _) = load_config_or_default(&paths);
        assert_eq!(cfg.settings.speed, 1.5);
        save_config(&paths, &cfg).unwrap();
        let text = fs::read_to_string(&paths.config_path).unwrap();
        assert!(text.contains("future_setting"));
        assert!(text.contains("future_top"));
        let _ = fs::remove_dir_all(&root);
    }
}
