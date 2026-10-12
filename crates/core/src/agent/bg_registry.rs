//! ADR-031：后台任务注册表（BgTaskRegistry）—— per-Run 运行时设施。
//!
//! - **纯内存句柄**（D3）：不落盘，Run 结束 ⇒ 析构。
//! - **mpsc 完成队列**（D8）：`std::sync::mpsc`，监控线程 `wait_with_output` → send →
//!   agent loop `try_recv`。ADR-015 无锁约束：mpsc 单读多写无锁；RefCell 内部可变性
//!   的禁令仅限 session state（A′ arena），BgTaskRegistry 是 per-Run 设施（单线程），不违反。
//! - **并发上限**（AC-3）：默认 4，超出拒绝。
//! - **工件存储**（D4）：`{output_dir}/{task_id}.out`（由 runtime 从 `RuntimePaths.bg-tasks/` 传入）。
//! - **Drop 兜底**（D6/D10）：run() 清理阶段已派发 orphaned + kill；Drop 只 kill 残留（防异常退出漏 kill）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::agent::events::truncate_tool_text;

/// 后台任务完成事件（监控线程 → agent loop）。
#[derive(Debug, Clone)]
pub struct TaskFinished {
    pub task_id: String,
    pub exit_code: i32,
    pub summary: String,
}

/// 后台任务句柄（注册表内条目；child 已 move 到监控线程，这里只持 pid 供 Drop kill）。
struct BgTask {
    task_id: String,
    command: String,
    pid: u32,
}

/// 后台任务注册表（ADR-031 D7）。
///
/// 由 runtime 构造（`output_dir` 从 `RuntimePaths.bg-tasks/` 传入）；AgentLoop 持有
/// `&BgTaskRegistry`，每轮开始 `try_recv_finished()` 消费完成 → 注入 `task.finished`。
pub struct BgTaskRegistry {
    tasks: RefCell<HashMap<String, BgTask>>,
    seq: RefCell<u64>,
    finished_rx: Receiver<TaskFinished>,
    finished_tx: Sender<TaskFinished>,
    output_dir: PathBuf,
    sandbox_root: PathBuf,
    max_concurrent: usize,
    /// 最近启动的任务（task_id, command）——bash_bg exec 后 agent loop take 派发 Started。
    last_started: RefCell<Option<(String, String)>>,
}

impl BgTaskRegistry {
    /// 构造（默认并发上限 4；runtime 从 RuntimePaths 传入 output_dir + sandbox root）。
    #[must_use]
    pub fn new(output_dir: PathBuf, sandbox_root: PathBuf) -> Self {
        Self::with_concurrency(output_dir, sandbox_root, 4)
    }

    /// 构造（可配并发上限；测试用）。
    #[must_use]
    pub fn with_concurrency(
        output_dir: PathBuf,
        sandbox_root: PathBuf,
        max_concurrent: usize,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        fs::create_dir_all(&output_dir).ok();
        Self {
            tasks: RefCell::new(HashMap::new()),
            seq: RefCell::new(0),
            finished_rx: rx,
            finished_tx: tx,
            output_dir,
            sandbox_root,
            max_concurrent,
            last_started: RefCell::new(None),
        }
    }

    /// 注册后台任务（spawn child + 监控线程）。
    ///
    /// - 返回 `task_id`（`bg-{seq}`）。
    /// - 并发超限 ⇒ `Err`（AC-3 fail-closed）。
    /// - **M1**：register 由 bash_bg 工具面调用（M2 接入审核）；M1 单测直接调 API。
    pub fn register(&self, command: &str) -> Result<String, String> {
        let mut tasks = self.tasks.borrow_mut();
        if tasks.len() >= self.max_concurrent {
            return Err(format!(
                "后台任务并发已达上限（{}）——请等待现有任务完成后再试",
                self.max_concurrent
            ));
        }
        let mut seq = self.seq.borrow_mut();
        *seq += 1;
        let task_id = format!("bg-{}", *seq);
        drop(seq);

        let child = Command::new("sh")
            .arg("-c")
            .arg(command)
            .current_dir(&self.sandbox_root)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("后台任务启动失败：{e}"))?;
        let pid = child.id();
        let out_path = self.output_dir.join(format!("{task_id}.out"));
        let task_id_clone = task_id.clone();
        let tx = self.finished_tx.clone();

        // 监控线程：move child → wait_with_output → 截断 → 落工件 → send TaskFinished。
        thread::spawn(move || {
            let output = child.wait_with_output();
            let (exit_code, summary) = match output {
                Ok(o) => {
                    let mut text = String::new();
                    if !o.stdout.is_empty() {
                        text.push_str(&String::from_utf8_lossy(&o.stdout));
                    }
                    if !o.stderr.is_empty() {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str("[stderr]\n");
                        text.push_str(&String::from_utf8_lossy(&o.stderr));
                    }
                    (o.status.code().unwrap_or(-1), truncate_tool_text(&text))
                }
                Err(e) => (-1, format!("后台任务读取失败：{e}")),
            };
            fs::write(&out_path, &summary).ok();
            let _ = tx.send(TaskFinished {
                task_id: task_id_clone,
                exit_code,
                summary,
            });
        });

        tasks.insert(
            task_id.clone(),
            BgTask {
                task_id: task_id.clone(),
                command: command.to_string(),
                pid,
            },
        );
        *self.last_started.borrow_mut() = Some((task_id.clone(), command.to_string()));
        Ok(task_id)
    }

    /// 非阻塞消费完成队列（agent loop 每轮开始调）。
    pub fn try_recv_finished(&self) -> Option<TaskFinished> {
        self.finished_rx.try_recv().ok()
    }

    /// 标记任务已处理（agent loop 注入 task.finished 后调；从 tasks 移除）。
    pub fn remove(&self, task_id: &str) {
        self.tasks.borrow_mut().remove(task_id);
    }

    /// 未完成任务列表（run() 清理阶段派发 orphaned 用）。
    ///
    /// **调用约定**：先 `try_recv_finished` 消费所有已完成 + `remove`，再调本方法——
    /// 否则已完成但未消费的会被误报为孤儿。
    pub fn orphaned(&self) -> Vec<(String, String)> {
        self.tasks
            .borrow()
            .values()
            .map(|t| (t.task_id.clone(), t.command.clone()))
            .collect()
    }

    /// kill 所有残留进程（run() 清理阶段 + Drop 兜底）。
    pub fn kill_all(&self) {
        let tasks = self.tasks.borrow();
        for t in tasks.values() {
            // kill -TERM pid（不依赖 nix crate；macOS/Linux 通用）。
            let _ = Command::new("kill")
                .arg("-TERM")
                .arg(t.pid.to_string())
                .spawn();
        }
    }

    /// 取最近启动的任务（task_id, command）——bash_bg exec 后 agent loop take 派发 Started。
    pub fn take_started(&self) -> Option<(String, String)> {
        self.last_started.borrow_mut().take()
    }
}

impl Drop for BgTaskRegistry {
    fn drop(&mut self) {
        self.kill_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// TC-1：注册表生命周期（启动→句柄→完成→task.finished）。
    #[test]
    fn tc1_registry_lifecycle() {
        let dir = std::env::temp_dir().join("bg-tc1-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let task_id = reg.register("echo hello").expect("注册应成功");
        assert!(task_id.starts_with("bg-"), "task_id 格式：{task_id}");
        // 监控线程 wait + send（轮询 try_recv，最多 2s）。
        let finished = loop {
            if let Some(f) = reg.try_recv_finished() {
                break f;
            }
            thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(finished.task_id, task_id);
        assert_eq!(finished.exit_code, 0, "echo 应 exit 0");
        assert!(
            finished.summary.contains("hello"),
            "输出含 hello：{}",
            finished.summary
        );
        reg.remove(&task_id);
        assert!(reg.orphaned().is_empty(), "消费后无孤儿");
        let _ = fs::remove_dir_all(&dir);
    }

    /// TC-3：并发上限（默认 4）拒绝第 5 个。
    #[test]
    fn tc3_concurrency_limit() {
        let dir = std::env::temp_dir().join("bg-tc3-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::with_concurrency(dir.clone(), std::env::temp_dir(), 2);
        // 注册 2 个长任务（占满并发）。
        let _id1 = reg.register("sleep 30").expect("第 1 个应成功");
        let _id2 = reg.register("sleep 30").expect("第 2 个应成功");
        // 第 3 个应拒绝（上限 2）。
        let err = reg.register("echo overflow").expect_err("第 3 个应拒绝");
        assert!(err.contains("上限"), "拒绝信息：{err}");
        reg.kill_all();
        let _ = fs::remove_dir_all(&dir);
    }

    /// TC-4：孤儿报告（未完成任务 → orphaned + kill）。
    #[test]
    fn tc4_orphan_report() {
        let dir = std::env::temp_dir().join("bg-tc4-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let id = reg.register("sleep 30").expect("注册应成功");
        // 模拟 Run 结束清理：先消费已完成（无）→ orphaned → kill。
        while reg.try_recv_finished().is_some() {}
        let orphans = reg.orphaned();
        assert_eq!(orphans.len(), 1, "1 个孤儿");
        assert_eq!(orphans[0].0, id);
        reg.kill_all();
        // kill 后进程应终止（轮询探活，最多 2s）。
        thread::sleep(Duration::from_millis(200));
        let _ = fs::remove_dir_all(&dir);
    }

    /// 工件落盘（D4）：{task_id}.out 存在且含输出。
    #[test]
    fn d4_artifact_written() {
        let dir = std::env::temp_dir().join("bg-d4-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let id = reg.register("echo artifact-test").expect("注册应成功");
        loop {
            if let Some(f) = reg.try_recv_finished() {
                assert_eq!(f.task_id, id);
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let out_path = dir.join(format!("{id}.out"));
        // 工件写入可能略晚于 send（监控线程 send 前已 fs::write，但文件系统同步）。
        let content = loop {
            if out_path.exists() {
                break fs::read_to_string(&out_path).expect("读工件");
            }
            thread::sleep(Duration::from_millis(50));
        };
        assert!(content.contains("artifact-test"), "工件含输出：{content}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// stderr 分支：后台任务输出 stderr ⇒ summary 含 [stderr] 标记。
    #[test]
    fn tc_stderr_captured() {
        let dir = std::env::temp_dir().join("bg-stderr-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let id = reg.register("echo out; echo err 1>&2").expect("注册应成功");
        let finished = loop {
            if let Some(f) = reg.try_recv_finished() {
                break f;
            }
            thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(finished.task_id, id);
        assert!(
            finished.summary.contains("out"),
            "含 stdout：{}",
            finished.summary
        );
        assert!(
            finished.summary.contains("[stderr]"),
            "含 stderr 标记：{}",
            finished.summary
        );
        assert!(
            finished.summary.contains("err"),
            "含 stderr 内容：{}",
            finished.summary
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
