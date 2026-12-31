//! 崩溃安全存储引擎（零依赖）。
//! 事实源 = 追加式 JSONL 事件日志；内存只存当前态（RwLock）。
//! 所有写操作经 mpsc 交单写线程：校验 → append+flush → 改内存，保证
//! “日志先行”；快照 tmp→rename 原子替换；重启按 seq 幂等重放，
//! 尾部半行/损坏行截断恢复。流水永在磁盘，空闲内存不随历史增长。
//!
//! 模块划分：model（条目与状态模型）、events（事件校验与应用）、
//! 本文件（Store 与写线程）、tests（单元测试）。

mod events;
mod model;

pub use model::{now_ts, Item, State, STATUSES};

use crate::json::{self, Value};
use events::{apply_event, set_field};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, RwLock};

const SNAPSHOT_EVERY: u64 = 1000;

type Job = (Value, mpsc::Sender<Result<Value, String>>);

struct Inner {
    state: Arc<RwLock<State>>,
    tx: mpsc::Sender<Job>,
    dir: PathBuf,
}

#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

impl Store {
    /// 打开数据目录：加载快照 → 重放日志（幂等、截断损坏尾部）→ 启动写线程。
    pub fn open(dir: &Path) -> Result<Store, String> {
        fs::create_dir_all(dir).map_err(|e| format!("无法创建数据目录: {e}"))?;
        let snap_path = dir.join("state.json");
        let ledger_path = dir.join("ledger.jsonl");

        let mut st = if snap_path.exists() {
            let text = fs::read_to_string(&snap_path).map_err(|e| format!("读取快照失败: {e}"))?;
            let v = json::parse(&text).map_err(|e| format!("快照损坏: {e}"))?;
            State::load_snapshot(&v).ok_or("快照结构非法")?
        } else {
            State::fresh()
        };

        // 重放：seq <= 当前 state.seq 的事件跳过（幂等）；损坏行起截断。
        if ledger_path.exists() {
            let file = File::open(&ledger_path).map_err(|e| format!("打开日志失败: {e}"))?;
            let reader = BufReader::new(file);
            let mut good_bytes: u64 = 0;
            let mut corrupt = false;
            for line in reader.split(b'\n') {
                let line = match line {
                    Ok(l) => l,
                    Err(_) => {
                        corrupt = true;
                        break;
                    }
                };
                let len = line.len() as u64 + 1;
                let text = String::from_utf8_lossy(&line);
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    good_bytes += len;
                    continue;
                }
                match json::parse(trimmed) {
                    Ok(ev) => {
                        let seq = ev.get("seq").and_then(|x| x.as_i64()).unwrap_or(0) as u64;
                        if seq == 0 || seq <= st.seq {
                            good_bytes += len;
                            continue;
                        }
                        match apply_event(&mut st, &ev, true) {
                            Ok(_) => {
                                st.seq = seq;
                                good_bytes += len;
                            }
                            Err(e) => {
                                eprintln!("日志第 {seq} 条重放失败（{e}），自此截断");
                                corrupt = true;
                                break;
                            }
                        }
                    }
                    Err(_) => {
                        corrupt = true;
                        break;
                    }
                }
            }
            if corrupt {
                // 截断损坏尾部（可能是崩溃时的半行）
                let f = OpenOptions::new()
                    .write(true)
                    .open(&ledger_path)
                    .map_err(|e| format!("截断日志失败: {e}"))?;
                f.set_len(good_bytes).map_err(|e| format!("截断日志失败: {e}"))?;
                eprintln!("已恢复日志到偏移 {good_bytes}");
            }
        }

        let ledger = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&ledger_path)
            .map_err(|e| format!("打开日志失败: {e}"))?;

        let state = Arc::new(RwLock::new(st));
        let (tx, rx) = mpsc::channel::<Job>();
        {
            let state = Arc::clone(&state);
            let dir = dir.to_path_buf();
            std::thread::Builder::new()
                .name("store-writer".into())
                .spawn(move || writer_loop(state, rx, ledger, dir))
                .map_err(|e| format!("写线程启动失败: {e}"))?;
        }
        Ok(Store {
            inner: Arc::new(Inner {
                state,
                tx,
                dir: dir.to_path_buf(),
            }),
        })
    }

    pub fn read<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        let st = self.inner.state.read().unwrap();
        f(&st)
    }

    /// 只校验不落盘（CSV 导入预检）。create/loc_create 自动补临时 id。
    pub fn validate(&self, ev: &Value) -> Result<(), String> {
        let mut ev = ev.clone();
        let mut st = self.inner.state.write().unwrap();
        let typ = ev.str_or("type", "").to_string();
        if let Value::Obj(m) = &mut ev {
            if typ == "create" {
                m.insert("id".into(), json::n(st.next_id as f64));
            }
            if typ == "loc_create" {
                m.insert("id".into(), json::n(st.next_loc_id as f64));
            }
        }
        apply_event(&mut st, &ev, false).map(|_| ())
    }

    /// 提交一个变更事件（type + 业务字段），同步等待落盘结果。
    pub fn submit(&self, ev: Value) -> Result<Value, String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.inner
            .tx
            .send((ev, reply_tx))
            .map_err(|_| "存储写线程已停止".to_string())?;
        reply_rx.recv().map_err(|_| "存储写线程无响应".to_string())?
    }

    /// 立即生成快照并（可选）用于测试。
    pub fn compact(&self) -> Result<(), String> {
        self.submit(json::obj(vec![("type", json::s("_compact"))]))
            .map(|_| ())
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.inner.dir.join("ledger.jsonl")
    }
    pub fn dir(&self) -> PathBuf {
        self.inner.dir.clone()
    }
}

fn writer_loop(
    state: Arc<RwLock<State>>,
    rx: mpsc::Receiver<Job>,
    mut ledger: File,
    dir: PathBuf,
) {
    let mut since_snapshot: u64 = 0;
    for (mut ev, reply) in rx {
        let result = process_event(&state, &mut ledger, &mut ev, &dir, &mut since_snapshot);
        let _ = reply.send(result);
    }
}

fn process_event(
    state: &Arc<RwLock<State>>,
    ledger: &mut File,
    ev: &mut Value,
    dir: &Path,
    since_snapshot: &mut u64,
) -> Result<Value, String> {
    let mut st = state.write().unwrap();
    let typ = ev.str_or("type", "").to_string();
    if typ == "_compact" {
        write_snapshot(&st, dir)?;
        *since_snapshot = 0;
        return Ok(json::obj(vec![("ok", Value::Bool(true))]));
    }
    // 先读取盘点目标数量（借用结束前不改写 ev）
    let adjust_target = if typ == "adjust" {
        Some(ev.get("qty").and_then(|x| x.as_i64()).ok_or("盘点缺少 qty")?)
    } else {
        None
    };
    // 位置改名：记录旧名，便于流水展示与重放确定性
    let loc_old_name = if typ == "loc_update" {
        ev.get("loc_id")
            .and_then(|x| x.as_i64())
            .and_then(|lid| st.locations.get(&(lid as u64)).cloned())
    } else {
        None
    };
    // 位置删除：记录被删除的位置名，便于流水展示
    let loc_del_name = if typ == "loc_delete" {
        ev.get("loc_id")
            .and_then(|x| x.as_i64())
            .and_then(|lid| st.locations.get(&(lid as u64)).cloned())
    } else {
        None
    };
    let m = match ev {
        Value::Obj(m) => m,
        _ => return Err("事件必须是对象".into()),
    };
    let seq = st.seq + 1;
    let ts = now_ts();
    set_field(m, "seq", json::n(seq as f64));
    set_field(m, "ts", json::n(ts as f64));
    if typ == "create" {
        set_field(m, "id", json::n(st.next_id as f64));
    }
    if typ == "loc_create" {
        set_field(m, "id", json::n(st.next_loc_id as f64));
    }
    if let Some(old) = loc_old_name {
        set_field(m, "old_name", json::s(&old));
    }
    if let Some(n) = loc_del_name {
        set_field(m, "name", json::s(&n));
    }
    if let Some(target) = adjust_target {
        // 盘点：以目标数量写入 delta，保证重放确定性
        set_field(m, "delta", json::n(target as f64));
    }
    // 先 dry 校验
    let result = apply_event(&mut st, ev, false)?;
    // 日志先行：append + flush 成功后才改内存
    let line = format!("{}\n", ev.to_json());
    ledger
        .write_all(line.as_bytes())
        .and_then(|_| ledger.flush())
        .map_err(|e| format!("日志写入失败: {e}"))?;
    apply_event(&mut st, ev, true).map_err(|e| format!("内部不一致: {e}"))?;
    st.seq = seq;
    *since_snapshot += 1;
    if *since_snapshot >= SNAPSHOT_EVERY {
        if let Err(e) = write_snapshot(&st, dir) {
            eprintln!("快照写入失败（不影响数据安全，日志仍在）: {e}");
        } else {
            *since_snapshot = 0;
        }
    }
    Ok(result)
}

fn write_snapshot(st: &State, dir: &Path) -> Result<(), String> {
    let tmp = dir.join("state.json.tmp");
    let final_path = dir.join("state.json");
    let mut f = File::create(&tmp).map_err(|e| format!("快照创建失败: {e}"))?;
    f.write_all(st.to_json().to_json().as_bytes())
        .and_then(|_| f.flush())
        .map_err(|e| format!("快照写入失败: {e}"))?;
    drop(f);
    fs::rename(&tmp, &final_path).map_err(|e| format!("快照替换失败: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
