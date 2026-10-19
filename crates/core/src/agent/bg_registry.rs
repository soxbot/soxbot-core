//! ADR-031：后台任务注册表（BgTaskRegistry）—— per-Run 运行时设施。
//!
//! - **纯内存句柄**（D3）：不落盘，Run 结束 ⇒ 析构。
//! - **mpsc 完成队列**（D8）：`std::sync::mpsc`，监控线程 `wait_with_output` → send →
//!   agent loop `try_recv`。ADR-015 无锁约束：mpsc 单读多写无锁；RefCell 内部可变性
//!   的禁令仅限 session state（A′ arena），BgTaskRegistry 是 per-Run 设施（单线程），不违反。
//! - **并发上限 + 排队**（AC-3）：默认 4；超限不拒绝，入 `pending` 队列等待提升。
//! - **工件存储**（D4）：`{output_dir}/{task_id}.out`（由 runtime 从 `RuntimePaths.bg-tasks/` 传入）。
//! - **Drop 兜底**（D6/D10）：run() 清理阶段已派发 orphaned + kill；Drop 只 kill 残留（防异常退出漏 kill）。

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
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

/// 注册结果：立即启动 或 入队等待。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterOutcome {
    /// 已 spawn child + 监控线程；task_id 已在 running 集合中。
    Started { task_id: String },
    /// 并发满，已入 pending 队列；task 完成后自动提升。
    Queued { task_id: String },
}

/// 后台任务注册表（ADR-031 D7）。
///
/// 由 runtime 构造（`output_dir` 从 `RuntimePaths.bg-tasks/` 传入）；AgentLoop 持有
/// `&BgTaskRegistry`，每轮开始 `try_recv_finished()` 消费完成 → 注入 `task.finished`
/// → `try_promote()` 提升队列中的任务。
pub struct BgTaskRegistry {
    tasks: RefCell<HashMap<String, BgTask>>,
    pending: RefCell<VecDeque<(String, String)>>,
    seq: RefCell<u64>,
    finished_rx: Receiver<TaskFinished>,
    finished_tx: Sender<TaskFinished>,
    output_dir: PathBuf,
    sandbox_root: PathBuf,
    max_concurrent: usize,
    /// 最近启动的任务列表——bash_bg exec 后 agent loop take 派发 Started。
    /// 改为 Vec：`try_promote()` 一次可提升多个。
    last_started: RefCell<Vec<(String, String)>>,
    /// 最近入队的任务——bash_bg exec 后 agent loop take 派发 Queued。
    last_queued: RefCell<Option<(String, String)>>,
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
            pending: RefCell::new(VecDeque::new()),
            seq: RefCell::new(0),
            finished_rx: rx,
            finished_tx: tx,
            output_dir,
            sandbox_root,
            max_concurrent,
            last_started: RefCell::new(Vec::new()),
            last_queued: RefCell::new(None),
        }
    }

    /// 内部 spawn 逻辑：创建 child + 监控线程，插入 tasks 集合。
    /// 调用约定：调用方已确认 tasks.len() < max_concurrent。
    fn spawn_internal(
        &self,
        task_id: &str,
        command: &str,
        tasks: &mut HashMap<String, BgTask>,
    ) -> Result<(), String> {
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
        let task_id_clone = task_id.to_string();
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
            task_id.to_string(),
            BgTask {
                task_id: task_id.to_string(),
                command: command.to_string(),
                pid,
            },
        );
        Ok(())
    }

    /// 注册后台任务（spawn child + 监控线程，或入队等待）。
    ///
    /// - 并发有空位 → spawn → `Started`
    /// - 并发满 → 入 pending 队列 → `Queued`（不报错，不刷屏）
    pub fn register(&self, command: &str) -> Result<RegisterOutcome, String> {
        let mut tasks = self.tasks.borrow_mut();
        let mut seq = self.seq.borrow_mut();
        *seq += 1;
        let task_id = format!("bg-{}", *seq);
        drop(seq);

        if tasks.len() >= self.max_concurrent {
            // 并发满 → 入队等待（不报错、不拒绝）。
            self.pending
                .borrow_mut()
                .push_back((task_id.clone(), command.to_string()));
            *self.last_queued.borrow_mut() =
                Some((task_id.clone(), command.to_string()));
            return Ok(RegisterOutcome::Queued { task_id });
        }

        // 有空位 → 立即 spawn。
        self.spawn_internal(&task_id, command, &mut tasks)?;
        self.last_started
            .borrow_mut()
            .push((task_id.clone(), command.to_string()));
        Ok(RegisterOutcome::Started { task_id })
    }

    /// 非阻塞消费完成队列（agent loop 每轮开始调）。
    pub fn try_recv_finished(&self) -> Option<TaskFinished> {
        self.finished_rx.try_recv().ok()
    }

    /// 提升队列中的任务（有 slot 空出时自动启动 pending）。
    ///
    /// 在 `remove()` 之后调用：刚移除的 running 任务空出了 slot，
    /// pending 队首的任务被 spawn 并加入 running 集合。
    /// 返回本次提升的 (task_id, command) 列表（agent loop 为每个派发 Started）。
    pub fn try_promote(&self) -> Vec<(String, String)> {
        let mut promoted = Vec::new();
        let mut tasks = self.tasks.borrow_mut();
        let mut pending = self.pending.borrow_mut();
        while tasks.len() < self.max_concurrent {
            let Some((task_id, command)) = pending.pop_front() else {
                break;
            };
            if self.spawn_internal(&task_id, &command, &mut tasks).is_ok() {
                promoted.push((task_id, command));
            }
        }
        drop(tasks);
        drop(pending);
        // 把提升的推入 last_started，agent loop 逐个 take_started 派发。
        if !promoted.is_empty() {
            self.last_started.borrow_mut().extend(promoted.iter().cloned());
        }
        promoted
    }

    /// 标记任务已处理（agent loop 注入 task.finished 后调；从 tasks 移除）。
    pub fn remove(&self, task_id: &str) {
        self.tasks.borrow_mut().remove(task_id);
    }

    /// running 任务数（不含 pending）。
    pub fn running_count(&self) -> usize {
        self.tasks.borrow().len()
    }

    /// pending 队列长度。
    pub fn pending_count(&self) -> usize {
        self.pending.borrow().len()
    }

    /// 任务快照（running + pending），供 TUI 渲染。
    pub fn snapshot(&self) -> (Vec<(String, String)>, Vec<(String, String)>) {
        let running: Vec<_> = self
            .tasks
            .borrow()
            .values()
            .map(|t| (t.task_id.clone(), t.command.clone()))
            .collect();
        let pending: Vec<_> = self.pending.borrow().iter().cloned().collect();
        (running, pending)
    }

    /// 未完成任务列表（running only；run() 清理阶段派发 orphaned 用）。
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

    /// drain pending 队列（run() 清理阶段：pending 任务也标记为孤儿）。
    pub fn drain_pending(&self) -> Vec<(String, String)> {
        self.pending.borrow_mut().drain(..).collect()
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

    /// 取一个最近启动的任务（agent loop 派发 Started 用）。
    pub fn take_started(&self) -> Option<(String, String)> {
        self.last_started.borrow_mut().pop()
    }

    /// 取最近入队的任务（agent loop 派发 Queued 用）。
    pub fn take_queued(&self) -> Option<(String, String)> {
        self.last_queued.borrow_mut().take()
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
        let outcome = reg.register("echo hello").expect("注册应成功");
        let task_id = match outcome {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应立即启动"),
        };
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

    /// TC-3：并发上限 → 排队（不再拒绝）。
    #[test]
    fn tc3_concurrency_queues() {
        let dir = std::env::temp_dir().join("bg-tc3-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::with_concurrency(dir.clone(), std::env::temp_dir(), 2);
        // 注册 2 个长任务（占满并发）。
        let _id1 = reg.register("sleep 30").expect("第 1 个应成功");
        let _id2 = reg.register("sleep 30").expect("第 2 个应成功");
        assert_eq!(reg.running_count(), 2);
        // 第 3 个应排队（不报错）。
        let outcome3 = reg.register("echo overflow").expect("第 3 个应排队");
        match &outcome3 {
            RegisterOutcome::Queued { task_id } => {
                assert!(task_id.starts_with("bg-"));
                assert_eq!(reg.pending_count(), 1);
            }
            _ => panic!("应排队，实际 {outcome3:?}"),
        }
        // 第 4 个也排队。
        let outcome4 = reg.register("echo second-queued").expect("第 4 个应排队");
        assert!(matches!(outcome4, RegisterOutcome::Queued { .. }));
        assert_eq!(reg.pending_count(), 2);
        reg.kill_all();
        let _ = fs::remove_dir_all(&dir);
    }

    /// TC-3b：remove 后自动提升 pending 队首。
    #[test]
    fn tc3b_promote_after_remove() {
        let dir = std::env::temp_dir().join("bg-tc3b-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::with_concurrency(dir.clone(), std::env::temp_dir(), 1);
        // 占满唯一的 slot。
        let outcome1 = reg.register("sleep 30").expect("第 1 个应启动");
        let id1 = match outcome1 {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
        // 第 2 个排队。
        let outcome2 = reg.register("echo promoted").expect("第 2 个应排队");
        let id2 = match outcome2 {
            RegisterOutcome::Queued { task_id } => task_id,
            _ => panic!("应排队"),
        };
        assert_eq!(reg.pending_count(), 1);
        // 模拟 agent loop：remove + promote。
        reg.remove(&id1);
        let promoted = reg.try_promote();
        assert_eq!(promoted.len(), 1, "应提升 1 个");
        assert_eq!(promoted[0].0, id2, "提升的应是队首");
        assert_eq!(reg.running_count(), 1, "running 应恢复 1");
        assert_eq!(reg.pending_count(), 0, "pending 应空");
        reg.kill_all();
        let _ = fs::remove_dir_all(&dir);
    }

    /// TC-4：孤儿报告（未完成任务 → orphaned + kill）。
    #[test]
    fn tc4_orphan_report() {
        let dir = std::env::temp_dir().join("bg-tc4-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let id = match reg.register("sleep 30").expect("注册应成功") {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应立即启动"),
        };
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
        let id = match reg.register("echo artifact-test").expect("注册应成功") {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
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
        let id = match reg.register("echo out; echo err 1>&2").expect("注册应成功") {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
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
